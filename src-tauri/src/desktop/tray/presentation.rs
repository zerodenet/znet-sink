use super::rate::{TrayCaptureMode, TrayRateStyle, TrayRoutingMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TrayTunContext {
    pub(crate) enabled: bool,
    pub(crate) desired: bool,
    pub(crate) healthy: bool,
    pub(crate) confirmed: bool,
}

impl TrayTunContext {
    pub(crate) fn from_enabled(enabled: bool) -> Self {
        Self {
            enabled,
            desired: enabled,
            healthy: true,
            confirmed: true,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct TrayPresentation {
    pub(super) proxy_recovery_required: bool,
    pub(super) system_proxy_label: &'static str,
    pub(super) tun_label: &'static str,
    pub(super) status_label: &'static str,
    pub(super) action_label: &'static str,
    pub(super) capture_enabled: bool,
    pub(super) individual_controls_enabled: bool,
    pub(super) tun_control_enabled: bool,
    pub(super) rate_style: TrayRateStyle,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn tray_presentation(
    ui_mode: &str,
    running: bool,
    system_proxy_enabled: bool,
    tun_enabled: bool,
    system_proxy_owned: bool,
    proxy_status_known: bool,
    proxy_mode: Option<&str>,
) -> TrayPresentation {
    tray_presentation_with_tun(
        ui_mode,
        running,
        system_proxy_enabled,
        TrayTunContext::from_enabled(tun_enabled),
        system_proxy_owned,
        proxy_status_known,
        proxy_mode,
    )
}

pub(super) fn tray_presentation_with_tun(
    ui_mode: &str,
    running: bool,
    system_proxy_enabled: bool,
    tun: TrayTunContext,
    system_proxy_owned: bool,
    proxy_status_known: bool,
    proxy_mode: Option<&str>,
) -> TrayPresentation {
    let tun_enabled = tun.enabled;
    let tun_stopped_with_intent = running && tun.confirmed && tun.desired && !tun.enabled;
    let tun_unhealthy = running && tun.confirmed && tun.enabled && !tun.healthy;
    let lite_mode = ui_mode.eq_ignore_ascii_case("lite");
    let capture_enabled = if lite_mode {
        system_proxy_enabled || tun_enabled
    } else {
        system_proxy_enabled
    };
    let unmanaged = system_proxy_enabled && !system_proxy_owned;
    let proxy_recovery_required = unmanaged || !proxy_status_known;
    let status_label = if !proxy_status_known {
        "系统代理待确认"
    } else if unmanaged && tun_enabled {
        "TUN · 系统代理未接管"
    } else if unmanaged {
        "系统代理未接管"
    } else if system_proxy_enabled && tun_unhealthy {
        "系统代理 + TUN（异常）"
    } else if system_proxy_enabled && tun_enabled {
        "系统代理 + TUN"
    } else if system_proxy_enabled && tun_stopped_with_intent {
        "系统代理 · TUN 已停止"
    } else if tun_unhealthy {
        "TUN 运行异常"
    } else if tun_enabled {
        "TUN 运行中"
    } else if tun_stopped_with_intent {
        "TUN 已停止"
    } else if system_proxy_enabled {
        "系统代理运行中"
    } else if running {
        "待机"
    } else {
        "已停止"
    };

    let owned_proxy = running && system_proxy_enabled && system_proxy_owned && proxy_status_known;
    let active_tun = running && tun_enabled;
    let capture = match (owned_proxy, active_tun) {
        (true, true) => TrayCaptureMode::Combined,
        (false, true) => TrayCaptureMode::Tun,
        (true, false) => TrayCaptureMode::SystemProxy,
        (false, false) => TrayCaptureMode::Standby,
    };
    let individual_controls_enabled = running && !lite_mode && proxy_status_known;
    let tun_label = if running && !tun.confirmed {
        "TUN 模式（待确认）"
    } else if tun_stopped_with_intent {
        "TUN 模式（已停止，点击开启）"
    } else if tun_unhealthy {
        "TUN 模式（运行异常）"
    } else {
        "TUN 模式"
    };

    TrayPresentation {
        proxy_recovery_required,
        system_proxy_label: if !proxy_status_known {
            "系统代理（待确认）"
        } else if unmanaged {
            "系统代理（未接管）"
        } else {
            "系统代理"
        },
        tun_label,
        status_label,
        action_label: if proxy_recovery_required {
            "处理系统代理…"
        } else if capture_enabled {
            "关闭代理"
        } else {
            "开启代理"
        },
        capture_enabled,
        individual_controls_enabled,
        tun_control_enabled: individual_controls_enabled && tun.confirmed,
        rate_style: TrayRateStyle {
            routing: TrayRoutingMode::parse(proxy_mode),
            capture,
        },
    }
}

/// Compose the user-facing status summary shared by the tray menu and
/// Windows/macOS hover tooltips, prefixing the active routing mode when
/// traffic capture is running.
pub(super) fn format_tray_status_summary(presentation: &TrayPresentation) -> String {
    if presentation.rate_style.capture != TrayCaptureMode::Standby {
        if let Some(routing) = presentation.rate_style.routing {
            return format!(
                "{} · {}",
                routing.display_label(),
                presentation.status_label
            );
        }
    }
    presentation.status_label.to_string()
}
