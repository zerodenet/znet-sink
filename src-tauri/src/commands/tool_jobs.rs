use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::errors::{AppError, AppResult};
use crate::kernel::adapter::KernelAdapter;
use crate::kernel::zero::ZeroAdapter;
use crate::models::tool_job::{StartToolJobRequest, ToolJobId, ToolJobKind, ToolJobSnapshot};
use crate::services::{common, core_config};
use crate::state::app_state::AppState;

pub const TOOL_JOB_UPDATED_EVENT: &str = "client-core:tool-job-updated";

#[tauri::command]
pub fn gui_tool_runtime_snapshot(
    state: State<'_, AppState>,
) -> crate::services::tool_jobs::ToolRuntimeSnapshot {
    state.tool_runtime().snapshot()
}

#[tauri::command]
pub fn gui_tool_job_get(
    state: State<'_, AppState>,
    job_id: ToolJobId,
) -> AppResult<ToolJobSnapshot> {
    state
        .tool_runtime()
        .get(job_id)
        .ok_or_else(|| AppError::not_found("tool_job", job_id.0.to_string()))
}

#[tauri::command]
pub fn gui_tool_job_list(
    state: State<'_, AppState>,
    kind: Option<ToolJobKind>,
) -> Vec<ToolJobSnapshot> {
    state.tool_runtime().list(kind)
}

#[tauri::command]
pub fn gui_tool_job_cancel(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    job_id: ToolJobId,
    expected_scope: Option<crate::client_core::ClientScope>,
    expected_client_revision: Option<u64>,
) -> AppResult<ToolJobSnapshot> {
    let job =
        state.cancel_client_tool_job(job_id, expected_scope.as_ref(), expected_client_revision)?;
    checkpoint(state.inner());
    let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, job.clone());
    Ok(job)
}

#[tauri::command]
pub fn gui_tool_job_start(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    request: StartToolJobRequest,
) -> AppResult<ToolJobSnapshot> {
    require_kind_available(request.kind)?;
    let job = state.start_client_tool_job(request)?;
    if let Err(error) = state.tool_runtime().checkpoint(state.capabilities()) {
        state.tool_runtime().discard(job.id);
        return Err(error);
    }
    let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, job.clone());
    tauri::async_runtime::spawn(run(app_handle, job.clone()));
    Ok(job)
}

fn require_kind_available(kind: ToolJobKind) -> AppResult<()> {
    match kind {
        #[cfg(feature = "tool-dns")]
        ToolJobKind::DnsLookup
        | ToolJobKind::DnsCache
        | ToolJobKind::FakeIpLookup
        | ToolJobKind::FakeIpClear => Ok(()),
        #[cfg(feature = "tool-route")]
        ToolJobKind::RouteTrace => Ok(()),
        #[allow(unreachable_patterns)]
        _ => Err(AppError {
            code: "feature_disabled",
            message: "当前产品未编译此诊断工具".to_owned(),
            details: None,
        }),
    }
}

async fn run(app_handle: AppHandle, job: ToolJobSnapshot) {
    let state = app_handle.state::<AppState>();
    let Some(_permit) = state.tool_runtime().acquire(job.id).await else {
        if let Some(update) = state
            .tool_runtime()
            .finish_cancel(job.id, common::now_unix_ms())
        {
            checkpoint(state.inner());
            let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, update);
        }
        return;
    };

    let now = common::now_unix_ms();
    if now >= job.deadline_at_unix_ms {
        if let Some(update) = state.tool_runtime().timeout(job.id, now) {
            checkpoint(state.inner());
            let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, update);
        }
        return;
    }
    let Some(running) = state.tool_runtime().mark_running(job.id, now) else {
        return;
    };
    checkpoint(state.inner());
    let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, running);

    let Some(mut cancellation) = state.tool_runtime().cancellation(job.id) else {
        return;
    };
    let remaining = Duration::from_millis(job.deadline_at_unix_ms.saturating_sub(now));
    let operation_scope = format!("job:{}:{:?}", job.id.0, job.kind);
    let operation = crate::services::native_operation::execute_async(
        state.inner(),
        "diagnostic.tool",
        &operation_scope,
        remaining.min(Duration::from_secs(60)),
        execute(state.inner(), job.kind, job.params.clone()),
    );
    tokio::pin!(operation);
    tokio::select! {
        result = &mut operation => {
            if let Some(update) = state.tool_runtime().complete(job.id, result, common::now_unix_ms()) {
                checkpoint(state.inner());
                let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, update);
            }
        }
        _ = tokio::time::sleep(remaining) => {
            if let Some(update) = state.tool_runtime().timeout(job.id, common::now_unix_ms()) {
                checkpoint(state.inner());
                let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, update);
            }
        }
        changed = cancellation.changed() => {
            if changed.is_ok() {
                // Configuration/core invalidation originates in AppState and
                // has no AppHandle. Publish the already-updated terminal
                // snapshot here before draining the submitted kernel request.
                if let Some(update) = state.tool_runtime().get(job.id) {
                    let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, update);
                }
                // Keep the permit while the submitted request drains. This
                // prevents repeated cancel/start cycles from bypassing the
                // actual kernel concurrency budget.
                let _ = tokio::time::timeout(remaining, &mut operation).await;
            }
            if let Some(update) = state.tool_runtime().finish_cancel(job.id, common::now_unix_ms()) {
                checkpoint(state.inner());
                let _ = app_handle.emit(TOOL_JOB_UPDATED_EVENT, update);
            }
        }
    }
}

fn checkpoint(state: &AppState) {
    if let Err(error) = state.tool_runtime().checkpoint(state.capabilities()) {
        crate::services::file_logger::line(&format!(
            "tool jobs: failed to persist transition: {}",
            error.message
        ));
    }
}

type Operation<'a> = Pin<Box<dyn Future<Output = AppResult<Value>> + Send + 'a>>;

fn execute<'a>(state: &'a AppState, kind: ToolJobKind, params: Value) -> Operation<'a> {
    Box::pin(async move {
        let options = core_config::ipc_options_from_app_config(&state.get_app_config()?.core);
        let adapter = ZeroAdapter::new();
        match kind {
            #[cfg(feature = "tool-dns")]
            ToolJobKind::DnsLookup => {
                adapter
                    .dns_lookup(required_string(&params, "hostname")?, options)
                    .await
            }
            #[cfg(feature = "tool-dns")]
            ToolJobKind::DnsCache => {
                let domain = optional_string(&params, "domain")?;
                let limit = optional_u64(&params, "limit")?.map(|value| value as usize);
                adapter.dns_cache(domain, limit, options).await
            }
            #[cfg(feature = "tool-dns")]
            ToolJobKind::FakeIpLookup => {
                let domain = optional_string(&params, "domain")?;
                let ip = optional_string(&params, "ip")?;
                adapter.fakeip_lookup(domain, ip, options).await
            }
            #[cfg(feature = "tool-dns")]
            ToolJobKind::FakeIpClear => {
                let domain = optional_string(&params, "domain")?;
                let ip = optional_string(&params, "ip")?;
                serde_json::to_value(adapter.clear_fake_ip(domain, ip, options).await?)
                    .map_err(|error| AppError::internal(error.to_string()))
            }
            #[cfg(feature = "tool-route")]
            ToolJobKind::RouteTrace => {
                let port = optional_u64(&params, "port")?
                    .unwrap_or(80)
                    .try_into()
                    .map_err(|_| AppError::invalid_argument("port must be between 0 and 65535"))?;
                let source_port = optional_u64_any(&params, &["sourcePort", "source_port"])?
                    .map(|value| {
                        u16::try_from(value).map_err(|_| {
                            AppError::invalid_argument("sourcePort must be between 0 and 65535")
                        })
                    })
                    .transpose()?;
                let process_uid = optional_u64_any(&params, &["processUid", "process_uid"])?
                    .map(|value| {
                        u32::try_from(value).map_err(|_| {
                            AppError::invalid_argument(
                                "processUid must be a 32-bit unsigned integer",
                            )
                        })
                    })
                    .transpose()?;
                let context = crate::models::gui_core::TraceRouteContext {
                    sni: optional_string(&params, "sni")?,
                    source_ip: optional_string_any(&params, &["sourceIp", "source_ip"])?,
                    source_port,
                    source_mac: optional_string_any(&params, &["sourceMac", "source_mac"])?,
                    app_protocol: optional_string_any(&params, &["appProtocol", "app_protocol"])?,
                    process_name: optional_string_any(&params, &["processName", "process_name"])?,
                    process_path: optional_string_any(&params, &["processPath", "process_path"])?,
                    process_uid,
                    user: optional_string(&params, "user")?,
                    principal: optional_string(&params, "principal")?,
                    resolved_ips: optional_string_list_any(
                        &params,
                        &["resolvedIps", "resolved_ips"],
                    )?,
                };
                adapter
                    .trace_route(
                        required_string(&params, "target")?,
                        port,
                        optional_string(&params, "protocol")?,
                        optional_string_any(&params, &["inboundTag", "inbound_tag"])?,
                        Some(context),
                        options,
                    )
                    .await
            }
            #[allow(unreachable_patterns)]
            _ => Err(AppError::invalid_argument("unsupported tool job kind")),
        }
    })
}

fn required_string(params: &Value, field: &str) -> AppResult<String> {
    optional_string(params, field)?
        .ok_or_else(|| AppError::invalid_argument(format!("{field} must be a non-empty string")))
}

fn optional_string(params: &Value, field: &str) -> AppResult<Option<String>> {
    let Some(value) = params.get(field) else {
        return Ok(None);
    };
    let value = value
        .as_str()
        .ok_or_else(|| AppError::invalid_argument(format!("{field} must be a string")))?
        .trim();
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

fn optional_u64(params: &Value, field: &str) -> AppResult<Option<u64>> {
    params
        .get(field)
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_u64()
                .ok_or_else(|| AppError::invalid_argument(format!("{field} must be an integer")))
        })
        .transpose()
}

fn optional_string_any(params: &Value, fields: &[&str]) -> AppResult<Option<String>> {
    for field in fields {
        if let Some(value) = params.get(*field) {
            if value.is_null() {
                continue;
            }
            let text = value
                .as_str()
                .ok_or_else(|| AppError::invalid_argument(format!("{field} must be a string")))?
                .trim();
            return Ok((!text.is_empty()).then(|| text.to_owned()));
        }
    }
    Ok(None)
}

fn optional_u64_any(params: &Value, fields: &[&str]) -> AppResult<Option<u64>> {
    for field in fields {
        if let Some(value) = params.get(*field) {
            if value.is_null() {
                continue;
            }
            return value
                .as_u64()
                .map(Some)
                .ok_or_else(|| AppError::invalid_argument(format!("{field} must be an integer")));
        }
    }
    Ok(None)
}

fn optional_string_list_any(params: &Value, fields: &[&str]) -> AppResult<Option<Vec<String>>> {
    for field in fields {
        if let Some(value) = params.get(*field) {
            if value.is_null() {
                continue;
            }
            let arr = value.as_array().ok_or_else(|| {
                AppError::invalid_argument(format!("{field} must be an array of strings"))
            })?;
            let mut items = Vec::with_capacity(arr.len());
            for entry in arr {
                let text = entry
                    .as_str()
                    .ok_or_else(|| {
                        AppError::invalid_argument(format!("{field} entries must be strings"))
                    })?
                    .trim();
                if !text.is_empty() {
                    items.push(text.to_owned());
                }
            }
            return Ok((!items.is_empty()).then_some(items));
        }
    }
    Ok(None)
}
