use super::load_startup_domain;
use crate::models::proxy_config::ProxyConfigCapabilities;
use crate::services::domain_store;
use std::fs;

#[test]
fn startup_domain_keeps_legacy_configurations_when_rules_are_unreadable() {
    let fixture = tempfile::tempdir().unwrap();
    let dir = fixture.path();
    fs::write(
        dir.join("proxy-configs.json"),
        serde_json::to_vec(&serde_json::json!([{
            "id": "existing",
            "name": "Saved",
            "kernel": "zero",
            "format": "json",
            "content": {},
            "active": true,
            "updatedAtUnixMs": 1,
            "capabilities": ProxyConfigCapabilities::default()
        }]))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("subscriptions.json"),
        br#"[{"id":"source","name":"Saved source","url":"https://example.test/sub","enabled":true,"kernel":"zero","format":"auto","targetProxyConfigId":"existing","updatedAtUnixMs":1}]"#,
    )
    .unwrap();
    let rules = dir.join("rule-sets.json");
    let unreadable = b"truncated rule-set JSON";
    fs::write(&rules, unreadable).unwrap();

    let (data, error) = load_startup_domain(dir).unwrap();
    assert!(error.is_some());
    assert_eq!(data.proxy_configs.len(), 1);
    assert!(data.proxy_configs[0].active);
    assert_eq!(data.subscriptions.len(), 1);
    assert_eq!(
        data.subscriptions[0].target_proxy_config_id.as_deref(),
        Some("existing")
    );
    assert!(domain_store::save_rule_sets_to_dir(dir, &[]).is_err());
    assert_eq!(fs::read(&rules).unwrap(), unreadable);

    fs::write(&rules, b"[]").unwrap();
    let (reopened, error) = load_startup_domain(dir).unwrap();
    assert!(error.is_none());
    assert_eq!(reopened.proxy_configs.len(), 1);
    assert_eq!(reopened.subscriptions.len(), 1);
    assert!(reopened.proxy_configs[0].active);
}
