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
    // Fallback authority for an older installation without a proxy marker:
    // only a live owned child with a recorded private control endpoint qualifies.
    let has_owned_child = {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        let alive = process
            .child
            .as_mut()
            .is_some_and(|child| child.try_wait().is_ok_and(|exit| exit.is_none()));
        alive && process.endpoint.is_some()
    };
    let owned_listener = if has_owned_child {
        state.get_app_config().ok().map(|cfg| {
            (
                cfg.system_proxy.local_proxy.host,
                cfg.system_proxy.local_proxy.port,
            )
        })
    } else {
        None
    };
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
    // Cancel the old watchdog even when the child already exited or is in backoff.
    state.next_core_process_monitor_generation();
    // A failed DNS restore must not prevent proxy cleanup or owned-child
    // termination. Return the cleanup error only after the child is reaped.
    let capture_result =
        super::cleanup::release_capture(cleanup_system_proxy, crate::capture::dns::release, || {
            system_proxy_guard::clear_on_exit(owned_listener)
        });
    let (child, stderr_handle, exit_cleanup, owned_kernel, owned_endpoint) = {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        let exit_cleanup = refresh_locked_status(&mut process, state)?;
        if process.child.is_some() {
            // Mark the stop intent before releasing the child handle.
            // The watchdog polls `child.is_none()` once per second; without
            // this early marker it can see "no child + no Stopped reason"
            // in the small window before we finish kill/wait bookkeeping and
            // misclassify a user-initiated stop/restart as a crash.
            process.status.exit_reason = Some(CoreProcessExitReason::Stopped);
            process.status.last_error = None;
        }
        let owned_kernel = process.status.kernel.clone();
        let owned_endpoint = process.endpoint.clone();
        // Retire only the endpoint recorded when this owned child became ready.
        if let Some(endpoint) = process.endpoint.as_ref() {
            if state
                .kernel_registry()
                .resolve(&owned_kernel)
                .is_ok_and(|adapter| {
                    adapter.descriptor().control_transport
                        == crate::kernel::KernelControlTransport::LocalIpc
                })
            {
                crate::kernel::connection::reset_endpoint(endpoint);
            }
        }
        process.status.exit_reason = Some(CoreProcessExitReason::Stopped);
        (
            process.child.take(),
            process.stderr_handle.take(),
            exit_cleanup,
            owned_kernel,
            owned_endpoint,
        )
    };
    if let Some(cleanup) = exit_cleanup {
        cleanup.run(state);
    }

    let Some(mut child) = child else {
        // The GUI only controls children it owns. An independently launched
        // kernel process is deliberately outside this lifecycle.
        capture_result?;
        let status = refresh_status(state);
        return status;
    };

    let pid = child.id();
    let graceful_requested = state
        .kernel_registry()
        .resolve(&owned_kernel)
        .ok()
        .is_some_and(|adapter| {
            let opts = crate::models::core::CoreIpcOptions {
                socket: owned_endpoint.as_ref().map(|e| e.path.clone()),
                timeout_ms: Some(2_000),
            };
            tauri::async_runtime::block_on(adapter.request_graceful_stop(pid, opts))
                .unwrap_or(false)
        });
    let wait_result =
        stop_owned_child_with_hint(&mut child, Duration::from_secs(5), graceful_requested);

    let mut process = lock(state.runtime_host().process(), "core_process")?;
    match wait_result {
        Ok(status) => {
            // Detach stderr reader instead of blocking indefinitely if a
            // grandchild inherited the pipe handle.
            drop(stderr_handle);
            process.endpoint = None;
            process.status.state = CoreProcessState::Exited;
            process.status.pid = None;
            process.status.exit_code = status.code();
            process.status.exit_reason = Some(CoreProcessExitReason::Stopped);
            process.status.exited_at_unix_ms = Some(crate::services::common::now_unix_ms());
            process.status.last_error = None;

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
            capture_result?;
            Ok(status)
        }
        Err(error) => {
            let mut message = format!("failed to stop core process: {error}");
            if let Err(cleanup) = capture_result {
                message.push_str(&format!("; {}", cleanup.message));
            }
            process.child = Some(child);
            process.stderr_handle = stderr_handle;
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

/// Ask the managed child to stop gracefully (via stdin parent-lifetime EOF
/// or adapter graceful-stop hook), then fall back to terminating this exact
/// child if graceful cleanup does not finish in time.
pub(super) fn stop_owned_child(
    child: &mut std::process::Child,
    graceful_timeout: Duration,
) -> std::io::Result<std::process::ExitStatus> {
    stop_owned_child_with_hint(child, graceful_timeout, false)
}

fn stop_owned_child_with_hint(
    child: &mut std::process::Child,
    graceful_timeout: Duration,
    graceful_requested: bool,
) -> std::io::Result<std::process::ExitStatus> {
    let had_stdin = child.stdin.take().is_some();
    if !had_stdin && !graceful_requested {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        child.kill()?;
        return child.wait();
    }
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
