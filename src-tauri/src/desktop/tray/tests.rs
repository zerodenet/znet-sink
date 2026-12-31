use super::badge_icon::{
    render_badged_rgba, resolve_badge_visual, BadgeCommitOutcome, BadgePrepare, TrayBadgeIconState,
    TrayIconBase,
};
use super::environment::{proxy_environment_command, proxy_environment_no_proxy};
use super::presentation::{format_tray_status_summary, tray_presentation};
use super::rate::{
    compute_stacked_layout, format_single_line_rate_title, format_tray_menu_rate, format_tray_rate,
    format_tray_tooltip, TrayCaptureMode, TrayLiveDiff, TrayLiveState, TrayRateStyle,
    TrayRoutingMode,
};
use crate::models::app_config::default_proxy_bypass;

#[test]
fn copied_proxy_environment_uses_http_and_socks_endpoints() {
    let command = proxy_environment_command("127.0.0.1", 7890, &default_proxy_bypass());

    assert!(command.contains("HTTP_PROXY"));
    assert!(command.contains("http://127.0.0.1:7890"));
    assert!(command.contains("ALL_PROXY"));
    assert!(command.contains("socks5h://127.0.0.1:7890"));
    assert!(command.contains("NO_PROXY"));
    assert!(command.contains("192.168.0.0/16"));
    assert!(command.contains("10.0.0.0/8"));
}

#[test]
fn terminal_no_proxy_converts_windows_lan_wildcards_to_cidr() {
    let bypass = vec![
        "<local>".to_string(),
        "127.*".to_string(),
        "[::1]".to_string(),
        "172.16.*".to_string(),
        "192.168.*".to_string(),
        "intranet.example".to_string(),
    ];

    assert_eq!(
        proxy_environment_no_proxy(&bypass),
        "localhost,127.0.0.0/8,::1,172.16.0.0/16,192.168.0.0/16,intranet.example"
    );
}

#[test]
fn lite_tray_treats_partial_capture_as_an_active_session() {
    let presentation = tray_presentation("lite", true, false, true, false, true, Some("rule"));

    assert_eq!(presentation.status_label, "TUN 运行中");
    assert_eq!(
        format_tray_status_summary(&presentation),
        "规则模式 · TUN 运行中"
    );
    assert_eq!(presentation.action_label, "关闭代理");
    assert!(!presentation.individual_controls_enabled);
    assert_eq!(
        presentation.rate_style,
        TrayRateStyle {
            routing: Some(TrayRoutingMode::Rule),
            capture: TrayCaptureMode::Tun,
        }
    );
}

#[test]
fn pro_tray_keeps_tun_and_system_proxy_independent() {
    let presentation = tray_presentation("pro", true, false, true, false, true, Some("global"));

    assert_eq!(presentation.status_label, "TUN 运行中");
    assert_eq!(
        format_tray_status_summary(&presentation),
        "全局模式 · TUN 运行中"
    );
    assert_eq!(presentation.action_label, "开启代理");
    assert!(presentation.individual_controls_enabled);
    assert_eq!(
        presentation.rate_style,
        TrayRateStyle {
            routing: Some(TrayRoutingMode::Global),
            capture: TrayCaptureMode::Tun,
        }
    );
}

#[test]
fn tray_reports_combined_capture_and_stopped_states() {
    let combined = tray_presentation("pro", true, true, true, true, true, Some("direct"));
    let stopped = tray_presentation("lite", false, false, false, false, true, Some("rule"));
    let standby = tray_presentation("pro", true, false, false, false, true, Some("rule"));

    assert_eq!(combined.status_label, "系统代理 + TUN");
    assert_eq!(
        format_tray_status_summary(&combined),
        "直连模式 · 系统代理 + TUN"
    );
    assert_eq!(combined.action_label, "关闭代理");
    assert_eq!(
        combined.rate_style,
        TrayRateStyle {
            routing: Some(TrayRoutingMode::Direct),
            capture: TrayCaptureMode::Combined,
        }
    );

    assert_eq!(stopped.status_label, "已停止");
    assert_eq!(format_tray_status_summary(&stopped), "已停止");
    assert_eq!(stopped.action_label, "开启代理");
    assert_eq!(stopped.rate_style.capture, TrayCaptureMode::Standby);

    assert_eq!(standby.status_label, "待机");
    assert_eq!(format_tray_status_summary(&standby), "待机");
    assert_eq!(standby.rate_style.capture, TrayCaptureMode::Standby);
}

#[test]
fn unmanaged_proxy_is_visible_but_requires_explicit_recovery_in_both_modes() {
    for mode in ["lite", "pro"] {
        for running in [false, true] {
            let view = tray_presentation(mode, running, true, false, false, true, Some("rule"));
            assert_eq!(view.status_label, "系统代理未接管");
            assert_eq!(view.system_proxy_label, "系统代理（未接管）");
            assert_eq!(view.action_label, "处理系统代理…");
            assert!(view.proxy_recovery_required);
            assert_eq!(view.rate_style.capture, TrayCaptureMode::Standby);
        }
    }
}

#[test]
fn unmanaged_proxy_does_not_hide_a_running_tun() {
    let view = tray_presentation("pro", true, true, true, false, true, Some("rule"));
    assert_eq!(view.status_label, "TUN · 系统代理未接管");
    assert_eq!(
        format_tray_status_summary(&view),
        "规则模式 · TUN · 系统代理未接管"
    );
    assert!(view.proxy_recovery_required);
    assert!(view.individual_controls_enabled);
    assert_eq!(view.rate_style.capture, TrayCaptureMode::Tun);
}

#[test]
fn unavailable_proxy_observation_is_not_reported_as_managed_or_off() {
    for enabled in [false, true] {
        let view = tray_presentation("pro", true, enabled, false, true, false, Some("rule"));
        assert_eq!(view.status_label, "系统代理待确认");
        assert_eq!(view.system_proxy_label, "系统代理（待确认）");
        assert!(view.proxy_recovery_required);
        assert!(!view.individual_controls_enabled);
        assert_eq!(view.rate_style.capture, TrayCaptureMode::Standby);
    }
}

#[test]
fn tray_tun_context_surfaces_stopped_intent_unhealthy_and_unconfirmed_states() {
    use super::presentation::{tray_presentation_with_tun, TrayTunContext};

    // Saved ON but runtime stopped -> clear status & clickable enable label, unchecked
    let stopped_intent = tray_presentation_with_tun(
        "pro",
        true,
        true,
        TrayTunContext {
            enabled: false,
            desired: true,
            healthy: false,
            confirmed: true,
        },
        true,
        true,
        Some("rule"),
    );
    assert_eq!(stopped_intent.status_label, "系统代理 · TUN 已停止");
    assert_eq!(stopped_intent.tun_label, "TUN 模式（已停止，点击开启）");
    assert!(stopped_intent.tun_control_enabled);

    // Running but unhealthy -> clear anomaly status (both with and without system proxy)
    let unhealthy_both = tray_presentation_with_tun(
        "pro",
        true,
        true,
        TrayTunContext {
            enabled: true,
            desired: true,
            healthy: false,
            confirmed: true,
        },
        true,
        true,
        Some("rule"),
    );
    assert_eq!(unhealthy_both.status_label, "系统代理 + TUN（异常）");
    assert_eq!(unhealthy_both.tun_label, "TUN 模式（运行异常）");
    assert!(unhealthy_both.tun_control_enabled);

    let unhealthy_tun_only = tray_presentation_with_tun(
        "pro",
        true,
        false,
        TrayTunContext {
            enabled: true,
            desired: true,
            healthy: false,
            confirmed: true,
        },
        false,
        true,
        Some("rule"),
    );
    assert_eq!(unhealthy_tun_only.status_label, "TUN 运行异常");
    assert_eq!(unhealthy_tun_only.tun_label, "TUN 模式（运行异常）");

    // Unconfirmed TUN status -> disables TUN toggle so user cannot blindly mutate
    let unconfirmed = tray_presentation_with_tun(
        "pro",
        true,
        true,
        TrayTunContext {
            enabled: false,
            desired: true,
            healthy: false,
            confirmed: false,
        },
        true,
        true,
        Some("rule"),
    );
    assert_eq!(unconfirmed.tun_label, "TUN 模式（待确认）");
    assert!(!unconfirmed.tun_control_enabled);
}

#[test]
fn tray_rate_format_uses_compact_unified_precision_without_trailing_zeros() {
    assert_eq!(format_tray_rate(0), "0 B/s");
    assert_eq!(format_tray_rate(143), "143 B/s");
    assert_eq!(format_tray_rate(512), "512 B/s");
    assert_eq!(format_tray_rate(999), "999 B/s");
    assert_eq!(format_tray_rate(1_000), "1 KB/s");
    assert_eq!(format_tray_rate(1_200), "1.2 KB/s");
    assert_eq!(format_tray_rate(3_680), "3.7 KB/s");
    assert_eq!(format_tray_rate(13_000), "13 KB/s");
    assert_eq!(format_tray_rate(32_000), "32 KB/s");
    assert_eq!(format_tray_rate(84_200), "84.2 KB/s");
    assert_eq!(format_tray_rate(99_949), "99.9 KB/s");
    assert_eq!(format_tray_rate(99_950), "100 KB/s");
    assert_eq!(format_tray_rate(999_499), "999 KB/s");
    assert_eq!(format_tray_rate(999_500), "1 MB/s");
    assert_eq!(format_tray_rate(2_300_000), "2.3 MB/s");
    assert_eq!(format_tray_rate(12_600_000), "12.6 MB/s");
    assert_eq!(format_tray_rate(84_000_000), "84 MB/s");
    assert_eq!(format_tray_rate(99_950_000), "100 MB/s");
    assert_eq!(format_tray_rate(999_499_999), "999 MB/s");
    assert_eq!(format_tray_rate(999_500_000), "1 GB/s");
    assert_eq!(format_tray_rate(1_250_000_000), "1.3 GB/s");
    assert_eq!(format_tray_rate(12_500_000_000), "12.5 GB/s");
}

#[test]
fn single_line_tray_title_orders_upload_before_download() {
    assert_eq!(
        format_single_line_rate_title(3_680, 13_000),
        "↑ 3.7 KB/s  ↓ 13 KB/s"
    );
}

#[test]
fn stacked_rate_layout_keeps_arrow_closer_to_value_than_to_icon() {
    let flipped = compute_stacked_layout(22.0, Some(28.0), 5.5, 44.0, true);
    // arrow_glyph = ceil(5.5) = 6.0, arrow_width = 10.0
    // The cell adds its own 2pt inset to the visible start of each label.
    assert_eq!(flipped.arrow_x, 38.0);
    assert_eq!(flipped.arrow_width, 10.0);
    assert_eq!(flipped.value_x, 44.5);
    assert_eq!(flipped.value_width, 48.0);
    let icon_to_arrow = (flipped.arrow_x + 2.0) - 28.0;
    let arrow_to_value = (flipped.value_x + 2.0) - (flipped.arrow_x + 2.0 + 6.0);
    assert_eq!(icon_to_arrow, 12.0);
    assert!(
        arrow_to_value < icon_to_arrow,
        "arrow-to-value gap ({arrow_to_value}) must be noticeably tighter than icon-to-arrow ({icon_to_arrow})"
    );
    assert_eq!(flipped.up_y, 1.0);
    assert_eq!(flipped.down_y, 10.0);
    assert_eq!(flipped.field_height, 10.0);

    let tall = compute_stacked_layout(37.0, Some(28.0), 5.5, 44.0, true);
    assert_eq!(tall.up_y, 9.0);
    assert_eq!(tall.down_y, 18.0);

    let unflipped = compute_stacked_layout(22.0, None, 4.0, 38.0, false);
    assert_eq!(unflipped.arrow_x, 38.0);
    assert_eq!(unflipped.arrow_width, 9.0);
    assert_eq!(unflipped.value_width, 46.0);
    assert_eq!(unflipped.up_y, 11.0);
    assert_eq!(unflipped.down_y, 2.0);
}

#[test]
fn tray_tooltip_and_menu_keep_status_and_rates_synchronized_across_platforms() {
    assert_eq!(format_tray_menu_rate(None), "速率：—");
    assert_eq!(
        format_tray_menu_rate(Some((3_680, 13_000))),
        "速率：↑ 3.7 KB/s  ↓ 13 KB/s"
    );
    assert_eq!(format_tray_tooltip("已停止", None), "ZNet Sink · 已停止");
    assert_eq!(
        format_tray_tooltip("规则模式 · 系统代理运行中", Some((3_680, 13_000))),
        "ZNet Sink · 规则模式 · 系统代理运行中\n↑ 3.7 KB/s\n↓ 13 KB/s"
    );

    // Windows NOTIFYICONDATAW.szTip holds 127 UTF-16 code units plus NUL.
    let longest_tooltip = format_tray_tooltip(
        "规则模式 · TUN · 系统代理未接管",
        Some((999_499_999, 999_499_999)),
    );
    assert!(
        longest_tooltip.encode_utf16().count() < 128,
        "tooltip must stay well within the Win32 szTip limit: {longest_tooltip}"
    );

    let mut live = TrayLiveState::new("已停止");
    assert_eq!(live.set_status("已停止"), TrayLiveDiff::default());

    let rate_diff = live.set_rates(3_680, 13_000);
    assert_eq!(
        rate_diff,
        TrayLiveDiff {
            tooltip: Some("ZNet Sink · 已停止\n↑ 3.7 KB/s\n↓ 13 KB/s".to_string()),
            menu_rate_text: Some("速率：↑ 3.7 KB/s  ↓ 13 KB/s".to_string()),
            panel_title: Some("↑ 3.7 KB/s  ↓ 13 KB/s".to_string()),
        }
    );

    // Repeating the same rate tick must emit no redundant native updates.
    assert_eq!(live.set_rates(3_680, 13_000), TrayLiveDiff::default());

    // Updating proxy status must preserve active speed lines in the tooltip.
    let status_diff = live.set_status("规则模式 · 系统代理 + TUN");
    assert_eq!(
        status_diff,
        TrayLiveDiff {
            tooltip: Some(
                "ZNet Sink · 规则模式 · 系统代理 + TUN\n↑ 3.7 KB/s\n↓ 13 KB/s".to_string()
            ),
            menu_rate_text: None,
            panel_title: None,
        }
    );

    // Clearing rates restores status-only tooltip, idle menu text, and empty panel label.
    let clear_diff = live.clear_rates();
    assert_eq!(
        clear_diff,
        TrayLiveDiff {
            tooltip: Some("ZNet Sink · 规则模式 · 系统代理 + TUN".to_string()),
            menu_rate_text: Some("速率：—".to_string()),
            panel_title: Some(String::new()),
        }
    );
    assert_eq!(live.clear_rates(), TrayLiveDiff::default());
}

#[test]
fn tray_rate_display_toggle_hides_and_restores_rates_immediately() {
    let mut live = TrayLiveState::with_rate_display("规则模式 · 系统代理运行中", true);
    let _ = live.set_rates(3_680, 13_000);

    // Turning off rate display immediately reverts tooltip/menu/panel to icon-only status.
    let (hide_diff, hidden_rates) = live.set_rate_display_enabled(false);
    assert_eq!(hidden_rates, None);
    assert_eq!(
        hide_diff,
        TrayLiveDiff {
            tooltip: Some("ZNet Sink · 规则模式 · 系统代理运行中".to_string()),
            menu_rate_text: Some("速率：—".to_string()),
            panel_title: Some(String::new()),
        }
    );

    // Incoming samples while hidden stay cached internally without emitting UI updates.
    assert_eq!(live.set_rates(12_300, 45_600), TrayLiveDiff::default());

    // Re-enabling immediately restores the latest cached rate without waiting for another tick.
    let (show_diff, restored_rates) = live.set_rate_display_enabled(true);
    assert_eq!(restored_rates, Some((12_300, 45_600)));
    assert_eq!(
        show_diff,
        TrayLiveDiff {
            tooltip: Some(
                "ZNet Sink · 规则模式 · 系统代理运行中\n↑ 12.3 KB/s\n↓ 45.6 KB/s".to_string()
            ),
            menu_rate_text: Some("速率：↑ 12.3 KB/s  ↓ 45.6 KB/s".to_string()),
            panel_title: Some("↑ 12.3 KB/s  ↓ 45.6 KB/s".to_string()),
        }
    );
}

#[test]
fn cross_platform_badge_icon_composites_scheme_b_v2_and_preserves_theme_swaps() {
    let dark_base = TrayIconBase::from_rgba(vec![0; 64 * 64 * 4], 64, 64).unwrap();
    let oversized = TrayIconBase::from_rgba(vec![200; 256 * 256 * 4], 256, 256).unwrap();
    assert_eq!((oversized.width, oversized.height), (64, 64));

    let standby = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::Standby,
    };
    let rule_single = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::SystemProxy,
    };
    let rule_combined = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::Combined,
    };
    let global_single = TrayRateStyle {
        routing: Some(TrayRoutingMode::Global),
        capture: TrayCaptureMode::SystemProxy,
    };
    let direct_single = TrayRateStyle {
        routing: Some(TrayRoutingMode::Direct),
        capture: TrayCaptureMode::Tun,
    };

    assert!(!resolve_badge_visual(standby).visible);
    assert_eq!(resolve_badge_visual(rule_single).color_hex, 0x00_7A_FF);
    assert!(!resolve_badge_visual(rule_single).combined);
    assert_eq!(resolve_badge_visual(rule_combined).color_hex, 0x06_B6_D4);
    assert!(resolve_badge_visual(rule_combined).combined);
    assert_eq!(resolve_badge_visual(global_single).color_hex, 0xA8_55_F7);
    assert_eq!(resolve_badge_visual(direct_single).color_hex, 0x22_C5_5E);

    // Standby leaves base RGBA untouched.
    let (standby_rgba, _, _) = render_badged_rgba(&dark_base, standby);
    assert_eq!(standby_rgba, dark_base.rgba);

    // Rule single draws a vivid blue center in the bottom-right corner.
    let (rule_rgba, w, h) = render_badged_rgba(&dark_base, rule_single);
    assert_eq!((w, h), (64, 64));
    let scale = 64.0_f64 / 18.0_f64;
    let cx = ((64.0_f64 - 3.3 * scale).min(64.0_f64 - 3.3 * scale - 0.5) as usize).min(63);
    let cy = ((64.0_f64 - 3.1 * scale).min(64.0_f64 - 3.3 * scale - 0.5) as usize).min(63);
    let center_idx = (cy * 64 + cx) * 4;
    assert_eq!(rule_rgba[center_idx], 0x00);
    assert_eq!(rule_rgba[center_idx + 1], 0x7A);
    assert_eq!(rule_rgba[center_idx + 2], 0xFF);
    assert_eq!(rule_rgba[center_idx + 3], 0xFF);

    // Combined mode draws a crisp white bullseye core at the exact badge center.
    let (comb_rgba, _, _) = render_badged_rgba(&dark_base, rule_combined);
    let comb_cx = ((64.0_f64 - (2.85 + 0.85) * scale - 0.5).floor() as usize).min(63);
    let comb_cy = comb_cx;
    let comb_idx = (comb_cy * 64 + comb_cx) * 4;
    assert!(comb_rgba[comb_idx] > 240);
    assert!(comb_rgba[comb_idx + 1] > 240);
    assert!(comb_rgba[comb_idx + 2] > 240);

    // State deduplicates repeated styles after confirmed commit and re-composites after a theme icon swap.
    let mut state = TrayBadgeIconState::new(Some(dark_base));
    let job = match state.prepare_style(rule_single) {
        BadgePrepare::Render(job) => job,
        other => panic!("expected render job on initial style, got {other:?}"),
    };
    assert_eq!(
        state.commit(job.ticket(), true),
        BadgeCommitOutcome::Committed
    );
    assert_eq!(state.prepare_style(rule_single), BadgePrepare::UpToDate);
    let swap_job = match state.prepare_base(oversized.clone()) {
        BadgePrepare::Render(job) => job,
        other => panic!("expected re-render on theme swap, got {other:?}"),
    };
    let after_theme_swap = swap_job.render();
    assert_ne!(after_theme_swap.0, vec![200; 64 * 64 * 4]);
    assert_eq!(
        state.commit(swap_job.ticket(), true),
        BadgeCommitOutcome::Committed
    );
    assert_eq!(state.prepare_base(oversized), BadgePrepare::UpToDate);
}

#[test]
fn tray_reflects_unknown_degraded_and_forwarding_blocked_health_while_keeping_controls_operable() {
    use super::presentation::{tray_presentation_with_health, TrayKernelHealth, TrayTunContext};

    let tun_on = TrayTunContext::from_enabled(true);

    // Scenario 10/11: unknown / ping-only health -> explicit 待确认, controls remain enabled.
    let unknown = tray_presentation_with_health(
        "pro",
        true,
        true,
        tun_on,
        true,
        true,
        Some("rule"),
        TrayKernelHealth::Unknown,
    );
    assert_eq!(unknown.status_label, "系统代理 + TUN（健康待确认）");
    assert!(unknown.individual_controls_enabled);
    assert!(unknown.tun_control_enabled);

    // Scenario 12: forwarding blocked -> explicit 转发受限, IPC controls remain enabled.
    let blocked = tray_presentation_with_health(
        "pro",
        true,
        true,
        tun_on,
        true,
        true,
        Some("rule"),
        TrayKernelHealth::ForwardingBlocked,
    );
    assert_eq!(blocked.status_label, "系统代理 + TUN（转发受限）");
    assert!(blocked.individual_controls_enabled);
    assert!(blocked.tun_control_enabled);

    // Scenario 13: localized degradation with forwarding ready -> 运行降级.
    let degraded = tray_presentation_with_health(
        "pro",
        true,
        true,
        tun_on,
        true,
        true,
        Some("rule"),
        TrayKernelHealth::Degraded,
    );
    assert_eq!(degraded.status_label, "系统代理 + TUN（运行降级）");
    assert!(degraded.individual_controls_enabled);
    assert!(degraded.tun_control_enabled);
}

#[test]
fn tray_menu_snapshot_deduplicates_unchanged_reconciles_and_emits_only_changed_fields() {
    use super::{TrayMenuApplied, TrayMenuDiff, TrayMenuSnapshot, TrayMenuState};

    fn apply_all(state: &mut TrayMenuState, next: &TrayMenuSnapshot) -> TrayMenuDiff {
        let (diff, epochs) = state.diff(next);
        let applied = TrayMenuApplied {
            status_text: diff.status_text.is_some(),
            profile_text: diff.profile_text.is_some(),
            toggle_proxy_text: diff.toggle_proxy_text.is_some(),
            toggle_proxy_enabled: diff.toggle_proxy_enabled.is_some(),
            system_proxy_text: diff.system_proxy_text.is_some(),
            system_proxy_checked: diff.system_proxy_checked.is_some(),
            system_proxy_enabled: diff.system_proxy_enabled.is_some(),
            tun_text: diff.tun_text.is_some(),
            tun_checked: diff.tun_checked.is_some(),
            tun_enabled: diff.tun_enabled.is_some(),
            restart_core_enabled: diff.restart_core_enabled.is_some(),
            rate_style: diff.rate_style.is_some(),
        };
        state.commit_applied(next, &applied, epochs);
        diff
    }

    let mut state = TrayMenuState::initial();
    let rule_proxy = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::SystemProxy,
    };
    let active = TrayMenuSnapshot {
        status_text: "状态：规则模式 · 系统代理运行中".to_string(),
        profile_text: "当前配置：默认".to_string(),
        toggle_proxy_text: "关闭代理",
        toggle_proxy_enabled: true,
        system_proxy_text: "系统代理",
        system_proxy_checked: true,
        system_proxy_enabled: true,
        tun_text: "TUN 模式",
        tun_checked: false,
        tun_enabled: true,
        restart_core_enabled: true,
        rate_style: rule_proxy,
    };

    let first = apply_all(&mut state, &active);
    assert_eq!(
        first,
        TrayMenuDiff {
            status_text: Some("状态：规则模式 · 系统代理运行中".to_string()),
            profile_text: Some("当前配置：默认".to_string()),
            toggle_proxy_text: Some("关闭代理"),
            toggle_proxy_enabled: Some(true),
            system_proxy_text: None,
            system_proxy_checked: Some(true),
            system_proxy_enabled: Some(true),
            tun_text: None,
            tun_checked: None,
            tun_enabled: Some(true),
            restart_core_enabled: Some(true),
            rate_style: Some(rule_proxy),
        }
    );

    // Repeated periodic runtime reconciles with identical state must emit zero
    // native menu item updates and zero rate-style dispatches.
    for _ in 0..100 {
        assert_eq!(apply_all(&mut state, &active), TrayMenuDiff::default());
    }

    // Enabling TUN only emits the fields that actually changed.
    let rule_combined = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::Combined,
    };
    let mut combined = active.clone();
    combined.status_text = "状态：规则模式 · 系统代理 + TUN".to_string();
    combined.tun_checked = true;
    combined.rate_style = rule_combined;
    assert_eq!(
        apply_all(&mut state, &combined),
        TrayMenuDiff {
            status_text: Some("状态：规则模式 · 系统代理 + TUN".to_string()),
            tun_checked: Some(true),
            rate_style: Some(rule_combined),
            ..Default::default()
        }
    );
}

#[test]
fn native_check_item_pre_toggle_reconciles_after_rejection_recovery_and_success() {
    use super::{TrayMenuApplied, TrayMenuDiff, TrayMenuSnapshot, TrayMenuState};

    fn make_snapshot(
        system_proxy_checked: bool,
        tun_checked: bool,
        recovery_label: bool,
    ) -> TrayMenuSnapshot {
        TrayMenuSnapshot {
            status_text: if recovery_label {
                "状态：系统代理未接管".to_string()
            } else {
                "状态：规则模式 · 系统代理运行中".to_string()
            },
            profile_text: "当前配置：默认".to_string(),
            toggle_proxy_text: if recovery_label {
                "处理系统代理…"
            } else {
                "关闭代理"
            },
            toggle_proxy_enabled: true,
            system_proxy_text: if recovery_label {
                "系统代理（未接管）"
            } else {
                "系统代理"
            },
            system_proxy_checked,
            system_proxy_enabled: true,
            tun_text: "TUN 模式",
            tun_checked,
            tun_enabled: true,
            restart_core_enabled: true,
            rate_style: TrayRateStyle {
                routing: Some(TrayRoutingMode::Rule),
                capture: if recovery_label {
                    TrayCaptureMode::Standby
                } else {
                    TrayCaptureMode::SystemProxy
                },
            },
        }
    }

    fn sync_native(
        state: &mut TrayMenuState,
        snap: &TrayMenuSnapshot,
        native_sys: &mut bool,
        native_tun: &mut bool,
    ) -> TrayMenuDiff {
        let (diff, epochs) = state.diff(snap);
        if let Some(checked) = diff.system_proxy_checked {
            *native_sys = checked;
        }
        if let Some(checked) = diff.tun_checked {
            *native_tun = checked;
        }
        let applied = TrayMenuApplied {
            status_text: diff.status_text.is_some(),
            profile_text: diff.profile_text.is_some(),
            toggle_proxy_text: diff.toggle_proxy_text.is_some(),
            toggle_proxy_enabled: diff.toggle_proxy_enabled.is_some(),
            system_proxy_text: diff.system_proxy_text.is_some(),
            system_proxy_checked: diff.system_proxy_checked.is_some(),
            system_proxy_enabled: diff.system_proxy_enabled.is_some(),
            tun_text: diff.tun_text.is_some(),
            tun_checked: diff.tun_checked.is_some(),
            tun_enabled: diff.tun_enabled.is_some(),
            restart_core_enabled: diff.restart_core_enabled.is_some(),
            rate_style: diff.rate_style.is_some(),
        };
        state.commit_applied(snap, &applied, epochs);
        diff
    }

    // 1. Rejection / failure from both ON and OFF starting states for both check items.
    for item_id in ["toggle_system_proxy", "toggle_tun"] {
        for initial_on in [false, true] {
            let mut state = TrayMenuState::initial();
            let (mut native_sys, mut native_tun) = (false, false);
            let snap = make_snapshot(
                if item_id == "toggle_system_proxy" {
                    initial_on
                } else {
                    false
                },
                if item_id == "toggle_tun" {
                    initial_on
                } else {
                    false
                },
                false,
            );
            let _ = sync_native(&mut state, &snap, &mut native_sys, &mut native_tun);
            assert_eq!(native_sys, snap.system_proxy_checked);
            assert_eq!(native_tun, snap.tun_checked);

            // Simulate muda flipping the OS CheckMenuItem before invoking on_menu_event.
            if item_id == "toggle_system_proxy" {
                native_sys = !native_sys;
            } else {
                native_tun = !native_tun;
            }
            state.invalidate_check_item(item_id);

            // Action is rejected/failed: business snapshot is unchanged, yet syncTrayStatus(true)
            // must emit a corrective set_checked write restoring native checkmark == truth.
            let corrective = sync_native(&mut state, &snap, &mut native_sys, &mut native_tun);
            if item_id == "toggle_system_proxy" {
                assert_eq!(corrective.system_proxy_checked, Some(initial_on));
                assert_eq!(corrective.tun_checked, None);
            } else {
                assert_eq!(corrective.tun_checked, Some(initial_on));
                assert_eq!(corrective.system_proxy_checked, None);
            }
            assert_eq!(native_sys, snap.system_proxy_checked);
            assert_eq!(native_tun, snap.tun_checked);

            // Subsequent 100 steady-state reconciles emit zero redundant writes.
            for _ in 0..100 {
                assert_eq!(
                    sync_native(&mut state, &snap, &mut native_sys, &mut native_tun),
                    TrayMenuDiff::default()
                );
            }
        }
    }

    // 2. System proxy routed to recover_system_proxy dialog (unmanaged proxy ON, click flips OFF).
    {
        let mut state = TrayMenuState::initial();
        let (mut native_sys, mut native_tun) = (false, false);
        let unmanaged = make_snapshot(true, false, true);
        let _ = sync_native(&mut state, &unmanaged, &mut native_sys, &mut native_tun);
        assert!(native_sys);

        native_sys = false; // OS flips checkmark before dispatch_proxy_action -> recover_system_proxy.
        state.invalidate_check_item("toggle_system_proxy");

        let corrective = sync_native(&mut state, &unmanaged, &mut native_sys, &mut native_tun);
        assert_eq!(corrective.system_proxy_checked, Some(true));
        assert!(native_sys);
        for _ in 0..100 {
            assert_eq!(
                sync_native(&mut state, &unmanaged, &mut native_sys, &mut native_tun),
                TrayMenuDiff::default()
            );
        }
    }

    // 3. Successful toggle: OS pre-flips, invalidation runs, business flips to match, then steady 0.
    {
        let mut state = TrayMenuState::initial();
        let (mut native_sys, mut native_tun) = (false, false);
        let before = make_snapshot(false, false, false);
        let after = make_snapshot(false, true, false);
        let _ = sync_native(&mut state, &before, &mut native_sys, &mut native_tun);

        native_tun = true;
        state.invalidate_check_item("toggle_tun");
        let confirmed = sync_native(&mut state, &after, &mut native_sys, &mut native_tun);
        assert_eq!(confirmed.tun_checked, Some(true));
        assert!(native_tun);
        for _ in 0..100 {
            assert_eq!(
                sync_native(&mut state, &after, &mut native_sys, &mut native_tun),
                TrayMenuDiff::default()
            );
        }
    }
}

#[test]
fn failed_native_setter_never_poisons_cache_and_in_flight_click_wins_epoch() {
    use super::{TrayMenuApplied, TrayMenuDiff, TrayMenuSnapshot, TrayMenuState};

    let mut state = TrayMenuState::initial();
    let snap = TrayMenuSnapshot {
        status_text: "状态：规则模式 · 系统代理运行中".to_string(),
        profile_text: "当前配置：默认".to_string(),
        toggle_proxy_text: "关闭代理",
        toggle_proxy_enabled: true,
        system_proxy_text: "系统代理",
        system_proxy_checked: true,
        system_proxy_enabled: true,
        tun_text: "TUN 模式",
        tun_checked: true,
        tun_enabled: true,
        restart_core_enabled: true,
        rate_style: TrayRateStyle {
            routing: Some(TrayRoutingMode::Rule),
            capture: TrayCaptureMode::Combined,
        },
    };

    // Simulate system_proxy.set_checked and status.set_text failing transiently.
    let (diff1, epochs1) = state.diff(&snap);
    assert_eq!(diff1.system_proxy_checked, Some(true));
    assert_eq!(
        diff1.status_text.as_deref(),
        Some("状态：规则模式 · 系统代理运行中")
    );
    let partial = TrayMenuApplied {
        status_text: false,
        profile_text: true,
        toggle_proxy_text: true,
        toggle_proxy_enabled: true,
        system_proxy_text: false,
        system_proxy_checked: false,
        system_proxy_enabled: true,
        tun_text: false,
        tun_checked: true,
        tun_enabled: true,
        restart_core_enabled: true,
        rate_style: true,
    };
    state.commit_applied(&snap, &partial, epochs1);

    // Next reconcile retries ONLY the fields whose native setters failed.
    let (diff2, epochs2) = state.diff(&snap);
    assert_eq!(
        diff2,
        TrayMenuDiff {
            status_text: Some("状态：规则模式 · 系统代理运行中".to_string()),
            system_proxy_checked: Some(true),
            ..Default::default()
        }
    );

    // While diff2 is in flight, the user clicks toggle_system_proxy (advancing epoch).
    state.invalidate_check_item("toggle_system_proxy");
    state.commit_applied(
        &snap,
        &TrayMenuApplied {
            status_text: true,
            system_proxy_checked: true,
            ..Default::default()
        },
        epochs2,
    );

    // status_text committed, but stale system_proxy_checked must NOT overwrite the newer click.
    let (diff3, epochs3) = state.diff(&snap);
    assert_eq!(
        diff3,
        TrayMenuDiff {
            system_proxy_checked: Some(true),
            ..Default::default()
        }
    );
    state.commit_applied(
        &snap,
        &TrayMenuApplied {
            system_proxy_checked: true,
            ..Default::default()
        },
        epochs3,
    );

    // Once committed at the current epoch, steady-state reconciles emit zero updates.
    for _ in 0..100 {
        let (steady, _) = state.diff(&snap);
        assert_eq!(steady, TrayMenuDiff::default());
    }
}

#[test]
fn concurrent_out_of_order_commits_recalibrate_both_check_items_and_fields() {
    use super::{TrayMenuApplied, TrayMenuDiff, TrayMenuSnapshot, TrayMenuState};

    fn make_snapshot(
        system_proxy_checked: bool,
        tun_checked: bool,
        status_text: &str,
    ) -> TrayMenuSnapshot {
        TrayMenuSnapshot {
            status_text: status_text.to_string(),
            profile_text: "当前配置：默认".to_string(),
            toggle_proxy_text: "关闭代理",
            toggle_proxy_enabled: true,
            system_proxy_text: "系统代理",
            system_proxy_checked,
            system_proxy_enabled: true,
            tun_text: "TUN 模式",
            tun_checked,
            tun_enabled: true,
            restart_core_enabled: true,
            rate_style: TrayRateStyle {
                routing: Some(TrayRoutingMode::Rule),
                capture: TrayCaptureMode::SystemProxy,
            },
        }
    }

    fn applied_from(diff: &TrayMenuDiff) -> TrayMenuApplied {
        TrayMenuApplied {
            status_text: diff.status_text.is_some(),
            profile_text: diff.profile_text.is_some(),
            toggle_proxy_text: diff.toggle_proxy_text.is_some(),
            toggle_proxy_enabled: diff.toggle_proxy_enabled.is_some(),
            system_proxy_text: diff.system_proxy_text.is_some(),
            system_proxy_checked: diff.system_proxy_checked.is_some(),
            system_proxy_enabled: diff.system_proxy_enabled.is_some(),
            tun_text: diff.tun_text.is_some(),
            tun_checked: diff.tun_checked.is_some(),
            tun_enabled: diff.tun_enabled.is_some(),
            restart_core_enabled: diff.restart_core_enabled.is_some(),
            rate_style: diff.rate_style.is_some(),
        }
    }

    fn sync_once(
        state: &mut TrayMenuState,
        snap: &TrayMenuSnapshot,
        native_sys: &mut bool,
        native_tun: &mut bool,
        native_status: &mut String,
    ) -> TrayMenuDiff {
        let (diff, versions) = state.diff(snap);
        if let Some(v) = diff.system_proxy_checked {
            *native_sys = v;
        }
        if let Some(v) = diff.tun_checked {
            *native_tun = v;
        }
        if let Some(ref s) = diff.status_text {
            *native_status = s.clone();
        }
        let applied = applied_from(&diff);
        state.commit_applied(snap, &applied, versions);
        diff
    }

    for item_id in ["toggle_system_proxy", "toggle_tun"] {
        for initial_b in [false, true] {
            let snap_for = |val: bool| {
                make_snapshot(
                    if item_id == "toggle_system_proxy" {
                        val
                    } else {
                        false
                    },
                    if item_id == "toggle_tun" { val } else { false },
                    "状态：规则模式 · 系统代理运行中",
                )
            };

            // Case 1 (Cross-click late write & late commit):
            // click 1 -> A diff(b) -> click 2 -> B writes & commits !b ->
            // A late-writes b to OS and late-commits -> next reconcile(!b) MUST
            // correct OS to !b once, then 100 steady reconciles emit 0 writes.
            {
                let mut state = TrayMenuState::initial();
                let (mut native_sys, mut native_tun) = (false, false);
                let mut native_status = String::new();
                let snap_b = snap_for(initial_b);
                let snap_not_b = snap_for(!initial_b);
                let _ = sync_once(
                    &mut state,
                    &snap_b,
                    &mut native_sys,
                    &mut native_tun,
                    &mut native_status,
                );

                // Click 1 invalidates and flips OS.
                if item_id == "toggle_system_proxy" {
                    native_sys = !native_sys;
                } else {
                    native_tun = !native_tun;
                }
                state.invalidate_check_item(item_id);
                let (diff_a, versions_a) = state.diff(&snap_b);

                // Click 2 invalidates and flips OS again; B writes and commits !b.
                if item_id == "toggle_system_proxy" {
                    native_sys = !native_sys;
                } else {
                    native_tun = !native_tun;
                }
                state.invalidate_check_item(item_id);
                let _ = sync_once(
                    &mut state,
                    &snap_not_b,
                    &mut native_sys,
                    &mut native_tun,
                    &mut native_status,
                );

                // Late A now writes stale b to OS and late-commits.
                if let Some(v) = diff_a.system_proxy_checked {
                    native_sys = v;
                }
                if let Some(v) = diff_a.tun_checked {
                    native_tun = v;
                }
                let applied_a = applied_from(&diff_a);
                state.commit_applied(&snap_b, &applied_a, versions_a);

                // OS currently shows stale b; next reconcile for !b must repair it once.
                let repair = sync_once(
                    &mut state,
                    &snap_not_b,
                    &mut native_sys,
                    &mut native_tun,
                    &mut native_status,
                );
                if item_id == "toggle_system_proxy" {
                    assert_eq!(repair.system_proxy_checked, Some(!initial_b));
                    assert_eq!(native_sys, !initial_b);
                } else {
                    assert_eq!(repair.tun_checked, Some(!initial_b));
                    assert_eq!(native_tun, !initial_b);
                }
                for _ in 0..100 {
                    assert_eq!(
                        sync_once(
                            &mut state,
                            &snap_not_b,
                            &mut native_sys,
                            &mut native_tun,
                            &mut native_status,
                        ),
                        TrayMenuDiff::default()
                    );
                }
            }

            // Case 2 (Same-epoch interleaved host A and frontend B):
            // click 1 -> host A diff(!b) & writes !b (uncommitted) ->
            // frontend B diff(b), writes b & commits b -> host A commits !b ->
            // next reconcile(!b) MUST repair OS (which holds B's b) to !b once,
            // then 100 steady reconciles emit 0 writes.
            {
                let mut state = TrayMenuState::initial();
                let (mut native_sys, mut native_tun) = (false, false);
                let mut native_status = String::new();
                let snap_b = snap_for(initial_b);
                let snap_not_b = snap_for(!initial_b);
                let _ = sync_once(
                    &mut state,
                    &snap_b,
                    &mut native_sys,
                    &mut native_tun,
                    &mut native_status,
                );

                // Single click invalidates cache.
                if item_id == "toggle_system_proxy" {
                    native_sys = !native_sys;
                } else {
                    native_tun = !native_tun;
                }
                state.invalidate_check_item(item_id);

                // Host A takes diff(!b) and writes !b to OS without committing yet.
                let (diff_a, versions_a) = state.diff(&snap_not_b);
                if let Some(v) = diff_a.system_proxy_checked {
                    native_sys = v;
                }
                if let Some(v) = diff_a.tun_checked {
                    native_tun = v;
                }

                // Frontend B takes diff(b) at the same version, writes b to OS, and commits b.
                let _ = sync_once(
                    &mut state,
                    &snap_b,
                    &mut native_sys,
                    &mut native_tun,
                    &mut native_status,
                );

                // Host A now commits its earlier !b write; version mismatch clears cache to None.
                let applied_a = applied_from(&diff_a);
                state.commit_applied(&snap_not_b, &applied_a, versions_a);

                // OS still shows b from B; next reconcile(!b) must repair OS once.
                let repair = sync_once(
                    &mut state,
                    &snap_not_b,
                    &mut native_sys,
                    &mut native_tun,
                    &mut native_status,
                );
                if item_id == "toggle_system_proxy" {
                    assert_eq!(repair.system_proxy_checked, Some(!initial_b));
                    assert_eq!(native_sys, !initial_b);
                } else {
                    assert_eq!(repair.tun_checked, Some(!initial_b));
                    assert_eq!(native_tun, !initial_b);
                }
                for _ in 0..100 {
                    assert_eq!(
                        sync_once(
                            &mut state,
                            &snap_not_b,
                            &mut native_sys,
                            &mut native_tun,
                            &mut native_status,
                        ),
                        TrayMenuDiff::default()
                    );
                }
            }
        }
    }

    // Case 3: Interleaved non-checked field (status_text) also resets to unknown on version conflict.
    {
        let mut state = TrayMenuState::initial();
        let (mut native_sys, mut native_tun) = (false, false);
        let mut native_status = String::new();
        let snap_a = make_snapshot(true, false, "状态：运行中 A");
        let snap_b = make_snapshot(true, false, "状态：运行中 B");

        let (diff_a, versions_a) = state.diff(&snap_a);
        let _ = sync_once(
            &mut state,
            &snap_b,
            &mut native_sys,
            &mut native_tun,
            &mut native_status,
        );
        if let Some(ref text) = diff_a.status_text {
            native_status = text.clone();
        }
        let applied_a = applied_from(&diff_a);
        state.commit_applied(&snap_a, &applied_a, versions_a);

        // Next reconcile for snap_b repairs status_text back to B, then steady 0.
        let repair = sync_once(
            &mut state,
            &snap_b,
            &mut native_sys,
            &mut native_tun,
            &mut native_status,
        );
        assert_eq!(repair.status_text.as_deref(), Some("状态：运行中 B"));
        assert_eq!(native_status, "状态：运行中 B");
        for _ in 0..100 {
            assert_eq!(
                sync_once(
                    &mut state,
                    &snap_b,
                    &mut native_sys,
                    &mut native_tun,
                    &mut native_status,
                ),
                TrayMenuDiff::default()
            );
        }
    }
}

#[test]
fn badge_icon_out_of_order_style_theme_and_failures_converge_to_os_bitmap() {
    use super::{TrayMenuApplied, TrayMenuSnapshot, TrayMenuState};

    fn make_base(fill: [u8; 4]) -> TrayIconBase {
        let mut rgba = Vec::with_capacity(18 * 18 * 4);
        for _ in 0..(18 * 18) {
            rgba.extend_from_slice(&fill);
        }
        TrayIconBase::from_rgba(rgba, 18, 18).unwrap()
    }

    fn make_snapshot(style: TrayRateStyle) -> TrayMenuSnapshot {
        TrayMenuSnapshot {
            status_text: "状态：规则模式 · 系统代理运行中".to_string(),
            profile_text: "当前配置：默认".to_string(),
            toggle_proxy_text: "关闭代理",
            toggle_proxy_enabled: true,
            system_proxy_text: "系统代理",
            system_proxy_checked: true,
            system_proxy_enabled: true,
            tun_text: "TUN 模式",
            tun_checked: false,
            tun_enabled: true,
            restart_core_enabled: true,
            rate_style: style,
        }
    }

    #[derive(Default)]
    struct SimulatedOsTray {
        present: bool,
        fail_next: usize,
        bitmap: Option<(Vec<u8>, u32, u32)>,
        writes: usize,
    }

    impl SimulatedOsTray {
        fn new() -> Self {
            Self {
                present: true,
                fail_next: 0,
                bitmap: None,
                writes: 0,
            }
        }

        fn set_icon(&mut self, rendered: (Vec<u8>, u32, u32)) -> bool {
            if !self.present {
                return false;
            }
            if self.fail_next > 0 {
                self.fail_next -= 1;
                return false;
            }
            self.bitmap = Some(rendered);
            self.writes += 1;
            true
        }
    }

    fn reconcile_style(
        menu: &mut TrayMenuState,
        badge: &mut TrayBadgeIconState,
        os: &mut SimulatedOsTray,
        style: TrayRateStyle,
    ) -> usize {
        let snap = make_snapshot(style);
        let (diff, versions) = menu.diff(&snap);
        let writes_before = os.writes;
        let mut applied = TrayMenuApplied::default();
        if let Some(next_style) = diff.rate_style {
            applied.rate_style = match badge.prepare_style(next_style) {
                BadgePrepare::UpToDate => true,
                BadgePrepare::MissingBase => {
                    menu.invalidate_rate_style();
                    false
                }
                BadgePrepare::Render(job) => {
                    let rendered = job.render();
                    let ok = os.set_icon(rendered);
                    match badge.commit(job.ticket(), ok) {
                        BadgeCommitOutcome::Committed => true,
                        BadgeCommitOutcome::Failed | BadgeCommitOutcome::Conflict => {
                            menu.invalidate_rate_style();
                            false
                        }
                    }
                }
            };
        }
        menu.commit_applied(&snap, &applied, versions);
        os.writes - writes_before
    }

    let base_dark = make_base([20, 20, 24, 255]);
    let base_light = make_base([235, 238, 242, 255]);
    let base_alt = make_base([100, 120, 140, 255]);

    let rule_single = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::SystemProxy,
    };
    let global_single = TrayRateStyle {
        routing: Some(TrayRoutingMode::Global),
        capture: TrayCaptureMode::SystemProxy,
    };
    let direct_combined = TrayRateStyle {
        routing: Some(TrayRoutingMode::Direct),
        capture: TrayCaptureMode::Combined,
    };

    // Case 1 (Mac R3 report): A prepares Rule (blue), B prepares Global (purple),
    // B writes OS & commits first, then A late-writes Rule to OS and late-commits.
    // Reconciling Global must repair OS once to Global, then 100 steady reconciles emit 0 writes.
    {
        let mut menu = TrayMenuState::initial();
        let mut badge = TrayBadgeIconState::new(Some(base_dark.clone()));
        let mut os = SimulatedOsTray::new();

        let snap_a = make_snapshot(rule_single);
        let (diff_a, versions_a) = menu.diff(&snap_a);
        assert_eq!(diff_a.rate_style, Some(rule_single));
        let job_a = match badge.prepare_style(rule_single) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected render job A, got {other:?}"),
        };
        let rendered_a = job_a.render();

        // B runs to completion while A is suspended before set_icon.
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, global_single),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_dark, global_single))
        );

        // Late A overwrites OS with stale blue badge and late-commits.
        assert!(os.set_icon(rendered_a));
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_dark, rule_single))
        );
        let outcome_a = badge.commit(job_a.ticket(), true);
        assert_eq!(outcome_a, BadgeCommitOutcome::Conflict);
        menu.invalidate_rate_style();
        menu.commit_applied(&snap_a, &TrayMenuApplied::default(), versions_a);

        // Next reconcile for Global repairs OS in exactly one write, then 100 steady reconciles write 0.
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, global_single),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_dark, global_single))
        );
        for _ in 0..100 {
            assert_eq!(
                reconcile_style(&mut menu, &mut badge, &mut os, global_single),
                0
            );
        }
    }

    // Case 2 (Revert while in-flight): steady Rule -> A prepares Global -> B reverts to Rule
    // and commits -> A late-writes Global and late-commits -> reconcile repairs back to Rule.
    {
        let mut menu = TrayMenuState::initial();
        let mut badge = TrayBadgeIconState::new(Some(base_dark.clone()));
        let mut os = SimulatedOsTray::new();

        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, rule_single),
            1
        );
        menu.invalidate_rate_style();

        let job_a = match badge.prepare_style(global_single) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected render job A, got {other:?}"),
        };
        let rendered_a = job_a.render();

        // Because prepare_style(Global) cleared confirmed applied state, reverting to Rule
        // must NOT short-circuit as UpToDate.
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, rule_single),
            1
        );

        // Late A overwrites OS with Global.
        assert!(os.set_icon(rendered_a));
        assert_eq!(
            badge.commit(job_a.ticket(), true),
            BadgeCommitOutcome::Conflict
        );
        menu.invalidate_rate_style();

        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, rule_single),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_dark, rule_single))
        );
        for _ in 0..100 {
            assert_eq!(
                reconcile_style(&mut menu, &mut badge, &mut os, rule_single),
                0
            );
        }
    }

    // Case 3a (Theme swap vs style switch, theme late-writes stale style on new base).
    {
        let mut menu = TrayMenuState::initial();
        let mut badge = TrayBadgeIconState::new(Some(base_dark.clone()));
        let mut os = SimulatedOsTray::new();
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, rule_single),
            1
        );

        // Theme swap prepares (base_light, rule_single) before style switches to global_single.
        let theme_job = match badge.prepare_base(base_light.clone()) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected theme render job, got {other:?}"),
        };
        let theme_rendered = theme_job.render();

        // Style switch runs and writes (base_light, global_single).
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, global_single),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_light, global_single))
        );

        // Late theme write overwrites OS with (base_light, rule_single).
        assert!(os.set_icon(theme_rendered));
        assert_eq!(
            badge.commit(theme_job.ticket(), true),
            BadgeCommitOutcome::Conflict
        );
        menu.invalidate_rate_style();

        // Single converge via prepare_latest (matching apply_theme_icon conflict retry) restores OS,
        // and subsequent reconcile + 100 steady ticks write 0.
        let retry_job = match badge.prepare_latest() {
            BadgePrepare::Render(job) => job,
            other => panic!("expected latest retry job, got {other:?}"),
        };
        assert!(os.set_icon(retry_job.render()));
        assert_eq!(
            badge.commit(retry_job.ticket(), true),
            BadgeCommitOutcome::Committed
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_light, global_single))
        );
        for _ in 0..100 {
            assert_eq!(
                reconcile_style(&mut menu, &mut badge, &mut os, global_single),
                0
            );
        }
    }

    // Case 3b (Style switch vs theme swap, style late-writes old base).
    {
        let mut menu = TrayMenuState::initial();
        let mut badge = TrayBadgeIconState::new(Some(base_dark.clone()));
        let mut os = SimulatedOsTray::new();

        // Style prepares (base_dark, global_single) before theme swaps to base_light.
        let snap_g = make_snapshot(global_single);
        let (_, versions_g) = menu.diff(&snap_g);
        let style_job = match badge.prepare_style(global_single) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected style render job, got {other:?}"),
        };
        let style_rendered = style_job.render();

        // Theme swaps to base_light and writes (base_light, global_single).
        let theme_job = match badge.prepare_base(base_light.clone()) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected theme render job, got {other:?}"),
        };
        assert!(os.set_icon(theme_job.render()));
        assert_eq!(
            badge.commit(theme_job.ticket(), true),
            BadgeCommitOutcome::Committed
        );

        // Late style write overwrites OS with stale base_dark!
        assert!(os.set_icon(style_rendered));
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_dark, global_single))
        );
        assert_eq!(
            badge.commit(style_job.ticket(), true),
            BadgeCommitOutcome::Conflict
        );
        menu.invalidate_rate_style();
        menu.commit_applied(&snap_g, &TrayMenuApplied::default(), versions_g);

        // Next reconcile restores (base_light, global_single) in one write, then 100 steady writes = 0.
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, global_single),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_light, global_single))
        );
        for _ in 0..100 {
            assert_eq!(
                reconcile_style(&mut menu, &mut badge, &mut os, global_single),
                0
            );
        }
    }

    // Case 3c (Concurrent theme swaps base_light vs base_alt, base_light late-writes).
    {
        let mut menu = TrayMenuState::initial();
        let mut badge = TrayBadgeIconState::new(Some(base_dark.clone()));
        let mut os = SimulatedOsTray::new();
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
            1
        );

        let light_job = match badge.prepare_base(base_light.clone()) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected light job, got {other:?}"),
        };
        let light_rendered = light_job.render();

        let alt_job = match badge.prepare_base(base_alt.clone()) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected alt job, got {other:?}"),
        };
        assert!(os.set_icon(alt_job.render()));
        assert_eq!(
            badge.commit(alt_job.ticket(), true),
            BadgeCommitOutcome::Committed
        );

        // Late light theme overwrites OS.
        assert!(os.set_icon(light_rendered));
        assert_eq!(
            badge.commit(light_job.ticket(), true),
            BadgeCommitOutcome::Conflict
        );
        menu.invalidate_rate_style();

        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_alt, direct_combined))
        );
        for _ in 0..100 {
            assert_eq!(badge.prepare_base(base_alt.clone()), BadgePrepare::UpToDate);
            assert_eq!(
                reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
                0
            );
        }
    }

    // Case 4 (Missing base, missing tray, transient set_icon failures, and steady dedup).
    {
        let mut menu = TrayMenuState::initial();
        let mut badge = TrayBadgeIconState::new(None);
        let mut os = SimulatedOsTray::new();

        // No base yet -> MissingBase, zero writes, style still remembered for first theme load.
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
            0
        );
        assert!(os.bitmap.is_none());

        // Tray missing during first theme load -> fails without poisoning cache.
        os.present = false;
        let job1 = match badge.prepare_base(base_dark.clone()) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected render job on first theme load, got {other:?}"),
        };
        assert!(!os.set_icon(job1.render()));
        assert_eq!(
            badge.commit(job1.ticket(), false),
            BadgeCommitOutcome::Failed
        );
        menu.invalidate_rate_style();

        // Tray arrives, but first two set_icon attempts fail transiently.
        os.present = true;
        os.fail_next = 2;
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
            0
        );
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
            0
        );
        assert!(os.bitmap.is_none());

        // Third attempt succeeds and renders (base_dark, direct_combined).
        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_dark, direct_combined))
        );

        // Theme swap fails once while style is steady: outer rate_style invalidation ensures
        // the next status reconcile (or theme retry) still applies the new base.
        os.fail_next = 1;
        let failed_swap = match badge.prepare_base(base_light.clone()) {
            BadgePrepare::Render(job) => job,
            other => panic!("expected render job for failed swap, got {other:?}"),
        };
        assert!(!os.set_icon(failed_swap.render()));
        assert_eq!(
            badge.commit(failed_swap.ticket(), false),
            BadgeCommitOutcome::Failed
        );
        menu.invalidate_rate_style();

        assert_eq!(
            reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
            1
        );
        assert_eq!(
            os.bitmap.as_ref(),
            Some(&render_badged_rgba(&base_light, direct_combined))
        );

        for _ in 0..100 {
            assert_eq!(
                badge.prepare_base(base_light.clone()),
                BadgePrepare::UpToDate
            );
            assert_eq!(
                reconcile_style(&mut menu, &mut badge, &mut os, direct_combined),
                0
            );
        }
    }
}

#[test]
fn badge_icon_exhaustive_interleavings_always_converge_and_quiesce() {
    use super::{TrayMenuApplied, TrayMenuSnapshot, TrayMenuState};

    fn make_base(tag: u8) -> TrayIconBase {
        TrayIconBase::from_rgba(vec![tag; 18 * 18 * 4], 18, 18).unwrap()
    }

    fn make_snapshot(style: TrayRateStyle) -> TrayMenuSnapshot {
        TrayMenuSnapshot {
            status_text: "状态：运行中".to_string(),
            profile_text: "当前配置：默认".to_string(),
            toggle_proxy_text: "关闭代理",
            toggle_proxy_enabled: true,
            system_proxy_text: "系统代理",
            system_proxy_checked: true,
            system_proxy_enabled: true,
            tun_text: "TUN 模式",
            tun_checked: false,
            tun_enabled: true,
            restart_core_enabled: true,
            rate_style: style,
        }
    }

    #[derive(Clone, Copy)]
    enum WriterKind {
        Style { style: TrayRateStyle, fail: bool },
        Theme(u8),
    }

    // Enumerate every valid interleaving of 3 concurrent writers (each performing
    // step 0 = prepare, step 1 = set_icon, step 2 = commit; 9! / (3!)^3 = 1,680 schedules)
    // across mixed style, theme, revert, and failing-write workloads.
    let base0 = make_base(10);
    let base1 = make_base(80);
    let base2 = make_base(200);
    let bases = [base0.clone(), base1.clone(), base2.clone()];

    let rule = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::SystemProxy,
    };
    let global = TrayRateStyle {
        routing: Some(TrayRoutingMode::Global),
        capture: TrayCaptureMode::SystemProxy,
    };
    let direct = TrayRateStyle {
        routing: Some(TrayRoutingMode::Direct),
        capture: TrayCaptureMode::Combined,
    };

    let workloads: [(TrayRateStyle, [WriterKind; 3]); 5] = [
        (
            TrayRateStyle::default(),
            [
                WriterKind::Style {
                    style: rule,
                    fail: false,
                },
                WriterKind::Style {
                    style: global,
                    fail: false,
                },
                WriterKind::Style {
                    style: direct,
                    fail: false,
                },
            ],
        ),
        (
            TrayRateStyle::default(),
            [
                WriterKind::Style {
                    style: rule,
                    fail: false,
                },
                WriterKind::Theme(1),
                WriterKind::Style {
                    style: global,
                    fail: false,
                },
            ],
        ),
        (
            TrayRateStyle::default(),
            [
                WriterKind::Theme(1),
                WriterKind::Style {
                    style: global,
                    fail: false,
                },
                WriterKind::Theme(2),
            ],
        ),
        (
            rule,
            [
                WriterKind::Style {
                    style: global,
                    fail: false,
                },
                WriterKind::Style {
                    style: rule,
                    fail: false,
                },
                WriterKind::Theme(1),
            ],
        ),
        // Start from confirmed A (rule): B fails -> theme swap + revert to A in any order.
        (
            rule,
            [
                WriterKind::Style {
                    style: global,
                    fail: true,
                },
                WriterKind::Theme(1),
                WriterKind::Style {
                    style: rule,
                    fail: false,
                },
            ],
        ),
    ];

    fn run_schedules(
        workload: &[WriterKind; 3],
        bases: &[TrayIconBase; 3],
        initial_style: TrayRateStyle,
        counts: &mut [u8; 3],
        seq: &mut Vec<usize>,
        total_checked: &mut usize,
    ) {
        if seq.len() == 9 {
            let mut menu = TrayMenuState::initial();
            let mut badge = TrayBadgeIconState::new(Some(bases[0].clone()));
            let mut os_bitmap: Option<(Vec<u8>, u32, u32)> = None;
            let mut latest_base_idx = 0usize;
            let mut latest_style = initial_style;

            // Seed steady initial state.
            let init_snap = make_snapshot(initial_style);
            let (_, init_v) = menu.diff(&init_snap);
            if let BadgePrepare::Render(job) = badge.prepare_style(initial_style) {
                os_bitmap = Some(job.render());
                assert_eq!(
                    badge.commit(job.ticket(), true),
                    BadgeCommitOutcome::Committed
                );
            }
            menu.commit_applied(
                &init_snap,
                &TrayMenuApplied {
                    rate_style: true,
                    ..Default::default()
                },
                init_v,
            );

            struct Pending {
                menu_versions: Option<super::TrayMenuVersions>,
                job: Option<super::badge_icon::BadgeRenderJob>,
                write_ok: bool,
            }
            let mut pending = [
                Pending {
                    menu_versions: None,
                    job: None,
                    write_ok: true,
                },
                Pending {
                    menu_versions: None,
                    job: None,
                    write_ok: true,
                },
                Pending {
                    menu_versions: None,
                    job: None,
                    write_ok: true,
                },
            ];
            let mut phase = [0u8; 3];

            for &w in seq.iter() {
                let step = phase[w];
                phase[w] += 1;
                match (workload[w], step) {
                    (WriterKind::Style { style, fail }, 0) => {
                        // Track the real input snapshot independently of outer diff.
                        latest_style = style;
                        pending[w].write_ok = !fail;
                        let snap = make_snapshot(style);
                        let (diff, versions) = menu.diff(&snap);
                        if let Some(s) = diff.rate_style {
                            pending[w].menu_versions = Some(versions);
                            match badge.prepare_style(s) {
                                BadgePrepare::Render(job) => pending[w].job = Some(job),
                                BadgePrepare::MissingBase => {
                                    menu.invalidate_rate_style();
                                    pending[w].menu_versions = None;
                                }
                                BadgePrepare::UpToDate => {}
                            }
                        }
                    }
                    (WriterKind::Theme(idx), 0) => {
                        latest_base_idx = idx as usize;
                        pending[w].write_ok = true;
                        if let BadgePrepare::Render(job) =
                            badge.prepare_base(bases[idx as usize].clone())
                        {
                            pending[w].job = Some(job);
                        }
                    }
                    (_, 1) => {
                        if let Some(job) = pending[w].job.as_ref() {
                            if pending[w].write_ok {
                                os_bitmap = Some(job.render());
                            }
                        }
                    }
                    (WriterKind::Style { style, .. }, 2) => {
                        let Some(versions) = pending[w].menu_versions.take() else {
                            continue;
                        };
                        let applied_style = if let Some(job) = pending[w].job.take() {
                            match badge.commit(job.ticket(), pending[w].write_ok) {
                                BadgeCommitOutcome::Committed => true,
                                BadgeCommitOutcome::Failed | BadgeCommitOutcome::Conflict => {
                                    menu.invalidate_rate_style();
                                    false
                                }
                            }
                        } else {
                            true
                        };
                        let snap = make_snapshot(style);
                        menu.commit_applied(
                            &snap,
                            &TrayMenuApplied {
                                rate_style: applied_style,
                                ..Default::default()
                            },
                            versions,
                        );
                    }
                    (WriterKind::Theme(_), 2) => {
                        if let Some(job) = pending[w].job.take() {
                            if badge.commit(job.ticket(), pending[w].write_ok)
                                != BadgeCommitOutcome::Committed
                            {
                                menu.invalidate_rate_style();
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            }

            // Once all in-flight writers settle, at most one reconcile for latest_style
            // must guarantee OS bitmap == render_badged_rgba(latest_base, latest_style).
            let final_snap = make_snapshot(latest_style);
            let (diff, versions) = menu.diff(&final_snap);
            let mut applied = TrayMenuApplied::default();
            if let Some(s) = diff.rate_style {
                applied.rate_style = match badge.prepare_style(s) {
                    BadgePrepare::UpToDate => true,
                    BadgePrepare::MissingBase => {
                        menu.invalidate_rate_style();
                        false
                    }
                    BadgePrepare::Render(job) => {
                        os_bitmap = Some(job.render());
                        match badge.commit(job.ticket(), true) {
                            BadgeCommitOutcome::Committed => true,
                            BadgeCommitOutcome::Failed | BadgeCommitOutcome::Conflict => {
                                menu.invalidate_rate_style();
                                false
                            }
                        }
                    }
                };
            }
            menu.commit_applied(&final_snap, &applied, versions);

            let expected = render_badged_rgba(&bases[latest_base_idx], latest_style);
            assert_eq!(
                os_bitmap.as_ref(),
                Some(&expected),
                "OS bitmap diverged for schedule {seq:?}"
            );

            // Subsequent steady-state reconciles must emit zero writes.
            for _ in 0..10 {
                let (steady_diff, _) = menu.diff(&final_snap);
                assert_eq!(steady_diff.rate_style, None);
                assert_eq!(badge.prepare_style(latest_style), BadgePrepare::UpToDate);
                assert_eq!(
                    badge.prepare_base(bases[latest_base_idx].clone()),
                    BadgePrepare::UpToDate
                );
            }
            *total_checked += 1;
            return;
        }

        for w in 0..3 {
            if counts[w] < 3 {
                counts[w] += 1;
                seq.push(w);
                run_schedules(workload, bases, initial_style, counts, seq, total_checked);
                seq.pop();
                counts[w] -= 1;
            }
        }
    }

    let mut total_checked = 0usize;
    for (initial_style, workload) in &workloads {
        let mut counts = [0u8; 3];
        let mut seq = Vec::with_capacity(9);
        run_schedules(
            workload,
            &bases,
            *initial_style,
            &mut counts,
            &mut seq,
            &mut total_checked,
        );
    }
    assert_eq!(total_checked, 5 * 1_680);
}

#[test]
fn badge_icon_failed_style_after_confirmed_a_reconciles_across_revert_and_theme_swap() {
    use super::{TrayMenuApplied, TrayMenuSnapshot, TrayMenuState};

    fn make_base(fill: [u8; 4]) -> TrayIconBase {
        let mut rgba = Vec::with_capacity(18 * 18 * 4);
        for _ in 0..(18 * 18) {
            rgba.extend_from_slice(&fill);
        }
        TrayIconBase::from_rgba(rgba, 18, 18).unwrap()
    }

    fn make_snapshot(style: TrayRateStyle) -> TrayMenuSnapshot {
        TrayMenuSnapshot {
            status_text: "状态：运行中".to_string(),
            profile_text: "当前配置：默认".to_string(),
            toggle_proxy_text: "关闭代理",
            toggle_proxy_enabled: true,
            system_proxy_text: "系统代理",
            system_proxy_checked: true,
            system_proxy_enabled: true,
            tun_text: "TUN 模式",
            tun_checked: false,
            tun_enabled: true,
            restart_core_enabled: true,
            rate_style: style,
        }
    }

    struct OsTray {
        present: bool,
        fail_next: usize,
        bitmap: Option<(Vec<u8>, u32, u32)>,
        writes: usize,
    }

    impl OsTray {
        fn new() -> Self {
            Self {
                present: true,
                fail_next: 0,
                bitmap: None,
                writes: 0,
            }
        }

        fn set_icon(&mut self, rendered: (Vec<u8>, u32, u32)) -> bool {
            if !self.present {
                return false;
            }
            if self.fail_next > 0 {
                self.fail_next -= 1;
                return false;
            }
            self.bitmap = Some(rendered);
            self.writes += 1;
            true
        }
    }

    fn sync_style(
        menu: &mut TrayMenuState,
        badge: &mut TrayBadgeIconState,
        os: &mut OsTray,
        style: TrayRateStyle,
    ) -> usize {
        let snap = make_snapshot(style);
        let (diff, versions) = menu.diff(&snap);
        let writes_before = os.writes;
        let mut applied = TrayMenuApplied::default();
        if let Some(next_style) = diff.rate_style {
            applied.rate_style = match badge.prepare_style(next_style) {
                BadgePrepare::UpToDate => true,
                BadgePrepare::MissingBase => {
                    menu.invalidate_rate_style();
                    false
                }
                BadgePrepare::Render(job) => {
                    let ok = os.set_icon(job.render());
                    match badge.commit(job.ticket(), ok) {
                        BadgeCommitOutcome::Committed => true,
                        BadgeCommitOutcome::Failed | BadgeCommitOutcome::Conflict => {
                            menu.invalidate_rate_style();
                            false
                        }
                    }
                }
            };
        }
        menu.commit_applied(&snap, &applied, versions);
        os.writes - writes_before
    }

    fn apply_theme(
        menu: &mut TrayMenuState,
        badge: &mut TrayBadgeIconState,
        os: &mut OsTray,
        base: TrayIconBase,
    ) -> bool {
        let job = match badge.prepare_base(base) {
            BadgePrepare::UpToDate => return true,
            BadgePrepare::MissingBase => return false,
            BadgePrepare::Render(job) => job,
        };
        let ok = os.set_icon(job.render());
        match badge.commit(job.ticket(), ok) {
            BadgeCommitOutcome::Committed => true,
            BadgeCommitOutcome::Failed | BadgeCommitOutcome::Conflict => {
                menu.invalidate_rate_style();
                false
            }
        }
    }

    let base_dark = make_base([20, 20, 24, 255]);
    let base_light = make_base([235, 238, 242, 255]);

    // All 10 distinct runtime styles (3 routings × 3 active captures + standby).
    let mut styles = vec![TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::Standby,
    }];
    for routing in [
        TrayRoutingMode::Rule,
        TrayRoutingMode::Global,
        TrayRoutingMode::Direct,
    ] {
        for capture in [
            TrayCaptureMode::SystemProxy,
            TrayCaptureMode::Tun,
            TrayCaptureMode::Combined,
        ] {
            styles.push(TrayRateStyle {
                routing: Some(routing),
                capture,
            });
        }
    }
    assert_eq!(styles.len(), 10);

    let mut cases = 0usize;
    for &style_a in &styles {
        for &style_b in &styles {
            if style_a == style_b {
                continue;
            }
            for missing_tray in [true, false] {
                for revert_before_theme in [true, false] {
                    let mut menu = TrayMenuState::initial();
                    let mut badge = TrayBadgeIconState::new(Some(base_dark.clone()));
                    let mut os = OsTray::new();

                    // 1. Confirmed steady dark + A (both outer menu and inner badge cache A).
                    assert_eq!(sync_style(&mut menu, &mut badge, &mut os, style_a), 1);
                    assert_eq!(
                        os.bitmap.as_ref(),
                        Some(&render_badged_rgba(&base_dark, style_a))
                    );

                    // 2. Transition to B fails due to missing tray or set_icon Err.
                    if missing_tray {
                        os.present = false;
                    } else {
                        os.fail_next = 1;
                    }
                    assert_eq!(sync_style(&mut menu, &mut badge, &mut os, style_b), 0);

                    // 3. Tray/setter recovers; revert to A and swap to light base in both orders.
                    os.present = true;
                    os.fail_next = 0;
                    if revert_before_theme {
                        let _ = sync_style(&mut menu, &mut badge, &mut os, style_a);
                        assert!(apply_theme(
                            &mut menu,
                            &mut badge,
                            &mut os,
                            base_light.clone()
                        ));
                    } else {
                        assert!(apply_theme(
                            &mut menu,
                            &mut badge,
                            &mut os,
                            base_light.clone()
                        ));
                        let _ = sync_style(&mut menu, &mut badge, &mut os, style_a);
                    }

                    // 4. Reconcile against input snapshot A (independent of diff) and verify
                    // exact OS bitmap + inner cache key + 100 steady reconciles with 0 writes.
                    let _ = sync_style(&mut menu, &mut badge, &mut os, style_a);
                    assert_eq!(
                        os.bitmap.as_ref(),
                        Some(&render_badged_rgba(&base_light, style_a)),
                        "mismatch for A={style_a:?}, B={style_b:?}, missing_tray={missing_tray}, revert_before_theme={revert_before_theme}"
                    );
                    assert_eq!(badge.prepare_style(style_a), BadgePrepare::UpToDate);
                    assert_eq!(
                        badge.prepare_base(base_light.clone()),
                        BadgePrepare::UpToDate
                    );
                    for _ in 0..100 {
                        assert_eq!(sync_style(&mut menu, &mut badge, &mut os, style_a), 0);
                    }
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 360);
}
