use tauri::State;

use crate::errors::AppResult;
use crate::models::kernel_version::{
    KernelInstallResult, KernelLocalSwitchResult, KernelVersionDetect, KernelVersionList,
};
use crate::services::kernel_manager;
use crate::state::app_state::AppState;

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

#[tauri::command]
pub async fn kernel_install_version(
    state: State<'_, AppState>,
    version: String,
    download_url: String,
    expected_sha256: Option<String>,
    install_dir: Option<String>,
    app: tauri::AppHandle,
) -> AppResult<KernelInstallResult> {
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

    // Only serialize the actual binary swap and runtime restart; never hold the
    // global operation lock across the multi-minute HTTP download and extract.
    let _operation = state.proxy_config_operation().lock().await;
    upgrade::apply(app, state.inner(), outcome).await
}

#[tauri::command]
pub async fn kernel_switch_executable(
    state: State<'_, AppState>,
    executable_path: String,
    app: tauri::AppHandle,
) -> AppResult<KernelLocalSwitchResult> {
    let raw_path = executable_path;
    let (resolved_path, detected_version) = tauri::async_runtime::spawn_blocking(move || {
        kernel_manager::validate_local_executable(&raw_path)
    })
    .await
    .map_err(|e| {
        crate::errors::AppError::internal(format!("kernel validation thread panicked: {e}"))
    })??;

    let _operation = state.proxy_config_operation().lock().await;
    upgrade::switch_local(app, state.inner(), resolved_path, detected_version).await
}

#[tauri::command]
pub async fn kernel_detect_version(state: State<'_, AppState>) -> AppResult<KernelVersionDetect> {
    #[cfg(target_os = "android")]
    {
        let _ = state;
        tauri::async_runtime::spawn_blocking(
            crate::mobile_host::android_vpn::detect_kernel_version,
        )
        .await
        .map_err(|e| {
            crate::errors::AppError::internal(format!("version detect thread panicked: {e}"))
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        // Read-only — available in both lite and pro mode
        let config = state.get_app_config()?.core;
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
