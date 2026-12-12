use gui_lib::services::proxy_config::parse_imported_config_text;
use gui_lib::services::subscription_parser::inspect_capabilities;
use serde_json::json;

#[test]
fn proxy_config_without_urltest_disables_urltest_feature() {
    let config = json!({
        "proxies": [{ "name": "direct", "type": "direct" }],
        "proxy-groups": [{ "name": "proxy", "type": "select", "proxies": ["direct"] }],
        "rules": ["MATCH,proxy"]
    });

    let capabilities = inspect_capabilities(Some(&config));

    assert!(capabilities.has_proxy_nodes);
    assert!(capabilities.has_proxy_groups);
    assert!(capabilities.has_route_rules);
    assert!(capabilities.has_selector);
    assert!(!capabilities.has_url_test);
    assert!(!capabilities.feature_keys.contains(&"urlTest".to_string()));
}

#[test]
fn proxy_config_content_parser_rejects_invalid_json() {
    let error = parse_imported_config_text("not-json").unwrap_err();

    assert_eq!(error.code, "invalid_argument");
}

#[test]
fn proxy_config_with_urltest_enables_urltest_feature() {
    let config = json!({
        "outbounds": [{ "tag": "server-a", "type": "direct" }],
        "outbound_groups": [{ "tag": "auto", "type": "url_test", "outbounds": ["server-a"] }],
        "route": {
            "rules": [{ "action": { "type": "route", "outbound": "auto" } }],
            "rule_sets": [{ "tag": "geoip-cn" }]
        }
    });

    let capabilities = inspect_capabilities(Some(&config));

    assert!(capabilities.has_url_test);
    assert!(capabilities.has_rule_sets);
    assert!(capabilities.feature_keys.contains(&"urlTest".to_string()));
}
