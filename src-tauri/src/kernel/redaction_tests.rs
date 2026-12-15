use super::*;
#[test]
fn configuration_canary_is_removed_before_diagnostic_capture() {
    for input in [
        serde_json::json!({"type":"command","method":"config.apply_runtime","params":{"config":{"secret":"canary"}}}),
        serde_json::json!({"ok":true,"result":{"config":{"secret":"canary"}}}),
    ] {
        assert!(!crate::models::debug::capture_payload(&input)
            .to_string()
            .contains("canary"));
    }
}

#[test]
fn persistent_log_redaction_removes_nested_secrets_and_urls() {
    let input = serde_json::json!({
        "account": {"password": "canary-password", "deviceToken": "canary-token"},
        "message": "request https://example.test/private completed"
    });
    let output = sensitive(&input).to_string();
    assert!(!output.contains("canary"));
    assert!(!output.contains("example.test"));
    assert!(output.contains("[redacted]"));
    assert!(output.contains("[redacted-url]"));
    assert_eq!(
        text("failed at vmess://credential@example.test"),
        "failed at [redacted-url]"
    );
}

#[test]
fn redacts_tailscale_auth_keys_and_wireguard_preshared_keys() {
    let input = serde_json::json!({
        "auth_key": "tskey-auth-kCanary123-SecretTailnetKey",
        "pre_shared_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "presharedKey": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
        "note": "enrollment failed with tskey-auth-kInline999_ABC token"
    });
    let output = sensitive(&input).to_string();
    assert!(!output.contains("kCanary123"));
    assert!(!output.contains("SecretTailnetKey"));
    assert!(!output.contains("AAAA"));
    assert!(!output.contains("BBBB"));
    assert!(!output.contains("kInline999"));
    assert!(output.contains("[redacted]"));
    assert!(output.contains("[redacted-key]"));
}
