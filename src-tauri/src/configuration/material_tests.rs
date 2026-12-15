use super::*;
#[test]
fn file_and_pasted_configuration_enter_the_same_preparation_path() {
    let manager = Manager::default();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("source.json");
    std::fs::write(&path, b"{\"inbounds\":[],\"outbounds\":[]}").unwrap();
    let file = import(&manager, None, Some(path.to_string_lossy().into_owned())).unwrap();
    let pasted = import(&manager, Some(file.to_string()), None).unwrap();
    assert_eq!(file, pasted);
    let operations = manager.operations();
    assert_eq!(
        operations
            .iter()
            .filter(|o| o.capability == "configuration.prepare")
            .count(),
        2
    );
    assert_eq!(
        operations
            .iter()
            .filter(|o| o.capability == "file.read")
            .count(),
        1
    );
}

#[test]
fn mobile_path_import_is_rejected_before_any_file_lease_and_offers_paste() {
    let manager = Manager::default();
    let error = import_for_platform(
        &manager,
        None,
        Some("content://documents/source".into()),
        true,
        true,
    )
    .unwrap_err();
    assert_eq!(error.code, "mobile_file_import_not_adapted");
    assert_eq!(error.details.unwrap()["alternative"], "paste-content");
    assert!(manager.operations().is_empty());
}

#[test]
fn mobile_paste_import_never_consults_an_unauthorized_path() {
    let manager = Manager::default();
    let value = import_for_platform(
        &manager,
        Some("{\"inbounds\":[],\"outbounds\":[],\"custom_metadata\":\"preserved\"}".into()),
        Some("/unselected/desktop/config.json".into()),
        true,
        true,
    )
    .unwrap();
    assert_eq!(value["custom_metadata"], "preserved");
    assert!(manager
        .operations()
        .iter()
        .all(|operation| operation.capability != "file.read"));
}

#[test]
fn local_import_accepts_base64_and_plaintext_node_uri_lists_and_rejects_garbage() {
    use base64::{engine::general_purpose, Engine as _};

    let manager = Manager::default();
    let raw_uris = "trojan://secret@example.com:443?sni=example.com#HK%20Node\nss://YWVzLTI1Ni1nY206cGFzcw@ss.example.com:8388#SG%20Node\n";
    let encoded = general_purpose::STANDARD.encode(raw_uris.as_bytes());

    let from_b64 = import_for_platform(&manager, Some(encoded), None, true, true).unwrap();
    let from_raw = import_for_platform(&manager, Some(raw_uris.into()), None, true, true).unwrap();
    assert_eq!(from_b64, from_raw);
    assert_eq!(from_b64["outbound_groups"][0]["tag"], "Proxy");
    assert_eq!(
        from_b64["outbound_groups"][0]["outbounds"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let serialized = serde_json::to_string(&from_b64).unwrap();
    crate::configuration::native_validation::validate_text(&serialized).unwrap();

    let err = import_for_platform(&manager, Some("not-json-or-uri".into()), None, true, true)
        .unwrap_err();
    assert_eq!(err.code, "invalid_argument");
    assert!(err.message.contains("proxy config must be valid JSON"));
}

#[test]
fn local_clash_import_strips_rules_and_remote_providers_before_validation_when_preserve_rules_false(
) {
    let manager = Manager::default();
    let clash_yaml = r#"
proxies:
  - name: "HK-1"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "HK-1"
rule-providers:
  remote_ads:
    type: http
    behavior: domain
    url: "https://example.com/ads.yaml"
    path: ./rules/ads.yaml
rules:
  - RULE-SET,remote_ads,REJECT
  - UNSUPPORTED-RULE-TYPE,foo,Proxy
  - MATCH,Proxy
"#;
    // With preserve_rules = true, remote rule-providers/unsupported rules are rejected in local import
    let strict_err = import_with_options(&manager, Some(clash_yaml.into()), None, true);
    assert!(
        strict_err.is_err(),
        "expected strict Clash import to reject unsupported rule when preserve_rules=true"
    );

    // With preserve_rules = false, rules & rule-providers are stripped before validation
    let stripped = import_with_options(&manager, Some(clash_yaml.into()), None, false).unwrap();
    let rules = stripped
        .pointer("/route/rules")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    assert!(
        rules.is_empty(),
        "expected imported route rules to be stripped"
    );
    assert!(stripped.pointer("/route/rule_sets").is_none());
    assert!(stripped.pointer("/route/geoip_database").is_none());
    let serialized = serde_json::to_string(&stripped).unwrap();
    crate::configuration::native_validation::validate_text(&serialized).unwrap();
}

#[test]
fn json_syntax_clash_is_routed_like_equivalent_block_yaml() {
    let block_yaml = r#"
proxies:
  - name: Small-A
    type: ss
    server: small-a.example.invalid
    port: 443
    cipher: aes-128-gcm
    password: fixture-only
  - name: Small-B
    type: ss
    server: small-b.example.invalid
    port: 443
    cipher: aes-128-gcm
    password: fixture-only
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - Small-A
      - Small-B
rules:
  - DOMAIN-SUFFIX,blocked.example,REJECT
  - DOMAIN-SUFFIX,direct.example,DIRECT
  - IP-CIDR,198.51.100.0/24,DIRECT,no-resolve
  - MATCH,Proxy
"#;
    let json_syntax = r#"{
  "proxies": [
    {
      "name": "Small-A",
      "type": "ss",
      "server": "small-a.example.invalid",
      "port": 443,
      "cipher": "aes-128-gcm",
      "password": "fixture-only"
    },
    {
      "name": "Small-B",
      "type": "ss",
      "server": "small-b.example.invalid",
      "port": 443,
      "cipher": "aes-128-gcm",
      "password": "fixture-only"
    }
  ],
  "proxy-groups": [
    {
      "name": "Proxy",
      "type": "select",
      "proxies": [
        "Small-A",
        "Small-B"
      ]
    }
  ],
  "rules": [
    "DOMAIN-SUFFIX,blocked.example,REJECT",
    "DOMAIN-SUFFIX,direct.example,DIRECT",
    "IP-CIDR,198.51.100.0/24,DIRECT,no-resolve",
    "MATCH,Proxy"
  ]
}"#;

    let from_yaml = parse_config_content_with_options(block_yaml, true).unwrap();
    let from_json = parse_config_content_with_options(json_syntax, true)
        .expect("JSON-syntax Clash must be converted, not treated as native Zero JSON");
    assert_eq!(from_json, from_yaml);
    let imported = import_for_platform(
        &Manager::default(),
        Some(json_syntax.into()),
        None,
        true,
        false,
    )
    .unwrap();
    assert_eq!(imported, from_yaml);
    let outbound_tags: Vec<_> = from_json["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["tag"].as_str().unwrap())
        .collect();
    assert_eq!(outbound_tags, ["direct", "block", "Small-A", "Small-B"]);
    assert_eq!(
        from_json["outbound_groups"][0]["outbounds"],
        serde_json::json!(["Small-A", "Small-B"])
    );
    let rules = from_json["route"]["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 3);
    assert_eq!(rules[0]["action"]["outbound"], "block");
    assert_eq!(rules[1]["action"]["outbound"], "direct");
    assert_eq!(rules[2]["condition"]["no_resolve"], true);
    assert_eq!(from_json["route"]["final"]["outbound"], "Proxy");
    crate::configuration::native_validation::validate_text(&from_json.to_string()).unwrap();
    zero_config::RuntimeConfig::parse(&from_json.to_string()).unwrap();
}

#[test]
fn json_syntax_clash_keeps_remote_provider_and_socks_validation() {
    let proxy_providers_only = r#"{
  "proxy-providers": {
    "EdgePool": { "type": "http", "url": "https://sub.example.invalid/edge" }
  },
  "proxy-groups": [{ "name": "Proxy", "type": "select", "use": ["EdgePool"] }],
  "rules": ["MATCH,Proxy"]
}"#;
    let provider_err = parse_config_content_with_options(proxy_providers_only, true).unwrap_err();
    assert!(
        provider_err.message.contains("proxy-providers")
            && provider_err.message.contains("远程订阅"),
        "unexpected provider error: {}",
        provider_err.message
    );

    let remote_rule_provider = r#"{
  "proxies": [{
    "name": "Good", "type": "ss", "server": "good.example.invalid", "port": 443,
    "cipher": "aes-128-gcm", "password": "fixture-only"
  }],
  "rule-providers": {
    "remote_ads": {
      "type": "http", "behavior": "domain",
      "url": "https://example.invalid/ads.yaml"
    }
  },
  "rules": ["RULE-SET,remote_ads,REJECT", "MATCH,Good"]
}"#;
    let rule_err = parse_config_content_with_options(remote_rule_provider, true).unwrap_err();
    assert!(
        rule_err.message.contains("rule-providers") && rule_err.message.contains("远程订阅"),
        "unexpected rule-provider error: {}",
        rule_err.message
    );

    let malformed = r#"{"proxies": "not-an-array", "rules": ["MATCH,DIRECT"]}"#;
    let malformed_err = parse_config_content_with_options(malformed, true).unwrap_err();
    assert_eq!(malformed_err.code, "invalid_argument");

    // SOCKS port 0 remains rejected by the shared Clash node converter even in JSON syntax.
    let invalid_socks = r#"{
  "proxies": [
    {
      "name": "Good", "type": "ss", "server": "good.example.invalid", "port": 443,
      "cipher": "aes-128-gcm", "password": "fixture-only"
    },
    {
      "name": "BadSocks", "type": "socks5", "server": "bad.example.invalid", "port": 0
    }
  ],
  "proxy-groups": [{ "name": "Proxy", "type": "select", "proxies": ["Good", "BadSocks"] }],
  "rules": ["MATCH,Proxy"]
}"#;
    let converted = parse_config_content_with_options(invalid_socks, true).unwrap();
    let tags: Vec<_> = converted["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["tag"].as_str().unwrap())
        .collect();
    assert_eq!(tags, ["direct", "block", "Good"]);
    assert_eq!(
        converted["outbound_groups"][0]["outbounds"],
        serde_json::json!(["Good"])
    );
    crate::configuration::native_validation::validate_text(&converted.to_string()).unwrap();
}

#[test]
fn native_zero_validation_errors_are_not_masked_by_clash_dispatch() {
    // Valid native Zero JSON is returned unchanged.
    let native_zero = serde_json::json!({
        "inbounds": [],
        "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
        "route": { "rules": [], "final": { "type": "direct" } }
    });
    let parsed_native = parse_config_content_with_options(&native_zero.to_string(), true).unwrap();
    assert_eq!(parsed_native, native_zero);
    crate::configuration::native_validation::validate_text(&parsed_native.to_string()).unwrap();

    // Invalid native Zero JSON that shares generic keys with Clash stays on the
    // Zero validation path and reports the native schema error.
    let broken_zero = r#"{
  "outbounds": [{ "tag": "bad" }],
  "rules": ["MATCH,DIRECT"]
}"#;
    let parsed_broken = parse_config_content_with_options(broken_zero, true).unwrap();
    assert!(parsed_broken.get("proxies").is_none());
    assert_eq!(parsed_broken["outbounds"][0]["tag"], "bad");
    let error = crate::configuration::native_validation::validate_text(&parsed_broken.to_string())
        .unwrap_err();
    assert_eq!(error.code, "native_validation_failed");

    // Clash-only generic keys without proxies/proxy-providers are ambiguous and
    // must not be treated as a Clash document.
    let ambiguous = r#"{
  "proxy-groups": [{ "name": "Proxy", "type": "select", "proxies": ["DIRECT"] }],
  "rules": ["MATCH,DIRECT"]
}"#;
    let parsed_ambiguous = parse_config_content_with_options(ambiguous, true).unwrap();
    assert!(parsed_ambiguous.get("outbound_groups").is_none());
    let error =
        crate::configuration::native_validation::validate_text(&parsed_ambiguous.to_string())
            .unwrap_err();
    assert_eq!(error.code, "native_validation_failed");

    // A document mixing native Zero main fields with Clash `proxies` is
    // ambiguous and must stay on the native validation path; converting it as
    // Clash would silently discard the native fields.
    let ambiguous_native = serde_json::json!({
        "inbounds": [],
        "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
        "route": { "rules": [], "final": { "type": "direct" } },
        "proxies": [{
            "name": "Small-A",
            "type": "ss",
            "server": "small-a.example.invalid",
            "port": 443,
            "cipher": "aes-128-gcm",
            "password": "fixture-only"
        }]
    });
    let parsed_ambiguous_native =
        parse_config_content_with_options(&ambiguous_native.to_string(), true).unwrap();
    assert_eq!(parsed_ambiguous_native, ambiguous_native);
    assert!(parsed_ambiguous_native.get("outbound_groups").is_none());
    let error = crate::configuration::native_validation::validate_text(
        &parsed_ambiguous_native.to_string(),
    )
    .unwrap_err();
    assert_eq!(error.code, "native_validation_failed");
}

#[test]
fn json_syntax_clash_respects_preserve_rules_false() {
    let json_syntax = r#"{
  "proxies": [{
    "name": "Small-A", "type": "ss", "server": "small-a.example.invalid", "port": 443,
    "cipher": "aes-128-gcm", "password": "fixture-only"
  }],
  "proxy-groups": [{ "name": "Proxy", "type": "select", "proxies": ["Small-A"] }],
  "rules": ["DOMAIN-SUFFIX,blocked.example,REJECT", "MATCH,Proxy"]
}"#;
    let stripped = parse_config_content_with_options(json_syntax, false).unwrap();
    assert!(stripped
        .pointer("/route/rules")
        .and_then(serde_json::Value::as_array)
        .is_none_or(|rules| rules.is_empty()));
    assert_eq!(stripped["route"]["final"]["outbound"], "Proxy");
    let outbound_tags: Vec<_> = stripped["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["tag"].as_str().unwrap())
        .collect();
    assert_eq!(outbound_tags, ["direct", "block", "Small-A"]);
    crate::configuration::native_validation::validate_text(&stripped.to_string()).unwrap();
}
