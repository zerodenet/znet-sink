//! Client Hosts management service: snapshot inspection, validation,
//! persistence + hot-apply, and explicit mounted-file reload.

use std::path::Path;

use crate::configuration::hosts::resolve_effective_hosts;
use crate::configuration::runtime_apply::{self, ApplyOutcome, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::models::hosts::{
    read_mounted_hosts_file, system_hosts_path, validate_client_hosts_config, ClientHostsConfig,
    HostsSnapshot,
};
use crate::services::app_config;
use crate::state::app_state::AppState;

/// Inspect current client Hosts configuration, mounted file statuses, and
/// final effective hosts table across the active profile + mounted files + manual overrides.
pub fn snapshot(state: &AppState) -> AppResult<HostsSnapshot> {
    let app = state.get_app_config()?;
    let active = state.get_active_proxy_config()?;
    let active_profile_name = active.as_ref().map(|p| p.name.clone());
    let active_content = active.as_ref().and_then(|p| p.content.as_ref());

    let report = resolve_effective_hosts(&app, active_content, active_profile_name.as_deref())?;
    let sys_path = system_hosts_path();
    let system_hosts_readable = read_mounted_hosts_file(Path::new(&sys_path)).is_ok();
    let has_wildcard_entries = report.effective_entries.iter().any(|entry| entry.wildcard);

    Ok(HostsSnapshot {
        config: app.hosts,
        system_hosts_path: sys_path,
        system_hosts_readable,
        active_profile_name,
        mounted_file_statuses: report.mounted_file_statuses,
        effective_entries: report.effective_entries,
        has_wildcard_entries,
    })
}

/// Validate, verify enabled mounted files are readable, persist into singleton
/// `AppConfig.hosts`, and hot-apply to the running Zero kernel via the single
/// `runtime_apply` coordinator.
pub async fn save_and_apply(
    state: &AppState,
    candidate: ClientHostsConfig,
) -> AppResult<(HostsSnapshot, Option<ApplyOutcome>)> {
    let validated = validate_client_hosts_config(&candidate)?;
    verify_enabled_mounted_files(&validated)?;

    let old = state.get_app_config()?;
    let mut next = old.clone();
    next.hosts = validated;

    let (_saved, outcome) = app_config::commit_and_apply(state, old, next).await?;
    let snap = snapshot(state)?;
    Ok((snap, outcome))
}

/// Re-read all enabled mounted hosts files from disk and hot-apply the freshly
/// composed runtime config to Zero (without mutating `AppConfig`).
pub async fn reload_mounted_files(
    state: &AppState,
) -> AppResult<(HostsSnapshot, Option<ApplyOutcome>)> {
    let app = state.get_app_config()?;
    verify_enabled_mounted_files(&app.hosts)?;

    let outcome = {
        let _guard = state.runtime_apply_lock().lock().await;
        runtime_apply::apply_active_locked(state, ApplyTrigger::AppSettingsChanged).await?
    };
    let snap = snapshot(state)?;
    Ok((snap, Some(outcome)))
}

fn verify_enabled_mounted_files(config: &ClientHostsConfig) -> AppResult<()> {
    for file in &config.mounted_files {
        if !file.enabled {
            continue;
        }
        read_mounted_hosts_file(Path::new(&file.path)).map_err(|reason| {
            AppError::invalid_argument(format!(
                "挂载 Hosts 文件「{}」（{}）不可读：{}",
                file.name, file.path, reason
            ))
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::hosts::{ClientHostsEntry, ClientMountedHostsFile, EffectiveHostSourceKind};
    use crate::models::proxy_config::ProxyConfig;
    use serde_json::json;

    #[tokio::test]
    async fn save_and_apply_persists_hosts_and_computes_effective_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();

        let mut cfg = ProxyConfig {
            id: "p-hosts".into(),
            name: "Corp".into(),
            position: 0,
            content: Some(json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "final": { "type": "direct" } },
                "hosts": {
                    "profile.internal": "10.0.0.10",
                    "override.internal": "10.0.0.11"
                }
            })),
            subscription: None,
            selections: Default::default(),
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut cfg, None, true)
            .unwrap();
        state.sync_memory_from_db().unwrap();

        let mounted_path = dir.path().join("corp.hosts");
        std::fs::write(
            &mounted_path,
            "10.0.1.20 mounted.internal\n10.0.1.21 override.internal\n10.0.1.22 *.wild.internal\n",
        )
        .unwrap();

        let candidate = ClientHostsConfig {
            entries: vec![ClientHostsEntry {
                id: "e1".into(),
                pattern: "Override.Internal.".into(),
                addresses: vec!["10.9.9.9".into()],
                enabled: true,
                comment: Some("local dev".into()),
            }],
            mounted_files: vec![ClientMountedHostsFile {
                id: "f1".into(),
                name: "Corp Hosts".into(),
                path: mounted_path.to_string_lossy().to_string(),
                enabled: true,
            }],
        };

        let (snap, _outcome) = save_and_apply(&state, candidate).await.unwrap();
        assert!(snap.has_wildcard_entries);
        assert_eq!(snap.mounted_file_statuses.len(), 1);
        assert!(snap.mounted_file_statuses[0].readable);
        assert_eq!(snap.mounted_file_statuses[0].entry_count, 3);
        assert_eq!(snap.effective_entries.len(), 4);

        let overridden = snap
            .effective_entries
            .iter()
            .find(|e| e.pattern == "override.internal")
            .unwrap();
        assert_eq!(overridden.addresses, vec!["10.9.9.9"]);
        assert_eq!(overridden.source_kind, EffectiveHostSourceKind::Manual);
        assert_eq!(overridden.overridden_sources.len(), 2);

        // Verify persisted AppConfig + composed runtime bundle
        let app = state.get_app_config().unwrap();
        assert_eq!(app.hosts.entries[0].pattern, "override.internal");
        let active = state.get_active_proxy_config().unwrap().unwrap();
        let bundle =
            crate::configuration::compose::build_runtime_config(&app, &active, dir.path(), None)
                .unwrap();
        assert!(bundle.kernel_config.get("hosts").is_none());
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/runtime/dns/hosts/override.internal"),
            Some(&json!(["10.9.9.9"]))
        );
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/runtime/dns/hosts/*.wild.internal"),
            Some(&json!(["10.0.1.22"]))
        );
    }

    #[tokio::test]
    async fn save_rejects_missing_enabled_mounted_file_without_mutating_state() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let before = state.get_app_config().unwrap();

        let candidate = ClientHostsConfig {
            entries: Vec::new(),
            mounted_files: vec![ClientMountedHostsFile {
                id: "missing".into(),
                name: "Missing".into(),
                path: dir
                    .path()
                    .join("does-not-exist.hosts")
                    .to_string_lossy()
                    .into(),
                enabled: true,
            }],
        };

        let err = save_and_apply(&state, candidate).await.unwrap_err();
        assert!(err.message.contains("不可读"));
        assert_eq!(state.get_app_config().unwrap(), before);
    }
}
