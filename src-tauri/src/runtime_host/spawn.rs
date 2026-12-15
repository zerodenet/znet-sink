use crate::errors::{AppError, AppResult};
use crate::models::logs::{HostDiagnosticEvent as HostEvent, ProcessEvent};
use crate::models::{
    core_config::CoreConfigSnapshot,
    core_process::{CoreProcessExitReason, CoreProcessState, CoreProcessStatus},
    logs::{LogLevel, LogSource},
};
use crate::services::{common, common::lock, logs};
use crate::state::app_state::AppState;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use super::{logging::parse_kernel_log_line, readiness};
use crate::services::common::strip_ansi;
use std::io::{BufRead, BufReader};
use std::process::Stdio;

/// Spawn the kernel child process, wire up its stderr pump, and record the
/// running status. Shared between the initial [`start`] and the watchdog's
/// crash-restart path so neither duplicates the other's bookkeeping.
///
/// Does NOT spawn the watchdog monitor — [`start`] does that exactly once,
/// and the monitor reuses this function to restart without spawning another
/// monitor (which would otherwise multiply on every crash).
pub(super) fn spawn_core_child(
    state: &AppState,
    snapshot: &CoreConfigSnapshot,
    app_handle: &AppHandle,
) -> AppResult<CoreProcessStatus> {
    crate::configuration::runtime_apply::admitted_runtime(state)?;
    let executable_path = snapshot.executable_path.as_deref().unwrap_or_default();

    if let Err(error) = crate::services::kernel_manager::transaction::ensure_no_interrupted_upgrade(
        &crate::services::data_dir()?.join("kernel-rollback"),
    ) {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        process.status.state = CoreProcessState::Failed;
        process.status.last_error = Some(error.message.clone());
        process.status.exited_at_unix_ms = Some(common::now_unix_ms());
        return Err(error);
    }

    let _ = logs::append_host_entry(
        state,
        HostEvent::Process(ProcessEvent::Spawning),
        LogLevel::Info,
        format!(
            "core process: spawning {} with args {:?}",
            executable_path, snapshot.launch_args
        ),
        None,
    );

    let mut command = crate::services::kernel_command::command(executable_path);
    command.args(&snapshot.launch_args);
    if let Some(working_dir) = snapshot.working_dir.as_deref() {
        command.current_dir(working_dir);
    }
    // Keep the write end in `Child::stdin` for the entire managed lifetime.
    // If the GUI exits normally, crashes, or is force-killed, every desktop
    // OS closes this inherited pipe and Zero observes EOF.
    command.stdin(Stdio::piped());
    command.stdout(Stdio::null());
    command.stderr(Stdio::piped());

    // Watchdog replacement can reuse the monitor generation. Never transfer
    // the previous child's wait result to a new (even half-started) child.
    {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        process.reaped_generation = None;
        process.clean_stop_generation = None;
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let message = format!("failed to spawn core process: {error}");
            let mut process = lock(state.runtime_host().process(), "core_process")?;
            process.status.state = CoreProcessState::Failed;
            process.status.last_error = Some(message.clone());
            process.status.exited_at_unix_ms = Some(crate::services::common::now_unix_ms());

            let _ = logs::append_host_entry(
                state,
                HostEvent::Process(ProcessEvent::SpawnFailed),
                LogLevel::Error,
                message.clone(),
                Some(json!({
                    "executablePath": executable_path,
                    "args": snapshot.launch_args,
                    "workingDir": snapshot.working_dir,
                    "configPath": snapshot.config_path,
                })),
            );
            return Err(AppError::internal(message));
        }
    };

    let pid = child.id();
    if child.stdin.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AppError::internal(
            "core process parent-lifetime pipe was not available",
        ));
    }
    let stderr = child.stderr.take().ok_or_else(|| {
        let _ = child.kill();
        let _ = child.wait();
        AppError::internal("core process stderr pipe was not available")
    })?;

    let app_handle_stderr = app_handle.clone();
    let stderr_handle = std::thread::spawn(move || {
        let reader = BufReader::new(stderr);
        for line in reader.lines().map_while(Result::ok) {
            let repaired = crate::services::text_encoding::repair_utf8_mojibake(&line);
            let cleaned = strip_ansi(&repaired);
            if !cleaned.trim().is_empty() {
                let state = app_handle_stderr.state::<AppState>();
                let (level, mut fields) = parse_kernel_log_line(&cleaned);
                let message = fields
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(&cleaned)
                    .to_string();
                if let Some(object) = fields.as_object_mut() {
                    object.insert("raw_line".to_string(), serde_json::Value::String(cleaned));
                }
                let _ = logs::append_entry(&state, LogSource::Core, level, message, Some(fields));
            }
        }
    });

    // Running means the IPC endpoint is healthy and belongs to this exact
    // child, including when starting after an upgrade or watchdog recovery.
    let ready = readiness::wait_for_ready_with_instance_id(&mut child, &snapshot.endpoint)
        .map_err(|error| (ProcessEvent::ReadinessFailed, "startup readiness", error))
        .and_then(|ready_instance_id| {
            crate::kernel::connection::reset_endpoint(&snapshot.endpoint);
            tauri::async_runtime::block_on(crate::configuration::runtime_apply::apply_ready_child(
                state,
                crate::models::core::CoreIpcOptions {
                    socket: Some(snapshot.endpoint.path.clone()),
                    timeout_ms: Some(25_000),
                },
                ready_instance_id.as_deref(),
            ))
            .map(|receipt| match receipt {
                Some(receipt) => (Some(receipt.kernel_config), Some(receipt.core_instance_id)),
                None => (None, ready_instance_id),
            })
            .map_err(|error| {
                (
                    ProcessEvent::ConfigurationRejected,
                    "active configuration apply",
                    error,
                )
            })
        });
    let (applied_config, core_instance_id) = match ready {
        Ok(confirmed) => confirmed,
        Err((event, phase, error)) => {
            let _ = child.kill();
            let exit_status = child.wait().ok();
            drop(stderr_handle);
            let exit_code = exit_status.and_then(|status| status.code());
            let message = format!(
                "core process failed {phase}: {} (code={})",
                error.message,
                exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "unknown".to_string())
            );
            {
                let mut process = lock(state.runtime_host().process(), "core_process")?;
                process.invalidate_managed_http_proxy();
                process.status.state = CoreProcessState::Failed;
                process.status.pid = None;
                process.status.executable_path = snapshot.executable_path.clone();
                process.status.working_dir = snapshot.working_dir.clone();
                process.status.config_path = snapshot.config_path.clone();
                process.status.endpoint_path = snapshot.endpoint.path.clone();
                process.status.exited_at_unix_ms = Some(crate::services::common::now_unix_ms());
                process.status.exit_code = exit_code;
                process.status.exit_reason = Some(CoreProcessExitReason::Exited);
                process.status.last_error = Some(message.clone());
            }
            let _ = logs::append_host_entry(
                state,
                HostEvent::Process(event),
                LogLevel::Error,
                message.clone(),
                Some(json!({
                    "pid": pid, "exitCode": exit_code, "configPath": snapshot.config_path,
                    "endpoint": snapshot.endpoint, "phase": phase, "startupError": error,
                })),
            );
            return Err(AppError::internal(message));
        }
    };

    let managed_http_proxy = applied_config
        .as_ref()
        .map(super::proxy_listener::http_endpoint)
        .or_else(|| Some(super::LocalHttpProxyEndpoint::Unavailable));
    let managed_local_proxy = applied_config
        .as_ref()
        .and_then(super::proxy_listener::local_endpoint);
    let (status, executable_path_for_log) = {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        process.status = CoreProcessStatus {
            state: CoreProcessState::Running,
            pid: Some(pid),
            kernel: snapshot.kernel.clone(),
            executable_path: snapshot.executable_path.clone(),
            working_dir: snapshot.working_dir.clone(),
            config_path: snapshot.config_path.clone(),
            endpoint_path: snapshot.endpoint.path.clone(),
            started_at_unix_ms: Some(crate::services::common::now_unix_ms()),
            exited_at_unix_ms: None,
            exit_code: None,
            exit_reason: None,
            last_error: None,
        };
        process.endpoint = Some(snapshot.endpoint.clone());
        process.core_instance_id = core_instance_id;
        if let Some(endpoint) = managed_http_proxy {
            process.record_active_managed_http_proxy(endpoint);
        } else {
            process.managed_http_proxy = None;
        }
        process.managed_local_proxy = managed_local_proxy;
        process.proxy_alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        process.dial_gate = super::DialGate::new_open();
        process.legacy_tun_enabled = false;
        process.child = Some(child);
        process.stderr_handle = Some(stderr_handle);
        (
            process.status.clone(),
            process.status.executable_path.clone(),
        )
    };

    // Only advance the Client Core generation after the process has survived
    // startup and the running status has been committed.
    state.client_core_instance_started();
    let _ = app_handle.emit(
        crate::services::probe::CLIENT_CORE_UPDATED_EVENT,
        state.client_core_snapshot(),
    );

    let _ = logs::append_host_entry(
        state,
        HostEvent::Process(ProcessEvent::Started),
        LogLevel::Info,
        "core process started".to_string(),
        Some(json!({
            "pid": pid,
            "executablePath": executable_path_for_log,
            "args": snapshot.launch_args,
        })),
    );

    Ok(status)
}
