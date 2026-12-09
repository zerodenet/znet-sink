use crate::errors::{AppError, AppResult};
use tauri::{AppHandle, Window};
use tauri_plugin_znet_native_io::{
    AppSettingsTarget, Error as NativeError, MobileSystemIntegrationStatus, NativeIoExt,
    OpenAppSettingsResult, OpenBatterySettingsResult, OpenSettingsResult, RuntimePermission,
    RuntimePermissionResult, SetAutoStartResult,
};

#[tauri::command]
pub async fn get_mobile_system_integration_status(
    app_handle: AppHandle,
    window: Window,
) -> AppResult<MobileSystemIntegrationStatus> {
    crate::services::native_documents::require_host(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .mobile_system_integration_status()
            .map_err(|_| AppError::internal("读取移动系统集成状态失败"))
    })
    .await
    .map_err(|_| AppError::internal("读取移动系统集成状态未完成"))?
}

#[tauri::command]
pub async fn set_auto_start_enabled(
    app_handle: AppHandle,
    window: Window,
    enabled: bool,
) -> AppResult<SetAutoStartResult> {
    crate::services::native_documents::require_host(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .set_auto_start_enabled(enabled)
            .map_err(|err| match err {
                NativeError::Unavailable => AppError {
                    code: "unsupported",
                    message: "开机自启仅在 Android 设备上可用".into(),
                    details: None,
                },
                _ => AppError::internal("保存开机自启设置失败"),
            })
    })
    .await
    .map_err(|_| AppError::internal("保存开机自启设置未完成"))?
}

#[tauri::command]
pub async fn open_battery_optimization_settings(
    app_handle: AppHandle,
    window: Window,
) -> AppResult<OpenBatterySettingsResult> {
    crate::services::native_documents::require_host(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .open_battery_optimization_settings()
            .map_err(|err| match err {
                NativeError::Unavailable => AppError {
                    code: "unsupported",
                    message: "电池优化设置仅在 Android 设备上可用".into(),
                    details: None,
                },
                _ => AppError::internal("无法打开系统电池优化设置页面"),
            })
    })
    .await
    .map_err(|_| AppError::internal("打开系统电池优化设置未完成"))?
}

#[tauri::command]
pub async fn open_oem_battery_settings(
    app_handle: AppHandle,
    window: Window,
) -> AppResult<OpenBatterySettingsResult> {
    crate::services::native_documents::require_host(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .open_oem_battery_settings()
            .map_err(|err| match err {
                NativeError::Unavailable => AppError {
                    code: "unsupported",
                    message: "厂商省电策略设置仅在 Android 设备上可用".into(),
                    details: None,
                },
                _ => AppError::internal("无法打开厂商省电策略设置页面"),
            })
    })
    .await
    .map_err(|_| AppError::internal("打开厂商省电策略设置未完成"))?
}

#[tauri::command]
pub async fn open_auto_start_settings(
    app_handle: AppHandle,
    window: Window,
) -> AppResult<OpenSettingsResult> {
    crate::services::native_documents::require_host(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .open_auto_start_settings()
            .map_err(|err| match err {
                NativeError::Unavailable => AppError {
                    code: "unsupported",
                    message: "系统自启动管理仅在 Android 设备上可用".into(),
                    details: None,
                },
                _ => AppError::internal("无法打开系统自启动管理页面"),
            })
    })
    .await
    .map_err(|_| AppError::internal("打开系统自启动管理未完成"))?
}

#[tauri::command]
pub async fn set_mobile_system_bar_style(
    app_handle: AppHandle,
    window: Window,
    dark: bool,
    bar_color: String,
    nav_bar_color: Option<String>,
) -> AppResult<()> {
    crate::services::native_documents::require_host(window.label())?;
    if !tauri_plugin_znet_native_io::is_valid_hex_bar_color(&bar_color) {
        return Err(AppError::invalid_argument(
            "系统栏颜色格式无效，必须为 #RRGGBB",
        ));
    }
    if let Some(ref nav_color) = nav_bar_color {
        if !tauri_plugin_znet_native_io::is_valid_hex_bar_color(nav_color) {
            return Err(AppError::invalid_argument(
                "系统栏颜色格式无效，必须为 #RRGGBB",
            ));
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .set_system_bar_style(dark, &bar_color, nav_bar_color.as_deref())
            .map_err(|err| match err {
                NativeError::InvalidRequest(_) => {
                    AppError::invalid_argument("系统栏颜色格式无效，必须为 #RRGGBB")
                }
                _ => AppError::internal("设置系统栏外观失败"),
            })
    })
    .await
    .map_err(|_| AppError::internal("设置系统栏外观未完成"))?
}

#[tauri::command]
pub async fn mobile_check_runtime_permission(
    app_handle: AppHandle,
    window: Window,
    permission: String,
) -> AppResult<RuntimePermissionResult> {
    crate::services::native_documents::require_host(window.label())?;
    let parsed = RuntimePermission::parse(&permission)
        .map_err(|_| AppError::invalid_argument("不支持的运行时权限类型"))?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .check_runtime_permission(parsed)
            .map_err(|_| AppError::internal("检查系统权限状态失败"))
    })
    .await
    .map_err(|_| AppError::internal("检查系统权限状态未完成"))?
}

#[tauri::command]
pub async fn mobile_request_runtime_permission(
    app_handle: AppHandle,
    window: Window,
    permission: String,
) -> AppResult<RuntimePermissionResult> {
    crate::services::native_documents::require_host(window.label())?;
    let parsed = RuntimePermission::parse(&permission)
        .map_err(|_| AppError::invalid_argument("不支持的运行时权限类型"))?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .request_runtime_permission(parsed)
            .map_err(|_| AppError::internal("发起系统权限申请失败"))
    })
    .await
    .map_err(|_| AppError::internal("发起系统权限申请未完成"))?
}

#[tauri::command]
pub async fn mobile_open_app_settings(
    app_handle: AppHandle,
    window: Window,
    target: Option<String>,
) -> AppResult<OpenAppSettingsResult> {
    crate::services::native_documents::require_host(window.label())?;
    let parsed = AppSettingsTarget::parse_optional(target.as_deref())
        .map_err(|_| AppError::invalid_argument("不支持的系统设置页面目标"))?;
    tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .native_io()
            .open_app_settings(parsed)
            .map_err(|err| match err {
                NativeError::Unavailable => AppError {
                    code: "unsupported",
                    message: "应用系统设置跳转仅在 Android 设备上可用".into(),
                    details: None,
                },
                _ => AppError::internal("无法打开应用系统设置页面"),
            })
    })
    .await
    .map_err(|_| AppError::internal("打开应用系统设置未完成"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_permission_and_settings_target_validation_matches_host_allowlist() {
        assert_eq!(
            RuntimePermission::parse("camera").unwrap(),
            RuntimePermission::Camera
        );
        assert_eq!(
            RuntimePermission::parse("notifications").unwrap(),
            RuntimePermission::Notifications
        );
        assert!(RuntimePermission::parse("contacts").is_err());

        assert_eq!(
            AppSettingsTarget::parse_optional(None).unwrap(),
            AppSettingsTarget::AppDetails
        );
        assert_eq!(
            AppSettingsTarget::parse_optional(Some("notifications")).unwrap(),
            AppSettingsTarget::Notifications
        );
        assert_eq!(
            AppSettingsTarget::parse_optional(Some("unknown_sources")).unwrap(),
            AppSettingsTarget::UnknownSources
        );
        assert!(AppSettingsTarget::parse_optional(Some("bluetooth")).is_err());
    }
}
