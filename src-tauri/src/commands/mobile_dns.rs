//! Atomic, lock-guarded effective DNS snapshot and compare-and-swap (CAS) persistence.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, State};

use crate::configuration::local_edits;
use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppConfigPatch, AppDnsConfig, AppDnsConfigPatch};
use crate::models::dns_config::ClientDnsConfig;
use crate::services::common::lock;
use crate::state::app_state::AppState;

const DNS_CONFLICT_MESSAGE: &str = "DNS_CONFLICT: DNS 配置已被其他操作修改，请重新加载后再保存";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveDnsSnapshot {
    pub dns: Value,
    pub digest: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MobileDnsCasInput {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_nullable_dns_config")]
    config: Option<Option<ClientDnsConfig>>,
    #[serde(default)]
    dns_hijack: Option<bool>,
}

fn deserialize_nullable_dns_config<'de, D>(
    deserializer: D,
) -> Result<Option<Option<ClientDnsConfig>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<ClientDnsConfig>::deserialize(deserializer).map(Some)
}

fn write_canonical_json(value: &Value, out: &mut String) -> AppResult<()> {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            let encoded = serde_json::to_string(value)
                .map_err(|_| AppError::internal("failed to serialize canonical JSON value"))?;
            out.push_str(&encoded);
        }
        Value::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (idx, key) in keys.into_iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let encoded_key = serde_json::to_string(key)
                    .map_err(|_| AppError::internal("failed to serialize canonical JSON key"))?;
                out.push_str(&encoded_key);
                out.push(':');
                write_canonical_json(&map[key], out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// Deterministic SHA-256 (lowercase hex) over canonical JSON with recursively sorted object keys.
pub(crate) fn canonical_json_sha256(value: &Value) -> AppResult<String> {
    let mut canonical = String::new();
    write_canonical_json(value, &mut canonical)?;
    let digest = Sha256::digest(canonical.as_bytes());
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn effective_dns_snapshot_from(
    saved: &AppConfig,
    id: Option<&str>,
    source: &Value,
    prefer_profile_dns: bool,
) -> AppResult<EffectiveDnsSnapshot> {
    let settings = local_edits::settings_with_options(saved, id, source, prefer_profile_dns)?;
    let dns = settings
        .get("dns")
        .cloned()
        .unwrap_or_else(|| json!(AppDnsConfig::default()));
    let digest = canonical_json_sha256(&dns)?;
    Ok(EffectiveDnsSnapshot { dns, digest })
}

fn read_effective_dns_snapshot_locked(state: &AppState) -> AppResult<EffectiveDnsSnapshot> {
    let saved = lock(state.app_config(), "app_config")?.clone();
    let (id, source) = local_edits::context(state)?;
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns(
        state,
        id.as_deref(),
        Some(&source),
    )?;
    effective_dns_snapshot_from(&saved, id.as_deref(), &source, prefer_profile_dns)
}

fn prepare_effective_dns_cas_locked(
    state: &AppState,
    dns: Value,
    expected_digest: &str,
) -> AppResult<(AppConfig, AppConfig)> {
    let old_config = lock(state.app_config(), "app_config")?.clone();
    let (id, source) = local_edits::context(state)?;
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns(
        state,
        id.as_deref(),
        Some(&source),
    )?;
    let current = effective_dns_snapshot_from(&old_config, id.as_deref(), &source, prefer_profile_dns)?;
    if current.digest != expected_digest.trim() {
        return Err(AppError::conflict(
            "dns",
            "effective_dns",
            DNS_CONFLICT_MESSAGE,
        ));
    }
    if !dns.is_object() {
        return Err(AppError::invalid_argument("DNS 配置必须为 JSON 对象"));
    }
    let input: MobileDnsCasInput = serde_json::from_value(dns)
        .map_err(|error| AppError::invalid_argument(format!("DNS 配置格式无效：{error}")))?;
    if input.enabled.is_none() && input.config.is_none() && input.dns_hijack.is_none() {
        return Err(AppError::invalid_argument("DNS 配置不能为空对象"));
    }
    let new_config = local_edits::prepare_patch(
        &old_config,
        id.as_deref(),
        &source,
        AppConfigPatch {
            dns: Some(AppDnsConfigPatch {
                enabled: input.enabled,
                config: input.config,
                dns_hijack: input.dns_hijack,
            }),
            ..Default::default()
        },
    )?;
    crate::configuration::dns_migration::require_legacy_server_preserved(
        state,
        &old_config,
        &new_config,
    )?;
    crate::services::rule_overlay::validate_app_config_candidate(state, &new_config)?;
    Ok((old_config, new_config))
}

#[tauri::command]
pub async fn mobile_get_effective_dns_snapshot(
    window: tauri::Window,
    state: State<'_, AppState>,
) -> AppResult<EffectiveDnsSnapshot> {
    crate::services::native_documents::require_host(window.label())?;
    let _operation = state.proxy_config_operation().lock().await;
    read_effective_dns_snapshot_locked(state.inner())
}

#[tauri::command]
pub async fn mobile_save_effective_dns_cas(
    app_handle: AppHandle,
    window: tauri::Window,
    state: State<'_, AppState>,
    dns: Value,
    expected_digest: String,
) -> AppResult<EffectiveDnsSnapshot> {
    crate::services::native_documents::require_host(window.label())?;
    let _operation = state.proxy_config_operation().lock().await;
    let (old_config, new_config) =
        prepare_effective_dns_cas_locked(state.inner(), dns, &expected_digest)?;
    if old_config != new_config {
        let was_running = crate::services::core_process::refresh_status(state.inner())?.state
            == crate::models::core_process::CoreProcessState::Running;
        if was_running {
            crate::commands::app_config::apply_candidate(
                app_handle,
                state.clone(),
                old_config,
                new_config,
            )
            .await?;
        } else {
            crate::services::app_config::compare_and_replace_local(
                state.inner(),
                &old_config,
                new_config,
            )?;
        }
    }
    read_effective_dns_snapshot_locked(state.inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::dns_config::ClientDnsConfig;
    use crate::services::app_config;
    use std::path::Path;
    use std::sync::Arc;
    use tempfile::TempDir;

    async fn save_effective_dns_cas_local_at(
        state: &AppState,
        dns: Value,
        expected_digest: &str,
        config_path: &Path,
    ) -> AppResult<EffectiveDnsSnapshot> {
        let _operation = state.proxy_config_operation().lock().await;
        let (old_config, new_config) =
            prepare_effective_dns_cas_locked(state, dns, expected_digest)?;
        if old_config != new_config {
            app_config::compare_and_replace_local_at(state, &old_config, new_config, config_path)?;
        }
        read_effective_dns_snapshot_locked(state)
    }

    async fn read_snapshot(state: &AppState) -> AppResult<EffectiveDnsSnapshot> {
        let _operation = state.proxy_config_operation().lock().await;
        read_effective_dns_snapshot_locked(state)
    }

    fn sample_dns_value(default_server: &str, dns_hijack: bool) -> Value {
        let mut cfg = ClientDnsConfig::recommended_default();
        cfg.default_server = default_server.to_string();
        if let Some(policy) = cfg.policy.as_mut() {
            if let Some(fallbacks) = policy.fallback_servers.as_mut() {
                fallbacks.retain(|tag| tag != default_server);
            }
        }
        json!({
            "enabled": true,
            "config": cfg,
            "dnsHijack": dns_hijack,
        })
    }

    #[test]
    fn canonical_json_sha256_is_key_order_independent_and_deterministic() {
        let a = json!({
            "b": 1,
            "a": { "y": [true, null, "x"], "x": 2 }
        });
        let b = json!({
            "a": { "x": 2, "y": [true, null, "x"] },
            "b": 1
        });
        let c = json!({
            "a": { "x": 3, "y": [true, null, "x"] },
            "b": 1
        });
        let digest_a = canonical_json_sha256(&a).unwrap();
        let digest_b = canonical_json_sha256(&b).unwrap();
        let digest_c = canonical_json_sha256(&c).unwrap();
        assert_eq!(digest_a.len(), 64);
        assert!(digest_a
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(digest_a, digest_b);
        assert_ne!(digest_a, digest_c);
    }

    #[tokio::test]
    async fn cas_save_succeeds_with_matching_digest_and_returns_updated_snapshot() {
        let dir = TempDir::new().unwrap();
        let config_path = dir.path().join("app-config.json");
        let state = AppState::default();

        let initial = read_snapshot(&state).await.unwrap();
        let next_dns = sample_dns_value("google", false);

        let saved = save_effective_dns_cas_local_at(
            &state,
            next_dns.clone(),
            &initial.digest,
            &config_path,
        )
        .await
        .unwrap();

        assert_ne!(saved.digest, initial.digest);
        assert_eq!(saved.dns["enabled"], json!(true));
        assert_eq!(saved.dns["dnsHijack"], json!(false));
        assert_eq!(saved.dns["config"]["default_server"], json!("google"));

        // Verify persisted under canonical client_edits["dns"] and re-readable.
        let stored = lock(state.app_config(), "app_config").unwrap().clone();
        let client_dns = stored
            .client_edits
            .as_ref()
            .and_then(|edits| edits.get("dns"))
            .expect("client_edits[\"dns\"] must be populated");
        assert_eq!(client_dns["enabled"], json!(true));
        assert_eq!(client_dns["config"]["default_server"], json!("google"));

        let reread = read_snapshot(&state).await.unwrap();
        assert_eq!(reread, saved);
    }

    #[tokio::test]
    async fn cas_save_rejects_stale_digest_after_concurrent_write_without_overwriting() {
        let dir = TempDir::new().unwrap();
        let config_path = Arc::new(dir.path().join("app-config.json"));
        let state = Arc::new(AppState::default());

        // Both writers observe the same initial snapshot & digest.
        let initial = read_snapshot(&state).await.unwrap();
        let desktop_dns = sample_dns_value("google", true);
        let stale_mobile_dns = sample_dns_value("alidns", false);

        // Concurrent writer (e.g. desktop or background write) wins the lock first.
        let winner = save_effective_dns_cas_local_at(
            &state,
            desktop_dns,
            &initial.digest,
            &config_path,
        )
        .await
        .unwrap();
        assert_eq!(winner.dns["config"]["default_server"], json!("google"));

        // Stale mobile writer attempts CAS save with the outdated initial.digest.
        let err = save_effective_dns_cas_local_at(
            &state,
            stale_mobile_dns,
            &initial.digest,
            &config_path,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "conflict");
        assert!(
            err.message.starts_with("DNS_CONFLICT:"),
            "unexpected conflict message: {}",
            err.message
        );

        // Winning write must remain completely intact.
        let after = read_snapshot(&state).await.unwrap();
        assert_eq!(after, winner);
        assert_eq!(after.dns["config"]["default_server"], json!("google"));
    }

    #[tokio::test]
    async fn cas_save_rejects_invalid_or_unknown_dns_payloads() {
        let dir = TempDir::new().unwrap();
        let config_path = dir.path().join("app-config.json");
        let state = AppState::default();
        let initial = read_snapshot(&state).await.unwrap();

        let err = save_effective_dns_cas_local_at(
            &state,
            json!({ "unknownField": true }),
            &initial.digest,
            &config_path,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "invalid_argument");

        let err_empty = save_effective_dns_cas_local_at(
            &state,
            json!({}),
            &initial.digest,
            &config_path,
        )
        .await
        .unwrap_err();
        assert_eq!(err_empty.code, "invalid_argument");

        // State remains unchanged.
        assert_eq!(read_snapshot(&state).await.unwrap(), initial);
    }

    #[test]
    fn effective_dns_snapshot_reflects_profile_dns_when_prefer_profile_dns_enabled() {
        let mut saved = AppConfig::default();
        saved.client_edits = Some(std::collections::BTreeMap::from([(
            "dns".into(),
            sample_dns_value("google", true),
        )]));
        let source = json!({
            "runtime": {
                "dns": {
                    "servers": { "profile_udp": { "type": "udp", "host": "1.1.1.1", "port": 53 } },
                    "default_server": "profile_udp"
                }
            }
        });
        let snap_profile =
            effective_dns_snapshot_from(&saved, Some("p1"), &source, true).unwrap();
        assert_eq!(snap_profile.dns["enabled"], json!(true));
        assert_eq!(
            snap_profile.dns["config"]["default_server"],
            json!("profile_udp")
        );

        let snap_client =
            effective_dns_snapshot_from(&saved, Some("p1"), &source, false).unwrap();
        assert_eq!(snap_client.dns["config"]["default_server"], json!("google"));

        // Window host gate rejects non-main window labels.
        assert!(crate::services::native_documents::require_host("main").is_ok());
        assert!(crate::services::native_documents::require_host("plugin-frame").is_err());
    }
}
