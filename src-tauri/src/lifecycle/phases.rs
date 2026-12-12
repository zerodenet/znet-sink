//! Concrete lifecycle hook implementations for each startup phase.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::errors::AppResult;
use crate::models::app_config::AppConfig;
use crate::services::domain_store::DomainStoreData;
use crate::services::{
    app_config, app_config_store, builtin_rules, debug_store, domain_store, log_store, rule_set,
    system_proxy_guard,
};

use super::{Lifecycle, OnPhase, Phase};

// ── Data built during Config phase, consumed by State phase ──

/// Accumulated data from the Config phase, shared with later phases.
pub struct StartupData {
    pub config_path: PathBuf,
    pub app_config: AppConfig,
    pub domain_data: DomainStoreData,
    pub logs: Vec<crate::models::logs::LogEntry>,
}

// ── Guard phase ──

pub struct GuardPhase;

impl OnPhase for GuardPhase {
    fn phase(&self) -> Phase {
        Phase::Guard
    }
    fn name(&self) -> &str {
        "crash_guard"
    }
    fn run(&self) -> AppResult<()> {
        system_proxy_guard::install_panic_hook();
        // Proxy mutation waits until single-instance admission in Tauri setup.
        // A second launch must not treat the first instance's marker as stale.
        Ok(())
    }
}

// ── Config phase ──

/// Loads app config, domain data, and logs from disk.
/// Stores results into a shared `StartupData` for later phases.
pub struct ConfigPhase {
    pub data: Arc<Mutex<Option<StartupData>>>,
}

impl OnPhase for ConfigPhase {
    fn phase(&self) -> Phase {
        Phase::Config
    }
    fn name(&self) -> &str {
        "load_config"
    }
    fn run(&self) -> AppResult<()> {
        let config_path = app_config_store::default_config_path().unwrap_or_else(|e| {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to resolve app config path: {e:?}, using fallback"),
            );
            PathBuf::from("app-config.json")
        });
        let mut app_config = app_config_store::load_or_default(&config_path).unwrap_or_else(|e| {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to load app config: {e:?}, using defaults"),
            );
            AppConfig::default()
        });
        let mut domain_data = domain_store::load_all().unwrap_or_else(|e| {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to load domain data: {e:?}, using empty data"),
            );
            DomainStoreData::default()
        });
        if let Err(error) = builtin_rules::install_defaults(&mut domain_data.rule_sets) {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to install built-in rules: {error:?}"),
            );
        }
        if rule_set::compact_source_managed_semantics(&mut domain_data.rule_sets) {
            if let Err(error) = domain_store::save_rule_sets(&domain_data.rule_sets) {
                crate::services::logs::znet_log(
                    None,
                    crate::models::logs::LogLevel::Warn,
                    format!("failed to compact managed rule metadata: {error:?}"),
                );
            }
        }
        let migrated_node_dns = app_config::migrate_legacy_recommended_node_dns(&mut app_config);
        let migrated_domestic_dns = app_config::migrate_builtin_domestic_resolvers(&mut app_config);
        let migrated_edits = crate::configuration::local_edits::migrate_legacy(
            &mut app_config,
            domain_data
                .proxy_configs
                .iter()
                .find(|p| p.active)
                .map(|p| p.id.as_str()),
        );
        let migrated_tun_mask = app_config::normalize_tun_mask(&mut app_config.tun);
        if migrated_edits || migrated_node_dns || migrated_domestic_dns || migrated_tun_mask {
            if let Err(error) = app_config_store::save(&config_path, &app_config) {
                crate::services::logs::znet_log(
                    None,
                    crate::models::logs::LogLevel::Warn,
                    format!("failed to persist migrated app settings: {error:?}"),
                );
            }
        }
        let logs = log_store::load_recent(app_config.logs.max_entries).unwrap_or_else(|e| {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to load logs: {e:?}, using empty log buffer"),
            );
            Vec::new()
        });
        if let Err(e) = log_store::rotate(app_config.logs.max_entries) {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to rotate logs: {e:?}"),
            );
        }
        if let Err(e) = debug_store::rotate() {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to rotate debug frames: {e:?}"),
            );
        }
        for latest in [
            debug_store::latest_id(),
            crate::services::connection_history_store::latest_id(),
        ] {
            match latest {
                Ok(Some(id)) => {
                    crate::models::debug::seed_next_debug_frame_id(id.saturating_add(1))
                }
                Ok(None) => {}
                Err(e) => crate::services::logs::znet_log(
                    None,
                    crate::models::logs::LogLevel::Warn,
                    format!("failed to seed debug frame id: {e:?}"),
                ),
            }
        }

        *self.data.lock().expect("startup data lock") = Some(StartupData {
            config_path,
            app_config,
            domain_data,
            logs,
        });
        Ok(())
    }
}

/// Single strict startup load for mobile hosts (S2).
///
/// Performs exactly one fail-closed read of `app-config.json` and `domain_store`
/// (eliminating the duplicate pre-check + `ConfigPhase` disk reads) and defers
/// non-first-screen maintenance (built-in ZRS SHA-256 verification, log loading,
/// log/debug rotation, and debug frame ID seeding) to [`run_deferred_mobile_maintenance`].
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub fn load_mobile_strict_startup(dir: &std::path::Path) -> AppResult<StartupData> {
    let config_path = dir.join("app-config.json");
    let mut app_config = app_config_store::load_or_default(&config_path)?;
    let domain_data = domain_store::load_all_from_dir(dir)?;

    #[cfg(not(target_os = "android"))]
    {
        let migrated_node_dns = app_config::migrate_legacy_recommended_node_dns(&mut app_config);
        let migrated_domestic_dns = app_config::migrate_builtin_domestic_resolvers(&mut app_config);
        let migrated_edits = crate::configuration::local_edits::migrate_legacy(
            &mut app_config,
            domain_data
                .proxy_configs
                .iter()
                .find(|p| p.active)
                .map(|p| p.id.as_str()),
        );
        let migrated_tun_mask = app_config::normalize_tun_mask(&mut app_config.tun);
        if migrated_edits || migrated_node_dns || migrated_domestic_dns || migrated_tun_mask {
            let _ = app_config_store::save(&config_path, &app_config);
        }
    }
    #[cfg(target_os = "android")]
    {
        if app_config::normalize_tun_mask(&mut app_config.tun) {
            let _ = app_config_store::save(&config_path, &app_config);
        }
    }

    Ok(StartupData {
        config_path,
        app_config,
        domain_data,
        logs: Vec::new(),
    })
}

/// Reconciles built-in rule sets and compacts managed metadata off the startup critical
/// path without losing concurrent writes (P1-T2-1).
///
/// Expensive ZRS SHA-256 verification and extraction run outside the `rule_sets` lock
/// against a read-only snapshot; merging built-in updates, compacting managed metadata,
/// and persisting `rule-sets.json` all execute atomically while holding the lock on the
/// latest in-memory vector so user imports or subscription refreshes occurring during
/// the maintenance window are never overwritten.
#[cfg(any(target_os = "android", target_os = "ios", test))]
fn reconcile_deferred_mobile_rule_sets_in(
    rule_sets: &Mutex<Vec<crate::models::rule_set::RuleSetProfile>>,
    dir: &std::path::Path,
) -> AppResult<bool> {
    reconcile_deferred_mobile_rule_sets_with_hook(rule_sets, dir, || {})
}

#[cfg(any(target_os = "android", target_os = "ios", test))]
fn reconcile_deferred_mobile_rule_sets_with_hook<F>(
    rule_sets: &Mutex<Vec<crate::models::rule_set::RuleSetProfile>>,
    dir: &std::path::Path,
    after_prepare_before_merge: F,
) -> AppResult<bool>
where
    F: FnOnce(),
{
    let snapshot = {
        let guard = rule_sets
            .lock()
            .map_err(|_| crate::errors::AppError::internal("rule_sets lock poisoned"))?;
        guard.clone()
    };
    let prepared = builtin_rules::prepare_defaults_in(dir, &snapshot)?;

    after_prepare_before_merge();

    let mut guard = rule_sets
        .lock()
        .map_err(|_| crate::errors::AppError::internal("rule_sets lock poisoned"))?;
    let installed = builtin_rules::merge_prepared_defaults(&mut guard, prepared)?;
    let compacted = rule_set::compact_source_managed_semantics(&mut guard);
    if installed || compacted {
        domain_store::save_rule_sets_to_dir(dir, &guard)?;
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Deferred post-first-frame maintenance for mobile hosts (S2).
///
/// Runs off the startup critical path: initializes the file logger, verifies/installs
/// built-in rule sets, rotates log/debug stores, seeds debug frame IDs, initializes
/// capture-recovery metadata, and restores persisted probe/tool jobs.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn run_deferred_mobile_maintenance(state: &crate::state::app_state::AppState) {
    crate::services::file_logger::init();
    if let Err(error) = crate::services::data_dir().and_then(|dir| {
        crate::models::debug::initialize_capture_recovery(&dir.join("capture-recovery.json"))
    }) {
        crate::services::file_logger::line(&error.message);
    }

    let max_log_entries = state
        .app_config()
        .lock()
        .map(|cfg| cfg.logs.max_entries)
        .unwrap_or(500);

    match crate::services::data_dir()
        .and_then(|dir| reconcile_deferred_mobile_rule_sets_in(state.rule_sets(), &dir))
    {
        Ok(_) => {}
        Err(error) => {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("deferred mobile rule set maintenance failed: {error:?}"),
            );
        }
    }

    if let Err(e) = log_store::rotate(max_log_entries) {
        crate::services::logs::znet_log(
            None,
            crate::models::logs::LogLevel::Warn,
            format!("failed to rotate logs: {e:?}"),
        );
    }
    if let Err(e) = debug_store::rotate() {
        crate::services::logs::znet_log(
            None,
            crate::models::logs::LogLevel::Warn,
            format!("failed to rotate debug frames: {e:?}"),
        );
    }
    for latest in [
        debug_store::latest_id(),
        crate::services::connection_history_store::latest_id(),
    ] {
        if let Ok(Some(id)) = latest {
            crate::models::debug::seed_next_debug_frame_id(id.saturating_add(1));
        }
    }

    crate::application::restore_deferred_runtime_jobs(state);
}

// ── Builder helpers ──

/// Construct a fully-wired [`Lifecycle`] with all built-in hooks.
/// Returns the lifecycle and a shared handle to the startup data.
pub fn build_builtin() -> (Lifecycle, Arc<Mutex<Option<StartupData>>>) {
    let mut lc = Lifecycle::new();
    let startup_data = Arc::new(Mutex::new(None));

    // Phase 1: Guard — crash protection
    lc.add_hook(Box::new(GuardPhase));

    // Phase 2: Config — load from disk
    lc.add_hook(Box::new(ConfigPhase {
        data: Arc::clone(&startup_data),
    }));

    // Phase 3–5 (State, Register, Runtime) are handled inside the Tauri builder
    // because they need Tauri-specific types (AppHandle, etc.).
    // The lifecycle orchestrates their ordering through shutdown coordination.

    (lc, startup_data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rule_set::{RuleSetProfile, RuleSetSourceState};

    fn custom_rule_set(id: &str, name: &str) -> RuleSetProfile {
        RuleSetProfile {
            id: id.to_string(),
            name: name.to_string(),
            enabled: true,
            built_in: false,
            provenance: None,
            managed_by_subscription_id: Some("sub-1".to_string()),
            common_binding: None,
            semantic_ir: serde_json::json!({
                "version": 1,
                "name": name,
                "rules": [],
            }),
            source: None,
            source_state: RuleSetSourceState::default(),
            artifact: None,
            updated_at_unix_ms: 42,
            last_sync_at_unix_ms: None,
            last_error: None,
        }
    }

    #[test]
    fn deferred_mobile_rule_set_maintenance_preserves_concurrent_writes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let dir = temp.path();

        // Start with an outdated built-in placeholder so prepare_defaults_in must run
        // full ZRS verification outside the lock and merge updates back inside the lock.
        let initial_builtin = RuleSetProfile {
            id: "builtin-cn-domain".to_string(),
            name: "CN Domain".to_string(),
            enabled: true,
            built_in: true,
            provenance: None,
            managed_by_subscription_id: None,
            common_binding: None,
            semantic_ir: serde_json::json!({ "version": 1, "name": "CN Domain", "rules": [] }),
            source: None,
            source_state: RuleSetSourceState::default(),
            artifact: None,
            updated_at_unix_ms: 1,
            last_sync_at_unix_ms: None,
            last_error: None,
        };
        let rule_sets = Mutex::new(vec![initial_builtin]);

        let changed = reconcile_deferred_mobile_rule_sets_with_hook(&rule_sets, dir, || {
            // Simulate a concurrent user subscription import + toggle occurring after
            // lock-free ZRS SHA-256 verification and before the merge lock is acquired.
            let mut guard = rule_sets.lock().expect("lock rule_sets");
            guard
                .iter_mut()
                .find(|item| item.id == "builtin-cn-domain")
                .expect("initial built-in")
                .enabled = false;
            guard.push(custom_rule_set("sub-concurrent-rules", "Concurrent Import"));
            domain_store::save_rule_sets_to_dir(dir, &guard)
                .expect("persist concurrent rule set");
        })
        .expect("reconcile deferred rule sets");

        assert!(changed);

        let in_memory = rule_sets.lock().expect("lock rule_sets").clone();
        let on_disk = domain_store::load_all_from_dir(dir)
            .expect("reload domain store")
            .rule_sets;

        for items in [&in_memory, &on_disk] {
            assert!(
                items.iter().any(|item| item.id == "sub-concurrent-rules"),
                "concurrently inserted rule set must survive deferred maintenance"
            );
            let builtin = items
                .iter()
                .find(|item| item.id == "builtin-cn-domain")
                .expect("builtin-cn-domain present");
            assert!(
                !builtin.enabled,
                "concurrent enabled=false toggle on built-in rule set must be preserved"
            );
            assert!(
                builtin.artifact.is_some(),
                "built-in ZRS artifact must be installed"
            );
            assert!(
                items.iter().filter(|item| item.built_in).count() >= 4,
                "all built-in rule sets must be installed"
            );
        }
    }
}
