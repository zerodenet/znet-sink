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
    pub(crate) fn require_committed_edit(&self) -> AppResult<()> {
        if self.status == ApplyStatus::NotSubmitted {
            Ok(())
        } else {
            self.require_success()
        }
    }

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
        let status = if !capture_apply::is_proven_unapplied(error)
            && (error.is_unavailable()
                || matches!(error.code, "config_apply_uncertain" | "invalid_response")
                || error.message.contains("configuration committed;"))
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

async fn runtime_state(state: &AppState) -> AppResult<CoreProcessState> {
    #[cfg(target_os = "android")]
    {
        let _ = state;
        return Ok(
            match crate::mobile_host::android_vpn::owned_profile_for_policy_select().await? {
                Some(_) => CoreProcessState::Running,
                None => CoreProcessState::NotStarted,
            },
        );
    }
    #[cfg(not(target_os = "android"))]
    Ok(core_process::refresh_status(state)?.state)
}

/// A refresh publishes material separately from runtime. Resolve the target
/// and reload preference again under the runtime lock; do not apply whatever
/// happens to be selected after a fetch or use a superseded revision.
pub(crate) async fn apply_subscription_refresh(
    state: &AppState,
    previous: &ProxyConfig,
    committed: &ProxyConfig,
    trigger: ApplyTrigger,
    on_apply: impl FnOnce() + Send,
) -> AppResult<Option<ApplyOutcome>> {
    let _guard = state.runtime_apply_lock().lock().await;
    let (app, active) = state.snapshot_app_and_active()?;
    require_no_pending_activation(&app)?;
    let Some(target) = active.filter(|target| {
        target.id == committed.id
            && target.revision == committed.revision
            && target
                .subscription
                .as_ref()
                .is_some_and(|sub| sub.reload_after_update)
    }) else {
        return Ok(None);
    };
    if runtime_state(state).await? != CoreProcessState::Running {
        return Ok(Some(ApplyOutcome::not_submitted(
            trigger,
            Some(target.id),
            "kernel is not running",
        )));
    }
    let options = core_config::ipc_options_from_app_config(&app.core);
    let marker = crate::models::proxy_config::SubscriptionApplyPending {
        candidate_revision: target.revision,
        started_at_unix_ms: crate::services::common::now_unix_ms(),
    };
    let marked = state
        .db()
        .update_proxy_config_tx(&target.id, |current| {
            if current.revision != target.revision {
                return Ok(false);
            }
            let Some(subscription) = current.subscription.as_mut() else {
                return Ok(false);
            };
            if subscription.pending_apply.is_some() {
                return Ok(false);
            }
            subscription.pending_apply = Some(marker.clone());
            Ok(true)
        })?
        .ok_or_else(|| {
            AppError::conflict("proxy_config", &target.id, "订阅已变化，未提交运行更新")
        })?;
    state.sync_memory_from_db()?;
    on_apply();
    let marked_revision = marked.revision;
    let (mut outcome, _) = submit(state, trigger, app, marked, options, None, || Ok(())).await?;
    if matches!(outcome.status, ApplyStatus::Succeeded | ApplyStatus::Failed) {
        let finalized = state.db().update_proxy_config_tx(&target.id, |current| {
            if current.revision != marked_revision
                || current
                    .subscription
                    .as_ref()
                    .and_then(|s| s.pending_apply.as_ref())
                    != Some(&marker)
            {
                return Ok(false);
            }
            if outcome.status == ApplyStatus::Failed {
                current.content = previous.content.clone();
                current.rule_sets = previous.rule_sets.clone();
                current.capabilities = previous.capabilities.clone();
                current.subscription = previous.subscription.clone();
                if let Some(subscription) = current.subscription.as_mut() {
                    subscription.last_error = outcome.message.clone();
                }
            } else if let Some(subscription) = current.subscription.as_mut() {
                subscription.pending_apply = None;
            }
            Ok(true)
        });
        let Ok(Some(finalized)) = finalized.and_then(|saved| {
            state.sync_memory_from_db()?;
            Ok(saved)
        }) else {
            return Err(AppError {
                code: "config_apply_uncertain",
                message: "运行回执已返回，但订阅保存结果未能确认；不会自动重试".into(),
                details: None,
            });
        };
        if outcome.status == ApplyStatus::Succeeded {
            outcome.config_revision = Some(finalized.revision.to_string());
        }
    }
    Ok(Some(outcome))
}

/// Inner helper for callers that already hold `state.runtime_apply_lock()`
/// (e.g., core startup or active-config removal).
pub(crate) async fn apply_active_locked(
    state: &AppState,
    trigger: ApplyTrigger,
) -> AppResult<ApplyOutcome> {
    let (app, active) = state.snapshot_app_and_active()?;
    require_no_pending_activation(&app)?;
    let Some(target) = active else {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            None,
            "no active proxy config selected",
        ));
    };
    if runtime_state(state).await? != CoreProcessState::Running {
        return Ok(ApplyOutcome::not_submitted(
            trigger,
            Some(target.id),
            "kernel is not running",
        ));
    }
    let options = core_config::ipc_options_from_app_config(&app.core);
    submit(state, trigger, app, target, options, None, || Ok(()))
        .await
        .map(|(outcome, _)| outcome)
}

pub(crate) struct ReadyChildApplyReceipt {
    pub(crate) kernel_config: Value,
    pub(crate) core_instance_id: String,
}

/// Only the child that passed PID-bound readiness can enter here. The host
/// does not publish Running or its managed listener until application is confirmed.
pub(crate) async fn apply_ready_child(
    state: &AppState,
    options: CoreIpcOptions,
    expected_core_instance_id: Option<&str>,
) -> AppResult<Option<ReadyChildApplyReceipt>> {
    let (app, active) = state.snapshot_app_and_active()?;
    require_no_pending_activation(&app)?;
    *crate::services::common::lock(&state.last_applied, "last_applied")? = None;
    match active {
        Some(target) => {
            let (outcome, receipt) = submit(
                state,
                ApplyTrigger::Startup,
                app,
                target,
                options,
                expected_core_instance_id,
                || Ok(()),
            )
            .await?;
            outcome.require_success()?;
            Ok(Some(receipt.ok_or_else(|| {
                AppError::internal("startup apply receipt missing")
            })?))
        }
        None if app.active_proxy_config_id.is_none() => Ok(None),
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
    switch_with_runtime(state, target, remove, runtime_state(state)).await
}

async fn switch_with_runtime(
    state: &AppState,
    target: ProxyConfig,
    remove: Option<&str>,
    observed: impl std::future::Future<Output = AppResult<CoreProcessState>>,
) -> AppResult<ApplyOutcome> {
    let app = state.get_app_config()?;
    require_no_pending_activation(&app)?;
    crate::services::proxy_config::require_refresh_admitted(&target)?;
    let prior = app.active_proxy_config_id.clone();
    let id = target.id.clone();
    let revision = target.revision;
    let commit = |marker: Option<&crate::models::app_config::PendingProxyConfigActivation>| {
        state
            .db()
            .commit_selection(prior.as_deref(), &id, revision, remove, marker)?;
        state.sync_memory_from_db()
    };
    match observed.await? {
        CoreProcessState::Running => {
            let marker = crate::models::app_config::PendingProxyConfigActivation {
                target_id: id.clone(),
                target_revision: revision,
                started_at_unix_ms: crate::services::common::now_unix_ms(),
            };
            // Validate locally before opening a durable intent. A failed preflight
            // cannot claim that any apply was submitted.
            let bundle = compose::build_runtime_config(&app, &target, state.db().data_dir(), None)?;
            compose::validate_kernel_candidate(&bundle)?;
            state
                .db()
                .compare_exchange_pending_activation(None, Some(marker.clone()))?;
            state.sync_memory_from_db()?;
            let options = core_config::ipc_options_from_app_config(&app.core);
            let outcome = submit(
                state,
                ApplyTrigger::SwitchConfig,
                app,
                target,
                options,
                None,
                || commit(Some(&marker)),
            )
            .await;
            match outcome {
                Ok((outcome, _)) => {
                    if outcome.status == ApplyStatus::Failed {
                        state
                            .db()
                            .compare_exchange_pending_activation(Some(&marker), None)?;
                        state.sync_memory_from_db()?;
                    }
                    Ok(outcome)
                }
                Err(_) => Err(pending_activation_error()),
            }
        }
        CoreProcessState::Starting => Err(AppError::internal("内核正在启动，请稍后重试")),
        _ => {
            // Validate only the target; an invalid old row must not block recovery.
            let bundle = compose::build_runtime_config(&app, &target, state.db().data_dir(), None)?;
            compose::validate_kernel_candidate(&bundle)?;
            commit(None)?;
            Ok(ApplyOutcome::not_submitted(
                ApplyTrigger::SwitchConfig,
                Some(id),
                "内核未运行，已保存选择",
            ))
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn replacement_delete_requires_confirmed_android_idle() {
    use crate::mobile_host::android_vpn::owned_profile_from_snapshot;
    use serde_json::json;
    let state = AppState::default();
    for id in ["old", "next"] {
        let mut profile = serde_json::from_value(json!({
            "id":id, "name":id, "createdAtUnixMs":1, "updatedAtUnixMs":1,
            "content":{"outbounds":[{"tag":"direct", "protocol":{"type":"direct"}}],
                       "route":{"final":{"type":"direct"}}}
        }))
        .unwrap();
        state
            .db()
            .upsert_proxy_config(&mut profile, None, id == "old")
            .unwrap();
    }
    state.sync_memory_from_db().unwrap();
    for (snapshot, allowed) in [
        (json!({"phase":"failed"}), false),
        (json!({"phase":"stopped","externalTunAttached":true}), false),
        (json!({"phase":"stopped"}), true),
    ] {
        let target = state.get_proxy_config("next").unwrap().unwrap();
        let observed = async {
            let native = serde_json::from_value(snapshot).unwrap();
            assert!(owned_profile_from_snapshot(native)?.is_none());
            Ok(CoreProcessState::NotStarted)
        };
        let result = switch_with_runtime(&state, target, Some("old"), observed).await;
        assert_eq!(result.is_ok(), allowed);
        let saved = state.db().load_all().unwrap();
        let selected = if allowed { "next" } else { "old" };
        assert_eq!(
            saved.app_config.active_proxy_config_id.as_deref(),
            Some(selected)
        );
        assert_eq!(
            saved.proxy_configs.iter().any(|row| row.id == "old"),
            !allowed
        );
        assert_eq!(
            state.get_active_proxy_config().unwrap().unwrap().id,
            selected
        );
    }
}

fn pending_activation_error() -> AppError {
    AppError {
        code: "config_apply_uncertain",
        message: "上一次配置切换尚未确认。仅刷新核对，不会重放切换或删除操作。".into(),
        details: None,
    }
}

pub(crate) fn require_no_pending_activation(app: &AppConfig) -> AppResult<()> {
    if app.pending_proxy_config_activation.is_some() {
        return Err(pending_activation_error());
    }
    Ok(())
}

pub(crate) async fn apply_profile_edit_locked(
    state: &AppState,
    previous: &ProxyConfig,
    mut candidate: ProxyConfig,
    trigger: ApplyTrigger,
) -> AppResult<ApplyOutcome> {
    let app = state.get_app_config()?;
    require_no_pending_activation(&app)?;
    if app.active_proxy_config_id.as_deref() != Some(candidate.id.as_str())
        || previous.id != candidate.id
    {
        return Err(AppError::conflict(
            "proxy_config",
            &candidate.id,
            "当前配置已改变",
        ));
    }
    let revision = previous.revision;
    candidate.revision = revision.saturating_add(1);
    candidate.updated_at_unix_ms = crate::services::common::now_unix_ms();
    let mut saved = candidate.clone();
    let mut commit = || {
        state
            .db()
            .upsert_proxy_config(&mut saved, Some(revision), false)?;
        state.sync_memory_from_db()
    };
    match runtime_state(state).await? {
        CoreProcessState::Running => {
            let options = core_config::ipc_options_from_app_config(&app.core);
            submit(state, trigger, app, candidate, options, None, commit)
                .await
                .map(|(outcome, _)| outcome)
        }
        CoreProcessState::Starting => Err(AppError::internal("内核正在启动，请稍后重试")),
        _ => {
            let bundle =
                compose::build_runtime_config(&app, &candidate, state.db().data_dir(), None)?;
            compose::validate_kernel_candidate(&bundle)?;
            commit()?;
            Ok(ApplyOutcome::not_submitted(
                trigger,
                Some(candidate.id),
                "内核未运行，修改已保存",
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
    expected_core_instance_id: Option<&str>,
    commit: impl FnOnce() -> AppResult<()>,
) -> AppResult<(ApplyOutcome, Option<ReadyChildApplyReceipt>)> {
    #[cfg(target_os = "android")]
    if trigger != ApplyTrigger::Startup {
        let result =
            crate::mobile_host::android_vpn::apply_profile_if_running(state, &active_cfg).await;
        let identity = match result {
            Ok(Some(identity)) => identity,
            Ok(None) => {
                return Ok((
                    ApplyOutcome::from_error(
                        trigger,
                        Some(active_cfg.id),
                        &AppError::conflict(
                            "android_vpn",
                            "capture",
                            "Android 内核已停止，未提交配置",
                        ),
                    ),
                    None,
                ))
            }
            Err(error) => {
                return Ok((
                    ApplyOutcome::from_error(trigger, Some(active_cfg.id), &error),
                    None,
                ))
            }
        };
        if commit()
            .and_then(|_| {
                state.record_applied_scope(
                    Some(active_cfg.id.clone()),
                    &identity.core_instance_id,
                    &active_cfg.revision.to_string(),
                )
            })
            .is_err()
        {
            return Err(AppError {
                code: "config_apply_uncertain",
                message: "Android 已确认运行配置，但本地保存结果未确认".into(),
                details: None,
            });
        }
        return Ok((
            ApplyOutcome::succeeded(
                trigger,
                Some(active_cfg.id),
                Some(active_cfg.revision),
                &identity,
            ),
            None,
        ));
    }
    if active_cfg.content.is_none() {
        return Err(AppError::invalid_argument("选中的代理配置暂无内容"));
    }
    let log_path = core_config::managed_core_log_path().ok();
    let bundle = compose::build_runtime_config(
        &app,
        &active_cfg,
        state.db().data_dir(),
        log_path.as_deref(),
    )?;

    // Validate candidate with Zero before disrupting live TUN/capture.
    if let Err(error) = ZeroAdapter::new()
        .validate_config(bundle.kernel_config.clone(), options.clone())
        .await
    {
        // Even a lost validation reply precedes dispatch of the mutating apply.
        let error = capture_apply::pre_side_effect(error);
        return Ok((
            ApplyOutcome::from_error(trigger, Some(active_cfg.id), &error),
            None,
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
        expected_core_instance_id,
    )
    .await
    {
        Ok(receipt) => receipt,
        Err(error) => {
            return Ok((
                ApplyOutcome::from_error(trigger, Some(active_cfg.id), &error),
                None,
            ));
        }
    };

    if expected_core_instance_id.is_some_and(|expected| expected != applied.core_instance_id) {
        return Err(AppError::internal(
            "core IPC instance changed between readiness check and initial config apply",
        ));
    }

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

    let outcome = ApplyOutcome::succeeded(
        trigger,
        Some(active_cfg.id),
        Some(active_cfg.revision),
        &applied,
    );
    let receipt = (trigger == ApplyTrigger::Startup).then_some(ReadyChildApplyReceipt {
        kernel_config: bundle.kernel_config,
        core_instance_id: applied.core_instance_id,
    });
    Ok((outcome, receipt))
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

    let endpoint = crate::kernel::protocol::endpoint_from_options(Some(&options))?;
    let _config_apply = state.runtime_host().lock_config_apply().await;
    let suspended = state.runtime_host().suspend_managed_http_proxy_if_changing(
        Some(endpoint.path.as_str()),
        &bundle.kernel_config,
    );
    *crate::services::common::lock(&state.last_applied, "last_applied")? = None;
    let identity = match apply::apply_authorized_for(
        lease,
        znet_client_core::capability::Permission::new("runtime.protected.load", "active-runtime"),
        bundle.kernel_config.clone(),
        options,
    )
    .await
    {
        Ok(identity) => identity,
        Err(error) => {
            state
                .runtime_host()
                .restore_suspended_managed_http_proxy(suspended, &error);
            return Err(error);
        }
    };
    state.runtime_host().update_managed_http_proxy_for_endpoint(
        &endpoint.path,
        Some(&identity.core_instance_id),
        None,
        &bundle.kernel_config,
    );
    Ok(ApplyOutcome::succeeded(
        ApplyTrigger::PluginProtectedLoad,
        None,
        None,
        &identity,
    ))
}
