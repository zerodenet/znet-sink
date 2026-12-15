use crate::models::logs::{HostDiagnosticEvent as HostEvent, ProbeEvent};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use crate::client_core::{
    ProbeJobId, ProbeJobKind, ProbeJobSnapshot, ProbeJobState, ProbeObservationSource,
    ProbeTargetResult, StartProbeRequest,
};
use crate::errors::AppError;
use crate::kernel::adapter::KernelAdapter;
use crate::kernel::zero::{commands, ZeroAdapter};
use crate::models::gui_core::GuiPolicyProbeCompletedEvent;
use crate::models::logs::LogLevel;
use crate::services::{common, core_config, logs};
use crate::state::app_state::AppState;

use super::policy_probe_summary;

pub const PROBE_JOB_UPDATED_EVENT: &str = "client-core:probe-job-updated";

const MIN_POLICY_PROBE_TIMEOUT_MS: u64 = 60_000;
const POLICY_PROBE_BASE_TIMEOUT_MS: u64 = 15_000;
const POLICY_PROBE_MEMBER_TIMEOUT_MS: u64 = 10_000;
const MAX_POLICY_PROBE_TIMEOUT_MS: u64 = 10 * 60_000;

const PROBE_STARTUP_BUDGET_MS: u64 = 30_000;
const PROBE_CLEANUP_GRACE_MS: u64 = 5_000;
const PROBE_BATCH_OVERHEAD_MS: u64 = 5_000;
const PROBE_PROGRESS_INTERVAL: Duration = Duration::from_millis(50);
const PROBE_PERSIST_INTERVAL: Duration = Duration::from_secs(2);

async fn persist_client_probe_results_blocking(app_handle: AppHandle) {
    let _ = tokio::task::spawn_blocking(move || {
        app_handle
            .state::<AppState>()
            .persist_client_probe_results();
    })
    .await;
}

pub(crate) struct OutboundProbeBudget {
    concurrency: usize,
    core_timeout_ms: u64,
    ready_timeout_ms: u64,
    url: std::sync::Arc<str>,
}

fn policy_probe_timeout_ms(member_count: usize) -> u64 {
    POLICY_PROBE_BASE_TIMEOUT_MS
        .saturating_add((member_count.max(1) as u64).saturating_mul(POLICY_PROBE_MEMBER_TIMEOUT_MS))
        .clamp(MIN_POLICY_PROBE_TIMEOUT_MS, MAX_POLICY_PROBE_TIMEOUT_MS)
}

fn outbound_probe_timeout_ms(target_count: usize, concurrency: usize, core_timeout_ms: u64) -> u64 {
    let waves = target_count.max(1).div_ceil(concurrency) as u64;
    PROBE_BATCH_OVERHEAD_MS.saturating_add(
        waves.saturating_mul(core_timeout_ms.saturating_add(PROBE_CLEANUP_GRACE_MS)),
    )
}

/// Apply a backend-owned probe deadline derived from the active configuration
/// and target batch size.
/// - For `Outbound` batches, scale by `ceil(unique_targets / concurrency)` so
///   large 32+ node lists are never killed prematurely by a fixed 30s deadline.
/// - For `ManualPolicy`, a manual click can overlap an in-flight scheduled
///   cycle, and older kernels may effectively probe members serially, so five
///   seconds per member is not a safe client deadline. Explicit callers may
///   request a longer budget, but not shorten this compatibility floor.
pub(crate) fn normalize_start_request(
    state: &AppState,
    mut request: StartProbeRequest,
    temporary_runtime: bool,
) -> Result<(StartProbeRequest, Option<OutboundProbeBudget>), AppError> {
    if request.kind == ProbeJobKind::Outbound {
        let mut seen = std::collections::HashSet::new();
        let target_count = request
            .target_tags
            .iter()
            .map(|tag| tag.trim())
            .filter(|tag| !tag.is_empty() && seen.insert(*tag))
            .count()
            .max(1);
        let (core_timeout_ms, concurrency) = {
            let active = state.get_active_proxy_config()?;
            let runtime = active
                .as_ref()
                .and_then(|profile| profile.content.as_ref())
                .and_then(|content| content.get("runtime"))
                .unwrap_or(&serde_json::Value::Null);
            #[cfg(target_os = "android")]
            {
                crate::mobile_host::android_vpn::android_probe_limits(runtime.as_object())?
            }
            #[cfg(not(target_os = "android"))]
            {
                (
                    runtime["latency_test_timeout_ms"]
                        .as_u64()
                        .filter(|ms| *ms > 0)
                        .unwrap_or(5_000)
                        .min(120_000),
                    runtime["diagnostic_max_operations"]
                        .as_u64()
                        .filter(|limit| *limit > 0)
                        .unwrap_or(super::runtime::MAX_CONCURRENT_PROBES as u64)
                        .min(super::runtime::MAX_CONCURRENT_PROBES as u64)
                        as usize,
                )
            }
        };
        let ready_timeout_ms =
            outbound_probe_timeout_ms(target_count, concurrency, core_timeout_ms)
                .max(request.timeout_ms.unwrap_or_default());
        request.timeout_ms = Some(ready_timeout_ms.saturating_add(if temporary_runtime {
            PROBE_STARTUP_BUDGET_MS
        } else {
            0
        }));
        return Ok((
            request,
            Some(OutboundProbeBudget {
                core_timeout_ms,
                concurrency,
                ready_timeout_ms,
                url: crate::services::url_test::configured_url(state)?.into(),
            }),
        ));
    }
    if request.kind != ProbeJobKind::ManualPolicy {
        return Ok((request, None));
    }

    let active_content = state
        .get_active_proxy_config()?
        .and_then(|profile| profile.content);
    let adapter = ZeroAdapter::new();
    let groups = active_content
        .as_ref()
        .map(|content| adapter.policy_groups_from_config(content))
        .transpose()?
        .unwrap_or_default();
    let member_count = request
        .target_tags
        .iter()
        .map(|target| {
            groups
                .iter()
                .find(|group| group.name == *target)
                .map(|group| group.outbounds.len())
                .unwrap_or(1)
        })
        .sum::<usize>()
        .max(1);
    let timeout_ms = policy_probe_timeout_ms(member_count);
    request.timeout_ms = Some(request.timeout_ms.unwrap_or_default().max(timeout_ms));
    Ok((request, None))
}

/// Per-node probe result.
#[derive(Clone, Debug)]
pub struct ProbeResult {
    pub target_tag: String,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    /// Stable business-facing message used by Client Core and the node page.
    pub message: Option<String>,
    /// Exact message returned by Zero for diagnostics. Never use this as UI copy.
    pub kernel_message: Option<String>,
    pub client_error_code: Option<String>,
    timing: Option<ProbeTiming>,
    diagnostics: crate::client_core::ProbeDialDiagnostics,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ProbeTiming {
    latency_kind: Option<String>,
    cold_latency_ms: Option<u64>,
    transport_setup_ms: Option<u64>,
    admission_wait_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OutboundProbeFailure {
    client_error_code: String,
    client_message: String,
}

/// Normalize legacy kernel implementation details at the client boundary while
/// retaining the exact kernel message separately for raw diagnostics.
fn normalize_outbound_probe_failure(
    raw_message: Option<&str>,
    fallback_error_code: Option<&str>,
) -> OutboundProbeFailure {
    use crate::client_core::{classify_probe_failure, ProbeFailureKind};
    let raw_message = raw_message
        .map(str::trim)
        .filter(|message| !message.is_empty());
    let timed_out = raw_message
        .is_some_and(|message| message.to_ascii_lowercase().contains("timed out"))
        || fallback_error_code.is_some_and(|code| {
            matches!(
                code.trim().to_ascii_lowercase().as_str(),
                "timeout" | "timed_out" | "deadline_exceeded"
            )
        });

    if timed_out {
        return OutboundProbeFailure {
            client_error_code: "probe_timeout".to_string(),
            client_message: "节点延迟测速超时".to_string(),
        };
    }

    match classify_probe_failure(fallback_error_code, raw_message) {
        ProbeFailureKind::LocalRecovering => OutboundProbeFailure {
            client_error_code: "probe_local_recovering".to_string(),
            client_message: "本地组件恢复中，非远端节点离线".to_string(),
        },
        ProbeFailureKind::NotSubmitted => OutboundProbeFailure {
            client_error_code: "probe_not_submitted".to_string(),
            client_message: "测速请求未提交至出站".to_string(),
        },
        ProbeFailureKind::Cancelled => OutboundProbeFailure {
            client_error_code: "probe_cancelled".to_string(),
            client_message: "测速已取消".to_string(),
        },
        ProbeFailureKind::RemoteUnreachable | ProbeFailureKind::Unknown => OutboundProbeFailure {
            client_error_code: fallback_error_code.unwrap_or("probe_failed").to_string(),
            client_message: raw_message.unwrap_or("节点延迟测速失败").to_string(),
        },
    }
}

/// Probe a single node through the core's full outbound proxy stack.
/// No upfront health check — the probe itself handles timeout/failure.
#[cfg(test)]
pub async fn probe_single(state: &AppState, job_id: ProbeJobId, target_tag: &str) -> ProbeResult {
    probe_single_with_transport(state, job_id, target_tag, None, 5_000, None, None).await
}

fn outbound_operation_timeout(remaining: Duration, core_timeout_ms: u64) -> Duration {
    remaining.min(Duration::from_millis(
        core_timeout_ms.saturating_add(PROBE_CLEANUP_GRACE_MS),
    ))
}

fn dispatch_probe(state: &AppState, id: ProbeJobId, tag: &str) -> Result<(), AppError> {
    let mut jobs = state
        .probe_runtime()
        .jobs
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if jobs.dispatch_probe(id, tag, common::now_unix_ms()) {
        Ok(())
    } else {
        Err(AppError::conflict(
            "probe_job",
            id.0.to_string(),
            "测速请求已失效",
        ))
    }
}

async fn probe_single_with_transport(
    state: &AppState,
    job_id: ProbeJobId,
    target_tag: &str,
    #[allow(unused_variables)] android_probe_instance: Option<String>,
    core_timeout_ms: u64,
    ready_deadline: Option<tokio::time::Instant>,
    configured_url: Option<&str>,
) -> ProbeResult {
    let target_tag = target_tag.trim().to_string();
    let requested_at_unix_ms = common::now_unix_ms();
    let started = Instant::now();
    log_probe_request(state, job_id, &target_tag, requested_at_unix_ms);

    if target_tag.is_empty() {
        let result = ProbeResult {
            target_tag: target_tag.clone(),
            reachable: false,
            latency_ms: None,
            message: Some("target tag must not be empty".to_string()),
            kernel_message: None,
            client_error_code: Some("invalid_argument".to_string()),
            timing: None,
            diagnostics: Default::default(),
        };
        log_probe_response(
            state,
            job_id,
            &result,
            requested_at_unix_ms,
            started.elapsed().as_millis() as u64,
            Some("invalid_argument"),
            None,
        );
        return result;
    }

    // Build IPC options from app config.
    let (options, url) = match default_ipc_options(state).and_then(|options| {
        configured_url
            .map_or_else(
                || crate::services::url_test::configured_url(state),
                |url| Ok(url.to_owned()),
            )
            .map(|url| (options, url))
    }) {
        Ok(opts) => opts,
        Err(error) => {
            let result = ProbeResult {
                target_tag,
                reachable: false,
                latency_ms: None,
                message: Some(format!("IPC config error: {}", error.message)),
                kernel_message: None,
                client_error_code: Some(error.code.to_string()),
                timing: None,
                diagnostics: Default::default(),
            };
            log_probe_response(
                state,
                job_id,
                &result,
                requested_at_unix_ms,
                started.elapsed().as_millis() as u64,
                Some(error.code),
                error.details.as_ref(),
            );
            return result;
        }
    };

    // Persist the normalized Zero response at the Rust boundary. This remains
    // observable even when the node page is closed or misses a Tauri event.
    let remaining = state
        .client_probe_job_deadline_at_unix_ms(job_id)
        .map(|deadline| {
            std::time::Duration::from_millis(deadline.saturating_sub(common::now_unix_ms()).max(1))
        })
        .unwrap_or_else(|| Duration::from_secs(30));
    let remaining = ready_deadline.map_or(remaining, |deadline| {
        remaining.min(deadline.saturating_duration_since(tokio::time::Instant::now()))
    });
    let timeout = outbound_operation_timeout(remaining, core_timeout_ms);
    #[cfg(target_os = "android")]
    let expires = tokio::time::Instant::now() + timeout;
    let operation_scope = format!("job:{}:outbound", job_id.0);
    let probe_outcome = crate::services::native_operation::execute_async(
        state,
        "kernel.probe",
        &operation_scope,
        timeout,
        async {
            #[cfg(target_os = "android")]
            if let Some(instance) = android_probe_instance {
                // A session check and the blocking queue can both suspend before JNI.
                let owner = state.clone();
                return crate::mobile_host::android_vpn::probe_outbound_via_probe_session(
                    job_id,
                    instance,
                    target_tag.clone(),
                    Some(url),
                    move |tag| {
                        if tokio::time::Instant::now() >= expires {
                            return Err(AppError::conflict(
                                "probe_job",
                                job_id.0.to_string(),
                                "测速已超时",
                            ));
                        }
                        dispatch_probe(&owner, job_id, tag)
                    },
                )
                .await;
            }
            // Only the test-only standalone IPC probe has no job deadline.
            if let Some(deadline) = ready_deadline {
                if tokio::time::Instant::now() >= deadline {
                    return Err(AppError::conflict(
                        "probe_job",
                        job_id.0.to_string(),
                        "测速已超时",
                    ));
                }
                dispatch_probe(state, job_id, &target_tag)?;
            }
            commands::probe_outbound(target_tag.clone(), Some(url), options).await
        },
    )
    .await;

    match probe_outcome {
        Ok(response) => {
            let kernel_message = response.message;
            let normalized_failure = (!response.reachable)
                .then(|| normalize_outbound_probe_failure(kernel_message.as_deref(), None));
            let result = ProbeResult {
                target_tag: response.target_tag,
                reachable: response.reachable,
                latency_ms: response.latency_ms,
                message: normalized_failure
                    .as_ref()
                    .map(|failure| failure.client_message.clone()),
                kernel_message,
                client_error_code: normalized_failure.map(|failure| failure.client_error_code),
                diagnostics: response.diagnostics,
                timing: Some(ProbeTiming {
                    latency_kind: response.latency_kind,
                    cold_latency_ms: response.cold_latency_ms,
                    transport_setup_ms: response.transport_setup_ms,
                    admission_wait_ms: response.admission_wait_ms,
                }),
            };
            log_probe_response(
                state,
                job_id,
                &result,
                requested_at_unix_ms,
                started.elapsed().as_millis() as u64,
                None,
                None,
            );
            result
        }
        Err(error) => {
            let normalized_failure =
                normalize_outbound_probe_failure(Some(error.message.as_str()), Some(error.code));
            let result = ProbeResult {
                target_tag,
                reachable: false,
                latency_ms: None,
                message: Some(normalized_failure.client_message),
                kernel_message: None,
                client_error_code: Some(normalized_failure.client_error_code),
                timing: None,
                diagnostics: Default::default(),
            };
            log_probe_response(
                state,
                job_id,
                &result,
                requested_at_unix_ms,
                started.elapsed().as_millis() as u64,
                Some(error.code),
                error.details.as_ref(),
            );
            result
        }
    }
}

fn log_probe_request(
    state: &AppState,
    job_id: ProbeJobId,
    target_tag: &str,
    requested_at_unix_ms: u64,
) {
    logs::znet_host_log_fields(
        state,
        HostEvent::NodeProbe(ProbeEvent::Requested),
        LogLevel::Debug,
        format!("应用向内核发送节点测速请求（{target_tag}）"),
        serde_json::json!({
            "schema": "znet.node-probe.v1",
            "area": "nodes",
            "operation": "probe.request",
            "method": "diagnostics.probe_outbound",
            "probeKind": "outbound",
            "affectsPolicySelection": false,
            "observer": "znet-sink",
            "peer": "zero-core",
            "direction": "request",
            "probeJobId": job_id.0,
            "targetTag": target_tag,
            "requestedAtUnixMs": requested_at_unix_ms,
        }),
    );
}

fn log_probe_response(
    state: &AppState,
    job_id: ProbeJobId,
    result: &ProbeResult,
    requested_at_unix_ms: u64,
    duration_ms: u64,
    error_code: Option<&str>,
    error_details: Option<&serde_json::Value>,
) {
    let responded_at_unix_ms = common::now_unix_ms();
    let detail = if result.reachable {
        result
            .latency_ms
            .map(|latency| format!("{latency} ms"))
            .unwrap_or_else(|| "reachable".to_string())
    } else {
        result
            .message
            .clone()
            .unwrap_or_else(|| "unreachable".to_string())
    };
    logs::znet_host_log_fields(
        state,
        HostEvent::NodeProbe(if result.reachable {
            ProbeEvent::Reachable
        } else if error_code.is_some() {
            ProbeEvent::RequestFailed
        } else {
            ProbeEvent::Unreachable
        }),
        if result.reachable {
            LogLevel::Info
        } else {
            LogLevel::Warn
        },
        format!(
            "节点延迟测速{}（{}）：{detail}",
            if result.reachable { "完成" } else { "失败" },
            result.target_tag
        ),
        serde_json::json!({
            "schema": "znet.node-probe.v1",
            "area": "nodes",
            "operation": "probe.response",
            "method": "diagnostics.probe_outbound",
            "probeKind": "outbound",
            "affectsPolicySelection": false,
            "observer": "znet-sink",
            "peer": "zero-core",
            "direction": "response",
            "probeJobId": job_id.0,
            "targetTag": result.target_tag,
            "requestedAtUnixMs": requested_at_unix_ms,
            "respondedAtUnixMs": responded_at_unix_ms,
            "durationMs": duration_ms,
            "reachable": result.reachable,
            "latencyMs": result.latency_ms,
            "timing": result.timing.as_ref(),
            "failure_stage": result.diagnostics.failure_stage.as_deref(),
            "dial_operation": result.diagnostics.dial_operation.as_deref(),
            "dial_io_kind": result.diagnostics.dial_io_kind.as_deref(),
            "clientErrorCode": result.client_error_code.as_deref(),
            "clientMessage": result.message.as_deref(),
            "kernelMessage": result.kernel_message.as_deref(),
            "errorCode": error_code,
            "errorDetails": error_details,
            "outcome": if result.reachable { "success" } else { "failed" },
        }),
    );
}

/// Execute a tool-owned probe job. Tauri is only used to schedule work
/// and publish advisory updates; the job remains recoverable from AppState.
pub(crate) async fn run_probe_job(
    app_handle: AppHandle,
    job: ProbeJobSnapshot,
    budget: Option<OutboundProbeBudget>,
    temporary_runtime: bool,
) {
    match job.kind {
        ProbeJobKind::Outbound => {
            if let Some(budget) = budget {
                run_outbound_probe_job(app_handle, job, budget, temporary_runtime).await;
            }
        }
        ProbeJobKind::ManualPolicy => run_policy_probe_job(app_handle, job).await,
        ProbeJobKind::ScheduledPolicyObservation => {}
    }
}

async fn run_outbound_probe_job(
    app_handle: AppHandle,
    job: ProbeJobSnapshot,
    budget: OutboundProbeBudget,
    _temporary_runtime: bool,
) {
    let state = app_handle.state::<AppState>();
    let Some(mut cancelled) = state.probe_runtime().cancellation(job.id) else {
        return;
    };
    let started = Instant::now();
    #[cfg(target_os = "android")]
    // Never upgrade a saved-config offline job to an unverified live dispatch.
    let session = if !_temporary_runtime {
        None
    } else {
        match crate::mobile_host::android_vpn::start_probe_session(
            state.inner(),
            job.id,
            &job.target_tags,
            cancelled.clone(),
        )
        .await
        {
            Ok(session) => session,
            Err(error) => {
                if let Some(update) = state.fail_client_probe_start(job.id) {
                    crate::services::file_logger::line(&format!(
                        "outbound probe job {}: startup failed: {}",
                        job.id.0, error.code
                    ));
                    persist_client_probe_results_blocking(app_handle.clone()).await;
                    let _ = app_handle.emit(PROBE_JOB_UPDATED_EVENT, update);
                }
                return;
            }
        }
    };
    #[cfg(target_os = "android")]
    let instance = session.as_ref().map(|lease| lease.instance().to_owned());
    #[cfg(not(target_os = "android"))]
    let instance: Option<String> = None;
    let ready_deadline = tokio::time::Instant::now()
        + Duration::from_millis(
            budget.ready_timeout_ms.min(
                job.deadline_at_unix_ms
                    .saturating_sub(common::now_unix_ms()),
            ),
        );
    let ready_after_ms = started.elapsed().as_millis() as u64;
    let mut targets = job.target_tags.iter().cloned();
    let mut tasks = tokio::task::JoinSet::new();
    let mut next_ui_flush = tokio::time::Instant::now() + PROBE_PROGRESS_INTERVAL;
    let mut next_persist_flush = tokio::time::Instant::now() + PROBE_PERSIST_INTERVAL;
    let mut ui_dirty = false;
    let mut persist_dirty = false;
    loop {
        while tasks.len() < budget.concurrency
            && !*cancelled.borrow()
            && tokio::time::Instant::now() < ready_deadline
        {
            let Some(target_tag) = targets.next() else {
                break;
            };
            let (app, job_id, instance) = (app_handle.clone(), job.id, instance.clone());
            let url = budget.url.clone();
            let core_timeout_ms = budget.core_timeout_ms;
            #[cfg(target_os = "android")]
            let concurrency = budget.concurrency;
            tasks.spawn(async move {
                let state = app.state::<AppState>();
                #[cfg(target_os = "android")]
                let _lease = state
                    .probe_runtime()
                    .acquire_limited(job_id, &target_tag, concurrency)
                    .await?;
                #[cfg(not(target_os = "android"))]
                let _lease = state.probe_runtime().acquire(job_id, &target_tag).await?;
                if state.client_probe_job_state(job_id) != Some(ProbeJobState::Running)
                    || tokio::time::Instant::now() >= ready_deadline
                {
                    return None;
                }
                let result = probe_single_with_transport(
                    state.inner(),
                    job_id,
                    &target_tag,
                    instance,
                    core_timeout_ms,
                    Some(ready_deadline),
                    Some(&url),
                )
                .await;
                Some(ProbeTargetResult {
                    target_tag: result.target_tag,
                    reachable: result.reachable,
                    latency_ms: result.latency_ms,
                    message: result.message,
                    source: ProbeObservationSource::ManualOutbound,
                    observed_at_unix_ms: common::now_unix_ms(),
                    diagnostics: result.diagnostics,
                })
            });
        }
        if tasks.is_empty() {
            break;
        }
        tokio::select! {
            outcome = next_probe_completion(&mut tasks, &mut cancelled) => match outcome {
                ProbeCompletion::Cancelled => break,
                ProbeCompletion::Joined(Some(Ok(Some(result)))) => {
                    if let Some(update) = state.record_client_probe_result_in_memory(job.id, &job.scope, result) {
                        // Desktop consumes full snapshots from the event stream;
                        // mobile polls a cursor and needs no repeated full clones.
                        ui_dirty = !cfg!(any(target_os = "android", target_os = "ios"));
                        persist_dirty = true;
                        if update.is_terminal() {
                            persist_client_probe_results_blocking(app_handle.clone()).await;
                            ui_dirty = false;
                            persist_dirty = false;
                            if let Some(snapshot) = state.get_client_probe_job(job.id) {
                                let _ = app_handle.emit(PROBE_JOB_UPDATED_EVENT, snapshot);
                            }
                        }
                    }
                }
                ProbeCompletion::Joined(_) => {}
            },
            _ = tokio::time::sleep_until(next_ui_flush), if ui_dirty => {
                ui_dirty = false;
                next_ui_flush = tokio::time::Instant::now() + PROBE_PROGRESS_INTERVAL;
                if let Some(update) = state.get_client_probe_job(job.id).filter(|job| !job.state.is_terminal()) {
                    let _ = app_handle.emit(PROBE_JOB_UPDATED_EVENT, update);
                }
            }
            _ = tokio::time::sleep_until(next_persist_flush), if persist_dirty => {
                persist_dirty = false;
                next_persist_flush = tokio::time::Instant::now() + PROBE_PERSIST_INTERVAL;
                persist_client_probe_results_blocking(app_handle.clone()).await;
            }
            _ = tokio::time::sleep_until(ready_deadline) => {
                expire_job(&app_handle, job.id);
                break;
            }
        }
    }
    if tokio::time::Instant::now() >= ready_deadline
        && state
            .get_client_probe_job(job.id)
            .is_some_and(|current| current.state == ProbeJobState::Running)
    {
        expire_job(&app_handle, job.id);
    }
    #[cfg(target_os = "android")]
    if let Some(lease) = session {
        lease.release().await;
    }
    while tasks.join_next().await.is_some() {}
    if persist_dirty {
        persist_client_probe_results_blocking(app_handle.clone()).await;
    }
    if ui_dirty {
        if let Some(update) = state
            .get_client_probe_job(job.id)
            .filter(|job| !job.state.is_terminal())
        {
            let _ = app_handle.emit(PROBE_JOB_UPDATED_EVENT, update);
        }
    }
    crate::services::file_logger::line(&format!(
        "outbound probe job {}: ready_ms={ready_after_ms} total_ms={}",
        job.id.0,
        started.elapsed().as_millis()
    ));
}

enum ProbeCompletion<T> {
    Cancelled,
    Joined(Option<Result<T, tokio::task::JoinError>>),
}

async fn next_probe_completion<T: 'static>(
    tasks: &mut tokio::task::JoinSet<T>,
    cancelled: &mut tokio::sync::watch::Receiver<bool>,
) -> ProbeCompletion<T> {
    let cancellation = async {
        if *cancelled.borrow() {
            return;
        }
        while cancelled.changed().await.is_ok() {
            if *cancelled.borrow() {
                return;
            }
        }
        // The last worker can close the channel before its join result is consumed.
        if !*cancelled.borrow() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        biased;
        _ = cancellation => ProbeCompletion::Cancelled,
        joined = tasks.join_next() => ProbeCompletion::Joined(joined),
    }
}

async fn run_policy_probe_job(app_handle: AppHandle, job: ProbeJobSnapshot) {
    for policy_tag in job.target_tags.clone() {
        let state = app_handle.state::<AppState>();
        let Some(_lease) = state.probe_runtime().acquire(job.id, &policy_tag).await else {
            continue;
        };
        if state
            .get_client_probe_job(job.id)
            .is_none_or(|current| current.state != ProbeJobState::Running)
        {
            return;
        }
        if common::now_unix_ms() >= job.deadline_at_unix_ms {
            expire_job(&app_handle, job.id);
            return;
        }
        let options = match default_ipc_options(state.inner()) {
            Ok(options) => options,
            Err(error) => {
                record_policy_job_failure(&app_handle, &job, policy_tag, error.message);
                continue;
            }
        };
        let requested_operation_id = format!("gui-manual-policy-{}", job.id.0);
        state
            .probe_runtime()
            .remember(job.id, &policy_tag, requested_operation_id.clone());
        let operation_scope = format!("job:{}:policy", job.id.0);
        let command = crate::services::native_operation::execute_async(
            state.inner(),
            "kernel.probe",
            &operation_scope,
            std::time::Duration::from_millis(
                job.deadline_at_unix_ms
                    .saturating_sub(common::now_unix_ms())
                    .max(1),
            )
            .min(std::time::Duration::from_secs(60)),
            async {
                dispatch_probe(state.inner(), job.id, &policy_tag)?;
                commands::probe_policy_with_operation_id(
                    policy_tag.clone(),
                    Some(requested_operation_id),
                    options,
                )
                .await
            },
        )
        .await;
        let rejection = match command {
            Err(error) => Some(error.message),
            Ok(response) if !commands::policy_probe_command_accepted(&response) => {
                Some("kernel rejected the policy probe request".to_string())
            }
            Ok(response) => {
                if let Some(operation_id) = commands::policy_probe_operation_id(&response) {
                    state
                        .probe_runtime()
                        .acknowledge(job.id, &policy_tag, operation_id.to_owned());
                }
                None
            }
        };
        if let Some(message) = rejection {
            state.probe_runtime().forget(job.id, &policy_tag);
            record_policy_job_failure(&app_handle, &job, policy_tag, message);
        } else {
            wait_for_policy_target(&app_handle, &job, &policy_tag).await;
        }
    }
}

async fn wait_for_policy_target(app_handle: &AppHandle, job: &ProbeJobSnapshot, target: &str) {
    loop {
        let state = app_handle.state::<AppState>();
        if state.probe_runtime().expected(job.id, target).is_none()
            || common::now_unix_ms() >= job.deadline_at_unix_ms
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn record_policy_job_failure(
    app_handle: &AppHandle,
    job: &ProbeJobSnapshot,
    policy_tag: String,
    message: String,
) {
    let state = app_handle.state::<AppState>();
    let update = state.record_client_probe_result(
        job.id,
        &job.scope,
        ProbeTargetResult {
            target_tag: policy_tag,
            reachable: false,
            latency_ms: None,
            message: Some(message),
            source: ProbeObservationSource::ManualPolicy,
            observed_at_unix_ms: common::now_unix_ms(),
            diagnostics: Default::default(),
        },
    );
    if let Some(update) = update {
        let _ = app_handle.emit(PROBE_JOB_UPDATED_EVENT, update);
    }
}

fn policy_completion_matches_job(
    state: &AppState,
    event: &GuiPolicyProbeCompletedEvent,
    job: &ProbeJobSnapshot,
) -> bool {
    if crate::kernel::zero::events::policy_probe_is_automatic(event.trigger.as_deref()) {
        return false;
    }
    if event
        .trigger
        .as_deref()
        .is_some_and(|trigger| !trigger.eq_ignore_ascii_case("manual"))
    {
        return false;
    }
    let Some(expected) = state.probe_runtime().expected(job.id, &event.policy_tag) else {
        return false; // A queued or already retired request cannot consume a completion.
    };
    if let Some(actual) = event.operation_id.as_deref() {
        return expected == actual;
    }
    policy_completion_is_fresh(event, job)
}

fn policy_completion_is_fresh(
    event: &GuiPolicyProbeCompletedEvent,
    job: &ProbeJobSnapshot,
) -> bool {
    if let Some(completed) = event.completed_at_unix_ms {
        return completed >= job.started_at_unix_ms;
    }
    if let Some(checked) = event
        .members
        .iter()
        .filter_map(|member| member.last_checked_unix_ms)
        .max()
    {
        return checked >= job.started_at_unix_ms;
    }
    event
        .started_at_unix_ms
        .is_none_or(|started| started >= job.started_at_unix_ms)
}

pub fn spawn_probe_timeout(app_handle: AppHandle, job: &ProbeJobSnapshot) {
    let wait_ms = job
        .deadline_at_unix_ms
        .saturating_sub(common::now_unix_ms());
    let job_id = job.id;
    let Some(mut cancelled) = app_handle
        .state::<AppState>()
        .probe_runtime()
        .cancellation(job_id)
    else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        if *cancelled.borrow() {
            return;
        }
        tokio::select! {
            changed = cancelled.changed() => {
                if changed.is_ok() { return; }
                // A worker panic can retire its lease before recording a result.
                // Keep the deadline as a final guard for an unfinished ledger.
                if app_handle.state::<AppState>().get_client_probe_job(job_id)
                    .is_none_or(|job| job.state.is_terminal()) { return; }
                let remaining = app_handle.state::<AppState>().get_client_probe_job(job_id)
                    .map(|job| job.deadline_at_unix_ms.saturating_sub(common::now_unix_ms())).unwrap_or(0);
                tokio::time::sleep(std::time::Duration::from_millis(remaining)).await;
            },
            _=tokio::time::sleep(std::time::Duration::from_millis(wait_ms))=>{},
        }
        expire_job(&app_handle, job_id);
    });
}

fn expire_job(app: &AppHandle, job_id: ProbeJobId) {
    if let Some(update) = app.state::<AppState>().timeout_client_probe(job_id) {
        if update.state == ProbeJobState::TimedOut {
            let _ = app.emit(PROBE_JOB_UPDATED_EVENT, update);
        }
    }
}

fn default_ipc_options(
    state: &AppState,
) -> Result<Option<crate::models::core::CoreIpcOptions>, AppError> {
    let config = state.get_app_config()?.core;
    Ok(Some(core_config::ipc_options_from_app_config(&config)))
}

#[cfg(test)]
#[path = "manual_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "ipc_tests.rs"]
mod ipc_tests;

pub(super) fn complete_policy_jobs(app_handle: &AppHandle, event: &GuiPolicyProbeCompletedEvent) {
    let state = app_handle.state::<AppState>();
    let current_scope = state.client_core_snapshot().scope;
    let (reachable, latency_ms, failed) = policy_probe_summary(event);
    let message =
        (failed > 0).then(|| format!("{failed}/{} policy members failed", event.members.len()));
    let observed_at_unix_ms = event
        .completed_at_unix_ms
        .unwrap_or_else(common::now_unix_ms);
    let matching_jobs: Vec<_> = state
        .list_client_probe_jobs(None)
        .into_iter()
        .filter(|job| {
            job.kind == ProbeJobKind::ManualPolicy
                && (job.scope == current_scope
                    || (job.scope.core_instance_id == current_scope.core_instance_id
                        && event.operation_id.as_deref().is_some_and(|actual| {
                            state
                                .probe_runtime()
                                .expected(job.id, &event.policy_tag)
                                .as_deref()
                                == Some(actual)
                        })))
                && job.target_tags.contains(&event.policy_tag)
                && policy_completion_matches_job(state.inner(), event, job)
        })
        .collect();

    for job in matching_jobs {
        state.probe_runtime().forget(job.id, &event.policy_tag);
        if job.state.is_terminal() {
            continue;
        }
        let update = state.record_client_probe_result(
            job.id,
            &job.scope,
            ProbeTargetResult {
                target_tag: event.policy_tag.clone(),
                reachable,
                latency_ms,
                message: message.clone(),
                source: ProbeObservationSource::ManualPolicy,
                observed_at_unix_ms,
                diagnostics: Default::default(),
            },
        );
        if let Some(update) = update {
            let _ = app_handle.emit(PROBE_JOB_UPDATED_EVENT, update);
        }
        state.probe_runtime().forget(job.id, &event.policy_tag);
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    #[test]
    fn actual_invalid_probe_path_records_processing_and_request_failure_without_remote_claim() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.jsonl");
        crate::services::log_store::with_test_path(&path, || {
            let state = AppState::default();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let result = runtime.block_on(probe_single(&state, ProbeJobId(1), "   "));
            assert!(!result.reachable);
            assert_eq!(
                result.client_error_code.as_deref(),
                Some("invalid_argument")
            );
            let entries = crate::services::log_store::load_recent_from_path(&path, 10).unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(
                entries[0].diagnostic_event.unwrap().public_message(),
                "已收到节点测速请求"
            );
            assert_eq!(
                entries[0].diagnostic_event,
                Some(HostEvent::NodeProbe(ProbeEvent::Requested))
            );
            assert_eq!(
                entries[1].diagnostic_event,
                Some(HostEvent::NodeProbe(ProbeEvent::RequestFailed))
            );
            assert_ne!(
                entries[1].diagnostic_event,
                Some(HostEvent::NodeProbe(ProbeEvent::Unreachable))
            );
        });
    }

    #[test]
    fn probe_115_nodes_bounded_quick_checks_and_write_transactions() {
        let dir = tempfile::tempdir().unwrap();
        crate::services::with_test_data_dir(dir.path(), || {
            let tags: Vec<String> = (0..115).map(|i| format!("node-{i:03}")).collect();
            let outbounds: Vec<serde_json::Value> = tags
                .iter()
                .map(|tag| {
                    serde_json::json!({
                        "tag": tag,
                        "protocol": { "type": "direct" }
                    })
                })
                .collect();
            let mut active_profile = crate::models::proxy_config::ProxyConfig {
                id: "cfg-115".into(),
                name: "115-node test".into(),
                position: 0,
                revision: 1,
                subscription: None,
                rule_sets: Vec::new(),
                endpoint_preferences: Default::default(),
                managed_source: None,
                content: Some(serde_json::json!({
                    "outbounds": outbounds,
                    "route": { "final": { "type": "route", "outbound": "node-000" } }
                })),
                preserve_rules: None,
                dns_preference: Default::default(),
                selections: Default::default(),
                created_at_unix_ms: 1,
                updated_at_unix_ms: 1,
                capabilities: Default::default(),
            };
            let state = AppState::open_in_dir(dir.path()).unwrap();
            state
                .db()
                .upsert_proxy_config(&mut active_profile, None, true)
                .unwrap();
            state.sync_memory_from_db().unwrap();
            let scope = state.client_core_snapshot().scope;
            let created_at = crate::services::common::now_unix_ms();
            let job_update = state
                .start_client_probe(StartProbeRequest {
                    kind: ProbeJobKind::Outbound,
                    target_tags: tags.clone(),
                    timeout_ms: Some(60_000),
                })
                .expect("create 115-node probe job");
            let job_id = job_update.job.id;

            let checkpoint_every_ticks = (PROBE_PERSIST_INTERVAL.as_millis()
                / PROBE_PROGRESS_INTERVAL.as_millis())
            .max(1) as usize;
            let mut persist_dirty = false;
            let mut ticks_since_persist = 0usize;

            for (index, tag) in tags.iter().enumerate() {
                let _ = state.record_client_probe_result_in_memory(
                    job_id,
                    &scope,
                    ProbeTargetResult {
                        target_tag: tag.clone(),
                        reachable: true,
                        latency_ms: Some(25 + (index as u64 % 50)),
                        message: None,
                        source: ProbeObservationSource::ManualOutbound,
                        observed_at_unix_ms: created_at + (index as u64) * 50,
                        diagnostics: Default::default(),
                    },
                );
                persist_dirty = true;
                ticks_since_persist += 1;
                if ticks_since_persist >= checkpoint_every_ticks {
                    state.persist_client_probe_results();
                    persist_dirty = false;
                    ticks_since_persist = 0;
                }
            }
            if persist_dirty {
                state.persist_client_probe_results();
            }

            let counters = crate::services::app_database::test_db_counters_for_dir(dir.path());
            assert!(
                counters.quick_checks <= 2,
                "115-node probe round must run PRAGMA quick_check <= 2 times, ran {}",
                counters.quick_checks
            );
            assert!(
                counters.write_transactions <= 8,
                "115-node probe round must run DB write transactions <= 8 times, ran {}",
                counters.write_transactions
            );
            assert!(
                counters.write_transactions >= 1,
                "115-node probe round must persist final state at least once"
            );
        });
    }
}
