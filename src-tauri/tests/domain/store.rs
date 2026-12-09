use gui_lib::models::{
    proxy_config::{ProxyConfigCapabilities, ProxyConfigProfile},
    rule_set::RuleSetProfile,
    subscription::SubscriptionProfile,
};
use gui_lib::services::domain_store;

#[test]
fn domain_store_roundtrips_profiles() {
    let dir = isolated_data_dir("domain-store-roundtrip");

    domain_store::save_proxy_configs_to_dir(
        &dir,
        &[ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            id: "proxy-config-1".to_string(),
            name: "Local".to_string(),
            kernel: "zero".to_string(),
            format: "json".to_string(),
            path: None,
            content: None,
            active: true,
            managed_source: None,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: ProxyConfigCapabilities::default(),
        }],
    )
    .unwrap();
    domain_store::save_subscriptions_to_dir(
        &dir,
        &[SubscriptionProfile {
            node_filter: None,
            website_url: None,
            decrypt_password: None,
            has_decrypt_password: false,
            reload_after_update: None,
            probe_after_update: None,
            remove_failed_nodes_after_probe: None,
            send_device_id: None,
            preserve_rules: None,
            prefer_profile_dns: None,
            fetch_site_icon: None,
            site_icon_data_url: None,
            id: "subscription-1".to_string(),
            name: "Remote".to_string(),
            url: "https://example.com/sub".to_string(),
            enabled: true,
            kernel: "zero".to_string(),
            format: "auto".to_string(),
            target_proxy_config_id: None,
            managed_source: None,
            policy_selections: Default::default(),
            update_interval_secs: None,
            user_agent: None,
            last_resolved_user_agent: None,
            use_proxy: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
            used_bytes: Some(375),
            total_bytes: Some(1000),
            expire_at_unix_ms: Some(1_800_000_000_000),
            updated_at_unix_ms: 1,
            last_sync_at_unix_ms: None,
            last_error: None,
        }],
    )
    .unwrap();
    domain_store::save_rule_sets_to_dir(
        &dir,
        &[RuleSetProfile {
            id: "rule-set-1".to_string(),
            name: "GeoIP".to_string(),
            enabled: true,
            built_in: false,
            provenance: None,
            managed_by_subscription_id: None,
            common_binding: None,
            semantic_ir: serde_json::json!({
                "version": 1,
                "name": "GeoIP",
                "rules": [{"type":"domain_suffix","value":"example.com"}]
            }),
            source: None,
            source_state: Default::default(),
            artifact: None,
            updated_at_unix_ms: 1,
            last_sync_at_unix_ms: None,
            last_error: None,
        }],
    )
    .unwrap();

    let data = domain_store::load_all_from_dir(&dir).unwrap();

    assert_eq!(data.proxy_configs.len(), 1);
    assert_eq!(data.subscriptions.len(), 1);
    assert_eq!(data.subscriptions[0].used_bytes, Some(375));
    assert_eq!(data.subscriptions[0].total_bytes, Some(1000));
    assert_eq!(
        data.subscriptions[0].expire_at_unix_ms,
        Some(1_800_000_000_000)
    );
    assert_eq!(data.rule_sets.len(), 1);
    assert!(dir.join("znet-sink.db").is_file());
    assert!(!dir.join("proxy-configs.json").exists());
    assert!(!dir.join("subscriptions.json").exists());
    assert!(dir.join("rule-sets.json").is_file());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn domain_store_imports_legacy_relational_json_only_once() {
    let dir = isolated_data_dir("domain-store-sqlite-migration");
    std::fs::create_dir_all(&dir).unwrap();
    let proxy = proxy_profile("proxy-config-legacy");
    let subscription = subscription_profile(
        "subscription-legacy",
        "https://example.com/original",
        Some(proxy.id.clone()),
    );
    std::fs::write(
        dir.join("proxy-configs.json"),
        serde_json::to_vec_pretty(&vec![proxy]).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("subscriptions.json"),
        serde_json::to_vec_pretty(&vec![subscription]).unwrap(),
    )
    .unwrap();

    let imported = domain_store::load_all_from_dir(&dir).unwrap();
    assert_eq!(imported.proxy_configs.len(), 1);
    assert_eq!(
        imported.subscriptions[0].url,
        "https://example.com/original"
    );
    assert_eq!(
        imported.subscriptions[0].target_proxy_config_id.as_deref(),
        Some("proxy-config-legacy")
    );

    let changed_legacy = subscription_profile(
        "subscription-legacy",
        "https://example.com/changed-after-migration",
        Some("proxy-config-legacy".to_string()),
    );
    std::fs::write(
        dir.join("subscriptions.json"),
        serde_json::to_vec_pretty(&vec![changed_legacy]).unwrap(),
    )
    .unwrap();

    let reloaded = domain_store::load_all_from_dir(&dir).unwrap();
    assert_eq!(
        reloaded.subscriptions[0].url,
        "https://example.com/original"
    );
    assert!(dir.join("znet-sink.db").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn domain_store_rolls_back_invalid_subscription_relationship() {
    let dir = isolated_data_dir("domain-store-sqlite-foreign-key");
    let proxy = proxy_profile("proxy-config-1");
    domain_store::save_proxy_configs_to_dir(&dir, &[proxy]).unwrap();
    let valid = subscription_profile(
        "subscription-1",
        "https://example.com/valid",
        Some("proxy-config-1".to_string()),
    );
    domain_store::save_subscriptions_to_dir(&dir, &[valid]).unwrap();

    let invalid = subscription_profile(
        "subscription-1",
        "https://example.com/must-not-commit",
        Some("missing-proxy-config".to_string()),
    );
    assert!(domain_store::save_subscriptions_to_dir(&dir, &[invalid]).is_err());

    let reloaded = domain_store::load_all_from_dir(&dir).unwrap();
    assert_eq!(reloaded.subscriptions[0].url, "https://example.com/valid");
    assert_eq!(
        reloaded.subscriptions[0].target_proxy_config_id.as_deref(),
        Some("proxy-config-1")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn domain_store_migrates_legacy_rule_profiles_to_semantic_assets() {
    let dir = isolated_data_dir("domain-store-rule-migration");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rule-sets.json"),
        serde_json::to_vec_pretty(&serde_json::json!([{
            "id": "legacy",
            "name": "Legacy",
            "format": "clash-yaml",
            "enabled": true,
            "source": {"kind":"remote","url":"https://example.com/rules.yaml","path":null,"content":null},
            "compiledIr": {"version":1,"name":"Legacy","rules":[{"type":"domain_exact","value":"example.com"}]},
            "ruleCount": 1,
            "updatedAtUnixMs": 1
        }]))
        .unwrap(),
    )
    .unwrap();

    let data = domain_store::load_all_from_dir(&dir).unwrap();
    let migrated = &data.rule_sets[0];
    assert_eq!(migrated.semantic_ir["version"], 1);
    assert_eq!(
        migrated.source.as_ref().unwrap().format,
        "clash-classical-yaml"
    );
    assert!(migrated.artifact.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn domain_store_preserves_managed_rule_fetch_preferences_on_reload() {
    let dir = tempfile::tempdir().unwrap();
    let profile: RuleSetProfile = serde_json::from_value(serde_json::json!({
        "id":"synthetic-rule","name":"Synthetic","enabled":true,"managedBySubscriptionId":"synthetic",
        "semanticIr":{"version":1,"name":"Synthetic","rules":[]},"updatedAtUnixMs":1,
        "source":{"url":"https://example.invalid/rules","format":"zrs","updateIntervalSecs":3600,"userAgent":"fixture"},
        "sourceState":{"etag":"fixture"}
    })).unwrap();
    domain_store::save_rule_sets_to_dir(dir.path(), std::slice::from_ref(&profile)).unwrap();
    let stored = domain_store::load_all_from_dir(dir.path()).unwrap();
    assert_eq!(
        serde_json::to_vec(&stored.rule_sets[0]).unwrap(),
        serde_json::to_vec(&profile).unwrap()
    );
}
fn isolated_data_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn proxy_profile(id: &str) -> ProxyConfigProfile {
    ProxyConfigProfile {
        preserve_rules: None,
        prefer_profile_dns: None,
        policy_selections: Default::default(),
        id: id.to_string(),
        name: "Local".to_string(),
        kernel: "zero".to_string(),
        format: "json".to_string(),
        path: None,
        content: Some(serde_json::json!({ "outbounds": [] })),
        active: true,
        managed_source: None,
        updated_at_unix_ms: 1,
        created_at_unix_ms: 1,
        capabilities: ProxyConfigCapabilities::default(),
    }
}

fn subscription_profile(
    id: &str,
    url: &str,
    target_proxy_config_id: Option<String>,
) -> SubscriptionProfile {
    SubscriptionProfile {
        node_filter: None,
        website_url: None,
        decrypt_password: None,
        has_decrypt_password: false,
        reload_after_update: None,
        probe_after_update: None,
        remove_failed_nodes_after_probe: None,
        send_device_id: None,
        preserve_rules: None,
        prefer_profile_dns: None,
        fetch_site_icon: None,
        site_icon_data_url: None,
        id: id.to_string(),
        name: "Remote".to_string(),
        url: url.to_string(),
        enabled: true,
        kernel: "zero".to_string(),
        format: "auto".to_string(),
        target_proxy_config_id,
        managed_source: None,
        policy_selections: Default::default(),
        update_interval_secs: None,
        user_agent: None,
        last_resolved_user_agent: None,
        use_proxy: None,
        node_count: None,
        upload_bytes: None,
        download_bytes: None,
        used_bytes: None,
        total_bytes: None,
        expire_at_unix_ms: None,
        updated_at_unix_ms: 1,
        last_sync_at_unix_ms: None,
        last_error: None,
    }
}
