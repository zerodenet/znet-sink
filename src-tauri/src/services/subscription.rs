use crate::models::logs::{HostDiagnosticEvent as HostEvent, RuleDependencyEvent, ScheduleEvent};
use std::{collections::HashMap, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};

use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};
use crate::models::logs::LogLevel;
use crate::models::proxy_config::{ProxyConfigProfile, ProxyConfigUpsert};
use crate::models::subscription::{
    ManagedSubscriptionApply, ManagedSubscriptionMetadataUpdate, ManagedSubscriptionSource,
    ManagedSubscriptionUsage, SubscriptionProfile, SubscriptionRemovalOutcome,
    SubscriptionRemovalPreview, SubscriptionRemovalTarget, SubscriptionUpsert, SyncMetadata,
};
use crate::services::common::{
    begin_in_flight, generated_store_id, is_in_flight, lock, normalize_optional,
    normalize_required, now_unix_ms,
};
use crate::services::{domain_store, logs, proxy_config, rule_set};
use crate::state::app_state::AppState;
use sha2::{Digest, Sha256};

#[path = "subscription/conditional_sync.rs"]
mod conditional_sync;
pub use conditional_sync::{reset_conditional_cache, ConditionalCacheReset};
#[path = "subscription/plugin_cleanup.rs"]
#[cfg(test)]
mod plugin_cleanup;

#[path = "subscription/sync_complete.rs"]
mod sync_complete;
pub use sync_complete::complete_managed_sync_authorized;
pub(crate) use sync_complete::complete_managed_sync_authorized_state;
#[cfg(test)]
pub(crate) use sync_complete::complete_managed_sync_in_acceptance_store;

/// Default auto-sync check cadence for the background scheduler.
const AUTO_SYNC_TICK_SECONDS: u64 = 60;
/// Grace delay before the first auto-sync pass so the kernel and
/// networking stack have time to come up on startup.
const AUTO_SYNC_WARMUP_SECONDS: u64 = 15;
/// Number of exponential-backoff retries after the initial scheduled
/// attempt. A failed cycle therefore performs at most four requests.
const AUTO_SYNC_MAX_RETRIES: u32 = 3;
const AUTO_SYNC_RETRY_BASE_SECONDS: u64 = 60;
const AUTO_SYNC_RETRY_MAX_SECONDS: u64 = 15 * 60;

const DEFAULT_USER_AGENT: &str = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));
const DEFAULT_CLASH_USER_AGENT: &str = "Clash.Meta";

/// How often (in seconds) an auto-sync interval may be configured at
/// minimum. Prevents accidentally hammering a provider.
const MIN_AUTO_SYNC_INTERVAL_SECS: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct AutoSyncRetryState {
    /// Failed attempts in the current cycle, including the initial attempt.
    failed_attempts: u32,
    next_attempt_at_unix_ms: u64,
    /// A successful manual sync changes this value and invalidates the
    /// scheduler's in-memory retry state on the next pass.
    cycle_last_sync_at_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AutoSyncAttemptKind {
    Initial,
    Retry { number: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DueSubscription {
    id: String,
    name: String,
    interval_secs: u64,
    last_sync_at_unix_ms: Option<u64>,
    kind: AutoSyncAttemptKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AutoSyncFailureDisposition {
    RetryScheduled {
        retry_number: u32,
        delay_secs: u64,
        next_attempt_at_unix_ms: u64,
    },
    RetryLimitReached {
        cooldown_secs: u64,
        next_cycle_at_unix_ms: u64,
    },
}

pub fn list(state: State<'_, AppState>) -> AppResult<Vec<SubscriptionProfile>> {
    Ok(lock(state.subscriptions(), "subscription")?.clone())
}

pub fn get(state: State<'_, AppState>, id: String) -> AppResult<SubscriptionProfile> {
    let id = normalize_required(id, "id")?;
    lock(state.subscriptions(), "subscription")?
        .iter()
        .find(|profile| profile.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("subscription", id))
}

pub fn upsert(
    state: State<'_, AppState>,
    input: SubscriptionUpsert,
) -> AppResult<SubscriptionProfile> {
    let name = normalize_required(input.name, "name")?;
    let url = normalize_required(input.url, "url")?;
    validate_http_url(&url)?;

    let id = normalize_optional(input.id).unwrap_or_else(|| generated_store_id("subscription"));
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", &id)?;
    let kernel = normalize_optional(input.kernel).unwrap_or_else(|| "zero".to_string());
    let format = normalize_optional(input.format).unwrap_or_else(|| "auto".to_string());
    let update_interval_secs = validate_update_interval(input.update_interval_secs)?;
    let user_agent = normalize_optional(input.user_agent);
    let target_proxy_config_id = normalize_optional(input.target_proxy_config_id);

    let mut subscriptions = lock(state.subscriptions(), "subscription")?;
    let mut next = subscriptions.clone();
    let profile = match next.iter_mut().find(|item| item.id == id) {
        Some(existing) => {
            if existing.managed_source.is_some() {
                return Err(AppError::conflict(
                    "subscription",
                    id,
                    "managed subscription settings are owned by its plugin source",
                ));
            }
            // Preserve sync-derived state across edits; only the
            // user-editable fields are overwritten.
            existing.name = name;
            existing.url = url;
            existing.kernel = kernel;
            existing.format = format;
            existing.update_interval_secs = update_interval_secs;
            existing.user_agent = user_agent;
            existing.target_proxy_config_id = target_proxy_config_id;
            existing.enabled = input.enabled.unwrap_or(existing.enabled);
            existing.updated_at_unix_ms = now_unix_ms();
            existing.clone()
        }
        None => {
            let profile = SubscriptionProfile {
                id: id.clone(),
                name,
                url,
                enabled: input.enabled.unwrap_or(true),
                kernel,
                format,
                target_proxy_config_id,
                managed_source: None,
                policy_selections: Default::default(),
                update_interval_secs,
                user_agent,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
                updated_at_unix_ms: now_unix_ms(),
                last_sync_at_unix_ms: None,
                last_error: None,
            };
            next.push(profile.clone());
            profile
        }
    };
    domain_store::save_subscriptions(&next)?;
    *subscriptions = next;

    Ok(profile)
}

pub async fn sync(app_handle: AppHandle, id: String) -> AppResult<SubscriptionProfile> {
    let id = normalize_required(id, "id")?;
    let state = app_handle.state::<AppState>();
    sync_by_id(&app_handle, state.inner(), &id, false).await
}

/// Sync every enabled subscription sequentially. Returns the number
/// that succeeded. Used by the UI's "sync all" action and by the
/// background auto-sync scheduler.
pub async fn sync_all(app_handle: AppHandle) -> AppResult<SyncAllOutcome> {
    let state = app_handle.state::<AppState>();
    sync_all_with_state(&app_handle, state.inner()).await
}

pub fn removal_preview(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<SubscriptionRemovalPreview> {
    let id = normalize_required(id, "id")?;
    let subscriptions = lock(state.subscriptions(), "subscription")?.clone();
    let subscription = subscriptions
        .iter()
        .find(|profile| profile.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("subscription", id.clone()))?;
    let target_proxy_config =
        if let Some(target_id) = subscription.target_proxy_config_id.as_deref() {
            lock(state.proxy_configs(), "proxy_config")?
                .iter()
                .find(|profile| profile.id == target_id)
                .map(|profile| SubscriptionRemovalTarget {
                    id: profile.id.clone(),
                    name: profile.name.clone(),
                    active: profile.active,
                    shared_by_subscription_count: shared_target_count(
                        &subscriptions,
                        &subscription.id,
                        target_id,
                    ),
                })
        } else {
            None
        };
    Ok(SubscriptionRemovalPreview {
        subscription_id: subscription.id.clone(),
        target_proxy_config,
        managed_rule_set_count: rule_set::managed_subscription_rule_set_count(
            state.inner(),
            &subscription.id,
        )?,
    })
}

pub async fn remove(
    app_handle: AppHandle,
    id: String,
    remove_associated_config: bool,
) -> AppResult<SubscriptionRemovalOutcome> {
    remove_authorized(app_handle, id, remove_associated_config, None, || Ok(())).await
}

pub(crate) async fn remove_pending_source(
    state: &AppState,
    id: String,
) -> AppResult<SubscriptionRemovalOutcome> {
    let id = normalize_required(id, "id")?;
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", &id)?;
    let _operation = state.proxy_config_operation().lock().await;
    let subscription = lock(state.subscriptions(), "subscription")?
        .iter()
        .find(|source| source.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("subscription", id.clone()))?;
    if subscription.managed_source.is_some() {
        return Err(AppError::conflict(
            "subscription",
            &id,
            "托管订阅需从所属插件删除",
        ));
    }
    if crate::services::ordinary_subscription_recovery::has_pending(state, &id)? {
        return Err(AppError::conflict(
            "subscription",
            &id,
            "订阅更新结果未确认，请先检查更新状态",
        ));
    }
    if let Some(target_id) = subscription.target_proxy_config_id.as_deref() {
        if lock(state.proxy_configs(), "proxy_config")?
            .iter()
            .any(|profile| profile.id == target_id)
        {
            return Err(AppError::conflict(
                "subscription",
                &id,
                "订阅已生成配置，请从配置卡片重新打开删除",
            ));
        }
    }
    remove_record(state, &id)?;
    Ok(SubscriptionRemovalOutcome {
        removed_proxy_config: false,
        removed_managed_rule_set_count: 0,
    })
}

pub async fn remove_managed_authorized<F>(
    app_handle: AppHandle,
    id: String,
    remove_associated_config: bool,
    plugin_id: String,
    authorize: F,
) -> AppResult<SubscriptionRemovalOutcome>
where
    F: Fn() -> AppResult<()> + Send + Sync,
{
    remove_authorized(
        app_handle,
        id,
        remove_associated_config,
        Some(plugin_id),
        authorize,
    )
    .await
}

/// OS workers share the same domain owner as the UI but have no Activity.
/// Local inactive resources can be removed under the same namespace rules;
/// deleting an active managed configuration still requires foreground runtime
/// coordination and is rejected before mutating any relationship.
pub(crate) async fn remove_managed_authorized_state<F>(
    state: &AppState,
    app_handle: Option<AppHandle>,
    id: String,
    remove_associated_config: bool,
    plugin_id: String,
    authorize: F,
) -> AppResult<SubscriptionRemovalOutcome>
where
    F: Fn() -> AppResult<()> + Send + Sync,
{
    if let Some(app) = app_handle {
        return remove_managed_authorized(app, id, remove_associated_config, plugin_id, authorize)
            .await;
    }
    let id = normalize_required(id, "id")?;
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", &id)?;
    let _operation = state.proxy_config_operation().lock().await;
    authorize()?;
    let previous_profiles = lock(state.proxy_configs(), "proxy_config")?.clone();
    let previous_subscriptions = lock(state.subscriptions(), "subscription")?.clone();
    let app = lock(state.app_config(), "app_config")?.clone();
    let subscription = previous_subscriptions
        .iter()
        .find(|profile| profile.id == id)
        .ok_or_else(|| AppError::not_found("subscription", id.clone()))?;
    ensure_managed_subscription_owner(state, subscription, &plugin_id)?;
    let mut removed_proxy_config = false;
    let mut next_profiles = previous_profiles.clone();
    if remove_associated_config {
        if let Some(target_id) = subscription.target_proxy_config_id.as_deref() {
            let shared_count = shared_target_count(&previous_subscriptions, &id, target_id);
            if shared_count > 0 {
                return Err(AppError::invalid_argument(format!(
                    "associated proxy config is still used by {shared_count} other subscription(s)"
                )));
            }
            if let Some(target) = previous_profiles
                .iter()
                .find(|profile| profile.id == target_id)
            {
                if target.active {
                    return Err(AppError::invalid_argument(
                        "后台不能删除使用中的托管配置；请返回前台预览替代或停止并核对运行状态",
                    ));
                }
                next_profiles.retain(|profile| profile.id != target_id);
                removed_proxy_config = true;
            }
        }
    }
    let next_subscriptions = previous_subscriptions
        .iter()
        .filter(|profile| profile.id != id)
        .cloned()
        .collect();
    authorize()?;
    crate::configuration::persistence::commit_checked_authorized(
        state,
        &previous_profiles,
        &previous_subscriptions,
        &app,
        next_profiles,
        next_subscriptions,
        !removed_proxy_config,
        None,
        None,
        None,
        &authorize,
    )?;
    // This is a separate persisted resource domain. A failure remains visible
    // to the original attempt rather than falsely reporting all cleanup done.
    let removed_managed_rule_set_count = if remove_associated_config {
        authorize()?;
        rule_set::remove_managed_subscription_rule_sets_authorized(state, &id, &authorize)?
    } else {
        0
    };
    Ok(SubscriptionRemovalOutcome {
        removed_proxy_config,
        removed_managed_rule_set_count,
    })
}

async fn remove_authorized<F>(
    app_handle: AppHandle,
    id: String,
    remove_associated_config: bool,
    managed_plugin_id: Option<String>,
    authorize: F,
) -> AppResult<SubscriptionRemovalOutcome>
where
    F: Fn() -> AppResult<()> + Send + Sync,
{
    let id = normalize_required(id, "id")?;
    let state = app_handle.state::<AppState>();
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", &id)?;
    let subscription = lock(state.subscriptions(), "subscription")?
        .iter()
        .find(|profile| profile.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("subscription", id.clone()))?;
    if let Some(plugin_id) = managed_plugin_id.as_deref() {
        ensure_managed_subscription_owner(state.inner(), &subscription, plugin_id)?;
    } else if subscription.managed_source.is_some() {
        return Err(AppError::conflict(
            "subscription",
            subscription.id.clone(),
            "managed subscription can only be removed by its owning plugin source",
        ));
    }
    authorize()?;

    let mut removed_proxy_config = false;
    if remove_associated_config {
        if let Some(target_id) = subscription.target_proxy_config_id.as_deref() {
            let shared_count = shared_target_count(
                &lock(state.subscriptions(), "subscription")?,
                &subscription.id,
                target_id,
            );
            if shared_count > 0 {
                return Err(AppError::invalid_argument(format!(
                    "associated proxy config is still used by {shared_count} other subscription(s)"
                )));
            }
            let target = lock(state.proxy_configs(), "proxy_config")?
                .iter()
                .find(|profile| profile.id == target_id)
                .cloned();
            if managed_plugin_id.is_some() && target.as_ref().is_some_and(|profile| !profile.active)
            {
                let previous_profiles = lock(state.proxy_configs(), "proxy_config")?.clone();
                let previous_subscriptions = lock(state.subscriptions(), "subscription")?.clone();
                let next_profiles = previous_profiles
                    .iter()
                    .filter(|profile| profile.id != target_id)
                    .cloned()
                    .collect();
                let next_subscriptions = previous_subscriptions
                    .iter()
                    .filter(|profile| profile.id != id)
                    .cloned()
                    .collect();
                authorize()?;
                crate::configuration::persistence::commit_relational(
                    state.inner(),
                    &previous_profiles,
                    &previous_subscriptions,
                    next_profiles,
                    next_subscriptions,
                )?;
                removed_proxy_config = true;
                let removed_managed_rule_set_count =
                    rule_set::remove_managed_subscription_rule_sets(state.inner(), &id)?;
                return Ok(SubscriptionRemovalOutcome {
                    removed_proxy_config,
                    removed_managed_rule_set_count,
                });
            }
            if target.is_some() {
                if let Some(owner) = subscription.managed_source.clone() {
                    proxy_config::remove_managed_runtime(
                        app_handle.clone(),
                        target_id.to_string(),
                        owner,
                    )
                    .await?;
                } else {
                    proxy_config::remove_runtime(app_handle.clone(), target_id.to_string()).await?;
                }
                removed_proxy_config = true;
            }
        }
    }

    remove_record(state.inner(), &id)?;
    let removed_managed_rule_set_count = if remove_associated_config {
        rule_set::remove_managed_subscription_rule_sets(state.inner(), &id)?
    } else {
        0
    };

    Ok(SubscriptionRemovalOutcome {
        removed_proxy_config,
        removed_managed_rule_set_count,
    })
}

fn ensure_managed_subscription_owner(
    state: &AppState,
    subscription: &SubscriptionProfile,
    plugin_id: &str,
) -> AppResult<()> {
    let source = subscription.managed_source.as_ref().ok_or_else(|| {
        AppError::conflict(
            "subscription",
            subscription.id.clone(),
            "plugin cannot remove a manual subscription",
        )
    })?;
    if source.plugin_id != plugin_id {
        return Err(managed_subscription_ownership_conflict(
            &subscription.id,
            &ManagedSubscriptionSource {
                plugin_id: plugin_id.to_string(),
                provider_id: source.provider_id.clone(),
                remote_subscription_id: source.remote_subscription_id.clone(),
                revision: source.revision.clone(),
                source_name: source.source_name.clone(),
            },
            Some(source),
        ));
    }
    let (expected_subscription_id, expected_config_id) = managed_subscription_ids(
        &source.plugin_id,
        &source.provider_id,
        &source.remote_subscription_id,
    );
    if subscription.id != expected_subscription_id
        || subscription.target_proxy_config_id.as_deref() != Some(expected_config_id.as_str())
    {
        return Err(AppError::conflict(
            "subscription",
            subscription.id.clone(),
            "managed subscription ownership does not match its deterministic namespace",
        ));
    }
    let profiles = lock(state.proxy_configs(), "proxy_config")?;
    let target = profiles
        .iter()
        .find(|profile| profile.id == expected_config_id)
        .ok_or_else(|| {
            AppError::conflict(
                "proxy_config",
                expected_config_id.clone(),
                "managed subscription target configuration is missing",
            )
        })?;
    if target
        .managed_source
        .as_ref()
        .is_none_or(|owner| !owner.same_namespace(source))
    {
        return Err(managed_config_ownership_conflict(
            &target.id,
            source,
            target.managed_source.as_ref(),
        ));
    }
    Ok(())
}

fn shared_target_count(
    subscriptions: &[SubscriptionProfile],
    subscription_id: &str,
    target_id: &str,
) -> usize {
    subscriptions
        .iter()
        .filter(|candidate| {
            candidate.id != subscription_id
                && candidate.target_proxy_config_id.as_deref() == Some(target_id)
        })
        .count()
}

fn remove_record(state: &AppState, id: &str) -> AppResult<()> {
    let mut subscriptions = lock(state.subscriptions(), "subscription")?;
    let mut next = subscriptions.clone();
    let before = next.len();
    next.retain(|profile| profile.id != id);

    if next.len() == before {
        return Err(AppError::not_found("subscription", id.to_string()));
    }
    domain_store::save_subscriptions(&next)?;
    *subscriptions = next;

    Ok(())
}

fn validate_http_url(url: &str) -> AppResult<()> {
    if url.starts_with("https://") || url.starts_with("http://") {
        return Ok(());
    }

    Err(AppError::invalid_argument(
        "subscription url must start with http:// or https://",
    ))
}

pub(crate) fn scheduled(profile: &SubscriptionProfile) -> bool {
    profile.enabled
        && profile.managed_source.is_none()
        && profile
            .update_interval_secs
            .is_some_and(|s| s >= MIN_AUTO_SYNC_INTERVAL_SECS)
}

fn validate_update_interval(value: Option<u64>) -> AppResult<Option<u64>> {
    match value {
        None | Some(0) => Ok(None),
        Some(secs) if secs < MIN_AUTO_SYNC_INTERVAL_SECS => Err(AppError::invalid_argument(
            format!("update interval must be at least {MIN_AUTO_SYNC_INTERVAL_SECS} seconds"),
        )),
        Some(secs) => Ok(Some(secs)),
    }
}

/// Outcome of a batch sync, surfaced to the UI so it can report how
/// many subscriptions updated successfully.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAllOutcome {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
}

async fn sync_by_id(
    app_handle: &AppHandle,
    state: &AppState,
    id: &str,
    automatic: bool,
) -> AppResult<SubscriptionProfile> {
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", id)?;
    let subscription = {
        let subscriptions = lock(state.subscriptions(), "subscription")?;
        subscriptions
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found("subscription", id.to_string()))?
    };

    if automatic && !subscription.enabled {
        return Err(AppError::conflict(
            "subscription",
            id,
            "automatic synchronization is disabled",
        ));
    }
    sync_guarded(app_handle, state, subscription).await
}

/// A foreground pass cannot replace a newer manual/source result. The same
/// per-subscription guard used by edits/removal/manual sync protects this check.
pub(crate) async fn sync_due(
    app_handle: AppHandle,
    expected: SubscriptionProfile,
) -> AppResult<Option<SubscriptionProfile>> {
    let state = app_handle.state::<AppState>();
    let _in_flight = match begin_in_flight(state.subscription_syncs(), "subscription", &expected.id)
    {
        Ok(guard) => guard,
        Err(error) if error.code == "conflict" => return Ok(None),
        Err(error) => return Err(error),
    };
    let current = lock(state.subscriptions(), "subscription")?
        .iter()
        .find(|profile| profile.id == expected.id)
        .cloned();
    let Some(current) = current else {
        return Ok(None);
    };
    if !matches_due_snapshot(&current, &expected, now_unix_ms()) {
        return Ok(None);
    }
    sync_guarded(&app_handle, state.inner(), current)
        .await
        .map(Some)
}

fn matches_due_snapshot(
    current: &SubscriptionProfile,
    expected: &SubscriptionProfile,
    now: u64,
) -> bool {
    current.enabled
        && current.managed_source.is_none()
        && current.update_interval_secs.is_some_and(|interval| {
            interval >= MIN_AUTO_SYNC_INTERVAL_SECS
                && now
                    >= current
                        .last_sync_at_unix_ms
                        .unwrap_or(0)
                        .saturating_add(interval.saturating_mul(1000))
        })
        && current.updated_at_unix_ms == expected.updated_at_unix_ms
        && current.last_sync_at_unix_ms == expected.last_sync_at_unix_ms
        && current.url == expected.url
        && current.format == expected.format
        && current.kernel == expected.kernel
        && current.user_agent == expected.user_agent
        && current.target_proxy_config_id == expected.target_proxy_config_id
        && current.update_interval_secs == expected.update_interval_secs
}

async fn sync_guarded(
    app_handle: &AppHandle,
    state: &AppState,
    subscription: SubscriptionProfile,
) -> AppResult<SubscriptionProfile> {
    let id = subscription.id.clone();
    if subscription.managed_source.is_some() {
        let error = AppError::invalid_argument(
            "managed subscription refresh is owned by its plugin source",
        );
        update_sync_error(state, &id, &error.message)?;
        return Err(error);
    }

    let result = sync_subscription(app_handle, state, subscription).await;
    if let Err(error) = &result {
        // A ledger-bound UNKNOWN source is part of the exact prepared graph.
        // Rewriting its timestamp/error here would invalidate recovery.
        if should_publish_sync_error(state, &id, error)? {
            update_sync_error(state, &id, &error.message)?;
        }
    }

    result
}

pub(crate) fn should_publish_sync_error(
    state: &AppState,
    id: &str,
    error: &AppError,
) -> AppResult<bool> {
    // The owning journal may already be Complete even when delivery/reload
    // failed. Its caller keeps this code so stale memory never rewrites SQL.
    if error.code == "subscription_local_recovery_pending" {
        return Ok(false);
    }
    Ok(!crate::services::ordinary_subscription_recovery::has_pending(state, id)?)
}

async fn sync_all_with_state(
    app_handle: &AppHandle,
    state: &AppState,
) -> AppResult<SyncAllOutcome> {
    let ids: Vec<String> = lock(state.subscriptions(), "subscription")?
        .iter()
        .filter(|profile| profile.enabled && profile.managed_source.is_none())
        .map(|profile| profile.id.clone())
        .collect();

    let mut succeeded = 0usize;
    for id in &ids {
        if sync_by_id(app_handle, state, id, true).await.is_ok() {
            succeeded += 1;
        }
    }

    Ok(SyncAllOutcome {
        total: ids.len(),
        succeeded,
        failed: ids.len().saturating_sub(succeeded),
    })
}

use crate::services::subscription_reconciliation::UNKNOWN_APPLY_MESSAGE;

fn require_confirmed_previous_result(subscription: &SubscriptionProfile) -> AppResult<()> {
    // Exact host-issued phase marker only; arbitrary legacy/provider error text
    // and ordinary network rejection do not become uncertainty barriers.
    if subscription.last_error.as_deref() == Some(UNKNOWN_APPLY_MESSAGE) {
        return Err(AppError {
            code: "config_apply_uncertain",
            message: UNKNOWN_APPLY_MESSAGE.into(),
            details: None,
        });
    }
    Ok(())
}

async fn sync_subscription(
    app_handle: &AppHandle,
    state: &AppState,
    subscription: SubscriptionProfile,
) -> AppResult<SubscriptionProfile> {
    Box::pin(sync_with_publication(
        state,
        subscription,
        |input, source, next_source| async move {
            Box::pin(proxy_config::upsert_ordinary_subscription_runtime(
                app_handle.clone(),
                input,
                &source,
                next_source,
            ))
            .await
        },
        false,
    ))
    .await
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncPublicationPhase {
    Preparing,
    Publishing,
    Published,
}

// Shared references cross await points in the native Send task.
struct SyncPublicationState(std::sync::atomic::AtomicU8);
impl SyncPublicationState {
    fn new() -> Self {
        Self(std::sync::atomic::AtomicU8::new(
            SyncPublicationPhase::Preparing as u8,
        ))
    }
    fn set(&self, phase: SyncPublicationPhase) {
        self.0
            .store(phase as u8, std::sync::atomic::Ordering::Relaxed);
    }
    fn get(&self) -> SyncPublicationPhase {
        match self.0.load(std::sync::atomic::Ordering::Relaxed) {
            0 => SyncPublicationPhase::Preparing,
            2 => SyncPublicationPhase::Published,
            _ => SyncPublicationPhase::Publishing,
        }
    }
}

// The isolated publisher rejects before writing in the bounded-stack regression.
// Production never treats a dispatch error as proof that no effects occurred.
#[cfg(test)]
async fn sync_with_publish<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert) -> F,
    F: std::future::Future<Output = AppResult<ProxyConfigProfile>>,
{
    Box::pin(sync_with_publication(
        state,
        subscription,
        |input, _, _| async move {
            Box::pin(publish(input))
                .await
                .map(|profile| (profile, None))
        },
        true,
    ))
    .await
}

async fn sync_with_publication<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
    rejection_has_no_effect: bool,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    crate::services::ordinary_subscription_recovery::require_sync_allowed(state, &subscription.id)?;
    require_confirmed_previous_result(&subscription)?;
    let previous_rules = rule_set::subscription_sources(state, &subscription.id)?;
    let id = subscription.id.clone();
    let phase = SyncPublicationState::new();
    let result = Box::pin(fetch_and_publish(
        state,
        subscription,
        publish,
        &phase,
        rejection_has_no_effect,
    ))
    .await;
    finish_sync_publication(result, phase.get(), || {
        rule_set::restore_subscription_sources(state, &id, previous_rules)
    })
}

fn finish_sync_publication<T>(
    result: AppResult<T>,
    phase: SyncPublicationPhase,
    restore_rules: impl FnOnce() -> AppResult<()>,
) -> AppResult<T> {
    if let Err(mut error) = result {
        // A pending/confirmed runtime operation owns its exact rule history.
        // Cache-checkpoint failures after success must not undo that material.
        if phase == SyncPublicationPhase::Preparing {
            if let Err(rollback) = restore_rules() {
                error.details = Some(json!({
                    "cause": error.details,
                    "ruleSetRollback": {"succeeded": false, "code": rollback.code}
                }));
            }
        }
        return Err(error);
    }
    result
}

async fn fetch_and_publish<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
    phase: &SyncPublicationState,
    rejection_has_no_effect: bool,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    let user_agent = subscription
        .user_agent
        .clone()
        .unwrap_or_else(|| default_user_agent_for_format(&subscription.format).to_string());
    let (cache, cache_revision) =
        conditional_sync::load(state.capabilities().clone(), subscription.id.clone()).await?;
    let validators = {
        let profiles = lock(state.proxy_configs(), "proxy_config")?;
        subscription
            .target_proxy_config_id
            .as_ref()
            .and_then(|id| profiles.iter().find(|profile| &profile.id == id))
            .and_then(|profile| {
                cache
                    .as_ref()
                    .filter(|cache| cache.matches(&subscription, &user_agent, profile))
            })
            .map(conditional_sync::Cache::validators)
            .unwrap_or_default()
    };
    let response = fetch_subscription_content(
        state.capabilities().clone(),
        subscription.url.clone(),
        user_agent.clone(),
        validators,
    )
    .await?;
    if response.not_modified {
        // Serialize against local material edits, then recheck both identities.
        let _operation = state.proxy_config_operation().lock().await;
        let (updated, refreshed) = conditional_sync::confirm_not_modified(
            state,
            &subscription,
            &user_agent,
            cache
                .as_ref()
                .ok_or_else(|| AppError::invalid_argument("304 没有已确认材料的条件请求记录"))?,
            &response.userinfo,
            now_unix_ms(),
            domain_store::save_subscriptions,
        )?;
        phase.set(SyncPublicationPhase::Published);
        conditional_sync::save(
            state.capabilities().clone(),
            updated.id.clone(),
            refreshed,
            cache_revision,
        )
        .await?;
        return Ok(updated);
    }
    let parsed =
        parse_subscription_content(&response.content, &subscription.format).map_err(|_| {
            AppError {
                code: "subscription_parse_error",
                message: "订阅正文无法按所选格式解析或验证，已保留旧材料".into(),
                details: None,
            }
        })?;
    let now = now_unix_ms();
    let target_proxy_config_id = subscription
        .target_proxy_config_id
        .clone()
        .unwrap_or_else(|| generated_store_id("proxy-config"));

    let metadata = SyncMetadata {
        node_count: Some(count_proxy_nodes(&parsed.content)),
        upload_bytes: response.userinfo.upload,
        download_bytes: response.userinfo.download,
        total_bytes: response.userinfo.total,
        expire_at_unix_ms: response.userinfo.expire_ms(),
    };

    let (updated, published) = Box::pin(apply_parsed_subscription(
        state,
        subscription,
        parsed,
        user_agent.clone(),
        metadata,
        now,
        target_proxy_config_id,
        publish,
        phase,
        rejection_has_no_effect,
    ))
    .await
    .map_err(sanitized_apply_error)?;
    // Publication and authoritative runtime reconciliation have already succeeded.
    // If the private validator write fails, its error describes this separate phase;
    // saved material and last successful sync remain intact.
    let _operation = state.proxy_config_operation().lock().await;
    let profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| Some(&profile.id) == updated.target_proxy_config_id.as_ref())
        .cloned()
        .ok_or_else(|| AppError::invalid_argument("已保存订阅的关联配置不存在"))?;
    let confirmed = conditional_sync::Cache::confirmed(
        &updated,
        &user_agent,
        &published,
        &response.validators,
    )?;
    if !confirmed.matches_material(&profile) {
        return Err(AppError::conflict(
            "subscription",
            updated.id.clone(),
            "订阅已保存，但材料随后变化；未保存条件请求记录",
        ));
    }
    conditional_sync::save(
        state.capabilities().clone(),
        updated.id.clone(),
        confirmed,
        cache_revision,
    )
    .await?;
    Ok(updated)
}

fn sanitized_apply_error(error: AppError) -> AppError {
    let proven_unapplied = crate::configuration::capture_apply::is_proven_unapplied(&error);
    AppError {
        code: error.code,
        message: match error.code {
            "unconfirmed" | "config_apply_uncertain" | "subscription_local_recovery_pending" => {
                UNKNOWN_APPLY_MESSAGE
            }
            "internal" if !proven_unapplied => UNKNOWN_APPLY_MESSAGE,
            "internal" => "订阅配置应用失败，已保留原配置；请检查当前配置或 TUN 状态后重试",
            "conflict" => "订阅来源或配置版本已变化，请刷新后重试",
            "invalid_argument" => "订阅配置或规则依赖校验失败，旧确认材料已保留",
            _ => "订阅材料准备或运行提交失败；请核对材料与运行状态",
        }
        .into(),
        details: None,
    }
}

async fn apply_parsed_subscription<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    parsed: ParsedSubscriptionConfig,
    user_agent: String,
    metadata: SyncMetadata,
    now: u64,
    target_proxy_config_id: String,
    publish: P,
    phase: &SyncPublicationState,
    rejection_has_no_effect: bool,
) -> AppResult<(SubscriptionProfile, ProxyConfigProfile)>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    let parsed = Box::pin(prepare_parsed_subscription(
        state,
        &subscription,
        parsed,
        user_agent,
        None,
    ))
    .await?;
    ensure_subscription_unchanged(state, &subscription)?;
    let input =
        prepare_synced_proxy_config_upsert(state, &subscription, &target_proxy_config_id, parsed)?;
    let next_source = synced_source_candidate(
        &subscription,
        &target_proxy_config_id,
        input.content.as_ref(),
        &metadata,
        now,
    );
    phase.set(SyncPublicationPhase::Publishing);
    let result = Box::pin(publish(input, subscription.clone(), next_source)).await;
    if rejection_has_no_effect && result.is_err() {
        phase.set(SyncPublicationPhase::Preparing);
    }
    let (published, confirmed_source) = result?;
    phase.set(SyncPublicationPhase::Published);
    let updated = match confirmed_source {
        Some(source) => source,
        None => update_sync_success(
            state,
            &subscription.id,
            target_proxy_config_id,
            metadata,
            now,
        )?,
    };
    Ok((updated, published))
}

async fn prepare_parsed_subscription(
    state: &AppState,
    subscription: &SubscriptionProfile,
    mut parsed: ParsedSubscriptionConfig,
    user_agent: String,
    commit_guard: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
) -> AppResult<ParsedSubscriptionConfig> {
    let sources = if parsed.format.contains("clash") {
        std::mem::take(&mut parsed.rule_providers)
            .into_iter()
            .map(|provider| rule_set::ManagedRuleSetSource {
                tag: provider.tag,
                url: provider.url,
                format: "clash-classical-yaml".to_string(),
                update_interval_secs: provider.update_interval_secs,
                user_agent: Some(user_agent.clone()),
            })
            .collect::<Vec<_>>()
    } else {
        zero_url_rule_set_sources(&parsed.content, Some(user_agent.clone()))?
    };
    let managed_tags = sources
        .iter()
        .map(|source| source.tag.clone())
        .collect::<std::collections::BTreeSet<_>>();
    if let Some(guard) = commit_guard {
        guard()?;
    }
    let outcome = if let Some(guard) = commit_guard {
        rule_set::sync_managed_subscription_sources_authorized(
            state,
            &subscription.id,
            &subscription.name,
            sources,
            Some(guard),
        )
        .await?
    } else {
        rule_set::sync_managed_subscription_sources(
            state,
            &subscription.id,
            &subscription.name,
            sources,
        )
        .await?
    };
    if let Some(guard) = commit_guard {
        guard()?;
    }
    let injection = inject_synced_rule_sets(&mut parsed.content, &managed_tags, outcome.artifacts);
    for failure in outcome.failures {
        log_rule_provider_failure(state, &subscription.id, &subscription.name, &failure);
    }

    injection?;
    if let Some(guard) = commit_guard {
        guard()?;
    }
    Ok(parsed)
}

pub async fn apply_managed(
    app_handle: AppHandle,
    input: ManagedSubscriptionApply,
) -> AppResult<SubscriptionProfile> {
    apply_managed_authorized(app_handle, input, || Ok(())).await
}

pub async fn apply_managed_authorized<F>(
    app_handle: AppHandle,
    input: ManagedSubscriptionApply,
    authorize: F,
) -> AppResult<SubscriptionProfile>
where
    F: Fn() -> AppResult<()> + Send + Sync,
{
    let state = app_handle.state::<AppState>();
    apply_managed_authorized_state(state.inner(), Some(app_handle.clone()), input, authorize).await
}

/// The same production preparation/ownership path is used by OS-owned jobs.
/// Without a UI runtime handle publication is local-only and remains pending
/// apply; a successful material sync never claims that VPN/runtime changed.
pub(crate) async fn apply_managed_authorized_state<F>(
    state: &AppState,
    app_handle: Option<AppHandle>,
    input: ManagedSubscriptionApply,
    authorize: F,
) -> AppResult<SubscriptionProfile>
where
    F: Fn() -> AppResult<()> + Send + Sync,
{
    const MAX_MANAGED_CONTENT_BYTES: usize = 5 * 1024 * 1024;
    let provider_id = normalize_required(input.provider_id, "provider_id")?;
    validate_http_url(&provider_id)?;
    let parsed_provider = reqwest::Url::parse(&provider_id)
        .map_err(|_| AppError::invalid_argument("provider_id must be an exact HTTPS origin"))?;
    if parsed_provider.scheme() != "https"
        || parsed_provider.path() != "/"
        || parsed_provider.query().is_some()
        || parsed_provider.fragment().is_some()
        || parsed_provider.origin().ascii_serialization() != provider_id
    {
        return Err(AppError::invalid_argument(
            "provider_id must be an exact HTTPS origin",
        ));
    }
    let plugin_id = normalize_required(input.plugin_id, "plugin_id")?;
    let remote_subscription_id =
        normalize_required(input.remote_subscription_id, "remote_subscription_id")?;
    if remote_subscription_id.len() > 160
        || !remote_subscription_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return Err(AppError::invalid_argument(
            "remote_subscription_id is invalid",
        ));
    }
    let source_name = normalize_required(input.source_name, "source_name")?;
    let subscription_name = normalize_required(input.subscription_name, "subscription_name")?;
    if input.content.is_empty() || input.content.len() > MAX_MANAGED_CONTENT_BYTES {
        return Err(AppError::invalid_argument(
            "managed subscription content is empty or exceeds 5 MiB",
        ));
    }
    let parsed = parse_subscription_content(&input.content, &input.format)?;
    let (id, target_proxy_config_id) =
        managed_subscription_ids(&plugin_id, &provider_id, &remote_subscription_id);
    let managed_source = ManagedSubscriptionSource {
        plugin_id: plugin_id.clone(),
        provider_id: provider_id.clone(),
        remote_subscription_id: remote_subscription_id.clone(),
        revision: input.revision,
        source_name: Some(source_name.clone()),
    };
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", &id)?;
    let now = now_unix_ms();
    authorize()?;
    let (previous_subscriptions, mut next_subscriptions, mut profile, is_update) = {
        let subscriptions = lock(state.subscriptions(), "subscription")?;
        let previous = subscriptions.clone();
        let (next, profile, is_update) = stage_managed_subscription(
            &previous,
            &id,
            &target_proxy_config_id,
            &managed_source,
            &source_name,
            &subscription_name,
            &input.format,
            now,
        )?;
        (previous, next, profile, is_update)
    };

    {
        let profiles = lock(state.proxy_configs(), "proxy_config")?;
        ensure_managed_config_available(
            &profiles,
            &target_proxy_config_id,
            &managed_source,
            is_update,
        )?;
    }

    let previous_rules = rule_set::subscription_sources(state, &id)?;
    let phase = SyncPublicationState::new();
    let result = async {
        let metadata = SyncMetadata {
            node_count: Some(count_proxy_nodes(&parsed.content)),
            ..SyncMetadata::default()
        };
        let parsed = prepare_parsed_subscription(
            state,
            &profile,
            parsed,
            DEFAULT_USER_AGENT.into(),
            Some(&authorize),
        )
        .await?;

        profile.target_proxy_config_id = Some(target_proxy_config_id.clone());
        profile.last_sync_at_unix_ms = Some(now);
        profile.last_error = None;
        profile.updated_at_unix_ms = now;
        profile.node_count = metadata.node_count;
        profile.upload_bytes = metadata.upload_bytes;
        profile.download_bytes = metadata.download_bytes;
        profile.total_bytes = metadata.total_bytes;
        profile.expire_at_unix_ms = metadata.expire_at_unix_ms;
        let staged = next_subscriptions
            .iter_mut()
            .find(|candidate| candidate.id == id)
            .ok_or_else(|| AppError::internal("failed to stage managed subscription"))?;
        *staged = profile.clone();

        let input =
            prepare_synced_proxy_config_upsert(state, &profile, &target_proxy_config_id, parsed)?;
        authorize()?;
        phase.set(SyncPublicationPhase::Publishing);
        if let Some(app) = app_handle.as_ref() {
            proxy_config::upsert_managed_subscription_runtime(
                app.clone(),
                input,
                managed_source,
                previous_subscriptions,
                next_subscriptions,
            )
            .await?;
        } else {
            proxy_config::save_managed_subscription_pending(
                state,
                input,
                managed_source,
                previous_subscriptions,
                next_subscriptions,
                &authorize,
            )
            .await?;
        }

        phase.set(SyncPublicationPhase::Published);
        let committed = lock(state.subscriptions(), "subscription")?
            .iter()
            .find(|candidate| candidate.id == id)
            .cloned()
            .ok_or_else(|| AppError::internal("managed subscription was not committed"))?;
        if let Some(app) = app_handle {
            let _ = app.emit("subscriptions:updated", json!({"subscriptionId": id}));
        }
        Ok(committed)
    }
    .await;
    finish_sync_publication(result, phase.get(), || {
        rule_set::restore_subscription_sources_authorized(state, &id, previous_rules, &authorize)
    })
}

/// Refresh provider-reported quota without reapplying (or even receiving)
/// proxy configuration content. Ownership is checked against the same stable
/// namespace used by managed subscription apply/remove.
pub fn update_managed_metadata_authorized<F>(
    app_handle: AppHandle,
    input: ManagedSubscriptionMetadataUpdate,
    authorize: F,
) -> AppResult<SubscriptionProfile>
where
    F: Fn() -> AppResult<()>,
{
    let state = app_handle.state::<AppState>();
    update_managed_metadata_authorized_state(state.inner(), Some(&app_handle), input, authorize)
}

pub(crate) fn update_managed_metadata_authorized_state<F>(
    state: &AppState,
    app_handle: Option<&AppHandle>,
    input: ManagedSubscriptionMetadataUpdate,
    authorize: F,
) -> AppResult<SubscriptionProfile>
where
    F: Fn() -> AppResult<()>,
{
    let (id, owner, usage) = validate_managed_metadata_input(input)?;
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", &id)?;
    authorize()?;
    let mut subscriptions = lock(state.subscriptions(), "subscription")?;
    authorize()?;
    let (next, updated) =
        commit_managed_metadata(&subscriptions, &id, &owner, &usage, now_unix_ms(), |next| {
            authorize()?;
            domain_store::save_subscriptions_authorized(next, &authorize)
        })?;
    *subscriptions = next;
    drop(subscriptions);
    if let Some(app) = app_handle {
        let _ = app.emit("subscriptions:updated", json!({"subscriptionId": id}));
    }
    Ok(updated)
}

fn managed_metadata_invalid(field_path: &'static str, message: &'static str) -> AppError {
    AppError {
        code: "invalid_argument",
        message: message.into(),
        details: Some(json!({"fieldPath": field_path})),
    }
}

fn validate_managed_metadata_input(
    input: ManagedSubscriptionMetadataUpdate,
) -> AppResult<(String, ManagedSubscriptionSource, ManagedSubscriptionUsage)> {
    let (id, owner) = validate_managed_owner(
        input.plugin_id,
        input.provider_id,
        input.remote_subscription_id,
    )?;
    const MAX_SAFE_JSON_INTEGER: u64 = 9_007_199_254_740_991;
    if input.usage.used_bytes > MAX_SAFE_JSON_INTEGER {
        return Err(managed_metadata_invalid(
            "usage.usedBytes",
            "usedBytes must be a JSON safe integer",
        ));
    }
    if input.usage.total_bytes == 0 || input.usage.total_bytes > MAX_SAFE_JSON_INTEGER {
        return Err(managed_metadata_invalid(
            "usage.totalBytes",
            "totalBytes must be a positive JSON safe integer",
        ));
    }
    if input.usage.expire_at_unix_ms == 0 || input.usage.expire_at_unix_ms > MAX_SAFE_JSON_INTEGER {
        return Err(managed_metadata_invalid(
            "usage.expireAtUnixMs",
            "expireAtUnixMs must be a positive JSON safe integer",
        ));
    }
    Ok((id, owner, input.usage))
}

fn validate_managed_owner(
    plugin_id: String,
    raw_provider_id: String,
    raw_remote_subscription_id: String,
) -> AppResult<(String, ManagedSubscriptionSource)> {
    let provider_id = normalize_required(raw_provider_id.clone(), "provider_id")?;
    if raw_provider_id != provider_id {
        return Err(managed_metadata_invalid(
            "providerId",
            "providerId must be a normalized HTTPS origin",
        ));
    }
    let parsed_provider = reqwest::Url::parse(&provider_id).map_err(|_| {
        managed_metadata_invalid("providerId", "providerId must be an exact HTTPS origin")
    })?;
    if parsed_provider.scheme() != "https"
        || parsed_provider.path() != "/"
        || parsed_provider.query().is_some()
        || parsed_provider.fragment().is_some()
        || parsed_provider.origin().ascii_serialization() != provider_id
    {
        return Err(managed_metadata_invalid(
            "providerId",
            "providerId must be an exact HTTPS origin",
        ));
    }
    let plugin_id = normalize_required(plugin_id, "plugin_id")?;
    let remote_subscription_id =
        normalize_required(raw_remote_subscription_id.clone(), "remote_subscription_id")?;
    if raw_remote_subscription_id != remote_subscription_id
        || remote_subscription_id.len() > 160
        || !remote_subscription_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return Err(managed_metadata_invalid(
            "remoteSubscriptionId",
            "remoteSubscriptionId is invalid",
        ));
    }
    let (id, _) = managed_subscription_ids(&plugin_id, &provider_id, &remote_subscription_id);
    Ok((
        id,
        ManagedSubscriptionSource {
            plugin_id,
            provider_id,
            remote_subscription_id,
            revision: None,
            source_name: None,
        },
    ))
}

fn commit_managed_metadata(
    previous: &[SubscriptionProfile],
    id: &str,
    owner: &ManagedSubscriptionSource,
    usage: &ManagedSubscriptionUsage,
    now: u64,
    persist: impl FnOnce(&[SubscriptionProfile]) -> AppResult<()>,
) -> AppResult<(Vec<SubscriptionProfile>, SubscriptionProfile)> {
    let (next, updated) = stage_managed_metadata(previous, id, owner, usage, now)?;
    persist(&next)?;
    Ok((next, updated))
}

fn stage_managed_metadata(
    previous: &[SubscriptionProfile],
    id: &str,
    owner: &ManagedSubscriptionSource,
    usage: &ManagedSubscriptionUsage,
    now: u64,
) -> AppResult<(Vec<SubscriptionProfile>, SubscriptionProfile)> {
    let mut next = previous.to_vec();
    let profile = next
        .iter_mut()
        .find(|profile| profile.id == id)
        .ok_or_else(|| AppError::not_found("subscription", id.to_owned()))?;
    if profile
        .managed_source
        .as_ref()
        .is_none_or(|actual| !actual.same_namespace(owner))
    {
        return Err(AppError::conflict(
            "subscription",
            id.to_owned(),
            "managed subscription is owned by another source",
        ));
    }
    profile.used_bytes = Some(usage.used_bytes);
    profile.total_bytes = Some(usage.total_bytes);
    profile.expire_at_unix_ms = Some(usage.expire_at_unix_ms);
    profile.updated_at_unix_ms = now;
    let updated = profile.clone();
    Ok((next, updated))
}

#[cfg(test)]
pub(crate) fn update_managed_metadata_in_acceptance_store(
    dir: &std::path::Path,
    previous_subscriptions: Vec<SubscriptionProfile>,
    input: ManagedSubscriptionMetadataUpdate,
) -> AppResult<(Vec<SubscriptionProfile>, SubscriptionProfile)> {
    let (id, owner, usage) = validate_managed_metadata_input(input)?;
    commit_managed_metadata(
        &previous_subscriptions,
        &id,
        &owner,
        &usage,
        now_unix_ms(),
        |next| domain_store::save_subscriptions_to_dir(dir, next),
    )
}

fn managed_subscription_ids(
    plugin_id: &str,
    provider_id: &str,
    remote_subscription_id: &str,
) -> (String, String) {
    let digest =
        Sha256::digest(format!("{plugin_id}\0{provider_id}\0{remote_subscription_id}").as_bytes());
    let suffix = digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    (
        format!("managed-{suffix}"),
        format!("managed-config-{suffix}"),
    )
}

fn stage_managed_subscription(
    previous: &[SubscriptionProfile],
    id: &str,
    target_proxy_config_id: &str,
    managed_source: &ManagedSubscriptionSource,
    source_name: &str,
    subscription_name: &str,
    format: &str,
    now: u64,
) -> AppResult<(Vec<SubscriptionProfile>, SubscriptionProfile, bool)> {
    let mut next = previous.to_vec();
    let mut is_update = false;
    let profile = match next.iter_mut().find(|profile| profile.id == id) {
        Some(existing) => {
            is_update = true;
            let actual = existing.managed_source.as_ref();
            if actual.is_none_or(|source| !source.same_namespace(managed_source)) {
                return Err(managed_subscription_ownership_conflict(
                    id,
                    managed_source,
                    actual,
                ));
            }
            if existing.target_proxy_config_id.as_deref() != Some(target_proxy_config_id) {
                return Err(AppError::conflict(
                    "subscription",
                    id,
                    "managed subscription target configuration does not match its namespace",
                ));
            }
            existing.name = format!("{source_name} / {subscription_name}");
            existing.url = managed_source.provider_id.clone();
            existing.format = format.to_string();
            existing.managed_source = Some(managed_source.clone());
            existing.enabled = true;
            existing.updated_at_unix_ms = now;
            existing.clone()
        }
        None => {
            let profile = SubscriptionProfile {
                id: id.to_string(),
                name: format!("{source_name} / {subscription_name}"),
                url: managed_source.provider_id.clone(),
                enabled: true,
                kernel: "zero".into(),
                format: format.to_string(),
                target_proxy_config_id: Some(target_proxy_config_id.to_string()),
                managed_source: Some(managed_source.clone()),
                policy_selections: Default::default(),
                update_interval_secs: None,
                user_agent: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
                updated_at_unix_ms: now,
                last_sync_at_unix_ms: None,
                last_error: None,
            };
            next.push(profile.clone());
            profile
        }
    };
    Ok((next, profile, is_update))
}

fn ensure_managed_config_available(
    profiles: &[ProxyConfigProfile],
    target_proxy_config_id: &str,
    managed_source: &ManagedSubscriptionSource,
    is_update: bool,
) -> AppResult<()> {
    match profiles
        .iter()
        .find(|candidate| candidate.id == target_proxy_config_id)
    {
        Some(existing)
            if existing
                .managed_source
                .as_ref()
                .is_none_or(|owner| !owner.same_namespace(managed_source)) =>
        {
            Err(managed_config_ownership_conflict(
                target_proxy_config_id,
                managed_source,
                existing.managed_source.as_ref(),
            ))
        }
        None if is_update => Err(AppError::conflict(
            "proxy_config",
            target_proxy_config_id,
            "managed subscription target configuration is missing",
        )),
        _ => Ok(()),
    }
}

fn managed_subscription_ownership_conflict(
    id: &str,
    expected: &ManagedSubscriptionSource,
    actual: Option<&ManagedSubscriptionSource>,
) -> AppError {
    AppError {
        code: "conflict",
        message: "managed subscription namespace is already owned".into(),
        details: Some(json!({
            "resource": "subscription",
            "id": id,
            "expectedOwner": expected,
            "actualOwner": actual,
        })),
    }
}

fn managed_config_ownership_conflict(
    id: &str,
    expected: &ManagedSubscriptionSource,
    actual: Option<&ManagedSubscriptionSource>,
) -> AppError {
    AppError {
        code: "conflict",
        message: "managed proxy configuration namespace is already owned".into(),
        details: Some(json!({
            "resource": "proxy_config",
            "id": id,
            "expectedOwner": expected,
            "actualOwner": actual,
        })),
    }
}

/// Isolated installed-package acceptance adapter. It deliberately uses the
/// same staging, ownership, profile construction, and SQLite transaction as
/// production while avoiding a desktop runtime/AppHandle in the VM test.
#[cfg(test)]
pub(crate) fn apply_managed_to_acceptance_store(
    dir: &std::path::Path,
    previous_profiles: Vec<ProxyConfigProfile>,
    previous_subscriptions: Vec<SubscriptionProfile>,
    input: ManagedSubscriptionApply,
) -> AppResult<(
    Vec<ProxyConfigProfile>,
    Vec<SubscriptionProfile>,
    SubscriptionProfile,
)> {
    let plugin_id = normalize_required(input.plugin_id, "plugin_id")?;
    let provider_id = normalize_required(input.provider_id, "provider_id")?;
    validate_http_url(&provider_id)?;
    let remote_subscription_id =
        normalize_required(input.remote_subscription_id, "remote_subscription_id")?;
    let source_name = normalize_required(input.source_name, "source_name")?;
    let subscription_name = normalize_required(input.subscription_name, "subscription_name")?;
    let parsed = parse_subscription_content(&input.content, &input.format)?;
    let (id, target_proxy_config_id) =
        managed_subscription_ids(&plugin_id, &provider_id, &remote_subscription_id);
    let owner = ManagedSubscriptionSource {
        plugin_id,
        provider_id,
        remote_subscription_id,
        revision: input.revision,
        source_name: Some(source_name.clone()),
    };
    let now = now_unix_ms();
    let (mut next_subscriptions, mut profile, is_update) = stage_managed_subscription(
        &previous_subscriptions,
        &id,
        &target_proxy_config_id,
        &owner,
        &source_name,
        &subscription_name,
        &input.format,
        now,
    )?;
    ensure_managed_config_available(
        &previous_profiles,
        &target_proxy_config_id,
        &owner,
        is_update,
    )?;
    profile.target_proxy_config_id = Some(target_proxy_config_id.clone());
    profile.node_count = Some(count_proxy_nodes(&parsed.content));
    profile.last_sync_at_unix_ms = Some(now);
    profile.last_error = None;
    *next_subscriptions
        .iter_mut()
        .find(|candidate| candidate.id == id)
        .ok_or_else(|| AppError::internal("failed to stage acceptance subscription"))? =
        profile.clone();

    let state = AppState::with_domain_data(
        Default::default(),
        previous_profiles.clone(),
        previous_subscriptions.clone(),
        Vec::new(),
        Vec::new(),
    );
    let upsert =
        prepare_synced_proxy_config_upsert(&state, &profile, &target_proxy_config_id, parsed)?;
    let (mut next_profiles, mut managed_profile) =
        proxy_config::build_upsert_profiles(&previous_profiles, upsert)?;
    managed_profile.managed_source = Some(owner.clone());
    next_profiles
        .iter_mut()
        .find(|candidate| candidate.id == target_proxy_config_id)
        .ok_or_else(|| AppError::internal("failed to stage acceptance proxy config"))?
        .managed_source = Some(owner);

    crate::services::app_database::save_domain_data(dir, &next_profiles, &next_subscriptions)?;
    let committed = crate::services::app_database::load_domain_data(dir)?;
    let committed_subscription = committed
        .subscriptions
        .iter()
        .find(|candidate| candidate.id == id)
        .cloned()
        .ok_or_else(|| AppError::internal("acceptance subscription was not committed"))?;
    Ok((
        committed.proxy_configs,
        committed.subscriptions,
        committed_subscription,
    ))
}

#[cfg(test)]
pub(crate) fn remove_managed_from_acceptance_store(
    dir: &std::path::Path,
    previous_profiles: Vec<ProxyConfigProfile>,
    previous_subscriptions: Vec<SubscriptionProfile>,
    subscription_id: &str,
    plugin_id: &str,
) -> AppResult<(Vec<ProxyConfigProfile>, Vec<SubscriptionProfile>)> {
    let subscription = previous_subscriptions
        .iter()
        .find(|candidate| candidate.id == subscription_id)
        .cloned()
        .ok_or_else(|| AppError::not_found("subscription", subscription_id.to_string()))?;
    let state = AppState::with_domain_data(
        Default::default(),
        previous_profiles.clone(),
        previous_subscriptions.clone(),
        Vec::new(),
        Vec::new(),
    );
    ensure_managed_subscription_owner(&state, &subscription, plugin_id)?;
    let target_id = subscription
        .target_proxy_config_id
        .as_deref()
        .ok_or_else(|| {
            AppError::conflict("subscription", subscription_id, "managed target is missing")
        })?;
    let next_profiles = previous_profiles
        .into_iter()
        .filter(|candidate| candidate.id != target_id)
        .collect::<Vec<_>>();
    let next_subscriptions = previous_subscriptions
        .into_iter()
        .filter(|candidate| candidate.id != subscription_id)
        .collect::<Vec<_>>();
    crate::services::app_database::save_domain_data(dir, &next_profiles, &next_subscriptions)?;
    let committed = crate::services::app_database::load_domain_data(dir)?;
    Ok((committed.proxy_configs, committed.subscriptions))
}

fn default_user_agent_for_format(format: &str) -> &'static str {
    match format.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "clash" | "clash-yaml" | "yaml" | "clash-base64-yaml" | "base64-yaml" => {
            DEFAULT_CLASH_USER_AGENT
        }
        _ => DEFAULT_USER_AGENT,
    }
}

fn log_rule_provider_failure(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    failure: &rule_set::ManagedRuleSetFailure,
) {
    logs::znet_host_log_fields(
        state,
        HostEvent::RuleDependency(if failure.used_previous_artifact {
            RuleDependencyEvent::PreviousArtifactRetained
        } else {
            RuleDependencyEvent::ArtifactUnavailable
        }),
        LogLevel::Warn,
        format!(
            "subscription rule provider failed; {}",
            if failure.used_previous_artifact {
                "continuing with the last verified ZRS"
            } else {
                "no verified artifact is available for this dependency"
            }
        ),
        json!({
            "schema": "znet.subscription-rule-provider.v1",
            "operation": "sync",
            "subscriptionId": subscription_id,
            "subscriptionName": subscription_name,
            "usedPreviousArtifact": failure.used_previous_artifact,
            "routeReferencesRemoved": false,
        }),
    );
}

fn inject_synced_rule_sets(
    content: &mut Value,
    managed_tags: &std::collections::BTreeSet<String>,
    artifacts: Vec<rule_set::ManagedRuleSetArtifact>,
) -> AppResult<()> {
    let route = content
        .get_mut("route")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| AppError::invalid_argument("converted subscription has no route object"))?;
    let definitions = route
        .entry("rule_sets".to_string())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| AppError::invalid_argument("route.rule_sets must be an array"))?;
    definitions.retain(|definition| {
        definition
            .get("tag")
            .and_then(Value::as_str)
            .is_none_or(|tag| !managed_tags.contains(tag))
    });
    definitions.extend(artifacts.into_iter().map(|artifact| {
        json!({
            "tag": artifact.tag,
            "type": "file",
            "path": artifact.path,
            "format": "zrs"
        })
    }));
    crate::services::route_integrity::validate(content)?;
    Ok(())
}

fn zero_url_rule_set_sources(
    content: &Value,
    user_agent: Option<String>,
) -> AppResult<Vec<rule_set::ManagedRuleSetSource>> {
    let Some(route) = content.get("route").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let Some(definitions) = route.get("rule_sets") else {
        return Ok(Vec::new());
    };
    let definitions = definitions
        .as_array()
        .ok_or_else(|| AppError::invalid_argument("route.rule_sets must be an array"))?;
    let mut tags = std::collections::BTreeSet::new();
    let mut sources = Vec::new();
    for definition in definitions {
        let Some(object) = definition.as_object() else {
            continue;
        };
        if object.get("type").and_then(Value::as_str) != Some("url")
            || object.get("format").and_then(Value::as_str) != Some("zrs")
        {
            continue;
        }
        let tag = object
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::invalid_argument("URL rule set requires a non-empty tag"))?;
        if !tags.insert(tag.to_string()) {
            return Err(AppError::invalid_argument(format!(
                "duplicate URL rule-set tag: {tag}"
            )));
        }
        let url = object
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                AppError::invalid_argument(format!("URL rule set '{tag}' requires a URL"))
            })?;
        let update_interval_secs = match object.get("update_interval_seconds") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_u64().ok_or_else(|| {
                AppError::invalid_argument(format!(
                    "URL rule set '{tag}' has an invalid update_interval_seconds"
                ))
            })?),
        };
        sources.push(rule_set::ManagedRuleSetSource {
            tag: tag.to_string(),
            url: url.to_string(),
            format: "zrs".to_string(),
            update_interval_secs,
            user_agent: user_agent.clone(),
        });
    }
    Ok(sources)
}

fn ensure_subscription_unchanged(
    state: &AppState,
    snapshot: &SubscriptionProfile,
) -> AppResult<()> {
    let subscriptions = lock(state.subscriptions(), "subscription")?;
    let current = subscriptions
        .iter()
        .find(|profile| profile.id == snapshot.id)
        .ok_or_else(|| AppError::not_found("subscription", snapshot.id.clone()))?;
    if current.updated_at_unix_ms != snapshot.updated_at_unix_ms
        || current.url != snapshot.url
        || current.user_agent != snapshot.user_agent
        || current.kernel != snapshot.kernel
        || current.last_sync_at_unix_ms != snapshot.last_sync_at_unix_ms
        || current.last_error != snapshot.last_error
        || current.format != snapshot.format
        || current.target_proxy_config_id != snapshot.target_proxy_config_id
        || current.enabled != snapshot.enabled
    {
        return Err(AppError::conflict(
            "subscription",
            snapshot.id.clone(),
            "subscription changed while synchronization was in progress",
        ));
    }
    Ok(())
}

/// Raw response captured from the subscription endpoint, including
/// the optional `subscription-userinfo` header used to track traffic
/// usage and expiry.
struct SubscriptionFetch {
    content: String,
    userinfo: SubscriptionUserinfo,
    not_modified: bool,
    validators: znet_client_capabilities::network::Validators,
}

impl std::fmt::Debug for SubscriptionFetch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubscriptionFetch")
            .field("not_modified", &self.not_modified)
            .finish_non_exhaustive()
    }
}

async fn fetch_subscription_content(
    manager: znet_client_core::capability::Manager,
    url: String,
    user_agent: String,
    validators: znet_client_capabilities::network::Validators,
) -> AppResult<SubscriptionFetch> {
    tauri::async_runtime::spawn_blocking(move || {
        fetch_subscription_conditional_blocking(&manager, &url, &user_agent, &validators)
    })
    .await
    .map_err(|_| AppError::internal("订阅读取工作线程中断，结果未确认"))?
}

#[cfg(test)]
fn fetch_subscription_content_blocking(
    manager: &znet_client_core::capability::Manager,
    url: &str,
    user_agent: &str,
) -> AppResult<SubscriptionFetch> {
    fetch_subscription_conditional_blocking(manager, url, user_agent, &Default::default())
}
fn fetch_subscription_conditional_blocking(
    manager: &znet_client_core::capability::Manager,
    url: &str,
    user_agent: &str,
    validators: &znet_client_capabilities::network::Validators,
) -> AppResult<SubscriptionFetch> {
    use znet_client_capabilities::network;
    let error = |error| AppError {
        code: "upstream_error",
        message: match error {
            znet_client_core::capability::Error::BudgetExceeded => {
                "订阅读取超出限制：正文最多 8 MiB，重定向最多 10 次"
            }
            znet_client_core::capability::Error::Expired
            | znet_client_core::capability::Error::Deadline => "订阅读取超时，请稍后重试",
            znet_client_core::capability::Error::InvalidRequest => {
                "订阅地址或请求参数无效：仅支持不含用户名和密码的 HTTP(S) 地址"
            }
            znet_client_core::capability::Error::PermissionDenied => {
                "订阅读取被访问策略拒绝，请检查地址及重定向目标"
            }
            znet_client_core::capability::Error::Busy => "当前网络任务较多，请稍后重试",
            znet_client_core::capability::Error::Cancelled
            | znet_client_core::capability::Error::Revoked => "订阅读取已停止",
            _ => "订阅网络请求失败，请检查连接后重试",
        }
        .to_owned(),
        details: None,
    };
    let lease = znet_client_capabilities::subscription::begin(manager).map_err(error)?;
    let response = network::get_conditional(
        &lease,
        url,
        user_agent,
        network::MAX_BODY_BYTES,
        &["subscription-userinfo", "etag", "last-modified"],
        validators,
    )
    .and_then(|resource| resource.take(&lease))
    .map_err(error)?;
    let userinfo = response
        .headers
        .get("subscription-userinfo")
        .map(String::as_str)
        .map(parse_subscription_userinfo)
        .unwrap_or_default();
    let response_validators = network::Validators {
        etag: response.headers.get("etag").cloned(),
        last_modified: response.headers.get("last-modified").cloned(),
    };
    if !conditional_sync::valid_validator(&response_validators.etag)
        || !conditional_sync::valid_validator(&response_validators.last_modified)
    {
        return Err(AppError::invalid_argument(
            "订阅服务器返回了无效条件请求字段，旧材料已保留",
        ));
    }
    if response.status == 304 && (validators.etag.is_some() || validators.last_modified.is_some()) {
        return Ok(SubscriptionFetch {
            content: String::new(),
            userinfo,
            not_modified: true,
            validators: network::Validators::default(),
        });
    }
    if response.status != 200 {
        return Err(AppError {
            code: "upstream_error",
            message: format!("subscription server returned HTTP {}", response.status),
            details: None,
        });
    }
    let content = String::from_utf8(response.body)
        .map_err(|_| AppError::invalid_argument("订阅正文不是有效 UTF-8，已保留旧材料"))?;
    Ok(SubscriptionFetch {
        content,
        userinfo,
        not_modified: false,
        validators: network::Validators {
            etag: response.headers.get("etag").cloned(),
            last_modified: response.headers.get("last-modified").cloned(),
        },
    })
}

/// Parsed `subscription-userinfo` header.
///
/// Format (clash convention):
/// `upload=NUM; download=NUM; total=NUM; expire=UNIX_SECONDS`
#[derive(Clone, Debug, Default)]
struct SubscriptionUserinfo {
    upload: Option<u64>,
    download: Option<u64>,
    total: Option<u64>,
    /// Expiry as a Unix timestamp in **seconds** (provider convention).
    expire_secs: Option<u64>,
}

impl SubscriptionUserinfo {
    /// Convert the header's seconds-based expiry to milliseconds,
    /// matching the rest of the model.
    fn expire_ms(&self) -> Option<u64> {
        self.expire_secs
            .filter(|secs| *secs > 0)
            .and_then(|secs| secs.checked_mul(1000))
    }
}

fn parse_subscription_userinfo(header: &str) -> SubscriptionUserinfo {
    let mut info = SubscriptionUserinfo::default();
    for pair in header.split(';') {
        let pair = pair.trim();
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let Ok(value) = value.trim().parse::<u64>() else {
            continue;
        };
        match key {
            "upload" => info.upload = Some(value),
            "download" => info.download = Some(value),
            "total" => info.total = Some(value),
            "expire" => info.expire_secs = Some(value),
            _ => {}
        }
    }
    info
}

#[derive(Clone, Debug)]
pub struct ParsedSubscriptionConfig {
    pub content: serde_json::Value,
    pub format: String,
    rule_providers: Vec<ClashRuleProvider>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClashRuleProvider {
    tag: String,
    url: String,
    update_interval_secs: Option<u64>,
}

pub fn parse_subscription_content(
    content: &str,
    format: &str,
) -> AppResult<ParsedSubscriptionConfig> {
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription response must not be empty",
        ));
    }

    let format = format.trim().to_ascii_lowercase();
    match format.as_str() {
        "" | "auto" => parse_auto_subscription_content(content),
        "zero" | "zero-base64-json" | "base64-json" | "znet-sink"
        | "znet-sink-base64" => parse_base64_json_subscription_content(content),
        "zero-json" => Err(AppError::invalid_argument(
            "plaintext Zero JSON subscriptions are not supported; use Base64 Zero JSON (format: zero)",
        )),
        "clash" | "clash-yaml" | "yaml" => parse_clash_yaml_subscription_content(content),
        "clash-base64-yaml" | "base64-yaml" => {
            parse_base64_clash_yaml_subscription_content(content)
        }
        _ => Err(AppError::invalid_argument(format!(
            "unsupported subscription format: {format}"
        ))),
    }
}

fn parse_auto_subscription_content(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    // 1. Plaintext Zero JSON is intentionally rejected at the external subscription boundary.
    if content.starts_with('{') || content.starts_with('[') {
        if let Ok(value) = serde_json::from_str::<Value>(content) {
            if looks_like_zero_config(&value) {
                return Err(AppError::invalid_argument(
                    "plaintext Zero JSON subscriptions are not supported; use Base64 Zero JSON (format: zero)",
                ));
            }
        }
    }

    // 2. Base64-encoded Zero JSON.
    if let Ok(parsed) = parse_base64_json_subscription_content(content) {
        return Ok(parsed);
    }

    // 3. Raw Clash YAML.
    if let Ok(parsed) = parse_clash_yaml_subscription_content(content) {
        return Ok(parsed);
    }

    // 4. Base64-encoded Clash YAML (common for clash subscriptions).
    if let Ok(parsed) = parse_base64_clash_yaml_subscription_content(content) {
        return Ok(parsed);
    }

    Err(AppError::invalid_argument(
        "subscription content did not match any supported format \
         (zero, clash)",
    ))
}

/// Heuristic: does this JSON object look like a Zero kernel config?
/// Avoids accepting arbitrary JSON in auto mode.
fn looks_like_zero_config(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    const KNOWN_KEYS: &[&str] = &[
        "outbounds",
        "outbound_groups",
        "route",
        "inbounds",
        "dns",
        "policy_groups",
        "policies",
    ];
    KNOWN_KEYS.iter().any(|key| object.contains_key(*key))
}

fn parse_base64_json_subscription_content(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let decoded = decode_base64(content)?;
    let decoded = String::from_utf8(decoded).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("subscription decoded content is not valid UTF-8: {error}"),
        details: None,
    })?;

    let content: serde_json::Value = serde_json::from_str(&decoded).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("subscription decoded JSON is invalid: {error}"),
        details: None,
    })?;
    if !content.is_object() {
        return Err(AppError::invalid_argument(
            "subscription decoded JSON must be an object",
        ));
    }

    Ok(ParsedSubscriptionConfig {
        content,
        format: "zero-base64-json".to_string(),
        rule_providers: Vec::new(),
    })
}

fn parse_clash_yaml_subscription_content(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let clash: Value = serde_yaml::from_str(content).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("subscription Clash YAML is invalid: {error}"),
        details: None,
    })?;

    let (content, rule_providers) = convert_clash_to_zero(&clash)?;
    Ok(ParsedSubscriptionConfig {
        content,
        format: "clash-yaml-converted".to_string(),
        rule_providers,
    })
}

fn parse_base64_clash_yaml_subscription_content(
    content: &str,
) -> AppResult<ParsedSubscriptionConfig> {
    let decoded = decode_base64(content)?;
    let decoded = String::from_utf8(decoded).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("subscription decoded content is not valid UTF-8: {error}"),
        details: None,
    })?;

    let clash: Value = serde_yaml::from_str(&decoded).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("subscription decoded Clash YAML is invalid: {error}"),
        details: None,
    })?;

    let (content, rule_providers) = convert_clash_to_zero(&clash)?;
    Ok(ParsedSubscriptionConfig {
        content,
        format: "clash-base64-yaml-converted".to_string(),
        rule_providers,
    })
}

fn count_proxy_nodes(content: &Value) -> u32 {
    let Some(outbounds) = content.get("outbounds").and_then(Value::as_array) else {
        return 0;
    };
    outbounds
        .iter()
        .filter(|node| {
            let protocol = resolve_outbound_protocol(node);
            is_countable_proxy(protocol)
        })
        .count() as u32
}

/// Outbound types that represent a usable proxy node rather than a
/// special endpoint or policy group.
fn is_countable_proxy(protocol: &str) -> bool {
    const GROUPS_AND_SPECIAL: &[&str] = &[
        "direct",
        "block",
        "dns",
        "selector",
        "urltest",
        "url_test",
        "fallback",
        "loadbalance",
        "load_balance",
        "relay",
    ];
    !GROUPS_AND_SPECIAL
        .iter()
        .any(|kind| protocol.eq_ignore_ascii_case(kind))
}

fn resolve_outbound_protocol(node: &Value) -> &str {
    node.get("protocol")
        .and_then(|p| p.get("type").and_then(|v| v.as_str()))
        .or_else(|| node.get("type").and_then(|v| v.as_str()))
        .or_else(|| node.get("protocol").and_then(|v| v.as_str()))
        .unwrap_or("unknown")
}

fn convert_clash_to_zero(clash: &Value) -> AppResult<(Value, Vec<ClashRuleProvider>)> {
    let root = clash.as_object().ok_or_else(|| {
        AppError::invalid_argument("subscription Clash YAML root must be an object")
    })?;

    let proxies = root
        .get("proxies")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AppError::invalid_argument("subscription Clash YAML must contain proxies")
        })?;

    let mut outbounds = Vec::new();
    outbounds.push(json!({ "tag": "direct", "protocol": { "type": "direct" } }));
    outbounds.push(json!({ "tag": "block", "protocol": { "type": "block" } }));
    outbounds.extend(proxies.iter().filter_map(convert_clash_proxy));

    // Collect every resolvable tag up front — both proxy node tags and
    // policy group names — so a group may reference another group (nested
    // groups, e.g. a `select` group pointing at an `url-test` group).
    // Without this, the referenced group's tag is unknown while each group
    // is being converted, so intra-group references get dropped (and a
    // group that references only other groups disappears entirely).
    let mut known_tags = outbounds
        .iter()
        .filter_map(|outbound| outbound.get("tag").and_then(Value::as_str))
        .map(ToString::to_string)
        .collect::<std::collections::BTreeSet<_>>();
    if let Some(groups) = root.get("proxy-groups").and_then(Value::as_array) {
        for group in groups {
            if let Some(name) = group.as_object().and_then(|o| string_field(o, "name")) {
                known_tags.insert(name);
            }
        }
    }

    let outbound_groups = root
        .get("proxy-groups")
        .and_then(Value::as_array)
        .map(|groups| {
            groups
                .iter()
                .filter_map(|group| convert_clash_proxy_group(group, &known_tags))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut rules = Vec::new();
    if let Some(source_rules) = root.get("rules") {
        let source_rules = source_rules
            .as_array()
            .ok_or_else(|| AppError::invalid_argument("subscription rules must be an array"))?;
        for (index, rule) in source_rules.iter().enumerate() {
            let parts = rule
                .as_str()
                .map(|raw| raw.split(',').map(str::trim).collect::<Vec<_>>())
                .unwrap_or_default();
            let is_final = parts
                .first()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("MATCH"));
            if is_final
                && parts.len() == 2
                && index + 1 == source_rules.len()
                && clash_match_outbound(rule, &known_tags).is_some()
            {
                continue;
            }
            if !is_final && parts.len() == 3 {
                if let Some(converted) = convert_clash_rule(rule, &known_tags) {
                    rules.push(converted);
                    continue;
                }
            }
            return Err(AppError::invalid_argument(format!(
                "订阅第 {} 条规则无法完整转换：不支持的规则类型、参数或目标；已拒绝导入以保留原路由策略", index + 1
            )));
        }
    }
    let referenced_rule_sets = rules
        .iter()
        .filter_map(|rule| {
            rule.get("condition")
                .and_then(|condition| condition.get("type"))
                .and_then(Value::as_str)
                .filter(|kind| *kind == "rule_set")
                .and_then(|_| rule.get("condition"))
                .and_then(|condition| condition.get("tag"))
                .and_then(Value::as_str)
        })
        .map(ToString::to_string)
        .collect::<std::collections::BTreeSet<_>>();
    let rule_providers = convert_clash_rule_providers(root, &referenced_rule_sets);
    let available_rule_sets = rule_providers
        .iter()
        .map(|provider| provider.tag.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let missing = referenced_rule_sets
        .difference(&available_rule_sets)
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(AppError::invalid_argument(format!(
            "subscription rule provider definitions are missing or unsupported: {}",
            missing.join(", ")
        )));
    }

    let final_outbound = root
        .get("rules")
        .and_then(Value::as_array)
        .and_then(|rules| {
            rules
                .iter()
                .rev()
                .find_map(|rule| clash_match_outbound(rule, &known_tags))
        })
        .unwrap_or_else(|| {
            outbound_groups
                .first()
                .and_then(|group| group.get("tag").and_then(Value::as_str))
                .unwrap_or("direct")
                .to_string()
        });

    Ok((
        json!({
            "outbounds": outbounds,
            "outbound_groups": outbound_groups,
            "route": {
                "rule_sets": [],
                "rules": rules,
                "final": { "type": "route", "outbound": final_outbound }
            }
        }),
        rule_providers,
    ))
}

fn convert_clash_rule_providers(
    root: &Map<String, Value>,
    referenced: &std::collections::BTreeSet<String>,
) -> Vec<ClashRuleProvider> {
    let Some(providers) = root.get("rule-providers").and_then(Value::as_object) else {
        for tag in referenced {
            warn_skipped_clash_rule_provider(tag, "rule-providers is missing");
        }
        return Vec::new();
    };

    let mut converted = Vec::with_capacity(referenced.len());
    for tag in referenced {
        let Some(provider) = providers.get(tag).and_then(Value::as_object) else {
            warn_skipped_clash_rule_provider(tag, "no matching rule-provider definition");
            continue;
        };
        let provider_type = string_field(provider, "type")
            .unwrap_or_else(|| "http".to_string())
            .to_ascii_lowercase();
        if provider_type != "http" {
            warn_skipped_clash_rule_provider(
                tag,
                &format!("unsupported provider type '{provider_type}'"),
            );
            continue;
        }
        let behavior = string_field(provider, "behavior")
            .unwrap_or_else(|| "classical".to_string())
            .to_ascii_lowercase();
        if behavior != "classical" {
            warn_skipped_clash_rule_provider(tag, &format!("unsupported behavior '{behavior}'"));
            continue;
        }
        let Some(url) = string_field(provider, "url") else {
            warn_skipped_clash_rule_provider(tag, "provider URL is missing");
            continue;
        };
        let update_interval_secs = provider
            .get("interval")
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|raw| raw.parse().ok()))
            })
            .filter(|seconds| *seconds > 0);
        converted.push(ClashRuleProvider {
            tag: tag.to_string(),
            url: normalize_clash_rule_provider_url(&url),
            update_interval_secs,
        });
    }
    converted
}

fn warn_skipped_clash_rule_provider(tag: &str, reason: &str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.rule_provider.definition_skipped",
        Some(json!({
            "ruleSetTag": tag,
            "reason": reason,
        })),
    );
}

fn normalize_clash_rule_provider_url(url: &str) -> String {
    // Older dler.io Clash templates used a path-compatible mirror for GitHub
    // raw content. That endpoint now returns 404 while the repository and the
    // same path remain available from GitHub's canonical raw origin.
    const DLER_RAW_PREFIX: &str = "https://raw.dler.io/";
    url.strip_prefix(DLER_RAW_PREFIX)
        .map(|path| format!("https://raw.githubusercontent.com/{path}"))
        .unwrap_or_else(|| url.to_string())
}

fn convert_clash_proxy(proxy: &Value) -> Option<Value> {
    let source = proxy.as_object()?;
    let tag = string_field(source, "name")?;
    let proxy_type = string_field(source, "type")?.to_ascii_lowercase();

    // Build the nested `protocol` object per Zero's strict serde schema.
    // Each protocol accepts only a specific field set; clash-only fields
    // (udp, alterId, tfo, …) and clash aliases (skip-cert-verify, uuid, …)
    // are normalized or dropped in the builders. See:
    // https://docs.zerodenet.org/project/config#outbounds
    let protocol = match proxy_type.as_str() {
        "ss" | "shadowsocks" => build_shadowsocks(source)?,
        "ssr" => build_shadowsocksr(source)?,
        "vmess" => build_vmess(source)?,
        "vless" => build_vless(source)?,
        "trojan" => build_trojan(source)?,
        "socks5" | "socks" => build_socks(source)?,
        "http" | "https" => build_http(source)?,
        "hysteria2" | "hysteria" => build_hysteria2(source)?,
        other => {
            // Unknown protocol — emit clash's own type tag so the kernel can
            // surface a clear "unsupported protocol" error instead of the node
            // silently disappearing from the outbound list.
            let mut p = Map::new();
            p.insert("type".to_string(), Value::String(other.to_string()));
            p
        }
    };

    let mut outbound = Map::new();
    outbound.insert("tag".to_string(), Value::String(tag));
    outbound.insert("protocol".to_string(), Value::Object(protocol));
    Some(Value::Object(outbound))
}

// ── per-protocol builders ──
//
// Each builder returns the inner `protocol` object. `server_port` and the
// TLS/transport helpers below normalize clash's flat fields into the shape
// Zero's serde expects.

fn server_port(source: &Map<String, Value>) -> Option<(String, u64)> {
    let server = string_field(source, "server")?;
    let port = source.get("port").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    })?;
    Some((server, port))
}

fn build_shadowsocks(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let cipher = string_field(s, "cipher").unwrap_or_else(|| "chacha20-ietf-poly1305".to_string());
    let mut p = Map::new();
    p.insert("type".to_string(), json!("shadowsocks"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    p.insert("cipher".to_string(), json!(cipher));
    Some(p)
}

fn build_shadowsocksr(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let cipher = string_field(s, "cipher").unwrap_or_else(|| "aes-256-cfb".to_string());
    let mut p = Map::new();
    p.insert("type".to_string(), json!("shadowsocksr"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    p.insert("cipher".to_string(), json!(cipher));
    if let Some(obfs) = string_field(s, "obfs") {
        p.insert("obfs".to_string(), json!(obfs));
    }
    if let Some(protocol) = string_field(s, "protocol") {
        p.insert("protocol".to_string(), json!(protocol));
    }
    if let Some(param) =
        string_field(s, "protocol-param").or_else(|| string_field(s, "protocol_param"))
    {
        p.insert("protocol_param".to_string(), json!(param));
    }
    Some(p)
}

fn build_trojan(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("trojan"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(sni) = resolve_sni(s) {
        p.insert("sni".to_string(), json!(sni));
    }
    if let Some(insecure) = resolve_insecure(s) {
        p.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(fp) = resolve_client_fingerprint(s) {
        p.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(p)
}

fn build_vmess(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let id = string_field(s, "uuid").or_else(|| string_field(s, "id"))?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vmess"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    if let Some(cipher) = string_field(s, "cipher") {
        p.insert("cipher".to_string(), json!(cipher));
    } else if s.get("alterId").or_else(|| s.get("alterid")).is_some() {
        // Clash vmess carries alterId; Zero is AEAD-only and normalizes
        // `cipher: auto` to its AEAD baseline.
        p.insert("cipher".to_string(), json!("auto"));
    }
    if let Some(tls) = build_tls(s) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    if let Some(ws) = build_ws(s) {
        p.insert("ws".to_string(), Value::Object(ws));
    }
    if let Some(grpc) = build_grpc(s) {
        p.insert("grpc".to_string(), Value::Object(grpc));
    }
    Some(p)
}

fn build_vless(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let id = string_field(s, "uuid").or_else(|| string_field(s, "id"))?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vless"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    if let Some(reality) = build_reality(s) {
        p.insert("reality".to_string(), Value::Object(reality));
    }
    if let Some(tls) = build_tls(s) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    if let Some(ws) = build_ws(s) {
        p.insert("ws".to_string(), Value::Object(ws));
    }
    Some(p)
}

fn build_socks(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("socks5"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    if let Some(username) = string_field(s, "username") {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = string_field(s, "password") {
        p.insert("password".to_string(), json!(password));
    }
    Some(p)
}

fn build_http(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("http"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    if let Some(username) = string_field(s, "username") {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = string_field(s, "password") {
        p.insert("password".to_string(), json!(password));
    }
    if s.get("tls").and_then(Value::as_bool) == Some(true) {
        p.insert("tls".to_string(), json!(true));
    }
    Some(p)
}

fn build_hysteria2(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let raw_type = string_field(s, "type").unwrap_or_default();
    let type_tag = if raw_type == "hysteria" {
        "hysteria"
    } else {
        "hysteria2"
    };
    let mut p = Map::new();
    p.insert("type".to_string(), json!(type_tag));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(insecure) = resolve_insecure(s) {
        p.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(fp) = resolve_client_fingerprint(s) {
        p.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(p)
}

// ── TLS / transport builders ──
//
// Clash spreads TLS across flat fields (sni, skip-cert-verify, alpn,
// disable-sni) and models transports as `ws-opts` / `grpc-opts` /
// `reality-opts`. Zero wants one nested object per outbound. Each builder
// returns None when no relevant fields are present so the caller can skip
// emitting an empty object.

fn build_tls(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let server_name = resolve_sni(s);
    let insecure = resolve_insecure(s);
    let alpn = s.get("alpn").and_then(Value::as_array).cloned();
    let disable_sni = s
        .get("disable-sni")
        .or_else(|| s.get("disable_sni"))
        .and_then(Value::as_bool);
    if server_name.is_none() && insecure.is_none() && alpn.is_none() && disable_sni.is_none() {
        return None;
    }
    let mut tls = Map::new();
    if let Some(server_name) = server_name {
        tls.insert("server_name".to_string(), json!(server_name));
    }
    if let Some(insecure) = insecure {
        tls.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(disable_sni) = disable_sni {
        tls.insert("disable_sni".to_string(), json!(disable_sni));
    }
    if let Some(alpn) = alpn {
        tls.insert("alpn".to_string(), Value::Array(alpn));
    }
    Some(tls)
}

fn build_ws(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let ws = s
        .get("ws-opts")
        .or_else(|| s.get("ws_opts"))
        .and_then(Value::as_object)?;
    let mut w = Map::new();
    if let Some(path) = string_field(ws, "path") {
        w.insert("path".to_string(), json!(path));
    }
    if let Some(headers) = ws.get("headers").and_then(Value::as_object).cloned() {
        w.insert("headers".to_string(), Value::Object(headers));
    }
    if w.is_empty() {
        return None;
    }
    Some(w)
}

fn build_grpc(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let grpc = s
        .get("grpc-opts")
        .or_else(|| s.get("grpc_opts"))
        .and_then(Value::as_object)?;
    let service = string_field(grpc, "grpc-service-name")
        .or_else(|| string_field(grpc, "grpc_service_name"))
        .or_else(|| string_field(grpc, "service-name"))
        .or_else(|| string_field(grpc, "serviceName"));
    let mut g = Map::new();
    if let Some(service) = service {
        g.insert("service_name".to_string(), json!(service));
    }
    if g.is_empty() {
        return None;
    }
    Some(g)
}

fn build_reality(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let r = s
        .get("reality-opts")
        .or_else(|| s.get("reality_opts"))
        .and_then(Value::as_object)?;
    let public_key = string_field(r, "public-key").or_else(|| string_field(r, "public_key"))?;
    let mut reality = Map::new();
    reality.insert("public_key".to_string(), json!(public_key));
    if let Some(short_id) = string_field(r, "short-id").or_else(|| string_field(r, "short_id")) {
        reality.insert("short_id".to_string(), json!(short_id));
    }
    let server_name = string_field(r, "server-name")
        .or_else(|| string_field(r, "server_name"))
        .or_else(|| resolve_sni(s));
    if let Some(server_name) = server_name {
        reality.insert("server_name".to_string(), json!(server_name));
    }
    Some(reality)
}

fn resolve_sni(s: &Map<String, Value>) -> Option<String> {
    string_field(s, "sni")
        .or_else(|| string_field(s, "servername"))
        .or_else(|| string_field(s, "server-name"))
}

fn resolve_insecure(s: &Map<String, Value>) -> Option<bool> {
    s.get("skip-cert-verify")
        .or_else(|| s.get("skip_cert_verify"))
        .or_else(|| s.get("insecure"))
        .and_then(Value::as_bool)
}

fn resolve_client_fingerprint(s: &Map<String, Value>) -> Option<String> {
    string_field(s, "client-fingerprint")
        .or_else(|| string_field(s, "client_fingerprint"))
        .or_else(|| string_field(s, "fingerprint"))
}

fn convert_clash_proxy_group(
    group: &Value,
    known_tags: &std::collections::BTreeSet<String>,
) -> Option<Value> {
    let source = group.as_object()?;
    let tag = string_field(source, "name")?;
    let group_type = string_field(source, "type")
        .unwrap_or_else(|| "select".to_string())
        .to_ascii_lowercase();

    let members: Vec<Value> = source
        .get("proxies")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|t| normalize_outbound_ref(t, known_tags))
        .map(Value::String)
        .collect();
    if members.is_empty() {
        return None;
    }

    let mapped_type = match group_type.as_str() {
        "url-test" => "url_test",
        "fallback" => "fallback",
        "load-balance" => "load_balance",
        "relay" => "relay",
        _ => "selector",
    };

    // Zero's `relay` group carries its chain under `proxies`; every other
    // group type uses `outbounds`. Both are populated from clash's `proxies`.
    let members_key = if mapped_type == "relay" {
        "proxies"
    } else {
        "outbounds"
    };

    let mut converted = Map::new();
    converted.insert("tag".to_string(), Value::String(tag));
    converted.insert("type".to_string(), Value::String(mapped_type.to_string()));
    converted.insert(members_key.to_string(), Value::Array(members));

    match mapped_type {
        "url_test" => {
            if let Some(url) = source.get("url") {
                converted.insert("url".to_string(), url.clone());
            }
            if let Some(interval) = source.get("interval") {
                converted.insert("interval_seconds".to_string(), interval.clone());
            }
        }
        "load_balance" => {
            if let Some(strategy) = string_field(source, "strategy") {
                converted.insert("strategy".to_string(), Value::String(strategy));
            }
        }
        _ => {}
    }

    Some(Value::Object(converted))
}

fn convert_clash_rule(
    rule: &Value,
    known_tags: &std::collections::BTreeSet<String>,
) -> Option<Value> {
    let raw = rule.as_str()?.trim();
    let parts = raw.split(',').map(str::trim).collect::<Vec<_>>();
    if parts.len() < 2 {
        return None;
    }

    let rule_type = parts[0].to_ascii_uppercase();
    if rule_type == "MATCH" {
        return None;
    }

    let outbound = normalize_outbound_ref(parts.last()?, known_tags)?;

    let value = parts.get(1)?.to_string();
    let condition = match rule_type.as_str() {
        "DOMAIN" => json!({ "type": "domain_regex", "values": [exact_domain_regex(&value)] }),
        "DOMAIN-SUFFIX" => json!({ "type": "domain", "values": [value] }),
        "DOMAIN-KEYWORD" => json!({ "type": "domain_keyword", "values": [value] }),
        "IP-CIDR" | "IP-CIDR6" => json!({ "type": "ip", "values": [value] }),
        "GEOIP" => json!({ "type": "geoip", "values": [value] }),
        "RULE-SET" => json!({ "type": "rule_set", "tag": value }),
        _ => return None,
    };

    Some(json!({
        "condition": condition,
        "action": { "type": "route", "outbound": outbound }
    }))
}

fn exact_domain_regex(domain: &str) -> String {
    let mut escaped = String::with_capacity(domain.len() + 8);
    escaped.push_str("(?i)^");
    for character in domain.chars() {
        if matches!(
            character,
            '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '\\'
        ) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped.push('$');
    escaped
}

fn clash_match_outbound(
    rule: &Value,
    known_tags: &std::collections::BTreeSet<String>,
) -> Option<String> {
    let raw = rule.as_str()?.trim();
    let parts = raw.split(',').map(str::trim).collect::<Vec<_>>();
    if parts
        .first()
        .is_some_and(|part| part.eq_ignore_ascii_case("MATCH"))
    {
        return normalize_outbound_ref(parts.last()?, known_tags);
    }
    None
}

fn normalize_outbound_ref(
    tag: &str,
    known_tags: &std::collections::BTreeSet<String>,
) -> Option<String> {
    let trimmed = tag.trim();
    if known_tags.contains(trimmed) {
        return Some(trimmed.to_string());
    }

    match trimmed.to_ascii_uppercase().as_str() {
        "DIRECT" | "PASS" => Some("direct".to_string()),
        "REJECT" => Some("block".to_string()),
        other => {
            crate::services::file_logger::emit(
                "warn",
                "subscription",
                &format!("drop unknown outbound ref: {other}"),
                None,
            );
            None
        }
    }
}

fn string_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

// Per-protocol outbound construction lives in the `build_*` functions above.
// Zero's strict serde needs an explicit field set per protocol, so a generic
// key map is not enough — each protocol builds its own object.

fn decode_base64(content: &str) -> AppResult<Vec<u8>> {
    let compact = content.split_whitespace().collect::<String>();
    if compact.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription response must not be empty",
        ));
    }

    let padded = pad_base64(&compact);
    general_purpose::STANDARD
        .decode(&padded)
        .or_else(|_| general_purpose::URL_SAFE.decode(&padded))
        .map_err(|error| AppError {
            code: "invalid_argument",
            message: format!("subscription response must be base64 encoded: {error}"),
            details: None,
        })
}

fn pad_base64(content: &str) -> String {
    let mut padded = content.to_string();
    let remainder = padded.len() % 4;
    if remainder != 0 {
        padded.extend(std::iter::repeat_n('=', 4 - remainder));
    }
    padded
}

fn prepare_synced_proxy_config_upsert(
    state: &AppState,
    subscription: &SubscriptionProfile,
    target_proxy_config_id: &str,
    mut parsed: ParsedSubscriptionConfig,
) -> AppResult<ProxyConfigUpsert> {
    let existing_profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.id == target_proxy_config_id)
        .cloned();
    let existing_active = existing_profile
        .as_ref()
        .is_some_and(|profile| profile.active);
    if parsed.format.contains("clash") {
        let (host, port) = {
            let config = lock(state.app_config(), "app_config")?;
            (config.local_proxy.host.clone(), config.local_proxy.port)
        };
        ensure_clash_local_inbound(
            &mut parsed.content,
            existing_profile
                .as_ref()
                .and_then(|profile| profile.content.as_ref()),
            &host,
            port,
        )?;
    }
    // A sync replaces the generated proxy config. Reapply choices that are
    // still valid before hot-loading it; stale choices are omitted, which
    // makes Zero fall back to the selector's first member.
    let mut selections = subscription.policy_selections.clone();
    if let Some(profile) = existing_profile.as_ref() {
        selections.extend(profile.policy_selections.clone());
    }
    crate::services::policy_selection::apply_selections(&mut parsed.content, &selections);
    Ok(build_synced_proxy_config_upsert(
        subscription,
        target_proxy_config_id,
        parsed.content,
        existing_active,
    ))
}

fn build_synced_proxy_config_upsert(
    subscription: &SubscriptionProfile,
    target_proxy_config_id: &str,
    content: Value,
    active: bool,
) -> ProxyConfigUpsert {
    ProxyConfigUpsert {
        id: Some(target_proxy_config_id.to_string()),
        name: subscription.name.clone(),
        kernel: Some(subscription.kernel.clone()),
        // `ParsedSubscriptionConfig::format` describes how the source was
        // decoded or converted. At this point the payload is already a JSON
        // value, and proxy profiles deliberately accept only JSON.
        format: Some("json".to_string()),
        path: Some(subscription.url.clone()),
        content: Some(content),
        active: Some(active),
    }
}

fn ensure_clash_local_inbound(
    content: &mut Value,
    existing_content: Option<&Value>,
    host: &str,
    port: u16,
) -> AppResult<()> {
    let object = content.as_object_mut().ok_or_else(|| {
        AppError::invalid_argument("converted Clash subscription must produce an object")
    })?;
    if object
        .get("inbounds")
        .and_then(Value::as_array)
        .is_some_and(|inbounds| !inbounds.is_empty())
    {
        return Ok(());
    }

    let inbounds = existing_content
        .and_then(|existing| existing.get("inbounds"))
        .and_then(Value::as_array)
        .filter(|inbounds| {
            inbounds.iter().any(|inbound| {
                crate::services::proxy_config::extract_local_proxy(&json!({
                    "inbounds": [inbound]
                }))
                .is_some()
            })
        })
        .cloned()
        .unwrap_or_else(|| {
            vec![json!({
                "tag": "mixed-in",
                "listen": { "address": host, "port": port },
                "protocol": { "type": "mixed" }
            })]
        });
    object.insert("inbounds".to_string(), Value::Array(inbounds));
    Ok(())
}

fn synced_source_candidate(
    previous: &SubscriptionProfile,
    target_proxy_config_id: &str,
    content: Option<&Value>,
    metadata: &SyncMetadata,
    synced_at_unix_ms: u64,
) -> SubscriptionProfile {
    let mut source = previous.clone();
    source.target_proxy_config_id = Some(target_proxy_config_id.into());
    if let Some(content) = content {
        crate::services::policy_selection::retain_valid_selections(
            &mut source.policy_selections,
            content,
        );
    }
    source.last_sync_at_unix_ms = Some(synced_at_unix_ms);
    source.last_error = None;
    source.updated_at_unix_ms = synced_at_unix_ms;
    source.node_count = metadata.node_count;
    source.upload_bytes = metadata.upload_bytes;
    source.download_bytes = metadata.download_bytes;
    source.total_bytes = metadata.total_bytes;
    source.expire_at_unix_ms = metadata.expire_at_unix_ms;
    source
}

fn update_sync_success(
    state: &AppState,
    id: &str,
    target_proxy_config_id: String,
    metadata: SyncMetadata,
    synced_at_unix_ms: u64,
) -> AppResult<SubscriptionProfile> {
    let mut profiles = lock(state.proxy_configs(), "proxy_config")?;
    let mut next_profiles = profiles.clone();
    let synced_content = profiles
        .iter()
        .find(|profile| profile.id == target_proxy_config_id)
        .and_then(|profile| profile.content.clone());
    let mut subscriptions = lock(state.subscriptions(), "subscription")?;
    let mut next = subscriptions.clone();
    let subscription = next
        .iter_mut()
        .find(|profile| profile.id == id)
        .ok_or_else(|| AppError::not_found("subscription", id.to_string()))?;

    *subscription = synced_source_candidate(
        subscription,
        &target_proxy_config_id,
        synced_content.as_ref(),
        &metadata,
        synced_at_unix_ms,
    );
    let updated = subscription.clone();
    // A formerly unlinked source may already own legacy choices. Publish its
    // new association and the inherited configuration preferences together.
    crate::services::policy_selection::inherit_legacy_selections(&mut next_profiles, &next);
    domain_store::save_relational_data(&next_profiles, &next)?;
    *profiles = next_profiles;
    *subscriptions = next;

    Ok(updated)
}

fn update_sync_error(state: &AppState, id: &str, message: &str) -> AppResult<()> {
    let mut subscriptions = lock(state.subscriptions(), "subscription")?;
    let mut next = subscriptions.clone();
    if let Some(subscription) = next.iter_mut().find(|profile| profile.id == id) {
        subscription.last_error = Some(message.to_string());
        subscription.updated_at_unix_ms = now_unix_ms();
        domain_store::save_subscriptions(&next)?;
        *subscriptions = next;
    }

    Ok(())
}

// ── Auto-sync scheduler ──

/// Spawn the background auto-sync loop. Runs for the lifetime of the
/// app: every [`AUTO_SYNC_TICK_SECONDS`] it re-syncs any subscription
/// that is `enabled`, has an `update_interval_secs`, and is overdue.
pub fn spawn_auto_sync_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Warmup: let the kernel / network come up before the first pass.
        tokio::time::sleep(Duration::from_secs(AUTO_SYNC_WARMUP_SECONDS)).await;
        let manager = app.state::<AppState>().capabilities().clone();
        let (mut retry_states, mut revision) = match crate::services::schedule_store::load::<
            HashMap<String, AutoSyncRetryState>,
        >(manager.clone(), "subscriptions")
        .await
        {
            Ok(value) => value,
            Err(error) => {
                logs::znet_host_log_fields(
                    app.state::<AppState>().inner(),
                    HostEvent::Subscription(ScheduleEvent::StorageLoadFailed),
                    LogLevel::Error,
                    error.message,
                    json!({"operation":"scheduler_storage","scheduler":"subscriptions"}),
                );
                return;
            }
        };

        loop {
            run_auto_sync_pass(&app, &mut retry_states).await;
            if let Err(error) = crate::services::schedule_store::save(
                manager.clone(),
                "subscriptions",
                &retry_states,
                &mut revision,
            )
            .await
            {
                logs::znet_host_log_fields(
                    app.state::<AppState>().inner(),
                    HostEvent::Subscription(ScheduleEvent::StorageSaveFailed),
                    LogLevel::Error,
                    error.message,
                    json!({"operation":"scheduler_storage","scheduler":"subscriptions"}),
                );
                return;
            }
            tokio::time::sleep(Duration::from_secs(AUTO_SYNC_TICK_SECONDS)).await;
        }
    });
}

async fn run_auto_sync_pass(
    app: &AppHandle,
    retry_states: &mut HashMap<String, AutoSyncRetryState>,
) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };

    let now = now_unix_ms();
    let due = match collect_due_subscription_attempts(state.inner(), retry_states, now) {
        Ok(attempts) => attempts,
        Err(error) => {
            logs::znet_host_log_fields(
                state.inner(),
                HostEvent::Subscription(ScheduleEvent::CollectDueFailed),
                LogLevel::Warn,
                format!(
                    "subscription auto-sync: failed to collect due subscriptions: {}",
                    error.message
                ),
                json!({
                    "schema": "znet.subscription-sync.v1",
                    "operation": "collect_due",
                    "errorCode": error.code,
                    "errorMessage": error.message,
                }),
            );
            return;
        }
    };

    if due.is_empty() {
        return;
    }

    for attempt in due {
        let attempt_label = match &attempt.kind {
            AutoSyncAttemptKind::Initial => "scheduled attempt".to_string(),
            AutoSyncAttemptKind::Retry { number } => {
                format!("retry {number}/{AUTO_SYNC_MAX_RETRIES}")
            }
        };
        match sync_by_id(app, state.inner(), &attempt.id, true).await {
            Ok(profile) => {
                retry_states.remove(&attempt.id);
                logs::znet_host_log_fields(
                    state.inner(),
                    HostEvent::Subscription(ScheduleEvent::Succeeded),
                    LogLevel::Info,
                    format!(
                        "subscription auto-sync: refreshed '{}' ({} nodes)",
                        profile.name,
                        profile.node_count.unwrap_or(0)
                    ),
                    json!({
                        "schema": "znet.subscription-sync.v1",
                        "operation": "auto_sync",
                        "subscriptionId": attempt.id,
                        "subscriptionName": profile.name,
                        "attempt": attempt_label,
                        "outcome": "success",
                        "nodeCount": profile.node_count.unwrap_or(0),
                    }),
                );
            }
            Err(error) if error.code == "conflict" => {
                logs::znet_host_log_fields(
                    state.inner(),
                    HostEvent::Subscription(ScheduleEvent::SkippedConflict),
                    LogLevel::Debug,
                    format!(
                        "subscription auto-sync: skipped '{}' because another sync is already running",
                        attempt.name
                    ),
                    json!({
                        "schema": "znet.subscription-sync.v1",
                        "operation": "auto_sync",
                        "subscriptionId": attempt.id,
                        "subscriptionName": attempt.name,
                        "attempt": attempt_label,
                        "outcome": "skipped_conflict",
                    }),
                );
            }
            Err(error) => {
                let disposition = record_auto_sync_failure(retry_states, &attempt, now_unix_ms());
                let (message, retry_number, delay_secs, retry_exhausted) = match disposition {
                    AutoSyncFailureDisposition::RetryScheduled {
                        retry_number,
                        delay_secs,
                        ..
                    } => (
                        format!(
                            "subscription auto-sync: '{}' {attempt_label} failed: {}; retry {retry_number}/{AUTO_SYNC_MAX_RETRIES} in {delay_secs}s",
                            attempt.name, error.message,
                        ),
                        retry_number,
                        delay_secs,
                        false,
                    ),
                    AutoSyncFailureDisposition::RetryLimitReached { cooldown_secs, .. } => (
                        format!(
                            "subscription auto-sync: '{}' {attempt_label} failed after {AUTO_SYNC_MAX_RETRIES} retries: {}; automatic retries paused for {cooldown_secs}s",
                            attempt.name, error.message,
                        ),
                        AUTO_SYNC_MAX_RETRIES,
                        cooldown_secs,
                        true,
                    ),
                };
                logs::znet_host_log_fields(
                    state.inner(),
                    HostEvent::Subscription(if retry_exhausted {
                        ScheduleEvent::RetryLimitReached
                    } else {
                        ScheduleEvent::RetryScheduled
                    }),
                    LogLevel::Warn,
                    message,
                    json!({
                        "schema": "znet.subscription-sync.v1",
                        "operation": "auto_sync",
                        "subscriptionId": attempt.id,
                        "subscriptionName": attempt.name,
                        "attempt": attempt_label,
                        "outcome": "failure",
                        "errorCode": error.code,
                        "errorMessage": error.message,
                        "retryNumber": retry_number,
                        "retryLimit": AUTO_SYNC_MAX_RETRIES,
                        "nextDelaySecs": delay_secs,
                        "retryExhausted": retry_exhausted,
                    }),
                );
            }
        }
    }
}

/// Identify subscriptions that are enabled, have an auto-sync
/// interval, and whose last sync predates the interval window.
#[cfg(test)]
pub(crate) fn collect_due_subscription_ids(state: &AppState) -> AppResult<Vec<String>> {
    let mut retry_states = HashMap::new();
    Ok(
        collect_due_subscription_attempts(state, &mut retry_states, now_unix_ms())?
            .into_iter()
            .map(|attempt| attempt.id)
            .collect(),
    )
}

fn collect_due_subscription_attempts(
    state: &AppState,
    retry_states: &mut HashMap<String, AutoSyncRetryState>,
    now_unix_ms: u64,
) -> AppResult<Vec<DueSubscription>> {
    let subscriptions = lock(state.subscriptions(), "subscription")?;

    // Drop retry state when a subscription is removed, disabled, switched to
    // manual mode, or successfully synced outside this scheduler.
    retry_states.retain(|id, retry| {
        subscriptions.iter().any(|profile| {
            profile.id == *id
                && profile.enabled
                && profile.managed_source.is_none()
                && profile.update_interval_secs.is_some()
                && profile.last_sync_at_unix_ms == retry.cycle_last_sync_at_unix_ms
        })
    });

    let mut reset_cycles = Vec::new();
    let mut due = Vec::new();

    for profile in subscriptions.iter() {
        if !scheduled(profile) {
            continue;
        }
        if is_in_flight(state.subscription_syncs(), &profile.id)? {
            continue;
        }
        let Some(interval_secs) = profile.update_interval_secs else {
            continue;
        };

        let kind = if let Some(retry) = retry_states.get(&profile.id) {
            if now_unix_ms < retry.next_attempt_at_unix_ms {
                continue;
            }

            if retry.failed_attempts > AUTO_SYNC_MAX_RETRIES {
                // The cooldown after an exhausted cycle has elapsed. Start a
                // fresh bounded cycle instead of carrying the old budget on.
                reset_cycles.push(profile.id.clone());
                AutoSyncAttemptKind::Initial
            } else {
                AutoSyncAttemptKind::Retry {
                    number: retry.failed_attempts,
                }
            }
        } else {
            let interval_ms = interval_secs.saturating_mul(1_000);
            let due_at = profile
                .last_sync_at_unix_ms
                .unwrap_or(0)
                .saturating_add(interval_ms);
            if now_unix_ms < due_at {
                continue;
            }
            AutoSyncAttemptKind::Initial
        };

        due.push(DueSubscription {
            id: profile.id.clone(),
            name: profile.name.clone(),
            interval_secs,
            last_sync_at_unix_ms: profile.last_sync_at_unix_ms,
            kind,
        });
    }

    for id in reset_cycles {
        retry_states.remove(&id);
    }

    Ok(due)
}

fn auto_sync_retry_delay_secs(retry_number: u32) -> u64 {
    znet_client_core::scheduling::retry_delay_seconds(
        retry_number,
        AUTO_SYNC_RETRY_BASE_SECONDS,
        AUTO_SYNC_RETRY_MAX_SECONDS,
    )
}

fn record_auto_sync_failure(
    retry_states: &mut HashMap<String, AutoSyncRetryState>,
    attempt: &DueSubscription,
    failed_at_unix_ms: u64,
) -> AutoSyncFailureDisposition {
    let failed_attempts = retry_states
        .get(&attempt.id)
        .map(|retry| retry.failed_attempts)
        .unwrap_or(0)
        .saturating_add(1);

    if failed_attempts <= AUTO_SYNC_MAX_RETRIES {
        let delay_secs = auto_sync_retry_delay_secs(failed_attempts);
        let next_attempt_at_unix_ms =
            failed_at_unix_ms.saturating_add(delay_secs.saturating_mul(1_000));
        retry_states.insert(
            attempt.id.clone(),
            AutoSyncRetryState {
                failed_attempts,
                next_attempt_at_unix_ms,
                cycle_last_sync_at_unix_ms: attempt.last_sync_at_unix_ms,
            },
        );
        AutoSyncFailureDisposition::RetryScheduled {
            retry_number: failed_attempts,
            delay_secs,
            next_attempt_at_unix_ms,
        }
    } else {
        // Once the retry budget is exhausted, wait for one normal update
        // interval before allowing a fresh bounded cycle.
        let cooldown_secs = attempt.interval_secs.max(AUTO_SYNC_TICK_SECONDS);
        let next_cycle_at_unix_ms =
            failed_at_unix_ms.saturating_add(cooldown_secs.saturating_mul(1_000));
        retry_states.insert(
            attempt.id.clone(),
            AutoSyncRetryState {
                failed_attempts,
                next_attempt_at_unix_ms: next_cycle_at_unix_ms,
                cycle_last_sync_at_unix_ms: attempt.last_sync_at_unix_ms,
            },
        );
        AutoSyncFailureDisposition::RetryLimitReached {
            cooldown_secs,
            next_cycle_at_unix_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_pending_and_confirmed_errors_never_restore_rule_history() {
        for phase in [
            SyncPublicationPhase::Publishing,
            SyncPublicationPhase::Published,
        ] {
            let result: AppResult<()> = finish_sync_publication(
                Err(AppError {
                    code: "subscription_local_recovery_pending",
                    message: "pending".into(),
                    details: None,
                }),
                phase,
                || {
                    panic!("an uncertain dispatch or completed publication must retain exact rule history")
                },
            );
            assert_eq!(
                result.unwrap_err().code,
                "subscription_local_recovery_pending"
            );
        }
        let calls = std::cell::Cell::new(0);
        let result: AppResult<()> = finish_sync_publication(
            Err(AppError::invalid_argument(
                "pre-publication validation rejected",
            )),
            SyncPublicationPhase::Preparing,
            || {
                calls.set(calls.get() + 1);
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().code, "invalid_argument");
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn subscription_rule_rollback_failure_preserves_code_without_private_details() {
        let result: AppResult<()> = finish_sync_publication(
            Err(AppError::invalid_argument("candidate rejected")),
            SyncPublicationPhase::Preparing,
            || Err(AppError::internal("secret-canary/private-path")),
        );
        let error = result.unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert_eq!(
            error.details.as_ref().unwrap()["ruleSetRollback"]["succeeded"],
            false
        );
        assert!(!serde_json::to_string(&error)
            .unwrap()
            .contains("secret-canary"));
    }

    #[test]
    fn managed_subscription_identity_is_stable_and_provider_namespaced() {
        let first = managed_subscription_ids(
            "org.zerodenet.connect.znet-sink",
            "https://panel.example.com",
            "primary",
        );
        assert_eq!(
            first,
            managed_subscription_ids(
                "org.zerodenet.connect.znet-sink",
                "https://panel.example.com",
                "primary",
            )
        );
        assert_ne!(
            first,
            managed_subscription_ids(
                "org.zerodenet.connect.znet-sink",
                "https://other.example.com",
                "primary",
            )
        );
        assert!(first.0.starts_with("managed-"));
        assert!(first.1.starts_with("managed-config-"));
    }

    #[test]
    fn managed_usage_refresh_changes_only_owned_metadata() {
        let owner = managed_source("org.example.plugin", "primary", Some("same-revision"));
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let mut profile = subscription_with_target(&id, Some(&config_id));
        profile.managed_source = Some(owner.clone());
        profile.node_count = Some(19);
        profile.last_sync_at_unix_ms = Some(10);
        let usage = ManagedSubscriptionUsage {
            used_bytes: 375,
            total_bytes: 1000,
            expire_at_unix_ms: 1_800_000_000_000,
        };
        let (next, updated) =
            stage_managed_metadata(&[profile.clone()], &id, &owner, &usage, 20).unwrap();
        assert_eq!(next.len(), 1);
        assert_eq!(updated.used_bytes, Some(375));
        assert_eq!(updated.total_bytes, Some(1000));
        assert_eq!(updated.expire_at_unix_ms, Some(1_800_000_000_000));
        assert_eq!(updated.node_count, profile.node_count);
        assert_eq!(updated.last_sync_at_unix_ms, profile.last_sync_at_unix_ms);
        assert_eq!(
            updated.target_proxy_config_id,
            profile.target_proxy_config_id
        );
        assert_eq!(updated.managed_source, profile.managed_source);

        let exhausted = ManagedSubscriptionUsage {
            used_bytes: 1200,
            ..usage.clone()
        };
        let (_, exhausted_profile) =
            stage_managed_metadata(&[profile.clone()], &id, &owner, &exhausted, 21).unwrap();
        assert_eq!(exhausted_profile.used_bytes, Some(1200));
        assert_eq!(exhausted_profile.total_bytes, Some(1000));

        let foreign = managed_source("org.other.plugin", "primary", None);
        assert_eq!(
            stage_managed_metadata(&[profile.clone()], &id, &foreign, &usage, 30)
                .unwrap_err()
                .code,
            "conflict"
        );
        let mut manual = profile.clone();
        manual.managed_source = None;
        assert_eq!(
            stage_managed_metadata(&[manual], &id, &owner, &usage, 30)
                .unwrap_err()
                .code,
            "conflict"
        );

        assert_eq!(
            stage_managed_metadata(&[], &id, &owner, &usage, 30)
                .unwrap_err()
                .code,
            "not_found"
        );

        for mismatched in [
            managed_source("org.example.plugin", "other-provider", None),
            ManagedSubscriptionSource {
                remote_subscription_id: "other-remote".into(),
                ..owner.clone()
            },
        ] {
            assert_eq!(
                stage_managed_metadata(&[profile.clone()], &id, &mismatched, &usage, 30)
                    .unwrap_err()
                    .code,
                "conflict"
            );
        }
    }

    #[test]
    fn managed_usage_input_is_strict_and_field_specific() {
        let valid = || ManagedSubscriptionMetadataUpdate {
            plugin_id: "org.example.plugin".into(),
            provider_id: "https://example.com".into(),
            remote_subscription_id: "1".into(),
            usage: ManagedSubscriptionUsage {
                used_bytes: 123,
                total_bytes: 1000,
                expire_at_unix_ms: 1_800_000_000_000,
            },
        };
        assert!(validate_managed_metadata_input(valid()).is_ok());

        let mut invalid = valid();
        invalid.provider_id = "http://example.com".into();
        assert_eq!(
            validate_managed_metadata_input(invalid)
                .unwrap_err()
                .details
                .unwrap()["fieldPath"],
            "providerId"
        );
        let mut invalid = valid();
        invalid.remote_subscription_id = "foreign/id".into();
        assert_eq!(
            validate_managed_metadata_input(invalid)
                .unwrap_err()
                .details
                .unwrap()["fieldPath"],
            "remoteSubscriptionId"
        );
        let mut invalid = valid();
        invalid.usage.total_bytes = 0;
        assert_eq!(
            validate_managed_metadata_input(invalid)
                .unwrap_err()
                .details
                .unwrap()["fieldPath"],
            "usage.totalBytes"
        );
        let mut invalid = valid();
        invalid.usage.expire_at_unix_ms = 9_007_199_254_740_992;
        assert_eq!(
            validate_managed_metadata_input(invalid)
                .unwrap_err()
                .details
                .unwrap()["fieldPath"],
            "usage.expireAtUnixMs"
        );
    }

    #[test]
    fn managed_usage_persistence_failure_does_not_change_memory_snapshot() {
        let owner = managed_source("org.example.plugin", "primary", Some("rev-1"));
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let mut profile = subscription_with_target(&id, Some(&config_id));
        profile.managed_source = Some(owner.clone());
        profile.used_bytes = Some(5);
        profile.total_bytes = Some(10);
        profile.expire_at_unix_ms = Some(20);
        let previous = vec![profile.clone()];
        let error = commit_managed_metadata(
            &previous,
            &id,
            &owner,
            &ManagedSubscriptionUsage {
                used_bytes: 375,
                total_bytes: 1000,
                expire_at_unix_ms: 1_800_000_000_000,
            },
            30,
            |_| Err(AppError::internal("injected persistence failure")),
        )
        .unwrap_err();
        assert_eq!(error.code, "internal");
        assert_eq!(previous[0].used_bytes, profile.used_bytes);
        assert_eq!(previous[0].total_bytes, profile.total_bytes);
        assert_eq!(previous[0].expire_at_unix_ms, profile.expire_at_unix_ms);
        assert_eq!(previous[0].updated_at_unix_ms, profile.updated_at_unix_ms);
    }

    #[test]
    fn managed_subscription_removal_is_limited_to_the_owning_plugin() {
        let owner = managed_source("org.example.plugin", "primary", None);
        let (subscription_id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let mut profile = subscription_with_target(&subscription_id, Some(&config_id));
        profile.managed_source = Some(owner.clone());
        let state = AppState::with_domain_data(
            Default::default(),
            vec![proxy_profile(&config_id, true, Some(owner))],
            vec![profile.clone()],
            vec![],
            vec![],
        );
        assert!(ensure_managed_subscription_owner(&state, &profile, "org.example.plugin").is_ok());
        let error =
            ensure_managed_subscription_owner(&state, &profile, "org.other.plugin").unwrap_err();
        assert_eq!(error.code, "conflict");
    }

    #[test]
    fn first_managed_apply_stages_subscription_on_empty_database() {
        let owner = managed_source("org.example.plugin", "primary", Some("r1"));
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let (next, profile, update) = stage_managed_subscription(
            &[],
            &id,
            &config_id,
            &owner,
            "Panel",
            "Primary",
            "zero",
            10,
        )
        .unwrap();
        ensure_managed_config_available(&[], &config_id, &owner, update).unwrap();
        assert!(!update);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].id, profile.id);
        assert_eq!(
            profile.target_proxy_config_id.as_deref(),
            Some(config_id.as_str())
        );
        assert_eq!(profile.name, "Panel / Primary");
    }

    #[test]
    fn first_managed_apply_preserves_existing_manual_subscription() {
        let manual = subscription_with_target("manual", Some("manual-config"));
        let owner = managed_source("org.example.plugin", "primary", None);
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let (next, _, _) = stage_managed_subscription(
            std::slice::from_ref(&manual),
            &id,
            &config_id,
            &owner,
            "Panel",
            "Primary",
            "zero",
            10,
        )
        .unwrap();
        assert_eq!(next.len(), 2);
        assert_eq!(next[0].id, manual.id);
        assert!(next[0].managed_source.is_none());
    }

    #[test]
    fn same_name_manual_subscription_is_not_claimed() {
        let mut manual = subscription_with_target("manual", None);
        manual.name = "Panel / Primary".into();
        let owner = managed_source("org.example.plugin", "primary", None);
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let (next, managed, _) = stage_managed_subscription(
            std::slice::from_ref(&manual),
            &id,
            &config_id,
            &owner,
            "Panel",
            "Primary",
            "zero",
            10,
        )
        .unwrap();
        assert_eq!(next.len(), 2);
        assert_ne!(manual.id, managed.id);
        assert!(next[0].managed_source.is_none());
    }

    #[test]
    fn same_url_manual_subscription_is_not_claimed() {
        let mut manual = subscription_with_target("manual", None);
        manual.url = "https://panel.example.com".into();
        let owner = managed_source("org.example.plugin", "primary", None);
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let (next, managed, _) = stage_managed_subscription(
            std::slice::from_ref(&manual),
            &id,
            &config_id,
            &owner,
            "Panel",
            "Primary",
            "zero",
            10,
        )
        .unwrap();
        assert_eq!(managed.url, manual.url);
        assert_eq!(next.len(), 2);
        assert!(next[0].managed_source.is_none());
    }

    #[test]
    fn managed_config_does_not_replace_active_manual_config() {
        let manual = proxy_profile("manual-config", true, None);
        let owner = managed_source("org.example.plugin", "primary", None);
        let (_, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let input = ProxyConfigUpsert {
            id: Some(config_id.clone()),
            name: "Panel / Primary".into(),
            kernel: Some("zero".into()),
            format: Some("json".into()),
            path: Some(owner.provider_id.clone()),
            content: Some(json!({"outbounds": []})),
            active: Some(false),
        };
        let (next, managed) = proxy_config::build_upsert_profiles(&[manual], input).unwrap();
        assert!(next
            .iter()
            .any(|profile| profile.id == "manual-config" && profile.active));
        assert!(!managed.active);
    }

    #[test]
    fn repeated_managed_apply_is_idempotent_and_updates_revision() {
        let owner = managed_source("org.example.plugin", "primary", Some("r1"));
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let (first, _, _) = stage_managed_subscription(
            &[],
            &id,
            &config_id,
            &owner,
            "Panel",
            "Primary",
            "zero",
            10,
        )
        .unwrap();
        let updated_owner = managed_source("org.example.plugin", "primary", Some("r2"));
        let (second, updated, is_update) = stage_managed_subscription(
            &first,
            &id,
            &config_id,
            &updated_owner,
            "Panel",
            "Renamed",
            "zero",
            20,
        )
        .unwrap();
        assert!(is_update);
        assert_eq!(second.len(), 1);
        assert_eq!(
            updated.managed_source.unwrap().revision.as_deref(),
            Some("r2")
        );
    }

    #[test]
    fn different_plugins_share_remote_ids_without_sharing_namespace() {
        let first = managed_source("org.example.first", "primary", None);
        let second = managed_source("org.example.second", "primary", None);
        assert_ne!(
            managed_subscription_ids(&first.plugin_id, &first.provider_id, "primary"),
            managed_subscription_ids(&second.plugin_id, &second.provider_id, "primary")
        );
    }

    #[test]
    fn managed_apply_rejects_manual_or_foreign_namespace() {
        let owner = managed_source("org.example.plugin", "primary", None);
        let (id, config_id) = managed_subscription_ids(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        let manual = subscription_with_target(&id, Some(&config_id));
        let error = stage_managed_subscription(
            &[manual],
            &id,
            &config_id,
            &owner,
            "Panel",
            "Primary",
            "zero",
            10,
        )
        .unwrap_err();
        assert_eq!(error.code, "conflict");

        let foreign = managed_source("org.example.foreign", "primary", None);
        let config = proxy_profile(&config_id, false, Some(foreign));
        let error =
            ensure_managed_config_available(&[config], &config_id, &owner, false).unwrap_err();
        assert_eq!(error.code, "conflict");
    }

    fn managed_source(
        plugin_id: &str,
        remote_subscription_id: &str,
        revision: Option<&str>,
    ) -> ManagedSubscriptionSource {
        ManagedSubscriptionSource {
            plugin_id: plugin_id.into(),
            provider_id: "https://panel.example.com".into(),
            remote_subscription_id: remote_subscription_id.into(),
            revision: revision.map(str::to_string),
            source_name: Some("Panel".into()),
        }
    }

    fn proxy_profile(
        id: &str,
        active: bool,
        managed_source: Option<ManagedSubscriptionSource>,
    ) -> ProxyConfigProfile {
        ProxyConfigProfile {
            policy_selections: Default::default(),
            id: id.into(),
            name: id.into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({"outbounds": []})),
            active,
            managed_source,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    fn subscription_with_target(id: &str, target: Option<&str>) -> SubscriptionProfile {
        SubscriptionProfile {
            id: id.into(),
            name: id.into(),
            url: format!("https://example.com/{id}"),
            enabled: true,
            kernel: "zero".into(),
            format: "zero".into(),
            target_proxy_config_id: target.map(str::to_string),
            managed_source: None,
            policy_selections: Default::default(),
            update_interval_secs: None,
            user_agent: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
            used_bytes: None,
            total_bytes: None,
            expire_at_unix_ms: None,
            updated_at_unix_ms: 1,
            last_sync_at_unix_ms: None,
            last_error: None,
        }
    }

    #[test]
    fn associated_config_delete_detects_other_subscription_owners() {
        let subscriptions = vec![
            subscription_with_target("current", Some("config-a")),
            subscription_with_target("shared", Some("config-a")),
            subscription_with_target("other", Some("config-b")),
        ];

        assert_eq!(
            shared_target_count(&subscriptions, "current", "config-a"),
            1
        );
        assert_eq!(shared_target_count(&subscriptions, "shared", "config-a"), 1);
        assert_eq!(shared_target_count(&subscriptions, "other", "config-b"), 0);
    }

    #[test]
    fn clash_rule_providers_are_kept_for_zrs_synchronization() {
        let parsed = parse_subscription_content(
            r#"
proxies:
  - {name: HK, type: ss, server: s, port: 1, password: p}
proxy-groups:
  - {name: Proxy, type: select, proxies: [HK]}
rules:
  - RULE-SET,Ads,REJECT
  - MATCH,Proxy
rule-providers:
  Ads: {type: http, behavior: classical, url: 'https://example.com/ads.yaml', path: ./rules/ads, interval: 3600}
"#,
            "clash",
        )
        .unwrap();

        assert_eq!(parsed.rule_providers.len(), 1);
        assert_eq!(parsed.rule_providers[0].tag, "Ads");
        assert_eq!(parsed.rule_providers[0].update_interval_secs, Some(3600));
        assert_eq!(parsed.content["route"]["rule_sets"], json!([]));
        assert_eq!(
            parsed.content["route"]["rules"][0]["condition"],
            json!({ "type": "rule_set", "tag": "Ads" })
        );
    }

    #[test]
    fn zero_url_zrs_rule_sets_are_collected_for_local_sync() {
        let content = json!({
            "route": {
                "rule_sets": [
                    {
                        "tag": "AI-Suite",
                        "type": "url",
                        "format": "zrs",
                        "path": "rules/AI-Suite.zrs",
                        "url": "https://example.com/AI-Suite.zrs",
                        "update_interval_seconds": 3600
                    },
                    {
                        "tag": "Local",
                        "type": "file",
                        "format": "zrs",
                        "path": "local.zrs"
                    }
                ]
            }
        });

        let sources = zero_url_rule_set_sources(&content, Some("ZNet-Sink/test".to_string()))
            .expect("URL ZRS should be recognized");

        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].tag, "AI-Suite");
        assert_eq!(sources[0].format, "zrs");
        assert_eq!(sources[0].update_interval_secs, Some(3600));
        assert_eq!(sources[0].user_agent.as_deref(), Some("ZNet-Sink/test"));
    }

    #[test]
    fn synced_zero_rule_set_preserves_unmanaged_definitions() {
        let mut content = json!({
            "route": {
                "rule_sets": [
                    {
                        "tag": "AI-Suite",
                        "type": "url",
                        "format": "zrs",
                        "path": "rules/AI-Suite.zrs",
                        "url": "https://example.com/AI-Suite.zrs"
                    },
                    {
                        "tag": "Local",
                        "type": "file",
                        "format": "zrs",
                        "path": "local.zrs"
                    }
                ],
                "rules": [
                    {"condition":{"type":"rule_set","tag":"AI-Suite"},"action":{"type":"direct"}},
                    {"condition":{"type":"rule_set","tag":"Local"},"action":{"type":"reject"}}
                ]
            }
        });

        inject_synced_rule_sets(
            &mut content,
            &std::collections::BTreeSet::from(["AI-Suite".to_string()]),
            vec![rule_set::ManagedRuleSetArtifact {
                tag: "AI-Suite".to_string(),
                path: "rule-artifacts/subscription-ai/current.zrs".to_string(),
            }],
        )
        .unwrap();

        let definitions = content["route"]["rule_sets"].as_array().unwrap();
        assert_eq!(definitions.len(), 2);
        let local = definitions
            .iter()
            .find(|item| item["tag"] == "Local")
            .unwrap();
        assert_eq!(local["path"], "local.zrs");
        let managed = definitions
            .iter()
            .find(|item| item["tag"] == "AI-Suite")
            .unwrap();
        assert_eq!(managed["type"], "file");
        assert_eq!(
            managed["path"],
            "rule-artifacts/subscription-ai/current.zrs"
        );
        assert_eq!(content["route"]["rules"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn unsupported_or_invalid_clash_rules_never_silently_disappear() {
        for rule in [
            "PROCESS-NAME,example,REJECT",
            "DOMAIN,example,Missing",
            "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve",
            "MATCH,Missing",
            "MATCH,DIRECT\n  - DOMAIN,example,REJECT",
        ] {
            let source = format!("proxies:\n  - {{name: HK, type: ss, server: s, port: 1, password: p}}\nrules:\n  - {rule}\n");
            let error = parse_subscription_content(&source, "clash")
                .err()
                .expect("incomplete policy must fail");
            assert!(
                error.message.contains("规则无法完整转换"),
                "{}",
                error.message
            );
        }
    }

    #[test]
    fn clash_rule_set_without_provider_rejects_the_incomplete_subscription() {
        assert!(parse_subscription_content(
            "proxies:\n  - {name: HK, type: ss, server: s, port: 1, password: p}\nrules:\n  - RULE-SET,Missing,DIRECT\n",
            "clash",
        ).is_err());
    }

    #[test]
    fn diagnostic_unused_failed_provider_does_not_claim_application_is_blocked() {
        let mut content = json!({"route":{"rule_sets":[{"tag":"Unused","type":"url","format":"zrs","url":"https://provider.invalid/rules"}],
            "rules":[{"condition":{"type":"domain","values":["example.com"]},"action":{"type":"direct"}}]}});
        let previous_rules = content["route"]["rules"].clone();
        let failure = rule_set::ManagedRuleSetFailure {
            tag: "Unused".into(),
            message: "secret-canary-provider-error".into(),
            used_previous_artifact: false,
        };
        inject_synced_rule_sets(
            &mut content,
            &std::collections::BTreeSet::from([failure.tag.clone()]),
            vec![],
        )
        .unwrap();
        assert_eq!(content["route"]["rules"], previous_rules);
        assert!(content["route"]["rule_sets"].as_array().unwrap().is_empty());
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.jsonl");
        crate::services::log_store::with_test_path(&path, || {
            let state = AppState::default();
            log_rule_provider_failure(&state, "source", "source-name", &failure);
            let reopened = crate::services::log_store::load_recent_from_path(&path, 10).unwrap();
            assert_eq!(reopened.len(), 1);
            let event = reopened[0].diagnostic_event.unwrap();
            assert_eq!(
                event,
                HostEvent::RuleDependency(RuleDependencyEvent::ArtifactUnavailable)
            );
            assert_eq!(event.public_message(), "规则依赖更新失败，未取得可用产物");
            assert!(!reopened[0].message.contains("blocked"));
            assert!(!event.public_message().contains("阻止"));
            assert!(!serde_json::to_string(&event).unwrap().contains("canary"));
        });
    }

    #[test]
    fn unavailable_provider_rejects_sync_without_deleting_reject_rules() {
        let mut content = json!({
            "route": {
                "rules": [
                    {"condition":{"type":"rule_set","tag":"Missing"},"action":{"type":"reject"}},
                    {"condition":{"type":"rule_set","tag":"Available"},"action":{"type":"direct"}},
                    {"condition":{"type":"domain","values":["example.com"]},"action":{"type":"direct"}}
                ]
            }
        });
        let error = inject_synced_rule_sets(
            &mut content,
            &std::collections::BTreeSet::from(["Missing".to_string(), "Available".to_string()]),
            vec![rule_set::ManagedRuleSetArtifact {
                tag: "Available".to_string(),
                path: "available.zrs".to_string(),
            }],
        )
        .unwrap_err();

        assert_eq!(error.code, "rule_set_dependency_unavailable");
        assert_eq!(content["route"]["rules"].as_array().unwrap().len(), 3);
        assert_eq!(content["route"]["rules"][0]["action"]["type"], "reject");
    }

    #[test]
    fn legacy_dler_raw_provider_urls_use_the_live_github_raw_origin() {
        assert_eq!(
            normalize_clash_rule_provider_url(
                "https://raw.dler.io/dler-io/Rules/main/Clash/Provider/AdBlock.yaml"
            ),
            "https://raw.githubusercontent.com/dler-io/Rules/main/Clash/Provider/AdBlock.yaml"
        );
        assert_eq!(
            normalize_clash_rule_provider_url("https://example.com/rules.yaml"),
            "https://example.com/rules.yaml"
        );
    }

    #[test]
    fn clash_and_auto_fetches_request_the_full_clash_document() {
        assert_eq!(default_user_agent_for_format("auto"), "Clash.Meta");
        assert_eq!(default_user_agent_for_format("clash-yaml"), "Clash.Meta");
        assert!(default_user_agent_for_format("zero-json").starts_with("ZNet-Sink/"));
    }

    #[test]
    fn clash_route_conditions_follow_the_zero_config_contract() {
        let parsed = parse_subscription_content(
            "proxies:\n  - {name: HK, type: ss, server: s, port: 1, password: p}\nrules:\n  - DOMAIN,exact.example,HK\n  - DOMAIN-SUFFIX,suffix.example,HK\n  - IP-CIDR,10.0.0.0/8,DIRECT\n  - MATCH,HK\n",
            "clash",
        )
        .unwrap();
        let rules = parsed.content["route"]["rules"].as_array().unwrap();

        assert_eq!(rules[0]["condition"]["type"], "domain_regex");
        assert_eq!(rules[0]["condition"]["values"][0], "(?i)^exact\\.example$");
        assert_eq!(rules[1]["condition"]["type"], "domain");
        assert_eq!(rules[2]["condition"]["type"], "ip");
    }

    #[test]
    fn clash_node_addresses_do_not_generate_global_direct_rules() {
        let parsed = parse_subscription_content(
            "proxies:\n  - {name: Node, type: ss, server: 8.138.144.121, port: 443, password: p}\nrules:\n  - MATCH,Node\n",
            "clash",
        )
        .unwrap();
        let rules = parsed.content["route"]["rules"].as_array().unwrap();

        assert!(rules.iter().all(|rule| {
            rule["condition"]["values"]
                .as_array()
                .is_none_or(|values| values.iter().all(|value| value != "8.138.144.121/32"))
        }));
    }

    #[test]
    #[ignore = "requires ZNET_REAL_SUBSCRIPTION_URL and live provider access"]
    fn live_clash_subscription_rule_providers_compile_to_verified_zrs() {
        use zero_rule::protocol::decode_json;
        use zero_rule::zrs::{encode, verify, VerifyMode};
        use zero_rule::RuleSetCompiler;

        let url = std::env::var("ZNET_REAL_SUBSCRIPTION_URL")
            .expect("ZNET_REAL_SUBSCRIPTION_URL is required");
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent("Clash.Meta")
            .build()
            .unwrap();
        let body = client
            .get(url)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .unwrap();
        let parsed = parse_subscription_content(&body, "clash").unwrap();
        let provider_count = parsed.rule_providers.len();
        let referenced_count = parsed.content["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|rule| rule["condition"]["type"] == "rule_set")
            .count();
        assert_eq!(provider_count, referenced_count);

        let mut total_entries = 0u64;
        for provider in parsed.rule_providers {
            let content = client
                .get(provider.url)
                .send()
                .unwrap()
                .error_for_status()
                .unwrap()
                .text()
                .unwrap();
            let ir = rule_set::convert_managed_clash_source(&content, &provider.tag).unwrap();
            let source = decode_json(&serde_json::to_vec(&ir).unwrap()).unwrap();
            let (compiled, _) = RuleSetCompiler.compile(source).unwrap();
            let bytes = encode(&compiled).unwrap();
            let metadata = verify(&bytes, VerifyMode::FullChecksum).unwrap();
            total_entries += metadata.entry_count();
        }
        assert_eq!(provider_count, 60);
        assert!(total_entries > 10_000);
    }

    #[test]
    fn clash_conversion_gets_a_usable_mixed_inbound() {
        let mut content = json!({ "outbounds": [] });
        ensure_clash_local_inbound(&mut content, None, "127.0.0.1", 7890).unwrap();

        let endpoint = proxy_config::extract_local_proxy(&content).unwrap();
        assert_eq!(endpoint.host, "127.0.0.1");
        assert_eq!(endpoint.port, 7890);
    }

    #[test]
    fn clash_conversion_preserves_existing_local_inbounds() {
        let existing = json!({
            "inbounds": [{
                "tag": "custom-mixed",
                "listen": { "address": "127.0.0.1", "port": 8899 },
                "protocol": { "type": "mixed" }
            }]
        });
        let mut content = json!({ "outbounds": [] });
        ensure_clash_local_inbound(&mut content, Some(&existing), "127.0.0.1", 7890).unwrap();

        let endpoint = proxy_config::extract_local_proxy(&content).unwrap();
        assert_eq!(endpoint.port, 8899);
    }

    #[test]
    fn synced_proxy_config_uses_json_target_format_after_source_conversion() {
        let subscription = SubscriptionProfile {
            id: "subscription-1".to_string(),
            name: "Converted Clash".to_string(),
            url: "https://example.com/subscription".to_string(),
            enabled: true,
            kernel: "zero".to_string(),
            format: "clash-yaml".to_string(),
            target_proxy_config_id: None,
            managed_source: None,
            policy_selections: Default::default(),
            update_interval_secs: None,
            user_agent: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
            used_bytes: None,
            total_bytes: None,
            expire_at_unix_ms: None,
            updated_at_unix_ms: 1,
            last_sync_at_unix_ms: None,
            last_error: None,
        };
        let content = json!({ "outbounds": [] });

        let input = build_synced_proxy_config_upsert(
            &subscription,
            "proxy-config-1",
            content.clone(),
            true,
        );

        assert_eq!(input.format.as_deref(), Some("json"));
        assert_eq!(input.path.as_deref(), Some(subscription.url.as_str()));
        assert_eq!(input.content, Some(content));
        assert_eq!(input.active, Some(true));
    }

    #[test]
    fn auto_detect_rejects_raw_zero_json() {
        let error =
            parse_subscription_content(r#"{"outbounds":[{"tag":"hk","type":"trojan"}]}"#, "auto")
                .unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert!(error
            .message
            .contains("plaintext Zero JSON subscriptions are not supported"));
    }

    #[test]
    fn auto_detect_rejects_unrelated_json() {
        // A JSON object with none of the known Zero keys should not
        // be accepted as a config in auto mode.
        let error = parse_subscription_content(r#"{"hello":"world"}"#, "auto").unwrap_err();
        assert_eq!(error.code, "invalid_argument");
    }

    #[test]
    fn auto_detect_accepts_base64_clash_yaml() {
        // Minimal clash yaml: `proxies:\n- {name: x, type: ss}`
        let yaml = "proxies:\n  - {name: x, type: ss, server: s, port: 1, password: p}\n";
        let encoded = general_purpose::STANDARD.encode(yaml.as_bytes());
        let parsed = parse_subscription_content(&encoded, "auto").unwrap();
        assert_eq!(parsed.format, "clash-base64-yaml-converted");
        assert_eq!(parsed.content["outbounds"][2]["tag"], "x");
    }

    #[test]
    fn clash_proxy_converts_to_nested_protocol() {
        // Zero outbounds use a nested protocol object:
        //   {"tag":...,"protocol":{"type":"trojan","server":...,...}}
        // Regression guard for the flat `type` bug — the kernel rejects a
        // top-level type with "unknown field `type`, expected `tag` or `protocol`".
        let yaml = "proxies:\n  - {name: hk, type: trojan, server: example.com, port: 443, password: secret}\n";
        let encoded = general_purpose::STANDARD.encode(yaml.as_bytes());
        let parsed = parse_subscription_content(&encoded, "auto").unwrap();
        let node = &parsed.content["outbounds"][2];
        assert_eq!(node["tag"], "hk");
        assert_eq!(node["protocol"]["type"], "trojan");
        assert_eq!(node["protocol"]["server"], "example.com");
        assert_eq!(node["protocol"]["port"], 443);
        assert!(
            node.get("type").is_none(),
            "must not emit flat top-level type"
        );
    }

    #[test]
    fn clash_vmess_emits_nested_tls_and_ws() {
        // vmess with TLS + WebSocket: clash's flat sni/skip-cert-verify and
        // nested ws-opts must land in Zero's `tls` / `ws` objects.
        let yaml = "proxies:\n  - {name: vm, type: vmess, server: s, port: 443, uuid: 11111111-2222-3333-4444-555555555555, cipher: auto, sni: s.example, skip-cert-verify: true, ws-opts: {path: /v, headers: {Host: s.example}}}\n";
        let parsed = parse_subscription_content(yaml, "clash").unwrap();
        let node = &parsed.content["outbounds"][2];
        assert_eq!(node["tag"], "vm");
        assert_eq!(node["protocol"]["type"], "vmess");
        assert_eq!(
            node["protocol"]["id"],
            "11111111-2222-3333-4444-555555555555"
        );
        assert_eq!(node["protocol"]["cipher"], "auto");
        assert_eq!(node["protocol"]["tls"]["server_name"], "s.example");
        assert_eq!(node["protocol"]["tls"]["insecure"], true);
        assert_eq!(node["protocol"]["ws"]["path"], "/v");
        assert!(node.get("type").is_none());
    }

    #[test]
    fn clash_vless_emits_reality_object() {
        let yaml = "proxies:\n  - {name: vl, type: vless, server: s, port: 443, uuid: 11111111-2222-3333-4444-555555555555, reality-opts: {public-key: PUBKEY, short-id: abcd1234, server-name: www.cloudflare.com}}\n";
        let parsed = parse_subscription_content(yaml, "clash").unwrap();
        let node = &parsed.content["outbounds"][2];
        assert_eq!(node["protocol"]["type"], "vless");
        assert_eq!(node["protocol"]["reality"]["public_key"], "PUBKEY");
        assert_eq!(node["protocol"]["reality"]["short_id"], "abcd1234");
        assert_eq!(
            node["protocol"]["reality"]["server_name"],
            "www.cloudflare.com"
        );
    }

    #[test]
    fn clash_relay_group_uses_proxies_key() {
        // Zero's relay group carries its chain under `proxies`, not `outbounds`.
        let yaml = "proxies:\n  - {name: A, type: ss, server: s, port: 1, password: p}\nproxy-groups:\n  - {name: R, type: relay, proxies: [A]}\n";
        let parsed = parse_subscription_content(yaml, "clash").unwrap();
        let groups = parsed.content["outbound_groups"].as_array().unwrap();
        let relay = groups.iter().find(|g| g["tag"] == "R").unwrap();
        assert_eq!(relay["type"], "relay");
        assert!(relay.get("proxies").is_some());
        assert!(relay.get("outbounds").is_none());
    }

    #[test]
    fn userinfo_header_parsing() {
        let info = parse_subscription_userinfo(
            "upload=1000; download=2000; total=5000; expire=1700000000",
        );
        assert_eq!(info.upload, Some(1000));
        assert_eq!(info.download, Some(2000));
        assert_eq!(info.total, Some(5000));
        assert_eq!(info.expire_secs, Some(1700000000));
        assert_eq!(info.expire_ms(), Some(1700000000000));
    }

    #[test]
    fn userinfo_header_ignores_garbage() {
        let info = parse_subscription_userinfo("upload=abc; ; download=5");
        assert_eq!(info.upload, None);
        assert_eq!(info.download, Some(5));
        assert_eq!(info.expire_ms(), None);
    }

    #[test]
    fn count_proxy_nodes_excludes_special_outbounds() {
        let content = json!({
            "outbounds": [
                {"tag": "direct", "type": "direct"},
                {"tag": "block", "type": "block"},
                {"tag": "hk", "type": "trojan"},
                {"tag": "jp", "type": "shadowsocks"},
                {"tag": "auto", "type": "urltest"}
            ]
        });
        assert_eq!(count_proxy_nodes(&content), 2);
    }

    #[test]
    fn clash_conversion_preserves_nested_group_references() {
        // A `select` group ("Final") references an `url-test` group ("Auto"),
        // and a second `select` group ("Meta") references only other groups.
        // The kernel supports nesting groups inside groups, so all three
        // groups must survive with their intra-group references intact.
        let yaml = "\
proxies:
  - {name: HK, type: ss, server: s, port: 1, password: p}
  - {name: JP, type: ss, server: s, port: 2, password: p}
proxy-groups:
  - {name: Auto, type: url-test, proxies: [HK, JP], url: http://x, interval: 300}
  - {name: Final, type: select, proxies: [Auto, DIRECT]}
  - {name: Meta, type: select, proxies: [Auto, Final]}
";
        let parsed = parse_subscription_content(yaml, "clash").unwrap();
        let groups = parsed.content["outbound_groups"].as_array().unwrap();

        let auto = groups.iter().find(|g| g["tag"] == "Auto").unwrap();
        assert_eq!(auto["type"], "url_test");
        assert_eq!(auto["outbounds"].as_array().unwrap().len(), 2);
        assert_eq!(auto["interval_seconds"], 300);

        let final_group = groups.iter().find(|g| g["tag"] == "Final").unwrap();
        let final_refs: Vec<&str> = final_group["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(final_refs, vec!["Auto", "direct"]);

        // A group that references only other groups must not be dropped.
        let meta = groups.iter().find(|g| g["tag"] == "Meta").unwrap();
        let meta_refs: Vec<&str> = meta["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(meta_refs, vec!["Auto", "Final"]);
    }
    #[test]
    fn update_interval_floor_is_enforced() {
        assert!(validate_update_interval(Some(10)).is_err());
        assert_eq!(validate_update_interval(Some(0)).unwrap(), None);
        assert_eq!(validate_update_interval(Some(120)).unwrap(), Some(120));
        assert_eq!(validate_update_interval(None).unwrap(), None);
    }

    #[test]
    fn scheduler_picks_only_due_enabled_subscriptions() {
        use crate::models::app_config::AppConfig;
        use crate::state::app_state::AppState;

        let now = now_unix_ms();
        let one_hour_ago = now.saturating_sub(3_600_000);

        let mk = |id: &str, enabled: bool, interval: Option<u64>, last_sync: Option<u64>| {
            SubscriptionProfile {
                id: id.to_string(),
                name: id.to_string(),
                url: "https://example.com/sub".to_string(),
                enabled,
                kernel: "zero".to_string(),
                format: "auto".to_string(),
                target_proxy_config_id: None,
                managed_source: None,
                policy_selections: Default::default(),
                update_interval_secs: interval,
                user_agent: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
                updated_at_unix_ms: now,
                last_sync_at_unix_ms: last_sync,
                last_error: None,
            }
        };

        let state = AppState::new(AppConfig::default());
        {
            let mut subs = state.subscriptions().lock().unwrap();
            // due: enabled, 1h interval, last sync 1h ago
            subs.push(mk("due", true, Some(3600), Some(one_hour_ago)));
            // not due: synced recently relative to interval
            subs.push(mk("fresh", true, Some(3600), Some(now)));
            // skipped: disabled even though overdue
            subs.push(mk("disabled", false, Some(3600), Some(one_hour_ago)));
            // skipped: no interval (manual)
            subs.push(mk("manual", true, None, Some(one_hour_ago)));
        }

        let ids = collect_due_subscription_ids(&state).unwrap();
        assert_eq!(ids, vec!["due".to_string()]);
    }

    #[test]
    fn auto_sync_retry_delay_is_exponential_and_capped() {
        assert_eq!(auto_sync_retry_delay_secs(1), 60);
        assert_eq!(auto_sync_retry_delay_secs(2), 120);
        assert_eq!(auto_sync_retry_delay_secs(3), 240);
        assert_eq!(auto_sync_retry_delay_secs(8), AUTO_SYNC_RETRY_MAX_SECONDS);
    }

    #[test]
    fn auto_sync_retry_cycle_has_a_finite_budget_and_cooldown() {
        use crate::models::app_config::AppConfig;
        use crate::state::app_state::AppState;

        let interval_secs = 3_600;
        let initial_now = 10_000_000;
        let last_sync = initial_now - interval_secs * 1_000;
        let state = AppState::new(AppConfig::default());
        state
            .subscriptions()
            .lock()
            .unwrap()
            .push(SubscriptionProfile {
                id: "bounded".to_string(),
                name: "Bounded".to_string(),
                url: "https://example.com/sub".to_string(),
                enabled: true,
                kernel: "zero".to_string(),
                format: "auto".to_string(),
                target_proxy_config_id: None,
                managed_source: None,
                policy_selections: Default::default(),
                update_interval_secs: Some(interval_secs),
                user_agent: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
                updated_at_unix_ms: initial_now,
                last_sync_at_unix_ms: Some(last_sync),
                last_error: None,
            });

        let mut retries = HashMap::new();
        let mut now = initial_now;
        let initial = collect_due_subscription_attempts(&state, &mut retries, now)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(initial.kind, AutoSyncAttemptKind::Initial);

        for retry_number in 1..=AUTO_SYNC_MAX_RETRIES {
            let outcome = record_auto_sync_failure(&mut retries, &initial, now);
            let AutoSyncFailureDisposition::RetryScheduled {
                retry_number: scheduled_number,
                next_attempt_at_unix_ms,
                ..
            } = outcome
            else {
                panic!("retry {retry_number} should be scheduled");
            };
            assert_eq!(scheduled_number, retry_number);
            assert!(collect_due_subscription_attempts(
                &state,
                &mut retries,
                next_attempt_at_unix_ms - 1,
            )
            .unwrap()
            .is_empty());

            now = next_attempt_at_unix_ms;
            let retry = collect_due_subscription_attempts(&state, &mut retries, now)
                .unwrap()
                .pop()
                .unwrap();
            assert_eq!(
                retry.kind,
                AutoSyncAttemptKind::Retry {
                    number: retry_number,
                }
            );
        }

        let exhausted = record_auto_sync_failure(&mut retries, &initial, now);
        let AutoSyncFailureDisposition::RetryLimitReached {
            next_cycle_at_unix_ms,
            ..
        } = exhausted
        else {
            panic!("retry budget should be exhausted");
        };
        assert!(
            collect_due_subscription_attempts(&state, &mut retries, next_cycle_at_unix_ms - 1,)
                .unwrap()
                .is_empty()
        );

        let next_cycle =
            collect_due_subscription_attempts(&state, &mut retries, next_cycle_at_unix_ms)
                .unwrap()
                .pop()
                .unwrap();
        assert_eq!(next_cycle.kind, AutoSyncAttemptKind::Initial);
        assert!(!retries.contains_key("bounded"));
    }

    #[test]
    fn successful_manual_sync_invalidates_pending_auto_retry() {
        use crate::models::app_config::AppConfig;
        use crate::state::app_state::AppState;

        let state = AppState::new(AppConfig::default());
        state
            .subscriptions()
            .lock()
            .unwrap()
            .push(SubscriptionProfile {
                id: "manual-success".to_string(),
                name: "Manual success".to_string(),
                url: "https://example.com/sub".to_string(),
                enabled: true,
                kernel: "zero".to_string(),
                format: "auto".to_string(),
                target_proxy_config_id: None,
                managed_source: None,
                policy_selections: Default::default(),
                update_interval_secs: Some(60),
                user_agent: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
                updated_at_unix_ms: 1,
                last_sync_at_unix_ms: None,
                last_error: None,
            });

        let mut retries = HashMap::new();
        let attempt = collect_due_subscription_attempts(&state, &mut retries, 100_000)
            .unwrap()
            .pop()
            .unwrap();
        let _ = record_auto_sync_failure(&mut retries, &attempt, 100_000);
        assert!(retries.contains_key("manual-success"));

        state.subscriptions().lock().unwrap()[0].last_sync_at_unix_ms = Some(100_001);
        assert!(
            collect_due_subscription_attempts(&state, &mut retries, 100_002)
                .unwrap()
                .is_empty()
        );
        assert!(!retries.contains_key("manual-success"));
    }
}

#[cfg(test)]
#[path = "subscription_capability_tests.rs"]
mod capability_tests;

#[cfg(test)]
#[path = "subscription_stack_tests.rs"]
mod stack_tests;

#[cfg(test)]
#[path = "subscription/headless_tests.rs"]
mod headless_tests;
