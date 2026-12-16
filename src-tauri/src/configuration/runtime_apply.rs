//! Single unified runtime configuration application coordinator.
//!
//! ALL triggers that push configuration to the running Zero kernel converge here:
//! - Client startup / core start
//! - Active proxy config switch
//! - Subscription update (only when active)
//! - Proxy config / route / DNS edit (only when active)
//! - Remote rule-set update (only when active)
//! - App settings change (system proxy / TUN / client DNS / user endpoints)
//! - Plugin protected runtime load (serialized on the exact same lock)
//!
//! Inactive configuration operations NEVER call this module and NEVER acquire
//! `runtime_apply_lock`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use znet_client_core::capability::Lease;

use crate::configuration::{apply, capture_apply, compose};
use crate::errors::{AppError, AppResult};
use crate::kernel::zero::queries::KernelRuntimeIdentity;
use crate::models::{
    app_config::AppConfig, core::CoreIpcOptions, core_process::CoreProcessState,
    proxy_config::ProxyConfig,
};
use crate::services::{core_config, core_process, profile_switch};
use crate::state::app_state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApplyStatus {
    NotSubmitted,
    InProgress,
    Succeeded,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApplyTrigger {
    Startup,
    SwitchConfig,
    SubscriptionUpdated,
    ConfigEdited,
    RouteEdited,
    RuleSetUpdated,
    AppSettingsChanged,
    PluginProtectedLoad,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOutcome {
    pub status: ApplyStatus,
    pub trigger: ApplyTrigger,
    pub profile_id: Option<String>,
    pub core_instance_id: Option<String>,
    pub config_revision: Option<String>,
    pub message: Option<String>,
}

impl ApplyOutcome {
    pub(crate) fn require_success(&self) -> AppResult<()> {
        if self.status == ApplyStatus::Succeeded {
            return Ok(());
        }
        Err(AppError {
            code: if matches!(self.status, ApplyStatus::Unknown | ApplyStatus::InProgress) {
                "config_apply_uncertain"
            } else {
                "config_apply_failed"
            },
            message: self
                .message
                .clone()
                .unwrap_or_else(|| "内核未确认配置生效".into()),
            details: None,
        })
    }

    pub fn not_submitted(
        trigger: ApplyTrigger,
        profile_id: Option<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            status: ApplyStatus::NotSubmitted,
            trigger,
            profile_id,
            core_instance_id: None,
            config_revision: None,
            message: Some(reason.into()),
        }
    }

    pub fn succeeded(
        trigger: ApplyTrigger,
        profile_id: Option<String>,
        client_config_revision: Option<u64>,
        identity: &KernelRuntimeIdentity,
    ) -> Self {
        Self {
            status: ApplyStatus::Succeeded,
            trigger,
            profile_id,
            core_instance_id: Some(identity.core_instance_id.clone()),
            config_revision: client_config_revision.map(|r| r.to_string()),
            message: None,
        }
    }

    pub fn from_error(trigger: ApplyTrigger, profile_id: Option<String>, error: &AppError) -> Self {
        let status = if error.code == "config_apply_uncertain"
            || error.message.contains("configuration committed;")
        {
            ApplyStatus::Unknown
        } else {
            ApplyStatus::Failed
        };
        Self {
            status,
            trigger,
            profile_id,
            core_instance_id: None,
            config_revision: None,
            message: Some(error.message.clone()),
        }
    }
}

/// Apply the current active `ProxyConfig` (derived with the singleton `AppConfig`)
/// to the running Zero kernel.
///
/// Acquires `state.runtime_apply_lock()` so only one runtime mutation executes
/// at a time while leaving read-only queries and inactive config CRUD unlocked.
pub async fn apply_active(state: &AppState, trigger: ApplyTrigger) -> AppResult<ApplyOutcome> {
    let _guard = state.runtime_apply_lock().lock().await;
    apply_active_locked(state, trigger).await
}

/// Inner helper for callers that already hold `state.runtime_apply_lock()`
/// (e.g., core startup or active-config removal).
pub(crate) async fn apply_active_locked(
    state: &AppState,
    trigger: ApplyTrigger,
) -> AppResult<ApplyOutcome> {
    let (app, active) = state.snapshot_app_and_active()?;
    let Some(target) = active else {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            None,
            "no active proxy config selected",
        ));
    };
    if core_process::refresh_status(state)?.state != CoreProcessState::Running {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            Some(target.id),
            "kernel is not running",
        ));
    }
    let options = core_config::ipc_options_from_app_config(&app.core);
    submit(state, trigger, app, target, options, || Ok(())).await
}

#[cfg(test)]
pub(crate) async fn submit_active_for_test(
    state: &AppState,
    trigger: ApplyTrigger,
) -> AppResult<ApplyOutcome> {
    let (app, active) = state.snapshot_app_and_active()?;
    let Some(target) = active else {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            None,
            "no active proxy config selected",
        ));
    };
    let options = core_config::ipc_options_from_app_config(&app.core);
    submit(state, trigger, app, target, options, || Ok(())).await
}

/// Only the child that passed PID-bound readiness can enter here. The host
/// deliberately does not publish Running until this application succeeds.
pub(crate) async fn apply_ready_child(state: &AppState, options: CoreIpcOptions) -> AppResult<()> {
    let (app, active) = state.snapshot_app_and_active()?;
    capture_apply::invalidate_last_applied(state)?;
    match active {
        Some(target) => submit(
            state,
            ApplyTrigger::Startup,
            app,
            target,
            options,
            || Ok(()),
        )
        .await?
        .require_success(),
        None if app.active_proxy_config_id.is_none() => Ok(()),
        None => Err(AppError::internal("选中的代理配置不存在")),
    }
}

/// Caller holds runtime_apply_lock. Keep the old selection and profile
/// available until the target is confirmed, including on unknown replies.
pub(crate) async fn switch_locked(
    state: &AppState,
    target: ProxyConfig,
    remove: Option<&str>,
) -> AppResult<ApplyOutcome> {
    let app = state.get_app_config()?;
    let prior = app.active_proxy_config_id.clone();
    let id = target.id.clone();
    let revision = target.revision;
    let commit = || {
        state
            .db()
            .commit_selection(prior.as_deref(), &id, revision, remove)?;
        state.sync_memory_from_db()
    };
    match core_process::refresh_status(state)?.state {
        CoreProcessState::Running => {
            let options = core_config::ipc_options_from_app_config(&app.core);
            submit(
                state,
                ApplyTrigger::SwitchConfig,
                app,
                target,
                options,
                commit,
            )
            .await
        }
        CoreProcessState::Starting => Err(AppError::internal("内核正在启动，请稍后重试")),
        _ => {
            commit()?;
            Ok(ApplyOutcome::not_submitted(
                ApplyTrigger::SwitchConfig,
                Some(id),
                "内核未运行，已保存选择",
            ))
        }
    }
}

async fn submit(
    state: &AppState,
    trigger: ApplyTrigger,
    app: AppConfig,
    active_cfg: ProxyConfig,
    options: CoreIpcOptions,
    commit: impl FnOnce() -> AppResult<()>,
) -> AppResult<ApplyOutcome> {
    if active_cfg.content.is_none() {
        return Err(AppError::invalid_argument("选中的代理配置暂无内容"));
    }
    let adapter = state.active_kernel()?;
    let descriptor = adapter.descriptor();
    let log_path = core_config::managed_core_log_path().ok();

    // Non-Zero kernels render, validate, and apply through their own adapter
    // without being forced through Zero's JSON composer or BoundControl IPC.
    if !descriptor.capabilities.raw_ipc {
        let rendered_config = adapter.render_runtime_config(
            &app,
            &active_cfg,
            state.db().data_dir(),
            log_path.as_deref(),
        )?;

        if descriptor.capabilities.config_validate {
            if let Err(error) = adapter
                .validate_config(rendered_config.clone(), options.clone())
                .await
            {
                return Ok(ApplyOutcome::from_error(
                    trigger,
                    Some(active_cfg.id),
                    &error,
                ));
            }
        }

        if !descriptor.capabilities.config_hot_reload {
            let error = AppError::unsupported(format!(
                "当前内核「{}」不支持运行时配置热重载，请重启内核以生效",
                descriptor.display_name
            ));
            return Ok(ApplyOutcome::from_error(
                trigger,
                Some(active_cfg.id),
                &error,
            ));
        }

        let receipt = match adapter.apply_runtime_config(rendered_config, options).await {
            Ok(receipt) => KernelRuntimeIdentity {
                core_instance_id: receipt.core_instance_id,
            },
            Err(error) => {
                return Ok(ApplyOutcome::from_error(
                    trigger,
                    Some(active_cfg.id),
                    &error,
                ));
            }
        };
        let finalize = commit()
            .and_then(|_| {
                state.record_applied_scope(
                    Some(active_cfg.id.clone()),
                    &receipt.core_instance_id,
                    &active_cfg.revision.to_string(),
                )
            })
            .and_then(|_| {
                crate::capture::system_proxy::retarget_if_enabled_with_bypass(
                    &app.system_proxy.local_proxy.host,
                    app.system_proxy.local_proxy.port,
                    &app.system_proxy.bypass_rules,
                )
            });
        if let Err(error) = finalize {
            return Err(AppError {
                code: "config_apply_uncertain",
                message: format!(
                    "内核已应用配置，但本地状态或系统代理未确认：{}",
                    error.message
                ),
                details: None,
            });
        }
        return Ok(ApplyOutcome::succeeded(
            trigger,
            Some(active_cfg.id),
            Some(active_cfg.revision),
            &receipt,
        ));
    }

    let bundle = compose::build_runtime_config(
        &app,
        &active_cfg,
        state.db().data_dir(),
        log_path.as_deref(),
    )?;

    // Validate candidate with the active kernel before disrupting live TUN/capture.
    if descriptor.capabilities.config_validate {
        if let Err(error) = adapter
            .validate_config(bundle.kernel_config.clone(), options.clone())
            .await
        {
            return Ok(ApplyOutcome::from_error(
                trigger,
                Some(active_cfg.id),
                &error,
            ));
        }
    }

    if !descriptor.capabilities.config_hot_reload {
        let error = AppError::unsupported(format!(
            "当前内核「{}」不支持运行时配置热重载，请重启内核以生效",
            descriptor.display_name
        ));
        return Ok(ApplyOutcome::from_error(
            trigger,
            Some(active_cfg.id),
            &error,
        ));
    }

    // Capture existing flow boundary when switching between configs so stale
    // connections from the old profile are closed cleanly after confirmation.
    let switch_boundary = if trigger == ApplyTrigger::SwitchConfig {
        profile_switch::capture(state, &active_cfg.id)
            .await
            .ok()
            .flatten()
    } else {
        None
    };

    let applied = match capture_apply::apply_bundle(
        state,
        &bundle.kernel_config,
        &bundle.tun_params,
        options,
    )
    .await
    {
        Ok(receipt) => receipt,
        Err(error) => {
            return Ok(ApplyOutcome::from_error(
                trigger,
                Some(active_cfg.id),
                &error,
            ));
        }
    };

    // A post-apply local failure is not a kernel rejection. Never replay it.
    let finalize = commit()
        .and_then(|_| {
            state.record_applied_scope(
                Some(active_cfg.id.clone()),
                &applied.core_instance_id,
                &active_cfg.revision.to_string(),
            )
        })
        .and_then(|_| {
            crate::capture::system_proxy::retarget_if_enabled_with_bypass(
                &bundle.system_proxy.host,
                bundle.system_proxy.port,
                &bundle.system_proxy.bypass,
            )
        });
    // Kernel already accepted the switched profile; always close stale prior
    // flows even if post-apply local system-proxy retarget reported an error.
    if let Some((opts, boundary)) = switch_boundary {
        profile_switch::reconcile(state, opts, boundary).await;
    }
    if let Err(error) = finalize {
        return Err(AppError {
            code: "config_apply_uncertain",
            message: format!(
                "内核已应用配置，但本地状态或系统代理未确认：{}",
                error.message
            ),
            details: None,
        });
    }

    Ok(ApplyOutcome::succeeded(
        trigger,
        Some(active_cfg.id),
        Some(active_cfg.revision),
        &applied,
    ))
}

/// Apply a sealed/ephemeral plugin runtime configuration through the exact same
/// `runtime_apply_lock` and pure composition pipeline, preserving plugin
/// capability isolation without persisting the protected material.
pub async fn apply_protected(
    state: &AppState,
    raw_content: &Value,
    lease: &Lease,
) -> AppResult<ApplyOutcome> {
    let _guard = state.runtime_apply_lock().lock().await;
    let app = state.get_app_config()?;
    let log_path = core_config::managed_core_log_path().ok();
    let bundle = compose::build_protected_runtime_config(
        &app,
        raw_content,
        state.db().data_dir(),
        log_path.as_deref(),
    )?;
    let options = core_config::ipc_options_from_app_config(&app.core);

    let adapter = state.active_kernel()?;
    let descriptor = adapter.descriptor();
    if !descriptor.capabilities.raw_ipc {
        return Err(AppError::unsupported(format!(
            "当前内核「{}」不支持受保护运行态加载",
            descriptor.display_name
        )));
    }

    adapter
        .validate_config(bundle.kernel_config.clone(), options.clone())
        .await?;

    let result = apply::apply_authorized_for(
        lease,
        znet_client_core::capability::Permission::new("runtime.protected.load", "active-runtime"),
        bundle.kernel_config,
        options,
    )
    .await;
    match result {
        Ok(identity) => {
            // Protected material is ephemeral and never retained in `last_applied`;
            // invalidate only after the kernel actually accepted the replacement.
            let _ = capture_apply::invalidate_last_applied(state);
            Ok(ApplyOutcome::succeeded(
                ApplyTrigger::PluginProtectedLoad,
                None,
                None,
                &identity,
            ))
        }
        Err(error) => {
            if capture_apply::is_uncertain_error(&error) {
                let _ = capture_apply::invalidate_last_applied(state);
            }
            Err(error)
        }
    }
}
