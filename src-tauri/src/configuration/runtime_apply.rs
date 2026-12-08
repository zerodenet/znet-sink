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
use crate::kernel::zero::adapter::ZeroAdapter;
use crate::kernel::zero::queries::KernelRuntimeIdentity;
use crate::kernel::KernelAdapter;
use crate::models::core_process::CoreProcessState;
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
    let running = core_process::refresh_status(state)?.state == CoreProcessState::Running;
    let (app, active) = state.snapshot_app_and_active()?;
    let active_id = active.as_ref().map(|c| c.id.clone());

    if !running {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            active_id,
            "kernel is not running",
        ));
    }

    let Some(active_cfg) = active else {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            None,
            "no active proxy config selected",
        ));
    };

    if active_cfg.content.is_none() {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            Some(active_cfg.id.clone()),
            "active proxy config has no content yet",
        ));
    }

    let log_path = core_config::managed_core_log_path().ok();
    let bundle = compose::build_runtime_config(
        &app,
        &active_cfg,
        state.db().data_dir(),
        log_path.as_deref(),
    )?;

    let options = core_config::ipc_options_from_app_config(&app.core);

    // Validate candidate with Zero before disrupting live TUN/capture.
    if let Err(error) = ZeroAdapter::new()
        .validate_config(bundle.kernel_config.clone(), options.clone())
        .await
    {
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

    // Update client core scope and retarget desktop system proxy if enabled.
    let _ = state.record_applied_scope(
        Some(active_cfg.id.clone()),
        &applied.identity.core_instance_id,
        &active_cfg.revision.to_string(),
    );
    let _ = crate::capture::system_proxy::retarget_if_enabled(
        &bundle.system_proxy.host,
        bundle.system_proxy.port,
    );

    if let Some((opts, boundary)) = switch_boundary {
        profile_switch::reconcile(state, opts, boundary).await;
    }

    Ok(ApplyOutcome::succeeded(
        trigger,
        Some(active_cfg.id),
        Some(active_cfg.revision),
        &applied.identity,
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

    ZeroAdapter::new()
        .validate_config(bundle.kernel_config.clone(), options.clone())
        .await?;

    let identity = apply::apply_authorized_for(
        lease,
        znet_client_core::capability::Permission::new("runtime.protected.load", "active-runtime"),
        bundle.kernel_config,
        options,
    )
    .await?;
    Ok(ApplyOutcome::succeeded(
        ApplyTrigger::PluginProtectedLoad,
        None,
        None,
        &identity,
    ))
}
