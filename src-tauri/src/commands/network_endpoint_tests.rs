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
