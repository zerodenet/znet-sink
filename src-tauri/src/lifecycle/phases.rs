//! Concrete lifecycle hook implementations for each startup phase.

use std::sync::{Arc, Mutex};

use crate::errors::AppResult;
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::ProxyConfig;
use crate::models::rule_set::BuiltinRuleSet;
use crate::services::app_database::AppDatabase;
use crate::services::{
    builtin_rules, data_dir, debug_store, file_logger, log_store, rule_artifact, system_proxy_guard,
};

use super::{Lifecycle, OnPhase, Phase};

/// Accumulated data from the Config phase, consumed by the State phase.
pub struct StartupData {
    pub capabilities: znet_client_core::capability::Manager,
    pub db: Arc<AppDatabase>,
    pub app_config: AppConfig,
    pub proxy_configs: Vec<ProxyConfig>,
    pub builtin_rule_sets: Vec<BuiltinRuleSet>,
    pub logs: Vec<crate::models::logs::LogEntry>,
}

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
        Ok(())
    }
}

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
        let dir = data_dir()?;
        let db = Arc::new(AppDatabase::open_in(&dir)?);
        let mut loaded = db.load_all()?;

        // Always start with OS TUN capture intent OFF so an unclean exit or crash
        // never auto-enables TUN on next launch; users explicitly toggle TUN on.
        if loaded.app_config.system_proxy.tun.enabled {
            loaded.app_config.system_proxy.tun.enabled = false;
            if let Err(e) = db.save_app_config(&loaded.app_config) {
                crate::services::logs::znet_log(
                    None,
                    crate::models::logs::LogLevel::Warn,
                    format!(
                        "failed to clear stale TUN enabled intent on startup: {}",
                        e.message
                    ),
                );
            }
        }

        let capabilities = znet_client_core::capability::Manager::default();
        let builtin_rule_sets = builtin_rules::install_embedded_catalog(&db, &capabilities)
            .unwrap_or_else(|e| {
                crate::services::logs::znet_log(
                    None,
                    crate::models::logs::LogLevel::Warn,
                    format!("failed to install built-in rule catalog: {}", e.message),
                );
                Vec::new()
            });

        // Startup is the safe offline moment to garbage-collect unreferenced
        // `.zrs` files from `<data_dir>/rule-artifacts/`.
        let _ = rule_artifact::gc_unreferenced_artifacts(
            &db,
            &loaded.proxy_configs,
            &loaded.app_config.user_rule_sets,
            &builtin_rule_sets,
        );

        let logs = log_store::load_recent(loaded.app_config.logs.max_entries).unwrap_or_else(|e| {
            crate::services::logs::znet_log(
                None,
                crate::models::logs::LogLevel::Warn,
                format!("failed to load logs: {e:?}, using empty log buffer"),
            );
            Vec::new()
        });
        let _ = log_store::rotate(loaded.app_config.logs.max_entries);
        let _ = debug_store::rotate();

        for latest in [
            debug_store::latest_id(),
            crate::services::connection_history_store::latest_id(),
        ] {
            if let Ok(Some(id)) = latest {
                crate::models::debug::seed_next_debug_frame_id(id.saturating_add(1));
            }
        }

        *self.data.lock().expect("startup data lock") = Some(StartupData {
            capabilities,
            db,
            app_config: loaded.app_config,
            proxy_configs: loaded.proxy_configs,
            builtin_rule_sets,
            logs,
        });

        Ok(())
    }
}

pub fn build_builtin() -> (Lifecycle, Arc<Mutex<Option<StartupData>>>) {
    let data = Arc::new(Mutex::new(None));
    let mut lifecycle = Lifecycle::new();
    lifecycle.add_hook(Box::new(GuardPhase));
    lifecycle.add_hook(Box::new(ConfigPhase {
        data: Arc::clone(&data),
    }));
    lifecycle.shutdown_coordinator_mut().register(
        Phase::Runtime,
        "flush_file_logger",
        Box::new(|| {
            file_logger::line("lifecycle: shutdown complete");
        }),
    );
    (lifecycle, data)
}
