use tauri::{AppHandle, State};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppConfigPatch};
use crate::models::core_process::CoreProcessState;
use crate::services::kernel_settings::{self, KernelSettingsExportResult};
use crate::services::{app_config, core_process, rule_overlay, system_proxy_guard};
use crate::state::app_state::AppState;

mod effects;
pub(crate) mod tun_settings;

#[tauri::command]
pub async fn app_config_apply_tun(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    tun: crate::models::app_config::AppTunConfigPatch,
) -> AppResult<AppConfig> {
    let _operation = state.proxy_config_operation().lock().await;
    tun_settings::apply(app_handle, state.clone(), tun).await
}

#[tauri::command]
pub fn app_config_get(state: State<'_, AppState>) -> AppResult<AppConfig> {
    app_config::get(state)
}

#[tauri::command]
pub fn app_config_export_kernel_settings(
    state: State<'_, AppState>,
    path: String,
) -> AppResult<KernelSettingsExportResult> {
    let config = app_config::get(state.clone())?;
    kernel_settings::export_to_path(state.capabilities(), &config, path)
}

async fn restart_core_and_restore_tun(
    app_handle: AppHandle,
    state: &AppState,
    tun_desired_override: Option<bool>,
) -> AppResult<()> {
    tauri::async_runtime::spawn_blocking(move || core_process::restart(app_handle).map(|_| ()))
        .await
        .map_err(|error| AppError::internal(format!("core transition task failed: {error}")))??;
    #[cfg(not(target_os = "android"))]
    {
        crate::commands::core_process::restore_app_tun_after_core_transition_with_desired(
            state,
            tun_desired_override,
        )
        .await
    }
    #[cfg(target_os = "android")]
    {
        let _ = (state, tun_desired_override);
        Ok(())
    }
}

#[tauri::command]
pub async fn app_config_import_kernel_settings(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<AppConfig> {
    let _operation = state.proxy_config_operation().lock().await;
    let old_config = app_config::get(state.clone())?;
    let mut new_config =
        kernel_settings::import_from_path(state.capabilities(), &old_config, path)?;
    let active_id = crate::configuration::local_edits::context(state.inner())?.0;
    crate::configuration::local_edits::migrate_legacy(&mut new_config, active_id.as_deref());
    if new_config == old_config {
        return Ok(new_config);
    }
    #[cfg(not(target_os = "android"))]
    crate::configuration::dns_migration::require_legacy_server_preserved(
        state.inner(),
        &old_config,
        &new_config,
    )?;
    rule_overlay::validate_app_config_candidate(state.inner(), &new_config)?;

    let kernel_running =
        core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    if kernel_running && old_config.bypass != new_config.bypass {
        crate::services::bypass::require_core_support(&new_config).await?;
    }
    #[cfg(not(target_os = "android"))]
    let legacy_tun_runtime_enabled = if kernel_running
        && active_id.is_some()
        && (old_config.tun.enabled.is_none() || new_config.tun.enabled.is_none())
    {
        Some(crate::commands::core_process::app_tun_runtime_enabled(state.inner()).await?)
    } else {
        None
    };
    #[cfg(target_os = "android")]
    let legacy_tun_runtime_enabled: Option<bool> = None;
    let managed_proxy_enabled = if cfg!(any(target_os = "android", target_os = "ios")) {
        false // The native mobile host owns no desktop capture effects.
    } else {
        system_proxy_guard::is_enabled_by_guard().unwrap_or(false)
    };
    app_config::replace(state.inner(), new_config.clone())?;

    if kernel_running && active_id.is_some() {
        let imported_tun_override = new_config
            .tun
            .enabled
            .is_none()
            .then_some(legacy_tun_runtime_enabled.unwrap_or(false));
        let transition =
            restart_core_and_restore_tun(app_handle.clone(), state.inner(), imported_tun_override)
                .await;

        if let Err(error) = transition {
            let storage_rollback = app_config::replace(state.inner(), old_config.clone())
                .err()
                .map(|rollback| rollback.message);
            crate::kernel::connection::reset();
            let rollback_tun_override = old_config
                .tun
                .enabled
                .is_none()
                .then_some(legacy_tun_runtime_enabled.unwrap_or(false));
            let mut runtime_rollback = restart_core_and_restore_tun(
                app_handle.clone(),
                state.inner(),
                rollback_tun_override,
            )
            .await
            .err()
            .map(|rollback| rollback.message);
            if managed_proxy_enabled
                && runtime_rollback.is_none()
                && !system_proxy_guard::is_enabled_by_guard().unwrap_or(false)
            {
                if let Err(proxy_error) = restore_proxy_settings(state.inner(), &old_config) {
                    runtime_rollback = Some(format!(
                        "system proxy rollback failed: {}",
                        proxy_error.message
                    ));
                }
            }

            let mut message = format!(
                "failed to apply imported client kernel settings: {}",
                error.message
            );
            if let Some(storage_rollback) = storage_rollback {
                message.push_str(&format!(
                    "; configuration rollback failed: {storage_rollback}"
                ));
            }
            if let Some(runtime_rollback) = runtime_rollback {
                message.push_str(&format!("; runtime rollback failed: {runtime_rollback}"));
            }
            return Err(AppError::internal(message));
        }
    }

    emit_endpoint_change(&app_handle, &old_config, &new_config);
    Ok(new_config)
}

#[tauri::command]
pub async fn app_config_update(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    patch: AppConfigPatch,
) -> AppResult<AppConfig> {
    let _operation = state.proxy_config_operation().lock().await;
    // Snapshot the old config before applying changes.
    let old_config = app_config::get(state.clone())?;

    let (id, source) = crate::configuration::local_edits::context(state.inner())?;
    let new_config = crate::configuration::local_edits::prepare_patch(
        &old_config,
        id.as_deref(),
        &source,
        patch,
    )?;
    apply_candidate(app_handle, state.clone(), old_config, new_config).await
}

pub(crate) async fn apply_candidate(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    old_config: AppConfig,
    new_config: AppConfig,
) -> AppResult<AppConfig> {
    #[cfg(not(target_os = "android"))]
    crate::configuration::dns_migration::require_legacy_server_preserved(
        state.inner(),
        &old_config,
        &new_config,
    )?;
    // Read legacy capture intent before replacing settings or stopping the process.
    let was_running =
        core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    let has_active_profile = crate::configuration::local_edits::context(state.inner())?
        .0
        .is_some();
    if was_running && old_config.bypass != new_config.bypass {
        crate::services::bypass::require_core_support(&new_config).await?;
    }
    let effects = effects::between(&old_config, &new_config);
    let (needs_restart, needs_recompose) = effects.runtime_action(has_active_profile);
    #[cfg(not(target_os = "android"))]
    let legacy_tun = if was_running && needs_restart && old_config.tun.enabled.is_none() {
        Some(crate::commands::core_process::app_tun_runtime_enabled(state.inner()).await?)
    } else {
        None
    };
    #[cfg(target_os = "android")]
    let legacy_tun: Option<bool> = None;
    if was_running && old_config.dns != new_config.dns {
        return Err(AppError::invalid_argument(
            "运行中 DNS 配置必须通过 DNS 应用事务修改，请使用 DNS 设置页的应用操作",
        ));
    }
    if effects.restart || effects.recompose || old_config.dns != new_config.dns {
        rule_overlay::validate_app_config_candidate(state.inner(), &new_config)?;
    }
    app_config::compare_and_replace_local(state.inner(), &old_config, new_config.clone())?;

    // Process transitions run without holding the settings mutex.
    let kernel_running =
        core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    let managed_proxy_enabled = if cfg!(any(target_os = "android", target_os = "ios")) {
        false // The native mobile host owns no desktop capture effects.
    } else {
        system_proxy_guard::is_enabled_by_guard().unwrap_or(false)
    };

    if kernel_running {
        if needs_restart {
            // Drop the stale multiplexed connection so the next request
            // opens a fresh one against the (possibly new) endpoint.
            crate::kernel::connection::reset();

            // auto_start is a next-launch preference, not permission to stop
            // a kernel the user already started manually.
            let tun_override = if has_active_profile {
                legacy_tun
            } else {
                Some(false)
            };
            let transition =
                restart_core_and_restore_tun(app_handle.clone(), state.inner(), tun_override).await;

            if let Err(error) = transition {
                let storage_rollback = app_config::replace(state.inner(), old_config.clone())
                    .err()
                    .map(|rollback| rollback.message);
                crate::kernel::connection::reset();
                let mut runtime_rollback =
                    restart_core_and_restore_tun(app_handle.clone(), state.inner(), legacy_tun)
                        .await
                        .err()
                        .map(|error| error.message);
                if managed_proxy_enabled
                    && runtime_rollback.is_none()
                    && !system_proxy_guard::is_enabled_by_guard().unwrap_or(false)
                {
                    if let Err(proxy_error) = restore_proxy_settings(state.inner(), &old_config) {
                        runtime_rollback = Some(format!(
                            "system proxy rollback failed: {}",
                            proxy_error.message
                        ));
                    }
                }

                let mut message = format!("failed to apply core configuration: {}", error.message);
                if let Some(storage_rollback) = storage_rollback {
                    message.push_str(&format!(
                        "; configuration rollback failed: {storage_rollback}"
                    ));
                }
                if let Some(runtime_rollback) = runtime_rollback {
                    message.push_str(&format!("; runtime rollback failed: {runtime_rollback}"));
                }
                return Err(AppError::internal(message));
            }
        } else if needs_recompose {
            // Endpoint, routing and URLTest preferences change the effective
            // runtime configuration without rewriting subscription sources.
            if let Err(error) =
                rule_overlay::reconcile_current_config_locked(app_handle.clone()).await
            {
                let storage_rollback = app_config::replace(state.inner(), old_config.clone())
                    .err()
                    .map(|rollback| rollback.message);
                let runtime_rollback = if error.is_unavailable()
                    || matches!(error.code, "conflict" | "config_apply_uncertain")
                {
                    Some(
                        "configuration completion is uncertain; no competing apply was submitted"
                            .to_owned(),
                    )
                } else {
                    rule_overlay::reconcile_current_config_locked(app_handle.clone())
                        .await
                        .err()
                        .map(|rollback| rollback.message)
                };

                let mut message = format!(
                    "failed to apply effective client configuration: {}",
                    error.message
                );
                if let Some(storage_rollback) = storage_rollback {
                    message.push_str(&format!(
                        "; configuration rollback failed: {storage_rollback}"
                    ));
                }
                if let Some(runtime_rollback) = runtime_rollback {
                    message.push_str(&format!("; runtime rollback failed: {runtime_rollback}"));
                }
                return Err(AppError::internal(message));
            }
        }
    }

    if managed_proxy_enabled && effects.retarget_proxy {
        if let Err(error) = restore_proxy_settings(state.inner(), &new_config) {
            let mut error = error;
            let storage = app_config::replace(state.inner(), old_config.clone());
            if let Err(rollback) = storage {
                error
                    .message
                    .push_str(&format!("; settings rollback failed: {}", rollback.message));
            } else if kernel_running && (needs_recompose || needs_restart) {
                let rollback = if needs_restart {
                    restart_core_and_restore_tun(app_handle.clone(), state.inner(), legacy_tun)
                        .await
                } else {
                    rule_overlay::reconcile_current_config_locked(app_handle.clone()).await
                };
                if let Err(rollback) = rollback {
                    error
                        .message
                        .push_str(&format!("; runtime rollback failed: {}", rollback.message));
                }
            }
            if let Err(rollback) = restore_proxy_settings(state.inner(), &old_config) {
                error.message.push_str(&format!(
                    "; system proxy rollback failed: {}",
                    rollback.message
                ));
            }
            return Err(error);
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if old_config.ui.tray_rate_enabled != new_config.ui.tray_rate_enabled {
        crate::desktop::tray::set_rate_display_enabled(
            &app_handle,
            new_config.ui.tray_rate_enabled,
        );
    }

    emit_endpoint_change(&app_handle, &old_config, &new_config);
    Ok(new_config)
}

fn emit_endpoint_change(app: &AppHandle, old: &AppConfig, next: &AppConfig) {
    if crate::services::core_config::resolve_socket(&old.core)
        != crate::services::core_config::resolve_socket(&next.core)
    {
        crate::services::network_probe::emit_host_network_changed(app, "core.endpoint_changed");
    }
}

fn restore_proxy_settings(state: &AppState, app: &AppConfig) -> AppResult<()> {
    let (host, port, bypass) = crate::configuration::preferences::proxy_settings_for(state, app)?;
    system_proxy_guard::enable_with_guard_and_bypass(&host, port, &bypass)
}
