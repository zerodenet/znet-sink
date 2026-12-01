use gui_lib::services::{app_config_store, domain_store};
use rusqlite::{Connection, OpenFlags};
use std::{fs, path::Path};

const DATABASE: &[u8] = include_bytes!("../fixtures/v0.0.2/znet-sink.db");
const SETTINGS: &[u8] = include_bytes!("../fixtures/v0.0.2/app-config.json");

fn schema(path: &Path) -> i32 {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn assert_domain(dir: &Path) {
    let domain = domain_store::load_all_from_dir(dir).expect("open and migrate the RC database");
    assert_eq!(domain.proxy_configs.len(), 2);
    assert_eq!(domain.subscriptions.len(), 1);
    let active: Vec<_> = domain
        .proxy_configs
        .iter()
        .filter(|item| item.active)
        .collect();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "fixture-sub-profile");
    assert_eq!(
        active[0].policy_selections.get("Proxy").map(String::as_str),
        Some("fixture-b")
    );
    let groups = active[0].content.as_ref().unwrap()["outbound_groups"]
        .as_array()
        .unwrap();
    assert!(groups.iter().any(|group| {
        group["tag"] == "Proxy"
            && group["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tag| tag == "fixture-b")
    }));
    let has_static_profile = domain
        .proxy_configs
        .iter()
        .any(|item| item.id == "fixture-static" && !item.active && item.content.is_some());
    assert!(has_static_profile);
    let subscription = &domain.subscriptions[0];
    assert_eq!(subscription.id, "fixture-sub");
    assert_eq!(subscription.url, "https://sub.example.test/list");
    assert!(subscription.enabled);
    assert_eq!(
        subscription.target_proxy_config_id.as_deref(),
        Some("fixture-sub-profile")
    );
    assert_eq!(subscription.node_count, Some(2));
}

#[test]
fn v002_upgrade_preserves_settings_and_proxy_identity() {
    let staging = tempfile::tempdir().unwrap();
    let dir = staging.path();
    let db = dir.join("znet-sink.db");
    let config = dir.join("app-config.json");
    fs::write(&db, DATABASE).unwrap();
    fs::write(&config, SETTINGS).unwrap();
    let old_schema = schema(&db);
    assert_eq!(old_schema, 2, "this test must start from the pinned RC");

    let mut settings = app_config_store::load_or_default(&config).unwrap();
    assert_domain(dir);
    let upgraded_schema = schema(&db);
    assert!(upgraded_schema > old_schema);
    assert!(!settings.core.auto_start);
    assert!(!settings.core.auto_connect);
    assert_eq!(settings.ui.ui_mode, "pro");
    assert_eq!(settings.ui.theme, "dark");
    assert!(!settings.ui.traffic_ball_enabled);
    assert_eq!(settings.local_proxy.port, 18493);
    assert_eq!(settings.tun.enabled, Some(false));

    // An unrelated preference save and reopen must not reimport data or reset
    // explicit legacy values to defaults.
    settings.ui.theme = "light".into();
    app_config_store::save(&config, &settings).unwrap();
    let reopened = app_config_store::load_or_default(&config).unwrap();
    assert_eq!(reopened, settings);
    assert_domain(dir);
    assert_eq!(schema(&db), upgraded_schema);
}
