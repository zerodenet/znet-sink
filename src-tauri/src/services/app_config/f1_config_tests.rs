use crate::commands::gui_core::{save_proxy_dns_inner, SaveProxyDnsInput};
use crate::configuration::compose;
use crate::configuration::runtime_apply::ApplyStatus;
use crate::errors::AppResult;
use crate::models::app_config::AppConfigPatch;
use crate::models::dns_config::ClientDnsConfig;
use crate::models::proxy_config::{CreateProxyConfigInput, ProxyConfig, UpdateProxyConfigInput};
use crate::services::app_config;
use crate::services::proxy_config::{create, get, set_active, update};
use crate::state::app_state::AppState;
use serde_json::{json, Value};

fn profile_content() -> Value {
    json!({
        "outbounds": [{"tag":"direct", "protocol":{"type":"direct"}}],
        "route": {"rules": [], "final": {"type":"route", "outbound":"direct"}}
    })
}

fn dns_with_cache_field() -> Value {
    // R6 MuMu's persisted DNS payload, with inert loopback upstream addresses.
    json!({
        "servers": {
            "r6-primary": {"type":"udp", "host":"127.0.0.1", "port":29281},
            "r6-fallback": {"type":"udp", "host":"127.0.0.1", "port":29290}
        },
        "default_server":"r6-primary",
        "dispatch": [],
        "cache": {"max_entries":256, "enabled":false},
        "answer": {"type":"real"},
        "policy": {
            "timeout_ms":3000,
            "server_timeout_ms":{"r6-primary":1000,"r6-fallback":1000},
            "direct_server":"r6-primary", "direct_fallback_servers":["r6-fallback"]
        }
    })
}

fn supported_dns() -> Value {
    let mut dns = dns_with_cache_field();
    dns["cache"].as_object_mut().unwrap().remove("enabled");
    dns
}

fn dns_with_invalid_dispatch() -> Value {
    let mut dns = supported_dns();
    // This is a real kernel condition, but pre-resolution DNS cannot use an
    // IP condition about the unresolved destination.
    dns["dispatch"] = json!([{
        "condition": {"type":"ip", "values":["192.0.2.0/24"]},
        "server":"r6-primary"
    }]);
    dns
}

async fn create_sample(state: &AppState, name: &str, activate: bool) -> ProxyConfig {
    create(
        state,
        CreateProxyConfigInput {
            name: name.into(),
            content: profile_content(),
            activate,
            preserve_rules: None,
            prefer_profile_dns: None,
        },
    )
    .await
    .unwrap()
    .0
}

fn parse_for_start(state: &AppState) -> Result<zero_config::RuntimeConfig, String> {
    let (app, active) = state.snapshot_app_and_active().unwrap();
    let bundle = compose::build_runtime_config(
        &app,
        &active.expect("fixture has an active profile"),
        state.db().data_dir(),
        None,
    )
    .map_err(|error| error.message)?;
    zero_config::RuntimeConfig::parse(&bundle.kernel_config.to_string())
        .map_err(|error| error.to_string())
}

async fn save_dns(state: &AppState, dns: Value) -> AppResult<()> {
    let dns: ClientDnsConfig = serde_json::from_value(dns).unwrap();
    println!(
        "client_shape_accepts={}",
        dns.validate_client_shape().is_ok()
    );
    app_config::update_and_apply(
        state,
        AppConfigPatch {
            dns: Some(dns),
            ..Default::default()
        },
    )
    .await
    .map(|_| ())
}

#[tokio::test]
async fn f1_persisted_config_dns_save_rejects_before_replacing_working_settings() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let active = create_sample(&state, "Working", true).await;
    save_dns(&state, supported_dns()).await.unwrap();
    parse_for_start(&state).unwrap();
    let original = state.get_app_config().unwrap();

    let result = save_dns(&state, dns_with_cache_field()).await;
    let parsed_now = parse_for_start(&state);
    drop(state);
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    let parsed_after_reopen = parse_for_start(&reopened);
    println!(
        "persisted_unsupported={}, current_parse_error={:?}, reopen_parse_error={:?}",
        result.is_ok(),
        parsed_now.err(),
        parsed_after_reopen.err()
    );
    let error = result.expect_err("kernel-invalid DNS was saved");
    assert_eq!(error.code, "invalid_argument");
    assert!(error.message.contains("DNS"));
    assert_eq!(reopened.get_app_config().unwrap(), original);
    assert_eq!(get(&reopened, &active.id).unwrap(), active);
    parse_for_start(&reopened).unwrap();
}

#[tokio::test]
async fn f1_persisted_config_dns_settings_repair_existing_bad_row_without_clear() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let active = create_sample(&state, "Kept active", true).await;
    let inactive = create_sample(&state, "Kept inactive", false).await;
    let mut broken = state.get_app_config().unwrap();
    broken.dns = serde_json::from_value(dns_with_cache_field()).unwrap();
    // Seed the pre-existing bad state, in the current SQLite schema.
    state.db().save_app_config(&broken).unwrap();
    drop(state);

    let state = AppState::open_in_dir(dir.path()).unwrap();
    assert_eq!(state.get_app_config().unwrap(), broken);
    assert!(parse_for_start(&state).is_err());
    save_dns(&state, supported_dns()).await.unwrap();
    parse_for_start(&state).unwrap();
    drop(state);

    let state = AppState::open_in_dir(dir.path()).unwrap();
    parse_for_start(&state).unwrap();
    assert_eq!(get(&state, &active.id).unwrap(), active);
    assert_eq!(get(&state, &inactive.id).unwrap(), inactive);
    assert_eq!(
        state
            .get_app_config()
            .unwrap()
            .active_proxy_config_id
            .as_deref(),
        Some(active.id.as_str())
    );
}

#[tokio::test]
async fn f1_persisted_config_offline_switch_validates_target_and_can_leave_bad_profile() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let working = create_sample(&state, "Working", true).await;
    let mut invalid = create_sample(&state, "Unusable", false).await;
    invalid.content.as_mut().unwrap()["runtime"]["dns"] = dns_with_cache_field();
    let revision = invalid.revision;
    state
        .db()
        .upsert_proxy_config(&mut invalid, Some(revision), false)
        .unwrap();
    state.sync_memory_from_db().unwrap();

    let attempted = set_active(&state, Some(invalid.id.clone())).await;
    println!("invalid_target_offline_selected={}", attempted.is_ok());
    assert!(
        attempted.is_err(),
        "invalid target replaced the usable selection"
    );
    assert_eq!(
        state
            .get_app_config()
            .unwrap()
            .active_proxy_config_id
            .as_deref(),
        Some(working.id.as_str())
    );

    state
        .db()
        .set_active_proxy_config(Some(&invalid.id))
        .unwrap();
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    assert!(parse_for_start(&state).is_err());
    let outcome = set_active(&state, Some(working.id.clone())).await.unwrap();
    assert_eq!(outcome.status, ApplyStatus::NotSubmitted);
    drop(state);

    let recovered = AppState::open_in_dir(dir.path()).unwrap();
    parse_for_start(&recovered).unwrap();
    assert_eq!(get(&recovered, &invalid.id).unwrap(), invalid);
    assert_eq!(get(&recovered, &working.id).unwrap(), working);
}

#[tokio::test]
async fn f1_persisted_config_profile_edit_does_not_replace_working_content() {
    let state = AppState::default();
    let original = create_sample(&state, "Working", true).await;
    for (dns, reason) in [
        (dns_with_cache_field(), "kernel_dns_schema"),
        (dns_with_invalid_dispatch(), "kernel_dns_validation"),
    ] {
        let mut content = original.content.clone().unwrap();
        content["runtime"]["dns"] = dns;
        let result = update(
            &state,
            UpdateProxyConfigInput {
                id: original.id.clone(),
                name: None,
                content: Some(content),
                subscription: None,
                expected_revision: Some(original.revision),
                preserve_rules: None,
                prefer_profile_dns: None,
            },
        )
        .await;
        println!("invalid_profile_edit_saved={}", result.is_ok());
        assert_eq!(result.unwrap_err().details.unwrap()["reason"], reason);
    }
    assert_eq!(get(&state, &original.id).unwrap(), original);
    assert_eq!(state.db().load_all().unwrap().proxy_configs, vec![original]);
}

#[tokio::test]
async fn f1_persisted_config_default_dns_schema_validated_even_without_an_active_profile() {
    let state = AppState::default();
    let before = state.get_app_config().unwrap();
    save_dns(&state, dns_with_cache_field()).await.unwrap_err();
    assert_eq!(state.db().load_all().unwrap().app_config, before);
    save_dns(&state, supported_dns()).await.unwrap();
}

#[tokio::test]
async fn f1_persisted_config_bad_default_can_recover_by_switching_to_profile_dns() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let original = create_sample(&state, "Inherited DNS", true).await;
    let mut own_dns = profile_content();
    own_dns["runtime"]["dns"] = supported_dns();
    let (target, _) = create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            prefer_profile_dns: None,
            name: "Explicit profile DNS".into(),
            content: own_dns,
            activate: false,
        },
    )
    .await
    .unwrap();
    let mut broken = state.get_app_config().unwrap();
    broken.dns = serde_json::from_value(dns_with_cache_field()).unwrap();
    state.db().save_app_config(&broken).unwrap();
    drop(state);

    let state = AppState::open_in_dir(dir.path()).unwrap();
    assert!(parse_for_start(&state).is_err());
    let outcome = set_active(&state, Some(target.id.clone())).await.unwrap();
    assert_eq!(outcome.status, ApplyStatus::NotSubmitted);
    parse_for_start(&state).unwrap();
    assert_eq!(state.get_app_config().unwrap().dns, broken.dns);
    assert_eq!(get(&state, &original.id).unwrap(), original);
    assert_eq!(get(&state, &target.id).unwrap(), target);
}

#[tokio::test]
async fn f1_persisted_config_dns_save_runs_semantic_validation_on_composed_candidate() {
    let state = AppState::default();
    create_sample(&state, "Working", true).await;
    let before = state.get_app_config().unwrap();
    let invalid = dns_with_invalid_dispatch();
    assert!(serde_json::from_value::<zero_config::DnsConfig>(invalid.clone()).is_ok());
    serde_json::from_value::<ClientDnsConfig>(invalid.clone())
        .unwrap()
        .validate_client_shape()
        .unwrap();
    let error = save_dns(&state, invalid).await.unwrap_err();
    assert_eq!(error.details.unwrap()["reason"], "kernel_dns_validation");
    assert_eq!(state.db().load_all().unwrap().app_config, before);
    parse_for_start(&state).unwrap();
}

#[tokio::test]
async fn f1_persisted_config_profile_dns_editor_rejects_invalid_and_repairs_existing_row() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let original = create_sample(&state, "Working", true).await;
    let backup = create_sample(&state, "Keep backup", false).await;
    let app = state.get_app_config().unwrap();
    let error = save_proxy_dns_inner(
        &state,
        SaveProxyDnsInput {
            config_id: original.id.clone(),
            expected_revision: original.revision,
            dns: Some(serde_json::from_value(dns_with_cache_field()).unwrap()),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.details.unwrap()["reason"], "kernel_dns_schema");
    assert_eq!(get(&state, &original.id).unwrap(), original);

    let mut bad = original.clone();
    bad.content.as_mut().unwrap()["runtime"]["dns"] = dns_with_cache_field();
    state
        .db()
        .upsert_proxy_config(&mut bad, Some(original.revision), false)
        .unwrap();
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    assert!(parse_for_start(&state).is_err());
    let (repaired, outcome) = save_proxy_dns_inner(
        &state,
        SaveProxyDnsInput {
            config_id: bad.id.clone(),
            expected_revision: bad.revision,
            dns: Some(serde_json::from_value(supported_dns()).unwrap()),
        },
    )
    .await
    .unwrap();
    assert_eq!(outcome.unwrap().status, ApplyStatus::NotSubmitted);
    assert_eq!(repaired.id, original.id);
    assert_eq!(state.get_app_config().unwrap(), app);
    drop(state);

    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    assert_eq!(get(&reopened, &original.id).unwrap(), repaired);
    assert_eq!(get(&reopened, &backup.id).unwrap(), backup);
    parse_for_start(&reopened).unwrap();
}
