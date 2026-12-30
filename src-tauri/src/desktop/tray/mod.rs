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
    menu_state: Mutex<TrayMenuSnapshot>,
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

/// Snapshot of the last applied tray menu labels, flags, and rate style so
/// periodic runtime reconciles skip redundant native menu/AppKit updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TrayMenuSnapshot {
    status_text: String,
    profile_text: String,
    toggle_proxy_text: &'static str,
    toggle_proxy_enabled: bool,
    system_proxy_text: &'static str,
    system_proxy_checked: bool,
    system_proxy_enabled: bool,
    tun_text: &'static str,
    tun_checked: bool,
    tun_enabled: bool,
    restart_core_enabled: bool,
    rate_style: Option<rate::TrayRateStyle>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct TrayMenuDiff {
    pub(super) status_text: Option<String>,
    pub(super) profile_text: Option<String>,
    pub(super) toggle_proxy_text: Option<&'static str>,
    pub(super) toggle_proxy_enabled: Option<bool>,
    pub(super) system_proxy_text: Option<&'static str>,
    pub(super) system_proxy_checked: Option<bool>,
    pub(super) system_proxy_enabled: Option<bool>,
    pub(super) tun_text: Option<&'static str>,
    pub(super) tun_checked: Option<bool>,
    pub(super) tun_enabled: Option<bool>,
    pub(super) restart_core_enabled: Option<bool>,
    pub(super) rate_style: Option<rate::TrayRateStyle>,
}

impl TrayMenuSnapshot {
    pub(super) fn initial() -> Self {
        Self {
            status_text: "状态：正在初始化".to_string(),
            profile_text: "当前配置：读取中".to_string(),
            toggle_proxy_text: "开启代理",
            toggle_proxy_enabled: false,
            system_proxy_text: "系统代理",
            system_proxy_checked: false,
            system_proxy_enabled: false,
            tun_text: "TUN 模式",
            tun_checked: false,
            tun_enabled: false,
            restart_core_enabled: false,
            // Force the first real runtime sync to publish the initial style.
            rate_style: None,
        }
    }

    pub(super) fn update(&mut self, next: Self) -> TrayMenuDiff {
        let mut diff = TrayMenuDiff::default();
        if self.status_text != next.status_text {
            self.status_text = next.status_text.clone();
            diff.status_text = Some(next.status_text);
        }
        if self.profile_text != next.profile_text {
            self.profile_text = next.profile_text.clone();
            diff.profile_text = Some(next.profile_text);
        }
        if self.toggle_proxy_text != next.toggle_proxy_text {
            self.toggle_proxy_text = next.toggle_proxy_text;
            diff.toggle_proxy_text = Some(next.toggle_proxy_text);
        }
        if self.toggle_proxy_enabled != next.toggle_proxy_enabled {
            self.toggle_proxy_enabled = next.toggle_proxy_enabled;
            diff.toggle_proxy_enabled = Some(next.toggle_proxy_enabled);
        }
        if self.system_proxy_text != next.system_proxy_text {
            self.system_proxy_text = next.system_proxy_text;
            diff.system_proxy_text = Some(next.system_proxy_text);
        }
        if self.system_proxy_checked != next.system_proxy_checked {
            self.system_proxy_checked = next.system_proxy_checked;
            diff.system_proxy_checked = Some(next.system_proxy_checked);
        }
        if self.system_proxy_enabled != next.system_proxy_enabled {
            self.system_proxy_enabled = next.system_proxy_enabled;
            diff.system_proxy_enabled = Some(next.system_proxy_enabled);
        }
        if self.tun_text != next.tun_text {
            self.tun_text = next.tun_text;
            diff.tun_text = Some(next.tun_text);
        }
        if self.tun_checked != next.tun_checked {
            self.tun_checked = next.tun_checked;
            diff.tun_checked = Some(next.tun_checked);
        }
        if self.tun_enabled != next.tun_enabled {
            self.tun_enabled = next.tun_enabled;
            diff.tun_enabled = Some(next.tun_enabled);
        }
        if self.restart_core_enabled != next.restart_core_enabled {
            self.restart_core_enabled = next.restart_core_enabled;
            diff.restart_core_enabled = Some(next.restart_core_enabled);
        }
        if self.rate_style != next.rate_style {
            self.rate_style = next.rate_style;
            diff.rate_style = next.rate_style;
        }
        diff
    }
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
    let (ui_mode, profile_name) = match domain.snapshot_app_and_active() {
        Ok((config, active)) => (config.ui.ui_mode, active.map(|profile| profile.name)),
        Err(_) => ("lite".to_string(), None),
    };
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

    // A profile is required to start capture, but never prevent users from
    // turning off a capture session that is already active.
    // Lite mode treats system proxy + TUN as one transaction. Individual
    // switches are advanced controls and stay available only in Pro mode.
    let next_menu = TrayMenuSnapshot {
        status_text: format!("状态：{status_summary}"),
        profile_text: format!("当前配置：{}", profile_name.as_deref().unwrap_or("未选择")),
        toggle_proxy_text: presentation.action_label,
        toggle_proxy_enabled: profile_name.is_some()
            || presentation.capture_enabled
            || presentation.proxy_recovery_required,
        system_proxy_text: presentation.system_proxy_label,
        system_proxy_checked: system_proxy_enabled,
        system_proxy_enabled: presentation.individual_controls_enabled
            || presentation.proxy_recovery_required,
        tun_text: presentation.tun_label,
        tun_checked: tun.enabled,
        tun_enabled: presentation.tun_control_enabled,
        restart_core_enabled: managed_running,
        rate_style: Some(presentation.rate_style),
    };
    let menu_diff = menu
        .menu_state
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .update(next_menu);

    if let Some(style) = menu_diff.rate_style {
        update_style(app, style);
    }
    if let Some(text) = menu_diff.status_text {
        let _ = menu.status.set_text(text);
    }
    if let Some(text) = menu_diff.profile_text {
        let _ = menu.profile.set_text(text);
    }
    if let Some(text) = menu_diff.toggle_proxy_text {
        let _ = menu.toggle_proxy.set_text(text);
    }
    if let Some(enabled) = menu_diff.toggle_proxy_enabled {
        let _ = menu.toggle_proxy.set_enabled(enabled);
    }
    if let Some(text) = menu_diff.system_proxy_text {
        let _ = menu.system_proxy.set_text(text);
    }
    if let Some(checked) = menu_diff.system_proxy_checked {
        let _ = menu.system_proxy.set_checked(checked);
    }
    if let Some(enabled) = menu_diff.system_proxy_enabled {
        let _ = menu.system_proxy.set_enabled(enabled);
    }
    if let Some(text) = menu_diff.tun_text {
        let _ = menu.tun.set_text(text);
    }
    if let Some(checked) = menu_diff.tun_checked {
        let _ = menu.tun.set_checked(checked);
    }
    if let Some(enabled) = menu_diff.tun_enabled {
        let _ = menu.tun.set_enabled(enabled);
    }
    if let Some(enabled) = menu_diff.restart_core_enabled {
        let _ = menu.restart_core.set_enabled(enabled);
    }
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
