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
    use crate::models::{
        app_config::AppConfig,
        proxy_config::{ProxyConfigCapabilities, ProxyConfigProfile},
    };
    use serde_json::json;

    let profile = |id: &str, active: bool, content: Option<serde_json::Value>| ProxyConfigProfile {
        preserve_rules: None,
        prefer_profile_dns: None,
        policy_selections: Default::default(),
        id: id.into(),
        name: id.into(),
        kernel: "zero".into(),
        format: "json".into(),
        path: None,
        content,
        active,
        managed_source: None,
        updated_at_unix_ms: 1,
        created_at_unix_ms: 1,
        capabilities: ProxyConfigCapabilities::default(),
    };

    for profiles in [
        vec![],
        vec![profile("inactive", false, Some(json!({ "outbounds": [] })))],
        vec![profile("missing-content", true, None)],
        vec![profile("non-object", true, Some(json!([])))],
    ] {
        let state =
            AppState::with_domain_data(AppConfig::default(), profiles, vec![], vec![], vec![]);
        let error = require_active_proxy_config_id(&state).unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert!(error.message.contains("no active proxy config"));
    }

    let valid_state = AppState::with_domain_data(
        AppConfig::default(),
        vec![profile("active", true, Some(json!({ "outbounds": [] })))],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(
        require_active_proxy_config_id(&valid_state).unwrap(),
        "active"
    );
}

#[test]
fn local_proxy_endpoint_falls_back_to_empty_when_no_proxy_inbound_and_preserves_parse_errors() {
    use crate::models::{
        app_config::AppConfig,
        proxy_config::{ProxyConfigCapabilities, ProxyConfigProfile},
    };
    use serde_json::json;

    let with_content = |app: AppConfig, content: serde_json::Value| {
        AppState::with_domain_data(
            app,
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: Default::default(),
                id: "active".into(),
                name: "Active".into(),
                kernel: "zero".into(),
                format: "json".into(),
                path: None,
                content: Some(content),
                active: true,
                managed_source: None,
                updated_at_unix_ms: 1,
                created_at_unix_ms: 1,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            vec![],
            vec![],
            vec![],
        )
    };

    let empty_inbounds = with_content(AppConfig::default(), json!({ "inbounds": [] }));
    assert_eq!(
        local_proxy_endpoint(&empty_inbounds).unwrap(),
        (String::new(), 0)
    );

    let tun_only = with_content(
        AppConfig::default(),
        json!({ "inbounds": [{ "tag": "tun-in", "protocol": { "type": "tun" } }] }),
    );
    assert_eq!(local_proxy_endpoint(&tun_only).unwrap(), (String::new(), 0));

    let with_mixed = with_content(
        AppConfig::default(),
        json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.2", "port": 7891 },
                "protocol": { "type": "mixed" }
            }]
        }),
    );
    assert_eq!(
        local_proxy_endpoint(&with_mixed).unwrap(),
        ("127.0.0.2".to_string(), 7891)
    );

    // No active profile must NOT fabricate a phantom 127.0.0.1:7890 endpoint.
    let no_active =
        AppState::with_domain_data(AppConfig::default(), vec![], vec![], vec![], vec![]);
    assert_eq!(
        local_proxy_endpoint(&no_active).unwrap(),
        (String::new(), 0)
    );

    // Historical corrupt client_edits must be sanitized on read rather than blocking
    // status queries, disconnect, or idle system proxy recovery.
    let mut corrupt = AppConfig::default();
    corrupt.client_edits = Some(std::collections::BTreeMap::from([(
        "localProxy.host".into(),
        json!("224.0.0.1"),
    )]));
    let corrupt_empty = with_content(corrupt.clone(), json!({ "inbounds": [] }));
    assert_eq!(
        local_proxy_endpoint(&corrupt_empty).unwrap(),
        (String::new(), 0)
    );
    let corrupt_with_mixed = with_content(
        corrupt,
        json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.2", "port": 7891 },
                "protocol": { "type": "mixed" }
            }]
        }),
    );
    assert_eq!(
        local_proxy_endpoint(&corrupt_with_mixed).unwrap(),
        ("127.0.0.2".to_string(), 7891)
    );
}
