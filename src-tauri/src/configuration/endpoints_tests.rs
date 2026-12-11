use super::*;
use crate::services::network_endpoint::{Directions, Persistence};
use serde_json::json;

fn proxy(source: Value) -> ProxyConfig {
    serde_json::from_value(json!({
        "id":"test", "name":"test", "content":source,
        "createdAtUnixMs":1, "updatedAtUnixMs":1
    }))
    .unwrap()
}

#[test]
fn direction_rejection_preserves_both_configuration_owners() {
    let source = json!({"endpoints":[{"tag":"a","protocol":{"type":"future"}}]});
    let endpoint = json!({"tag":"a","protocol":"future"});
    let proxy = proxy(source.clone());
    for local in [false, true] {
        let mut app = AppConfig::default();
        if local {
            app.user_endpoints = source["endpoints"].as_array().unwrap().clone();
        }
        let original = app.clone();
        let result = apply_action_to_target(
            &app,
            &proxy,
            &source,
            &endpoint,
            &Action::SetDirections {
                directions: Directions {
                    inbound: false,
                    outbound: false,
                },
                persistence: Persistence::RuntimeOnly,
            },
        );
        assert!(matches!(result, Err(error) if error.code == "invalid_argument"));
        assert_eq!(app, original);
        assert!(proxy.endpoint_preferences.is_empty());
    }
    let update = apply_action_to_target(
        &AppConfig::default(),
        &proxy,
        &source,
        &endpoint,
        &Action::SetState {
            enabled: false,
            persistence: Persistence::RuntimeOnly,
        },
    )
    .unwrap();
    let EndpointUpdate::Proxy(updated) = update else {
        panic!("expected proxy preference")
    };
    assert_eq!(updated.endpoint_preferences["a"].enabled, Some(false));
}

#[test]
fn local_endpoint_candidate_is_validated_before_runtime_control() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let row = json!({"tag":"wg", "enabled":true,
        "directions":{"inbound":false,"outbound":true},
        "protocol":{"type":"wireguard","private_key":STANDARD.encode([1;32]),
        "addresses":["10.0.0.1/32"],"peers":[{"public_key":STANDARD.encode([2;32]),
        "endpoint":"example.test:51820","allowed_ips":["10.0.0.0/24"]}]}});
    let app = AppConfig {
        user_endpoints: vec![row.clone()],
        ..Default::default()
    };
    let source = json!({"endpoints":[row]});
    let proxy = proxy(source.clone());
    let endpoint = json!({"tag":"wg","protocol":"wireguard"});
    // Enabling inbound without a configured UDP listener must not reach the kernel.
    assert!(apply_action_to_target(
        &app,
        &proxy,
        &source,
        &endpoint,
        &Action::SetDirections {
            directions: Directions {
                inbound: true,
                outbound: true
            },
            persistence: Persistence::RuntimeOnly,
        }
    )
    .is_err());
    let update = apply_action_to_target(
        &app,
        &proxy,
        &source,
        &endpoint,
        &Action::SetState {
            enabled: false,
            persistence: Persistence::RuntimeOnly,
        },
    )
    .unwrap();
    let EndpointUpdate::App(updated) = update else {
        panic!("expected app config")
    };
    assert_eq!(updated.user_endpoints[0]["enabled"], false);
    assert_eq!(
        updated.user_endpoints[0]["directions"],
        app.user_endpoints[0]["directions"]
    );
    super::super::user_endpoints::validate(&updated.user_endpoints).unwrap();

    let directory = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(directory.path()).unwrap();
    store_update(&state, EndpointUpdate::App(updated.clone())).unwrap();
    assert_eq!(
        state.get_app_config().unwrap().user_endpoints,
        updated.user_endpoints
    );
    drop(state);
    let reopened = AppState::open_in_dir(directory.path()).unwrap();
    assert_eq!(
        reopened.get_app_config().unwrap().user_endpoints,
        updated.user_endpoints
    );
}
