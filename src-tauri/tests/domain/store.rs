//! End-to-end v2 architecture acceptance tests (isolated temp directories,
//! never touching production user data).

use gui_lib::configuration::{compose, route_editor};
use gui_lib::models::proxy_config::{
    CreateProxyConfigInput, RemoveProxyConfigInput, SubscriptionFormat, SubscriptionOptions,
};
use gui_lib::models::route_editor::{RouteRuleRow, SaveRoutesInput};
use gui_lib::services::app_database::AppDatabase;
use gui_lib::services::{proxy_config, rule_artifact};
use gui_lib::state::app_state::AppState;
use serde_json::json;

fn sample_zero_config(node_tag: &str) -> serde_json::Value {
    json!({
        "inbounds": [],
        "outbounds": [
            { "tag": "direct", "protocol": { "type": "direct" } },
            { "tag": "block", "protocol": { "type": "block" } },
            { "tag": node_tag, "protocol": { "type": "direct" } }
        ],
        "outbound_groups": [
            { "tag": "PROXY", "type": "selector", "outbounds": [node_tag, "direct"] }
        ],
        "route": {
            "rules": [
                {
                    "condition": { "type": "domain", "values": ["example.com"] },
                    "action": { "type": "route", "outbound": "PROXY" }
                }
            ],
            "rule_sets": [],
            "final": { "type": "route", "outbound": "PROXY" }
        },
        "runtime": {}
    })
}

#[tokio::test]
async fn selected_file_import_persists_only_valid_inactive_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let path = dir.path().join("selected.json");
    let input = || gui_lib::models::proxy_config::ImportProxyConfigInput {
        name: "Selected".into(),
        content: None,
        path: Some(path.to_string_lossy().into_owned()),
        preserve_rules: true,
        dns_preference: None,
        activate: false,
    };
    assert!(proxy_config::import(&state, input()).await.is_err());
    std::fs::write(&path, sample_zero_config("test").to_string()).unwrap();
    let (saved, applied) = proxy_config::import(&state, input()).await.unwrap();
    assert!(applied.is_none());
    std::fs::write(&path, b"{").unwrap();
    assert!(proxy_config::import(&state, input()).await.is_err());
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    assert!(reopened.get_active_proxy_config().unwrap().is_none());
    assert_eq!(reopened.get_proxy_configs().unwrap().len(), 1);
    let persisted = reopened.get_proxy_config(&saved.id).unwrap().unwrap();
    assert_eq!(persisted.content, saved.content);
}

#[tokio::test]
async fn singleton_app_config_and_independent_proxy_configs_persist_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();

    let (cfg_a, _) = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            dns_preference: None,
            name: "Profile A".into(),
            content: sample_zero_config("hk-1"),
            activate: true,
        },
    )
    .await
    .unwrap();

    let (cfg_b, _) = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            dns_preference: None,
            name: "Profile B".into(),
            content: sample_zero_config("us-1"),
            activate: false,
        },
    )
    .await
    .unwrap();

    // Active ID stored once in singleton AppConfig
    assert_eq!(
        state
            .get_app_config()
            .unwrap()
            .active_proxy_config_id
            .as_deref(),
        Some(cfg_a.id.as_str())
    );
    assert_eq!(state.get_proxy_configs().unwrap().len(), 2);

    // Record selection on A only; B remains unaffected
    proxy_config::record_active_selection(&state, "PROXY", "hk-1").unwrap();

    // Restart from fresh AppState pointing at the same SQLite v2 database
    drop(state);
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    assert_eq!(
        reopened
            .get_app_config()
            .unwrap()
            .active_proxy_config_id
            .as_deref(),
        Some(cfg_a.id.as_str())
    );
    let reloaded_a = reopened.get_proxy_config(&cfg_a.id).unwrap().unwrap();
    let reloaded_b = reopened.get_proxy_config(&cfg_b.id).unwrap().unwrap();
    assert_eq!(
        reloaded_a.selections.get("PROXY").map(String::as_str),
        Some("hk-1")
    );
    assert!(reloaded_b.selections.is_empty());
    assert!(dir.path().join("znet-sink-v2.db").is_file());
    assert!(!dir.path().join("znet-sink.db").exists());
}

#[tokio::test]
async fn detach_subscription_and_delete_matrix_follow_v2_invariants() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();

    // Create config A (active) and config B (inactive subscription)
    let (cfg_a, _) = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            dns_preference: None,
            name: "Active Config".into(),
            content: sample_zero_config("jp-1"),
            activate: true,
        },
    )
    .await
    .unwrap();

    let (mut cfg_b, _) = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            dns_preference: None,
            name: "Sub Config".into(),
            content: sample_zero_config("sg-1"),
            activate: false,
        },
    )
    .await
    .unwrap();
    cfg_b.subscription = Some(SubscriptionOptions {
        use_proxy: None,
        last_resolved_user_agent: None,
        last_main_download: None,
        last_parsed_source: None,
        pending_apply: None,
        routing_state: None,
        node_warning: None,
        last_error_reason: None,
        last_error_detail: None,
        website_url: None,
        probe_after_update: None,
        send_device_id: None,
        fetch_site_icon: None,
        site_icon_data_url: None,
        decrypt_secret: None,
        has_decrypt_secret: false,
        url: "https://example.invalid/sub".into(),
        enabled: true,
        update_interval_secs: 3600,
        format: SubscriptionFormat::Auto,
        user_agent: None,
        etag: None,
        last_modified: None,
        content_sha256: None,
        clash_rules_verified: false,
        last_updated_at_unix_ms: None,
        last_checked_at_unix_ms: None,
        last_error: None,
        node_count: Some(1),
        upload_bytes: None,
        download_bytes: None,
        used_bytes: None,
        total_bytes: None,
        expire_at_unix_ms: None,
    });
    let rev = cfg_b.revision;
    state
        .db()
        .upsert_proxy_config(&mut cfg_b, Some(rev), false)
        .unwrap();
    state.sync_memory_from_db().unwrap();

    // Detach subscription -> preserves content, clears subscription attribute
    let detached = proxy_config::detach_subscription(&state, &cfg_b.id).unwrap();
    assert!(detached.subscription.is_none());
    assert!(detached.content.is_some());

    // Delete inactive config -> never touches active config
    let rm_inactive = proxy_config::remove(
        &state,
        RemoveProxyConfigInput {
            expected_replacement_revision: None,
            expected_revision: None,
            expected_active: None,
            id: cfg_b.id.clone(),
            replacement_id: None,
        },
    )
    .await
    .unwrap();
    assert!(!rm_inactive.was_active);
    assert_eq!(
        rm_inactive.next_active_id.as_deref(),
        Some(cfg_a.id.as_str())
    );

    // Delete last (active) config -> active_proxy_config_id becomes None
    let rm_last = proxy_config::remove(
        &state,
        RemoveProxyConfigInput {
            expected_replacement_revision: None,
            expected_revision: None,
            expected_active: None,
            id: cfg_a.id.clone(),
            replacement_id: None,
        },
    )
    .await
    .unwrap();
    assert!(rm_last.was_active);
    assert!(rm_last.next_active_id.is_none());
    assert!(state
        .get_app_config()
        .unwrap()
        .active_proxy_config_id
        .is_none());
    assert!(state.get_proxy_configs().unwrap().is_empty());
}

#[tokio::test]
async fn direct_route_editing_isolates_configs_and_compose_is_pure_and_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();

    let (cfg_a, _) = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            dns_preference: None,
            name: "Route A".into(),
            content: sample_zero_config("hk-1"),
            activate: true,
        },
    )
    .await
    .unwrap();
    let (cfg_b, _) = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            preserve_rules: None,
            dns_preference: None,
            name: "Route B".into(),
            content: sample_zero_config("us-1"),
            activate: false,
        },
    )
    .await
    .unwrap();

    // Edit route rules directly on A
    let snap_a = route_editor::snapshot(&state, &cfg_a.id).unwrap();
    assert_eq!(snap_a.rules.len(), 1);
    let save_out = route_editor::save(
        &state,
        SaveRoutesInput {
            config_id: cfg_a.id.clone(),
            expected_revision: snap_a.revision,
            rules: vec![RouteRuleRow {
                id: "rule-1".into(),
                enabled: true,
                rule: json!({
                    "condition": { "type": "domain", "values": ["custom.example.org"] },
                    "action": { "type": "route", "outbound": "direct" }
                }),
                placement: Default::default(),
            }],
            final_action: json!({ "type": "route", "outbound": "PROXY" }),
            attach_builtin_rule_set_ids: vec![],
        },
    )
    .await
    .unwrap();
    assert_eq!(save_out.revision, snap_a.revision + 1);

    // B's routes remain completely isolated and untouched
    let snap_b = route_editor::snapshot(&state, &cfg_b.id).unwrap();
    assert_eq!(
        snap_b.rules[0].rule["condition"]["values"][0],
        json!("example.com")
    );

    // Pure deterministic composition never mutates ProxyConfig
    let app = state.get_app_config().unwrap();
    let active_before = state.get_active_proxy_config().unwrap().unwrap();
    let bundle_1 = compose::build_runtime_config(&app, &active_before, dir.path(), None).unwrap();
    let bundle_2 = compose::build_runtime_config(&app, &active_before, dir.path(), None).unwrap();
    assert_eq!(bundle_1, bundle_2);
    let active_after = state.get_active_proxy_config().unwrap().unwrap();
    assert_eq!(active_before, active_after);
    assert!(bundle_1.kernel_config.pointer("/runtime/dns").is_some());
}

#[test]
fn content_addressed_rule_artifacts_deduplicate_and_gc_safely() {
    let dir = tempfile::tempdir().unwrap();
    let db = AppDatabase::open_in(dir.path()).unwrap();
    let ir = json!({
        "version": 1,
        "name": "test-rules",
        "rules": [{ "type": "domain_suffix", "value": "example.com" }]
    });
    let ir_bytes = serde_json::to_vec(&ir).unwrap();

    let zrs_bytes =
        rule_artifact::compile_rule_payload(&ir_bytes, "zero-rule-ir-v1", "test-rules").unwrap();

    let manager = znet_client_core::capability::Manager::default();
    let meta_1 = rule_artifact::store_verified_zrs(&db, &manager, &zrs_bytes).unwrap();
    let meta_2 = rule_artifact::store_verified_zrs(&db, &manager, &zrs_bytes).unwrap();
    assert_eq!(manager.operations().len(), 1);
    assert_eq!(manager.operations()[0].capability, "file.publish");

    // Identical content shares the exact same SHA-256 content-addressed artifact
    assert_eq!(meta_1.sha256, meta_2.sha256);
    let path = rule_artifact::artifact_path(dir.path(), &meta_1.sha256);
    assert!(path.is_file());

    // GC with no references removes the unreferenced artifact cleanly
    let removed = rule_artifact::gc_unreferenced_artifacts(&db, &[], &[], &[]).unwrap();
    assert_eq!(removed, 1);
    assert!(!path.exists());
}
