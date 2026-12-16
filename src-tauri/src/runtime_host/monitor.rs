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

use super::spawn::spawn_core_child;

mod health;
mod recovery;
use recovery::CaptureIntent;
use std::time::{Duration, Instant};

/// How often to ping the kernel to detect a hung-but-alive process.
const PING_INTERVAL: Duration = Duration::from_secs(10);
const PING_TIMEOUT: Duration = Duration::from_secs(2);

/// Background watchdog for the kernel child process.
///
/// Polls the child for exit and, when it dies unexpectedly (crash / abnormal
/// exit), restarts it with backoff up to a capped number of attempts. The
/// loop bails out — without restarting — when:
///   - the user explicitly stopped the kernel (`exit_reason == Stopped`),
///   - app shutdown has begun (`AppState::is_shutting_down`),
///   - the crash-restart budget is exhausted.
///
/// A run lasting at least `STABLE_RUN` resets the restart budget, so a
/// kernel that flaps occasionally still recovers, while a genuinely broken
/// kernel eventually gives up instead of looping forever.
pub(super) fn spawn_monitor(
    app_handle: AppHandle,
    snapshot: CoreConfigSnapshot,
    monitor_generation: u64,
) {
    /// How often to poll the child for exit.
    const POLL_INTERVAL: Duration = Duration::from_secs(1);
    /// Cooldown between a crash and the next restart attempt.
    const RESTART_BACKOFF: Duration = Duration::from_secs(3);
    /// Max consecutive crash-restarts before giving up.
    const MAX_RESTARTS: u32 = 5;
    /// A run lasting at least this long counts as "stable" — the next crash
    /// resets the restart budget instead of accumulating toward the cap.
    const STABLE_RUN: Duration = Duration::from_secs(60);
    std::thread::spawn(move || {
        let state = app_handle.state::<AppState>();
        let mut restart_budget: u32 = 0;
        let mut last_started_at = Instant::now();
        let mut last_ping_at = Instant::now();
        let mut ping_failures: u32 = 0;

        'outer: loop {
            // ── Phase 1: monitor the current child until it exits ──
            let (was_stable, capture_intent) = loop {
                std::thread::sleep(POLL_INTERVAL);
                if state.is_shutting_down() {
                    return;
                }
                if state.core_process_monitor_generation() != monitor_generation {
                    return;
                }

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

                if last_ping_at.elapsed() >= PING_INTERVAL {
                    last_ping_at = Instant::now();
                    if let Some((pid, endpoint)) = managed_ipc(state.inner()) {
                        if health::check(
                            state.inner(),
                            pid,
                            &endpoint,
                            PING_TIMEOUT,
                            &mut ping_failures,
                        ) {
                            let _ = logs::append_host_entry(
                                &state,
                                HostEvent::Process(ProcessEvent::Unresponsive),
                                LogLevel::Error,
                                format!(
                                    "kernel unresponsive for {ping_failures} consecutive IPC pings"
                                ),
                                Some(json!({ "pid": pid })),
                            );
                            kill_unresponsive_child(state.inner(), pid);
                        } else if ping_failures == 0 {
                            remember_legacy_tun(state.inner(), &endpoint, PING_TIMEOUT);
                        }
                    }
                }

                let mut process = match lock(state.runtime_host().process(), "core_process") {
                    Ok(p) => p,
                    Err(_) => return,
                };
                // The generation may have changed after the pre-lock check
                // while this monitor was waiting for the process mutex.
                // Re-check under the same lock used by start() before
                // interpreting an empty child slot as an unexpected exit.
                if state.core_process_monitor_generation() != monitor_generation {
                    return;
                }
                let exited_info = match process.child.as_mut() {
                    Some(child) => child.try_wait().ok().flatten(),
                    None => None,
                };
                // Still running → keep polling.
                if exited_info.is_none() && process.child.is_some() {
                    continue;
                }
                // Either the child exited, or stop() took it. A user-
                // initiated stop must NOT trigger a restart.
                if process.child.is_none()
                    && matches!(
                        process.status.exit_reason,
                        Some(CoreProcessExitReason::Stopped)
                    )
                {
                    return;
                }
                let code = exited_info.as_ref().and_then(|es| es.code());
                let was_stable = last_started_at.elapsed() >= STABLE_RUN;
                let reason = if code.is_none() {
                    CoreProcessExitReason::Crashed
                } else {
                    CoreProcessExitReason::Exited
                };
                let reason_str = if code.is_none() { "crashed" } else { "exited" };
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
                let capture_intent = CaptureIntent::suspend(state.inner(), legacy_tun_enabled);
                drop(stderr_handle);

                state.client_core_instance_lost();
                let _ = app_handle.emit(
                    crate::services::probe::CLIENT_CORE_UPDATED_EVENT,
                    state.client_core_snapshot(),
                );

                let msg = format!("core process {} (code={})", reason_str, code.unwrap_or(-1));
                let _ = logs::append_host_entry(
                    &state,
                    HostEvent::Process(if code.is_none() {
                        ProcessEvent::Crashed
                    } else {
                        ProcessEvent::Exited
                    }),
                    LogLevel::Warn,
                    msg.clone(),
                    None,
                );
                let _ = app_handle.emit(
                    "core:process-exited",
                    json!({
                        "reason": reason_str,
                        "code": code,
                        "message": msg,
                    }),
                );
                break (was_stable, capture_intent);
            };

            // ── Phase 2: restart with backoff (handles spawn retries too) ──
            if state.is_shutting_down() {
                return;
            }
            if state.core_process_monitor_generation() != monitor_generation {
                return;
            }
            if was_stable {
                restart_budget = 0;
                eprintln!("[ZNet] watchdog: previous run was stable, reset restart budget");
            }
            loop {
                restart_budget += 1;
                if restart_budget > MAX_RESTARTS {
                    let msg = format!(
                        "core process crashed {} times consecutively; giving up auto-restart",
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
                        json!({ "reason": "gave_up", "code": null, "message": msg }),
                    );
                    return;
                }
                eprintln!(
                    "[ZNet] watchdog: kernel exited, restarting in {:?} (attempt {}/{})",
                    RESTART_BACKOFF, restart_budget, MAX_RESTARTS
                );
                let _ = logs::append_host_entry(
                    &state,
                    HostEvent::Process(ProcessEvent::AutoRestartScheduled),
                    LogLevel::Info,
                    format!(
                        "core process: auto-restart in {:?} (attempt {}/{})",
                        RESTART_BACKOFF, restart_budget, MAX_RESTARTS
                    ),
                    None,
                );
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
                    restart_budget = restart_budget.saturating_sub(1);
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
                let result = crate::services::core_config::prepare_bootstrap(state.inner())
                    .and_then(|_| spawn_core_child(state.inner(), &launch_snapshot, &app_handle));
                operation.finish(&result);
                drop(operation);
                drop(_configuration_operation);
                match result {
                    Ok(instance) => {
                        last_started_at = Instant::now();
                        last_ping_at = last_started_at;
                        ping_failures = 0;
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
                        let _ = app_handle.emit(
                            "core:process-restarted",
                            json!({ "attempt": restart_budget, "pid": instance.pid, "capture": capture }),
                        );
                        crate::services::network_probe::emit_host_network_changed(
                            &app_handle,
                            "core.watchdog_restarted",
                        );
                        continue 'outer; // back to Phase 1 with the new child
                    }
                    Err(error) => {
                        eprintln!(
                            "[ZNet] watchdog: restart spawn failed: {:?}; will retry",
                            error
                        );
                        // spawn_core_child already set status=Failed. Loop:
                        // budget++ and another backed-off retry.
                    }
                }
            }
        }
    });
}

fn kill_unresponsive_child(state: &AppState, pid: u32) {
    if let Ok(mut process) = lock(state.runtime_host().process(), "core_process") {
        if !state.is_shutting_down() {
            if let Some(child) = process.child.as_mut().filter(|child| child.id() == pid) {
                let _ = child.kill();
            }
        }
    }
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
    if let Ok(status) = tauri::async_runtime::block_on(
        crate::kernel::zero::runtime::observe_tun_once(health::options(endpoint, timeout)),
    ) {
        state
            .runtime_host()
            .remember_tun_state(status.enabled && !status.managed_by_config);
    }
}
