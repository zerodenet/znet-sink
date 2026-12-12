use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::commands::runtime_performance::{self, RuntimePerformanceSnapshot};
use crate::errors::{AppError, AppResult};
use crate::models::core_process::{CoreProcessState, CoreProcessStatus};
use crate::services::core_process;
use crate::state::app_state::AppState;

use crate::capture::tun_restore;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreProcessTransitionResponse {
    #[serde(flatten)]
    pub status: CoreProcessStatus,
    pub tun_restore_error: Option<AppError>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreProcessStatusResponse {
    pub host: crate::runtime_host::HostSnapshot,
    #[serde(flatten)]
    pub status: CoreProcessStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_performance: Option<RuntimePerformanceSnapshot>,
}

pub(crate) use crate::capture::tun::{
    app_tun_runtime_enabled, restore_app_tun_after_core_transition,
    restore_app_tun_after_core_transition_with_desired,
};

async fn restore_app_tun_best_effort(
    state: &AppState,
    transition: &'static str,
) -> Option<AppError> {
    let error = restore_app_tun_after_core_transition(state).await.err();
    if let Some(error) = &error {
        crate::services::file_logger::line(&format!(
            "failed to restore persisted app-owned TUN after Core transition: transition={transition} code={} error={}",
            error.code, error.message
        ));
    }
    error
}

/// Fast in-memory process state read. Resource metrics are opt-in so existing
/// status polling stays as cheap as before. The desktop monitor intentionally
/// samples CPU time and RSS only; thread enumeration is not part of the runtime
/// monitor because it adds platform-specific cost without useful product value.
#[tauri::command(rename_all = "camelCase")]
pub fn core_process_status(
    state: State<'_, AppState>,
    include_performance: Option<bool>,
    // Kept as a compatibility argument for callers built against an earlier
    // #20 revision. Thread sampling is intentionally ignored.
    include_performance_threads: Option<bool>,
) -> AppResult<CoreProcessStatusResponse> {
    let _ = include_performance_threads;
    let runtime_performance = if include_performance.unwrap_or(false) {
        Some(runtime_performance::runtime_performance_snapshot(
            state.clone(),
            false,
        )?)
    } else {
        None
    };
    let host = state.runtime_host().snapshot();
    let mut status = core_process::status(state)?;
    if status.state != CoreProcessState::Running {
        status.pid = None;
    }
    Ok(CoreProcessStatusResponse {
        host,
        status,
        runtime_performance,
    })
}

#[tauri::command]
pub async fn core_process_start(app_handle: AppHandle) -> AppResult<CoreProcessTransitionResponse> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    let start_app = app_handle.clone();
    let status = tauri::async_runtime::spawn_blocking(move || {
        let state = start_app.state::<AppState>();
        core_process::start(start_app.clone(), state)
    })
    .await
    .map_err(|e| AppError::internal(format!("core start task failed: {e}")))??;

    let tun_restore_error = restore_app_tun_best_effort(state.inner(), "start").await;
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(CoreProcessTransitionResponse {
        status,
        tun_restore_error,
    })
}

#[tauri::command]
pub async fn core_process_stop(app_handle: AppHandle) -> AppResult<CoreProcessStatus> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    if app_tun_runtime_enabled(state.inner())
        .await
        .unwrap_or(false)
    {
        let options = {
            let config = common::lock(state.app_config(), "app_config")?;
            crate::services::core_config::ipc_options_from_app_config(&config.core)
        };
        let _ = crate::kernel::zero::runtime::disable_tun(Some(options)).await;
    }
    core_process::persist_exit_tun_intent(&app_handle);
    let stop_app = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = stop_app.state::<AppState>();
        core_process::stop(stop_app.clone(), state)
    })
    .await
    .map_err(|e| AppError::internal(format!("core stop task failed: {e}")))?
}

#[tauri::command]
pub async fn core_process_restart(
    app_handle: AppHandle,
) -> AppResult<CoreProcessTransitionResponse> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    restart_managed(app_handle.clone()).await
}

/// Caller holds the shared operation lock. Every product restart path must
/// preserve capture intent and expose a failed restoration to its caller.
pub(crate) async fn restart_managed(
    app_handle: AppHandle,
) -> AppResult<CoreProcessTransitionResponse> {
    let state = app_handle.state::<AppState>();
    let saved = Some(state.get_app_config()?.system_proxy.tun.enabled);
    let running = core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    let desired =
        tun_restore::restart_intent(saved, running, || app_tun_runtime_enabled(state.inner()))
            .await?;
    let restart_app = app_handle.clone();
    let status = tauri::async_runtime::spawn_blocking(move || core_process::restart(restart_app))
        .await
        .map_err(|e| AppError::internal(format!("core restart task failed: {e}")))??;

    let tun_restore_error =
        restore_app_tun_after_core_transition_with_desired(state.inner(), Some(desired))
            .await
            .err();
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(CoreProcessTransitionResponse {
        status,
        tun_restore_error,
    })
}

impl CoreProcessTransitionResponse {
    pub(crate) fn require_restored(self) -> AppResult<CoreProcessStatus> {
        if let Some(error) = self.tun_restore_error {
            return Err(error);
        }
        Ok(self.status)
    }
}
