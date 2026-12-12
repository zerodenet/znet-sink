use tauri::{AppHandle, State};

use crate::errors::AppResult;
use crate::models::proxy_config::{
    ProxyConfigImport, ProxyConfigListItem, ProxyConfigProfile, ProxyConfigUpsert,
};
use crate::services::common::lock;
use crate::services::proxy_config;
use crate::state::app_state::AppState;

#[derive(serde::Serialize)]
#[serde(untagged)]
pub enum ProxyConfigListResponse {
    Full(Vec<ProxyConfigProfile>),
    ActiveContentOnly(Vec<ProxyConfigListItem>),
}

fn list_with_active_content(profiles: &[ProxyConfigProfile]) -> ProxyConfigListResponse {
    ProxyConfigListResponse::ActiveContentOnly(profiles.iter().map(Into::into).collect())
}

/// Legacy callers receive the original full list unless they explicitly opt in.
#[tauri::command]
pub fn proxy_config_list(
    state: State<'_, AppState>,
    active_content_only: Option<bool>,
) -> AppResult<ProxyConfigListResponse> {
    if active_content_only.unwrap_or_default() {
        let profiles = lock(state.proxy_configs(), "proxy_config")?;
        // Read metadata and the active content from the same snapshot. Do not
        // clone inactive content (including rule tables) just to discard it.
        Ok(list_with_active_content(&profiles))
    } else {
        proxy_config::list(state).map(ProxyConfigListResponse::Full)
    }
}

#[tauri::command]
pub fn proxy_config_get(state: State<'_, AppState>, id: String) -> AppResult<ProxyConfigProfile> {
    proxy_config::get(state, id)
}

#[tauri::command]
pub async fn proxy_config_upsert(
    app_handle: AppHandle,
    input: ProxyConfigUpsert,
) -> AppResult<ProxyConfigProfile> {
    proxy_config::upsert_runtime(app_handle.clone(), input).await
}

#[tauri::command]
pub async fn proxy_config_import(
    app_handle: AppHandle,
    input: ProxyConfigImport,
) -> AppResult<ProxyConfigProfile> {
    proxy_config::import_runtime(app_handle.clone(), input).await
}

#[tauri::command]
pub async fn proxy_config_set_active(
    app_handle: AppHandle,
    id: String,
) -> AppResult<ProxyConfigProfile> {
    proxy_config::activate_runtime(app_handle.clone(), id).await
}

#[tauri::command]
pub async fn proxy_config_remove(app_handle: AppHandle, id: String) -> AppResult<()> {
    proxy_config::remove_runtime(app_handle.clone(), id).await
}

/// Last successful composition metadata; this does not claim kernel application.
#[tauri::command]
pub fn proxy_config_composition_report(
    state: State<'_, AppState>,
) -> Option<crate::configuration::CompositionReport> {
    state.configuration().report()
}

/// v0.0.3 configuration aggregate. Legacy commands remain SDK-compatible.
#[tauri::command]
pub fn configuration_list(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::services::configuration_catalog::ConfigurationEntry>> {
    crate::services::configuration_catalog::list(state.inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn profile(index: usize, active: bool, content: Value) -> ProxyConfigProfile {
        ProxyConfigProfile {
            id: format!("profile-{index}"),
            name: format!("配置 {index}"),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            capabilities: proxy_config::analyze_capabilities(Some(&content)),
            content: Some(content),
            active,
            policy_selections: [("Proxy".into(), "edge-0".into())].into(),
            preserve_rules: Some(true),
            prefer_profile_dns: Some(false),
            updated_at_unix_ms: 2,
            created_at_unix_ms: 1,
        }
    }

    #[test]
    fn proxy_config_list_wire_bytes_four_profiles_of_1024_nodes() {
        let profiles: Vec<_> = (0..4)
            .map(|i| {
                let mut outbounds = vec![
                    json!({"tag": "DIRECT", "protocol": {"type": "direct"}}),
                    json!({"tag": "REJECT", "protocol": {"type": "block"}}),
                ];
                let tags: Vec<_> = (0..1024).map(|n| format!("edge-{n}")).collect();
                outbounds.extend(tags.iter().enumerate().map(|(n, tag)| {
                    json!({"tag": tag, "protocol": { "type": "shadowsocks",
                        "server": format!("p{i}-edge-{n}.example.invalid"), "server_port": 443,
                        "method": "aes-128-gcm", "password": "fixture-only" }})
                }));
                profile(i, i == 1, json!({
                    "outbounds": outbounds,
                    "outbound_groups": [{"tag": "Proxy", "type": "select", "outbounds": tags}],
                    "route": {"rules": [{"domain_suffix": ["example.invalid"], "outbound": "Proxy"}], "final": "Proxy"}
                }))
            })
            .collect();

        let legacy = serde_json::to_vec(&profiles).unwrap();
        let full = serde_json::to_vec(&ProxyConfigListResponse::Full(profiles.clone())).unwrap();
        assert_eq!(full, legacy, "desktop list must be byte-for-byte identical");
        let summary = serde_json::to_vec(&list_with_active_content(&profiles)).unwrap();
        println!(
            "proxy_config_list IPC: {} -> {} bytes ({:.2}% smaller)",
            full.len(),
            summary.len(),
            100.0 * (1.0 - summary.len() as f64 / full.len() as f64)
        );
        assert!(summary.len() * 100 <= full.len() * 30);

        let summary: Vec<Value> = serde_json::from_slice(&summary).unwrap();
        assert_eq!(summary.len(), profiles.len());
        for (row, full) in summary.iter().zip(&profiles) {
            assert_eq!(row["id"], full.id);
            assert_eq!(row["nodeCount"], 1024);
            assert_eq!(row["groupCount"], 1);
            assert_eq!(row["capabilities"], json!(full.capabilities));
            assert_eq!(row["createdAtUnixMs"], 1);
            assert_eq!(row["updatedAtUnixMs"], 2);
            assert_eq!(row["preserveRules"], true);
            assert_eq!(row["preferProfileDns"], false);
            if full.active {
                assert_eq!(row.get("content"), full.content.as_ref());
            } else {
                assert!(!row.as_object().unwrap().contains_key("content"));
                assert!(
                    full.content.is_some(),
                    "projection does not change detail or export material"
                );
            }
        }
    }

    #[test]
    fn proxy_config_list_counts_legacy_groups_and_only_includes_explicit_selection() {
        let mut profiles = vec![
            profile(
                0,
                false,
                json!({
                    "outbounds": [null, {"tag": "DROP", "protocol": {"type": " BLOCK "}},
                        {"tag": "Auto", "type": "url-test"}, {"tag": "edge-0", "protocol": "socks"}]
                }),
            ),
            profile(
                1,
                false,
                json!({
                    "proxies": [{"name": "edge-1", "type": "ss"}],
                    "proxy-groups": [{"name": "Proxy", "type": "select", "proxies": ["edge-1"]}]
                }),
            ),
        ];
        let before = serde_json::to_value(list_with_active_content(&profiles)).unwrap();
        for row in before.as_array().unwrap() {
            assert_eq!(row["nodeCount"], 1);
            assert_eq!(row["groupCount"], 1);
            assert!(row.get("content").is_none());
        }
        profiles[1].active = true;
        let after = serde_json::to_value(list_with_active_content(&profiles)).unwrap();
        assert!(after[0].get("content").is_none());
        assert_eq!(after[1].get("content"), profiles[1].content.as_ref());
    }
}
