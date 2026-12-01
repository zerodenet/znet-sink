// Copy to src-tauri/examples/generate_v002_fixture.rs in the pinned v0.0.2 RC.
// The Rust source in that checkout owns parsing, settings serialization, and SQLite writes.
use gui_lib::{
    models::{
        app_config::AppConfig, proxy_config::ProxyConfigProfile, subscription::SubscriptionProfile,
    },
    services::{app_config_store, domain_store, subscription},
};
use serde_json::json;
use std::{env, fs, path::PathBuf};

fn main() {
    let target = PathBuf::from(env::args_os().nth(1).expect("new fixture directory"));
    fs::create_dir(&target).expect("refuse to write into an existing data directory");

    let mut settings = AppConfig::default();
    settings.core.auto_start = false;
    settings.core.auto_connect = false;
    settings.ui.ui_mode = "pro".into();
    settings.ui.theme = "dark".into();
    settings.ui.traffic_ball_enabled = false;
    settings.local_proxy.port = 18493;
    settings.tun.enabled = Some(false);
    app_config_store::save(&target.join("app-config.json"), &settings).unwrap();

    let source_material = subscription::parse_subscription_content(
        r#"
proxies:
  - {name: fixture-a, type: socks5, server: a.example.test, port: 1080}
  - {name: fixture-b, type: socks5, server: b.example.test, port: 1080}
proxy-groups:
  - {name: Proxy, type: select, proxies: [fixture-a, fixture-b]}
rules:
  - MATCH,Proxy
"#,
        "clash",
    )
    .unwrap()
    .content;
    let standard_capabilities = gui_lib::models::proxy_config::ProxyConfigCapabilities::default();
    let synced_capabilities = gui_lib::models::proxy_config::ProxyConfigCapabilities {
        has_proxy_nodes: true,
        has_proxy_groups: true,
        has_selector: true,
        ..Default::default()
    };
    let profiles: Vec<ProxyConfigProfile> = serde_json::from_value(json!([
        {
            "id": "fixture-sub-profile", "name": "Synced fixture", "kernel": "zero",
            "format": "json", "content": source_material, "active": true,
            "policySelections": {"Proxy": "fixture-b"}, "updatedAtUnixMs": 1790000000000u64,
            "capabilities": synced_capabilities
        },
        {
            "id": "fixture-static", "name": "Static fixture", "kernel": "zero",
            "format": "json", "active": false,
            "content": {
                "outbounds": [{"tag": "direct", "protocol": {"type": "direct"}}],
                "route": {"final": {"type": "route", "outbound": "direct"}}
            },
            "updatedAtUnixMs": 1790000000000u64, "capabilities": standard_capabilities
        }
    ]))
    .unwrap();
    let sources: Vec<SubscriptionProfile> = serde_json::from_value(json!([{
        "id": "fixture-sub", "name": "Synthetic subscription", "url": "https://sub.example.test/list",
        "enabled": true, "kernel": "zero", "format": "clash",
        "targetProxyConfigId": "fixture-sub-profile", "nodeCount": 2,
        "updatedAtUnixMs": 1790000000000u64, "lastSyncAtUnixMs": 1790000000000u64
    }]))
    .unwrap();
    domain_store::save_proxy_configs_to_dir(&target, &profiles).unwrap();
    domain_store::save_subscriptions_to_dir(&target, &sources).unwrap();

    let reopened = domain_store::load_all_from_dir(&target).unwrap();
    assert_eq!(reopened.proxy_configs.len(), 2);
    assert_eq!(reopened.subscriptions.len(), 1);
    // Keep a settled RC profile: let the old loader apply its own defaults,
    // then persist through the old store a second time.
    let settings_path = target.join("app-config.json");
    let settled = app_config_store::load_or_default(&settings_path).unwrap();
    assert!(!settled.core.auto_start && !settled.core.auto_connect);
    assert_eq!(settled.ui.ui_mode, "pro");
    assert!(!settled.ui.traffic_ball_enabled);
    app_config_store::save(&settings_path, &settled).unwrap();
    assert_eq!(
        app_config_store::load_or_default(&settings_path).unwrap(),
        settled
    );
    // Consolidate the WAL before packaging the closed fixture's database file.
    let connection = rusqlite::Connection::open(target.join("znet-sink.db")).unwrap();
    let (busy, _, _): (i32, i32, i32) = connection
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(busy, 0, "fixture must be the only database user");
    let schema: i32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(
        schema, 2,
        "fixture must be generated with the pinned old build"
    );
    println!("v0.0.2 fixture saved and reopened (SQLite schema {schema})");
}
