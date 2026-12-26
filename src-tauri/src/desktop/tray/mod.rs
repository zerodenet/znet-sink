//! Tray presentation and user-intent dispatch for the desktop shell.

pub(crate) mod badge_icon;
mod environment;
mod menu;
mod presentation;
pub(crate) mod rate;
#[cfg(target_os = "macos")]
mod theme_macos;

use crate::state::app_state::AppState;
pub(crate) use menu::install;
use presentation::{format_tray_status_summary, tray_presentation_with_health};
pub(crate) use presentation::{TrayKernelHealth, TrayTunContext};
use rate::{apply_live_diff, update_style, TrayLiveState};
pub(crate) use rate::{clear_rate, update_rate};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{Emitter, Manager};

fn toggle_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        } else {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
}

fn open_main_window_route(app: &tauri::AppHandle, tab: &str, section: Option<&str>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit(
        "app:navigate",
        serde_json::json!({ "tab": tab, "section": section }),
    );
}

fn emit_tray_action(app: &tauri::AppHandle, action: &str) {
    if let Err(error) = app.emit("app:tray-action", serde_json::json!({ "action": action })) {
        crate::services::file_logger::line(&format!(
            "tray: failed to dispatch action {action}: {error}"
        ));
    }
}

fn dispatch_proxy_action(app: &tauri::AppHandle, action: &str) {
    if app
        .state::<TrayMenuItems>()
        .proxy_recovery_required
        .load(Ordering::Relaxed)
    {
        open_main_window_route(app, "overview", None);
        emit_tray_action(app, "recover_system_proxy");
    } else {
        emit_tray_action(app, action);
    }
}

/// Holds references to the status-dependent tray menu items so their labels,
/// checked state, and availability can track the live runtime state.
pub(crate) struct TrayMenuItems {
    proxy_recovery_required: AtomicBool,
    live: Mutex<TrayLiveState>,
    #[cfg(not(target_os = "macos"))]
    icon_badge: Mutex<badge_icon::TrayBadgeIconState>,
    #[cfg(target_os = "macos")]
    theme_icons: Mutex<theme_macos::ThemeIcons>,
    status: tauri::menu::MenuItem<tauri::Wry>,
    rate: tauri::menu::MenuItem<tauri::Wry>,
    profile: tauri::menu::MenuItem<tauri::Wry>,
    toggle_proxy: tauri::menu::MenuItem<tauri::Wry>,
    system_proxy: tauri::menu::CheckMenuItem<tauri::Wry>,
    tun: tauri::menu::CheckMenuItem<tauri::Wry>,
    restart_core: tauri::menu::MenuItem<tauri::Wry>,
}

/// Update the tray icon tooltip and the enabled state of status-dependent
/// menu items based on the current kernel / proxy state.
///
/// Called from the frontend whenever connection or process state changes
/// so the system-tray icon always reflects reality (e.g.
/// "ZNet Sink · 服务中") without the user opening the window.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_from_host(
    app: &tauri::AppHandle,
    domain: &AppState,
    running: bool,
    managed_running: bool,
    system_proxy_enabled: bool,
    tun: TrayTunContext,
    system_proxy_owned: bool,
    proxy_status_known: bool,
    proxy_mode: Option<String>,
    kernel_health: TrayKernelHealth,
) {
    let Some(menu) = app.try_state::<TrayMenuItems>() else {
        return;
    };
    apply_tray_status(
        app,
        menu.inner(),
        domain,
        running,
        managed_running,
        system_proxy_enabled,
        tun,
        system_proxy_owned,
        proxy_status_known,
        proxy_mode,
        kernel_health,
    );
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn tray_update_status(
    app: tauri::AppHandle,
    menu: tauri::State<'_, TrayMenuItems>,
    domain: tauri::State<'_, AppState>,
    running: bool,
    system_proxy_enabled: bool,
    tun_enabled: bool,
    system_proxy_owned: bool,
    proxy_status_known: bool,
    proxy_mode: Option<String>,
    kernel_health: Option<String>,
) {
    let managed_running = domain
        .runtime_host()
        .try_process_status()
        .is_some_and(|p| p.state == crate::models::core_process::CoreProcessState::Running);
    apply_tray_status(
        &app,
        menu.inner(),
        domain.inner(),
        running,
        managed_running,
        system_proxy_enabled,
        TrayTunContext::from_enabled(tun_enabled),
        system_proxy_owned,
        proxy_status_known,
        proxy_mode,
        TrayKernelHealth::parse(kernel_health.as_deref()),
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_tray_status(
    app: &tauri::AppHandle,
    menu: &TrayMenuItems,
    domain: &AppState,
    running: bool,
    managed_running: bool,
    system_proxy_enabled: bool,
    tun: TrayTunContext,
    system_proxy_owned: bool,
    proxy_status_known: bool,
    proxy_mode: Option<String>,
    kernel_health: TrayKernelHealth,
) {
    let ui_mode = domain
        .get_app_config()
        .map(|config| config.ui.ui_mode)
        .unwrap_or_else(|_| "lite".to_string());
    let profile_name = domain
        .get_active_proxy_config()
        .ok()
        .flatten()
        .map(|profile| profile.name);
    let presentation = tray_presentation_with_health(
        &ui_mode,
        running,
        system_proxy_enabled,
        tun,
        system_proxy_owned,
        proxy_status_known,
        proxy_mode.as_deref(),
        kernel_health,
    );
    menu.proxy_recovery_required
        .store(presentation.proxy_recovery_required, Ordering::Relaxed);

    let status_summary = format_tray_status_summary(&presentation);
    let diff = menu
        .live
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .set_status(&status_summary);
    apply_live_diff(app, menu, diff);
    update_style(app, presentation.rate_style);

    let _ = menu.status.set_text(format!("状态：{status_summary}"));
    let _ = menu.profile.set_text(format!(
        "当前配置：{}",
        profile_name.as_deref().unwrap_or("未选择")
    ));
    let _ = menu.toggle_proxy.set_text(presentation.action_label);
    // A profile is required to start capture, but never prevent users from
    // turning off a capture session that is already active.
    let _ = menu.toggle_proxy.set_enabled(
        profile_name.is_some()
            || presentation.capture_enabled
            || presentation.proxy_recovery_required,
    );
    let _ = menu.system_proxy.set_text(presentation.system_proxy_label);
    let _ = menu.system_proxy.set_checked(system_proxy_enabled);
    let _ = menu.tun.set_text(presentation.tun_label);
    let _ = menu.tun.set_checked(tun.enabled);
    // Lite mode treats system proxy + TUN as one transaction. Individual
    // switches are advanced controls and stay available only in Pro mode.
    let _ = menu.system_proxy.set_enabled(
        presentation.individual_controls_enabled || presentation.proxy_recovery_required,
    );
    let _ = menu.tun.set_enabled(presentation.tun_control_enabled);
    let _ = menu.restart_core.set_enabled(managed_running);
}

/// Update the base tray icon when the frontend switches between light and dark
/// themes while preserving any active routing/capture status badge on Windows
/// and Linux.
#[tauri::command]
pub(crate) async fn tray_set_theme_icon(
    app: tauri::AppHandle,
    icon_bytes: Vec<u8>,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        // Only the final small bitmap needs the main thread. Never block the
        // event loop decoding or resizing a full-resolution theme asset.
        tauri::async_runtime::spawn_blocking(move || {
            let tray = app.tray_by_id("main-tray").ok_or("tray not installed")?;
            let menu = app.state::<TrayMenuItems>();
            let mut icons = menu
                .theme_icons
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            icons.apply(icon_bytes, |image| {
                tray.set_icon(Some(image)).map_err(|e| e.to_string())
            })
        })
        .await
        .map_err(|err| err.to_string())?
    }

    #[cfg(not(target_os = "macos"))]
    {
        badge_icon::apply_theme_icon(&app, &icon_bytes)
    }
}

#[cfg(test)]
mod tests;
