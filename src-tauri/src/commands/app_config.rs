//! Singleton `AppConfig` Tauri IPC commands.

use tauri::{AppHandle, State};

use crate::configuration::runtime_apply::ApplyOutcome;
use crate::errors::AppResult;
use crate::models::app_config::{AppConfig, AppConfigPatch};
use crate::services::kernel_settings::{self, KernelSettingsExportResult};
use crate::services::{app_config, runtime_state};
use crate::state::app_state::AppState;

#[tauri::command]
pub fn app_config_get(state: State<'_, AppState>) -> AppResult<AppConfig> {
    app_config::get(state.inner())
}

#[tauri::command]
pub async fn app_config_update(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: AppConfigPatch,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    let cancelling_tun = patch
        .system_proxy
        .as_ref()
        .and_then(|sp| sp.tun.as_ref())
        .and_then(|tun| tun.enabled)
        == Some(false);
    if cancelling_tun {
        state.runtime_host().cancel_tun_restore();
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let update_tray_rate = patch
        .ui
        .as_ref()
        .is_some_and(|ui| ui.tray_rate_enabled.is_some());
    let result = app_config::update_and_apply(state.inner(), patch).await?;
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if update_tray_rate {
        crate::desktop::tray::rate::set_rate_display_enabled(&app, result.0.ui.tray_rate_enabled);
    }
    if cancelling_tun {
        runtime_state::schedule_refresh(&app, runtime_state::RefreshScope::Full);
    }
    Ok(result)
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
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    let old = app_config::get(state.inner())?;
    let next = kernel_settings::import_from_path(state.capabilities(), &old, path)?;
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let update_tray_rate = old.ui.tray_rate_enabled != next.ui.tray_rate_enabled;
    let result = app_config::commit_and_apply(state.inner(), old, next).await?;
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if update_tray_rate {
        crate::desktop::tray::rate::set_rate_display_enabled(&app, result.0.ui.tray_rate_enabled);
    }
    Ok(result)
}
