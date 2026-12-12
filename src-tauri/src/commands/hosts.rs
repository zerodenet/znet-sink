//! Tauri commands for client-owned static hosts overrides and mounted hosts files.

use tauri::State;

use crate::configuration::runtime_apply::ApplyOutcome;
use crate::errors::AppResult;
use crate::models::hosts::{ClientHostsConfig, HostsSnapshot};
use crate::services::hosts;
use crate::state::app_state::AppState;

#[tauri::command]
pub fn gui_hosts_snapshot(state: State<'_, AppState>) -> AppResult<HostsSnapshot> {
    hosts::snapshot(state.inner())
}

#[tauri::command]
pub async fn gui_hosts_save(
    state: State<'_, AppState>,
    config: ClientHostsConfig,
) -> AppResult<(HostsSnapshot, Option<ApplyOutcome>)> {
    hosts::save_and_apply(state.inner(), config).await
}

#[tauri::command]
pub async fn gui_hosts_reload(
    state: State<'_, AppState>,
) -> AppResult<(HostsSnapshot, Option<ApplyOutcome>)> {
    hosts::reload_mounted_files(state.inner()).await
}
