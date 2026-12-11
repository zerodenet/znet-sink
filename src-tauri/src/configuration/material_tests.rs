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
fn blank_paste_does_not_allow_mobile_path_reads() {
    let manager = Manager::default();
    let error = import_for_platform(
        &manager,
        Some("  ".into()),
        Some("/unselected/desktop/config.json".into()),
        true,
        true,
    )
    .unwrap_err();
    assert_eq!(error.code, "mobile_file_import_not_adapted");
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
