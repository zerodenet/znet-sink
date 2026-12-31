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
    menu_state: Mutex<TrayMenuState>,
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

/// Desired tray menu labels, flags, and rate style computed from runtime state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TrayMenuSnapshot {
    pub(super) status_text: String,
    pub(super) profile_text: String,
    pub(super) toggle_proxy_text: &'static str,
    pub(super) toggle_proxy_enabled: bool,
    pub(super) system_proxy_text: &'static str,
    pub(super) system_proxy_checked: bool,
    pub(super) system_proxy_enabled: bool,
    pub(super) tun_text: &'static str,
    pub(super) tun_checked: bool,
    pub(super) tun_enabled: bool,
    pub(super) restart_core_enabled: bool,
    pub(super) rate_style: rate::TrayRateStyle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct TrayMenuVersions {
    pub(super) status_text: u64,
    pub(super) profile_text: u64,
    pub(super) toggle_proxy_text: u64,
    pub(super) toggle_proxy_enabled: u64,
    pub(super) system_proxy_text: u64,
    pub(super) system_proxy_checked: u64,
    pub(super) system_proxy_enabled: u64,
    pub(super) tun_text: u64,
    pub(super) tun_checked: u64,
    pub(super) tun_enabled: u64,
    pub(super) restart_core_enabled: u64,
    pub(super) rate_style: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CachedField<T> {
    value: Option<T>,
    version: u64,
}

impl<T: PartialEq> CachedField<T> {
    fn known(value: T) -> Self {
        Self {
            value: Some(value),
            version: 0,
        }
    }

    fn unknown() -> Self {
        Self {
            value: None,
            version: 0,
        }
    }

    fn invalidate(&mut self) {
        self.value = None;
        self.version = self.version.wrapping_add(1);
    }

    fn diff_with<U>(&self, next: &T, project: impl FnOnce(&T) -> U) -> (Option<U>, u64) {
        let emit = if self.value.as_ref() != Some(next) {
            Some(project(next))
        } else {
            None
        };
        (emit, self.version)
    }

    fn commit(&mut self, written: T, observed_version: u64) {
        let matched = self.version == observed_version;
        self.version = self.version.wrapping_add(1);
        if matched {
            self.value = Some(written);
        } else {
            // A concurrent click or setter committed between diff and commit;
            // this late native write may have overwritten it, so clear the
            // cached value and let the next reconcile recalibrate.
            self.value = None;
        }
    }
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

impl TrayMenuDiff {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct TrayMenuApplied {
    pub(super) status_text: bool,
    pub(super) profile_text: bool,
    pub(super) toggle_proxy_text: bool,
    pub(super) toggle_proxy_enabled: bool,
    pub(super) system_proxy_text: bool,
    pub(super) system_proxy_checked: bool,
    pub(super) system_proxy_enabled: bool,
    pub(super) tun_text: bool,
    pub(super) tun_checked: bool,
    pub(super) tun_enabled: bool,
    pub(super) restart_core_enabled: bool,
    pub(super) rate_style: bool,
}

/// Last confirmed-applied native tray menu state.
///
/// Native setters run outside the mutex to avoid holding locks across main
/// thread UI calls. Each field carries a monotonic version advanced on both
/// check-item clicks and successful commits: if a concurrent click or writer
/// changed the version between `diff` and `commit_applied`, the field is reset
/// to unknown (`None`) so the next reconcile always restores the real OS state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TrayMenuState {
    status_text: CachedField<String>,
    profile_text: CachedField<String>,
    toggle_proxy_text: CachedField<&'static str>,
    toggle_proxy_enabled: CachedField<bool>,
    system_proxy_text: CachedField<&'static str>,
    system_proxy_checked: CachedField<bool>,
    system_proxy_enabled: CachedField<bool>,
    tun_text: CachedField<&'static str>,
    tun_checked: CachedField<bool>,
    tun_enabled: CachedField<bool>,
    restart_core_enabled: CachedField<bool>,
    rate_style: CachedField<rate::TrayRateStyle>,
}

impl TrayMenuState {
    pub(super) fn initial() -> Self {
        Self {
            status_text: CachedField::known("状态：正在初始化".to_string()),
            profile_text: CachedField::known("当前配置：读取中".to_string()),
            toggle_proxy_text: CachedField::known("开启代理"),
            toggle_proxy_enabled: CachedField::known(false),
            system_proxy_text: CachedField::known("系统代理"),
            system_proxy_checked: CachedField::known(false),
            system_proxy_enabled: CachedField::known(false),
            tun_text: CachedField::known("TUN 模式"),
            tun_checked: CachedField::known(false),
            tun_enabled: CachedField::known(false),
            restart_core_enabled: CachedField::known(false),
            // Force the first real runtime sync to publish the initial style.
            rate_style: CachedField::unknown(),
        }
    }

    pub(super) fn invalidate_check_item(&mut self, item_id: &str) {
        match item_id {
            "toggle_system_proxy" => self.system_proxy_checked.invalidate(),
            "toggle_tun" => self.tun_checked.invalidate(),
            _ => {}
        }
    }

    #[cfg(any(not(target_os = "macos"), test))]
    pub(super) fn invalidate_rate_style(&mut self) {
        self.rate_style.invalidate();
    }

    pub(super) fn diff(&self, next: &TrayMenuSnapshot) -> (TrayMenuDiff, TrayMenuVersions) {
        let (status_text, v_status_text) =
            self.status_text.diff_with(&next.status_text, Clone::clone);
        let (profile_text, v_profile_text) = self
            .profile_text
            .diff_with(&next.profile_text, Clone::clone);
        let (toggle_proxy_text, v_toggle_proxy_text) = self
            .toggle_proxy_text
            .diff_with(&next.toggle_proxy_text, |v| *v);
        let (toggle_proxy_enabled, v_toggle_proxy_enabled) = self
            .toggle_proxy_enabled
            .diff_with(&next.toggle_proxy_enabled, |v| *v);
        let (system_proxy_text, v_system_proxy_text) = self
            .system_proxy_text
            .diff_with(&next.system_proxy_text, |v| *v);
        let (system_proxy_checked, v_system_proxy_checked) = self
            .system_proxy_checked
            .diff_with(&next.system_proxy_checked, |v| *v);
        let (system_proxy_enabled, v_system_proxy_enabled) = self
            .system_proxy_enabled
            .diff_with(&next.system_proxy_enabled, |v| *v);
        let (tun_text, v_tun_text) = self.tun_text.diff_with(&next.tun_text, |v| *v);
        let (tun_checked, v_tun_checked) = self.tun_checked.diff_with(&next.tun_checked, |v| *v);
        let (tun_enabled, v_tun_enabled) = self.tun_enabled.diff_with(&next.tun_enabled, |v| *v);
        let (restart_core_enabled, v_restart_core_enabled) = self
            .restart_core_enabled
            .diff_with(&next.restart_core_enabled, |v| *v);
        let (rate_style, v_rate_style) = self.rate_style.diff_with(&next.rate_style, |v| *v);

        (
            TrayMenuDiff {
                status_text,
                profile_text,
                toggle_proxy_text,
                toggle_proxy_enabled,
                system_proxy_text,
                system_proxy_checked,
                system_proxy_enabled,
                tun_text,
                tun_checked,
                tun_enabled,
                restart_core_enabled,
                rate_style,
            },
            TrayMenuVersions {
                status_text: v_status_text,
                profile_text: v_profile_text,
                toggle_proxy_text: v_toggle_proxy_text,
                toggle_proxy_enabled: v_toggle_proxy_enabled,
                system_proxy_text: v_system_proxy_text,
                system_proxy_checked: v_system_proxy_checked,
                system_proxy_enabled: v_system_proxy_enabled,
                tun_text: v_tun_text,
                tun_checked: v_tun_checked,
                tun_enabled: v_tun_enabled,
                restart_core_enabled: v_restart_core_enabled,
                rate_style: v_rate_style,
            },
        )
    }

    pub(super) fn commit_applied(
        &mut self,
        next: &TrayMenuSnapshot,
        applied: &TrayMenuApplied,
        versions: TrayMenuVersions,
    ) {
        if applied.status_text {
            self.status_text
                .commit(next.status_text.clone(), versions.status_text);
        }
        if applied.profile_text {
            self.profile_text
                .commit(next.profile_text.clone(), versions.profile_text);
        }
        if applied.toggle_proxy_text {
            self.toggle_proxy_text
                .commit(next.toggle_proxy_text, versions.toggle_proxy_text);
        }
        if applied.toggle_proxy_enabled {
            self.toggle_proxy_enabled
                .commit(next.toggle_proxy_enabled, versions.toggle_proxy_enabled);
        }
        if applied.system_proxy_text {
            self.system_proxy_text
                .commit(next.system_proxy_text, versions.system_proxy_text);
        }
        if applied.system_proxy_checked {
            self.system_proxy_checked
                .commit(next.system_proxy_checked, versions.system_proxy_checked);
        }
        if applied.system_proxy_enabled {
            self.system_proxy_enabled
                .commit(next.system_proxy_enabled, versions.system_proxy_enabled);
        }
        if applied.tun_text {
            self.tun_text.commit(next.tun_text, versions.tun_text);
        }
        if applied.tun_checked {
            self.tun_checked
                .commit(next.tun_checked, versions.tun_checked);
        }
        if applied.tun_enabled {
            self.tun_enabled
                .commit(next.tun_enabled, versions.tun_enabled);
        }
        if applied.restart_core_enabled {
            self.restart_core_enabled
                .commit(next.restart_core_enabled, versions.restart_core_enabled);
        }
        if applied.rate_style {
            self.rate_style.commit(next.rate_style, versions.rate_style);
        }
    }
}

pub(super) fn invalidate_check_item(app: &tauri::AppHandle, item_id: &str) {
    let Some(menu) = app.try_state::<TrayMenuItems>() else {
        return;
    };
    menu.menu_state
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .invalidate_check_item(item_id);
}

#[cfg(not(target_os = "macos"))]
pub(super) fn invalidate_rate_style(app: &tauri::AppHandle) {
    let Some(menu) = app.try_state::<TrayMenuItems>() else {
        return;
    };
    menu.menu_state
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .invalidate_rate_style();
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
        rate_style: presentation.rate_style,
    };
    let (menu_diff, versions) = menu
        .menu_state
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .diff(&next_menu);
    if menu_diff.is_empty() {
        return;
    }

    let mut applied = TrayMenuApplied::default();
    if let Some(style) = menu_diff.rate_style {
        applied.rate_style = update_style(app, style);
    }
    if let Some(text) = menu_diff.status_text {
        applied.status_text = menu.status.set_text(text).is_ok();
    }
    if let Some(text) = menu_diff.profile_text {
        applied.profile_text = menu.profile.set_text(text).is_ok();
    }
    if let Some(text) = menu_diff.toggle_proxy_text {
        applied.toggle_proxy_text = menu.toggle_proxy.set_text(text).is_ok();
    }
    if let Some(enabled) = menu_diff.toggle_proxy_enabled {
        applied.toggle_proxy_enabled = menu.toggle_proxy.set_enabled(enabled).is_ok();
    }
    if let Some(text) = menu_diff.system_proxy_text {
        applied.system_proxy_text = menu.system_proxy.set_text(text).is_ok();
    }
    if let Some(checked) = menu_diff.system_proxy_checked {
        applied.system_proxy_checked = menu.system_proxy.set_checked(checked).is_ok();
    }
    if let Some(enabled) = menu_diff.system_proxy_enabled {
        applied.system_proxy_enabled = menu.system_proxy.set_enabled(enabled).is_ok();
    }
    if let Some(text) = menu_diff.tun_text {
        applied.tun_text = menu.tun.set_text(text).is_ok();
    }
    if let Some(checked) = menu_diff.tun_checked {
        applied.tun_checked = menu.tun.set_checked(checked).is_ok();
    }
    if let Some(enabled) = menu_diff.tun_enabled {
        applied.tun_enabled = menu.tun.set_enabled(enabled).is_ok();
    }
    if let Some(enabled) = menu_diff.restart_core_enabled {
        applied.restart_core_enabled = menu.restart_core.set_enabled(enabled).is_ok();
    }

    menu.menu_state
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .commit_applied(&next_menu, &applied, versions);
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
