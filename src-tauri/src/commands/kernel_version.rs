use tauri::State;

use crate::errors::AppResult;
use crate::models::app_config::AppCoreConfig;
use crate::models::kernel_version::{
    KernelInstallResult, KernelLocalSwitchResult, KernelUpgradeRecoveryResult,
    KernelUpgradeRecoveryStatus, KernelVersionDetect, KernelVersionList,
};
use crate::services::{app_config, core_process, kernel_manager, runtime_state};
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
    // Read-only — available in both lite and pro mode
    let config: AppCoreConfig = state.get_app_config()?.core;
    // Process spawn — must run on blocking thread to avoid freezing UI
    tauri::async_runtime::spawn_blocking(move || kernel_manager::detect_installed_version(&config))
        .await
        .map_err(|e| {
            crate::errors::AppError::internal(format!("version detect thread panicked: {e}"))
        })?
}

#[tauri::command]
pub async fn kernel_upgrade_recovery_status() -> AppResult<KernelUpgradeRecoveryStatus> {
    tauri::async_runtime::spawn_blocking(kernel_manager::inspect_interrupted_upgrade)
        .await
        .map_err(|e| {
            crate::errors::AppError::internal(format!("recovery inspect thread panicked: {e}"))
        })?
}

#[tauri::command]
pub async fn kernel_recover_interrupted_upgrade(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> AppResult<KernelUpgradeRecoveryResult> {
    let _operation = state.proxy_config_operation().lock().await;
    // Inspect BEFORE stopping any running kernel so repeated/no-op recovery
    // clicks never disrupt a healthy running core.
    let pending = tauri::async_runtime::spawn_blocking(kernel_manager::inspect_interrupted_upgrade)
        .await
        .map_err(|e| {
            crate::errors::AppError::internal(format!("recovery inspect thread panicked: {e}"))
        })??;
    if !pending.blocked {
        return Ok(KernelUpgradeRecoveryResult {
            recovered: false,
            restored_files: false,
            restored_config: false,
            backup_path: None,
            message: "当前没有需要恢复的中断升级记录".to_string(),
        });
    }

    // Propagate stop errors instead of overwriting a running binary.
    core_process::stop(app.clone(), state.clone()).map_err(|error| {
        crate::errors::AppError::internal(format!(
            "无法停止正在运行的内核，已中止恢复以避免损坏运行中文件：{}",
            error.message
        ))
    })?;

    let state_clone = state.inner().clone();
    let recovered = tauri::async_runtime::spawn_blocking(move || {
        kernel_manager::recover_interrupted_upgrade_with(|previous| {
            app_config::replace(&state_clone, previous)
        })
    })
    .await
    .map_err(|e| crate::errors::AppError::internal(format!("recovery thread panicked: {e}")))??;

    let Some(outcome) = recovered else {
        return Ok(KernelUpgradeRecoveryResult {
            recovered: false,
            restored_files: false,
            restored_config: false,
            backup_path: None,
            message: "当前没有需要恢复的中断升级记录".to_string(),
        });
    };
    runtime_state::schedule_refresh(&app, runtime_state::RefreshScope::Full);
    Ok(KernelUpgradeRecoveryResult {
        recovered: true,
        restored_files: outcome.restored_files,
        restored_config: outcome.restored_config,
        backup_path: Some(outcome.backup_path.display().to_string()),
        message: if outcome.restored_files && outcome.restored_config {
            "已从中断升级备份恢复先前的内核文件与配置，现在可以正常启动或重新升级".to_string()
        } else if outcome.restored_files {
            "已从中断升级备份恢复先前的内核文件（无待恢复的旧应用配置），现在可以正常启动或重新升级"
                .to_string()
        } else {
            "已隔离损坏的升级记录，现在可以正常启动内核或重新安装".to_string()
        },
    })
}
