use crate::errors::{AppError, AppResult};
use crate::models::core_process::{CoreProcessState, CoreProcessStatus};
use crate::models::logs::LogLevel;
use crate::models::logs::{HostDiagnosticEvent as HostEvent, ProcessEvent};
use crate::services::{common::lock, core_config, local_proxy, logs};
use crate::state::app_state::AppState;
use serde_json::json;
use tauri::{AppHandle, Manager, State};

use super::{monitor::spawn_monitor, spawn::spawn_core_child, status::refresh_locked_status};

fn start_inner(app_handle: AppHandle, state: State<'_, AppState>) -> AppResult<CoreProcessStatus> {
    crate::mobile_host::require_desktop_runtime("core_process_start")?;
    let (monitor_generation, cleanup) = {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        let cleanup = refresh_locked_status(&mut process, state.inner())?;
        if process.child.is_some() {
            let status = process.status.clone();
            drop(process);
            if let Some(cleanup) = cleanup {
                cleanup.run(state.inner());
            }
            return Ok(status);
        }
        // Invalidate an older restart loop before bootstrap/validation can fail.
        (state.next_core_process_monitor_generation(), cleanup)
    };
    if let Some(cleanup) = cleanup {
        cleanup.run(state.inner());
    }
    // Every managed source uses the same non-secret bootstrap. The selected
    // configuration is applied over the bound control connection after readiness.
    core_config::prepare_bootstrap(state.inner())?;

    let config = state.get_app_config()?.core;
    let snapshot = core_config::snapshot_from_config(&config)?;
    if snapshot.config_path.is_none() || snapshot.config_exists != Some(true) {
        return Err(AppError {
            code: "core_config_required",
            message: "内核启动准备失败，请重试并查看诊断信息".to_string(),
            details: Some(json!({
                "configPath": snapshot.config_path,
                "configExists": snapshot.config_exists,
            })),
        });
    }

    if let Err(error) = snapshot.validate_launchable() {
        let message = format!("failed to start core process: {error}");
        let _ = logs::append_host_entry(
            state.inner(),
            HostEvent::Process(ProcessEvent::ConfigurationRejected),
            LogLevel::Error,
            message.clone(),
            Some(json!({
                "kernel": snapshot.kernel.clone(),
                "executablePath": snapshot.executable_path.clone(),
                "configPath": snapshot.config_path.clone(),
                "workingDir": snapshot.working_dir.clone(),
                "endpointPath": snapshot.endpoint.path.clone(),
                "warnings": snapshot.warnings.clone(),
                "reason": error,
            })),
        );
        return Err(AppError::invalid_argument(error));
    }

    let pre_spawn_cleanup = {
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        let cleanup = refresh_locked_status(&mut process, state.inner())?;
        if process.child.is_some() {
            let status = process.status.clone();
            drop(process);
            if let Some(cleanup) = cleanup {
                cleanup.run(state.inner());
            }
            return Ok(status);
        }

        // Supersede the previous watchdog before clearing the Stopped exit
        // reason. Starting has a deliberate pre-spawn window (stale-process
        // cleanup and port checks) where there is no managed child. If the
        // old watchdog remains current during that window, it can mistake
        // this intentional transition for a crash and emit/retry spuriously.
        process.status = CoreProcessStatus {
            state: CoreProcessState::Starting,
            pid: None,
            kernel: snapshot.kernel.clone(),
            executable_path: snapshot.executable_path.clone(),
            working_dir: snapshot.working_dir.clone(),
            config_path: snapshot.config_path.clone(),
            endpoint_path: snapshot.endpoint.path.clone(),
            started_at_unix_ms: None,
            exited_at_unix_ms: None,
            exit_code: None,
            exit_reason: None,
            last_error: None,
        };
        cleanup
    };
    if let Some(cleanup) = pre_spawn_cleanup {
        cleanup.run(state.inner());
    }

    // Pre-check the local proxy port before spawning. If something else
    // already occupies it (another proxy, a stale process), the kernel
    // will fail to bind and die immediately — which previously cascaded
    // into a destructive system-proxy disable. Surface the conflict now.
    let endpoint = state.get_app_config().map(|cfg| {
        (
            cfg.system_proxy.local_proxy.host,
            cfg.system_proxy.local_proxy.port,
        )
    });
    let port_check = endpoint
        .as_ref()
        .map(|(host, port)| local_proxy::check_port_available(host, *port));
    if let Ok(Err(error)) = port_check {
        let (proxy_host, proxy_port) = endpoint.as_ref().unwrap();
        let message = error.message.clone();
        let _ = logs::append_host_entry(
            state.inner(),
            HostEvent::Process(ProcessEvent::ProxyPortUnavailable),
            LogLevel::Error,
            format!("core process: {message}"),
            Some(json!({ "host": proxy_host, "port": proxy_port })),
        );
        let mut process = lock(state.runtime_host().process(), "core_process")?;
        process.status.state = CoreProcessState::Failed;
        process.status.last_error = Some(message);
        process.status.exited_at_unix_ms = Some(crate::services::common::now_unix_ms());
        return Err(error);
    }

    let status = spawn_core_child(state.inner(), &snapshot, &app_handle)?;
    // Spawn the watchdog once. It reuses spawn_core_child to restart after
    // crashes, so on restart it must NOT spawn another monitor — that would
    // multiply monitors on every crash.
    spawn_monitor(app_handle.clone(), snapshot, monitor_generation);
    Ok(status)
}

/// Restart the managed kernel while preserving a system proxy owned by this
/// GUI. The local endpoint does not change during an ordinary restart, so
/// restoring and immediately re-enabling the OS proxy would only create two
/// unnecessary macOS authorization prompts.
fn restart_inner(app_handle: AppHandle) -> AppResult<CoreProcessStatus> {
    let state = app_handle.state::<AppState>();
    super::stop::stop_with_proxy_cleanup(app_handle.clone(), state.clone(), false)?;
    let status = start_inner(app_handle.clone(), state.clone())?;
    crate::services::network_probe::emit_host_network_changed(&app_handle, "core.restarted");
    Ok(status)
}

pub fn start(app_handle: AppHandle, state: State<'_, AppState>) -> AppResult<CoreProcessStatus> {
    // A denied start must not consume the previous generation's stop evidence.
    crate::configuration::runtime_apply::admitted_runtime(state.inner())?;
    state.runtime_host().run("start", true, || {
        if state.is_shutting_down() {
            return Err(AppError::internal("application is shutting down"));
        }
        start_inner(app_handle.clone(), state.clone())
    })
}
pub fn restart(app_handle: AppHandle) -> AppResult<CoreProcessStatus> {
    let state = app_handle.state::<AppState>();
    // In particular, do not stop a working child for a forbidden restart.
    crate::configuration::runtime_apply::admitted_runtime(state.inner())?;
    state.runtime_host().run("restart", true, || {
        if state.is_shutting_down() {
            return Err(AppError::internal("application is shutting down"));
        }
        restart_inner(app_handle.clone())
    })
}
