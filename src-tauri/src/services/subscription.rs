use crate::models::logs::{HostDiagnosticEvent as HostEvent, RuleDependencyEvent, ScheduleEvent};
use std::{collections::HashMap, time::Duration};

pub(crate) fn log_import_stage(stage: &'static str, started: std::time::Instant) {
    crate::services::file_logger::emit(
        "debug",
        "subscription",
        "subscription.import.stage",
        Some(serde_json::json!({
            "stage": stage,
            "elapsed_us": started.elapsed().as_micros() as u64,
        })),
    );
}
use tauri::{AppHandle, Emitter, Manager, State};

use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};
use crate::models::logs::LogLevel;
use crate::models::proxy_config::{ProxyConfigProfile, ProxyConfigUpsert};
use crate::models::subscription::{
    SubscriptionProfile, SubscriptionRemovalOutcome,
    SubscriptionRemovalPreview, SubscriptionRemovalTarget, SubscriptionUpsert, SyncMetadata,
};
use crate::services::common::{
    begin_in_flight, generated_store_id, is_in_flight, lock, normalize_optional,
    normalize_required, now_unix_ms,
};
use crate::services::{domain_store, logs, proxy_config, rule_set};
use crate::state::app_state::AppState;
use sha2::{Digest, Sha256};

#[path = "subscription/advanced.rs"]
pub(crate) mod advanced;
#[path = "subscription/conditional_sync.rs"]
mod conditional_sync;
pub use conditional_sync::{reset_conditional_cache, ConditionalCacheReset};
#[path = "subscription/singbox.rs"]
mod singbox;
#[path = "subscription/surge.rs"]
mod surge;
#[path = "subscription/uri_list.rs"]
mod uri_list;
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
const MIHOMO_USER_AGENT: &str = "mihomo/1.19.28";
const CLASH_VERGE_USER_AGENT: &str = "clash-verge/v2.2.3";
const SINGBOX_USER_AGENT: &str = "sing-box/1.11.0";
const V2RAYN_USER_AGENT: &str = "v2rayN/7.0";
const SHADOWROCKET_USER_AGENT: &str = "Shadowrocket/2099";
const SURGE_USER_AGENT: &str = "Surge/5";

const AUTO_USER_AGENT_FALLBACK_CHAIN: &[&str] = &[
    DEFAULT_CLASH_USER_AGENT,
    MIHOMO_USER_AGENT,
    CLASH_VERGE_USER_AGENT,
    SINGBOX_USER_AGENT,
    V2RAYN_USER_AGENT,
    SHADOWROCKET_USER_AGENT,
    DEFAULT_USER_AGENT,
];

const ALL_KNOWN_AUTO_USER_AGENTS: &[&str] = &[
    DEFAULT_CLASH_USER_AGENT,
    MIHOMO_USER_AGENT,
    CLASH_VERGE_USER_AGENT,
    SINGBOX_USER_AGENT,
    V2RAYN_USER_AGENT,
    SHADOWROCKET_USER_AGENT,
    SURGE_USER_AGENT,
    DEFAULT_USER_AGENT,
];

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
    Ok(lock(state.subscriptions(), "subscription")?
        .iter()
        .map(SubscriptionProfile::redacted_for_ui)
        .collect())
}

pub fn get(state: State<'_, AppState>, id: String) -> AppResult<SubscriptionProfile> {
    let id = normalize_required(id, "id")?;
    lock(state.subscriptions(), "subscription")?
        .iter()
        .find(|profile| profile.id == id)
        .map(SubscriptionProfile::redacted_for_ui)
        .ok_or_else(|| AppError::not_found("subscription", id))
}

pub fn upsert(
    state: State<'_, AppState>,
    input: SubscriptionUpsert,
) -> AppResult<SubscriptionProfile> {
    upsert_with_relational_persist(state.inner(), input, |profiles, subscriptions| {
        if let Some((previous_profiles, next_profiles, previous_subscriptions)) = profiles {
            crate::configuration::persistence::commit_relational(
                state.inner(),
                previous_profiles,
                previous_subscriptions,
                next_profiles,
                subscriptions.to_vec(),
            )?;
            Ok(true)
        } else {
            domain_store::save_subscriptions(subscriptions)?;
            Ok(false)
        }
    })
}

fn upsert_with_persist(
    state: &AppState,
    input: SubscriptionUpsert,
    persist: impl FnOnce(&[SubscriptionProfile]) -> AppResult<()>,
) -> AppResult<SubscriptionProfile> {
    upsert_with_relational_persist(state, input, |profiles, subscriptions| {
        persist(subscriptions)?;
        if let Some((_, next_profiles, _)) = profiles {
            let mut guard = lock(state.proxy_configs(), "proxy_config")?;
            *guard = next_profiles;
        }
        Ok(false)
    })
}

fn upsert_with_relational_persist(
    state: &AppState,
    input: SubscriptionUpsert,
    persist: impl FnOnce(
        Option<(
            &[ProxyConfigProfile],
            Vec<ProxyConfigProfile>,
            &[SubscriptionProfile],
        )>,
        &[SubscriptionProfile],
    ) -> AppResult<bool>,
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
    let incoming_node_filter = match input.node_filter.as_deref() {
        Some(raw) => Some(advanced::validate_node_filter(raw)?),
        None => None,
    };
    let incoming_website_url = match input.website_url.as_deref() {
        Some(raw) => Some(advanced::validate_website_url(raw)?),
        None => None,
    };
    let incoming_password = input.decrypt_password.filter(|value| !value.is_empty());
    let clear_password = input.clear_decrypt_password == Some(true);

    let previous_subscriptions = lock(state.subscriptions(), "subscription")?.clone();
    let mut next = previous_subscriptions.clone();
    let mut linked_profile_sync: Option<(String, Option<bool>)> = None;
    let profile = match next.iter_mut().find(|item| item.id == id) {
        Some(existing) => {
            // Preserve sync-derived state across edits; only the
            // user-editable fields are overwritten.
            let decrypt_password = if clear_password {
                None
            } else if incoming_password.is_some() {
                incoming_password
            } else {
                existing.decrypt_password.clone()
            };
            let has_decrypt_password = decrypt_password
                .as_deref()
                .is_some_and(|value| !value.is_empty());
            let probe_after_update = input.probe_after_update.or(existing.probe_after_update);
            let next_prefer_profile_dns = input.prefer_profile_dns.or(existing.prefer_profile_dns);
            let prefer_dns_changed = existing.prefer_profile_dns != next_prefer_profile_dns;
            let next_fetch_site_icon = input.fetch_site_icon.or(existing.fetch_site_icon);
            let next_target_id =
                target_proxy_config_id.or_else(|| existing.target_proxy_config_id.clone());
            let user_agent_changed = existing.user_agent != user_agent;

            existing.name = name;
            existing.url = url;
            existing.kernel = kernel;
            existing.format = format;
            existing.update_interval_secs = update_interval_secs;
            existing.user_agent = user_agent;
            if user_agent_changed {
                existing.last_resolved_user_agent = None;
            }
            existing.use_proxy = input.use_proxy.or(existing.use_proxy);
            existing.node_filter = match incoming_node_filter {
                Some(value) => value,
                None => existing.node_filter.clone(),
            };
            existing.website_url = match incoming_website_url {
                Some(value) => value,
                None => existing.website_url.clone(),
            };
            existing.decrypt_password = decrypt_password;
            existing.has_decrypt_password = has_decrypt_password;
            existing.reload_after_update =
                input.reload_after_update.or(existing.reload_after_update);
            existing.probe_after_update = probe_after_update;
            existing.send_device_id = input.send_device_id.or(existing.send_device_id);
            existing.preserve_rules = input.preserve_rules.or(existing.preserve_rules);
            existing.prefer_profile_dns = next_prefer_profile_dns;
            existing.fetch_site_icon = next_fetch_site_icon;
            if next_fetch_site_icon == Some(false) {
                existing.site_icon_data_url = None;
            }
            existing.target_proxy_config_id = next_target_id.clone();
            existing.enabled = input.enabled.unwrap_or(existing.enabled);
            existing.updated_at_unix_ms = now_unix_ms();
            if prefer_dns_changed {
                if let Some(target_id) = next_target_id {
                    linked_profile_sync = Some((target_id, next_prefer_profile_dns));
                }
            }
            existing.clone()
        }
        None => {
            let decrypt_password = if clear_password {
                None
            } else {
                incoming_password
            };
            let has_decrypt_password = decrypt_password
                .as_deref()
                .is_some_and(|value| !value.is_empty());
            let probe_after_update = input.probe_after_update;
            let profile = SubscriptionProfile {
                id: id.clone(),
                name,
                url,
                enabled: input.enabled.unwrap_or(true),
                kernel,
                format,
                target_proxy_config_id,
                policy_selections: Default::default(),
                update_interval_secs,
                user_agent,
                last_resolved_user_agent: None,
                use_proxy: input.use_proxy,
                node_filter: incoming_node_filter.flatten(),
                website_url: incoming_website_url.flatten(),
                decrypt_password,
                has_decrypt_password,
                reload_after_update: input.reload_after_update,
                probe_after_update,
                send_device_id: input.send_device_id,
                preserve_rules: input.preserve_rules,
                prefer_profile_dns: input.prefer_profile_dns,
                fetch_site_icon: input.fetch_site_icon,
                site_icon_data_url: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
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

    let relational_update = if let Some((target_id, next_prefer_dns)) = linked_profile_sync {
        let previous_profiles = lock(state.proxy_configs(), "proxy_config")?.clone();
        if let Some(index) = previous_profiles.iter().position(|p| p.id == target_id) {
            if previous_profiles[index].prefer_profile_dns != next_prefer_dns {
                let mut next_profiles = previous_profiles.clone();
                next_profiles[index].prefer_profile_dns = next_prefer_dns;
                next_profiles[index].updated_at_unix_ms = now_unix_ms();
                Some((previous_profiles, next_profiles))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let next_profiles_for_memory = relational_update
        .as_ref()
        .map(|(_, next_profiles)| next_profiles.clone());
    let committed_in_memory = match relational_update {
        Some((previous_profiles, next_profiles)) => persist(
            Some((&previous_profiles, next_profiles, &previous_subscriptions)),
            &next,
        )?,
        None => persist(None, &next)?,
    };
    if !committed_in_memory {
        if let Some(next_profiles) = next_profiles_for_memory {
            let mut profiles = lock(state.proxy_configs(), "proxy_config")?;
            *profiles = next_profiles;
        }
        let mut subscriptions = lock(state.subscriptions(), "subscription")?;
        *subscriptions = next;
    }

    Ok(profile.redacted_for_ui())
}

pub async fn sync(app_handle: AppHandle, id: String) -> AppResult<SubscriptionProfile> {
    let id = normalize_required(id, "id")?;
    let state = app_handle.state::<AppState>();
    sync_by_id(&app_handle, state.inner(), &id, false, None)
        .await
        .map(|profile| profile.redacted_for_ui())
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
    let id = normalize_required(id, "id")?;
    let state = app_handle.state::<AppState>();
    let _in_flight = begin_in_flight(state.subscription_syncs(), "subscription", &id)?;
    let subscription = lock(state.subscriptions(), "subscription")?
        .iter()
        .find(|profile| profile.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("subscription", id.clone()))?;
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
            if target.is_some() {
                proxy_config::remove_runtime(app_handle.clone(), target_id.to_string()).await?;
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
        && validate_http_url(&profile.url).is_ok()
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

pub(crate) const SUBSCRIPTION_SYNC_PROGRESS_EVENT: &str = "subscription:sync-progress";
pub(crate) const SUBSCRIPTION_SYNC_NOTICE_EVENT: &str = "subscription:sync-notice";
const PROXY_UNAVAILABLE_DIRECT_FALLBACK_NOTICE: &str = "代理不可用，已直连拉取";
const DIRECT_FAILED_AUTO_PROXY_NOTICE: &str = "直连失败，已自动通过代理导入";

/// Strictly sanitized user-facing notice emitted during subscription sync.
/// Must never contain URLs, credentials, tokens, query params, or response bodies.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubscriptionSyncNoticeEvent {
    pub subscription_id: String,
    pub message: String,
}

fn emit_sync_notice(app_handle: Option<&AppHandle>, subscription_id: &str, message: &str) {
    crate::services::file_logger::emit(
        "info",
        "subscription",
        "subscription.sync.notice",
        Some(json!({
            "subscriptionId": subscription_id,
            "message": message,
        })),
    );
    let Some(app) = app_handle else {
        return;
    };
    let _ = app.emit(
        SUBSCRIPTION_SYNC_NOTICE_EVENT,
        SubscriptionSyncNoticeEvent {
            subscription_id: subscription_id.to_string(),
            message: message.to_string(),
        },
    );
}

fn format_rule_set_partial_failure_notice(
    failures: &[rule_set::ManagedRuleSetFailure],
    total_sources: usize,
) -> Option<String> {
    if failures.is_empty() || total_sources == 0 {
        return None;
    }
    let failed_count = failures.len().min(total_sources);
    let used_previous = failures.iter().any(|failure| failure.used_previous_artifact);
    if used_previous {
        Some(format!(
            "{failed_count}/{total_sources} 个规则集暂未更新，已使用旧版本，可稍后重试"
        ))
    } else {
        Some(format!(
            "{failed_count}/{total_sources} 个规则集暂未更新，可稍后重试"
        ))
    }
}

/// Strictly sanitized progress event emitted during real subscription sync stages.
/// Must never contain URLs, domains, rule-set names, tokens, or filesystem paths.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubscriptionSyncProgressEvent {
    pub subscription_id: String,
    pub stage: &'static str,
    pub completed: Option<usize>,
    pub total: Option<usize>,
    pub percent: u8,
}

pub(crate) fn compute_loading_rules_percent(completed: usize, total: usize) -> u8 {
    if total == 0 {
        return 86;
    }
    let clamped = completed.min(total);
    let offset = ((clamped as u64).saturating_mul(86 - 42)) / (total as u64);
    (42 + offset as u32).min(86) as u8
}

fn emit_sync_progress(
    app_handle: Option<&AppHandle>,
    subscription_id: &str,
    stage: &'static str,
    completed: Option<usize>,
    total: Option<usize>,
    percent: u8,
) {
    let Some(app) = app_handle else {
        return;
    };
    let payload = SubscriptionSyncProgressEvent {
        subscription_id: subscription_id.to_string(),
        stage,
        completed,
        total,
        percent,
    };
    let _ = app.emit(SUBSCRIPTION_SYNC_PROGRESS_EVENT, payload);
}

async fn sync_by_id(
    app_handle: &AppHandle,
    state: &AppState,
    id: &str,
    automatic: bool,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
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
    sync_guarded(app_handle, state, subscription, batch).await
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
    sync_guarded(&app_handle, state.inner(), current, None)
        .await
        .map(Some)
}

fn matches_due_snapshot(
    current: &SubscriptionProfile,
    expected: &SubscriptionProfile,
    now: u64,
) -> bool {
    current.enabled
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
        && current.use_proxy == expected.use_proxy
        && current.node_filter == expected.node_filter
        && current.website_url == expected.website_url
        && current.decrypt_password == expected.decrypt_password
        && current.reload_after_update == expected.reload_after_update
        && current.probe_after_update == expected.probe_after_update
        && current.send_device_id == expected.send_device_id
        && current.preserve_rules == expected.preserve_rules
        && current.prefer_profile_dns == expected.prefer_profile_dns
        && current.fetch_site_icon == expected.fetch_site_icon
        && current.target_proxy_config_id == expected.target_proxy_config_id
        && current.update_interval_secs == expected.update_interval_secs
}

async fn sync_guarded(
    app_handle: &AppHandle,
    state: &AppState,
    subscription: SubscriptionProfile,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
) -> AppResult<SubscriptionProfile> {
    let id = subscription.id.clone();
    validate_http_url(&subscription.url)?;
    let result = sync_subscription(app_handle, state, subscription, batch).await;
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
        .filter(|profile| profile.enabled && validate_http_url(&profile.url).is_ok())
        .map(|profile| profile.id.clone())
        .collect();

    let batch =
        std::sync::Arc::new(znet_client_capabilities::network::ConditionalGetBatch::default());
    let mut succeeded = 0usize;
    for id in &ids {
        if sync_by_id(app_handle, state, id, true, Some(batch.clone()))
            .await
            .is_ok()
        {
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
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
) -> AppResult<SubscriptionProfile> {
    let updated = Box::pin(sync_with_publication_and_progress(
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
        batch,
        Some(app_handle),
    ))
    .await?;

    if updated.probe_after_update == Some(true) && updated.reload_after_update != Some(false) {
        Box::pin(post_update_probe(app_handle, state, &updated)).await;
    }
    emit_sync_progress(Some(app_handle), &updated.id, "completed", None, None, 100);
    Ok(updated)
}

#[cfg(feature = "tool-node-probe")]
async fn post_update_probe(
    app_handle: &AppHandle,
    state: &AppState,
    subscription: &SubscriptionProfile,
) -> Option<()> {
    use crate::client_core::{ProbeJobKind, ProbeObservation, ProbeObservationSource};
    use crate::models::core_process::CoreProcessState;

    if subscription.reload_after_update == Some(false) {
        return None;
    }
    let running = crate::services::core_process::refresh_status(state)
        .ok()
        .is_some_and(|status| status.state == CoreProcessState::Running);
    if !running {
        return None;
    }
    let target_id = subscription.target_proxy_config_id.as_deref()?;
    let active_profile = lock(state.proxy_configs(), "proxy_config")
        .ok()?
        .iter()
        .find(|profile| profile.id == target_id && profile.active)
        .cloned()?;
    let content = active_profile.content.clone()?;
    let tags = advanced::proxy_node_tags(&content);
    if tags.is_empty() {
        return None;
    }
    let core = lock(state.app_config(), "app_config").ok()?.core.clone();
    let options = crate::services::core_config::ipc_options_from_app_config(&core);
    let url = crate::services::url_test::configured_url(state).ok()?;
    let scope = state.client_core_snapshot().scope;
    let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(8));

    let mut handles = Vec::with_capacity(tags.len());
    for tag in tags {
        let permit = semaphore.clone().acquire_owned().await.ok()?;
        let state_cloned = state.clone();
        let url_cloned = url.clone();
        let options_cloned = options.clone();
        let scope_cloned = scope.clone();
        handles.push(tauri::async_runtime::spawn(async move {
            let _permit = permit;
            let op_scope = format!("sub-post-probe:{tag}");
            let outcome = crate::services::native_operation::execute_async(
                &state_cloned,
                "kernel.probe",
                &op_scope,
                Duration::from_secs(12),
                crate::kernel::zero::commands::probe_outbound(
                    tag.clone(),
                    Some(url_cloned),
                    Some(options_cloned),
                ),
            )
            .await;
            let now = now_unix_ms();
            let (reachable, latency_ms, message) = match outcome {
                Ok(resp) => (resp.reachable, resp.latency_ms, resp.message),
                Err(err) => (false, None, Some(err.message)),
            };
            state_cloned.record_client_probe_observation(ProbeObservation {
                scope: scope_cloned,
                job_kind: ProbeJobKind::ScheduledPolicyObservation,
                target_tag: tag.clone(),
                reachable,
                latency_ms,
                message,
                source: ProbeObservationSource::ScheduledPolicy,
                observed_at_unix_ms: now,
                policy_tag: None,
                selected_tag: None,
            });
            tag
        }));
    }

    for handle in handles {
        let _ = handle.await;
    }
    let _ = app_handle.emit(
        crate::services::probe::CLIENT_CORE_UPDATED_EVENT,
        state.client_core_snapshot(),
    );
    Some(())
}

#[cfg(not(feature = "tool-node-probe"))]
async fn post_update_probe(
    _app_handle: &AppHandle,
    _state: &AppState,
    _subscription: &SubscriptionProfile,
) -> Option<()> {
    None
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
        None,
    ))
    .await
}

#[cfg(test)]
async fn sync_with_publish_and_derived_target_policy<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    publish: P,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert) -> F,
    F: std::future::Future<Output = AppResult<ProxyConfigProfile>>,
{
    Box::pin(sync_with_publication_and_policy(
        state,
        subscription,
        |input, _, _| async move {
            Box::pin(publish(input))
                .await
                .map(|profile| (profile, None))
        },
        true,
        None,
        derived_target_policy,
    ))
    .await
}

async fn sync_with_publication<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
    rejection_has_no_effect: bool,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    Box::pin(sync_with_publication_and_progress(
        state,
        subscription,
        publish,
        rejection_has_no_effect,
        batch,
        None,
    ))
    .await
}

async fn sync_with_publication_and_progress<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
    rejection_has_no_effect: bool,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
    progress_app: Option<&AppHandle>,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    Box::pin(sync_with_publication_and_policy_and_progress(
        state,
        subscription,
        publish,
        rejection_has_no_effect,
        batch,
        znet_client_capabilities::network::TargetAddressPolicy::PublicDomainsAllowProxied,
        progress_app,
    ))
    .await
}

async fn sync_with_publication_and_policy<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
    rejection_has_no_effect: bool,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    Box::pin(sync_with_publication_and_policy_and_progress(
        state,
        subscription,
        publish,
        rejection_has_no_effect,
        batch,
        derived_target_policy,
        None,
    ))
    .await
}

async fn sync_with_publication_and_policy_and_progress<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
    rejection_has_no_effect: bool,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    progress_app: Option<&AppHandle>,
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
        batch,
        derived_target_policy,
        progress_app,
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

#[allow(clippy::too_many_arguments)]
async fn fetch_and_publish<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    publish: P,
    phase: &SyncPublicationState,
    rejection_has_no_effect: bool,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    progress_app: Option<&AppHandle>,
) -> AppResult<SubscriptionProfile>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    emit_sync_progress(
        progress_app,
        &subscription.id,
        "fetching_config",
        None,
        None,
        18,
    );
    let (cache, cache_revision) =
        conditional_sync::load(state.capabilities().clone(), subscription.id.clone()).await?;
    let existing_profile = {
        let profiles = lock(state.proxy_configs(), "proxy_config")?;
        subscription
            .target_proxy_config_id
            .as_ref()
            .and_then(|id| profiles.iter().find(|profile| &profile.id == id))
            .cloned()
    };
    let cached_auto_ua = if is_auto_user_agent_setting(subscription.user_agent.as_deref())
        && is_auto_format(&subscription.format)
    {
        find_cached_auto_user_agent(&subscription, cache.as_ref(), existing_profile.as_ref())
    } else {
        None
    };
    let (candidate_user_agents, auto_ua_fallback) =
        resolve_subscription_user_agent_candidates(&subscription, cached_auto_ua);
    let extra_headers = if subscription.send_device_id == Some(true) {
        advanced::anonymous_device_headers()?
    } else {
        std::collections::BTreeMap::new()
    };
    let preserve_rules = subscription.preserve_rules != Some(false);

    // Resolve initial route according to `subscription.use_proxy`:
    // - `None`: direct-first; on transport/DNS/TLS/timeout failure auto-switches to proxy.
    // - `Some(false)`: explicit direct only.
    // - `Some(true)`: managed proxy -> Android isolated fetch session -> system/env proxy -> direct fallback.
    let mut active_fetch_session: Option<ActiveFetchSession> = None;
    let mut using_proxy_route = false;
    let mut route_resolver: RouteResolver = match subscription.use_proxy {
        Some(false) | None => std::sync::Arc::new(|_| {
            Ok(znet_client_capabilities::network::HopRoute::Static(
                znet_client_capabilities::network::Route::Direct,
            ))
        }),
        Some(true) => {
            let resolved = resolve_subscription_proxy_route_for_state(
                state,
                &subscription.url,
                true,
            )
            .await;
            if let Some(notice) = resolved.notice {
                emit_sync_notice(progress_app, &subscription.id, notice);
            }
            using_proxy_route = resolved.origin != ResolvedProxyOrigin::DirectFallback;
            active_fetch_session = resolved.fetch_session;
            resolved.resolver
        }
    };

    let preflight_resolver = route_resolver.clone();
    let target_url = subscription.url.clone();
    if let Err(error) = tauri::async_runtime::spawn_blocking(move || preflight_resolver(&target_url))
        .await
        .map_err(|_| AppError::internal("订阅路由解析工作线程中断，请重试"))?
    {
        if let Some(session) = active_fetch_session.take() {
            let _ = session.stop_and_wait_receipt().await;
        }
        return Err(error);
    }

    let mut auto_proxy_fallback_attempted = false;
    let mut resolved_attempt: Option<(String, SubscriptionFetch, ParsedSubscriptionConfig, usize)> =
        None;
    let mut last_retryable_error: Option<AppError> = None;

    let fetch_loop_result: AppResult<Option<SubscriptionProfile>> = async {
        'route_pass: loop {
            for (attempt_index, candidate_ua) in candidate_user_agents.iter().enumerate() {
                let has_more_candidates = attempt_index + 1 < candidate_user_agents.len();
                let validators = existing_profile
                    .as_ref()
                    .and_then(|profile| {
                        cache
                            .as_ref()
                            .filter(|cache| cache.matches(&subscription, candidate_ua, profile))
                    })
                    .map(conditional_sync::Cache::validators)
                    .unwrap_or_default();

                let fetch_started = std::time::Instant::now();
                let fetched = fetch_subscription_attempt(
                    state.capabilities().clone(),
                    subscription.url.clone(),
                    candidate_ua.clone(),
                    validators,
                    extra_headers.clone(),
                    route_resolver.clone(),
                    batch.clone(),
                )
                .await;
                log_import_stage("fetch", fetch_started);
                let response = match fetched {
                    Ok(resp) => resp,
                    Err(fetch_err) => {
                        if subscription.use_proxy.is_none()
                            && !auto_proxy_fallback_attempted
                            && is_auto_proxy_fallback_eligible(&fetch_err)
                        {
                            auto_proxy_fallback_attempted = true;
                            if let Some(fallback) = try_resolve_auto_proxy_fallback_for_state(
                                state,
                                &subscription.url,
                            )
                            .await
                            {
                                route_resolver = fallback.resolver;
                                active_fetch_session = fallback.fetch_session;
                                using_proxy_route = true;
                                emit_sync_notice(
                                    progress_app,
                                    &subscription.id,
                                    DIRECT_FAILED_AUTO_PROXY_NOTICE,
                                );
                                continue 'route_pass;
                            }
                        }
                        if auto_ua_fallback
                            && has_more_candidates
                            && (fetch_err.retryable_body_failure
                                || fetch_err
                                    .http_status
                                    .is_some_and(should_retry_auto_ua_http_status))
                        {
                            last_retryable_error = Some(fetch_err.error);
                            continue;
                        }
                        return Err(fetch_err.error);
                    }
                };

                if response.not_modified {
                    // Serialize against local material edits, then recheck both identities.
                    let _operation = state.proxy_config_operation().lock().await;
                    let (updated, refreshed) = conditional_sync::confirm_not_modified(
                        state,
                        &subscription,
                        candidate_ua,
                        cache.as_ref().ok_or_else(|| {
                            AppError::invalid_argument("304 没有已确认材料的条件请求记录")
                        })?,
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
                    return Ok(Some(updated));
                }

                emit_sync_progress(
                    progress_app,
                    &subscription.id,
                    "parsing_config",
                    None,
                    None,
                    36,
                );

                let decoded_payload = match subscription
                    .decrypt_password
                    .as_deref()
                    .filter(|password| !password.is_empty())
                {
                    Some(password) => {
                        match advanced::decrypt_subscription_payload(&response.content, password) {
                            Ok(text) => text,
                            Err(decrypt_err) => {
                                if auto_ua_fallback && has_more_candidates {
                                    last_retryable_error = Some(decrypt_err);
                                    continue;
                                }
                                return Err(decrypt_err);
                            }
                        }
                    }
                    None => response.content.clone(),
                };

                let payload_owned = decoded_payload.clone();
                let format_owned = subscription.format.clone();
                let parse_outcome = tauri::async_runtime::spawn_blocking(move || {
                    let started = std::time::Instant::now();
                    let parsed = parse_subscription_content_with_options(
                        &payload_owned,
                        &format_owned,
                        preserve_rules,
                    );
                    log_import_stage("format_total", started);
                    parsed
                })
                .await
                .map_err(|error| {
                    AppError::internal(format!("subscription parse worker failed: {error}"))
                })?;
                let parsed = match parse_outcome {
                    Ok(parsed) => parsed,
                    Err(_) => {
                        let parse_err = AppError {
                            code: "subscription_parse_error",
                            message: "订阅正文无法按所选格式解析或验证，未应用新配置".into(),
                            details: None,
                        };
                        if auto_ua_fallback && has_more_candidates {
                            last_retryable_error = Some(parse_err);
                            continue;
                        }
                        return Err(parse_err);
                    }
                };

                if auto_ua_fallback
                    && !parsed.has_proxy_providers()
                    && count_proxy_nodes(&parsed.content) == 0
                {
                    let empty_err = AppError {
                        code: "subscription_parse_error",
                        message: "订阅正文无法按所选格式解析或验证，未应用新配置".into(),
                        details: None,
                    };
                    if has_more_candidates {
                        last_retryable_error = Some(empty_err);
                        continue;
                    }
                    return Err(last_retryable_error.take().unwrap_or(empty_err));
                }

                resolved_attempt = Some((candidate_ua.clone(), response, parsed, attempt_index));
                break 'route_pass;
            }
            break 'route_pass;
        }
        Ok(None)
    }
    .await;

    match fetch_loop_result {
        Ok(Some(not_modified_updated)) => {
            if let Some(session) = active_fetch_session.take() {
                let _ = session.stop_and_wait_receipt().await;
            }
            return Ok(not_modified_updated);
        }
        Ok(None) => {}
        Err(error) => {
            if let Some(session) = active_fetch_session.take() {
                let _ = session.stop_and_wait_receipt().await;
            }
            return Err(error);
        }
    }

    let (user_agent, response, mut parsed, attempt_index) = match resolved_attempt {
        Some(attempt) => attempt,
        None => {
            if let Some(session) = active_fetch_session.take() {
                let _ = session.stop_and_wait_receipt().await;
            }
            return Err(last_retryable_error.unwrap_or_else(|| AppError {
                code: "subscription_parse_error",
                message: "订阅正文无法按所选格式解析或验证，未应用新配置".into(),
                details: None,
            }));
        }
    };

    let logged_user_agent =
        log_safe_resolved_user_agent(subscription.user_agent.as_deref(), &user_agent);
    crate::services::file_logger::emit(
        "info",
        "subscription",
        "subscription.user_agent.resolved",
        Some(json!({
            "subscriptionId": subscription.id,
            "userAgent": logged_user_agent,
            "detectedFormat": parsed.format,
            "attemptIndex": attempt_index,
            "usedCachedUserAgent": cached_auto_ua == Some(user_agent.as_str()),
        })),
    );
    if !parsed.has_proxy_providers() {
        if !preserve_rules {
            advanced::strip_imported_route_rules(&mut parsed.content);
            parsed.rule_providers.clear();
        }
        if let Some(filter) = subscription
            .node_filter
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let pending_rule_set_tags = parsed.pending_rule_set_tags();
            if let Err(error) = advanced::apply_node_filter_with_pending_rule_sets(
                &mut parsed.content,
                filter,
                &pending_rule_set_tags,
            ) {
                if let Some(session) = active_fetch_session.take() {
                    let _ = session.stop_and_wait_receipt().await;
                }
                return Err(error);
            }
        }
    }
    let site_icon_data_url = if subscription.fetch_site_icon == Some(true) {
        let icon_user_agent =
            advanced::site_icon_url_for(subscription.website_url.as_deref(), &subscription.url)
                .map(|icon_url| derived_request_user_agent(&subscription, &user_agent, &icon_url))
                .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string());
        advanced::fetch_site_icon(
            state.capabilities().clone(),
            subscription.website_url.clone(),
            subscription.url.clone(),
            icon_user_agent,
            route_resolver.clone(),
            batch,
        )
        .await
    } else {
        None
    };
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
        site_icon_data_url,
        last_resolved_user_agent: persisted_resolved_user_agent(
            subscription.user_agent.as_deref(),
            &user_agent,
        ),
    };

    let apply_result = Box::pin(apply_parsed_subscription(
        state,
        subscription,
        parsed,
        user_agent.clone(),
        route_resolver,
        using_proxy_route,
        active_fetch_session.take(),
        metadata,
        now,
        target_proxy_config_id,
        publish,
        phase,
        rejection_has_no_effect,
        derived_target_policy,
        progress_app,
    ))
    .await
    .map_err(sanitized_apply_error);

    let (updated, published, deferred_rule_sync) = apply_result?;
    // Publication and authoritative runtime reconciliation have already succeeded.
    // If the private validator write fails, its error describes this separate phase;
    // saved material and last successful sync remain intact.
    let _operation = state.proxy_config_operation().lock().await;
    let profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| Some(&profile.id) == updated.target_proxy_config_id.as_ref())
        .cloned()
        .ok_or_else(|| AppError::invalid_argument("已保存订阅的关联配置不存在"))?;
    let material_unchanged = profile.id == published.id
        && profile.updated_at_unix_ms == published.updated_at_unix_ms
        && profile.content == published.content;
    // Production UI sync (`progress_app.is_some()`) already validated `published` via
    // `validate_profile_before_persist_async` / `ZeroAdapter::validate_config`; skip
    // redundant 3rd & 4th `RuntimeConfig::parse` passes while preserving strict check for
    // direct test publishers.
    let updated_for_cache = updated.clone();
    let ua_for_cache = user_agent.clone();
    let published_for_cache = published.clone();
    let validators_for_cache = response.validators;
    let prevalidated = progress_app.is_some();
    let confirmed = tauri::async_runtime::spawn_blocking(move || {
        if prevalidated {
            conditional_sync::Cache::confirmed_prevalidated(
                &updated_for_cache,
                &ua_for_cache,
                &published_for_cache,
                &validators_for_cache,
            )
        } else {
            conditional_sync::Cache::confirmed(
                &updated_for_cache,
                &ua_for_cache,
                &published_for_cache,
                &validators_for_cache,
            )
        }
    })
    .await
    .map_err(|_| AppError::internal("条件同步记录校验任务中断"))??;
    let matches_committed = if material_unchanged {
        true
    } else {
        let confirmed_check = confirmed.clone();
        tauri::async_runtime::spawn_blocking(move || confirmed_check.matches_material(&profile))
            .await
            .map_err(|_| AppError::internal("条件同步记录校验任务中断"))?
    };
    if !matches_committed {
        if let Some(deferred) = deferred_rule_sync {
            deferred.release_session().await;
        }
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
    drop(_operation);

    match (progress_app, deferred_rule_sync) {
        (Some(app), Some(deferred)) => {
            spawn_background_rule_set_stage(app.clone(), state.clone(), updated.clone(), deferred);
        }
        (None, Some(deferred)) => {
            deferred.release_session().await;
        }
        (_, None) => {}
    }
    Ok(updated)
}

fn sanitized_apply_error(error: AppError) -> AppError {
    AppError {
        code: error.code,
        message: match error.code {
            "unconfirmed"
            | "internal"
            | "config_apply_uncertain"
            | "subscription_local_recovery_pending" => UNKNOWN_APPLY_MESSAGE.to_string(),
            "conflict" => "订阅来源或配置版本已变化，未确认新的运行状态；请刷新后核对".to_string(),
            "managed_proxy_lost" => MANAGED_PROXY_LOST_ERROR.to_string(),
            "rule_set_dependency_unavailable" => {
                if error.message.contains("远端规则集无法直连下载") {
                    "部分远端规则集无法直连下载，请开启「使用代理拉取订阅」或稍后重试，未应用新配置"
                        .to_string()
                } else {
                    "规则集依赖不可用（未能拉取或缺少内置规则资产），未应用新配置".to_string()
                }
            }
            "rule_reference_invalid" => "分流规则或规则集引用校验未通过，未应用新配置".to_string(),
            "invalid_argument" => sanitized_invalid_argument_apply_message(&error.message),
            _ => "配置准备或应用失败，请核对配置与运行状态".to_string(),
        },
        details: None,
    }
}

/// Map host-generated `invalid_argument` errors into curated, plain-Chinese, leak-proof
/// diagnostics. Never echoes raw URLs, tokens, IPs, credentials, node tags, or untrusted text.
fn sanitized_invalid_argument_apply_message(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("订阅第 ") {
        if rest.contains("条规则无法完整转换") {
            let rule_index: String = rest
                .chars()
                .take_while(|ch| ch.is_ascii_digit())
                .take(10)
                .collect();
            if !rule_index.is_empty() {
                return format!("第 {rule_index} 条分流规则不受支持或格式无效，未应用新配置");
            }
            return "存在不受支持或格式无效的分流规则，未应用新配置".to_string();
        }
    }
    if raw.contains(".mrs 二进制规则集缺少可靠的 YAML 镜像") {
        return "订阅引用的 .mrs 规则集缺少可用的文本镜像（可关闭「保留订阅规则」后重试），未应用新配置"
            .to_string();
    }
    if raw.contains("subscription rule provider definitions are missing or unsupported") {
        return "订阅引用了缺失或不受支持的规则集定义，未应用新配置".to_string();
    }
    if raw.contains("proxy-providers") && raw.contains("无可用代理节点") {
        return "拉取订阅节点列表后没有可用的代理节点，未应用新配置".to_string();
    }
    if raw.contains("不含受支持的代理协议节点") {
        return "配置中不含受支持的代理协议节点，未应用新配置".to_string();
    }
    if raw.contains("配置内容校验未通过") || raw.contains("Zero 原生校验未通过") {
        if raw.contains("部分代理节点参数无效") {
            return "配置内容校验未通过（部分代理节点参数无效或不受支持），未应用新配置"
                .to_string();
        }
        if raw.contains("策略组配置") {
            return "配置内容校验未通过（策略组配置或节点引用无效），未应用新配置".to_string();
        }
        if raw.contains("规则集定义") {
            return "配置内容校验未通过（规则集定义缺失或不可用），未应用新配置".to_string();
        }
        if raw.contains("分流规则格式") {
            return "配置内容校验未通过（分流规则格式或目标出口无效），未应用新配置".to_string();
        }
        if raw.contains("DNS 配置") {
            return "配置内容校验未通过（DNS 配置参数无效），未应用新配置".to_string();
        }
        if raw.contains("重复的节点") {
            return "配置内容校验未通过（存在空白或重复的节点/策略组名称），未应用新配置"
                .to_string();
        }
        return "配置内容校验未通过（存在不支持的协议或字段格式错误），未应用新配置".to_string();
    }
    if raw.contains("不兼容的显式传输层") {
        return "部分节点声明了不受支持或不兼容的传输层配置，未应用新配置".to_string();
    }
    if raw.contains("中转节点") {
        return "中转代理链（dialer-proxy）配置无效，未应用新配置".to_string();
    }
    if raw.contains("节点过滤规则") {
        return "节点过滤规则无效或未匹配到任何节点，未应用新配置".to_string();
    }
    if raw.contains("规则集") && raw.contains("ZRS") {
        return "规则集文件校验失败，未应用新配置".to_string();
    }
    "配置内容或规则依赖校验未通过，未应用新配置".to_string()
}

struct DeferredBackgroundRuleSync {
    target_proxy_config_id: String,
    raw_content: Value,
    sources: Vec<rule_set::ManagedRuleSetSource>,
    managed_tags: std::collections::BTreeSet<String>,
    route_resolver: RouteResolver,
    using_proxy_route: bool,
    active_fetch_session: Option<ActiveFetchSession>,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
}

impl DeferredBackgroundRuleSync {
    async fn release_session(mut self) {
        if let Some(session) = self.active_fetch_session.take() {
            let _ = session.stop_and_wait_receipt().await;
        }
    }
}

fn spawn_background_rule_set_stage(
    app_handle: AppHandle,
    state: AppState,
    subscription: SubscriptionProfile,
    mut deferred: DeferredBackgroundRuleSync,
) {
    tauri::async_runtime::spawn(async move {
        let total_sources = deferred.sources.len();
        let started_at = std::time::Instant::now();
        // P1-C: Never reuse Stage 1's isolated fetch session across Stage 2's 90s rule-sync
        // budget (Stage 1 + Stage 2 could exceed the native 120s TTL and leave `alive` stale).
        // Retire Stage 1's session immediately and acquire a fresh Stage 2 session sized to
        // RULE_SYNC_TOTAL_BUDGET.
        if let Some(stage1_session) = deferred.active_fetch_session.take() {
            let _ = stage1_session.stop_and_wait_receipt().await;
            if let Some(sample_url) = deferred.sources.first().map(|s| s.url.clone()) {
                let stage2_ttl = compute_fetch_session_ttl_seconds(rule_set::RULE_SYNC_TOTAL_BUDGET);
                let fresh = resolve_subscription_proxy_route_for_state_with_ttl(
                    &state,
                    &sample_url,
                    true,
                    stage2_ttl,
                )
                .await;
                deferred.route_resolver = fresh.resolver;
                deferred.active_fetch_session = fresh.fetch_session;
                deferred.using_proxy_route = fresh.origin != ResolvedProxyOrigin::DirectFallback;
            }
        }
        let subscription_id_for_progress = subscription.id.clone();
        let app_for_progress = app_handle.clone();
        let progress_cb = move |completed: usize, total: usize| {
            emit_sync_progress(
                Some(&app_for_progress),
                &subscription_id_for_progress,
                "loading_rules",
                Some(completed),
                Some(total),
                compute_loading_rules_percent(completed, total),
            );
        };
        let sync_result = rule_set::sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
            &state,
            &subscription.id,
            &subscription.name,
            deferred.sources.clone(),
            None,
            if deferred.using_proxy_route || subscription.use_proxy.is_some() {
                Some(deferred.route_resolver.clone())
            } else {
                None
            },
            deferred.derived_target_policy,
            Some(&progress_cb),
            rule_set::RULE_SYNC_TOTAL_BUDGET,
        )
        .await;

        let mut outcome = match sync_result {
            Ok(outcome) => outcome,
            Err(error) => {
                crate::services::file_logger::emit(
                    "warn",
                    "subscription",
                    "subscription.stage2_rule_sync.failed",
                    Some(json!({
                        "subscriptionId": subscription.id,
                        "code": error.code,
                    })),
                );
                if let Some(session) = deferred.active_fetch_session.take() {
                    let _ = session.stop_and_wait_receipt().await;
                }
                return;
            }
        };

        // If Stage 2 ran direct (`use_proxy == None` and not already proxied) and some rule
        // providers failed with transport errors, attempt one bounded proxy fallback pass
        // for ONLY the failed sources using remaining budget.
        let mut fallback_session: Option<ActiveFetchSession> = None;
        let failed_transport_tags: std::collections::HashSet<String> = outcome
            .failures
            .iter()
            .filter(|failure| {
                !failure.used_previous_artifact
                    && classify_rule_provider_failure_kind(&failure.message) == "transport"
            })
            .map(|failure| failure.tag.clone())
            .collect();
        let remaining_budget = rule_set::RULE_SYNC_TOTAL_BUDGET
            .checked_sub(started_at.elapsed())
            .unwrap_or(Duration::ZERO);
        if !deferred.using_proxy_route
            && subscription.use_proxy.is_none()
            && !failed_transport_tags.is_empty()
            && remaining_budget >= Duration::from_secs(5)
        {
            if let Some(sample_url) = deferred
                .sources
                .iter()
                .find(|s| failed_transport_tags.contains(&s.tag))
                .map(|s| s.url.clone())
            {
                let retry_ttl = compute_fetch_session_ttl_seconds(remaining_budget);
                if let Some(fallback) =
                    try_resolve_auto_proxy_fallback_for_state_with_ttl(&state, &sample_url, retry_ttl)
                        .await
                {
                    fallback_session = fallback.fetch_session;
                    let retry_sources: Vec<rule_set::ManagedRuleSetSource> = deferred
                        .sources
                        .iter()
                        .filter(|s| failed_transport_tags.contains(&s.tag))
                        .cloned()
                        .collect();
                    if let Ok(retry_outcome) = rule_set::sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
                        &state,
                        &subscription.id,
                        &subscription.name,
                        retry_sources,
                        None,
                        Some(fallback.resolver),
                        deferred.derived_target_policy,
                        None,
                        remaining_budget,
                    )
                    .await
                    {
                        let recovered_tags: std::collections::HashSet<String> = retry_outcome
                            .artifacts
                            .iter()
                            .map(|a| a.tag.clone())
                            .collect();
                        outcome
                            .artifacts
                            .retain(|a| !recovered_tags.contains(&a.tag));
                        outcome.artifacts.extend(retry_outcome.artifacts);
                        outcome
                            .failures
                            .retain(|f| !recovered_tags.contains(&f.tag));
                        outcome.omitted_tags.extend(retry_outcome.omitted_tags);
                    }
                }
            }
        }

        if let Some(session) = fallback_session.take() {
            let _ = session.stop_and_wait_receipt().await;
        }
        if let Some(session) = deferred.active_fetch_session.take() {
            let _ = session.stop_and_wait_receipt().await;
        }

        let mut managed_tags = deferred.managed_tags;
        let mut artifacts = outcome.artifacts;
        let mut omitted_tags: std::collections::BTreeSet<String> =
            outcome.omitted_tags.into_iter().collect();
        for failure in &outcome.failures {
            log_rule_provider_failure(&state, &subscription.id, &subscription.name, failure);
            if !failure.used_previous_artifact {
                omitted_tags.insert(failure.tag.clone());
            }
        }
        for tag in collect_referenced_builtin_rule_set_tags(&deferred.raw_content) {
            let Some(builtin_id) =
                crate::services::builtin_rules::builtin_id_for_subscription_tag(&tag)
            else {
                continue;
            };
            if let Ok(path) =
                crate::services::builtin_rules::ensure_builtin_artifact_path(&state, builtin_id)
            {
                managed_tags.insert(tag.clone());
                artifacts.push(rule_set::ManagedRuleSetArtifact { tag, path });
            }
        }

        let mut next_content = deferred.raw_content;
        if inject_synced_rule_sets(&mut next_content, &managed_tags, artifacts, &omitted_tags)
            .is_err()
        {
            return;
        }

        // Only apply Stage 2 update if the subscription still exists and has not been
        // edited/resynced since Stage 1 committed.
        let current_subscription = match lock(state.subscriptions(), "subscription") {
            Ok(list) => list
                .iter()
                .find(|item| item.id == subscription.id)
                .cloned(),
            Err(_) => None,
        };
        let Some(current_subscription) = current_subscription else {
            return;
        };
        if current_subscription.updated_at_unix_ms != subscription.updated_at_unix_ms {
            return;
        }
        let target_active = lock(state.proxy_configs(), "proxy_config")
            .ok()
            .and_then(|profiles| {
                profiles
                    .iter()
                    .find(|profile| profile.id == deferred.target_proxy_config_id)
                    .map(|profile| profile.active)
            })
            .unwrap_or(false);
        let upsert = build_synced_proxy_config_upsert(
            &current_subscription,
            &deferred.target_proxy_config_id,
            next_content.clone(),
            target_active,
        );
        let metadata = SyncMetadata {
            node_count: Some(count_proxy_nodes(&next_content)),
            upload_bytes: current_subscription.upload_bytes,
            download_bytes: current_subscription.download_bytes,
            total_bytes: current_subscription.total_bytes,
            expire_at_unix_ms: current_subscription.expire_at_unix_ms,
            site_icon_data_url: current_subscription.site_icon_data_url.clone(),
            last_resolved_user_agent: current_subscription.last_resolved_user_agent.clone(),
        };
        let next_source = synced_source_candidate(
            &current_subscription,
            &deferred.target_proxy_config_id,
            Some(&next_content),
            &metadata,
            current_subscription
                .last_sync_at_unix_ms
                .unwrap_or_else(now_unix_ms),
        );
        if proxy_config::upsert_ordinary_subscription_runtime(
            app_handle.clone(),
            upsert,
            &current_subscription,
            next_source,
        )
        .await
        .is_ok()
        {
            let _ = app_handle.emit(
                "subscriptions:updated",
                json!({ "subscriptionId": subscription.id }),
            );
        }
        if let Some(notice) =
            format_rule_set_partial_failure_notice(&outcome.failures, total_sources)
        {
            emit_sync_notice(Some(&app_handle), &subscription.id, &notice);
        }
    });
}

#[allow(clippy::too_many_arguments)]
async fn apply_parsed_subscription<P, F>(
    state: &AppState,
    subscription: SubscriptionProfile,
    mut parsed: ParsedSubscriptionConfig,
    user_agent: String,
    route_resolver: RouteResolver,
    using_proxy_route: bool,
    mut active_fetch_session: Option<ActiveFetchSession>,
    mut metadata: SyncMetadata,
    now: u64,
    target_proxy_config_id: String,
    publish: P,
    phase: &SyncPublicationState,
    rejection_has_no_effect: bool,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    progress_app: Option<&AppHandle>,
) -> AppResult<(
    SubscriptionProfile,
    ProxyConfigProfile,
    Option<DeferredBackgroundRuleSync>,
)>
where
    P: FnOnce(ProxyConfigUpsert, SubscriptionProfile, SubscriptionProfile) -> F,
    F: std::future::Future<Output = AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)>>,
{
    let deferred_rule_sync = if progress_app.is_some() && subscription.preserve_rules != Some(false)
    {
        match Box::pin(prepare_stage1_parsed_subscription(
            state,
            &subscription,
            parsed,
            user_agent,
            route_resolver,
            using_proxy_route,
            active_fetch_session.take(),
            derived_target_policy,
        ))
        .await
        {
            Ok((stage1_parsed, deferred)) => {
                parsed = stage1_parsed;
                deferred
            }
            Err((error, session)) => {
                if let Some(session) = session {
                    let _ = session.stop_and_wait_receipt().await;
                }
                return Err(error);
            }
        }
    } else {
        let prepared_result = Box::pin(prepare_parsed_subscription_with_policy_and_progress(
            state,
            &subscription,
            parsed,
            user_agent,
            route_resolver,
            None,
            derived_target_policy,
            progress_app,
        ))
        .await;
        if let Some(session) = active_fetch_session.take() {
            let _ = session.stop_and_wait_receipt().await;
        }
        parsed = prepared_result?;
        None
    };

    metadata.node_count = Some(count_proxy_nodes(&parsed.content));
    if let Err(error) = ensure_subscription_unchanged(state, &subscription) {
        if let Some(deferred) = deferred_rule_sync {
            deferred.release_session().await;
        }
        return Err(error);
    }
    emit_sync_progress(
        progress_app,
        &subscription.id,
        "applying_config",
        None,
        None,
        92,
    );
    let input = match prepare_synced_proxy_config_upsert(
        state,
        &subscription,
        &target_proxy_config_id,
        parsed,
    ) {
        Ok(input) => input,
        Err(error) => {
            if let Some(deferred) = deferred_rule_sync {
                deferred.release_session().await;
            }
            return Err(error);
        }
    };
    let next_source = synced_source_candidate(
        &subscription,
        &target_proxy_config_id,
        input.content.as_ref(),
        &metadata,
        now,
    );
    phase.set(SyncPublicationPhase::Publishing);
    let started = std::time::Instant::now();
    let result = Box::pin(publish(input, subscription.clone(), next_source)).await;
    log_import_stage("validate_and_publish_total", started);
    if rejection_has_no_effect && result.is_err() {
        phase.set(SyncPublicationPhase::Preparing);
    }
    let (published, confirmed_source) = match result {
        Ok(pair) => pair,
        Err(error) => {
            if let Some(deferred) = deferred_rule_sync {
                deferred.release_session().await;
            }
            return Err(error);
        }
    };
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
    let mut deferred_rule_sync = deferred_rule_sync;
    if let Some(deferred) = deferred_rule_sync.as_mut() {
        deferred.target_proxy_config_id = published.id.clone();
    }
    Ok((updated, published, deferred_rule_sync))
}

#[allow(clippy::too_many_arguments)]
async fn prepare_stage1_parsed_subscription(
    state: &AppState,
    subscription: &SubscriptionProfile,
    mut parsed: ParsedSubscriptionConfig,
    user_agent: String,
    route_resolver: RouteResolver,
    using_proxy_route: bool,
    mut active_fetch_session: Option<ActiveFetchSession>,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> Result<
    (ParsedSubscriptionConfig, Option<DeferredBackgroundRuleSync>),
    (AppError, Option<ActiveFetchSession>),
> {
    let preserve_rules = subscription.preserve_rules != Some(false);
    if let Some(clash_root) = parsed.pending_clash_root.take() {
        let proxy_providers = std::mem::take(&mut parsed.proxy_providers);
        if !proxy_providers.is_empty() {
            let fetched_providers = match fetch_clash_proxy_providers(
                state,
                subscription,
                &proxy_providers,
                &user_agent,
                route_resolver.clone(),
                None,
                derived_target_policy,
            )
            .await
            {
                Ok(providers) => providers,
                Err(error) => return Err((error, active_fetch_session)),
            };
            let has_inline_proxies = clash_root
                .get("proxies")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty());
            let has_provider_proxies = fetched_providers.iter().any(|(_, nodes)| !nodes.is_empty());
            if !has_inline_proxies && !has_provider_proxies {
                return Err((
                    AppError::invalid_argument(
                        "订阅 proxy-providers 拉取后无可用代理节点，未应用新配置",
                    ),
                    active_fetch_session,
                ));
            }
            let clash_root_owned = clash_root;
            let fetched_providers_owned = fetched_providers;
            let (content, rule_providers) = match tauri::async_runtime::spawn_blocking(move || {
                convert_clash_to_zero_with_providers(
                    &clash_root_owned,
                    preserve_rules,
                    &fetched_providers_owned,
                )
            })
            .await
            {
                Ok(Ok(pair)) => pair,
                Ok(Err(error)) => return Err((error, active_fetch_session)),
                Err(error) => {
                    return Err((
                        AppError::internal(format!(
                            "clash provider conversion worker failed: {error}"
                        )),
                        active_fetch_session,
                    ))
                }
            };
            if count_proxy_nodes(&content) == 0 {
                return Err((
                    AppError::invalid_argument(
                        "订阅 proxy-providers 拉取后无可用代理节点，未应用新配置",
                    ),
                    active_fetch_session,
                ));
            }
            parsed.content = content;
            parsed.rule_providers = rule_providers;
            if let Some(filter) = subscription
                .node_filter
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let pending_rule_set_tags = parsed.pending_rule_set_tags();
                if let Err(error) = advanced::apply_node_filter_with_pending_rule_sets(
                    &mut parsed.content,
                    filter,
                    &pending_rule_set_tags,
                ) {
                    return Err((error, active_fetch_session));
                }
            }
        }
    }

    let sources = if parsed.format.contains("clash") {
        std::mem::take(&mut parsed.rule_providers)
            .into_iter()
            .map(|provider| {
                let provider_ua =
                    derived_request_user_agent(subscription, &user_agent, &provider.url);
                rule_set::ManagedRuleSetSource {
                    tag: provider.tag,
                    url: provider.url,
                    format: provider.format,
                    update_interval_secs: provider.update_interval_secs,
                    user_agent: Some(provider_ua),
                }
            })
            .collect::<Vec<_>>()
    } else {
        let mut sources = match zero_url_rule_set_sources(&parsed.content, Some(user_agent.clone()))
        {
            Ok(sources) => sources,
            Err(error) => return Err((error, active_fetch_session)),
        };
        for source in &mut sources {
            source.user_agent = Some(derived_request_user_agent(
                subscription,
                &user_agent,
                &source.url,
            ));
        }
        sources
    };

    let mut managed_tags: std::collections::BTreeSet<String> = sources
        .iter()
        .map(|source| source.tag.clone())
        .collect();
    let raw_content_for_stage2 = parsed.content.clone();

    // Stage 1: wire cached ZRS artifacts + built-in rules immediately; omit uncached remote
    // tags so Stage 1 passes route_integrity::validate and makes nodes usable right away.
    let mut stage1_artifacts = match rule_set::existing_managed_subscription_artifacts(
        state,
        &subscription.id,
        &managed_tags,
    ) {
        Ok(items) => items,
        Err(error) => return Err((error, active_fetch_session)),
    };
    let cached_tags: std::collections::BTreeSet<String> =
        stage1_artifacts.iter().map(|a| a.tag.clone()).collect();
    let stage1_omitted_tags: std::collections::BTreeSet<String> = managed_tags
        .iter()
        .filter(|tag| !cached_tags.contains(*tag))
        .cloned()
        .collect();
    for tag in collect_referenced_builtin_rule_set_tags(&parsed.content) {
        let Some(builtin_id) =
            crate::services::builtin_rules::builtin_id_for_subscription_tag(&tag)
        else {
            continue;
        };
        let path = match crate::services::builtin_rules::ensure_builtin_artifact_path(
            state, builtin_id,
        ) {
            Ok(path) => path,
            Err(error) => return Err((error, active_fetch_session)),
        };
        managed_tags.insert(tag.clone());
        stage1_artifacts.push(rule_set::ManagedRuleSetArtifact { tag, path });
    }
    if let Err(error) = inject_synced_rule_sets(
        &mut parsed.content,
        &managed_tags,
        stage1_artifacts,
        &stage1_omitted_tags,
    ) {
        return Err((error, active_fetch_session));
    }

    if sources.is_empty() {
        if let Some(session) = active_fetch_session.take() {
            let _ = session.stop_and_wait_receipt().await;
        }
        return Ok((parsed, None));
    }

    let target_proxy_config_id = subscription
        .target_proxy_config_id
        .clone()
        .unwrap_or_default();
    let deferred = DeferredBackgroundRuleSync {
        target_proxy_config_id,
        raw_content: raw_content_for_stage2,
        sources,
        managed_tags,
        route_resolver,
        using_proxy_route,
        active_fetch_session: active_fetch_session.take(),
        derived_target_policy,
    };
    Ok((parsed, Some(deferred)))
}

async fn prepare_parsed_subscription(
    state: &AppState,
    subscription: &SubscriptionProfile,
    parsed: ParsedSubscriptionConfig,
    user_agent: String,
    route_resolver: RouteResolver,
    commit_guard: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
) -> AppResult<ParsedSubscriptionConfig> {
    Box::pin(prepare_parsed_subscription_with_policy(
        state,
        subscription,
        parsed,
        user_agent,
        route_resolver,
        commit_guard,
        znet_client_capabilities::network::TargetAddressPolicy::PublicDomainsAllowProxied,
    ))
    .await
}

async fn prepare_parsed_subscription_with_policy(
    state: &AppState,
    subscription: &SubscriptionProfile,
    parsed: ParsedSubscriptionConfig,
    user_agent: String,
    route_resolver: RouteResolver,
    commit_guard: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> AppResult<ParsedSubscriptionConfig> {
    Box::pin(prepare_parsed_subscription_with_policy_and_progress(
        state,
        subscription,
        parsed,
        user_agent,
        route_resolver,
        commit_guard,
        derived_target_policy,
        None,
    ))
    .await
}

#[allow(clippy::too_many_arguments)]
async fn prepare_parsed_subscription_with_policy_and_progress(
    state: &AppState,
    subscription: &SubscriptionProfile,
    mut parsed: ParsedSubscriptionConfig,
    user_agent: String,
    route_resolver: RouteResolver,
    commit_guard: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    derived_target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    progress_app: Option<&AppHandle>,
) -> AppResult<ParsedSubscriptionConfig> {
    let preserve_rules = subscription.preserve_rules != Some(false);
    if let Some(clash_root) = parsed.pending_clash_root.take() {
        let proxy_providers = std::mem::take(&mut parsed.proxy_providers);
        if !proxy_providers.is_empty() {
            if let Some(guard) = commit_guard {
                guard()?;
            }
            let fetched_providers = fetch_clash_proxy_providers(
                state,
                subscription,
                &proxy_providers,
                &user_agent,
                route_resolver.clone(),
                commit_guard,
                derived_target_policy,
            )
            .await?;
            let has_inline_proxies = clash_root
                .get("proxies")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty());
            let has_provider_proxies = fetched_providers.iter().any(|(_, nodes)| !nodes.is_empty());
            if !has_inline_proxies && !has_provider_proxies {
                return Err(AppError::invalid_argument(
                    "订阅 proxy-providers 拉取后无可用代理节点，未应用新配置",
                ));
            }
            let clash_root_owned = clash_root;
            let fetched_providers_owned = fetched_providers;
            let (content, rule_providers) = tauri::async_runtime::spawn_blocking(move || {
                convert_clash_to_zero_with_providers(
                    &clash_root_owned,
                    preserve_rules,
                    &fetched_providers_owned,
                )
            })
            .await
            .map_err(|error| {
                AppError::internal(format!("clash provider conversion worker failed: {error}"))
            })??;
            if count_proxy_nodes(&content) == 0 {
                return Err(AppError::invalid_argument(
                    "订阅 proxy-providers 拉取后无可用代理节点，未应用新配置",
                ));
            }
            parsed.content = content;
            parsed.rule_providers = rule_providers;
            if !preserve_rules {
                advanced::strip_imported_route_rules(&mut parsed.content);
                parsed.rule_providers.clear();
            }
            if let Some(filter) = subscription
                .node_filter
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let pending_rule_set_tags = parsed.pending_rule_set_tags();
                let _ = advanced::apply_node_filter_with_pending_rule_sets(
                    &mut parsed.content,
                    filter,
                    &pending_rule_set_tags,
                )?;
            }
        }
    }
    if subscription.preserve_rules == Some(false) {
        advanced::strip_imported_route_rules(&mut parsed.content);
        parsed.rule_providers.clear();
        if let Some(guard) = commit_guard {
            guard()?;
        }
        crate::services::route_integrity::validate(&parsed.content)?;
        return Ok(parsed);
    }
    let sources = if parsed.format.contains("clash") {
        std::mem::take(&mut parsed.rule_providers)
            .into_iter()
            .map(|provider| {
                let provider_ua =
                    derived_request_user_agent(subscription, &user_agent, &provider.url);
                rule_set::ManagedRuleSetSource {
                    tag: provider.tag,
                    url: provider.url,
                    format: provider.format,
                    update_interval_secs: provider.update_interval_secs,
                    user_agent: Some(provider_ua),
                }
            })
            .collect::<Vec<_>>()
    } else {
        let mut sources = zero_url_rule_set_sources(&parsed.content, Some(user_agent.clone()))?;
        for source in &mut sources {
            source.user_agent = Some(derived_request_user_agent(
                subscription,
                &user_agent,
                &source.url,
            ));
        }
        sources
    };
    let mut managed_tags = sources
        .iter()
        .map(|source| source.tag.clone())
        .collect::<std::collections::BTreeSet<_>>();
    if let Some(guard) = commit_guard {
        guard()?;
    }
    let total_rule_sources = sources.len();
    if total_rule_sources > 0 {
        emit_sync_progress(
            progress_app,
            &subscription.id,
            "loading_rules",
            Some(0),
            Some(total_rule_sources),
            42,
        );
    }
    let subscription_id_for_progress = subscription.id.as_str();
    let rule_progress_cb = |completed: usize, total: usize| {
        emit_sync_progress(
            progress_app,
            subscription_id_for_progress,
            "loading_rules",
            Some(completed),
            Some(total),
            compute_loading_rules_percent(completed, total),
        );
    };
    let on_rule_progress: Option<&(dyn Fn(usize, usize) + Send + Sync)> =
        if progress_app.is_some() && total_rule_sources > 0 {
            Some(&rule_progress_cb)
        } else {
            None
        };
    let outcome =
        rule_set::sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
            state,
            &subscription.id,
            &subscription.name,
            sources,
            commit_guard,
            subscription.use_proxy.map(|_| route_resolver),
            derived_target_policy,
            on_rule_progress,
            rule_set::RULE_SYNC_TOTAL_BUDGET,
        )
        .await?;
    if let Some(guard) = commit_guard {
        guard()?;
    }
    let mut artifacts = outcome.artifacts;
    let omitted_tags: std::collections::BTreeSet<String> =
        outcome.omitted_tags.into_iter().collect();
    for tag in collect_referenced_builtin_rule_set_tags(&parsed.content) {
        let Some(builtin_id) =
            crate::services::builtin_rules::builtin_id_for_subscription_tag(&tag)
        else {
            continue;
        };
        let path = crate::services::builtin_rules::ensure_builtin_artifact_path(state, builtin_id)?;
        managed_tags.insert(tag.clone());
        artifacts.push(rule_set::ManagedRuleSetArtifact { tag, path });
    }
    let injection =
        inject_synced_rule_sets(&mut parsed.content, &managed_tags, artifacts, &omitted_tags);
    let has_transport_failure = outcome.failures.iter().any(|failure| {
        !failure.used_previous_artifact
            && classify_rule_provider_failure_kind(&failure.message) == "transport"
    });
    for failure in outcome.failures {
        log_rule_provider_failure(state, &subscription.id, &subscription.name, &failure);
    }

    injection.map_err(|error| {
        if has_transport_failure && error.code == "rule_set_dependency_unavailable" {
            AppError {
                code: "rule_set_dependency_unavailable",
                message:
                    "部分远端规则集无法直连下载，请开启「使用代理拉取订阅」或稍后重试，未应用新配置"
                        .to_string(),
                details: error.details,
            }
        } else {
            error
        }
    })?;
    if let Some(guard) = commit_guard {
        guard()?;
    }
    Ok(parsed)
}

fn default_user_agent_for_format(format: &str) -> &'static str {
    match format.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "clash" | "clash-yaml" | "yaml" | "clash-base64-yaml" | "base64-yaml" => {
            DEFAULT_CLASH_USER_AGENT
        }
        "sing-box" | "singbox" | "sing-box-json" | "singbox-json" => SINGBOX_USER_AGENT,
        "surge" | "surge-ini" => SURGE_USER_AGENT,
        "shadowrocket" => SHADOWROCKET_USER_AGENT,
        "v2ray" | "v2rayn" => V2RAYN_USER_AGENT,
        _ => DEFAULT_USER_AGENT,
    }
}

fn is_auto_format(format: &str) -> bool {
    matches!(format.trim().to_ascii_lowercase().as_str(), "" | "auto")
}

fn url_has_query_token(url_lower: &str, token: &str) -> bool {
    let without_fragment = url_lower.split('#').next().unwrap_or(url_lower);
    if let Some((_, query)) = without_fragment.split_once('?') {
        return query.split('&').any(|segment| {
            segment == token
                || segment
                    .strip_prefix(token)
                    .is_some_and(|rest| rest.starts_with('='))
        });
    }
    let needle = format!("&{token}");
    let mut search = without_fragment;
    while let Some(idx) = search.find(&needle) {
        let after = &search[idx + needle.len()..];
        if after.is_empty() || after.starts_with('&') || after.starts_with('=') {
            return true;
        }
        search = after;
    }
    false
}

fn preferred_user_agent_from_url(url: &str) -> &'static str {
    let lower = url.to_ascii_lowercase();
    if lower.contains("sing-box")
        || lower.contains("singbox")
        || lower.contains("target=singbox")
        || url_has_query_token(&lower, "sb")
    {
        return SINGBOX_USER_AGENT;
    }
    if lower.contains("v2ray") || lower.contains("sub=v2ray") || url_has_query_token(&lower, "b64")
    {
        return V2RAYN_USER_AGENT;
    }
    if lower.contains("shadowrocket") {
        return SHADOWROCKET_USER_AGENT;
    }
    if lower.contains("surge") {
        return SURGE_USER_AGENT;
    }
    DEFAULT_CLASH_USER_AGENT
}

fn build_auto_user_agent_candidates(url: &str, cached_user_agent: Option<&str>) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::with_capacity(AUTO_USER_AGENT_FALLBACK_CHAIN.len() + 2);
    let mut push_unique = |ua: &str| {
        let trimmed = ua.trim();
        if !trimmed.is_empty() && !candidates.iter().any(|existing| existing == trimmed) {
            candidates.push(trimmed.to_string());
        }
    };
    if let Some(cached) = cached_user_agent {
        push_unique(cached);
    }
    push_unique(preferred_user_agent_from_url(url));
    for ua in AUTO_USER_AGENT_FALLBACK_CHAIN {
        push_unique(ua);
    }
    candidates
}

fn is_auto_user_agent_setting(user_agent: Option<&str>) -> bool {
    matches!(user_agent.map(str::trim), None | Some(""))
}

fn log_safe_resolved_user_agent(
    configured_user_agent: Option<&str>,
    resolved_user_agent: &str,
) -> &'static str {
    if !is_auto_user_agent_setting(configured_user_agent) {
        return "manual";
    }
    ALL_KNOWN_AUTO_USER_AGENTS
        .iter()
        .copied()
        .find(|&candidate| candidate == resolved_user_agent)
        .unwrap_or("manual")
}

fn persisted_resolved_user_agent(
    configured_user_agent: Option<&str>,
    resolved_user_agent: &str,
) -> Option<String> {
    if is_auto_user_agent_setting(configured_user_agent) {
        return ALL_KNOWN_AUTO_USER_AGENTS
            .iter()
            .copied()
            .find(|&candidate| candidate == resolved_user_agent)
            .map(str::to_string);
    }
    configured_user_agent
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn derived_request_user_agent(
    subscription: &SubscriptionProfile,
    resolved_subscription_ua: &str,
    derived_url: &str,
) -> String {
    if is_auto_user_agent_setting(subscription.user_agent.as_deref()) {
        return resolved_subscription_ua.to_string();
    }
    let same_origin = znet_client_capabilities::network::origin(&subscription.url)
        .ok()
        .zip(znet_client_capabilities::network::origin(derived_url).ok())
        .is_some_and(|(sub_origin, target_origin)| sub_origin == target_origin);
    if same_origin {
        resolved_subscription_ua.to_string()
    } else {
        DEFAULT_USER_AGENT.to_string()
    }
}

fn resolve_subscription_user_agent_candidates(
    subscription: &SubscriptionProfile,
    cached_user_agent: Option<&str>,
) -> (Vec<String>, bool) {
    if !is_auto_user_agent_setting(subscription.user_agent.as_deref()) {
        if let Some(manual) = subscription
            .user_agent
            .as_deref()
            .map(str::trim)
            .filter(|ua| !ua.is_empty())
        {
            return (vec![manual.to_string()], false);
        }
    }
    if is_auto_format(&subscription.format) {
        return (
            build_auto_user_agent_candidates(&subscription.url, cached_user_agent),
            true,
        );
    }
    (
        vec![default_user_agent_for_format(&subscription.format).to_string()],
        false,
    )
}

fn should_retry_auto_ua_http_status(status: u16) -> bool {
    matches!(status, 400 | 403 | 406 | 415 | 422)
}

fn find_cached_auto_user_agent(
    subscription: &SubscriptionProfile,
    cache: Option<&conditional_sync::Cache>,
    profile: Option<&ProxyConfigProfile>,
) -> Option<&'static str> {
    let (cache, profile) = (cache?, profile?);
    ALL_KNOWN_AUTO_USER_AGENTS
        .iter()
        .copied()
        .find(|candidate| cache.matches_user_agent(subscription, candidate, profile))
}

fn classify_rule_provider_failure_kind(message: &str) -> &'static str {
    if message.contains("PermissionDenied")
        || message.contains("AdmissionDenied")
        || message.contains("访问策略拒绝")
    {
        return "permission_denied";
    }
    if message.contains("Transport")
        || message.contains("Deadline")
        || message.contains("Expired")
        || message.contains("Busy")
        || message.contains("返回 HTTP ")
        || message.contains("条件验证头")
    {
        return "transport";
    }
    if message.contains("invalid")
        || message.contains("Invalid")
        || message.contains("unsupported")
        || message.contains("UTF-8")
        || message.contains("compilation failed")
        || message.contains("YAML")
        || message.contains("ZRS")
    {
        return "invalid_format";
    }
    "other"
}

fn log_rule_provider_failure(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    failure: &rule_set::ManagedRuleSetFailure,
) {
    let error_kind = classify_rule_provider_failure_kind(&failure.message);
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
            "errorKind": error_kind,
        }),
    );
}

fn inject_synced_rule_sets(
    content: &mut Value,
    managed_tags: &std::collections::BTreeSet<String>,
    artifacts: Vec<rule_set::ManagedRuleSetArtifact>,
    omitted_tags: &std::collections::BTreeSet<String>,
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
            .is_none_or(|tag| !managed_tags.contains(tag) && !omitted_tags.contains(tag))
    });
    definitions.extend(artifacts.into_iter().map(|artifact| {
        json!({
            "tag": artifact.tag,
            "type": "file",
            "path": artifact.path,
            "format": "zrs"
        })
    }));
    if !omitted_tags.is_empty() {
        prune_omitted_rule_set_references(content, omitted_tags);
    }
    crate::services::route_integrity::validate(content)?;
    Ok(())
}

fn prune_omitted_rule_set_references(
    content: &mut Value,
    omitted_tags: &std::collections::BTreeSet<String>,
) {
    if let Some(rules) = content
        .pointer_mut("/route/rules")
        .and_then(Value::as_array_mut)
    {
        rules.retain_mut(|rule| {
            let Some(condition) = rule.get_mut("condition") else {
                return true;
            };
            prune_omitted_rule_set_condition(condition, omitted_tags)
        });
    }
    if let Some(bypass) = content
        .pointer_mut("/route/bypass")
        .and_then(Value::as_array_mut)
    {
        bypass.retain_mut(|condition| prune_omitted_rule_set_condition(condition, omitted_tags));
    }
    if let Some(dispatch) = content
        .pointer_mut("/runtime/dns/dispatch")
        .and_then(Value::as_array_mut)
    {
        dispatch.retain_mut(|rule| {
            let Some(condition) = rule.get_mut("condition") else {
                return true;
            };
            prune_omitted_rule_set_condition(condition, omitted_tags)
        });
    }
}

fn prune_omitted_rule_set_condition(
    condition: &mut Value,
    omitted_tags: &std::collections::BTreeSet<String>,
) -> bool {
    let Some(object) = condition.as_object_mut() else {
        return true;
    };
    match object.get("type").and_then(Value::as_str) {
        Some("rule_set") => {
            if let Some(tag) = object.get("tag").and_then(Value::as_str) {
                return !omitted_tags.contains(tag);
            }
            if let Some(tags) = object.get_mut("tags").and_then(Value::as_array_mut) {
                tags.retain(|value| value.as_str().is_none_or(|tag| !omitted_tags.contains(tag)));
                return !tags.is_empty();
            }
            true
        }
        Some("or") => {
            let list_key = if object.contains_key("items") {
                "items"
            } else if object.contains_key("conditions") {
                "conditions"
            } else {
                return true;
            };
            let Some(children) = object.get_mut(list_key).and_then(Value::as_array_mut) else {
                return true;
            };
            children.retain_mut(|child| prune_omitted_rule_set_condition(child, omitted_tags));
            if children.is_empty() {
                return false;
            }
            if children.len() == 1 {
                let single = children.remove(0);
                *condition = single;
            }
            true
        }
        Some("and") => {
            let list_key = if object.contains_key("items") {
                "items"
            } else if object.contains_key("conditions") {
                "conditions"
            } else {
                return true;
            };
            let Some(children) = object.get_mut(list_key).and_then(Value::as_array_mut) else {
                return true;
            };
            for child in children.iter_mut() {
                if !prune_omitted_rule_set_condition(child, omitted_tags) {
                    return false;
                }
            }
            !children.is_empty()
        }
        Some("not") => {
            let inner_key = if object.contains_key("item") {
                "item"
            } else if object.contains_key("condition") {
                "condition"
            } else {
                return true;
            };
            let Some(child) = object.get_mut(inner_key) else {
                return true;
            };
            prune_omitted_rule_set_condition(child, omitted_tags)
        }
        _ => true,
    }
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
        || current.use_proxy != snapshot.use_proxy
        || current.node_filter != snapshot.node_filter
        || current.website_url != snapshot.website_url
        || current.decrypt_password != snapshot.decrypt_password
        || current.reload_after_update != snapshot.reload_after_update
        || current.probe_after_update != snapshot.probe_after_update
        || current.send_device_id != snapshot.send_device_id
        || current.preserve_rules != snapshot.preserve_rules
        || current.prefer_profile_dns != snapshot.prefer_profile_dns
        || current.fetch_site_icon != snapshot.fetch_site_icon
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

const NO_PROXY_AVAILABLE_ERROR: &str =
    "已开启使用代理拉取订阅，但代理内核未运行且未检测到系统代理；请先开启代理或关闭该选项后重试";
const SOCKS5_ONLY_LOCAL_PROXY_ERROR: &str =
    "已开启使用代理拉取订阅，但当前本地代理仅启用了 SOCKS5 入站且未检测到可用的 HTTP/HTTPS 系统代理；请启用 mixed 或 http 本地入站，或关闭该选项后重试";
const MANAGED_PROXY_LOST_CODE: &str = "managed_proxy_lost";
const MANAGED_PROXY_LOST_ERROR: &str =
    "受管本地代理已停止或监听端点已变化，已中止继续使用旧代理端口；请重新启动代理后重试";

pub(crate) type RouteResolver = std::sync::Arc<
    dyn Fn(&str) -> AppResult<znet_client_capabilities::network::HopRoute<AppError>> + Send + Sync,
>;

type ManagedDialAcquire = std::sync::Arc<
    dyn Fn(
            &crate::runtime_host::OwnedManagedHttpProxy,
        ) -> Option<crate::runtime_host::ManagedProxyDialGuard>
        + Send
        + Sync,
>;

fn make_managed_proxy_hop_route(
    expected: crate::runtime_host::OwnedManagedHttpProxy,
    owned_managed_proxy: std::sync::Arc<
        dyn Fn() -> Option<crate::runtime_host::OwnedManagedHttpProxy> + Send + Sync,
    >,
    acquire_dial_guard: ManagedDialAcquire,
) -> AppResult<znet_client_capabilities::network::HopRoute<AppError>> {
    use crate::configuration::preferences::LocalHttpProxyEndpoint;
    use std::sync::atomic::Ordering;
    use znet_client_capabilities::network::{DialAcquire, DialLease, DialVerify, HopRoute};
    let LocalHttpProxyEndpoint::Http { host, port } = expected.endpoint.clone() else {
        return Err(AppError {
            code: MANAGED_PROXY_LOST_CODE,
            message: MANAGED_PROXY_LOST_ERROR.into(),
            details: None,
        });
    };
    let expected_for_dial = expected.clone();
    let acquire_dial_lease: DialAcquire<AppError> = std::sync::Arc::new(move || {
        let guard = acquire_dial_guard(&expected_for_dial).ok_or_else(|| AppError {
            code: MANAGED_PROXY_LOST_CODE,
            message: MANAGED_PROXY_LOST_ERROR.into(),
            details: None,
        })?;
        Ok(Box::new(guard) as DialLease)
    });
    let expected_alive = expected.proxy_alive.clone();
    let verify_after_transfer: DialVerify<AppError> = std::sync::Arc::new(move || {
        if !expected_alive.load(Ordering::SeqCst)
            || owned_managed_proxy().as_ref() != Some(&expected)
        {
            return Err(AppError {
                code: MANAGED_PROXY_LOST_CODE,
                message: MANAGED_PROXY_LOST_ERROR.into(),
                details: None,
            });
        }
        Ok(())
    });
    Ok(HopRoute::GuardedProxy {
        host,
        port,
        acquire_dial_lease,
        verify_after_transfer,
    })
}

fn resolve_env_http_proxy_for_url(
    target: &reqwest::Url,
    env_lookup: &(impl Fn(&str) -> Option<String> + ?Sized),
) -> Option<String> {
    if crate::services::system_proxy::url_matches_no_proxy_env(target, env_lookup) {
        return None;
    }
    let vars: &[&str] = match target.scheme().to_ascii_lowercase().as_str() {
        "https" => &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"],
        "http" => &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"],
        _ => return None,
    };
    vars.iter()
        .filter_map(|key| env_lookup(key))
        .find_map(|value| crate::services::system_proxy::normalize_concrete_http_proxy_url(&value))
}

pub(crate) fn build_subscription_route_resolver(
    state: &AppState,
    use_proxy: Option<bool>,
) -> RouteResolver {
    let owned_state = state.clone();
    let dial_state = state.clone();
    let blocked_state = state.clone();
    build_subscription_route_resolver_with_dial_probe(
        use_proxy,
        std::sync::Arc::new(move || owned_state.owned_managed_http_proxy()),
        std::sync::Arc::new(move |expected| dial_state.begin_managed_proxy_dial(expected)),
        std::sync::Arc::new(move |proxy_url| {
            blocked_state.is_suspended_or_retired_managed_proxy_url(proxy_url)
        }),
        std::sync::Arc::new(crate::services::system_proxy::http_proxy_for_url),
        std::sync::Arc::new(|key| std::env::var(key).ok()),
    )
}

pub(crate) fn build_subscription_route_resolver_with_probes(
    use_proxy: Option<bool>,
    owned_managed_proxy: std::sync::Arc<
        dyn Fn() -> Option<crate::runtime_host::OwnedManagedHttpProxy> + Send + Sync,
    >,
    desktop_system_proxy: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    env_lookup: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
) -> RouteResolver {
    build_subscription_route_resolver_with_probes_and_blocked(
        use_proxy,
        owned_managed_proxy,
        std::sync::Arc::new(|_| false),
        desktop_system_proxy,
        env_lookup,
    )
}

fn build_subscription_route_resolver_with_probes_and_blocked(
    use_proxy: Option<bool>,
    owned_managed_proxy: std::sync::Arc<
        dyn Fn() -> Option<crate::runtime_host::OwnedManagedHttpProxy> + Send + Sync,
    >,
    is_blocked_managed_proxy: std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>,
    desktop_system_proxy: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    env_lookup: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
) -> RouteResolver {
    let probe_for_dial = owned_managed_proxy.clone();
    let acquire_dial_guard: ManagedDialAcquire = std::sync::Arc::new(move |expected| {
        let guard = expected.dial_gate.try_acquire_read()?;
        if !expected
            .proxy_alive
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return None;
        }
        if probe_for_dial().as_ref() != Some(expected) {
            return None;
        }
        Some(guard)
    });
    build_subscription_route_resolver_with_dial_probe(
        use_proxy,
        owned_managed_proxy,
        acquire_dial_guard,
        is_blocked_managed_proxy,
        desktop_system_proxy,
        env_lookup,
    )
}

fn build_subscription_route_resolver_with_dial_probe(
    use_proxy: Option<bool>,
    owned_managed_proxy: std::sync::Arc<
        dyn Fn() -> Option<crate::runtime_host::OwnedManagedHttpProxy> + Send + Sync,
    >,
    acquire_dial_guard: ManagedDialAcquire,
    is_blocked_managed_proxy: std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>,
    desktop_system_proxy: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    env_lookup: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
) -> RouteResolver {
    use crate::configuration::preferences::LocalHttpProxyEndpoint;
    use std::sync::atomic::Ordering;
    use znet_client_capabilities::network::{HopRoute, Route};
    match use_proxy {
        None => std::sync::Arc::new(|_| Ok(HopRoute::Static(Route::System))),
        Some(false) => std::sync::Arc::new(|_| Ok(HopRoute::Static(Route::Direct))),
        Some(true) => {
            let pinned_managed_owner = std::sync::Arc::new(std::sync::Mutex::new(
                None::<crate::runtime_host::OwnedManagedHttpProxy>,
            ));
            std::sync::Arc::new(move |target_url: &str| {
                let parsed_target = crate::services::system_proxy::parse_http_target_url(
                    target_url,
                )
                .ok_or_else(|| {
                    AppError::invalid_argument("订阅地址无效：仅支持 http:// 或 https:// 地址")
                })?;
                let pinned = pinned_managed_owner
                    .lock()
                    .map_err(|_| AppError::internal("managed proxy ownership lock poisoned"))?
                    .clone();
                if let Some(expected) = pinned {
                    if !expected.proxy_alive.load(Ordering::SeqCst)
                        || owned_managed_proxy().as_ref() != Some(&expected)
                    {
                        return Err(AppError {
                            code: MANAGED_PROXY_LOST_CODE,
                            message: MANAGED_PROXY_LOST_ERROR.into(),
                            details: None,
                        });
                    }
                    if crate::services::system_proxy::url_matches_no_proxy_env(
                        &parsed_target,
                        &*env_lookup,
                    ) {
                        return Err(AppError::invalid_argument(NO_PROXY_AVAILABLE_ERROR));
                    }
                    return make_managed_proxy_hop_route(
                        expected,
                        owned_managed_proxy.clone(),
                        acquire_dial_guard.clone(),
                    );
                }

                if crate::services::system_proxy::url_matches_no_proxy_env(
                    &parsed_target,
                    &*env_lookup,
                ) {
                    return Err(AppError::invalid_argument(NO_PROXY_AVAILABLE_ERROR));
                }

                let mut socks5_only_core = false;
                if let Some(owned) = owned_managed_proxy() {
                    if owned.proxy_alive.load(Ordering::SeqCst) {
                        match &owned.endpoint {
                            LocalHttpProxyEndpoint::Http { .. } => {
                                let mut guard = pinned_managed_owner.lock().map_err(|_| {
                                    AppError::internal("managed proxy ownership lock poisoned")
                                })?;
                                *guard = Some(owned.clone());
                                return make_managed_proxy_hop_route(
                                    owned,
                                    owned_managed_proxy.clone(),
                                    acquire_dial_guard.clone(),
                                );
                            }
                            LocalHttpProxyEndpoint::Socks5Only => {
                                socks5_only_core = true;
                            }
                            LocalHttpProxyEndpoint::Unavailable => {}
                        }
                    }
                }
                if let Some(system_proxy_url) = desktop_system_proxy(target_url).and_then(|value| {
                    crate::services::system_proxy::normalize_concrete_http_proxy_url(&value)
                }) {
                    if is_blocked_managed_proxy(&system_proxy_url) {
                        return Err(AppError {
                            code: MANAGED_PROXY_LOST_CODE,
                            message: MANAGED_PROXY_LOST_ERROR.into(),
                            details: None,
                        });
                    }
                    return Ok(HopRoute::Static(Route::Proxy(system_proxy_url)));
                }
                if let Some(env_proxy_url) =
                    resolve_env_http_proxy_for_url(&parsed_target, &*env_lookup)
                {
                    if is_blocked_managed_proxy(&env_proxy_url) {
                        return Err(AppError {
                            code: MANAGED_PROXY_LOST_CODE,
                            message: MANAGED_PROXY_LOST_ERROR.into(),
                            details: None,
                        });
                    }
                    return Ok(HopRoute::Static(Route::Proxy(env_proxy_url)));
                }
                if socks5_only_core {
                    return Err(AppError::invalid_argument(SOCKS5_ONLY_LOCAL_PROXY_ERROR));
                }
                Err(AppError::invalid_argument(NO_PROXY_AVAILABLE_ERROR))
            })
        }
    }
}

type FetchSessionStopFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send>>;
type FetchSessionStopFn = Box<dyn FnOnce(String) -> FetchSessionStopFuture + Send>;
type FetchSessionStartFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Option<ActiveFetchSession>>> + Send>>;
type FetchSessionStarter =
    std::sync::Arc<dyn Fn(u32) -> FetchSessionStartFuture + Send + Sync>;

const MIN_FETCH_SESSION_TTL_SECONDS: u32 = 10;
const DEFAULT_FETCH_SESSION_TTL_SECONDS: u32 = 120;
const MAX_FETCH_SESSION_TTL_SECONDS: u32 = 120;

fn compute_fetch_session_ttl_seconds(budget: Duration) -> u32 {
    budget
        .as_secs()
        .saturating_add(15)
        .clamp(
            MIN_FETCH_SESSION_TTL_SECONDS as u64,
            MAX_FETCH_SESSION_TTL_SECONDS as u64,
        ) as u32
}

/// Lease over an isolated per-import temporary proxy session (Android `nativeFetchStart` /
/// `nativeFetchStop` in production; injectable in tests).
///
/// Credentials embedded in `http_proxy_url` are redacted in `Debug` and never logged.
pub(crate) struct ActiveFetchSession {
    instance: String,
    http_proxy_url: String,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    expires_at: std::time::Instant,
    stopper: Option<FetchSessionStopFn>,
}

impl std::fmt::Debug for ActiveFetchSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveFetchSession")
            .field("instance", &self.instance)
            .field("http_proxy_url", &"<redacted>")
            .field(
                "alive",
                &self.alive.load(std::sync::atomic::Ordering::SeqCst),
            )
            .finish()
    }
}

impl ActiveFetchSession {
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn new(
        instance: String,
        http_proxy_url: String,
        alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
        stopper: FetchSessionStopFn,
    ) -> Self {
        Self::new_with_deadline(
            instance,
            http_proxy_url,
            alive,
            std::time::Instant::now()
                + Duration::from_secs(DEFAULT_FETCH_SESSION_TTL_SECONDS as u64),
            stopper,
        )
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn new_with_deadline(
        instance: String,
        http_proxy_url: String,
        alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
        expires_at: std::time::Instant,
        stopper: FetchSessionStopFn,
    ) -> Self {
        Self {
            instance,
            http_proxy_url,
            alive,
            expires_at,
            stopper: Some(stopper),
        }
    }

    pub(crate) fn alive_handle(&self) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        self.alive.clone()
    }

    pub(crate) fn expires_at(&self) -> std::time::Instant {
        self.expires_at
    }

    pub(crate) fn http_proxy_url(&self) -> &str {
        &self.http_proxy_url
    }

    pub(crate) async fn stop_and_wait_receipt(mut self) -> AppResult<()> {
        self.alive.store(false, std::sync::atomic::Ordering::SeqCst);
        let Some(stopper) = self.stopper.take() else {
            return Ok(());
        };
        stopper(std::mem::take(&mut self.instance)).await
    }
}

impl Drop for ActiveFetchSession {
    fn drop(&mut self) {
        self.alive.store(false, std::sync::atomic::Ordering::SeqCst);
        if let Some(stopper) = self.stopper.take() {
            let instance = std::mem::take(&mut self.instance);
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _ = stopper(instance).await;
                });
            } else {
                tauri::async_runtime::spawn(async move {
                    let _ = stopper(instance).await;
                });
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResolvedProxyOrigin {
    ManagedProxy,
    IsolatedFetchSession,
    SystemOrEnvProxy,
    DirectFallback,
}

struct ResolvedSubscriptionRoute {
    resolver: RouteResolver,
    fetch_session: Option<ActiveFetchSession>,
    origin: ResolvedProxyOrigin,
    notice: Option<&'static str>,
    #[cfg_attr(not(test), allow(dead_code))]
    fetch_session_error: Option<AppError>,
}

fn sanitized_fetch_session_error_fields(error: &AppError) -> serde_json::Value {
    let native_error = error
        .details
        .as_ref()
        .and_then(|d| d.get("nativeError"))
        .and_then(Value::as_str)
        .filter(|s| !s.contains("://") && !s.contains('@') && !s.contains('?'));
    json!({
        "code": error.code,
        "nativeError": native_error,
    })
}

fn default_fetch_session_starter(state: &AppState) -> FetchSessionStarter {
    #[cfg(target_os = "android")]
    {
        let owned_state = state.clone();
        std::sync::Arc::new(move |ttl_seconds: u32| {
            let state = owned_state.clone();
            Box::pin(async move {
                let bounded_ttl = ttl_seconds.clamp(
                    MIN_FETCH_SESSION_TTL_SECONDS,
                    MAX_FETCH_SESSION_TTL_SECONDS,
                );
                let expires_at =
                    std::time::Instant::now() + Duration::from_secs(bounded_ttl.saturating_sub(1) as u64);
                match crate::mobile_host::android_vpn::start_fetch_session(&state, bounded_ttl).await
                {
                    Ok(lease) => {
                        let instance = lease.instance().to_string();
                        let http_proxy_url = lease.http_proxy_url().to_string();
                        let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                        let lease_cell = std::sync::Arc::new(tokio::sync::Mutex::new(Some(lease)));
                        let stopper: FetchSessionStopFn = Box::new(move |_id| {
                            let lease_cell = lease_cell.clone();
                            Box::pin(async move {
                                if let Some(lease) = lease_cell.lock().await.take() {
                                    lease.release().await?;
                                }
                                Ok(())
                            })
                        });
                        Ok(Some(ActiveFetchSession::new_with_deadline(
                            instance,
                            http_proxy_url,
                            alive,
                            expires_at,
                            stopper,
                        )))
                    }
                    Err(error) => {
                        crate::services::file_logger::emit(
                            "warn",
                            "subscription",
                            "subscription.fetch_session.start_failed",
                            Some(sanitized_fetch_session_error_fields(&error)),
                        );
                        Err(error)
                    }
                }
            })
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = state;
        std::sync::Arc::new(|_ttl_seconds: u32| Box::pin(async { Ok(None) }))
    }
}

async fn resolve_subscription_proxy_route_for_state(
    state: &AppState,
    target_url: &str,
    allow_direct_fallback: bool,
) -> ResolvedSubscriptionRoute {
    resolve_subscription_proxy_route_for_state_with_ttl(
        state,
        target_url,
        allow_direct_fallback,
        DEFAULT_FETCH_SESSION_TTL_SECONDS,
    )
    .await
}

async fn resolve_subscription_proxy_route_for_state_with_ttl(
    state: &AppState,
    target_url: &str,
    allow_direct_fallback: bool,
    fetch_ttl_seconds: u32,
) -> ResolvedSubscriptionRoute {
    let owned_state = state.clone();
    let dial_state = state.clone();
    let blocked_state = state.clone();
    resolve_subscription_proxy_route_with_probes_and_ttl(
        target_url,
        allow_direct_fallback,
        fetch_ttl_seconds,
        std::sync::Arc::new(move || owned_state.owned_managed_http_proxy()),
        std::sync::Arc::new(move |expected| dial_state.begin_managed_proxy_dial(expected)),
        std::sync::Arc::new(move |proxy_url| {
            blocked_state.is_suspended_or_retired_managed_proxy_url(proxy_url)
        }),
        std::sync::Arc::new(crate::services::system_proxy::http_proxy_for_url),
        std::sync::Arc::new(|key| std::env::var(key).ok()),
        default_fetch_session_starter(state),
    )
    .await
}

async fn try_resolve_auto_proxy_fallback_for_state(
    state: &AppState,
    target_url: &str,
) -> Option<ResolvedSubscriptionRoute> {
    try_resolve_auto_proxy_fallback_for_state_with_ttl(
        state,
        target_url,
        DEFAULT_FETCH_SESSION_TTL_SECONDS,
    )
    .await
}

async fn try_resolve_auto_proxy_fallback_for_state_with_ttl(
    state: &AppState,
    target_url: &str,
    fetch_ttl_seconds: u32,
) -> Option<ResolvedSubscriptionRoute> {
    let resolved = resolve_subscription_proxy_route_for_state_with_ttl(
        state,
        target_url,
        false,
        fetch_ttl_seconds,
    )
    .await;
    if resolved.origin == ResolvedProxyOrigin::DirectFallback {
        None
    } else {
        Some(resolved)
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn resolve_subscription_proxy_route_with_probes(
    target_url: &str,
    allow_direct_fallback: bool,
    owned_managed_proxy: std::sync::Arc<
        dyn Fn() -> Option<crate::runtime_host::OwnedManagedHttpProxy> + Send + Sync,
    >,
    acquire_dial_guard: ManagedDialAcquire,
    is_blocked_managed_proxy: std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>,
    desktop_system_proxy: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    env_lookup: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    fetch_session_starter: FetchSessionStarter,
) -> ResolvedSubscriptionRoute {
    resolve_subscription_proxy_route_with_probes_and_ttl(
        target_url,
        allow_direct_fallback,
        DEFAULT_FETCH_SESSION_TTL_SECONDS,
        owned_managed_proxy,
        acquire_dial_guard,
        is_blocked_managed_proxy,
        desktop_system_proxy,
        env_lookup,
        fetch_session_starter,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn resolve_subscription_proxy_route_with_probes_and_ttl(
    target_url: &str,
    allow_direct_fallback: bool,
    fetch_ttl_seconds: u32,
    owned_managed_proxy: std::sync::Arc<
        dyn Fn() -> Option<crate::runtime_host::OwnedManagedHttpProxy> + Send + Sync,
    >,
    acquire_dial_guard: ManagedDialAcquire,
    is_blocked_managed_proxy: std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>,
    desktop_system_proxy: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    env_lookup: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    fetch_session_starter: FetchSessionStarter,
) -> ResolvedSubscriptionRoute {
    use crate::configuration::preferences::LocalHttpProxyEndpoint;
    use std::sync::atomic::Ordering;
    use znet_client_capabilities::network::{HopRoute, Route};

    let fetch_session_ttl =
        fetch_ttl_seconds.clamp(MIN_FETCH_SESSION_TTL_SECONDS, MAX_FETCH_SESSION_TTL_SECONDS);

    let parsed_target = crate::services::system_proxy::parse_http_target_url(target_url);

    // 1. Running managed proxy (existing ownership-pinned GuardedProxy path).
    if let Some(owned) = owned_managed_proxy() {
        if owned.proxy_alive.load(Ordering::SeqCst)
            && matches!(owned.endpoint, LocalHttpProxyEndpoint::Http { .. })
        {
            let expected = owned;
            let owned_probe = owned_managed_proxy.clone();
            let dial_probe = acquire_dial_guard.clone();
            let env_probe = env_lookup.clone();
            let resolver: RouteResolver = std::sync::Arc::new(move |hop_url: &str| {
                let parsed = crate::services::system_proxy::parse_http_target_url(hop_url)
                    .ok_or_else(|| {
                        AppError::invalid_argument("订阅地址无效：仅支持 http:// 或 https:// 地址")
                    })?;
                if !expected.proxy_alive.load(Ordering::SeqCst)
                    || owned_probe().as_ref() != Some(&expected)
                {
                    return Err(AppError {
                        code: MANAGED_PROXY_LOST_CODE,
                        message: MANAGED_PROXY_LOST_ERROR.into(),
                        details: None,
                    });
                }
                if crate::services::system_proxy::url_matches_no_proxy_env(&parsed, &*env_probe) {
                    return Ok(HopRoute::Static(Route::Direct));
                }
                make_managed_proxy_hop_route(
                    expected.clone(),
                    owned_probe.clone(),
                    dial_probe.clone(),
                )
            });
            return ResolvedSubscriptionRoute {
                resolver,
                fetch_session: None,
                origin: ResolvedProxyOrigin::ManagedProxy,
                notice: None,
                fetch_session_error: None,
            };
        }
    }

    // 2. Android isolated fetch session (never opens VPN/TUN or alters main switch).
    let mut fetch_session_error: Option<AppError> = None;
    match fetch_session_starter(fetch_session_ttl).await {
        Ok(Some(session)) => {
            let proxy_url = session.http_proxy_url().to_string();
            let alive = session.alive_handle();
            let expires_at = session.expires_at();
            let env_probe = env_lookup.clone();
            let resolver: RouteResolver = std::sync::Arc::new(move |hop_url: &str| {
                let parsed = crate::services::system_proxy::parse_http_target_url(hop_url)
                    .ok_or_else(|| {
                        AppError::invalid_argument("订阅地址无效：仅支持 http:// 或 https:// 地址")
                    })?;
                if !alive.load(Ordering::SeqCst) || std::time::Instant::now() >= expires_at {
                    alive.store(false, Ordering::SeqCst);
                    return Err(AppError {
                        code: MANAGED_PROXY_LOST_CODE,
                        message: MANAGED_PROXY_LOST_ERROR.into(),
                        details: None,
                    });
                }
                if crate::services::system_proxy::url_matches_no_proxy_env(&parsed, &*env_probe) {
                    return Ok(HopRoute::Static(Route::Direct));
                }
                Ok(HopRoute::Static(Route::Proxy(proxy_url.clone())))
            });
            return ResolvedSubscriptionRoute {
                resolver,
                fetch_session: Some(session),
                origin: ResolvedProxyOrigin::IsolatedFetchSession,
                notice: None,
                fetch_session_error: None,
            };
        }
        Ok(None) => {}
        Err(error) => {
            crate::services::file_logger::emit(
                "warn",
                "subscription",
                "subscription.fetch_session.fallback_after_error",
                Some(sanitized_fetch_session_error_fields(&error)),
            );
            fetch_session_error = Some(error);
        }
    }

    // 3. Desktop system proxy or environment proxy (with per-hop fallback to Direct rather
    // than NO_PROXY_AVAILABLE so rule_set.rs never aborts_all).
    let has_system_or_env = parsed_target.as_ref().is_some_and(|parsed| {
        if crate::services::system_proxy::url_matches_no_proxy_env(parsed, &*env_lookup) {
            return false;
        }
        let sys_ok = desktop_system_proxy(target_url)
            .and_then(|v| crate::services::system_proxy::normalize_concrete_http_proxy_url(&v))
            .is_some_and(|url| !is_blocked_managed_proxy(&url));
        if sys_ok {
            return true;
        }
        resolve_env_http_proxy_for_url(parsed, &*env_lookup)
            .is_some_and(|url| !is_blocked_managed_proxy(&url))
    });
    if has_system_or_env {
        let sys_probe = desktop_system_proxy.clone();
        let env_probe = env_lookup.clone();
        let blocked_probe = is_blocked_managed_proxy.clone();
        let resolver: RouteResolver = std::sync::Arc::new(move |hop_url: &str| {
            let parsed = crate::services::system_proxy::parse_http_target_url(hop_url)
                .ok_or_else(|| {
                    AppError::invalid_argument("订阅地址无效：仅支持 http:// 或 https:// 地址")
                })?;
            if crate::services::system_proxy::url_matches_no_proxy_env(&parsed, &*env_probe) {
                return Ok(HopRoute::Static(Route::Direct));
            }
            if let Some(sys_url) = sys_probe(hop_url)
                .and_then(|v| crate::services::system_proxy::normalize_concrete_http_proxy_url(&v))
            {
                if blocked_probe(&sys_url) {
                    return Err(AppError {
                        code: MANAGED_PROXY_LOST_CODE,
                        message: MANAGED_PROXY_LOST_ERROR.into(),
                        details: None,
                    });
                }
                return Ok(HopRoute::Static(Route::Proxy(sys_url)));
            }
            if let Some(env_url) = resolve_env_http_proxy_for_url(&parsed, &*env_probe) {
                if blocked_probe(&env_url) {
                    return Err(AppError {
                        code: MANAGED_PROXY_LOST_CODE,
                        message: MANAGED_PROXY_LOST_ERROR.into(),
                        details: None,
                    });
                }
                return Ok(HopRoute::Static(Route::Proxy(env_url)));
            }
            Ok(HopRoute::Static(Route::Direct))
        });
        return ResolvedSubscriptionRoute {
            resolver,
            fetch_session: None,
            origin: ResolvedProxyOrigin::SystemOrEnvProxy,
            notice: None,
            fetch_session_error,
        };
    }

    // 4. Direct fallback (never returns NO_PROXY_AVAILABLE_ERROR).
    let resolver: RouteResolver = std::sync::Arc::new(|_| Ok(HopRoute::Static(Route::Direct)));
    ResolvedSubscriptionRoute {
        resolver,
        fetch_session: None,
        origin: ResolvedProxyOrigin::DirectFallback,
        notice: if allow_direct_fallback {
            Some(PROXY_UNAVAILABLE_DIRECT_FALLBACK_NOTICE)
        } else {
            None
        },
        fetch_session_error,
    }
}

fn is_auto_proxy_fallback_eligible(err: &FetchAttemptError) -> bool {
    if !err.transport_or_timeout || err.http_status.is_some() {
        return false;
    }
    !matches!(
        err.error.code,
        "invalid_argument" | "subscription_parse_error" | MANAGED_PROXY_LOST_CODE
    )
}

struct FetchAttemptError {
    error: AppError,
    http_status: Option<u16>,
    retryable_body_failure: bool,
    transport_or_timeout: bool,
}

async fn fetch_subscription_attempt(
    manager: znet_client_core::capability::Manager,
    url: String,
    user_agent: String,
    validators: znet_client_capabilities::network::Validators,
    extra_headers: std::collections::BTreeMap<String, String>,
    route_resolver: RouteResolver,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
) -> Result<SubscriptionFetch, FetchAttemptError> {
    fetch_subscription_attempt_with_policy(
        manager,
        url,
        user_agent,
        validators,
        extra_headers,
        route_resolver,
        batch,
        znet_client_capabilities::network::TargetAddressPolicy::Any,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn fetch_subscription_attempt_with_policy(
    manager: znet_client_core::capability::Manager,
    url: String,
    user_agent: String,
    validators: znet_client_capabilities::network::Validators,
    extra_headers: std::collections::BTreeMap<String, String>,
    route_resolver: RouteResolver,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> Result<SubscriptionFetch, FetchAttemptError> {
    tauri::async_runtime::spawn_blocking(move || {
        fetch_subscription_attempt_blocking_with_route_and_headers(
            &manager,
            &url,
            &user_agent,
            &validators,
            &extra_headers,
            &route_resolver,
            batch.as_deref(),
            target_policy,
        )
    })
    .await
    .map_err(|_| FetchAttemptError {
        error: AppError::internal("订阅读取工作线程中断，结果未确认"),
        http_status: None,
        retryable_body_failure: false,
        transport_or_timeout: false,
    })?
}

#[allow(clippy::too_many_arguments)]
async fn fetch_subscription_content_with_policy(
    manager: znet_client_core::capability::Manager,
    url: String,
    user_agent: String,
    validators: znet_client_capabilities::network::Validators,
    extra_headers: std::collections::BTreeMap<String, String>,
    route_resolver: RouteResolver,
    batch: Option<std::sync::Arc<znet_client_capabilities::network::ConditionalGetBatch>>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> AppResult<SubscriptionFetch> {
    fetch_subscription_attempt_with_policy(
        manager,
        url,
        user_agent,
        validators,
        extra_headers,
        route_resolver,
        batch,
        target_policy,
    )
    .await
    .map_err(|err| err.error)
}

#[cfg(test)]
fn fetch_subscription_content_blocking(
    manager: &znet_client_core::capability::Manager,
    url: &str,
    user_agent: &str,
) -> AppResult<SubscriptionFetch> {
    fetch_subscription_conditional_blocking(manager, url, user_agent, &Default::default())
}

#[cfg(test)]
fn fetch_subscription_conditional_blocking(
    manager: &znet_client_core::capability::Manager,
    url: &str,
    user_agent: &str,
    validators: &znet_client_capabilities::network::Validators,
) -> AppResult<SubscriptionFetch> {
    let default_resolver: RouteResolver = std::sync::Arc::new(|_| {
        Ok(znet_client_capabilities::network::HopRoute::Static(
            znet_client_capabilities::network::Route::System,
        ))
    });
    fetch_subscription_conditional_blocking_with_route(
        manager,
        url,
        user_agent,
        validators,
        &default_resolver,
        None,
    )
}

#[cfg(test)]
fn fetch_subscription_conditional_blocking_with_route(
    manager: &znet_client_core::capability::Manager,
    url: &str,
    user_agent: &str,
    validators: &znet_client_capabilities::network::Validators,
    route_resolver: &RouteResolver,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
) -> AppResult<SubscriptionFetch> {
    fetch_subscription_conditional_blocking_with_route_and_headers(
        manager,
        url,
        user_agent,
        validators,
        &std::collections::BTreeMap::new(),
        route_resolver,
        batch,
    )
}

#[cfg(test)]
fn fetch_subscription_conditional_blocking_with_route_and_headers(
    manager: &znet_client_core::capability::Manager,
    url: &str,
    user_agent: &str,
    validators: &znet_client_capabilities::network::Validators,
    extra_headers: &std::collections::BTreeMap<String, String>,
    route_resolver: &RouteResolver,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
) -> AppResult<SubscriptionFetch> {
    fetch_subscription_attempt_blocking_with_route_and_headers(
        manager,
        url,
        user_agent,
        validators,
        extra_headers,
        route_resolver,
        batch,
        znet_client_capabilities::network::TargetAddressPolicy::Any,
    )
    .map_err(|err| err.error)
}

#[allow(clippy::too_many_arguments)]
fn fetch_subscription_attempt_blocking_with_route_and_headers(
    manager: &znet_client_core::capability::Manager,
    url: &str,
    user_agent: &str,
    validators: &znet_client_capabilities::network::Validators,
    extra_headers: &std::collections::BTreeMap<String, String>,
    route_resolver: &RouteResolver,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> Result<SubscriptionFetch, FetchAttemptError> {
    use znet_client_capabilities::network;
    let error = |error| {
        let transport_or_timeout = matches!(
            error,
            znet_client_core::capability::Error::Transport
                | znet_client_core::capability::Error::Expired
                | znet_client_core::capability::Error::Deadline
        );
        FetchAttemptError {
            error: AppError {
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
            },
            http_status: None,
            retryable_body_failure: false,
            transport_or_timeout,
        }
    };
    let lease = znet_client_capabilities::subscription::begin(manager).map_err(error)?;
    let response = match network::get_conditional_in_batch_with_route_resolver_headers_and_policy(
        &lease,
        url,
        user_agent,
        network::MAX_BODY_BYTES,
        &["subscription-userinfo", "etag", "last-modified"],
        validators,
        extra_headers,
        target_policy,
        batch,
        |hop_url| route_resolver(hop_url),
    ) {
        Ok(resource) => resource.take(&lease).map_err(error)?,
        Err(network::RouteResolveError::Route(route_error)) => {
            return Err(FetchAttemptError {
                error: route_error,
                http_status: None,
                retryable_body_failure: false,
                transport_or_timeout: false,
            })
        }
        Err(network::RouteResolveError::Capability(cap_error)) => return Err(error(cap_error)),
    };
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
    if response.status == 304 {
        if !response.sent_conditional_headers {
            return Err(FetchAttemptError {
                error: AppError {
                    code: "upstream_error",
                    message: "订阅服务器在未发送条件验证头的情况下返回 HTTP 304，已拒绝推进同步时间并保留旧材料".into(),
                    details: None,
                },
                http_status: Some(response.status),
                retryable_body_failure: false,
                transport_or_timeout: false,
            });
        }
        if !conditional_sync::valid_validator(&response_validators.etag)
            || !conditional_sync::valid_validator(&response_validators.last_modified)
        {
            return Err(FetchAttemptError {
                error: AppError::invalid_argument("订阅服务器返回了无效条件请求字段，未应用新配置"),
                http_status: Some(response.status),
                retryable_body_failure: false,
                transport_or_timeout: false,
            });
        }
        return Ok(SubscriptionFetch {
            content: String::new(),
            userinfo,
            not_modified: true,
            validators: network::Validators::default(),
        });
    }
    if response.status != 200 {
        let retryable_body_failure = (200..300).contains(&response.status);
        let message = match response.status {
            404 => "订阅链接不存在或已失效（HTTP 404），请检查订阅地址".to_string(),
            401 | 403 => format!(
                "订阅服务拒绝访问（HTTP {}），请检查订阅链接是否有效",
                response.status
            ),
            500..=599 => format!(
                "订阅服务器暂时不可用（HTTP {}），请稍后重试",
                response.status
            ),
            status => format!("订阅服务器返回异常状态（HTTP {status}），请稍后重试"),
        };
        return Err(FetchAttemptError {
            error: AppError {
                code: "upstream_error",
                message,
                details: None,
            },
            http_status: Some(response.status),
            retryable_body_failure,
            transport_or_timeout: false,
        });
    }
    let content = String::from_utf8(response.body).map_err(|_| FetchAttemptError {
        error: AppError::invalid_argument("订阅正文不是有效 UTF-8，未应用新配置"),
        http_status: Some(200),
        retryable_body_failure: true,
        transport_or_timeout: false,
    })?;
    if content.trim().is_empty() {
        return Err(FetchAttemptError {
            error: AppError {
                code: "subscription_parse_error",
                message: "订阅正文为空，未应用新配置".into(),
                details: None,
            },
            http_status: Some(200),
            retryable_body_failure: true,
            transport_or_timeout: false,
        });
    }
    if !conditional_sync::valid_validator(&response_validators.etag)
        || !conditional_sync::valid_validator(&response_validators.last_modified)
    {
        return Err(FetchAttemptError {
            error: AppError::invalid_argument("订阅服务器返回了无效条件请求字段，旧材料已保留"),
            http_status: Some(200),
            retryable_body_failure: false,
            transport_or_timeout: false,
        });
    }
    Ok(SubscriptionFetch {
        content,
        userinfo,
        not_modified: false,
        validators: response_validators,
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

const MAX_CLASH_PROXY_PROVIDERS: usize = 16;

#[derive(Clone, Debug)]
pub struct ParsedSubscriptionConfig {
    pub content: serde_json::Value,
    pub format: String,
    rule_providers: Vec<ClashRuleProvider>,
    proxy_providers: Vec<ClashProxyProvider>,
    pending_clash_root: Option<serde_json::Value>,
}

impl ParsedSubscriptionConfig {
    pub(crate) fn has_rule_providers(&self) -> bool {
        !self.rule_providers.is_empty()
    }

    pub(crate) fn has_proxy_providers(&self) -> bool {
        !self.proxy_providers.is_empty()
    }

    pub(crate) fn pending_rule_set_tags(&self) -> Vec<String> {
        let mut tags = self
            .rule_providers
            .iter()
            .map(|provider| provider.tag.clone())
            .collect::<std::collections::BTreeSet<_>>();
        tags.extend(collect_referenced_builtin_rule_set_tags(&self.content));
        tags.into_iter().collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClashRuleProvider {
    tag: String,
    url: String,
    format: String,
    update_interval_secs: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClashProxyProvider {
    name: String,
    url: String,
    prefix: Option<String>,
    filter: Option<String>,
    exclude_filter: Option<String>,
}

pub fn parse_subscription_content(
    content: &str,
    format: &str,
) -> AppResult<ParsedSubscriptionConfig> {
    parse_subscription_content_with_options(content, format, true)
}

pub(crate) fn parse_subscription_content_with_options(
    content: &str,
    format: &str,
    preserve_rules: bool,
) -> AppResult<ParsedSubscriptionConfig> {
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription response must not be empty",
        ));
    }

    let format = format.trim().to_ascii_lowercase();
    match format.as_str() {
        "" | "auto" => parse_auto_subscription_content_with_options(content, preserve_rules),
        "zero" | "zero-base64-json" | "base64-json" | "znet-sink"
        | "znet-sink-base64" => parse_base64_json_subscription_content(content),
        "zero-json" => Err(AppError::invalid_argument(
            "plaintext Zero JSON subscriptions are not supported; use Base64 Zero JSON (format: zero)",
        )),
        "clash" | "clash-yaml" | "yaml" => {
            parse_clash_yaml_subscription_content_with_options(content, preserve_rules)
        }
        "clash-base64-yaml" | "base64-yaml" => {
            parse_base64_clash_yaml_subscription_content_with_options(content, preserve_rules)
        }
        "sing-box" | "singbox" | "sing-box-json" | "singbox-json" => {
            parse_singbox_subscription_content(content)
        }
        "surge" | "surge-ini" | "shadowrocket" => parse_surge_subscription_content(content),
        "uri" | "uri-list" | "base64-uri" | "base64-uri-list" | "v2ray" | "v2rayn" => {
            parse_uri_list_subscription_content(content)
        }
        _ => Err(AppError::invalid_argument(format!(
            "unsupported subscription format: {format}"
        ))),
    }
}

pub(crate) fn looks_like_singbox_config(value: &Value) -> bool {
    singbox::looks_like_singbox_config(value)
}

pub(crate) fn convert_singbox_config(value: &Value) -> AppResult<Value> {
    singbox::convert_singbox_to_zero(value)
}

pub(crate) fn looks_like_surge_config(content: &str) -> bool {
    surge::looks_like_surge_config(content)
}

pub(crate) fn parse_surge_config_value(content: &str) -> AppResult<Value> {
    surge::convert_surge_to_zero(content)
}

pub(crate) fn parse_base64_third_party_config_if_applicable(
    content: &str,
    preserve_rules: bool,
    try_local_clash_yaml: impl FnOnce(&str, bool) -> Option<AppResult<Value>>,
) -> Option<AppResult<Value>> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    let decoded = match decode_base64(trimmed) {
        Ok(bytes) => bytes,
        Err(error) if is_base64_budget_exceeded_error(&error) => return Some(Err(error)),
        Err(_) => return None,
    };
    let text = String::from_utf8(decoded).ok()?;
    let decoded_trimmed = text.strip_prefix('\u{feff}').unwrap_or(&text).trim();
    if decoded_trimmed.is_empty() {
        return None;
    }
    if decoded_trimmed.starts_with('{') {
        if let Ok(value) = serde_json::from_str::<Value>(decoded_trimmed) {
            if singbox::looks_like_singbox_config(&value) {
                return Some(singbox::convert_singbox_to_zero(&value));
            }
            if looks_like_zero_config(&value) {
                return Some(Ok(value));
            }
        }
    }
    if surge::looks_like_surge_config(decoded_trimmed) {
        return Some(surge::convert_surge_to_zero(decoded_trimmed));
    }
    if !decoded_trimmed.starts_with('{') && !decoded_trimmed.starts_with('[') {
        if let Some(clash_result) = try_local_clash_yaml(decoded_trimmed, preserve_rules) {
            return Some(clash_result);
        }
    }
    None
}

pub(crate) fn parse_uri_list_if_applicable(content: &str) -> Option<AppResult<Value>> {
    let content = content.trim();
    if content.is_empty() {
        return None;
    }
    if uri_list::looks_like_uri_list_text(content) {
        return Some(uri_list::parse_raw_uri_list(content));
    }
    match uri_list::decode_base64_uri_list_text(content) {
        Ok(Some(decoded)) => Some(uri_list::parse_raw_uri_list(&decoded)),
        Ok(None) => None,
        Err(error) => Some(Err(error)),
    }
}

fn parse_singbox_subscription_content(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let (converted, format) = singbox::parse_singbox_text(content)?;
    Ok(ParsedSubscriptionConfig {
        content: converted,
        format: format.to_string(),
        rule_providers: Vec::new(),
        proxy_providers: Vec::new(),
        pending_clash_root: None,
    })
}

fn parse_surge_subscription_content(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let (converted, format) = surge::parse_surge_text(content)?;
    Ok(ParsedSubscriptionConfig {
        content: converted,
        format: format.to_string(),
        rule_providers: Vec::new(),
        proxy_providers: Vec::new(),
        pending_clash_root: None,
    })
}

fn parse_auto_subscription_content_with_options(
    content: &str,
    preserve_rules: bool,
) -> AppResult<ParsedSubscriptionConfig> {
    // 1. Plaintext JSON: convert sing-box JSON, but strictly reject plaintext Zero JSON
    // at the external subscription boundary.
    if content.starts_with('{') || content.starts_with('[') {
        if let Ok(value) = serde_json::from_str::<Value>(content) {
            if singbox::looks_like_singbox_config(&value) {
                let converted = singbox::convert_singbox_to_zero(&value)?;
                return Ok(ParsedSubscriptionConfig {
                    content: converted,
                    format: "sing-box-converted".to_string(),
                    rule_providers: Vec::new(),
                    proxy_providers: Vec::new(),
                    pending_clash_root: None,
                });
            }
            if looks_like_zero_config(&value) {
                return Err(AppError::invalid_argument(
                    "plaintext Zero JSON subscriptions are not supported; use Base64 Zero JSON (format: zero)",
                ));
            }
        }
    }

    // 2. Base64-encoded JSON (sing-box JSON or Zero native JSON).
    match parse_base64_json_subscription_content(content) {
        Ok(parsed) => {
            if singbox::looks_like_singbox_config(&parsed.content) {
                let converted = singbox::convert_singbox_to_zero(&parsed.content)?;
                return Ok(ParsedSubscriptionConfig {
                    content: converted,
                    format: "sing-box-base64-converted".to_string(),
                    rule_providers: Vec::new(),
                    proxy_providers: Vec::new(),
                    pending_clash_root: None,
                });
            }
            return Ok(parsed);
        }
        Err(error) if is_base64_budget_exceeded_error(&error) => return Err(error),
        Err(_) => {}
    }

    // 3. Raw Clash YAML.
    if let Ok(parsed) = parse_clash_yaml_subscription_content_with_options(content, preserve_rules)
    {
        return Ok(parsed);
    }

    // 4. Base64-encoded Clash YAML (common for clash subscriptions).
    match parse_base64_clash_yaml_subscription_content_with_options(content, preserve_rules) {
        Ok(parsed) => return Ok(parsed),
        Err(error) if is_base64_budget_exceeded_error(&error) => return Err(error),
        Err(_) => {}
    }

    // 5. Raw Surge / Shadowrocket INI (`[Proxy]` section).
    if surge::looks_like_surge_config(content) {
        let converted = surge::convert_surge_to_zero(content)?;
        return Ok(ParsedSubscriptionConfig {
            content: converted,
            format: "surge-converted".to_string(),
            rule_providers: Vec::new(),
            proxy_providers: Vec::new(),
            pending_clash_root: None,
        });
    }

    // 6. Base64-encoded Surge / Shadowrocket INI.
    if let Some(decoded_surge) = surge::decode_base64_surge_config(content)? {
        let converted = surge::convert_surge_to_zero(&decoded_surge)?;
        return Ok(ParsedSubscriptionConfig {
            content: converted,
            format: "surge-base64-converted".to_string(),
            rule_providers: Vec::new(),
            proxy_providers: Vec::new(),
            pending_clash_root: None,
        });
    }

    // 7. Base64-encoded proxy node URI list (v2rayN / ss / vmess / trojan / vless / hysteria2).
    if let Some(decoded_uri_text) = uri_list::decode_base64_uri_list_text(content)? {
        let converted = uri_list::parse_raw_uri_list(&decoded_uri_text)?;
        return Ok(ParsedSubscriptionConfig {
            content: converted,
            format: "base64-uri-list-converted".to_string(),
            rule_providers: Vec::new(),
            proxy_providers: Vec::new(),
            pending_clash_root: None,
        });
    }

    // 8. Plaintext proxy node URI list.
    if uri_list::looks_like_uri_list_text(content) {
        let converted = uri_list::parse_raw_uri_list(content)?;
        return Ok(ParsedSubscriptionConfig {
            content: converted,
            format: "uri-list-converted".to_string(),
            rule_providers: Vec::new(),
            proxy_providers: Vec::new(),
            pending_clash_root: None,
        });
    }

    Err(AppError::invalid_argument(
        "subscription content did not match any supported format \
         (zero, clash, sing-box, surge, uri)",
    ))
}

fn parse_uri_list_subscription_content(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    if uri_list::looks_like_uri_list_text(content) {
        let converted = uri_list::parse_raw_uri_list(content)?;
        return Ok(ParsedSubscriptionConfig {
            content: converted,
            format: "uri-list-converted".to_string(),
            rule_providers: Vec::new(),
            proxy_providers: Vec::new(),
            pending_clash_root: None,
        });
    }
    let converted = uri_list::parse_base64_uri_list(content)?;
    Ok(ParsedSubscriptionConfig {
        content: converted,
        format: "base64-uri-list-converted".to_string(),
        rule_providers: Vec::new(),
        proxy_providers: Vec::new(),
        pending_clash_root: None,
    })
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
        proxy_providers: Vec::new(),
        pending_clash_root: None,
    })
}

fn parse_clash_yaml_subscription_content_with_options(
    content: &str,
    preserve_rules: bool,
) -> AppResult<ParsedSubscriptionConfig> {
    let started = std::time::Instant::now();
    let clash: Value = serde_yaml::from_str(content).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("subscription Clash YAML is invalid: {error}"),
        details: None,
    })?;

    log_import_stage("yaml", started);
    let started = std::time::Instant::now();
    let result = build_parsed_clash_config(clash, "clash-yaml-converted", preserve_rules);
    log_import_stage("clash_conversion_total", started);
    result
}

fn parse_base64_clash_yaml_subscription_content_with_options(
    content: &str,
    preserve_rules: bool,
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

    build_parsed_clash_config(clash, "clash-base64-yaml-converted", preserve_rules)
}

fn build_parsed_clash_config(
    clash: Value,
    format: &str,
    preserve_rules: bool,
) -> AppResult<ParsedSubscriptionConfig> {
    let root = clash.as_object().ok_or_else(|| {
        AppError::invalid_argument("subscription Clash YAML root must be an object")
    })?;
    let proxy_providers = extract_clash_proxy_providers(root)?;
    if !proxy_providers.is_empty() {
        let preliminary = convert_clash_to_zero_with_providers(&clash, false, &[])
            .map(|(content, _)| content)
            .unwrap_or_else(|_| {
                json!({
                    "outbounds": [
                        { "tag": "direct", "protocol": { "type": "direct" } },
                        { "tag": "block", "protocol": { "type": "block" } }
                    ],
                    "outbound_groups": [],
                    "route": { "final": { "type": "route", "outbound": "direct" } }
                })
            });
        return Ok(ParsedSubscriptionConfig {
            content: preliminary,
            format: format.to_string(),
            rule_providers: Vec::new(),
            proxy_providers,
            pending_clash_root: Some(clash),
        });
    }
    let (content, rule_providers) =
        convert_clash_to_zero_with_providers(&clash, preserve_rules, &[])?;
    Ok(ParsedSubscriptionConfig {
        content,
        format: format.to_string(),
        rule_providers,
        proxy_providers: Vec::new(),
        pending_clash_root: None,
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

#[derive(Clone, Debug)]
struct ConvertedClashProxy {
    tag: String,
    outbound: Value,
    dialer_proxy: Option<String>,
}

fn extract_clash_proxy_providers(root: &Map<String, Value>) -> AppResult<Vec<ClashProxyProvider>> {
    let Some(providers) = root.get("proxy-providers").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut extracted = Vec::new();
    for (name, raw_provider) in providers {
        if extracted.len() >= MAX_CLASH_PROXY_PROVIDERS {
            warn_skipped_clash_proxy_provider(
                name,
                &format!("exceeded maximum proxy-providers limit ({MAX_CLASH_PROXY_PROVIDERS})"),
            );
            continue;
        }
        let Some(provider) = raw_provider.as_object() else {
            warn_skipped_clash_proxy_provider(name, "provider definition is not an object");
            continue;
        };
        let provider_type = string_field(provider, "type")
            .unwrap_or_else(|| "http".to_string())
            .to_ascii_lowercase();
        if provider_type != "http" {
            warn_skipped_clash_proxy_provider(
                name,
                &format!("unsupported provider type '{provider_type}'"),
            );
            continue;
        }
        let Some(url) = string_field(provider, "url") else {
            warn_skipped_clash_proxy_provider(name, "provider URL is missing");
            continue;
        };
        if validate_http_url(&url).is_err() {
            warn_skipped_clash_proxy_provider(name, "provider URL is not a valid http(s) URL");
            continue;
        }
        let override_obj = provider.get("override").and_then(Value::as_object);
        let prefix = raw_non_empty_string_field(provider, "prefix")
            .or_else(|| {
                override_obj.and_then(|o| raw_non_empty_string_field(o, "additional-prefix"))
            })
            .or_else(|| {
                override_obj.and_then(|o| raw_non_empty_string_field(o, "additional_prefix"))
            });
        let filter = optional_string_filter_field(provider, "proxy-provider", name, &["filter"])?;
        let exclude_filter = optional_string_filter_field(
            provider,
            "proxy-provider",
            name,
            &["exclude-filter", "exclude_filter"],
        )?;
        extracted.push(ClashProxyProvider {
            name: name.to_string(),
            url,
            prefix,
            filter,
            exclude_filter,
        });
    }
    Ok(extracted)
}

fn warn_skipped_clash_proxy_provider(name: &str, reason: &str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.proxy_provider.definition_skipped",
        Some(json!({
            "providerName": name,
            "reason": reason,
        })),
    );
}

fn warn_clash_proxy_provider_fetch_failed(
    subscription_id: &str,
    subscription_name: &str,
    provider_name: &str,
    reason: &str,
) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.proxy_provider.fetch_failed",
        Some(json!({
            "subscriptionId": subscription_id,
            "subscriptionName": subscription_name,
            "providerName": provider_name,
            "reason": reason,
        })),
    );
}

fn raw_non_empty_string_field(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

async fn fetch_clash_proxy_providers(
    state: &AppState,
    subscription: &SubscriptionProfile,
    providers: &[ClashProxyProvider],
    user_agent: &str,
    route_resolver: RouteResolver,
    commit_guard: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> AppResult<Vec<(String, Vec<ConvertedClashProxy>)>> {
    // Validate all provider filters upfront so unsupported/invalid regexes are
    // rejected immediately instead of silently relaxing filters after download.
    for provider in providers {
        let _ = compile_optional_clash_regex(
            "proxy-provider",
            &provider.name,
            "filter",
            provider.filter.as_deref(),
        )?;
        let _ = compile_optional_clash_regex(
            "proxy-provider",
            &provider.name,
            "exclude-filter",
            provider.exclude_filter.as_deref(),
        )?;
    }

    let mut resolved = Vec::with_capacity(providers.len());
    let mut total_regex_steps = advanced::MAX_CLASH_REGEX_STEPS_TOTAL;
    let batch =
        std::sync::Arc::new(znet_client_capabilities::network::ConditionalGetBatch::default());
    for provider in providers {
        if let Some(guard) = commit_guard {
            guard()?;
        }
        let provider_ua = derived_request_user_agent(subscription, user_agent, &provider.url);
        let fetched = fetch_subscription_content_with_policy(
            state.capabilities().clone(),
            provider.url.clone(),
            provider_ua,
            Default::default(),
            std::collections::BTreeMap::new(),
            route_resolver.clone(),
            Some(batch.clone()),
            target_policy,
        )
        .await;
        let response = match fetched {
            Ok(resp) => resp,
            Err(error) => {
                warn_clash_proxy_provider_fetch_failed(
                    &subscription.id,
                    &subscription.name,
                    &provider.name,
                    &error.message,
                );
                continue;
            }
        };
        let parsed_proxies = match parse_clash_proxy_provider_payload(&response.content) {
            Ok(nodes) => nodes,
            Err(error) => {
                warn_clash_proxy_provider_fetch_failed(
                    &subscription.id,
                    &subscription.name,
                    &provider.name,
                    &error.message,
                );
                continue;
            }
        };
        let filtered = apply_proxy_provider_filters_and_prefix(
            provider,
            parsed_proxies,
            &mut total_regex_steps,
        )?;
        resolved.push((provider.name.clone(), filtered));
    }
    Ok(resolved)
}

fn compile_optional_clash_regex(
    scope: &str,
    owner: &str,
    field: &str,
    pattern: Option<&str>,
) -> AppResult<Option<advanced::ClashRegex>> {
    let Some(pattern) = pattern.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    match advanced::ClashRegex::compile(pattern) {
        Ok(compiled) => Ok(Some(compiled)),
        Err(error) => {
            crate::services::file_logger::emit(
                "warn",
                "subscription",
                "subscription.clash_filter.invalid_regex",
                Some(json!({
                    "scope": scope,
                    "owner": owner,
                    "field": field,
                    "reason": error.message,
                })),
            );
            Err(AppError::invalid_argument(format!(
                "{scope} '{owner}' 的 {field} 正则不受支持或无效：{}",
                error.message
            )))
        }
    }
}

const MAX_CLASH_PROVIDER_PROXIES: usize = 8_192;

fn apply_proxy_provider_filters_and_prefix(
    provider: &ClashProxyProvider,
    proxies: Vec<ConvertedClashProxy>,
    total_regex_steps: &mut usize,
) -> AppResult<Vec<ConvertedClashProxy>> {
    if proxies.len() > MAX_CLASH_PROVIDER_PROXIES {
        return Err(AppError::invalid_argument(format!(
            "proxy-provider '{}' 节点数超出安全上限（上限 {MAX_CLASH_PROVIDER_PROXIES}）",
            provider.name
        )));
    }
    let include_re = compile_optional_clash_regex(
        "proxy-provider",
        &provider.name,
        "filter",
        provider.filter.as_deref(),
    )?;
    let exclude_re = compile_optional_clash_regex(
        "proxy-provider",
        &provider.name,
        "exclude-filter",
        provider.exclude_filter.as_deref(),
    )?;
    let prefix = provider.prefix.as_deref().unwrap_or("");
    let mut output = Vec::with_capacity(proxies.len());
    for mut node in proxies {
        if node.tag.chars().count() > advanced::MAX_CLASH_REGEX_INPUT_CHARS {
            return Err(AppError::invalid_argument(format!(
                "proxy-provider '{}' 包含超长节点名（上限 {} 字符）",
                provider.name,
                advanced::MAX_CLASH_REGEX_INPUT_CHARS
            )));
        }
        if let Some(re) = &include_re {
            if !re.is_match_with_budget(&node.tag, total_regex_steps)? {
                continue;
            }
        }
        if let Some(re) = &exclude_re {
            if re.is_match_with_budget(&node.tag, total_regex_steps)? {
                continue;
            }
        }
        if !prefix.is_empty() {
            let prefixed = format!("{prefix}{}", node.tag);
            if prefixed.chars().count() > advanced::MAX_CLASH_REGEX_INPUT_CHARS {
                return Err(AppError::invalid_argument(format!(
                    "proxy-provider '{}' 添加前缀后节点名超长（上限 {} 字符）",
                    provider.name,
                    advanced::MAX_CLASH_REGEX_INPUT_CHARS
                )));
            }
            if let Some(obj) = node.outbound.as_object_mut() {
                obj.insert("tag".to_string(), Value::String(prefixed.clone()));
            }
            node.tag = prefixed;
        }
        output.push(node);
    }
    Ok(output)
}

fn parse_clash_proxy_provider_payload(content: &str) -> AppResult<Vec<ConvertedClashProxy>> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "proxy-provider response must not be empty",
        ));
    }

    // 1. Raw Clash YAML (`proxies:` mapping or top-level YAML sequence of proxy objects).
    if let Some(nodes) = try_parse_clash_yaml_proxy_list(trimmed) {
        return Ok(nodes);
    }

    // 2. Base64-encoded Clash YAML.
    match decode_base64(trimmed) {
        Ok(decoded_bytes) => {
            if let Ok(decoded_text) = String::from_utf8(decoded_bytes) {
                if let Some(nodes) = try_parse_clash_yaml_proxy_list(decoded_text.trim()) {
                    return Ok(nodes);
                }
            }
        }
        Err(error) if is_base64_budget_exceeded_error(&error) => return Err(error),
        Err(_) => {}
    }

    // 3. Base64-encoded URI list (e.g., edgetunnel `&b64`).
    if let Some(decoded_uri_text) = uri_list::decode_base64_uri_list_text(trimmed)? {
        let outbounds = uri_list::parse_raw_uri_list_outbounds(&decoded_uri_text)?;
        return Ok(outbounds
            .into_iter()
            .filter_map(converted_proxy_from_zero_outbound)
            .collect());
    }

    // 4. Plaintext URI list.
    if uri_list::looks_like_uri_list_text(trimmed) {
        let outbounds = uri_list::parse_raw_uri_list_outbounds(trimmed)?;
        return Ok(outbounds
            .into_iter()
            .filter_map(converted_proxy_from_zero_outbound)
            .collect());
    }

    Err(AppError::invalid_argument(
        "proxy-provider content did not match Clash YAML or URI list format",
    ))
}

fn try_parse_clash_yaml_proxy_list(raw: &str) -> Option<Vec<ConvertedClashProxy>> {
    let yaml: Value = serde_yaml::from_str(raw).ok()?;
    let items = yaml
        .as_object()
        .and_then(|obj| obj.get("proxies"))
        .and_then(Value::as_array)
        .or_else(|| yaml.as_array())?;
    let converted: Vec<ConvertedClashProxy> =
        items.iter().filter_map(convert_clash_proxy_entry).collect();
    if converted.is_empty() {
        None
    } else {
        Some(converted)
    }
}

fn converted_proxy_from_zero_outbound(outbound: Value) -> Option<ConvertedClashProxy> {
    let tag = outbound.get("tag").and_then(Value::as_str)?.to_string();
    Some(ConvertedClashProxy {
        tag,
        outbound,
        dialer_proxy: None,
    })
}

fn convert_clash_to_zero_with_providers(
    clash: &Value,
    preserve_rules: bool,
    fetched_providers: &[(String, Vec<ConvertedClashProxy>)],
) -> AppResult<(Value, Vec<ClashRuleProvider>)> {
    let root = clash.as_object().ok_or_else(|| {
        AppError::invalid_argument("subscription Clash YAML root must be an object")
    })?;

    let inline_proxies_array = root.get("proxies").and_then(Value::as_array);
    if inline_proxies_array.is_none() && fetched_providers.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription Clash YAML must contain proxies",
        ));
    }

    let mut seen_proxy_tags =
        std::collections::BTreeSet::from(["direct".to_string(), "block".to_string()]);
    let mut skipped_outbound_tags = std::collections::BTreeSet::new();
    let mut merged_proxies: Vec<ConvertedClashProxy> = Vec::new();
    let mut merged_proxy_tags = std::collections::HashSet::with_capacity(
        inline_proxies_array.map_or(0, |proxies| proxies.len()),
    );
    let mut inline_proxy_tags: Vec<String> = Vec::new();
    let mut skipped_incompatible_transport: usize = 0;
    let mut skipped_unsupported_protocol: usize = 0;

    if let Some(proxies) = inline_proxies_array {
        for raw_proxy in proxies {
            match convert_clash_proxy_entry_detailed(raw_proxy) {
                ClashProxyConversion::Converted(entry) => {
                    if seen_proxy_tags.insert(entry.tag.clone()) {
                        inline_proxy_tags.push(entry.tag.clone());
                        merged_proxy_tags.insert(entry.tag.clone());
                        merged_proxies.push(entry);
                    }
                }
                ClashProxyConversion::SkippedIncompatibleTransport {
                    tag,
                    protocol,
                    reason,
                } => {
                    skipped_incompatible_transport += 1;
                    if !merged_proxy_tags.contains(&tag) {
                        skipped_outbound_tags.insert(tag.clone());
                    }
                    warn_skipped_clash_outbound(&tag, &protocol, reason);
                }
                ClashProxyConversion::SkippedUnsupportedProtocol { tag, protocol } => {
                    skipped_unsupported_protocol += 1;
                    if !merged_proxy_tags.contains(&tag) {
                        skipped_outbound_tags.insert(tag.clone());
                    }
                    warn_skipped_clash_outbound(&tag, &protocol, "unsupported protocol");
                }
                ClashProxyConversion::SkippedInvalid => {
                    if let Some(tag) = raw_proxy.as_object().and_then(|o| string_field(o, "name")) {
                        if !merged_proxy_tags.contains(&tag) {
                            skipped_outbound_tags.insert(tag);
                        }
                    }
                }
            }
        }
    }

    let mut provider_tags: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut all_provider_proxy_tags: Vec<String> = Vec::new();
    let mut all_provider_tag_set = std::collections::BTreeSet::new();
    for (provider_name, nodes) in fetched_providers {
        let mut tags_for_provider = Vec::new();
        let mut per_provider_seen = std::collections::BTreeSet::new();
        for entry in nodes {
            if entry.tag.eq_ignore_ascii_case("direct") || entry.tag.eq_ignore_ascii_case("block") {
                continue;
            }
            if per_provider_seen.insert(entry.tag.clone()) {
                tags_for_provider.push(entry.tag.clone());
            }
            if all_provider_tag_set.insert(entry.tag.clone()) {
                all_provider_proxy_tags.push(entry.tag.clone());
            }
            if seen_proxy_tags.insert(entry.tag.clone()) {
                merged_proxy_tags.insert(entry.tag.clone());
                merged_proxies.push(entry.clone());
            }
        }
        provider_tags.insert(provider_name.clone(), tags_for_provider);
    }

    if merged_proxies.is_empty() && skipped_incompatible_transport > 0 {
        return Err(AppError::invalid_argument(
            "订阅中所有节点均声明了不兼容的显式传输层（例如 VLESS REALITY 不支持 ws/grpc/httpupgrade，或传输类型不受支持），已拒绝静默降级为 TCP",
        ));
    }
    if merged_proxies.is_empty() && skipped_unsupported_protocol > 0 {
        return Err(AppError::invalid_argument(
            "配置中不含受支持的代理协议节点，未应用新配置",
        ));
    }

    // Collect every resolvable tag up front — both proxy node tags and
    // policy group names — so a group may reference another group (nested
    // groups, e.g. a `select` group pointing at an `url-test` group).
    let mut known_tags = seen_proxy_tags.clone();
    if let Some(groups) = root.get("proxy-groups").and_then(Value::as_array) {
        for group in groups {
            if let Some(name) = group.as_object().and_then(|o| string_field(o, "name")) {
                known_tags.insert(name);
            }
        }
    }

    let mut total_regex_steps = advanced::MAX_CLASH_REGEX_STEPS_TOTAL;
    let mut total_group_expansions = 0usize;
    let mut outbound_groups = Vec::new();
    if let Some(groups) = root.get("proxy-groups").and_then(Value::as_array) {
        for group in groups {
            if let Some(converted) = convert_clash_proxy_group(
                group,
                &known_tags,
                &provider_tags,
                &inline_proxy_tags,
                &all_provider_proxy_tags,
                &mut total_regex_steps,
                &mut total_group_expansions,
            )? {
                outbound_groups.push(converted);
            }
        }
    }

    // Iteratively drop empty groups and prune references to dropped groups
    // (for example when a proxy-provider fails to fetch).
    prune_empty_clash_groups(&mut outbound_groups, &seen_proxy_tags, &mut known_tags);

    let (outbounds, dropped_relay_tags) = apply_dialer_proxy_chains(
        merged_proxies,
        &mut outbound_groups,
        &mut known_tags,
        &skipped_outbound_tags,
    )?;

    if !dropped_relay_tags.is_empty() {
        if let Some(source_rules) = root.get("rules").and_then(Value::as_array) {
            if let Some(raw_match_target) = source_rules.iter().rev().find_map(|rule| {
                let parts = rule
                    .as_str()
                    .map(|raw| raw.split(',').map(str::trim).collect::<Vec<_>>())?;
                if parts.len() == 2 && parts[0].eq_ignore_ascii_case("MATCH") {
                    Some(parts[1].to_string())
                } else {
                    None
                }
            }) {
                if dropped_relay_tags.contains(raw_match_target.as_str()) {
                    return Err(AppError::invalid_argument(format!(
                        "订阅默认出口 MATCH 指向校验失败的中转节点 '{raw_match_target}'，已拒绝更新并保留旧配置"
                    )));
                }
            }
        }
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
                .or_else(|| {
                    outbounds
                        .iter()
                        .filter(|node| !advanced::is_builtin_or_special_outbound(node))
                        .find_map(|node| node.get("tag").and_then(Value::as_str))
                })
                .unwrap_or("direct")
                .to_string()
        });

    if !preserve_rules {
        return Ok((
            json!({
                "outbounds": outbounds,
                "outbound_groups": outbound_groups,
                "route": {
                    "final": { "type": "route", "outbound": final_outbound }
                }
            }),
            Vec::new(),
        ));
    }

    let mut rule_builder = ClashRuleCoalescer::default();
    let mut synthesized_geo_providers =
        std::collections::BTreeMap::<String, ClashRuleProvider>::new();
    if let Some(source_rules) = root.get("rules") {
        let source_rules = source_rules
            .as_array()
            .ok_or_else(|| AppError::invalid_argument("subscription rules must be an array"))?;
        for (index, rule) in source_rules.iter().enumerate() {
            let Some(parts) = rule.as_str().and_then(split_clash_rule_parts) else {
                return Err(AppError::invalid_argument(format!(
                    "订阅第 {} 条规则无法完整转换：不支持的规则类型、参数或目标；已拒绝导入以保留原路由策略",
                    index + 1
                )));
            };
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
            if !is_final && parts.len() >= 3 {
                if let Some((condition, outbound)) =
                    convert_clash_rule_parts(&parts, &known_tags, &mut synthesized_geo_providers)
                {
                    rule_builder.push(condition, outbound);
                    continue;
                }
            }
            return Err(AppError::invalid_argument(format!(
                "订阅第 {} 条规则无法完整转换：不支持的规则类型、参数或目标；已拒绝导入以保留原路由策略",
                index + 1
            )));
        }
    }
    let rules = rule_builder.finish();
    let mut referenced_rule_sets = std::collections::BTreeSet::new();
    for rule in &rules {
        if let Some(condition) = rule.get("condition") {
            collect_condition_rule_set_tags(condition, &mut referenced_rule_sets);
        }
    }
    let explicit_rule_sets = referenced_rule_sets
        .iter()
        .filter(|tag| {
            crate::services::builtin_rules::builtin_id_for_subscription_tag(tag).is_none()
                && !synthesized_geo_providers.contains_key(*tag)
        })
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let (mut rule_providers, unmirrored_mrs_tags) =
        convert_clash_rule_providers(root, &explicit_rule_sets);
    if !unmirrored_mrs_tags.is_empty() {
        let missing_mrs: Vec<&str> = unmirrored_mrs_tags.iter().map(String::as_str).collect();
        return Err(AppError::invalid_argument(format!(
            "订阅引用的 .mrs 二进制规则集缺少可靠的 YAML 镜像，已拒绝导入以保留原路由策略（如需跳过规则集请关闭「保留订阅规则」）：{}",
            missing_mrs.join(", ")
        )));
    }
    let available_explicit = rule_providers
        .iter()
        .map(|provider| provider.tag.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let missing = explicit_rule_sets
        .iter()
        .filter(|tag| !available_explicit.contains(*tag))
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(AppError::invalid_argument(format!(
            "subscription rule provider definitions are missing or unsupported: {}",
            missing.join(", ")
        )));
    }
    for (tag, provider) in synthesized_geo_providers {
        if referenced_rule_sets.contains(&tag) && !available_explicit.contains(&tag) {
            rule_providers.push(provider);
        }
    }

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

fn prune_empty_clash_groups(
    outbound_groups: &mut Vec<Value>,
    base_outbound_tags: &std::collections::BTreeSet<String>,
    known_tags: &mut std::collections::BTreeSet<String>,
) {
    loop {
        let mut valid_tags = base_outbound_tags.clone();
        for group in outbound_groups.iter() {
            if let Some(tag) = group.get("tag").and_then(Value::as_str) {
                valid_tags.insert(tag.to_string());
            }
        }
        let mut removed_any = false;
        outbound_groups.retain_mut(|group| {
            let Some(obj) = group.as_object_mut() else {
                return false;
            };
            let members_key = if obj.contains_key("proxies") {
                "proxies"
            } else {
                "outbounds"
            };
            let remaining =
                if let Some(members) = obj.get_mut(members_key).and_then(Value::as_array_mut) {
                    members.retain(|member| {
                        member.as_str().is_some_and(|tag| {
                            tag == "direct" || tag == "block" || valid_tags.contains(tag)
                        })
                    });
                    members.len()
                } else {
                    0
                };
            if remaining == 0 {
                removed_any = true;
                false
            } else {
                true
            }
        });
        if !removed_any {
            *known_tags = valid_tags;
            break;
        }
    }
}

fn apply_dialer_proxy_chains(
    mut proxies: Vec<ConvertedClashProxy>,
    outbound_groups: &mut Vec<Value>,
    known_tags: &mut std::collections::BTreeSet<String>,
    skipped_outbound_tags: &std::collections::BTreeSet<String>,
) -> AppResult<(Vec<Value>, std::collections::BTreeSet<String>)> {
    let mut dropped_relay_tags = std::collections::BTreeSet::<String>::new();

    // Iteratively validate relay chains until a fixed point is reached.
    // A node whose `dialer-proxy` / `detour` fails validation is NEVER emitted as
    // a bare direct landing outbound — it is removed from the output pool and all
    // group references to it are scrubbed (rejecting the update if any group
    // becomes empty, loses its explicit default, or leaves 0 usable nodes).
    let resolved_relays: std::collections::BTreeMap<String, String> = loop {
        let mut active_proxy_tags = std::collections::BTreeSet::new();
        for proxy in &proxies {
            active_proxy_tags.insert(proxy.tag.clone());
        }

        let mut group_types = std::collections::BTreeMap::<String, String>::new();
        for group in outbound_groups.iter() {
            if let (Some(tag), Some(kind)) = (
                group.get("tag").and_then(Value::as_str),
                group.get("type").and_then(Value::as_str),
            ) {
                group_types.insert(tag.to_string(), kind.to_string());
            }
        }

        let mut valid_targets = active_proxy_tags.clone();
        valid_targets.extend(group_types.keys().cloned());

        let mut tentative_relays = std::collections::BTreeMap::<String, String>::new();
        let mut invalid_this_round: Vec<(String, String, &'static str)> = Vec::new();

        for proxy in &proxies {
            let Some(raw_transit) = proxy.dialer_proxy.as_deref() else {
                continue;
            };
            let trimmed_transit = raw_transit.trim();
            if trimmed_transit.is_empty() {
                continue;
            }
            let is_exact_skipped = skipped_outbound_tags.contains(trimmed_transit);
            let is_active_target = valid_targets.contains(trimmed_transit);
            let is_ci_skipped = !is_active_target
                && skipped_outbound_tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(trimmed_transit));
            if is_exact_skipped || is_ci_skipped {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "dialer-proxy target is skipped or unavailable",
                ));
                continue;
            }
            let has_ci_user_target = !is_active_target
                && (valid_targets
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(trimmed_transit))
                    || dropped_relay_tags
                        .iter()
                        .any(|tag| tag.eq_ignore_ascii_case(trimmed_transit)));
            if has_ci_user_target {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "dialer-proxy target not found",
                ));
                continue;
            }
            if !is_active_target
                && (trimmed_transit.eq_ignore_ascii_case("direct")
                    || trimmed_transit.eq_ignore_ascii_case("pass"))
            {
                continue;
            }
            if !is_active_target
                && (trimmed_transit.eq_ignore_ascii_case("reject")
                    || trimmed_transit.eq_ignore_ascii_case("block"))
            {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "cannot chain through block/reject",
                ));
                continue;
            }
            let Some(transit_tag) = normalize_outbound_ref_with_skipped(
                trimmed_transit,
                &valid_targets,
                skipped_outbound_tags,
            ) else {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "dialer-proxy target not found",
                ));
                continue;
            };
            if transit_tag == proxy.tag {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    transit_tag,
                    "self-referencing dialer-proxy",
                ));
                continue;
            }
            if group_types.contains_key(&proxy.tag) {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    transit_tag,
                    "node tag collides with an existing proxy group",
                ));
                continue;
            }
            if group_types.get(&transit_tag).map(String::as_str) == Some("fallback") {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    transit_tag,
                    "fallback group cannot be used as a Zero relay hop",
                ));
                continue;
            }
            tentative_relays.insert(proxy.tag.clone(), transit_tag);
        }

        for (node_tag, transit_tag) in &tentative_relays {
            if would_create_relay_or_group_cycle(
                node_tag,
                transit_tag,
                outbound_groups,
                &tentative_relays,
            ) {
                invalid_this_round.push((
                    node_tag.clone(),
                    transit_tag.clone(),
                    "dialer-proxy introduces a group or relay reference cycle",
                ));
            }
        }

        if invalid_this_round.is_empty() {
            break tentative_relays;
        }

        let mut failed_set = std::collections::BTreeSet::new();
        for (node_tag, transit_tag, reason) in invalid_this_round {
            if failed_set.insert(node_tag.clone()) {
                warn_skipped_dialer_proxy(&node_tag, &transit_tag, reason);
                dropped_relay_tags.insert(node_tag);
            }
        }
        proxies.retain(|proxy| !failed_set.contains(&proxy.tag));

        // Clean all proxy groups referencing dropped relay nodes; fail closed if any
        // group becomes empty or loses its explicit default outbound.
        for group in outbound_groups.iter_mut() {
            let Some(obj) = group.as_object_mut() else {
                continue;
            };
            let group_tag = obj
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("<unnamed>")
                .to_string();
            if let Some(default_tag) = obj.get("default").and_then(Value::as_str) {
                if failed_set.contains(default_tag) {
                    return Err(AppError::invalid_argument(format!(
                        "代理组 '{group_tag}' 的默认出口指向校验失败的中转节点 '{default_tag}'，已拒绝更新并保留旧配置"
                    )));
                }
            }
            let members_key = if obj.contains_key("proxies") {
                "proxies"
            } else {
                "outbounds"
            };
            if let Some(members) = obj.get_mut(members_key).and_then(Value::as_array_mut) {
                let before = members.len();
                members
                    .retain(|member| member.as_str().is_none_or(|tag| !failed_set.contains(tag)));
                if before > 0 && members.is_empty() {
                    return Err(AppError::invalid_argument(format!(
                        "代理组 '{group_tag}' 在移除校验失败的中转节点后为空，已拒绝更新并保留旧配置"
                    )));
                }
            }
        }
    };

    for dropped in &dropped_relay_tags {
        known_tags.remove(dropped);
    }

    if !dropped_relay_tags.is_empty() && proxies.is_empty() {
        return Err(AppError::invalid_argument(
            "移除校验失败的中转节点后订阅无可用代理节点，已拒绝更新并保留旧配置",
        ));
    }

    let mut outbounds = Vec::with_capacity(proxies.len() + 2);
    outbounds.push(json!({ "tag": "direct", "protocol": { "type": "direct" } }));
    outbounds.push(json!({ "tag": "block", "protocol": { "type": "block" } }));

    let mut used_tags = known_tags.clone();
    used_tags.insert("direct".to_string());
    used_tags.insert("block".to_string());

    for mut proxy in proxies {
        let Some(transit_tag) = resolved_relays.get(&proxy.tag) else {
            outbounds.push(proxy.outbound);
            continue;
        };
        let landing_tag = allocate_landing_leaf_tag(&proxy.tag, &mut used_tags);
        if let Some(obj) = proxy.outbound.as_object_mut() {
            obj.insert("tag".to_string(), Value::String(landing_tag.clone()));
        }
        outbounds.push(proxy.outbound);
        outbound_groups.push(json!({
            "tag": proxy.tag,
            "type": "relay",
            "proxies": [transit_tag, landing_tag],
        }));
    }

    Ok((outbounds, dropped_relay_tags))
}

fn allocate_landing_leaf_tag(
    base: &str,
    used_tags: &mut std::collections::BTreeSet<String>,
) -> String {
    let first = format!("{base}__landing");
    if used_tags.insert(first.clone()) {
        return first;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}__landing_{suffix}");
        if used_tags.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn would_create_relay_or_group_cycle(
    new_group_tag: &str,
    transit_tag: &str,
    outbound_groups: &[Value],
    tentative_relays: &std::collections::BTreeMap<String, String>,
) -> bool {
    let mut adjacency = std::collections::HashMap::<&str, Vec<&str>>::new();
    for group in outbound_groups {
        let Some(tag) = group.get("tag").and_then(Value::as_str) else {
            continue;
        };
        let members = group
            .get("proxies")
            .or_else(|| group.get("outbounds"))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        adjacency.insert(tag, members);
    }
    for (relay_tag, hop) in tentative_relays {
        adjacency
            .entry(relay_tag.as_str())
            .or_default()
            .push(hop.as_str());
    }

    let mut stack = vec![transit_tag];
    let mut visited = std::collections::HashSet::new();
    while let Some(current) = stack.pop() {
        if current == new_group_tag {
            return true;
        }
        if !visited.insert(current) {
            continue;
        }
        if let Some(neighbors) = adjacency.get(current) {
            for &next in neighbors {
                stack.push(next);
            }
        }
    }
    false
}

fn warn_skipped_dialer_proxy(node_tag: &str, dialer_proxy: &str, reason: &str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.dialer_proxy.skipped",
        Some(json!({
            "nodeTag": node_tag,
            "dialerProxy": dialer_proxy,
            "reason": reason,
        })),
    );
}

fn convert_clash_rule_providers(
    root: &Map<String, Value>,
    referenced: &std::collections::BTreeSet<String>,
) -> (Vec<ClashRuleProvider>, std::collections::BTreeSet<String>) {
    let mut skipped_mrs_tags = std::collections::BTreeSet::new();
    let Some(providers) = root.get("rule-providers").and_then(Value::as_object) else {
        for tag in referenced {
            warn_skipped_clash_rule_provider(tag, "rule-providers is missing");
        }
        return (Vec::new(), skipped_mrs_tags);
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
            warn_skipped_clash_rule_provider(tag, "unsupported provider type");
            continue;
        }
        let behavior = string_field(provider, "behavior")
            .unwrap_or_else(|| "classical".to_string())
            .to_ascii_lowercase();
        if !matches!(behavior.as_str(), "classical" | "domain" | "ipcidr") {
            warn_skipped_clash_rule_provider(tag, "unsupported behavior");
            continue;
        }
        let Some(raw_url) = string_field(provider, "url") else {
            warn_skipped_clash_rule_provider(tag, "provider URL is missing");
            continue;
        };
        let normalized_url = normalize_clash_rule_provider_url(&raw_url);
        let declared_format = string_field(provider, "format")
            .map(|value| value.to_ascii_lowercase())
            .unwrap_or_else(|| {
                if url_path_ends_with_mrs(&normalized_url) {
                    "mrs".to_string()
                } else {
                    "yaml".to_string()
                }
            });
        let is_mrs = declared_format == "mrs" || url_path_ends_with_mrs(&normalized_url);
        let (effective_url, rule_format) = if is_mrs {
            match resolve_known_mrs_yaml_mirror(&normalized_url) {
                Some((mirror_url, mirror_strategy)) => {
                    crate::services::file_logger::emit(
                        "info",
                        "subscription",
                        "subscription.rule_provider.mrs_mirror_fallback",
                        Some(json!({
                            "ruleSetTagHash": log_safe_rule_set_tag_hash(tag),
                            "behavior": behavior,
                            "mirrorStrategy": mirror_strategy,
                            "status": "mirrored",
                        })),
                    );
                    let fmt = match behavior.as_str() {
                        "domain" => "clash-domain-yaml",
                        "ipcidr" => "clash-ipcidr-yaml",
                        _ => "clash-classical-yaml",
                    };
                    (mirror_url, fmt.to_string())
                }
                None => {
                    crate::services::file_logger::emit(
                        "warn",
                        "subscription",
                        "subscription.rule_provider.mrs_mirror_fallback",
                        Some(json!({
                            "ruleSetTagHash": log_safe_rule_set_tag_hash(tag),
                            "behavior": behavior,
                            "mirrorStrategy": "none",
                            "status": "unmirrored",
                        })),
                    );
                    warn_skipped_clash_rule_provider(
                        tag,
                        "unsupported mrs rule-provider without known yaml mirror",
                    );
                    skipped_mrs_tags.insert(tag.clone());
                    continue;
                }
            }
        } else {
            let fmt = match (behavior.as_str(), declared_format.as_str()) {
                ("classical", "yaml") => "clash-classical-yaml",
                ("classical", "text") => "clash-classical-text",
                ("domain", "yaml") => "clash-domain-yaml",
                ("domain", "text") => "clash-domain-text",
                ("ipcidr", "yaml") => "clash-ipcidr-yaml",
                ("ipcidr", "text") => "clash-ipcidr-text",
                _ => {
                    warn_skipped_clash_rule_provider(tag, "unsupported format");
                    continue;
                }
            };
            (normalized_url, fmt.to_string())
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
            url: effective_url,
            format: rule_format,
            update_interval_secs,
        });
    }
    (converted, skipped_mrs_tags)
}

fn url_path_ends_with_mrs(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .is_some_and(|parsed| parsed.path().to_ascii_lowercase().ends_with(".mrs"))
}

fn resolve_known_mrs_yaml_mirror(url: &str) -> Option<(String, &'static str)> {
    let mut parsed = reqwest::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let path = parsed.path().to_string();
    if !path.to_ascii_lowercase().ends_with(".mrs") {
        return None;
    }
    let is_jsdelivr = matches!(
        host.as_str(),
        "cdn.jsdelivr.net"
            | "fastly.jsdelivr.net"
            | "gcore.jsdelivr.net"
            | "testingcf.jsdelivr.net"
    );
    let is_metacubex_geo = match host.as_str() {
        "raw.githubusercontent.com" => {
            path.starts_with("/MetaCubeX/meta-rules-dat/meta/geo/")
                || path.starts_with("/MetaCubeX/meta-rules-dat/refs/heads/meta/geo/")
        }
        "github.com" => {
            path.starts_with("/MetaCubeX/meta-rules-dat/raw/meta/geo/")
                || path.starts_with("/MetaCubeX/meta-rules-dat/raw/refs/heads/meta/geo/")
        }
        _ if is_jsdelivr => path.starts_with("/gh/MetaCubeX/meta-rules-dat@meta/geo/"),
        _ => false,
    };
    let is_awavenue_ads = match host.as_str() {
        "raw.githubusercontent.com" => {
            path.starts_with("/TG-Twilight/AWAvenue-Ads-Rule/")
                && path.ends_with("/Filters/AWAvenue-Ads-Rule-Clash.mrs")
        }
        "github.com" => {
            path.starts_with("/TG-Twilight/AWAvenue-Ads-Rule/raw/")
                && path.ends_with("/Filters/AWAvenue-Ads-Rule-Clash.mrs")
        }
        _ if is_jsdelivr => {
            path.starts_with("/gh/TG-Twilight/AWAvenue-Ads-Rule@")
                && path.ends_with("/Filters/AWAvenue-Ads-Rule-Clash.mrs")
        }
        _ => false,
    };
    let strategy = if is_metacubex_geo {
        "metacubex_geo_yaml"
    } else if is_awavenue_ads {
        "awavenue_ads_yaml"
    } else {
        return None;
    };
    let yaml_path = format!("{}.yaml", &path[..path.len() - 4]);
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.set_path(&yaml_path);
    Some((parsed.to_string(), strategy))
}

fn log_safe_rule_set_tag_hash(tag: &str) -> String {
    let full = format!("{:x}", Sha256::digest(tag.as_bytes()));
    full[..12].to_string()
}

fn warn_skipped_clash_rule_provider(tag: &str, reason: &'static str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.rule_provider.definition_skipped",
        Some(json!({
            "ruleSetTagHash": log_safe_rule_set_tag_hash(tag),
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

enum ClashProxyConversion {
    Converted(ConvertedClashProxy),
    SkippedIncompatibleTransport {
        tag: String,
        protocol: String,
        reason: &'static str,
    },
    SkippedUnsupportedProtocol {
        tag: String,
        protocol: String,
    },
    SkippedInvalid,
}

fn warn_skipped_clash_outbound(tag: &str, protocol: &str, reason: &str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.clash.outbound_skipped",
        Some(json!({
            "nodeTag": tag,
            "protocolType": protocol,
            "reason": reason,
        })),
    );
}

fn convert_clash_proxy_entry(proxy: &Value) -> Option<ConvertedClashProxy> {
    match convert_clash_proxy_entry_detailed(proxy) {
        ClashProxyConversion::Converted(entry) => Some(entry),
        ClashProxyConversion::SkippedIncompatibleTransport {
            tag,
            protocol,
            reason,
        } => {
            warn_skipped_clash_outbound(&tag, &protocol, reason);
            None
        }
        ClashProxyConversion::SkippedUnsupportedProtocol { tag, protocol } => {
            warn_skipped_clash_outbound(&tag, &protocol, "unsupported protocol");
            None
        }
        ClashProxyConversion::SkippedInvalid => None,
    }
}

fn convert_clash_proxy_entry_detailed(proxy: &Value) -> ClashProxyConversion {
    let Some(source) = proxy.as_object() else {
        return ClashProxyConversion::SkippedInvalid;
    };
    let Some(tag) = string_field(source, "name") else {
        return ClashProxyConversion::SkippedInvalid;
    };
    let Some(proxy_type) = string_field(source, "type").map(|s| s.to_ascii_lowercase()) else {
        return ClashProxyConversion::SkippedInvalid;
    };
    let dialer_proxy =
        string_field(source, "dialer-proxy").or_else(|| string_field(source, "dialer_proxy"));

    // Build the nested `protocol` object per Zero's strict serde schema.
    // Each protocol accepts only a specific field set; clash-only fields
    // (udp, alterId, tfo, …) and clash aliases (skip-cert-verify, uuid, …)
    // are normalized or dropped in the builders. Protocols not supported by
    // Zero Core (ssr, http, hysteria v1, tuic, anytls, snell, etc.) are
    // skipped cleanly rather than emitting broken outbounds that reject the
    // entire profile.
    let protocol = match proxy_type.as_str() {
        "ss" | "shadowsocks" => match build_shadowsocks(source) {
            Some(p) => p,
            None => return ClashProxyConversion::SkippedInvalid,
        },
        "vmess" => match build_vmess(source) {
            Ok(Some(p)) => p,
            Ok(None) => return ClashProxyConversion::SkippedInvalid,
            Err(reason) => {
                return ClashProxyConversion::SkippedIncompatibleTransport {
                    tag,
                    protocol: proxy_type,
                    reason,
                };
            }
        },
        "vless" => match build_vless(source) {
            Ok(Some(p)) => p,
            Ok(None) => return ClashProxyConversion::SkippedInvalid,
            Err(reason) => {
                return ClashProxyConversion::SkippedIncompatibleTransport {
                    tag,
                    protocol: proxy_type,
                    reason,
                };
            }
        },
        "trojan" => match build_trojan(source) {
            Ok(Some(p)) => p,
            Ok(None) => return ClashProxyConversion::SkippedInvalid,
            Err(reason) => {
                return ClashProxyConversion::SkippedIncompatibleTransport {
                    tag,
                    protocol: proxy_type,
                    reason,
                };
            }
        },
        "socks5" | "socks" => match build_socks(source) {
            Some(p) => p,
            None => return ClashProxyConversion::SkippedInvalid,
        },
        "hysteria2" => match build_hysteria2(source) {
            Some(p) => p,
            None => return ClashProxyConversion::SkippedInvalid,
        },
        "mieru" => match build_mieru(source) {
            Some(p) => p,
            None => return ClashProxyConversion::SkippedInvalid,
        },
        other => {
            return ClashProxyConversion::SkippedUnsupportedProtocol {
                tag,
                protocol: other.to_string(),
            };
        }
    };

    let mut outbound = Map::new();
    outbound.insert("tag".to_string(), Value::String(tag.clone()));
    outbound.insert("protocol".to_string(), Value::Object(protocol));
    let outbound_value = Value::Object(outbound);
    if serde_json::from_value::<zero_config::OutboundConfig>(outbound_value.clone()).is_err() {
        return ClashProxyConversion::SkippedInvalid;
    }
    ClashProxyConversion::Converted(ConvertedClashProxy {
        tag,
        outbound: outbound_value,
        dialer_proxy,
    })
}

// ── per-protocol builders ──
//
// Each builder returns the inner `protocol` object. `server_port` and the
// TLS/transport helpers below normalize clash's flat fields into the shape
// Zero's serde expects.

fn server_port(source: &Map<String, Value>) -> Option<(String, u64)> {
    let server = string_field(source, "server")?;
    let port = source
        .get("port")
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        })
        .filter(|&port| (1..=65_535).contains(&port))?;
    Some((server, port))
}

fn is_valid_uuid_like(raw: &str) -> bool {
    let hex_len = raw
        .bytes()
        .filter(|b| *b != b'-')
        .filter(u8::is_ascii_hexdigit)
        .count();
    let total_non_hyphen = raw.bytes().filter(|b| *b != b'-').count();
    hex_len == 32 && total_non_hyphen == 32
}

fn is_valid_vless_id(raw: &str) -> bool {
    // Matches Zero Core `vless::parse_uuid`: either a 32-hex UUID (32..=36 bytes)
    // or an Xray custom UUIDv5 string of 1..=30 bytes.
    is_valid_uuid_like(raw) || (1..=30).contains(&raw.len())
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

fn build_mieru(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("mieru"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(username) = string_field(s, "username") {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(transport) = string_field(s, "transport") {
        let normalized = transport.to_ascii_lowercase();
        if matches!(normalized.as_str(), "tcp" | "udp") {
            p.insert("transport".to_string(), json!(normalized));
        } else {
            return None;
        }
    }
    if let Some(mtu) = s
        .get("mtu")
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|raw| raw.trim().parse().ok()))
        })
        .filter(|&mtu| (1280..=1500).contains(&mtu))
    {
        p.insert("mtu".to_string(), json!(mtu));
    }
    Some(p)
}

fn has_clash_non_tcp_transport(s: &Map<String, Value>) -> bool {
    if let Some(network) = string_field(s, "network") {
        if !matches!(network.to_ascii_lowercase().as_str(), "tcp" | "raw") {
            return true;
        }
    }
    const NON_TCP_OPT_KEYS: &[&str] = &[
        "ws-opts",
        "ws_opts",
        "grpc-opts",
        "grpc_opts",
        "h2-opts",
        "h2_opts",
        "http-opts",
        "http_opts",
        "httpupgrade-opts",
        "httpupgrade_opts",
        "xhttp-opts",
        "xhttp_opts",
        "splithttp-opts",
        "splithttp_opts",
    ];
    NON_TCP_OPT_KEYS
        .iter()
        .any(|key| s.get(*key).is_some_and(|v| !v.is_null()))
}

fn attach_ws_or_grpc_transport(
    s: &Map<String, Value>,
    p: &mut Map<String, Value>,
) -> Result<(), &'static str> {
    let network = string_field(s, "network").map(|value| value.to_ascii_lowercase());
    match network.as_deref() {
        Some("tcp") | Some("raw") => Ok(()),
        Some("ws") => {
            let ws = build_ws(s).ok_or("ws transport options are invalid or incomplete")?;
            p.insert("ws".to_string(), Value::Object(ws));
            Ok(())
        }
        Some("grpc") => {
            let grpc = build_grpc(s).ok_or("grpc transport is missing service name")?;
            p.insert("grpc".to_string(), Value::Object(grpc));
            Ok(())
        }
        None => {
            const UNSUPPORTED_OPT_KEYS: &[&str] = &[
                "h2-opts",
                "h2_opts",
                "http-opts",
                "http_opts",
                "httpupgrade-opts",
                "httpupgrade_opts",
                "xhttp-opts",
                "xhttp_opts",
                "splithttp-opts",
                "splithttp_opts",
            ];
            if UNSUPPORTED_OPT_KEYS
                .iter()
                .any(|key| s.get(*key).is_some_and(|v| !v.is_null()))
            {
                return Err("unsupported explicit transport options");
            }
            if let Some(ws) = build_ws(s) {
                p.insert("ws".to_string(), Value::Object(ws));
            } else if let Some(grpc) = build_grpc(s) {
                p.insert("grpc".to_string(), Value::Object(grpc));
            } else if s
                .get("grpc-opts")
                .or_else(|| s.get("grpc_opts"))
                .is_some_and(Value::is_object)
            {
                return Err("grpc transport is missing service name");
            }
            Ok(())
        }
        Some(_) => Err("unsupported explicit transport network"),
    }
}

fn build_trojan(s: &Map<String, Value>) -> Result<Option<Map<String, Value>>, &'static str> {
    let Some((server, port)) = server_port(s) else {
        return Ok(None);
    };
    let Some(password) = string_field(s, "password") else {
        return Ok(None);
    };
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
    attach_ws_or_grpc_transport(s, &mut p)?;
    Ok(Some(p))
}

fn build_vmess(s: &Map<String, Value>) -> Result<Option<Map<String, Value>>, &'static str> {
    let Some((server, port)) = server_port(s) else {
        return Ok(None);
    };
    let Some(id) = string_field(s, "uuid").or_else(|| string_field(s, "id")) else {
        return Ok(None);
    };
    if !is_valid_uuid_like(&id) {
        return Ok(None);
    }
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vmess"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    if let Some(cipher) = string_field(s, "cipher") {
        let normalized = cipher.to_ascii_lowercase();
        if matches!(
            normalized.as_str(),
            "auto" | "aes-128-gcm" | "chacha20-poly1305" | "none" | "zero" | "zero-plus"
        ) {
            p.insert("cipher".to_string(), json!(normalized));
        } else {
            return Ok(None);
        }
    } else if s.get("alterId").or_else(|| s.get("alterid")).is_some() {
        // Clash vmess carries alterId; Zero is AEAD-only and normalizes
        // `cipher: auto` to its AEAD baseline.
        p.insert("cipher".to_string(), json!("auto"));
    }
    if let Some(tls) = build_tls(s) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    attach_ws_or_grpc_transport(s, &mut p)?;
    Ok(Some(p))
}

fn build_vless(s: &Map<String, Value>) -> Result<Option<Map<String, Value>>, &'static str> {
    let Some((server, port)) = server_port(s) else {
        return Ok(None);
    };
    let Some(id) = string_field(s, "uuid").or_else(|| string_field(s, "id")) else {
        return Ok(None);
    };
    if !is_valid_vless_id(&id) {
        return Ok(None);
    }
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vless"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    let has_encryption = if let Some(encryption) = string_field(s, "encryption") {
        if !encryption.eq_ignore_ascii_case("none") {
            p.insert("encryption".to_string(), json!(encryption));
            true
        } else {
            false
        }
    } else {
        false
    };
    let flow = string_field(s, "flow");
    if let Some(ref flow_val) = flow {
        p.insert("flow".to_string(), json!(flow_val));
    }
    let is_vision = flow.as_deref().is_some_and(|f| {
        f.eq_ignore_ascii_case("xtls-rprx-vision")
            || f.eq_ignore_ascii_case("xtls-rprx-vision-udp443")
    });
    if let Some(reality) = build_reality(s) {
        // Zero VLESS forbids setting both `tls` and `reality`, and `reality`
        // supports raw TCP only. Never silently strip non-TCP transport to TCP.
        if has_clash_non_tcp_transport(s) {
            return Err("VLESS REALITY does not support non-TCP transport");
        }
        p.insert("reality".to_string(), Value::Object(reality));
    } else {
        let has_tls = if let Some(tls) = build_tls(s) {
            p.insert("tls".to_string(), Value::Object(tls));
            true
        } else {
            false
        };
        attach_ws_or_grpc_transport(s, &mut p)?;
        let has_framed = p.contains_key("ws") || p.contains_key("grpc");
        if is_vision && !has_tls && !has_encryption {
            return Err("VLESS Vision requires TLS, REALITY or VLESS Encryption");
        }
        if is_vision && has_framed && !has_encryption {
            return Err("VLESS Vision over a framed carrier requires VLESS Encryption");
        }
    }
    Ok(Some(p))
}

fn build_socks(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let username = string_field(s, "username");
    let password = string_field(s, "password");
    if username.is_some() != password.is_some() {
        return None;
    }
    let mut p = Map::new();
    p.insert("type".to_string(), json!("socks5"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    if let (Some(username), Some(password)) = (username, password) {
        p.insert("username".to_string(), json!(username));
        p.insert("password".to_string(), json!(password));
    }
    Some(p)
}

fn build_hysteria2(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("hysteria2"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(sni) = resolve_sni(s) {
        p.insert("server_name".to_string(), json!(sni));
    }
    if let Some(insecure) = resolve_insecure(s) {
        p.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(fp) = resolve_client_fingerprint(s) {
        p.insert("client_fingerprint".to_string(), json!(fp));
    }
    if let Some(obfs) = string_field(s, "obfs") {
        if obfs.eq_ignore_ascii_case("salamander") {
            let obfs_pw =
                string_field(s, "obfs-password").or_else(|| string_field(s, "obfs_password"))?;
            if obfs_pw.len() < 4 {
                return None;
            }
            p.insert(
                "transport".to_string(),
                json!({
                    "obfs": {
                        "type": "salamander",
                        "password": obfs_pw
                    }
                }),
            );
        } else {
            return None;
        }
    }
    Some(p)
}

// ── TLS / transport builders ──
//
// Clash spreads TLS across flat fields (tls, sni/servername, skip-cert-verify,
// alpn, disable-sni, client-fingerprint) and models transports as `ws-opts` /
// `grpc-opts` / `reality-opts`. Zero wants one nested object per outbound.

fn build_tls(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let explicit_tls = s.get("tls").and_then(Value::as_bool);
    if explicit_tls == Some(false) {
        return None;
    }
    let server_name = resolve_sni(s);
    let insecure = resolve_insecure(s);
    let alpn = s
        .get("alpn")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| Value::String(v.to_string()))
                .collect::<Vec<_>>()
        })
        .filter(|items| !items.is_empty());
    let disable_sni = s
        .get("disable-sni")
        .or_else(|| s.get("disable_sni"))
        .and_then(Value::as_bool);
    let client_fingerprint = resolve_client_fingerprint(s);
    if explicit_tls != Some(true)
        && server_name.is_none()
        && insecure.is_none()
        && alpn.is_none()
        && disable_sni.is_none()
        && client_fingerprint.is_none()
    {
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
    if let Some(fp) = client_fingerprint {
        tls.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(tls)
}

fn ws_path_has_ed_param(path: &str) -> bool {
    let Some((_, query)) = path.split_once('?') else {
        return false;
    };
    query.split('&').any(|pair| {
        let key = pair.split_once('=').map(|(k, _)| k).unwrap_or(pair);
        key.eq_ignore_ascii_case("ed")
    })
}

fn fold_ws_max_early_data(path: &str, max_early_data: u64) -> String {
    if ws_path_has_ed_param(path) {
        return path.to_string();
    }
    if !path.contains('?') {
        format!("{path}?ed={max_early_data}")
    } else if path.ends_with('?') || path.ends_with('&') {
        format!("{path}ed={max_early_data}")
    } else {
        format!("{path}&ed={max_early_data}")
    }
}

fn is_reserved_ws_header(header_lower: &str) -> bool {
    matches!(
        header_lower,
        "host"
            | "connection"
            | "upgrade"
            | "sec-websocket-key"
            | "sec-websocket-version"
            | "sec-websocket-protocol"
            | "sec-websocket-extensions"
            | "sec-websocket-accept"
    )
}

fn build_ws(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let network = string_field(s, "network");
    if let Some(net) = network.as_deref() {
        if !net.eq_ignore_ascii_case("ws") {
            return None;
        }
    }
    let is_ws_network = network
        .as_deref()
        .is_some_and(|net| net.eq_ignore_ascii_case("ws"));
    let ws = s
        .get("ws-opts")
        .or_else(|| s.get("ws_opts"))
        .and_then(Value::as_object);
    if ws.is_none() && !is_ws_network {
        return None;
    }

    let mut w = Map::new();
    let raw_path = ws.and_then(|o| string_field(o, "path"));
    let max_early_data = ws
        .and_then(|o| o.get("max-early-data").or_else(|| o.get("max_early_data")))
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|raw| raw.trim().parse::<u64>().ok()))
        })
        .filter(|value| *value > 0);

    let effective_path = if let Some(ed) = max_early_data {
        let base = raw_path.as_deref().unwrap_or("/");
        Some(fold_ws_max_early_data(base, ed))
    } else if raw_path.is_some() {
        raw_path
    } else if is_ws_network {
        Some("/".to_string())
    } else {
        None
    };
    if let Some(path) = effective_path {
        w.insert("path".to_string(), json!(path));
    }

    let mut ws_host = ws.and_then(|o| string_field(o, "host"));
    let mut custom_headers = Map::new();
    if let Some(headers) = ws.and_then(|o| o.get("headers")).and_then(Value::as_object) {
        for (key, value) in headers {
            let Some(val_str) = value.as_str() else {
                continue;
            };
            let key_lower = key.to_ascii_lowercase();
            if key_lower == "host" {
                let trimmed = val_str.trim();
                if ws_host.is_none() && !trimmed.is_empty() {
                    ws_host = Some(trimmed.to_string());
                }
            } else if !is_reserved_ws_header(&key_lower) {
                custom_headers.insert(key.clone(), Value::String(val_str.to_string()));
            }
        }
    }
    if let Some(host) = ws_host {
        w.insert("host".to_string(), json!(host));
    }
    if !custom_headers.is_empty() {
        w.insert("headers".to_string(), Value::Object(custom_headers));
    }
    if w.is_empty() {
        return None;
    }
    Some(w)
}

fn is_valid_grpc_authority(value: &str) -> bool {
    !value.is_empty()
        && !value
            .bytes()
            .any(|b| b <= 32 || b >= 127 || b"/?#@".contains(&b))
}

fn build_grpc(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    if let Some(net) = string_field(s, "network") {
        if !net.eq_ignore_ascii_case("grpc") {
            return None;
        }
    }
    let grpc = s
        .get("grpc-opts")
        .or_else(|| s.get("grpc_opts"))
        .and_then(Value::as_object)?;
    let service = string_field(grpc, "grpc-service-name")
        .or_else(|| string_field(grpc, "grpc_service_name"))
        .or_else(|| string_field(grpc, "service-name"))
        .or_else(|| string_field(grpc, "serviceName"))?;
    let mut g = Map::new();
    g.insert("service_names".to_string(), json!([service]));
    if string_field(grpc, "mode").is_some_and(|mode| mode.eq_ignore_ascii_case("multi")) {
        g.insert("multi_mode".to_string(), json!(true));
    }
    if let Some(authority) = string_field(grpc, "authority")
        .or_else(|| string_field(grpc, "host"))
        .filter(|value| is_valid_grpc_authority(value))
    {
        g.insert("authority".to_string(), json!(authority));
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
    if let Some(spider_x) = string_field(r, "spider-x").or_else(|| string_field(r, "spider_x")) {
        reality.insert("spider_x".to_string(), json!(spider_x));
    }
    if let Some(fp) = resolve_client_fingerprint(s) {
        reality.insert("client_fingerprint".to_string(), json!(fp));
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
    provider_tags: &std::collections::BTreeMap<String, Vec<String>>,
    inline_proxy_tags: &[String],
    all_provider_proxy_tags: &[String],
    total_regex_steps: &mut usize,
    total_group_expansions: &mut usize,
) -> AppResult<Option<Value>> {
    let Some(source) = group.as_object() else {
        return Ok(None);
    };
    let Some(tag) = string_field(source, "name") else {
        return Ok(None);
    };
    let group_type = string_field(source, "type")
        .unwrap_or_else(|| "select".to_string())
        .to_ascii_lowercase();

    let raw_filter = optional_string_filter_field(source, "proxy-group", &tag, &["filter"])?;
    let raw_exclude_filter = optional_string_filter_field(
        source,
        "proxy-group",
        &tag,
        &["exclude-filter", "exclude_filter"],
    )?;
    let include_re =
        compile_optional_clash_regex("proxy-group", &tag, "filter", raw_filter.as_deref())?;
    let exclude_re = compile_optional_clash_regex(
        "proxy-group",
        &tag,
        "exclude-filter",
        raw_exclude_filter.as_deref(),
    )?;
    let mut group_regex_steps = (*total_regex_steps).min(advanced::MAX_CLASH_REGEX_STEPS_PER_GROUP);
    let mut group_expansions = 0usize;

    let mut members: Vec<Value> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();

    if let Some(proxies) = source.get("proxies").and_then(Value::as_array) {
        for raw_member in proxies.iter().filter_map(Value::as_str) {
            if let Some(normalized) = normalize_outbound_ref(raw_member, known_tags) {
                if seen.insert(normalized.clone()) {
                    members.push(Value::String(normalized));
                }
            }
        }
    }

    let mut consider_candidate = |node_tag: &str| -> AppResult<()> {
        if seen.contains(node_tag) || !known_tags.contains(node_tag) {
            return Ok(());
        }
        group_expansions += 1;
        *total_group_expansions += 1;
        if group_expansions > advanced::MAX_CLASH_GROUP_EXPANSION
            || *total_group_expansions > advanced::MAX_CLASH_TOTAL_GROUP_EXPANSIONS
        {
            return Err(AppError::invalid_argument(
                "Clash 代理组节点展开数量超出安全上限，已拒绝此次订阅更新",
            ));
        }
        if include_re.is_some() || exclude_re.is_some() {
            let before = group_regex_steps;
            let matched = {
                let inc_ok = match &include_re {
                    Some(re) => re.is_match_with_budget(node_tag, &mut group_regex_steps)?,
                    None => true,
                };
                let exc_hit = if inc_ok {
                    match &exclude_re {
                        Some(re) => re.is_match_with_budget(node_tag, &mut group_regex_steps)?,
                        None => false,
                    }
                } else {
                    false
                };
                inc_ok && !exc_hit
            };
            let spent = before.saturating_sub(group_regex_steps);
            *total_regex_steps = total_regex_steps.saturating_sub(spent);
            if !matched {
                return Ok(());
            }
        }
        if seen.insert(node_tag.to_string()) {
            members.push(Value::String(node_tag.to_string()));
        }
        Ok(())
    };

    if let Some(use_list) = source.get("use").and_then(Value::as_array) {
        let mut seen_providers = std::collections::BTreeSet::new();
        for provider_name in use_list.iter().filter_map(Value::as_str) {
            let trimmed = provider_name.trim();
            if trimmed.is_empty() || !seen_providers.insert(trimmed) {
                continue;
            }
            if let Some(nodes) = provider_tags.get(trimmed) {
                for node_tag in nodes {
                    consider_candidate(node_tag)?;
                }
            }
        }
    }

    let include_all = source
        .get("include-all")
        .or_else(|| source.get("include_all"))
        .and_then(Value::as_bool)
        == Some(true);
    let include_all_proxies = include_all
        || source
            .get("include-all-proxies")
            .or_else(|| source.get("include_all_proxies"))
            .and_then(Value::as_bool)
            == Some(true);
    let include_all_providers = include_all
        || source
            .get("include-all-providers")
            .or_else(|| source.get("include_all_providers"))
            .and_then(Value::as_bool)
            == Some(true);

    if include_all_proxies {
        for node_tag in inline_proxy_tags {
            consider_candidate(node_tag)?;
        }
    }
    if include_all_providers {
        for node_tag in all_provider_proxy_tags {
            consider_candidate(node_tag)?;
        }
    }

    if members.is_empty() {
        return Ok(None);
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
            if let Some(url) = string_field(source, "url") {
                if url.starts_with("http://") {
                    converted.insert("url".to_string(), Value::String(url));
                } else if let Some(rest) = url.strip_prefix("https://") {
                    converted.insert("url".to_string(), Value::String(format!("http://{rest}")));
                }
            }
            if let Some(interval) = source
                .get("interval")
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|raw| raw.trim().parse().ok()))
                })
                .filter(|secs| *secs > 0)
            {
                converted.insert("interval_seconds".to_string(), json!(interval));
            }
            if let Some(tolerance) = source.get("tolerance").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|raw| raw.trim().parse().ok()))
            }) {
                converted.insert("tolerance_ms".to_string(), json!(tolerance));
            }
        }
        "load_balance" => {
            if let Some(strategy) = string_field(source, "strategy") {
                if let Some(normalized) = normalize_clash_load_balance_strategy(&strategy) {
                    converted.insert(
                        "strategy".to_string(),
                        Value::String(normalized.to_string()),
                    );
                }
            }
        }
        _ => {}
    }

    Ok(Some(Value::Object(converted)))
}

fn normalize_clash_load_balance_strategy(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "round-robin" | "round_robin" => Some("round_robin"),
        "random" => Some("random"),
        // Zero Core's `LoadBalanceStrategy` supports `round_robin` and `random`;
        // normalize Clash's sticky/consistent-hashing strategies to `round_robin`
        // rather than emitting an invalid enum variant.
        "consistent-hashing" | "consistent_hashing" | "sticky-sessions" | "sticky_sessions" => {
            Some("round_robin")
        }
        _ => None,
    }
}

const MAX_CLASH_COMPOUND_RULE_DEPTH: usize = 16;
const MAX_EXACT_DOMAIN_REGEX_CHUNK_ITEMS: usize = 128;
const MAX_EXACT_DOMAIN_REGEX_CHUNK_BYTES: usize = 4096;

/// Standard RFC 6761/6762/8375 + LAN router/captive-portal private domains matching
/// Clash/Mihomo `GEOSITE,private` without requiring external network fetches.
const GEOSITE_PRIVATE_DOMAINS: &[&str] = &[
    "localhost",
    "local",
    "lan",
    "home.arpa",
    "internal",
    "intranet",
    "corp",
    "private",
    "localdomain",
    "localhost.localdomain",
    "ip6-localhost",
    "ip6-loopback",
    "in-addr.arpa",
    "ip6.arpa",
    "home",
    "router.asus.com",
    "miwifi.com",
    "tplinkwifi.net",
    "tplinklogin.net",
    "routerlogin.net",
    "routerlogin.com",
    "melogin.cn",
    "falogin.cn",
    "tendawifi.com",
    "hiwifi.com",
    "mwlogin.net",
    "fritz.box",
    "msftconnecttest.com",
    "msftncsi.com",
];

/// Cloudflare's official published IPv4 + IPv6 ranges (https://www.cloudflare.com/ips/).
const CLOUDFLARE_CIDRS: &[&str] = &[
    "173.245.48.0/20",
    "103.21.244.0/22",
    "103.22.200.0/22",
    "103.31.4.0/22",
    "141.101.64.0/18",
    "108.162.192.0/18",
    "190.93.240.0/20",
    "188.114.96.0/20",
    "197.234.240.0/22",
    "198.41.128.0/17",
    "162.158.0.0/15",
    "104.16.0.0/13",
    "104.24.0.0/14",
    "172.64.0.0/13",
    "131.0.72.0/22",
    "2400:cb00::/32",
    "2606:4700::/32",
    "2803:f800::/32",
    "2405:b500::/32",
    "2405:8100::/32",
    "2a06:98c0::/29",
    "2c0f:f248::/32",
];

/// Telegram's official published IPv4 + IPv6 ranges (https://core.telegram.org/resources/cidr.txt).
const TELEGRAM_CIDRS: &[&str] = &[
    "91.108.4.0/22",
    "91.108.8.0/22",
    "91.108.12.0/22",
    "91.108.16.0/22",
    "91.108.20.0/22",
    "91.108.56.0/22",
    "149.154.160.0/20",
    "185.76.151.0/24",
    "2001:b28:f23d::/48",
    "2001:b28:f23f::/48",
    "2001:67c:4e8::/48",
    "2001:b28:f23c::/48",
    "2a0a:f280::/32",
];

#[derive(Clone, Debug)]
enum ConvertedClashCondition {
    ExactDomain(String),
    DomainSuffix(Vec<String>),
    DomainKeyword(String),
    DomainRegex(String),
    Ip(Vec<String>),
    SourceIp(Vec<String>),
    Port(Vec<Value>),
    SourcePort(Vec<Value>),
    Network(String),
    ProcessName(String),
    ProcessPath(String),
    GeoIp(String),
    Complex(Value),
}

impl ConvertedClashCondition {
    fn into_value(self) -> Value {
        match self {
            Self::ExactDomain(domain) => {
                json!({ "type": "domain_regex", "values": [exact_domain_regex(&domain)] })
            }
            Self::DomainSuffix(values) => json!({ "type": "domain", "values": values }),
            Self::DomainKeyword(value) => json!({ "type": "domain_keyword", "values": [value] }),
            Self::DomainRegex(value) => json!({ "type": "domain_regex", "values": [value] }),
            Self::Ip(values) => json!({ "type": "ip", "values": values }),
            Self::SourceIp(values) => json!({ "type": "source_ip", "values": values }),
            Self::Port(values) => json!({ "type": "port", "values": values }),
            Self::SourcePort(values) => json!({ "type": "source_port", "values": values }),
            Self::Network(value) => json!({ "type": "network", "values": [value] }),
            Self::ProcessName(value) => json!({ "type": "process_name", "values": [value] }),
            Self::ProcessPath(value) => json!({ "type": "process_path", "values": [value] }),
            Self::GeoIp(value) => json!({ "type": "geoip", "values": [value] }),
            Self::Complex(value) => value,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoalesceKind {
    ExactDomain,
    DomainSuffix,
    DomainKeyword,
    DomainRegex,
    Ip,
    SourceIp,
    Port,
    SourcePort,
    Network,
    ProcessName,
    ProcessPath,
    GeoIp,
}

struct PendingCoalescedRule {
    kind: CoalesceKind,
    outbound: String,
    string_values: Vec<String>,
    json_values: Vec<Value>,
    seen: std::collections::HashSet<String>,
}

impl PendingCoalescedRule {
    fn new(kind: CoalesceKind, outbound: String) -> Self {
        Self {
            kind,
            outbound,
            string_values: Vec::new(),
            json_values: Vec::new(),
            seen: std::collections::HashSet::new(),
        }
    }

    fn push_str(&mut self, value: String) {
        if self.seen.insert(value.clone()) {
            self.string_values.push(value);
        }
    }

    fn push_port_value(&mut self, value: Value) {
        let key = value.to_string();
        if self.seen.insert(key) {
            self.json_values.push(value);
        }
    }

    fn into_rule_value(self) -> Value {
        let condition = match self.kind {
            CoalesceKind::ExactDomain => {
                let patterns = build_exact_domain_regex_chunks(&self.string_values);
                json!({ "type": "domain_regex", "values": patterns })
            }
            CoalesceKind::DomainSuffix => {
                json!({ "type": "domain", "values": self.string_values })
            }
            CoalesceKind::DomainKeyword => {
                json!({ "type": "domain_keyword", "values": self.string_values })
            }
            CoalesceKind::DomainRegex => {
                json!({ "type": "domain_regex", "values": self.string_values })
            }
            CoalesceKind::Ip => json!({ "type": "ip", "values": self.string_values }),
            CoalesceKind::SourceIp => {
                json!({ "type": "source_ip", "values": self.string_values })
            }
            CoalesceKind::Port => json!({ "type": "port", "values": self.json_values }),
            CoalesceKind::SourcePort => {
                json!({ "type": "source_port", "values": self.json_values })
            }
            CoalesceKind::Network => json!({ "type": "network", "values": self.string_values }),
            CoalesceKind::ProcessName => {
                json!({ "type": "process_name", "values": self.string_values })
            }
            CoalesceKind::ProcessPath => {
                json!({ "type": "process_path", "values": self.string_values })
            }
            CoalesceKind::GeoIp => json!({ "type": "geoip", "values": self.string_values }),
        };
        json!({
            "condition": condition,
            "action": { "type": "route", "outbound": self.outbound }
        })
    }
}

/// Coalesces strictly adjacent Clash rules sharing the same condition kind and outbound.
/// Preserves exact top-to-bottom first-match-wins routing semantics while drastically
/// reducing JSON size and regex compilation cost for large subscriptions.
#[derive(Default)]
struct ClashRuleCoalescer {
    rules: Vec<Value>,
    pending: Option<PendingCoalescedRule>,
}

impl ClashRuleCoalescer {
    fn flush(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.rules.push(pending.into_rule_value());
        }
    }

    fn ensure_bucket(&mut self, kind: CoalesceKind, outbound: String) -> &mut PendingCoalescedRule {
        let matches_current = self
            .pending
            .as_ref()
            .is_some_and(|current| current.kind == kind && current.outbound == outbound);
        if !matches_current {
            self.flush();
            self.pending = Some(PendingCoalescedRule::new(kind, outbound));
        }
        self.pending.as_mut().expect("pending bucket initialized")
    }

    fn push(&mut self, condition: ConvertedClashCondition, outbound: String) {
        match condition {
            ConvertedClashCondition::ExactDomain(domain) => {
                self.ensure_bucket(CoalesceKind::ExactDomain, outbound)
                    .push_str(domain);
            }
            ConvertedClashCondition::DomainSuffix(values) => {
                let bucket = self.ensure_bucket(CoalesceKind::DomainSuffix, outbound);
                for value in values {
                    bucket.push_str(value);
                }
            }
            ConvertedClashCondition::DomainKeyword(value) => {
                self.ensure_bucket(CoalesceKind::DomainKeyword, outbound)
                    .push_str(value);
            }
            ConvertedClashCondition::DomainRegex(value) => {
                self.ensure_bucket(CoalesceKind::DomainRegex, outbound)
                    .push_str(value);
            }
            ConvertedClashCondition::Ip(values) => {
                let bucket = self.ensure_bucket(CoalesceKind::Ip, outbound);
                for value in values {
                    bucket.push_str(value);
                }
            }
            ConvertedClashCondition::SourceIp(values) => {
                let bucket = self.ensure_bucket(CoalesceKind::SourceIp, outbound);
                for value in values {
                    bucket.push_str(value);
                }
            }
            ConvertedClashCondition::Port(values) => {
                let bucket = self.ensure_bucket(CoalesceKind::Port, outbound);
                for value in values {
                    bucket.push_port_value(value);
                }
            }
            ConvertedClashCondition::SourcePort(values) => {
                let bucket = self.ensure_bucket(CoalesceKind::SourcePort, outbound);
                for value in values {
                    bucket.push_port_value(value);
                }
            }
            ConvertedClashCondition::Network(value) => {
                self.ensure_bucket(CoalesceKind::Network, outbound)
                    .push_str(value);
            }
            ConvertedClashCondition::ProcessName(value) => {
                self.ensure_bucket(CoalesceKind::ProcessName, outbound)
                    .push_str(value);
            }
            ConvertedClashCondition::ProcessPath(value) => {
                self.ensure_bucket(CoalesceKind::ProcessPath, outbound)
                    .push_str(value);
            }
            ConvertedClashCondition::GeoIp(value) => {
                self.ensure_bucket(CoalesceKind::GeoIp, outbound)
                    .push_str(value);
            }
            ConvertedClashCondition::Complex(value) => {
                self.flush();
                self.rules.push(json!({
                    "condition": value,
                    "action": { "type": "route", "outbound": outbound }
                }));
            }
        }
    }

    fn finish(mut self) -> Vec<Value> {
        self.flush();
        self.rules
    }
}

fn split_clash_rule_parts(raw: &str) -> Option<Vec<&str>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        match ch {
            '(' => {
                depth += 1;
                if depth > MAX_CLASH_COMPOUND_RULE_DEPTH {
                    return None;
                }
            }
            ')' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            ',' if depth == 0 => {
                parts.push(trimmed[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    parts.push(trimmed[start..].trim());
    Some(parts)
}

#[derive(Clone, Copy, Debug, Default)]
struct ClashRuleOptions {
    is_src: bool,
}

fn parse_clash_rule_options(rule_type: &str, options: &[&str]) -> Option<ClashRuleOptions> {
    let mut parsed = ClashRuleOptions::default();
    for raw_opt in options {
        let opt = raw_opt.trim();
        if opt.is_empty() {
            return None;
        }
        if opt.eq_ignore_ascii_case("no-resolve") {
            let supports_no_resolve = matches!(
                rule_type,
                "IP-CIDR"
                    | "IP-CIDR6"
                    | "SRC-IP-CIDR"
                    | "SRC-IP-CIDR6"
                    | "GEOIP"
                    | "GEOSITE"
                    | "RULE-SET"
                    | "AND"
                    | "OR"
                    | "NOT"
            );
            if !supports_no_resolve {
                return None;
            }
        } else if opt.eq_ignore_ascii_case("src") {
            let supports_src = matches!(rule_type, "IP-CIDR" | "IP-CIDR6");
            if !supports_src {
                return None;
            }
            parsed.is_src = true;
        } else {
            return None;
        }
    }
    Some(parsed)
}

fn convert_clash_rule_parts(
    parts: &[&str],
    known_tags: &std::collections::BTreeSet<String>,
    synthesized_geo_providers: &mut std::collections::BTreeMap<String, ClashRuleProvider>,
) -> Option<(ConvertedClashCondition, String)> {
    if parts.len() < 3 {
        return None;
    }
    let rule_type = parts[0].to_ascii_uppercase();
    if rule_type == "MATCH" {
        return None;
    }
    let outbound = normalize_outbound_ref(parts[2], known_tags)?;
    let options = parse_clash_rule_options(&rule_type, &parts[3..])?;
    let condition =
        convert_clash_condition(&rule_type, parts[1], options, 0, synthesized_geo_providers)?;
    Some((condition, outbound))
}

fn convert_clash_condition(
    rule_type: &str,
    raw_value: &str,
    options: ClashRuleOptions,
    depth: usize,
    synthesized_geo_providers: &mut std::collections::BTreeMap<String, ClashRuleProvider>,
) -> Option<ConvertedClashCondition> {
    if depth > MAX_CLASH_COMPOUND_RULE_DEPTH {
        return None;
    }
    let value = raw_value.trim();
    if value.is_empty() {
        return None;
    }
    match rule_type {
        "DOMAIN" => Some(ConvertedClashCondition::ExactDomain(value.to_string())),
        "DOMAIN-SUFFIX" => Some(ConvertedClashCondition::DomainSuffix(vec![
            value.to_string()
        ])),
        "DOMAIN-KEYWORD" => Some(ConvertedClashCondition::DomainKeyword(value.to_string())),
        "DOMAIN-REGEX" => Some(ConvertedClashCondition::DomainRegex(value.to_string())),
        "IP-CIDR" | "IP-CIDR6" => {
            if !is_valid_clash_cidr(value) {
                return None;
            }
            if options.is_src {
                Some(ConvertedClashCondition::SourceIp(vec![value.to_string()]))
            } else {
                Some(ConvertedClashCondition::Ip(vec![value.to_string()]))
            }
        }
        "SRC-IP-CIDR" | "SRC-IP-CIDR6" => {
            if !is_valid_clash_cidr(value) {
                return None;
            }
            Some(ConvertedClashCondition::SourceIp(vec![value.to_string()]))
        }
        "DST-PORT" => Some(ConvertedClashCondition::Port(parse_clash_port_spec(value)?)),
        "SRC-PORT" => Some(ConvertedClashCondition::SourcePort(parse_clash_port_spec(
            value,
        )?)),
        "NETWORK" => {
            let normalized = value.to_ascii_lowercase();
            if matches!(normalized.as_str(), "tcp" | "udp" | "icmp") {
                Some(ConvertedClashCondition::Network(normalized))
            } else {
                None
            }
        }
        "PROCESS-NAME" => Some(ConvertedClashCondition::ProcessName(value.to_string())),
        "PROCESS-PATH" => Some(ConvertedClashCondition::ProcessPath(value.to_string())),
        "RULE-SET" => Some(ConvertedClashCondition::Complex(
            json!({ "type": "rule_set", "tag": value }),
        )),
        "GEOIP" => convert_clash_geoip_condition(value),
        "GEOSITE" => convert_clash_geosite_condition(value, synthesized_geo_providers),
        "AND" | "OR" => {
            let inner = strip_outer_parens(value)?;
            let raw_items = split_clash_rule_parts(inner)?;
            if raw_items.is_empty() {
                return None;
            }
            let mut items = Vec::with_capacity(raw_items.len());
            for item in raw_items {
                let sub = strip_outer_parens(item)?;
                let sub_condition =
                    parse_clash_sub_condition(sub, depth + 1, synthesized_geo_providers)?;
                items.push(sub_condition.into_value());
            }
            let kind = if rule_type == "AND" { "and" } else { "or" };
            Some(ConvertedClashCondition::Complex(
                json!({ "type": kind, "items": items }),
            ))
        }
        "NOT" => {
            let outer = strip_outer_parens(value)?;
            let inner_expr = if let Some(unwrapped) = strip_outer_parens(outer) {
                unwrapped
            } else {
                outer
            };
            let sub_condition =
                parse_clash_sub_condition(inner_expr, depth + 1, synthesized_geo_providers)?;
            Some(ConvertedClashCondition::Complex(
                json!({ "type": "not", "item": sub_condition.into_value() }),
            ))
        }
        _ => None,
    }
}

fn parse_clash_sub_condition(
    expr: &str,
    depth: usize,
    synthesized_geo_providers: &mut std::collections::BTreeMap<String, ClashRuleProvider>,
) -> Option<ConvertedClashCondition> {
    let parts = split_clash_rule_parts(expr)?;
    if parts.len() < 2 {
        return None;
    }
    let rule_type = parts[0].to_ascii_uppercase();
    if rule_type == "MATCH" {
        return None;
    }
    let options = parse_clash_rule_options(&rule_type, &parts[2..])?;
    convert_clash_condition(
        &rule_type,
        parts[1],
        options,
        depth,
        synthesized_geo_providers,
    )
}

fn strip_outer_parens(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
        return None;
    }
    let mut depth = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                if depth == 0 && idx + ch.len_utf8() != trimmed.len() {
                    return None;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    Some(trimmed[1..trimmed.len() - 1].trim())
}

fn convert_clash_geoip_condition(raw_value: &str) -> Option<ConvertedClashCondition> {
    let lower = raw_value.trim().to_ascii_lowercase();
    match lower.as_str() {
        "private" | "lan" => Some(ConvertedClashCondition::Complex(json!({
            "type": "rule_set",
            "tag": crate::services::builtin_rules::SUBSCRIPTION_TAG_PRIVATE_IP,
        }))),
        "cn" => Some(ConvertedClashCondition::Complex(json!({
            "type": "rule_set",
            "tag": crate::services::builtin_rules::SUBSCRIPTION_TAG_CN_IP,
        }))),
        "cloudflare" => Some(ConvertedClashCondition::Ip(
            CLOUDFLARE_CIDRS.iter().map(|s| (*s).to_string()).collect(),
        )),
        "telegram" => Some(ConvertedClashCondition::Ip(
            TELEGRAM_CIDRS.iter().map(|s| (*s).to_string()).collect(),
        )),
        _ if lower.len() == 2 && lower.bytes().all(|b| b.is_ascii_alphabetic()) => {
            Some(ConvertedClashCondition::GeoIp(lower.to_ascii_uppercase()))
        }
        _ => None,
    }
}

fn convert_clash_geosite_condition(
    raw_value: &str,
    synthesized_geo_providers: &mut std::collections::BTreeMap<String, ClashRuleProvider>,
) -> Option<ConvertedClashCondition> {
    let lower = raw_value.trim().to_ascii_lowercase();
    match lower.as_str() {
        "private" => Some(ConvertedClashCondition::DomainSuffix(
            GEOSITE_PRIVATE_DOMAINS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        )),
        "cn" => Some(ConvertedClashCondition::Complex(json!({
            "type": "rule_set",
            "tag": crate::services::builtin_rules::SUBSCRIPTION_TAG_CN_DOMAIN,
        }))),
        "gfw" | "geolocation-!cn" => Some(ConvertedClashCondition::Complex(json!({
            "type": "rule_set",
            "tag": crate::services::builtin_rules::SUBSCRIPTION_TAG_GFW_DOMAIN,
        }))),
        _ if is_valid_geosite_slug(&lower) => {
            let tag = format!("znet-geosite-{lower}");
            synthesized_geo_providers
                .entry(tag.clone())
                .or_insert_with(|| ClashRuleProvider {
                    tag: tag.clone(),
                    url: format!(
                        "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/{lower}.yaml"
                    ),
                    format: "clash-domain-yaml".to_string(),
                    update_interval_secs: Some(86_400),
                });
            Some(ConvertedClashCondition::Complex(
                json!({ "type": "rule_set", "tag": tag }),
            ))
        }
        _ => None,
    }
}

fn is_valid_geosite_slug(slug: &str) -> bool {
    if slug.is_empty()
        || slug.len() > 64
        || slug.contains("..")
        || slug.starts_with('@')
        || slug.ends_with('@')
    {
        return false;
    }
    let at_count = slug.bytes().filter(|b| *b == b'@').count();
    if at_count > 1 {
        return false;
    }
    slug.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'!' | b'@'))
}

fn is_valid_clash_cidr(raw: &str) -> bool {
    let Some((addr_str, prefix_str)) = raw.split_once('/') else {
        return false;
    };
    let Ok(addr) = addr_str.trim().parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix_str.trim().parse::<u8>() else {
        return false;
    };
    match addr {
        std::net::IpAddr::V4(_) => prefix <= 32,
        std::net::IpAddr::V6(_) => prefix <= 128,
    }
}

fn parse_clash_port_spec(raw: &str) -> Option<Vec<Value>> {
    let mut values = Vec::new();
    for segment in raw.split('/') {
        let item = segment.trim();
        if item.is_empty() {
            return None;
        }
        if let Some((start_str, end_str)) = item.split_once('-') {
            if end_str.contains('-') {
                return None;
            }
            let start = start_str.trim().parse::<u16>().ok()?;
            let end = end_str.trim().parse::<u16>().ok()?;
            if start == 0 || end == 0 || start > end {
                return None;
            }
            if start == end {
                values.push(json!(start));
            } else {
                values.push(Value::String(format!("{start}-{end}")));
            }
        } else {
            let port = item.parse::<u16>().ok()?;
            if port == 0 {
                return None;
            }
            values.push(json!(port));
        }
    }
    if values.is_empty() {
        None
    } else {
        Some(values)
    }
}

fn collect_condition_rule_set_tags(value: &Value, tags: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            if object.get("type").and_then(Value::as_str) == Some("rule_set") {
                if let Some(tag) = object.get("tag").and_then(Value::as_str) {
                    tags.insert(tag.to_string());
                }
            }
            for child in object.values() {
                collect_condition_rule_set_tags(child, tags);
            }
        }
        Value::Array(values) => {
            for child in values {
                collect_condition_rule_set_tags(child, tags);
            }
        }
        _ => {}
    }
}

fn collect_referenced_builtin_rule_set_tags(content: &Value) -> std::collections::BTreeSet<String> {
    let mut all = std::collections::BTreeSet::new();
    if let Some(rules) = content.pointer("/route/rules").and_then(Value::as_array) {
        for rule in rules {
            if let Some(condition) = rule.get("condition") {
                collect_condition_rule_set_tags(condition, &mut all);
            }
        }
    }
    if let Some(bypass) = content.pointer("/route/bypass").and_then(Value::as_array) {
        for condition in bypass {
            collect_condition_rule_set_tags(condition, &mut all);
        }
    }
    all.into_iter()
        .filter(|tag| {
            crate::services::builtin_rules::builtin_id_for_subscription_tag(tag).is_some()
        })
        .collect()
}

fn push_escaped_regex_literal(domain: &str, escaped: &mut String) {
    for character in domain.chars() {
        if matches!(
            character,
            '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '\\'
        ) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
}

fn exact_domain_regex(domain: &str) -> String {
    let mut escaped = String::with_capacity(domain.len() + 8);
    escaped.push_str("(?i)^");
    push_escaped_regex_literal(domain, &mut escaped);
    escaped.push('$');
    escaped
}

fn build_exact_domain_regex_chunks(domains: &[String]) -> Vec<String> {
    if domains.len() <= 1 {
        return domains.iter().map(|d| exact_domain_regex(d)).collect();
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_count = 0usize;
    for domain in domains {
        let mut lit = String::with_capacity(domain.len() + 4);
        push_escaped_regex_literal(domain, &mut lit);
        let projected_len = if current_count == 0 {
            "(?i)^(?:".len() + lit.len() + ")$".len()
        } else {
            current.len() + 1 + lit.len() + ")$".len()
        };
        if current_count > 0
            && (current_count >= MAX_EXACT_DOMAIN_REGEX_CHUNK_ITEMS
                || projected_len > MAX_EXACT_DOMAIN_REGEX_CHUNK_BYTES)
        {
            current.push_str(")$");
            chunks.push(std::mem::take(&mut current));
            current_count = 0;
        }
        if current_count == 0 {
            current.push_str("(?i)^(?:");
            current.push_str(&lit);
        } else {
            current.push('|');
            current.push_str(&lit);
        }
        current_count += 1;
    }
    if current_count == 1 {
        // Unwrap single trailing chunk to match `exact_domain_regex` canonical form.
        let inner = current.trim_start_matches("(?i)^(?:");
        chunks.push(format!("(?i)^{inner}$"));
    } else if current_count > 1 {
        current.push_str(")$");
        chunks.push(current);
    }
    chunks
}

fn clash_match_outbound(
    rule: &Value,
    known_tags: &std::collections::BTreeSet<String>,
) -> Option<String> {
    let parts = split_clash_rule_parts(rule.as_str()?)?;
    if parts.len() == 2 && parts[0].eq_ignore_ascii_case("MATCH") {
        return normalize_outbound_ref(parts[1], known_tags);
    }
    None
}

fn normalize_outbound_ref(
    tag: &str,
    known_tags: &std::collections::BTreeSet<String>,
) -> Option<String> {
    normalize_outbound_ref_with_skipped(tag, known_tags, &std::collections::BTreeSet::new())
}

fn normalize_outbound_ref_with_skipped(
    tag: &str,
    known_tags: &std::collections::BTreeSet<String>,
    skipped_outbound_tags: &std::collections::BTreeSet<String>,
) -> Option<String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() || skipped_outbound_tags.contains(trimmed) {
        return None;
    }
    if known_tags.contains(trimmed) {
        return Some(trimmed.to_string());
    }
    if skipped_outbound_tags
        .iter()
        .any(|skipped| skipped.eq_ignore_ascii_case(trimmed))
        || known_tags.iter().any(|known| {
            known != "direct" && known != "block" && known.eq_ignore_ascii_case(trimmed)
        })
    {
        return None;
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

/// Read an optional string filter field (`filter` / `exclude-filter`), distinguishing
/// missing or `null` values (treated as unset) from explicit non-string YAML values
/// (Sequence/Mapping/Number/Bool), which fail closed instead of silently relaxing the filter.
fn optional_string_filter_field(
    map: &Map<String, Value>,
    scope: &str,
    owner: &str,
    keys: &[&str],
) -> AppResult<Option<String>> {
    let mut selected: Option<String> = None;
    for &key in keys {
        let Some(value) = map.get(key) else {
            continue;
        };
        match value {
            Value::Null => {}
            Value::String(raw) => {
                let trimmed = raw.trim();
                if !trimmed.is_empty() && selected.is_none() {
                    selected = Some(trimmed.to_string());
                }
            }
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "{scope} '{owner}' 的 {key} 字段必须为字符串（不支持数组、对象、数字或布尔值），已拒绝此次订阅更新"
                )));
            }
        }
    }
    Ok(selected)
}

// Per-protocol outbound construction lives in the `build_*` functions above.
// Zero's strict serde needs an explicit field set per protocol, so a generic
// key map is not enough — each protocol builds its own object.

const BASE64_BUDGET_EXCEEDED_MESSAGE: &str = "base64 payload exceeds maximum allowed size (8 MiB)";

pub(crate) fn is_base64_budget_exceeded_error(error: &AppError) -> bool {
    error.code == "invalid_argument"
        && error
            .message
            .contains("exceeds maximum allowed size (8 MiB)")
}

fn is_base64_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'-' | b'_' | b'=')
}

fn decode_base64(content: &str) -> AppResult<Vec<u8>> {
    const MAX_DECODED_BYTES: usize = znet_client_capabilities::network::MAX_BODY_BYTES;

    let mut non_ws_len: usize = 0;
    let mut trailing_pad_len: usize = 0;
    for byte in content.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if !is_base64_byte(byte) {
            return Err(AppError::invalid_argument(
                "subscription response must be base64 encoded: invalid character",
            ));
        }
        if byte == b'=' {
            trailing_pad_len += 1;
        } else {
            trailing_pad_len = 0;
        }
        non_ws_len += 1;
    }

    if non_ws_len == 0 {
        return Err(AppError::invalid_argument(
            "subscription response must not be empty",
        ));
    }

    let unpadded_len = non_ws_len.saturating_sub(trailing_pad_len);
    if unpadded_len == 0 || unpadded_len % 4 == 1 {
        return Err(AppError::invalid_argument(
            "subscription response must be base64 encoded: invalid length",
        ));
    }
    let estimated_decoded_bytes = (unpadded_len / 4) * 3
        + match unpadded_len % 4 {
            2 => 1,
            3 => 2,
            _ => 0,
        };
    if estimated_decoded_bytes > MAX_DECODED_BYTES {
        return Err(AppError::invalid_argument(BASE64_BUDGET_EXCEEDED_MESSAGE));
    }

    let compact = content.split_whitespace().collect::<String>();
    let padded = pad_base64(&compact);
    let decoded = general_purpose::STANDARD
        .decode(&padded)
        .or_else(|_| general_purpose::URL_SAFE.decode(&padded))
        .map_err(|error| AppError {
            code: "invalid_argument",
            message: format!("subscription response must be base64 encoded: {error}"),
            details: None,
        })?;
    if decoded.len() > MAX_DECODED_BYTES {
        return Err(AppError::invalid_argument(
            "decoded base64 payload exceeds maximum allowed size (8 MiB)",
        ));
    }
    Ok(decoded)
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
    if parsed.format.contains("clash")
        || parsed.format.contains("uri")
        || parsed.format.contains("sing-box")
        || parsed.format.contains("surge")
    {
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
        preserve_rules: subscription.preserve_rules,
        prefer_profile_dns: subscription.prefer_profile_dns,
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
    if source.fetch_site_icon == Some(false) {
        source.site_icon_data_url = None;
    } else if let Some(icon) = metadata.site_icon_data_url.as_ref() {
        source.site_icon_data_url = Some(icon.clone());
    }
    if let Some(resolved_ua) = metadata.last_resolved_user_agent.as_ref() {
        source.last_resolved_user_agent = Some(resolved_ua.clone());
    }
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

    let batch =
        std::sync::Arc::new(znet_client_capabilities::network::ConditionalGetBatch::default());
    for attempt in due {
        let attempt_label = match &attempt.kind {
            AutoSyncAttemptKind::Initial => "scheduled attempt".to_string(),
            AutoSyncAttemptKind::Retry { number } => {
                format!("retry {number}/{AUTO_SYNC_MAX_RETRIES}")
            }
        };
        match sync_by_id(app, state.inner(), &attempt.id, true, Some(batch.clone())).await {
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
                && scheduled(profile)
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
    fn subscription_sync_replaces_config_content_but_keeps_its_creation_time() {
        let mut existing = proxy_profile("cfg-synced", true);
        existing.created_at_unix_ms = 1_600_000_000_000;
        existing.updated_at_unix_ms = 1_600_000_000_000;
        let state = AppState::with_domain_data(
            Default::default(),
            vec![existing.clone()],
            vec![],
            vec![],
            vec![],
        );
        let subscription = subscription_with_target("sub-synced", Some("cfg-synced"));

        let first = prepare_synced_proxy_config_upsert(
            &state,
            &subscription,
            "cfg-synced",
            ParsedSubscriptionConfig {
                content: json!({ "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }] }),
                format: "zero".into(),
                rule_providers: vec![],
                proxy_providers: vec![],
                pending_clash_root: None,
            },
        )
        .unwrap();
        let (profiles, synced) = proxy_config::build_upsert_profiles(&[existing], first).unwrap();
        assert_eq!(synced.created_at_unix_ms, 1_600_000_000_000);
        assert!(synced.updated_at_unix_ms > 1_600_000_000_000);

        // The next sync again replaces the whole record: creation time is stable.
        std::thread::sleep(std::time::Duration::from_millis(3));
        let second = prepare_synced_proxy_config_upsert(
            &state,
            &subscription,
            "cfg-synced",
            ParsedSubscriptionConfig {
                content: json!({
                    "outbounds": [
                        { "tag": "proxy", "protocol": { "type": "direct" } },
                        { "tag": "direct", "protocol": { "type": "direct" } }
                    ]
                }),
                format: "zero".into(),
                rule_providers: vec![],
                proxy_providers: vec![],
                pending_clash_root: None,
            },
        )
        .unwrap();
        let (_, resynced) = proxy_config::build_upsert_profiles(&profiles, second).unwrap();
        assert_ne!(resynced.content, synced.content);
        assert_eq!(resynced.created_at_unix_ms, 1_600_000_000_000);
        assert!(resynced.updated_at_unix_ms > synced.updated_at_unix_ms);
    }

    fn proxy_profile(
        id: &str,
        active: bool,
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
            preserve_rules: None,
            prefer_profile_dns: None,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    fn subscription_with_target(id: &str, target: Option<&str>) -> SubscriptionProfile {
        SubscriptionProfile {
            node_filter: None,
            website_url: None,
            decrypt_password: None,
            has_decrypt_password: false,
            reload_after_update: None,
            probe_after_update: None,
            send_device_id: None,
            preserve_rules: None,
            prefer_profile_dns: None,
            fetch_site_icon: None,
            site_icon_data_url: None,
            id: id.into(),
            name: id.into(),
            url: format!("https://example.com/{id}"),
            enabled: true,
            kernel: "zero".into(),
            format: "zero".into(),
            target_proxy_config_id: target.map(str::to_string),
            policy_selections: Default::default(),
            update_interval_secs: None,
            user_agent: None,
            last_resolved_user_agent: None,
            use_proxy: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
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
            &std::collections::BTreeSet::new(),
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
            "IP-ASN,13335,REJECT",
            "DOMAIN,example,Missing",
            "IP-CIDR,10.0.0.0/8,DIRECT,unknown-option",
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
            &std::collections::BTreeSet::new(),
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
            &std::collections::BTreeSet::new(),
        )
        .unwrap_err();

        assert_eq!(error.code, "rule_set_dependency_unavailable");
        assert_eq!(content["route"]["rules"].as_array().unwrap().len(), 3);
        assert_eq!(content["route"]["rules"][0]["action"]["type"], "reject");
    }

    #[test]
    fn omitted_all_unsupported_rule_provider_prunes_references_while_real_failure_still_blocks() {
        let mut content = json!({
            "route": {
                "rule_sets": [
                    {
                        "tag": "loyalsoldier_apps",
                        "type": "url",
                        "format": "zrs",
                        "url": "https://example.invalid/applications.txt"
                    },
                    {
                        "tag": "loyalsoldier_direct",
                        "type": "url",
                        "format": "zrs",
                        "url": "https://example.invalid/direct.txt"
                    }
                ],
                "rules": [
                    {
                        "condition": { "type": "rule_set", "tag": "loyalsoldier_apps" },
                        "action": { "type": "direct" }
                    },
                    {
                        "condition": {
                            "type": "or",
                            "items": [
                                { "type": "rule_set", "tag": "loyalsoldier_apps" },
                                { "type": "rule_set", "tag": "loyalsoldier_direct" }
                            ]
                        },
                        "action": { "type": "direct" }
                    },
                    {
                        "condition": { "type": "rule_set", "tag": "loyalsoldier_direct" },
                        "action": { "type": "direct" }
                    }
                ]
            }
        });

        let managed_tags = std::collections::BTreeSet::from([
            "loyalsoldier_apps".to_string(),
            "loyalsoldier_direct".to_string(),
        ]);
        let omitted_tags = std::collections::BTreeSet::from(["loyalsoldier_apps".to_string()]);
        inject_synced_rule_sets(
            &mut content,
            &managed_tags,
            vec![rule_set::ManagedRuleSetArtifact {
                tag: "loyalsoldier_direct".to_string(),
                path: "rule-artifacts/sub/loyalsoldier_direct.zrs".to_string(),
            }],
            &omitted_tags,
        )
        .unwrap();

        let defs = content["route"]["rule_sets"].as_array().unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0]["tag"], "loyalsoldier_direct");

        let rules = content["route"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(
            rules[0]["condition"],
            json!({ "type": "rule_set", "tag": "loyalsoldier_direct" })
        );
        assert_eq!(
            rules[1]["condition"],
            json!({ "type": "rule_set", "tag": "loyalsoldier_direct" })
        );

        // Contrast: if another referenced rule-provider genuinely failed (not in omitted_tags),
        // route_integrity::validate MUST still reject with rule_set_dependency_unavailable.
        let mut with_real_failure = json!({
            "route": {
                "rule_sets": [
                    { "tag": "loyalsoldier_apps", "type": "url", "format": "zrs", "url": "https://example.invalid/apps.txt" },
                    { "tag": "broken_empty", "type": "url", "format": "zrs", "url": "https://example.invalid/empty.txt" }
                ],
                "rules": [
                    { "condition": { "type": "rule_set", "tag": "loyalsoldier_apps" }, "action": { "type": "direct" } },
                    { "condition": { "type": "rule_set", "tag": "broken_empty" }, "action": { "type": "reject" } }
                ]
            }
        });
        let err = inject_synced_rule_sets(
            &mut with_real_failure,
            &std::collections::BTreeSet::from([
                "loyalsoldier_apps".to_string(),
                "broken_empty".to_string(),
            ]),
            vec![],
            &omitted_tags,
        )
        .unwrap_err();
        assert_eq!(err.code, "rule_set_dependency_unavailable");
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
            node_filter: None,
            website_url: None,
            decrypt_password: None,
            has_decrypt_password: false,
            reload_after_update: None,
            probe_after_update: None,
            send_device_id: None,
            preserve_rules: None,
            prefer_profile_dns: None,
            fetch_site_icon: None,
            site_icon_data_url: None,
            id: "subscription-1".to_string(),
            name: "Converted Clash".to_string(),
            url: "https://example.com/subscription".to_string(),
            enabled: true,
            kernel: "zero".to_string(),
            format: "clash-yaml".to_string(),
            target_proxy_config_id: None,
            policy_selections: Default::default(),
            update_interval_secs: None,
            user_agent: None,
            last_resolved_user_agent: None,
            use_proxy: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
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
                node_filter: None,
                website_url: None,
                decrypt_password: None,
                has_decrypt_password: false,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
                site_icon_data_url: None,
                id: id.to_string(),
                name: id.to_string(),
                url: "https://example.com/sub".to_string(),
                enabled,
                kernel: "zero".to_string(),
                format: "auto".to_string(),
                target_proxy_config_id: None,
                policy_selections: Default::default(),
                update_interval_secs: interval,
                user_agent: None,
                last_resolved_user_agent: None,
                use_proxy: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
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
            let mut invalid = mk("invalid", true, Some(3600), Some(one_hour_ago));
            invalid.url = "example.identifier".into();
            subs.push(invalid);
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
                node_filter: None,
                website_url: None,
                decrypt_password: None,
                has_decrypt_password: false,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
                site_icon_data_url: None,
                id: "bounded".to_string(),
                name: "Bounded".to_string(),
                url: "https://example.com/sub".to_string(),
                enabled: true,
                kernel: "zero".to_string(),
                format: "auto".to_string(),
                target_proxy_config_id: None,
                policy_selections: Default::default(),
                update_interval_secs: Some(interval_secs),
                user_agent: None,
                last_resolved_user_agent: None,
                use_proxy: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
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
                node_filter: None,
                website_url: None,
                decrypt_password: None,
                has_decrypt_password: false,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
                site_icon_data_url: None,
                id: "manual-success".to_string(),
                name: "Manual success".to_string(),
                url: "https://example.com/sub".to_string(),
                enabled: true,
                kernel: "zero".to_string(),
                format: "auto".to_string(),
                target_proxy_config_id: None,
                policy_selections: Default::default(),
                update_interval_secs: Some(60),
                user_agent: None,
                last_resolved_user_agent: None,
                use_proxy: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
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

    #[test]
    fn legacy_subscription_json_without_use_proxy_deserializes_to_none() {
        let legacy_json = json!({
            "id": "sub-legacy",
            "name": "Legacy Sub",
            "url": "https://example.com/sub",
            "enabled": true,
            "kernel": "zero",
            "format": "auto",
            "targetProxyConfigId": null,
            "updatedAtUnixMs": 1_700_000_000_000_u64,
            "lastSyncAtUnixMs": null,
            "lastError": null
        });
        let profile: SubscriptionProfile = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(profile.use_proxy, None);
        let serialized = serde_json::to_value(&profile).unwrap();
        assert!(
            serialized.get("useProxy").is_none(),
            "None use_proxy should be omitted when serializing"
        );

        let with_true: SubscriptionProfile = serde_json::from_value(json!({
            "id": "sub-proxy",
            "name": "Proxy Sub",
            "url": "https://example.com/sub",
            "enabled": true,
            "kernel": "zero",
            "format": "auto",
            "targetProxyConfigId": null,
            "useProxy": true,
            "updatedAtUnixMs": 1_700_000_000_000_u64,
            "lastSyncAtUnixMs": null,
            "lastError": null
        }))
        .unwrap();
        assert_eq!(with_true.use_proxy, Some(true));
        assert_eq!(serde_json::to_value(&with_true).unwrap()["useProxy"], true);

        let upsert: SubscriptionUpsert = serde_json::from_value(json!({
            "name": "Upsert Sub",
            "url": "https://example.com/sub",
            "useProxy": false
        }))
        .unwrap();
        assert_eq!(upsert.use_proxy, Some(false));

        let legacy_upsert: SubscriptionUpsert = serde_json::from_value(json!({
            "name": "Legacy Upsert",
            "url": "https://example.com/sub"
        }))
        .unwrap();
        assert_eq!(legacy_upsert.use_proxy, None);
    }

    #[test]
    fn resolve_subscription_fetch_route_enforces_system_direct_proxy_and_honest_error() {
        use crate::configuration::preferences::{http_endpoint, LocalHttpProxyEndpoint};
        use crate::models::app_config::AppConfig;
        use crate::runtime_host::OwnedManagedHttpProxy;
        use crate::state::app_state::AppState;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        };
        use znet_client_capabilities::network::{HopRoute, Route};

        let https_url = "https://sub.example.com/feed";
        let http_url = "http://sub.example.com/feed";
        let empty_state = AppState::new(AppConfig::default());
        let no_env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> = Arc::new(|_| None);
        let no_system_proxy: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> = Arc::new(|_| None);
        let no_managed: Arc<dyn Fn() -> Option<OwnedManagedHttpProxy> + Send + Sync> =
            Arc::new(|| None);

        // Legacy unspecified (None) -> Route::System
        assert!(matches!(
            build_subscription_route_resolver(&empty_state, None)(https_url).unwrap(),
            HopRoute::Static(Route::System)
        ));

        // Explicit direct (Some(false)) -> Route::Direct
        assert!(matches!(
            build_subscription_route_resolver(&empty_state, Some(false))(https_url).unwrap(),
            HopRoute::Static(Route::Direct)
        ));

        // P1-2: A bare unowned TcpListener on the active profile's configured port MUST NOT be
        // accepted when owned_managed_http_proxy() is None!
        let unowned_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = unowned_listener.local_addr().unwrap().port();
        let mut active_cfg = AppConfig::default();
        active_cfg.local_proxy.host = "127.0.0.1".to_string();
        active_cfg.local_proxy.port = port;
        active_cfg.overrides.listener = true;
        let active_profile = ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            id: "cfg-active".into(),
            name: "Active".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": port },
                    "protocol": { "type": "mixed" }
                }]
            })),
            active: true,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let active_state = AppState::with_domain_data(
            active_cfg,
            vec![active_profile],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let owned_from_state = {
            let state = active_state.clone();
            Arc::new(move || state.owned_managed_http_proxy())
        };
        let unowned_err = build_subscription_route_resolver_with_probes(
            Some(true),
            owned_from_state,
            no_system_proxy.clone(),
            no_env.clone(),
        )(https_url)
        .err()
        .expect("unowned listener must be rejected");
        assert_eq!(unowned_err.code, "invalid_argument");
        assert_eq!(unowned_err.message, NO_PROXY_AVAILABLE_ERROR);

        // P1-2: Confirmed managed proxy ownership (pid, generation, endpoint, proxy_alive) succeeds while live
        // AND invalidates immediately if process exits, restarts, or changes generation!
        let managed_alive = Arc::new(AtomicBool::new(true));
        let managed_gate = crate::runtime_host::DialGate::new_open();
        let managed_slot = Arc::new(Mutex::new(Some(OwnedManagedHttpProxy {
            pid: 4242,
            generation: 7,
            endpoint: LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".to_string(),
                port,
            },
            proxy_alive: managed_alive.clone(),
            dial_gate: managed_gate.clone(),
        })));
        let managed_probe = {
            let slot = managed_slot.clone();
            Arc::new(move || slot.lock().unwrap().clone())
        };
        let managed_resolver = build_subscription_route_resolver_with_probes(
            Some(true),
            managed_probe,
            no_system_proxy.clone(),
            no_env.clone(),
        );
        match managed_resolver(https_url).unwrap() {
            HopRoute::GuardedProxy {
                host,
                port: resolved_port,
                acquire_dial_lease,
                verify_after_transfer,
            } => {
                assert_eq!(host, "127.0.0.1");
                assert_eq!(resolved_port, port);
                assert!(acquire_dial_lease().is_ok());
                assert!(verify_after_transfer().is_ok());
            }
            HopRoute::Static(other) => {
                panic!("managed proxy must return GuardedProxy, got Static({other:?})")
            }
        }

        // Simulated restart with new generation invalidates subsequent hops immediately
        *managed_slot.lock().unwrap() = Some(OwnedManagedHttpProxy {
            pid: 4242,
            generation: 8,
            endpoint: LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".to_string(),
                port,
            },
            proxy_alive: Arc::new(AtomicBool::new(true)),
            dial_gate: crate::runtime_host::DialGate::new_open(),
        });
        let gen_err = managed_resolver(https_url).unwrap_err();
        assert_eq!(gen_err.code, MANAGED_PROXY_LOST_CODE);
        assert_eq!(gen_err.message, MANAGED_PROXY_LOST_ERROR);

        // Simulated process exit invalidates subsequent hops immediately
        managed_alive.store(false, Ordering::SeqCst);
        *managed_slot.lock().unwrap() = None;
        let exit_err = managed_resolver(https_url).unwrap_err();
        assert_eq!(exit_err.code, MANAGED_PROXY_LOST_CODE);
        assert_eq!(exit_err.message, MANAGED_PROXY_LOST_ERROR);
        drop(unowned_listener);

        // P2-2: Pure socks5-only managed inbound MUST NOT be treated as http://
        let socks_only_profile = ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            id: "cfg-socks".into(),
            name: "Socks Only".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({
                "inbounds": [{
                    "tag": "socks-in",
                    "listen": { "address": "127.0.0.1", "port": 1080 },
                    "protocol": { "type": "socks5" }
                }]
            })),
            active: true,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let mut socks_cfg = AppConfig::default();
        socks_cfg.overrides.listener = false;
        let socks_only_state = AppState::with_domain_data(
            socks_cfg,
            vec![socks_only_profile],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let socks_endpoint = http_endpoint(&socks_only_state).unwrap();
        assert_eq!(socks_endpoint, LocalHttpProxyEndpoint::Socks5Only);
        let socks_alive = Arc::new(AtomicBool::new(true));
        let socks_gate = crate::runtime_host::DialGate::new_open();
        let socks_managed = Arc::new(move || {
            Some(OwnedManagedHttpProxy {
                pid: 4243,
                generation: 1,
                endpoint: socks_endpoint.clone(),
                proxy_alive: socks_alive.clone(),
                dial_gate: socks_gate.clone(),
            })
        });
        let socks_err = build_subscription_route_resolver_with_probes(
            Some(true),
            socks_managed,
            no_system_proxy.clone(),
            no_env.clone(),
        )(https_url)
        .err()
        .expect("socks5-only inbound must be rejected");
        assert_eq!(socks_err.code, "invalid_argument");
        assert_eq!(socks_err.message, SOCKS5_ONLY_LOCAL_PROXY_ERROR);

        // P2-2: When socks5 inbound precedes an http/mixed inbound, preferences::http_endpoint picks http/mixed
        let mixed_second_profile = ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            id: "cfg-socks-and-http".into(),
            name: "Socks And Http".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({
                "inbounds": [
                    {
                        "tag": "socks-in",
                        "listen": { "address": "127.0.0.1", "port": 1080 },
                        "protocol": { "type": "socks5" }
                    },
                    {
                        "tag": "http-in",
                        "listen": { "address": "127.0.0.1", "port": 7891 },
                        "protocol": { "type": "http" }
                    }
                ]
            })),
            active: true,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let mut mixed_second_cfg = AppConfig::default();
        mixed_second_cfg.overrides.listener = false;
        let mixed_second_state = AppState::with_domain_data(
            mixed_second_cfg,
            vec![mixed_second_profile],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let mixed_second_endpoint = http_endpoint(&mixed_second_state).unwrap();
        assert_eq!(
            mixed_second_endpoint,
            LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".to_string(),
                port: 7891,
            }
        );

        // P1-1: Desktop system proxy returns explicit Route::Proxy(...), NEVER Route::System!
        assert!(matches!(
            build_subscription_route_resolver_with_probes(
                Some(true),
                no_managed.clone(),
                Arc::new(move |url| {
                    assert_eq!(url, https_url);
                    Some("http://127.0.0.1:7897".to_string())
                }),
                no_env.clone(),
            )(https_url)
            .unwrap(),
            HopRoute::Static(Route::Proxy(ref proxy)) if proxy == "http://127.0.0.1:7897"
        ));

        // P1-1: NO_PROXY prevents system proxy fallback from matching excluded hosts!
        let no_proxy_for_example: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> =
            Arc::new(|key: &str| match key {
                "NO_PROXY" => Some(".example.com".to_string()),
                _ => None,
            });
        assert_eq!(
            build_subscription_route_resolver_with_probes(
                Some(true),
                no_managed.clone(),
                Arc::new(|_| Some("http://127.0.0.1:7897".to_string())),
                no_proxy_for_example,
            )(https_url)
            .err()
            .expect("NO_PROXY must block system proxy fallback")
            .message,
            NO_PROXY_AVAILABLE_ERROR
        );

        // P1-1: Scheme mismatch (HTTP_PROXY only for https:// target) MUST be rejected!
        let http_only_env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> =
            Arc::new(|key: &str| match key {
                "HTTP_PROXY" => Some("http://127.0.0.1:8080".to_string()),
                _ => None,
            });
        let http_only_resolver = build_subscription_route_resolver_with_probes(
            Some(true),
            no_managed.clone(),
            no_system_proxy.clone(),
            http_only_env,
        );
        assert_eq!(
            http_only_resolver(https_url)
                .err()
                .expect("HTTP_PROXY must not satisfy https://")
                .message,
            NO_PROXY_AVAILABLE_ERROR
        );
        assert!(matches!(
            http_only_resolver(http_url).unwrap(),
            HopRoute::Static(Route::Proxy(ref proxy)) if proxy == "http://127.0.0.1:8080"
        ));

        // P1-1: NO_PROXY match MUST reject env proxy instead of falling back to direct/System!
        let no_proxy_env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> =
            Arc::new(|key: &str| match key {
                "HTTPS_PROXY" => Some("http://127.0.0.1:8443".to_string()),
                "NO_PROXY" => Some("localhost,.example.com".to_string()),
                _ => None,
            });
        let no_proxy_resolver = build_subscription_route_resolver_with_probes(
            Some(true),
            no_managed.clone(),
            no_system_proxy.clone(),
            no_proxy_env,
        );
        assert_eq!(
            no_proxy_resolver(https_url)
                .err()
                .expect("NO_PROXY must block env proxy")
                .message,
            NO_PROXY_AVAILABLE_ERROR
        );
        assert!(matches!(
            no_proxy_resolver("https://sub.other.org/feed").unwrap(),
            HopRoute::Static(Route::Proxy(ref proxy)) if proxy == "http://127.0.0.1:8443"
        ));

        // P1-1: Unsupported socks5:// env proxy is rejected
        let socks_env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> =
            Arc::new(|key: &str| match key {
                "ALL_PROXY" => Some("socks5://127.0.0.1:1080".to_string()),
                _ => None,
            });
        assert_eq!(
            build_subscription_route_resolver_with_probes(
                Some(true),
                no_managed,
                no_system_proxy,
                socks_env,
            )(https_url)
            .err()
            .expect("socks5:// env proxy must be rejected")
            .message,
            NO_PROXY_AVAILABLE_ERROR
        );
    }

    #[test]
    fn cross_host_redirect_to_no_proxy_aborts_before_connecting() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;

        // Excluded target listener MUST receive 0 connections after hop 1 redirects to it.
        let excluded_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        excluded_listener.set_nonblocking(true).unwrap();
        let excluded_addr = excluded_listener.local_addr().unwrap();
        let excluded_target_url = format!("http://{excluded_addr}/b");
        let redirect_location = excluded_target_url.clone();

        // Mock HTTP proxy serves hop 1 with 302 -> excluded target, and MUST NOT receive hop 2.
        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_url = format!("http://{}", proxy_listener.local_addr().unwrap());
        let proxy_listener_for_assert = proxy_listener.try_clone().unwrap();
        let proxy_server = std::thread::spawn(move || {
            let (mut stream, _) = proxy_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(
                req.starts_with("GET http://sub.example/a "),
                "hop 1 must go through explicit proxy, got: {req}"
            );
            let response = format!(
                "HTTP/1.1 302 Found\r\nLocation: {redirect_location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(response.as_bytes()).unwrap();
        });

        let env_proxy = proxy_url.clone();
        let no_proxy_entry = format!("excluded.local,{excluded_addr}");
        let resolver = build_subscription_route_resolver_with_probes(
            Some(true),
            Arc::new(|| None),
            Arc::new(|_| None),
            Arc::new(move |key: &str| match key {
                "HTTP_PROXY" => Some(env_proxy.clone()),
                "NO_PROXY" => Some(no_proxy_entry.clone()),
                _ => None,
            }),
        );

        let manager = znet_client_core::capability::Manager::default();
        let err = fetch_subscription_conditional_blocking_with_route(
            &manager,
            "http://sub.example/a",
            "ZNet-RedirectTest/1",
            &Default::default(),
            &resolver,
            None,
        )
        .unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert_eq!(err.message, NO_PROXY_AVAILABLE_ERROR);

        proxy_server.join().unwrap();
        proxy_listener_for_assert.set_nonblocking(true).unwrap();
        assert!(
            matches!(excluded_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "excluded redirect target must receive 0 connections"
        );
        assert!(
            matches!(proxy_listener_for_assert.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "proxy must receive 0 connections for NO_PROXY-excluded hop 2"
        );
    }

    #[test]
    fn managed_runtime_exit_between_redirect_hops_aborts_with_managed_proxy_lost() {
        use crate::configuration::preferences::LocalHttpProxyEndpoint;
        use crate::runtime_host::OwnedManagedHttpProxy;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        };

        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_port = proxy_listener.local_addr().unwrap().port();
        let proxy_listener_for_assert = proxy_listener.try_clone().unwrap();

        let proxy_alive = Arc::new(AtomicBool::new(true));
        let managed_slot = Arc::new(Mutex::new(Some(OwnedManagedHttpProxy {
            pid: 5150,
            generation: 3,
            endpoint: LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".to_string(),
                port: proxy_port,
            },
            proxy_alive: proxy_alive.clone(),
            dial_gate: crate::runtime_host::DialGate::new_open(),
        })));
        let managed_slot_for_server = managed_slot.clone();
        let proxy_alive_for_server = proxy_alive.clone();

        // Hop 1 succeeds via managed proxy and responds 302 -> other.example/b,
        // while simulating managed core exit BEFORE hop 2 can be sent.
        let proxy_server = std::thread::spawn(move || {
            let (mut stream, _) = proxy_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(
                req.starts_with("GET http://sub.example/a "),
                "hop 1 must go through managed proxy, got: {req}"
            );
            // Simulate managed runtime exiting between hop 1 and hop 2!
            proxy_alive_for_server.store(false, Ordering::SeqCst);
            *managed_slot_for_server.lock().unwrap() = None;
            let response = "HTTP/1.1 302 Found\r\nLocation: http://other.example/b\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream.write_all(response.as_bytes()).unwrap();
        });

        let resolver = build_subscription_route_resolver_with_probes(
            Some(true),
            Arc::new(move || managed_slot.lock().unwrap().clone()),
            Arc::new(|_| Some("http://127.0.0.1:9999".to_string())),
            Arc::new(|_| None),
        );

        let manager = znet_client_core::capability::Manager::default();
        let err = fetch_subscription_conditional_blocking_with_route(
            &manager,
            "http://sub.example/a",
            "ZNet-RedirectOwnerTest/1",
            &Default::default(),
            &resolver,
            None,
        )
        .unwrap_err();
        assert_eq!(err.code, MANAGED_PROXY_LOST_CODE);
        assert_eq!(err.message, MANAGED_PROXY_LOST_ERROR);

        proxy_server.join().unwrap();
        proxy_listener_for_assert.set_nonblocking(true).unwrap();
        assert!(
            matches!(proxy_listener_for_assert.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "old proxy listener must receive 0 connections for hop 2 after managed runtime exits"
        );
    }

    #[test]
    fn managed_proxy_toctou_invalidation_after_hop_resolve_makes_zero_connections() {
        use crate::configuration::preferences::LocalHttpProxyEndpoint;
        use crate::runtime_host::OwnedManagedHttpProxy;
        use std::net::TcpListener;
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };

        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        proxy_listener.set_nonblocking(true).unwrap();
        let proxy_port = proxy_listener.local_addr().unwrap().port();

        // Simulate the exact TOCTOU window:
        // 1. resolve_hop probes owned_managed_proxy() and sees proxy_alive == true.
        // 2. Right after resolve_hop builds HopRoute::GuardedProxy (and BEFORE .send() dials),
        //    stop_with_cleanup flips proxy_alive to false.
        // 3. GuardedProxyResolver::resolve runs inside .send(), sees proxy_alive == false,
        //    aborts before TcpStream::connect, and surfaces managed_proxy_lost with 0 TCP connections.
        let proxy_alive = Arc::new(AtomicBool::new(true));
        let dial_gate = crate::runtime_host::DialGate::new_open();
        let owned = OwnedManagedHttpProxy {
            pid: 6161,
            generation: 9,
            endpoint: LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".to_string(),
                port: proxy_port,
            },
            proxy_alive: proxy_alive.clone(),
            dial_gate: dial_gate.clone(),
        };
        let probe_calls = Arc::new(AtomicUsize::new(0));
        let inner_resolver = build_subscription_route_resolver_with_probes(
            Some(true),
            {
                let owned = owned.clone();
                let calls = probe_calls.clone();
                Arc::new(move || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    if owned.proxy_alive.load(Ordering::SeqCst) {
                        Some(owned.clone())
                    } else {
                        None
                    }
                })
            },
            Arc::new(|_| None),
            Arc::new(|_| None),
        );
        let toctou_resolver: RouteResolver = {
            let alive = proxy_alive.clone();
            let gate = dial_gate.clone();
            Arc::new(move |url| {
                let hop_route = inner_resolver(url)?;
                // Invalidate AFTER resolve_hop succeeds and BEFORE dial bridge connects!
                alive.store(false, Ordering::SeqCst);
                gate.close_and_drain();
                Ok(hop_route)
            })
        };

        let manager = znet_client_core::capability::Manager::default();
        let err = fetch_subscription_conditional_blocking_with_route(
            &manager,
            "http://sub.example/feed",
            "ZNet-ToctouTest/1",
            &Default::default(),
            &toctou_resolver,
            None,
        )
        .unwrap_err();
        assert_eq!(err.code, MANAGED_PROXY_LOST_CODE);
        assert_eq!(err.message, MANAGED_PROXY_LOST_ERROR);
        assert!(probe_calls.load(Ordering::SeqCst) >= 1);
        assert!(
            matches!(proxy_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "old managed proxy listener must receive 0 TCP connections when invalidated after resolve_hop"
        );
    }

    #[test]
    fn suspended_or_retired_managed_proxy_is_rejected_in_system_and_env_fallback() {
        use crate::models::app_config::AppConfig;
        use crate::state::app_state::AppState;
        use std::sync::Arc;
        use znet_client_capabilities::network::{HopRoute, Route};

        // Simulate a live desktop managed child whose HTTP proxy on 127.0.0.1:7890
        // is suspended during a live port switch to 17890.
        let state = AppState::new(AppConfig::default());
        #[cfg(unix)]
        {
            state.runtime_host().install_test_managed_http_proxy(
                "/tmp/znet-blocked-fallback.sock",
                "inst-fallback",
                "127.0.0.1",
                7890,
            );
            assert!(state
                .runtime_host()
                .pre_invalidate_managed_http_proxy_if_changing(
                    Some("/tmp/znet-blocked-fallback.sock"),
                    &json!({
                        "inbounds": [{
                            "tag": "mixed-in",
                            "listen": { "address": "127.0.0.1", "port": 17890 },
                            "protocol": { "type": "mixed" }
                        }]
                    }),
                ));
            assert!(state.owned_managed_http_proxy().is_none());
            assert!(state.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:7890"));
            assert!(state.is_suspended_or_retired_managed_proxy_url("http://localhost:7890"));
            assert!(state.is_suspended_or_retired_managed_proxy_url("http://[::1]:7890"));
            assert!(state.is_suspended_or_retired_managed_proxy_url("http://0.0.0.0:7890"));
            assert!(state.is_suspended_or_retired_managed_proxy_url("http://[::]:7890"));
            assert!(!state.is_suspended_or_retired_managed_proxy_url("http://10.0.0.5:3128"));
        }

        let is_blocked: Arc<dyn Fn(&str) -> bool + Send + Sync> = {
            let blocked_state = state.clone();
            Arc::new(move |url| {
                #[cfg(unix)]
                {
                    blocked_state.is_suspended_or_retired_managed_proxy_url(url)
                }
                #[cfg(not(unix))]
                {
                    let _ = &blocked_state;
                    url.contains(":7890")
                }
            })
        };

        // 1. Desktop system proxy still pointing to suspended 127.0.0.1:7890 MUST be rejected!
        let sys_ip_err = build_subscription_route_resolver_with_probes_and_blocked(
            Some(true),
            Arc::new(|| None),
            is_blocked.clone(),
            Arc::new(|_| Some("http://127.0.0.1:7890".to_string())),
            Arc::new(|_| None),
        )("https://sub.example/feed")
        .unwrap_err();
        assert_eq!(sys_ip_err.code, MANAGED_PROXY_LOST_CODE);
        assert_eq!(sys_ip_err.message, MANAGED_PROXY_LOST_ERROR);

        // 2. Desktop system proxy pointing to loopback alias localhost:7890 MUST ALSO be rejected!
        let sys_localhost_err = build_subscription_route_resolver_with_probes_and_blocked(
            Some(true),
            Arc::new(|| None),
            is_blocked.clone(),
            Arc::new(|_| Some("http://localhost:7890".to_string())),
            Arc::new(|_| None),
        )("https://sub.example/feed")
        .unwrap_err();
        assert_eq!(sys_localhost_err.code, MANAGED_PROXY_LOST_CODE);

        // 2b. Wildcard/unspecified local aliases 0.0.0.0:7890 and [::]:7890 MUST match symmetrically!
        for wildcard_proxy in ["http://0.0.0.0:7890", "http://[::]:7890"] {
            let wildcard_err = build_subscription_route_resolver_with_probes_and_blocked(
                Some(true),
                Arc::new(|| None),
                is_blocked.clone(),
                Arc::new(move |_| Some(wildcard_proxy.to_string())),
                Arc::new(|_| None),
            )("https://sub.example/feed")
            .unwrap_err();
            assert_eq!(wildcard_err.code, MANAGED_PROXY_LOST_CODE);
        }

        // 2c. Blocked system proxy MUST fail immediately with managed_proxy_lost and NEVER fall through to HTTPS_PROXY!
        let no_fallthrough_err = build_subscription_route_resolver_with_probes_and_blocked(
            Some(true),
            Arc::new(|| None),
            is_blocked.clone(),
            Arc::new(|_| Some("http://127.0.0.1:7890".to_string())),
            Arc::new(|key| match key {
                "HTTPS_PROXY" => Some("http://198.51.100.10:8080".to_string()),
                _ => None,
            }),
        )("https://sub.example/feed")
        .unwrap_err();
        assert_eq!(no_fallthrough_err.code, MANAGED_PROXY_LOST_CODE);

        // 3. Env HTTPS_PROXY pointing to suspended/retired 127.0.0.1:7890 MUST be rejected!
        let env_err = build_subscription_route_resolver_with_probes_and_blocked(
            Some(true),
            Arc::new(|| None),
            is_blocked.clone(),
            Arc::new(|_| None),
            Arc::new(|key| match key {
                "HTTPS_PROXY" => Some("http://127.0.0.1:7890".to_string()),
                _ => None,
            }),
        )("https://sub.example/feed")
        .unwrap_err();
        assert_eq!(env_err.code, MANAGED_PROXY_LOST_CODE);

        // 4. Unrelated external proxy is NOT blocked and remains usable.
        assert!(matches!(
            build_subscription_route_resolver_with_probes_and_blocked(
                Some(true),
                Arc::new(|| None),
                is_blocked,
                Arc::new(|_| Some("http://10.0.0.5:3128".to_string())),
                Arc::new(|_| None),
            )("https://sub.example/feed")
            .unwrap(),
            HopRoute::Static(Route::Proxy(ref proxy)) if proxy == "http://10.0.0.5:3128"
        ));

        #[cfg(unix)]
        state.runtime_host().stop_test_managed_child();
    }

    #[test]
    fn upsert_validates_advanced_fields_retains_or_clears_password_and_redacts_ipc() {
        let state = AppState::with_domain_data(Default::default(), vec![], vec![], vec![], vec![]);

        // Invalid website_url rejected immediately at save time.
        let bad_site = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: None,
                name: "Bad Site".into(),
                url: "https://sub.example.com/feed".into(),
                enabled: Some(true),
                kernel: None,
                format: None,
                target_proxy_config_id: None,
                update_interval_secs: None,
                user_agent: None,
                use_proxy: None,
                node_filter: None,
                website_url: Some("javascript:alert(1)".into()),
                decrypt_password: None,
                clear_decrypt_password: None,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
            },
            |_| Ok(()),
        );
        assert!(bad_site.is_err());

        // Invalid node_filter rejected immediately at save time.
        let bad_filter = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: None,
                name: "Bad Filter".into(),
                url: "https://sub.example.com/feed".into(),
                enabled: Some(true),
                kernel: None,
                format: None,
                target_proxy_config_id: None,
                update_interval_secs: None,
                user_agent: None,
                use_proxy: None,
                node_filter: Some("!".into()),
                website_url: None,
                decrypt_password: None,
                clear_decrypt_password: None,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
            },
            |_| Ok(()),
        );
        assert!(bad_filter.is_err());

        // Create subscription with password + probe=false.
        let created = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-adv-1".into()),
                name: "Adv Sub".into(),
                url: "https://sub.example.com/feed".into(),
                enabled: Some(true),
                kernel: Some("zero".into()),
                format: Some("auto".into()),
                target_proxy_config_id: None,
                update_interval_secs: Some(3600),
                user_agent: None,
                use_proxy: Some(false),
                node_filter: Some("HK|JP, !Expired".into()),
                website_url: Some("https://portal.example.com/home".into()),
                decrypt_password: Some("my-secret-pw-123".into()),
                clear_decrypt_password: None,
                reload_after_update: Some(false),
                probe_after_update: Some(false),
                send_device_id: Some(true),
                preserve_rules: Some(false),
                prefer_profile_dns: Some(true),
                fetch_site_icon: Some(true),
            },
            |_| Ok(()),
        )
        .unwrap();

        // Returned IPC DTO is redacted: no plaintext password, has_decrypt_password == true.
        assert_eq!(created.decrypt_password, None);
        assert!(created.has_decrypt_password);
        assert_eq!(created.reload_after_update, Some(false));
        assert_eq!(created.send_device_id, Some(true));
        assert_eq!(created.preserve_rules, Some(false));
        assert_eq!(created.prefer_profile_dns, Some(true));
        assert_eq!(created.fetch_site_icon, Some(true));
        let json_out = serde_json::to_string(&created).unwrap();
        assert!(!json_out.contains("my-secret-pw-123"));
        assert!(json_out.contains("\"hasDecryptPassword\":true"));

        // Seed a verified site_icon_data_url and confirm Debug redacts/summarizes its length while UI keeps it.
        state.subscriptions().lock().unwrap()[0].site_icon_data_url =
            Some("data:image/png;base64,iVBORw0KGgo=".into());

        // Stored state keeps plaintext password for sync decryption, while Debug & catalog redact it.
        let stored = state.subscriptions().lock().unwrap()[0].clone();
        assert_eq!(stored.decrypt_password.as_deref(), Some("my-secret-pw-123"));
        let debug_str = format!("{stored:?}");
        assert!(!debug_str.contains("my-secret-pw-123"));
        assert!(!debug_str.contains("iVBORw0KGgo="));
        assert!(debug_str.contains("<data_url len="));
        assert_eq!(
            stored.redacted_for_ui().site_icon_data_url.as_deref(),
            Some("data:image/png;base64,iVBORw0KGgo=")
        );
        let catalog = crate::services::configuration_catalog::list(&state).unwrap();
        let catalog_json = serde_json::to_string(&catalog).unwrap();
        assert!(!catalog_json.contains("my-secret-pw-123"));
        assert!(catalog_json.contains("\"hasDecryptPassword\":true"));

        // Subsequent edit with None / empty password and clear_decrypt_password=None retains old password.
        let edited = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-adv-1".into()),
                name: "Adv Sub Renamed".into(),
                url: "https://sub.example.com/feed".into(),
                enabled: Some(true),
                kernel: Some("zero".into()),
                format: Some("auto".into()),
                target_proxy_config_id: None,
                update_interval_secs: Some(3600),
                user_agent: None,
                use_proxy: Some(false),
                node_filter: Some("HK|JP".into()),
                website_url: Some("https://portal.example.com/home".into()),
                decrypt_password: Some(String::new()),
                clear_decrypt_password: None,
                reload_after_update: Some(false),
                probe_after_update: Some(true),
                send_device_id: Some(true),
                preserve_rules: Some(false),
                prefer_profile_dns: Some(true),
                fetch_site_icon: None,
            },
            |_| Ok(()),
        )
        .unwrap();
        assert!(edited.has_decrypt_password);
        assert_eq!(edited.decrypt_password, None);
        assert_eq!(edited.fetch_site_icon, Some(true));
        assert_eq!(
            edited.site_icon_data_url.as_deref(),
            Some("data:image/png;base64,iVBORw0KGgo=")
        );
        assert_eq!(
            state.subscriptions().lock().unwrap()[0]
                .decrypt_password
                .as_deref(),
            Some("my-secret-pw-123")
        );

        // Omitting node_filter & website_url (None) preserves existing values; clear_decrypt_password=true wipes password.
        let cleared = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-adv-1".into()),
                name: "Adv Sub Cleared".into(),
                url: "https://sub.example.com/feed".into(),
                enabled: Some(true),
                kernel: Some("zero".into()),
                format: Some("auto".into()),
                target_proxy_config_id: None,
                update_interval_secs: Some(3600),
                user_agent: None,
                use_proxy: Some(false),
                node_filter: None,
                website_url: None,
                decrypt_password: None,
                clear_decrypt_password: Some(true),
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: Some(false),
            },
            |_| Ok(()),
        )
        .unwrap();
        assert!(!cleared.has_decrypt_password);
        assert_eq!(cleared.decrypt_password, None);
        assert_eq!(cleared.node_filter.as_deref(), Some("HK|JP"));
        assert_eq!(
            cleared.website_url.as_deref(),
            Some("https://portal.example.com/home")
        );
        assert_eq!(cleared.fetch_site_icon, Some(false));
        assert_eq!(cleared.site_icon_data_url, None);
        assert_eq!(
            state.subscriptions().lock().unwrap()[0].decrypt_password,
            None
        );

        // Passing explicit empty/blank strings clears node_filter and website_url symmetrically.
        let blanked = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-adv-1".into()),
                name: "Adv Sub Blanked".into(),
                url: "https://sub.example.com/feed".into(),
                enabled: Some(true),
                kernel: Some("zero".into()),
                format: Some("auto".into()),
                target_proxy_config_id: None,
                update_interval_secs: Some(3600),
                user_agent: None,
                use_proxy: Some(false),
                node_filter: Some("   ".into()),
                website_url: Some("".into()),
                decrypt_password: None,
                clear_decrypt_password: None,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
            },
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(blanked.node_filter, None);
        assert_eq!(blanked.website_url, None);
    }

    #[tokio::test]
    async fn e2e_encrypted_subscription_sync_applies_device_headers_decrypt_strip_rules_and_filter()
    {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let temp_dir = tempfile::tempdir().unwrap();
        let clash_yaml = r#"
proxies:
  - name: HK-IEPL
    type: ss
    server: 1.1.1.1
    port: 443
    cipher: aes-128-gcm
    password: pass
  - name: JP-Expired
    type: ss
    server: 1.1.1.2
    port: 443
    cipher: aes-128-gcm
    password: pass
  - name: SG-Fast
    type: ss
    server: 1.1.1.3
    port: 443
    cipher: aes-128-gcm
    password: pass
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - HK-IEPL
      - JP-Expired
      - SG-Fast
rules:
  - DOMAIN-SUFFIX,example.com,DIRECT
  - MATCH,Proxy
"#;
        let secret = "e2e-sync-secret";
        let encrypted_body = advanced::encrypt_subscription_payload_compact(clash_yaml, secret);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let body_for_server = encrypted_body.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut headers = std::collections::BTreeMap::new();
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body_for_server.len(),
                body_for_server
            );
            let _ = stream.write_all(resp.as_bytes());
            headers
        });

        let mut sub = subscription_with_target("sub-e2e-adv", Some("cfg-e2e-adv"));
        sub.url = format!("http://{addr}/feed");
        sub.format = "clash".into();
        sub.use_proxy = Some(false);
        sub.decrypt_password = Some(secret.into());
        sub.has_decrypt_password = true;
        sub.send_device_id = Some(true);
        sub.preserve_rules = Some(false);
        sub.prefer_profile_dns = Some(true);
        sub.reload_after_update = Some(false);
        sub.node_filter = Some("HK|SG, !Expired".into());

        // Exercise fetch with anonymous device headers + decrypt + strip rules + filter.
        let extra_headers = advanced::anonymous_device_headers_in_dir(temp_dir.path()).unwrap();
        let resolver = build_subscription_route_resolver_with_probes(
            Some(false),
            std::sync::Arc::new(|| None),
            std::sync::Arc::new(|_| None),
            std::sync::Arc::new(|_| None),
        );
        let state = AppState::with_domain_data(
            Default::default(),
            vec![],
            vec![sub.clone()],
            vec![],
            vec![],
        );
        let cap_manager = state.capabilities().clone();
        let fetch_url = sub.url.clone();
        let resolver_for_fetch = resolver.clone();
        let fetched = tokio::task::spawn_blocking(move || {
            fetch_subscription_conditional_blocking_with_route_and_headers(
                &cap_manager,
                &fetch_url,
                "ZNet-Sink/test",
                &Default::default(),
                &extra_headers,
                &resolver_for_fetch,
                None,
            )
        })
        .await
        .unwrap()
        .unwrap();
        let seen_headers = server.join().unwrap();
        assert!(seen_headers.contains_key("x-hwid"));
        assert_eq!(
            seen_headers.get("x-device-model").map(String::as_str),
            Some("ZNet-Sink")
        );

        let decrypted = advanced::decrypt_subscription_payload(
            &fetched.content,
            sub.decrypt_password.as_deref().unwrap(),
        )
        .unwrap();
        let mut parsed = parse_subscription_content(&decrypted, &sub.format).unwrap();
        advanced::strip_imported_route_rules(&mut parsed.content);
        parsed.rule_providers.clear();
        let remaining =
            advanced::apply_node_filter(&mut parsed.content, sub.node_filter.as_deref().unwrap())
                .unwrap();
        assert_eq!(remaining, 2);
        assert_eq!(count_proxy_nodes(&parsed.content), 2);
        assert!(parsed.content.pointer("/route/rules").is_none());
        assert!(parsed.content.pointer("/route/rule_sets").is_none());

        let prepared = prepare_parsed_subscription(
            &state,
            &sub,
            parsed,
            "ZNet-Sink/test".into(),
            resolver,
            None,
        )
        .await
        .unwrap();
        let upsert =
            prepare_synced_proxy_config_upsert(&state, &sub, "cfg-e2e-adv", prepared).unwrap();
        assert_eq!(upsert.preserve_rules, Some(false));
        assert_eq!(upsert.prefer_profile_dns, Some(true));
        let final_tags = advanced::proxy_node_tags(upsert.content.as_ref().unwrap());
        assert_eq!(final_tags, vec!["HK-IEPL", "SG-Fast"]);
    }

    #[test]
    fn upsert_preserves_omitted_fields_clears_blank_and_syncs_prefer_profile_dns_and_site_icon() {
        let initial_profile = ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: Some(false),
            policy_selections: Default::default(),
            id: "cfg-linked".into(),
            name: "Linked".into(),
            kernel: "zero".into(),
            format: "zero-json".into(),
            path: None,
            content: Some(json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "final": { "type": "direct" } }
            })),
            active: true,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let initial_sub = SubscriptionProfile {
            id: "sub-upsert-test".into(),
            name: "Initial".into(),
            url: "https://example.com/sub".into(),
            enabled: true,
            kernel: "zero".into(),
            format: "auto".into(),
            user_agent: None,
            last_resolved_user_agent: None,
            use_proxy: None,
            target_proxy_config_id: Some("cfg-linked".into()),
            updated_at_unix_ms: 1,
            last_sync_at_unix_ms: None,
            last_error: None,
            node_count: Some(1),
            upload_bytes: None,
            download_bytes: None,
            total_bytes: None,
            expire_at_unix_ms: None,
            update_interval_secs: None,
            policy_selections: Default::default(),
            node_filter: Some("HK|JP".into()),
            decrypt_password: None,
            has_decrypt_password: false,
            send_device_id: None,
            preserve_rules: Some(true),
            prefer_profile_dns: Some(false),
            reload_after_update: None,
            probe_after_update: None,
            website_url: Some("https://portal.example.com".into()),
            fetch_site_icon: Some(true),
            site_icon_data_url: Some("data:image/png;base64,iVBORw0KGgo=".into()),
        };
        let state = AppState::with_domain_data(
            crate::models::app_config::AppConfig::default(),
            vec![initial_profile],
            vec![initial_sub],
            vec![],
            vec![],
        );

        // Omitting node_filter / website_url / fetch_site_icon preserves existing values,
        // and updating prefer_profile_dns syncs linked ProxyConfigProfile.prefer_profile_dns.
        let preserved = upsert_with_relational_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-upsert-test".into()),
                name: "Initial".into(),
                url: "https://example.com/sub".into(),
                enabled: Some(false),
                kernel: None,
                format: None,
                user_agent: None,
                use_proxy: None,
                target_proxy_config_id: None,
                update_interval_secs: None,
                node_filter: None,
                decrypt_password: None,
                clear_decrypt_password: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: Some(true),
                reload_after_update: None,
                probe_after_update: None,
                website_url: None,
                fetch_site_icon: None,
            },
            |_, _| Ok(false),
        )
        .unwrap();
        assert_eq!(preserved.node_filter.as_deref(), Some("HK|JP"));
        assert_eq!(
            preserved.website_url.as_deref(),
            Some("https://portal.example.com")
        );
        assert_eq!(preserved.fetch_site_icon, Some(true));
        assert!(preserved.site_icon_data_url.is_some());
        assert_eq!(preserved.prefer_profile_dns, Some(true));
        let linked_profile = lock(state.proxy_configs(), "proxy_config")
            .unwrap()
            .iter()
            .find(|p| p.id == "cfg-linked")
            .cloned()
            .unwrap();
        assert_eq!(linked_profile.prefer_profile_dns, Some(true));

        // Explicit blank strings clear node_filter & website_url; fetch_site_icon=Some(false) clears data URL.
        let cleared = upsert_with_relational_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-upsert-test".into()),
                name: "Initial".into(),
                url: "https://example.com/sub".into(),
                enabled: Some(true),
                kernel: None,
                format: None,
                user_agent: None,
                use_proxy: None,
                target_proxy_config_id: None,
                update_interval_secs: None,
                node_filter: Some("   ".into()),
                decrypt_password: None,
                clear_decrypt_password: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                reload_after_update: None,
                probe_after_update: None,
                website_url: Some("  ".into()),
                fetch_site_icon: Some(false),
            },
            |_, _| Ok(false),
        )
        .unwrap();
        assert_eq!(cleared.node_filter, None);
        assert_eq!(cleared.website_url, None);
        assert_eq!(cleared.fetch_site_icon, Some(false));
        assert_eq!(cleared.site_icon_data_url, None);
    }

    #[test]
    fn parse_subscription_clash_with_preserve_rules_false_strips_unsupported_rules_before_validation(
    ) {
        let clash_yaml = r#"
proxies:
  - name: "HK-1"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "HK-1"
rule-providers:
  remote_ads:
    type: http
    behavior: domain
    url: "https://example.com/ads.yaml"
    path: ./rules/ads.yaml
rules:
  - RULE-SET,remote_ads,REJECT
  - UNSUPPORTED-RULE-TYPE,foo,Proxy
  - MATCH,Proxy
"#;
        assert!(parse_subscription_content_with_options(clash_yaml, "auto", true).is_err());
        let parsed = parse_subscription_content_with_options(clash_yaml, "auto", false).unwrap();
        assert!(parsed.rule_providers.is_empty());
        assert!(parsed.content.pointer("/route/rules").is_none());
        assert!(parsed.content.pointer("/route/geoip_database").is_none());
    }

    #[test]
    fn get_gate_pro_clash_yaml_converts_tls_ws_dialer_proxy_and_rule_providers_for_zero_core() {
        let clash_yaml = r#"
proxies:
  - name: "Edge-Transit-HK"
    type: vless
    server: edge.example.com
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    servername: cdn.example.net
    client-fingerprint: chrome
    network: ws
    ws-opts:
      path: "/?proxyip=sstp%3A%2F%2Fvpn%3Avpn%40198.51.100.10%3A443"
      max-early-data: 2560
      headers:
        Host: cdn.example.net
        X-Edge-Tag: alpha
  - name: "Edge-Existing-ED"
    type: vless
    server: edge.example.com
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    network: ws
    ws-opts:
      path: "/?ed=2048&proxyip=sstp%3A%2F%2Fvpn%3Avpn%40198.51.100.10%3A443"
      max-early-data: 2560
      headers:
        Host: cdn.example.net
  - name: "Edge-Plain-NoTls"
    type: vless
    server: edge.example.com
    port: 80
    uuid: 11111111-2222-3333-4444-555555555555
    tls: false
    servername: ignored.example.net
    skip-cert-verify: true
    network: ws
    ws-opts:
      path: "/plain"
  - name: "Edge-Vision-TCP"
    type: vless
    server: vision.example.com
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    servername: vision.example.com
    flow: xtls-rprx-vision
    client-fingerprint: firefox
  - name: "Edge-GRPC"
    type: vless
    server: grpc.example.com
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    servername: grpc.example.com
    network: grpc
    grpc-opts:
      grpc-service-name: tunnel-svc
  - name: "Landing-Via-Group"
    type: vless
    server: 198.51.100.20
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    servername: landing.example.net
    client-fingerprint: chrome
    network: ws
    ws-opts:
      path: "/landing"
      headers:
        Host: landing.example.net
    dialer-proxy: "Auto-Transit"
  - name: "Landing-Via-Node"
    type: trojan
    server: 198.51.100.21
    port: 443
    password: example-password
    sni: trojan.example.net
    network: ws
    ws-opts:
      path: "/tr"
      headers:
        Host: trojan.example.net
    dialer-proxy: "Edge-Transit-HK"
  - name: "Landing-Broken-Dialer"
    type: vless
    server: 198.51.100.22
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    dialer-proxy: "Does-Not-Exist"
proxy-groups:
  - name: "Auto-Transit"
    type: url-test
    url: https://www.gstatic.com/generate_204
    interval: 300
    tolerance: 50
    proxies:
      - "Edge-Transit-HK"
      - "Edge-Existing-ED"
  - name: "Proxy"
    type: select
    proxies:
      - "Auto-Transit"
      - "Landing-Via-Group"
      - "Landing-Via-Node"
      - "Landing-Broken-Dialer"
      - "Edge-Plain-NoTls"
      - "Edge-Vision-TCP"
      - "Edge-GRPC"
      - "DIRECT"
rule-providers:
  cn_domain:
    type: http
    behavior: domain
    format: mrs
    url: "https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.mrs"
    interval: 86400
  cn_ip:
    type: http
    behavior: ipcidr
    format: mrs
    url: "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geoip/cn.mrs"
    interval: 86400
  ads_domain:
    type: http
    behavior: domain
    format: mrs
    url: "https://testingcf.jsdelivr.net/gh/TG-Twilight/AWAvenue-Ads-Rule@main/Filters/AWAvenue-Ads-Rule-Clash.mrs"
    interval: 86400
  plain_text_domain:
    type: http
    behavior: domain
    format: text
    url: "https://rules.example.com/custom-domains.txt"
    interval: 3600
  unreferenced_unknown_mrs:
    type: http
    behavior: domain
    format: mrs
    url: "https://unknown.example.com/custom/opaque.mrs"
    interval: 3600
rules:
  - RULE-SET,ads_domain,REJECT
  - RULE-SET,plain_text_domain,Proxy
  - RULE-SET,cn_domain,DIRECT
  - RULE-SET,cn_ip,DIRECT
  - MATCH,Proxy
"#;

        let parsed = parse_subscription_content_with_options(clash_yaml, "clash", true).unwrap();
        let outbounds = parsed.content["outbounds"].as_array().unwrap();
        let groups = parsed.content["outbound_groups"].as_array().unwrap();

        // 1. VLESS+WS+TLS + client-fingerprint + max-early-data folding + Host promoted to ws.host
        let transit = outbounds
            .iter()
            .find(|n| n["tag"] == "Edge-Transit-HK")
            .unwrap();
        assert_eq!(transit["protocol"]["tls"]["server_name"], "cdn.example.net");
        assert_eq!(transit["protocol"]["tls"]["client_fingerprint"], "chrome");
        assert_eq!(
            transit["protocol"]["ws"]["path"],
            "/?proxyip=sstp%3A%2F%2Fvpn%3Avpn%40198.51.100.10%3A443&ed=2560"
        );
        assert_eq!(transit["protocol"]["ws"]["host"], "cdn.example.net");
        assert_eq!(transit["protocol"]["ws"]["headers"]["X-Edge-Tag"], "alpha");
        assert!(transit["protocol"]["ws"]["headers"].get("Host").is_none());

        // 2. Existing ed= query param is preserved without duplication; bare tls: true emits `{}`
        let existing_ed = outbounds
            .iter()
            .find(|n| n["tag"] == "Edge-Existing-ED")
            .unwrap();
        assert_eq!(existing_ed["protocol"]["tls"], json!({}));
        assert_eq!(
            existing_ed["protocol"]["ws"]["path"],
            "/?ed=2048&proxyip=sstp%3A%2F%2Fvpn%3Avpn%40198.51.100.10%3A443"
        );

        // 3. Explicit tls: false suppresses TLS even when sni / skip-cert-verify are set
        let plain = outbounds
            .iter()
            .find(|n| n["tag"] == "Edge-Plain-NoTls")
            .unwrap();
        assert!(plain["protocol"].get("tls").is_none());

        // 4. VLESS flow + gRPC service_names schema alignment
        let vision = outbounds
            .iter()
            .find(|n| n["tag"] == "Edge-Vision-TCP")
            .unwrap();
        assert_eq!(vision["protocol"]["flow"], "xtls-rprx-vision");
        assert_eq!(vision["protocol"]["tls"]["client_fingerprint"], "firefox");

        let grpc_node = outbounds.iter().find(|n| n["tag"] == "Edge-GRPC").unwrap();
        assert_eq!(
            grpc_node["protocol"]["grpc"]["service_names"],
            json!(["tunnel-svc"])
        );

        // 5. dialer-proxy -> relay group + __landing leaf outbound (both group & node transit)
        assert!(outbounds
            .iter()
            .any(|n| n["tag"] == "Landing-Via-Group__landing"));
        assert!(outbounds
            .iter()
            .any(|n| n["tag"] == "Landing-Via-Node__landing"));
        let relay_via_group = groups
            .iter()
            .find(|g| g["tag"] == "Landing-Via-Group")
            .unwrap();
        assert_eq!(relay_via_group["type"], "relay");
        assert_eq!(
            relay_via_group["proxies"],
            json!(["Auto-Transit", "Landing-Via-Group__landing"])
        );
        let relay_via_node = groups
            .iter()
            .find(|g| g["tag"] == "Landing-Via-Node")
            .unwrap();
        assert_eq!(relay_via_node["type"], "relay");
        assert_eq!(
            relay_via_node["proxies"],
            json!(["Edge-Transit-HK", "Landing-Via-Node__landing"])
        );

        // Missing dialer-proxy MUST NOT leak a bare direct landing node; remove it and scrub group refs.
        assert!(outbounds
            .iter()
            .all(|n| n["tag"] != "Landing-Broken-Dialer"));
        assert!(groups.iter().all(|g| g["tag"] != "Landing-Broken-Dialer"));
        let proxy_group = groups.iter().find(|g| g["tag"] == "Proxy").unwrap();
        assert!(proxy_group["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m.as_str() != Some("Landing-Broken-Dialer")));

        // 6. rule-providers: MetaCubeX & AWAvenue .mrs mirrored to .yaml; unreferenced unknown .mrs ignored
        let provider_by_tag: std::collections::BTreeMap<&str, &ClashRuleProvider> = parsed
            .rule_providers
            .iter()
            .map(|p| (p.tag.as_str(), p))
            .collect();
        assert_eq!(provider_by_tag.len(), 4);
        assert_eq!(
            provider_by_tag["cn_domain"].url,
            "https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.yaml"
        );
        assert_eq!(provider_by_tag["cn_domain"].format, "clash-domain-yaml");
        assert_eq!(
            provider_by_tag["cn_ip"].url,
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geoip/cn.yaml"
        );
        assert_eq!(provider_by_tag["cn_ip"].format, "clash-ipcidr-yaml");
        assert_eq!(
            provider_by_tag["ads_domain"].url,
            "https://testingcf.jsdelivr.net/gh/TG-Twilight/AWAvenue-Ads-Rule@main/Filters/AWAvenue-Ads-Rule-Clash.yaml"
        );
        assert_eq!(provider_by_tag["ads_domain"].format, "clash-domain-yaml");
        assert_eq!(
            provider_by_tag["plain_text_domain"].format,
            "clash-domain-text"
        );
        assert!(!provider_by_tag.contains_key("unreferenced_unknown_mrs"));

        // 7. Real Zero Core RuntimeConfig::parse validation (with placeholder ZRS definitions)
        let mut runtime_check = parsed.content.clone();
        ensure_clash_local_inbound(&mut runtime_check, None, "127.0.0.1", 7890).unwrap();
        runtime_check["route"]["rule_sets"] = json!(parsed
            .rule_providers
            .iter()
            .map(|p| json!({
                "tag": p.tag,
                "type": "file",
                "path": format!("/tmp/znet-test-{}.zrs", p.tag),
                "format": "zrs"
            }))
            .collect::<Vec<_>>());
        zero_config::RuntimeConfig::parse(&runtime_check.to_string())
            .expect("converted get-gate-pro config must pass Zero Core RuntimeConfig::parse");

        // 8. preserve_rules = false strips rules and rule-providers cleanly and still passes Zero Core
        let stripped = parse_subscription_content_with_options(clash_yaml, "clash", false).unwrap();
        assert!(stripped.rule_providers.is_empty());
        assert!(stripped.content.pointer("/route/rules").is_none());
        let mut stripped_check = stripped.content.clone();
        ensure_clash_local_inbound(&mut stripped_check, None, "127.0.0.1", 7890).unwrap();
        zero_config::RuntimeConfig::parse(&stripped_check.to_string())
            .expect("preserve_rules=false config must pass Zero Core RuntimeConfig::parse");
    }

    #[tokio::test]
    async fn clash_proxy_providers_fetch_yaml_and_b64_uri_list_with_filters_and_degradation() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let yaml_provider_body = r#"
proxies:
  - name: "HK-Edge-01"
    type: vless
    server: edge.example.com
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    servername: cdn.example.net
    client-fingerprint: chrome
    network: ws
    ws-opts:
      path: "/?proxyip=sstp%3A%2F%2Fvpn%3Avpn%40198.51.100.10%3A443"
      headers:
        Host: cdn.example.net
  - name: "JP-Expired-99"
    type: vless
    server: edge.example.com
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
  - name: "SG-Edge-02"
    type: vless
    server: edge.example.com
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
"#
        .to_string();

        let raw_b64_uris = "\
vless://11111111-2222-3333-4444-555555555555@edge.example.com:443?encryption=none&security=tls&sni=cdn.example.net&fp=chrome&type=ws&host=cdn.example.net&path=%2F%3Fproxyip%3Dsstp%253A%252F%252Fvpn%253Avpn%2540198.51.100.10%253A443#US-B64-01\n\
vless://11111111-2222-3333-4444-555555555555@edge.example.com:443?encryption=none&security=tls&sni=cdn.example.net&fp=chrome&type=ws&host=cdn.example.net&path=%2F%3Fed%3D2560#US-B64-Expired\n";
        let b64_provider_body = general_purpose::STANDARD.encode(raw_b64_uris.as_bytes());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let yaml_body_clone = yaml_provider_body.clone();
        let b64_body_clone = b64_provider_body.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                let _ = reader.read_line(&mut req_line);
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                let (status, body) = match path {
                    "/providers/yaml" => ("200 OK", yaml_body_clone.as_str()),
                    "/providers/b64" => ("200 OK", b64_body_clone.as_str()),
                    _ => ("500 Internal Server Error", "provider down"),
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let root_clash_yaml = format!(
            r#"
proxy-providers:
  EdgeYaml:
    type: http
    url: "http://{addr}/providers/yaml"
    prefix: "[Y] "
    filter: "(?i)HK|SG|JP"
    exclude-filter: "(?i)expired"
  EdgeB64:
    type: http
    url: "http://{addr}/providers/b64"
    exclude-filter: "Expired"
  BrokenProvider:
    type: http
    url: "http://{addr}/providers/broken"
proxy-groups:
  - name: "Auto-All"
    type: url-test
    url: https://www.gstatic.com/generate_204
    interval: 300
    use:
      - EdgeYaml
      - EdgeB64
      - BrokenProvider
  - name: "Only-HK"
    type: select
    use:
      - EdgeYaml
    filter: "HK"
  - name: "Broken-Only"
    type: select
    use:
      - BrokenProvider
  - name: "Proxy"
    type: select
    proxies:
      - "Auto-All"
      - "Only-HK"
      - "Broken-Only"
      - "DIRECT"
rules:
  - MATCH,Proxy
"#
        );

        let parsed = parse_subscription_content_with_options(&root_clash_yaml, "clash", true)
            .expect("Clash YAML with only proxy-providers must parse for async preparation");
        assert!(parsed.has_proxy_providers());

        let mut sub = subscription_with_target("sub-providers", Some("cfg-providers"));
        sub.format = "clash".into();
        sub.use_proxy = Some(false);
        sub.preserve_rules = Some(false);
        sub.node_filter = Some("HK|US".into());

        let state = AppState::with_domain_data(
            Default::default(),
            vec![],
            vec![sub.clone()],
            vec![],
            vec![],
        );
        let resolver = build_subscription_route_resolver_with_probes(
            Some(false),
            std::sync::Arc::new(|| None),
            std::sync::Arc::new(|_| None),
            std::sync::Arc::new(|_| None),
        );

        let prepared = prepare_parsed_subscription_with_policy(
            &state,
            &sub,
            parsed,
            "Clash.Meta".into(),
            resolver.clone(),
            None,
            znet_client_capabilities::network::TargetAddressPolicy::Any,
        )
        .await
        .expect(
            "proxy-providers merge with single-source degradation and node_filter must succeed",
        );

        let final_tags = advanced::proxy_node_tags(&prepared.content);
        // Provider filters removed JP-Expired-99 & US-B64-Expired; subscription node_filter kept HK & US (dropping SG).
        assert_eq!(final_tags, vec!["[Y] HK-Edge-01", "US-B64-01"]);

        // Verify Base64 URI node preserved query string & TLS fingerprint.
        let us_node = prepared.content["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["tag"] == "US-B64-01")
            .unwrap();
        assert_eq!(
            us_node["protocol"]["ws"]["path"],
            "/?proxyip=sstp%3A%2F%2Fvpn%3Avpn%40198.51.100.10%3A443"
        );
        assert_eq!(us_node["protocol"]["ws"]["host"], "cdn.example.net");
        assert_eq!(us_node["protocol"]["tls"]["client_fingerprint"], "chrome");

        // Broken-Only group was pruned cleanly; Only-HK kept `[Y] HK-Edge-01`; Auto-All kept both surviving nodes.
        let groups = prepared.content["outbound_groups"].as_array().unwrap();
        assert!(groups.iter().all(|g| g["tag"] != "Broken-Only"));
        let only_hk = groups.iter().find(|g| g["tag"] == "Only-HK").unwrap();
        assert_eq!(only_hk["outbounds"], json!(["[Y] HK-Edge-01"]));
        let auto_all = groups.iter().find(|g| g["tag"] == "Auto-All").unwrap();
        assert_eq!(
            auto_all["outbounds"],
            json!(["[Y] HK-Edge-01", "US-B64-01"])
        );

        // Resulting config must pass real Zero Core validation.
        let mut check_cfg = prepared.content.clone();
        ensure_clash_local_inbound(&mut check_cfg, None, "127.0.0.1", 7890).unwrap();
        zero_config::RuntimeConfig::parse(&check_cfg.to_string())
            .expect("merged proxy-providers config must pass Zero Core RuntimeConfig::parse");

        // All providers failing (0 total nodes) must return an explicit error, never silently empty config.
        let all_broken_yaml = format!(
            r#"
proxy-providers:
  BrokenOnly:
    type: http
    url: "http://{addr}/providers/broken"
proxy-groups:
  - name: "Proxy"
    type: select
    use:
      - BrokenOnly
"#
        );
        let broken_parsed =
            parse_subscription_content_with_options(&all_broken_yaml, "clash", false).unwrap();
        let err = prepare_parsed_subscription_with_policy(
            &state,
            &sub,
            broken_parsed,
            "Clash.Meta".into(),
            resolver,
            None,
            znet_client_capabilities::network::TargetAddressPolicy::Any,
        )
        .await
        .expect_err("0 surviving proxy nodes across all providers must fail clearly");
        assert!(
            err.message.contains("无可用代理节点"),
            "unexpected error message: {}",
            err.message
        );

        let _ = server.join();
    }

    #[test]
    fn url_clue_user_agent_priority_and_deduplicated_fallback_chain() {
        assert_eq!(default_user_agent_for_format("auto"), "Clash.Meta");
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/api?target=singbox&token=demo"),
            "sing-box/1.11.0"
        );
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/sing-box/profile"),
            "sing-box/1.11.0"
        );
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/api?id=1&sb"),
            "sing-box/1.11.0"
        );
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/api?sub=v2ray"),
            "v2rayN/7.0"
        );
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/api?token=demo&b64"),
            "v2rayN/7.0"
        );
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/shadowrocket/sub"),
            "Shadowrocket/2099"
        );
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/surge/profile.conf"),
            "Surge/5"
        );
        assert_eq!(
            preferred_user_agent_from_url("https://sub.example.com/api?token=sbox-plain"),
            "Clash.Meta"
        );

        let default_chain = build_auto_user_agent_candidates("https://sub.example.com/sub", None);
        assert_eq!(
            default_chain,
            vec![
                "Clash.Meta".to_string(),
                "mihomo/1.19.28".to_string(),
                "clash-verge/v2.2.3".to_string(),
                "sing-box/1.11.0".to_string(),
                "v2rayN/7.0".to_string(),
                "Shadowrocket/2099".to_string(),
                DEFAULT_USER_AGENT.to_string(),
            ]
        );

        let sb_chain =
            build_auto_user_agent_candidates("https://sub.example.com/api?target=singbox", None);
        assert_eq!(sb_chain[0], "sing-box/1.11.0");
        assert_eq!(sb_chain[1], "Clash.Meta");
        assert_eq!(
            sb_chain
                .iter()
                .filter(|ua| ua.as_str() == "sing-box/1.11.0")
                .count(),
            1
        );

        let cached_chain = build_auto_user_agent_candidates(
            "https://sub.example.com/sub",
            Some("Shadowrocket/2099"),
        );
        assert_eq!(cached_chain[0], "Shadowrocket/2099");
        assert_eq!(cached_chain[1], "Clash.Meta");
        assert_eq!(
            cached_chain
                .iter()
                .filter(|ua| ua.as_str() == "Shadowrocket/2099")
                .count(),
            1
        );

        // Manual UA strictly disables auto fallback.
        let mut manual_sub = subscription_with_target("sub-manual", None);
        manual_sub.format = "auto".into();
        manual_sub.user_agent = Some("CustomClient/1.0".into());
        let (manual_candidates, auto_enabled) =
            resolve_subscription_user_agent_candidates(&manual_sub, Some("sing-box/1.11.0"));
        assert!(!auto_enabled);
        assert_eq!(manual_candidates, vec!["CustomClient/1.0".to_string()]);

        // Blank / None UA with format=auto enables fallback.
        let mut auto_sub = subscription_with_target("sub-auto", None);
        auto_sub.format = "auto".into();
        auto_sub.user_agent = None;
        let (auto_candidates, auto_enabled) =
            resolve_subscription_user_agent_candidates(&auto_sub, None);
        assert!(auto_enabled);
        assert_eq!(auto_candidates[0], "Clash.Meta");

        // Explicitly entered `ZNet-Sink/<ver>` UA MUST stay manual and NEVER enter auto fallback.
        let mut manual_znet_sub = subscription_with_target("sub-manual-znet", None);
        manual_znet_sub.format = "auto".into();
        manual_znet_sub.user_agent = Some(DEFAULT_USER_AGENT.to_string());
        let (znet_candidates, znet_auto_enabled) =
            resolve_subscription_user_agent_candidates(&manual_znet_sub, Some("sing-box/1.11.0"));
        assert!(!znet_auto_enabled);
        assert_eq!(znet_candidates, vec![DEFAULT_USER_AGENT.to_string()]);
    }

    #[test]
    fn auto_user_agent_fallback_routes_by_header_caches_hit_and_respects_manual_and_5xx() {
        const CHILD: &str = "ZNET_TEST_AUTO_UA_FALLBACK";
        if std::env::var_os(CHILD).is_none() {
            let dir = tempfile::tempdir().unwrap();
            let name = std::thread::current().name().unwrap().to_owned();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, "1")
                .env("ZNET_SINK_DATA_DIR", dir.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }

        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let singbox_payload = json!({
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                {
                    "type": "vless",
                    "tag": "HK-SB-01",
                    "server": "edge.example.com",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "cdn.example.net",
                        "utls": { "enabled": true, "fingerprint": "chrome" }
                    },
                    "transport": {
                        "type": "ws",
                        "path": "/ws",
                        "headers": { "Host": "cdn.example.net" }
                    }
                },
                { "type": "selector", "tag": "Proxy", "outbounds": ["HK-SB-01", "direct"] }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_requests: Arc<Mutex<Vec<(String, String, Option<String>)>>> =
            Arc::new(Mutex::new(Vec::new()));
        let seen_for_server = seen_requests.clone();
        let sb_body = singbox_payload.clone();

        // Total expected requests:
        // 4 (auto fallback: Clash.Meta -> 403, mihomo/1.19.28 -> 403, clash-verge -> 200 HTML, sing-box -> 200 JSON)
        // + 1 (second sync uses cached sing-box UA -> 304)
        // + 1 (manual UA -> 403, no fallback)
        // + 1 (503 in auto mode -> stops immediately, no fallback)
        // = 7 requests total.
        let server = std::thread::spawn(move || {
            for _ in 0..7 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                    break;
                }
                let path = req_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                let mut ua = String::new();
                let mut if_none_match = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        let key = k.trim().to_ascii_lowercase();
                        let val = v.trim().to_string();
                        if key == "user-agent" {
                            ua = val;
                        } else if key == "if-none-match" {
                            if_none_match = Some(val);
                        }
                    }
                }
                seen_for_server.lock().unwrap().push((
                    path.clone(),
                    ua.clone(),
                    if_none_match.clone(),
                ));

                let resp = if path == "/err503" {
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndown"
                        .to_string()
                } else if ua == "Clash.Meta" || ua == "mihomo/1.19.28" || ua == "ManualOnly/1.0" {
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nforbidden"
                        .to_string()
                } else if ua == "clash-verge/v2.2.3" {
                    let html = "<html><body>Unsupported client</body></html>";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        html.len(),
                        html
                    )
                } else if ua == "sing-box/1.11.0" {
                    if if_none_match.as_deref() == Some("\"sb-v1\"") {
                        "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_string()
                    } else {
                        format!(
                            "HTTP/1.1 200 OK\r\nETag: \"sb-v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            sb_body.len(),
                            sb_body
                        )
                    }
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let dir = crate::services::data_dir().unwrap();
        let mut auto_sub = subscription_with_target("sub-auto-ua", None);
        auto_sub.url = format!("http://{addr}/sub");
        auto_sub.format = "auto".into();
        auto_sub.user_agent = None;
        auto_sub.use_proxy = Some(false);

        let mut manual_sub = subscription_with_target("sub-manual-ua", None);
        manual_sub.url = format!("http://{addr}/sub");
        manual_sub.format = "auto".into();
        manual_sub.user_agent = Some("ManualOnly/1.0".into());
        manual_sub.use_proxy = Some(false);

        let mut err503_sub = subscription_with_target("sub-503-ua", None);
        err503_sub.url = format!("http://{addr}/err503");
        err503_sub.format = "auto".into();
        err503_sub.user_agent = None;
        err503_sub.use_proxy = Some(false);

        let subs = vec![auto_sub.clone(), manual_sub.clone(), err503_sub.clone()];
        crate::services::app_database::save_domain_data(&dir, &[], &subs).unwrap();
        let state = AppState::with_domain_data(Default::default(), vec![], subs, vec![], vec![]);

        tauri::async_runtime::block_on(async {
            // 1. Auto fallback hits sing-box/1.11.0 on attempt 3 and converts cleanly.
            let synced = sync_with_publish(&state, auto_sub.clone(), |input| {
                let state = &state;
                let dir = &dir;
                async move {
                    let prev = lock(state.proxy_configs(), "proxy_config")?.clone();
                    let (next, profile) = proxy_config::build_upsert_profiles(&prev, input)?;
                    domain_store::save_proxy_configs_to_dir(dir, &next)?;
                    *lock(state.proxy_configs(), "proxy_config")? = next;
                    Ok(profile)
                }
            })
            .await
            .expect("auto UA fallback should succeed with sing-box/1.11.0");
            assert_eq!(synced.node_count, Some(1));

            // Validate converted profile passes Zero Core schema.
            let saved_profile = lock(state.proxy_configs(), "proxy_config")
                .unwrap()
                .iter()
                .find(|p| Some(&p.id) == synced.target_proxy_config_id.as_ref())
                .cloned()
                .unwrap();
            let content = saved_profile.content.as_ref().unwrap();
            zero_config::RuntimeConfig::parse(&content.to_string())
                .expect("auto-fallback sing-box config must pass Zero Core RuntimeConfig::parse");

            // 2. Second sync promotes cached UA (`sing-box/1.11.0`) first and hits 304 on 1st request.
            let synced_again = sync_with_publish(&state, synced.clone(), |_input| async move {
                panic!("304 Not Modified must not republish material");
            })
            .await
            .expect("cached UA second sync should confirm 304 without fallback");
            assert_eq!(synced_again.node_count, Some(1));

            // 3. Manual UA never falls back on 403.
            let manual_err = sync_with_publish(&state, manual_sub, |_input| async move {
                panic!("manual 403 must not publish");
            })
            .await
            .expect_err("manual UA 403 must fail immediately");
            assert_eq!(manual_err.code, "upstream_error");

            // 4. Auto mode stops immediately on 503 without trying other UAs.
            let err503 = sync_with_publish(&state, err503_sub, |_input| async move {
                panic!("503 must not publish");
            })
            .await
            .expect_err("503 must stop immediately in auto mode");
            assert_eq!(err503.code, "upstream_error");
        });

        server.join().unwrap();

        let recorded = seen_requests.lock().unwrap();
        let observed_uas: Vec<&str> = recorded.iter().map(|(_, ua, _)| ua.as_str()).collect();
        assert_eq!(
            observed_uas,
            vec![
                "Clash.Meta",
                "mihomo/1.19.28",
                "clash-verge/v2.2.3",
                "sing-box/1.11.0",
                "sing-box/1.11.0",
                "ManualOnly/1.0",
                "Clash.Meta",
            ]
        );
        assert_eq!(recorded[4].2.as_deref(), Some("\"sb-v1\""));
    }

    #[test]
    fn singbox_json_conversion_all_protocols_groups_detour_and_zero_rejection() {
        let sb_json = json!({
            "outbounds": [
                { "type": "direct", "tag": "DIRECT-OUT" },
                { "type": "block", "tag": "BLOCK-OUT" },
                { "type": "dns", "tag": "dns-out" },
                {
                    "type": "vless",
                    "tag": "VLESS-WS",
                    "server": "edge.example.com",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "cdn.example.net",
                        "alpn": ["http/1.1"],
                        "utls": { "enabled": true, "fingerprint": "chrome" }
                    },
                    "transport": {
                        "type": "ws",
                        "path": "/ws",
                        "max_early_data": 2048,
                        "headers": { "Host": "cdn.example.net", "X-Custom": "demo" }
                    }
                },
                {
                    "type": "vless",
                    "tag": "VLESS-REALITY",
                    "server": "198.51.100.10",
                    "server_port": 443,
                    "uuid": "22222222-2222-3333-4444-555555555555",
                    "flow": "xtls-rprx-vision",
                    "tls": {
                        "enabled": true,
                        "server_name": "reality.example.com",
                        "utls": { "enabled": true, "fingerprint": "firefox" },
                        "reality": {
                            "enabled": true,
                            "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                            "short_id": "01234567"
                        }
                    }
                },
                {
                    "type": "vless",
                    "tag": "VLESS-HU",
                    "server": "hu.example.com",
                    "server_port": 443,
                    "uuid": "33333333-2222-3333-4444-555555555555",
                    "tls": { "enabled": true, "server_name": "hu.example.com" },
                    "transport": { "type": "httpupgrade", "host": "hu.example.com", "path": "/up" }
                },
                {
                    "type": "hysteria2",
                    "tag": "HY2-01",
                    "server": "hy2.example.com",
                    "server_port": 8443,
                    "password": "hy2-secret-password",
                    "up_mbps": 50,
                    "down_mbps": 200,
                    "obfs": { "type": "salamander", "password": "obfs-secret" },
                    "tls": { "enabled": true, "server_name": "hy2.example.com", "insecure": true }
                },
                {
                    "type": "trojan",
                    "tag": "TROJAN-GRPC",
                    "server": "trojan.example.com",
                    "server_port": 443,
                    "password": "trojan-secret",
                    "tls": {
                        "enabled": true,
                        "server_name": "trojan.example.com",
                        "utls": { "enabled": true, "fingerprint": "safari" }
                    },
                    "transport": { "type": "grpc", "service_name": "tun-grpc" }
                },
                {
                    "type": "vmess",
                    "tag": "VMESS-WS",
                    "server": "vmess.example.com",
                    "server_port": 443,
                    "uuid": "44444444-2222-3333-4444-555555555555",
                    "security": "aes-128-gcm",
                    "tls": { "enabled": true, "server_name": "vmess.example.com" },
                    "transport": { "type": "ws", "path": "/vm", "headers": { "Host": "vmess.example.com" } }
                },
                {
                    "type": "shadowsocks",
                    "tag": "SS-01",
                    "server": "203.0.113.20",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "ss-password"
                },
                {
                    "type": "socks",
                    "tag": "LANDING-SOCKS",
                    "server": "198.51.100.50",
                    "server_port": 1080,
                    "username": "user",
                    "password": "pass",
                    "detour": "VLESS-WS"
                },
                {
                    "type": "socks",
                    "tag": "CYCLE-A",
                    "server": "198.51.100.51",
                    "server_port": 1080,
                    "detour": "CYCLE-B"
                },
                {
                    "type": "socks",
                    "tag": "CYCLE-B",
                    "server": "198.51.100.52",
                    "server_port": 1080,
                    "detour": "CYCLE-A"
                },
                {
                    "type": "urltest",
                    "tag": "Auto",
                    "outbounds": ["VLESS-WS", "VLESS-REALITY", "HY2-01"],
                    "url": "https://www.gstatic.com/generate_204",
                    "interval": "3m",
                    "tolerance": 50
                },
                {
                    "type": "selector",
                    "tag": "Proxy",
                    "outbounds": ["Auto", "VLESS-WS", "LANDING-SOCKS", "TROJAN-GRPC", "VMESS-WS", "SS-01", "DIRECT-OUT", "BLOCK-OUT"],
                    "default": "Auto"
                }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();

        // Plaintext auto detection.
        let parsed = parse_subscription_content(&sb_json, "auto").unwrap();
        assert_eq!(parsed.format, "sing-box-converted");

        // Base64 auto detection & explicit format.
        let encoded = general_purpose::STANDARD.encode(sb_json.as_bytes());
        let parsed_b64 = parse_subscription_content(&encoded, "auto").unwrap();
        assert_eq!(parsed_b64.format, "sing-box-base64-converted");
        assert_eq!(parsed_b64.content, parsed.content);

        let explicit = parse_subscription_content(&sb_json, "singbox").unwrap();
        assert_eq!(explicit.content, parsed.content);

        let outbounds = parsed.content["outbounds"].as_array().unwrap();
        let find_ob = |tag: &str| outbounds.iter().find(|o| o["tag"] == tag).unwrap();

        let vless_ws = find_ob("VLESS-WS");
        assert_eq!(vless_ws["protocol"]["type"], "vless");
        assert_eq!(vless_ws["protocol"]["ws"]["path"], "/ws?ed=2048");
        assert_eq!(vless_ws["protocol"]["ws"]["host"], "cdn.example.net");
        assert_eq!(vless_ws["protocol"]["ws"]["headers"]["X-Custom"], "demo");
        assert_eq!(vless_ws["protocol"]["tls"]["client_fingerprint"], "chrome");

        let vless_reality = find_ob("VLESS-REALITY");
        assert!(vless_reality["protocol"].get("tls").is_none());
        assert_eq!(
            vless_reality["protocol"]["reality"]["public_key"],
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        );
        assert_eq!(vless_reality["protocol"]["reality"]["short_id"], "01234567");
        assert_eq!(
            vless_reality["protocol"]["reality"]["client_fingerprint"],
            "firefox"
        );

        let vless_hu = find_ob("VLESS-HU");
        assert_eq!(vless_hu["protocol"]["http_upgrade"]["path"], "/up");
        assert_eq!(
            vless_hu["protocol"]["http_upgrade"]["host"],
            "hu.example.com"
        );

        let hy2 = find_ob("HY2-01");
        assert_eq!(hy2["protocol"]["type"], "hysteria2");
        assert_eq!(hy2["protocol"]["up_bps"], 50 * 125_000);
        assert_eq!(hy2["protocol"]["down_bps"], 200 * 125_000);
        assert_eq!(hy2["protocol"]["transport"]["obfs"]["type"], "salamander");
        assert_eq!(
            hy2["protocol"]["transport"]["obfs"]["password"],
            "obfs-secret"
        );

        let trojan = find_ob("TROJAN-GRPC");
        assert_eq!(trojan["protocol"]["type"], "trojan");
        assert_eq!(trojan["protocol"]["sni"], "trojan.example.com");
        assert_eq!(trojan["protocol"]["client_fingerprint"], "safari");
        assert_eq!(
            trojan["protocol"]["grpc"]["service_names"],
            json!(["tun-grpc"])
        );

        let vmess = find_ob("VMESS-WS");
        assert_eq!(vmess["protocol"]["type"], "vmess");
        assert_eq!(vmess["protocol"]["cipher"], "aes-128-gcm");
        assert_eq!(vmess["protocol"]["ws"]["path"], "/vm");

        let ss = find_ob("SS-01");
        assert_eq!(ss["protocol"]["type"], "shadowsocks");
        assert_eq!(ss["protocol"]["cipher"], "aes-256-gcm");

        // Detour converted into relay group + __landing leaf outbound; cycle broken cleanly.
        let landing_leaf = find_ob("LANDING-SOCKS__landing");
        assert_eq!(landing_leaf["protocol"]["type"], "socks5");

        let groups = parsed.content["outbound_groups"].as_array().unwrap();
        let relay = groups.iter().find(|g| g["tag"] == "LANDING-SOCKS").unwrap();
        assert_eq!(relay["type"], "relay");
        assert_eq!(
            relay["proxies"],
            json!(["VLESS-WS", "LANDING-SOCKS__landing"])
        );

        let auto_group = groups.iter().find(|g| g["tag"] == "Auto").unwrap();
        assert_eq!(auto_group["type"], "url_test");
        assert_eq!(auto_group["url"], "http://www.gstatic.com/generate_204");
        assert_eq!(auto_group["interval_seconds"], 180);
        assert_eq!(auto_group["tolerance_ms"], 50);

        let proxy_group = groups.iter().find(|g| g["tag"] == "Proxy").unwrap();
        assert_eq!(proxy_group["type"], "selector");
        assert_eq!(proxy_group["default"], "Auto");
        assert!(proxy_group["outbounds"]
            .as_array()
            .unwrap()
            .contains(&json!("direct")));
        assert!(proxy_group["outbounds"]
            .as_array()
            .unwrap()
            .contains(&json!("block")));

        // Converted config passes REAL Zero Core validation!
        let mut check_cfg = parsed.content.clone();
        ensure_clash_local_inbound(&mut check_cfg, None, "127.0.0.1", 7890).unwrap();
        zero_config::RuntimeConfig::parse(&check_cfg.to_string())
            .expect("converted sing-box config must pass Zero Core RuntimeConfig::parse");

        // Plaintext Zero JSON must STILL be rejected in auto mode!
        let zero_raw = r#"{"outbounds":[{"tag":"direct","protocol":{"type":"direct"}}],"route":{"final":{"type":"direct"}}}"#;
        let zero_err = parse_subscription_content(zero_raw, "auto").unwrap_err();
        assert!(
            zero_err
                .message
                .contains("plaintext Zero JSON subscriptions are not supported"),
            "unexpected error: {}",
            zero_err.message
        );
    }

    #[test]
    fn surge_ini_conversion_proxies_groups_and_invalid_line_tolerance() {
        let surge_ini = r#"
[General]
loglevel = notify

[Proxy]
DIRECT = direct
REJECT = reject
SS-HK = ss, 203.0.113.10, 8388, encrypt-method=aes-256-gcm, password=ss-pass
VMESS-JP = vmess, jp.example.com, 443, username=11111111-2222-3333-4444-555555555555, encrypt-method=auto, tls=true, sni=jp.example.com, ws=true, ws-path=/vm, ws-headers="Host:jp.example.com|X-Tag:demo"
TROJAN-SG = trojan, sg.example.com, 443, password=tj-pass, sni=sg.example.com, skip-cert-verify=true, grpc=true, grpc-service-name=svc-sg
VLESS-US = vless, 198.51.100.30, 443, username=22222222-2222-3333-4444-555555555555, flow=xtls-rprx-vision, sni=us.example.com, reality-base64-pubkey=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA, reality-hex-shortid=abcd1234
SOCKS-01 = socks5, 198.51.100.31, 1080, user1, pass1
SOCKS-TLS = socks5-tls, 198.51.100.32, 1081, username=user2, password=pass2
HTTP-01 = http, 198.51.100.33, 8080, huser, hpass
HTTPS-01 = https, 198.51.100.34, 8443, suser, spass
UNSUPPORTED-SNELL = snell, 198.51.100.35, 9000, psk=secret, version=4
MALFORMED-LINE-WITHOUT-EQUALS

[Proxy Group]
Auto = url-test, SS-HK, VMESS-JP, TROJAN-SG, url=https://www.gstatic.com/generate_204, interval=300, tolerance=60
Fallback = fallback, SS-HK, TROJAN-SG, url=http://www.gstatic.com/generate_204
AllHK = select, include-all-proxies=1, policy-regex-filter="HK|SG"
Proxy = select, Auto, Fallback, AllHK, VLESS-US, SOCKS-01, SOCKS-TLS, HTTP-01, HTTPS-01, DIRECT, REJECT
UnsupportedSsid = ssid, default=Proxy, "HomeWiFi"=DIRECT

[Rule]
DOMAIN-SUFFIX,example.com,Proxy
FINAL,Proxy
"#;

        let parsed = parse_subscription_content(surge_ini, "auto").unwrap();
        assert_eq!(parsed.format, "surge-converted");

        let explicit = parse_subscription_content(surge_ini, "surge").unwrap();
        assert_eq!(explicit.content, parsed.content);

        let encoded = general_purpose::STANDARD.encode(surge_ini.as_bytes());
        let parsed_b64 = parse_subscription_content(&encoded, "auto").unwrap();
        assert_eq!(parsed_b64.format, "surge-base64-converted");
        assert_eq!(parsed_b64.content, parsed.content);

        let outbounds = parsed.content["outbounds"].as_array().unwrap();
        let find_ob = |tag: &str| outbounds.iter().find(|o| o["tag"] == tag).unwrap();
        assert_eq!(find_ob("SS-HK")["protocol"]["type"], "shadowsocks");
        assert_eq!(find_ob("VMESS-JP")["protocol"]["type"], "vmess");
        assert_eq!(
            find_ob("VMESS-JP")["protocol"]["ws"]["host"],
            "jp.example.com"
        );
        assert_eq!(
            find_ob("VMESS-JP")["protocol"]["ws"]["headers"]["X-Tag"],
            "demo"
        );
        assert_eq!(find_ob("TROJAN-SG")["protocol"]["type"], "trojan");
        assert_eq!(find_ob("TROJAN-SG")["protocol"]["insecure"], true);
        assert_eq!(
            find_ob("TROJAN-SG")["protocol"]["grpc"]["service_names"],
            json!(["svc-sg"])
        );
        assert_eq!(find_ob("VLESS-US")["protocol"]["type"], "vless");
        assert_eq!(
            find_ob("VLESS-US")["protocol"]["reality"]["short_id"],
            "abcd1234"
        );
        assert_eq!(find_ob("SOCKS-01")["protocol"]["type"], "socks5");
        assert_eq!(find_ob("SOCKS-01")["protocol"]["username"], "user1");
        assert_eq!(find_ob("SOCKS-TLS")["protocol"]["type"], "socks5");
        assert_eq!(find_ob("SOCKS-TLS")["protocol"]["username"], "user2");
        assert_eq!(find_ob("HTTP-01")["protocol"]["type"], "http");
        assert_eq!(find_ob("HTTPS-01")["protocol"]["tls"], true);
        assert!(outbounds.iter().all(|o| o["tag"] != "UNSUPPORTED-SNELL"));

        let groups = parsed.content["outbound_groups"].as_array().unwrap();
        let auto_g = groups.iter().find(|g| g["tag"] == "Auto").unwrap();
        assert_eq!(auto_g["type"], "url_test");
        assert_eq!(auto_g["url"], "http://www.gstatic.com/generate_204");
        assert_eq!(auto_g["interval_seconds"], 300);
        assert_eq!(auto_g["tolerance_ms"], 60);
        let fallback_g = groups.iter().find(|g| g["tag"] == "Fallback").unwrap();
        assert_eq!(fallback_g["type"], "fallback");
        let all_hk = groups.iter().find(|g| g["tag"] == "AllHK").unwrap();
        assert_eq!(all_hk["outbounds"], json!(["SS-HK", "TROJAN-SG"]));
        assert!(groups.iter().all(|g| g["tag"] != "UnsupportedSsid"));
        assert_eq!(parsed.content["route"]["final"]["outbound"], "Proxy");

        // Zero-compatible Surge profile passes REAL Zero Core RuntimeConfig::parse.
        let surge_zero_compat = r#"
[Proxy]
SS-HK = ss, 203.0.113.10, 8388, encrypt-method=aes-256-gcm, password=ss-pass
TROJAN-SG = trojan, sg.example.com, 443, password=tj-pass, sni=sg.example.com

[Proxy Group]
Auto = url-test, SS-HK, TROJAN-SG, url=https://www.gstatic.com/generate_204, interval=300, tolerance=50
Proxy = select, Auto, SS-HK, TROJAN-SG, DIRECT

[Rule]
FINAL,Proxy
"#;
        let mut zero_check = parse_subscription_content(surge_zero_compat, "auto")
            .unwrap()
            .content;
        ensure_clash_local_inbound(&mut zero_check, None, "127.0.0.1", 7890).unwrap();
        zero_config::RuntimeConfig::parse(&zero_check.to_string())
            .expect("Zero-compatible Surge INI must pass Zero Core RuntimeConfig::parse");
    }

    #[tokio::test]
    async fn proxy_providers_default_public_only_policy_rejects_loopback_with_zero_connections() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();

        let yaml = format!(
            r#"
proxy-providers:
  LocalSecret:
    type: http
    url: "http://{addr}/internal"
proxy-groups:
  - name: "Proxy"
    type: select
    use:
      - LocalSecret
"#
        );
        let parsed = parse_subscription_content_with_options(&yaml, "clash", false).unwrap();
        let mut sub = subscription_with_target("sub-ssrf-provider", None);
        sub.format = "clash".into();
        sub.use_proxy = Some(false);
        sub.preserve_rules = Some(false);

        let state = AppState::with_domain_data(
            Default::default(),
            vec![],
            vec![sub.clone()],
            vec![],
            vec![],
        );
        let resolver = build_subscription_route_resolver_with_probes(
            Some(false),
            std::sync::Arc::new(|| None),
            std::sync::Arc::new(|_| None),
            std::sync::Arc::new(|_| None),
        );

        let err =
            prepare_parsed_subscription(&state, &sub, parsed, "Clash.Meta".into(), resolver, None)
                .await
                .expect_err(
                    "loopback proxy-provider must be rejected under default PublicOnly policy",
                );
        assert!(err.message.contains("无可用代理节点"));
        assert!(
            matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "loopback proxy-provider listener must receive 0 connections"
        );
    }

    #[test]
    fn incompatible_explicit_transports_never_downgrade_to_raw_tcp() {
        // 1. Clash: VLESS+REALITY+gRPC, VLESS+REALITY+WS, VLESS+REALITY+httpupgrade, unknown network
        let clash_mixed = r#"
proxies:
  - name: "Good-Reality-TCP"
    type: vless
    server: 198.51.100.10
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    network: tcp
    reality-opts:
      public-key: pubkey-demo
  - name: "Bad-Reality-GRPC"
    type: vless
    server: 198.51.100.11
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    network: grpc
    grpc-opts:
      grpc-service-name: svc
    reality-opts:
      public-key: pubkey-demo
  - name: "Bad-Reality-WS"
    type: vless
    server: 198.51.100.12
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    network: ws
    ws-opts:
      path: /ws
    reality-opts:
      public-key: pubkey-demo
  - name: "Bad-Unknown-KCP"
    type: vmess
    server: 198.51.100.13
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    network: kcp
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Good-Reality-TCP"
      - "Bad-Reality-GRPC"
      - "Bad-Reality-WS"
      - "Bad-Unknown-KCP"
"#;
        let parsed = parse_subscription_content_with_options(clash_mixed, "clash", false).unwrap();
        let tags = advanced::proxy_node_tags(&parsed.content);
        assert_eq!(tags, vec!["Good-Reality-TCP"]);

        // Only incompatible nodes -> explicit error (never 0-node success or raw TCP downgrade).
        let clash_only_bad = r#"
proxies:
  - name: "Only-Reality-GRPC"
    type: vless
    server: 198.51.100.11
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    network: grpc
    grpc-opts:
      grpc-service-name: svc
    reality-opts:
      public-key: pubkey-demo
"#;
        assert!(parse_subscription_content_with_options(clash_only_bad, "clash", false).is_err());

        // 2. sing-box: VLESS+REALITY+gRPC / VLESS+REALITY+WS / VMess+httpupgrade never downgrade to TCP.
        let sb_mixed = json!({
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                {
                    "type": "vless",
                    "tag": "SB-Good-Reality",
                    "server": "198.51.100.10",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "pubkey-demo" }
                    }
                },
                {
                    "type": "vless",
                    "tag": "SB-Bad-Reality-WS",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "pubkey-demo" }
                    },
                    "transport": { "type": "ws", "path": "/ws" }
                },
                {
                    "type": "vless",
                    "tag": "SB-Bad-Reality-GRPC",
                    "server": "198.51.100.12",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "pubkey-demo" }
                    },
                    "transport": { "type": "grpc", "service_name": "svc" }
                }
            ]
        })
        .to_string();
        let sb_parsed = parse_subscription_content(&sb_mixed, "sing-box").unwrap();
        assert_eq!(
            advanced::proxy_node_tags(&sb_parsed.content),
            vec!["SB-Good-Reality"]
        );

        let sb_only_bad = json!({
            "outbounds": [
                {
                    "type": "vless",
                    "tag": "SB-Only-Bad",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "pubkey-demo" }
                    },
                    "transport": { "type": "httpupgrade", "path": "/hu" }
                }
            ]
        })
        .to_string();
        assert!(parse_subscription_content(&sb_only_bad, "sing-box").is_err());

        // 3. URI list: vless REALITY + ws/grpc rejected explicitly.
        let bad_uri = "vless://11111111-2222-3333-4444-555555555555@198.51.100.10:443?security=reality&pbk=demo&type=grpc&serviceName=svc#BadURI";
        assert!(parse_subscription_content(bad_uri, "uri").is_err());
    }

    #[test]
    fn invalid_relay_chains_never_publish_bare_landing_nodes_across_clash_singbox_and_surge() {
        // 1. Clash: cyclic relay empties group -> rejected (never publishes bare landing node).
        let clash_cycle_empties_group = r#"
proxies:
  - name: "Normal-HK"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: "Landing-Cycle"
    type: ss
    server: 198.51.100.20
    port: 8388
    cipher: aes-256-gcm
    password: secret
    dialer-proxy: "Cycle-Group"
proxy-groups:
  - name: "Cycle-Group"
    type: select
    proxies:
      - "Landing-Cycle"
  - name: "Proxy"
    type: select
    proxies:
      - "Normal-HK"
      - "Cycle-Group"
"#;
        assert!(
            parse_subscription_content_with_options(clash_cycle_empties_group, "clash", false)
                .is_err()
        );

        // 2. Clash: cascading broken relay (A -> B -> Missing) drops both; never publishes either bare.
        let clash_cascade = r#"
proxies:
  - name: "Normal-HK"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: "Hop-B"
    type: ss
    server: 198.51.100.21
    port: 8388
    cipher: aes-256-gcm
    password: secret
    dialer-proxy: "Missing-Transit"
  - name: "Landing-A"
    type: ss
    server: 198.51.100.22
    port: 8388
    cipher: aes-256-gcm
    password: secret
    dialer-proxy: "Hop-B"
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Normal-HK"
      - "Hop-B"
      - "Landing-A"
"#;
        let parsed =
            parse_subscription_content_with_options(clash_cascade, "clash", false).unwrap();
        let tags = advanced::proxy_node_tags(&parsed.content);
        assert_eq!(tags, vec!["Normal-HK"]);
        let proxy_members = parsed.content["outbound_groups"][0]["outbounds"]
            .as_array()
            .unwrap();
        assert_eq!(proxy_members, &vec![json!("Normal-HK")]);

        // 3. Clash: MATCH targeting a failed relay node MUST fail (never fall back to direct).
        let clash_match_dropped = r#"
proxies:
  - name: "Normal-HK"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: "Landing-Broken"
    type: ss
    server: 198.51.100.22
    port: 8388
    cipher: aes-256-gcm
    password: secret
    dialer-proxy: "Does-Not-Exist"
rules:
  - MATCH,Landing-Broken
"#;
        assert!(
            parse_subscription_content_with_options(clash_match_dropped, "clash", true).is_err()
        );

        // 4. sing-box: detour pointing to missing transit on sole node -> rejected.
        let sb_broken_detour = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "SB-Landing",
                    "server": "198.51.100.30",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret",
                    "detour": "Missing-Hop"
                }
            ]
        })
        .to_string();
        assert!(parse_subscription_content(&sb_broken_detour, "sing-box").is_err());

        // 5. Surge: underlying-proxy pointing to missing hop when FINAL targets it -> rejected.
        let surge_broken_final = "\
[Proxy]
Good = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
Landing = ss, 198.51.100.31, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=MissingHop
[Rule]
FINAL,Landing
";
        assert!(parse_subscription_content(surge_broken_final, "surge").is_err());
    }

    #[test]
    fn clash_group_use_deduplication_and_strict_invalid_regex_rejection() {
        // 1. Invalid/unsupported filter regex on proxy-group MUST fail (never silently relax to match-all).
        let invalid_filter_yaml = r#"
proxies:
  - name: "HK-01"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: "US-01"
    type: ss
    server: 198.51.100.11
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-groups:
  - name: "Only-HK"
    type: select
    include-all-proxies: true
    filter: "(?!US)HK"
"#;
        assert!(
            parse_subscription_content_with_options(invalid_filter_yaml, "clash", false).is_err()
        );

        // 2. Unsupported large quantifier `{999}` MUST fail instead of being silently dropped.
        let huge_quant_yaml = invalid_filter_yaml.replace("(?!US)HK", "HK{999}");
        assert!(parse_subscription_content_with_options(&huge_quant_yaml, "clash", false).is_err());

        // 3. Duplicate `use` entries deduplicate before regex evaluation.
        let repeated_uses: Vec<Value> = (0..500).map(|_| json!("PoolA")).collect();
        let clash_root = json!({
            "proxies": [],
            "proxy-groups": [
                {
                    "name": "DedupGroup",
                    "type": "select",
                    "use": repeated_uses,
                    "filter": "HK{2}"
                }
            ]
        });
        let provider_nodes = vec![(
            "PoolA".to_string(),
            vec![
                ConvertedClashProxy {
                    tag: "HKK-01".to_string(),
                    outbound: json!({
                        "tag": "HKK-01",
                        "protocol": { "type": "direct" }
                    }),
                    dialer_proxy: None,
                },
                ConvertedClashProxy {
                    tag: "HK-01".to_string(),
                    outbound: json!({
                        "tag": "HK-01",
                        "protocol": { "type": "direct" }
                    }),
                    dialer_proxy: None,
                },
            ],
        )];
        let (converted, _) =
            convert_clash_to_zero_with_providers(&clash_root, false, &provider_nodes).unwrap();
        assert_eq!(
            converted["outbound_groups"][0]["outbounds"],
            json!(["HKK-01"])
        );

        // 4. Surge invalid policy-regex-filter MUST fail (never silently relax).
        let surge_invalid_regex = "\
[Proxy]
HK-1 = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
US-1 = ss, 198.51.100.11, 8388, encrypt-method=aes-256-gcm, password=secret
[Proxy Group]
OnlyHK = select, include-all-proxies=1, policy-regex-filter=(?!US)HK
";
        assert!(parse_subscription_content(surge_invalid_regex, "surge").is_err());
    }

    #[test]
    fn unmirrored_mrs_rule_provider_fails_when_preserve_rules_true_and_skips_only_when_false() {
        let yaml_with_unmirrored_mrs = r#"
proxies:
  - name: "HK-1"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "HK-1"
rule-providers:
  private_ads:
    type: http
    behavior: domain
    format: mrs
    url: "https://private.example.com/rules/ads.mrs"
rules:
  - RULE-SET,private_ads,REJECT
  - MATCH,Proxy
"#;
        // preserve_rules = true MUST reject so REJECT rules are never silently dropped into MATCH,Proxy.
        let err = parse_subscription_content_with_options(yaml_with_unmirrored_mrs, "clash", true)
            .expect_err("unmirrored referenced .mrs must fail when preserve_rules=true");
        assert!(
            err.message.contains("private_ads") && err.message.contains(".mrs"),
            "unexpected error: {}",
            err.message
        );

        // preserve_rules = false explicitly strips rules and succeeds cleanly.
        let stripped =
            parse_subscription_content_with_options(yaml_with_unmirrored_mrs, "clash", false)
                .unwrap();
        assert!(stripped.rule_providers.is_empty());
        assert!(stripped.content.pointer("/route/rules").is_none());
    }

    #[test]
    fn manual_znet_sink_ua_never_falls_back_and_auto_ua_retries_204_empty_and_non_utf8() {
        const CHILD: &str = "ZNET_TEST_A06_A07_UA";
        if std::env::var_os(CHILD).is_none() {
            let dir = tempfile::tempdir().unwrap();
            let name = std::thread::current().name().unwrap().to_owned();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, "1")
                .env("ZNET_SINK_DATA_DIR", dir.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }

        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let valid_clash = "proxies:\n  - {name: HK-OK, type: ss, server: 198.51.100.10, port: 8388, cipher: aes-256-gcm, password: secret}\n";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_uas: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_for_server = seen_uas.clone();

        // 1 request for manual ZNet-Sink/0.0.3 (403 -> must NOT fallback)
        // + 4 requests for auto UA:
        //   attempt 0 (Clash.Meta) -> 204 No Content
        //   attempt 1 (mihomo/1.19.28) -> 200 empty body
        //   attempt 2 (clash-verge/v2.2.3) -> 200 non-UTF-8 bytes
        //   attempt 3 (sing-box/1.11.0) -> 200 valid Clash YAML
        let server = std::thread::spawn(move || {
            for _ in 0..5 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                let _ = reader.read_line(&mut req_line);
                let path = req_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                let mut ua = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("user-agent") {
                            ua = v.trim().to_string();
                        }
                    }
                }
                seen_for_server
                    .lock()
                    .unwrap()
                    .push((path.clone(), ua.clone()));

                if path == "/manual" {
                    let _ = stream.write_all(
                        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nforbidden",
                    );
                } else if ua == "Clash.Meta" {
                    let _ =
                        stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                } else if ua == "mihomo/1.19.28" {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                } else if ua == "clash-verge/v2.2.3" {
                    let header =
                        b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(header);
                    let _ = stream.write_all(&[0xff, 0xfe, 0x80, 0x81]);
                } else {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        valid_clash.len(),
                        valid_clash
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let dir = crate::services::data_dir().unwrap();
        let mut manual_znet = subscription_with_target("sub-manual-znet", None);
        manual_znet.url = format!("http://{addr}/manual");
        manual_znet.format = "auto".into();
        manual_znet.user_agent = Some("ZNet-Sink/0.0.3".into());
        manual_znet.use_proxy = Some(false);

        let mut auto_sub = subscription_with_target("sub-auto-204-utf8", None);
        auto_sub.url = format!("http://{addr}/auto");
        auto_sub.format = "auto".into();
        auto_sub.user_agent = None;
        auto_sub.use_proxy = Some(false);

        let subs = vec![manual_znet.clone(), auto_sub.clone()];
        crate::services::app_database::save_domain_data(&dir, &[], &subs).unwrap();
        let state = AppState::with_domain_data(Default::default(), vec![], subs, vec![], vec![]);

        tauri::async_runtime::block_on(async {
            // 1. Explicit manual `ZNet-Sink/0.0.3` fails immediately on 403 without fallback.
            let err = sync_with_publish(&state, manual_znet, |_input| async move {
                panic!("manual ZNet-Sink UA must not fall back");
            })
            .await
            .expect_err("manual ZNet-Sink/0.0.3 must stop on 403");
            assert_eq!(err.code, "upstream_error");

            // 2. Auto mode falls back across 204, 200 empty, and 200 non-UTF-8 and succeeds on attempt 3.
            let synced = sync_with_publish(&state, auto_sub, |input| {
                let state = &state;
                let dir = &dir;
                async move {
                    let prev = lock(state.proxy_configs(), "proxy_config")?.clone();
                    let (next, profile) = proxy_config::build_upsert_profiles(&prev, input)?;
                    domain_store::save_proxy_configs_to_dir(dir, &next)?;
                    *lock(state.proxy_configs(), "proxy_config")? = next;
                    Ok(profile)
                }
            })
            .await
            .expect("auto UA fallback must recover from 204, empty body, and non-UTF-8");
            assert_eq!(synced.node_count, Some(1));
        });

        server.join().unwrap();
        let observed = seen_uas.lock().unwrap();
        assert_eq!(
            *observed,
            vec![
                ("/manual".to_string(), "ZNet-Sink/0.0.3".to_string()),
                ("/auto".to_string(), "Clash.Meta".to_string()),
                ("/auto".to_string(), "mihomo/1.19.28".to_string()),
                ("/auto".to_string(), "clash-verge/v2.2.3".to_string()),
                ("/auto".to_string(), "sing-box/1.11.0".to_string()),
            ]
        );
    }

    #[test]
    fn cross_origin_redirect_304_is_rejected_and_does_not_advance_subscription_sync() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let target_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target_url = format!("http://{}/feed", target_listener.local_addr().unwrap());
        let target_server = std::thread::spawn(move || {
            let (mut stream, _) = target_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n");
        });

        let origin_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_url = format!("http://{}/feed", origin_listener.local_addr().unwrap());
        let loc = target_url.clone();
        let origin_server = std::thread::spawn(move || {
            let (mut stream, _) = origin_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(resp.as_bytes());
        });

        let manager = znet_client_core::capability::Manager::default();
        let resolver: RouteResolver = std::sync::Arc::new(|_| {
            Ok(znet_client_capabilities::network::HopRoute::Static(
                znet_client_capabilities::network::Route::Direct,
            ))
        });
        let validators = znet_client_capabilities::network::Validators {
            etag: Some("\"v1\"".to_string()),
            last_modified: None,
        };
        let err = match fetch_subscription_attempt_blocking_with_route_and_headers(
            &manager,
            &origin_url,
            "ZNet-Sink/test",
            &validators,
            &std::collections::BTreeMap::new(),
            &resolver,
            None,
            znet_client_capabilities::network::TargetAddressPolicy::Any,
        ) {
            Ok(_) => panic!("cross-origin 304 without conditional headers must be rejected"),
            Err(err) => err,
        };
        assert_eq!(err.error.code, "upstream_error");
        assert_eq!(err.http_status, Some(304));
        assert!(!err.retryable_body_failure);

        origin_server.join().unwrap();
        target_server.join().unwrap();
    }

    #[test]
    fn file_logs_redact_mrs_urls_queries_and_manual_ua_and_cross_origin_derived_uses_default_ua() {
        // 1. Unit checks for mirror URL query/credential stripping & cross-origin derived UA.
        let (clean_mirror, strategy) = resolve_known_mrs_yaml_mirror(
            "https://user:secretpass@raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.mrs?token=TOP_SECRET_QUERY#frag",
        )
        .expect("MetaCubeX geo mirror must resolve");
        assert_eq!(
            clean_mirror,
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.yaml"
        );
        assert_eq!(strategy, "metacubex_geo_yaml");
        assert!(!clean_mirror.contains("secretpass"));
        assert!(!clean_mirror.contains("TOP_SECRET_QUERY"));

        let mut manual_sub = subscription_with_target("sub-ua-redaction", None);
        manual_sub.url = "https://sub.primary.example/feed".into();
        manual_sub.user_agent = Some("SecretManualTokenUA/9.9".into());
        assert_eq!(
            derived_request_user_agent(
                &manual_sub,
                "SecretManualTokenUA/9.9",
                "https://cdn.thirdparty.example/rules.yaml"
            ),
            DEFAULT_USER_AGENT
        );
        assert_eq!(
            derived_request_user_agent(
                &manual_sub,
                "SecretManualTokenUA/9.9",
                "https://sub.primary.example/provider.yaml"
            ),
            "SecretManualTokenUA/9.9"
        );
        assert_eq!(
            log_safe_resolved_user_agent(
                manual_sub.user_agent.as_deref(),
                "SecretManualTokenUA/9.9"
            ),
            "manual"
        );
        assert_eq!(
            log_safe_resolved_user_agent(None, "sing-box/1.11.0"),
            "sing-box/1.11.0"
        );

        // 2. End-to-end file_logger output check in an isolated child process.
        const CHILD: &str = "ZNET_TEST_A14_LOG_REDACTION";
        if std::env::var_os(CHILD).is_none() {
            let dir = tempfile::tempdir().unwrap();
            let name = std::thread::current().name().unwrap().to_owned();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, "1")
                .env("ZNET_SINK_DATA_DIR", dir.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }

        use std::io::{Read, Write};
        use std::net::TcpListener;

        crate::services::file_logger::init();
        let dir = crate::services::data_dir().unwrap();

        let clash_with_secret_mrs = r#"
proxies:
  - name: "HK-1"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "HK-1"
rule-providers:
  "https://secret-tag.example/cn.mrs?token=TAG_TOKEN_LEAK_CANARY":
    type: http
    behavior: domain
    format: mrs
    url: "https://user:secretpass@raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.mrs?token=SUPER_SECRET_QUERY#frag"
  "https://unmirrored-tag.example/custom.mrs?token=UNMIRRORED_TAG_CANARY":
    type: http
    behavior: domain
    format: mrs
    url: "https://custom.example/unmirrored.mrs?token=UNMIRRORED_URL_SECRET"
rules:
  - RULE-SET,https://secret-tag.example/cn.mrs?token=TAG_TOKEN_LEAK_CANARY,DIRECT
  - RULE-SET,https://unmirrored-tag.example/custom.mrs?token=UNMIRRORED_TAG_CANARY,DIRECT
  - MATCH,Proxy
"#;
        let _ = parse_subscription_content_with_options(clash_with_secret_mrs, "clash", true);

        // Trigger subscription.user_agent.resolved with a manual custom UA.
        let valid_clash = "proxies:\n  - {name: HK-1, type: ss, server: 198.51.100.10, port: 8388, cipher: aes-256-gcm, password: secret}\n";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                valid_clash.len(),
                valid_clash
            );
            let _ = stream.write_all(resp.as_bytes());
        });

        let mut sub = subscription_with_target("sub-log-audit", None);
        sub.url = format!("http://{addr}/sub?token=SUB_QUERY_SECRET");
        sub.format = "clash".into();
        sub.user_agent = Some("SecretManualTokenUA/9.9".into());
        sub.use_proxy = Some(false);
        crate::services::app_database::save_domain_data(&dir, &[], &[sub.clone()]).unwrap();
        let state = AppState::with_domain_data(
            Default::default(),
            vec![],
            vec![sub.clone()],
            vec![],
            vec![],
        );

        tauri::async_runtime::block_on(async {
            let _ = sync_with_publish(&state, sub, |input| {
                let state = &state;
                let dir = &dir;
                async move {
                    let prev = lock(state.proxy_configs(), "proxy_config")?.clone();
                    let (next, profile) = proxy_config::build_upsert_profiles(&prev, input)?;
                    domain_store::save_proxy_configs_to_dir(dir, &next)?;
                    *lock(state.proxy_configs(), "proxy_config")? = next;
                    Ok(profile)
                }
            })
            .await
            .unwrap();
        });
        server.join().unwrap();

        let log_path = dir.join("logs").join("gui.log.jsonl");
        let log_contents = std::fs::read_to_string(&log_path).unwrap();
        assert!(log_contents.contains("\"mirrorStrategy\":\"metacubex_geo_yaml\""));
        assert!(log_contents.contains("\"status\":\"mirrored\""));
        assert!(log_contents.contains("\"status\":\"unmirrored\""));
        assert!(log_contents.contains("\"ruleSetTagHash\""));
        assert!(log_contents.contains("\"userAgent\":\"manual\""));
        assert!(!log_contents.contains("\"ruleSetTag\""));
        assert!(!log_contents.contains("TAG_TOKEN_LEAK_CANARY"));
        assert!(!log_contents.contains("UNMIRRORED_TAG_CANARY"));
        assert!(!log_contents.contains("UNMIRRORED_URL_SECRET"));
        assert!(!log_contents.contains("secret-tag.example"));
        assert!(!log_contents.contains("unmirrored-tag.example"));
        assert!(!log_contents.contains("SUPER_SECRET_QUERY"));
        assert!(!log_contents.contains("SUB_QUERY_SECRET"));
        assert!(!log_contents.contains("secretpass"));
        assert!(!log_contents.contains("SecretManualTokenUA"));
        assert!(!log_contents.contains("sourceUrl"));
        assert!(!log_contents.contains("mirrorUrl"));
        assert!(!log_contents.contains("raw.githubusercontent.com"));
    }

    #[test]
    fn singbox_and_surge_reject_skipped_or_broken_explicit_default_outbounds() {
        // 1. sing-box: route.final points to an incompatible skipped node while another valid node exists -> rejected.
        let sb_final_skipped = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "Skipped-Reality-WS",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" }
                    },
                    "transport": { "type": "ws", "path": "/ws" }
                }
            ],
            "route": { "final": "Skipped-Reality-WS" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_final_skipped, "sing-box").is_err(),
            "sing-box explicit route.final targeting skipped incompatible node must fail"
        );

        // 2. sing-box: route.final points to a skipped incompatible node with detour -> rejected.
        let sb_final_skipped_detour = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "Skipped-Detour-Reality-WS",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "detour": "Good-SS",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" }
                    },
                    "transport": { "type": "ws", "path": "/ws" }
                }
            ],
            "route": { "final": "Skipped-Detour-Reality-WS" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_final_skipped_detour, "sing-box").is_err(),
            "sing-box explicit route.final targeting skipped detour node must fail"
        );

        // 3. sing-box: selector group explicit default points to a skipped incompatible node -> rejected.
        let sb_group_default_skipped = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "Skipped-Reality-WS",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" }
                    },
                    "transport": { "type": "ws", "path": "/ws" }
                },
                {
                    "type": "selector",
                    "tag": "Proxy",
                    "outbounds": ["Skipped-Reality-WS", "Good-SS"],
                    "default": "Skipped-Reality-WS"
                }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_group_default_skipped, "sing-box").is_err(),
            "sing-box selector explicit default targeting skipped node must fail"
        );

        // 4. sing-box: omitting route.final still derives fallback cleanly.
        let sb_no_final = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                }
            ]
        })
        .to_string();
        let sb_ok = parse_subscription_content(&sb_no_final, "sing-box").unwrap();
        assert_eq!(sb_ok.content["route"]["final"]["outbound"], "Good-SS");

        // 5. Surge: FINAL points to skipped unsupported proxy (snell) -> rejected.
        let surge_final_skipped_snell = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
Skipped-Snell = snell, 198.51.100.20, 9000, psk=secret, version=4
[Rule]
FINAL,Skipped-Snell
";
        assert!(
            parse_subscription_content(surge_final_skipped_snell, "surge").is_err(),
            "Surge explicit FINAL targeting skipped snell node must fail"
        );

        // 6. Surge: FINAL points to skipped incompatible VLESS+REALITY+WS with underlying-proxy -> rejected.
        let surge_final_skipped_vless = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
Skipped-Reality = vless, 198.51.100.21, 443, username=11111111-2222-3333-4444-555555555555, ws=true, ws-path=/ws, reality-base64-pubkey=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA, underlying-proxy=Good-SS
[Rule]
FINAL,Skipped-Reality
";
        assert!(
            parse_subscription_content(surge_final_skipped_vless, "surge").is_err(),
            "Surge explicit FINAL targeting skipped incompatible VLESS+REALITY+WS node must fail"
        );

        // 7. Surge: omitting FINAL still derives fallback cleanly.
        let surge_no_final = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
";
        let surge_ok = parse_subscription_content(surge_no_final, "surge").unwrap();
        assert_eq!(surge_ok.content["route"]["final"]["outbound"], "Good-SS");
    }

    #[test]
    fn clash_rejects_non_string_filter_and_exclude_filter_values_instead_of_relaxing() {
        let base_proxies = r#"
proxies:
  - name: "HK-01"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: "US-01"
    type: ss
    server: 198.51.100.11
    port: 8388
    cipher: aes-256-gcm
    password: secret
"#;

        // 1. proxy-groups: Sequence / Number / Bool / Mapping filter & exclude-filter MUST fail.
        for bad_group_field in [
            "filter: [HK, US]",
            "filter: 123",
            "filter: true",
            "filter: { match: HK }",
            "exclude-filter: 123",
            "exclude-filter: [US]",
            "exclude_filter: false",
        ] {
            let yaml = format!(
                "{base_proxies}proxy-groups:\n  - name: \"Proxy\"\n    type: select\n    include-all-proxies: true\n    {bad_group_field}\n"
            );
            let err = parse_subscription_content_with_options(&yaml, "clash", false).expect_err(
                &format!("non-string proxy-group {bad_group_field} must fail"),
            );
            assert_eq!(err.code, "invalid_argument");
        }

        // 2. proxy-providers: Sequence / Number filter & exclude-filter MUST fail.
        for bad_provider_field in [
            "filter: [HK]",
            "exclude-filter: 123",
            "exclude_filter: { bad: true }",
        ] {
            let yaml = format!(
                "proxy-providers:\n  SubA:\n    type: http\n    url: https://provider.example.com/list.yaml\n    {bad_provider_field}\nproxy-groups:\n  - name: \"Proxy\"\n    type: select\n    use:\n      - SubA\n"
            );
            let err = parse_subscription_content_with_options(&yaml, "clash", false).expect_err(
                &format!("non-string proxy-provider {bad_provider_field} must fail"),
            );
            assert_eq!(err.code, "invalid_argument");
        }

        // 3. Explicit YAML null remains allowed as unset filter.
        let null_filter_yaml = format!(
            "{base_proxies}proxy-groups:\n  - name: \"Proxy\"\n    type: select\n    include-all-proxies: true\n    filter: null\n    exclude-filter: null\n"
        );
        let parsed = parse_subscription_content_with_options(&null_filter_yaml, "clash", false)
            .expect("explicit YAML null filter must be treated as unset");
        assert_eq!(
            parsed.content["outbound_groups"][0]["outbounds"],
            json!(["HK-01", "US-01"])
        );
    }

    #[tokio::test]
    async fn auto_ua_fallback_succeeds_after_204_or_empty_200_with_empty_etag() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let valid_clash = "proxies:\n  - {name: HK-1, type: ss, server: 198.51.100.10, port: 8388, cipher: aes-256-gcm, password: secret}\n";

        for (case_name, first_response) in [
            (
                "204-empty-etag",
                "HTTP/1.1 204 No Content\r\nETag:\r\nConnection: close\r\n\r\n",
            ),
            (
                "200-empty-body-empty-etag",
                "HTTP/1.1 200 OK\r\nETag:\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ),
            (
                "204-quoted-empty-etag",
                "HTTP/1.1 204 No Content\r\nETag: \"\"\r\nConnection: close\r\n\r\n",
            ),
            (
                "200-empty-body-quoted-empty-etag",
                "HTTP/1.1 200 OK\r\nETag: \"\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let first_resp = first_response.to_string();
            let second_body = valid_clash.to_string();
            let seen_uas = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let seen_uas_server = seen_uas.clone();

            let server = std::thread::spawn(move || {
                for turn in 0..2 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap();
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let ua = req
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.eq_ignore_ascii_case("user-agent")
                                .then(|| v.trim().to_string())
                        })
                        .unwrap_or_default();
                    seen_uas_server.lock().unwrap().push(ua);
                    if turn == 0 {
                        let _ = stream.write_all(first_resp.as_bytes());
                    } else {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nETag: \"v-ok\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            second_body.len(),
                            second_body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                }
            });

            let dir = tempfile::tempdir().unwrap();
            let mut sub = subscription_with_target(&format!("sub-a07-{case_name}"), None);
            sub.url = format!("http://{addr}/sub");
            sub.format = "auto".into();
            sub.user_agent = None; // Auto UA mode
            sub.use_proxy = Some(false);
            crate::services::app_database::save_domain_data(dir.path(), &[], &[sub.clone()])
                .unwrap();
            let state = AppState::with_domain_data(
                Default::default(),
                vec![],
                vec![sub.clone()],
                vec![],
                vec![],
            );

            let synced = sync_with_publish(&state, sub, |input| {
                let state = &state;
                let dir_path = dir.path().to_path_buf();
                async move {
                    let prev = lock(state.proxy_configs(), "proxy_config")?.clone();
                    let (next, profile) = proxy_config::build_upsert_profiles(&prev, input)?;
                    domain_store::save_proxy_configs_to_dir(&dir_path, &next)?;
                    *lock(state.proxy_configs(), "proxy_config")? = next;
                    Ok(profile)
                }
            })
            .await
            .unwrap_or_else(|e| {
                panic!(
                    "case {case_name} must fall back to next UA and succeed: {}",
                    e.message
                )
            });

            server.join().unwrap();
            assert_eq!(synced.node_count, Some(1), "case {case_name}");
            let uas = seen_uas.lock().unwrap().clone();
            assert_eq!(uas.len(), 2, "case {case_name} should attempt 2 UAs");
            assert_ne!(
                uas[0], uas[1],
                "case {case_name} must switch UA on fallback"
            );
        }

        // Non-empty 200 body with empty ETag header is still rejected when adopting validators.
        let bad_etag_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let bad_etag_url = format!("http://{}/sub", bad_etag_listener.local_addr().unwrap());
        let body = valid_clash.to_string();
        let bad_etag_server = std::thread::spawn(move || {
            let (mut stream, _) = bad_etag_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nETag:\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        });
        let manager = znet_client_core::capability::Manager::default();
        let resolver: RouteResolver = std::sync::Arc::new(|_| {
            Ok(znet_client_capabilities::network::HopRoute::Static(
                znet_client_capabilities::network::Route::Direct,
            ))
        });
        let err = match fetch_subscription_attempt_with_policy(
            manager,
            bad_etag_url,
            "ZNet-Sink/test".into(),
            Default::default(),
            std::collections::BTreeMap::new(),
            resolver,
            None,
            znet_client_capabilities::network::TargetAddressPolicy::Any,
        )
        .await
        {
            Ok(_) => panic!("non-empty 200 with empty ETag header must be rejected"),
            Err(err) => err,
        };
        assert_eq!(err.error.code, "invalid_argument");
        assert!(!err.retryable_body_failure);
        bad_etag_server.join().unwrap();
    }

    #[test]
    fn singbox_and_surge_reject_skipped_builtin_name_overrides_and_empty_or_non_string_defaults() {
        // 1. sing-box: explicitly declared proxy named DIRECT/BLOCK/REJECT that is skipped must NOT
        // silently resolve to built-in direct/block when referenced by route.final or selector.default.
        let sb_skipped_direct_final = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "DIRECT",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555"
                }
            ],
            "route": { "final": "DIRECT" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_skipped_direct_final, "sing-box").is_err(),
            "sing-box route.final targeting skipped DIRECT proxy must not fall back to built-in direct"
        );

        let sb_skipped_reject_final = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "REJECT",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": {
                        "enabled": true,
                        "server_name": "www.example.com",
                        "reality": { "enabled": true, "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" }
                    },
                    "transport": { "type": "ws", "path": "/ws" }
                }
            ],
            "route": { "final": "REJECT" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_skipped_reject_final, "sing-box").is_err(),
            "sing-box route.final targeting skipped REJECT proxy must not fall back to built-in block"
        );

        let sb_skipped_direct_selector_default = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "DIRECT",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555"
                },
                {
                    "type": "selector",
                    "tag": "Proxy",
                    "outbounds": ["DIRECT", "Good-SS"],
                    "default": "DIRECT"
                }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_skipped_direct_selector_default, "sing-box").is_err(),
            "sing-box selector.default targeting skipped DIRECT proxy must not fall back to built-in direct"
        );

        // 2. sing-box: non-string or empty route.final and selector.default must fail instead of auto-deriving.
        for bad_final in [
            json!(""),
            json!("   "),
            json!(["Good-SS"]),
            json!(123),
            json!(true),
            json!(null),
        ] {
            let payload = json!({
                "outbounds": [
                    {
                        "type": "shadowsocks",
                        "tag": "Good-SS",
                        "server": "198.51.100.10",
                        "server_port": 8388,
                        "method": "aes-256-gcm",
                        "password": "secret"
                    }
                ],
                "route": { "final": bad_final }
            })
            .to_string();
            assert!(
                parse_subscription_content(&payload, "sing-box").is_err(),
                "sing-box invalid route.final={bad_final} must be rejected"
            );
        }

        for bad_default in [
            json!(""),
            json!("   "),
            json!(["Good-SS"]),
            json!(42),
            json!(false),
        ] {
            let payload = json!({
                "outbounds": [
                    {
                        "type": "shadowsocks",
                        "tag": "Good-SS",
                        "server": "198.51.100.10",
                        "server_port": 8388,
                        "method": "aes-256-gcm",
                        "password": "secret"
                    },
                    {
                        "type": "selector",
                        "tag": "Proxy",
                        "outbounds": ["Good-SS"],
                        "default": bad_default
                    }
                ],
                "route": { "final": "Proxy" }
            })
            .to_string();
            assert!(
                parse_subscription_content(&payload, "sing-box").is_err(),
                "sing-box invalid selector.default={bad_default} must be rejected"
            );
        }

        // Control: undeclared DIRECT in sing-box route.final still resolves to built-in direct.
        let sb_builtin_direct = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                }
            ],
            "route": { "final": "DIRECT" }
        })
        .to_string();
        let sb_builtin_ok = parse_subscription_content(&sb_builtin_direct, "sing-box").unwrap();
        assert_eq!(
            sb_builtin_ok.content["route"]["final"]["outbound"],
            "direct"
        );

        // 3. Surge: skipped proxy named DIRECT/REJECT must NOT fall back to built-in direct/block.
        let surge_skipped_direct = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
DIRECT = snell, 198.51.100.20, 9000, psk=secret, version=4
[Rule]
FINAL,DIRECT
";
        assert!(
            parse_subscription_content(surge_skipped_direct, "surge").is_err(),
            "Surge FINAL,DIRECT with skipped DIRECT proxy must not fall back to built-in direct"
        );

        let surge_skipped_reject = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
REJECT = snell, 198.51.100.20, 9000, psk=secret, version=4
[Rule]
FINAL,REJECT
";
        assert!(
            parse_subscription_content(surge_skipped_reject, "surge").is_err(),
            "Surge FINAL,REJECT with skipped REJECT proxy must not fall back to built-in block"
        );

        // 4. Surge: empty FINAL rules must fail instead of falling back to auto-derivation.
        for empty_final_rule in ["FINAL,", "FINAL,   ", "FINAL", "FINAL,,dns-failed"] {
            let surge_empty_final = format!(
                "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
[Rule]
{empty_final_rule}
"
            );
            assert!(
                parse_subscription_content(&surge_empty_final, "surge").is_err(),
                "Surge empty final rule '{empty_final_rule}' must be rejected"
            );
        }

        // Control: undeclared DIRECT in Surge FINAL still resolves to built-in direct.
        let surge_builtin_direct = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
[Rule]
FINAL,DIRECT
";
        let surge_builtin_ok = parse_subscription_content(surge_builtin_direct, "surge").unwrap();
        assert_eq!(
            surge_builtin_ok.content["route"]["final"]["outbound"],
            "direct"
        );
    }

    #[test]
    fn singbox_rejects_typeless_skipped_tag_fallback_and_invalid_default_on_memberless_selector() {
        // A-03(a) 1: outbound with explicit tag "REJECT" and missing/invalid type must be recorded
        // in skipped_outbound_tags so route.final: "REJECT" does NOT fall back to built-in block.
        for bad_outbound in [
            json!({ "tag": "REJECT" }),
            json!({ "tag": "REJECT", "type": "" }),
            json!({ "tag": "REJECT", "type": 123 }),
        ] {
            let payload = json!({
                "outbounds": [
                    {
                        "type": "shadowsocks",
                        "tag": "Good-SS",
                        "server": "198.51.100.10",
                        "server_port": 8388,
                        "method": "aes-256-gcm",
                        "password": "secret"
                    },
                    bad_outbound
                ],
                "route": { "final": "REJECT" }
            })
            .to_string();
            assert!(
                parse_subscription_content(&payload, "sing-box").is_err(),
                "typeless/invalid-type REJECT outbound must block route.final fallback to built-in block"
            );
        }

        // A-03(a) 2: selector missing `outbounds` or with empty `outbounds: []` must still reject
        // invalid explicit `default` (empty string, non-string, or unresolvable string).
        for bad_selector in [
            json!({ "type": "selector", "tag": "Proxy", "default": "" }),
            json!({ "type": "selector", "tag": "Proxy", "default": "   " }),
            json!({ "type": "selector", "tag": "Proxy", "default": 42 }),
            json!({ "type": "selector", "tag": "Proxy", "default": false }),
            json!({ "type": "selector", "tag": "Proxy", "default": "Good-SS" }),
            json!({ "type": "selector", "tag": "Proxy", "outbounds": [], "default": "" }),
            json!({ "type": "selector", "tag": "Proxy", "outbounds": [], "default": ["Good-SS"] }),
            json!({ "type": "selector", "tag": "Proxy", "outbounds": [], "default": "Good-SS" }),
        ] {
            let payload = json!({
                "outbounds": [
                    {
                        "type": "shadowsocks",
                        "tag": "Good-SS",
                        "server": "198.51.100.10",
                        "server_port": 8388,
                        "method": "aes-256-gcm",
                        "password": "secret"
                    },
                    bad_selector
                ],
                "route": { "final": "Good-SS" }
            })
            .to_string();
            assert!(
                parse_subscription_content(&payload, "sing-box").is_err(),
                "memberless/empty selector with explicit default must fail instead of masking default"
            );
        }
    }

    #[test]
    fn singbox_and_surge_prescan_skipped_groups_before_resolving_earlier_group_refs() {
        // A-03(b) 1: sing-box earlier group referencing `direct` must NOT fall back to built-in
        // direct when a LATER group declares reserved tag `direct`.
        let sb_later_reserved_group = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "selector",
                    "tag": "Proxy",
                    "outbounds": ["direct", "Good-SS"]
                },
                {
                    "type": "selector",
                    "tag": "direct",
                    "outbounds": ["Good-SS"]
                }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();
        let sb_parsed = parse_subscription_content(&sb_later_reserved_group, "sing-box")
            .expect("Proxy still retains Good-SS while rejecting skipped direct group ref");
        assert_eq!(
            sb_parsed.content["outbound_groups"][0]["outbounds"],
            json!(["Good-SS"]),
            "earlier group must not resolve `direct` to built-in direct when a later group is named `direct`"
        );

        let sb_later_reserved_group_default = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "selector",
                    "tag": "Proxy",
                    "outbounds": ["direct", "Good-SS"],
                    "default": "direct"
                },
                {
                    "type": "selector",
                    "tag": "direct",
                    "outbounds": ["Good-SS"]
                }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_later_reserved_group_default, "sing-box").is_err(),
            "earlier selector default targeting later reserved-name `direct` group must fail"
        );

        // A-03(b) 2: sing-box skipped uppercase `DIRECT` proxy must also block lowercase `direct`
        // (verifying built-in `direct` placeholder is not seeded into known_tags).
        let sb_skipped_upper_direct_lower_ref = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "DIRECT",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555"
                }
            ],
            "route": { "final": "direct" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_skipped_upper_direct_lower_ref, "sing-box").is_err(),
            "route.final `direct` must not bypass skipped uppercase `DIRECT` via built-in placeholder"
        );

        // A-03(b) 3: Surge earlier group referencing `direct` must NOT fall back to built-in direct
        // when a LATER group declares reserved tag `direct`.
        let surge_later_reserved_group = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
[Proxy Group]
Proxy = select, direct, Good-SS
direct = select, Good-SS
[Rule]
FINAL,Proxy
";
        let surge_parsed = parse_subscription_content(surge_later_reserved_group, "surge")
            .expect("Proxy still retains Good-SS while rejecting skipped direct group ref");
        assert_eq!(
            surge_parsed.content["outbound_groups"][0]["outbounds"],
            json!(["Good-SS"]),
            "Surge earlier group must not resolve `direct` to built-in direct when a later group is named `direct`"
        );

        let surge_only_reserved_group_ref = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
[Proxy Group]
Proxy = select, direct
direct = select, Good-SS
[Rule]
FINAL,Proxy
";
        assert!(
            parse_subscription_content(surge_only_reserved_group_ref, "surge").is_err(),
            "Surge group referencing only a later reserved-name `direct` group must become empty and fail FINAL"
        );

        // Control: undeclared `DIRECT` / `direct` in groups still resolves and survives pruning.
        let surge_valid_direct_member = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
[Proxy Group]
Proxy = select, Good-SS, DIRECT
[Rule]
FINAL,Proxy
";
        let surge_ok = parse_subscription_content(surge_valid_direct_member, "surge").unwrap();
        assert_eq!(
            surge_ok.content["outbound_groups"][0]["outbounds"],
            json!(["Good-SS", "direct"])
        );
    }

    #[test]
    fn detour_and_underlying_proxy_reject_skipped_pass_or_direct_instead_of_builtin_direct() {
        // A-03(c) 1: sing-box detour targeting skipped PASS outbound must drop the relay node,
        // NOT map PASS to built-in direct.
        let sb_detour_skipped_pass = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "tag": "PASS"
                },
                {
                    "type": "shadowsocks",
                    "tag": "Landing-Via-Pass",
                    "server": "198.51.100.20",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret",
                    "detour": "PASS"
                }
            ],
            "route": { "final": "Landing-Via-Pass" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_detour_skipped_pass, "sing-box").is_err(),
            "sing-box detour targeting skipped PASS must drop Landing-Via-Pass and fail route.final"
        );

        // A-03(c) 2: sing-box detour targeting skipped DIRECT outbound must drop the relay node,
        // NOT downgrade to bare direct landing.
        let sb_detour_skipped_direct = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "vless",
                    "tag": "DIRECT",
                    "server": "198.51.100.11",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555"
                },
                {
                    "type": "shadowsocks",
                    "tag": "Landing-Via-Direct",
                    "server": "198.51.100.20",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret",
                    "detour": "DIRECT"
                }
            ],
            "route": { "final": "Good-SS" }
        })
        .to_string();
        let sb_parsed = parse_subscription_content(&sb_detour_skipped_direct, "sing-box")
            .expect("Good-SS remains usable when Landing-Via-Direct is dropped");
        let sb_tags: Vec<&str> = sb_parsed.content["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .collect();
        assert!(
            !sb_tags.contains(&"Landing-Via-Direct"),
            "Landing-Via-Direct must be dropped instead of silently downgraded to direct"
        );

        // A-03(c) 3: Surge underlying-proxy targeting skipped PASS or DIRECT must drop the relay node.
        let surge_underlying_skipped_pass = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
PASS = snell, 198.51.100.15, 9000, psk=secret, version=4
Landing = ss, 198.51.100.20, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=PASS
[Rule]
FINAL,Landing
";
        assert!(
            parse_subscription_content(surge_underlying_skipped_pass, "surge").is_err(),
            "Surge underlying-proxy targeting skipped PASS must drop Landing and fail FINAL"
        );

        let surge_underlying_skipped_direct = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
DIRECT = snell, 198.51.100.15, 9000, psk=secret, version=4
Landing = ss, 198.51.100.20, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=DIRECT
[Rule]
FINAL,Landing
";
        assert!(
            parse_subscription_content(surge_underlying_skipped_direct, "surge").is_err(),
            "Surge underlying-proxy targeting skipped DIRECT must drop Landing and fail FINAL"
        );
    }

    #[test]
    fn singbox_and_surge_block_order_independent_builtin_fallback_and_skipped_direct_alias_override(
    ) {
        // 1a. sing-box: earlier group referencing `pAsS` must NOT fall back to built-in `direct`
        // when a LATER group is declared as `PASS` whose members are all missing.
        let sb_pass_later_missing_with_good = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "selector",
                    "tag": "Proxy",
                    "outbounds": ["pAsS", "Good-SS"]
                },
                {
                    "type": "selector",
                    "tag": "PASS",
                    "outbounds": ["Missing-Node"]
                }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();
        let sb_pass_parsed =
            parse_subscription_content(&sb_pass_later_missing_with_good, "sing-box")
                .expect("Proxy retains Good-SS while rejecting later invalid PASS group ref");
        assert_eq!(
            sb_pass_parsed.content["outbound_groups"][0]["outbounds"],
            json!(["Good-SS"]),
            "earlier sing-box group referencing `pAsS` must NOT fall back to built-in direct when later group `PASS` is declared"
        );

        let sb_pass_later_missing_only = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "selector",
                    "tag": "Proxy",
                    "outbounds": ["pAsS"]
                },
                {
                    "type": "selector",
                    "tag": "PASS",
                    "outbounds": ["Missing-Node"]
                }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_pass_later_missing_only, "sing-box").is_err(),
            "earlier sing-box group referencing only `pAsS` must become empty and fail route.final when later group `PASS` has missing members"
        );

        // 1b. Surge: earlier group referencing `pAsS` must NOT fall back to built-in `direct`
        // when a LATER group is declared as `PASS` whose members are all missing.
        let surge_pass_later_missing_with_good = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
[Proxy Group]
Proxy = select, pAsS, Good-SS
PASS = select, Missing-Node
[Rule]
FINAL,Proxy
";
        let surge_pass_parsed =
            parse_subscription_content(surge_pass_later_missing_with_good, "surge")
                .expect("Surge Proxy retains Good-SS while rejecting later invalid PASS group ref");
        assert_eq!(
            surge_pass_parsed.content["outbound_groups"][0]["outbounds"],
            json!(["Good-SS"]),
            "earlier Surge group referencing `pAsS` must NOT fall back to built-in direct when later group `PASS` is declared"
        );

        let surge_pass_later_missing_only = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
[Proxy Group]
Proxy = select, pAsS
PASS = select, Missing-Node
[Rule]
FINAL,Proxy
";
        assert!(
            parse_subscription_content(surge_pass_later_missing_only, "surge").is_err(),
            "earlier Surge group referencing only `pAsS` must become empty and fail FINAL when later group `PASS` has missing members"
        );

        // 2a. sing-box: skipped tag `Transit` followed by a `direct` alias with the same tag must NOT
        // clear `detour` to None; the landing node must be dropped instead of published bare.
        let sb_skipped_transit_then_direct_alias = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "tag": "Transit"
                },
                {
                    "type": "direct",
                    "tag": "Transit"
                },
                {
                    "type": "shadowsocks",
                    "tag": "Landing-Via-Transit",
                    "server": "198.51.100.20",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret",
                    "detour": "Transit"
                }
            ],
            "route": { "final": "Good-SS" }
        })
        .to_string();
        let sb_transit_parsed =
            parse_subscription_content(&sb_skipped_transit_then_direct_alias, "sing-box")
                .expect("Good-SS remains usable when Landing-Via-Transit is dropped");
        let sb_transit_tags: Vec<&str> = sb_transit_parsed.content["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .collect();
        assert!(
            !sb_transit_tags.contains(&"Landing-Via-Transit"),
            "sing-box Landing-Via-Transit must be dropped when Transit was skipped before a later direct alias"
        );

        let sb_skipped_transit_final = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "tag": "Transit"
                },
                {
                    "type": "direct",
                    "tag": "Transit"
                },
                {
                    "type": "shadowsocks",
                    "tag": "Landing-Via-Transit",
                    "server": "198.51.100.20",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret",
                    "detour": "Transit"
                }
            ],
            "route": { "final": "Landing-Via-Transit" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_skipped_transit_final, "sing-box").is_err(),
            "sing-box route.final targeting Landing-Via-Transit must fail when Transit was skipped before a direct alias"
        );

        // 2b. Surge: skipped tag `Transit` followed by `Transit = direct` must NOT clear
        // `underlying-proxy` to None; the landing node must be dropped instead of published bare.
        let surge_skipped_transit_then_direct_alias = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
Transit = snell, 198.51.100.15, 9000, psk=secret, version=4
Transit = direct
Landing-Via-Transit = ss, 198.51.100.20, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=Transit
[Rule]
FINAL,Good-SS
";
        let surge_transit_parsed =
            parse_subscription_content(surge_skipped_transit_then_direct_alias, "surge")
                .expect("Good-SS remains usable when Surge Landing-Via-Transit is dropped");
        let surge_transit_tags: Vec<&str> = surge_transit_parsed.content["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .collect();
        assert!(
            !surge_transit_tags.contains(&"Landing-Via-Transit"),
            "Surge Landing-Via-Transit must be dropped when Transit was skipped before a later direct alias"
        );

        let surge_skipped_transit_final = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
Transit =
Transit = direct
Landing-Via-Transit = ss, 198.51.100.20, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=Transit
[Rule]
FINAL,Landing-Via-Transit
";
        assert!(
            parse_subscription_content(surge_skipped_transit_final, "surge").is_err(),
            "Surge FINAL targeting Landing-Via-Transit must fail when Transit was skipped before a direct alias"
        );

        // Control: non-skipped explicit direct alias still works cleanly for detour / underlying-proxy.
        let surge_clean_direct_alias = "\
[Proxy]
Direct-Alias = direct
Landing = ss, 198.51.100.20, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=Direct-Alias
[Rule]
FINAL,Landing
";
        let surge_clean = parse_subscription_content(surge_clean_direct_alias, "surge")
            .expect("non-skipped explicit direct alias should still allow direct landing");
        assert_eq!(surge_clean.content["route"]["final"]["outbound"], "Landing");
    }

    #[test]
    fn relay_case_mismatched_valid_user_pass_never_falls_back_to_builtin_direct() {
        // Direct unit check on normalize_outbound_ref_with_skipped: valid user tag `PASS` must block
        // case-mismatched `pass` from falling back to built-in `direct`.
        let mut known_with_pass = std::collections::BTreeSet::new();
        known_with_pass.insert("PASS".to_string());
        let empty_skipped = std::collections::BTreeSet::new();
        assert_eq!(
            normalize_outbound_ref_with_skipped("PASS", &known_with_pass, &empty_skipped),
            Some("PASS".to_string())
        );
        assert_eq!(
            normalize_outbound_ref_with_skipped("pass", &known_with_pass, &empty_skipped),
            None,
            "case-mismatched `pass` must NOT fall back to built-in direct when valid user tag `PASS` exists"
        );
        let empty_known = std::collections::BTreeSet::new();
        assert_eq!(
            normalize_outbound_ref_with_skipped("pass", &empty_known, &empty_skipped),
            Some("direct".to_string())
        );

        // 1a. sing-box: valid user node `PASS` + Landing with lowercase `"detour": "pass"` must drop Landing.
        let sb_valid_pass_node_case_mismatch = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "PASS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "shadowsocks",
                    "tag": "Landing",
                    "server": "198.51.100.20",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret",
                    "detour": "pass"
                }
            ],
            "route": { "final": "PASS" }
        })
        .to_string();
        let sb_parsed = parse_subscription_content(&sb_valid_pass_node_case_mismatch, "sing-box")
            .expect("PASS remains usable when case-mismatched Landing is dropped");
        let sb_tags: Vec<&str> = sb_parsed.content["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .collect();
        assert!(
            !sb_tags.contains(&"Landing"),
            "sing-box Landing with detour `pass` must be dropped when valid user node `PASS` exists"
        );
        assert!(sb_tags.contains(&"PASS"));

        // 1b. sing-box: valid user group `PASS` + Landing with `"detour": "pass"` and route.final: "Landing" must fail.
        let sb_valid_pass_group_final = json!({
            "outbounds": [
                {
                    "type": "shadowsocks",
                    "tag": "Good-SS",
                    "server": "198.51.100.10",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret"
                },
                {
                    "type": "selector",
                    "tag": "PASS",
                    "outbounds": ["Good-SS"]
                },
                {
                    "type": "shadowsocks",
                    "tag": "Landing",
                    "server": "198.51.100.20",
                    "server_port": 8388,
                    "method": "aes-256-gcm",
                    "password": "secret",
                    "detour": "pass"
                }
            ],
            "route": { "final": "Landing" }
        })
        .to_string();
        assert!(
            parse_subscription_content(&sb_valid_pass_group_final, "sing-box").is_err(),
            "sing-box route.final targeting Landing with case-mismatched detour `pass` must fail"
        );

        // 2a. Surge: valid user node `PASS` + Landing with `underlying-proxy=pass` must drop Landing.
        let surge_valid_pass_node_case_mismatch = "\
[Proxy]
PASS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
Landing = ss, 198.51.100.20, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=pass
[Rule]
FINAL,PASS
";
        let surge_parsed = parse_subscription_content(surge_valid_pass_node_case_mismatch, "surge")
            .expect("Surge PASS remains usable when case-mismatched Landing is dropped");
        let surge_tags: Vec<&str> = surge_parsed.content["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .collect();
        assert!(
            !surge_tags.contains(&"Landing"),
            "Surge Landing with underlying-proxy=pass must be dropped when valid user node `PASS` exists"
        );
        assert!(surge_tags.contains(&"PASS"));

        // 2b. Surge: valid user group `PASS` + Landing with `underlying-proxy=pass` and FINAL,Landing must fail.
        let surge_valid_pass_group_final = "\
[Proxy]
Good-SS = ss, 198.51.100.10, 8388, encrypt-method=aes-256-gcm, password=secret
Landing = ss, 198.51.100.20, 8388, encrypt-method=aes-256-gcm, password=secret, underlying-proxy=pass
[Proxy Group]
PASS = select, Good-SS
[Rule]
FINAL,Landing
";
        assert!(
            parse_subscription_content(surge_valid_pass_group_final, "surge").is_err(),
            "Surge FINAL targeting Landing with case-mismatched underlying-proxy=pass must fail"
        );

        // 3a. Clash: valid user node `PASS` + Landing with `dialer-proxy: pass` must drop Landing.
        let clash_valid_pass_node_case_mismatch = "\
proxies:
  - name: PASS
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: Landing
    type: ss
    server: 198.51.100.20
    port: 8388
    cipher: aes-256-gcm
    password: secret
    dialer-proxy: pass
rules:
  - MATCH,PASS
";
        let clash_parsed = parse_subscription_content(clash_valid_pass_node_case_mismatch, "clash")
            .expect("Clash PASS remains usable when case-mismatched Landing is dropped");
        let clash_tags: Vec<&str> = clash_parsed.content["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .collect();
        assert!(
            !clash_tags.contains(&"Landing"),
            "Clash Landing with dialer-proxy: pass must be dropped when valid user node `PASS` exists"
        );
        assert!(clash_tags.contains(&"PASS"));

        // 3b. Clash: valid user group `PASS` + Landing with `dialer-proxy: pass` and MATCH,Landing must fail.
        let clash_valid_pass_group_final = "\
proxies:
  - name: Good-SS
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: Landing
    type: ss
    server: 198.51.100.20
    port: 8388
    cipher: aes-256-gcm
    password: secret
    dialer-proxy: pass
proxy-groups:
  - name: PASS
    type: select
    proxies:
      - Good-SS
rules:
  - MATCH,Landing
";
        assert!(
            parse_subscription_content(clash_valid_pass_group_final, "clash").is_err(),
            "Clash MATCH targeting Landing with case-mismatched dialer-proxy: pass must fail"
        );

        // 4. Control: exact-case `dialer-proxy: PASS` still chains through valid user node `PASS`.
        let clash_exact_pass_chain = "\
proxies:
  - name: PASS
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
  - name: Landing
    type: ss
    server: 198.51.100.20
    port: 8388
    cipher: aes-256-gcm
    password: secret
    dialer-proxy: PASS
rules:
  - MATCH,Landing
";
        let clash_exact = parse_subscription_content(clash_exact_pass_chain, "clash")
            .expect("exact-case dialer-proxy: PASS must build a valid relay chain");
        let relay_groups = clash_exact.content["outbound_groups"]
            .as_array()
            .expect("relay group emitted for exact-case PASS");
        assert!(
            relay_groups.iter().any(|group| {
                group.get("tag").and_then(Value::as_str) == Some("Landing")
                    && group.get("type").and_then(Value::as_str) == Some("relay")
            }),
            "exact-case PASS must produce a relay outbound group for Landing"
        );
    }

    #[tokio::test]
    async fn clash_omg_local_isomorphic_subscription_imports_and_validates_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        {
            let mut rules = state.rule_sets().lock().unwrap();
            crate::services::builtin_rules::install_defaults_in(dir.path(), &mut rules).unwrap();
        }

        let clash_yaml = r#"
proxies:
  - name: "Edge-VLESS-01"
    type: vless
    server: 203.0.113.10
    port: 443
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    servername: edge1.example.com
    client-fingerprint: chrome
    network: ws
    ws-opts:
      path: "/ws"
      headers:
        Host: edge1.example.com
  - name: "Edge-VLESS-02"
    type: vless
    server: 203.0.113.11
    port: 443
    uuid: 22222222-3333-4444-5555-666666666666
    tls: true
    servername: edge2.example.com
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Edge-VLESS-01"
      - "Edge-VLESS-02"
      - "DIRECT"
rules:
  - IP-CIDR,127.0.0.0/8,DIRECT,no-resolve
  - IP-CIDR,10.0.0.0/8,DIRECT,no-resolve
  - IP-CIDR,172.16.0.0/12,DIRECT,no-resolve
  - IP-CIDR,192.168.0.0/16,DIRECT,no-resolve
  - IP-CIDR,100.64.0.0/10,DIRECT,no-resolve
  - IP-CIDR6,::1/128,DIRECT,no-resolve
  - IP-CIDR6,fc00::/7,DIRECT,no-resolve
  - GEOSITE,private,DIRECT
  - GEOSITE,cn,DIRECT
  - GEOIP,private,DIRECT,no-resolve
  - GEOIP,CN,DIRECT,no-resolve
  - MATCH,Proxy
"#;

        let parsed = parse_subscription_content(clash_yaml, "clash")
            .expect("OMG-Local isomorphic Clash YAML must parse");
        assert!(
            parsed.rule_providers.is_empty(),
            "built-in GEOSITE/GEOIP rules must not require external network rule-providers"
        );

        let mut sub = subscription_with_target("sub-omg-test", Some("profile-omg-test"));
        sub.name = "OMG-Synthetic".into();
        sub.url = "https://sub.example.com/omg.yaml".into();
        sub.format = "clash".into();
        sub.preserve_rules = Some(true);
        let route_resolver = build_subscription_route_resolver(&state, Some(false));
        let prepared = prepare_parsed_subscription(
            &state,
            &sub,
            parsed,
            "Clash.Meta".into(),
            route_resolver,
            None,
        )
        .await
        .expect("OMG-Local isomorphic subscription must prepare offline using built-in ZRS");

        // Verify built-in ZRS definitions were materialized into route.rule_sets.
        let rule_sets = prepared.content["route"]["rule_sets"].as_array().unwrap();
        let tags: std::collections::BTreeSet<&str> = rule_sets
            .iter()
            .filter_map(|rs| rs["tag"].as_str())
            .collect();
        assert!(tags.contains(crate::services::builtin_rules::SUBSCRIPTION_TAG_CN_DOMAIN));
        assert!(tags.contains(crate::services::builtin_rules::SUBSCRIPTION_TAG_PRIVATE_IP));
        assert!(tags.contains(crate::services::builtin_rules::SUBSCRIPTION_TAG_CN_IP));
        for rs in rule_sets {
            let path = rs["path"].as_str().unwrap();
            assert!(
                std::path::Path::new(path).is_file(),
                "materialized built-in ZRS artifact must exist on disk: {path}"
            );
        }

        // Verify route_integrity, rule_references, validate_profile_before_persist, and RuntimeConfig::parse.
        crate::services::route_integrity::validate(&prepared.content).unwrap();
        let mut runtime_check = prepared.content.clone();
        ensure_clash_local_inbound(&mut runtime_check, None, "127.0.0.1", 7890).unwrap();
        crate::configuration::rule_references::scan(&runtime_check).unwrap();
        zero_config::RuntimeConfig::parse(&runtime_check.to_string())
            .expect("OMG-Local isomorphic config must pass Zero Core RuntimeConfig::parse");

        let profile = ProxyConfigProfile {
            id: "profile-omg-test".into(),
            name: "OMG-Synthetic".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(runtime_check),
            active: true,
            preserve_rules: Some(true),
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        crate::services::proxy_config::validate_profile_before_persist(
            &state,
            std::slice::from_ref(&profile),
            std::slice::from_ref(&sub),
            &profile,
        )
        .expect("OMG-Local isomorphic profile must pass validate_profile_before_persist");
    }

    #[tokio::test]
    async fn clash_large_subscription_isomorphic_to_20k_rules_compacts_and_validates_fast() {
        use std::fmt::Write as _;
        use std::time::Instant;

        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        {
            let mut rules = state.rule_sets().lock().unwrap();
            crate::services::builtin_rules::install_defaults_in(dir.path(), &mut rules).unwrap();
        }

        let mut yaml = String::with_capacity(1_200_000);
        yaml.push_str("port: 7890\nallow-lan: true\nmode: rule\nproxies:\n");
        let mut proxy_names = Vec::new();
        for idx in 0..60usize {
            // Include unquoted colons like `1:2` in some proxy names (valid YAML 1.2 plain scalar).
            let name = if idx % 10 == 0 {
                format!("Region-{idx:02} | Tier 1:2 | Edge")
            } else {
                format!("Region-{idx:02} | Edge")
            };
            let _ = writeln!(
                yaml,
                "  - {{name: {name}, type: vless, server: 203.0.113.{}, port: 443, uuid: 11111111-2222-3333-4444-55555555{:04x}, tls: true, skip-cert-verify: false, servername: edge-{idx}.example.com, client-fingerprint: chrome, network: ws, ws-opts: {{path: \"/?ed=2048\", headers: {{Host: edge-{idx}.example.com}}}}, ech-opts: {{enable: true, query-server-name: dns.example.com}}}}",
                (idx % 200) + 1,
                idx
            );
            proxy_names.push(name);
        }

        yaml.push_str("proxy-groups:\n");
        yaml.push_str("  - name: \"Proxy-Main\"\n    type: select\n    proxies:\n      - \"Auto-Best\"\n      - \"LB-Hash\"\n      - \"LB-RR\"\n      - \"LB-Rand\"\n");
        for name in &proxy_names[..10] {
            let _ = writeln!(yaml, "      - \"{name}\"");
        }
        yaml.push_str("  - name: \"Auto-Best\"\n    type: url-test\n    url: https://www.gstatic.com/generate_204\n    interval: 300\n    tolerance: 50\n    proxies:\n");
        for name in &proxy_names[..20] {
            let _ = writeln!(yaml, "      - \"{name}\"");
        }
        yaml.push_str("  - name: \"LB-Hash\"\n    type: load-balance\n    strategy: consistent-hashing\n    url: https://www.gstatic.com/generate_204\n    interval: 300\n    proxies:\n");
        for name in &proxy_names[20..40] {
            let _ = writeln!(yaml, "      - \"{name}\"");
        }
        yaml.push_str("  - name: \"LB-RR\"\n    type: load-balance\n    strategy: round-robin\n    proxies:\n");
        for name in &proxy_names[40..50] {
            let _ = writeln!(yaml, "      - \"{name}\"");
        }
        yaml.push_str(
            "  - name: \"LB-Rand\"\n    type: load-balance\n    strategy: random\n    proxies:\n",
        );
        for name in &proxy_names[50..60] {
            let _ = writeln!(yaml, "      - \"{name}\"");
        }
        yaml.push_str("  - name: \"CF-CDN\"\n    type: select\n    proxies:\n      - \"Proxy-Main\"\n      - \"DIRECT\"\n");
        yaml.push_str("  - name: \"Global-Direct\"\n    type: select\n    proxies:\n      - \"DIRECT\"\n      - \"Proxy-Main\"\n");

        yaml.push_str("rules:\n");
        // 92 PROCESS-NAME rules
        for i in 0..92usize {
            let _ = writeln!(yaml, "  - PROCESS-NAME,app-{i}.exe,Global-Direct");
        }
        // 7847 DOMAIN rules across multiple groups
        for i in 0..4000usize {
            let _ = writeln!(yaml, "  - DOMAIN,host-{i}.alpha.example.com,Proxy-Main");
        }
        for i in 0..3847usize {
            let _ = writeln!(yaml, "  - DOMAIN,host-{i}.beta.example.com,Global-Direct");
        }
        // 9984 DOMAIN-SUFFIX rules
        for i in 0..5000usize {
            let _ = writeln!(yaml, "  - DOMAIN-SUFFIX,svc-{i}.example.org,Proxy-Main");
        }
        for i in 0..4984usize {
            let _ = writeln!(
                yaml,
                "  - DOMAIN-SUFFIX,local-{i}.example.net,Global-Direct"
            );
        }
        // 108 DOMAIN-KEYWORD rules
        for i in 0..108usize {
            let _ = writeln!(yaml, "  - DOMAIN-KEYWORD,kw-{i}-token,Proxy-Main");
        }
        // 1804 IP-CIDR 4-segment rules with no-resolve
        for i in 0..1804usize {
            let a = (i / 256) % 200 + 1;
            let b = i % 256;
            let _ = writeln!(
                yaml,
                "  - IP-CIDR,198.{a}.{b}.0/24,Global-Direct,no-resolve"
            );
        }
        // 14 IP-CIDR6 4-segment rules with no-resolve
        for i in 0..14usize {
            let _ = writeln!(
                yaml,
                "  - IP-CIDR6,2001:db8:{i:x}::/48,Global-Direct,no-resolve"
            );
        }
        // GEOIP rules + MATCH
        yaml.push_str("  - GEOIP,cloudflare,CF-CDN\n");
        yaml.push_str("  - GEOIP,CN,Global-Direct\n");
        yaml.push_str("  - MATCH,Proxy-Main\n");

        let started = Instant::now();
        let parsed = parse_subscription_content(&yaml, "clash")
            .expect("20k-rule Clash subscription must parse");
        let parse_ms = started.elapsed().as_millis();
        assert!(parsed.rule_providers.is_empty());

        // Adjacent coalescing must drastically compact 19,851 rules while preserving order.
        let rules = parsed.content["route"]["rules"].as_array().unwrap();
        assert!(
            rules.len() <= 15,
            "19,851 adjacent rules should coalesce into <= 15 rules, got {}",
            rules.len()
        );
        assert_eq!(rules[0]["condition"]["type"], "process_name");
        assert_eq!(
            rules[0]["condition"]["values"].as_array().unwrap().len(),
            92
        );
        // Check load-balance strategy normalization.
        let groups = parsed.content["outbound_groups"].as_array().unwrap();
        let lb_hash = groups.iter().find(|g| g["tag"] == "LB-Hash").unwrap();
        assert_eq!(lb_hash["strategy"], "round_robin");
        let lb_rr = groups.iter().find(|g| g["tag"] == "LB-RR").unwrap();
        assert_eq!(lb_rr["strategy"], "round_robin");
        let lb_rand = groups.iter().find(|g| g["tag"] == "LB-Rand").unwrap();
        assert_eq!(lb_rand["strategy"], "random");
        // Check GEOIP,cloudflare expanded to official CIDRs.
        let cf_rule = rules
            .iter()
            .find(|r| r["action"]["outbound"] == "CF-CDN")
            .unwrap();
        assert_eq!(cf_rule["condition"]["type"], "ip");
        assert_eq!(
            cf_rule["condition"]["values"].as_array().unwrap().len(),
            CLOUDFLARE_CIDRS.len()
        );

        let mut sub = subscription_with_target("sub-large-test", Some("profile-large-test"));
        sub.name = "Large-Synthetic".into();
        sub.url = "https://sub.example.com/large.yaml".into();
        sub.format = "clash".into();
        sub.preserve_rules = Some(true);
        let route_resolver = build_subscription_route_resolver(&state, Some(false));
        let prepared = prepare_parsed_subscription(
            &state,
            &sub,
            parsed,
            "Clash.Meta".into(),
            route_resolver,
            None,
        )
        .await
        .expect("20k-rule subscription must prepare cleanly");

        let mut runtime_check = prepared.content.clone();
        ensure_clash_local_inbound(&mut runtime_check, None, "127.0.0.1", 7890).unwrap();
        let serialized = runtime_check.to_string();
        assert!(
            serialized.len() < crate::kernel::transport::MAX_FRAME_BYTES,
            "coalesced 20k-rule JSON ({} bytes) must fit comfortably inside kernel frame limit ({})",
            serialized.len(),
            crate::kernel::transport::MAX_FRAME_BYTES
        );
        crate::services::route_integrity::validate(&runtime_check).unwrap();
        crate::configuration::rule_references::scan(&runtime_check).unwrap();

        let validate_started = Instant::now();
        zero_config::RuntimeConfig::parse(&serialized)
            .expect("20k-rule config must pass Zero Core RuntimeConfig::parse");
        let validate_ms = validate_started.elapsed().as_millis();

        let profile = ProxyConfigProfile {
            id: "profile-large-test".into(),
            name: "Large-Synthetic".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(runtime_check),
            active: true,
            preserve_rules: Some(true),
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        crate::services::proxy_config::validate_profile_before_persist(
            &state,
            std::slice::from_ref(&profile),
            std::slice::from_ref(&sub),
            &profile,
        )
        .expect("20k-rule profile must pass validate_profile_before_persist");

        // Keep an upper bound check to catch accidental O(N^2) or unchunked regex regressions.
        assert!(
            parse_ms < 15_000 && validate_ms < 15_000,
            "20k-rule parse ({parse_ms}ms) and RuntimeConfig::parse ({validate_ms}ms) must stay fast"
        );
    }

    #[test]
    fn clash_expanded_rule_types_options_compound_rules_and_strict_rejections() {
        let valid_yaml = r#"
proxies:
  - {name: "Node-A", type: ss, server: 203.0.113.1, port: 8388, cipher: aes-256-gcm, password: secret}
proxy-groups:
  - {name: "Proxy", type: select, proxies: ["Node-A", "DIRECT"]}
rule-providers:
  custom_set:
    type: http
    behavior: domain
    format: yaml
    url: "https://rules.example.com/custom.yaml"
    interval: 3600
rules:
  - PROCESS-NAME,curl,DIRECT
  - PROCESS-PATH,/usr/bin/ssh,DIRECT
  - DST-PORT,443,Proxy
  - DST-PORT,8000-8080/9000,Proxy
  - SRC-PORT,5353,DIRECT
  - SRC-IP-CIDR,192.168.1.0/24,DIRECT,no-resolve
  - SRC-IP-CIDR6,fd00::/8,DIRECT,no-resolve
  - IP-CIDR,10.20.0.0/16,DIRECT,no-resolve,src
  - NETWORK,UDP,Proxy
  - DOMAIN-REGEX,^api-[0-9]+\.example\.com$,Proxy
  - GEOIP,US,Proxy,no-resolve
  - GEOIP,telegram,Proxy,no-resolve
  - GEOSITE,gfw,Proxy
  - GEOSITE,geolocation-!cn,Proxy
  - GEOSITE,apple,DIRECT
  - RULE-SET,custom_set,Proxy,no-resolve
  - AND,((DOMAIN-SUFFIX,example.com),(NETWORK,TCP)),Proxy
  - OR,((DST-PORT,80),(DST-PORT,443)),Proxy
  - NOT,((RULE-SET,custom_set)),DIRECT
  - DOMAIN,first.example,Proxy
  - DOMAIN,middle.example,DIRECT
  - DOMAIN,third.example,Proxy
  - MATCH,Proxy
"#;
        let parsed = parse_subscription_content(valid_yaml, "clash")
            .expect("expanded Clash rules must convert cleanly");
        let rules = parsed.content["route"]["rules"].as_array().unwrap();

        // Adjacent priority preservation: Proxy -> DIRECT -> Proxy must NOT merge across outbounds.
        let tail = &rules[rules.len() - 3..];
        assert_eq!(tail[0]["action"]["outbound"], "Proxy");
        assert_eq!(tail[0]["condition"]["values"][0], "(?i)^first\\.example$");
        assert_eq!(tail[1]["action"]["outbound"], "direct");
        assert_eq!(tail[1]["condition"]["values"][0], "(?i)^middle\\.example$");
        assert_eq!(tail[2]["action"]["outbound"], "Proxy");
        assert_eq!(tail[2]["condition"]["values"][0], "(?i)^third\\.example$");

        // Verify IP-CIDR with `src` flag becomes `source_ip` (coalesced with preceding SRC-IP-CIDR/6).
        let source_ip_rule = rules
            .iter()
            .find(|r| r["condition"]["type"] == "source_ip")
            .unwrap();
        let src_vals: Vec<&str> = source_ip_rule["condition"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(src_vals, vec!["192.168.1.0/24", "fd00::/8", "10.20.0.0/16"]);

        // Verify DST-PORT single + range + slash list coalescing.
        let dst_port_rule = rules
            .iter()
            .find(|r| r["condition"]["type"] == "port")
            .unwrap();
        assert_eq!(
            dst_port_rule["condition"]["values"],
            json!([443, "8000-8080", 9000])
        );

        // Verify synthesized remote GEOSITE provider for non-builtin slug `apple`.
        assert!(parsed.rule_providers.iter().any(|p| {
            p.tag == "znet-geosite-apple"
                && p.url
                    == "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/apple.yaml"
                && p.format == "clash-domain-yaml"
        }));
        assert!(parsed.rule_providers.iter().any(|p| p.tag == "custom_set"));

        // Verify compound AND/OR/NOT conditions pass Zero Core RuntimeConfig::parse & rule_references::scan.
        let mut runtime_check = parsed.content.clone();
        ensure_clash_local_inbound(&mut runtime_check, None, "127.0.0.1", 7890).unwrap();
        let mut defs = Vec::new();
        for tag in parsed.pending_rule_set_tags() {
            defs.push(json!({
                "tag": tag,
                "type": "file",
                "path": format!("/tmp/znet-test-{tag}.zrs"),
                "format": "zrs"
            }));
        }
        runtime_check["route"]["rule_sets"] = Value::Array(defs);
        crate::services::route_integrity::validate(&runtime_check).unwrap();
        crate::configuration::rule_references::scan(&runtime_check).unwrap();
        zero_config::RuntimeConfig::parse(&runtime_check.to_string())
            .expect("expanded Clash rules must pass Zero Core RuntimeConfig::parse");

        // Strict fail-closed rejection cases: never silently drop unknown flags or invalid rules.
        let invalid_rules = [
            "IP-CIDR,10.0.0.0/8,DIRECT,unknown-flag",
            "IP-CIDR,10.0.0.0/8,DIRECT,",
            "GEOIP,CN,DIRECT,src",
            "DOMAIN,example.com,DIRECT,no-resolve",
            "DOMAIN,example.com,DIRECT,src",
            "IP-CIDR,not-a-cidr,DIRECT,no-resolve",
            "IP-CIDR,10.0.0.0/33,DIRECT,no-resolve",
            "DST-PORT,0,DIRECT",
            "DST-PORT,9000-8000,DIRECT",
            "DST-PORT,70000,DIRECT",
            "NETWORK,sctp,DIRECT",
            "GEOIP,not-a-country,DIRECT",
            "GEOSITE,../etc/passwd,DIRECT",
            "AND,((DOMAIN,example.com),Proxy",
            "MATCH,Proxy,extra-segment",
        ];
        for bad_rule in invalid_rules {
            let bad_yaml = format!(
                "proxies:\n  - {{name: Node-A, type: ss, server: 203.0.113.1, port: 8388, cipher: aes-256-gcm, password: secret}}\nproxy-groups:\n  - {{name: Proxy, type: select, proxies: [Node-A, DIRECT]}}\nrules:\n  - {bad_rule}\n  - MATCH,Proxy\n"
            );
            assert!(
                parse_subscription_content(&bad_yaml, "clash").is_err(),
                "invalid Clash rule `{bad_rule}` must be rejected fail-closed"
            );
        }
    }

    #[test]
    fn sanitized_apply_error_preserves_safe_diagnostics_without_leaking_secrets() {
        let canary = "https://sub.example.com/secret?token=canary-secret-123&pass=xyz";
        let cases = [
            (
                AppError::invalid_argument(format!(
                    "订阅第 42 条规则无法完整转换：不支持的规则类型、参数或目标；{canary}"
                )),
                "第 42 条分流规则不受支持或格式无效，未应用新配置",
            ),
            (
                AppError::invalid_argument(format!(
                    "配置内容校验未通过（部分代理节点参数无效或不受支持），未应用新配置 {canary}"
                )),
                "配置内容校验未通过（部分代理节点参数无效或不受支持），未应用新配置",
            ),
            (
                AppError::invalid_argument(format!(
                    "配置组合后的 Zero 原生校验未通过，已保留旧确认材料 {canary}"
                )),
                "配置内容校验未通过（存在不支持的协议或字段格式错误），未应用新配置",
            ),
            (
                AppError {
                    code: "rule_set_dependency_unavailable",
                    message: format!("规则集不可用 {canary}"),
                    details: Some(json!({ "url": canary })),
                },
                "规则集依赖不可用",
            ),
            (
                AppError {
                    code: "rule_set_dependency_unavailable",
                    message: format!(
                        "部分远端规则集无法直连下载，请开启「使用代理拉取订阅」或稍后重试，未应用新配置 {canary}"
                    ),
                    details: Some(json!({ "url": canary })),
                },
                "部分远端规则集无法直连下载，请开启「使用代理拉取订阅」或稍后重试，未应用新配置",
            ),
            (
                AppError {
                    code: "rule_reference_invalid",
                    message: format!("bad ref {canary}"),
                    details: Some(json!({ "secret": canary })),
                },
                "分流规则或规则集引用校验未通过，未应用新配置",
            ),
            (
                AppError::invalid_argument(format!("unclassified raw error with {canary}")),
                "配置内容或规则依赖校验未通过，未应用新配置",
            ),
        ];
        for (input, expected_substr) in cases {
            let out = sanitized_apply_error(input);
            assert!(out.details.is_none());
            assert!(
                out.message.contains(expected_substr),
                "expected `{}` to contain `{expected_substr}`",
                out.message
            );
            assert!(
                !out.message.contains("旧确认材料")
                    && !out.message.contains("Zero 原生校验")
                    && !out.message.contains("Zero 内核原生校验"),
                "user-facing message must not expose internal jargon: {}",
                out.message
            );
            assert!(
                !out.message.contains("canary") && !out.message.contains("https://"),
                "sanitized message must never leak secret material: {}",
                out.message
            );
        }
    }

    #[test]
    fn local_clash_yaml_with_builtin_geo_rules_validates_through_rule_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        {
            let mut rules = state.rule_sets().lock().unwrap();
            crate::services::builtin_rules::install_defaults_in(dir.path(), &mut rules).unwrap();
        }
        let clash_yaml = r#"
proxies:
  - {name: "Node-Local", type: ss, server: 203.0.113.50, port: 8388, cipher: aes-256-gcm, password: secret}
proxy-groups:
  - {name: "Proxy", type: select, proxies: ["Node-Local", "DIRECT"]}
rules:
  - GEOSITE,private,DIRECT
  - GEOSITE,cn,DIRECT
  - GEOIP,private,DIRECT,no-resolve
  - GEOIP,CN,DIRECT,no-resolve
  - MATCH,Proxy
"#;
        let parsed = parse_subscription_content(clash_yaml, "clash").unwrap();
        assert!(!parsed.has_rule_providers());
        let mut content = parsed.content;
        ensure_clash_local_inbound(&mut content, None, "127.0.0.1", 7890).unwrap();
        let profile = ProxyConfigProfile {
            id: "local-clash-geo".into(),
            name: "Local-Clash-Geo".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(content),
            active: true,
            preserve_rules: Some(true),
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        crate::services::proxy_config::validate_profile_before_persist(
            &state,
            std::slice::from_ref(&profile),
            &[],
            &profile,
        )
        .expect(
            "local Clash YAML using built-in GEOSITE/GEOIP must materialize and pass validation",
        );
    }

    #[test]
    fn clash_mieru_hysteria2_obfs_and_unsupported_protocols_validate_cleanly_for_zero() {
        let state = AppState::default();
        let clash_yaml = r#"
mixed-port: 7890
proxies:
  - name: "Mieru-TCP-01"
    type: mieru
    server: 203.0.113.20
    port: 8443
    transport: TCP
    username: demo-user
    password: demo-password
    multiplexing: MULTIPLEXING_LOW
  - name: "Mieru-UDP-02"
    type: mieru
    server: 203.0.113.21
    port: 8444
    transport: UDP
    password: demo-password
    mtu: 1400
  - name: "Hy2-Obfs-01"
    type: hysteria2
    server: 203.0.113.22
    port: 443
    password: hy2-password
    sni: hy2.example.com
    obfs: salamander
    obfs-password: obfs-secret-key
  - name: "SS-01"
    type: ss
    server: 203.0.113.23
    port: 8388
    cipher: chacha20-ietf-poly1305
    password: ss-password
  - name: "Info-Banner-Zero-Port"
    type: ss
    server: 203.0.113.24
    port: 0
    cipher: chacha20-ietf-poly1305
    password: banner-password
  - name: "Info-Banner-Bad-Uuid"
    type: vmess
    server: 203.0.113.25
    port: 443
    uuid: not-a-uuid
    cipher: auto
  - name: "Unsupported-HTTP"
    type: http
    server: 203.0.113.26
    port: 8080
  - name: "Unsupported-SSR"
    type: ssr
    server: 203.0.113.27
    port: 8388
    cipher: aes-256-cfb
    password: ssr-password
  - name: "Unsupported-AnyTLS"
    type: anytls
    server: 203.0.113.28
    port: 443
    password: anytls-password
  - name: "Unsupported-Hy1"
    type: hysteria
    server: 203.0.113.29
    port: 443
    password: hy1-password
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Mieru-TCP-01"
      - "Mieru-UDP-02"
      - "Hy2-Obfs-01"
      - "SS-01"
      - "Info-Banner-Zero-Port"
      - "Info-Banner-Bad-Uuid"
      - "Unsupported-HTTP"
      - "Unsupported-SSR"
      - "Unsupported-AnyTLS"
      - "Unsupported-Hy1"
      - "DIRECT"
rules:
  - DOMAIN-SUFFIX,example.com,Proxy
  - MATCH,Proxy
"#;
        let parsed = parse_subscription_content(clash_yaml, "clash")
            .expect("Clash YAML mixing mieru, hysteria2 obfs, and unsupported nodes must convert");
        let outbounds = parsed.content["outbounds"].as_array().unwrap();
        let mieru = outbounds
            .iter()
            .find(|n| n["tag"] == "Mieru-TCP-01")
            .expect("mieru node must be converted");
        assert_eq!(mieru["protocol"]["type"], "mieru");
        assert_eq!(mieru["protocol"]["transport"], "tcp");
        assert_eq!(mieru["protocol"]["username"], "demo-user");

        let hy2 = outbounds
            .iter()
            .find(|n| n["tag"] == "Hy2-Obfs-01")
            .expect("hysteria2 obfs node must be converted");
        assert_eq!(hy2["protocol"]["transport"]["obfs"]["type"], "salamander");

        // Unsupported / malformed nodes must be cleanly omitted and scrubbed from groups.
        for skipped in [
            "Info-Banner-Zero-Port",
            "Info-Banner-Bad-Uuid",
            "Unsupported-HTTP",
            "Unsupported-SSR",
            "Unsupported-AnyTLS",
            "Unsupported-Hy1",
        ] {
            assert!(
                outbounds.iter().all(|n| n["tag"] != skipped),
                "node `{skipped}` must not be emitted into Zero outbounds"
            );
        }

        let mut content = parsed.content;
        ensure_clash_local_inbound(&mut content, None, "127.0.0.1", 7890).unwrap();
        zero_config::RuntimeConfig::parse(&content.to_string())
            .expect("converted config with mieru + hysteria2 obfs must pass RuntimeConfig::parse");

        let profile = ProxyConfigProfile {
            id: "local-clash-mieru".into(),
            name: "Local-Clash-Mieru".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(content),
            active: true,
            preserve_rules: Some(true),
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        crate::services::proxy_config::validate_profile_before_persist(
            &state,
            std::slice::from_ref(&profile),
            &[],
            &profile,
        )
        .expect("profile must pass validate_profile_before_persist");

        // All-unsupported-protocol Clash YAML must fail with a clear user-facing error.
        let only_unsupported = r#"
proxies:
  - {name: "Only-AnyTLS", type: anytls, server: 203.0.113.30, port: 443, password: p}
rules:
  - MATCH,Only-AnyTLS
"#;
        let err = parse_subscription_content(only_unsupported, "clash").unwrap_err();
        assert!(err.message.contains("不含受支持的代理协议节点"));

        // Invalid native profile error from validate_profile_before_persist must use plain Chinese copy.
        let bad_profile = ProxyConfigProfile {
            id: "bad-native".into(),
            name: "Bad".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({
                "inbounds": [{ "tag": "mixed-in", "listen": { "address": "127.0.0.1", "port": 7890 }, "protocol": { "type": "mixed" } }],
                "outbounds": [{ "tag": "bad-node", "protocol": { "type": "vless", "server": "203.0.113.1", "port": 0, "id": "11111111-2222-3333-4444-555555555555" } }],
                "route": { "final": { "type": "route", "outbound": "bad-node" } }
            })),
            active: true,
            preserve_rules: Some(true),
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let persist_err = crate::services::proxy_config::validate_profile_before_persist(
            &state,
            std::slice::from_ref(&bad_profile),
            &[],
            &bad_profile,
        )
        .unwrap_err();
        assert!(
            persist_err.message.contains("配置内容校验未通过")
                && persist_err.message.contains("代理节点参数无效")
                && !persist_err.message.contains("旧确认材料")
                && !persist_err.message.contains("Zero 原生校验"),
            "unexpected user-facing validation error: {}",
            persist_err.message
        );
    }

    #[test]
    fn persisted_resolved_user_agent_tracks_auto_presets_manual_ua_and_clears_on_edit() {
        assert_eq!(
            persisted_resolved_user_agent(None, "Clash.Meta").as_deref(),
            Some("Clash.Meta")
        );
        assert_eq!(
            persisted_resolved_user_agent(Some(""), "Surge/5").as_deref(),
            Some("Surge/5")
        );
        assert_eq!(
            persisted_resolved_user_agent(None, "ArbitraryUntrusted/1.0"),
            None
        );
        assert_eq!(
            persisted_resolved_user_agent(Some("CustomManual/2.0"), "CustomManual/2.0").as_deref(),
            Some("CustomManual/2.0")
        );

        let mut initial = subscription_with_target("sub-ua-track", Some("cfg-ua-track"));
        initial.last_resolved_user_agent = Some("Clash.Meta".into());
        let state = AppState::with_domain_data(
            crate::models::app_config::AppConfig::default(),
            vec![],
            vec![initial],
            vec![],
            vec![],
        );

        // Editing name without changing user_agent preserves last_resolved_user_agent.
        let unchanged = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-ua-track".into()),
                name: "Renamed".into(),
                url: "https://example.com/sub-ua-track".into(),
                enabled: Some(true),
                kernel: None,
                format: None,
                target_proxy_config_id: None,
                update_interval_secs: None,
                user_agent: None,
                use_proxy: None,
                node_filter: None,
                website_url: None,
                decrypt_password: None,
                clear_decrypt_password: None,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
            },
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(
            unchanged.last_resolved_user_agent.as_deref(),
            Some("Clash.Meta")
        );

        // Changing user_agent clears last_resolved_user_agent until next sync.
        let edited = upsert_with_persist(
            &state,
            SubscriptionUpsert {
                id: Some("sub-ua-track".into()),
                name: "Renamed".into(),
                url: "https://example.com/sub-ua-track".into(),
                enabled: Some(true),
                kernel: None,
                format: None,
                target_proxy_config_id: None,
                update_interval_secs: None,
                user_agent: Some("Surge/5".into()),
                use_proxy: None,
                node_filter: None,
                website_url: None,
                decrypt_password: None,
                clear_decrypt_password: None,
                reload_after_update: None,
                probe_after_update: None,
                send_device_id: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                fetch_site_icon: None,
            },
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(edited.last_resolved_user_agent, None);
    }

    #[test]
    fn classify_rule_provider_failure_kind_returns_sanitized_categories() {
        assert_eq!(
            classify_rule_provider_failure_kind("规则来源读取失败：PermissionDenied"),
            "permission_denied"
        );
        assert_eq!(
            classify_rule_provider_failure_kind("规则来源读取失败：Transport"),
            "transport"
        );
        assert_eq!(
            classify_rule_provider_failure_kind("规则来源返回 HTTP 502"),
            "transport"
        );
        assert_eq!(
            classify_rule_provider_failure_kind("Clash rule YAML is invalid: EOF"),
            "invalid_format"
        );
        assert_eq!(
            classify_rule_provider_failure_kind("secret-canary-provider-error"),
            "other"
        );
    }

    #[test]
    fn sync_progress_event_payload_is_strictly_sanitized_and_percent_is_monotonic() {
        let payload = SubscriptionSyncProgressEvent {
            subscription_id: "sub-123".into(),
            stage: "loading_rules",
            completed: Some(12),
            total: Some(37),
            percent: compute_loading_rules_percent(12, 37),
        };
        let encoded = serde_json::to_value(&payload).expect("serialize progress event");
        let obj = encoded.as_object().expect("json object");
        let keys: std::collections::BTreeSet<&str> = obj.keys().map(String::as_str).collect();
        let expected_keys: std::collections::BTreeSet<&str> =
            ["subscriptionId", "stage", "completed", "total", "percent"]
                .into_iter()
                .collect();
        assert_eq!(keys, expected_keys);
        assert_eq!(obj["subscriptionId"], json!("sub-123"));
        assert_eq!(obj["stage"], json!("loading_rules"));
        assert_eq!(obj["completed"], json!(12));
        assert_eq!(obj["total"], json!(37));

        let mut prev = 0u8;
        for completed in 0..=37 {
            let p = compute_loading_rules_percent(completed, 37);
            assert!((42..=86).contains(&p));
            assert!(p >= prev);
            prev = p;
        }
        assert_eq!(compute_loading_rules_percent(0, 37), 42);
        assert_eq!(compute_loading_rules_percent(37, 37), 86);
        assert_eq!(compute_loading_rules_percent(99, 37), 86);
        assert_eq!(compute_loading_rules_percent(0, 0), 86);
    }

    #[tokio::test]
    async fn auto_proxy_fallback_and_explicit_proxy_cover_all_four_branches_and_session_lifecycle() {
        use crate::configuration::preferences::LocalHttpProxyEndpoint;
        use crate::runtime_host::{DialGate, OwnedManagedHttpProxy};
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };
        use znet_client_capabilities::network::{HopRoute, Route};

        let target = "https://sub.example.com/feed";
        let no_managed: Arc<dyn Fn() -> Option<OwnedManagedHttpProxy> + Send + Sync> =
            Arc::new(|| None);
        let no_dial: ManagedDialAcquire = Arc::new(|_| None);
        let no_blocked: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::new(|_| false);
        let no_sys: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> = Arc::new(|_| None);
        let no_env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync> = Arc::new(|_| None);
        let no_fetch: FetchSessionStarter = Arc::new(|_| Box::pin(async { Ok(None) }));

        // Branch 1: running managed proxy
        let alive = Arc::new(AtomicBool::new(true));
        let owned = OwnedManagedHttpProxy {
            pid: 9001,
            generation: 1,
            endpoint: LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".into(),
                port: 17890,
            },
            proxy_alive: alive.clone(),
            dial_gate: DialGate::new_open(),
        };
        let owned_for_probe = owned.clone();
        let managed_res = resolve_subscription_proxy_route_with_probes(
            target,
            true,
            Arc::new(move || Some(owned_for_probe.clone())),
            Arc::new(|exp| exp.dial_gate.try_acquire_read()),
            no_blocked.clone(),
            no_sys.clone(),
            no_env.clone(),
            no_fetch.clone(),
        )
        .await;
        assert_eq!(managed_res.origin, ResolvedProxyOrigin::ManagedProxy);
        assert!(managed_res.notice.is_none());
        assert!(matches!(
            (managed_res.resolver)(target).unwrap(),
            HopRoute::GuardedProxy { port: 17890, .. }
        ));
        alive.store(false, Ordering::SeqCst);
        assert_eq!(
            (managed_res.resolver)(target).unwrap_err().code,
            MANAGED_PROXY_LOST_CODE
        );

        // Branch 2: Android isolated fetch session (with redacted Debug, mid-flight loss, stop receipt, and Drop cleanup)
        let stop_count = Arc::new(AtomicUsize::new(0));
        let stop_count_for_starter = stop_count.clone();
        let fetch_starter: FetchSessionStarter = Arc::new(move |ttl| {
            assert_eq!(ttl, 120);
            let stops = stop_count_for_starter.clone();
            Box::pin(async move {
                let alive = Arc::new(AtomicBool::new(true));
                let stopper: FetchSessionStopFn = Box::new(move |inst| {
                    assert_eq!(inst, "fetch-1");
                    Box::pin(async move {
                        stops.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    })
                });
                Ok(Some(ActiveFetchSession::new(
                    "fetch-1".into(),
                    "http://secret_user:secret_pass@127.0.0.1:45123".into(),
                    alive,
                    stopper,
                )))
            })
        });
        let fetch_res = resolve_subscription_proxy_route_with_probes(
            target,
            true,
            no_managed.clone(),
            no_dial.clone(),
            no_blocked.clone(),
            no_sys.clone(),
            no_env.clone(),
            fetch_starter.clone(),
        )
        .await;
        assert_eq!(fetch_res.origin, ResolvedProxyOrigin::IsolatedFetchSession);
        let session = fetch_res
            .fetch_session
            .expect("isolated fetch session must be attached");
        let debug_str = format!("{session:?}");
        assert!(
            !debug_str.contains("secret_user") && !debug_str.contains("secret_pass"),
            "ActiveFetchSession Debug must redact credentials: {debug_str}"
        );
        assert!(matches!(
            (fetch_res.resolver)(target).unwrap(),
            HopRoute::Static(Route::Proxy(ref url)) if url.contains("127.0.0.1:45123")
        ));
        session.stop_and_wait_receipt().await.unwrap();
        assert_eq!(stop_count.load(Ordering::SeqCst), 1);
        // After stop, resolver rejects further hops with managed_proxy_lost.
        assert_eq!(
            (fetch_res.resolver)(target).unwrap_err().code,
            MANAGED_PROXY_LOST_CODE
        );

        // Simulated mid-flight cancellation (Drop without explicit stop) still stops the session!
        let dropped_res = resolve_subscription_proxy_route_with_probes(
            target,
            true,
            no_managed.clone(),
            no_dial.clone(),
            no_blocked.clone(),
            no_sys.clone(),
            no_env.clone(),
            fetch_starter,
        )
        .await;
        drop(dropped_res.fetch_session);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            stop_count.load(Ordering::SeqCst),
            2,
            "Drop cleanup must still invoke stop on cancellation"
        );

        // Branch 3: system/env proxy, and NO_PROXY-excluded rule-set falls back to Direct (never NO_PROXY_AVAILABLE)
        let env_res = resolve_subscription_proxy_route_with_probes(
            target,
            true,
            no_managed.clone(),
            no_dial.clone(),
            no_blocked.clone(),
            no_sys.clone(),
            Arc::new(|key| match key {
                "HTTPS_PROXY" => Some("http://127.0.0.1:7897".into()),
                "NO_PROXY" => Some("excluded.local".into()),
                _ => None,
            }),
            no_fetch.clone(),
        )
        .await;
        assert_eq!(env_res.origin, ResolvedProxyOrigin::SystemOrEnvProxy);
        assert!(matches!(
            (env_res.resolver)(target).unwrap(),
            HopRoute::Static(Route::Proxy(ref p)) if p == "http://127.0.0.1:7897"
        ));
        assert!(matches!(
            (env_res.resolver)("http://excluded.local/rules.yaml").unwrap(),
            HopRoute::Static(Route::Direct)
        ));

        // Branch 4: no proxy available -> direct fallback with one-line Chinese notice
        let direct_res = resolve_subscription_proxy_route_with_probes(
            target,
            true,
            no_managed,
            no_dial,
            no_blocked,
            no_sys,
            no_env,
            no_fetch,
        )
        .await;
        assert_eq!(direct_res.origin, ResolvedProxyOrigin::DirectFallback);
        assert_eq!(direct_res.notice, Some(PROXY_UNAVAILABLE_DIRECT_FALLBACK_NOTICE));
        assert!(matches!(
            (direct_res.resolver)(target).unwrap(),
            HopRoute::Static(Route::Direct)
        ));

        // Auto-proxy fallback eligibility: transport/timeout = true; 401/403/404/invalid/parse = false
        assert!(is_auto_proxy_fallback_eligible(&FetchAttemptError {
            error: AppError {
                code: "upstream_error",
                message: "timeout".into(),
                details: None,
            },
            http_status: None,
            retryable_body_failure: false,
            transport_or_timeout: true,
        }));
        for status in [401u16, 403, 404] {
            assert!(!is_auto_proxy_fallback_eligible(&FetchAttemptError {
                error: AppError {
                    code: "upstream_error",
                    message: "http err".into(),
                    details: None,
                },
                http_status: Some(status),
                retryable_body_failure: false,
                transport_or_timeout: false,
            }));
        }
        assert!(!is_auto_proxy_fallback_eligible(&FetchAttemptError {
            error: AppError::invalid_argument("bad url"),
            http_status: None,
            retryable_body_failure: false,
            transport_or_timeout: true,
        }));
    }

    #[test]
    fn staged_import_commits_nodes_immediately_and_isolates_43_source_partial_failures() {
        let _serial = rule_set::TEST_RULE_SYNC_BLACKHOLE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        use znet_client_capabilities::network::{HopRoute, Route};

        let dir = tempfile::tempdir().unwrap();
        crate::services::with_test_data_dir(dir.path(), || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop_server = Arc::new(AtomicBool::new(false));
            let stop_flag = stop_server.clone();
            let server_handle = std::thread::spawn(move || {
                let mut workers = Vec::new();
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let worker_stop = stop_flag.clone();
                            workers.push(std::thread::spawn(move || {
                                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                                let mut reader = BufReader::new(match stream.try_clone() {
                                    Ok(s) => s,
                                    Err(_) => return,
                                });
                                let mut first_line = String::new();
                                if reader.read_line(&mut first_line).is_err() {
                                    return;
                                }
                                if first_line.contains("/blackhole-") {
                                    let start = std::time::Instant::now();
                                    while !worker_stop.load(Ordering::Relaxed)
                                        && start.elapsed() < Duration::from_secs(10)
                                    {
                                        std::thread::sleep(Duration::from_millis(50));
                                    }
                                    return;
                                }
                                if first_line.contains("/missing-") {
                                    let _ = stream.write_all(
                                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found",
                                    );
                                    return;
                                }
                                let body = b"payload:\n  - DOMAIN-SUFFIX,staged.example\n";
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    body.len()
                                );
                                let _ = stream.write_all(resp.as_bytes());
                                let _ = stream.write_all(body);
                            }));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
                for worker in workers {
                    let _ = worker.join();
                }
            });

            let mut yaml = String::from(
                "proxies:\n  - {name: HK-01, type: ss, server: 198.51.100.1, port: 443, cipher: aes-128-gcm, password: demo}\n  - {name: JP-01, type: ss, server: 198.51.100.2, port: 443, cipher: aes-128-gcm, password: demo}\nproxy-groups:\n  - name: Proxy\n    type: select\n    proxies: [HK-01, JP-01]\nrule-providers:\n",
            );
            for i in 0..36 {
                yaml.push_str(&format!(
                    "  ok_{i}:\n    type: http\n    behavior: classical\n    url: http://{addr}/ok-{i}.yaml\n"
                ));
            }
            for i in 0..2 {
                yaml.push_str(&format!(
                    "  missing_{i}:\n    type: http\n    behavior: classical\n    url: http://{addr}/missing-{i}.yaml\n"
                ));
            }
            for i in 0..5 {
                yaml.push_str(&format!(
                    "  blackhole_{i}:\n    type: http\n    behavior: classical\n    url: http://{addr}/blackhole-{i}.yaml\n"
                ));
            }
            yaml.push_str("rules:\n");
            for i in 0..36 {
                yaml.push_str(&format!("  - RULE-SET,ok_{i},Proxy\n"));
            }
            for i in 0..2 {
                yaml.push_str(&format!("  - RULE-SET,missing_{i},Proxy\n"));
            }
            for i in 0..5 {
                yaml.push_str(&format!("  - RULE-SET,blackhole_{i},Proxy\n"));
            }
            yaml.push_str("  - MATCH,Proxy\n");

            let parsed = parse_subscription_content_with_options(&yaml, "clash", true).unwrap();
            let mut sub = subscription_with_target("sub-staged-43", Some("cfg-staged-43"));
            sub.format = "clash".into();
            let state = AppState::with_domain_data(
                Default::default(),
                vec![],
                vec![sub.clone()],
                vec![],
                vec![],
            );
            let direct_resolver: RouteResolver = Arc::new(|_| Ok(HopRoute::Static(Route::Direct)));

            let stage1_start = std::time::Instant::now();
            let (stage1_parsed, deferred) = rt
                .block_on(prepare_stage1_parsed_subscription(
                    &state,
                    &sub,
                    parsed,
                    "Clash.Meta".into(),
                    direct_resolver,
                    false,
                    None,
                    znet_client_capabilities::network::TargetAddressPolicy::Any,
                ))
                .expect("stage 1 must succeed immediately");
            assert!(
                stage1_start.elapsed() < Duration::from_secs(1),
                "stage 1 must not block on remote rule downloads"
            );
            assert_eq!(count_proxy_nodes(&stage1_parsed.content), 2);
            crate::services::route_integrity::validate(&stage1_parsed.content).unwrap();

            let deferred = deferred.expect("stage 2 work must be scheduled");
            assert_eq!(deferred.sources.len(), 43);
            let stage2_start = std::time::Instant::now();
            let outcome = rt
                .block_on(
                    rule_set::sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
                        &state,
                        &sub.id,
                        &sub.name,
                        deferred.sources,
                        None,
                        None,
                        deferred.derived_target_policy,
                        None,
                        Duration::from_secs(8),
                    ),
                )
                .unwrap();
            let stage2_elapsed = stage2_start.elapsed();
            stop_server.store(true, Ordering::Relaxed);
            let _ = server_handle.join();

            assert!(stage2_elapsed <= Duration::from_secs(10));
            assert_eq!(outcome.artifacts.len(), 36);
            assert_eq!(outcome.failures.len(), 7);
            assert_eq!(
                format_rule_set_partial_failure_notice(&outcome.failures, 43).as_deref(),
                Some("7/43 个规则集暂未更新，可稍后重试")
            );

            let mut stage2_content = deferred.raw_content;
            let omitted: std::collections::BTreeSet<String> = outcome
                .failures
                .iter()
                .filter(|f| !f.used_previous_artifact)
                .map(|f| f.tag.clone())
                .collect();
            inject_synced_rule_sets(
                &mut stage2_content,
                &deferred.managed_tags,
                outcome.artifacts,
                &omitted,
            )
            .expect("stage 2 injection with isolated failures must validate cleanly");
            assert_eq!(count_proxy_nodes(&stage2_content), 2);
            assert_eq!(
                stage2_content["route"]["rule_sets"].as_array().unwrap().len(),
                36
            );
        });
    }

    #[test]
    fn subscription_http_404_returns_single_clean_chinese_error_with_zero_residue() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let dir = tempfile::tempdir().unwrap();
        crate::services::with_test_data_dir(dir.path(), || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = b"canary-secret-404-body";
                let resp = format!(
                    "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
            });

            let mut sub = subscription_with_target("sub-404", None);
            sub.url = format!("http://{addr}/subscribe?token=secret_token_xyz");
            sub.format = "clash".into();
            let state = AppState::with_domain_data(
                Default::default(),
                vec![],
                vec![sub.clone()],
                vec![],
                vec![],
            );

            let err = rt
                .block_on(Box::pin(sync_with_publish_and_derived_target_policy(
                    &state,
                    sub,
                    znet_client_capabilities::network::TargetAddressPolicy::Any,
                    |_upsert| async {
                        panic!("HTTP 404 must never publish any partial profile");
                    },
                )))
                .expect_err("HTTP 404 must fail cleanly");
            server.join().unwrap();

            assert_eq!(err.code, "upstream_error");
            assert_eq!(
                err.message,
                "订阅链接不存在或已失效（HTTP 404），请检查订阅地址"
            );
            assert!(!err.message.contains("secret_token_xyz"));
            assert!(!err.message.contains("canary-secret-404-body"));
            assert!(lock(state.proxy_configs(), "proxy_config").unwrap().is_empty());
            assert!(lock(state.rule_sets(), "rule_set").unwrap().is_empty());
        });
    }

    #[tokio::test]
    async fn p1b_p1c_fetch_session_error_preserved_ttl_bounded_and_expiry_disables_alive() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use znet_client_capabilities::network::Route;

        // P2 bonus: Route::Proxy Debug always redacts credentials.
        let proxy_debug = format!(
            "{:?}",
            Route::Proxy("http://ephemeral_user:ephemeral_pass@127.0.0.1:44444".into())
        );
        assert!(
            !proxy_debug.contains("ephemeral_user") && !proxy_debug.contains("ephemeral_pass"),
            "Route::Proxy Debug must redact credentials: {proxy_debug}"
        );

        // P1-C: compute_fetch_session_ttl_seconds strictly stays within 10..=120s.
        assert_eq!(compute_fetch_session_ttl_seconds(Duration::from_secs(0)), 15);
        assert_eq!(compute_fetch_session_ttl_seconds(Duration::from_secs(90)), 105);
        assert_eq!(compute_fetch_session_ttl_seconds(Duration::from_secs(240)), 120);

        let target = "https://sub.example.com/feed";
        let no_managed = Arc::new(|| None);
        let no_dial: ManagedDialAcquire = Arc::new(|_| None);
        let no_blocked = Arc::new(|_: &str| false);
        let no_sys = Arc::new(|_: &str| None);
        let no_env = Arc::new(|_: &str| None);

        // P1-B: fetch_session_starter failure is NOT swallowed; nativeError is preserved while
        // still allowing fallback to direct.
        let failing_starter: FetchSessionStarter = Arc::new(|ttl| {
            assert!((MIN_FETCH_SESSION_TTL_SECONDS..=MAX_FETCH_SESSION_TTL_SECONDS).contains(&ttl));
            Box::pin(async {
                Err(AppError {
                    code: "fetch_session_start_failed",
                    message: "临时订阅拉取会话启动失败（fetch_selected_outbound_required）".into(),
                    details: Some(json!({ "nativeError": "fetch_selected_outbound_required" })),
                })
            })
        });
        let failed_res = resolve_subscription_proxy_route_with_probes_and_ttl(
            target,
            true,
            300, // deliberately out-of-range: must be clamped to 120s
            no_managed.clone(),
            no_dial.clone(),
            no_blocked.clone(),
            no_sys.clone(),
            no_env.clone(),
            failing_starter,
        )
        .await;
        assert_eq!(failed_res.origin, ResolvedProxyOrigin::DirectFallback);
        let preserved = failed_res
            .fetch_session_error
            .expect("fetch_session_starter error must not be swallowed");
        assert_eq!(preserved.code, "fetch_session_start_failed");
        assert_eq!(
            preserved.details.as_ref().and_then(|d| d.get("nativeError")),
            Some(&json!("fetch_selected_outbound_required"))
        );

        // P1-C: Once ActiveFetchSession passes its deadline, resolver rejects hops AND flips alive=false.
        let alive_flag = Arc::new(AtomicBool::new(true));
        let alive_for_starter = alive_flag.clone();
        let expired_starter: FetchSessionStarter = Arc::new(move |_ttl| {
            let alive = alive_for_starter.clone();
            Box::pin(async move {
                let stopper: FetchSessionStopFn = Box::new(|_| Box::pin(async { Ok(()) }));
                Ok(Some(ActiveFetchSession::new_with_deadline(
                    "fetch-expired".into(),
                    "http://u:p@127.0.0.1:45999".into(),
                    alive,
                    std::time::Instant::now() - Duration::from_secs(1),
                    stopper,
                )))
            })
        });
        let expired_res = resolve_subscription_proxy_route_with_probes_and_ttl(
            target,
            true,
            90,
            no_managed,
            no_dial,
            no_blocked,
            no_sys,
            no_env,
            expired_starter,
        )
        .await;
        assert_eq!(expired_res.origin, ResolvedProxyOrigin::IsolatedFetchSession);
        assert_eq!(
            (expired_res.resolver)(target).unwrap_err().code,
            MANAGED_PROXY_LOST_CODE
        );
        assert!(
            !alive_flag.load(Ordering::SeqCst),
            "expired fetch session must flip alive to false"
        );
        if let Some(session) = expired_res.fetch_session {
            let _ = session.stop_and_wait_receipt().await;
        }
    }
}

#[cfg(test)]
#[path = "subscription_capability_tests.rs"]
mod capability_tests;

#[cfg(test)]
#[path = "subscription_stack_tests.rs"]
mod stack_tests;
