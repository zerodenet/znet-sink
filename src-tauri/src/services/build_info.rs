//! Compile-time and runtime build identity for both the GUI client binary and
//! the active/configured Zero kernel binary.
//!
//! Enables unambiguous correlation between screenshots, installer packages,
//! logs, and source commits.

use serde::Serialize;

use crate::models::core_process::CoreProcessState;
use crate::state::app_state::AppState;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClientBuildIdentity {
    pub version: String,
    pub git_commit: String,
    pub git_dirty: bool,
    pub build_time_utc: String,
    pub profile: String,
    pub target: String,
    pub pid: u32,
    pub executable_path: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KernelBuildIdentity {
    pub version: Option<String>,
    pub executable_path: Option<String>,
    pub pid: Option<u32>,
    pub running: bool,
    pub managed: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppBuildInfo {
    pub client: ClientBuildIdentity,
    pub kernel: KernelBuildIdentity,
}

pub fn client_identity() -> ClientBuildIdentity {
    let git_commit = option_env!("ZNET_GIT_COMMIT")
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string();
    let git_dirty = option_env!("ZNET_GIT_DIRTY") == Some("true");
    let build_time_utc = option_env!("ZNET_BUILD_TIME_UTC")
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string();
    let profile = option_env!("ZNET_BUILD_PROFILE")
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string();
    let target = option_env!("ZNET_TARGET_TRIPLE")
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string();
    let executable_path = std::env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());

    ClientBuildIdentity {
        version: env!("CARGO_PKG_VERSION").to_string(),
        git_commit,
        git_dirty,
        build_time_utc,
        profile,
        target,
        pid: std::process::id(),
        executable_path,
    }
}

pub fn app_build_info(state: &AppState) -> AppBuildInfo {
    let client = client_identity();
    let process = state.runtime_host().process_status().ok();
    let running = process
        .as_ref()
        .is_some_and(|status| status.state == CoreProcessState::Running);
    let pid = process
        .as_ref()
        .filter(|status| status.state == CoreProcessState::Running)
        .and_then(|status| status.pid);
    let managed = process
        .as_ref()
        .is_some_and(|status| status.state == CoreProcessState::Running && status.pid.is_some());
    let configured_path = state
        .get_app_config()
        .ok()
        .and_then(|cfg| cfg.core.executable_path)
        .filter(|s| !s.trim().is_empty());
    let detected = state
        .get_app_config()
        .ok()
        .and_then(|cfg| crate::services::kernel_manager::detect_installed_version(&cfg.core).ok());
    let executable_path = process
        .as_ref()
        .and_then(|status| status.executable_path.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| detected.as_ref().and_then(|d| d.executable_path.clone()))
        .or(configured_path);
    let version = detected.and_then(|d| d.version);

    AppBuildInfo {
        client,
        kernel: KernelBuildIdentity {
            version,
            executable_path,
            pid,
            running,
            managed,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_identity_populates_version_pid_and_metadata() {
        let id = client_identity();
        assert_eq!(id.version, env!("CARGO_PKG_VERSION"));
        assert!(id.pid > 0);
        assert!(!id.git_commit.is_empty());
        assert!(!id.build_time_utc.is_empty());
        assert!(!id.profile.is_empty());
        assert!(!id.target.is_empty());
    }
}
