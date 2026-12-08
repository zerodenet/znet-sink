//! Singleton `AppConfig` Tauri IPC commands.

use tauri::State;

use crate::configuration::runtime_apply::ApplyOutcome;
use crate::errors::AppResult;
use crate::models::app_config::{AppConfig, AppConfigPatch};
use crate::services::app_config;
use crate::services::kernel_settings::{self, KernelSettingsExportResult};
use crate::state::app_state::AppState;

#[tauri::command]
pub fn app_config_get(state: State<'_, AppState>) -> AppResult<AppConfig> {
    app_config::get(state.inner())
}

#[tauri::command]
pub async fn app_config_update(
    state: State<'_, AppState>,
    patch: AppConfigPatch,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    app_config::update_and_apply(state.inner(), patch).await
}

#[tauri::command]
pub fn app_config_export_kernel_settings(
    state: State<'_, AppState>,
    path: String,
) -> AppResult<KernelSettingsExportResult> {
    let config = app_config::get(state.inner())?;
    kernel_settings::export_to_path(state.capabilities(), &config, path)
}

#[tauri::command]
pub async fn app_config_import_kernel_settings(
    state: State<'_, AppState>,
    path: String,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    let old = app_config::get(state.inner())?;
    let next = kernel_settings::import_from_path(state.capabilities(), &old, path)?;
    app_config::replace(state.inner(), next.clone())?;
    let outcome = if app_config::requires_runtime_apply(&old, &next) {
        Some(
            crate::configuration::runtime_apply::apply_active(
                state.inner(),
                crate::configuration::runtime_apply::ApplyTrigger::AppSettingsChanged,
            )
            .await?,
        )
    } else {
        None
    };
    Ok((next, outcome))
}
