use super::*;

#[test]
fn changing_the_listening_port_updates_runtime_and_system_proxy_together() {
    let old = AppConfig::default();
    let mut next = old.clone();
    next.local_proxy.port += 1;
    let effects = between(&old, &next);
    assert!(effects.recompose && effects.retarget_proxy && !effects.restart);
}

#[test]
fn launch_preference_is_not_a_request_to_stop_the_running_kernel() {
    let old = AppConfig::default();
    let mut next = old.clone();
    next.core.auto_start = !old.core.auto_start;
    let effects = between(&old, &next);
    assert!(!effects.restart && !effects.recompose && !effects.retarget_proxy);
    next.core.executable_path = Some("replacement".into());
    assert!(between(&old, &next).restart);
}

#[test]
fn routing_preferences_require_runtime_recomposition() {
    let old = AppConfig::default();
    let mut next = old.clone();
    next.routing.inject_common_rules = !old.routing.inject_common_rules;
    assert!(between(&old, &next).recompose);
}

#[test]
fn unified_bypass_updates_both_consumers_and_rebuilds_tun_only_for_changed_networks() {
    let mut old = AppConfig::default();
    crate::services::bypass::normalize(&mut old).unwrap();
    let mut next = old.clone();
    next.bypass
        .as_mut()
        .unwrap()
        .rules
        .push("*.example.org".into());
    crate::services::bypass::normalize(&mut next).unwrap();
    let changes = between(&old, &next);
    assert!(changes.recompose && changes.retarget_proxy && !changes.restart);
    next.bypass
        .as_mut()
        .unwrap()
        .rules
        .push("16.0.0.0/8".into());
    crate::services::bypass::normalize(&mut next).unwrap();
    let changes = between(&old, &next);
    assert!(changes.restart && changes.recompose && changes.retarget_proxy);
}

#[test]
fn network_changes_rebuild_profile_owned_tun_even_if_its_family_differs_from_app_defaults() {
    let mut old = AppConfig::default();
    old.tun.dual_stack = false;
    crate::services::bypass::normalize(&mut old).unwrap();
    let mut next = old.clone();
    next.bypass
        .as_mut()
        .unwrap()
        .rules
        .push("2001:db8::/32".into());
    crate::services::bypass::normalize(&mut next).unwrap();
    assert_eq!(old.tun.exclude_cidrs, next.tun.exclude_cidrs);
    assert!(between(&old, &next).restart);
}

#[test]
fn changing_public_probe_url_recomposes_without_restarting_or_retargeting_proxy() {
    let old = AppConfig::default();
    let mut next = old.clone();
    next.url_test.url = "https://probe.example/204".into();
    let effects = between(&old, &next);
    assert!(effects.recompose && !effects.restart && !effects.retarget_proxy);
}

#[test]
fn global_port_edit_and_reset_retarget_proxy_without_restarting_capture() {
    let old = AppConfig::default();
    let next = crate::configuration::local_edits::candidate(
        &old,
        "profile",
        std::collections::BTreeMap::from([("localProxy.port".into(), serde_json::json!(7877))]),
        &[],
    )
    .unwrap();
    for effects in [between(&old, &next), between(&next, &old)] {
        assert!(effects.recompose && effects.retarget_proxy && !effects.restart);
    }
}

#[test]
fn global_dns_and_tun_changes_rebuild_capture_with_unchanged_raw_defaults() {
    let old = AppConfig::default();
    for changes in [
        std::collections::BTreeMap::from([("tun.mtu".into(), serde_json::json!(1280))]),
        std::collections::BTreeMap::from([(
            "dns".into(),
            serde_json::json!({
                "enabled":false,"config":null,"dnsHijack":false
            }),
        )]),
    ] {
        let next = crate::configuration::local_edits::candidate(&old, "a", changes, &[]).unwrap();
        assert_eq!(old.tun, next.tun);
        assert_eq!(old.dns, next.dns);
        for effects in [between(&old, &next), between(&next, &old)] {
            assert!(effects.restart && effects.recompose);
        }
    }
}

#[test]
fn bootstrap_without_active_profile_skips_recompose_and_restarts_only_for_core_launch_changes() {
    let old = AppConfig::default();

    // Global network/capture edits should not restart or recompose a bootstrap kernel.
    for changes in [
        std::collections::BTreeMap::from([("tun.mtu".into(), serde_json::json!(1280))]),
        std::collections::BTreeMap::from([("localProxy.port".into(), serde_json::json!(8899))]),
        std::collections::BTreeMap::from([(
            "routing.injectCommonRules".into(),
            serde_json::json!(false),
        )]),
        std::collections::BTreeMap::from([(
            "dns".into(),
            serde_json::json!({"enabled": false, "config": null, "dnsHijack": false}),
        )]),
    ] {
        let next =
            crate::configuration::local_edits::candidate_for_context(&old, None, changes, &[])
                .unwrap();
        let effects = between(&old, &next);
        assert_eq!(effects.runtime_action(false), (false, false));
        assert!(effects.runtime_action(true).0 || effects.runtime_action(true).1);
    }

    // Core process launch parameter changes still require restart even without an active profile.
    for mutate in [
        |cfg: &mut AppConfig| cfg.core.executable_path = Some("/opt/zero".into()),
        |cfg: &mut AppConfig| cfg.core.socket = Some("/tmp/new.sock".into()),
        |cfg: &mut AppConfig| cfg.core.working_dir = Some("/tmp/work".into()),
        |cfg: &mut AppConfig| cfg.core.config_path = Some("/tmp/cfg.json".into()),
    ] {
        let mut next = old.clone();
        mutate(&mut next);
        let effects = between(&old, &next);
        assert_eq!(effects.runtime_action(false), (true, false));
        assert_eq!(effects.runtime_action(true), (true, false));
    }
}
