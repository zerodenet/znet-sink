use crate::models::logs::{HostDiagnosticEvent as HostEvent, ProcessEvent};
use crate::models::{
    core_config::CoreConfigSnapshot,
    core_process::{CoreProcessExitReason, CoreProcessState},
    logs::LogLevel,
};
use crate::services::{common::lock, logs};
use crate::state::app_state::AppState;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use super::{audit, spawn::spawn_core_child};

mod health;
mod recovery;
use recovery::CaptureIntent;
use std::time::{Duration, Instant};

/// How often to ping the kernel to detect a hung-but-alive process.
const PING_INTERVAL: Duration = Duration::from_secs(10);
const PING_TIMEOUT: Duration = Duration::from_secs(2);

const MAX_RESTARTS: u32 = 5;
const RESTART_BACKOFF: Duration = Duration::from_secs(3);
const STABLE_RUN: Duration = Duration::from_secs(60);

/// Background watchdog for the kernel child process.
///
/// Polls the child for exit and, when it dies unexpectedly (crash / abnormal
/// exit), restarts it with backoff up to a capped number of attempts. The
/// loop bails out — without restarting — when:
///   - the user explicitly stopped the kernel (`exit_reason == Stopped`),
///   - app shutdown has begun (`AppState::is_shutting_down`),
///   - the crash-restart budget is exhausted.
///
/// A successful probe after `STABLE_RUN` resets the restart budget, so a
/// kernel that flaps occasionally still recovers, while a genuinely broken
/// kernel eventually gives up instead of looping forever.
pub(super) fn spawn_monitor(
    app_handle: AppHandle,
    snapshot: CoreConfigSnapshot,
    mut monitor_generation: u64,
) {
    /// How often to poll the child for exit.
    const POLL_INTERVAL: Duration = Duration::from_secs(1);
    std::thread::spawn(move || {
        let state = app_handle.state::<AppState>();
        let mut restart_budget: u32 = 0;
        let mut last_started_at = Instant::now();
        let mut last_ping_at = Instant::now();
        let mut history = health::History::new(last_started_at);
        let mut termination_requested = false;
        let mut awaiting_transfer = false;
        let mut control_confirmed = true;

        'outer: loop {
            // ── Phase 1: monitor the current child until it exits ──
            let (capture_intent, evidence) = loop {
                std::thread::sleep(POLL_INTERVAL);
                if state.is_shutting_down() {
                    return;
                }
                if state.core_process_monitor_generation() != monitor_generation {
                    return;
                }

                // A queued IPC worker or a silent child must not prevent a
                // manual stop/upgrade. Only reads run outside the lifecycle
                // guards. Commit their results against the same generation,
                // child and endpoint after acquiring both guards.
                let checked = if !termination_requested && last_ping_at.elapsed() >= PING_INTERVAL {
                    last_ping_at = Instant::now();
                    managed_ipc(state.inner()).map(|(pid, endpoint)| {
                        health::check(state.inner(), pid, &endpoint, PING_TIMEOUT, &mut history);
                        let transferred = awaiting_transfer
                            && history.responsive()
                            && recovery::transferred(state.inner(), pid, &endpoint);
                        (pid, endpoint, transferred)
                    })
                } else {
                    None
                };

                let Ok(_configuration_operation) = state.proxy_config_operation().try_lock() else {
                    continue;
                };
                let Some(_host_operation) =
                    state.runtime_host().monitor_operation(monitor_generation)
                else {
                    if state.core_process_monitor_generation() != monitor_generation {
                        return;
                    }
                    continue;
                };

                if let Some((pid, endpoint, transferred)) = checked {
                    if !state.is_shutting_down()
                        && state.runtime_host().owned_endpoint()
                            == Some((pid, endpoint.path.clone()))
                    {
                        if let Ok(mut process) = state.runtime_host().process().lock() {
                            process.last_probe = Some(history.summary());
                        }
                        if history.stalled() {
                            termination_requested = kill_unresponsive_child(
                                state.inner(),
                                monitor_generation,
                                pid,
                                &endpoint,
                                &history,
                            );
                        } else if history.responsive() {
                            if last_started_at.elapsed() >= STABLE_RUN {
                                restart_budget = 0;
                            }
                            remember_legacy_tun(state.inner(), &endpoint, PING_TIMEOUT);
                            if transferred && !state.is_shutting_down() {
                                awaiting_transfer = false;
                                let _ = logs::append_host_entry(
                                    &state,
                                    HostEvent::Process(ProcessEvent::HealthProbe),
                                    LogLevel::Info,
                                    "kernel recovery confirmed".into(),
                                    Some(
                                        json!({"generation":monitor_generation,"pid":pid,"captureConfirmed":true,"transferConfirmed":true}),
                                    ),
                                );
                                control_confirmed = true;
                                emit_health(&app_handle, monitor_generation, "recovered");
                            }
                        }
                        if control_confirmed != history.responsive() {
                            control_confirmed = history.responsive();
                            emit_health(
                                &app_handle,
                                monitor_generation,
                                if control_confirmed {
                                    "responsive"
                                } else {
                                    "unconfirmed"
                                },
                            );
                        }
                    }
                }

                let mut process = match lock(state.runtime_host().process(), "core_process") {
                    Ok(p) => p,
                    Err(_) => return,
                };
                // The generation may have changed after the pre-lock check
                // while this monitor was waiting for the process mutex.
                // Recheck under the same lock used by start().
                if state.core_process_monitor_generation() != monitor_generation
                    || state.is_shutting_down()
                {
                    return;
                }
                // Neither an empty slot nor a failed wait is an exit receipt.
                let Some(child) = process.child.as_mut() else {
                    return;
                };
                let pid = child.id();
                let exit = match child.try_wait() {
                    Ok(Some(status)) => status,
                    Ok(None) => continue,
                    Err(_) => {
                        state
                            .runtime_host()
                            .record_error("managed child wait failed; status unknown");
                        continue;
                    }
                };
                let code = exit.code();
                let evidence = exit_evidence(
                    monitor_generation,
                    pid,
                    exit,
                    termination_requested,
                    &history,
                );
                let reason = if !exit.success() {
                    CoreProcessExitReason::Crashed
                } else {
                    CoreProcessExitReason::Exited
                };
                let reason_str = if termination_requested {
                    "watchdog"
                } else if !exit.success() {
                    "crashed"
                } else {
                    "exited"
                };
                process.status.exit_code = code;
                process.status.state = CoreProcessState::Exited;
                process.status.exit_reason = Some(reason);
                process.status.exited_at_unix_ms = Some(crate::services::common::now_unix_ms());
                process.child = None;
                process.status.pid = None;
                if let Some(endpoint) = process.endpoint.take() {
                    if state.active_kernel_descriptor().is_ok_and(|d| {
                        d.control_transport == crate::kernel::KernelControlTransport::LocalIpc
                    }) {
                        crate::kernel::connection::reset_endpoint(&endpoint);
                    }
                }
                let stderr_handle = process.stderr_handle.take();
                let legacy_tun_enabled = process.legacy_tun_enabled;
                drop(process);
                let msg = format!("core process {reason_str} ({exit})");
                let _ = logs::append_host_entry(
                    &state,
                    HostEvent::Process(if termination_requested {
                        ProcessEvent::Unresponsive
                    } else if !exit.success() {
                        ProcessEvent::Crashed
                    } else {
                        ProcessEvent::Exited
                    }),
                    LogLevel::Warn,
                    msg.clone(),
                    Some(evidence.clone()),
                );
                let capture_intent = CaptureIntent::suspend(state.inner(), legacy_tun_enabled);
                drop(stderr_handle);

                state.client_core_instance_lost();
                let _ = app_handle.emit(
                    crate::services::probe::CLIENT_CORE_UPDATED_EVENT,
                    state.client_core_snapshot(),
                );

                let _ = app_handle.emit(
                    "core:process-exited",
                    json!({
                        "reason": reason_str, "generation": monitor_generation, "pid":pid,
                        "code": code,
                        "message": msg,
                    }),
                );
                break (capture_intent, evidence);
            };

            // ── Phase 2: restart with backoff (handles spawn retries too) ──
            if state.is_shutting_down() {
                return;
            }
            if state.core_process_monitor_generation() != monitor_generation {
                return;
            }
            loop {
                let Some(attempt) = next_attempt(restart_budget) else {
                    let msg = format!(
                        "core process recovery exhausted after {} restart attempts",
                        MAX_RESTARTS
                    );
                    let _ = logs::append_host_entry(
                        &state,
                        HostEvent::Process(ProcessEvent::AutoRestartExhausted),
                        LogLevel::Error,
                        msg.clone(),
                        None,
                    );
                    state.runtime_host().record_error(msg.clone());
                    let _ = app_handle.emit(
                        "core:process-exited",
                        json!({ "reason": "gave_up", "generation":monitor_generation, "code": null, "message": msg }),
                    );
                    return;
                };
                let plan = json!({"trigger":"watchdog","previous":evidence,"attempt":attempt,
                    "maxAttempts":MAX_RESTARTS,"backoffMs":RESTART_BACKOFF.as_millis()});
                let _ = logs::append_host_entry(
                    &state,
                    HostEvent::Process(ProcessEvent::AutoRestartScheduled),
                    LogLevel::Info,
                    "kernel restart backoff".into(),
                    Some(plan.clone()),
                );
                emit_health(&app_handle, monitor_generation, "reconnecting");
                std::thread::sleep(RESTART_BACKOFF);
                if state.is_shutting_down() {
                    return;
                }
                if state.core_process_monitor_generation() != monitor_generation {
                    return;
                }
                let _configuration_operation = state.proxy_config_operation().blocking_lock();
                if state.is_shutting_down()
                    || state.core_process_monitor_generation() != monitor_generation
                {
                    return;
                }
                let Some(mut operation) =
                    state.runtime_host().monitor_operation(monitor_generation)
                else {
                    if !state.runtime_host().snapshot().desired_running {
                        return;
                    }
                    continue;
                };
                let launch_snapshot =
                    crate::services::core_config::snapshot_for_state(state.inner())
                        .unwrap_or_else(|_| snapshot.clone());
                if crate::kernel::normalize_kernel_id(&launch_snapshot.kernel)
                    != crate::kernel::normalize_kernel_id(&snapshot.kernel)
                {
                    let status = state.runtime_host().process_status();
                    operation.finish(&status);
                    return;
                }
                let Some(next) = recovery::begin_attempt(&state, monitor_generation, &plan) else {
                    return;
                };
                restart_budget = attempt;
                monitor_generation = next;
                let result = crate::services::core_config::prepare_bootstrap(state.inner())
                    .and_then(|_| spawn_core_child(state.inner(), &launch_snapshot, &app_handle));
                operation.finish(&result);
                drop(operation);
                drop(_configuration_operation);
                match result {
                    Ok(instance) => {
                        last_started_at = Instant::now();
                        last_ping_at = last_started_at;
                        history = health::History::new(last_started_at);
                        termination_requested = false;
                        control_confirmed = true;
                        let capture =
                            capture_intent.restore(state.inner(), monitor_generation, &instance);
                        if state.core_process_monitor_generation() != monitor_generation
                            || state.is_shutting_down()
                        {
                            return;
                        }
                        if !recovery::is_current(state.inner(), &instance) {
                            continue 'outer;
                        }
                        awaiting_transfer = capture.confirmed();
                        let _ = logs::append_host_entry(
                            &state,
                            HostEvent::Process(ProcessEvent::HealthProbe),
                            LogLevel::Info,
                            "replacement ready; transfer unconfirmed".into(),
                            Some(
                                json!({"generation":monitor_generation,"pid":instance.pid,"attempt":restart_budget,
                                "captureConfirmed":awaiting_transfer,"transferConfirmed":false}),
                            ),
                        );
                        let _ = app_handle.emit(
                            "core:process-restarted",
                            json!({ "generation":monitor_generation, "attempt": restart_budget, "pid": instance.pid, "capture": capture }),
                        );
                        crate::services::network_probe::emit_host_network_changed(
                            &app_handle,
                            "core.watchdog_restarted",
                        );
                        continue 'outer; // back to Phase 1 with the new child
                    }
                    Err(error) => {
                        let _ = logs::append_host_entry(
                            &state,
                            HostEvent::Process(ProcessEvent::SpawnFailed),
                            LogLevel::Warn,
                            "kernel restart failed".into(),
                            Some(
                                json!({"generation":monitor_generation,"attempt":restart_budget,"code":error.code}),
                            ),
                        );
                        // spawn_core_child already set status=Failed. Loop:
                        // budget++ and another backed-off retry.
                    }
                }
            }
        }
    });
}

fn next_attempt(used: u32) -> Option<u32> {
    (used < MAX_RESTARTS).then(|| used + 1)
}

fn emit_health(app: &AppHandle, generation: u64, phase: &str) {
    let _ = app.emit(
        "core:process-health",
        json!({"generation":generation,"phase":phase}),
    );
}

fn exit_evidence(
    generation: u64,
    pid: u32,
    exit: std::process::ExitStatus,
    requested: bool,
    history: &health::History,
) -> serde_json::Value {
    let trigger = if requested {
        "watchdog"
    } else if exit.code().is_some() {
        "self_exit"
    } else {
        "unknown"
    };
    json!({"generation":generation,"pid":pid,"trigger":trigger,"exit":audit::exit(exit),"progress":history.summary()})
}

fn kill_unresponsive_child(
    state: &AppState,
    generation: u64,
    pid: u32,
    endpoint: &crate::models::core::CoreEndpoint,
    history: &health::History,
) -> bool {
    let Ok(mut process) = lock(state.runtime_host().process(), "core_process") else {
        return false;
    };
    let current = || {
        !state.is_shutting_down()
            && state.core_process_monitor_generation() == generation
            && state.runtime_host().snapshot().desired_running
    };
    if !history.stalled()
        || !current()
        || history.fresh_sample(state).is_some()
        || process
            .endpoint
            .as_ref()
            .is_none_or(|owned| owned.path != endpoint.path)
        || process.status.exit_reason == Some(CoreProcessExitReason::Stopped)
    {
        return false;
    }
    let Some(child) = process.child.as_mut().filter(|child| child.id() == pid) else {
        return false;
    };
    if !matches!(child.try_wait(), Ok(None)) {
        return false;
    }
    if audit::decision(
        state,
        "terminate",
        json!({"trigger":"watchdog","generation":generation,
        "pid":pid,"exitCode":null,"reason":"no_progress","progress":history.summary()}),
    )
    .is_err()
    {
        return false;
    }
    if !current() || history.fresh_sample(state).is_some() || !matches!(child.try_wait(), Ok(None))
    {
        return false;
    }
    if child.kill().is_err() {
        state
            .runtime_host()
            .record_error("managed child termination failed");
        return false;
    }
    true
}

fn managed_ipc(state: &AppState) -> Option<(u32, crate::models::core::CoreEndpoint)> {
    let mut process = state.runtime_host().process().lock().ok()?;
    let child = process.child.as_mut()?;
    if child.try_wait().ok()?.is_some() {
        return None;
    }
    Some((child.id(), process.endpoint.clone()?))
}

fn remember_legacy_tun(
    state: &AppState,
    endpoint: &crate::models::core::CoreEndpoint,
    timeout: Duration,
) {
    if !state
        .active_kernel_descriptor()
        .is_ok_and(|d| d.capabilities.tun_management && d.capabilities.raw_ipc)
    {
        return;
    }
    if !state
        .get_app_config()
        .is_ok_and(|config| !config.system_proxy.tun.enabled)
    {
        return;
    }
    if let Ok(Ok(status)) = tauri::async_runtime::block_on(async {
        tokio::time::timeout(
            timeout,
            crate::kernel::zero::runtime::observe_tun_once(health::options(endpoint, timeout)),
        )
        .await
    }) {
        state
            .runtime_host()
            .remember_tun_state(status.enabled && !status.managed_by_config);
    }
}
