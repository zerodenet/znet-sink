use super::*;
fn source(port: u16) -> Value {
    json!({"inbounds":[{"tag":"main","protocol":{"type":"mixed"},"listen":{"address":"127.0.0.2","port":port}}],"runtime":{"dns":{},"latency_test_url":"https://source.test/204"},"route":{"bypass":[]}})
}
#[test]
fn editing_port_is_global_and_preserves_unmodified_source_fields() {
    let app = AppConfig::default();
    let base = source(7891);
    let next = candidate(
        &app,
        "a",
        BTreeMap::from([("localProxy.port".into(), json!(7877))]),
        &[],
    )
    .unwrap();
    let (_, edited) = resolve(&next, Some("a"), &base).unwrap();
    assert_eq!(
        edited["inbounds"][0]["listen"],
        json!({"address":"127.0.0.2","port":7877})
    );
    assert_eq!(edited["runtime"], base["runtime"]);
    assert_eq!(
        resolve(&next, Some("b"), &source(7899)).unwrap().1["inbounds"][0]["listen"]["port"],
        7877
    );
    assert_eq!(base, source(7891));
    assert_eq!(next.local_proxy.port, app.local_proxy.port);
}
#[test]
fn subscription_refresh_keeps_edit_and_reset_reads_latest_source() {
    let app = candidate(
        &AppConfig::default(),
        "a",
        BTreeMap::from([("localProxy.port".into(), json!(7877))]),
        &[],
    )
    .unwrap();
    let app: AppConfig = serde_json::from_str(&serde_json::to_string(&app).unwrap()).unwrap();
    assert_eq!(
        resolve(&app, Some("a"), &source(7892)).unwrap().1["inbounds"][0]["listen"]["port"],
        7877
    );
    let restored = candidate(&app, "a", Edits::new(), &["localProxy.port".into()]).unwrap();
    assert_eq!(
        resolve(&restored, Some("a"), &source(7892)).unwrap().1,
        source(7892)
    );
    assert!(restored.client_edits.as_ref().unwrap().is_empty());
}
#[test]
fn edits_reject_host_process_fields_and_invalid_ports() {
    for (key, value) in [
        ("core.socket", json!("bad")),
        ("tun.enabled", json!(true)),
        ("localProxy.port", json!(0)),
        ("localProxy.port", json!("7877")),
    ] {
        assert!(
            candidate(
                &AppConfig::default(),
                "a",
                BTreeMap::from([(key.into(), value)]),
                &[]
            )
            .is_err(),
            "{key}"
        );
    }
}
#[test]
fn editing_public_url_keeps_policy_specific_url_and_tolerance() {
    let base = json!({"outbound_groups":[{"type":"url_test","tag":"a","url":"https://policy.test/204","tolerance_ms":0}]});
    let app = candidate(
        &AppConfig::default(),
        "a",
        BTreeMap::from([("urlTest.url".into(), json!("https://local.test/204"))]),
        &[],
    )
    .unwrap();
    let (_, edited) = resolve(&app, Some("a"), &base).unwrap();
    assert_eq!(edited["outbound_groups"], base["outbound_groups"]);
    assert_eq!(
        edited["runtime"]["latency_test_url"],
        "https://local.test/204"
    );
}

#[test]
fn udp_idle_timeout_is_global_and_restores_the_latest_source_value() {
    let base = json!({
        "runtime": {"udp_upstream_idle_timeout_seconds": 45},
        "route": {"bypass": []}
    });
    let app = candidate(
        &AppConfig::default(),
        "a",
        BTreeMap::from([("runtime.udpUpstreamIdleTimeoutSeconds".into(), json!(90))]),
        &[],
    )
    .unwrap();
    assert_eq!(
        resolve(&app, Some("a"), &base).unwrap().1["runtime"]["udp_upstream_idle_timeout_seconds"],
        90
    );
    assert_eq!(
        resolve(&app, Some("b"), &base).unwrap().1["runtime"]["udp_upstream_idle_timeout_seconds"],
        90
    );
    assert!(candidate(
        &AppConfig::default(),
        "a",
        BTreeMap::from([("runtime.udpUpstreamIdleTimeoutSeconds".into(), json!(0),)]),
        &[],
    )
    .is_err());
    let restored = candidate(
        &app,
        "a",
        Edits::new(),
        &["runtime.udpUpstreamIdleTimeoutSeconds".into()],
    )
    .unwrap();
    assert_eq!(resolve(&restored, Some("a"), &base).unwrap().1, base);
}

#[test]
fn legacy_explicit_switches_migrate_globally_without_inferring_defaults() {
    let mut app = AppConfig::default();
    app.overrides.listener = true;
    app.local_proxy.port = 7877;
    assert!(migrate_legacy(&mut app, Some("a")));
    assert!(!migrate_legacy(&mut app, Some("a")));
    assert_eq!(app.overrides, Default::default());
    assert_eq!(
        resolve(&app, Some("a"), &source(7891)).unwrap().1["inbounds"][0]["listen"]["port"],
        7877
    );
    assert_eq!(
        resolve(&app, Some("b"), &source(7891)).unwrap().1["inbounds"][0]["listen"]["port"],
        7877
    );
}

#[test]
fn legacy_profile_settings_promote_active_values_once_and_keep_archived_conflicts() {
    let mut app: AppConfig = serde_json::from_value(json!({"profileEdits": {
        "a": {"localProxy.port": 7877}, "b": {"localProxy.port": 8888}
    }}))
    .unwrap();
    assert!(migrate_legacy(&mut app, Some("a")));
    assert!(!migrate_legacy(&mut app, Some("b")));
    assert_eq!(app.profile_edits["b"]["localProxy.port"], 8888);
    assert_eq!(
        resolve(&app, Some("b"), &source(7892)).unwrap().1["inbounds"][0]["listen"]["port"],
        7877
    );
    let restored = candidate(&app, "b", Edits::new(), &["localProxy.port".into()]).unwrap();
    let mut restored: AppConfig = serde_json::from_value(json!(restored)).unwrap();
    assert!(!migrate_legacy(&mut restored, Some("b")));
    assert_eq!(
        resolve(&restored, Some("b"), &source(7892)).unwrap().1,
        source(7892)
    );
    assert_eq!(
        resolve(&restored, Some("a"), &source(7893)).unwrap().1,
        source(7893)
    );
}

#[test]
fn global_settings_apply_without_a_profile_and_survive_profile_preferences_removal() {
    let mut app = candidate(
        &AppConfig::default(),
        "a",
        BTreeMap::from([
            ("localProxy.port".into(), json!(7877)),
            ("tun.mtu".into(), json!(1280)),
            ("urlTest.toleranceMs".into(), json!(0)),
            ("bypass".into(), json!({"localNetworks":false,"rules":[]})),
            ("routing.injectCommonRules".into(), json!(false)),
            (
                "dns".into(),
                json!({"enabled":false,"config":null,"dnsHijack":false}),
            ),
        ]),
        &[],
    )
    .unwrap();
    app.profile_edits.clear();
    let base = json!({"inbounds": source(7892)["inbounds"], "runtime":{"tun":{"mtu":1500}},
        "outbound_groups":[{"tag":"auto","type":"url_test","tolerance_ms":50}]});
    for id in [None, Some("a"), Some("b")] {
        let (settings, resolved) = resolve(&app, id, &base).unwrap();
        assert_eq!(resolved["inbounds"][0]["listen"]["port"], 7877);
        assert_eq!(resolved["runtime"]["tun"]["mtu"], 1280);
        assert_eq!(resolved["outbound_groups"][0]["tolerance_ms"], 0);
        assert!(!settings.dns.enabled);
        assert!(settings.overrides.dns && settings.overrides.bypass && settings.overrides.rules);
        assert!(!settings.routing.inject_common_rules);
    }
}

#[test]
fn explicit_empty_inbounds_do_not_gain_a_listener_from_global_port_settings() {
    let app = candidate(
        &AppConfig::default(),
        "a",
        BTreeMap::from([("localProxy.port".into(), json!(7877))]),
        &[],
    )
    .unwrap();
    let (_, resolved) = resolve(&app, Some("b"), &json!({"inbounds":[]})).unwrap();
    assert_eq!(resolved["inbounds"], json!([]));
}

#[test]
fn settings_show_bind_address_while_system_proxy_uses_connectable_address() {
    use crate::models::proxy_config::ProxyConfigProfile;
    let mut base = source(7891);
    base["inbounds"][0]["listen"]["address"] = json!("0.0.0.0");
    let state = AppState::with_domain_data(
        AppConfig::default(),
        vec![ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            id: "a".into(),
            name: "a".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(base),
            active: true,
            managed_source: None,
            updated_at_unix_ms: 0,
            created_at_unix_ms: 0,
            capabilities: Default::default(),
        }],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(
        view(&state).unwrap()["settings"]["localProxy"]["host"],
        "0.0.0.0"
    );
    assert_eq!(
        super::super::preferences::endpoint(&state).unwrap(),
        ("127.0.0.1".into(), 7891)
    );
}

#[test]
fn local_proxy_host_edits_reject_invalid_values_and_accept_valid_addresses() {
    for invalid in [
        json!("-1"),
        json!("abc"),
        json!("999.0.0.1"),
        json!("127.0.0.1:7890"),
        json!(""),
        json!(null),
    ] {
        assert!(
            candidate_for_context(
                &AppConfig::default(),
                None,
                BTreeMap::from([("localProxy.host".into(), invalid.clone())]),
                &[],
            )
            .is_err(),
            "expected rejection for {invalid}"
        );
    }

    for (raw, expected) in [
        ("127.0.0.1", "127.0.0.1"),
        ("0.0.0.0", "0.0.0.0"),
        ("::1", "::1"),
        ("[::1]", "::1"),
        ("::", "::"),
        ("localhost", "localhost"),
        (" LOCALHOST ", "localhost"),
        ("192.168.1.5", "192.168.1.5"),
    ] {
        let next = candidate_for_context(
            &AppConfig::default(),
            None,
            BTreeMap::from([("localProxy.host".into(), json!(raw))]),
            &[],
        )
        .unwrap();
        assert_eq!(
            next.client_edits.as_ref().unwrap()["localProxy.host"],
            expected
        );
    }
}

#[test]
fn global_settings_view_save_and_restore_work_without_active_profile() {
    let default_app = AppConfig::default();
    let empty_state =
        AppState::with_domain_data(default_app.clone(), vec![], vec![], vec![], vec![]);
    let initial = view(&empty_state).unwrap();
    assert_eq!(initial["profileId"], "");
    assert_eq!(initial["sourceEndpoint"], Value::Null);
    assert_eq!(initial["groupTolerances"], json!([]));
    assert_eq!(
        initial["settings"]["localProxy"]["host"],
        default_app.local_proxy.host
    );
    assert_eq!(
        initial["settings"]["localProxy"]["port"],
        default_app.local_proxy.port
    );
    assert_eq!(
        initial["settings"]["urlTest"]["url"],
        default_app.url_test.url
    );
    assert_eq!(
        initial["settings"]["urlTest"]["toleranceMs"],
        default_app.url_test.tolerance_ms
    );

    let saved = candidate_for_context(
        &default_app,
        None,
        BTreeMap::from([
            ("urlTest.url".into(), json!("https://probe.example/204")),
            ("urlTest.toleranceMs".into(), json!(120)),
            ("localProxy.host".into(), json!("0.0.0.0")),
            ("localProxy.port".into(), json!(8899)),
        ]),
        &[],
    )
    .unwrap();
    let edited_state = AppState::with_domain_data(saved.clone(), vec![], vec![], vec![], vec![]);
    let updated = view(&edited_state).unwrap();
    assert_eq!(updated["profileId"], "");
    assert_eq!(updated["sourceEndpoint"], Value::Null);
    assert_eq!(
        updated["settings"]["urlTest"]["url"],
        "https://probe.example/204"
    );
    assert_eq!(updated["settings"]["urlTest"]["toleranceMs"], 120);
    assert_eq!(updated["settings"]["localProxy"]["host"], "0.0.0.0");
    assert_eq!(updated["settings"]["localProxy"]["port"], 8899);
    assert_eq!(
        updated["editedFields"],
        json!([
            "localProxy.host",
            "localProxy.port",
            "urlTest.toleranceMs",
            "urlTest.url"
        ])
    );

    let restored = candidate_for_context(
        &saved,
        None,
        Edits::new(),
        &[
            "urlTest.url".into(),
            "urlTest.toleranceMs".into(),
            "localProxy.host".into(),
            "localProxy.port".into(),
        ],
    )
    .unwrap();
    assert!(restored.client_edits.as_ref().unwrap().is_empty());
    let restored_state = AppState::with_domain_data(restored, vec![], vec![], vec![], vec![]);
    let restored_view = view(&restored_state).unwrap();
    assert_eq!(
        restored_view["settings"]["localProxy"]["host"],
        default_app.local_proxy.host
    );
    assert_eq!(
        restored_view["settings"]["localProxy"]["port"],
        default_app.local_proxy.port
    );
    assert_eq!(
        restored_view["settings"]["urlTest"]["url"],
        default_app.url_test.url
    );
    assert_eq!(
        restored_view["settings"]["urlTest"]["toleranceMs"],
        default_app.url_test.tolerance_ms
    );

    for scoped_key in ["endpoints", "routeRules", "ruleSetReferences"] {
        let change_err = candidate_for_context(
            &default_app,
            None,
            BTreeMap::from([(scoped_key.into(), json!({}))]),
            &[],
        )
        .unwrap_err();
        assert_eq!(change_err.code, "invalid_argument");
        assert_eq!(change_err.message, "请先选择一份配置，再修改配置专属设置");

        let reset_err =
            candidate_for_context(&default_app, None, Edits::new(), &[scoped_key.into()])
                .unwrap_err();
        assert_eq!(reset_err.code, "invalid_argument");
        assert_eq!(reset_err.message, "请先选择一份配置，再修改配置专属设置");
    }
}

#[test]
fn global_settings_saved_without_profile_apply_after_profile_is_activated() {
    use crate::models::proxy_config::ProxyConfigProfile;
    let saved = candidate_for_context(
        &AppConfig::default(),
        None,
        BTreeMap::from([
            ("urlTest.url".into(), json!("https://probe.example/204")),
            ("urlTest.toleranceMs".into(), json!(85)),
            ("localProxy.host".into(), json!("192.168.1.5")),
            ("localProxy.port".into(), json!(8899)),
        ]),
        &[],
    )
    .unwrap();

    let mut base = source(7891);
    base["outbound_groups"] = json!([{
        "tag": "auto",
        "type": "url_test",
        "tolerance_ms": 50
    }]);
    let (_, effective) = resolve(&saved, Some("imported"), &base).unwrap();
    assert_eq!(
        effective["inbounds"][0]["listen"],
        json!({"address": "192.168.1.5", "port": 8899})
    );
    assert_eq!(
        effective["runtime"]["latency_test_url"],
        "https://probe.example/204"
    );
    assert_eq!(effective["outbound_groups"][0]["tolerance_ms"], 85);

    let state = AppState::with_domain_data(
        saved.clone(),
        vec![ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            id: "imported".into(),
            name: "Imported".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(base),
            active: true,
            managed_source: None,
            updated_at_unix_ms: 0,
            created_at_unix_ms: 0,
            capabilities: Default::default(),
        }],
        vec![],
        vec![],
        vec![],
    );
    let current = view(&state).unwrap();
    assert_eq!(current["profileId"], "imported");
    assert_eq!(current["settings"]["localProxy"]["host"], "192.168.1.5");
    assert_eq!(current["settings"]["localProxy"]["port"], 8899);
    assert_eq!(
        current["settings"]["urlTest"]["url"],
        "https://probe.example/204"
    );
    assert_eq!(current["settings"]["urlTest"]["toleranceMs"], 85);

    // Explicit empty inbounds still never gain a listener from saved global localProxy edits,
    // without blocking resolution, view readback, or unrelated urlTest overrides.
    let empty_base = json!({
        "inbounds": [],
        "outbound_groups": [{
            "tag": "auto",
            "type": "url_test",
            "tolerance_ms": 50
        }]
    });
    let (_, empty_effective) = resolve(&saved, Some("empty"), &empty_base).unwrap();
    assert_eq!(empty_effective["inbounds"], json!([]));
    assert_eq!(
        empty_effective["runtime"]["latency_test_url"],
        "https://probe.example/204"
    );
    assert_eq!(empty_effective["outbound_groups"][0]["tolerance_ms"], 85);

    let empty_profile_state = AppState::with_domain_data(
        saved.clone(),
        vec![ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            id: "empty".into(),
            name: "Empty".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(empty_base),
            active: true,
            managed_source: None,
            updated_at_unix_ms: 0,
            created_at_unix_ms: 0,
            capabilities: Default::default(),
        }],
        vec![],
        vec![],
        vec![],
    );
    let empty_view = view(&empty_profile_state).unwrap();
    assert_eq!(empty_view["profileId"], "empty");
    assert_eq!(empty_view["settings"]["localProxy"]["host"], "");
    assert_eq!(empty_view["settings"]["localProxy"]["port"], 0);
    assert_eq!(
        empty_view["settings"]["urlTest"]["url"],
        "https://probe.example/204"
    );
    assert_eq!(empty_view["settings"]["urlTest"]["toleranceMs"], 85);
    assert_eq!(
        empty_view["editedFields"],
        json!([
            "localProxy.host",
            "localProxy.port",
            "urlTest.toleranceMs",
            "urlTest.url"
        ])
    );

    let non_proxy_base = json!({
        "inbounds": [{"tag": "tun-in", "protocol": {"type": "tun"}}],
        "outbound_groups": [{"tag": "auto", "type": "url_test", "tolerance_ms": 50}]
    });
    let (_, non_proxy_effective) = resolve(&saved, Some("tun-only"), &non_proxy_base).unwrap();
    assert_eq!(non_proxy_effective["inbounds"], non_proxy_base["inbounds"]);
    assert_eq!(
        non_proxy_effective["runtime"]["latency_test_url"],
        "https://probe.example/204"
    );

    let cleared = candidate_for_context(
        &saved,
        Some("empty"),
        Edits::new(),
        &["localProxy.host".into(), "localProxy.port".into()],
    )
    .unwrap();
    assert!(!cleared
        .client_edits
        .as_ref()
        .unwrap()
        .contains_key("localProxy.host"));
    assert!(!cleared
        .client_edits
        .as_ref()
        .unwrap()
        .contains_key("localProxy.port"));
}

#[test]
fn sparse_edits_reject_null_for_non_nullable_fields_and_allow_explicit_nullable_tun_fields() {
    let default_app = AppConfig::default();
    for key in [
        "localProxy.host",
        "localProxy.port",
        "urlTest.url",
        "urlTest.toleranceMs",
        "runtime.udpUpstreamIdleTimeoutSeconds",
        "dns",
        "bypass",
        "routing.injectCommonRules",
        "tun.tag",
        "tun.addr",
        "tun.mtu",
        "tun.includeCidrs",
        "tun.excludeCidrs",
        "tun.dualStack",
        "tun.dnsHijack",
        "tun.autoRoute",
        "tun.strictRoute",
    ] {
        assert!(
            candidate_for_context(
                &default_app,
                None,
                BTreeMap::from([(key.into(), Value::Null)]),
                &[],
            )
            .is_err(),
            "expected null rejection for {key}"
        );
    }

    for (key, bad_value) in [
        ("tun.autoRoute", json!("true")),
        ("tun.strictRoute", json!(1)),
        ("dns", json!({"enabled": true})),
        ("localProxy.host", json!("[127.0.0.1]")),
        ("localProxy.host", json!("[localhost]")),
        ("localProxy.host", json!("224.0.0.1")),
        ("localProxy.host", json!("ff02::1")),
        ("localProxy.host", json!("::ffff:224.0.0.1")),
    ] {
        assert!(
            candidate_for_context(
                &default_app,
                None,
                BTreeMap::from([(key.into(), bad_value.clone())]),
                &[],
            )
            .is_err(),
            "expected rejection for {key}={bad_value}"
        );
    }

    for nullable in ["tun.name", "tun.secondaryAddr"] {
        let next = candidate_for_context(
            &default_app,
            None,
            BTreeMap::from([(nullable.into(), Value::Null)]),
            &[],
        )
        .unwrap();
        assert_eq!(next.client_edits.as_ref().unwrap()[nullable], Value::Null);
        assert!(settings_strict(&next, None, &json!({})).is_ok());
    }
}

#[test]
fn legacy_corrupt_client_edits_never_project_to_runtime_and_remain_recoverable() {
    let mut corrupt = AppConfig::default();
    corrupt.client_edits = Some(BTreeMap::from([
        ("localProxy.host".into(), json!("224.0.0.1")),
        ("localProxy.port".into(), Value::Null),
        ("tun.mtu".into(), Value::Null),
        ("urlTest.toleranceMs".into(), json!(85)),
    ]));

    let base = source(7891);
    assert!(resolve(&corrupt, Some("a"), &base).is_err());
    assert!(resolve(&corrupt, None, &json!({})).is_err());
    assert!(settings_strict(&corrupt, None, &json!({})).is_err());

    let state = AppState::with_domain_data(corrupt.clone(), vec![], vec![], vec![], vec![]);
    let read_view = view(&state).unwrap();
    assert_eq!(
        read_view["settings"]["localProxy"]["host"],
        AppConfig::default().local_proxy.host
    );
    assert_eq!(
        read_view["settings"]["localProxy"]["port"],
        AppConfig::default().local_proxy.port
    );
    assert_eq!(read_view["settings"]["urlTest"]["toleranceMs"], 85);
    assert_eq!(
        read_view["editedFields"],
        json!([
            "localProxy.host",
            "localProxy.port",
            "tun.mtu",
            "urlTest.toleranceMs"
        ])
    );

    let recovered = candidate_for_context(
        &corrupt,
        None,
        BTreeMap::from([("localProxy.host".into(), json!("[::1]"))]),
        &["localProxy.port".into(), "tun.mtu".into()],
    )
    .unwrap();
    assert_eq!(
        recovered.client_edits.as_ref().unwrap()["localProxy.host"],
        "::1"
    );
    assert!(resolve(&recovered, Some("a"), &base).is_ok());
    assert!(settings_strict(&recovered, None, &json!({})).is_ok());
}

#[test]
fn resolve_normalizes_bracketed_ipv6_host_and_migration_skips_invalid_legacy_hosts() {
    let mut app = AppConfig::default();
    app.client_edits = Some(BTreeMap::from([("localProxy.host".into(), json!("[::1]"))]));
    let (_, resolved) = resolve(&app, Some("a"), &source(7891)).unwrap();
    assert_eq!(resolved["inbounds"][0]["listen"]["address"], "::1");

    let mut legacy_profile: AppConfig = serde_json::from_value(json!({
        "profileEdits": {
            "a": {
                "localProxy.host": " [::1] ",
                "localProxy.port": 7877
            }
        }
    }))
    .unwrap();
    assert!(migrate_legacy(&mut legacy_profile, Some("a")));
    assert_eq!(
        legacy_profile.client_edits.as_ref().unwrap()["localProxy.host"],
        "::1"
    );

    let mut invalid_legacy_profile: AppConfig = serde_json::from_value(json!({
        "profileEdits": {
            "a": {
                "localProxy.host": "[127.0.0.1]",
                "localProxy.port": 0
            }
        }
    }))
    .unwrap();
    assert!(migrate_legacy(&mut invalid_legacy_profile, Some("a")));
    assert!(!invalid_legacy_profile
        .client_edits
        .as_ref()
        .unwrap()
        .contains_key("localProxy.host"));
    assert!(!invalid_legacy_profile
        .client_edits
        .as_ref()
        .unwrap()
        .contains_key("localProxy.port"));

    let mut invalid_flag_app = AppConfig::default();
    invalid_flag_app.overrides.listener = true;
    invalid_flag_app.local_proxy.host = "224.0.0.1".into();
    invalid_flag_app.local_proxy.port = 7877;
    assert!(migrate_legacy(&mut invalid_flag_app, None));
    assert!(!invalid_flag_app
        .client_edits
        .as_ref()
        .unwrap()
        .contains_key("localProxy.host"));
    assert_eq!(
        invalid_flag_app.client_edits.as_ref().unwrap()["localProxy.port"],
        7877
    );
    assert_eq!(invalid_flag_app.local_proxy.host, "127.0.0.1");
    assert!(!migrate_legacy(&mut invalid_flag_app, None));
}

#[test]
fn tun_addr_and_secondary_addr_validate_cidr_before_persistence_and_during_resolve() {
    let default_app = AppConfig::default();
    for (key, bad_value) in [
        ("tun.addr", json!("10.66.0.1")),
        ("tun.addr", json!("not-a-cidr")),
        ("tun.addr", json!("10.66.0.1/33")),
        ("tun.addr", json!(123)),
        ("tun.secondaryAddr", json!("fd66::1")),
        ("tun.secondaryAddr", json!("fd66::1/129")),
        ("tun.secondaryAddr", json!("")),
        ("tun.secondaryAddr", json!(123)),
    ] {
        assert!(
            candidate_for_context(
                &default_app,
                None,
                BTreeMap::from([(key.into(), bad_value.clone())]),
                &[],
            )
            .is_err(),
            "expected candidate rejection for {key}={bad_value}"
        );

        let mut persisted = AppConfig::default();
        persisted.client_edits = Some(BTreeMap::from([(key.into(), bad_value.clone())]));
        assert!(
            resolve(&persisted, None, &json!({})).is_err(),
            "expected resolve rejection for {key}={bad_value}"
        );
    }

    let valid = candidate_for_context(
        &default_app,
        None,
        BTreeMap::from([
            ("tun.addr".into(), json!("10.88.0.1/24")),
            ("tun.secondaryAddr".into(), json!("fd66::1/64")),
        ]),
        &[],
    )
    .unwrap();
    assert!(resolve(&valid, None, &json!({})).is_ok());
}

#[test]
fn candidate_for_context_heals_untouched_corrupt_edits_while_rejecting_bad_new_input() {
    let mut corrupt = AppConfig::default();
    corrupt.client_edits = Some(BTreeMap::from([
        ("localProxy.host".into(), json!("224.0.0.1")),
        ("tun.addr".into(), json!("not-a-cidr")),
        ("urlTest.toleranceMs".into(), json!(85)),
    ]));

    // Invalid new input must still be rejected.
    for (key, bad) in [
        ("urlTest.toleranceMs", json!("bad")),
        ("localProxy.host", json!("224.0.0.1")),
        ("tun.addr", json!("bad-cidr")),
    ] {
        assert!(
            candidate_for_context(&corrupt, None, BTreeMap::from([(key.into(), bad)]), &[])
                .is_err(),
            "expected rejection for bad new input {key}"
        );
    }

    // Saving an unrelated card self-heals untouched corrupt edits.
    let healed = candidate_for_context(
        &corrupt,
        None,
        BTreeMap::from([("urlTest.toleranceMs".into(), json!(120))]),
        &[],
    )
    .unwrap();
    let edits = healed.client_edits.as_ref().unwrap();
    assert!(!edits.contains_key("localProxy.host"));
    assert!(!edits.contains_key("tun.addr"));
    assert_eq!(edits["urlTest.toleranceMs"], json!(120));
    validate_client_edits(&healed, edits).unwrap();
    assert!(settings_strict(&healed, None, &json!({})).is_ok());

    // Resetting an unrelated card also self-heals untouched corrupt edits.
    let reset_healed = candidate_for_context(
        &corrupt,
        None,
        Edits::new(),
        &["urlTest.toleranceMs".into()],
    )
    .unwrap();
    assert!(reset_healed.client_edits.as_ref().unwrap().is_empty());
}

#[test]
fn invalid_legacy_top_level_local_proxy_host_is_sanitized_in_migration_and_readback() {
    for bad_host in ["[127.0.0.1]", "224.0.0.1", "example.com"] {
        let mut with_flag = AppConfig::default();
        with_flag.overrides.listener = true;
        with_flag.local_proxy.host = bad_host.into();
        assert!(migrate_legacy(&mut with_flag, None));
        assert_eq!(with_flag.local_proxy.host, "127.0.0.1");
        assert!(!with_flag
            .client_edits
            .as_ref()
            .unwrap()
            .contains_key("localProxy.host"));

        let mut without_flag = AppConfig::default();
        without_flag.local_proxy.host = bad_host.into();
        let readback = settings_strict(&without_flag, None, &json!({})).unwrap();
        assert_eq!(readback["localProxy"]["host"], "127.0.0.1");
        assert!(migrate_legacy(&mut without_flag, None));
        assert_eq!(without_flag.local_proxy.host, "127.0.0.1");
        assert!(!migrate_legacy(&mut without_flag, None));
    }

    let mut bracketed_v6 = AppConfig::default();
    bracketed_v6.overrides.listener = true;
    bracketed_v6.local_proxy.host = " [::1] ".into();
    assert!(migrate_legacy(&mut bracketed_v6, None));
    assert_eq!(bracketed_v6.local_proxy.host, "::1");
    assert_eq!(
        bracketed_v6.client_edits.as_ref().unwrap()["localProxy.host"],
        "::1"
    );
}

#[test]
fn tun_dual_stack_fake_ip_validation_trims_cidrs_and_isolates_corrupt_bypass() {
    // Trimmed TUN CIDRs are stored cleanly when dualStack is enabled with opposite families.
    let dual = candidate_for_context(
        &AppConfig::default(),
        None,
        BTreeMap::from([
            ("tun.dualStack".into(), json!(true)),
            ("tun.addr".into(), json!(" 172.19.0.1/30 ")),
            ("tun.secondaryAddr".into(), json!(" fdfe:dcba:9876::1/126 ")),
        ]),
        &[],
    )
    .unwrap();
    let edits = dual.client_edits.as_ref().unwrap();
    assert_eq!(edits["tun.addr"], json!("172.19.0.1/30"));
    assert_eq!(edits["tun.secondaryAddr"], json!("fdfe:dcba:9876::1/126"));
    validate_combined_tun_and_dns(&dual, None, &json!({})).unwrap();

    // !dualStack forbids non-empty secondaryAddr.
    let mut single_with_secondary = dual.clone();
    single_with_secondary
        .client_edits
        .as_mut()
        .unwrap()
        .insert("tun.dualStack".into(), json!(false));
    assert!(validate_combined_tun_and_dns(&single_with_secondary, None, &json!({})).is_err());

    // Same-family dualStack (IPv4 + IPv4) is rejected.
    let mut same_family = dual.clone();
    same_family
        .client_edits
        .as_mut()
        .unwrap()
        .insert("tun.secondaryAddr".into(), json!("172.20.0.1/30"));
    assert!(validate_combined_tun_and_dns(&same_family, None, &json!({})).is_err());

    // Fake-IP CIDR overlapping TUN addr is rejected.
    let mut overlapping = AppConfig::default();
    overlapping.client_edits = Some(BTreeMap::from([
        ("tun.addr".into(), json!("198.18.0.1/24")),
        (
            "dns".into(),
            json!({
                "enabled": true,
                "config": {
                    "servers": { "sys": { "type": "system" } },
                    "default_server": "sys",
                    "answer": { "type": "fake_ip", "cidr": "198.18.0.0/15", "ttl_seconds": 60 }
                },
                "dnsHijack": false
            }),
        ),
    ]));
    assert!(validate_combined_tun_and_dns(&overlapping, None, &json!({})).is_err());

    // Corrupt app.bypass must not block saving an unrelated setting via app_config::prepare_update.
    let mut corrupt_bypass = AppConfig::default();
    corrupt_bypass.bypass = Some(crate::models::app_config::AppBypassConfig {
        local_networks: true,
        rules: vec!["not a valid entry !!!".into()],
    });
    let patch: AppConfigPatch =
        serde_json::from_value(json!({ "ui": { "theme": "dark" } })).unwrap();
    let updated = crate::services::app_config::prepare_update(&corrupt_bypass, patch).unwrap();
    assert_eq!(updated.ui.theme, "dark");

    // sanitize_for_read_with_source strips sourceDigest-mismatched profile_edits[active_id].
    let mut with_stale_profile_edit = AppConfig::default();
    with_stale_profile_edit.profile_edits.insert(
        "p1".into(),
        BTreeMap::from([(
            "routeRules".into(),
            json!({
                "sourceDigest": "0000000000000000000000000000000000000000000000000000000000000000",
                "rules": []
            }),
        )]),
    );
    let source = json!({
        "inbounds": [{ "tag": "mixed-in", "listen": { "address": "127.0.0.1", "port": 7890 }, "protocol": { "type": "mixed" } }],
        "route": { "rules": [], "final": { "type": "direct" } }
    });
    let sanitized =
        sanitize_for_read_with_source(&with_stale_profile_edit, Some("p1"), Some(&source));
    assert!(sanitized
        .profile_edits
        .get("p1")
        .and_then(|m| m.get("routeRules"))
        .is_none());
    assert!(resolve(&sanitized, Some("p1"), &source).is_ok());

    // settings_with_options exposes profile /runtime/dns when prefer_profile_dns is true.
    let profile_dns_source = json!({
        "runtime": {
            "dns": {
                "servers": { "prof": { "type": "udp", "host": "9.9.9.9", "port": 53 } },
                "default_server": "prof"
            }
        }
    });
    let view = settings_with_options(&AppConfig::default(), Some("p1"), &profile_dns_source, true)
        .unwrap();
    assert_eq!(view["dns"]["enabled"], json!(true));
    assert_eq!(view["dns"]["config"]["default_server"], json!("prof"));
}
