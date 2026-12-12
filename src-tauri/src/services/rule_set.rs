use crate::models::logs::{HostDiagnosticEvent as HostEvent, ScheduleEvent};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};
use zero_rule::protocol::{decode_json, encode_json};
use zero_rule::zrs::{encode, verify, RuleSetMetadata, VerifyMode};
use zero_rule::RuleSetCompiler;

use crate::errors::{AppError, AppResult};
use crate::models::logs::LogLevel;
use crate::models::rule_set::{
    RuleSetKernelPayload, RuleSetProfile, RuleSetSource, RuleSetSourceState, RuleSetSummary,
    RuleSetSyncAllOutcome, RuleSetUpsert, ZrsArtifact,
};
use crate::services::common::{
    begin_in_flight, generated_store_id, is_in_flight, lock, normalize_optional,
    normalize_required, now_unix_ms,
};
use crate::services::{data_dir, domain_store, logs, rule_overlay};
use crate::state::app_state::AppState;

const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_LOCAL_VISUAL_RULES: usize = 1_000;
const MIN_UPDATE_INTERVAL_SECS: u64 = 60;
const AUTO_UPDATE_TICK_SECS: u64 = 60;
const AUTO_UPDATE_MAX_RETRIES: u32 = 3;
const AUTO_UPDATE_RETRY_BASE_SECS: u64 = 60;
const AUTO_UPDATE_RETRY_MAX_SECS: u64 = 15 * 60;
const DEFAULT_USER_AGENT: &str = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug)]
pub(crate) struct ManagedRuleSetSource {
    pub tag: String,
    pub url: String,
    pub format: String,
    pub update_interval_secs: Option<u64>,
    pub user_agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManagedRuleSetArtifact {
    pub tag: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManagedRuleSetFailure {
    pub tag: String,
    pub message: String,
    pub used_previous_artifact: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ManagedRuleSetSyncOutcome {
    pub artifacts: Vec<ManagedRuleSetArtifact>,
    pub failures: Vec<ManagedRuleSetFailure>,
    pub omitted_tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ManagedRuleSourceConversion {
    Compiled(Value),
    OmittedAllUnsupported {
        skipped_unsupported: usize,
        skipped_types: Vec<String>,
    },
}

enum ManagedSourceSyncItem {
    Artifact(ZrsArtifact, RuleSetSourceState, Option<u64>, u64),
    OmittedAllUnsupported {
        skipped_unsupported: usize,
        skipped_types: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct AutoUpdateRetryState {
    failed_attempts: u32,
    next_attempt_at_unix_ms: u64,
    cycle_updated_at_unix_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AutoUpdateAttemptKind {
    Initial,
    Retry { number: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DueRuleSet {
    id: String,
    name: String,
    interval_secs: u64,
    updated_at_unix_ms: u64,
    kind: AutoUpdateAttemptKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AutoUpdateFailureDisposition {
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

pub fn list(state: State<'_, AppState>) -> AppResult<Vec<RuleSetSummary>> {
    // Subscription-owned providers are implementation details of subscription
    // conversion. They share persistence with rule assets, but are not GUI
    // resources and must not cross the rule-set command boundary.
    Ok(gui_owned_rule_sets(&lock(state.rule_sets(), "rule_set")?))
}

pub fn get(state: State<'_, AppState>, id: String) -> AppResult<RuleSetProfile> {
    let id = normalize_required(id, "id")?;
    lock(state.rule_sets(), "rule_set")?
        .iter()
        .find(|item| item.id == id && !is_subscription_managed_rule_set(item))
        .cloned()
        .ok_or_else(|| AppError::not_found("rule_set", id))
}

pub async fn upsert(state: State<'_, AppState>, input: RuleSetUpsert) -> AppResult<RuleSetProfile> {
    let name = normalize_required(input.name, "name")?;
    let id = normalize_optional(input.id).unwrap_or_else(|| generated_store_id("rule-set"));
    let _in_flight = begin_in_flight(state.rule_set_updates(), "rule_set", &id)?;
    let previous_profile = lock(state.rule_sets(), "rule_set")?
        .iter()
        .find(|item| item.id == id)
        .cloned();
    if previous_profile.as_ref().is_some_and(|item| item.built_in) {
        return Err(AppError::invalid_argument(
            "built-in rules can be rebound or disabled, but not edited",
        ));
    }
    if previous_profile
        .as_ref()
        .is_some_and(is_subscription_managed_rule_set)
    {
        return Err(AppError::invalid_argument(
            "subscription-managed rules must be changed through their subscription",
        ));
    }
    let previous = previous_profile.as_ref().map(|item| {
        (
            item.source.clone(),
            item.source_state.clone(),
            item.last_sync_at_unix_ms,
        )
    });
    let source = input.source.map(normalize_source).transpose()?;
    let same_source = previous
        .as_ref()
        .and_then(|(source, _, _)| source.as_ref())
        .zip(source.as_ref())
        .is_some_and(|(old, new)| old.url == new.url);
    let (semantic_ir, source_state, did_sync) = match input.semantic_ir {
        Some(ir) => (
            canonical_ir(ir, &name)?,
            if same_source {
                previous
                    .as_ref()
                    .map(|(_, state, _)| state.clone())
                    .unwrap_or_default()
            } else {
                RuleSetSourceState::default()
            },
            false,
        ),
        None => {
            let source = source.as_ref().ok_or_else(|| {
                AppError::invalid_argument("semanticIr is required without a subscription source")
            })?;
            let FetchOutcome::Modified(resource) =
                fetch_source(state.capabilities().clone(), source, None).await?
            else {
                return Err(AppError::internal(
                    "new rule source unexpectedly returned not modified",
                ));
            };
            (
                convert_source(resource_text(&resource)?, &source.format, &name)?,
                resource.state,
                true,
            )
        }
    };
    if source.is_none()
        && semantic_ir
            .get("rules")
            .and_then(Value::as_array)
            .is_some_and(|rules| rules.len() > MAX_LOCAL_VISUAL_RULES)
    {
        return Err(AppError::invalid_argument(format!(
            "local visual rule sets are limited to {MAX_LOCAL_VISUAL_RULES} entries; use an external source for larger assets"
        )));
    }
    let artifact = build_zrs_artifact(state.capabilities(), &id, &semantic_ir)?;
    let stored_semantic_ir = if source.is_some() {
        empty_semantic_ir(&name)
    } else {
        semantic_ir
    };
    let now = now_unix_ms();
    let profile = RuleSetProfile {
        id: id.clone(),
        name,
        enabled: input.enabled.unwrap_or(true),
        built_in: false,
        provenance: None,
        managed_by_subscription_id: previous_profile
            .as_ref()
            .and_then(|item| item.managed_by_subscription_id.clone()),
        common_binding: previous_profile
            .as_ref()
            .and_then(|item| item.common_binding.clone()),
        semantic_ir: stored_semantic_ir,
        source: source.clone(),
        source_state,
        artifact: Some(artifact),
        updated_at_unix_ms: now,
        last_sync_at_unix_ms: if did_sync {
            Some(now)
        } else if same_source {
            previous.and_then(|(_, _, last_sync)| last_sync)
        } else {
            None
        },
        last_error: None,
    };

    let mut items = lock(state.rule_sets(), "rule_set")?;
    let mut next = items.clone();
    match next.iter_mut().find(|item| item.id == id) {
        Some(existing) => *existing = profile.clone(),
        None => next.push(profile.clone()),
    }
    domain_store::save_rule_sets(&next)?;
    *items = next;
    Ok(profile)
}

/// Download an external rule file, adapt it into the canonical kernel semantics,
/// then build and atomically publish a new immutable ZRS generation.
pub async fn update(state: State<'_, AppState>, id: String) -> AppResult<RuleSetProfile> {
    update_by_id(state.inner(), id)
        .await
        .map(|(profile, _)| profile)
}

async fn update_by_id(state: &AppState, id: String) -> AppResult<(RuleSetProfile, bool)> {
    let id = normalize_required(id, "id")?;
    let _in_flight = begin_in_flight(state.rule_set_updates(), "rule_set", &id)?;
    let profile = lock(state.rule_sets(), "rule_set")?
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("rule_set", id.clone()))?;
    if is_subscription_managed_rule_set(&profile) {
        return Err(AppError::invalid_argument(
            "subscription-managed rules must be updated through their subscription",
        ));
    }
    let source = profile
        .source
        .clone()
        .ok_or_else(|| AppError::invalid_argument("this rule asset has no subscription source"))?;
    let result = async {
        match fetch_source(
            state.capabilities().clone(),
            &source,
            Some(&profile.source_state),
        )
        .await?
        {
            FetchOutcome::NotModified(source_state) => Ok::<_, AppError>((None, source_state)),
            FetchOutcome::Modified(resource) => {
                let semantic_ir =
                    convert_source(resource_text(&resource)?, &source.format, &profile.name)?;
                let artifact = build_zrs_artifact(state.capabilities(), &profile.id, &semantic_ir)?;
                Ok((Some((semantic_ir, artifact)), resource.state))
            }
        }
    }
    .await;

    let mut items = lock(state.rule_sets(), "rule_set")?;
    let mut next = items.clone();
    let item = next
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or_else(|| AppError::not_found("rule_set", id))?;
    match result {
        Ok((changed, source_state)) => {
            let was_updated = changed.is_some();
            if let Some((semantic_ir, artifact)) = changed {
                item.semantic_ir = if item.source.is_some() {
                    empty_semantic_ir(&item.name)
                } else {
                    semantic_ir
                };
                item.artifact = Some(artifact);
                item.last_sync_at_unix_ms = Some(now_unix_ms());
                item.updated_at_unix_ms = now_unix_ms();
            }
            item.source_state = source_state;
            item.last_error = None;
            let updated = item.clone();
            domain_store::save_rule_sets(&next)?;
            *items = next;
            Ok((updated, was_updated))
        }
        Err(error) => {
            // Keep the last known-good semantic rules and ZRS generation active.
            item.last_error = Some(error.message.clone());
            item.source_state.last_checked_at_unix_ms = Some(now_unix_ms());
            domain_store::save_rule_sets(&next)?;
            *items = next;
            Err(error)
        }
    }
}

pub async fn update_all(state: State<'_, AppState>) -> AppResult<RuleSetSyncAllOutcome> {
    update_all_with_state(state.inner()).await
}

async fn update_all_with_state(state: &AppState) -> AppResult<RuleSetSyncAllOutcome> {
    let ids = lock(state.rule_sets(), "rule_set")?
        .iter()
        .filter(|item| {
            item.enabled && item.source.is_some() && !is_subscription_managed_rule_set(item)
        })
        .map(|item| item.id.clone())
        .collect::<Vec<_>>();
    let mut outcome = RuleSetSyncAllOutcome {
        total: ids.len(),
        updated: 0,
        unchanged: 0,
        failed: 0,
    };
    for id in ids {
        match update_by_id(state, id).await {
            Ok((_, true)) => outcome.updated += 1,
            Ok((_, false)) => outcome.unchanged += 1,
            Err(_) => outcome.failed += 1,
        }
    }
    Ok(outcome)
}

#[cfg(test)]
pub(crate) async fn sync_managed_subscription_sources_with_route(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    route_resolver: Option<crate::services::subscription::RouteResolver>,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    sync_managed_subscription_sources_authorized_with_route_and_policy(
        state,
        subscription_id,
        subscription_name,
        sources,
        None,
        route_resolver,
        znet_client_capabilities::network::TargetAddressPolicy::PublicDomainsAllowProxied,
    )
    .await
}

#[cfg(test)]
pub(crate) async fn sync_managed_subscription_sources_with_route_and_policy(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    route_resolver: Option<crate::services::subscription::RouteResolver>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    sync_managed_subscription_sources_authorized_with_route_and_policy(
        state,
        subscription_id,
        subscription_name,
        sources,
        None,
        route_resolver,
        target_policy,
    )
    .await
}

#[cfg(test)]
pub(crate) static TEST_RULE_SYNC_BLACKHOLE_LOCK: std::sync::Mutex<()> =
    std::sync::Mutex::new(());

// Bound both in-flight requests and completed response bodies across subscription passes.
const RULE_FETCH_WIDTH: usize = 6;
pub(crate) const RULE_SYNC_TOTAL_BUDGET: Duration = Duration::from_secs(90);
static RULE_FETCH_SLOTS: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(RULE_FETCH_WIDTH);

fn is_fatal_route_policy_error(error: &AppError) -> bool {
    error.code != "no_proxy_available"
}

fn independent_prefix(sources: &[ManagedRuleSetSource]) -> usize {
    independent_segment_len(sources).min(RULE_FETCH_WIDTH)
}

fn independent_segment_len(sources: &[ManagedRuleSetSource]) -> usize {
    let mut tags = std::collections::HashSet::new();
    let mut urls = std::collections::HashSet::new();
    for (index, source) in sources.iter().enumerate() {
        let Ok(mut url) = reqwest::Url::parse(source.url.trim()) else {
            return index.max(1);
        };
        url.set_fragment(None);
        if !tags.insert(&source.tag) || !urls.insert(url) {
            return index;
        }
    }
    sources.len()
}

#[cfg(test)]
pub(crate) async fn sync_managed_subscription_sources_authorized_with_route_and_policy(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    authorize: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    route_resolver: Option<crate::services::subscription::RouteResolver>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress(
        state,
        subscription_id,
        subscription_name,
        sources,
        authorize,
        route_resolver,
        target_policy,
        None,
    )
    .await
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    authorize: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    route_resolver: Option<crate::services::subscription::RouteResolver>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    on_progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
        state,
        subscription_id,
        subscription_name,
        sources,
        authorize,
        route_resolver,
        target_policy,
        on_progress,
        RULE_SYNC_TOTAL_BUDGET,
    )
    .await
}

/// Prepare verified ZRS generations for rule providers owned by an ordinary URL subscription.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    authorize: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    route_resolver: Option<crate::services::subscription::RouteResolver>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    on_progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
    total_budget: Duration,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    let check = || authorize.map_or(Ok(()), |authorize| authorize());
    check()?;
    let id_prefix = managed_rule_set_id_prefix(subscription_id);
    let current = lock(state.rule_sets(), "rule_set")?.clone();
    let previous_sources = owned_subscription_sources(&current, subscription_id)?;
    let now = now_unix_ms();
    let sync_deadline = tokio::time::Instant::now() + total_budget;
    let total_sources = sources.len();
    let mut completed_sources = 0usize;
    let mut prepared = Vec::with_capacity(sources.len());
    let mut artifacts = Vec::with_capacity(sources.len());
    let mut failures = Vec::new();
    let mut omitted_tags = Vec::new();
    let mut budget_exhausted = false;

    let batch =
        std::sync::Arc::new(znet_client_capabilities::network::ConditionalGetBatch::default());
    let mirror_preference = std::sync::Arc::new(MirrorPreference::default());
    let route_policy_cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let route_resolver =
        route_resolver.map(|inner| -> crate::services::subscription::RouteResolver {
            let cancelled = route_policy_cancelled.clone();
            std::sync::Arc::new(move |target_url: &str| {
                if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err(AppError::internal("rule fetch cancelled by route policy"));
                }
                inner(target_url)
            })
        });
    let mut remaining = sources.as_slice();
    while !remaining.is_empty() {
        let (segment_len, max_concurrency) = if authorize.is_some() {
            // External authorizers run sequentially so revocation halts before later dials.
            (1, 1)
        } else {
            (independent_segment_len(remaining), RULE_FETCH_WIDTH)
        };
        let (group, tail) = remaining.split_at(segment_len);
        remaining = tail;

        let mut planned = Vec::with_capacity(group.len());
        for managed in group {
            check()?;
            let id = managed_rule_set_id(&id_prefix, &managed.tag);
            let previous = current.iter().find(|item| item.id == id);
            let raw = RuleSetSource {
                url: managed.url.clone(),
                format: managed.format.clone(),
                update_interval_secs: managed.update_interval_secs,
                user_agent: managed.user_agent.clone(),
            };
            let normalized = normalize_managed_source(raw.clone());
            planned.push((managed, id, previous, raw, normalized));
        }

        if budget_exhausted || tokio::time::Instant::now() >= sync_deadline {
            budget_exhausted = true;
            for (managed, id, previous, raw, normalized) in planned {
                let source = normalized.unwrap_or(raw);
                push_managed_source_failure(
                    &mut prepared,
                    &mut artifacts,
                    &mut failures,
                    previous,
                    id,
                    subscription_id,
                    subscription_name,
                    &managed.tag,
                    source,
                    AppError::internal("规则集同步超过总期限，可稍后重试"),
                    now,
                );
                completed_sources = completed_sources.saturating_add(1).min(total_sources);
                if let Some(cb) = on_progress {
                    cb(completed_sources, total_sources);
                }
            }
            continue;
        }

        // Pre-validate every source URL against the route policy BEFORE spawning any
        // concurrent network workers so a fatal route-policy rejection (e.g. invalidated
        // managed proxy or strict NO_PROXY exclusion) aborts with 0 dials. Non-fatal
        // `no_proxy_available` errors never trigger `abort_all`.
        let mut pre_failed: Vec<Option<AppError>> = vec![None; planned.len()];
        if let Some(resolver) = route_resolver.as_ref() {
            for (index, (_, _, _, _, normalized)) in planned.iter().enumerate() {
                if let Ok(source) = normalized {
                    if let Err(error) = resolver(&source.url) {
                        if is_fatal_route_policy_error(&error) {
                            route_policy_cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
                            return Err(error);
                        }
                        pre_failed[index] = Some(error);
                    }
                }
            }
        }

        let data_root = data_dir()?;
        // A dropped collector closes the sender side before queued workers start.
        let (window, _) = tokio::sync::watch::channel(());
        let mut results: Vec<Option<Result<ManagedSourceSyncItem, AppError>>> =
            (0..planned.len()).map(|_| None).collect();

        if authorize.is_some() {
            // Sequential authorized mode: check() runs between fetch and disk publish.
            for (index, (managed, id, previous, _raw, normalized)) in planned.iter().enumerate() {
                if let Some(error) = pre_failed[index].take() {
                    results[index] = Some(Err(error));
                    completed_sources = completed_sources.saturating_add(1).min(total_sources);
                    if let Some(cb) = on_progress {
                        cb(completed_sources, total_sources);
                    }
                    continue;
                }
                if tokio::time::Instant::now() >= sync_deadline {
                    budget_exhausted = true;
                    results[index] = Some(Err(AppError::internal(
                        "规则集同步超过总期限，可稍后重试",
                    )));
                    completed_sources = completed_sources.saturating_add(1).min(total_sources);
                    if let Some(cb) = on_progress {
                        cb(completed_sources, total_sources);
                    }
                    continue;
                }
                let source = match normalized {
                    Ok(source) => source,
                    Err(error) => {
                        results[index] = Some(Err(error.clone()));
                        completed_sources = completed_sources.saturating_add(1).min(total_sources);
                        if let Some(cb) = on_progress {
                            cb(completed_sources, total_sources);
                        }
                        continue;
                    }
                };
                let prior = previous
                    .filter(|item| {
                        item.source
                            .as_ref()
                            .is_some_and(|old| old.url == source.url && old.format == source.format)
                    })
                    .map(|item| item.source_state.clone());
                let slot = match tokio::time::timeout_at(sync_deadline, RULE_FETCH_SLOTS.acquire())
                    .await
                {
                    Ok(Ok(slot)) => slot,
                    Ok(Err(_)) => return Err(AppError::internal("rule download slots closed")),
                    Err(_) => {
                        budget_exhausted = true;
                        results[index] = Some(Err(AppError::internal(
                            "规则集同步超过总期限，可稍后重试",
                        )));
                        completed_sources = completed_sources.saturating_add(1).min(total_sources);
                        if let Some(cb) = on_progress {
                            cb(completed_sources, total_sources);
                        }
                        continue;
                    }
                };
                let manager = state.capabilities().clone();
                let batch_ref = batch.clone();
                let mirror_pref_ref = mirror_preference.clone();
                let request = source.clone();
                let worker_route_resolver = route_resolver.clone();
                let cancelled = window.subscribe();
                let fetch_task = tauri::async_runtime::spawn_blocking(move || {
                    let result = if cancelled.has_changed().is_err() {
                        Err(RuleFetchFailure::Source(AppError::internal(
                            "rule fetch cancelled",
                        )))
                    } else {
                        fetch_source_blocking_with_resolver_classified(
                            manager,
                            &request,
                            prior.as_ref(),
                            Some(&batch_ref),
                            worker_route_resolver.as_ref(),
                            target_policy,
                            Some(&mirror_pref_ref),
                        )
                    };
                    drop(slot);
                    result
                });
                let fetched = match tokio::time::timeout_at(sync_deadline, fetch_task).await {
                    Ok(joined) => joined.map_err(|error| {
                        RuleFetchFailure::Source(AppError::internal(format!(
                            "rule download worker failed: {error}"
                        )))
                    }),
                    Err(_) => {
                        budget_exhausted = true;
                        Ok(Err(RuleFetchFailure::Source(AppError::internal(
                            "规则集同步超过总期限，可稍后重试",
                        ))))
                    }
                };
                let response = match fetched {
                    Ok(Ok(outcome)) => Ok(outcome),
                    Ok(Err(RuleFetchFailure::RoutePolicy(error)))
                    | Err(RuleFetchFailure::RoutePolicy(error)) => {
                        if is_fatal_route_policy_error(&error) {
                            route_policy_cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
                            return Err(error);
                        }
                        Err(error)
                    }
                    Ok(Err(RuleFetchFailure::Source(error)))
                    | Err(RuleFetchFailure::Source(error)) => Err(error),
                };
                let item_result = match response {
                    Ok(FetchOutcome::Modified(resource)) => {
                        check()?;
                        let manager = state.capabilities().clone();
                        let data_root_owned = data_root.clone();
                        let id_owned = id.clone();
                        let format_owned = source.format.clone();
                        let tag_owned = managed.tag.clone();
                        let display_name = format!("{subscription_name} / {}", managed.tag);
                        tauri::async_runtime::spawn_blocking(move || {
                            compile_and_publish_managed_resource(
                                &manager,
                                &data_root_owned,
                                &id_owned,
                                &tag_owned,
                                &format_owned,
                                &display_name,
                                resource,
                                now,
                            )
                        })
                        .await
                        .map_err(|error| {
                            AppError::internal(format!("rule compile worker failed: {error}"))
                        })
                        .and_then(|res| res)
                    }
                    Ok(FetchOutcome::NotModified(source_state)) => {
                        resolve_not_modified_managed_item(*previous, &managed.tag, source_state)
                    }
                    Err(error) => Err(error),
                };
                results[index] = Some(item_result);
                completed_sources = completed_sources.saturating_add(1).min(total_sources);
                if let Some(cb) = on_progress {
                    cb(completed_sources, total_sources);
                }
            }
        } else {
            // Sliding concurrent pipeline: fetch + parse + compile + ZRS encode + disk publish
            // all execute inside spawn_blocking workers bounded by RULE_FETCH_SLOTS and total_budget.
            let mut join_set = tokio::task::JoinSet::new();
            let mut window = Some(window);
            'spawn_loop: for (index, (managed, id, previous, _raw, normalized)) in
                planned.iter().enumerate()
            {
                if let Some(error) = pre_failed[index].take() {
                    results[index] = Some(Err(error));
                    completed_sources = completed_sources.saturating_add(1).min(total_sources);
                    if let Some(cb) = on_progress {
                        cb(completed_sources, total_sources);
                    }
                    continue;
                }
                if tokio::time::Instant::now() >= sync_deadline {
                    budget_exhausted = true;
                    break 'spawn_loop;
                }
                let source = match normalized {
                    Ok(source) => source,
                    Err(error) => {
                        results[index] = Some(Err(error.clone()));
                        completed_sources = completed_sources.saturating_add(1).min(total_sources);
                        if let Some(cb) = on_progress {
                            cb(completed_sources, total_sources);
                        }
                        continue;
                    }
                };
                while join_set.len() >= max_concurrency {
                    match tokio::time::timeout_at(sync_deadline, join_set.join_next()).await {
                        Ok(Some(joined)) => {
                            let (done_index, outcome) = joined.map_err(|error| {
                                AppError::internal(format!(
                                    "rule pipeline worker panicked: {error}"
                                ))
                            })?;
                            match outcome {
                                Ok(item) => {
                                    results[done_index] = Some(Ok(item));
                                }
                                Err(RuleFetchFailure::RoutePolicy(error)) => {
                                    if is_fatal_route_policy_error(&error) {
                                        route_policy_cancelled
                                            .store(true, std::sync::atomic::Ordering::SeqCst);
                                        drop(window.take());
                                        join_set.abort_all();
                                        return Err(error);
                                    }
                                    results[done_index] = Some(Err(error));
                                }
                                Err(RuleFetchFailure::Source(error)) => {
                                    results[done_index] = Some(Err(error));
                                }
                            }
                            completed_sources =
                                completed_sources.saturating_add(1).min(total_sources);
                            if let Some(cb) = on_progress {
                                cb(completed_sources, total_sources);
                            }
                        }
                        Ok(None) => break,
                        Err(_) => {
                            budget_exhausted = true;
                            drop(window.take());
                            join_set.abort_all();
                            break 'spawn_loop;
                        }
                    }
                }
                let slot = match tokio::time::timeout_at(sync_deadline, RULE_FETCH_SLOTS.acquire())
                    .await
                {
                    Ok(Ok(slot)) => slot,
                    Ok(Err(_)) => return Err(AppError::internal("rule download slots closed")),
                    Err(_) => {
                        budget_exhausted = true;
                        drop(window.take());
                        join_set.abort_all();
                        break 'spawn_loop;
                    }
                };
                let prior = previous
                    .filter(|item| {
                        item.source
                            .as_ref()
                            .is_some_and(|old| old.url == source.url && old.format == source.format)
                    })
                    .map(|item| item.source_state.clone());
                let prev_owned = (*previous).cloned();
                let manager = state.capabilities().clone();
                let batch_ref = batch.clone();
                let mirror_pref_ref = mirror_preference.clone();
                let request = source.clone();
                let worker_route_resolver = route_resolver.clone();
                let Some(cancelled) = window.as_ref().map(|w| w.subscribe()) else {
                    drop(slot);
                    budget_exhausted = true;
                    break 'spawn_loop;
                };
                let data_root_owned = data_root.clone();
                let id_owned = id.clone();
                let tag_owned = managed.tag.clone();
                let display_name = format!("{subscription_name} / {}", managed.tag);
                join_set.spawn(async move {
                    let result = tauri::async_runtime::spawn_blocking(move || {
                        let outcome = if cancelled.has_changed().is_err() {
                            Err(RuleFetchFailure::Source(AppError::internal(
                                "rule fetch cancelled",
                            )))
                        } else {
                            match fetch_source_blocking_with_resolver_classified(
                                manager.clone(),
                                &request,
                                prior.as_ref(),
                                Some(&batch_ref),
                                worker_route_resolver.as_ref(),
                                target_policy,
                                Some(&mirror_pref_ref),
                            ) {
                                Ok(FetchOutcome::Modified(resource)) => {
                                    compile_and_publish_managed_resource(
                                        &manager,
                                        &data_root_owned,
                                        &id_owned,
                                        &tag_owned,
                                        &request.format,
                                        &display_name,
                                        resource,
                                        now,
                                    )
                                    .map_err(RuleFetchFailure::Source)
                                }
                                Ok(FetchOutcome::NotModified(source_state)) => {
                                    resolve_not_modified_managed_item(
                                        prev_owned.as_ref(),
                                        &tag_owned,
                                        source_state,
                                    )
                                    .map_err(RuleFetchFailure::Source)
                                }
                                Err(failure) => Err(failure),
                            }
                        };
                        drop(slot);
                        outcome
                    })
                    .await
                    .unwrap_or_else(|error| {
                        Err(RuleFetchFailure::Source(AppError::internal(format!(
                            "rule download worker failed: {error}"
                        ))))
                    });
                    (index, result)
                });
            }
            if !budget_exhausted {
                while !join_set.is_empty() {
                    match tokio::time::timeout_at(sync_deadline, join_set.join_next()).await {
                        Ok(Some(joined)) => {
                            let (done_index, outcome) = joined.map_err(|error| {
                                AppError::internal(format!(
                                    "rule pipeline worker panicked: {error}"
                                ))
                            })?;
                            match outcome {
                                Ok(item) => {
                                    results[done_index] = Some(Ok(item));
                                }
                                Err(RuleFetchFailure::RoutePolicy(error)) => {
                                    if is_fatal_route_policy_error(&error) {
                                        route_policy_cancelled
                                            .store(true, std::sync::atomic::Ordering::SeqCst);
                                        drop(window.take());
                                        join_set.abort_all();
                                        return Err(error);
                                    }
                                    results[done_index] = Some(Err(error));
                                }
                                Err(RuleFetchFailure::Source(error)) => {
                                    results[done_index] = Some(Err(error));
                                }
                            }
                            completed_sources =
                                completed_sources.saturating_add(1).min(total_sources);
                            if let Some(cb) = on_progress {
                                cb(completed_sources, total_sources);
                            }
                        }
                        Ok(None) => break,
                        Err(_) => {
                            budget_exhausted = true;
                            drop(window.take());
                            join_set.abort_all();
                            break;
                        }
                    }
                }
            }
            if budget_exhausted {
                for slot in &mut results {
                    if slot.is_none() {
                        *slot = Some(Err(AppError::internal(
                            "规则集同步超过总期限，可稍后重试",
                        )));
                        completed_sources = completed_sources.saturating_add(1).min(total_sources);
                        if let Some(cb) = on_progress {
                            cb(completed_sources, total_sources);
                        }
                    }
                }
            }
        }

        // Commit prepared profiles and artifacts in exact deterministic input order.
        for ((managed, id, previous, raw, normalized), result) in
            planned.into_iter().zip(results.into_iter())
        {
            let source = normalized.unwrap_or(raw);
            let result = result.unwrap_or_else(|| {
                Err(AppError::internal(
                    "missing managed rule source sync result",
                ))
            });
            let (artifact, source_state, last_sync_at_unix_ms, updated_at_unix_ms) = match result {
                Ok(ManagedSourceSyncItem::Artifact(
                    artifact,
                    source_state,
                    last_sync_at_unix_ms,
                    updated_at_unix_ms,
                )) => (
                    artifact,
                    source_state,
                    last_sync_at_unix_ms,
                    updated_at_unix_ms,
                ),
                Ok(ManagedSourceSyncItem::OmittedAllUnsupported {
                    skipped_unsupported,
                    skipped_types,
                }) => {
                    crate::services::file_logger::emit(
                        "warn",
                        "subscription",
                        "subscription.rule_provider.omitted_all_unsupported",
                        Some(json!({
                            "subscriptionId": subscription_id,
                            "subscriptionName": subscription_name,
                            "tag": managed.tag,
                            "skippedUnsupported": skipped_unsupported,
                            "skippedTypes": skipped_types,
                            "reason": "all entries in managed rule-provider use matchers unsupported by Zero Rule IR v1"
                        })),
                    );
                    omitted_tags.push(managed.tag.clone());
                    continue;
                }
                Err(error) => {
                    push_managed_source_failure(
                        &mut prepared,
                        &mut artifacts,
                        &mut failures,
                        previous,
                        id,
                        subscription_id,
                        subscription_name,
                        &managed.tag,
                        source,
                        error,
                        now,
                    );
                    continue;
                }
            };

            artifacts.push(ManagedRuleSetArtifact {
                tag: managed.tag.clone(),
                path: artifact.path.clone(),
            });
            prepared.push(RuleSetProfile {
                id,
                name: format!("{subscription_name} / {}", managed.tag),
                enabled: true,
                built_in: false,
                provenance: None,
                managed_by_subscription_id: Some(subscription_id.to_string()),
                common_binding: None,
                semantic_ir: empty_managed_semantic_ir(subscription_name, &managed.tag),
                source: Some(source),
                source_state,
                artifact: Some(artifact),
                updated_at_unix_ms,
                last_sync_at_unix_ms,
                last_error: None,
            });
        }
    }

    // Another subscription or manual rule may have completed while downloads
    // were in flight. Replace only this subscription's namespace.
    let mut rules = lock(state.rule_sets(), "rule_set")?;
    if !subscription_sources_match(
        &owned_subscription_sources(&rules, subscription_id)?,
        &previous_sources,
    )? {
        return Err(AppError::conflict(
            "rule_set",
            subscription_id,
            "订阅规则来源在下载期间发生变化，未覆盖新材料",
        ));
    }
    let next = replace_subscription_sources(&rules, subscription_id, prepared)?;
    check()?;
    if let Some(authorize) = authorize {
        domain_store::save_rule_sets_authorized(&next, authorize)?;
    } else {
        domain_store::save_rule_sets(&next)?;
    }
    *rules = next;
    Ok(ManagedRuleSetSyncOutcome {
        artifacts,
        failures,
        omitted_tags,
    })
}

// A namespace identifies candidates, not ownership. Never overwrite an
// ordinary/foreign/common asset merely because its id shares the prefix.
fn owned_subscription_sources(
    rules: &[RuleSetProfile],
    subscription_id: &str,
) -> AppResult<Vec<RuleSetProfile>> {
    let prefix = managed_rule_set_id_prefix(subscription_id);
    let mut owned = Vec::new();
    for rule in rules {
        let in_namespace = rule.id.strip_prefix(&prefix).is_some_and(|suffix| {
            suffix.len() == 24
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        });
        let has_owner = rule.managed_by_subscription_id.as_deref() == Some(subscription_id);
        if !in_namespace && !has_owner {
            continue;
        }
        if !in_namespace || !has_owner || rule.built_in || rule.common_binding.is_some() {
            return Err(AppError::conflict(
                "rule_set",
                subscription_id,
                "订阅规则命名空间或归属冲突，未替换任何资源",
            ));
        }
        owned.push(rule.clone());
    }
    Ok(owned)
}

fn subscription_sources_match(
    left: &[RuleSetProfile],
    right: &[RuleSetProfile],
) -> AppResult<bool> {
    let left =
        serde_json::to_value(left).map_err(|_| AppError::internal("订阅规则材料无法比较"))?;
    let right =
        serde_json::to_value(right).map_err(|_| AppError::internal("订阅规则材料无法比较"))?;
    Ok(left == right)
}

fn replace_subscription_sources(
    current: &[RuleSetProfile],
    subscription_id: &str,
    replacement: Vec<RuleSetProfile>,
) -> AppResult<Vec<RuleSetProfile>> {
    owned_subscription_sources(current, subscription_id)?;
    if owned_subscription_sources(&replacement, subscription_id)?.len() != replacement.len() {
        return Err(AppError::invalid_argument("订阅规则恢复材料归属不一致"));
    }
    let mut next = current.to_vec();
    next.retain(|item| item.managed_by_subscription_id.as_deref() != Some(subscription_id));
    next.extend(replacement);
    Ok(next)
}

pub(crate) fn subscription_sources(
    state: &AppState,
    subscription_id: &str,
) -> AppResult<Vec<RuleSetProfile>> {
    owned_subscription_sources(&lock(state.rule_sets(), "rule_set")?, subscription_id)
}

/// Return previously verified ZRS artifacts already owned by `subscription_id`
/// for the requested managed rule-set tags, enabling Stage-1 immediate commit
/// while fresh rule-set downloads run in the background.
pub(crate) fn existing_managed_subscription_artifacts(
    state: &AppState,
    subscription_id: &str,
    tags: &std::collections::BTreeSet<String>,
) -> AppResult<Vec<ManagedRuleSetArtifact>> {
    let id_prefix = managed_rule_set_id_prefix(subscription_id);
    let current = lock(state.rule_sets(), "rule_set")?;
    let mut artifacts = Vec::new();
    for tag in tags {
        let id = managed_rule_set_id(&id_prefix, tag);
        if let Some(profile) = current
            .iter()
            .find(|item| item.id == id && item.managed_by_subscription_id.as_deref() == Some(subscription_id))
        {
            if let Some(artifact) = profile.artifact.as_ref() {
                if Path::new(&artifact.path).is_file() {
                    artifacts.push(ManagedRuleSetArtifact {
                        tag: tag.clone(),
                        path: artifact.path.clone(),
                    });
                }
            }
        }
    }
    Ok(artifacts)
}

// Caller owns this subscription's in-flight claim and has proved that runtime
// dispatch has not started. Immutable ZRS files remain available to old readers.
pub(crate) fn restore_subscription_sources(
    state: &AppState,
    subscription_id: &str,
    previous: Vec<RuleSetProfile>,
) -> AppResult<()> {
    let mut rules = lock(state.rule_sets(), "rule_set")?;
    if subscription_sources_match(
        &owned_subscription_sources(&rules, subscription_id)?,
        &previous,
    )? {
        return Ok(());
    }
    let next = replace_subscription_sources(&rules, subscription_id, previous)?;
    domain_store::save_rule_sets(&next)?;
    *rules = next;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn push_managed_source_failure(
    prepared: &mut Vec<RuleSetProfile>,
    artifacts: &mut Vec<ManagedRuleSetArtifact>,
    failures: &mut Vec<ManagedRuleSetFailure>,
    previous: Option<&RuleSetProfile>,
    id: String,
    subscription_id: &str,
    subscription_name: &str,
    tag: &str,
    source: RuleSetSource,
    error: AppError,
    now: u64,
) {
    let mut profile = previous.cloned().unwrap_or_else(|| RuleSetProfile {
        id,
        name: format!("{subscription_name} / {tag}"),
        enabled: true,
        built_in: false,
        provenance: None,
        managed_by_subscription_id: Some(subscription_id.to_string()),
        common_binding: None,
        semantic_ir: json!({
            "version": 1,
            "name": format!("{subscription_name} / {tag}"),
            "rules": []
        }),
        source: Some(source.clone()),
        source_state: RuleSetSourceState::default(),
        artifact: None,
        updated_at_unix_ms: now,
        last_sync_at_unix_ms: None,
        last_error: None,
    });
    profile.name = format!("{subscription_name} / {tag}");
    profile.enabled = true;
    profile.managed_by_subscription_id = Some(subscription_id.to_string());
    profile.common_binding = None;
    profile.semantic_ir = empty_managed_semantic_ir(subscription_name, tag);
    if profile.source.as_ref().is_none_or(|previous_source| {
        previous_source.url != source.url || previous_source.format != source.format
    }) {
        profile.source_state = RuleSetSourceState::default();
    }
    profile.source = Some(source);
    profile.last_error = Some(error.message.clone());
    profile.source_state.last_checked_at_unix_ms = Some(now);
    let used_previous_artifact = profile.artifact.is_some();
    if let Some(artifact) = profile.artifact.as_ref() {
        artifacts.push(ManagedRuleSetArtifact {
            tag: tag.to_string(),
            path: artifact.path.clone(),
        });
    }
    failures.push(ManagedRuleSetFailure {
        tag: tag.to_string(),
        message: error.message,
        used_previous_artifact,
    });
    prepared.push(profile);
}

fn empty_managed_semantic_ir(subscription_name: &str, tag: &str) -> Value {
    empty_semantic_ir(&format!("{subscription_name} / {tag}"))
}

fn empty_semantic_ir(display_name: &str) -> Value {
    json!({ "version": 1, "name": display_name, "rules": [] })
}

fn managed_rule_set_id_prefix(subscription_id: &str) -> String {
    format!("subscription-rule-{subscription_id}-")
}

pub(crate) fn is_managed_subscription_rule_set_id(id: &str) -> bool {
    id.starts_with("subscription-rule-")
}

fn is_subscription_managed_rule_set(profile: &RuleSetProfile) -> bool {
    profile.managed_by_subscription_id.is_some() || is_managed_subscription_rule_set_id(&profile.id)
}

fn gui_owned_rule_sets(items: &[RuleSetProfile]) -> Vec<RuleSetSummary> {
    items
        .iter()
        .filter(|item| !is_subscription_managed_rule_set(item))
        .map(RuleSetSummary::from)
        .collect()
}

pub(crate) fn managed_subscription_rule_set_count(
    state: &AppState,
    subscription_id: &str,
) -> AppResult<usize> {
    let id_prefix = managed_rule_set_id_prefix(subscription_id);
    Ok(lock(state.rule_sets(), "rule_set")?
        .iter()
        .filter(|item| {
            item.managed_by_subscription_id.as_deref() == Some(subscription_id)
                || item.id.starts_with(&id_prefix)
        })
        .count())
}

pub(crate) fn remove_managed_subscription_rule_sets(
    state: &AppState,
    subscription_id: &str,
) -> AppResult<usize> {
    let id_prefix = managed_rule_set_id_prefix(subscription_id);
    let mut items = lock(state.rule_sets(), "rule_set")?;
    let mut next = items.clone();
    let before = next.len();
    next.retain(|item| {
        item.managed_by_subscription_id.as_deref() != Some(subscription_id)
            && !item.id.starts_with(&id_prefix)
    });
    let removed = before.saturating_sub(next.len());
    if removed == 0 {
        return Ok(0);
    }
    // Immutable ZRS generations are retained until a later garbage-collection
    // pass because a running kernel may still have one memory-mapped.
    domain_store::save_rule_sets(&next)?;
    *items = next;
    Ok(removed)
}

pub(crate) fn compact_source_managed_semantics(items: &mut [RuleSetProfile]) -> bool {
    let mut changed = false;
    for item in items {
        if item.managed_by_subscription_id.is_none() && item.source.is_none() {
            continue;
        }
        let compact = empty_semantic_ir(&item.name);
        if item.semantic_ir != compact {
            item.semantic_ir = compact;
            changed = true;
        }
    }
    changed
}

fn managed_rule_set_id(prefix: &str, tag: &str) -> String {
    let digest = Sha256::digest(tag.as_bytes());
    let suffix = digest
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{prefix}{suffix}")
}

pub fn kernel_payloads(state: State<'_, AppState>) -> AppResult<Vec<RuleSetKernelPayload>> {
    let items = lock(state.rule_sets(), "rule_set")?;
    items
        .iter()
        .filter(|item| item.enabled && !is_subscription_managed_rule_set(item))
        .map(|item| {
            let artifact = item.artifact.as_ref().ok_or_else(|| {
                AppError::invalid_argument(format!(
                    "rule asset '{}' has no verified ZRS artifact",
                    item.name
                ))
            })?;
            Ok(RuleSetKernelPayload {
                id: item.id.clone(),
                name: item.name.clone(),
                zrs_path: artifact.path.clone(),
                checksum: artifact.checksum,
            })
        })
        .collect()
}

fn normalize_source(mut source: RuleSetSource) -> AppResult<RuleSetSource> {
    source.url = normalize_required(source.url, "source.url")?;
    if !source.url.starts_with("https://") && !source.url.starts_with("http://") {
        return Err(AppError::invalid_argument(
            "source.url must use http:// or https://",
        ));
    }
    source.format = match source.format.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => "auto".into(),
        "zero" | "zero-rule" | "zero-rule-ir-v1" => "zero-rule-ir-v1".into(),
        "clash" | "clash-yaml" | "clash-classical-yaml" => "clash-classical-yaml".into(),
        "clash-classical-text" => "clash-classical-text".into(),
        "clash-domain" | "clash-domain-yaml" => "clash-domain-yaml".into(),
        "clash-domain-text" => "clash-domain-text".into(),
        "clash-ipcidr" | "clash-ipcidr-yaml" => "clash-ipcidr-yaml".into(),
        "clash-ipcidr-text" => "clash-ipcidr-text".into(),
        other => {
            return Err(AppError::invalid_argument(format!(
                "unsupported subscription adapter: {other}"
            )))
        }
    };
    source.update_interval_secs = match source.update_interval_secs {
        None | Some(0) => None,
        Some(seconds) if seconds < MIN_UPDATE_INTERVAL_SECS => {
            return Err(AppError::invalid_argument(format!(
                "rule update interval must be at least {MIN_UPDATE_INTERVAL_SECS} seconds"
            )))
        }
        value => value,
    };
    source.user_agent = normalize_optional(source.user_agent);
    Ok(source)
}

fn normalize_managed_source(source: RuleSetSource) -> AppResult<RuleSetSource> {
    if source.format.trim().eq_ignore_ascii_case("zrs") {
        let mut source = source;
        source.url = normalize_required(source.url, "source.url")?;
        if !source.url.starts_with("https://") && !source.url.starts_with("http://") {
            return Err(AppError::invalid_argument(
                "source.url must use http:// or https://",
            ));
        }
        source.format = "zrs".to_string();
        source.update_interval_secs = match source.update_interval_secs {
            None | Some(0) => None,
            Some(seconds) if seconds < MIN_UPDATE_INTERVAL_SECS => {
                return Err(AppError::invalid_argument(format!(
                    "rule update interval must be at least {MIN_UPDATE_INTERVAL_SECS} seconds"
                )))
            }
            value => value,
        };
        source.user_agent = normalize_optional(source.user_agent);
        return Ok(source);
    }
    normalize_source(source)
}

struct FetchedResource {
    bytes: Vec<u8>,
    state: RuleSetSourceState,
}

fn resource_text(resource: &FetchedResource) -> AppResult<&str> {
    std::str::from_utf8(&resource.bytes).map_err(|error| {
        AppError::invalid_argument(format!("rule source is not valid UTF-8: {error}"))
    })
}

enum FetchOutcome {
    Modified(FetchedResource),
    NotModified(RuleSetSourceState),
}

async fn fetch_source(
    manager: znet_client_core::capability::Manager,
    source: &RuleSetSource,
    previous: Option<&RuleSetSourceState>,
) -> AppResult<FetchOutcome> {
    let source = source.clone();
    let previous = previous.cloned();
    tauri::async_runtime::spawn_blocking(move || {
        fetch_source_blocking(manager, &source, previous.as_ref(), None)
    })
    .await
    .map_err(|error| AppError::internal(format!("rule download worker failed: {error}")))?
}

#[derive(Debug)]
enum RuleFetchFailure {
    RoutePolicy(AppError),
    Source(AppError),
}

impl RuleFetchFailure {
    fn into_app_error(self) -> AppError {
        match self {
            Self::RoutePolicy(error) | Self::Source(error) => error,
        }
    }
}

const JSDELIVR_MIRROR_HOSTS: &[&str] = &[
    "fastly.jsdelivr.net",
    "testingcf.jsdelivr.net",
    "gcore.jsdelivr.net",
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct GithubRuleSourceRef {
    original_host: String,
    owner: String,
    repo: String,
    git_ref: String,
    file_path: String,
}

#[derive(Default)]
struct MirrorPreference {
    preferred_hosts: std::sync::Mutex<HashMap<String, String>>,
}

impl MirrorPreference {
    fn get(&self, source_host: &str) -> Option<String> {
        let key = source_host.to_ascii_lowercase();
        self.preferred_hosts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            .cloned()
    }

    fn remember(&self, source_host: &str, mirror_host: &str) {
        let key = source_host.to_ascii_lowercase();
        self.preferred_hosts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, mirror_host.to_ascii_lowercase());
    }

    fn clear_if_matches(&self, source_host: &str, mirror_host: &str) {
        let key = source_host.to_ascii_lowercase();
        let mut guard = self
            .preferred_hosts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard
            .get(&key)
            .is_some_and(|existing| existing.eq_ignore_ascii_case(mirror_host))
        {
            guard.remove(&key);
        }
    }
}

fn is_valid_github_ident(segment: &str, max_len: usize) -> bool {
    !segment.is_empty()
        && segment.len() <= max_len
        && segment != "."
        && segment != ".."
        && !segment.starts_with('.')
        && !segment.ends_with('.')
        && !segment.contains("..")
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn is_safe_path_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.contains("..")
        && !segment
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'\\' | b'?' | b'#'))
}

fn split_ref_and_file_path(rest: &[&str]) -> Option<(String, String)> {
    if rest.len() < 2 {
        return None;
    }
    let (git_ref, file_segments) = if rest[0] == "refs" {
        if rest.len() < 4 || !matches!(rest[1], "heads" | "tags") {
            return None;
        }
        (rest[2], &rest[3..])
    } else {
        (rest[0], &rest[1..])
    };
    if !is_valid_github_ident(git_ref, 128) || file_segments.is_empty() {
        return None;
    }
    if !file_segments.iter().all(|seg| is_safe_path_segment(seg)) {
        return None;
    }
    Some((git_ref.to_string(), file_segments.join("/")))
}

fn parse_github_jsdelivr_rule_source(raw_url: &str) -> Option<GithubRuleSourceRef> {
    let trimmed = raw_url.trim();
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let raw_path = parsed.path();
    let lower_path = raw_path.to_ascii_lowercase();
    if !raw_path.starts_with('/')
        || raw_path.contains("//")
        || raw_path.contains('\\')
        || lower_path.contains("%2e")
        || lower_path.contains("%2f")
        || lower_path.contains("%5c")
        || lower_path.contains("%00")
    {
        return None;
    }
    let segments: Vec<&str> = raw_path[1..].split('/').collect();
    if segments.iter().any(|seg| !is_safe_path_segment(seg)) {
        return None;
    }

    match host.as_str() {
        "raw.githubusercontent.com" => {
            if segments.len() < 4 {
                return None;
            }
            let owner = segments[0];
            let repo = segments[1];
            if !is_valid_github_ident(owner, 100) || !is_valid_github_ident(repo, 100) {
                return None;
            }
            let (git_ref, file_path) = split_ref_and_file_path(&segments[2..])?;
            Some(GithubRuleSourceRef {
                original_host: host,
                owner: owner.to_string(),
                repo: repo.to_string(),
                git_ref,
                file_path,
            })
        }
        "github.com" => {
            if segments.len() < 5 || segments[2] != "raw" {
                return None;
            }
            let owner = segments[0];
            let repo = segments[1];
            if !is_valid_github_ident(owner, 100) || !is_valid_github_ident(repo, 100) {
                return None;
            }
            let (git_ref, file_path) = split_ref_and_file_path(&segments[3..])?;
            Some(GithubRuleSourceRef {
                original_host: host,
                owner: owner.to_string(),
                repo: repo.to_string(),
                git_ref,
                file_path,
            })
        }
        "cdn.jsdelivr.net"
        | "fastly.jsdelivr.net"
        | "testingcf.jsdelivr.net"
        | "gcore.jsdelivr.net" => {
            if segments.len() < 4 || segments[0] != "gh" {
                return None;
            }
            let owner = segments[1];
            let (repo, git_ref) = segments[2].split_once('@')?;
            if git_ref.contains('@')
                || !is_valid_github_ident(owner, 100)
                || !is_valid_github_ident(repo, 100)
                || !is_valid_github_ident(git_ref, 128)
            {
                return None;
            }
            let file_segments = &segments[3..];
            if file_segments.is_empty()
                || !file_segments.iter().all(|seg| is_safe_path_segment(seg))
            {
                return None;
            }
            Some(GithubRuleSourceRef {
                original_host: host,
                owner: owner.to_string(),
                repo: repo.to_string(),
                git_ref: git_ref.to_string(),
                file_path: file_segments.join("/"),
            })
        }
        _ => None,
    }
}

fn derive_github_jsdelivr_fallback_urls(raw_url: &str) -> Vec<(&'static str, String)> {
    let Some(parsed) = parse_github_jsdelivr_rule_source(raw_url) else {
        return Vec::new();
    };
    JSDELIVR_MIRROR_HOSTS
        .iter()
        .copied()
        .filter(|mirror_host| !mirror_host.eq_ignore_ascii_case(&parsed.original_host))
        .map(|mirror_host| {
            (
                mirror_host,
                format!(
                    "https://{mirror_host}/gh/{}/{}@{}/{}",
                    parsed.owner, parsed.repo, parsed.git_ref, parsed.file_path
                ),
            )
        })
        .collect()
}

enum SingleAttemptResult {
    Response(znet_client_capabilities::network::Response),
    RoutePolicy(AppError),
    Capability(znet_client_core::capability::Error),
}

fn fetch_with_github_mirror_fallback<F>(
    original_url: &str,
    origin_validators: &znet_client_capabilities::network::Validators,
    mirror_preference: Option<&MirrorPreference>,
    mut attempt: F,
) -> Result<znet_client_capabilities::network::Response, RuleFetchFailure>
where
    F: FnMut(&str, &znet_client_capabilities::network::Validators) -> SingleAttemptResult,
{
    let cap_failure = |error: znet_client_core::capability::Error| {
        RuleFetchFailure::Source(AppError::internal(format!("规则来源读取失败：{error}")))
    };
    let parsed_source = parse_github_jsdelivr_rule_source(original_url);
    let fallback_candidates = derive_github_jsdelivr_fallback_urls(original_url);
    let empty_validators = znet_client_capabilities::network::Validators::default();

    let mut tried_preferred_host: Option<&'static str> = None;
    if let (Some(parsed), Some(pref)) = (parsed_source.as_ref(), mirror_preference) {
        if let Some(preferred_host) = pref.get(&parsed.original_host) {
            if let Some(&(mirror_host, ref mirror_url)) = fallback_candidates
                .iter()
                .find(|(host, _)| host.eq_ignore_ascii_case(&preferred_host))
            {
                tried_preferred_host = Some(mirror_host);
                match attempt(mirror_url, &empty_validators) {
                    SingleAttemptResult::Response(resp) if (200..300).contains(&resp.status) => {
                        return Ok(resp);
                    }
                    SingleAttemptResult::RoutePolicy(route_error) => {
                        return Err(RuleFetchFailure::RoutePolicy(route_error));
                    }
                    SingleAttemptResult::Response(_) | SingleAttemptResult::Capability(_) => {
                        pref.clear_if_matches(&parsed.original_host, mirror_host);
                    }
                }
            }
        }
    }

    match attempt(original_url, origin_validators) {
        SingleAttemptResult::Response(resp) => Ok(resp),
        SingleAttemptResult::RoutePolicy(route_error) => {
            Err(RuleFetchFailure::RoutePolicy(route_error))
        }
        SingleAttemptResult::Capability(znet_client_core::capability::Error::Transport) => {
            for (mirror_host, mirror_url) in fallback_candidates {
                if tried_preferred_host == Some(mirror_host) {
                    continue;
                }
                match attempt(&mirror_url, &empty_validators) {
                    SingleAttemptResult::Response(resp) if (200..300).contains(&resp.status) => {
                        if let (Some(parsed), Some(pref)) =
                            (parsed_source.as_ref(), mirror_preference)
                        {
                            pref.remember(&parsed.original_host, mirror_host);
                        }
                        return Ok(resp);
                    }
                    SingleAttemptResult::RoutePolicy(route_error) => {
                        return Err(RuleFetchFailure::RoutePolicy(route_error));
                    }
                    SingleAttemptResult::Response(_) | SingleAttemptResult::Capability(_) => {}
                }
            }
            Err(cap_failure(znet_client_core::capability::Error::Transport))
        }
        SingleAttemptResult::Capability(error) => Err(cap_failure(error)),
    }
}

fn fetch_source_blocking(
    manager: znet_client_core::capability::Manager,
    source: &RuleSetSource,
    previous: Option<&RuleSetSourceState>,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
) -> AppResult<FetchOutcome> {
    fetch_source_blocking_with_resolver_classified(
        manager,
        source,
        previous,
        batch,
        None,
        znet_client_capabilities::network::TargetAddressPolicy::Any,
        None,
    )
    .map_err(RuleFetchFailure::into_app_error)
}

#[cfg(test)]
fn fetch_source_blocking_with_route(
    manager: znet_client_core::capability::Manager,
    source: &RuleSetSource,
    previous: Option<&RuleSetSourceState>,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
    route_resolver: Option<&crate::services::subscription::RouteResolver>,
) -> AppResult<FetchOutcome> {
    fetch_source_blocking_with_resolver_classified(
        manager,
        source,
        previous,
        batch,
        route_resolver,
        znet_client_capabilities::network::TargetAddressPolicy::Any,
        None,
    )
    .map_err(RuleFetchFailure::into_app_error)
}

fn fetch_source_blocking_with_resolver_classified(
    manager: znet_client_core::capability::Manager,
    source: &RuleSetSource,
    previous: Option<&RuleSetSourceState>,
    batch: Option<&znet_client_capabilities::network::ConditionalGetBatch>,
    route_resolver: Option<&crate::services::subscription::RouteResolver>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
    mirror_preference: Option<&MirrorPreference>,
) -> Result<FetchOutcome, RuleFetchFailure> {
    let url = source.url.clone();
    let user_agent = source
        .user_agent
        .clone()
        .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string());
    let previous = previous.cloned().unwrap_or_default();
    use znet_client_capabilities::{network, subscription::web_read};
    let validators = network::Validators {
        etag: previous.etag.clone(),
        last_modified: previous.last_modified.clone(),
    };
    let response = fetch_with_github_mirror_fallback(
        &url,
        &validators,
        mirror_preference,
        |target_url, attempt_validators| {
            let lease = match web_read(&manager, "builtin.rules", MAX_INPUT_BYTES) {
                Ok(lease) => lease,
                Err(error) => return SingleAttemptResult::Capability(error),
            };
            if let Some(resolver) = route_resolver {
                match network::get_conditional_in_batch_with_route_resolver_and_policy(
                    &lease,
                    target_url,
                    &user_agent,
                    MAX_INPUT_BYTES,
                    &["etag", "last-modified"],
                    attempt_validators,
                    target_policy,
                    batch,
                    |hop_url| resolver(hop_url),
                ) {
                    Ok(resource) => match resource.take(&lease) {
                        Ok(resp) => SingleAttemptResult::Response(resp),
                        Err(error) => SingleAttemptResult::Capability(error),
                    },
                    Err(network::RouteResolveError::Route(route_error)) => {
                        SingleAttemptResult::RoutePolicy(route_error)
                    }
                    Err(network::RouteResolveError::Capability(cap_error)) => {
                        SingleAttemptResult::Capability(cap_error)
                    }
                }
            } else {
                match network::get_conditional_in_batch_with_policy(
                    &lease,
                    target_url,
                    &user_agent,
                    MAX_INPUT_BYTES,
                    &["etag", "last-modified"],
                    attempt_validators,
                    target_policy,
                    batch,
                )
                .and_then(|resource| resource.take(&lease))
                {
                    Ok(resp) => SingleAttemptResult::Response(resp),
                    Err(error) => SingleAttemptResult::Capability(error),
                }
            }
        },
    )?;
    let checked_at = now_unix_ms();
    if response.status == 304 {
        if !response.sent_conditional_headers {
            return Err(RuleFetchFailure::Source(AppError::invalid_argument(
                "规则来源在未发送条件验证头的情况下返回 HTTP 304，已拒绝推进同步时间",
            )));
        }
        let mut state = previous;
        state.last_checked_at_unix_ms = Some(checked_at);
        return Ok(FetchOutcome::NotModified(state));
    }
    if !(200..300).contains(&response.status) {
        return Err(RuleFetchFailure::Source(AppError::invalid_argument(
            format!("规则来源返回 HTTP {}", response.status),
        )));
    }
    let etag = response.headers.get("etag").cloned();
    let last_modified = response.headers.get("last-modified").cloned();
    let bytes = response.body;
    let content_bytes = bytes.len() as u64;
    let content_sha256 = format!("{:x}", Sha256::digest(&bytes));
    let state = RuleSetSourceState {
        etag,
        last_modified,
        content_sha256: Some(content_sha256.clone()),
        content_bytes: Some(content_bytes),
        last_checked_at_unix_ms: Some(checked_at),
    };
    if previous.content_sha256.as_deref() == Some(content_sha256.as_str()) {
        return Ok(FetchOutcome::NotModified(state));
    }
    Ok(FetchOutcome::Modified(FetchedResource { bytes, state }))
}

pub fn spawn_auto_update_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let manager = app.state::<AppState>().capabilities().clone();
        let (mut retry_states, mut revision) = match crate::services::schedule_store::load::<
            HashMap<String, AutoUpdateRetryState>,
        >(manager.clone(), "rule-sets")
        .await
        {
            Ok(value) => value,
            Err(error) => {
                logs::znet_host_log_fields(
                    app.state::<AppState>().inner(),
                    HostEvent::RuleSet(ScheduleEvent::StorageLoadFailed),
                    LogLevel::Error,
                    error.message,
                    json!({"operation":"scheduler_storage","scheduler":"rule-sets"}),
                );
                return;
            }
        };
        loop {
            run_auto_update_pass(&app, &mut retry_states).await;
            if let Err(error) = crate::services::schedule_store::save(
                manager.clone(),
                "rule-sets",
                &retry_states,
                &mut revision,
            )
            .await
            {
                logs::znet_host_log_fields(
                    app.state::<AppState>().inner(),
                    HostEvent::RuleSet(ScheduleEvent::StorageSaveFailed),
                    LogLevel::Error,
                    error.message,
                    json!({"operation":"scheduler_storage","scheduler":"rule-sets"}),
                );
                return;
            }
            tokio::time::sleep(Duration::from_secs(AUTO_UPDATE_TICK_SECS)).await;
        }
    });
}

async fn run_auto_update_pass(
    app: &AppHandle,
    retry_states: &mut HashMap<String, AutoUpdateRetryState>,
) {
    let state = app.state::<AppState>();
    let now = now_unix_ms();
    let due = match collect_due_rule_set_attempts(state.inner(), retry_states, now) {
        Ok(attempts) => attempts,
        Err(error) => {
            logs::znet_host_log_fields(
                state.inner(),
                HostEvent::RuleSet(ScheduleEvent::CollectDueFailed),
                LogLevel::Warn,
                format!(
                    "rule-set auto-update: failed to collect due assets: {}",
                    error.message
                ),
                json!({
                    "schema": "znet.rule-set-update.v1",
                    "operation": "collect_due",
                    "errorCode": error.code,
                    "errorMessage": error.message,
                }),
            );
            return;
        }
    };
    for attempt in due {
        let attempt_label = match &attempt.kind {
            AutoUpdateAttemptKind::Initial => "scheduled attempt".to_string(),
            AutoUpdateAttemptKind::Retry { number } => {
                format!("retry {number}/{AUTO_UPDATE_MAX_RETRIES}")
            }
        };
        match update_by_id(state.inner(), attempt.id.clone()).await {
            Ok((profile, changed)) => {
                retry_states.remove(&attempt.id);
                if let Err(error) = rule_overlay::reconcile_after_rule_change(app.clone()).await {
                    logs::znet_host_log_fields(
                        state.inner(),
                        HostEvent::RuleSet(ScheduleEvent::RuntimeRecomposeFailed),
                        LogLevel::Warn,
                        format!(
                            "rule-set auto-update: '{}' was stored but runtime recomposition failed: {}",
                            profile.name, error.message
                        ),
                        json!({
                            "schema": "znet.rule-set-update.v1",
                            "operation": "recompose_runtime",
                            "ruleSetId": attempt.id,
                            "ruleSetName": profile.name,
                            "errorCode": error.code,
                            "errorMessage": error.message,
                        }),
                    );
                }
                logs::znet_host_log_fields(
                    state.inner(),
                    HostEvent::RuleSet(if changed {
                        ScheduleEvent::Updated
                    } else {
                        ScheduleEvent::Unchanged
                    }),
                    LogLevel::Info,
                    format!(
                        "rule-set auto-update: '{}' {}",
                        profile.name,
                        if changed {
                            "published a new ZRS generation"
                        } else {
                            "is unchanged"
                        }
                    ),
                    json!({
                        "schema": "znet.rule-set-update.v1",
                        "operation": "auto_update",
                        "ruleSetId": attempt.id,
                        "ruleSetName": profile.name,
                        "attempt": attempt_label,
                        "outcome": if changed { "updated" } else { "unchanged" },
                    }),
                );
            }
            Err(error) if error.code == "conflict" => {
                logs::znet_host_log_fields(
                    state.inner(),
                    HostEvent::RuleSet(ScheduleEvent::SkippedConflict),
                    LogLevel::Debug,
                    format!(
                        "rule-set auto-update: skipped '{}' because an update is already running",
                        attempt.name
                    ),
                    json!({
                        "schema": "znet.rule-set-update.v1",
                        "operation": "auto_update",
                        "ruleSetId": attempt.id,
                        "ruleSetName": attempt.name,
                        "attempt": attempt_label,
                        "outcome": "skipped_conflict",
                    }),
                );
            }
            Err(error) => {
                let disposition = record_auto_update_failure(retry_states, &attempt, now_unix_ms());
                let (message, retry_number, delay_secs, retry_exhausted) = match disposition {
                    AutoUpdateFailureDisposition::RetryScheduled {
                        retry_number,
                        delay_secs,
                        ..
                    } => (
                        format!(
                            "rule-set auto-update: '{}' {attempt_label} failed: {}; retry {retry_number}/{AUTO_UPDATE_MAX_RETRIES} in {delay_secs}s",
                            attempt.name, error.message,
                        ),
                        retry_number,
                        delay_secs,
                        false,
                    ),
                    AutoUpdateFailureDisposition::RetryLimitReached { cooldown_secs, .. } => (
                        format!(
                            "rule-set auto-update: '{}' {attempt_label} failed after {AUTO_UPDATE_MAX_RETRIES} retries: {}; automatic retries paused for {cooldown_secs}s",
                            attempt.name, error.message,
                        ),
                        AUTO_UPDATE_MAX_RETRIES,
                        cooldown_secs,
                        true,
                    ),
                };
                logs::znet_host_log_fields(
                    state.inner(),
                    HostEvent::RuleSet(if retry_exhausted {
                        ScheduleEvent::RetryLimitReached
                    } else {
                        ScheduleEvent::RetryScheduled
                    }),
                    LogLevel::Warn,
                    message,
                    json!({
                        "schema": "znet.rule-set-update.v1",
                        "operation": "auto_update",
                        "ruleSetId": attempt.id,
                        "ruleSetName": attempt.name,
                        "attempt": attempt_label,
                        "outcome": "failure",
                        "errorCode": error.code,
                        "errorMessage": error.message,
                        "retryNumber": retry_number,
                        "retryLimit": AUTO_UPDATE_MAX_RETRIES,
                        "nextDelaySecs": delay_secs,
                        "retryExhausted": retry_exhausted,
                    }),
                );
            }
        }
    }
}

fn collect_due_rule_set_attempts(
    state: &AppState,
    retry_states: &mut HashMap<String, AutoUpdateRetryState>,
    now_unix_ms: u64,
) -> AppResult<Vec<DueRuleSet>> {
    let items = lock(state.rule_sets(), "rule_set")?;
    retry_states.retain(|id, retry| {
        items.iter().any(|item| {
            item.id == *id
                && !is_subscription_managed_rule_set(item)
                && item.enabled
                && item
                    .source
                    .as_ref()
                    .and_then(|source| source.update_interval_secs)
                    .is_some()
                && item.updated_at_unix_ms == retry.cycle_updated_at_unix_ms
                && item.last_error.is_some()
        })
    });

    let mut reset_cycles = Vec::new();
    let mut due = Vec::new();
    for item in items.iter() {
        if is_subscription_managed_rule_set(item) {
            continue;
        }
        let Some(source) = item.source.as_ref() else {
            continue;
        };
        let Some(interval_secs) = source.update_interval_secs else {
            continue;
        };
        if !item.enabled || is_in_flight(state.rule_set_updates(), &item.id)? {
            continue;
        }

        let kind = if let Some(retry) = retry_states.get(&item.id) {
            if now_unix_ms < retry.next_attempt_at_unix_ms {
                continue;
            }
            if retry.failed_attempts > AUTO_UPDATE_MAX_RETRIES {
                reset_cycles.push(item.id.clone());
                AutoUpdateAttemptKind::Initial
            } else {
                AutoUpdateAttemptKind::Retry {
                    number: retry.failed_attempts,
                }
            }
        } else {
            if !is_due(item, now_unix_ms) {
                continue;
            }
            AutoUpdateAttemptKind::Initial
        };

        due.push(DueRuleSet {
            id: item.id.clone(),
            name: item.name.clone(),
            interval_secs,
            updated_at_unix_ms: item.updated_at_unix_ms,
            kind,
        });
    }
    drop(items);
    for id in reset_cycles {
        retry_states.remove(&id);
    }
    Ok(due)
}

fn auto_update_retry_delay_secs(retry_number: u32) -> u64 {
    znet_client_core::scheduling::retry_delay_seconds(
        retry_number,
        AUTO_UPDATE_RETRY_BASE_SECS,
        AUTO_UPDATE_RETRY_MAX_SECS,
    )
}

fn record_auto_update_failure(
    retry_states: &mut HashMap<String, AutoUpdateRetryState>,
    attempt: &DueRuleSet,
    failed_at_unix_ms: u64,
) -> AutoUpdateFailureDisposition {
    let failed_attempts = retry_states
        .get(&attempt.id)
        .map(|retry| retry.failed_attempts)
        .unwrap_or(0)
        .saturating_add(1);

    if failed_attempts <= AUTO_UPDATE_MAX_RETRIES {
        let delay_secs = auto_update_retry_delay_secs(failed_attempts);
        let next_attempt_at_unix_ms =
            failed_at_unix_ms.saturating_add(delay_secs.saturating_mul(1_000));
        retry_states.insert(
            attempt.id.clone(),
            AutoUpdateRetryState {
                failed_attempts,
                next_attempt_at_unix_ms,
                cycle_updated_at_unix_ms: attempt.updated_at_unix_ms,
            },
        );
        AutoUpdateFailureDisposition::RetryScheduled {
            retry_number: failed_attempts,
            delay_secs,
            next_attempt_at_unix_ms,
        }
    } else {
        let cooldown_secs = attempt.interval_secs.max(AUTO_UPDATE_TICK_SECS);
        let next_cycle_at_unix_ms =
            failed_at_unix_ms.saturating_add(cooldown_secs.saturating_mul(1_000));
        retry_states.insert(
            attempt.id.clone(),
            AutoUpdateRetryState {
                failed_attempts,
                next_attempt_at_unix_ms: next_cycle_at_unix_ms,
                cycle_updated_at_unix_ms: attempt.updated_at_unix_ms,
            },
        );
        AutoUpdateFailureDisposition::RetryLimitReached {
            cooldown_secs,
            next_cycle_at_unix_ms,
        }
    }
}

fn is_due(item: &RuleSetProfile, now_ms: u64) -> bool {
    let Some(source) = &item.source else {
        return false;
    };
    let Some(interval) = source.update_interval_secs else {
        return false;
    };
    if !item.enabled {
        return false;
    }
    let last = item
        .source_state
        .last_checked_at_unix_ms
        .or(item.last_sync_at_unix_ms)
        .unwrap_or(0);
    now_ms.saturating_sub(last) >= interval.saturating_mul(1000)
}

fn canonical_ir(value: Value, display_name: &str) -> AppResult<Value> {
    let mut value = value;
    value["name"] = json!(display_name);
    let bytes = serde_json::to_vec(&value)
        .map_err(|error| AppError::invalid_argument(format!("invalid semantic rules: {error}")))?;
    let rule_set = decode_json(&bytes)
        .map_err(|error| AppError::invalid_argument(format!("invalid Zero Rule IR: {error}")))?;
    let canonical = encode_json(&rule_set)
        .map_err(|error| AppError::internal(format!("failed to encode Zero Rule IR: {error}")))?;
    serde_json::from_slice(&canonical)
        .map_err(|error| AppError::internal(format!("failed to materialize Zero Rule IR: {error}")))
}

pub fn convert_source(content: &str, format: &str, display_name: &str) -> AppResult<Value> {
    if content.len() > MAX_INPUT_BYTES {
        return Err(AppError::invalid_argument("rule source exceeds 64 MiB"));
    }
    match format {
        "zero-rule-ir-v1" => {
            let value = serde_json::from_str(content).map_err(|error| {
                AppError::invalid_argument(format!("Zero Rule IR JSON is invalid: {error}"))
            })?;
            canonical_ir(value, display_name)
        }
        "clash-classical-yaml" => convert_clash(content, display_name),
        "clash-classical-text" => convert_clash_classical_text(content, display_name, false),
        "clash-domain-yaml" => convert_clash_domain_yaml(content, display_name),
        "clash-domain-text" => convert_clash_domain_text(content, display_name),
        "clash-ipcidr-yaml" => convert_clash_ipcidr_yaml(content, display_name),
        "clash-ipcidr-text" => convert_clash_ipcidr_text(content, display_name),
        "auto" => serde_json::from_str(content)
            .ok()
            .and_then(|value| canonical_ir(value, display_name).ok())
            .map(Ok)
            .unwrap_or_else(|| convert_clash(content, display_name)),
        other => Err(AppError::invalid_argument(format!(
            "unsupported subscription adapter: {other}"
        ))),
    }
}

fn convert_managed_rule_source_classified(
    content: &str,
    format: &str,
    display_name: &str,
) -> AppResult<ManagedRuleSourceConversion> {
    if content.len() > MAX_INPUT_BYTES {
        return Err(AppError::invalid_argument("rule source exceeds 64 MiB"));
    }
    match format {
        "clash-classical-yaml" => convert_clash_with_policy_classified(content, display_name, true),
        "clash-classical-text" => {
            convert_clash_classical_text_classified(content, display_name, true)
        }
        "clash-domain-yaml" => convert_clash_domain_yaml(content, display_name)
            .map(ManagedRuleSourceConversion::Compiled),
        "clash-domain-text" => convert_clash_domain_text(content, display_name)
            .map(ManagedRuleSourceConversion::Compiled),
        "clash-ipcidr-yaml" => convert_clash_ipcidr_yaml(content, display_name)
            .map(ManagedRuleSourceConversion::Compiled),
        "clash-ipcidr-text" => convert_clash_ipcidr_text(content, display_name)
            .map(ManagedRuleSourceConversion::Compiled),
        other => {
            convert_source(content, other, display_name).map(ManagedRuleSourceConversion::Compiled)
        }
    }
}

#[cfg(test)]
pub(crate) fn convert_managed_rule_source(
    content: &str,
    format: &str,
    display_name: &str,
) -> AppResult<Value> {
    if content.len() > MAX_INPUT_BYTES {
        return Err(AppError::invalid_argument("rule source exceeds 64 MiB"));
    }
    match format {
        "clash-classical-yaml" => convert_managed_clash_source(content, display_name),
        "clash-classical-text" => convert_clash_classical_text(content, display_name, true),
        "clash-domain-yaml" => convert_clash_domain_yaml(content, display_name),
        "clash-domain-text" => convert_clash_domain_text(content, display_name),
        "clash-ipcidr-yaml" => convert_clash_ipcidr_yaml(content, display_name),
        "clash-ipcidr-text" => convert_clash_ipcidr_text(content, display_name),
        other => convert_source(content, other, display_name),
    }
}

fn convert_clash(content: &str, display_name: &str) -> AppResult<Value> {
    convert_clash_with_policy(content, display_name, false)
}

#[cfg(test)]
pub(crate) fn convert_managed_clash_source(content: &str, display_name: &str) -> AppResult<Value> {
    convert_clash_with_policy(content, display_name, true)
}

/// Fast-path line parser for standard Clash `payload:` YAML sequence files
/// (commonly 10,000-60,000 lines). Avoids building a full `serde_yaml` -> `serde_json::Value`
/// AST on Android ARM64 while returning `None` to fall back to `serde_yaml::from_str`
/// whenever ANY non-trivial YAML construct (escapes, flow arrays, anchors, tabs,
/// non-string scalars, multi-key mappings, or empty payloads) appears.
fn try_extract_yaml_payload_strings_fast(content: &str) -> Option<Vec<String>> {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut found_payload = false;
    let mut payload_indent = 0usize;
    let mut item_indent: Option<usize> = None;
    let mut entries = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.contains('\t') {
            return None;
        }
        let trimmed_start = line.trim_start_matches(' ');
        let indent = line.len() - trimmed_start.len();
        if trimmed_start.is_empty() || trimmed_start.starts_with('#') {
            continue;
        }
        if !found_payload {
            let after_key = trimmed_start.strip_prefix("payload:")?;
            let after_key = after_key.trim_start_matches(' ');
            if !after_key.is_empty() && !after_key.starts_with('#') {
                return None;
            }
            found_payload = true;
            payload_indent = indent;
            continue;
        }

        if indent < payload_indent {
            return None;
        }
        match item_indent {
            None => item_indent = Some(indent),
            Some(expected) if indent != expected => return None,
            Some(_) => {}
        }

        let after_dash = trimmed_start.strip_prefix('-')?;
        if after_dash.is_empty() || !after_dash.starts_with(' ') {
            return None;
        }
        let rest = after_dash.trim_start_matches(' ');
        if rest.is_empty() {
            return None;
        }
        let first = rest.as_bytes()[0];
        if matches!(
            first,
            b'&' | b'*' | b'!' | b'|' | b'>' | b'[' | b'{' | b'?' | b'%' | b'@' | b'`'
        ) {
            return None;
        }

        if first == b'\'' {
            let bytes = rest.as_bytes();
            let mut end = None;
            for i in 1..bytes.len() {
                if bytes[i] == b'\'' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        // Escaped single quote inside single-quoted string -> defer to serde_yaml.
                        return None;
                    }
                    end = Some(i);
                    break;
                }
            }
            let close_idx = end?;
            let tail = rest[close_idx + 1..].trim_start_matches(' ');
            if !tail.is_empty() && !tail.starts_with('#') {
                return None;
            }
            entries.push(rest[1..close_idx].to_string());
        } else if first == b'"' {
            if rest.contains('\\') {
                return None;
            }
            let close_idx = rest[1..].find('"').map(|offset| offset + 1)?;
            let tail = rest[close_idx + 1..].trim_start_matches(' ');
            if !tail.is_empty() && !tail.starts_with('#') {
                return None;
            }
            entries.push(rest[1..close_idx].to_string());
        } else {
            // Bare unquoted scalar: strip optional inline ` # comment` only after space.
            let scalar = match rest.find(" #") {
                Some(pos) => rest[..pos].trim_end_matches(' '),
                None => rest.trim_end_matches(' '),
            };
            if scalar.is_empty()
                || scalar.ends_with(':')
                || scalar.contains(": ")
                || scalar.bytes().any(|b| {
                    matches!(
                        b,
                        b'#' | b'[' | b']' | b'{' | b'}' | b'\'' | b'"' | b'&' | b'*' | b'!'
                    )
                })
            {
                return None;
            }
            // Reject YAML non-string scalars so serde_yaml enforces identical type checks.
            if scalar == "~"
                || scalar.eq_ignore_ascii_case("null")
                || scalar.eq_ignore_ascii_case("true")
                || scalar.eq_ignore_ascii_case("false")
                || scalar.eq_ignore_ascii_case(".inf")
                || scalar.eq_ignore_ascii_case("+.inf")
                || scalar.eq_ignore_ascii_case("-.inf")
                || scalar.eq_ignore_ascii_case(".nan")
                || scalar.starts_with("0x")
                || scalar.starts_with("0X")
                || scalar.starts_with("0o")
                || scalar.starts_with("0O")
                || scalar.parse::<i64>().is_ok()
                || scalar.parse::<u64>().is_ok()
                || scalar.parse::<f64>().is_ok()
            {
                return None;
            }
            entries.push(scalar.to_string());
        }
    }

    if !found_payload || entries.is_empty() {
        return None;
    }
    Some(entries)
}

fn extract_yaml_payload_strings(content: &str, kind: &str) -> AppResult<Vec<String>> {
    if let Some(entries) = try_extract_yaml_payload_strings_fast(content) {
        return Ok(entries);
    }
    let yaml: Value = serde_yaml::from_str(content).map_err(|error| {
        AppError::invalid_argument(format!("Clash {kind} YAML is invalid: {error}"))
    })?;
    let payload = yaml
        .get("payload")
        .and_then(Value::as_array)
        .or_else(|| yaml.as_array())
        .ok_or_else(|| {
            AppError::invalid_argument(format!("Clash {kind} YAML must contain a payload array"))
        })?;
    let mut entries = Vec::with_capacity(payload.len());
    for entry in payload {
        let raw = entry.as_str().ok_or_else(|| {
            AppError::invalid_argument(format!("Clash {kind} payload entries must be strings"))
        })?;
        entries.push(raw.to_string());
    }
    Ok(entries)
}

fn strip_rule_line_comment_and_quotes(raw: &str) -> &str {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("//")
        || trimmed.starts_with(';')
    {
        return "";
    }
    let without_comment = trimmed
        .split('#')
        .next()
        .unwrap_or(trimmed)
        .split("//")
        .next()
        .unwrap_or(trimmed)
        .trim();
    without_comment
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| {
            without_comment
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
        })
        .map(str::trim)
        .unwrap_or(without_comment)
}

fn convert_clash_classical_text(
    content: &str,
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<Value> {
    match convert_clash_classical_text_classified(content, display_name, skip_process_rules)? {
        ManagedRuleSourceConversion::Compiled(ir) => Ok(ir),
        ManagedRuleSourceConversion::OmittedAllUnsupported { .. } => {
            canonical_ir(empty_semantic_ir(display_name), display_name)
        }
    }
}

fn convert_clash_classical_text_classified(
    content: &str,
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<ManagedRuleSourceConversion> {
    let entries: Vec<String> = content
        .lines()
        .map(strip_rule_line_comment_and_quotes)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    convert_clash_classical_entries_classified(&entries, display_name, skip_process_rules)
}

fn is_known_unsupported_clash_classical_type(source_type: &str) -> bool {
    matches!(
        source_type,
        "PROCESS-NAME"
            | "PROCESS-NAME-REGEX"
            | "PROCESS-NAME-WILDCARD"
            | "PROCESS-PATH"
            | "PROCESS-PATH-REGEX"
            | "PROCESS-PATH-WILDCARD"
            | "UID"
            | "DOMAIN-REGEX"
            | "DOMAIN-WILDCARD"
            | "GEOSITE"
            | "GEOIP"
            | "IP-ASN"
            | "IP-SUFFIX"
            | "SRC-IP-CIDR"
            | "SRC-IP-CIDR6"
            | "SRC-IP-SUFFIX"
            | "SRC-GEOIP"
            | "SRC-IP-ASN"
            | "DST-PORT"
            | "SRC-PORT"
            | "IN-PORT"
            | "IN-TYPE"
            | "IN-USER"
            | "IN-NAME"
            | "NETWORK"
            | "L4P"
            | "PROTOCOL"
            | "USER-AGENT"
            | "URL-REGEX"
            | "DSCP"
            | "AND"
            | "OR"
            | "NOT"
            | "SUB-RULE"
            | "RULE-SET"
            | "SCRIPT"
            | "IP-CIDR-NO-RESOLVE"
    )
}

fn is_supported_managed_zero_domain(domain: &str) -> bool {
    if !is_supported_zero_domain_candidate(domain) {
        return false;
    }
    if !domain.is_ascii()
        || domain.contains("xn--")
        || domain.contains('_')
        || domain.starts_with('-')
        || domain.ends_with('-')
        || domain.contains(".-")
        || domain.contains("-.")
    {
        return RuleSetCompiler
            .compile(zero_rule::RuleSet {
                display_name: None,
                rules: vec![zero_rule::Rule::DomainExact(domain.to_string())],
            })
            .is_ok();
    }
    true
}

fn convert_clash_classical_entries_classified(
    entries: &[String],
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<ManagedRuleSourceConversion> {
    let mut rules = Vec::with_capacity(entries.len());
    let mut skipped_unsupported_rules = 0usize;
    let mut skipped_invalid_entries = 0usize;
    let mut skipped_rule_types = std::collections::BTreeSet::new();
    for raw in entries {
        let mut parts = raw.split(',').map(str::trim);
        let source_type = parts.next().unwrap_or("").to_ascii_uppercase();
        let value = match parts.next() {
            Some(value) if !value.is_empty() => value,
            _ if skip_process_rules => {
                skipped_invalid_entries += 1;
                continue;
            }
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "Clash rule has no value: {raw}"
                )));
            }
        };
        if !skip_process_rules {
            let rule_type = match source_type.as_str() {
                "DOMAIN" => "domain_exact",
                "DOMAIN-SUFFIX" => "domain_suffix",
                "DOMAIN-KEYWORD" => "domain_keyword",
                "IP-CIDR" => "ipv4_cidr",
                "IP-CIDR6" => "ipv6_cidr",
                _ => {
                    return Err(AppError::invalid_argument(format!(
                        "unsupported Clash rule type '{source_type}'; conversion is strict"
                    )))
                }
            };
            rules.push(json!({ "type": rule_type, "value": value }));
            continue;
        }
        match source_type.as_str() {
            "DOMAIN" | "DOMAIN-SUFFIX" => {
                let cleaned = value.trim().trim_start_matches('.').trim_end_matches('.');
                if !is_supported_managed_zero_domain(cleaned) {
                    skipped_invalid_entries += 1;
                    continue;
                }
                let rule_type = if source_type == "DOMAIN" {
                    "domain_exact"
                } else {
                    "domain_suffix"
                };
                rules.push(json!({ "type": rule_type, "value": cleaned }));
            }
            "DOMAIN-KEYWORD" => {
                let cleaned = value.trim();
                if cleaned.is_empty()
                    || cleaned.len() > zero_rule::MAX_RULE_VALUE_BYTES
                    || !cleaned.is_ascii()
                    || cleaned.as_bytes().contains(&0)
                {
                    skipped_invalid_entries += 1;
                    continue;
                }
                rules.push(json!({ "type": "domain_keyword", "value": cleaned }));
            }
            "IP-CIDR" | "IP-CIDR6" => match parse_clash_ipcidr_entry(value) {
                Some((rule_type, normalized)) => {
                    rules.push(json!({ "type": rule_type, "value": normalized }));
                }
                None => {
                    skipped_invalid_entries += 1;
                }
            },
            _ if is_known_unsupported_clash_classical_type(source_type.as_str()) => {
                skipped_unsupported_rules += 1;
                if !source_type.is_empty() && skipped_rule_types.len() < 16 {
                    skipped_rule_types.insert(source_type);
                }
            }
            _ => {
                skipped_invalid_entries += 1;
            }
        }
    }
    if skip_process_rules
        && rules.is_empty()
        && skipped_unsupported_rules > 0
        && skipped_invalid_entries == 0
    {
        return Ok(ManagedRuleSourceConversion::OmittedAllUnsupported {
            skipped_unsupported: skipped_unsupported_rules,
            skipped_types: skipped_rule_types.into_iter().collect(),
        });
    }
    let total_skipped = skipped_unsupported_rules + skipped_invalid_entries;
    if total_skipped > 0 {
        crate::services::file_logger::emit(
            "warn",
            "subscription",
            "subscription.rule_provider.unsupported_rules_skipped",
            Some(json!({
                "ruleSet": display_name,
                "skipped": total_skipped,
                "skippedUnsupported": skipped_unsupported_rules,
                "skippedInvalid": skipped_invalid_entries,
                "skippedTypes": skipped_rule_types.into_iter().collect::<Vec<_>>(),
                "reason": "skipped Clash classical entries unsupported by Zero Rule IR v1"
            })),
        );
    }
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
    .map(ManagedRuleSourceConversion::Compiled)
}

fn convert_clash_domain_yaml(content: &str, display_name: &str) -> AppResult<Value> {
    let entries = extract_yaml_payload_strings(content, "domain rule")?;
    convert_clash_domain_entries(
        entries.iter().map(String::as_str),
        "clash-domain-yaml",
        display_name,
    )
}

fn convert_clash_domain_text(content: &str, display_name: &str) -> AppResult<Value> {
    convert_clash_domain_entries(content.lines(), "clash-domain-text", display_name)
}

fn is_supported_zero_domain_candidate(domain: &str) -> bool {
    if domain.is_empty() || domain.len() > 253 || domain.starts_with('.') || domain.ends_with('.') {
        return false;
    }
    if domain.contains("..") {
        return false;
    }
    if domain.chars().any(|ch| {
        ch.is_control()
            || ch.is_whitespace()
            || matches!(
                ch,
                '*' | '?'
                    | '+'
                    | '/'
                    | '\\'
                    | ':'
                    | '@'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '{'
                    | '}'
                    | '|'
                    | '^'
                    | '$'
                    | ','
                    | ';'
                    | '\''
                    | '"'
                    | '%'
            )
    }) {
        return false;
    }
    domain
        .split('.')
        .all(|label| !label.is_empty() && label.len() <= 63)
}

fn convert_clash_domain_entries<'a>(
    entries: impl IntoIterator<Item = &'a str>,
    format: &str,
    display_name: &str,
) -> AppResult<Value> {
    let mut rules = Vec::new();
    let mut skipped_unsupported = 0usize;
    for raw in entries {
        let entry = strip_rule_line_comment_and_quotes(raw);
        if entry.is_empty() {
            continue;
        }
        let (rule_type, candidate) = if let Some(rest) = entry.strip_prefix("+.") {
            ("domain_suffix", rest)
        } else if let Some(rest) = entry.strip_prefix('.') {
            ("domain_suffix", rest)
        } else {
            ("domain_exact", entry)
        };
        let domain = candidate.trim().trim_end_matches('.');
        if !is_supported_zero_domain_candidate(domain) {
            skipped_unsupported += 1;
            continue;
        }
        rules.push(json!({ "type": rule_type, "value": domain }));
    }
    if skipped_unsupported > 0 {
        crate::services::file_logger::emit(
            "warn",
            "subscription",
            "subscription.rule_provider.unsupported_rules_skipped",
            Some(json!({
                "ruleSet": display_name,
                "format": format,
                "skipped": skipped_unsupported,
                "reason": "Zero Rule IR v1 does not support wildcard or invalid domain entries"
            })),
        );
    }
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
}

fn convert_clash_ipcidr_yaml(content: &str, display_name: &str) -> AppResult<Value> {
    let entries = extract_yaml_payload_strings(content, "ipcidr rule")?;
    convert_clash_ipcidr_entries(
        entries.iter().map(String::as_str),
        "clash-ipcidr-yaml",
        display_name,
    )
}

fn convert_clash_ipcidr_text(content: &str, display_name: &str) -> AppResult<Value> {
    convert_clash_ipcidr_entries(content.lines(), "clash-ipcidr-text", display_name)
}

fn parse_clash_ipcidr_entry(entry: &str) -> Option<(&'static str, String)> {
    let candidate = entry.split(',').next().unwrap_or(entry).trim();
    if candidate.is_empty() {
        return None;
    }
    if let Some((ip_str, prefix_str)) = candidate.split_once('/') {
        let prefix = prefix_str.trim().parse::<u8>().ok()?;
        if let Ok(ip) = ip_str.trim().parse::<std::net::Ipv4Addr>() {
            if prefix <= 32 {
                return Some(("ipv4_cidr", format!("{ip}/{prefix}")));
            }
            return None;
        }
        if let Ok(ip) = ip_str.trim().parse::<std::net::Ipv6Addr>() {
            if prefix <= 128 {
                return Some(("ipv6_cidr", format!("{ip}/{prefix}")));
            }
            return None;
        }
        None
    } else if let Ok(ip) = candidate.parse::<std::net::Ipv4Addr>() {
        Some(("ipv4_cidr", format!("{ip}/32")))
    } else if let Ok(ip) = candidate.parse::<std::net::Ipv6Addr>() {
        Some(("ipv6_cidr", format!("{ip}/128")))
    } else {
        None
    }
}

fn convert_clash_ipcidr_entries<'a>(
    entries: impl IntoIterator<Item = &'a str>,
    format: &str,
    display_name: &str,
) -> AppResult<Value> {
    let mut rules = Vec::new();
    let mut skipped_unsupported = 0usize;
    for raw in entries {
        let entry = strip_rule_line_comment_and_quotes(raw);
        if entry.is_empty() {
            continue;
        }
        match parse_clash_ipcidr_entry(entry) {
            Some((rule_type, normalized)) => {
                rules.push(json!({ "type": rule_type, "value": normalized }));
            }
            None => {
                skipped_unsupported += 1;
            }
        }
    }
    if skipped_unsupported > 0 {
        crate::services::file_logger::emit(
            "warn",
            "subscription",
            "subscription.rule_provider.unsupported_rules_skipped",
            Some(json!({
                "ruleSet": display_name,
                "format": format,
                "skipped": skipped_unsupported,
                "reason": "skipped invalid or unsupported IP/CIDR entries"
            })),
        );
    }
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
}

fn convert_clash_with_policy(
    content: &str,
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<Value> {
    match convert_clash_with_policy_classified(content, display_name, skip_process_rules)? {
        ManagedRuleSourceConversion::Compiled(ir) => Ok(ir),
        ManagedRuleSourceConversion::OmittedAllUnsupported { .. } => {
            canonical_ir(empty_semantic_ir(display_name), display_name)
        }
    }
}

fn convert_clash_with_policy_classified(
    content: &str,
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<ManagedRuleSourceConversion> {
    let entries = extract_yaml_payload_strings(content, "rule")?;
    convert_clash_classical_entries_classified(&entries, display_name, skip_process_rules)
}

#[allow(clippy::too_many_arguments)]
fn compile_and_publish_managed_resource(
    manager: &znet_client_core::capability::Manager,
    data_root: &Path,
    id: &str,
    tag: &str,
    format: &str,
    display_name: &str,
    resource: FetchedResource,
    now: u64,
) -> AppResult<ManagedSourceSyncItem> {
    let artifact = if format == "zrs" {
        let metadata = verify(&resource.bytes, VerifyMode::FullChecksum).map_err(|error| {
            AppError::invalid_argument(format!("downloaded ZRS for '{tag}' is invalid: {error}"))
        })?;
        publish_zrs_in(manager, data_root, id, &resource.bytes, metadata)?
    } else {
        match convert_managed_rule_source_classified(
            resource_text(&resource)?,
            format,
            display_name,
        )? {
            ManagedRuleSourceConversion::Compiled(semantic_ir) => {
                build_zrs_artifact_in(manager, data_root, id, &semantic_ir)?
            }
            ManagedRuleSourceConversion::OmittedAllUnsupported {
                skipped_unsupported,
                skipped_types,
            } => {
                return Ok(ManagedSourceSyncItem::OmittedAllUnsupported {
                    skipped_unsupported,
                    skipped_types,
                });
            }
        }
    };
    Ok(ManagedSourceSyncItem::Artifact(
        artifact,
        resource.state,
        Some(now),
        now,
    ))
}

fn resolve_not_modified_managed_item(
    previous: Option<&RuleSetProfile>,
    tag: &str,
    source_state: RuleSetSourceState,
) -> AppResult<ManagedSourceSyncItem> {
    let previous = previous.ok_or_else(|| {
        AppError::internal("managed rule source returned not-modified without a stored profile")
    })?;
    let artifact = previous.artifact.clone().ok_or_else(|| {
        AppError::invalid_argument(format!(
            "managed rule source '{tag}' has no verified ZRS artifact"
        ))
    })?;
    Ok(ManagedSourceSyncItem::Artifact(
        artifact,
        source_state,
        previous.last_sync_at_unix_ms,
        previous.updated_at_unix_ms,
    ))
}

fn build_zrs_artifact(
    manager: &znet_client_core::capability::Manager,
    id: &str,
    semantic_ir: &Value,
) -> AppResult<ZrsArtifact> {
    build_zrs_artifact_in(manager, &data_dir()?, id, semantic_ir)
}

fn build_zrs_artifact_in(
    manager: &znet_client_core::capability::Manager,
    data_root: &Path,
    id: &str,
    semantic_ir: &Value,
) -> AppResult<ZrsArtifact> {
    let ir = serde_json::to_vec(semantic_ir).map_err(|error| {
        AppError::internal(format!("failed to serialize semantic rules: {error}"))
    })?;
    let source = decode_json(&ir)
        .map_err(|error| AppError::invalid_argument(format!("invalid Zero Rule IR: {error}")))?;
    let (compiled, _) = RuleSetCompiler
        .compile(source)
        .map_err(|error| AppError::invalid_argument(format!("rule compilation failed: {error}")))?;
    let bytes = encode(&compiled)
        .map_err(|error| AppError::internal(format!("ZRS encoding failed: {error}")))?;
    let metadata = verify(&bytes, VerifyMode::FullChecksum)
        .map_err(|error| AppError::internal(format!("ZRS verification failed: {error}")))?;
    publish_zrs_in(manager, data_root, id, &bytes, metadata)
}

fn publish_zrs_in(
    manager: &znet_client_core::capability::Manager,
    base_dir: &Path,
    id: &str,
    bytes: &[u8],
    metadata: RuleSetMetadata,
) -> AppResult<ZrsArtifact> {
    let directory = base_dir.join("rule-artifacts").join(id);
    let generation = now_unix_ms();
    let file_name = format!("{generation}-{:08x}.zrs", metadata.body_checksum);
    let final_path = directory.join(file_name);
    let target = znet_client_capabilities::files::Publication::from_host_path(final_path.clone());
    let permission = target.permission();
    let lease = znet_client_capabilities::host::operation(
        manager,
        "builtin.rule-artifact",
        permission,
        1,
        bytes.len(),
        Duration::from_secs(30),
    )
    .map_err(|error| AppError::internal(format!("ZRS 发布能力不可用：{error}")))?;
    let published =
        znet_client_capabilities::files::publish(&lease, &target, bytes, MAX_INPUT_BYTES)
            .and_then(|resource| resource.take(&lease))
            .map_err(|error| AppError::internal(format!("ZRS 原子发布失败：{error}")))?;
    let written =
        fs::read(&published).map_err(|error| io_error("read published ZRS", &published, error))?;
    verify(&written, VerifyMode::FullChecksum).map_err(|error| {
        let _ = fs::remove_file(&published);
        AppError::internal(format!("published ZRS verification failed: {error}"))
    })?;
    Ok(ZrsArtifact {
        path: final_path.to_string_lossy().into_owned(),
        major_version: metadata.major_version,
        minor_version: metadata.minor_version,
        checksum: metadata.body_checksum,
        file_size: metadata.file_size,
        entry_count: metadata.entry_count(),
        built_at_unix_ms: generation,
    })
}

fn io_error(action: &str, path: &Path, error: std::io::Error) -> AppError {
    AppError {
        code: "io_error",
        message: format!("failed to {action}: {error}"),
        details: Some(json!({ "path": path.display().to_string() })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::app_config::AppConfig;

    #[test]
    fn subscription_fetch_window_stops_at_shared_tags_and_normalized_urls() {
        let mut sources: Vec<_> = (0..7)
            .map(|n| ManagedRuleSetSource {
                tag: format!("tag-{n}"),
                url: format!("https://example.invalid/{n}"),
                format: "zrs".into(),
                update_interval_secs: None,
                user_agent: None,
            })
            .collect();
        assert_eq!(independent_prefix(&sources), RULE_FETCH_WIDTH);
        sources[3].tag = sources[0].tag.clone();
        assert_eq!(independent_prefix(&sources), 3);
        sources[2].url = "https://EXAMPLE.invalid:443/0#reference".into();
        assert_eq!(independent_prefix(&sources), 2);
        sources[0].url = "invalid".into();
        assert_eq!(independent_prefix(&sources), 1);
    }

    fn scheduled_profile() -> RuleSetProfile {
        RuleSetProfile {
            id: "asset".into(),
            name: "Asset".into(),
            enabled: true,
            built_in: false,
            provenance: None,
            managed_by_subscription_id: None,
            common_binding: None,
            semantic_ir: json!({"version":1,"name":"Asset","rules":[]}),
            source: Some(RuleSetSource {
                url: "https://example.com/rules".into(),
                format: "auto".into(),
                update_interval_secs: Some(3600),
                user_agent: None,
            }),
            source_state: RuleSetSourceState {
                last_checked_at_unix_ms: Some(1_000),
                ..Default::default()
            },
            artifact: None,
            updated_at_unix_ms: 1_000,
            last_sync_at_unix_ms: Some(1_000),
            last_error: None,
        }
    }

    #[test]
    fn subscription_source_replacement_preserves_concurrent_other_namespaces() {
        let mut owned = scheduled_profile();
        owned.id = managed_rule_set_id(&managed_rule_set_id_prefix("source"), "rules");
        owned.managed_by_subscription_id = Some("source".into());
        let mut replacement = owned.clone();
        replacement.updated_at_unix_ms += 1;
        let mut concurrent = scheduled_profile();
        concurrent.id = "concurrent-manual".into();
        let next = replace_subscription_sources(
            &[owned, concurrent.clone()],
            "source",
            vec![replacement.clone()],
        )
        .unwrap();
        assert_eq!(next.len(), 2);
        assert!(subscription_sources_match(&[next[0].clone()], &[concurrent]).unwrap());
        assert!(subscription_sources_match(&[next[1].clone()], &[replacement]).unwrap());
    }

    #[test]
    fn subscription_source_shared_id_prefix_does_not_hide_a_distinct_owner() {
        let mut first = scheduled_profile();
        first.id = managed_rule_set_id(&managed_rule_set_id_prefix("source"), "rules");
        first.managed_by_subscription_id = Some("source".into());
        let mut second = scheduled_profile();
        second.id = managed_rule_set_id(&managed_rule_set_id_prefix("source-next"), "rules");
        second.managed_by_subscription_id = Some("source-next".into());
        let current = vec![first.clone(), second.clone()];
        assert_eq!(
            owned_subscription_sources(&current, "source")
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            owned_subscription_sources(&current, "source-next")
                .unwrap()
                .len(),
            1
        );
        let next = replace_subscription_sources(&current, "source", vec![]).unwrap();
        assert!(subscription_sources_match(&next, &[second]).unwrap());
    }

    #[test]
    fn subscription_source_prefix_alone_cannot_authorize_replacement_or_restore() {
        for owner in [None, Some("another-source".to_string())] {
            let mut collision = scheduled_profile();
            collision.id = managed_rule_set_id(&managed_rule_set_id_prefix("source"), "rules");
            collision.managed_by_subscription_id = owner;
            assert_eq!(
                replace_subscription_sources(&[collision], "source", vec![])
                    .unwrap_err()
                    .code,
                "conflict"
            );
        }
        let mut ordinary = scheduled_profile();
        ordinary.managed_by_subscription_id = Some("source".into());
        assert_eq!(
            owned_subscription_sources(&[ordinary], "source")
                .unwrap_err()
                .code,
            "conflict"
        );
    }

    #[test]
    fn clash_subscription_becomes_canonical_kernel_semantics() {
        let ir = convert_source(
            "payload:\n  - DOMAIN,Api.Example.COM.\n  - IP-CIDR,10.0.0.0/8,no-resolve\n",
            "clash-classical-yaml",
            "Imported",
        )
        .unwrap();
        assert_eq!(ir["version"], 1);
        assert_eq!(ir["rules"].as_array().unwrap().len(), 2);
        assert!(!ir.to_string().contains("Clash"));
        assert!(!ir.to_string().contains("no-resolve"));
    }

    #[test]
    fn unsupported_subscription_semantics_are_rejected() {
        let error =
            convert_source("payload:\n  - GEOIP,CN\n", "clash-classical-yaml", "Bad").unwrap_err();
        assert!(error.message.contains("unsupported Clash rule type"));
    }

    #[test]
    fn managed_clash_provider_skips_only_process_rules_missing_from_zero_ir_v1() {
        let ir = convert_managed_clash_source(
            "payload:\n  - PROCESS-NAME,Example.exe\n  - DOMAIN-SUFFIX,example.com\n",
            "Managed",
        )
        .unwrap();

        assert_eq!(ir["rules"].as_array().unwrap().len(), 1);
        assert_eq!(ir["rules"][0]["type"], "domain_suffix");
        assert_eq!(ir["rules"][0]["value"], "example.com");
    }

    #[test]
    fn managed_rule_set_ids_are_stable_per_subscription_and_tag() {
        let prefix = managed_rule_set_id_prefix("subscription-1");
        let first = managed_rule_set_id(&prefix, "Ads");

        assert_eq!(first, managed_rule_set_id(&prefix, "Ads"));
        assert_ne!(first, managed_rule_set_id(&prefix, "LAN"));
        assert!(first.starts_with("subscription-rule-subscription-1-"));
    }

    #[test]
    fn gui_rule_list_excludes_subscription_owned_providers() {
        let gui_owned = scheduled_profile();
        let mut explicitly_managed = scheduled_profile();
        explicitly_managed.id = "legacy-provider".into();
        explicitly_managed.managed_by_subscription_id = Some("subscription-1".into());
        let mut prefixed_managed = scheduled_profile();
        prefixed_managed.id = "subscription-rule-subscription-1-abc".into();

        let visible =
            gui_owned_rule_sets(&[explicitly_managed, gui_owned.clone(), prefixed_managed]);

        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, gui_owned.id);
    }

    #[test]
    fn rule_list_summary_never_serializes_semantic_rules() {
        let mut profile = scheduled_profile();
        profile.source = None;
        profile.semantic_ir = json!({
            "version": 1,
            "name": "Large local asset",
            "rules": [
                {"type":"domain_exact","value":"one.example"},
                {"type":"domain_exact","value":"two.example"}
            ]
        });

        let summary = RuleSetSummary::from(&profile);
        let value = serde_json::to_value(summary).unwrap();

        assert_eq!(value["editableRuleCount"], 2);
        assert!(value.get("semanticIr").is_none());
    }

    #[test]
    fn startup_compaction_discards_source_managed_semantic_arrays_only() {
        let mut source_managed = scheduled_profile();
        source_managed.semantic_ir = json!({
            "version": 1,
            "name": "External",
            "rules": [{"type":"domain_exact","value":"large.example"}]
        });
        let mut local = scheduled_profile();
        local.id = "local".into();
        local.source = None;
        local.semantic_ir = json!({
            "version": 1,
            "name": "Local",
            "rules": [{"type":"domain_exact","value":"keep.example"}]
        });

        let mut profiles = vec![source_managed, local];
        assert!(compact_source_managed_semantics(&mut profiles));
        assert_eq!(
            profiles[0].semantic_ir["rules"].as_array().unwrap().len(),
            0
        );
        assert_eq!(
            profiles[1].semantic_ir["rules"].as_array().unwrap().len(),
            1
        );
        assert!(!compact_source_managed_semantics(&mut profiles));
    }

    #[test]
    fn managed_provider_failure_reuses_last_verified_artifact() {
        let mut previous = scheduled_profile();
        previous.managed_by_subscription_id = Some("subscription-1".into());
        previous.artifact = Some(ZrsArtifact {
            path: "last-good.zrs".into(),
            major_version: 1,
            minor_version: 0,
            checksum: 7,
            file_size: 10,
            entry_count: 1,
            built_at_unix_ms: 1,
        });
        let source = RuleSetSource {
            url: "https://example.com/new.yaml".into(),
            format: "clash-classical-yaml".into(),
            update_interval_secs: Some(3600),
            user_agent: None,
        };
        let mut prepared = Vec::new();
        let mut artifacts = Vec::new();
        let mut failures = Vec::new();

        push_managed_source_failure(
            &mut prepared,
            &mut artifacts,
            &mut failures,
            Some(&previous),
            previous.id.clone(),
            "subscription-1",
            "Airport",
            "Ads",
            source.clone(),
            AppError::invalid_argument("404 Not Found"),
            2_000,
        );

        assert_eq!(artifacts[0].tag, "Ads");
        assert_eq!(artifacts[0].path, "last-good.zrs");
        assert!(failures[0].used_previous_artifact);
        assert_eq!(prepared[0].source.as_ref().unwrap().url, source.url);
        assert_eq!(prepared[0].last_error.as_deref(), Some("404 Not Found"));
        assert!(prepared[0].semantic_ir["rules"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn semantic_rules_compile_to_verified_zrs() {
        let ir = canonical_ir(
            json!({
                "version": 1,
                "rules": [
                    {"type":"domain_suffix","value":"example.com"},
                    {"type":"ipv4_cidr","value":"10.0.0.0/8"}
                ]
            }),
            "Visual asset",
        )
        .unwrap();
        let source = decode_json(&serde_json::to_vec(&ir).unwrap()).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(source).unwrap();
        let bytes = encode(&compiled).unwrap();
        let metadata = verify(&bytes, VerifyMode::FullChecksum).unwrap();
        assert_eq!(&bytes[..4], b"ZRS!");
        assert_eq!(metadata.entry_count(), 2);
    }

    #[test]
    fn zrs_generation_is_published_as_a_verified_immutable_file() {
        let root = std::env::temp_dir().join(format!(
            "znet-rule-test-{}-{}",
            std::process::id(),
            now_unix_ms()
        ));
        let ir = canonical_ir(
            json!({"version":1,"rules":[{"type":"domain_exact","value":"example.com"}]}),
            "Published",
        )
        .unwrap();
        let source = decode_json(&serde_json::to_vec(&ir).unwrap()).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(source).unwrap();
        let bytes = encode(&compiled).unwrap();
        let metadata = verify(&bytes, VerifyMode::FullChecksum).unwrap();
        let manager = znet_client_core::capability::Manager::default();
        let artifact = publish_zrs_in(&manager, &root, "asset", &bytes, metadata).unwrap();
        let published = fs::read(&artifact.path).unwrap();
        verify(&published, VerifyMode::FullChecksum).unwrap();
        assert_eq!(&published[..4], b"ZRS!");
        assert!(!Path::new(&artifact.path).with_extension("tmp").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn identical_zrs_from_distinct_owners_use_isolated_artifact_paths() {
        let root = std::env::temp_dir().join(format!(
            "znet-rule-isolation-test-{}-{}",
            std::process::id(),
            now_unix_ms()
        ));
        let ir = canonical_ir(
            json!({"version":1,"rules":[{"type":"domain_exact","value":"example.com"}]}),
            "Shared content",
        )
        .unwrap();
        let source = decode_json(&serde_json::to_vec(&ir).unwrap()).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(source).unwrap();
        let bytes = encode(&compiled).unwrap();
        let manager = znet_client_core::capability::Manager::default();

        let manual = publish_zrs_in(
            &manager,
            &root,
            "manual-asset",
            &bytes,
            verify(&bytes, VerifyMode::FullChecksum).unwrap(),
        )
        .unwrap();
        let managed = publish_zrs_in(
            &manager,
            &root,
            "subscription-rule-subscription-1-ai",
            &bytes,
            verify(&bytes, VerifyMode::FullChecksum).unwrap(),
        )
        .unwrap();

        assert_ne!(manual.path, managed.path);
        assert_eq!(
            fs::read(manual.path).unwrap(),
            fs::read(managed.path).unwrap()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn auto_update_only_selects_due_enabled_external_assets() {
        let mut profile = scheduled_profile();
        assert!(!is_due(&profile, 3_600_999));
        assert!(is_due(&profile, 3_601_000));
        profile.enabled = false;
        assert!(!is_due(&profile, u64::MAX));
    }

    #[test]
    fn auto_update_retry_delay_is_exponential_and_capped() {
        assert_eq!(auto_update_retry_delay_secs(1), 60);
        assert_eq!(auto_update_retry_delay_secs(2), 120);
        assert_eq!(auto_update_retry_delay_secs(3), 240);
        assert_eq!(auto_update_retry_delay_secs(8), AUTO_UPDATE_RETRY_MAX_SECS);
    }

    #[test]
    fn auto_update_retry_cycle_is_bounded_and_cools_down() {
        let mut profile = scheduled_profile();
        profile.last_error = Some("offline".into());
        let state = AppState::with_domain_data(
            AppConfig::default(),
            Vec::new(),
            Vec::new(),
            vec![profile],
            Vec::new(),
        );
        let mut retries = HashMap::new();
        let mut now = 3_601_000;
        let initial = collect_due_rule_set_attempts(&state, &mut retries, now)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(initial.kind, AutoUpdateAttemptKind::Initial);

        for retry_number in 1..=AUTO_UPDATE_MAX_RETRIES {
            let outcome = record_auto_update_failure(&mut retries, &initial, now);
            let AutoUpdateFailureDisposition::RetryScheduled {
                retry_number: scheduled_number,
                next_attempt_at_unix_ms,
                ..
            } = outcome
            else {
                panic!("retry {retry_number} should be scheduled");
            };
            assert_eq!(scheduled_number, retry_number);
            assert!(collect_due_rule_set_attempts(
                &state,
                &mut retries,
                next_attempt_at_unix_ms - 1,
            )
            .unwrap()
            .is_empty());
            now = next_attempt_at_unix_ms;
            let retry = collect_due_rule_set_attempts(&state, &mut retries, now)
                .unwrap()
                .pop()
                .unwrap();
            assert_eq!(
                retry.kind,
                AutoUpdateAttemptKind::Retry {
                    number: retry_number,
                }
            );
        }

        let exhausted = record_auto_update_failure(&mut retries, &initial, now);
        let AutoUpdateFailureDisposition::RetryLimitReached {
            next_cycle_at_unix_ms,
            ..
        } = exhausted
        else {
            panic!("retry budget should be exhausted");
        };
        assert!(
            collect_due_rule_set_attempts(&state, &mut retries, next_cycle_at_unix_ms - 1,)
                .unwrap()
                .is_empty()
        );
        let next_cycle = collect_due_rule_set_attempts(&state, &mut retries, next_cycle_at_unix_ms)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(next_cycle.kind, AutoUpdateAttemptKind::Initial);
    }

    #[test]
    fn fetch_source_blocking_with_route_honors_proxy_and_direct_routes() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use znet_client_capabilities::network::Route;

        let origin_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_url = format!(
            "http://{}/rules.yaml",
            origin_listener.local_addr().unwrap()
        );
        let origin_body = "payload:\n  - DOMAIN,direct.example.com\n";
        let origin_server = std::thread::spawn(move || {
            let (mut stream, _) = origin_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                origin_body.len(),
                origin_body
            );
            stream.write_all(response.as_bytes()).unwrap();
        });

        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_url = format!("http://{}", proxy_listener.local_addr().unwrap());
        let proxy_body = "payload:\n  - DOMAIN,proxied.example.com\n";
        let proxy_server = std::thread::spawn(move || {
            let (mut stream, _) = proxy_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(
                req.starts_with("GET http://"),
                "proxy must receive absolute-URI request, got: {req}"
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                proxy_body.len(),
                proxy_body
            );
            stream.write_all(response.as_bytes()).unwrap();
        });

        let manager = znet_client_core::capability::Manager::default();
        let source = RuleSetSource {
            url: origin_url,
            format: "clash-classical-yaml".to_string(),
            update_interval_secs: None,
            user_agent: Some("ZNet-RuleSet-RouteTest/1".to_string()),
        };

        let proxy_resolver: crate::services::subscription::RouteResolver =
            std::sync::Arc::new(move |_| {
                Ok(znet_client_capabilities::network::HopRoute::Static(
                    Route::Proxy(proxy_url.clone()),
                ))
            });
        let proxied = fetch_source_blocking_with_route(
            manager.clone(),
            &source,
            None,
            None,
            Some(&proxy_resolver),
        )
        .unwrap();
        match proxied {
            FetchOutcome::Modified(resource) => {
                assert_eq!(String::from_utf8(resource.bytes).unwrap(), proxy_body);
            }
            FetchOutcome::NotModified(_) => panic!("expected Modified from proxy"),
        }

        let direct_resolver: crate::services::subscription::RouteResolver =
            std::sync::Arc::new(|_| {
                Ok(znet_client_capabilities::network::HopRoute::Static(
                    Route::Direct,
                ))
            });
        let direct =
            fetch_source_blocking_with_route(manager, &source, None, None, Some(&direct_resolver))
                .unwrap();
        match direct {
            FetchOutcome::Modified(resource) => {
                assert_eq!(String::from_utf8(resource.bytes).unwrap(), origin_body);
            }
            FetchOutcome::NotModified(_) => panic!("expected Modified from origin"),
        }

        proxy_server.join().unwrap();
        origin_server.join().unwrap();
    }

    #[test]
    fn invalidated_managed_proxy_guard_aborts_rule_set_fetch_before_connecting() {
        use std::net::TcpListener;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        use znet_client_capabilities::network::Route;

        // Bind a nonblocking listener pretending to hijack the old proxy port after core exit.
        let hijacker = TcpListener::bind("127.0.0.1:0").unwrap();
        hijacker.set_nonblocking(true).unwrap();
        let hijack_proxy_url = format!("http://{}", hijacker.local_addr().unwrap());

        let still_owned = Arc::new(AtomicBool::new(false));
        let resolver: crate::services::subscription::RouteResolver = {
            let still_owned = still_owned.clone();
            Arc::new(move |_| {
                if !still_owned.load(Ordering::SeqCst) {
                    return Err(AppError {
                        code: "managed_proxy_lost",
                        message: "managed proxy lost".into(),
                        details: None,
                    });
                }
                Ok(znet_client_capabilities::network::HopRoute::Static(
                    Route::Proxy(hijack_proxy_url.clone()),
                ))
            })
        };

        let manager = znet_client_core::capability::Manager::default();
        let source = RuleSetSource {
            url: "http://127.0.0.1:9/rules.yaml".to_string(),
            format: "clash-classical-yaml".to_string(),
            update_interval_secs: None,
            user_agent: Some("ZNet-RuleSet-GuardTest/1".to_string()),
        };

        let err =
            match fetch_source_blocking_with_route(manager, &source, None, None, Some(&resolver)) {
                Ok(_) => panic!("invalidated guard must fail before connecting"),
                Err(err) => err,
            };
        assert_eq!(err.code, "managed_proxy_lost");

        // Also test async sync_managed_subscription_sources_with_route aborts immediately!
        let state = AppState::new(AppConfig::default());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let async_err = rt
            .block_on(sync_managed_subscription_sources_with_route(
                &state,
                "sub-1",
                "Sub 1",
                vec![ManagedRuleSetSource {
                    tag: "demo".into(),
                    url: "http://127.0.0.1:9/rules.yaml".into(),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                }],
                Some(resolver),
            ))
            .unwrap_err();
        assert_eq!(async_err.code, "managed_proxy_lost");

        // Assert ZERO connections ever reached the hijacking listener!
        assert!(
            matches!(hijacker.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "hijacking listener must receive 0 connections when managed proxy guard is invalidated"
        );
    }

    #[test]
    fn remote_rule_set_re_evaluates_host_and_scheme_instead_of_inheriting_subscription_proxy() {
        use std::net::TcpListener;
        use std::sync::Arc;
        use znet_client_capabilities::network::{HopRoute, Route};

        let https_proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        https_proxy_listener.set_nonblocking(true).unwrap();
        let https_proxy_url = format!("http://{}", https_proxy_listener.local_addr().unwrap());

        // Case A: Only HTTPS_PROXY is configured; subscription URL is https:// (matches),
        // but embedded rule-provider is http:// (no matching proxy -> MUST fail before connecting).
        let https_only_proxy = https_proxy_url.clone();
        let https_only_resolver =
            crate::services::subscription::build_subscription_route_resolver_with_probes(
                Some(true),
                Arc::new(|| None),
                Arc::new(|_| None),
                Arc::new(move |key: &str| match key {
                    "HTTPS_PROXY" => Some(https_only_proxy.clone()),
                    _ => None,
                }),
            );
        assert!(matches!(
            https_only_resolver("https://sub.example/config").unwrap(),
            HopRoute::Static(Route::Proxy(ref proxy)) if proxy == &https_proxy_url
        ));

        let manager = znet_client_core::capability::Manager::default();
        let http_rule_source = RuleSetSource {
            url: "http://other.example/rules.yaml".to_string(),
            format: "clash-classical-yaml".to_string(),
            update_interval_secs: None,
            user_agent: Some("ZNet-RuleSet-SchemeTest/1".to_string()),
        };
        let scheme_err = match fetch_source_blocking_with_route(
            manager.clone(),
            &http_rule_source,
            None,
            None,
            Some(&https_only_resolver),
        ) {
            Ok(_) => panic!("http:// rule_set must not inherit https:// subscription proxy"),
            Err(err) => err,
        };
        assert_eq!(scheme_err.code, "invalid_argument");

        let state = AppState::new(AppConfig::default());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let async_scheme_err = rt
            .block_on(sync_managed_subscription_sources_with_route(
                &state,
                "sub-scheme",
                "Sub Scheme",
                vec![ManagedRuleSetSource {
                    tag: "http-rules".into(),
                    url: "http://other.example/rules.yaml".into(),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                }],
                Some(https_only_resolver),
            ))
            .unwrap_err();
        assert_eq!(async_scheme_err.code, "invalid_argument");

        // Case B: ALL_PROXY is configured, but NO_PROXY excludes excluded.local;
        // subscription URL https://sub.example/config matches, while embedded rule-provider
        // http://excluded.local/rules.yaml MUST fail before connecting.
        let all_proxy = https_proxy_url.clone();
        let no_proxy_resolver =
            crate::services::subscription::build_subscription_route_resolver_with_probes(
                Some(true),
                Arc::new(|| None),
                Arc::new(|_| None),
                Arc::new(move |key: &str| match key {
                    "ALL_PROXY" => Some(all_proxy.clone()),
                    "NO_PROXY" => Some("excluded.local".to_string()),
                    _ => None,
                }),
            );
        assert!(matches!(
            no_proxy_resolver("https://sub.example/config").unwrap(),
            HopRoute::Static(Route::Proxy(ref proxy)) if proxy == &https_proxy_url
        ));
        let excluded_rule_source = RuleSetSource {
            url: "http://excluded.local/rules.yaml".to_string(),
            format: "clash-classical-yaml".to_string(),
            update_interval_secs: None,
            user_agent: Some("ZNet-RuleSet-NoProxyTest/1".to_string()),
        };
        let excluded_err = match fetch_source_blocking_with_route(
            manager,
            &excluded_rule_source,
            None,
            None,
            Some(&no_proxy_resolver),
        ) {
            Ok(_) => panic!("NO_PROXY-excluded rule_set must fail before connecting"),
            Err(err) => err,
        };
        assert_eq!(excluded_err.code, "invalid_argument");

        let async_excluded_err = rt
            .block_on(sync_managed_subscription_sources_with_route(
                &state,
                "sub-noproxy",
                "Sub NoProxy",
                vec![ManagedRuleSetSource {
                    tag: "excluded-rules".into(),
                    url: "http://excluded.local/rules.yaml".into(),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                }],
                Some(no_proxy_resolver),
            ))
            .unwrap_err();
        assert_eq!(async_excluded_err.code, "invalid_argument");

        assert!(
            matches!(https_proxy_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "proxy listener must receive 0 connections for rejected remote rule_set targets"
        );
    }

    #[test]
    fn route_policy_error_aborts_subsequent_rule_sets_immediately_with_zero_connections() {
        use std::net::TcpListener;
        use std::sync::Arc;

        // Source #2 target listener AND the proxy listener MUST BOTH receive 0 connections
        // when Source #1 fails with a route-policy error (NO_PROXY exclusion).
        let second_source_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        second_source_listener.set_nonblocking(true).unwrap();
        let second_source_url = format!(
            "http://{}/rules-2.yaml",
            second_source_listener.local_addr().unwrap()
        );

        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        proxy_listener.set_nonblocking(true).unwrap();
        let proxy_url = format!("http://{}", proxy_listener.local_addr().unwrap());

        let env_proxy = proxy_url.clone();
        let resolver = crate::services::subscription::build_subscription_route_resolver_with_probes(
            Some(true),
            Arc::new(|| None),
            Arc::new(|_| None),
            Arc::new(move |key: &str| match key {
                "HTTP_PROXY" => Some(env_proxy.clone()),
                "NO_PROXY" => Some("excluded.local".to_string()),
                _ => None,
            }),
        );

        let state = AppState::new(AppConfig::default());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt
            .block_on(sync_managed_subscription_sources_with_route(
                &state,
                "sub-seq-abort",
                "Sub Seq Abort",
                vec![
                    ManagedRuleSetSource {
                        tag: "first-excluded".into(),
                        url: "http://excluded.local/rules-1.yaml".into(),
                        format: "clash-classical-yaml".into(),
                        update_interval_secs: None,
                        user_agent: None,
                    },
                    ManagedRuleSetSource {
                        tag: "second-never-dialed".into(),
                        url: second_source_url,
                        format: "clash-classical-yaml".into(),
                        update_interval_secs: None,
                        user_agent: None,
                    },
                ],
                Some(resolver),
            ))
            .unwrap_err();
        assert_eq!(err.code, "invalid_argument");

        assert!(
            matches!(second_source_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "second rule_set target must receive 0 connections after first fails route policy"
        );
        assert!(
            matches!(proxy_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "proxy listener must receive 0 connections after first rule_set fails route policy"
        );
    }

    #[test]
    fn clash_domain_and_ipcidr_yaml_and_text_compile_to_verified_zrs() {
        let domain_yaml = r#"
payload:
  - '+.example.com'
  - '.sub.example.net'
  - 'exact.example.org'
  - '*.wildcard.example.com'
  - 'mid.*.example.com'
  - ''
  - '# comment'
"#;
        let ir_domain_yaml =
            convert_source(domain_yaml, "clash-domain-yaml", "DomainYaml").unwrap();
        let rules = ir_domain_yaml["rules"].as_array().unwrap();
        assert_eq!(
            rules,
            &vec![
                json!({ "type": "domain_suffix", "value": "example.com" }),
                json!({ "type": "domain_suffix", "value": "sub.example.net" }),
                json!({ "type": "domain_exact", "value": "exact.example.org" }),
            ]
        );
        let decoded = decode_json(&serde_json::to_vec(&ir_domain_yaml).unwrap()).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(decoded).unwrap();
        let zrs_bytes = encode(&compiled).unwrap();
        let meta = verify(&zrs_bytes, VerifyMode::FullChecksum).unwrap();
        assert_eq!(meta.entry_count(), 3);

        let domain_text = "\
# header comment
+.cdn.example.net
.edge.example.org
api.example.com # inline comment
*.ignored.example.com
foo.*.bar.example.com
";
        let ir_domain_text =
            convert_source(domain_text, "clash-domain-text", "DomainText").unwrap();
        let text_rules = ir_domain_text["rules"].as_array().unwrap();
        assert_eq!(
            text_rules,
            &vec![
                json!({ "type": "domain_suffix", "value": "cdn.example.net" }),
                json!({ "type": "domain_suffix", "value": "edge.example.org" }),
                json!({ "type": "domain_exact", "value": "api.example.com" }),
            ]
        );
        let decoded = decode_json(&serde_json::to_vec(&ir_domain_text).unwrap()).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(decoded).unwrap();
        let zrs_bytes = encode(&compiled).unwrap();
        assert_eq!(
            verify(&zrs_bytes, VerifyMode::FullChecksum)
                .unwrap()
                .entry_count(),
            3
        );

        let ipcidr_yaml = r#"
payload:
  - '198.51.100.0/24'
  - '203.0.113.7'
  - '2001:db8::/32'
  - '2001:db8::1'
  - 'not-an-ip/24'
"#;
        let ir_ip_yaml = convert_source(ipcidr_yaml, "clash-ipcidr-yaml", "IpYaml").unwrap();
        assert_eq!(
            ir_ip_yaml["rules"].as_array().unwrap(),
            &vec![
                json!({ "type": "ipv4_cidr", "value": "198.51.100.0/24" }),
                json!({ "type": "ipv4_cidr", "value": "203.0.113.7/32" }),
                json!({ "type": "ipv6_cidr", "value": "2001:db8::/32" }),
                json!({ "type": "ipv6_cidr", "value": "2001:db8::1/128" }),
            ]
        );
        let decoded = decode_json(&serde_json::to_vec(&ir_ip_yaml).unwrap()).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(decoded).unwrap();
        let zrs_bytes = encode(&compiled).unwrap();
        assert!(
            verify(&zrs_bytes, VerifyMode::FullChecksum)
                .unwrap()
                .entry_count()
                >= 3
        );

        let ipcidr_text = "\
# ip list
192.0.2.0/24
2001:db8:abcd::/48
invalid-entry
";
        let ir_ip_text = convert_source(ipcidr_text, "clash-ipcidr-text", "IpText").unwrap();
        assert_eq!(
            ir_ip_text["rules"].as_array().unwrap(),
            &vec![
                json!({ "type": "ipv4_cidr", "value": "192.0.2.0/24" }),
                json!({ "type": "ipv6_cidr", "value": "2001:db8:abcd::/48" }),
            ]
        );
        let decoded = decode_json(&serde_json::to_vec(&ir_ip_text).unwrap()).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(decoded).unwrap();
        let zrs_bytes = encode(&compiled).unwrap();
        assert_eq!(
            verify(&zrs_bytes, VerifyMode::FullChecksum)
                .unwrap()
                .entry_count(),
            2
        );
    }

    #[test]
    fn managed_subscription_rule_provider_rejects_non_public_target_by_default() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let local_url = format!("http://{}/rules.yaml", listener.local_addr().unwrap());

        let state = AppState::new(AppConfig::default());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let outcome = rt
            .block_on(sync_managed_subscription_sources_with_route(
                &state,
                "sub-ssrf-rule",
                "Sub SSRF Rule",
                vec![ManagedRuleSetSource {
                    tag: "internal-rules".into(),
                    url: local_url,
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                }],
                None,
            ))
            .unwrap();
        assert_eq!(outcome.artifacts.len(), 0);
        assert_eq!(outcome.failures.len(), 1);
        assert!(
            matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "loopback listener must receive 0 connections from managed rule-provider sync"
        );
    }

    #[test]
    fn cross_origin_redirect_304_without_conditional_headers_is_rejected_for_rule_set() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let target_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target_url = format!(
            "http://{}/rules.yaml",
            target_listener.local_addr().unwrap()
        );
        let target_server = std::thread::spawn(move || {
            let (mut stream, _) = target_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n");
        });

        let origin_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_url = format!(
            "http://{}/rules.yaml",
            origin_listener.local_addr().unwrap()
        );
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
        let source = RuleSetSource {
            url: origin_url,
            format: "clash-classical-yaml".to_string(),
            update_interval_secs: None,
            user_agent: Some("ZNet-Sink/test".to_string()),
        };
        let previous = RuleSetSourceState {
            etag: Some("\"v1\"".to_string()),
            last_modified: None,
            content_sha256: Some("abc".to_string()),
            content_bytes: Some(12),
            last_checked_at_unix_ms: Some(100),
        };
        let err = match fetch_source_blocking(manager, &source, Some(&previous), None) {
            Ok(_) => panic!("cross-origin 304 without conditional headers must be rejected"),
            Err(err) => err,
        };
        assert!(
            err.message.contains("304"),
            "unexpected error message: {}",
            err.message
        );

        origin_server.join().unwrap();
        target_server.join().unwrap();
    }

    #[test]
    fn managed_clash_classical_normalizes_dots_bare_ips_and_skips_unsupported_matchers() {
        let yaml = r#"
payload:
  - DOMAIN,.www.example.com
  - DOMAIN-SUFFIX,.example.org
  - DOMAIN-SUFFIX,bad..domain.example
  - DOMAIN-KEYWORD,streaming
  - DOMAIN-KEYWORD,非ASCII关键词
  - IP-CIDR,203.0.113.7,no-resolve
  - IP-CIDR,198.51.100.0/24,no-resolve
  - IP-CIDR6,2001:db8::42,no-resolve
  - IP-CIDR6,2001:db8::/32,no-resolve
  - PROCESS-NAME,Example.exe
  - PROCESS-PATH,/usr/bin/example
  - USER-AGENT,ExampleApp*
  - IP-ASN,13335,no-resolve
  - DST-PORT,443
  - SRC-PORT,53
  - SRC-IP-CIDR,192.0.2.0/24
  - NETWORK,udp
  - DOMAIN-REGEX,^ads\..*
"#;
        let ir = convert_managed_rule_source(yaml, "clash-classical-yaml", "Hardened").unwrap();
        let rules = ir["rules"].as_array().unwrap();
        assert_eq!(
            rules,
            &vec![
                json!({ "type": "domain_exact", "value": "www.example.com" }),
                json!({ "type": "domain_suffix", "value": "example.org" }),
                json!({ "type": "domain_keyword", "value": "streaming" }),
                json!({ "type": "ipv4_cidr", "value": "203.0.113.7/32" }),
                json!({ "type": "ipv4_cidr", "value": "198.51.100.0/24" }),
                json!({ "type": "ipv6_cidr", "value": "2001:db8::42/128" }),
                json!({ "type": "ipv6_cidr", "value": "2001:db8::/32" }),
            ]
        );
        let ir_bytes = serde_json::to_vec(&ir).unwrap();
        let decoded = decode_json(&ir_bytes).unwrap();
        let (compiled, _) = RuleSetCompiler.compile(decoded).unwrap();
        assert!(compiled.entry_count() > 0);
    }

    #[test]
    fn managed_clash_all_unsupported_provider_is_classified_as_omitted_while_empty_or_corrupt_fail_closed(
    ) {
        // Synthetic Loyalsoldier applications.txt (100% PROCESS-NAME / PROCESS-PATH)
        let all_process_yaml = r#"
payload:
  - PROCESS-NAME,Thunder.exe
  - PROCESS-NAME,qbittorrent
  - PROCESS-NAME,aria2c
  - PROCESS-PATH,/usr/bin/transmission-daemon
"#;
        assert_eq!(
            convert_managed_rule_source_classified(
                all_process_yaml,
                "clash-classical-yaml",
                "OMG / loyalsoldier_apps",
            )
            .unwrap(),
            ManagedRuleSourceConversion::OmittedAllUnsupported {
                skipped_unsupported: 4,
                skipped_types: vec!["PROCESS-NAME".to_string(), "PROCESS-PATH".to_string()],
            }
        );

        let all_process_text = "\
# Applications
PROCESS-NAME,Thunder.exe
PROCESS-NAME,qbittorrent
IP-ASN,13335,no-resolve
DST-PORT,443
";
        assert_eq!(
            convert_managed_rule_source_classified(
                all_process_text,
                "clash-classical-text",
                "OMG / loyalsoldier_apps_txt",
            )
            .unwrap(),
            ManagedRuleSourceConversion::OmittedAllUnsupported {
                skipped_unsupported: 4,
                skipped_types: vec![
                    "DST-PORT".to_string(),
                    "IP-ASN".to_string(),
                    "PROCESS-NAME".to_string(),
                ],
            }
        );

        // Fail-closed contrast: empty payload, comments-only text, garbage unknown matchers,
        // and invalid YAML must NEVER be omitted.
        let empty_yaml = convert_managed_rule_source_classified(
            "payload: []\n",
            "clash-classical-yaml",
            "EmptyYaml",
        )
        .unwrap();
        match empty_yaml {
            ManagedRuleSourceConversion::Compiled(ir) => {
                let decoded = decode_json(&serde_json::to_vec(&ir).unwrap()).unwrap();
                assert!(
                    RuleSetCompiler.compile(decoded).is_err(),
                    "empty rule set must still fail compilation"
                );
            }
            ManagedRuleSourceConversion::OmittedAllUnsupported { .. } => {
                panic!("empty payload must never be omitted as all-unsupported");
            }
        }

        let garbage_yaml = convert_managed_rule_source_classified(
            "payload:\n  - NOT_A_CLASH_MATCHER,garbage\n  - <html><body>404</body></html>\n",
            "clash-classical-yaml",
            "GarbageYaml",
        )
        .unwrap();
        assert!(
            matches!(garbage_yaml, ManagedRuleSourceConversion::Compiled(_)),
            "garbage entries must never be omitted as all-unsupported"
        );

        let mixed_garbage_and_process = convert_managed_rule_source_classified(
            "payload:\n  - PROCESS-NAME,Thunder.exe\n  - GARBAGE_MATCHER,bad\n",
            "clash-classical-yaml",
            "MixedGarbage",
        )
        .unwrap();
        assert!(
            matches!(
                mixed_garbage_and_process,
                ManagedRuleSourceConversion::Compiled(_)
            ),
            "mixed invalid/garbage entries must fail closed instead of being omitted"
        );

        assert!(
            convert_managed_rule_source_classified(
                "payload: [unterminated",
                "clash-classical-yaml",
                "BrokenYaml",
            )
            .is_err(),
            "corrupted YAML syntax must error immediately"
        );
    }

    #[test]
    fn managed_sync_omits_all_process_name_provider_and_fails_closed_on_empty_or_corrupt_provider()
    {
        const CHILD: &str = "ZNET_TEST_MANAGED_OMIT_ALL_UNSUPPORTED";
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

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("GET /apps.txt ") {
                    "payload:\n  - PROCESS-NAME,Thunder.exe\n  - PROCESS-NAME,qbittorrent\n"
                } else if req.contains("GET /direct.txt ") {
                    "payload:\n  - DOMAIN-SUFFIX,example.cn\n"
                } else {
                    "payload: []\n"
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        let state = AppState::new(AppConfig::default());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let outcome = rt
            .block_on(sync_managed_subscription_sources_with_route_and_policy(
                &state,
                "sub-omit-test",
                "OMG-Synthetic",
                vec![
                    ManagedRuleSetSource {
                        tag: "loyalsoldier_apps".into(),
                        url: format!("http://{addr}/apps.txt"),
                        format: "clash-classical-yaml".into(),
                        update_interval_secs: None,
                        user_agent: None,
                    },
                    ManagedRuleSetSource {
                        tag: "loyalsoldier_direct".into(),
                        url: format!("http://{addr}/direct.txt"),
                        format: "clash-classical-yaml".into(),
                        update_interval_secs: None,
                        user_agent: None,
                    },
                    ManagedRuleSetSource {
                        tag: "broken_empty".into(),
                        url: format!("http://{addr}/empty.txt"),
                        format: "clash-classical-yaml".into(),
                        update_interval_secs: None,
                        user_agent: None,
                    },
                ],
                None,
                znet_client_capabilities::network::TargetAddressPolicy::Any,
            ))
            .unwrap();

        server.join().unwrap();

        assert_eq!(outcome.omitted_tags, vec!["loyalsoldier_apps".to_string()]);
        assert_eq!(outcome.artifacts.len(), 1);
        assert_eq!(outcome.artifacts[0].tag, "loyalsoldier_direct");
        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(outcome.failures[0].tag, "broken_empty");
    }

    #[test]
    fn managed_subscription_sources_reports_monotonic_progress_for_compiled_and_omitted_rules() {
        const CHILD: &str = "ZNET_TEST_MANAGED_RULE_PROGRESS";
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

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = std::io::Read::read(&mut stream, &mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("GET /apps.txt ") {
                    "payload:\n  - PROCESS-NAME,Slack.exe\n"
                } else {
                    "payload:\n  - DOMAIN-SUFFIX,example.org\n"
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = std::io::Write::write_all(&mut stream, resp.as_bytes());
            }
        });

        let state = AppState::default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        tauri::async_runtime::set(runtime.handle().clone());

        let ticks = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(usize, usize)>::new()));
        let ticks_cb = ticks.clone();
        let cb = move |completed: usize, total: usize| {
            ticks_cb.lock().unwrap().push((completed, total));
        };

        let outcome = runtime
            .block_on(
                sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress(
                    &state,
                    "sub-progress-test",
                    "Test Sub",
                    vec![
                        ManagedRuleSetSource {
                            tag: "apps".into(),
                            url: format!("http://{addr}/apps.txt"),
                            format: "clash-classical-yaml".into(),
                            update_interval_secs: None,
                            user_agent: None,
                        },
                        ManagedRuleSetSource {
                            tag: "direct".into(),
                            url: format!("http://{addr}/direct.txt"),
                            format: "clash-classical-yaml".into(),
                            update_interval_secs: None,
                            user_agent: None,
                        },
                    ],
                    None,
                    None,
                    znet_client_capabilities::network::TargetAddressPolicy::Any,
                    Some(&cb),
                ),
            )
            .unwrap();

        server.join().unwrap();
        assert_eq!(outcome.omitted_tags, vec!["apps".to_string()]);
        assert_eq!(outcome.artifacts.len(), 1);
        assert_eq!(*ticks.lock().unwrap(), vec![(1, 2), (2, 2)]);
    }

    #[test]
    fn fast_yaml_payload_parser_matches_serde_yaml_and_handles_large_lists_fast() {
        use std::fmt::Write as _;

        // 1. Standard Clash payload files (BOM, CRLF, comments, single/double quotes, bare scalars)
        let standard_cases = [
            "\u{feff}# header\r\npayload:\r\n  - '+.example.com' # inline comment\r\n  - \".sub.example.net\"\r\n  - DOMAIN-SUFFIX,google.com\r\n  - IP-CIDR,192.168.0.0/16,no-resolve\r\n  - 'exact.example.org'\r\n",
            "payload: # rules\n- 'a.example.com'\n- \"b.example.com\"\n- c.example.com\n",
            "  payload:\n    - 'indented.example.com'\n    - 'second.example.com'\n",
        ];
        for case in standard_cases {
            let fast = try_extract_yaml_payload_strings_fast(case)
                .expect("standard Clash payload YAML should hit fast path");
            let yaml: Value = serde_yaml::from_str(case).unwrap();
            let slow: Vec<String> = yaml["payload"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect();
            assert_eq!(fast, slow);
        }

        // 2. Complex / edge YAML must fall back to serde_yaml seamlessly
        let fallback_cases = [
            "payload: ['a.com', 'b.com']\n",
            "payload:\n  - \"escaped\\\"quote\"\n",
            "payload:\n  - 'escaped''quote'\n",
            "payload:\n  - 12345\n",
            "payload:\n  - true\n",
            "payload:\n",
            "behavior: domain\npayload:\n  - 'a.com'\n",
            "payload:\n  - &anchor 'a.com'\n  - *anchor\n",
            "- 'root-sequence.example.com'\n",
            "payload:\n\t- 'tab-indented.example.com'\n",
        ];
        for case in fallback_cases {
            assert!(
                try_extract_yaml_payload_strings_fast(case).is_none(),
                "edge case should fall back to serde_yaml: {case:?}"
            );
        }
        // Verify fallback cases still resolve identically through extract_yaml_payload_strings
        assert_eq!(
            extract_yaml_payload_strings("payload: ['a.com', 'b.com']\n", "domain").unwrap(),
            vec!["a.com", "b.com"]
        );
        assert!(extract_yaml_payload_strings("payload:\n  - 12345\n", "domain").is_err());
        assert!(extract_yaml_payload_strings("payload:\n", "domain").is_err());

        // 3. Large 12,000-entry list hits fast path cleanly and rapidly
        let mut large = String::with_capacity(400_000);
        large.push_str("payload:\n");
        for i in 0..12_000 {
            let _ = writeln!(large, "  - '+.host-{i}.example.com'");
        }
        let started = std::time::Instant::now();
        let parsed = try_extract_yaml_payload_strings_fast(&large)
            .expect("12k Clash domain list must hit fast path");
        assert_eq!(parsed.len(), 12_000);
        assert_eq!(parsed[0], "+.host-0.example.com");
        assert_eq!(parsed[11_999], "+.host-11999.example.com");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "12k fast YAML parse took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn concurrent_rule_provider_sync_with_direct_route_resolver_preserves_order_and_overlaps_io() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        };
        use znet_client_capabilities::network::{HopRoute, Route};

        let dir = tempfile::tempdir().unwrap();
        crate::services::with_test_data_dir(dir.path(), || {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let active = Arc::new(AtomicUsize::new(0));
            let max_concurrent = Arc::new(AtomicUsize::new(0));
            let active_srv = active.clone();
            let max_srv = max_concurrent.clone();

            let server = std::thread::spawn(move || {
                let mut workers = Vec::new();
                for _ in 0..6 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let active_c = active_srv.clone();
                    let max_c = max_srv.clone();
                    workers.push(std::thread::spawn(move || {
                        let cur = active_c.fetch_add(1, Ordering::SeqCst) + 1;
                        max_c.fetch_max(cur, Ordering::SeqCst);
                        let mut buf = [0u8; 2048];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let idx = req
                            .split_whitespace()
                            .nth(1)
                            .and_then(|p| p.strip_prefix("/r"))
                            .and_then(|s| s.strip_suffix(".yaml"))
                            .unwrap_or("0");
                        // Hold briefly so concurrent workers overlap measurably.
                        std::thread::sleep(Duration::from_millis(80));
                        let body = format!("payload:\n  - '+.p{idx}.example.com'\n");
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/yaml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        active_c.fetch_sub(1, Ordering::SeqCst);
                    }));
                }
                for w in workers {
                    w.join().unwrap();
                }
            });

            let state = AppState::default();
            let direct_resolver: crate::services::subscription::RouteResolver =
                Arc::new(|_| Ok(HopRoute::Static(Route::Direct)));
            let sources: Vec<_> = (0..6)
                .map(|i| ManagedRuleSetSource {
                    tag: format!("rule-{i}"),
                    url: format!("http://{addr}/r{i}.yaml"),
                    format: "clash-domain-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                })
                .collect();
            let ticks = Arc::new(Mutex::new(Vec::<(usize, usize)>::new()));
            let ticks_cb = ticks.clone();
            let cb = move |completed: usize, total: usize| {
                ticks_cb.lock().unwrap().push((completed, total));
            };

            let outcome = tauri::async_runtime::block_on(
                sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress(
                    &state,
                    "sub-concurrent",
                    "Concurrent Sub",
                    sources,
                    None,
                    Some(direct_resolver),
                    znet_client_capabilities::network::TargetAddressPolicy::Any,
                    Some(&cb),
                ),
            )
            .unwrap();

            server.join().unwrap();
            assert!(outcome.failures.is_empty());
            let tags: Vec<&str> = outcome.artifacts.iter().map(|a| a.tag.as_str()).collect();
            assert_eq!(
                tags,
                vec!["rule-0", "rule-1", "rule-2", "rule-3", "rule-4", "rule-5"],
                "artifacts must be committed in exact deterministic input order"
            );
            assert!(
                max_concurrent.load(Ordering::SeqCst) >= 2,
                "explicit direct route resolver must overlap concurrent rule fetches, observed max={}",
                max_concurrent.load(Ordering::SeqCst)
            );
            assert_eq!(ticks.lock().unwrap().len(), 6);
            assert_eq!(*ticks.lock().unwrap().last().unwrap(), (6, 6));
        });
    }

    #[test]
    fn github_jsdelivr_fallback_url_parser_covers_valid_forms_and_rejects_unsafe_inputs() {
        // 1. raw.githubusercontent.com direct ref
        let raw_fallbacks = derive_github_jsdelivr_fallback_urls(
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.yaml",
        );
        assert_eq!(
            raw_fallbacks,
            vec![
                (
                    "fastly.jsdelivr.net",
                    "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.yaml"
                        .to_string()
                ),
                (
                    "testingcf.jsdelivr.net",
                    "https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.yaml"
                        .to_string()
                ),
                (
                    "gcore.jsdelivr.net",
                    "https://gcore.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.yaml"
                        .to_string()
                ),
            ]
        );

        // 2. raw.githubusercontent.com with refs/heads/ and refs/tags/
        let heads = derive_github_jsdelivr_fallback_urls(
            "https://raw.githubusercontent.com/TG-Twilight/AWAvenue-Ads-Rule/refs/heads/main/Filters/AWAvenue-Ads-Rule-Clash.yaml",
        );
        assert_eq!(
            heads[0],
            (
                "fastly.jsdelivr.net",
                "https://fastly.jsdelivr.net/gh/TG-Twilight/AWAvenue-Ads-Rule@main/Filters/AWAvenue-Ads-Rule-Clash.yaml"
                    .to_string()
            )
        );
        let tags = derive_github_jsdelivr_fallback_urls(
            "https://raw.githubusercontent.com/Loyalsoldier/clash-rules/refs/tags/release/direct.txt",
        );
        assert_eq!(
            tags[0].1,
            "https://fastly.jsdelivr.net/gh/Loyalsoldier/clash-rules@release/direct.txt"
        );

        // 3. github.com/<owner>/<repo>/raw/<ref>/<path> and /raw/refs/heads/<branch>/<path>
        let gh_raw = derive_github_jsdelivr_fallback_urls(
            "https://github.com/MetaCubeX/meta-rules-dat/raw/meta/geo/geoip/cn.yaml",
        );
        assert_eq!(
            gh_raw[0].1,
            "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geoip/cn.yaml"
        );
        let gh_raw_heads = derive_github_jsdelivr_fallback_urls(
            "https://github.com/MetaCubeX/meta-rules-dat/raw/refs/heads/meta/geo/geoip/cn.yaml",
        );
        assert_eq!(
            gh_raw_heads[0].1,
            "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geoip/cn.yaml"
        );

        // 4. cdn.jsdelivr.net excludes itself and yields the 3 mirrors; fastly excludes fastly
        let cdn = derive_github_jsdelivr_fallback_urls(
            "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.yaml",
        );
        assert_eq!(cdn.len(), 3);
        assert_eq!(cdn[0].0, "fastly.jsdelivr.net");
        let fastly = derive_github_jsdelivr_fallback_urls(
            "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.yaml",
        );
        assert_eq!(
            fastly.iter().map(|(h, _)| *h).collect::<Vec<_>>(),
            vec!["testingcf.jsdelivr.net", "gcore.jsdelivr.net"]
        );

        // 5. Reject unsafe / non-matching URLs
        let rejected = [
            "http://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/cn.yaml",
            "https://user:pass@raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/cn.yaml",
            "https://raw.githubusercontent.com:8443/MetaCubeX/meta-rules-dat/meta/geo/cn.yaml",
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/cn.yaml?token=secret",
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/cn.yaml#frag",
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/../secret.yaml",
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/%2e%2e/secret.yaml",
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/a%2fb.yaml",
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta//geo/cn.yaml",
            "https://cdn.jsdelivr.net/npm/pkg@1.0.0/index.js",
            "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat/geo/cn.yaml",
            "https://example.com/MetaCubeX/meta-rules-dat/meta/geo/cn.yaml",
        ];
        for bad in rejected {
            assert!(
                derive_github_jsdelivr_fallback_urls(bad).is_empty(),
                "must reject unsafe or non-mirror URL: {bad}"
            );
        }
    }

    #[test]
    fn github_mirror_fallback_only_triggers_on_transport_and_strips_origin_validators() {
        use znet_client_capabilities::network::{Response, Validators};
        use znet_client_core::capability::Error as CapError;

        let ok_response = |body: &str| Response {
            status: 200,
            body: body.as_bytes().to_vec(),
            headers: std::collections::BTreeMap::new(),
            sent_conditional_headers: false,
        };
        let origin_url =
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.yaml";
        let origin_validators = Validators {
            etag: Some("\"origin-etag\"".into()),
            last_modified: Some("Wed, 01 Jan 2025 00:00:00 GMT".into()),
        };

        // 1. Transport error on origin falls back to fastly.jsdelivr.net with stripped validators
        let mut seen = Vec::<(String, bool)>::new();
        let pref = MirrorPreference::default();
        let resp = fetch_with_github_mirror_fallback(
            origin_url,
            &origin_validators,
            Some(&pref),
            |url, validators| {
                let has_validators =
                    validators.etag.is_some() || validators.last_modified.is_some();
                seen.push((url.to_string(), has_validators));
                if url.starts_with("https://raw.githubusercontent.com/") {
                    SingleAttemptResult::Capability(CapError::Transport)
                } else if url.starts_with("https://fastly.jsdelivr.net/") {
                    SingleAttemptResult::Response(ok_response("payload:\n  - '+.cn'\n"))
                } else {
                    SingleAttemptResult::Capability(CapError::Transport)
                }
            },
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(
            seen,
            vec![
                (origin_url.to_string(), true),
                (
                    "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.yaml"
                        .to_string(),
                    false
                ),
            ]
        );
        assert_eq!(
            pref.get("raw.githubusercontent.com").as_deref(),
            Some("fastly.jsdelivr.net")
        );

        // 2. Subsequent rule in same batch skips origin and uses remembered fastly mirror directly
        let second_url =
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geoip/cn.yaml";
        let mut second_seen = Vec::<String>::new();
        let resp2 = fetch_with_github_mirror_fallback(
            second_url,
            &origin_validators,
            Some(&pref),
            |url, validators| {
                assert!(validators.etag.is_none() && validators.last_modified.is_none());
                second_seen.push(url.to_string());
                SingleAttemptResult::Response(ok_response("payload:\n  - '1.1.1.0/24'\n"))
            },
        )
        .unwrap();
        assert_eq!(resp2.status, 200);
        assert_eq!(
            second_seen,
            vec![
                "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geoip/cn.yaml"
                    .to_string()
            ]
        );

        // 3. If remembered mirror returns 404, clear preference and fall back to origin URL
        let mut third_seen = Vec::<String>::new();
        let resp3 = fetch_with_github_mirror_fallback(
            second_url,
            &origin_validators,
            Some(&pref),
            |url, _| {
                third_seen.push(url.to_string());
                if url.starts_with("https://fastly.jsdelivr.net/") {
                    SingleAttemptResult::Response(Response {
                        status: 404,
                        body: Vec::new(),
                        headers: std::collections::BTreeMap::new(),
                        sent_conditional_headers: false,
                    })
                } else {
                    SingleAttemptResult::Response(ok_response("payload:\n  - '1.1.1.0/24'\n"))
                }
            },
        )
        .unwrap();
        assert_eq!(resp3.status, 200);
        assert_eq!(
            third_seen,
            vec![
                "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geoip/cn.yaml"
                    .to_string(),
                second_url.to_string(),
            ]
        );
        assert!(pref.get("raw.githubusercontent.com").is_none());

        // 4. PermissionDenied, InvalidRequest, RoutePolicy, and HTTP 404 NEVER fall back
        for non_fallback in ["permission", "invalid", "route_policy", "http_404"] {
            let mut attempts = 0usize;
            let res = fetch_with_github_mirror_fallback(
                origin_url,
                &origin_validators,
                None,
                |_url, _| {
                    attempts += 1;
                    match non_fallback {
                        "permission" => SingleAttemptResult::Capability(CapError::PermissionDenied),
                        "invalid" => SingleAttemptResult::Capability(CapError::InvalidRequest),
                        "route_policy" => {
                            SingleAttemptResult::RoutePolicy(AppError::internal("route blocked"))
                        }
                        _ => SingleAttemptResult::Response(Response {
                            status: 404,
                            body: Vec::new(),
                            headers: std::collections::BTreeMap::new(),
                            sent_conditional_headers: false,
                        }),
                    }
                },
            );
            assert_eq!(
                attempts, 1,
                "case `{non_fallback}` must not attempt any fallback mirror"
            );
            if non_fallback == "http_404" {
                assert_eq!(res.ok().unwrap().status, 404);
            } else {
                assert!(res.is_err());
            }
        }
    }

    #[test]
    fn no_proxy_available_never_triggers_abort_all_while_managed_proxy_lost_still_aborts() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;
        use znet_client_capabilities::network::{HopRoute, Route};

        let dir = tempfile::tempdir().unwrap();
        crate::services::with_test_data_dir(dir.path(), || {
            let good_listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let good_addr = good_listener.local_addr().unwrap();
            let good_url = format!("http://{good_addr}/ok.yaml");
            let server = std::thread::spawn(move || {
                let (mut stream, _) = good_listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = b"payload:\n  - DOMAIN-SUFFIX,example.com\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
            });

            let no_proxy_resolver: crate::services::subscription::RouteResolver =
                Arc::new(move |url: &str| {
                    if url.contains("missing-proxy") {
                        return Err(AppError {
                            code: "no_proxy_available",
                            message: "代理不可用".into(),
                            details: None,
                        });
                    }
                    Ok(HopRoute::Static(Route::Direct))
                });

            let state = AppState::new(AppConfig::default());
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();

            let outcome = rt
                .block_on(
                    sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
                        &state,
                        "sub-no-abort",
                        "Sub No Abort",
                        vec![
                            ManagedRuleSetSource {
                                tag: "first-no-proxy".into(),
                                url: "http://127.0.0.1:9/missing-proxy.yaml".into(),
                                format: "clash-classical-yaml".into(),
                                update_interval_secs: None,
                                user_agent: None,
                            },
                            ManagedRuleSetSource {
                                tag: "second-ok".into(),
                                url: good_url,
                                format: "clash-classical-yaml".into(),
                                update_interval_secs: None,
                                user_agent: None,
                            },
                        ],
                        None,
                        Some(no_proxy_resolver),
                        znet_client_capabilities::network::TargetAddressPolicy::Any,
                        None,
                        Duration::from_secs(10),
                    ),
                )
                .expect("no_proxy_available must NOT abort the whole batch");
            assert_eq!(outcome.artifacts.len(), 1);
            assert_eq!(outcome.artifacts[0].tag, "second-ok");
            assert_eq!(outcome.failures.len(), 1);
            assert_eq!(outcome.failures[0].tag, "first-no-proxy");
            server.join().unwrap();

            // Contrast: `managed_proxy_lost` MUST still abort immediately with 0 dials to sibling.
            let untouched = TcpListener::bind("127.0.0.1:0").unwrap();
            untouched.set_nonblocking(true).unwrap();
            let untouched_url = format!("http://{}/never.yaml", untouched.local_addr().unwrap());
            let lost_resolver: crate::services::subscription::RouteResolver = Arc::new(|_| {
                Err(AppError {
                    code: "managed_proxy_lost",
                    message: "managed proxy lost".into(),
                    details: None,
                })
            });
            let err = rt
                .block_on(
                    sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
                        &state,
                        "sub-lost-abort",
                        "Sub Lost Abort",
                        vec![
                            ManagedRuleSetSource {
                                tag: "lost-1".into(),
                                url: "http://127.0.0.1:9/a.yaml".into(),
                                format: "clash-classical-yaml".into(),
                                update_interval_secs: None,
                                user_agent: None,
                            },
                            ManagedRuleSetSource {
                                tag: "lost-2".into(),
                                url: untouched_url,
                                format: "clash-classical-yaml".into(),
                                update_interval_secs: None,
                                user_agent: None,
                            },
                        ],
                        None,
                        Some(lost_resolver),
                        znet_client_capabilities::network::TargetAddressPolicy::Any,
                        None,
                        Duration::from_secs(10),
                    ),
                )
                .unwrap_err();
            assert_eq!(err.code, "managed_proxy_lost");
            assert!(matches!(
                untouched.accept(),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
            ));
        });
    }

    #[test]
    fn forty_three_rule_sources_with_five_blackhole_and_two_404_complete_within_budget_and_isolate_failures() {
        let _serial = TEST_RULE_SYNC_BLACKHOLE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        let dir = tempfile::tempdir().unwrap();
        crate::services::with_test_data_dir(dir.path(), || {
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
                                let body = b"payload:\n  - DOMAIN-SUFFIX,ok.example\n";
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

            let mut sources = Vec::with_capacity(43);
            for i in 0..36 {
                sources.push(ManagedRuleSetSource {
                    tag: format!("ok_{i}"),
                    url: format!("http://{addr}/ok-{i}.yaml"),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                });
            }
            for i in 0..2 {
                sources.push(ManagedRuleSetSource {
                    tag: format!("missing_{i}"),
                    url: format!("http://{addr}/missing-{i}.yaml"),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                });
            }
            for i in 0..5 {
                sources.push(ManagedRuleSetSource {
                    tag: format!("blackhole_{i}"),
                    url: format!("http://{addr}/blackhole-{i}.yaml"),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                });
            }

            let state = AppState::new(AppConfig::default());
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();

            let budget = Duration::from_secs(2);
            let started = std::time::Instant::now();
            let outcome = rt
                .block_on(
                    sync_managed_subscription_sources_authorized_with_route_and_policy_and_progress_and_budget(
                        &state,
                        "sub-43",
                        "Sub 43",
                        sources,
                        None,
                        None,
                        znet_client_capabilities::network::TargetAddressPolicy::Any,
                        None,
                        budget,
                    ),
                )
                .expect("43-source sync with 5 blackhole + 2 404 must not fail the batch");
            let elapsed = started.elapsed();

            stop_server.store(true, Ordering::Relaxed);
            let _ = server_handle.join();

            assert!(
                elapsed <= Duration::from_secs(4),
                "43-source sync must respect total budget (2s), took {elapsed:?}"
            );
            assert_eq!(outcome.artifacts.len(), 36, "all 36 healthy sources must compile");
            assert_eq!(outcome.failures.len(), 7, "5 blackhole + 2 404 must be isolated");
            let stored = lock(state.rule_sets(), "rule_set").unwrap();
            let retryable_failures = stored
                .iter()
                .filter(|item| {
                    item.managed_by_subscription_id.as_deref() == Some("sub-43")
                        && item.last_error.is_some()
                })
                .count();
            assert_eq!(
                retryable_failures, 7,
                "all 7 failed rule sources must remain persisted with last_error for retry"
            );
        });
    }
}

#[cfg(test)]
#[path = "rule_set_capability_tests.rs"]
mod capability_tests;
