pub mod android_app_update;
pub mod app_config;
pub mod app_database;
pub(crate) mod atomic_file;
pub mod build_info;
pub mod builtin_rules;
pub mod bypass;
pub mod capability;
pub mod capture_recovery;
pub(crate) mod common;
pub(crate) mod connection_export;
pub mod connection_history_store;
pub mod core_config;
pub mod core_events;
pub mod core_process;
pub mod debug_store;
pub mod diagnostic_storage;
pub(crate) mod diagnostics;
pub(crate) mod download;
pub mod endpoint_restoration;
pub mod file_logger;
pub(crate) mod flow_close;
pub(crate) mod flow_observation;
pub mod gui_connection;
pub mod gui_events;
pub mod gui_self_test;
pub mod hosts;
pub mod interaction_mode;
pub mod internet_sharing;
pub mod ipc_observability;
pub(crate) mod kernel_command;
pub mod kernel_manager;
pub mod kernel_settings;
pub mod local_data;
pub mod local_proxy;
pub mod log_export;
pub mod log_store;
pub mod logs;
#[cfg(target_os = "macos")]
pub mod macos_privilege;
pub(crate) mod mobile_notifications;
pub mod mobile_release;
pub(crate) mod mobile_release_scheduler;
pub mod native_documents;
pub(crate) mod native_operation;
pub mod network_endpoint;
pub mod network_probe;
pub mod node_screen;
pub mod overview_aggregator;
pub mod packet_routes;
#[cfg(not(target_os = "android"))]
pub mod plugins;
pub(crate) mod policy_screen;
pub mod probe;
pub mod probe_history;
#[cfg(feature = "tool-node-probe")]
pub(crate) mod probe_job_store;
pub(crate) mod profile_switch;
pub mod proxy_config;
pub mod proxy_mode;
pub mod rule_artifact;
pub(crate) mod runtime_bridge;
pub mod runtime_state;
pub(crate) mod schedule_store;
pub mod settings_transfer;
pub mod subscription_parser;
pub mod system_proxy;
pub mod system_proxy_guard;
pub(crate) mod text_encoding;
#[cfg(any(feature = "tool-dns", feature = "tool-route"))]
pub(crate) mod tool_job_store;
#[cfg(any(feature = "tool-dns", feature = "tool-route"))]
pub mod tool_jobs;
pub mod traffic_aggregator;
pub mod traffic_observation;
pub mod traffic_sampler;
pub mod url_test;
pub mod user_rules;

use crate::errors::{AppError, AppResult};
use std::path::PathBuf;

#[cfg(test)]
thread_local! {
    static TEST_DATA_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_test_data_dir<T>(dir: &std::path::Path, action: impl FnOnce() -> T) -> T {
    let previous = TEST_DATA_DIR.with(|slot| slot.borrow_mut().replace(dir.to_path_buf()));
    let result = action();
    TEST_DATA_DIR.with(|slot| {
        *slot.borrow_mut() = previous;
    });
    result
}

/// Single source of truth for the application data directory.
///
/// Resolution order:
/// Mobile: initialized native private app container only.
/// Desktop:
/// 1. `ZNET_SINK_DATA_DIR` env var — development override
/// 2. Platform-specific standard path:
///    - Windows: `%APPDATA%/ZNet Sink`
///    - macOS:   `~/.config/znet-sink`
///    - Linux:   `$XDG_CONFIG_HOME/znet-sink` or `~/.config/znet-sink`
pub(crate) fn data_dir() -> AppResult<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_DATA_DIR.with(|slot| slot.borrow().clone()) {
        return Ok(dir);
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        return MOBILE_DATA_DIR
            .get()
            .cloned()
            .ok_or_else(|| AppError::internal("mobile private app container is not initialized"));
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Some(path) = std::env::var_os("ZNET_SINK_DATA_DIR") {
            return Ok(PathBuf::from(path));
        }

        #[cfg(target_os = "windows")]
        {
            if let Some(app_data) = std::env::var_os("APPDATA") {
                return Ok(PathBuf::from(app_data).join("ZNet Sink"));
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            if let Some(config_home) = std::env::var_os("XDG_CONFIG_HOME") {
                return Ok(PathBuf::from(config_home).join("znet-sink"));
            }
            if let Some(home) = std::env::var_os("HOME") {
                return Ok(PathBuf::from(home).join(".config").join("znet-sink"));
            }
        }

        Err(AppError::internal(
            "cannot determine data directory: set ZNET_SINK_DATA_DIR or ensure APPDATA/HOME is available",
        ))
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
static MOBILE_DATA_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn install_mobile_data_dir(path: PathBuf) -> AppResult<()> {
    if !path.is_absolute() {
        return Err(AppError::internal(
            "native app container must be an absolute path",
        ));
    }
    #[cfg(target_os = "android")]
    let path = path
        .canonicalize()
        .map_err(|_| AppError::internal("native app container is unavailable"))?;
    let existing = MOBILE_DATA_DIR.get_or_init(|| path.clone());
    if existing == &path {
        Ok(())
    } else {
        Err(AppError::internal("native app container identity changed"))
    }
}
pub mod launch_trace;
