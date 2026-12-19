use super::*;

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
        let state = AppState::with_test_configs(Default::default(), vec![fixture(content)], active);
        let error = ensure_active_proxy_config(&state).unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert!(error.message.contains("no active proxy config"));
    }
    let state = AppState::with_test_configs(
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
        dns_preference: Default::default(),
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
fn local_proxy_endpoint_uses_client_listener_and_has_no_idle_phantom_endpoint() {
    use serde_json::json;
    let with_content = |content| {
        let mut app = crate::models::app_config::AppConfig::default();
        // The same client-managed listener must be reported with or without
        // a competing mixed inbound in the subscription.
        app.system_proxy.local_proxy.host = "127.0.0.1".into();
        app.system_proxy.local_proxy.port = 17890;
        AppState::with_test_configs(app, vec![fixture(Some(content))], Some("profile"))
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
        ("127.0.0.1".into(), 17890)
    );
    assert!(local_proxy_endpoint(&with_content(json!({"inbounds":{}}))).is_err());
}
