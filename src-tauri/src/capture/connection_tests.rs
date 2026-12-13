use super::*;

fn test_state(
    app: crate::models::app_config::AppConfig,
    configs: Vec<crate::models::proxy_config::ProxyConfig>,
    active: Option<&str>,
) -> AppState {
    let state = AppState::new(app);
    for mut config in configs {
        state
            .db()
            .upsert_proxy_config(&mut config, None, false)
            .unwrap();
    }
    let mut app = state.get_app_config().unwrap();
    app.active_proxy_config_id = active.map(str::to_owned);
    state.db().save_app_config(&app).unwrap();
    state.sync_memory_from_db().unwrap();
    state
}

#[test]
fn status_poll_does_not_restore_proxy_during_a_configuration_operation() {
    let state = AppState::default();
    let _operation = state.proxy_config_operation().try_lock().unwrap();
    assert!(
        !restore_idle_proxy(&state, &CoreProcessState::Exited, || panic!(
            "must not restore during upgrade"
        ))
        .unwrap()
    );
}

#[test]
fn status_poll_does_not_restore_proxy_during_startup() {
    let state = AppState::default();
    assert!(
        !restore_idle_proxy(&state, &CoreProcessState::Starting, || panic!(
            "must not restore during startup"
        ))
        .unwrap()
    );
}

#[test]
fn idle_proxy_recovery_propagates_failure_instead_of_claiming_off() {
    let state = AppState::default();
    let error = restore_idle_proxy(&state, &CoreProcessState::Exited, || {
        Err(AppError::internal("permission denied"))
    })
    .unwrap_err();
    assert_eq!(error.message, "permission denied");
    assert!(restore_idle_proxy(&state, &CoreProcessState::Exited, || Ok(())).unwrap());
}

#[test]
fn connect_requires_active_proxy_config_with_object_content() {
    use serde_json::json;
    for (content, active) in [
        (None, None),
        (Some(json!({"outbounds":[]})), None),
        (None, Some("profile")),
        (Some(json!([])), Some("profile")),
    ] {
        let state = test_state(Default::default(), vec![fixture(content)], active);
        let error = ensure_active_proxy_config(&state).unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert!(error.message.contains("no active proxy config"));
    }
    let state = test_state(
        Default::default(),
        vec![fixture(Some(json!({"outbounds":[]})))],
        Some("profile"),
    );
    ensure_active_proxy_config(&state).unwrap();
}

fn fixture(content: Option<serde_json::Value>) -> crate::models::proxy_config::ProxyConfig {
    crate::models::proxy_config::ProxyConfig {
        id: "profile".into(),
        name: "Profile".into(),
        position: 0,
        content,
        preserve_rules: None,
        prefer_profile_dns: None,
        subscription: None,
        selections: Default::default(),
        rule_sets: vec![],
        endpoint_preferences: Default::default(),
        managed_source: None,
        revision: 1,
        created_at_unix_ms: 1,
        updated_at_unix_ms: 1,
        capabilities: Default::default(),
    }
}

#[test]
fn local_proxy_endpoint_projects_selected_listener_and_has_no_idle_phantom_endpoint() {
    use serde_json::json;
    let with_content = |content| {
        test_state(
            Default::default(),
            vec![fixture(Some(content))],
            Some("profile"),
        )
    };
    assert_eq!(
        local_proxy_endpoint(&AppState::default()).unwrap(),
        (String::new(), 0)
    );
    let empty = with_content(json!({"inbounds":[]}));
    let cfg = empty.get_app_config().unwrap();
    assert_eq!(
        local_proxy_endpoint(&empty).unwrap(),
        (
            cfg.system_proxy.local_proxy.host,
            cfg.system_proxy.local_proxy.port
        )
    );
    let mixed = with_content(json!({"inbounds":[{
        "tag":"mixed-in", "listen":{"address":"127.0.0.2","port":7891}, "protocol":{"type":"mixed"}
    }]}));
    assert_eq!(
        local_proxy_endpoint(&mixed).unwrap(),
        ("127.0.0.2".into(), 7891)
    );
    assert!(local_proxy_endpoint(&with_content(json!({"inbounds":{}}))).is_err());
}
