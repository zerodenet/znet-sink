use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};

use crate::errors::{AppError, AppResult};
use crate::models::core::CoreIpcOptions;
use crate::models::core_process::CoreProcessState;
use crate::services::core_config;
use crate::services::system_proxy::{self, SystemProxyStatus};
use crate::services::{core_process, local_proxy, network_probe, system_proxy_guard};
use crate::state::app_state::AppState;

const CORE_READY_WAIT_TIMEOUT: Duration = Duration::from_secs(8);
const CORE_READY_WAIT_INTERVAL: Duration = Duration::from_millis(100);

fn default_ipc_opts(state: &AppState) -> CoreIpcOptions {
    core_config::ipc_options_from_app_config(
        &state.get_app_config().map(|c| c.core).unwrap_or_default(),
    )
}

#[tauri::command]
pub async fn system_proxy_enable(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SystemProxyStatus> {
    let _operation = state.proxy_config_operation().lock().await;
    state.runtime_host().revise_proxy_intent();
    let status = crate::services::native_operation::execute_async(
        state.inner(),
        "system.proxy",
        "enable",
        Duration::from_secs(30),
        async {
            crate::capture::connection::ensure_active_proxy_config(state.inner())?;
            ensure_core_ready(app_handle.clone(), state.clone()).await?;
            let (cfg, active) = state.snapshot_app_and_active()?;
            let host = cfg.system_proxy.local_proxy.host.clone();
            let port = cfg.system_proxy.local_proxy.port;
            let bypass =
                crate::services::bypass::system_proxy_bypass_for_profile(&cfg, active.as_ref())?;
            tauri::async_runtime::spawn_blocking(move || {
                local_proxy::wait_until_listening(&host, port)?;
                system_proxy_guard::enable_with_guard_and_bypass(&host, port, &bypass)?;
                system_proxy::status_fresh()
            })
            .await
            .map_err(|e| {
                crate::errors::AppError::internal(format!("system proxy thread panicked: {e}"))
            })?
        },
    )
    .await?;

    network_probe::emit_host_network_changed(&app_handle, "system_proxy.enabled");
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(status)
}

#[tauri::command]
pub async fn system_proxy_disable(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SystemProxyStatus> {
    let _operation = state.proxy_config_operation().lock().await;
    state.runtime_host().revise_proxy_intent();
    let status = crate::services::native_operation::execute_async(
        state.inner(),
        "system.proxy",
        "disable",
        Duration::from_secs(30),
        async {
            tauri::async_runtime::spawn_blocking(|| {
                system_proxy_guard::disable_with_guard()?;
                system_proxy::status_fresh()
            })
            .await
            .map_err(|e| {
                crate::errors::AppError::internal(format!("system proxy thread panicked: {e}"))
            })?
        },
    )
    .await?;

    network_probe::emit_host_network_changed(&app_handle, "system_proxy.disabled");
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(status)
}

#[tauri::command]
pub async fn system_proxy_status() -> AppResult<SystemProxyStatus> {
    tauri::async_runtime::spawn_blocking(system_proxy::status)
        .await
        .map_err(|e| {
            crate::errors::AppError::internal(format!("system proxy thread panicked: {e}"))
        })?
}

#[tauri::command]
pub async fn system_proxy_reset(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SystemProxyStatus> {
    let _operation = state.proxy_config_operation().lock().await;
    state.runtime_host().revise_proxy_intent();
    let status = crate::services::native_operation::execute_async(
        state.inner(),
        "system.proxy",
        "reset",
        Duration::from_secs(30),
        async {
            tauri::async_runtime::spawn_blocking(system_proxy_guard::reset_explicitly)
                .await
                .map_err(|e| AppError::internal(format!("system proxy reset worker: {e}")))?
        },
    )
    .await?;
    network_probe::emit_host_network_changed(&app_handle, "system_proxy.reset");
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(status)
}

async fn ensure_core_ready(app_handle: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let adapter = state.active_kernel()?;
    let opts = default_ipc_opts(state.inner());
    match adapter.readiness_health(opts).await {
        Ok(health) if health.effective_forwarding_ready() != Some(false) => return Ok(()),
        Ok(health) => {
            let detail = if !health.degraded_reasons.is_empty() {
                format!("（{}）", health.degraded_reasons.join(", "))
            } else {
                String::new()
            };
            return Err(AppError::internal(format!(
                "内核控制接口可通信，但当前转发能力未就绪{detail}；请先查看异常原因或重新应用有效配置"
            )));
        }
        Err(ipc_error) => {
            let current = core_process::refresh_status(state.inner())?;
            match current.state {
                CoreProcessState::Running => {
                    return Err(AppError {
                        code: ipc_error.code,
                        message: format!(
                            "内核进程仍在运行，但控制接口暂时无法通信（{}）；未重复启动内核，请稍后重试或重启内核",
                            ipc_error.message
                        ),
                        details: ipc_error.details,
                    });
                }
                CoreProcessState::Starting => {
                    return wait_for_core_ready(app_handle.state::<AppState>().inner()).await;
                }
                _ => {}
            }
        }
    }

    let app_handle_start = app_handle.clone();
    let status = tauri::async_runtime::spawn_blocking(move || {
        let state = app_handle_start.state::<AppState>();
        core_process::start(app_handle_start.clone(), state)
    })
    .await
    .map_err(|error| AppError::internal(format!("core start thread panicked: {error}")))??;

    if status.state != CoreProcessState::Running {
        return Err(AppError::internal(
            "core process did not enter running state",
        ));
    }

    wait_for_core_ready(app_handle.state::<AppState>().inner()).await
}

async fn wait_for_core_ready(state: &AppState) -> AppResult<()> {
    let started = Instant::now();
    let mut last_error = None;
    let mut last_degraded = None;
    let adapter = state.active_kernel()?;

    while started.elapsed() < CORE_READY_WAIT_TIMEOUT {
        let opts = default_ipc_opts(state);
        match adapter.readiness_health(opts).await {
            Ok(health) if health.effective_forwarding_ready() != Some(false) => return Ok(()),
            Ok(health) => {
                last_degraded = Some(health);
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(CORE_READY_WAIT_INTERVAL);
                })
                .await;
            }
            Err(error) => {
                last_error = Some(error);
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(CORE_READY_WAIT_INTERVAL);
                })
                .await;
            }
        }
    }

    if let Some(health) = last_degraded {
        let detail = if !health.degraded_reasons.is_empty() {
            format!("（{}）", health.degraded_reasons.join(", "))
        } else {
            String::new()
        };
        return Err(AppError::internal(format!(
            "内核控制接口可通信，但转发能力未就绪{detail}"
        )));
    }

    Err(last_error.unwrap_or_else(|| AppError::internal("core readiness check timed out")))
}

#[cfg(test)]
mod tests {
    use crate::capture::connection::ensure_active_proxy_config;
    use crate::models::proxy_config::{ProxyConfig, ProxyConfigCapabilities};
    use crate::state::app_state::AppState;
    use serde_json::json;

    #[test]
    fn enabling_system_proxy_requires_active_proxy_config_content() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();

        let error = ensure_active_proxy_config(&state).unwrap_err();

        assert_eq!(error.code, "invalid_argument");
        assert!(error.message.contains("no active proxy config"));
    }

    #[test]
    fn active_proxy_config_content_allows_system_proxy_enable_flow() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let mut config = ProxyConfig {
            id: "active".to_string(),
            name: "Active".to_string(),
            position: 0,
            content: Some(json!({ "outbounds": [], "route": { "final": { "type": "direct" } } })),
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
            capabilities: ProxyConfigCapabilities::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut config, None, true)
            .unwrap();
        state.sync_memory_from_db().unwrap();

        ensure_active_proxy_config(&state).unwrap();
    }
}
