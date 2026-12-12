use tauri::State;

use crate::errors::AppResult;
#[cfg(not(target_os = "android"))]
use crate::models::app_config::AppCoreConfig;
#[cfg(not(target_os = "android"))]
use crate::models::kernel_version::KernelInstallResult;
use crate::models::kernel_version::{KernelVersionDetect, KernelVersionList};
#[cfg(not(target_os = "android"))]
use crate::services::common;
use crate::services::kernel_manager;
use crate::state::app_state::AppState;

#[cfg(not(target_os = "android"))]
mod upgrade;

#[tauri::command]
pub async fn kernel_list_versions(state: State<'_, AppState>) -> AppResult<KernelVersionList> {
    // Read-only — available in both lite and pro mode
    let capabilities = state.capabilities().clone();
    tauri::async_runtime::spawn_blocking(move || {
        kernel_manager::list_available_versions(&capabilities)
    })
    .await
    .map_err(|e| crate::errors::AppError::internal(format!("version list thread panicked: {e}")))?
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn kernel_install_version(
    state: State<'_, AppState>,
    version: String,
    download_url: String,
    expected_sha256: Option<String>,
    install_dir: Option<String>,
    app: tauri::AppHandle,
) -> AppResult<KernelInstallResult> {
    let _operation = state.proxy_config_operation().lock().await;
    kernel_manager::report_install_stage(
        &app,
        &version,
        crate::models::kernel_version::KernelInstallStage::Preparing,
    );

    let install_app = app.clone();
    let capabilities = state.capabilities().clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        kernel_manager::prepare_version(
            &capabilities,
            version,
            download_url,
            expected_sha256,
            install_dir,
            install_app,
        )
    })
    .await
    .map_err(|e| crate::errors::AppError::internal(format!("install thread panicked: {e}")))??;

    upgrade::apply(app, state.inner(), outcome).await
}

#[tauri::command]
pub async fn kernel_detect_version(state: State<'_, AppState>) -> AppResult<KernelVersionDetect> {
    #[cfg(target_os = "android")]
    {
        let _ = state;
        return tauri::async_runtime::spawn_blocking(
            crate::mobile_host::android_vpn::detect_kernel_version,
        )
        .await
        .map_err(|e| {
            crate::errors::AppError::internal(format!("version detect thread panicked: {e}"))
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        // Read-only — available in both lite and pro mode
        let config: AppCoreConfig =
            { common::lock(state.app_config(), "app_config")?.core.clone() };
        // Process spawn — must run on blocking thread to avoid freezing UI
        tauri::async_runtime::spawn_blocking(move || {
            kernel_manager::detect_installed_version(&config)
        })
        .await
        .map_err(|e| {
            crate::errors::AppError::internal(format!("version detect thread panicked: {e}"))
        })?
    }
}
