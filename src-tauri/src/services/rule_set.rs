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

/// Synchronize the rule providers owned by one proxy subscription and return
/// the verified ZRS files that must be wired into `route.rule_sets`.
///
/// The provider files are prepared first and the domain store is replaced only
/// after every provider succeeds. Published ZRS generations are immutable, so
/// an interrupted batch can leave an unreferenced generation on disk without
/// invalidating the last known-good configuration.
pub(crate) async fn sync_managed_subscription_sources(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    sync_managed_subscription_sources_with_route(
        state,
        subscription_id,
        subscription_name,
        sources,
        None,
    )
    .await
}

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
        znet_client_capabilities::network::TargetAddressPolicy::PublicOnly,
    )
    .await
}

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

// Bound both in-flight requests and completed response bodies across subscription passes.
const RULE_FETCH_WIDTH: usize = 4;
static RULE_FETCH_SLOTS: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(RULE_FETCH_WIDTH);

fn independent_prefix(sources: &[ManagedRuleSetSource]) -> usize {
    let mut tags = std::collections::HashSet::new();
    let mut urls = std::collections::HashSet::new();
    for (index, source) in sources.iter().take(RULE_FETCH_WIDTH).enumerate() {
        let Ok(mut url) = reqwest::Url::parse(source.url.trim()) else {
            return index.max(1);
        };
        url.set_fragment(None);
        if !tags.insert(&source.tag) || !urls.insert(url) {
            return index;
        }
    }
    sources.len().min(RULE_FETCH_WIDTH)
}

pub(crate) async fn sync_managed_subscription_sources_authorized(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    authorize: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    sync_managed_subscription_sources_authorized_with_route(
        state,
        subscription_id,
        subscription_name,
        sources,
        authorize,
        None,
    )
    .await
}

pub(crate) async fn sync_managed_subscription_sources_authorized_with_route(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    authorize: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    route_resolver: Option<crate::services::subscription::RouteResolver>,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    sync_managed_subscription_sources_authorized_with_route_and_policy(
        state,
        subscription_id,
        subscription_name,
        sources,
        authorize,
        route_resolver,
        znet_client_capabilities::network::TargetAddressPolicy::PublicOnly,
    )
    .await
}

pub(crate) async fn sync_managed_subscription_sources_authorized_with_route_and_policy(
    state: &AppState,
    subscription_id: &str,
    subscription_name: &str,
    sources: Vec<ManagedRuleSetSource>,
    authorize: Option<&(dyn Fn() -> AppResult<()> + Send + Sync)>,
    route_resolver: Option<crate::services::subscription::RouteResolver>,
    target_policy: znet_client_capabilities::network::TargetAddressPolicy,
) -> AppResult<ManagedRuleSetSyncOutcome> {
    let check = || authorize.map_or(Ok(()), |authorize| authorize());
    check()?;
    let id_prefix = managed_rule_set_id_prefix(subscription_id);
    let current = lock(state.rule_sets(), "rule_set")?.clone();
    let previous_sources = owned_subscription_sources(&current, subscription_id)?;
    let now = now_unix_ms();
    let mut prepared = Vec::with_capacity(sources.len());
    let mut artifacts = Vec::with_capacity(sources.len());
    let mut failures = Vec::new();

    let batch =
        std::sync::Arc::new(znet_client_capabilities::network::ConditionalGetBatch::default());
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
        // External authorizers and explicit route-policy syncs run sequentially so a
        // route-policy error aborts immediately and no later source can dial.
        let width = if authorize.is_some() || route_resolver.is_some() {
            1
        } else {
            independent_prefix(remaining)
        };
        let (group, tail) = remaining.split_at(width);
        remaining = tail;
        let mut slots = RULE_FETCH_SLOTS
            .acquire_many(width as u32)
            .await
            .map_err(|_| AppError::internal("rule download slots closed"))?;
        // A dropped collector closes the sender side before queued workers start.
        let (window, _) = tokio::sync::watch::channel(());
        let mut downloads = Vec::with_capacity(width);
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
            let (source, job) = match normalize_managed_source(raw.clone()) {
                Err(error) => (raw, Err(error)),
                Ok(source) => {
                    let prior = previous
                        .filter(|item| {
                            item.source.as_ref().is_some_and(|old| {
                                old.url == source.url && old.format == source.format
                            })
                        })
                        .map(|item| item.source_state.clone());
                    let slot = slots.split(1).expect("one reserved slot per source");
                    let manager = state.capabilities().clone();
                    let batch = batch.clone();
                    let request = source.clone();
                    let worker_route_resolver = route_resolver.clone();
                    let cancelled = window.subscribe();
                    let job = tauri::async_runtime::spawn_blocking(move || {
                        let result = if cancelled.has_changed().is_err() {
                            Err(RuleFetchFailure::Source(AppError::internal(
                                "rule fetch cancelled",
                            )))
                        } else {
                            fetch_source_blocking_with_resolver_classified(
                                manager,
                                &request,
                                prior.as_ref(),
                                Some(&batch),
                                worker_route_resolver.as_ref(),
                                target_policy,
                            )
                        };
                        (result, slot)
                    });
                    (source, Ok(job))
                }
            };
            downloads.push((managed, id, previous, source, job));
        }
        // Only the collector stages artifacts or changes state, always in input order.
        for (managed, id, previous, source, job) in downloads {
            let fetched = match job {
                Ok(job) => job.await.map_err(|error| {
                    RuleFetchFailure::Source(AppError::internal(format!(
                        "rule download worker failed: {error}"
                    )))
                }),
                Err(error) => Err(RuleFetchFailure::Source(error)),
            };
            let (response, _slot) = match fetched {
                Ok((result, slot)) => (result, Some(slot)),
                Err(error) => (Err(error), None),
            };
            let response = match response {
                Ok(outcome) => Ok(outcome),
                Err(RuleFetchFailure::RoutePolicy(error)) => {
                    route_policy_cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
                    return Err(error);
                }
                Err(RuleFetchFailure::Source(error)) => Err(error),
            };
            let result = (|| {
                let values = match response? {
                    FetchOutcome::Modified(resource) => {
                        check()?;
                        let display_name = format!("{subscription_name} / {}", managed.tag);
                        let artifact = if source.format == "zrs" {
                            let metadata = verify(&resource.bytes, VerifyMode::FullChecksum)
                                .map_err(|error| {
                                    AppError::invalid_argument(format!(
                                        "downloaded ZRS for '{}' is invalid: {error}",
                                        managed.tag
                                    ))
                                })?;
                            publish_zrs_in(
                                state.capabilities(),
                                &data_dir()?,
                                &id,
                                &resource.bytes,
                                metadata,
                            )?
                        } else {
                            let semantic_ir = convert_managed_rule_source(
                                resource_text(&resource)?,
                                &source.format,
                                &display_name,
                            )?;
                            build_zrs_artifact(state.capabilities(), &id, &semantic_ir)?
                        };
                        (artifact, resource.state, Some(now), now)
                    }
                    FetchOutcome::NotModified(source_state) => {
                        let previous = previous.ok_or_else(|| {
                            AppError::internal(
                            "managed rule source returned not-modified without a stored profile",
                        )
                        })?;
                        let artifact = previous.artifact.clone().ok_or_else(|| {
                            AppError::invalid_argument(format!(
                                "managed rule source '{}' has no verified ZRS artifact",
                                managed.tag
                            ))
                        })?;
                        (
                            artifact,
                            source_state,
                            previous.last_sync_at_unix_ms,
                            previous.updated_at_unix_ms,
                        )
                    }
                };
                Ok::<_, AppError>(values)
            })();

            let (artifact, source_state, last_sync_at_unix_ms, updated_at_unix_ms) = match result {
                Ok(values) => values,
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

/// A plugin rollback retains the original authority too: revocation/uninstall
/// must not resurrect an old rule catalog while cleanup waits for a file lock.
pub(crate) fn restore_subscription_sources_authorized(
    state: &AppState,
    subscription_id: &str,
    previous: Vec<RuleSetProfile>,
    authorize: &dyn Fn() -> AppResult<()>,
) -> AppResult<()> {
    let mut rules = lock(state.rule_sets(), "rule_set")?;
    if subscription_sources_match(
        &owned_subscription_sources(&rules, subscription_id)?,
        &previous,
    )? {
        return Ok(());
    }
    let next = replace_subscription_sources(&rules, subscription_id, previous)?;
    authorize()?;
    domain_store::save_rule_sets_authorized(&next, authorize)?;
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

pub(crate) fn remove_managed_subscription_rule_sets_authorized(
    state: &AppState,
    subscription_id: &str,
    authorize: &dyn Fn() -> AppResult<()>,
) -> AppResult<usize> {
    let mut items = lock(state.rule_sets(), "rule_set")?;
    // Exact namespace and ownership must both match; a colliding tag/prefix
    // never authorizes deleting an ordinary or foreign resource.
    owned_subscription_sources(&items, subscription_id)?;
    let mut next = items.clone();
    let before = next.len();
    next.retain(|item| item.managed_by_subscription_id.as_deref() != Some(subscription_id));
    let removed = before.saturating_sub(next.len());
    if removed == 0 {
        return Ok(0);
    }
    // Immutable ZRS generations are retained until a later garbage-collection
    // pass because a running kernel may still have one memory-mapped.
    authorize()?;
    domain_store::save_rule_sets_authorized(&next, authorize)?;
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
) -> Result<FetchOutcome, RuleFetchFailure> {
    let url = source.url.clone();
    let user_agent = source
        .user_agent
        .clone()
        .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string());
    let previous = previous.cloned().unwrap_or_default();
    use znet_client_capabilities::{network, subscription::web_read};
    let failure =
        |error| RuleFetchFailure::Source(AppError::internal(format!("规则来源读取失败：{error}")));
    let lease = web_read(&manager, "builtin.rules", MAX_INPUT_BYTES).map_err(failure)?;
    let validators = network::Validators {
        etag: previous.etag.clone(),
        last_modified: previous.last_modified.clone(),
    };
    let response = if let Some(resolver) = route_resolver {
        match network::get_conditional_in_batch_with_route_resolver_and_policy(
            &lease,
            &url,
            &user_agent,
            MAX_INPUT_BYTES,
            &["etag", "last-modified"],
            &validators,
            target_policy,
            batch,
            |hop_url| resolver(hop_url),
        ) {
            Ok(resource) => resource.take(&lease).map_err(failure)?,
            Err(network::RouteResolveError::Route(route_error)) => {
                return Err(RuleFetchFailure::RoutePolicy(route_error));
            }
            Err(network::RouteResolveError::Capability(cap_error)) => {
                return Err(failure(cap_error));
            }
        }
    } else {
        network::get_conditional_in_batch_with_policy(
            &lease,
            &url,
            &user_agent,
            MAX_INPUT_BYTES,
            &["etag", "last-modified"],
            &validators,
            target_policy,
            batch,
        )
        .and_then(|resource| resource.take(&lease))
        .map_err(failure)?
    };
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

pub(crate) fn convert_managed_clash_source(content: &str, display_name: &str) -> AppResult<Value> {
    convert_clash_with_policy(content, display_name, true)
}

fn extract_yaml_payload_strings(content: &str, kind: &str) -> AppResult<Vec<String>> {
    let yaml: Value = serde_yaml::from_str(content)
        .map_err(|error| AppError::invalid_argument(format!("Clash {kind} YAML is invalid: {error}")))?;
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
    let entries: Vec<String> = content
        .lines()
        .map(strip_rule_line_comment_and_quotes)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    convert_clash_classical_entries(&entries, display_name, skip_process_rules)
}

fn convert_clash_classical_entries(
    entries: &[String],
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<Value> {
    let mut rules = Vec::with_capacity(entries.len());
    let mut skipped_process_rules = 0usize;
    for raw in entries {
        let mut parts = raw.split(',').map(str::trim);
        let source_type = parts.next().unwrap_or("").to_ascii_uppercase();
        let value = parts
            .next()
            .ok_or_else(|| AppError::invalid_argument(format!("Clash rule has no value: {raw}")))?;
        let rule_type = match source_type.as_str() {
            "DOMAIN" => "domain_exact",
            "DOMAIN-SUFFIX" => "domain_suffix",
            "DOMAIN-KEYWORD" => "domain_keyword",
            "IP-CIDR" => "ipv4_cidr",
            "IP-CIDR6" => "ipv6_cidr",
            "PROCESS-NAME" if skip_process_rules => {
                skipped_process_rules += 1;
                continue;
            }
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "unsupported Clash rule type '{source_type}'; conversion is strict"
                )))
            }
        };
        rules.push(json!({ "type": rule_type, "value": value }));
    }
    if skipped_process_rules > 0 {
        crate::services::file_logger::emit(
            "warn",
            "subscription",
            "subscription.rule_provider.unsupported_rules_skipped",
            Some(json!({
                "ruleSet": display_name,
                "ruleType": "PROCESS-NAME",
                "skipped": skipped_process_rules,
                "reason": "Zero Rule IR v1 has no process matcher"
            })),
        );
    }
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
}

fn convert_clash_domain_yaml(content: &str, display_name: &str) -> AppResult<Value> {
    let entries = extract_yaml_payload_strings(content, "domain rule")?;
    convert_clash_domain_entries(entries.iter().map(String::as_str), "clash-domain-yaml", display_name)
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
    convert_clash_ipcidr_entries(entries.iter().map(String::as_str), "clash-ipcidr-yaml", display_name)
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
    let entries = extract_yaml_payload_strings(content, "rule")?;
    convert_clash_classical_entries(&entries, display_name, skip_process_rules)
}

fn build_zrs_artifact(
    manager: &znet_client_core::capability::Manager,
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
    publish_zrs_in(manager, &data_dir()?, id, &bytes, metadata)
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
        assert_eq!(independent_prefix(&sources), 4);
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
        assert!(verify(&zrs_bytes, VerifyMode::FullChecksum).unwrap().entry_count() >= 3);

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
        let target_url = format!("http://{}/rules.yaml", target_listener.local_addr().unwrap());
        let target_server = std::thread::spawn(move || {
            let (mut stream, _) = target_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n");
        });

        let origin_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_url = format!("http://{}/rules.yaml", origin_listener.local_addr().unwrap());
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
}

#[cfg(test)]
#[path = "rule_set_capability_tests.rs"]
mod capability_tests;
