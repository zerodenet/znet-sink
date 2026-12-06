use super::*;

#[test]
fn interrupted_legacy_save_recovers_previous_config_and_preserves_corrupt_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    let mut config = AppConfig::default();
    config.local_proxy.port = 17890;
    save(&path, &config).unwrap();
    config.local_proxy.port = 17891;
    save(&path, &config).unwrap();
    fs::write(&path, b"{truncated").unwrap();
    assert_eq!(load_or_default(&path).unwrap().local_proxy.port, 17890);
    assert_eq!(read(&path).unwrap().local_proxy.port, 17890);
    let preserved = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("app-config-corrupt-")
        })
        .unwrap();
    assert_eq!(fs::read(preserved.path()).unwrap(), b"{truncated");
}

#[test]
fn backup_failure_leaves_primary_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    let mut config = AppConfig::default();
    save(&path, &config).unwrap();
    let before = fs::read(&path).unwrap();
    fs::remove_file(backup_path(&path)).unwrap();
    fs::create_dir(backup_path(&path)).unwrap();
    config.local_proxy.port = 17891;
    assert!(save(&path, &config).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn missing_primary_recovers_backup_instead_of_resetting_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    let mut config = AppConfig::default();
    config.local_proxy.port = 17890;
    save(&path, &config).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(load_or_default(&path).unwrap().local_proxy.port, 17890);
}

#[test]
fn corrupt_config_without_backup_is_not_silently_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    fs::write(&path, b"{truncated").unwrap();
    assert!(load_or_default(&path).is_err());
    assert!(save(&path, &AppConfig::default()).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{truncated");
}

fn settings_without_endpoint_library() -> serde_json::Value {
    let mut document = serde_json::to_value(AppConfig::default()).unwrap();
    document.as_object_mut().unwrap().remove("userEndpoints");
    document["localProxy"]["port"] = 17895.into();
    document["futureSettings"] = serde_json::json!({"preserve":true});
    document
}

fn legacy_endpoint() -> serde_json::Value {
    serde_json::json!({
        "tag": "saved-wg", "enabled": true,
        "directions": {"inbound": false, "outbound": true},
        "dns": {"servers":["10.66.0.53"], "search_domains":[], "use_as_default":false},
        "protocol": {
            "type": "wireguard",
            "private_key": "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
            "addresses": ["10.66.0.2/32"],
            "peers": [{
                "public_key": "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=",
                "endpoint": "vpn.example.test:51820",
                "allowed_ips": ["10.66.0.0/24"]
            }]
        }
    })
}

fn write_settings(path: &Path, document: &serde_json::Value) {
    fs::write(path, serde_json::to_vec(document).unwrap()).unwrap();
}

fn write_upgrade_snapshot(dir: &Path, name: &str, endpoints: serde_json::Value) {
    let folder = dir.join("kernel-rollback").join(name);
    fs::create_dir_all(&folder).unwrap();
    write_settings(
        &folder.join("previous-app-config.json"),
        &serde_json::json!({"userEndpoints": endpoints}),
    );
}

#[test]
fn upgrade_recovers_global_endpoints_from_rollback_after_both_settings_files_omitted_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    let mut expected = settings_without_endpoint_library();
    write_settings(&path, &expected);
    write_settings(&backup_path(&path), &expected);
    let backup_before = fs::read(backup_path(&path)).unwrap();
    let rows = serde_json::json!([legacy_endpoint()]);
    write_upgrade_snapshot(dir.path(), "upgrade-legacy", rows.clone());

    let restored = load_or_default(&path).unwrap();
    assert_eq!(restored.user_endpoints, vec![legacy_endpoint()]);
    assert_eq!(restored.local_proxy.port, 17895);
    expected["userEndpoints"] = rows;
    let written = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&written).unwrap(),
        expected
    );
    assert_eq!(fs::read(backup_path(&path)).unwrap(), backup_before);
    let history = current_history(&path).unwrap();

    assert_eq!(load_or_default(&path).unwrap(), restored);
    assert_eq!(current_history(&path).unwrap(), history);
    assert_eq!(fs::read(&path).unwrap(), written);
}

#[test]
fn startup_resolves_a_saved_dns_detour_after_endpoint_recovery() {
    use crate::configuration::{composition, local_edits, native_validation};
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    let mut saved = settings_without_endpoint_library();
    saved["clientEdits"]["dns"] = json!({
        "enabled": true,
        "config": {
            "servers": {
                "company": {"type": "udp", "host": "10.66.0.53", "port": 53, "detour": "saved-wg"},
                "bootstrap": {"type": "udp", "host": "192.0.2.53", "port": 53}
            },
            "default_server": "company",
            "policy": {"node_server": "bootstrap"}
        }
    });
    let profile = json!({"route": {"rules": [], "final": {"type": "direct"}}});
    let compose = |app: &AppConfig| {
        let (app, edited) = local_edits::resolve(app, None, &profile)?;
        composition::finalize(
            &profile,
            edited,
            &composition::Inputs {
                source_profile_id: None,
                app,
                supports_tolerance: false,
                selections: Default::default(),
            },
        )
        .map(|candidate| candidate.config)
    };
    write_settings(&path, &saved);
    let before = load_or_default(&path).unwrap();
    assert!(compose(&before)
        .unwrap_err()
        .message
        .contains("undefined detour"));

    write_upgrade_snapshot(dir.path(), "upgrade-legacy", json!([legacy_endpoint()]));
    let restored = load_or_default(&path).unwrap();
    let effective = compose(&restored).unwrap();
    assert_eq!(effective["endpoints"][0]["tag"], "saved-wg");
    assert_eq!(
        effective["runtime"]["dns"]["servers"]["company"]["detour"],
        "saved-wg"
    );
    native_validation::validate_text(&effective.to_string()).unwrap();
    assert!(profile.get("endpoints").is_none());
}

#[test]
fn immediate_backup_empty_library_prevents_resurrecting_endpoints_from_older_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    let original = settings_without_endpoint_library();
    write_settings(&path, &original);
    let mut backup = original;
    backup["userEndpoints"] = serde_json::json!([]);
    write_settings(&backup_path(&path), &backup);
    write_upgrade_snapshot(
        dir.path(),
        "upgrade-legacy",
        serde_json::json!([legacy_endpoint()]),
    );

    assert!(load_or_default(&path).unwrap().user_endpoints.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap(),
        backup
    );
}

#[test]
fn saved_empty_library_is_authoritative_and_invalid_recovery_never_replaces_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-config.json");
    let mut document = settings_without_endpoint_library();
    document["userEndpoints"] = serde_json::json!([]);
    write_settings(&path, &document);
    write_upgrade_snapshot(
        dir.path(),
        "upgrade-legacy",
        serde_json::json!([legacy_endpoint()]),
    );
    let prior = fs::read(&path).unwrap();
    assert!(load_or_default(&path).unwrap().user_endpoints.is_empty());
    assert_eq!(fs::read(&path).unwrap(), prior);

    document.as_object_mut().unwrap().remove("userEndpoints");
    write_settings(&path, &document);
    write_settings(
        &backup_path(&path),
        &serde_json::json!({"userEndpoints": [{"tag":"invalid"}]}),
    );
    let prior = fs::read(&path).unwrap();
    let loaded = load_or_default(&path).unwrap();
    assert_eq!(loaded.local_proxy.port, 17895);
    assert!(loaded.user_endpoints.is_empty());
    assert_eq!(fs::read(&path).unwrap(), prior);
}
