use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State, Window};
use tauri_plugin_znet_native_io::{Error as NativeError, InstalledAppInfo, NativeIoExt};

use crate::errors::{AppError, AppResult};
use crate::services::app_config;
use crate::state::app_state::AppState;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileAppBypassConfig {
    pub mode: String,
    pub packages: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileAppBypassSaveResult {
    pub config: MobileAppBypassConfig,
    pub applied: bool,
    pub tun_running: bool,
    pub status: String,
    pub message: Option<String>,
}

#[tauri::command]
pub async fn mobile_list_installed_apps(
    app_handle: AppHandle,
    window: Window,
    force_refresh: Option<bool>,
) -> AppResult<Vec<InstalledAppInfo>> {
    crate::services::native_documents::require_host(window.label())?;
    let force = force_refresh.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .list_installed_apps(force)
            .map_err(|err| match err {
                NativeError::Unavailable => AppError {
                    code: "unsupported",
                    message: "仅在 Android 设备上支持读取已安装应用列表".into(),
                    details: None,
                },
                _ => AppError::internal("读取手机已安装应用列表失败，请重试"),
            })
    })
    .await
    .map_err(|_| AppError::internal("读取已安装应用列表未完成"))?
}

fn checked_mode(mode: &str) -> AppResult<String> {
    let normalized = app_config::normalize_app_bypass_mode(mode)?;
    if normalized != mode {
        return Err(AppError::invalid_argument("invalid app bypass mode"));
    }
    Ok(normalized)
}

#[tauri::command]
pub async fn mobile_save_app_bypass_config(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    window: Window,
    mode: String,
    packages: Vec<String>,
    apply_if_running: bool,
) -> AppResult<MobileAppBypassSaveResult> {
    crate::services::native_documents::require_host(window.label())?;
    let normalized_mode = checked_mode(&mode)?;
    let normalized_packages = app_config::normalize_app_bypass_packages(packages)?;

    {
        let _operation = state.proxy_config_operation().lock().await;
        let current = app_config::get(state.inner())?;
        // Never repair an unsupported persisted policy by overwriting it from the UI.
        let tun = &current.system_proxy.tun;
        checked_mode(&tun.app_bypass_mode)?;
        app_config::normalize_app_bypass_packages(tun.app_bypass_packages.clone())?;
        let next = app_config::prepare_update(
            &current,
            crate::models::app_config::AppConfigPatch {
                system_proxy: Some(crate::models::app_config::AppSystemProxyConfigPatch {
                    tun: Some(crate::models::app_config::AppTunConfigPatch {
                        app_bypass_mode: Some(normalized_mode.clone()),
                        app_bypass_packages: Some(normalized_packages.clone()),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )?;
        // Persist the VPN plan without applying it until the caller requests it.
        app_config::replace(state.inner(), next)?;
    }

    let saved_config = MobileAppBypassConfig {
        mode: normalized_mode.clone(),
        packages: normalized_packages.clone(),
    };

    #[cfg(target_os = "android")]
    {
        if normalized_mode == "whitelist" && normalized_packages.is_empty() {
            return Ok(MobileAppBypassSaveResult {
                config: saved_config,
                applied: false,
                tun_running: crate::mobile_host::android_vpn::is_tun_running().await?,
                status: "requires_selection".to_string(),
                message: Some("「经过代理」模式请至少选择 1 个应用后生效".to_string()),
            });
        }
        if apply_if_running {
            use crate::mobile_host::android_vpn::{reapply_tun_if_running, ReappliedCapture};
            let capture = reapply_tun_if_running(app_handle, state).await?;
            let applied = capture != ReappliedCapture::Idle;
            return Ok(MobileAppBypassSaveResult {
                config: saved_config,
                applied,
                tun_running: capture == ReappliedCapture::Tun,
                status: if applied {
                    "applied".to_string()
                } else {
                    "saved_pending_tun".to_string()
                },
                message: Some(if applied {
                    "已应用分应用规则".to_string()
                } else {
                    "已保存，开启 TUN 后生效".to_string()
                }),
            });
        }
        if !crate::mobile_host::android_vpn::is_tun_running().await? {
            return Ok(MobileAppBypassSaveResult {
                config: saved_config,
                applied: false,
                tun_running: false,
                status: "saved_pending_tun".into(),
                message: Some("已保存，开启 TUN 后生效".into()),
            });
        }
        Ok(MobileAppBypassSaveResult {
            config: saved_config,
            applied: false,
            tun_running: true,
            status: "saved_pending_apply".to_string(),
            message: Some("规则已保存，点击「立即应用」生效".to_string()),
        })
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = (app_handle, apply_if_running);
        if normalized_mode == "whitelist" && normalized_packages.is_empty() {
            return Ok(MobileAppBypassSaveResult {
                config: saved_config,
                applied: false,
                tun_running: false,
                status: "requires_selection".to_string(),
                message: Some("「经过代理」模式请至少选择 1 个应用后生效".to_string()),
            });
        }
        Ok(MobileAppBypassSaveResult {
            config: saved_config,
            applied: false,
            tun_running: false,
            status: "saved_pending_tun".to_string(),
            message: Some("已保存，开启 TUN 后生效".to_string()),
        })
    }
}
