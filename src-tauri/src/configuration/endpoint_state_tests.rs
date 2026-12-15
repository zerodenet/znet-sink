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

#[test]
fn inspect_tailscale_identity_checks_real_file_existence_and_managed_root() {
    let dir = tempfile::tempdir().unwrap();
    let materialized = materialize(&[endpoint("office")], dir.path()).unwrap();
    let managed_path = materialized[0]["protocol"]["state_path"].as_str().unwrap();

    // Nonexistent managed path is NOT reported as saved identity.
    let before = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert!(!before.exists);
    assert!(before.managed);

    // Empty 0-byte file does not count as enrolled identity.
    ensure_parent_dirs(&materialized, dir.path()).unwrap();
    std::fs::write(managed_path, b"").unwrap();
    assert!(!inspect_tailscale_identity(Some(managed_path), dir.path()).exists);

    // Real persisted identity file reports exists=true, managed=true.
    std::fs::write(managed_path, b"{\"node_key\":\"saved\"}").unwrap();
    let enrolled = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert!(enrolled.exists);
    assert!(enrolled.managed);

    // After reset, exists flips back to false even though state_path string remains.
    assert!(reset_managed_state_file(managed_path, dir.path()).unwrap());
    let after_reset = inspect_tailscale_identity(Some(managed_path), dir.path());
    assert!(!after_reset.exists);
    assert!(after_reset.managed);

    // Custom path outside managed dir: nonexistent vs existing.
    let custom = dir.path().join("custom-ts.json");
    let custom_missing = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert!(!custom_missing.exists);
    assert!(!custom_missing.managed);

    std::fs::write(&custom, b"{\"node_key\":\"custom\"}").unwrap();
    let custom_present = inspect_tailscale_identity(custom.to_str(), dir.path());
    assert!(custom_present.exists);
    assert!(!custom_present.managed);
}
