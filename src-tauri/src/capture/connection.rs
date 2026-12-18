use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};

use crate::errors::{AppError, AppResult};
use crate::models::{
    core_process::CoreProcessState,
    gui_core::{GuiConnectionStatus, GuiCoreHealth},
};
use crate::services::{
    core_config, core_process, local_proxy, network_probe, system_proxy, system_proxy_guard,
};
use crate::state::app_state::AppState;

const HEALTH_WAIT_TIMEOUT: Duration = Duration::from_secs(8);
const HEALTH_WAIT_INITIAL_DELAY: Duration = Duration::from_millis(300);
const HEALTH_WAIT_INTERVAL: Duration = Duration::from_millis(100);

pub async fn status(state: &AppState) -> AppResult<GuiConnectionStatus> {
    build_status(state, "status", None).await
}

pub async fn connect(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<GuiConnectionStatus> {
    let _operation = state.proxy_config_operation().lock().await;
    if state.is_shutting_down() {
        return Err(AppError::internal("application is shutting down"));
    }
    state.runtime_host().revise_proxy_intent();
    let active_proxy_config_id = active_proxy_config_id(state.inner())?;

    let managed_status = core_process::refresh_status(state.inner())?;
    let managed_running = managed_status.state == CoreProcessState::Running;
    let managed_starting = managed_status.state == CoreProcessState::Starting;

    if managed_running || managed_starting {
        // We already manage a running or starting core — never spawn a duplicate.
    } else if state
        .active_kernel()?
        .readiness_health(default_ipc_opts(state.inner()))
        .await
        .is_ok()
    {
        // An external kernel is already responding on the configured control endpoint.
    } else {
        let start_app = app_handle.clone();
        let process = tauri::async_runtime::spawn_blocking(move || {
            let state = start_app.state::<AppState>();
            core_process::start(start_app.clone(), state)
        })
        .await
        .map_err(|error| AppError::internal(format!("core start task failed: {error}")))??;
        if process.state != CoreProcessState::Running {
            return Err(AppError::internal(
                "core process did not enter running state",
            ));
        }
    }

    let health = match wait_for_health(state.inner()).await {
        Ok(health) => health,
        Err(error) => {
            cleanup_failed_connect(state.clone());
            return Err(AppError::internal(format!(
                "core readiness check failed: {}",
                error.message
            )));
        }
    };
    if health.effective_forwarding_ready() == Some(false) {
        cleanup_failed_connect(state.clone());
        let detail = if !health.degraded_reasons.is_empty() {
            format!("（{}）", health.degraded_reasons.join(", "))
        } else {
            String::new()
        };
        return Err(AppError::internal(format!(
            "内核控制接口可通信，但当前转发能力未就绪{detail}"
        )));
    }

    let (app_cfg, active) = state.snapshot_app_and_active()?;
    let host = app_cfg.system_proxy.local_proxy.host.clone();
    let port = app_cfg.system_proxy.local_proxy.port;
    let bypass =
        crate::services::bypass::system_proxy_bypass_for_profile(&app_cfg, active.as_ref())?;
    if let Err(error) = tauri::async_runtime::spawn_blocking({
        let host = host.clone();
        move || local_proxy::wait_until_listening(&host, port)
    })
    .await
    .map_err(|error| AppError::internal(format!("local proxy probe thread panicked: {error}")))?
    {
        cleanup_failed_connect(state.clone());
        return Err(AppError::internal(format!(
            "local proxy endpoint is not ready: {}",
            error.message
        )));
    }

    if let Err(error) = system_proxy_guard::enable_with_guard_and_bypass(&host, port, &bypass) {
        cleanup_failed_connect(state.clone());
        return Err(AppError::internal(format!(
            "failed to enable system proxy: {}",
            error.message
        )));
    }

    let status = match build_status(state.inner(), "connected", None).await {
        Ok(status) => GuiConnectionStatus {
            active_proxy_config_id,
            ..status
        },
        Err(error) => {
            cleanup_failed_connect(state.clone());
            return Err(error);
        }
    };
    if !capture_operable_for_connect(&status) {
        cleanup_failed_connect(state.clone());
        return Err(AppError::internal(
            status.last_error.clone().unwrap_or_else(|| {
                "system proxy did not enter the managed connected state".to_string()
            }),
        ));
    }

    network_probe::emit_host_network_changed(&app_handle, "system_proxy.enabled");
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(status)
}

pub async fn disconnect(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<GuiConnectionStatus> {
    let _operation = state.proxy_config_operation().lock().await;
    state.runtime_host().revise_proxy_intent();
    // Disconnect is intentionally proxy-only. The managed kernel remains
    // available so Lite can reconnect quickly; kernel lifecycle is not tied
    // to the big proxy switch.
    system_proxy_guard::disable_with_guard()?;

    let status = build_status(state.inner(), "disconnected", None).await?;
    network_probe::emit_host_network_changed(&app_handle, "system_proxy.disabled");
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(status)
}

async fn build_status(
    state: &AppState,
    stage: &'static str,
    error: Option<String>,
) -> AppResult<GuiConnectionStatus> {
    let mut process = core_process::refresh_status(state)?;
    // PID is the identity of the Child currently managed by this GUI, not a
    // historical process identifier and not a health-probe result. A watchdog
    // transition can briefly leave a stale pid in its internal status after
    // the child is gone; never project that stale identity into GUI state.
    if process.state != CoreProcessState::Running {
        process.pid = None;
    }

    let adapter = state.active_kernel()?;
    let kernel_id = adapter.descriptor().id;
    let opts = default_ipc_opts(state);
    let (health, health_probe_error, health_probe_error_code) =
        match adapter.readiness_health(opts).await {
            Ok(health) => (Some(health), None, None),
            Err(probe_err) => (
                None,
                Some(probe_err.message),
                Some(probe_err.code.to_string()),
            ),
        };
    // Reuse the latest `stats.sampled` push cached by the shared event stream
    // instead of firing a redundant `query.stats` IPC on every status read,
    // and never wait on `stats` when the kernel is already unreachable.
    let stats = if health.is_some() {
        let now_ms = crate::services::common::now_unix_ms();
        let cached = state
            .traffic_sample()
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .filter(|sample| {
                sample.kernel_id == kernel_id
                    && now_ms.saturating_sub(sample.sampled_at_unix_ms) <= 5_000
            })
            .map(|sample| sample.stats);
        match cached {
            Some(stats) => stats,
            None => adapter
                .traffic_stats(default_ipc_opts(state))
                .await
                .unwrap_or_default(),
        }
    } else {
        crate::models::gui_core::GuiTrafficStats::default()
    };
    let active_proxy_config_id = active_proxy_config_id(state).ok().flatten();
    let (local_proxy_host, local_proxy_port) = local_proxy_endpoint(state)?;
    // `core_available` strictly represents control-plane reachability: a live
    // kernel that answered `query.health` (or legacy ping) is controllable
    // even when reporting degraded forwarding/component health or unknown health.
    let core_available = health.is_some();
    let mut system_proxy = system_proxy::status_async().await.ok();
    let mut system_proxy_owned =
        tauri::async_runtime::spawn_blocking(system_proxy_guard::is_enabled_by_guard)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false);

    // Status polling must not undo an in-flight start/restart/upgrade that
    // deliberately preserves the owned proxy while its endpoint is replaced,
    // nor tear down the proxy merely because a reachable kernel is degraded.
    if !core_available && system_proxy_owned {
        let process_state = process.state.clone();
        let state_for_cleanup = state.clone();
        let restored = tauri::async_runtime::spawn_blocking(move || {
            restore_idle_proxy(
                &state_for_cleanup,
                &process_state,
                system_proxy_guard::disable_with_guard,
            )
        })
        .await
        .unwrap_or_else(|e| Err(AppError::internal(format!("proxy cleanup worker: {e}"))));
        match restored {
            Ok(true) => {
                system_proxy = system_proxy::status_async().await.ok();
                system_proxy_owned =
                    tauri::async_runtime::spawn_blocking(system_proxy_guard::is_enabled_by_guard)
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or(true);
            }
            Ok(false) => {}
            Err(error) => crate::services::file_logger::line(&format!(
                "failed to restore unavailable proxy: {}",
                error.message
            )),
        }
    }

    // `connected` requires CONFIRMED forwarding readiness (`Some(true)`), never
    // treating unknown/legacy ping-only health (`None`) as confirmed healthy.
    let connected = compute_connected(core_available, health.as_ref(), system_proxy_owned);

    Ok(GuiConnectionStatus {
        connected,
        stage: stage.to_string(),
        core_available,
        process,
        system_proxy,
        system_proxy_owned,
        health,
        health_probe_error,
        health_probe_error_code,
        stats,
        active_proxy_config_id,
        local_proxy_host,
        local_proxy_port,
        last_error: error,
    })
}

pub(crate) fn compute_connected(
    core_available: bool,
    health: Option<&GuiCoreHealth>,
    system_proxy_owned: bool,
) -> bool {
    let forwarding_confirmed = health.is_some_and(|h| h.effective_forwarding_ready() == Some(true));
    core_available && forwarding_confirmed && system_proxy_owned
}

/// Whether `connect()` succeeded in bringing the managed system proxy online.
/// Unlike `connected` (which requires confirmed forwarding health), legacy
/// ping-only kernels with `effective_forwarding_ready() == None` remain
/// operable as long as forwarding is not explicitly blocked (`Some(false)`).
pub(crate) fn capture_operable_for_connect(status: &GuiConnectionStatus) -> bool {
    let forwarding_not_blocked = status
        .health
        .as_ref()
        .is_some_and(|h| h.effective_forwarding_ready() != Some(false));
    status.core_available && forwarding_not_blocked && status.system_proxy_owned
}

fn restore_idle_proxy(
    state: &AppState,
    process: &CoreProcessState,
    restore: impl FnOnce() -> AppResult<()>,
) -> AppResult<bool> {
    if matches!(
        process,
        CoreProcessState::Starting | CoreProcessState::Running
    ) {
        return Ok(false);
    }
    let Ok(_operation) = state.proxy_config_operation().try_lock() else {
        return Ok(false);
    };
    // Recheck after acquiring the operation lock: the status read may have
    // raced with a new start before we acquired it.
    if matches!(
        state.runtime_host().process_status()?.state,
        CoreProcessState::Starting | CoreProcessState::Running
    ) {
        return Ok(false);
    }
    restore()?;
    Ok(true)
}

#[cfg(test)]
#[path = "connection_tests.rs"]
mod tests;

fn cleanup_failed_connect(state: State<'_, AppState>) {
    if let Err(error) = system_proxy_guard::disable_with_guard() {
        let message = format!("failed connection proxy cleanup: {}", error.message);
        state.runtime_host().record_error(message.clone());
        crate::services::file_logger::line(&message);
    }
}

async fn wait_for_health(state: &AppState) -> AppResult<GuiCoreHealth> {
    // Give the core a moment to create its IPC pipe before we start hammering it.
    tokio::time::sleep(HEALTH_WAIT_INITIAL_DELAY).await;

    let started = Instant::now();
    let mut last_error = None;
    let mut last_unhealthy = None;

    let adapter = state.active_kernel()?;
    while started.elapsed() < HEALTH_WAIT_TIMEOUT {
        let opts = default_ipc_opts(state);
        match adapter.readiness_health(opts).await {
            Ok(health) if health.effective_forwarding_ready() != Some(false) => return Ok(health),
            Ok(health) => {
                last_unhealthy = Some(health);
                tokio::time::sleep(HEALTH_WAIT_INTERVAL).await;
            }
            Err(error) => {
                last_error = Some(error);
                tokio::time::sleep(HEALTH_WAIT_INTERVAL).await;
            }
        }
    }

    if let Some(health) = last_unhealthy {
        return Ok(health);
    }
    Err(last_error.unwrap_or_else(|| AppError::internal("core health check timed out")))
}

pub(crate) fn ensure_active_proxy_config(state: &AppState) -> AppResult<()> {
    let has_active_proxy_config = state
        .get_active_proxy_config()?
        .and_then(|profile| profile.content)
        .is_some_and(|content| content.is_object());
    if has_active_proxy_config {
        Ok(())
    } else {
        Err(AppError::invalid_argument(
            "no active proxy config; import or sync a config before enabling system proxy",
        ))
    }
}

fn active_proxy_config_id(state: &AppState) -> AppResult<Option<String>> {
    Ok(state.get_app_config()?.active_proxy_config_id)
}

fn local_proxy_endpoint(state: &AppState) -> AppResult<(String, u16)> {
    let app = state.get_app_config()?;
    Ok((
        app.system_proxy.local_proxy.host,
        app.system_proxy.local_proxy.port,
    ))
}

fn default_ipc_opts(state: &AppState) -> crate::models::core::CoreIpcOptions {
    core_config::ipc_options_from_app_config(
        &state.get_app_config().map(|c| c.core).unwrap_or_default(),
    )
}
