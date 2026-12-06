//! Concrete lifecycle hook implementations for each startup phase.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::services::domain_store::DomainStoreData;
use crate::services::{
    app_config, app_config_store, builtin_rules, data_dir, debug_store, domain_store, file_logger,
    log_store, rule_set, system_proxy_guard,
};

use super::{Lifecycle, OnPhase, Phase};

// ── Data built during Config phase, consumed by State phase ──

/// Accumulated data from the Config phase, shared with later phases.
pub struct StartupData {
    pub config_path: PathBuf,
    pub app_config: AppConfig,
    pub domain_data: DomainStoreData,
    pub rule_store_error: Option<AppError>,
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
        let (mut domain_data, rule_store_error) = load_startup_domain(&data_dir()?)?;
        if rule_store_error.is_none() {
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
            rule_store_error,
            logs,
        });
        Ok(())
    }
}

fn load_startup_domain(dir: &std::path::Path) -> AppResult<(DomainStoreData, Option<AppError>)> {
    let mut data = domain_store::load_relational_data_from_dir(dir).inspect_err(|error| {
        file_logger::line(&format!(
            "startup: configuration database unavailable ({})",
            error.code
        ));
    })?;
    match domain_store::load_rule_sets_from_dir(dir) {
        Ok(rule_sets) => {
            data.rule_sets = rule_sets;
            Ok((data, None))
        }
        Err(error) => {
            file_logger::line(&format!("startup: rule sets unavailable ({})", error.code));
            let message = AppError::invalid_argument(
                "规则文件读取失败，原文件已保留。恢复可读的规则文件后重启应用。",
            );
            Ok((data, Some(message)))
        }
    }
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
mod tests;
