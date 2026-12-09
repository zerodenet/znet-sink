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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileAppBypassApplyResult {
    pub applied: bool,
    pub tun_running: bool,
    pub status: String,
    pub message: String,
}

fn read_normalized_app_bypass_config(state: &AppState) -> AppResult<MobileAppBypassConfig> {
    let current = crate::services::common::lock(state.app_config(), "app_config")?.clone();
    let mode = app_config::normalize_app_bypass_mode(&current.tun.app_bypass_mode)
        .unwrap_or_else(|_| "all".to_string());
    let mut seen = std::collections::BTreeSet::new();
    let mut packages = Vec::new();
    for raw in current.tun.app_bypass_packages {
        let trimmed = raw.trim();
        if tauri_plugin_znet_native_io::is_valid_android_package_name(trimmed)
            && seen.insert(trimmed.to_string())
        {
            packages.push(trimmed.to_string());
            if packages.len() >= tauri_plugin_znet_native_io::MAX_VPN_BYPASS_PACKAGES {
                break;
            }
        }
    }
    Ok(MobileAppBypassConfig { mode, packages })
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

#[tauri::command]
pub fn mobile_get_app_bypass_config(
    state: State<'_, AppState>,
    window: Window,
) -> AppResult<MobileAppBypassConfig> {
    crate::services::native_documents::require_host(window.label())?;
    read_normalized_app_bypass_config(state.inner())
}

#[tauri::command]
pub async fn mobile_save_app_bypass_config(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    window: Window,
    mode: String,
    packages: Vec<String>,
    apply_if_running: Option<bool>,
) -> AppResult<MobileAppBypassSaveResult> {
    crate::services::native_documents::require_host(window.label())?;
    let normalized_mode = app_config::normalize_app_bypass_mode(&mode)?;
    let normalized_packages = app_config::normalize_app_bypass_packages(packages)?;

    {
        let _operation = state.proxy_config_operation().lock().await;
        let old_config = app_config::get(state.clone())?;
        let mut new_config = old_config.clone();
        new_config.tun.app_bypass_mode = normalized_mode.clone();
        new_config.tun.app_bypass_packages = normalized_packages.clone();
        app_config::compare_and_replace_local(state.inner(), &old_config, new_config)?;
    }

    let saved_config = MobileAppBypassConfig {
        mode: normalized_mode.clone(),
        packages: normalized_packages.clone(),
    };

    #[cfg(target_os = "android")]
    {
        let tun_running = crate::mobile_host::android_vpn::is_tun_running()
            .await
            .unwrap_or(false);
        if normalized_mode == "whitelist" && normalized_packages.is_empty() {
            return Ok(MobileAppBypassSaveResult {
                config: saved_config,
                applied: false,
                tun_running,
                status: "requires_selection".to_string(),
                message: Some("「经过代理」模式请至少选择 1 个应用后生效".to_string()),
            });
        }
        if !tun_running {
            return Ok(MobileAppBypassSaveResult {
                config: saved_config,
                applied: false,
                tun_running: false,
                status: "saved_pending_tun".to_string(),
                message: Some("已保存，开启 TUN 后生效".to_string()),
            });
        }
        if apply_if_running.unwrap_or(false) {
            let applied =
                crate::mobile_host::android_vpn::reapply_tun_if_running(app_handle, state).await?;
            return Ok(MobileAppBypassSaveResult {
                config: saved_config,
                applied,
                tun_running: applied,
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

#[tauri::command]
pub async fn mobile_apply_app_bypass_rules(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    window: Window,
) -> AppResult<MobileAppBypassApplyResult> {
    crate::services::native_documents::require_host(window.label())?;
    let cfg = read_normalized_app_bypass_config(state.inner())?;
    if cfg.mode == "whitelist" && cfg.packages.is_empty() {
        return Ok(MobileAppBypassApplyResult {
            applied: false,
            tun_running: false,
            status: "requires_selection".to_string(),
            message: "「经过代理」模式至少需要选择 1 个应用".to_string(),
        });
    }

    #[cfg(target_os = "android")]
    {
        let applied =
            crate::mobile_host::android_vpn::reapply_tun_if_running(app_handle, state).await?;
        if applied {
            Ok(MobileAppBypassApplyResult {
                applied: true,
                tun_running: true,
                status: "applied".to_string(),
                message: "已应用分应用规则".to_string(),
            })
        } else {
            Ok(MobileAppBypassApplyResult {
                applied: false,
                tun_running: false,
                status: "saved_pending_tun".to_string(),
                message: "已保存，开启 TUN 后生效".to_string(),
            })
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = app_handle;
        Ok(MobileAppBypassApplyResult {
            applied: false,
            tun_running: false,
            status: "saved_pending_tun".to_string(),
            message: "已保存，开启 TUN 后生效".to_string(),
        })
    }
}
