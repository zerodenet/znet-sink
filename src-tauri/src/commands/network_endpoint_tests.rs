use super::*;
use serde_json::json;

#[test]
fn library_materializes_editable_paths_without_changing_the_stored_revision() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let rows = vec![
        json!({"tag":"fly","protocol":{"type":"tailscale","auth_key":"tskey-auth-example-1234"}}),
    ];
    let library = user_endpoint_library(rows.clone(), a.path()).unwrap();
    let other = user_endpoint_library(rows.clone(), b.path()).unwrap();
    assert_eq!(library.revision, other.revision);
    assert_ne!(library.endpoints, other.endpoints);
    assert!(rows[0]["protocol"].get("state_path").is_none());
    let mut renamed = library.endpoints;
    renamed[0]["tag"] = json!("new-name");
    let renamed = user_endpoint_library(renamed, a.path()).unwrap();
    assert!(renamed.endpoints[0]["protocol"]["state_path"]
        .as_str()
        .unwrap()
        .contains("endpoint-state"));
    assert_ne!(renamed.revision, library.revision);
}

fn valid_ts_state_bytes() -> &'static [u8] {
    br#"{
  "version": 1,
  "machine_private": "privkey:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "node_private": "privkey:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
  "backend_log_id": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
}"#
}

#[test]
fn save_identity_guard_rejects_corrupt_absent_and_incompatible_files_appropriately() {
    let dir = tempfile::tempdir().unwrap();
    let custom = dir.path().join("ts-state.json");
    let custom_str = custom.to_str().unwrap();

    // Absent without auth_key -> error.
    let absent_no_key = vec![json!({
        "tag": "office",
        "protocol": { "type": "tailscale", "state_path": custom_str }
    })];
    let err = validate_tailscale_endpoints_identity(&absent_no_key, dir.path()).unwrap_err();
    assert!(err.message.contains("首次注册"));

    // Absent with auth_key -> ok.
    let absent_with_key = vec![json!({
        "tag": "office",
        "protocol": { "type": "tailscale", "state_path": custom_str, "auth_key": "tskey-auth-test" }
    })];
    validate_tailscale_endpoints_identity(&absent_with_key, dir.path()).unwrap();

    // Corrupt file (e.g. {"node_key":"saved"}) -> rejected even when auth_key is present.
    std::fs::write(&custom, br#"{"node_key":"saved"}"#).unwrap();
    assert!(validate_tailscale_endpoints_identity(&absent_no_key, dir.path()).is_err());
    let corrupt_err =
        validate_tailscale_endpoints_identity(&absent_with_key, dir.path()).unwrap_err();
    assert!(corrupt_err.message.contains("已损坏"));

    // Valid v1 NodeState -> ok without auth_key.
    std::fs::write(&custom, valid_ts_state_bytes()).unwrap();
    validate_tailscale_endpoints_identity(&absent_no_key, dir.path()).unwrap();

    // Incompatible version (v2) -> rejected without auth_key, allowed when auth_key provided.
    std::fs::write(&custom, br#"{"version":2}"#).unwrap();
    let ver_err = validate_tailscale_endpoints_identity(&absent_no_key, dir.path()).unwrap_err();
    assert!(ver_err.message.contains("v2"));
    validate_tailscale_endpoints_identity(&absent_with_key, dir.path()).unwrap();

    // Directory path -> rejected even with auth_key.
    let as_dir = dir.path().join("state-dir");
    std::fs::create_dir_all(&as_dir).unwrap();
    let dir_row = vec![json!({
        "tag": "office",
        "protocol": { "type": "tailscale", "state_path": as_dir.to_str().unwrap(), "auth_key": "tskey-auth-test" }
    })];
    let dir_err = validate_tailscale_endpoints_identity(&dir_row, dir.path()).unwrap_err();
    assert!(dir_err.message.contains("目录"));
}
