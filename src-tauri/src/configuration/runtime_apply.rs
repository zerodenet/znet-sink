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
use crate::models::proxy_config::ProfileOperationReceipt as Receipt;
use crate::models::{
    app_config::AppConfig, core::CoreIpcOptions, core_process::CoreProcessState,
    proxy_config::ProxyConfig,
};
use crate::services::{core_config, profile_switch, proxy_config::admission_error};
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

#[cfg(any(test, target_os = "android"))]
pub(crate) fn finish_stop_rejection(
    rejection: AppError,
    reject: impl FnOnce() -> AppResult<()>,
    sync: impl FnOnce() -> AppResult<()>,
    uncertain: impl Fn(AppError) -> AppError,
) -> AppResult<bool> {
    reject().and_then(|()| sync()).map_err(uncertain)?;
    Err(rejection)
}

#[test]
fn desktop_stop_android_rejection_requires_both_finalizers() {
    for original in ["conflict", "config_apply_not_submitted"] {
        for failure in [Some(1), Some(2), None] {
            let calls = std::cell::Cell::new(0);
            let finish = |step| {
                calls.set(calls.get() + 1);
                if failure == Some(step) {
                    return Err(AppError::conflict("proxy_config", "fixture", "conflict"));
                }
                Ok(())
            };
            let result = finish_stop_rejection(
                AppError {
                    code: original,
                    message: String::new(),
                    details: None,
                },
                || finish(1),
                || finish(2),
                |_| AppError {
                    code: "config_apply_uncertain",
                    message: String::new(),
                    details: None,
                },
            );
            assert_eq!(calls.get(), failure.unwrap_or(2));
            let expected = if failure.is_some() {
                "config_apply_uncertain"
            } else {
                original
            };
            assert_eq!(result.unwrap_err().code, expected);
        }
    }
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
    state.runtime_host().configuration_state()
}

/// Publish only a reservation over the old material before an online apply.
/// An interrupted process must never start an unconfirmed candidate. No
/// download or kernel await happens inside a SQLite transaction.
#[cfg(test)]
pub(crate) async fn apply_subscription_refresh(
    state: &AppState,
    snapshot: &ProxyConfig,
    generation: u64,
    guard: Option<&crate::models::proxy_config::ProfileOperationGuard>,
    trigger: Option<ApplyTrigger>,
    transform: impl FnOnce(&mut ProxyConfig) -> AppResult<bool> + Send,
    on_apply: impl FnOnce() + Send,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    apply_refresh_tracked(
        state, snapshot, generation, guard, trigger, None, transform, on_apply,
    )
    .await
}

pub(crate) async fn apply_refresh_tracked(
    state: &AppState,
    snapshot: &ProxyConfig,
    generation: u64,
    guard: Option<&crate::models::proxy_config::ProfileOperationGuard>,
    trigger: Option<ApplyTrigger>,
    operation: Option<&Receipt>,
    transform: impl FnOnce(&mut ProxyConfig) -> AppResult<bool> + Send,
    on_apply: impl FnOnce() + Send,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let id = &snapshot.id;
    if state.get_app_config()?.selection_generation != generation {
        state.sync_memory_from_db()?;
    }
    let app = state.get_app_config()?;
    let conflict = || AppError::conflict("proxy_config", id, "配置已变化，请核对");
    if app.selection_generation != generation {
        return Err(conflict());
    }
    let trigger = trigger.filter(|_| {
        app.active_proxy_config_id.as_ref() == Some(id)
            && !guard.is_some_and(|g| g.recover_empty)
            && snapshot.subscription.is_some()
    });
    let _lock = if trigger.is_some() {
        Some(state.runtime_apply_lock().lock().await)
    } else {
        None
    };
    let app = state.get_app_config()?;
    if app.selection_generation != generation {
        return Err(conflict());
    }
    require_no_pending_activation(&app)?;
    let online = if trigger.is_some() {
        match runtime_state(state).await? {
            CoreProcessState::Starting | CoreProcessState::Failed => return Err(conflict()),
            CoreProcessState::Running => true,
            CoreProcessState::NotStarted | CoreProcessState::Exited => false,
        }
    } else {
        false
    };
    let mut staged = None;
    let saved = state
        .db()
        .update_profile_tx(
            id,
            guard,
            Some(generation),
            crate::services::app_database::ProfileWrite::Refresh(operation),
            |row| {
                if !online {
                    return transform(row);
                }
                let mut candidate = row.clone();
                if !transform(&mut candidate)? {
                    return Ok(false);
                }
                // One revision for the marker and one for its terminal CAS.
                candidate.revision = row.revision.checked_add(2).ok_or_else(conflict)?;
                let marker = crate::models::proxy_config::SubscriptionApplyPending {
                    candidate_revision: candidate.revision,
                    started_at_unix_ms: crate::services::common::now_unix_ms(),
                };
                row.subscription
                    .as_mut()
                    .ok_or_else(conflict)?
                    .pending_apply = Some(marker.clone());
                staged = Some((candidate, marker));
                Ok(true)
            },
        )?
        .ok_or_else(conflict)?;
    let uncertain = |_: AppError| AppError {
        code: "config_apply_uncertain",
        message: "订阅应用结果尚未确认".into(),
        details: None,
    };
    state.sync_memory_from_db().map_err(uncertain)?;
    let Some((candidate, marker)) = staged else {
        return Ok((
            saved,
            trigger
                .map(|t| ApplyOutcome::not_submitted(t, Some(id.clone()), "kernel is not running")),
        ));
    };
    let options = core_config::ipc_options_from_app_config(&app.core);
    on_apply();
    let (mut outcome, _) = submit(
        state,
        trigger.ok_or_else(conflict)?,
        app,
        candidate.clone(),
        options,
        None,
        || Ok(()),
    )
    .await
    .map_err(uncertain)?;
    if !matches!(outcome.status, ApplyStatus::Succeeded | ApplyStatus::Failed) {
        outcome.message = Some("订阅应用结果尚未确认".into());
        return Ok((saved, Some(outcome)));
    }
    let accepted = outcome.status == ApplyStatus::Succeeded;
    let finalized = state
        .commit_profiles(|db| {
            db.finish_refresh_tracked(id, &marker, accepted.then_some(candidate), operation)
        })
        .map_err(|_| AppError {
            code: "config_apply_uncertain",
            message: "运行回执已返回，但订阅保存结果未能确认；不会自动重试".into(),
            details: Some(serde_json::json!({"reason":"subscription_finalize_failed"})),
        })?;
    if !accepted {
        outcome.message = Some("订阅更新未生效，已恢复原内容".into());
    }
    Ok((finalized, Some(outcome)))
}

pub(crate) fn admitted_runtime(state: &AppState) -> AppResult<(AppConfig, Option<ProxyConfig>)> {
    let (app, active) = state.snapshot_app_and_active()?;
    require_no_pending_activation(&app)?;
    if let Some(target) = active.as_ref() {
        crate::services::proxy_config::require_refresh_admitted(target)?;
    }
    state.db().check_runtime_snapshot(&app, active.as_ref())?;
    Ok((app, active))
}

/// Inner helper for callers that already hold `state.runtime_apply_lock()`
/// (e.g., core startup or active-config removal).
pub(crate) async fn apply_active_locked(
    state: &AppState,
    trigger: ApplyTrigger,
) -> AppResult<ApplyOutcome> {
    let (app, active) = admitted_runtime(state)?;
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
    let (app, active) = admitted_runtime(state)?;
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
    remove: Option<(&str, u64)>,
    generation: u64,
    operation: Option<&Receipt>,
) -> AppResult<ApplyOutcome> {
    switch_fenced(
        state,
        target,
        remove,
        generation,
        operation,
        runtime_state(state),
    )
    .await
}

#[cfg(test)]
async fn switch_with_runtime(
    state: &AppState,
    target: ProxyConfig,
    remove: Option<&str>,
    observed: impl std::future::Future<Output = AppResult<CoreProcessState>>,
) -> AppResult<ApplyOutcome> {
    let (app, active) = admitted_runtime(state)?;
    switch_fenced(
        state,
        target,
        remove.zip(active.map(|p| p.revision)),
        app.selection_generation,
        None,
        observed,
    )
    .await
}

async fn switch_fenced(
    state: &AppState,
    target: ProxyConfig,
    remove: Option<(&str, u64)>,
    generation: u64,
    operation: Option<&Receipt>,
    observed: impl std::future::Future<Output = AppResult<CoreProcessState>>,
) -> AppResult<ApplyOutcome> {
    let (app, active) = admitted_runtime(state).map_err(admission_error(operation))?;
    let prior = app.active_proxy_config_id.clone();
    let fence = crate::services::app_database::SelectionFence {
        prior: prior.as_deref(),
        generation,
        prior_revision: active.as_ref().map(|p| p.revision),
    };
    if generation != app.selection_generation
        || remove.is_some_and(|(id, rev)| {
            Some(id) != fence.prior || Some(rev) != fence.prior_revision || id == target.id
        })
    {
        return Err(AppError::conflict(
            "proxy_config",
            "selection",
            "选择或删除范围已变化",
        ));
    }
    let remove = remove.map(|(id, _)| id);
    let id = target.id.clone();
    let revision = target.revision;
    let commit = |marker: Option<&crate::models::app_config::PendingProxyConfigActivation>| {
        state.commit_profiles(|db| {
            db.commit_selection_fenced(fence, &id, revision, remove, marker, operation)
        })
    };
    let preflight = || {
        compose::build_runtime_config(&app, &target, state.db().data_dir(), None)
            .and_then(|bundle| compose::validate_kernel_candidate(&bundle))
            .map_err(|_| AppError {
                code: "invalid_argument",
                message: "所选配置未通过内核校验".into(),
                details: Some(serde_json::json!({"reason":"switch_preflight"})),
            })?;
        crate::services::proxy_config::require_refresh_admitted(&target)
            .map_err(admission_error(operation))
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
            preflight()?;
            state
                .db()
                .begin_selection_fenced(fence, marker.clone())
                .map_err(admission_error(operation))?;
            if let Some(old) = remove {
                state.sync_registry().cancel(old);
            }
            state
                .sync_memory_from_db()
                .map_err(|_| pending_activation_error())?;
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
                Ok((mut outcome, _)) => {
                    if outcome.status == ApplyStatus::Failed {
                        outcome.message = Some("本次未能应用所选配置".into());
                        state
                            .db()
                            .reject_selection(&marker, operation)
                            .and_then(|_| state.sync_memory_from_db())
                            .map_err(|_| pending_activation_error())?;
                    } else if matches!(
                        outcome.status,
                        ApplyStatus::Unknown | ApplyStatus::InProgress
                    ) {
                        outcome.message = Some("配置切换结果尚未确认".into());
                    }
                    Ok(outcome)
                }
                Err(_) => Err(pending_activation_error()),
            }
        }
        // Replacement has not reserved, cancelled the old flight or deleted
        // anything. Standalone activation after an import may already be saved.
        CoreProcessState::Starting if operation.is_some() || remove.is_some() => Err(
            AppError::conflict("proxy_config", "selection", "内核正在启动"),
        ),
        CoreProcessState::Starting => Err(AppError::internal("内核正在启动，请稍后重试")),
        CoreProcessState::Failed => Err(AppError::conflict(
            "proxy_config",
            "selection",
            "内核状态未确认",
        )),
        CoreProcessState::NotStarted | CoreProcessState::Exited => {
            // Validate only the target; an invalid old row must not block recovery.
            preflight()?;
            commit(None)?;
            if let Some(old) = remove {
                state.sync_registry().cancel(old);
            }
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
async fn ledger_switch_loses_admission_after_runtime_read() {
    use crate::models::proxy_config::{
        ProfileOperationKind as Kind, ProfileOperationStatus as Status,
    };
    for observed in [
        CoreProcessState::Running,
        CoreProcessState::NotStarted,
        CoreProcessState::Starting,
    ] {
        let state = AppState::default();
        let db = state.db();
        let mut target = serde_json::from_value(serde_json::json!({
            "id":"next", "name":"next", "createdAtUnixMs":1, "updatedAtUnixMs":1,
            "content":{"outbounds":[{"tag":"direct","protocol":{"type":"direct"}}],
                       "route":{"final":{"type":"direct"}}}
        }))
        .unwrap();
        db.upsert_proxy_config(&mut target, None, false).unwrap();
        state.sync_memory_from_db().unwrap();
        let other = AppState::open_in_dir(db.data_dir()).unwrap();
        let marker = crate::models::app_config::PendingProxyConfigActivation {
            target_id: target.id.clone(),
            target_revision: target.revision,
            started_at_unix_ms: 1,
        };
        let op = db
            .begin_operation(Some(format!("{:032x}", 1)), Kind::Switch)
            .unwrap()
            .unwrap();
        let generation = state.get_app_config().unwrap().selection_generation;
        let result = switch_fenced(&state, target, None, generation, Some(&op), async {
            other.db().begin_selection(None, marker.clone())?;
            Ok(observed)
        })
        .await;
        let err =
            crate::services::proxy_config::finish_operation(&state, Some(&op), result, |r| Some(r))
                .unwrap_err();
        assert_eq!(err.code, "conflict");
        let app = other.db().load_all().unwrap().app_config;
        assert!(app.pending_proxy_config_activation == Some(marker));
        assert_eq!(app.selection_generation, generation);
        assert!(app.active_proxy_config_id.is_none());
        assert_eq!(
            other
                .db()
                .operation_status(&op.operation_id)
                .unwrap()
                .unwrap()
                .status,
            Status::Failed
        );
    }
}

#[cfg(test)]
#[tokio::test]
async fn switch_preflight_is_safe_and_does_not_overwrite_sync_history() {
    let state = AppState::default();
    let mut target = serde_json::from_value(serde_json::json!({
        "id":"next", "name":"private-marker", "createdAtUnixMs":1, "updatedAtUnixMs":1,
        "content":{"outbounds":"private-marker"},
        "subscription":{"url":"https://example.invalid", "lastError":"history"}
    }))
    .unwrap();
    state
        .db()
        .upsert_proxy_config(&mut target, None, false)
        .unwrap();
    state.sync_memory_from_db().unwrap();
    for observed in [CoreProcessState::Running, CoreProcessState::NotStarted] {
        let error = switch_with_runtime(&state, target.clone(), None, async { Ok(observed) })
            .await
            .unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert_eq!(error.details.unwrap()["reason"], "switch_preflight");
        assert!(!error.message.contains("private-marker"));
        let saved = state.db().load_all().unwrap();
        assert!(saved.app_config.pending_proxy_config_activation.is_none());
        assert!(saved.app_config.active_proxy_config_id.is_none());
        assert_eq!(saved.proxy_configs, vec![target.clone()]);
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

/// Explicit user cancellation after a verified stop, never a startup repair.
/// Do not reconnect, switch, delete or infer the outcome of the prior apply.
pub(crate) async fn abandon_stopped(
    state: &AppState,
    input: &crate::models::proxy_config::AbandonStoppedInput,
) -> AppResult<()> {
    #[cfg(target_os = "android")]
    let _lifecycle = crate::mobile_host::android_vpn::lock_vpn_lifecycle().await;
    let _lock = state.runtime_apply_lock().lock().await;
    #[cfg(target_os = "android")]
    {
        if crate::mobile_host::android_vpn::owned_profile_for_policy_select()
            .await?
            .is_some()
        {
            return Err(pending_activation_error());
        }
        state.db().abandon_stopped(input)?;
    }
    #[cfg(not(target_os = "android"))]
    state
        .runtime_host()
        .with_confirmed_stop(|| state.db().abandon_stopped(input))?;
    state
        .sync_memory_from_db()
        .map_err(|_| pending_activation_error())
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
    candidate: ProxyConfig,
    trigger: ApplyTrigger,
) -> AppResult<ApplyOutcome> {
    edit_with_runtime(state, previous, candidate, trigger, runtime_state(state)).await
}

async fn edit_with_runtime(
    state: &AppState,
    previous: &ProxyConfig,
    mut candidate: ProxyConfig,
    trigger: ApplyTrigger,
    observed: impl std::future::Future<Output = AppResult<CoreProcessState>>,
) -> AppResult<ApplyOutcome> {
    let (app, _) = admitted_runtime(state)?;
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
    match observed.await? {
        CoreProcessState::Running => {
            let options = core_config::ipc_options_from_app_config(&app.core);
            submit(state, trigger, app, candidate, options, None, commit)
                .await
                .map(|(outcome, _)| outcome)
        }
        CoreProcessState::Starting => Err(AppError::conflict(
            "proxy_config",
            "selection",
            "内核正在启动",
        )),
        CoreProcessState::Failed => Err(AppError::conflict(
            "proxy_config",
            "selection",
            "内核状态未确认",
        )),
        CoreProcessState::NotStarted | CoreProcessState::Exited => {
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

#[cfg(test)]
#[tokio::test]
async fn starting_rejects_edit_and_replacement_before_writes() {
    let state = AppState::default();
    for id in ["old", "next"] {
        let mut profile = serde_json::from_value(serde_json::json!({
            "id":id, "name":id, "createdAtUnixMs":1, "updatedAtUnixMs":1,
            "content":{"outbounds":[{"tag":"direct","protocol":{"type":"direct"}}],
                       "route":{"final":{"type":"direct"}}}
        }))
        .unwrap();
        state
            .db()
            .upsert_proxy_config(&mut profile, None, id == "old")
            .unwrap();
    }
    state.sync_memory_from_db().unwrap();
    let before = state.db().load_all().unwrap();
    let old = state.get_active_proxy_config().unwrap().unwrap();
    let mut edit = old.clone();
    edit.name = "edited".into();
    let target = state.get_proxy_config("next").unwrap().unwrap();
    let flight = state.sync_registry().try_begin("old").unwrap();
    for (observed, expected) in [
        (Ok(CoreProcessState::Starting), "conflict"),
        (Err(pending_activation_error()), "config_apply_uncertain"),
    ] {
        let edit_result = edit_with_runtime(
            &state,
            &old,
            edit.clone(),
            ApplyTrigger::RouteEdited,
            async { observed.clone() },
        )
        .await;
        let remove_result =
            switch_with_runtime(&state, target.clone(), Some("old"), async { observed }).await;
        let saved = state.db().load_all().unwrap();
        assert!(saved.app_config == before.app_config);
        assert!(saved.proxy_configs == before.proxy_configs);
        assert!(flight.is_valid());
        assert_eq!(edit_result.unwrap_err().code, expected);
        assert_eq!(remove_result.unwrap_err().code, expected);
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
        let saved = commit().and_then(|_| {
            if trigger == ApplyTrigger::SwitchConfig {
                return Ok(());
            }
            state.record_applied_scope(Some(active_cfg.id.clone()))
        });
        if saved.is_err() {
            state.invalidate_observation();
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

    state.invalidate_observation();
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

    // A switch publishes its scope via commit_profiles only after local
    // retargeting succeeds. Keep the durable intent until then. Other edits
    // retain their existing commit-before-retarget semantics.
    let retarget = || {
        crate::capture::system_proxy::retarget_if_enabled_with_bypass(
            &bundle.system_proxy.host,
            bundle.system_proxy.port,
            &bundle.system_proxy.bypass,
        )
    };
    let finalize = if trigger == ApplyTrigger::SwitchConfig {
        let result = retarget();
        if let Some((opts, boundary)) = switch_boundary {
            profile_switch::reconcile(state, opts, boundary).await;
        }
        result.and_then(|_| commit())
    } else {
        commit()
            .and_then(|_| state.record_applied_scope(Some(active_cfg.id.clone())))
            .and_then(|_| retarget())
    };
    if finalize.is_err() {
        return Err(AppError {
            code: "config_apply_uncertain",
            message: "内核已应用配置，但本地状态或系统代理未确认".into(),
            details: None,
        });
    }

    state.bind_observation(
        &active_cfg,
        &applied.core_instance_id,
        None,
        trigger == ApplyTrigger::Startup,
    );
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
    let (app, _) = admitted_runtime(state)?;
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
    state.invalidate_observation();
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
