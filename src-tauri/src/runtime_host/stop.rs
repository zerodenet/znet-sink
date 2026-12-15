use crate::errors::{AppError, AppResult};
use crate::models::logs::{HostDiagnosticEvent as HostEvent, ProcessEvent};
use crate::models::{
    core_process::{CoreProcessExitReason, CoreProcessState, CoreProcessStatus},
    logs::LogLevel,
};
use crate::services::{common::lock, logs, system_proxy_guard};
use crate::state::app_state::AppState;
use serde_json::json;
use tauri::{AppHandle, Emitter, State};

use super::status::{refresh_locked_status, refresh_status};
use std::time::{Duration, Instant};

pub fn stop(app_handle: AppHandle, state: State<'_, AppState>) -> AppResult<CoreProcessStatus> {
    state.runtime_host().run("stop", false, || {
        stop_with_proxy_cleanup(app_handle.clone(), state.clone(), true)
    })
}

/// Stop the managed kernel without changing a GUI-owned system proxy.
///
/// This is only for short internal transitions (restart or in-place kernel
/// replacement) where the same local proxy endpoint will be available again.
pub(crate) fn stop_preserving_system_proxy(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<CoreProcessStatus> {
    state.runtime_host().run("stop_for_restart", false, || {
        stop_with_proxy_cleanup(app_handle.clone(), state.clone(), false)
    })
}

pub(crate) fn stop_managed_child_headless(
    state: &AppState,
    cleanup_system_proxy: bool,
) -> AppResult<CoreProcessStatus> {
    state.runtime_host().run("stop_headless", false, || {
        stop_with_cleanup_inner(None, state, cleanup_system_proxy, None)
    })
}

pub(super) fn stop_with_proxy_cleanup(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    cleanup_system_proxy: bool,
) -> AppResult<CoreProcessStatus> {
    stop_with_cleanup_inner(Some(&app_handle), state.inner(), cleanup_system_proxy, None)
}

pub(super) fn stop_for_exit(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    cleanup_system_proxy: bool,
) -> AppResult<CoreProcessStatus> {
    // On older installations without a proxy marker, only a confirmed live
    // listener can identify our OS setting. A saved port is not ownership.
    let owned_listener = state.runtime_host().running_local_proxy_endpoint();
    stop_with_cleanup_inner(
        Some(&app_handle),
        state.inner(),
        cleanup_system_proxy,
        owned_listener,
    )
}

fn stop_with_cleanup_inner(
    app_handle: Option<&AppHandle>,
    state: &AppState,
    cleanup_system_proxy: bool,
    owned_listener: Option<(String, u16)>,
) -> AppResult<CoreProcessStatus> {
    stop_with_wait(
        app_handle,
        state,
        cleanup_system_proxy,
        owned_listener,
        stop_owned_child,
    )
}

pub(super) fn stop_with_wait(
    app_handle: Option<&AppHandle>,
    state: &AppState,
    cleanup_system_proxy: bool,
    owned_listener: Option<(String, u16)>,
    wait: impl FnOnce(&mut std::process::Child, Duration) -> std::io::Result<std::process::ExitStatus>,
) -> AppResult<CoreProcessStatus> {
    // Cancel the old watchdog even when the child already exited or is in backoff.
    let generation = state.next_core_process_monitor_generation();
    // A failed DNS restore must not prevent proxy cleanup or owned-child
    // termination. Return the cleanup error only after the child is reaped.
    let capture_result =
        super::cleanup::release_capture(cleanup_system_proxy, crate::capture::dns::release, || {
            system_proxy_guard::clear_on_exit(owned_listener)
        });
    let (child, stderr_handle, endpoint, dial_gate_to_drain, exit_cleanup) = {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        process.clean_stop_generation = None;
        // A deliberate proxy-preserving restart is not itself a failure.
        // Only a full successful stop can retire an earlier cleanup failure.
        process.stop_incomplete |= capture_result.is_err();
        let exit_cleanup = refresh_locked_status(&mut process, state)?;
        // A successful try_wait here, or a previous observed wait with no
        // intervening start, allows cleanup retry without inventing an exit.
        let reaped = exit_cleanup.is_some()
            || (process.child.is_none() && process.reaped_generation == generation.checked_sub(1));
        process.reaped_generation = reaped.then_some(generation);
        if process.child.is_some() {
            // Mark the stop intent before releasing the child handle.
            // The watchdog polls `child.is_none()` once per second; without
            // this early marker it can see "no child + no Stopped reason"
            // in the small window before we finish kill/wait bookkeeping and
            // misclassify a user-initiated stop/restart as a crash.
            process.status.exit_reason = Some(CoreProcessExitReason::Stopped);
            process.status.last_error = None;
        }
        // Retire only the endpoint recorded when this owned child became ready.
        // Flip proxy_alive=false and close dial_gate BEFORE dropping the lock and
        // draining active dials, BEFORE stopping the child.
        let dial_gate = process.invalidate_and_take_dial_gate();
        let endpoint = process.endpoint.clone();
        (
            process.child.take(),
            process.stderr_handle.take(),
            endpoint,
            dial_gate,
            exit_cleanup,
        )
    };
    // Drain any in-flight loopback TcpStream::connect BEFORE stopping the child
    // (lock-order invariant: Host::process is NOT held here).
    dial_gate_to_drain.close_and_drain();
    if let Some(endpoint) = endpoint {
        crate::kernel::connection::reset_endpoint(&endpoint);
    }
    if let Some(cleanup) = exit_cleanup {
        cleanup.retire();
    }

    let finish = |status, cleanup: AppResult<()>| {
        cleanup?;
        if cleanup_system_proxy && !state.is_shutting_down() {
            let mut process = lock(state.runtime_host().process(), "core_process")?;
            process.stop_incomplete = false;
            if process.reaped_generation == Some(generation) {
                process.clean_stop_generation = Some(generation);
            }
        }
        Ok(status)
    };

    let Some(mut child) = child else {
        // The GUI only controls children it owns. An independently launched
        // Zero process is deliberately outside this lifecycle.
        return finish(refresh_status(state)?, capture_result);
    };

    let pid = child.id();
    let wait_result = wait(&mut child, Duration::from_secs(5));

    let mut process = lock(state.runtime_host().process(), "core_process")?;
    match wait_result {
        Ok(status) => {
            // Detach stderr reader instead of blocking indefinitely if a
            // grandchild inherited the pipe handle.
            drop(stderr_handle);
            process.endpoint = None;
            process.invalidate_managed_http_proxy();
            process.status.state = CoreProcessState::Exited;
            process.status.pid = None;
            process.status.exit_code = status.code();
            process.status.exit_reason = Some(CoreProcessExitReason::Stopped);
            process.status.exited_at_unix_ms = Some(crate::services::common::now_unix_ms());
            process.status.last_error = None;
            process.reaped_generation = Some(generation);

            let _ = logs::append_host_entry(
                state,
                HostEvent::Process(ProcessEvent::Stopped),
                LogLevel::Info,
                "core process stopped".to_string(),
                Some(json!({ "pid": pid, "exitCode": status.code() })),
            );

            let status = process.status.clone();
            drop(process);
            state.client_core_instance_lost();
            if let Some(app_handle) = app_handle {
                let _ = app_handle.emit(
                    crate::services::probe::CLIENT_CORE_UPDATED_EVENT,
                    state.client_core_snapshot(),
                );
            }
            finish(status, capture_result)
        }
        Err(error) => {
            let mut message = format!("failed to stop core process: {error}");
            if let Err(cleanup) = capture_result {
                message.push_str(&format!("; {}", cleanup.message));
            }
            process.child = Some(child);
            process.stderr_handle = stderr_handle;
            process.stop_incomplete = true;
            process.status.state = CoreProcessState::Failed;
            process.status.last_error = Some(message.clone());

            let _ = logs::append_host_entry(
                state,
                HostEvent::Process(ProcessEvent::StopFailed),
                LogLevel::Error,
                message.clone(),
                Some(json!({ "pid": pid })),
            );

            Err(AppError::internal(message))
        }
    }
}

/// Ask Zero to stop by closing the parent-lifetime pipe, then fall back to
/// terminating this exact child if graceful cleanup does not finish in time.
pub(super) fn stop_owned_child(
    child: &mut std::process::Child,
    graceful_timeout: Duration,
) -> std::io::Result<std::process::ExitStatus> {
    child.stdin.take();
    let deadline = Instant::now() + graceful_timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            child.kill()?;
            return child.wait();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
