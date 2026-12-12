//! Compatibility entrypoints; runtime ownership lives in runtime_host.
pub(crate) use crate::runtime_host::{
    persist_exit_tun_intent, refresh_status, stop_preserving_system_proxy,
};
pub use crate::runtime_host::{restart, shutdown_managed_runtime, start, status, stop};

use crate::errors::AppResult;
use crate::models::core_process::CoreProcessState;
use crate::state::app_state::AppState;

/// Stop the managed Zero kernel process if it is currently running.
/// Returns `Ok(true)` if a running kernel was stopped, `Ok(false)` if already offline.
pub(crate) async fn stop_if_running(state: &AppState) -> AppResult<bool> {
    let running = refresh_status(state)?.state == CoreProcessState::Running;
    if !running {
        return Ok(false);
    }
    let state_clone = state.clone();
    tokio::task::spawn_blocking(move || {
        crate::runtime_host::stop_managed_child_headless(&state_clone, true)
    })
    .await
    .map_err(|e| crate::errors::AppError::internal(format!("stop kernel task failed: {e}")))??;
    Ok(true)
}
