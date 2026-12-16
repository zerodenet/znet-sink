use super::*;
use serde_json::json;

fn endpoint(tag: &str) -> Value {
    json!({"tag":tag,"enabled":true,"directions":{"inbound":false,"outbound":true},
        "protocol":{"type":"tailscale","auth_key":"tskey-auth-example-1234"}})
}

#[test]
fn default_identity_path_is_stable_private_to_the_data_directory_and_tag_safe() {
    let dir = tempfile::tempdir().unwrap();
    let input = vec![endpoint("../fly"), endpoint("fly")];
    let first = materialize(&input, dir.path()).unwrap();
    assert_eq!(first, materialize(&input, dir.path()).unwrap());
    assert_ne!(
        first[0]["protocol"]["state_path"],
        first[1]["protocol"]["state_path"]
    );
    let path = Path::new(first[0]["protocol"]["state_path"].as_str().unwrap());
    assert_eq!(
        path.parent().unwrap(),
        dir.path().join("endpoint-state/tailscale")
    );
    assert!(!path.exists()); // Pure projection: no key generation, directories or file writes.
    assert!(input[0]["protocol"].get("state_path").is_none());
    assert!(materialize(&input, Path::new("relative-data")).is_err());
}

#[test]
fn editor_roundtrip_retains_identity_after_rename_disable_and_key_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut edited = materialize(&[endpoint("fly")], dir.path()).unwrap();
    let path = edited[0]["protocol"]["state_path"].clone();
    edited[0]["tag"] = json!("renamed");
    edited[0]["enabled"] = json!(false);
    edited[0]["protocol"]["auth_key"] = json!("tskey-auth-renewed-1234");
    let saved = materialize(&edited, dir.path()).unwrap();
    super::super::user_endpoints::validate(&saved).unwrap();
    // Serialized local configuration is the same input after app restart.
    let reopened: Vec<Value> =
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
    assert_eq!(
        materialize(&reopened, dir.path()).unwrap()[0]["protocol"]["state_path"],
        path
    );
}

#[test]
fn explicit_paths_and_invalid_values_are_not_silently_replaced() {
    let dir = tempfile::tempdir().unwrap();
    for path in [
        json!("/custom/node.json"),
        json!("relative/node.json"),
        json!(""),
        json!(42),
    ] {
        let mut row = endpoint("fly");
        row["protocol"]["state_path"] = path.clone();
        let projected = materialize(&[row], dir.path()).unwrap();
        assert_eq!(projected[0]["protocol"]["state_path"], path);
        if path == json!("") || path == json!(42) {
            assert!(super::super::user_endpoints::validate(&projected).is_err());
        }
    }
}

#[test]
fn projection_only_updates_local_tailscale_and_never_deletes_retained_state() {
    let dir = tempfile::tempdir().unwrap();
    let local = vec![endpoint("fly")];
    let mut config = json!({"endpoints":[endpoint("fly"), endpoint("imported"),
        {"tag":"wg","protocol":{"type":"wireguard"}}]});
    apply(&mut config, &local, dir.path()).unwrap();
    assert!(config["endpoints"][1]["protocol"]
        .get("state_path")
        .is_none());
    assert!(config["endpoints"][2]["protocol"]
        .get("state_path")
        .is_none());
    let path = Path::new(
        config["endpoints"][0]["protocol"]["state_path"]
            .as_str()
            .unwrap(),
    );
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"existing identity owned by kernel").unwrap();
    let mut removed = json!({"endpoints":[]});
    apply(&mut removed, &[], dir.path()).unwrap();
    assert_eq!(
        std::fs::read(path).unwrap(),
        b"existing identity owned by kernel"
    );
    apply(&mut removed, &local, dir.path()).unwrap();
    assert_eq!(
        std::fs::read(path).unwrap(),
        b"existing identity owned by kernel"
    );
}

#[test]
fn ensure_parent_dirs_and_reset_managed_state_file_are_confined_to_managed_root() {
    let dir = tempfile::tempdir().unwrap();
    let materialized = materialize(&[endpoint("office")], dir.path()).unwrap();
    ensure_parent_dirs(&materialized, dir.path()).unwrap();
    let state_path = materialized[0]["protocol"]["state_path"].as_str().unwrap();
    let file = Path::new(state_path);
    assert!(file.parent().unwrap().is_dir());

    std::fs::write(file, b"device-key").unwrap();
    assert!(reset_managed_state_file(state_path, dir.path()).unwrap());
    assert!(!file.exists());
    // Second reset is an idempotent no-op.
    assert!(!reset_managed_state_file(state_path, dir.path()).unwrap());

    // Refuse arbitrary paths outside `<data_dir>/endpoint-state/tailscale/`.
    let outside = dir.path().join("outside.json");
    std::fs::write(&outside, b"keep").unwrap();
    assert!(reset_managed_state_file(outside.to_str().unwrap(), dir.path()).is_err());
    assert!(outside.exists());
}

fn valid_zero_node_state_json(version: Option<u32>) -> String {
    let mut obj = serde_json::Map::new();
    if let Some(v) = version {
        obj.insert("version".into(), json!(v));
    }
    obj.insert(
        "machine_private".into(),
        json!("privkey:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
    );
    obj.insert(
        "node_private".into(),
        json!("privkey:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"),
    );
    obj.insert(
        "backend_log_id".into(),
        json!("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"),
    );
    serde_json::to_string_pretty(&Value::Object(obj)).unwrap()
}

#[test]
fn inspect_tailscale_identity_validates_zero_node_state_schema_and_distinguishes_failures() {
    let dir = tempfile::tempdir().unwrap();
    let materialized = materialize(&[endpoint("office")], dir.path()).unwrap();
    let managed_path = materialized[0]["protocol"]["state_path"].as_str().unwrap();

    // Nonexistent managed path -> absent (not valid).
    let before = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert_eq!(before.status, TailscaleIdentityState::Absent);
    assert!(!before.file_exists);
    assert!(!before.local_identity_valid);
    assert!(!before.exists);
    assert!(before.managed);

    // Empty 0-byte file -> corrupt (file exists, NOT valid).
    ensure_parent_dirs(&materialized, dir.path()).unwrap();
    std::fs::write(managed_path, b"").unwrap();
    let empty = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert_eq!(empty.status, TailscaleIdentityState::Corrupt);
    assert!(empty.file_exists);
    assert!(!empty.local_identity_valid);
    assert!(!empty.exists);
    assert_eq!(empty.reason_code.as_deref(), Some("empty_file"));

    // Arbitrary non-NodeState JSON like {"node_key":"saved"} -> corrupt (NOT valid).
    std::fs::write(managed_path, b"{\"node_key\":\"saved\"}").unwrap();
    let wrong_schema = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert_eq!(wrong_schema.status, TailscaleIdentityState::Corrupt);
    assert!(wrong_schema.file_exists);
    assert!(!wrong_schema.local_identity_valid);
    assert!(!wrong_schema.exists);
    assert_eq!(wrong_schema.reason_code.as_deref(), Some("missing_fields"));

    // Truncated real NodeState JSON -> corrupt.
    let valid_json = valid_zero_node_state_json(Some(1));
    std::fs::write(managed_path, &valid_json[..valid_json.len() / 2]).unwrap();
    let truncated = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert_eq!(truncated.status, TailscaleIdentityState::Corrupt);
    assert!(truncated.file_exists);
    assert!(!truncated.local_identity_valid);
    assert_eq!(truncated.reason_code.as_deref(), Some("invalid_json"));

    // Real Zero NodeState v1 JSON -> valid_local.
    std::fs::write(managed_path, &valid_json).unwrap();
    let valid = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert_eq!(valid.status, TailscaleIdentityState::ValidLocal);
    assert!(valid.file_exists);
    assert!(valid.local_identity_valid);
    assert!(valid.exists);
    assert!(valid.managed);
    assert_eq!(valid.format_version, Some(1));
    assert_eq!(valid.reason_code, None);
    // Serialized inspection status must never leak private key material.
    let serialized = serde_json::to_string(&valid).unwrap();
    assert!(!serialized.contains("0123456789abcdef"));
    assert!(!serialized.contains("fedcba9876543210"));
    assert!(!serialized.contains("privkey:"));

    // Legacy/omitted version field defaults to v1 (matches Zero serde default).
    std::fs::write(managed_path, valid_zero_node_state_json(None)).unwrap();
    let legacy_v1 = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert_eq!(legacy_v1.status, TailscaleIdentityState::ValidLocal);
    assert_eq!(legacy_v1.format_version, Some(1));

    // After reset, status flips back to absent even though state_path string remains.
    assert!(reset_managed_state_file(managed_path, dir.path()).unwrap());
    let after_reset = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert_eq!(after_reset.status, TailscaleIdentityState::Absent);
    assert!(!after_reset.file_exists);
    assert!(!after_reset.local_identity_valid);
    assert!(after_reset.managed);

    // Custom path outside managed dir: nonexistent vs valid vs corrupt.
    let custom = dir.path().join("custom-ts.json");
    let custom_missing = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(custom_missing.status, TailscaleIdentityState::Absent);
    assert!(!custom_missing.managed);

    std::fs::write(&custom, b"{\"node_key\":\"custom\"}").unwrap();
    let custom_corrupt = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(custom_corrupt.status, TailscaleIdentityState::Corrupt);
    assert!(custom_corrupt.file_exists);
    assert!(!custom_corrupt.local_identity_valid);
    assert!(!custom_corrupt.managed);

    std::fs::write(&custom, &valid_json).unwrap();
    let custom_valid = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(custom_valid.status, TailscaleIdentityState::ValidLocal);
    assert!(custom_valid.local_identity_valid);
    assert!(!custom_valid.managed);
}

#[test]
fn inspect_tailscale_identity_handles_version_keys_oversized_and_unreadable_cases() {
    let dir = tempfile::tempdir().unwrap();
    let custom = dir.path().join("state.json");

    // Newer schema version (e.g. from upgraded kernel) -> incompatible_version, even if fields changed.
    std::fs::write(&custom, r#"{"version":2,"future_key":"opaque"}"#).unwrap();
    let newer = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(newer.status, TailscaleIdentityState::IncompatibleVersion);
    assert!(newer.file_exists);
    assert!(!newer.local_identity_valid);
    assert_eq!(newer.format_version, Some(2));
    assert_eq!(newer.reason_code.as_deref(), Some("unsupported_version"));

    // Version 0 or null version -> corrupt.
    std::fs::write(&custom, valid_zero_node_state_json(Some(0))).unwrap();
    let v0 = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(v0.status, TailscaleIdentityState::Corrupt);
    assert_eq!(v0.reason_code.as_deref(), Some("invalid_version"));

    std::fs::write(
        &custom,
        r#"{"version":null,"machine_private":"privkey:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","node_private":"privkey:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210","backend_log_id":"abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"}"#,
    )
    .unwrap();
    let null_ver = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(null_ver.status, TailscaleIdentityState::Corrupt);
    assert_eq!(null_ver.reason_code.as_deref(), Some("invalid_version"));

    // All-zero private key -> corrupt.
    std::fs::write(
        &custom,
        format!(
            r#"{{"version":1,"machine_private":"privkey:{}","node_private":"privkey:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210","backend_log_id":"abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"}}"#,
            "0".repeat(64)
        ),
    )
    .unwrap();
    let zero_key = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(zero_key.status, TailscaleIdentityState::Corrupt);
    assert_eq!(zero_key.reason_code.as_deref(), Some("invalid_key"));

    // Bad backend_log_id -> corrupt.
    std::fs::write(
        &custom,
        r#"{"version":1,"machine_private":"PRIVKEY:0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF","node_private":"privkey:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210","backend_log_id":"not-hex"}"#,
    )
    .unwrap();
    let bad_log = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(bad_log.status, TailscaleIdentityState::Corrupt);
    assert_eq!(
        bad_log.reason_code.as_deref(),
        Some("invalid_backend_log_id")
    );

    // Oversized file (> 64 KiB, matching Zero MAX_STATE_FILE_BYTES) -> corrupt without reading unbounded data.
    std::fs::write(
        &custom,
        vec![b' '; (MAX_TAILSCALE_STATE_BYTES as usize) + 8],
    )
    .unwrap();
    let huge = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert_eq!(huge.status, TailscaleIdentityState::Corrupt);
    assert_eq!(huge.reason_code.as_deref(), Some("oversized_file"));

    // Symlink state path -> unreadable (symlink), matching Zero NodeState::load_or_create.
    #[cfg(unix)]
    {
        let target = dir.path().join("real-state.json");
        std::fs::write(&target, valid_zero_node_state_json(Some(1))).unwrap();
        let link = dir.path().join("link-state.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let sym = inspect_tailscale_identity(link.to_str(), dir.path());
        assert_eq!(sym.status, TailscaleIdentityState::Unreadable);
        assert!(!sym.local_identity_valid);
        assert_eq!(sym.reason_code.as_deref(), Some("symlink"));
    }

    // Directory path -> unreadable (not_a_file).
    let subdir = dir.path().join("as-dir");
    std::fs::create_dir_all(&subdir).unwrap();
    let as_dir = inspect_tailscale_identity(subdir.to_str(), dir.path());
    assert_eq!(as_dir.status, TailscaleIdentityState::Unreadable);
    assert!(!as_dir.file_exists);
    assert_eq!(as_dir.reason_code.as_deref(), Some("not_a_file"));

    // Parent traversal path -> unreadable (invalid_path).
    let traversal = inspect_tailscale_identity(Some("../escape.json"), dir.path());
    assert_eq!(traversal.status, TailscaleIdentityState::Unreadable);
    assert!(!traversal.managed);
    assert_eq!(traversal.reason_code.as_deref(), Some("invalid_path"));
}
