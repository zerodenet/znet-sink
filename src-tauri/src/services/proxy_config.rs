//! Unified `ProxyConfig` lifecycle, subscription sync, scheduler, and
//! plugin-managed configuration service.
//!
//! Replaces the legacy split across `proxy_config.rs`, `proxy_config_wrapper.rs`,
//! `subscription.rs`, `subscription_wrapper.rs`, `configuration_catalog.rs`,
//! `ordinary_subscription_recovery.rs`, `subscription_reconciliation.rs`,
//! `profile_removal.rs`, and `policy_selection.rs`.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use znet_client_capabilities::network::Validators;

use crate::configuration::compose;
use crate::configuration::runtime_apply::{self, ApplyOutcome, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::ProfileOperationReceipt as Receipt;
use crate::models::proxy_config::{
    AddSubscriptionInput, CreateProxyConfigInput, ImportProxyConfigInput, ManagedConfigApplyInput,
    ManagedConfigMetadataUpdate, ManagedConfigSyncComplete, ManagedSource, ProxyConfig,
    RemoveProxyConfigInput, RemoveProxyConfigOutcome, SubscriptionFormat, SubscriptionOptions,
    SyncAllOutcome, SyncFailureItem, SyncProxyConfigOutcome, UpdateProxyConfigInput,
};
use crate::models::proxy_config::{BuiltinAgent, MainDownload, RoutingState};
use crate::models::proxy_config::{
    MainFailure, ProfileOperationGuard, SubscriptionDiagnostic, SubscriptionFailureReason as Reason,
};
use crate::models::rule_set::RuleSetUpdateSummary;
use crate::services::app_database::SchedulerRetryState;
use crate::services::common::now_unix_ms;
use crate::services::{core_process, rule_artifact, subscription_parser};
use crate::state::app_state::AppState;

mod inventory;
mod negotiation;
pub(crate) use inventory::ProviderResumes;
mod subscription_body;
#[cfg(test)]
mod subscription_http_tests;
pub(crate) mod subscription_options;

pub(crate) type RouteResolver = std::sync::Arc<
    dyn Fn(&str) -> AppResult<znet_client_capabilities::network::HopRoute<AppError>> + Send + Sync,
>;

fn subscription_route(state: &AppState, use_proxy: Option<bool>) -> AppResult<RouteResolver> {
    use znet_client_capabilities::network::{HopRoute, Route};
    if use_proxy != Some(true) {
        let route = if use_proxy == Some(false) || cfg!(target_os = "android") {
            Route::Direct
        } else {
            Route::System
        };
        return Ok(std::sync::Arc::new(move |_| {
            Ok(HopRoute::Static(route.clone()))
        }));
    }
    managed_http_route(state)
}

/// Pin requests to the live listener and reject a change of owner during transfer.
pub(crate) fn managed_http_route(state: &AppState) -> AppResult<RouteResolver> {
    use crate::runtime_host::LocalHttpProxyEndpoint;
    use znet_client_capabilities::network::{DialAcquire, DialLease, DialVerify, HopRoute};
    #[cfg(target_os = "android")]
    let owned = crate::mobile_host::android_vpn::owned_managed_http_proxy;
    #[cfg(not(target_os = "android"))]
    let owned = {
        let state = state.clone();
        move || state.runtime_host().owned_http_proxy()
    };
    let unavailable = || AppError {
        code: "managed_proxy_lost",
        message: "未确认可用的受管 HTTP 代理；没有改为直连下载".into(),
        details: None,
    };
    let expected = owned().ok_or_else(unavailable)?;
    let LocalHttpProxyEndpoint::Http { host, port } = expected.endpoint.clone() else {
        return Err(unavailable());
    };
    let for_dial = expected.clone();
    let state = state.clone();
    let acquire_dial_lease: DialAcquire<AppError> = std::sync::Arc::new(move || {
        #[cfg(target_os = "android")]
        let guard = crate::mobile_host::android_vpn::begin_managed_proxy_dial(&for_dial);
        #[cfg(not(target_os = "android"))]
        let guard = state.runtime_host().begin_managed_proxy_dial(&for_dial);
        let _ = &state;
        Ok(Box::new(guard.ok_or_else(unavailable)?) as DialLease)
    });
    let verify_after_transfer: DialVerify<AppError> = std::sync::Arc::new(move || {
        if owned().as_ref() == Some(&expected) {
            Ok(())
        } else {
            Err(unavailable())
        }
    });
    Ok(std::sync::Arc::new(move |_| {
        Ok(HopRoute::GuardedProxy {
            host: host.clone(),
            port,
            acquire_dial_lease: acquire_dial_lease.clone(),
            verify_after_transfer: verify_after_transfer.clone(),
        })
    }))
}

const MAX_SUBSCRIPTION_BYTES: usize = 8 * 1024 * 1024;
const MAIN_HEADERS: &[&str] = &[
    "etag",
    "last-modified",
    "subscription-userinfo",
    "content-encoding",
];
const MAX_MANAGED_BYTES: usize = 5 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));
// RFC 9110 §10.1.5: one product and one compatibility comment, not
// multiple headers or a declaration of the response format.
const COMBO_USER_AGENT: &str = concat!(
    "ZNet-Sink/",
    env!("CARGO_PKG_VERSION"),
    " (Android; Clash.Meta; mihomo; sing-box)"
);
const AUTO_SYNC_WARMUP_SECS: u64 = 15;
const AUTO_SYNC_TICK_SECS: u64 = 60;
const AUTO_SYNC_MAX_RETRIES: u32 = 3;

/// Deterministic `ProxyConfig.id` for a plugin-managed configuration.
pub fn managed_config_id(
    plugin_id: &str,
    provider_id: &str,
    remote_subscription_id: &str,
) -> String {
    let digest =
        Sha256::digest(format!("{plugin_id}\0{provider_id}\0{remote_subscription_id}").as_bytes());
    let suffix: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("managed-{suffix}")
}

/// Redact raw `content` for sealed plugin-managed configurations before returning
/// to UI callers. Internal runtime composition reads unredacted state directly.
pub fn redact_for_ui(mut config: ProxyConfig) -> ProxyConfig {
    if config
        .subscription
        .as_ref()
        .is_some_and(|s| s.routing_state.is_some())
    {
        if let Some(object) = config.content.as_mut().and_then(Value::as_object_mut) {
            object.remove("_blocked_source");
        }
    }
    if config.is_sealed() {
        config.content = None;
    }
    if let Some(sub) = config.subscription.as_mut() {
        sub.has_decrypt_secret |= sub.decrypt_secret.take().is_some();
        if unclassified_history(sub) {
            sub.last_error_reason = Some(Reason::Unknown);
        }
    }
    safe_history(&mut config);
    config
}

/// One projection for DNS, profile commands and direct service callers. Only
/// exact host constants survive; never infer a diagnostic from a substring.
pub(crate) fn safe_history(config: &mut ProxyConfig) {
    if let Some(sub) = &mut config.subscription {
        sub.restrict_diagnostic_context();
        sub.last_error = sub
            .last_error
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|text| {
                let reason = sub.last_error_reason.unwrap_or(Reason::Unknown);
                let safe = safe_sync_diagnostic(reason, text);
                if reason != Reason::Unknown && text == safe {
                    safe.into()
                } else {
                    "上次订阅更新未完成".into()
                }
            });
    }
    for rule in &mut config.rule_sets {
        if rule.last_error.is_some() {
            rule.last_error = Some("规则集更新失败".into());
        }
    }
}

// ── Read Operations (Lock-free w.r.t. kernel IPC & network downloads) ──

pub fn list(state: &AppState) -> AppResult<Vec<ProxyConfig>> {
    Ok(state
        .get_proxy_configs()?
        .into_iter()
        .map(redact_for_ui)
        .collect())
}

pub fn get(state: &AppState, id: &str) -> AppResult<ProxyConfig> {
    let config = state
        .get_proxy_config(id)?
        .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?;
    Ok(redact_for_ui(config))
}

// ── Create / Import / Update Ordinary Configs ──

fn after_save(mut error: AppError, id: &str, stage: &'static str) -> AppError {
    let mut details = match error.details.take() {
        Some(Value::Object(fields)) => fields,
        Some(value) => serde_json::Map::from_iter([("originalDetails".into(), value)]),
        None => serde_json::Map::new(),
    };
    details.insert("savedConfigId".into(), id.into());
    details.insert("savedConfigStage".into(), stage.into());
    error.details = Some(Value::Object(details));
    error
}

fn persist_new(state: &AppState, config: &mut ProxyConfig) -> AppResult<()> {
    state.db().upsert_proxy_config(config, None, false)?;
    state
        .sync_memory_from_db()
        .map_err(|e| after_save(e, &config.id, "memory"))
}

pub async fn create(
    state: &AppState,
    input: CreateProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    create_guarded(state, input, state.get_app_config()?.selection_generation).await
}

pub(crate) async fn create_guarded(
    state: &AppState,
    input: CreateProxyConfigInput,
    generation: u64,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let name = validate_name(&input.name)?;
    validate_json_content(&input.content)?;

    let now = now_unix_ms();
    let position = next_position(state)?;
    let capabilities = subscription_parser::inspect_capabilities(Some(&input.content));
    let mut config = ProxyConfig {
        id: new_config_id(),
        name,
        position,
        content: Some(input.content),
        preserve_rules: input.preserve_rules,
        subscription: None,
        selections: BTreeMap::new(),
        rule_sets: Vec::new(),
        endpoint_preferences: BTreeMap::new(),
        dns_preference: input.dns_preference.unwrap_or_default(),
        managed_source: None,
        revision: 1,
        created_at_unix_ms: now,
        updated_at_unix_ms: now,
        capabilities,
    };

    let _guard = if input.activate {
        Some(state.runtime_apply_lock().lock().await)
    } else {
        None
    };
    let app = state.get_app_config()?;
    if input.activate {
        runtime_apply::admitted_runtime(state)?;
        if generation != app.selection_generation {
            return Err(AppError::conflict(
                "proxy_config",
                "selection",
                "活动配置已变化",
            ));
        }
    }
    let bundle = compose::build_runtime_config(&app, &config, state.db().data_dir(), None)?;
    compose::validate_kernel_candidate(&bundle)?;
    persist_new(state, &mut config)?;

    let apply_outcome = if input.activate {
        let guard = ProfileOperationGuard {
            expected_url: None,
            expected_revision: config.revision,
            expected_selection_generation: Some(generation),
            expected_active_id: app.active_proxy_config_id,
            recover_empty: false,
        };
        Some(
            select_locked(state, &config.id, Some(&guard), None)
                .await
                .map_err(|e| after_save(e, &config.id, "activate"))?,
        )
    } else {
        None
    };
    Ok((redact_for_ui(config), apply_outcome))
}

pub async fn import(
    state: &AppState,
    input: ImportProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    import_guarded(state, input, state.get_app_config()?.selection_generation).await
}

pub(crate) async fn import_guarded(
    state: &AppState,
    input: ImportProxyConfigInput,
    generation: u64,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let content = crate::configuration::material::import_with_options(
        state.capabilities(),
        input.content,
        input.path,
        input.preserve_rules,
    )?;
    create_guarded(
        state,
        CreateProxyConfigInput {
            name: input.name,
            content,
            preserve_rules: Some(input.preserve_rules),
            dns_preference: input.dns_preference,
            activate: input.activate,
        },
        generation,
    )
    .await
}

pub async fn update(
    state: &AppState,
    input: UpdateProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let _operation = state.runtime_apply_lock().lock().await;
    runtime_apply::require_no_pending_activation(&state.get_app_config()?)?;
    let mut config = state
        .get_proxy_config(&input.id)?
        .ok_or_else(|| AppError::not_found("proxy_config", input.id.clone()))?;

    if config.is_managed() {
        return Err(AppError::invalid_argument(
            "plugin-managed proxy configurations cannot be modified directly",
        ));
    }
    require_refresh_admitted(&config)?;
    if config.subscription.is_some() && input.expected_revision.is_none() {
        return Err(AppError::conflict(
            "proxy_config",
            &config.id,
            "请先核对订阅修订",
        ));
    }

    if let Some(name) = input.name {
        config.name = validate_name(&name)?;
    }
    let old_dns = config
        .content
        .as_ref()
        .and_then(|v| v.pointer("/runtime/dns"))
        .cloned();
    let mut content_changed = false;
    let mut invalidate_subscription = false;
    if let Some(value) = input.preserve_rules {
        invalidate_subscription = config.preserve_rules.unwrap_or(true) != value;
        content_changed |= invalidate_subscription;
        config.preserve_rules = Some(value);
    }
    if let Some(value) = input.dns_preference {
        content_changed |= config.dns_preference != value;
        config.dns_preference = value;
    }
    if let Some(content) = input.content {
        validate_json_content(&content)?;
        invalidate_subscription |=
            config.content.as_ref().and_then(|v| v.get("route")) != content.get("route");
        config.capabilities = subscription_parser::inspect_capabilities(Some(&content));
        config.content = Some(content);
        content_changed = true;
    }
    if let Some(patch) = input.subscription {
        let sub = config.subscription.as_mut().ok_or_else(|| {
            AppError::invalid_argument("cannot update subscription options on an ordinary config")
        })?;
        let before = sub.clone();
        if let Some(url) = patch.url {
            sub.url = validate_http_url(&url)?;
        }
        if let Some(enabled) = patch.enabled {
            sub.enabled = enabled;
        }
        if let Some(interval) = patch.update_interval_secs {
            validate_interval(interval)?;
            sub.update_interval_secs = interval;
        }
        if let Some(format) = patch.format {
            sub.format = SubscriptionFormat::parse(Some(&format));
        }
        if let Some(ua) = patch.user_agent {
            sub.user_agent = normalize_optional_string(ua);
        }
        if let Some(value) = patch.use_proxy {
            sub.use_proxy = Some(value);
        }
        if let Some(value) = patch.website_url {
            sub.website_url = subscription_options::validate_website_url(&value)?;
        }
        if let Some(value) = patch.probe_after_update {
            sub.probe_after_update = Some(value);
        }
        if let Some(value) = patch.send_device_id {
            sub.send_device_id = Some(value);
        }
        if let Some(value) = patch.fetch_site_icon {
            sub.fetch_site_icon = Some(value);
            if !value {
                sub.site_icon_data_url = None;
            }
        }
        if patch.clear_decrypt_secret == Some(true) {
            sub.decrypt_secret = None;
        } else if let Some(secret) = patch.decrypt_secret {
            sub.decrypt_secret = validate_secret(Some(secret))?;
        }
        sub.has_decrypt_secret = sub.decrypt_secret.is_some();
        invalidate_subscription |= before.url != sub.url
            || before.format != sub.format
            || before.user_agent != sub.user_agent
            || before.decrypt_secret != sub.decrypt_secret
            || before.send_device_id != sub.send_device_id
            || before.use_proxy != sub.use_proxy
            || content_changed;
    }
    if invalidate_subscription {
        if let Some(sub) = config.subscription.as_mut() {
            sub.etag = None;
            sub.last_modified = None;
            if sub.routing_state.is_some() {
                sub.routing_state = Some(RoutingState::Blocked);
            }
            sub.content_sha256 = None;
            sub.clash_rules_verified = false;
            sub.last_error = None;
            sub.last_error_reason = None;
            sub.last_error_detail = None;
            sub.last_main_download = None;
            sub.last_parsed_source = None;
        }
    }

    if content_changed && config.content.is_some() {
        let app = state.get_app_config()?;
        let candidate = compose::build_runtime_config(&app, &config, state.db().data_dir(), None)?;
        let new_dns = config
            .content
            .as_ref()
            .and_then(|v| v.pointer("/runtime/dns"));
        if old_dns.as_ref() != new_dns || input.dns_preference.is_some() {
            if let Some(dns) = new_dns.filter(|dns| !dns.is_null()) {
                crate::configuration::dns::validate_kernel_dns_shape(dns)?;
            }
        }
        compose::validate_kernel_candidate(&candidate)?;
    }
    config.updated_at_unix_ms = now_unix_ms();

    state
        .db()
        .upsert_proxy_config(&mut config, input.expected_revision, false)?;
    state.sync_memory_from_db()?;

    let is_active =
        state.get_app_config()?.active_proxy_config_id.as_deref() == Some(config.id.as_str());
    let apply_outcome = if is_active && content_changed {
        Some(runtime_apply::apply_active_locked(state, ApplyTrigger::ConfigEdited).await?)
    } else {
        None
    };

    Ok((redact_for_ui(config), apply_outcome))
}

// ── Unified Subscription Operations (Attribute on ProxyConfig) ──

/// Observational phases only. The operation return value is the sole outcome.
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub(crate) enum SubscriptionSyncStage {
    FetchingConfig,
    ParsingConfig,
    LoadingRules { completed: usize, total: usize },
    SavingConfig,
    ApplyingConfig,
}

pub(crate) type SubscriptionSyncObserver<'a> =
    Option<&'a (dyn Fn(&str, SubscriptionSyncStage) + Sync)>;

fn notify_sync(observer: SubscriptionSyncObserver<'_>, id: &str, stage: SubscriptionSyncStage) {
    if let Some(observer) = observer {
        observer(id, stage);
    }
}

/// Add a subscription by creating a `ProxyConfig` carrying `SubscriptionOptions`,
/// then immediately attempting its initial download, parse, rule-set fetch, and
/// validation.
///
/// If the initial download or validation fails, the `ProxyConfig` is retained
/// with `content: None` and `last_error` populated so the user can retry or
/// delete it without introducing any separate subscription entity.
pub(crate) async fn add_subscription(
    state: &AppState,
    input: AddSubscriptionInput,
    observer: SubscriptionSyncObserver<'_>,
) -> AppResult<SyncProxyConfigOutcome> {
    let name = validate_name(&input.name)?;
    let url = validate_http_url(&input.url)?;
    validate_interval(input.update_interval_secs)?;
    let decrypt_secret = validate_secret(input.decrypt_secret)?;
    let website_url = input
        .website_url
        .as_deref()
        .map(subscription_options::validate_website_url)
        .transpose()?
        .flatten();

    let now = now_unix_ms();
    let position = next_position(state)?;
    let config = ProxyConfig {
        id: new_config_id(),
        name,
        position,
        content: None,
        preserve_rules: input.preserve_rules,
        subscription: Some(SubscriptionOptions {
            pending_apply: None,
            routing_state: None,
            node_warning: None,
            last_error_reason: None,
            last_error_detail: None,
            url,
            enabled: input.enabled,
            update_interval_secs: input.update_interval_secs,
            format: SubscriptionFormat::parse(input.format.as_deref()),
            user_agent: normalize_optional_string(input.user_agent),
            use_proxy: input.use_proxy,
            website_url,
            probe_after_update: input.probe_after_update,
            send_device_id: input.send_device_id,
            fetch_site_icon: input.fetch_site_icon,
            site_icon_data_url: None,
            last_resolved_user_agent: None,
            last_main_download: None,
            last_parsed_source: None,
            has_decrypt_secret: decrypt_secret.is_some(),
            decrypt_secret,
            etag: None,
            last_modified: None,
            content_sha256: None,
            clash_rules_verified: false,
            last_updated_at_unix_ms: None,
            last_checked_at_unix_ms: None,
            last_error: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
            used_bytes: None,
            total_bytes: None,
            expire_at_unix_ms: None,
        }),
        selections: BTreeMap::new(),
        rule_sets: Vec::new(),
        endpoint_preferences: BTreeMap::new(),
        dns_preference: input.dns_preference.unwrap_or_default(),
        managed_source: None,
        revision: 1,
        created_at_unix_ms: now,
        updated_at_unix_ms: now,
        capabilities: Default::default(),
    };

    let initial_app = {
        let _guard = state.runtime_apply_lock().lock().await;
        runtime_apply::require_no_pending_activation(&state.get_app_config()?)?;
        state.db().insert_subscription(&config)?;
        state
            .sync_memory_from_db()
            .map_err(|e| after_save(e, &config.id, "memory"))?;
        state
            .get_app_config()
            .map_err(|e| after_save(e, &config.id, "memory"))?
    };
    let id = &config.id;
    let mut outcome = sync_subscription_observed(state, id, observer, Some(&config), None)
        .await
        .map_err(|e| after_save(e, id, "sync"))?;
    if input.activate
        && outcome.config.content.is_some()
        && require_routing_ready(&outcome.config).is_ok()
    {
        notify_sync(observer, id, SubscriptionSyncStage::ApplyingConfig);
        let activation = ProfileOperationGuard {
            expected_revision: outcome.config.revision,
            expected_url: config.subscription.as_ref().map(|s| s.url.clone()),
            expected_active_id: initial_app.active_proxy_config_id,
            expected_selection_generation: Some(initial_app.selection_generation),
            recover_empty: false,
        };
        outcome.apply_outcome = Some(
            set_active_guarded(state, Some(id.clone()), Some(&activation))
                .await
                .unwrap_or_else(|error| {
                    ApplyOutcome::from_error(ApplyTrigger::SwitchConfig, Some(id.clone()), &error)
                }),
        );
    }
    Ok(outcome)
}

/// Refresh a subscription-backed `ProxyConfig`.
///
/// - Downloads remote config and associated rule sets WITHOUT holding any
///   global lock.
/// - Even when remote config returns 304 Not Modified, checks and updates
///   associated remote rule sets.
/// - On success, replaces `content` (overwriting local route modifications),
///   preserves `id`, `subscription` configuration, and latest valid `selections`.
/// - On failure, preserves the previous valid `content` and records `last_error`.
/// - If the config was deleted or detached while downloading, discards the
///   downloaded payload cleanly (never resurrects a deleted config).
pub async fn sync_subscription(state: &AppState, id: &str) -> AppResult<SyncProxyConfigOutcome> {
    sync_subscription_observed(state, id, None, None, None).await
}

pub(crate) async fn sync_subscription_observed(
    state: &AppState,
    id: &str,
    observer: SubscriptionSyncObserver<'_>,
    initial: Option<&ProxyConfig>,
    guard: Option<&ProfileOperationGuard>,
) -> AppResult<SyncProxyConfigOutcome> {
    sync_tracked(state, id, observer, initial, guard, None, false).await
}

pub(crate) async fn sync_tracked(
    state: &AppState,
    id: &str,
    observer: SubscriptionSyncObserver<'_>,
    initial: Option<&ProxyConfig>,
    guard: Option<&ProfileOperationGuard>,
    operation: Option<&Receipt>,
    scheduled: bool,
) -> AppResult<SyncProxyConfigOutcome> {
    let token = state.sync_registry().try_begin(id).ok_or_else(|| {
        AppError::conflict(
            "proxy_config",
            id.to_string(),
            "subscription sync is already in progress for this configuration",
        )
    })?;

    let (snapshot, generation) = state
        .db()
        .admitted_profile(id, guard)
        .map_err(admission_error(operation))?;
    if scheduled
        && !is_due(
            &snapshot,
            state.db().load_scheduler_states()?.get(id),
            now_unix_ms(),
        )
    {
        return Err(AppError::conflict("proxy_config", id, "已不满足调度条件"));
    }
    if initial.is_some_and(|saved| !sync_snapshot_current(&snapshot, saved)) {
        return Err(AppError::conflict(
            "proxy_config",
            id,
            "subscription changed before first sync",
        ));
    }
    if snapshot.is_managed() {
        return Err(AppError::invalid_argument(
            "plugin-managed configurations are synchronized by their owning plugin",
        ));
    }
    let sub = snapshot.subscription.clone().ok_or_else(|| {
        AppError::invalid_argument("this proxy configuration does not have a subscription")
    })?;

    // Blocking workers must not keep a cancelled sync alive.
    let token = std::sync::Arc::new(token);
    let fetch_token = std::sync::Arc::downgrade(&token);
    let record_failure = |error, reason, download| {
        sync_failure(
            state,
            &token,
            &snapshot,
            error,
            initial.is_some(),
            guard,
            generation,
            reason,
            download,
        )
    };
    let capabilities = state.capabilities().clone();
    let url = sub.url.clone();
    let route = match subscription_route(state, sub.use_proxy) {
        Ok(value) => value,
        Err(error) => {
            return record_failure(
                main_failure(error, MainFailure::Route),
                Reason::SubscriptionDownload,
                None,
            );
        }
    };
    if inventory::pending(&snapshot)
        && !snapshot.rule_sets.is_empty()
        && snapshot
            .content
            .as_ref()
            .is_some_and(|c| c.get("_blocked_source").is_none())
    {
        return inventory::finish_rules(
            state, &snapshot, generation, &token, route, guard, operation,
        )
        .await;
    }
    let data_dir = state.db().data_dir().to_path_buf();
    let fetch_route = route.clone();
    // Explicit direct/proxy choices are strict. Auto may fall back only to a
    // currently owned, leased HTTP listener after a transport failure.
    let fallback_route = (cfg!(target_os = "android") && sub.use_proxy.is_none())
        .then(|| subscription_route(state, Some(true)).ok())
        .flatten();
    let send_device_id = sub.send_device_id == Some(true);
    let fetch_site_icon = sub.fetch_site_icon == Some(true);
    let website_url = sub.website_url.clone();
    let android = cfg!(target_os = "android");
    let candidates = subscription_user_agents(&sub, android);
    let automatic_agent = sub
        .user_agent
        .as_deref()
        .is_none_or(|ua| ua.trim().is_empty());
    let last_agent = sub.last_resolved_user_agent.clone();
    let preserve_rules = snapshot.preserve_rules != Some(false);
    // A 304 validates source bytes, not the completeness of a past conversion.
    let can_revalidate = snapshot.content.is_some()
        && sub.routing_state.is_none()
        && (!preserve_rules || sub.clash_rules_verified);
    let validator = if can_revalidate {
        Validators {
            etag: sub.etag.clone(),
            last_modified: sub.last_modified.clone(),
        }
    } else {
        Validators::default()
    };

    notify_sync(observer, id, SubscriptionSyncStage::FetchingConfig);
    let mut provider_batch = inventory::Batch::default();
    let mut prepared = None;
    let (fetch_result, download) = if let Some(resume) =
        state.provider_resumes.take(&snapshot, generation)
    {
        provider_batch = resume.batch;
        let route = if resume.via_proxy {
            match subscription_route(state, Some(true)) {
                Ok(route) => route,
                Err(error) => {
                    return record_failure(error, Reason::ProviderDownload, sub.last_main_download)
                }
            }
        } else {
            route.clone()
        };
        (
            Ok((
                resume.response,
                None,
                last_agent.unwrap_or_else(|| DEFAULT_USER_AGENT.into()),
                route,
            )),
            sub.last_main_download,
        )
    } else if negotiation::enabled(&sub, android) {
        let reusable = can_revalidate
            && snapshot
                .content
                .as_ref()
                .is_some_and(|content| subscription_parser::count_proxy_nodes(content) > 0);
        let (selected, detail) = match negotiation::fetch(
            &capabilities,
            &sub,
            candidates,
            fetch_token,
            fetch_route,
            fallback_route,
            validator,
            reusable,
            preserve_rules,
            data_dir,
        )
        .await
        {
            Ok(selected) => selected,
            Err(failure) => return record_failure(failure.error, failure.reason, failure.detail),
        };
        prepared = selected.prepared;
        let (current, selected_generation) = state.db().admitted_profile(id, guard)?;
        if !token.is_valid()
            || selected_generation != generation
            || !sync_snapshot_current(&current, &snapshot)
        {
            return Err(AppError::conflict(
                "proxy_config",
                id,
                "订阅已变化，未应用下载结果",
            ));
        }
        let chosen = selected.route;
        let icon = if fetch_site_icon && token.is_valid() {
            let route = chosen.clone();
            tokio::task::spawn_blocking(move || {
                subscription_options::fetch_site_icon_blocking(
                    &capabilities,
                    website_url.as_deref(),
                    &url,
                    DEFAULT_USER_AGENT,
                    &route,
                    None,
                )
            })
            .await
            .unwrap_or(None)
        } else {
            None
        };
        (
            Ok((selected.response, icon, selected.agent, chosen)),
            Some(detail),
        )
    } else {
        tokio::task::spawn_blocking(move || {
            use znet_client_capabilities::network::{self, ConditionalGetBatch, RouteResolveError};
            use znet_client_core::capability::Error as CapabilityError;
            let headers = if send_device_id {
                match subscription_options::anonymous_device_headers_in_dir(&data_dir) {
                    Ok(headers) => headers,
                    Err(error) => return (Err(error), None),
                }
            } else {
                BTreeMap::new()
            };
            let batch = ConditionalGetBatch::default();
            let request =
                |ua: &str,
                 route: &RouteResolver,
                 transport: &mut Option<network::TransportFailure>| {
                    *transport = None;
                    let lease = znet_client_capabilities::subscription::web_read(
                        &capabilities,
                        "builtin.subscription",
                        MAX_SUBSCRIPTION_BYTES,
                    )
                    .map_err(RouteResolveError::Capability)?;
                    let empty = Validators::default();
                    let bound = validators_for_agent(last_agent.as_deref(), ua, &validator, &empty);
                    network::get_conditional_diagnosed(
                        &lease,
                        &url,
                        ua,
                        MAX_SUBSCRIPTION_BYTES,
                        MAIN_HEADERS,
                        bound,
                        &headers,
                        network::TargetAddressPolicy::Any,
                        Some(&batch),
                        transport,
                        |hop| route(hop),
                    )?
                    .take(&lease)
                    .map(|response| (response, lease))
                    .map_err(RouteResolveError::Capability)
                };
            let mut first_failure = None;
            let mut download = None;
            let outcome = (|| {
                let mut chosen_route = fetch_route;
                let mut fallback_route = fallback_route;
                let count = candidates.len();
                for (i, ua) in candidates.into_iter().enumerate() {
                    download = Some(MainDownload {
                        builtin_agent: automatic_agent.then(|| builtin_agent(&ua)).flatten(),
                        attempts: Some(i + 1),
                        source: None,
                    });
                    let mut transport = None;
                    let mut response = request(&ua, &chosen_route, &mut transport);
                    if first_failure.is_none() {
                        first_failure = match &response {
                            Err(RouteResolveError::Route(_)) => Some("route"),
                            Err(RouteResolveError::Capability(CapabilityError::Transport)) => {
                                Some("transport")
                            }
                            Err(RouteResolveError::Capability(CapabilityError::BudgetExceeded)) => {
                                Some("budget")
                            }
                            Err(_) => Some("policy"),
                            Ok(r) if r.0.status == 200 && r.0.body.is_empty() => Some("empty_body"),
                            Ok(r) if r.0.status == 304 && !r.0.sent_conditional_headers => {
                                Some("invalid_304")
                            }
                            Ok(r) if !matches!(r.0.status, 200 | 304) => Some("http"),
                            _ => None,
                        };
                    }
                    if matches!(
                        response,
                        Err(RouteResolveError::Capability(CapabilityError::Transport))
                    ) {
                        if let Some(fallback) = fallback_route.take() {
                            chosen_route = fallback;
                            response = request(&ua, &chosen_route, &mut transport);
                        }
                    }
                    let (mut response, lease) =
                        response.map_err(|error| request_failure(error, transport))?;
                    if retry_agent(response.status, response.body.is_empty(), i + 1, count) {
                        continue;
                    }
                    if response.status == 200 {
                        subscription_body::decode(
                            &mut response,
                            MAX_SUBSCRIPTION_BYTES,
                            &lease,
                            &fetch_token,
                        )?;
                    }
                    // A valid compressed member may contain no payload.
                    if response.status == 200 && response.body.is_empty() {
                        first_failure.get_or_insert("empty_body");
                        if retry_agent(response.status, true, i + 1, count) {
                            continue;
                        }
                    }
                    let site_icon = if fetch_site_icon && matches!(response.status, 200 | 304) {
                        subscription_options::fetch_site_icon_blocking(
                            &capabilities,
                            website_url.as_deref(),
                            &url,
                            DEFAULT_USER_AGENT,
                            &chosen_route,
                            None,
                        )
                    } else {
                        None
                    };
                    return Ok((response, site_icon, ua, chosen_route));
                }
                Err(AppError::internal("订阅未返回可用响应"))
            })();
            if let Some(kind) = first_failure {
                let recovered = outcome.as_ref().is_ok_and(|(r, ..)| {
                    (r.status == 200 && !r.body.is_empty())
                        || (r.status == 304 && r.sent_conditional_headers)
                });
                super::file_logger::emit(
                    "warn",
                    "subscription",
                    "subscription.first_failure",
                    Some(serde_json::json!({"stage":"main", "kind": kind, "recovered": recovered})),
                );
            }
            (outcome, download)
        })
        .await
        .unwrap_or_else(|_| {
            (
                Err(main_failure(
                    AppError::internal("订阅下载未完成"),
                    MainFailure::Worker,
                )),
                None,
            )
        })
    };

    let failed = |error, reason| record_failure(error, reason, download);
    let (mut response, site_icon, fetched_user_agent, chosen_route) = match fetch_result {
        Ok(resp) => resp,
        Err(error) => {
            return failed(error, Reason::SubscriptionDownload);
        }
    };

    if !token.is_valid() {
        return Err(AppError::conflict(
            "proxy_config",
            id.to_string(),
            "configuration was deleted or detached while downloading",
        ));
    }

    let via_proxy = sub.use_proxy == Some(true) || !std::sync::Arc::ptr_eq(&route, &chosen_route);
    let route = chosen_route;
    let now = now_unix_ms();
    let etag = response.headers.get("etag").cloned();
    let last_modified = response.headers.get("last-modified").cloned();

    if !matches!(response.status, 200 | 304) {
        return failed(
            main_failure(
                AppError::invalid_argument("订阅下载失败"),
                MainFailure::Http {
                    status: response.status,
                },
            ),
            Reason::SubscriptionHttp,
        );
    }
    if response.status == 304 && (!can_revalidate || !response.sent_conditional_headers) {
        let error = AppError::invalid_argument("订阅服务器返回未经条件请求验证的 304 响应");
        return failed(
            main_failure(error, MainFailure::Invalid304),
            Reason::SubscriptionHttp,
        );
    }
    if response.status == 304 {
        if !snapshot
            .content
            .as_ref()
            .is_some_and(|content| subscription_parser::count_proxy_nodes(content) > 0)
        {
            return failed(
                main_failure(
                    AppError::invalid_argument("no_usable_nodes"),
                    MainFailure::NoUsableNodes,
                ),
                Reason::SubscriptionParse,
            );
        }
        // A 304 cannot replace legacy material. Only refresh enabled dependencies.
        let mut next_rule_sets = snapshot.rule_sets.clone();
        let refreshable = if preserve_rules {
            next_rule_sets.as_mut_slice()
        } else {
            &mut []
        };
        let mut rule_sets_updated = 0usize;
        let total = refreshable
            .iter()
            .filter(|rs| {
                matches!(
                    rs.source,
                    crate::models::proxy_config::ProxyRuleSetSource::Remote { .. }
                )
            })
            .count();
        let mut completed = 0;
        if total > 0 {
            notify_sync(
                observer,
                id,
                SubscriptionSyncStage::LoadingRules { completed, total },
            );
        }
        let mut failures = rule_artifact::RuleFailures::default();
        for rs in refreshable {
            if matches!(
                rs.source,
                crate::models::proxy_config::ProxyRuleSetSource::Remote { .. }
            ) {
                match rule_artifact::refresh_subscription_rule_set(
                    state.capabilities().clone(),
                    state.db().clone(),
                    rs,
                    route.clone(),
                )
                .await
                {
                    Ok(true) => rule_sets_updated += 1,
                    Ok(false) => {}
                    Err(failure) => {
                        if !failures.recover(
                            state.db(),
                            rs,
                            failure,
                            completed,
                            total,
                            guard.is_some(),
                        ) {
                            return failed(failure.blocked(completed + 1, total), failure.reason());
                        }
                    }
                }
                completed += 1;
                notify_sync(
                    observer,
                    id,
                    SubscriptionSyncStage::LoadingRules { completed, total },
                );
            }
        }

        notify_sync(observer, id, SubscriptionSyncStage::SavingConfig);
        let (row, apply_outcome) = runtime_apply::apply_refresh_tracked(
            state,
            &snapshot,
            generation,
            guard,
            (rule_sets_updated > 0).then_some(ApplyTrigger::RuleSetUpdated),
            operation,
            |cfg| {
                if !token.is_valid() || !sync_snapshot_current(cfg, &snapshot) {
                    return Ok(false);
                }
                if let Some(s) = cfg.subscription.as_mut() {
                    if etag.is_some() {
                        s.etag = etag.clone();
                    }
                    if last_modified.is_some() {
                        s.last_modified = last_modified.clone();
                    }
                    s.last_checked_at_unix_ms = Some(now);
                    s.site_icon_data_url =
                        site_icon.clone().or_else(|| s.site_icon_data_url.clone());
                    s.last_resolved_user_agent = Some(fetched_user_agent.clone());
                    // 304 reuses the committed format with its content. No
                    // parser ran on this response; do not report a new branch.
                    s.last_main_download = download;
                    s.last_error = None;
                    s.last_error_reason = None;
                    s.last_error_detail = None;
                }
                cfg.rule_sets = next_rule_sets.clone();
                cfg.updated_at_unix_ms = now;
                Ok(true)
            },
            || notify_sync(observer, id, SubscriptionSyncStage::ApplyingConfig),
        )
        .await?;
        return Ok(SyncProxyConfigOutcome {
            config: redact_for_ui(row),
            content_updated: false,
            rule_sets_updated,
            apply_outcome,
        });
    }

    let userinfo = response
        .headers
        .get("subscription-userinfo")
        .map(|v| subscription_parser::parse_subscription_userinfo(v));
    notify_sync(observer, id, SubscriptionSyncStage::ParsingConfig);
    let body_sha256 = prepared
        .as_mut()
        .and_then(|p| p.digest.take())
        .unwrap_or_else(|| rule_artifact::sha256_hex(&response.body));
    let mut parse_reason = Reason::SubscriptionParse;
    let first = snapshot.content.is_none();
    let pending = sub.routing_state == Some(RoutingState::Pending);
    if pending && sub.content_sha256.as_deref() != Some(&body_sha256) {
        return failed(
            AppError::invalid_argument("订阅已变化，请重新同步"),
            Reason::SubscriptionParse,
        );
    }
    let mut source = download.and_then(|d| d.source);
    let parsed_result = async {
        let negotiated = prepared.is_some();
        let negotiation::Prepared { text, dependencies, inventory, .. } = match prepared {
            Some(value) => value,
            None => {
                let body = if first { response.body.clone() } else { std::mem::take(&mut response.body) };
                negotiation::prepare_text(body, &sub)?
            }
        };
        let count = dependencies.len();
        let has_providers = count > 0;
        if let Some((mut parsed, issue)) = inventory {
            if !has_providers {
                if !preserve_rules { parsed.remote_rule_sets.clear(); }
                return Ok((parsed, false, false, issue.map(|e| (e, parse_reason))));
            }
            if first { return Ok((parsed, true, true, None)); }
        }
        if !negotiated && first && has_providers {
            if let Ok((parsed, _)) = subscription_parser::parse_remote_inventory_diagnosed(
                &text, sub.format, preserve_rules, Vec::new(), &mut source,
            ) {
                if parsed.node_count > 0 {
                    return Ok((parsed, true, true, None));
                }
            }
        }
        let deferred = if has_providers {
            let (batch, deferred) = fetch_subscription_providers(
                state, std::sync::Arc::downgrade(&token), dependencies, &sub,
                &fetched_user_agent, route.clone(), first.then(|| (text.clone(), preserve_rules)),
                std::mem::take(&mut provider_batch),
            ).await.map_err(|e| { parse_reason = Reason::ProviderDownload; e })?;
            provider_batch = batch;
            deferred
        } else { false };
        if has_providers {
            crate::services::file_logger::emit("info", "subscription", "subscription.clash.provider_download",
                Some(serde_json::json!({"requested": count, "completed": provider_batch.offset,
                    "success": !deferred && provider_batch.warning.is_none() && provider_batch.bodies.len() == count})));
        }
        let download = provider_batch.warning.clone();
        let bodies = if deferred { provider_batch.bodies.clone() } else { std::mem::take(&mut provider_batch.bodies) };
        if !token.is_valid() {
            return Err(AppError::conflict("proxy_config", id, "订阅已变化，未应用代理提供者结果"));
        }
        if let Some(error) = &download {
            parse_reason = if error.details.as_ref().and_then(|d| d["reason"].as_str()) == Some("provider_http") {
                Reason::ProviderHttp
            } else { Reason::ProviderDownload };
        }
        let parsed = subscription_parser::parse_remote_inventory_diagnosed(
            &text, sub.format, preserve_rules, bodies, &mut source,
        );
        let (mut parsed, issue) = match parsed {
            Ok(p) => p,
            Err(e) => return Err(download.unwrap_or_else(|| subscription_parser::parse_failure(e, MainFailure::Parse))),
        };
        if !preserve_rules { parsed.remote_rule_sets.clear(); }
        let issue = if deferred { None } else { download.or(issue).map(|e| (e, parse_reason)) };
        Ok((parsed, has_providers, deferred, issue))
    }.await;
    let download = Some(MainDownload {
        source,
        ..download.unwrap_or_default()
    });
    let failed = |error, reason| record_failure(error, reason, download);
    let (mut parsed, has_providers, deferred, mut warning) = match parsed_result {
        Ok(p) => p,
        Err(error) => return failed(error, parse_reason),
    };

    if parsed.node_count == 0 {
        return failed(
            main_failure(
                AppError::invalid_argument("no_usable_nodes"),
                MainFailure::NoUsableNodes,
            ),
            Reason::SubscriptionParse,
        );
    }
    // Never replace a working profile with a partial conversion. A new
    // inventory, in contrast, is useful before its routes can be submitted.
    if deferred {
        // Provider hydration must re-parse the source, not run this partial route.
        if let Some(object) = parsed.content.as_object_mut() {
            object.entry("_blocked_source").or_insert(Value::Null);
        }
    }
    // Only an explicitly classified node warning can coexist with a complete
    // candidate. Other diagnostics still require a fresh, successful parse.
    let node_warning = warning
        .as_ref()
        .and_then(|(error, reason)| advisory_node_warning(&parsed.content, error, *reason));
    if node_warning.is_some() {
        warning = None;
    }
    let partial = first || sub.routing_state.is_some();
    let defer_rules = first && !parsed.remote_rule_sets.is_empty() && warning.is_none();
    let waiting = deferred || defer_rules;
    let mut candidate = snapshot.clone();
    candidate.content = Some(parsed.content.clone());
    if let Some(s) = candidate.subscription.as_mut() {
        s.routing_state = None;
    }
    candidate.rule_sets = parsed
        .remote_rule_sets
        .iter()
        .map(rule_artifact::unresolved)
        .collect();
    let mut rule_sets_updated = 0;
    if !waiting && warning.is_none() {
        match rule_artifact::sync_remote_rule_sets_for_config_observed(
            state.capabilities().clone(),
            state.db().clone(),
            &parsed.remote_rule_sets,
            if can_revalidate {
                &snapshot.rule_sets
            } else {
                &[]
            },
            &|completed, total| {
                notify_sync(
                    observer,
                    id,
                    SubscriptionSyncStage::LoadingRules { completed, total },
                )
            },
            Some(route.clone()),
        )
        .await
        {
            Ok((sets, count)) => {
                candidate.rule_sets = sets;
                rule_sets_updated = count;
                warning = inventory::validate(state, &candidate)?;
            }
            Err((failure, index)) => {
                warning = Some((
                    failure.blocked(index, parsed.remote_rule_sets.len()),
                    failure.reason(),
                ));
            }
        }
    }
    if !partial {
        if let Some((error, reason)) = warning.take() {
            return failed(error, reason);
        }
    }
    if pending && !inventory::retains_nodes(&snapshot, &parsed.content) {
        let (error, reason) = warning.unwrap_or_else(|| {
            (
                AppError::invalid_argument("代理提供者内容已变化"),
                Reason::SubscriptionParse,
            )
        });
        return failed(error, reason);
    }
    let synced_rule_sets = candidate.rule_sets;
    let routing = if waiting {
        Some(RoutingState::Pending)
    } else {
        warning.as_ref().map(|_| RoutingState::Blocked)
    };

    let capabilities = subscription_parser::inspect_capabilities(Some(&parsed.content));

    // Atomic commit inside SQLite IMMEDIATE transaction:
    // - Checks token.is_valid() AND row still exists AND still has subscription.
    // - Replaces `content` and `rule_sets` (remote overwrites local routes).
    // - Preserves `id`, user subscription settings, and latest `selections`!
    notify_sync(observer, id, SubscriptionSyncStage::SavingConfig);
    let (row, apply_outcome) = runtime_apply::apply_refresh_tracked(
        state,
        &snapshot,
        generation,
        guard,
        routing
            .is_none()
            .then_some(ApplyTrigger::SubscriptionUpdated),
        operation,
        |cfg| {
            if !token.is_valid() || !sync_snapshot_current(cfg, &snapshot) {
                return Ok(false);
            }
            cfg.content = Some(parsed.content.clone());
            cfg.rule_sets = synced_rule_sets.clone();
            cfg.capabilities = capabilities.clone();
            cfg.updated_at_unix_ms = now;
            if let Some(s) = cfg.subscription.as_mut() {
                // A provider can change independently of its parent URL. Until
                // its own validators are recorded, re-read the provider inventory.
                s.etag = if has_providers { None } else { etag.clone() };
                s.last_modified = if has_providers {
                    None
                } else {
                    last_modified.clone()
                };
                s.content_sha256 = Some(body_sha256.clone());
                // A fresh body can change formats even for the same UA. Never
                // replace the user's Auto setting with the observed branch.
                s.last_parsed_source = source;
                s.routing_state = routing.clone();
                s.node_warning = node_warning;
                s.clash_rules_verified = routing.is_none()
                    && preserve_rules
                    && synced_rule_sets.iter().all(|rs| rs.last_error.is_none());
                s.last_checked_at_unix_ms = Some(now);
                s.last_updated_at_unix_ms = Some(now);
                s.site_icon_data_url = site_icon.clone().or_else(|| s.site_icon_data_url.clone());
                s.last_resolved_user_agent = Some(fetched_user_agent.clone());
                s.last_main_download = download;
                s.last_error = None;
                s.last_error_reason = None;
                s.last_error_detail = None;
                if let Some((error, reason)) = warning {
                    inventory::record_warning(s, error, reason);
                }
                s.node_count = Some(parsed.node_count);
                if let Some(info) = &userinfo {
                    s.upload_bytes = info.upload;
                    s.download_bytes = info.download;
                    s.total_bytes = info.total;
                    s.expire_at_unix_ms = info.expire_secs.map(|sec| sec.saturating_mul(1000));
                }
            }
            Ok(true)
        },
        || notify_sync(observer, id, SubscriptionSyncStage::ApplyingConfig),
    )
    .await?;
    if deferred {
        state.provider_resumes.put(
            id,
            inventory::Resume {
                response,
                batch: provider_batch,
                via_proxy,
                revision: row.revision,
                generation,
            },
        );
    }
    Ok(SyncProxyConfigOutcome {
        config: redact_for_ui(row),
        content_updated: true,
        rule_sets_updated,
        apply_outcome,
    })
}

// Diagnostic extensions are intentionally not admission inputs.
fn advisory_node_warning(
    content: &Value,
    error: &AppError,
    reason: Reason,
) -> Option<SubscriptionDiagnostic> {
    if reason != Reason::SubscriptionParse || content.get("_blocked_source").is_some() {
        return None;
    }
    serde_json::from_value::<SubscriptionDiagnostic>(error.details.clone()?)
        .ok()
        .filter(|d| {
            matches!(
                d,
                SubscriptionDiagnostic::Main {
                    kind: MainFailure::Nodes { .. },
                    ..
                }
            )
        })
}

async fn fetch_subscription_providers(
    state: &AppState,
    token: std::sync::Weak<crate::state::sync_registry::SyncToken>,
    dependencies: Vec<(String, String)>,
    sub: &SubscriptionOptions,
    user_agent: &str,
    route: RouteResolver,
    first: Option<(String, bool)>,
    previous: inventory::Batch,
) -> AppResult<(inventory::Batch, bool)> {
    use znet_client_capabilities::network::{self, ConditionalGetBatch, TargetAddressPolicy};
    let manager = state.capabilities().clone();
    let ua = user_agent.to_owned();
    let format = sub.format;
    let fixed_agent = sub.user_agent.is_some();
    let source_origin = network::origin(&sub.url).ok();
    tokio::task::spawn_blocking(move || {
        let batch = ConditionalGetBatch::default();
        let inventory::Batch {
            mut remaining,
            mut decoded_remaining,
            bodies: mut fetched,
            mut warning,
            offset: start,
        } = previous;
        let count = dependencies.len();
        for (offset, (name, url)) in dependencies.into_iter().enumerate().skip(start) {
            if !token.upgrade().is_some_and(|t| t.is_valid()) {
                return Err(AppError::internal("订阅同步已取消"));
            }
            if remaining == 0 || decoded_remaining == 0 {
                warning.get_or_insert_with(|| {
                    main_failure(
                        AppError::invalid_argument("订阅代理提供者响应总量超过上限"),
                        MainFailure::TooLarge,
                    )
                });
                break;
            }
            let item = (|| {
                let lease = znet_client_capabilities::subscription::web_read(
                    &manager,
                    "builtin.subscription",
                    remaining,
                )
                .map_err(|_| AppError::internal("代理提供者请求未获授权"))?;
                let ua = if fixed_agent && network::origin(&url).ok() != source_origin {
                    DEFAULT_USER_AGENT
                } else {
                    &ua
                };
                let response = network::get_conditional_in_batch_with_route_resolver_and_policy(
                    &lease,
                    &url,
                    ua,
                    remaining,
                    &["content-encoding"],
                    &Validators::default(),
                    TargetAddressPolicy::PublicDomainsAllowProxied,
                    Some(&batch),
                    |hop| route(hop),
                );
                let mut response = match response {
                    Ok(resource) => resource
                        .take(&lease)
                        .map_err(|_| AppError::internal("代理提供者读取已取消或超时，请重试"))?,
                    Err(network::RouteResolveError::Capability(
                        znet_client_core::capability::Error::BudgetExceeded,
                    )) => {
                        remaining = 0;
                        return Err(main_failure(
                            AppError::invalid_argument("订阅代理提供者响应总量超过上限"),
                            MainFailure::TooLarge,
                        ));
                    }
                    Err(network::RouteResolveError::Route(error)) => {
                        return Err(main_failure(error, MainFailure::Route))
                    }
                    Err(network::RouteResolveError::Capability(
                        znet_client_core::capability::Error::Transport,
                    )) => {
                        return Err(main_failure(
                            AppError::internal("代理提供者下载失败"),
                            MainFailure::Transport,
                        ));
                    }
                    Err(_) => {
                        return Err(AppError::internal(
                            "代理提供者下载失败（provider_download）",
                        ));
                    }
                };
                remaining -= response.body.len();
                if response.status != 200 {
                    let mut error =
                        AppError::invalid_argument("代理提供者下载失败（provider_http）");
                    error.details = Some(serde_json::json!({
                        "reason": Reason::ProviderHttp,
                        "diagnostic": SubscriptionDiagnostic::Main {
                            kind: MainFailure::Http { status: response.status },
                            index: Some(offset + 1),
                            connect_stage: None,
                            group: None,
                            node_issues: None,
                            declaration: None,
                        },
                    }));
                    return Err(error);
                }
                subscription_body::decode_counted(
                    &mut response,
                    &mut decoded_remaining,
                    &lease,
                    &token,
                )?;
                subscription_body::text(response.body)
            })();
            match item {
                Ok(body) => fetched.push((name, body)),
                Err(mut error) => {
                    if let Some(details) = &mut error.details {
                        if details["source"] == "main" {
                            details["index"] = (offset + 1).into();
                        }
                    }
                    warning.get_or_insert(error);
                    continue;
                }
            }
            if let Some((text, preserve)) = &first {
                if offset + 1 < count
                    && subscription_parser::parse_remote_inventory(
                        text,
                        format,
                        *preserve,
                        fetched.clone(),
                    )
                    .is_ok_and(|(p, _)| p.node_count > 0)
                {
                    return Ok((
                        inventory::Batch {
                            bodies: fetched,
                            warning,
                            remaining,
                            decoded_remaining,
                            offset: offset + 1,
                        },
                        true,
                    ));
                }
            }
        }
        Ok((
            inventory::Batch {
                bodies: fetched,
                warning,
                remaining,
                decoded_remaining,
                offset: count,
            },
            false,
        ))
    })
    .await
    .map_err(|_| AppError::internal("代理提供者读取未完成"))?
}

fn batch_sync_result(
    id: String,
    result: AppResult<SyncProxyConfigOutcome>,
) -> Result<SyncProxyConfigOutcome, SyncFailureItem> {
    let failure = |confirmed| SyncFailureItem {
        id,
        status: if confirmed { "failed" } else { "unknown" },
        name: String::new(),
        message: "订阅更新未完成，请核对".into(),
    };
    let error = match result {
        Ok(result) => {
            // apply_refresh_tracked returns Failed only after rollback and publication.
            if let Some(outcome) = &result.apply_outcome {
                if let Err(error) = check_switch(outcome) {
                    return Err(failure(error.code == "config_apply_failed"));
                }
            }
            return Ok(result);
        }
        Err(error) => error,
    };
    Err(failure(confirmed_rejection(&error)))
}

fn confirmed_rejection(error: &AppError) -> bool {
    // sync_failure attaches a classified reason only on the rejection path;
    // persistence/publication errors replace it and must stay unresolved.
    let reason = error
        .details
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(|v| serde_json::from_value::<Reason>(v.clone()).ok());
    match error.code {
        "config_apply_uncertain" | "subscription_local_recovery_pending" => false,
        "invalid_argument" | "conflict" | "not_found" => true,
        _ => !matches!(reason, None | Some(Reason::Unknown)),
    }
}

pub async fn sync_all_subscriptions(
    state: &AppState,
    app: &AppHandle,
) -> AppResult<SyncAllOutcome> {
    let targets: Vec<String> = state
        .get_proxy_configs()?
        .into_iter()
        .filter(|cfg| cfg.subscription.is_some() && !cfg.is_managed())
        .map(|cfg| cfg.id)
        .collect();

    let total = targets.len();
    let mut succeeded = 0usize;
    let mut errors = Vec::new();

    for id in targets {
        let result = sync_subscription(state, &id).await;
        match batch_sync_result(id, result) {
            Ok(result) => {
                after_subscription_sync(app, state, &result).await;
                succeeded += 1;
            }
            Err(item) => errors.push(item),
        }
    }

    Ok(SyncAllOutcome {
        total,
        succeeded,
        failed: errors.len(),
        errors,
    })
}

pub(crate) async fn after_subscription_sync(
    app: &AppHandle,
    state: &AppState,
    result: &SyncProxyConfigOutcome,
) {
    if inventory::pending(&result.config) {
        inventory::wake(app);
        return;
    }
    #[cfg(feature = "tool-node-probe")]
    {
        use crate::client_core::{ProbeJobKind, StartProbeRequest};
        let config = &result.config;
        let Some(outcome) = result.apply_outcome.as_ref() else {
            return;
        };
        if outcome.status != runtime_apply::ApplyStatus::Succeeded
            || !config
                .subscription
                .as_ref()
                .is_some_and(|s| s.probe_after_update == Some(true))
            || outcome.profile_id.as_deref() != Some(&config.id)
        {
            return;
        }
        let scope = state.client_core_snapshot().scope;
        if !state
            .get_active_proxy_config()
            .ok()
            .flatten()
            .is_some_and(|live| live.id == config.id && live.revision == config.revision)
        {
            return;
        }
        let Some(content) = config.content.as_ref() else {
            return;
        };
        let target_tags = subscription_options::proxy_node_tags(content);
        if target_tags.is_empty() {
            return;
        }
        // Use the scoped production probe scheduler; never create an unscoped
        // alternate probe or turn a probe admission failure into a sync retry.
        let _ = crate::commands::gui_core::gui_probe_job_start(
            app.clone(),
            app.state::<AppState>(),
            StartProbeRequest {
                kind: ProbeJobKind::Outbound,
                target_tags,
                timeout_ms: None,
            },
            Some(scope),
        )
        .await;
    }
    #[cfg(not(feature = "tool-node-probe"))]
    let _ = (app, state, result);
}

/// Remove the subscription attribute from a `ProxyConfig`, preserving its
/// existing content and turning it into an ordinary configuration.
pub fn detach_subscription(state: &AppState, id: &str) -> AppResult<ProxyConfig> {
    runtime_apply::require_no_pending_activation(&state.get_app_config()?)?;
    let current = state
        .get_proxy_config(id)?
        .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?;
    require_refresh_admitted(&current)?;
    require_routing_ready(&current)?;
    if current.is_managed() {
        return Err(AppError::invalid_argument(
            "plugin-managed configurations cannot be detached directly",
        ));
    }
    if current.subscription.is_none() {
        return Ok(redact_for_ui(current));
    }

    state.sync_registry().cancel(id);

    let updated = state
        .db()
        .update_proxy_config_tx(id, |cfg| {
            if cfg.revision != current.revision || !subscription_snapshot_matches(cfg, &current) {
                return Err(AppError::conflict(
                    "proxy_config",
                    id,
                    "订阅已变化，请重新确认",
                ));
            }
            cfg.subscription = None;
            cfg.updated_at_unix_ms = now_unix_ms();
            Ok(true)
        })?
        .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?;

    state.sync_memory_from_db()?;
    Ok(redact_for_ui(updated))
}

// ── Active Switch & Removal ──

async fn select_locked(
    state: &AppState,
    target_id: &str,
    guard: Option<&ProfileOperationGuard>,
    operation: Option<&Receipt>,
) -> AppResult<ApplyOutcome> {
    let generation = guard
        .and_then(|g| g.expected_selection_generation)
        .unwrap_or(state.get_app_config()?.selection_generation);
    let _flight = state
        .sync_registry()
        .try_begin(target_id)
        .ok_or_else(|| AppError::conflict("proxy_config", target_id, "配置操作正在进行"))?;
    let cfg = match guard {
        Some(g) => {
            if g.recover_empty
                || state.get_app_config()?.active_proxy_config_id != g.expected_active_id
            {
                return Err(AppError::conflict(
                    "proxy_config",
                    target_id,
                    "请核对当前选择",
                ));
            }
            state
                .db()
                .guarded_profile(target_id, g)
                .map_err(admission_error(operation))?
        }
        None => state
            .get_proxy_config(target_id)?
            .ok_or_else(|| AppError::not_found("proxy_config", target_id))?,
    };
    require_refresh_admitted(&cfg).map_err(admission_error(operation))?;
    require_routing_ready(&cfg).map_err(admission_error(operation))?;
    if cfg.content.is_none() {
        return Err(AppError {
            code: "invalid_argument",
            message: "配置尚无可切换内容".into(),
            details: Some(serde_json::json!({"reason":"config_empty"})),
        });
    }
    runtime_apply::switch_locked(state, cfg, None, generation, operation).await
}

pub async fn set_active(state: &AppState, id: Option<String>) -> AppResult<ApplyOutcome> {
    set_active_guarded(state, id, None).await
}

pub(crate) async fn set_active_guarded(
    state: &AppState,
    id: Option<String>,
    guard: Option<&ProfileOperationGuard>,
) -> AppResult<ApplyOutcome> {
    set_active_tracked(state, id, guard, None).await
}

/// Only at admission, before this request can download, reserve or dispatch.
/// An older unresolved operation blocks this attempt; it does not make the
/// new receipt uncertain. Never wrap a whole apply or its finalization here.
pub(crate) fn admission_error(operation: Option<&Receipt>) -> impl FnOnce(AppError) -> AppError {
    let tracked = operation.is_some();
    move |error| {
        if tracked
            && matches!(
                error.code,
                "config_apply_uncertain" | "subscription_local_recovery_pending"
            )
        {
            AppError::conflict("proxy_config", "operation", "已有未确认操作，请核对")
        } else {
            error
        }
    }
}

/// This is evidence of local publication, not delivery to the caller. Never
/// infer a terminal result from a later list or a missing pending marker.
pub(crate) fn finish_operation<T>(
    state: &AppState,
    operation: Option<&Receipt>,
    result: AppResult<T>,
    outcome: impl FnOnce(&T) -> Option<&ApplyOutcome>,
) -> AppResult<T> {
    use crate::models::proxy_config::ProfileOperationStatus as Status;
    let Some(op) = operation else { return result };
    let status = match &result {
        Ok(value) => match outcome(value).and_then(|r| check_switch(r).err()) {
            None => Status::Published,
            Some(e) if e.code == "config_apply_failed" => Status::Failed,
            Some(_) => Status::Unknown,
        },
        Err(e) if confirmed_rejection(e) => Status::Failed,
        Err(_) => Status::Unknown,
    };
    state
        .db()
        .record_operation(op, status)
        .map_err(|_| AppError {
            code: "config_apply_uncertain",
            message: "操作终态尚未确认".into(),
            details: None,
        })?;
    result
}

pub(crate) async fn set_active_tracked(
    state: &AppState,
    id: Option<String>,
    guard: Option<&ProfileOperationGuard>,
    operation: Option<&Receipt>,
) -> AppResult<ApplyOutcome> {
    let _guard = state.runtime_apply_lock().lock().await;
    runtime_apply::require_no_pending_activation(&state.get_app_config()?)
        .map_err(admission_error(operation))?;
    if let Some(target_id) = id {
        return select_locked(state, &target_id, guard, operation).await;
    }
    if guard.is_some() {
        return Err(AppError::invalid_argument("请选择目标配置"));
    }
    let (app, active) =
        runtime_apply::admitted_runtime(state).map_err(admission_error(operation))?;
    if let Some(active) = active {
        stop_for_selection(state, &active, app.selection_generation, false, operation).await?;
    }
    #[cfg(not(target_os = "android"))]
    if app.active_proxy_config_id.is_none() {
        core_process::stop_if_running(state).await?;
    }
    if app.active_proxy_config_id.is_none() {
        if let Some(op) = operation {
            state.db().record_operation(
                op,
                crate::models::proxy_config::ProfileOperationStatus::Committed,
            )?;
        }
    }
    Ok(ApplyOutcome::not_submitted(
        ApplyTrigger::SwitchConfig,
        None,
        "active proxy configuration cleared",
    ))
}

async fn stop_for_selection(
    state: &AppState,
    current: &ProxyConfig,
    generation: u64,
    remove: bool,
    operation: Option<&Receipt>,
) -> AppResult<bool> {
    let id = current.id.as_str();
    #[cfg(not(target_os = "android"))]
    if matches!(
        state.runtime_host().configuration_state()?,
        crate::models::core_process::CoreProcessState::Starting
    ) {
        return Err(AppError::conflict("proxy_config", id, "内核正在启动"));
    }
    let intent = crate::models::app_config::PendingProxyConfigActivation {
        target_id: current.id.clone(),
        target_revision: current.revision,
        started_at_unix_ms: now_unix_ms(),
    };
    let fence = crate::services::app_database::SelectionFence {
        prior: Some(id),
        generation,
        prior_revision: Some(current.revision),
    };
    let uncertain = |_| AppError {
        code: "config_apply_uncertain",
        message: "停止或保存结果尚未确认".into(),
        details: None,
    };
    state
        .db()
        .begin_selection_fenced(fence, intent.clone())
        .map_err(admission_error(operation))?;
    if remove {
        state.sync_registry().cancel(id);
    }
    state.sync_memory_from_db().map_err(uncertain)?;
    #[cfg(target_os = "android")]
    let result = crate::mobile_host::android_vpn::stop_profile_for_removal(id).await;
    #[cfg(not(target_os = "android"))]
    let result = core_process::stop_if_running(state).await;
    match result {
        Ok(stopped) => {
            state
                .commit_profiles(|db| {
                    db.commit_confirmed_profile_stop(&intent, remove, generation, operation)
                })
                .map_err(uncertain)?;
            Ok(stopped)
        }
        #[cfg(target_os = "android")]
        Err(error) if matches!(error.code, "conflict" | "config_apply_not_submitted") => {
            runtime_apply::finish_stop_rejection(
                error,
                || state.db().reject_selection(&intent, operation),
                || state.sync_memory_from_db(),
                uncertain,
            )
        }
        Err(error) => Err(uncertain(error)),
    }
}

/// Return an error before reporting a replacement as successful. Offline
/// selection is committed locally and will be applied by the next startup.
fn check_switch(outcome: &ApplyOutcome) -> AppResult<()> {
    if outcome.status == runtime_apply::ApplyStatus::Failed
        && (outcome.core_instance_id.is_some() || outcome.config_revision.is_some())
    {
        return Err(AppError {
            code: "config_apply_uncertain",
            message: "配置回执不一致，请核对".into(),
            details: None,
        });
    }
    if outcome.status == runtime_apply::ApplyStatus::NotSubmitted {
        return Ok(());
    }
    outcome.require_success()
}

/// Delete a `ProxyConfig` following the exact 4.4 matrix:
/// - Inactive (ordinary / subscription / never-synced): immediately cancels
///   any in-flight download, deletes from SQLite without touching kernel or
///   acquiring `runtime_apply_lock`.
/// - Active: switches to `replacement_id` (if given) or stops runtime and
///   clears `active_proxy_config_id` to `None`.
pub async fn remove(
    state: &AppState,
    input: RemoveProxyConfigInput,
) -> AppResult<RemoveProxyConfigOutcome> {
    remove_guarded(state, input, state.get_app_config()?.selection_generation).await
}

pub(crate) async fn remove_guarded(
    state: &AppState,
    input: RemoveProxyConfigInput,
    generation: u64,
) -> AppResult<RemoveProxyConfigOutcome> {
    let target = state
        .get_proxy_config(&input.id)?
        .ok_or_else(|| AppError::not_found("proxy_config", input.id.clone()))?;

    if target.is_managed() {
        return Err(AppError::invalid_argument(
            "plugin-managed proxy configurations must be removed by their owning plugin",
        ));
    }

    let app = state.get_app_config()?;
    runtime_apply::require_no_pending_activation(&app)?;
    require_refresh_admitted(&target)?;
    let was_active = app.active_proxy_config_id.as_deref() == Some(input.id.as_str());
    if generation != app.selection_generation
        || input
            .expected_active
            .is_some_and(|active| active != was_active)
        || input
            .expected_revision
            .is_some_and(|revision| revision != target.revision)
    {
        return Err(AppError::conflict(
            "proxy_config",
            input.id,
            "配置已变化，请重新确认删除范围",
        ));
    }
    if !was_active {
        // Inactive config: pure local SQLite delete; NEVER touches kernel or runtime_apply_lock.
        state.commit_profiles(|db| db.delete_inactive(&target, generation))?;
        state.sync_registry().cancel(&input.id);
        state.provider_resumes.remove(&input.id);
        return Ok(RemoveProxyConfigOutcome {
            removed_id: input.id,
            was_active: false,
            next_active_id: app.active_proxy_config_id,
            stopped_runtime: false,
        });
    }

    let _guard = state.runtime_apply_lock().lock().await;
    runtime_apply::admitted_runtime(state)?;
    if !is_active_config(state, &input.id)? {
        return Err(AppError::conflict(
            "proxy_config",
            input.id,
            "活动配置已变化，请刷新后重试",
        ));
    }
    if input.expected_revision.is_some_and(|revision| {
        state
            .get_proxy_config(&input.id)
            .ok()
            .flatten()
            .map(|cfg| cfg.revision)
            != Some(revision)
    }) {
        return Err(AppError::conflict(
            "proxy_config",
            input.id,
            "配置已变化，请重新确认删除范围",
        ));
    }
    if let Some(ref replacement_id) = input.replacement_id {
        if replacement_id == &input.id {
            return Err(AppError::invalid_argument(
                "replacement_id cannot be the config being deleted",
            ));
        }
        let _flight = state
            .sync_registry()
            .try_begin(replacement_id)
            .ok_or_else(|| {
                AppError::conflict("proxy_config", replacement_id, "配置操作正在进行")
            })?;
        let replacement = state
            .get_proxy_config(replacement_id)?
            .ok_or_else(|| AppError::not_found("proxy_config", replacement_id.clone()))?;
        if input
            .expected_replacement_revision
            .is_some_and(|rev| rev != replacement.revision)
        {
            return Err(AppError::conflict(
                "proxy_config",
                replacement_id,
                "替换配置已变化",
            ));
        }
        if replacement.content.is_none() {
            return Err(AppError::invalid_argument(
                "replacement configuration has no valid content",
            ));
        }
        let result = runtime_apply::switch_locked(
            state,
            replacement,
            Some((&input.id, target.revision)),
            generation,
            None,
        )
        .await?;
        check_switch(&result)?;
        Ok(RemoveProxyConfigOutcome {
            removed_id: input.id,
            was_active: true,
            next_active_id: Some(replacement_id.clone()),
            stopped_runtime: false,
        })
    } else {
        let stopped = stop_for_selection(state, &target, generation, true, None).await?;
        Ok(RemoveProxyConfigOutcome {
            removed_id: input.id,
            was_active: true,
            next_active_id: None,
            stopped_runtime: stopped,
        })
    }
}

// ── Selector Preferences ──

pub fn record_active_selection(state: &AppState, group: &str, member: &str) -> AppResult<()> {
    let Some(active_id) = state.get_app_config()?.active_proxy_config_id else {
        return Ok(());
    };
    state.db().record_selection(&active_id, group, member)?;
    state.sync_selection_memory_from_db()?;
    Ok(())
}

// ── Per-Config Remote Rule Set Updates ──

pub async fn update_rule_set(
    state: &AppState,
    config_id: &str,
    tag: &str,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let (snapshot, generation) = state.db().admitted_profile(config_id, None)?;
    require_routing_ready(&snapshot)?;
    let flight = state
        .sync_registry()
        .try_begin(config_id)
        .ok_or_else(|| AppError::conflict("proxy_config", config_id, "配置操作正在进行"))?;
    let mut target_rs = snapshot
        .rule_sets
        .iter()
        .find(|rs| rs.tag == tag)
        .cloned()
        .ok_or_else(|| AppError::not_found("rule_set", tag.to_string()))?;

    let changed = rule_artifact::refresh_remote_rule_set(
        state.capabilities().clone(),
        state.db().clone(),
        &mut target_rs,
    )
    .await?;

    let _lock = state.runtime_apply_lock().lock().await;
    let committed = state
        .db()
        .update_guarded_profile_tx(config_id, None, Some(generation), |cfg| {
            if !flight.is_valid() || cfg.revision != snapshot.revision {
                return Err(AppError::conflict("proxy_config", config_id, "配置已变化"));
            }
            if let Some(slot) = cfg.rule_sets.iter_mut().find(|rs| rs.tag == tag) {
                *slot = target_rs.clone();
                cfg.updated_at_unix_ms = now_unix_ms();
                Ok(true)
            } else {
                Ok(false)
            }
        })?
        .ok_or_else(|| AppError::not_found("proxy_config", config_id.to_string()))?;
    state.sync_memory_from_db()?;

    let apply_outcome = if changed && is_active_config(state, config_id)? {
        Some(runtime_apply::apply_active_locked(state, ApplyTrigger::RuleSetUpdated).await?)
    } else {
        None
    };

    Ok((redact_for_ui(committed), apply_outcome))
}

pub async fn update_all_rule_sets(
    state: &AppState,
    config_id: &str,
) -> AppResult<(RuleSetUpdateSummary, Option<ApplyOutcome>)> {
    let (snapshot, generation) = state.db().admitted_profile(config_id, None)?;
    require_routing_ready(&snapshot)?;
    let flight = state
        .sync_registry()
        .try_begin(config_id)
        .ok_or_else(|| AppError::conflict("proxy_config", config_id, "配置操作正在进行"))?;

    let mut next_rule_sets = snapshot.rule_sets.clone();
    let mut total = 0usize;
    let mut updated = 0usize;
    let mut unchanged = 0usize;
    let mut failed = 0usize;
    let mut errors = Vec::new();

    for rs in &mut next_rule_sets {
        if !matches!(
            rs.source,
            crate::models::proxy_config::ProxyRuleSetSource::Remote { .. }
        ) {
            continue;
        }
        total += 1;
        match rule_artifact::refresh_remote_rule_set(
            state.capabilities().clone(),
            state.db().clone(),
            rs,
        )
        .await
        {
            Ok(true) => updated += 1,
            Ok(false) => unchanged += 1,
            Err(_) => {
                failed += 1;
                rs.last_error = Some("规则集更新失败".into());
                errors.push("规则集更新失败".into());
            }
        }
    }

    let _lock = state.runtime_apply_lock().lock().await;
    state
        .db()
        .update_guarded_profile_tx(config_id, None, Some(generation), |cfg| {
            if !flight.is_valid() || cfg.revision != snapshot.revision {
                return Err(AppError::conflict("proxy_config", config_id, "配置已变化"));
            }
            cfg.rule_sets = next_rule_sets.clone();
            cfg.updated_at_unix_ms = now_unix_ms();
            Ok(true)
        })?
        .ok_or_else(|| AppError::not_found("proxy_config", config_id))?;
    state.sync_memory_from_db()?;

    let apply_outcome = if updated > 0 && is_active_config(state, config_id)? {
        Some(runtime_apply::apply_active_locked(state, ApplyTrigger::RuleSetUpdated).await?)
    } else {
        None
    };

    Ok((
        RuleSetUpdateSummary {
            total,
            updated,
            unchanged,
            failed,
            errors,
        },
        apply_outcome,
    ))
}

// ── Plugin-Managed ProxyConfig Operations ──

pub async fn apply_managed_config<F>(
    state: &AppState,
    app: Option<&AppHandle>,
    input: ManagedConfigApplyInput,
    authorize: F,
) -> AppResult<ProxyConfig>
where
    F: Fn() -> AppResult<()> + Send + Sync,
{
    authorize()?;
    if input.content.len() > MAX_MANAGED_BYTES {
        return Err(AppError::invalid_argument(
            "managed subscription payload exceeds 5 MiB",
        ));
    }
    let name = validate_name(&input.name)?;
    let url = validate_http_url(&input.url)?;
    let id = managed_config_id(
        &input.plugin_id,
        &input.provider_id,
        &input.remote_subscription_id,
    );
    let managed_source = ManagedSource {
        plugin_id: input.plugin_id.clone(),
        provider_id: input.provider_id.clone(),
        remote_subscription_id: input.remote_subscription_id.clone(),
        revision: input.revision.clone(),
        source_name: input.source_name.clone(),
        sealed: input.sealed,
    };

    if let Some(existing) = state.get_proxy_config(&id)? {
        if existing
            .managed_source
            .as_ref()
            .is_none_or(|m| !m.same_namespace(&managed_source))
        {
            return Err(AppError::conflict(
                "proxy_config",
                id,
                "configuration id belongs to a different owner namespace",
            ));
        }
    }

    let format = SubscriptionFormat::parse(Some(&input.format));
    let parsed = subscription_parser::parse_subscription_content(&input.content, format)?;
    authorize()?;

    let existing_rule_sets = state
        .get_proxy_config(&id)?
        .map(|c| c.rule_sets)
        .unwrap_or_default();
    let (synced_rule_sets, _) = rule_artifact::sync_remote_rule_sets_for_config(
        state.capabilities().clone(),
        state.db().clone(),
        &parsed.remote_rule_sets,
        &existing_rule_sets,
    )
    .await?;
    authorize()?;

    let now = now_unix_ms();
    let capabilities = subscription_parser::inspect_capabilities(Some(&parsed.content));
    let existing = state.get_proxy_config(&id)?;

    let mut cfg = match existing {
        Some(mut prev) => {
            prev.name = name;
            prev.content = Some(parsed.content);
            prev.rule_sets = synced_rule_sets;
            prev.managed_source = Some(managed_source);
            prev.capabilities = capabilities;
            prev.updated_at_unix_ms = now;
            if let Some(s) = prev.subscription.as_mut() {
                s.url = url;
                s.format = format;
                s.clash_rules_verified = false;
                s.last_checked_at_unix_ms = Some(now);
                s.last_updated_at_unix_ms = Some(now);
                s.last_error = None;
                s.last_error_reason = None;
                s.last_error_detail = None;
                s.node_count = Some(parsed.node_count);
                s.last_main_download = None;
                s.last_parsed_source = None;
                s.used_bytes = input.used_bytes.or(s.used_bytes);
                s.total_bytes = input.total_bytes.or(s.total_bytes);
                s.expire_at_unix_ms = input.expire_at_unix_ms.or(s.expire_at_unix_ms);
            }
            prev
        }
        None => ProxyConfig {
            preserve_rules: None,
            id: id.clone(),
            name,
            position: next_position(state)?,
            content: Some(parsed.content),
            subscription: Some(SubscriptionOptions {
                pending_apply: None,
                routing_state: None,
                node_warning: None,
                last_error_reason: None,
                last_error_detail: None,
                use_proxy: None,
                website_url: None,
                probe_after_update: None,
                send_device_id: None,
                fetch_site_icon: None,
                site_icon_data_url: None,
                last_resolved_user_agent: None,
                last_main_download: None,
                last_parsed_source: None,
                decrypt_secret: None,
                has_decrypt_secret: false,
                url,
                enabled: false,
                update_interval_secs: 0,
                format,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                clash_rules_verified: false,
                last_updated_at_unix_ms: Some(now),
                last_checked_at_unix_ms: Some(now),
                last_error: None,
                node_count: Some(parsed.node_count),
                upload_bytes: None,
                download_bytes: None,
                used_bytes: input.used_bytes,
                total_bytes: input.total_bytes,
                expire_at_unix_ms: input.expire_at_unix_ms,
            }),
            selections: BTreeMap::new(),
            rule_sets: synced_rule_sets,
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: Some(managed_source),
            revision: 1,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
            capabilities,
        },
    };

    let app_cfg = state.get_app_config()?;
    compose::build_runtime_config(&app_cfg, &cfg, state.db().data_dir(), None)?;
    authorize()?;

    state.db().upsert_proxy_config(&mut cfg, None, false)?;
    state.sync_memory_from_db()?;

    if app.is_some() && is_active_config(state, &id)? {
        check_switch(
            &runtime_apply::apply_active(state, ApplyTrigger::SubscriptionUpdated).await?,
        )?;
    }
    if let Some(handle) = app {
        let _ = handle.emit("proxy-configs:updated", &id);
    }

    Ok(redact_for_ui(cfg))
}

pub fn update_managed_metadata<F>(
    state: &AppState,
    app: Option<&AppHandle>,
    input: ManagedConfigMetadataUpdate,
    authorize: F,
) -> AppResult<ProxyConfig>
where
    F: Fn() -> AppResult<()>,
{
    authorize()?;
    let id = managed_config_id(
        &input.plugin_id,
        &input.provider_id,
        &input.remote_subscription_id,
    );
    let updated = state
        .db()
        .update_proxy_config_tx(&id, |cfg| {
            let owned = cfg.managed_source.as_ref().is_some_and(|m| {
                m.plugin_id == input.plugin_id
                    && m.provider_id == input.provider_id
                    && m.remote_subscription_id == input.remote_subscription_id
            });
            if !owned {
                return Err(AppError::conflict(
                    "proxy_config",
                    id.clone(),
                    "plugin does not own this managed configuration",
                ));
            }
            if let Some(sub) = cfg.subscription.as_mut() {
                sub.used_bytes = input.used_bytes;
                sub.total_bytes = input.total_bytes;
                sub.expire_at_unix_ms = input.expire_at_unix_ms;
            }
            cfg.updated_at_unix_ms = now_unix_ms();
            Ok(true)
        })?
        .ok_or_else(|| AppError::not_found("proxy_config", id.clone()))?;
    state.sync_memory_from_db()?;
    if let Some(handle) = app {
        let _ = handle.emit("proxy-configs:updated", &id);
    }
    Ok(redact_for_ui(updated))
}

pub fn complete_managed_sync<F>(
    state: &AppState,
    app: Option<&AppHandle>,
    input: ManagedConfigSyncComplete,
    authorize: F,
) -> AppResult<ProxyConfig>
where
    F: Fn() -> AppResult<()>,
{
    authorize()?;
    let id = managed_config_id(
        &input.plugin_id,
        &input.provider_id,
        &input.remote_subscription_id,
    );
    let now = now_unix_ms();
    let updated = state
        .db()
        .update_proxy_config_tx(&id, |cfg| {
            let Some(m) = cfg.managed_source.as_ref() else {
                return Err(AppError::conflict(
                    "proxy_config",
                    id.clone(),
                    "configuration is not plugin-managed",
                ));
            };
            if m.plugin_id != input.plugin_id
                || m.provider_id != input.provider_id
                || m.remote_subscription_id != input.remote_subscription_id
            {
                return Err(AppError::conflict(
                    "proxy_config",
                    id.clone(),
                    "plugin does not own this managed configuration",
                ));
            }
            if let Some(expected_rev) = &input.revision {
                if m.revision.as_deref() != Some(expected_rev.as_str()) {
                    return Err(AppError::conflict(
                        "proxy_config",
                        id.clone(),
                        "managed configuration revision mismatch",
                    ));
                }
            }
            if let Some(sub) = cfg.subscription.as_mut() {
                sub.last_checked_at_unix_ms = Some(now);
                sub.last_updated_at_unix_ms = Some(now);
                sub.last_error = None;
                sub.last_error_reason = None;
                sub.last_error_detail = None;
            }
            cfg.updated_at_unix_ms = now;
            Ok(true)
        })?
        .ok_or_else(|| AppError::not_found("proxy_config", id.clone()))?;
    state.sync_memory_from_db()?;
    if let Some(handle) = app {
        let _ = handle.emit("proxy-configs:updated", &id);
    }
    Ok(redact_for_ui(updated))
}

pub async fn remove_managed_config<F>(
    state: &AppState,
    app: Option<&AppHandle>,
    id: &str,
    plugin_id: &str,
    authorize: F,
) -> AppResult<RemoveProxyConfigOutcome>
where
    F: Fn() -> AppResult<()> + Send + Sync,
{
    authorize()?;
    let target = state
        .get_proxy_config(id)?
        .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?;
    if target
        .managed_source
        .as_ref()
        .is_none_or(|m| m.plugin_id != plugin_id)
    {
        return Err(AppError::conflict(
            "proxy_config",
            id.to_string(),
            "plugin does not own this configuration",
        ));
    }

    let preview = state.get_app_config()?;
    let was_active = preview.active_proxy_config_id.as_deref() == Some(id);
    let mut stopped_runtime = false;

    if was_active {
        if app.is_none() {
            return Err(AppError::conflict(
                "proxy_config",
                id.to_string(),
                "cannot remove an active managed configuration in headless mode",
            ));
        }
        let _guard = state.runtime_apply_lock().lock().await;
        authorize()?;
        let (current, active) = runtime_apply::admitted_runtime(state)?;
        if current.selection_generation != preview.selection_generation
            || active.is_none_or(|row| {
                row.id != id
                    || row.revision != target.revision
                    || row.managed_source != target.managed_source
            })
        {
            return Err(AppError::conflict("proxy_config", id, "活动配置已变化"));
        }
        stopped_runtime =
            stop_for_selection(state, &target, preview.selection_generation, true, None).await?;
    } else {
        state.commit_profiles(|db| db.delete_inactive(&target, preview.selection_generation))?;
        state.sync_registry().cancel(id);
    }

    if let Some(handle) = app {
        let _ = handle.emit("proxy-configs:updated", id);
    }
    Ok(RemoveProxyConfigOutcome {
        removed_id: id.to_string(),
        was_active,
        next_active_id: if was_active {
            None
        } else {
            state.get_app_config()?.active_proxy_config_id
        },
        stopped_runtime,
    })
}

// ── Unified Auto-Sync Scheduler (Keyed by ProxyConfig.id) ──

pub fn spawn_auto_sync_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(AUTO_SYNC_WARMUP_SECS)).await;
        let mut ticker = tokio::time::interval(Duration::from_secs(AUTO_SYNC_TICK_SECS));
        loop {
            ticker.tick().await;
            let state = app.state::<AppState>();
            if state.is_shutting_down() {
                break;
            }
            run_scheduler_tick(state.inner(), Some(&app)).await;
        }
    });
}

// Native mobile lifecycle admits bounded due passes. The v2 subscription row,
// sync token, retry state and pending apply marker remain the only owners of
// network admission, local publication and runtime mutation.
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod foreground_sync;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) use foreground_sync::{
    resume as resume_foreground_sync, suspend as suspend_foreground_sync,
};

pub(crate) async fn run_scheduler_tick(state: &AppState, app: Option<&AppHandle>) {
    run_scheduled_pass(state, app, usize::MAX, || true).await;
}

async fn run_scheduled_pass(
    state: &AppState,
    app: Option<&AppHandle>,
    max_targets: usize,
    still_admitted: impl Fn() -> bool + Send,
) {
    if let Some(handle) = app {
        if still_admitted() && !state.is_shutting_down() {
            inventory::wake(handle);
        }
    }
    let now = now_unix_ms();
    let due_ids = collect_due_config_ids(state, now).unwrap_or_default();
    for id in due_ids.into_iter().take(max_targets) {
        if state.is_shutting_down() || !still_admitted() {
            break;
        }
        if state.sync_registry().is_in_flight(&id) {
            continue;
        }
        match sync_tracked(state, &id, None, None, None, None, true).await {
            Ok(result) => {
                if result
                    .apply_outcome
                    .as_ref()
                    .is_some_and(|r| r.status == runtime_apply::ApplyStatus::Failed)
                {
                    let _ = record_scheduler_failure(state, &id, now_unix_ms());
                }
                if let Some(handle) = app {
                    after_subscription_sync(handle, state, &result).await;
                    let _ = handle.emit("proxy-configs:updated", &id);
                }
            }
            Err(error)
                if matches!(
                    error.code,
                    "config_apply_uncertain" | "subscription_local_recovery_pending" | "conflict"
                ) => {}
            Err(_) => {
                let _ = record_scheduler_failure(state, &id, now_unix_ms());
            }
        }
    }
}

pub(crate) fn collect_due_config_ids(state: &AppState, now_ms: u64) -> AppResult<Vec<String>> {
    if state
        .get_app_config()?
        .pending_proxy_config_activation
        .is_some()
        || state
            .get_active_proxy_config()?
            .as_ref()
            .is_some_and(|row| require_refresh_admitted(row).is_err())
    {
        return Ok(Vec::new());
    }
    let configs = state.get_proxy_configs()?;
    let retries = state.db().load_scheduler_states()?;
    let mut due = Vec::new();
    for cfg in configs {
        if is_due(&cfg, retries.get(&cfg.id), now_ms) {
            due.push(cfg.id);
        }
    }
    Ok(due)
}

fn is_due(cfg: &ProxyConfig, retry: Option<&SchedulerRetryState>, now: u64) -> bool {
    let Some(sub) = &cfg.subscription else {
        return false;
    };
    let last = sub
        .last_checked_at_unix_ms
        .or(sub.last_updated_at_unix_ms)
        .unwrap_or(0);
    !cfg.is_managed()
        && !inventory::pending(cfg)
        && sub.enabled
        && sub.update_interval_secs >= 60
        && sub.pending_apply.is_none()
        && !unclassified_history(sub)
        && !retry.is_some_and(|r| {
            r.next_attempt_at_unix_ms == i64::MAX as u64 || now < r.next_attempt_at_unix_ms
        })
        && now.saturating_sub(last) >= sub.update_interval_secs.saturating_mul(1000)
}

fn record_scheduler_failure(state: &AppState, config_id: &str, now_ms: u64) -> AppResult<()> {
    let Some(cfg) = state.get_proxy_config(config_id)? else {
        return Ok(());
    };
    let interval_secs = cfg
        .subscription
        .as_ref()
        .map(|s| s.update_interval_secs)
        .unwrap_or(3600)
        .max(AUTO_SYNC_TICK_SECS);
    let retries = state.db().load_scheduler_states()?;
    let attempts = retries
        .get(config_id)
        .map(|r| r.failed_attempts)
        .unwrap_or(0)
        .saturating_add(1);
    let delay_secs = if attempts <= AUTO_SYNC_MAX_RETRIES {
        znet_client_core::scheduling::retry_delay_seconds(attempts, 60, 900)
    } else {
        interval_secs
    };
    state.db().save_scheduler_state(&SchedulerRetryState {
        proxy_config_id: config_id.to_string(),
        failed_attempts: attempts,
        next_attempt_at_unix_ms: now_ms.saturating_add(delay_secs.saturating_mul(1000)),
        updated_at_unix_ms: now_ms,
    })
}

// ── Helpers ──

// Allow concurrent selection/name/position edits (the transform preserves them),
// but do not publish fetched material, validators or errors against new input.
fn subscription_snapshot_matches(current: &ProxyConfig, snapshot: &ProxyConfig) -> bool {
    current.id == snapshot.id
        && (!inventory::pending(snapshot) || current.revision == snapshot.revision)
        && current.created_at_unix_ms == snapshot.created_at_unix_ms
        && current.subscription.is_some()
        && current.subscription == snapshot.subscription
        && current.content == snapshot.content
        && current.rule_sets == snapshot.rule_sets
        && current.preserve_rules == snapshot.preserve_rules
        && current.dns_preference == snapshot.dns_preference
        && current.endpoint_preferences == snapshot.endpoint_preferences
        && current.managed_source == snapshot.managed_source
}

fn sync_snapshot_current(current: &ProxyConfig, snapshot: &ProxyConfig) -> bool {
    sync_snapshot_for_platform(current, snapshot, cfg!(target_os = "android"))
}

fn sync_snapshot_for_platform(
    current: &ProxyConfig,
    snapshot: &ProxyConfig,
    android: bool,
) -> bool {
    let negotiated = snapshot
        .subscription
        .as_ref()
        .is_some_and(|s| negotiation::enabled(s, android));
    (!negotiated || current.revision == snapshot.revision)
        && subscription_snapshot_matches(current, snapshot)
}

fn unclassified_history(sub: &SubscriptionOptions) -> bool {
    sub.last_error_reason == Some(Reason::Unknown)
        || (sub.last_error_reason.is_none()
            && sub
                .last_error
                .as_ref()
                .is_some_and(|e| !e.trim().is_empty()))
}

pub(crate) fn require_routing_ready(config: &ProxyConfig) -> AppResult<()> {
    if config
        .subscription
        .as_ref()
        .is_some_and(|s| s.routing_state.is_some())
        || config
            .content
            .as_ref()
            .is_some_and(|v| v.get("_blocked_source").is_some())
    {
        return Err(AppError::invalid_argument(
            "节点已保存，路由尚未就绪，请同步后再试",
        ));
    }
    Ok(())
}

pub(crate) fn require_refresh_admitted(config: &ProxyConfig) -> AppResult<()> {
    if config
        .subscription
        .as_ref()
        .is_some_and(|sub| sub.pending_apply.is_some())
    {
        return Err(AppError {
            code: "subscription_local_recovery_pending",
            message: "上一次订阅应用结果尚未确认；未重新下载或提交配置".into(),
            details: None,
        });
    }
    if config
        .subscription
        .as_ref()
        .is_some_and(unclassified_history)
    {
        return Err(AppError {
            code: "subscription_local_recovery_pending",
            message: "上一次订阅结果无法确认".into(),
            details: None,
        });
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn refresh_guard_allows_latest_selection_but_rejects_superseded_source() {
    let mut current: ProxyConfig = serde_json::from_value(serde_json::json!({
        "id": "sample",
        "name": "Before",
        "position": 0,
        "createdAtUnixMs": 1,
        "updatedAtUnixMs": 1,
        "subscription": { "url": "https://example.invalid/source" }
    }))
    .unwrap();
    let fetched_against = current.clone();
    current
        .selections
        .insert("group".into(), "new-target".into());
    current.name = "After".into();
    current.revision += 1;
    assert!(subscription_snapshot_matches(&current, &fetched_against));

    current.subscription.as_mut().unwrap().url = "https://example.invalid/other".into();
    assert!(!subscription_snapshot_matches(&current, &fetched_against));
    current.subscription = fetched_against.subscription.clone();
    current.content = Some(serde_json::json!({ "outbounds": [] }));
    assert!(!subscription_snapshot_matches(&current, &fetched_against));
}

// Persist and return only host-owned constants. A diagnostic hint is never
// used as admission evidence; the typed phase comes from the failing owner.
fn safe_sync_diagnostic(reason: Reason, detail: &str) -> &'static str {
    match reason {
        Reason::SubscriptionRules => return "订阅规则更新失败",
        Reason::RuleTransport => return "规则集传输失败",
        Reason::RuleHttpTransient => return "规则集服务暂时不可用",
        Reason::RuleHttp => return "规则集响应无效",
        Reason::RuleConvert => return "规则集转换失败",
        Reason::RuleCompile => return "规则集编译失败",
        Reason::RulePublish => return "规则集保存失败",
        _ => {}
    }
    const HINTS: &[&str] = &[
        "rule_target_group_pruned",
        "rule_target_missing",
        "provider_missing",
        "rule_option",
        "rule_provider",
        "rule_kind",
        "no_usable_nodes",
        "Clash 配置 yaml_syntax",
        "未经条件请求验证的 304",
        "304",
        "plaintext Zero",
        "JSON 响应",
        "sing-box",
        "Surge",
        "URI",
        "HTML",
        "UTF-8",
        "响应编码",
        "上限",
        "损坏",
        "格式",
        "Clash 配置",
    ];
    HINTS
        .iter()
        .copied()
        .find(|hint| {
            detail.contains(match *hint {
                "Clash 配置 yaml_syntax" => "yaml_syntax",
                "未经条件请求验证的 304" => "未经条件请求验证",
                other => other,
            })
        })
        .unwrap_or("订阅更新未完成")
}

fn request_failure(
    error: znet_client_capabilities::network::RouteResolveError<AppError>,
    transport: Option<znet_client_capabilities::network::TransportFailure>,
) -> AppError {
    use znet_client_capabilities::network::RouteResolveError;
    use znet_client_core::capability::Error as CapabilityError;
    match error {
        RouteResolveError::Route(error) => main_failure(error, MainFailure::Route),
        RouteResolveError::Capability(CapabilityError::BudgetExceeded) => main_failure(
            AppError::invalid_argument("订阅响应超过大小上限，请精简订阅后重试"),
            MainFailure::BudgetExceeded,
        ),
        RouteResolveError::Capability(kind) => {
            use crate::models::proxy_config::ConnectStage;
            use znet_client_capabilities::network::{ConnectStage as Stage, TransportFailure};
            let failure = capability_failure(kind, transport);
            let connect_stage = match (failure, transport) {
                (MainFailure::TransportConnect, Some(TransportFailure::ConnectAt(stage))) => {
                    Some(match stage {
                        Stage::Refused => ConnectStage::Refused,
                        Stage::Unreachable => ConnectStage::Unreachable,
                        Stage::Tls => ConnectStage::Tls,
                        Stage::UnexpectedEof => ConnectStage::UnexpectedEof,
                    })
                }
                _ => None,
            };
            main_failure_with_stage(
                AppError::internal("订阅下载失败，未应用新配置"),
                failure,
                connect_stage,
            )
        }
    }
}

fn capability_failure(
    error: znet_client_core::capability::Error,
    transport: Option<znet_client_capabilities::network::TransportFailure>,
) -> MainFailure {
    use znet_client_capabilities::network::TransportFailure as T;
    use znet_client_core::capability::Error as E;
    match error {
        E::AdmissionDenied => MainFailure::AdmissionDenied,
        E::PermissionDenied => MainFailure::PermissionDenied,
        E::Disabled => MainFailure::Disabled,
        E::Busy => MainFailure::Busy,
        E::Revoked => MainFailure::Revoked,
        E::Expired => MainFailure::Expired,
        E::Deadline => MainFailure::Deadline,
        E::Cancelled => MainFailure::Cancelled,
        E::BudgetExceeded => MainFailure::BudgetExceeded,
        E::InvalidRequest => MainFailure::InvalidRequest,
        E::Transport => match transport {
            Some(T::Timeout) => MainFailure::TransportTimeout,
            Some(T::Connect | T::ConnectAt(_)) => MainFailure::TransportConnect,
            Some(T::ResponseBody) => MainFailure::TransportResponseBody,
            Some(T::Other) => MainFailure::TransportOther,
            None => MainFailure::Transport,
        },
    }
}

pub(super) fn main_failure(error: AppError, kind: MainFailure) -> AppError {
    main_failure_with_stage(error, kind, None)
}

fn main_failure_with_stage(
    mut error: AppError,
    kind: MainFailure,
    connect_stage: Option<crate::models::proxy_config::ConnectStage>,
) -> AppError {
    error.details = Some(serde_json::json!(SubscriptionDiagnostic::Main {
        kind,
        index: None,
        declaration: None,
        connect_stage,
        group: None,
        node_issues: None,
    }));
    error
}

fn sync_failure(
    state: &AppState,
    token: &crate::state::sync_registry::SyncToken,
    snapshot: &ProxyConfig,
    mut error: AppError,
    initial: bool,
    guard: Option<&ProfileOperationGuard>,
    generation: u64,
    reason: Reason,
    download: Option<MainDownload>,
) -> AppResult<SyncProxyConfigOutcome> {
    if matches!(
        error.code,
        "config_apply_uncertain" | "subscription_local_recovery_pending" | "conflict"
    ) {
        return Err(error);
    }
    // The same guarded write owns both the broad reason and its safe detail.
    // A retry reads this revision back; never attach progress or a prior error.
    let detail = error.details.take().and_then(|mut value| {
        if reason == Reason::ProviderHttp {
            value = value.get_mut("diagnostic")?.take();
        }
        serde_json::from_value::<SubscriptionDiagnostic>(value).ok()
    });
    error.details = Some(serde_json::json!({"reason":reason}));
    error.message = safe_sync_diagnostic(reason, &error.message).into();
    let now = now_unix_ms();
    let recorded = state.db().update_guarded_profile_tx(
        token.config_id(),
        guard,
        Some(generation),
        |cfg| {
            if !token.is_valid() || !sync_snapshot_current(cfg, snapshot) {
                return Ok(false);
            }
            if let Some(sub) = cfg.subscription.as_mut() {
                sub.last_checked_at_unix_ms = Some(now);
                if sub.routing_state.is_some() {
                    sub.routing_state = Some(RoutingState::Blocked);
                }
                sub.last_error = Some(error.message.clone());
                sub.last_error_reason = Some(reason);
                sub.last_error_detail = detail;
                sub.restrict_diagnostic_context();
                sub.last_main_download = download;
            }
            cfg.updated_at_unix_ms = now;
            Ok(true)
        },
    )?;
    if let Some(saved) = recorded {
        state.sync_memory_from_db()?;
        // Only this attempt's committed failure can confirm a retryable placeholder.
        if initial
            && saved.content.is_none()
            && !saved.is_managed()
            && saved.subscription.as_ref().is_some_and(|s| {
                s.pending_apply.is_none() && s.last_error.as_deref().is_some_and(|m| !m.is_empty())
            })
        {
            return Ok(SyncProxyConfigOutcome {
                config: redact_for_ui(saved),
                content_updated: false,
                rule_sets_updated: 0,
                apply_outcome: None,
            });
        }
    } else {
        return Err(AppError::conflict(
            "proxy_config",
            token.config_id(),
            "配置状态已变化，请核对",
        ));
    }
    Err(error)
}

fn is_active_config(state: &AppState, id: &str) -> AppResult<bool> {
    Ok(state.get_app_config()?.active_proxy_config_id.as_deref() == Some(id))
}

fn next_position(state: &AppState) -> AppResult<u32> {
    let configs = state.get_proxy_configs()?;
    Ok(configs
        .iter()
        .map(|c| c.position)
        .max()
        .map(|m| m.saturating_add(1))
        .unwrap_or(0))
}

fn new_config_id() -> String {
    let mut bytes = [0u8; 12];
    let _ = getrandom::fill(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("cfg-{hex}")
}

fn validate_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err(AppError::invalid_argument(
            "configuration name must be 1..=256 characters",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_secret(
    secret: Option<crate::models::proxy_config::SubscriptionSecret>,
) -> AppResult<Option<crate::models::proxy_config::SubscriptionSecret>> {
    match secret {
        Some(secret) if secret.0.len() > 4096 || secret.0.trim().is_empty() => Err(
            AppError::invalid_argument("订阅解密密码不能为空或超过长度限制"),
        ),
        any => Ok(any),
    }
}

fn validate_http_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(AppError::invalid_argument(
            "subscription URL must start with http:// or https://",
        ));
    }
    if trimmed.len() > 8192 {
        return Err(AppError::invalid_argument(
            "subscription URL exceeds maximum length",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_interval(secs: u64) -> AppResult<()> {
    if secs != 0 && secs < 60 {
        return Err(AppError::invalid_argument(
            "updateIntervalSecs must be 0 (manual) or at least 60 seconds",
        ));
    }
    Ok(())
}

fn normalize_optional_string(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn builtin_agent(ua: &str) -> Option<BuiltinAgent> {
    match ua {
        "Clash.Meta" => Some(BuiltinAgent::ClashMeta),
        "mihomo/1.19.28" => Some(BuiltinAgent::Mihomo),
        "clash-verge/v2.2.3" => Some(BuiltinAgent::ClashVerge),
        "sing-box/1.11.0" => Some(BuiltinAgent::SingBox),
        "v2rayN/7.0" => Some(BuiltinAgent::V2ray),
        "Shadowrocket/2099" => Some(BuiltinAgent::Shadowrocket),
        "Surge/5" => Some(BuiltinAgent::Surge),
        DEFAULT_USER_AGENT => Some(BuiltinAgent::Zero),
        COMBO_USER_AGENT => Some(BuiltinAgent::ZeroCombo),
        _ => None,
    }
}

// A validator belongs to the exact request identity that produced it. In
// particular, never validate an old negotiated response as the mobile default.
fn validators_for_agent<'a>(
    previous: Option<&str>,
    current: &str,
    saved: &'a Validators,
    empty: &'a Validators,
) -> &'a Validators {
    if previous == Some(current) {
        saved
    } else {
        empty
    }
}

// Existing desktop policy. Explicit UA and format have a single candidate.
fn retry_agent(status: u16, empty: bool, attempted: usize, count: usize) -> bool {
    attempted < count
        && (matches!(status, 204 | 400 | 403 | 406 | 415 | 422) || (status == 200 && empty))
}

fn subscription_user_agents(sub: &SubscriptionOptions, android: bool) -> Vec<String> {
    const CLASH: &str = "Clash.Meta";
    const MIHOMO: &str = "mihomo/1.19.28";
    const SING_BOX: &str = "sing-box/1.11.0";
    const V2RAY: &str = "v2rayN/7.0";
    const SURGE: &str = "Surge/5";
    const ROCKET: &str = "Shadowrocket/2099";
    const FALLBACK: &[&str] = &[
        CLASH,
        MIHOMO,
        "clash-verge/v2.2.3",
        SING_BOX,
        V2RAY,
        ROCKET,
        DEFAULT_USER_AGENT,
    ];
    if let Some(manual) = sub
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|ua| !ua.is_empty())
    {
        return vec![manual.to_owned()];
    }
    if sub.format != SubscriptionFormat::Auto {
        return vec![(sub.format == SubscriptionFormat::ClashYaml)
            .then_some(CLASH)
            .unwrap_or(DEFAULT_USER_AGENT)
            .to_owned()];
    }
    let url = sub.url.to_ascii_lowercase();
    let key = |name: &str| {
        reqwest::Url::parse(&url)
            .ok()
            .is_some_and(|u| u.query_pairs().any(|(k, _)| k == name))
    };
    let preferred = if url.contains("sing-box") || url.contains("singbox") || key("sb") {
        SING_BOX
    } else if url.contains("v2ray") || key("b64") {
        V2RAY
    } else if url.contains("shadowrocket") {
        ROCKET
    } else if url.contains("surge") {
        SURGE
    } else {
        CLASH
    };
    let mut agents = Vec::new();
    let cached = sub
        .last_resolved_user_agent
        .as_deref()
        // Source edits invalidate the body digest and validators together.
        .filter(|_| !android || sub.content_sha256.is_some())
        .filter(|ua| *ua == SURGE || FALLBACK.contains(ua) || (android && *ua == COMBO_USER_AGENT));
    // On Android URL hints may retain a legacy candidate, never promote it
    // ahead of the fixed cold order. A valid cached identity alone goes first.
    let android_first = [
        DEFAULT_USER_AGENT,
        COMBO_USER_AGENT,
        CLASH,
        MIHOMO,
        SING_BOX,
    ];
    for ua in cached
        .into_iter()
        .chain(android.then_some(android_first).into_iter().flatten())
        .chain((!android).then_some(preferred))
        .chain(FALLBACK.iter().copied())
        .chain((android && preferred == SURGE).then_some(SURGE))
    {
        if !agents.iter().any(|existing| existing == ua) {
            agents.push(ua.to_owned());
        }
    }
    agents
}

fn validate_json_content(content: &Value) -> AppResult<()> {
    if !content.is_object() {
        return Err(AppError::invalid_argument(
            "proxy configuration content must be a JSON object",
        ));
    }
    Ok(())
}

pub fn parse_imported_config_text(raw: &str) -> AppResult<Value> {
    crate::configuration::material::parse_config_content_with_options(raw, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::proxy_config::{
        ProfileOperationKind as Kind, ProfileOperationStatus as Status,
    };
    use crate::models::route_editor::{RouteRuleRow, SaveRoutesInput};
    use serde_json::json;

    #[test]
    fn main_policy_rejects_a_superseded_revision() {
        let snapshot: ProxyConfig = serde_json::from_value(json!({
            "id":"serial", "name":"sample", "position":0, "revision":2,
            "createdAtUnixMs":1, "updatedAtUnixMs":1, "subscription":{"url":""}
        }))
        .unwrap();
        let mut current = snapshot.clone();
        assert!(sync_snapshot_for_platform(&current, &snapshot, true));
        current.revision += 1;
        assert!(!sync_snapshot_for_platform(&current, &snapshot, true));
        assert!(sync_snapshot_for_platform(&current, &snapshot, false));
    }

    #[test]
    fn main_policy_android_order_cache_and_manual_override() {
        let mut sub: SubscriptionOptions =
            serde_json::from_value(json!({"url":"sing-box"})).unwrap();
        let default = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));
        let first = [
            default,
            COMBO_USER_AGENT,
            "Clash.Meta",
            "mihomo/1.19.28",
            "sing-box/1.11.0",
            "clash-verge/v2.2.3",
            "v2rayN/7.0",
            "Shadowrocket/2099",
        ];
        sub.user_agent = Some("  ".into());
        assert!(negotiation::enabled(&sub, true));
        assert!(!negotiation::enabled(&sub, false));
        assert_eq!(subscription_user_agents(&sub, true), first);
        for hint in ["v2ray", "shadowrocket", "singbox", ""] {
            sub.url = hint.into();
            assert_eq!(subscription_user_agents(&sub, true), first);
        }
        sub.url = "surge".into();
        let surge = subscription_user_agents(&sub, true);
        assert_eq!(surge[..first.len()], first);
        assert_eq!(surge.last().unwrap(), "Surge/5");
        sub.url = "sing-box".into();
        sub.last_resolved_user_agent = Some("Surge/5".into());
        // A stale UA without its source digest must not influence the next request.
        assert_eq!(subscription_user_agents(&sub, true), first);
        sub.content_sha256 = Some("0".repeat(64));
        let android = subscription_user_agents(&sub, true);
        let desktop = subscription_user_agents(&sub, false);
        assert_eq!(
            desktop,
            [
                "Surge/5",
                "sing-box/1.11.0",
                "Clash.Meta",
                "mihomo/1.19.28",
                "clash-verge/v2.2.3",
                "v2rayN/7.0",
                "Shadowrocket/2099",
                default
            ]
        );
        assert_eq!(android[0], "Surge/5");
        assert_eq!(android[1..], first);
        assert_eq!(android.len(), desktop.len() + 1);
        assert_eq!(negotiation::identity_budget(&android), desktop.len());
        sub.last_resolved_user_agent = Some("Clash.Meta".into());
        let refresh = subscription_user_agents(&sub, true);
        assert_eq!(refresh.len(), first.len());
        assert_eq!(&refresh[..3], ["Clash.Meta", default, COMBO_USER_AGENT]);
        let saved = Validators {
            etag: Some("tag".into()),
            last_modified: Some("date".into()),
        };
        let empty = Validators::default();
        for (index, ua) in refresh.iter().enumerate() {
            let bound =
                validators_for_agent(sub.last_resolved_user_agent.as_deref(), ua, &saved, &empty);
            assert_eq!(bound.etag.is_some(), index == 0);
            assert_eq!(bound.last_modified.is_some(), index == 0);
        }
        sub.last_resolved_user_agent = Some("unknown".into());
        assert_eq!(subscription_user_agents(&sub, true), first);
        for format in [
            SubscriptionFormat::Auto,
            SubscriptionFormat::ClashYaml,
            SubscriptionFormat::ZeroBase64Json,
            SubscriptionFormat::Uri,
        ] {
            sub.format = format;
            sub.user_agent = Some("  manual  ".into());
            assert!(!negotiation::enabled(&sub, true));
            for android in [true, false] {
                assert_eq!(subscription_user_agents(&sub, android), ["manual"]);
            }
            sub.user_agent = None;
            if format != SubscriptionFormat::Auto {
                assert!(!negotiation::enabled(&sub, true));
                let expected = if format == SubscriptionFormat::ClashYaml {
                    "Clash.Meta"
                } else {
                    default
                };
                assert_eq!(subscription_user_agents(&sub, true), [expected]);
                assert_eq!(subscription_user_agents(&sub, false), [expected]);
            }
        }
    }

    #[test]
    fn main_policy_combo_is_one_versioned_identity_with_isolated_validators() {
        let expected = format!("{DEFAULT_USER_AGENT} (Android; Clash.Meta; mihomo; sing-box)");
        assert_eq!(COMBO_USER_AGENT, expected);
        let value = reqwest::header::HeaderValue::from_str(COMBO_USER_AGENT).unwrap();
        assert_eq!(value.to_str().unwrap(), expected);
        assert_eq!(json!(builtin_agent(COMBO_USER_AGENT)), "zero_combo");
        let mut sub: SubscriptionOptions = serde_json::from_value(json!({
            "url":"", "contentSha256":"a", "lastResolvedUserAgent":COMBO_USER_AGENT
        }))
        .unwrap();
        let agents = subscription_user_agents(&sub, true);
        assert_eq!(
            &agents[..3],
            [COMBO_USER_AGENT, DEFAULT_USER_AGENT, "Clash.Meta"]
        );
        assert_eq!(agents.iter().filter(|s| *s == COMBO_USER_AGENT).count(), 1);
        assert!(!subscription_user_agents(&sub, false).contains(&expected));
        let saved = Validators {
            etag: Some("tag".into()),
            last_modified: Some("date".into()),
        };
        let empty = Validators::default();
        for previous in [COMBO_USER_AGENT, DEFAULT_USER_AGENT] {
            for current in &agents {
                let bound = validators_for_agent(Some(previous), current, &saved, &empty);
                assert_eq!(bound.etag.is_some(), previous == current);
                assert_eq!(bound.last_modified.is_some(), previous == current);
            }
        }
        sub.content_sha256 = None;
        assert_eq!(subscription_user_agents(&sub, true)[0], DEFAULT_USER_AGENT);
        sub.user_agent = Some(expected.clone());
        assert!(!negotiation::enabled(&sub, true));
        assert_eq!(subscription_user_agents(&sub, true), [expected]);
    }

    #[test]
    fn main_policy_no_duplicate_or_unbounded_negotiation() {
        for status in 100..=599 {
            for empty in [false, true] {
                let compatible = (status == 200 && empty) || matches!(status, 204 | 406 | 415);
                assert_eq!(
                    negotiation::compatible_status(status),
                    matches!(status, 204 | 406 | 415)
                );
                assert_eq!(
                    retry_agent(status, empty, 1, 7),
                    compatible || matches!(status, 400 | 403 | 422)
                );
                assert!(!retry_agent(status, empty, 1, 1));
                assert!(!retry_agent(status, empty, 7, 7));
            }
        }
    }

    #[test]
    fn main_policy_closed_diagnostics_prefer_authoritative_failure() {
        use znet_client_capabilities::network::TransportFailure as T;
        use znet_client_core::capability::Error as E;
        for (error, transport, expected) in [
            (E::Deadline, Some(T::Timeout), "deadline"),
            (E::Cancelled, Some(T::Connect), "cancelled"),
            (E::Expired, None, "expired"),
            (E::Transport, None, "transport"),
            (E::Transport, Some(T::Timeout), "transport_timeout"),
            (E::Transport, Some(T::Connect), "transport_connect"),
            (
                E::Transport,
                Some(T::ResponseBody),
                "transport_response_body",
            ),
            (E::Transport, Some(T::Other), "transport_other"),
        ] {
            let failure = main_failure(
                AppError::internal("private-marker"),
                capability_failure(error, transport),
            );
            let saved: SubscriptionDiagnostic =
                serde_json::from_value(failure.details.unwrap()).unwrap();
            assert_eq!(json!(saved), json!({"source":"main", "kind":expected}));
        }
        assert_eq!(builtin_agent(DEFAULT_USER_AGENT), Some(BuiltinAgent::Zero));
        assert_eq!(builtin_agent("private-marker"), None);
        let detail = json!({
            "builtinAgent":"zero", "attempts":1,
            "source":{"parsedFormat":"zero_base64_json", "base64Wrapped":true}
        });
        let typed: MainDownload = serde_json::from_value(detail.clone()).unwrap();
        assert_eq!(json!(typed), detail);
        assert!(serde_json::from_value::<MainDownload>(json!({"url":"private-marker"})).is_err());
        assert!(
            serde_json::from_value::<MainDownload>(json!({"builtinAgent":"private-marker"}))
                .is_err()
        );
        assert!(serde_json::from_value::<MainDownload>(json!({"source":{
            "parsedFormat":"auto", "base64Wrapped":false}}))
        .is_err());
    }

    #[test]
    fn node_conversion_sqlite_preserves_primary_and_advisory_separately() {
        let input = "proxies: [{name: A, type: socks5, server: example.invalid, port: 1080},{name: PRIVATE, type: socks5, server: example.invalid, port: 0}]";
        for (suffix, primary) in [
            ("proxy-groups: [{name: G, proxies: [A]}]", "advisory"),
            (
                "proxy-groups: [{name: G, proxies: [A], include-all: false}]",
                "nodes",
            ),
            (
                "proxy-groups: [{name: G, proxies: [A, PRIVATE]}]",
                "group_pruned",
            ),
            ("rules: ['MATCH,PRIVATE']", "rule_target_missing"),
        ] {
            let (parsed, issue) = subscription_parser::parse_remote_inventory(
                &format!("{input}\n{suffix}"),
                SubscriptionFormat::Auto,
                true,
                vec![],
            )
            .unwrap();
            let error = issue.unwrap();
            let advisory = primary == "advisory";
            assert_eq!(parsed.content.get("_blocked_source").is_none(), advisory);
            let mut cfg: ProxyConfig = serde_json::from_value(json!({
                "id":"fixture", "name":"fixture", "revision":1,"createdAtUnixMs":1, "updatedAtUnixMs":1,
                "subscription":{"url":"https://example.invalid/fixture"}
            })).unwrap();
            let sub = cfg.subscription.as_mut().unwrap();
            sub.node_warning =
                advisory_node_warning(&parsed.content, &error, Reason::SubscriptionParse);
            assert_eq!(sub.node_warning.is_some(), advisory);
            assert!(advisory_node_warning(&parsed.content, &error, Reason::ProviderHttp).is_none());
            if !advisory {
                inventory::record_warning(sub, error, Reason::SubscriptionParse);
            }
            cfg.content = Some(parsed.content);
            let state = AppState::with_test_configs(Default::default(), vec![cfg], None);
            let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
            let visible = get(&reopened, "fixture").unwrap();
            assert_eq!(require_routing_ready(&visible).is_ok(), advisory);
            assert!(reopened.get_active_proxy_config().unwrap().is_none());
            let receipt = json!(visible);
            assert!(!receipt.to_string().contains("PRIVATE"));
            let sub = &receipt["subscription"];
            assert_eq!(sub["routingState"] == "blocked", !advisory);
            let detail = &sub[if advisory {
                "nodeWarning"
            } else {
                "lastErrorDetail"
            }];
            assert_eq!(
                detail["node_issues"]["disposition"],
                if advisory { "advisory" } else { "blocking" }
            );
            assert_eq!(
                detail["node_issues"]["rows"],
                json!([{"source":"main","protocol":"socks5","reason":"endpoint","count":1}])
            );
            match primary {
                "group_pruned" => assert_eq!(detail["group"]["cause"], "member_reference"),
                "rule_target_missing" => assert_eq!(detail["index"], 1),
                _ => assert_eq!(detail["kind"]["nodes"]["invalid"], 1),
            }
        }
    }

    #[test]
    fn node_conversion_unknown_extension_preserves_existing_diagnostic() {
        let base =
            json!({"source":"main","kind":{"nodes":{"unsupported":0,"invalid":1,"duplicate":0}}});
        let row = json!({"source":"main","protocol":"socks5","reason":"endpoint","count":1});
        let stats = json!({"disposition":"blocking","dynamic":true,"relay":false,"provider":false,"ambiguous":false,"duplicates":false,"rows":[row],"other":0});
        let roundtrip = |v| json!(serde_json::from_value::<SubscriptionDiagnostic>(v).unwrap());
        assert_eq!(roundtrip(base.clone()), base);
        for (pointer, value) in [
            ("/dynamic", json!("PRIVATE")),
            ("/rows", json!([])),
            ("/rows", json!([row, row])),
            ("/rows/0/count", json!(65536)),
            ("/rows/0/count", json!(0)),
            ("/rows/0/count", json!(2)),
            ("/rows/0/protocol", json!("PRIVATE")),
            ("/rows/0/source", json!("PRIVATE")),
            ("/rows/0/reason", json!("PRIVATE")),
            ("/disposition", json!("advisory")),
            ("/other", json!(1)),
        ] {
            let mut invalid = stats.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            let mut raw = base.clone();
            raw["node_issues"] = invalid;
            assert_eq!(roundtrip(raw), base);
        }
    }

    #[test]
    fn connect_stage_is_optional_and_restricted_to_main_downloads() {
        let legacy = json!({"source":"main","kind":"transport_connect"});
        let roundtrip =
            |value| json!(serde_json::from_value::<SubscriptionDiagnostic>(value).unwrap());
        assert_eq!(roundtrip(legacy.clone()), legacy);
        for value in [
            json!(null),
            json!(true),
            json!(1),
            json!(["tls"]),
            json!({"tls":null}),
            json!("dns"),
            json!("PRIVATE"),
        ] {
            let mut bad = legacy.clone();
            bad["connect_stage"] = value;
            assert_eq!(roundtrip(bad), legacy);
        }
        for base in [
            json!({"source":"main","kind":"transport_timeout"}),
            json!({"source":"main","kind":"transport_connect","index":1}),
        ] {
            let mut bad = base.clone();
            bad["connect_stage"] = json!("tls");
            assert_eq!(roundtrip(bad), base);
        }
        let mut staged = legacy.clone();
        staged["connect_stage"] = json!("refused");
        let config: ProxyConfig = serde_json::from_value(json!({
            "id":"fixture", "name":"fixture", "revision":1,
            "createdAtUnixMs":1, "updatedAtUnixMs":1,
            "subscription":{"url":"", "lastErrorReason":"provider_download",
                "lastErrorDetail":staged, "nodeWarning":staged}
        }))
        .unwrap();
        let sub = &json!(config)["subscription"];
        assert_eq!(sub["lastErrorDetail"], legacy);
        assert_eq!(sub["nodeWarning"], legacy);
        let rule = json!({"source":"rules","index":1,"total":1,"failure":"transport"});
        let mut row = json!(config);
        row["subscription"]["lastErrorDetail"] = rule.clone();
        row["subscription"]["lastErrorDetail"]["connect_stage"] = json!("PRIVATE");
        let restored: ProxyConfig = serde_json::from_value(row.clone()).unwrap();
        assert_eq!(json!(restored)["subscription"]["lastErrorDetail"], rule);
        row["subscription"]["lastErrorDetail"]["unexpected"] = json!(true);
        assert!(serde_json::from_value::<ProxyConfig>(row).is_err());
    }

    #[test]
    fn connect_stage_survives_failure_receipt_and_sqlite_reopen() {
        use znet_client_capabilities::network::{
            ConnectStage, RouteResolveError, TransportFailure,
        };
        use znet_client_core::capability::Error as E;
        for (stage, name) in [
            (ConnectStage::Refused, "refused"),
            (ConnectStage::Unreachable, "unreachable"),
            (ConnectStage::Tls, "tls"),
            (ConnectStage::UnexpectedEof, "unexpected_eof"),
        ] {
            let transport = Some(TransportFailure::ConnectAt(stage));
            let deadline = request_failure(RouteResolveError::Capability(E::Deadline), transport);
            assert_eq!(
                deadline.details,
                Some(json!({"source":"main","kind":"deadline"}))
            );
            let mut failure =
                request_failure(RouteResolveError::Capability(E::Transport), transport);
            failure.message = "PRIVATE".into();
            let cfg: ProxyConfig = serde_json::from_value(json!({
                "id":"fixture", "name":"fixture", "revision":1,
                "createdAtUnixMs":1, "updatedAtUnixMs":1, "subscription":{"url":"https://fixture.invalid/"}
            })).unwrap();
            let state = AppState::with_test_configs(Default::default(), vec![cfg], None);
            let snapshot = state.get_proxy_config("fixture").unwrap().unwrap();
            let token = state.sync_registry().try_begin("fixture").unwrap();
            let receipt = sync_failure(
                &state,
                &token,
                &snapshot,
                failure,
                true,
                None,
                0,
                Reason::SubscriptionDownload,
                None,
            )
            .unwrap();
            assert!(!receipt.content_updated);
            let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
            for row in [
                receipt.config,
                get(&reopened, "fixture").unwrap(),
                list(&reopened).unwrap().remove(0),
            ] {
                let data = json!(row);
                assert!(!data.to_string().contains("PRIVATE"));
                assert_eq!(
                    data["subscription"]["lastErrorReason"],
                    "subscription_download"
                );
                assert_eq!(
                    data["subscription"]["lastErrorDetail"],
                    json!({
                        "source":"main", "kind":"transport_connect", "connect_stage":name
                    })
                );
            }
        }
    }

    #[test]
    fn group_diagnostic_strict_roundtrip_and_old_record_fallback() {
        let legacy = json!({"source":"main","kind":"group_pruned"});
        let roundtrip = |v| json!(serde_json::from_value::<SubscriptionDiagnostic>(v).unwrap());
        assert_eq!(roundtrip(legacy.clone()), legacy);
        for group in [
            json!(null),
            json!([]),
            json!({}),
            json!({"cause":"PRIVATE"}),
            json!({"cause":"graph_group","raw":"PRIVATE"}),
            json!({"cause":"group_type","group_index":65536}),
            json!({"cause":"name","group_index":0}),
            json!({"cause":"member_empty","group_index":1}),
            json!({"cause":"member_type","group_index":1,"member_index":0}),
            json!({"cause":"member_reference","group_index":1,"member_index":"PRIVATE"}),
            json!({"cause":"count","declared_groups":5,"converted_groups":5}),
            json!({"cause":"alignment","group_index":3,"declared_groups":3,"converted_groups":1,"binding":"include"}),
            json!({"cause":"alignment","group_index":1,"declared_groups":1,"converted_groups":0,"binding":"PRIVATE"}),
        ] {
            let mut payload = legacy.clone();
            payload["group"] = group;
            assert_eq!(roundtrip(payload), legacy);
        }
        for mut old in [
            json!({"source":"main","kind":"parse"}),
            json!({"source":"main","kind":"group_pruned","index":2}),
        ] {
            let expected = old.clone();
            old["group"] = json!({"cause":"graph_group"});
            assert_eq!(roundtrip(old), expected);
        }
        let mut extended = legacy.clone();
        extended["group"] = json!({"cause":"name","group_index":65535});
        assert_eq!(roundtrip(extended.clone()), extended);
        let row: ProxyConfig = serde_json::from_value(json!({
            "id":"fixture", "name":"fixture", "createdAtUnixMs":1, "updatedAtUnixMs":1,
            "subscription":{"url":"","lastErrorReason":"subscription_download","lastErrorDetail":extended,"nodeWarning":extended}
        })).unwrap();
        let sub = &json!(row)["subscription"];
        assert_eq!(sub["lastErrorDetail"], legacy);
        assert_eq!(sub["nodeWarning"], legacy);
    }

    #[test]
    fn group_diagnostic_blocked_sqlite_preview_cannot_compose() {
        let source = "proxies: [{name: A, type: socks5, server: example.invalid, port: 1080}]
proxy-groups: [{name: G, proxies: [H,A]}, {name: H, proxies: [A,PRIVATE]}]
rules: ['MATCH,G']";
        let mut cfg: ProxyConfig = serde_json::from_value(json!({
            "id":"fixture", "name":"fixture", "revision":1,"createdAtUnixMs":1, "updatedAtUnixMs":1,
            "subscription":{"url":"https://example.invalid/fixture"}
        }))
        .unwrap();
        let parse = |s: &str| {
            subscription_parser::parse_remote_inventory(s, SubscriptionFormat::Auto, true, vec![])
                .unwrap()
        };
        let (parsed, issue) = parse(source);
        let mut ready = cfg.clone();
        cfg.content = Some(parsed.content);
        inventory::record_warning(
            cfg.subscription.as_mut().unwrap(),
            issue.unwrap(),
            Reason::SubscriptionParse,
        );
        let state = AppState::with_test_configs(Default::default(), vec![cfg], None);
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let visible = get(&reopened, "fixture").unwrap();
        let receipt = json!(visible);
        let sub = &receipt["subscription"];
        assert_eq!(sub["routingState"], "blocked");
        assert_eq!(sub["lastErrorReason"], "subscription_parse");
        assert_eq!(
            sub["lastErrorDetail"],
            json!({"source":"main","kind":"group_pruned","group":{"cause":"member_reference","group_index":2,"member_index":2}})
        );
        assert!(!receipt.to_string().contains("PRIVATE"));
        assert!(receipt["content"].get("_blocked_source").is_none());
        assert_eq!(
            receipt["content"]["outbound_groups"][0]["outbounds"],
            json!(["H", "A"])
        );
        assert!(reopened.get_active_proxy_config().unwrap().is_none());
        assert!(require_routing_ready(&visible).is_err());
        assert!(compose::build_runtime_config(
            &Default::default(),
            &visible,
            reopened.db().data_dir(),
            None
        )
        .is_err());
        let (full, issue) = parse(&source.replace(",PRIVATE", ""));
        assert!(issue.is_none());
        ready.content = Some(full.content);
        let bundle = compose::build_runtime_config(
            &Default::default(),
            &ready,
            reopened.db().data_dir(),
            None,
        )
        .unwrap();
        compose::validate_kernel_candidate(&bundle).unwrap();
        assert_eq!(
            bundle.kernel_config["outbound_groups"],
            receipt["content"]["outbound_groups"]
        );
        assert_eq!(bundle.kernel_config["route"]["final"]["outbound"], "G");
        assert!(reopened.get_active_proxy_config().unwrap().is_none());
    }

    #[test]
    fn declaration_diagnostic_preserves_legacy_and_drops_invalid_extensions() {
        let base = json!({"source":"main","kind":"rule_provider_format","index":4});
        let roundtrip = |v| json!(serde_json::from_value::<SubscriptionDiagnostic>(v).unwrap());
        assert_eq!(roundtrip(base.clone()), base);
        let valid = json!({"stage":"declaration","format_class":"declared_domain_set","behavior_class":"ipcidr"});
        for field in ["stage", "format_class", "behavior_class"] {
            let mut bad = valid.clone();
            bad[field] = json!("PRIVATE");
            let mut incomplete = valid.clone();
            incomplete.as_object_mut().unwrap().remove(field);
            for value in [bad, incomplete] {
                let mut payload = base.clone();
                payload["declaration"] = value;
                assert_eq!(roundtrip(payload), base);
            }
        }
        for class in ["domain", "omitted_or_empty"] {
            let mut payload = base.clone();
            payload["declaration"] = valid.clone();
            payload["declaration"]["behavior_class"] = json!(class);
            assert_eq!(roundtrip(payload), base);
        }
        let mut payload = base.clone();
        payload["declaration"] = valid.clone();
        payload["declaration"]["extra"] = json!("PRIVATE");
        assert_eq!(roundtrip(payload), base);
        for mut old in [
            json!({"source":"main","kind":"rule_provider_behavior","index":4}),
            json!({"source":"main","kind":"rule_provider_format","index":0}),
            json!({"source":"main","kind":"rule_provider_format"}),
        ] {
            let expected = old.clone();
            old["declaration"] = valid.clone();
            assert_eq!(roundtrip(old), expected);
        }
    }

    #[test]
    fn declaration_diagnostic_survives_blocked_save_and_failure_receipt() {
        let input = "proxies: [{name: N, type: socks5, server: example.invalid, port: 443}]
proxy-groups: [{name: G, proxies: [N]}]
rule-providers: {R: {behavior: domain, format: PRIVATE}}
rules: ['DOMAIN,a.invalid,G','DOMAIN,b.invalid,G','DOMAIN,c.invalid,G','RULE-SET,R,G','MATCH,G']";
        let expected = json!({"source":"main", "kind":"rule_provider_format", "index":4,
            "declaration":{"stage":"declaration", "format_class":"unknown_token", "behavior_class":"domain"}});
        let check = |config: &Value| {
            let sub = &config["subscription"];
            assert_eq!(sub["lastErrorReason"], "subscription_parse");
            assert_eq!(sub["lastErrorDetail"], expected);
            assert!(!config.to_string().contains("PRIVATE"));
            assert!(config["content"].get("_blocked_source").is_none());
        };
        for blocked in [true, false] {
            let mut cfg: ProxyConfig = serde_json::from_value(json!({
                "id":"sample", "name":"sample", "position":0, "revision":1,
                "createdAtUnixMs":1, "updatedAtUnixMs":1,
                "subscription":{"url":"https://example.invalid/fixture"}
            }))
            .unwrap();
            if blocked {
                let (parsed, issue) = subscription_parser::parse_remote_inventory(
                    input,
                    SubscriptionFormat::Auto,
                    true,
                    vec![],
                )
                .unwrap();
                cfg.content = Some(parsed.content);
                inventory::record_warning(
                    cfg.subscription.as_mut().unwrap(),
                    issue.unwrap(),
                    Reason::SubscriptionParse,
                );
                assert!(require_routing_ready(&cfg).is_err());
            }
            let state = AppState::with_test_configs(Default::default(), vec![cfg], None);
            if !blocked {
                let failure =
                    subscription_parser::parse_remote_content(input, SubscriptionFormat::Auto)
                        .unwrap_err();
                let snapshot = state.get_proxy_config("sample").unwrap().unwrap();
                let token = state.sync_registry().try_begin("sample").unwrap();
                let receipt = sync_failure(
                    &state,
                    &token,
                    &snapshot,
                    failure,
                    true,
                    None,
                    0,
                    Reason::SubscriptionParse,
                    None,
                )
                .unwrap();
                assert!(!receipt.content_updated);
                check(&json!(receipt)["config"]);
            }
            let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
            let config = get(&reopened, "sample").unwrap();
            check(&json!(config));
            if blocked {
                assert!(require_routing_ready(&config).is_err());
                let content = config.content.unwrap();
                assert_eq!(content["outbound_groups"].as_array().unwrap().len(), 1);
                assert!(content.get("route").is_none());
            }
        }
    }

    #[tokio::test]
    async fn subscription_failure_drops_untrusted_diagnostics_before_commit() {
        let state = AppState::default();
        let saved = add_subscription(&state, offline_subscription(), None)
            .await
            .unwrap()
            .config;
        let mut error = AppError::invalid_argument("私密 private-marker route");
        error.details = Some(json!({"nested":["private-marker"]}));
        let id = &saved.id;
        let token = state.sync_registry().try_begin(id).unwrap();
        let rejected = sync_failure(
            &state,
            &token,
            &saved,
            error,
            false,
            None,
            0,
            Reason::SubscriptionCandidate,
            None,
        )
        .unwrap_err();
        assert!(!serde_json::to_string(&rejected)
            .unwrap()
            .contains("private-marker"));
        assert_eq!(
            rejected.details.as_ref().unwrap()["reason"],
            "subscription_candidate"
        );
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let sub = reopened
            .get_proxy_config(id)
            .unwrap()
            .unwrap()
            .subscription
            .unwrap();
        assert_eq!(sub.last_error_reason, Some(Reason::SubscriptionCandidate));
        assert!(sub.last_error_detail.is_none());
        assert_eq!(sub.last_error.as_deref(), Some("订阅更新未完成"));
        let item = batch_sync_result(id.clone(), Err(rejected)).unwrap_err();
        assert_eq!(item.status, "failed");
        assert!(item.name.is_empty());
        assert_eq!(item.message, "订阅更新未完成，请核对");
    }

    #[tokio::test]
    async fn cancelled_initial_sync_reports_the_single_saved_row() {
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, TcpListener};
        let state = AppState::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut input = offline_subscription();
        input.url = format!("http://{}/", listener.local_addr().unwrap());
        input.use_proxy = Some(false);
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            assert!(stream.read(&mut request).unwrap() > 0);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
        });
        let cancel = |id: &str, stage| {
            if matches!(stage, SubscriptionSyncStage::ParsingConfig) {
                assert!(state.runtime_apply_lock().try_lock().is_ok());
                state.sync_registry().cancel(id);
            }
        };
        let error = add_subscription(&state, input, Some(&cancel))
            .await
            .unwrap_err();
        server.join().unwrap();
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let rows = list(&reopened).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].content.is_none());
        assert!(rows[0].subscription.as_ref().unwrap().last_error.is_none());
        let details = error.details.unwrap();
        assert_eq!(details["savedConfigId"], rows[0].id);
        assert_eq!(details["savedConfigStage"], "sync");
    }

    #[tokio::test]
    async fn subscription_guard_rejects_stale_selection_and_clears_history_on_source_change() {
        let state = AppState::default();
        let saved = add_subscription(&state, offline_subscription(), None)
            .await
            .unwrap()
            .config;
        let id = &saved.id;
        let mut guard = ProfileOperationGuard {
            expected_selection_generation: None,
            expected_url: None,
            expected_revision: saved.revision,
            expected_active_id: None,
            recover_empty: false,
        };
        let select = |g| set_active_guarded(&state, Some(id.clone()), Some(g));
        let error = select(&guard).await.unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert_eq!(error.details.unwrap()["reason"], "config_empty");
        let flight = state.sync_registry().try_begin(id).unwrap();
        assert_eq!(select(&guard).await.unwrap_err().code, "conflict");
        drop(flight);
        guard.recover_empty = true;
        assert_eq!(
            state
                .db()
                .guarded_profile(id, &guard)
                .unwrap()
                .subscription
                .unwrap()
                .last_error_reason,
            Some(Reason::SubscriptionDownload)
        );
        update(&state, serde_json::from_value(json!({
            "id":id,"expectedRevision":saved.revision,"subscription":{"url":"https://example.invalid/new"}
        })).unwrap()).await.unwrap();
        assert_eq!(
            state.db().guarded_profile(id, &guard).unwrap_err().code,
            "conflict"
        );
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let current = get(&reopened, id).unwrap();
        let sub = current.subscription.unwrap();
        assert!(sub.last_error.is_none() && sub.last_error_reason.is_none());
        guard.expected_revision = current.revision;
        assert_eq!(
            reopened.db().guarded_profile(id, &guard).unwrap_err().code,
            "conflict"
        );
    }

    #[tokio::test]
    async fn initial_failure_requires_this_attempts_verified_empty_row() {
        let state = AppState::default();
        let result = add_subscription(&state, offline_subscription(), None)
            .await
            .unwrap();
        assert!(result.config.content.is_none());
        assert!(result.apply_outcome.is_none());
        assert!(result
            .config
            .subscription
            .as_ref()
            .unwrap()
            .last_error
            .is_some());
        let id = &result.config.id;
        assert_eq!(
            sync_subscription(&state, id).await.unwrap_err().code,
            "managed_proxy_lost"
        );
        let snapshot = state.get_proxy_config(id).unwrap().unwrap();
        let token = state.sync_registry().try_begin(id).unwrap();
        for code in [
            "config_apply_uncertain",
            "subscription_local_recovery_pending",
        ] {
            let error = AppError {
                code,
                message: "pending".into(),
                details: Some(json!({"status":"pending"})),
            };
            let error = sync_failure(
                &state,
                &token,
                &snapshot,
                error,
                true,
                None,
                0,
                Reason::SubscriptionDownload,
                None,
            )
            .unwrap_err();
            let error = after_save(error, id, "sync");
            assert_eq!(error.code, code);
            assert_eq!(
                error.details,
                Some(json!({"status":"pending", "savedConfigId":id, "savedConfigStage":"sync"}))
            );
        }
        state.sync_registry().cancel(id);
        assert!(sync_failure(
            &state,
            &token,
            &snapshot,
            AppError::internal("cancelled"),
            true,
            None,
            0,
            Reason::SubscriptionDownload,
            None,
        )
        .is_err());
        assert_eq!(get(&state, id).unwrap().revision, snapshot.revision);
        assert_eq!(list(&state).unwrap().len(), 1);
    }

    fn offline_subscription() -> AddSubscriptionInput {
        serde_json::from_value(json!({
            "name": "Synthetic", "url": "https://example.invalid/sub", "useProxy": true
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn final_owner_local_generation_validation_and_lost_switch_delivery() {
        let state = AppState::default();
        let input = |activate| CreateProxyConfigInput {
            name: "private-marker".into(),
            content: sample_json("node"),
            activate,
            preserve_rules: None,
            dns_preference: None,
        };
        let mut invalid = input(false);
        invalid.content["outbounds"][2]["protocol"]["type"] = json!("invalid-protocol");
        assert!(create(&state, invalid).await.is_err());
        let (row, _) = create(&state, input(false)).await.unwrap();
        assert!(state.get_active_proxy_config().unwrap().is_none());
        let id = "0123456789abcdef0123456789abcdef";
        let op = state
            .db()
            .begin_operation(Some(id.into()), Kind::Switch)
            .unwrap();
        let result = set_active_tracked(&state, Some(row.id.clone()), None, op.as_ref()).await;
        finish_operation(&state, op.as_ref(), result, |r| Some(r)).unwrap();
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let receipt = reopened.db().operation_status(id).unwrap().unwrap();
        assert_eq!(receipt.status, Status::Published);
        assert_eq!(
            serde_json::to_value(receipt).unwrap(),
            json!({"operationId":id,"kind":"switch","status":"published"})
        );
        assert!(reopened
            .db()
            .begin_operation(Some(id.into()), Kind::Switch)
            .is_err());
        assert_eq!(
            create_guarded(&reopened, input(true), 0)
                .await
                .unwrap_err()
                .code,
            "conflict"
        );
        assert_eq!(reopened.db().load_all().unwrap().proxy_configs.len(), 1);
        assert_eq!(
            reopened.get_active_proxy_config().unwrap().unwrap().id,
            row.id
        );
    }

    #[tokio::test]
    async fn final_owner_managed_delete_does_not_remove_new_revision() {
        let state = AppState::default();
        let mut row: ProxyConfig = serde_json::from_value(json!({
            "id":"managed-a", "name":"sample", "createdAtUnixMs":1,"updatedAtUnixMs":1,
            "managedSource":{"pluginId":"p", "providerId":"x", "remoteSubscriptionId":"r"}
        }))
        .unwrap();
        state
            .db()
            .upsert_proxy_config(&mut row, None, false)
            .unwrap();
        state.sync_memory_from_db().unwrap();
        let other = AppState::open_in_dir(state.db().data_dir()).unwrap();
        other
            .db()
            .update_proxy_config_tx(&row.id, |_| Ok(true))
            .unwrap();
        assert!(remove_managed_config(&state, None, &row.id, "p", || Ok(()))
            .await
            .is_err());
        state.sync_memory_from_db().unwrap();
        assert!(
            remove_managed_config(&state, None, &row.id, "foreign", || Ok(()))
                .await
                .is_err()
        );
        remove_managed_config(&state, None, &row.id, "p", || Ok(()))
            .await
            .unwrap();
        assert!(state.get_proxy_configs().unwrap().is_empty());
    }

    #[tokio::test]
    async fn final_owner_stale_inactive_delete_preserves_concurrent_edit() {
        let state = AppState::default();
        let (row, _) = create(
            &state,
            CreateProxyConfigInput {
                name: "sample".into(),
                content: sample_json("node"),
                activate: false,
                preserve_rules: None,
                dns_preference: None,
            },
        )
        .await
        .unwrap();
        let other = AppState::open_in_dir(state.db().data_dir()).unwrap();
        other
            .db()
            .update_proxy_config_tx(&row.id, |cfg| {
                cfg.name = "new".into();
                Ok(true)
            })
            .unwrap();
        let request = RemoveProxyConfigInput {
            id: row.id,
            expected_active: Some(false),
            expected_revision: Some(row.revision),
            replacement_id: None,
            expected_replacement_revision: None,
        };
        assert!(remove(&state, request).await.is_err());
        assert_eq!(other.db().load_all().unwrap().proxy_configs[0].name, "new");
    }

    #[test]
    fn final_owner_projection_covers_dns_path() {
        let row: ProxyConfig = serde_json::from_value(json!({
            "id":"a","name":"a","createdAtUnixMs":1,"updatedAtUnixMs":1,
            "subscription":{"url":"https://example.invalid", "lastError":"private-marker"},
            "ruleSets":[{"tag":"r","name":"r","source":{"kind":"local"},"lastError":"private-marker"}]
        })).unwrap();
        let wire = serde_json::to_value(redact_for_ui(row)).unwrap();
        assert!(!wire.to_string().contains("private-marker"));
        assert_eq!(wire["subscription"]["lastErrorReason"], "unknown");
    }

    #[tokio::test]
    async fn replacement_reserves_target_and_checks_preview_before_switch() {
        let state = AppState::default();
        let input = |activate| CreateProxyConfigInput {
            name: "sample".into(),
            content: sample_json("node"),
            activate,
            preserve_rules: None,
            dns_preference: None,
        };
        let (old, _) = create(&state, input(true)).await.unwrap();
        let (next, _) = create(&state, input(false)).await.unwrap();
        let request = |revision| RemoveProxyConfigInput {
            id: old.id.clone(),
            expected_active: Some(true),
            expected_revision: Some(old.revision),
            replacement_id: Some(next.id.clone()),
            expected_replacement_revision: Some(revision),
        };
        let token = state.sync_registry().try_begin(&next.id).unwrap();
        assert_eq!(
            remove(&state, request(next.revision))
                .await
                .unwrap_err()
                .code,
            "conflict"
        );
        drop(token);
        assert_eq!(
            remove(&state, request(next.revision + 1))
                .await
                .unwrap_err()
                .code,
            "conflict"
        );
        assert_eq!(state.get_active_proxy_config().unwrap().unwrap().id, old.id);
        assert_eq!(state.db().load_all().unwrap().proxy_configs.len(), 2);
        remove(&state, request(next.revision)).await.unwrap();
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        assert_eq!(
            reopened.get_active_proxy_config().unwrap().unwrap().id,
            next.id
        );
        assert!(reopened.get_proxy_config(&old.id).unwrap().is_none());
    }

    async fn check_blocked_attempt(state: &AppState, id: &str, op: &Receipt) {
        let observer = |_: &str, _| panic!("unexpected download");
        let error = match op.kind {
            Kind::Refresh => {
                let result =
                    sync_tracked(state, id, Some(&observer), None, None, Some(op), false).await;
                finish_operation(state, Some(op), result, |r| r.apply_outcome.as_ref())
                    .err()
                    .unwrap()
            }
            Kind::Switch => {
                let result = set_active_tracked(state, Some(id.into()), None, Some(op)).await;
                finish_operation(state, Some(op), result, |r| Some(r))
                    .err()
                    .unwrap()
            }
        };
        assert_eq!(error.code, "conflict");
        assert_eq!(
            state
                .db()
                .operation_status(&op.operation_id)
                .unwrap()
                .unwrap()
                .status,
            Status::Failed
        );
    }

    #[test]
    fn ledger_uncertain_outcomes_are_not_admission_rejections() {
        use runtime_apply::ApplyStatus;
        let state = AppState::default();
        let db = state.db();
        let mut n = 0;
        let mut check = |result: AppResult<ApplyOutcome>, expected| {
            n += 1;
            let op = db
                .begin_operation(Some(format!("{n:032x}")), Kind::Refresh)
                .unwrap()
                .unwrap();
            let result = finish_operation(&state, Some(&op), result, |r| Some(r));
            assert!(!matches!(&result, Err(e) if e.code == "conflict"));
            assert_eq!(
                db.operation_status(&op.operation_id)
                    .unwrap()
                    .unwrap()
                    .status,
                expected
            );
        };
        for (code, reason, expected) in [
            (
                "config_apply_uncertain",
                Reason::SubscriptionDownload,
                Status::Unknown,
            ),
            (
                "subscription_local_recovery_pending",
                Reason::SubscriptionDownload,
                Status::Unknown,
            ),
            ("internal", Reason::Unknown, Status::Unknown),
            ("download", Reason::SubscriptionDownload, Status::Failed),
        ] {
            check(
                Err(AppError {
                    code,
                    message: String::new(),
                    details: Some(json!({"reason":reason})),
                }),
                expected,
            );
        }
        let mut apply = ApplyOutcome::not_submitted(ApplyTrigger::SubscriptionUpdated, None, "");
        for status in [
            ApplyStatus::Unknown,
            ApplyStatus::InProgress,
            ApplyStatus::Failed,
        ] {
            apply.status = status;
            apply.config_revision = Some("1".into());
            check(Ok(apply.clone()), Status::Unknown);
        }
        apply.config_revision = None;
        check(Ok(apply), Status::Failed);
    }

    #[tokio::test]
    async fn ledger_other_writer_blocks_after_registration_without_new_unknown() {
        use crate::models::proxy_config::SubscriptionApplyPending;
        for pending in [true, false] {
            let state = AppState::default();
            let saved = add_subscription(&state, offline_subscription(), None)
                .await
                .unwrap()
                .config;
            let db = state.db();
            let attempts = [Kind::Refresh, Kind::Switch].map(|kind| {
                let key = if kind == Kind::Refresh { 1 } else { 2 };
                db.begin_operation(Some(format!("{key:032x}")), kind)
                    .unwrap()
                    .unwrap()
            });
            let other = AppState::open_in_dir(db.data_dir()).unwrap();
            other
                .db()
                .update_proxy_config_tx(&saved.id, |row| {
                    let sub = row.subscription.as_mut().unwrap();
                    if pending {
                        sub.pending_apply = Some(SubscriptionApplyPending {
                            candidate_revision: saved.revision + 2,
                            started_at_unix_ms: 1,
                        });
                    } else {
                        sub.last_error_reason = None;
                        sub.last_error_detail = None;
                        sub.last_error = Some("history".into());
                    }
                    Ok(true)
                })
                .unwrap();
            let before = other.db().load_all().unwrap();
            check_blocked_attempt(&state, &saved.id, &attempts[0]).await;
            state.sync_memory_from_db().unwrap();
            check_blocked_attempt(&state, &saved.id, &attempts[1]).await;
            let after = other.db().load_all().unwrap();
            assert!(before.proxy_configs == after.proxy_configs);
            assert!(before.app_config == after.app_config);
            assert_eq!(
                db.admitted_profile(&saved.id, None).unwrap_err().code,
                "subscription_local_recovery_pending"
            );
        }
    }

    #[tokio::test]
    async fn ledger_blocked_requests_never_exhaust_unknown_slots() {
        let state = AppState::default();
        let saved = add_subscription(&state, offline_subscription(), None)
            .await
            .unwrap()
            .config;
        let db = state.db();
        let old = db
            .begin_operation(Some(format!("{:032x}", 0)), Kind::Switch)
            .unwrap()
            .unwrap();
        let marker = crate::models::app_config::PendingProxyConfigActivation {
            target_id: saved.id.clone(),
            target_revision: saved.revision,
            started_at_unix_ms: 1,
        };
        db.compare_exchange_pending_activation(None, Some(marker.clone()))
            .unwrap();
        state.sync_memory_from_db().unwrap();
        // The same error after reservation must remain unknown.
        let lost = runtime_apply::require_no_pending_activation(&state.get_app_config().unwrap());
        assert!(finish_operation(&state, Some(&old), lost, |_| None).is_err());
        for n in 1..=257 {
            let kind = if n <= 255 {
                Kind::Refresh
            } else {
                Kind::Switch
            };
            let op = db
                .begin_operation(Some(format!("{n:032x}")), kind)
                .unwrap()
                .unwrap();
            check_blocked_attempt(&state, &saved.id, &op).await;
        }
        let reopened = AppState::open_in_dir(db.data_dir()).unwrap();
        assert!(
            reopened
                .get_app_config()
                .unwrap()
                .pending_proxy_config_activation
                == Some(marker)
        );
        assert!(get(&reopened, &saved.id).unwrap() == saved);
        assert_eq!(
            reopened
                .db()
                .operation_status(&old.operation_id)
                .unwrap()
                .unwrap()
                .status,
            Status::Unknown
        );
        assert!(reopened
            .db()
            .begin_operation(Some(old.operation_id), Kind::Refresh)
            .is_err());
    }

    #[tokio::test]
    async fn global_intent_blocks_scheduler_unguarded_sync_and_rule_updates_before_fetch() {
        let state = AppState::default();
        let mut input = offline_subscription();
        input.enabled = true;
        input.update_interval_secs = 60;
        let saved = add_subscription(&state, input, None).await.unwrap().config;
        let id = &saved.id;
        assert_eq!(
            collect_due_config_ids(&state, u64::MAX).unwrap(),
            vec![id.clone()]
        );
        state
            .db()
            .compare_exchange_pending_activation(
                None,
                Some(crate::models::app_config::PendingProxyConfigActivation {
                    target_id: id.clone(),
                    target_revision: saved.revision,
                    started_at_unix_ms: 1,
                }),
            )
            .unwrap();
        let state = AppState::open_in_dir(state.db().data_dir()).unwrap();
        assert!(collect_due_config_ids(&state, u64::MAX).unwrap().is_empty());
        let observer = |_: &str, _| panic!("unexpected download");
        for error in [
            sync_subscription_observed(&state, id, Some(&observer), None, None)
                .await
                .unwrap_err(),
            update_all_rule_sets(&state, id).await.unwrap_err(),
            update_rule_set(&state, id, "rule").await.unwrap_err(),
        ] {
            assert_eq!(error.code, "config_apply_uncertain");
        }
        assert_eq!(get(&state, id).unwrap(), saved);
    }

    #[tokio::test]
    async fn pending_activation_blocks_initial_writes_before_sync_or_selection() {
        let state = AppState::default();
        let input = |activate| CreateProxyConfigInput {
            name: "Synthetic".into(),
            content: sample_json("node"),
            preserve_rules: None,
            dns_preference: None,
            activate,
        };
        let (old, _) = create(&state, input(true)).await.unwrap();
        let intent = crate::models::app_config::PendingProxyConfigActivation {
            target_id: old.id.clone(),
            target_revision: old.revision,
            started_at_unix_ms: now_unix_ms(),
        };
        state
            .db()
            .compare_exchange_pending_activation(None, Some(intent))
            .unwrap();
        state.sync_memory_from_db().unwrap();
        let error = create(&state, input(true)).await.unwrap_err();
        assert_eq!(error.code, "config_apply_uncertain");
        assert!(error.details.is_none());
        assert_eq!(list(&state).unwrap().len(), 1);
        let error = add_subscription(&state, offline_subscription(), None)
            .await
            .unwrap_err();
        assert_eq!(error.code, "config_apply_uncertain");
        assert!(error.details.is_none());
        assert_eq!(list(&state).unwrap().len(), 1);
        assert!(create(&state, input(false)).await.unwrap().1.is_none());
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        assert_eq!(list(&reopened).unwrap().len(), 2);
        assert_eq!(
            reopened.get_active_proxy_config().unwrap().unwrap().id,
            old.id
        );
    }

    #[tokio::test]
    async fn two_hop_import_save_and_reopen_preserve_transit_before_landing() {
        let clash = r#"
proxies:
  - { name: hop1, type: socks5, server: 192.0.2.10, port: 1080 }
  - { name: hop2, type: socks5, server: 192.0.2.11, port: 1081, dialer-proxy: hop1 }
proxy-groups:
  - { name: selected, type: select, proxies: [hop2] }
rules: ['MATCH,selected']
"#;
        let singbox = json!({"outbounds": [
            {"tag": "hop1", "type": "socks", "server": "192.0.2.10", "server_port": 1080},
            {"tag": "hop2", "type": "socks", "server": "192.0.2.11", "server_port": 1081, "detour": "hop1"}
        ], "route": {"final": "hop2"}}).to_string();
        for source in [clash, singbox.as_str()] {
            let state = AppState::default();
            let (saved, outcome) = import(
                &state,
                ImportProxyConfigInput {
                    name: "Synthetic two hop".into(),
                    content: Some(source.into()),
                    path: None,
                    preserve_rules: true,
                    dns_preference: None,
                    activate: false,
                },
            )
            .await
            .unwrap();
            assert!(
                outcome.is_none(),
                "importing inactive material must not apply a runtime"
            );
            let content = saved.content.as_ref().unwrap();
            let relay = content["outbound_groups"]
                .as_array()
                .unwrap()
                .iter()
                .find(|group| group["tag"] == "hop2")
                .unwrap();
            assert_eq!(relay["type"], "relay");
            let chain = relay["proxies"].as_array().unwrap();
            assert_eq!(chain.len(), 2);
            assert_eq!(chain[0], "hop1");
            let leaf = chain[1].as_str().unwrap();
            assert_ne!(leaf, "hop1");
            assert_ne!(leaf, "hop2");
            let landing = content["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .find(|outbound| outbound["tag"] == leaf)
                .unwrap();
            assert_eq!(landing["protocol"]["server"], "192.0.2.11");
            let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
            assert_eq!(get(&state, &saved.id).unwrap().content, saved.content);
            assert_eq!(get(&reopened, &saved.id).unwrap().content, saved.content);
            assert!(reopened.get_active_proxy_config().unwrap().is_none());
        }
    }

    fn sample_json(outbound_tag: &str) -> Value {
        json!({
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } },
                { "tag": "block", "protocol": { "type": "block" } },
                { "tag": outbound_tag, "protocol": { "type": "socks5", "server": "127.0.0.1", "port": 1080 } }
            ],
            "outbound_groups": [
                { "tag": "Proxy", "type": "selector", "outbounds": [outbound_tag, "direct"] }
            ],
            "route": {
                "rule_sets": [],
                "rules": [],
                "final": { "type": "route", "outbound": "Proxy" }
            }
        })
    }

    #[tokio::test]
    async fn inactive_removal_and_last_config_removal_work_offline_without_kernel() {
        let state = AppState::default();
        let (cfg_a, _) = create(
            &state,
            CreateProxyConfigInput {
                preserve_rules: None,
                dns_preference: None,
                name: "Config A".into(),
                content: sample_json("node-a"),
                activate: true,
            },
        )
        .await
        .unwrap();
        let (cfg_b, _) = create(
            &state,
            CreateProxyConfigInput {
                preserve_rules: None,
                dns_preference: None,
                name: "Config B".into(),
                content: sample_json("node-b"),
                activate: false,
            },
        )
        .await
        .unwrap();

        assert_eq!(
            state
                .get_app_config()
                .unwrap()
                .active_proxy_config_id
                .as_deref(),
            Some(cfg_a.id.as_str())
        );

        // Delete inactive B -> active A untouched.
        let outcome_b = remove(
            &state,
            RemoveProxyConfigInput {
                expected_replacement_revision: None,
                expected_revision: None,
                expected_active: None,
                id: cfg_b.id.clone(),
                replacement_id: None,
            },
        )
        .await
        .unwrap();
        assert!(!outcome_b.was_active);
        assert_eq!(outcome_b.next_active_id.as_deref(), Some(cfg_a.id.as_str()));

        // Delete last remaining active A -> active_proxy_config_id becomes None.
        let outcome_a = remove(
            &state,
            RemoveProxyConfigInput {
                expected_replacement_revision: None,
                expected_revision: None,
                expected_active: None,
                id: cfg_a.id.clone(),
                replacement_id: None,
            },
        )
        .await
        .unwrap();
        assert!(outcome_a.was_active);
        assert_eq!(outcome_a.next_active_id, None);
        assert_eq!(state.get_app_config().unwrap().active_proxy_config_id, None);
        assert!(list(&state).unwrap().is_empty());
    }

    #[tokio::test]
    async fn routes_belong_directly_to_each_proxy_config_and_never_bleed_across_configs() {
        let state = AppState::default();
        let (cfg_a, _) = create(
            &state,
            CreateProxyConfigInput {
                preserve_rules: None,
                dns_preference: None,
                name: "Config A".into(),
                content: sample_json("node-a"),
                activate: true,
            },
        )
        .await
        .unwrap();
        let (cfg_b, _) = create(
            &state,
            CreateProxyConfigInput {
                preserve_rules: None,
                dns_preference: None,
                name: "Config B".into(),
                content: sample_json("node-b"),
                activate: false,
            },
        )
        .await
        .unwrap();

        let save_res = crate::configuration::route_editor::save(
            &state,
            SaveRoutesInput {
                config_id: cfg_a.id.clone(),
                expected_revision: cfg_a.revision,
                rules: vec![RouteRuleRow {
                    id: "r1".into(),
                    enabled: true,
                    rule: json!({
                        "condition": { "type": "domain", "values": ["example.com"] },
                        "action": { "type": "route", "outbound": "direct" }
                    }),
                    placement: Default::default(),
                }],
                final_action: json!({ "type": "route", "outbound": "Proxy" }),
                attach_builtin_rule_set_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(save_res.revision, cfg_a.revision + 1);

        let snap_a = crate::configuration::route_editor::snapshot(&state, &cfg_a.id).unwrap();
        let snap_b = crate::configuration::route_editor::snapshot(&state, &cfg_b.id).unwrap();
        assert_eq!(snap_a.rules.len(), 1);
        assert_eq!(snap_b.rules.len(), 0);
    }

    #[tokio::test]
    async fn default_provider_sync_preserves_last_valid_groups_after_rejected_update() {
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, TcpListener};
        let state = AppState::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let input = serde_json::from_value(json!({
            "name": "Synthetic", "url": format!("http://{}/", listener.local_addr().unwrap())
        }))
        .unwrap();
        // An empty provider inventory still dispatches to ProviderSource::resolve.
        let serve = |target: &'static str, dependency: &'static str| {
            let listener = listener.try_clone().unwrap();
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 4096];
                assert!(stream.read(&mut request).unwrap() > 0);
                let body = format!(
                    "proxy-providers: {{}}\n\
                     proxies: [{{name: sample, type: socks5, server: example.invalid, port: 1080}}]\n\
                     proxy-groups: [{{name: group, type: select, proxies: [sample]{dependency}}}]\n\
                     rules: ['DOMAIN-SUFFIX,example.invalid,group', 'MATCH,{target}']\n"
                );
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nETag: sample\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            })
        };
        let server = serve("group", "");
        let cfg = add_subscription(&state, input, None).await.unwrap().config;
        server.join().unwrap();
        let sub = cfg.subscription.as_ref().unwrap();
        assert_eq!(sub.node_count, Some(1));
        // No dependent provider requests, so the main ETag remains reusable.
        assert_eq!(sub.etag.as_deref(), Some("sample"));
        let content = cfg.content.as_ref().unwrap();
        assert_eq!(
            content["outbound_groups"][0]["outbounds"],
            json!(["sample"])
        );
        assert_eq!(content["route"]["final"]["outbound"], "group");
        assert_eq!(content["route"]["rules"].as_array().unwrap().len(), 1);

        let server = serve("private-marker", "");
        let error = sync_subscription(&state, &cfg.id).await.unwrap_err();
        server.join().unwrap();
        assert_eq!(error.code, "invalid_argument");
        assert!(error.message.contains("rule_target_missing"));
        assert!(!serde_json::to_string(&error)
            .unwrap()
            .contains("private-marker"));
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let saved = reopened.get_proxy_config(&cfg.id).unwrap().unwrap();
        assert_eq!(saved.content, cfg.content);
        let saved_sub = saved.subscription.unwrap();
        assert_eq!(saved_sub.last_error, Some(error.message));
        assert!(saved_sub.content_sha256 == sub.content_sha256);

        let server = serve("group", ", use: [private-marker]");
        let error = sync_subscription(&state, &cfg.id).await.unwrap_err();
        server.join().unwrap();
        assert!(!error.message.contains("private-marker"));
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let saved = reopened.get_proxy_config(&cfg.id).unwrap().unwrap();
        assert_eq!(saved.content, cfg.content);
        let saved_sub = saved.subscription.unwrap();
        assert!(matches!(
            saved_sub.last_error_detail,
            Some(SubscriptionDiagnostic::Main {
                kind: MainFailure::ProviderMissing,
                ..
            })
        ));
        assert_eq!(saved_sub.last_error, Some(error.message));
        assert!(saved_sub.content_sha256 == sub.content_sha256);
    }

    #[tokio::test]
    async fn rule_policy_changes_invalidate_cached_subscription_without_replacing_content() {
        let state = AppState::default();
        let mut cfg = add_subscription(&state, offline_subscription(), None)
            .await
            .unwrap()
            .config;
        cfg.preserve_rules = None;
        cfg.content = Some(sample_json("node"));
        for (enabled, with_patch, changed) in [
            (true, false, false),
            (false, false, true),
            (true, true, true),
        ] {
            let sub = cfg.subscription.as_mut().unwrap();
            sub.etag = Some("synthetic".into());
            sub.last_modified = Some("synthetic".into());
            sub.content_sha256 = Some("0".repeat(64));
            sub.clash_rules_verified = cfg.preserve_rules.unwrap_or(true);
            let revision = cfg.revision;
            state
                .db()
                .upsert_proxy_config(&mut cfg, Some(revision), false)
                .unwrap();
            state.sync_memory_from_db().unwrap();
            let (_, outcome) = update(
                &state,
                UpdateProxyConfigInput {
                    id: cfg.id.clone(),
                    name: None,
                    content: None,
                    preserve_rules: Some(enabled),
                    dns_preference: None,
                    subscription: with_patch.then(|| serde_json::from_value(json!({})).unwrap()),
                    expected_revision: Some(cfg.revision),
                },
            )
            .await
            .unwrap();
            assert!(outcome.is_none());
            let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
            let saved = reopened.get_proxy_config(&cfg.id).unwrap().unwrap();
            assert_eq!(saved.preserve_rules, Some(enabled));
            assert_eq!(saved.content, cfg.content);
            let sub = saved.subscription.as_ref().unwrap();
            assert_eq!(sub.etag.is_none(), changed);
            assert_eq!(sub.last_modified.is_none(), changed);
            assert_eq!(sub.content_sha256.is_none(), changed);
            assert_eq!(sub.clash_rules_verified, !changed);
            cfg = saved;
        }
    }

    fn detachable_subscription() -> (AppState, u64) {
        let state = AppState::default();
        let now = now_unix_ms();
        let mut cfg = ProxyConfig {
            preserve_rules: None,
            id: "sub-detach-1".into(),
            name: "Sub".into(),
            position: 0,
            content: Some(sample_json("node-1")),
            subscription: Some(SubscriptionOptions {
                pending_apply: None,
                routing_state: None,
                node_warning: None,
                last_error_reason: None,
                last_error_detail: None,
                use_proxy: None,
                website_url: None,
                probe_after_update: None,
                send_device_id: None,
                fetch_site_icon: None,
                site_icon_data_url: None,
                last_resolved_user_agent: None,
                last_main_download: None,
                last_parsed_source: None,
                decrypt_secret: None,
                has_decrypt_secret: false,
                url: "https://example.invalid/sub".into(),
                enabled: true,
                update_interval_secs: 600,
                format: SubscriptionFormat::Auto,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                clash_rules_verified: false,
                last_updated_at_unix_ms: None,
                last_checked_at_unix_ms: None,
                last_error: None,
                node_count: Some(1),
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
            }),
            selections: BTreeMap::from([("Proxy".into(), "node-1".into())]),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
            capabilities: Default::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut cfg, None, false)
            .unwrap();
        state.sync_memory_from_db().unwrap();

        assert_eq!(
            collect_due_config_ids(&state, now + 700_000).unwrap(),
            vec!["sub-detach-1"]
        );
        (state, now)
    }

    #[test]
    fn switch_second_detach_rolls_back_pause_and_subscription_together() {
        for table in ["proxy_configs", "scheduler_state"] {
            let (state, now) = detachable_subscription();
            let id = "sub-detach-1";
            let pause = SchedulerRetryState {
                proxy_config_id: id.into(),
                failed_attempts: 0,
                next_attempt_at_unix_ms: i64::MAX as u64,
                updated_at_unix_ms: now,
            };
            state.db().save_scheduler_state(&pause).unwrap();
            let conn = rusqlite::Connection::open(state.db().db_path()).unwrap();
            let action = if table == "proxy_configs" {
                "UPDATE"
            } else {
                "DELETE"
            };
            conn.execute_batch(&format!(
                "CREATE TRIGGER interrupt BEFORE {action} ON {table}
                 BEGIN SELECT RAISE(ABORT, 'interrupted'); END;"
            ))
            .unwrap();
            assert!(detach_subscription(&state, id).is_err());
            let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
            let row = reopened.get_proxy_config(id).unwrap().unwrap();
            assert!(row.subscription.unwrap().enabled);
            assert_eq!(
                reopened.db().load_scheduler_states().unwrap().get(id),
                Some(&pause)
            );
            assert!(collect_due_config_ids(&reopened, now + 700_000)
                .unwrap()
                .is_empty());
        }
    }

    #[tokio::test]
    async fn switch_second_batch_download_is_not_unknown() {
        let state = AppState::default();
        let id = add_subscription(&state, offline_subscription(), None)
            .await
            .unwrap()
            .config
            .id;
        let error = sync_subscription(&state, &id).await.unwrap_err();
        assert_eq!(
            error.details.as_ref().unwrap()["reason"],
            "subscription_download"
        );
        let failed = batch_sync_result(id, Err(error)).unwrap_err();
        let (pending, _) = detachable_subscription();
        pending
            .db()
            .update_proxy_config_tx("sub-detach-1", |row| {
                row.subscription.as_mut().unwrap().last_error_reason = Some(Reason::Unknown);
                Ok(true)
            })
            .unwrap();
        let result = sync_subscription(&pending, "sub-detach-1").await;
        let unknown = batch_sync_result("sub-detach-1".into(), result).unwrap_err();
        let receipt = json!(SyncAllOutcome {
            total: 3,
            succeeded: 1,
            failed: 2,
            errors: vec![failed, unknown],
        });
        assert_eq!(receipt["errors"][0]["status"], "failed");
        assert_eq!(receipt["errors"][1]["status"], "unknown");
    }

    #[test]
    fn switch_second_batch_apply_requires_finalized_rejection() {
        use runtime_apply::ApplyStatus;
        let (state, _) = detachable_subscription();
        let cfg = state.get_proxy_config("sub-detach-1").unwrap().unwrap();
        let check = |status, revision| {
            let mut apply = ApplyOutcome::not_submitted(
                ApplyTrigger::SubscriptionUpdated,
                Some(cfg.id.clone()),
                "private-marker",
            );
            apply.status = status;
            apply.config_revision = revision;
            let result = SyncProxyConfigOutcome {
                config: cfg.clone(),
                content_updated: false,
                rule_sets_updated: 0,
                apply_outcome: Some(apply),
            };
            batch_sync_result(cfg.id.clone(), Ok(result))
        };
        assert!(check(ApplyStatus::NotSubmitted, None).is_ok());
        let failed = check(ApplyStatus::Failed, None).unwrap_err();
        assert_eq!(failed.status, "failed");
        assert!(!json!(failed).to_string().contains("private-marker"));
        for status in [ApplyStatus::InProgress, ApplyStatus::Unknown] {
            assert_eq!(check(status, None).unwrap_err().status, "unknown");
        }
        let contradictory = check(ApplyStatus::Failed, Some("2".into())).unwrap_err();
        assert_eq!(contradictory.status, "unknown");
        for code in ["internal", "config_apply_uncertain", "config_apply_failed"] {
            let error = AppError {
                code,
                message: "private-marker".into(),
                details: Some(json!({"reason":"subscription_finalize_failed"})),
            };
            let item = batch_sync_result(cfg.id.clone(), Err(error)).unwrap_err();
            assert_eq!(item.status, "unknown");
        }
    }

    #[test]
    fn switch_second_replacement_rejection_cannot_carry_success_identity() {
        let mut outcome = ApplyOutcome::not_submitted(
            runtime_apply::ApplyTrigger::SwitchConfig,
            Some("target".into()),
            "",
        );
        outcome.status = runtime_apply::ApplyStatus::Failed;
        assert_eq!(
            check_switch(&outcome).unwrap_err().code,
            "config_apply_failed"
        );
        outcome.core_instance_id = Some("instance".into());
        assert_eq!(
            check_switch(&outcome).unwrap_err().code,
            "config_apply_uncertain"
        );
    }

    #[test]
    fn detach_subscription_preserves_content_and_stops_scheduling() {
        let (state, now) = detachable_subscription();
        let mut pause = SchedulerRetryState {
            proxy_config_id: "sub-detach-1".into(),
            failed_attempts: 0,
            next_attempt_at_unix_ms: i64::MAX as u64,
            updated_at_unix_ms: now,
        };
        state.db().save_scheduler_state(&pause).unwrap();

        let detached = detach_subscription(&state, "sub-detach-1").unwrap();
        pause.next_attempt_at_unix_ms = now + 60_000;
        state.db().save_scheduler_state(&pause).unwrap();
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        assert!(reopened.db().load_scheduler_states().unwrap().is_empty());
        let persisted = reopened.get_proxy_config(&detached.id).unwrap().unwrap();
        assert!(persisted.subscription.is_none());
        assert!(persisted.content.is_some());
        assert_eq!(persisted.selections, detached.selections);
        assert!(detached.subscription.is_none());
        assert!(detached.content.is_some());
        assert_eq!(
            detached.selections.get("Proxy").map(String::as_str),
            Some("node-1")
        );
        assert!(collect_due_config_ids(&state, now + 700_000)
            .unwrap()
            .is_empty());
    }

    fn parse_config_content(raw: &str) -> AppResult<Value> {
        crate::configuration::material::parse_config_content_with_options(raw, true)
    }

    #[tokio::test]
    async fn mieru_local_import_retains_complete_protocol_and_rejects_or_skips_invalid_nodes() {
        let valid = r#"
proxies:
  - { name: Mieru, type: mieru, server: 203.0.113.20, port: 8443, transport: TCP, username: demo, password: fixture-only, mtu: 1420 }
  - { name: MissingAuth, type: mieru, server: 203.0.113.21, port: 8443 }
  - { name: BadTransport, type: mieru, server: 203.0.113.22, port: 8443, transport: invalid, password: fixture-only }
  - { name: Unsupported, type: unknown-protocol, server: 203.0.113.23, port: 443 }
proxy-groups:
  - { name: Proxy, type: select, proxies: [Mieru, MissingAuth, BadTransport, Unsupported] }
rules: ['MATCH,Proxy']
"#;
        let state = AppState::default();
        let input = |source: &str| ImportProxyConfigInput {
            name: "Mieru fixture".into(),
            content: Some(source.into()),
            path: None,
            activate: false,
            preserve_rules: true,
            dns_preference: None,
        };
        let (profile, _) = import(&state, input(valid)).await.unwrap();
        let content = get(&state, &profile.id).unwrap().content.unwrap();
        assert_eq!(
            content["outbounds"][2],
            json!({"tag":"Mieru","protocol":{
                "type":"mieru", "server":"203.0.113.20", "port":8443, "transport":"tcp",
                "username":"demo", "password":"fixture-only", "mtu":1420,
            }})
        );
        assert_eq!(content["outbounds"].as_array().unwrap().len(), 3);
        assert_eq!(content["outbound_groups"][0]["outbounds"], json!(["Mieru"]));
        zero_config::RuntimeConfig::parse(&content.to_string()).unwrap();
        let rejected = valid.replace("port: 8443, transport: TCP", "port: 65536, transport: TCP");
        assert!(import(&state, input(&rejected)).await.is_err());
        assert_eq!(list(&state).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn local_import_projects_rules_without_discarding_source_and_persists_profile_dns() {
        let raw = json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.1", "port": 10808 },
                "protocol": { "type": "mixed" }
            }],
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } },
                { "tag": "node-1", "protocol": { "type": "socks5", "server": "1.1.1.1", "port": 1080 } }
            ],
            "route": {
                "rule_sets": [{ "tag": "cn", "type": "file", "path": "/tmp/cn.zrs", "format": "zrs" }],
                "rules": [{
                    "condition": { "type": "rule_set", "tag": "cn" },
                    "action": { "type": "route", "outbound": "direct" }
                }],
                "final": { "type": "route", "outbound": "node-1" }
            },
            "runtime": {
                "dns": {
                    "servers": {
                        "profile-dns": { "type": "udp", "host": "223.5.5.5", "port": 53 }
                    },
                    "default_server": "profile-dns"
                }
            }
        });
        use crate::models::proxy_config::ProxyDnsPreference;

        let state = AppState::default();
        let (saved, _) = import(
            &state,
            ImportProxyConfigInput {
                name: "Local Adv".into(),
                content: Some(raw.to_string()),
                path: None,
                activate: true,
                preserve_rules: false,
                dns_preference: Some(ProxyDnsPreference::UseProfile),
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.content.as_ref(), Some(&raw));
        assert_eq!(saved.preserve_rules, Some(false));
        assert_eq!(saved.dns_preference, ProxyDnsPreference::UseProfile);
        let (edited, _) = update(
            &state,
            UpdateProxyConfigInput {
                id: saved.id,
                name: Some("Renamed".into()),
                content: None,
                preserve_rules: None,
                dns_preference: None,
                subscription: None,
                expected_revision: Some(saved.revision),
            },
        )
        .await
        .unwrap();
        assert_eq!(edited.preserve_rules, Some(false));
        assert_eq!(edited.dns_preference, ProxyDnsPreference::UseProfile);
        let app = state.get_app_config().unwrap();
        let runtime =
            compose::build_runtime_config(&app, &edited, state.db().data_dir(), None).unwrap();
        let config = runtime.kernel_config;
        assert!(config.pointer("/route/rules/0").is_none());
        assert!(config.pointer("/route/rule_sets/0").is_none());
        assert!(config.pointer("/runtime/dns/servers/profile-dns").is_some());

        let invalid =
            json!({"outbounds":[], "route":{"final":{"type":"route","outbound":"missing"}}});
        let error = update(
            &state,
            UpdateProxyConfigInput {
                id: edited.id.clone(),
                content: Some(invalid),
                name: None,
                preserve_rules: None,
                dns_preference: None,
                subscription: None,
                expected_revision: Some(edited.revision),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert_eq!(get(&state, &edited.id).unwrap().content, Some(raw));

        let (updated, _) = update(
            &state,
            UpdateProxyConfigInput {
                id: edited.id,
                content: None,
                name: None,
                preserve_rules: None,
                dns_preference: Some(ProxyDnsPreference::UseClient),
                subscription: None,
                expected_revision: Some(edited.revision),
            },
        )
        .await
        .unwrap();
        assert_eq!(updated.dns_preference, ProxyDnsPreference::UseClient);
        assert_eq!(
            get(&state, &updated.id).unwrap().dns_preference,
            ProxyDnsPreference::UseClient
        );
    }

    #[test]
    fn local_clash_yaml_with_only_proxy_providers_returns_friendly_chinese_hint() {
        let yaml = r#"
proxy-providers:
  EdgePool:
    type: http
    url: "https://sub.example.com/edge?b64"
proxy-groups:
  - name: "Proxy"
    type: select
    use:
      - EdgePool
rules:
  - MATCH,Proxy
"#;
        let err = parse_config_content(yaml).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(
            err.message.contains("proxy-providers") && err.message.contains("远程订阅"),
            "expected friendly Chinese hint, got: {}",
            err.message
        );
        assert!(
            !err.message.contains("must be valid JSON"),
            "must not fall through to misleading JSON error: {}",
            err.message
        );
    }

    #[test]
    fn local_import_auto_detects_singbox_json_and_surge_ini() {
        use base64::{engine::general_purpose, Engine as _};

        let singbox_json = json!({
            "outbounds": [
                { "type": "direct", "tag": "direct" },
                {
                    "type": "vless",
                    "tag": "HK-Local-SB",
                    "server": "edge.example.com",
                    "server_port": 443,
                    "uuid": "11111111-2222-3333-4444-555555555555",
                    "tls": { "enabled": true, "server_name": "edge.example.com" }
                },
                { "type": "selector", "tag": "Proxy", "outbounds": ["HK-Local-SB", "direct"] }
            ],
            "route": { "final": "Proxy" }
        })
        .to_string();

        let parsed_sb = parse_config_content(&singbox_json).unwrap();
        assert_eq!(parsed_sb["outbounds"][2]["tag"], "HK-Local-SB");
        assert_eq!(parsed_sb["outbounds"][2]["protocol"]["type"], "vless");
        assert_eq!(parsed_sb["outbound_groups"][0]["tag"], "Proxy");
        zero_config::RuntimeConfig::parse(&parsed_sb.to_string())
            .expect("locally imported sing-box JSON must pass Zero Core RuntimeConfig::parse");

        // Base64-encoded sing-box JSON also imports locally.
        let sb_b64 = general_purpose::STANDARD.encode(singbox_json.as_bytes());
        let parsed_sb_b64 = parse_config_content(&sb_b64).unwrap();
        assert_eq!(parsed_sb_b64, parsed_sb);

        // Plaintext Surge INI (starting with `[General]` / `[Proxy]`) imports locally.
        let surge_ini = "\
[General]
loglevel = notify

[Proxy]
SG-Local = trojan, sg.example.com, 443, password=local-secret, sni=sg.example.com

[Proxy Group]
Proxy = select, SG-Local, DIRECT

[Rule]
FINAL,Proxy
";
        let parsed_surge = parse_config_content(surge_ini).unwrap();
        assert_eq!(parsed_surge["outbounds"][2]["tag"], "SG-Local");
        assert_eq!(parsed_surge["outbounds"][2]["protocol"]["type"], "trojan");
        assert_eq!(parsed_surge["outbound_groups"][0]["tag"], "Proxy");
        zero_config::RuntimeConfig::parse(&parsed_surge.to_string())
            .expect("locally imported Surge INI must pass Zero Core RuntimeConfig::parse");

        // Base64-encoded Surge INI also imports locally.
        let surge_b64 = general_purpose::STANDARD.encode(surge_ini.as_bytes());
        let parsed_surge_b64 = parse_config_content(&surge_b64).unwrap();
        assert_eq!(parsed_surge_b64, parsed_surge);

        // Zero native JSON still imports directly without alteration.
        let zero_native = json!({
            "inbounds": [],
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } }
            ],
            "route": { "final": { "type": "direct" } }
        });
        let parsed_zero = parse_config_content(&zero_native.to_string()).unwrap();
        assert_eq!(parsed_zero, zero_native);

        // A-09(a): Local import supports bounded Base64-encoded Zero native JSON.
        let zero_b64 = general_purpose::STANDARD.encode(zero_native.to_string().as_bytes());
        let parsed_zero_b64 = parse_config_content(&zero_b64).unwrap();
        assert_eq!(parsed_zero_b64, zero_native);

        // Non-Zero arbitrary Base64 JSON is still rejected.
        let non_zero_b64 = general_purpose::STANDARD.encode(br#"{"hello":"world"}"#);
        assert!(parse_config_content(&non_zero_b64).is_err());

        // Remote subscription boundary STILL strictly rejects plaintext Zero JSON.
        assert!(subscription_parser::parse_subscription_content(
            &zero_native.to_string(),
            SubscriptionFormat::Auto,
        )
        .is_err());

        // A-09(b): Local Clash YAML with inline proxies + unresolved proxy-providers MUST fail
        // with a friendly error instead of silently saving an unexpanded preliminary stub.
        let mixed_clash_yaml = r#"
proxies:
  - name: "Inline-HK"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-providers:
  RemotePool:
    type: http
    url: "https://example.com/provider.yaml"
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Inline-HK"
    use:
      - RemotePool
rules:
  - DOMAIN-SUFFIX,blocked.example,REJECT
  - MATCH,Proxy
"#;
        let mixed_err = parse_config_content(mixed_clash_yaml)
            .expect_err("local Clash YAML with unresolved proxy-providers must be rejected");
        assert!(
            mixed_err.message.contains("proxy-providers") && mixed_err.message.contains("远程订阅"),
            "unexpected error: {}",
            mixed_err.message
        );

        // Local Clash YAML with referenced remote rule-providers MUST also be rejected.
        let rule_provider_clash = r#"
proxies:
  - name: "Inline-HK"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
rule-providers:
  remote_ads:
    type: http
    behavior: domain
    url: "https://example.com/ads.yaml"
rules:
  - RULE-SET,remote_ads,REJECT
  - MATCH,Inline-HK
"#;
        let rule_err = parse_config_content(rule_provider_clash)
            .expect_err("local Clash YAML with referenced rule-providers must be rejected");
        assert!(
            rule_err.message.contains("rule-providers") && rule_err.message.contains("远程订阅"),
            "unexpected error: {}",
            rule_err.message
        );
    }

    #[test]
    fn local_import_supports_wrapped_base64_clash_yaml_and_enforces_provider_restrictions() {
        use base64::{engine::general_purpose, Engine as _};

        fn wrap_b64(raw: &str) -> String {
            let encoded = general_purpose::STANDARD.encode(raw.as_bytes());
            encoded
                .as_bytes()
                .chunks(64)
                .map(|chunk| std::str::from_utf8(chunk).unwrap())
                .collect::<Vec<_>>()
                .join("\n")
        }

        let valid_clash_yaml = r#"
proxies:
  - name: "HK-B64-Local"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "HK-B64-Local"
      - DIRECT
rules:
  - DOMAIN-SUFFIX,blocked.example,REJECT
  - MATCH,Proxy
"#;
        let wrapped_b64 = wrap_b64(valid_clash_yaml);
        assert!(
            wrapped_b64.contains('\n'),
            "fixture must be multi-line wrapped Base64"
        );

        // preserve_rules=true imports wrapped Base64 Clash YAML with rules preserved.
        let imported = parse_config_content(&wrapped_b64)
            .expect("wrapped Base64 Clash YAML must import locally");
        assert_eq!(imported["outbounds"][2]["tag"], "HK-B64-Local");
        assert_eq!(imported["outbound_groups"][0]["tag"], "Proxy");
        assert!(
            imported["route"]["rules"]
                .as_array()
                .is_some_and(|rules| !rules.is_empty()),
            "preserve_rules=true must preserve Clash YAML rules"
        );
        zero_config::RuntimeConfig::parse(&imported.to_string())
            .expect("locally imported Base64 Clash YAML must pass Zero Core RuntimeConfig::parse");

        // preserve_rules=false strips imported rules on Base64 Clash YAML just like plaintext YAML.
        let stripped =
            crate::configuration::material::parse_config_content_with_options(&wrapped_b64, false)
                .expect("wrapped Base64 Clash YAML with preserve_rules=false must import locally");
        assert!(
            stripped
                .pointer("/route/rules")
                .and_then(|v| v.as_array())
                .is_none_or(|rules| rules.is_empty()),
            "preserve_rules=false must strip imported rules for Base64 Clash YAML"
        );

        // Unresolved remote proxy-providers in Base64 Clash YAML MUST still be rejected (A-09).
        let remote_proxy_provider_b64 = wrap_b64(
            r#"
proxies:
  - name: "Inline-HK"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
proxy-providers:
  RemotePool:
    type: http
    url: "https://example.com/provider.yaml"
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "Inline-HK"
    use:
      - RemotePool
rules:
  - MATCH,Proxy
"#,
        );
        let pp_err = parse_config_content(&remote_proxy_provider_b64)
            .expect_err("Base64 Clash YAML with unresolved proxy-providers must be rejected");
        assert!(
            pp_err.message.contains("proxy-providers") && pp_err.message.contains("远程订阅"),
            "unexpected error: {}",
            pp_err.message
        );

        // Referenced remote rule-providers in Base64 Clash YAML MUST still be rejected when preserve_rules=true (A-09).
        let remote_rule_provider_b64 = wrap_b64(
            r#"
proxies:
  - name: "Inline-HK"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: secret
rule-providers:
  remote_ads:
    type: http
    behavior: domain
    url: "https://example.com/ads.yaml"
rules:
  - RULE-SET,remote_ads,REJECT
  - MATCH,Inline-HK
"#,
        );
        let rp_err = parse_config_content(&remote_rule_provider_b64)
            .expect_err("Base64 Clash YAML with referenced rule-providers must be rejected");
        assert!(
            rp_err.message.contains("rule-providers") && rp_err.message.contains("远程订阅"),
            "unexpected error: {}",
            rp_err.message
        );
    }

    #[test]
    fn local_import_terminates_oversized_base64_with_budget_error_without_uri_fallback() {
        use base64::{engine::general_purpose, Engine as _};

        // Build a Base64-encoded URI list whose decoded size exceeds the 8 MiB budget.
        // Start with an intentionally malformed URI so if fallback URI decoding were ever
        // entered without the budget cap, it would fail with a URI line error instead of 8 MiB.
        let mut raw_uri_payload =
            String::with_capacity(znet_client_capabilities::network::MAX_BODY_BYTES + 1024);
        raw_uri_payload.push_str("trojan://bad-missing-at-sign\n");
        while raw_uri_payload.len() <= znet_client_capabilities::network::MAX_BODY_BYTES {
            raw_uri_payload.push_str("trojan://secret@node.example.com:443#OversizedNode\n");
        }
        let oversized_b64 = general_purpose::STANDARD.encode(raw_uri_payload.as_bytes());

        // 1. Third-party Base64 probe itself must surface Some(Err(budget)) rather than None.
        let probe_err = subscription_parser::parse_base64_third_party_config_if_applicable(
            &oversized_b64,
            |_| None,
        )
        .expect("oversized Base64 must terminate probe with Some(Err), not fall through as None")
        .expect_err("oversized Base64 probe must return Err");
        assert_eq!(probe_err.code, "invalid_argument");
        assert!(
            probe_err.message.contains("8 MiB"),
            "expected 8 MiB budget error, got: {}",
            probe_err.message
        );

        // 2. Full local import entry point must return the 8 MiB budget error directly.
        let local_err = parse_config_content(&oversized_b64)
            .expect_err("local import of >8 MiB Base64 payload must fail with budget error");
        assert_eq!(local_err.code, "invalid_argument");
        assert!(
            local_err.message.contains("8 MiB"),
            "expected 8 MiB budget error without falling into URI decode, got: {}",
            local_err.message
        );

        // 3. Defense-in-depth: direct URI list Base64 probe also enforces the 8 MiB budget.
        let uri_err = subscription_parser::parse_uri_list_if_applicable(&oversized_b64)
            .expect("URI list probe must return Some(Err) for >8 MiB Base64")
            .expect_err("URI list probe must reject >8 MiB Base64");
        assert_eq!(uri_err.code, "invalid_argument");
        assert!(
            uri_err.message.contains("8 MiB"),
            "expected 8 MiB budget error in URI defense-in-depth, got: {}",
            uri_err.message
        );
    }
}
