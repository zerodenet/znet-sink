use super::*;
use serde_json::json;

#[test]
fn bootstrap_profiles_allow_only_first_screen_fields_and_secret_presence() {
    let mut config: crate::models::proxy_config::ProxyConfig = serde_json::from_value(json!({
        "id": "synthetic-profile", "name": "Synthetic subscription",
        "createdAtUnixMs": 1, "updatedAtUnixMs": 2,
        "content": {"syntheticPrivatePayload": "not-for-webview"},
        "subscription": {
            "url": "https://subscription.example.invalid/private-path",
            "decryptPassword": "synthetic-decryption-input",
            "etag": "synthetic-etag", "websiteUrl": "https://subscription.example.invalid/private-site",
            "routingState": "pending"
        }
    }))
    .unwrap();
    let value = serde_json::to_value(bootstrap_profile(&config, Some(&config.id), 7)).unwrap();
    let keys = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        keys,
        std::collections::BTreeSet::from([
            "id",
            "name",
            "kind",
            "nodeCount",
            "createdAtMs",
            "updatedAtMs",
            "active",
            "hasContent",
            "routingState",
            "hasDecryptPassword",
        ])
    );
    assert_eq!(value["hasDecryptPassword"], true);
    assert_eq!(value["hasContent"], true);
    assert_eq!(value["active"], true);
    assert_eq!(value["routingState"], "pending");
    for forbidden in [
        "content",
        "subscription",
        "decryptPassword",
        "url",
        "etag",
        "websiteUrl",
        "managedSource",
    ] {
        assert!(
            value.get(forbidden).is_none(),
            "private field must be absent: {forbidden}"
        );
    }
    let serialized = value.to_string();
    assert!(!serialized.contains("synthetic-decryption-input"));
    assert!(!serialized.contains("subscription.example.invalid"));
    config.subscription.as_mut().unwrap().decrypt_secret = None;
    assert!(!bootstrap_profile(&config, None, 0).has_decrypt_secret);
    config.subscription.as_mut().unwrap().has_decrypt_secret = true;
    assert!(bootstrap_profile(&config, None, 0).has_decrypt_secret);
}
