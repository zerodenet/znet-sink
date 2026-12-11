use gui_lib::configuration::compose;
use gui_lib::models::proxy_config::CreateProxyConfigInput;
use gui_lib::services::proxy_config;
use gui_lib::state::app_state::AppState;
use serde_json::json;

#[tokio::test]
async fn local_tailscale_identity_path_survives_database_reopen_and_profile_switch() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let mut app = state.get_app_config().unwrap();
    app.user_endpoints = vec![json!({"tag":"fly","enabled":true,
        "directions":{"inbound":false,"outbound":true},
        "protocol":{"type":"tailscale","auth_key":"tskey-auth-example-1234"}})];
    let (profile, _) = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            prefer_profile_dns: None,
            name: "Identity test".into(),
            activate: false,
            content: json!({"outbounds":[{"tag":"direct","protocol":{"type":"direct"}}],
            "route":{"rules":[],"final":{"type":"direct"}}}),
        },
    )
    .await
    .unwrap();
    state.db().save_app_config(&app).unwrap();
    let first = compose::build_runtime_config(&app, &profile, dir.path(), None).unwrap();
    let path = first.kernel_config["endpoints"][0]["protocol"]["state_path"].clone();
    assert!(path
        .as_str()
        .unwrap()
        .starts_with(dir.path().to_str().unwrap()));
    assert!(app.user_endpoints[0]["protocol"]
        .get("state_path")
        .is_none());
    drop(state);
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    let app = reopened.get_app_config().unwrap();
    let mut switched = profile;
    switched.id = "another-profile".into();
    let second = compose::build_runtime_config(&app, &switched, dir.path(), None).unwrap();
    assert_eq!(
        second.kernel_config["endpoints"][0]["protocol"]["state_path"],
        path
    );
    assert!(app.user_endpoints[0]["protocol"]
        .get("state_path")
        .is_none());
}
