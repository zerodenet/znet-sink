use serde::Serialize;
use serde_json::json;

use crate::capture::{system_proxy::restart, tun};
use crate::errors::{AppError, AppResult};
use crate::models::core::CoreIpcOptions;
use crate::models::core_process::CoreProcessStatus;
use crate::models::logs::{HostDiagnosticEvent, LogLevel, ProcessEvent};
use crate::services::{local_proxy, logs};
use crate::state::app_state::AppState;

pub(super) struct CaptureIntent {
    tun_enabled: AppResult<bool>,
    tun_disable_revision: u64,
    proxy_revision: u64,
    proxy: AppResult<Option<restart::SuspendedProxy>>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CaptureRecovery {
    tun_restore_error: Option<AppError>,
    system_proxy_restore_error: Option<AppError>,
}

impl CaptureIntent {
    /// Called under the configuration and lifecycle locks, before clearing
    /// system capture owned by the retired child.
    pub(super) fn suspend(state: &AppState, legacy_tun_enabled: bool) -> Self {
        let host = state.runtime_host();
        let tun_enabled = state
            .get_app_config()
            .map(|config| config.system_proxy.tun.enabled || legacy_tun_enabled);
        let tun_disable_revision = host.tun_disable_revision();
        let proxy_revision = host.proxy_intent_revision();
        if let Err(error) = crate::capture::dns::release() {
            log_error(state, "dns.cleanup", &error);
        }
        let proxy = restart::suspend();
        if let Err(error) = &proxy {
            log_error(state, "system_proxy.cleanup", error);
        }
        Self {
            tun_enabled,
            tun_disable_revision,
            proxy_revision,
            proxy,
        }
    }

    pub(super) fn restore(
        mut self,
        state: &AppState,
        generation: u64,
        instance: &CoreProcessStatus,
    ) -> CaptureRecovery {
        // Restore system proxy first so a slow or failing TUN restore cannot
        // leave the user offline for the entire TUN timeout window.
        let system_proxy_restore_error = self
            .restore_proxy_ref(
                state,
                generation,
                instance,
                local_proxy::wait_until_listening,
                restart::SuspendedProxy::restore,
            )
            .err();
        let tun_restore_error = self
            .restore_tun(state, generation, instance, |config, options| {
                tauri::async_runtime::block_on(tun::restore_app_tun(state, config, true, options))
            })
            .err();
        if let Some(error) = &tun_restore_error {
            log_error(state, "tun.restore", error);
        }
        if let Some(error) = &system_proxy_restore_error {
            log_error(state, "system_proxy.restore", error);
        }
        CaptureRecovery {
            tun_restore_error,
            system_proxy_restore_error,
        }
    }

    fn restore_tun(
        &self,
        state: &AppState,
        generation: u64,
        instance: &CoreProcessStatus,
        apply: impl FnOnce(crate::models::app_config::AppTunConfig, CoreIpcOptions) -> AppResult<()>,
    ) -> AppResult<()> {
        let _configuration = state.proxy_config_operation().blocking_lock();
        let Some(_lifecycle) = state.runtime_host().recovery_operation(generation) else {
            return Ok(());
        };
        if state.runtime_host().tun_disable_revision() != self.tun_disable_revision
            || !is_current(state, instance)
        {
            return Ok(());
        }
        let tun = state.get_app_config()?.system_proxy.tun;
        let desired = tun.enabled || *self.tun_enabled.as_ref().map_err(Clone::clone)?;
        if !desired {
            return Ok(());
        }
        let options = CoreIpcOptions {
            socket: Some(instance.endpoint_path.clone()),
            timeout_ms: None,
        };
        apply(tun, options)
    }

    #[cfg(all(test, unix))]
    fn restore_proxy(
        mut self,
        state: &AppState,
        generation: u64,
        instance: &CoreProcessStatus,
        wait: impl FnOnce(&str, u16) -> AppResult<()>,
        apply: impl FnOnce(restart::SuspendedProxy) -> AppResult<()>,
    ) -> AppResult<()> {
        self.restore_proxy_ref(state, generation, instance, wait, apply)
    }

    fn restore_proxy_ref(
        &mut self,
        state: &AppState,
        generation: u64,
        instance: &CoreProcessStatus,
        wait: impl FnOnce(&str, u16) -> AppResult<()>,
        apply: impl FnOnce(restart::SuspendedProxy) -> AppResult<()>,
    ) -> AppResult<()> {
        let Some(proxy) = std::mem::replace(&mut self.proxy, Ok(None))? else {
            return Ok(());
        };
        let host = state.runtime_host();
        let still_requested = || host.proxy_intent_revision() == self.proxy_revision;
        if !still_requested() || host.generation() != generation || !is_current(state, instance) {
            return Ok(());
        }
        // Leave user operations unblocked while the listener comes up.
        let ready = wait(&proxy.host, proxy.port);
        let _configuration = state.proxy_config_operation().blocking_lock();
        let Some(_lifecycle) = host.recovery_operation(generation) else {
            return Ok(());
        };
        if !still_requested() || !is_current(state, instance) {
            return Ok(());
        }
        crate::capture::connection::ensure_active_proxy_config(state)?;
        let app = state.get_app_config()?;
        let (host, port) = (
            app.system_proxy.local_proxy.host,
            app.system_proxy.local_proxy.port,
        );
        if host != proxy.host || port != proxy.port {
            return Err(AppError::internal("本地代理监听地址在自动重启期间已更改"));
        }
        ready?;
        apply(proxy)
    }
}

pub(super) fn is_current(state: &AppState, instance: &CoreProcessStatus) -> bool {
    !state.is_shutting_down()
        && state
            .runtime_host()
            .owned_endpoint()
            .is_some_and(|(pid, path)| Some(pid) == instance.pid && path == instance.endpoint_path)
}

fn log_error(state: &AppState, stage: &str, error: &AppError) {
    let _ = logs::append_host_entry(
        state,
        HostDiagnosticEvent::Process(ProcessEvent::CaptureRecoveryFailed),
        LogLevel::Warn,
        format!("capture recovery failed ({stage}): {}", error.message),
        Some(json!({ "stage": stage, "error": error })),
    );
}

#[cfg(all(test, unix))]
#[path = "recovery_tests.rs"]
mod tests;
