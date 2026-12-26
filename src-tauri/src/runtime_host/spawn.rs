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
    let executable_path = snapshot.executable_path.as_deref().unwrap_or_default();
    let adapter = state.active_kernel()?;
    let descriptor = adapter.descriptor();

    if let Err(error) =
        crate::services::kernel_manager::transaction::ensure_no_interrupted_upgrade_for(
            &crate::services::data_dir()?.join("kernel-rollback"),
            Some(&descriptor.id),
        )
    {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        process.status.state = CoreProcessState::Failed;
        process.status.last_error = Some(error.message.clone());
        process.status.exited_at_unix_ms = Some(common::now_unix_ms());
        return Err(error);
    }

    let generation = state.core_process_monitor_generation();
    let operation = state.runtime_host().snapshot().operation;
    if let Err(error) = super::audit::decision(
        state,
        "spawn",
        json!({"trigger":operation,"generation":generation}),
    ) {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        process.status.state = CoreProcessState::Failed;
        process.status.last_error = Some(error.message.clone());
        return Err(error);
    }

    let mut command = crate::services::kernel_command::command(executable_path);
    command.args(&snapshot.launch_args);
    if let Some(working_dir) = snapshot.working_dir.as_deref() {
        command.current_dir(working_dir);
    }
    // Keep the write end in `Child::stdin` when the kernel supports a
    // parent-lifetime stdin EOF contract (e.g., Zero's `--parent-lifetime-stdin`).
    let needs_stdin_pipe = adapter.requires_stdin_lifetime_pipe();
    if needs_stdin_pipe {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    command.stdout(Stdio::null());
    command.stderr(Stdio::piped());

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
                    "generation":generation,
                    "trigger":operation,
                    "osErrorCode":error.raw_os_error(),
                })),
            );
            return Err(AppError::internal(message));
        }
    };

    let pid = child.id();
    if needs_stdin_pipe && child.stdin.is_none() {
        retire_candidate(state, &mut child, "missing_lifetime_pipe");
        return Err(AppError::internal(
            "core process parent-lifetime pipe was not available",
        ));
    }
    let stderr = child.stderr.take().ok_or_else(|| {
        retire_candidate(state, &mut child, "missing_stderr");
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

    // Running means the active kernel's readiness probe confirmed this child
    // is healthy, including when starting after an upgrade or watchdog recovery.
    let ready = readiness::wait_for_ready(&mut child, &snapshot.endpoint, adapter.as_ref())
        .map_err(|error| (ProcessEvent::ReadinessFailed, "startup readiness", error))
        .and_then(|()| {
            if descriptor.control_transport == crate::kernel::KernelControlTransport::LocalIpc {
                crate::kernel::connection::reset_endpoint(&snapshot.endpoint);
            }
            tauri::async_runtime::block_on(crate::services::core_config::apply_active_runtime(
                state,
                crate::models::core::CoreIpcOptions {
                    socket: Some(snapshot.endpoint.path.clone()),
                    timeout_ms: Some(25_000),
                },
            ))
            .map_err(|error| {
                (
                    ProcessEvent::ConfigurationRejected,
                    "active configuration apply",
                    error,
                )
            })
        });
    if let Err((event, phase, error)) = ready {
        let exit_status = retire_candidate(state, &mut child, phase);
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
                "pid": pid,
                "exitCode": exit_code,
                "generation": generation,
                "phase": phase,
                "code": error.code,
            })),
        );
        return Err(AppError::internal(message));
    }

    let status = {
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
        process.last_probe = None;
        process.legacy_tun_enabled = false;
        process.child = Some(child);
        process.stderr_handle = Some(stderr_handle);
        process.status.clone()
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
            "generation": generation,
            "trigger": operation,
        })),
    );

    Ok(status)
}

fn retire_candidate(
    state: &AppState,
    child: &mut std::process::Child,
    phase: &'static str,
) -> Option<std::process::ExitStatus> {
    let pid = child.id();
    let generation = state.core_process_monitor_generation();
    let exit = if let Ok(Some(exit)) = child.try_wait() {
        exit
    } else {
        // An uncommitted child cannot be left running on failed startup.
        let _ = super::audit::decision(
            state,
            "retire candidate",
            json!({"trigger":"startup","reason":phase,"generation":generation,"pid":pid}),
        );
        let _ = child.kill();
        child.wait().ok()?
    };
    let _ = logs::append_host_entry(
        state,
        HostEvent::Process(ProcessEvent::Exited),
        LogLevel::Warn,
        "startup candidate reaped".into(),
        Some(json!({"generation":generation,"pid":pid,"exit":super::audit::exit(exit)})),
    );
    Some(exit)
}
