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
use crate::models::proxy_config::{
    AddSubscriptionInput, CreateProxyConfigInput, ImportProxyConfigInput, ManagedConfigApplyInput,
    ManagedConfigMetadataUpdate, ManagedConfigSyncComplete, ManagedSource, ProxyConfig,
    RemoveProxyConfigInput, RemoveProxyConfigOutcome, SubscriptionFormat, SubscriptionOptions,
    SyncAllOutcome, SyncFailureItem, SyncProxyConfigOutcome, UpdateProxyConfigInput,
};
use crate::models::rule_set::RuleSetUpdateSummary;
use crate::services::app_database::SchedulerRetryState;
use crate::services::common::now_unix_ms;
use crate::services::{core_process, rule_artifact, subscription_parser};
use crate::state::app_state::AppState;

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
const MAX_MANAGED_BYTES: usize = 5 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));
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
    if config.is_sealed() {
        config.content = None;
    }
    if let Some(sub) = config.subscription.as_mut() {
        sub.has_decrypt_secret |= sub.decrypt_secret.take().is_some();
    }
    config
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

pub async fn create(
    state: &AppState,
    input: CreateProxyConfigInput,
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

    // Verify the new configuration can compose cleanly before saving.
    let app = state.get_app_config()?;
    compose::build_runtime_config(&app, &config, state.db().data_dir(), None)?;

    state.db().upsert_proxy_config(&mut config, None, false)?;
    state.sync_memory_from_db()?;

    let apply_outcome = if input.activate {
        Some(set_active(state, Some(config.id.clone())).await?)
    } else {
        None
    };
    Ok((redact_for_ui(config), apply_outcome))
}

pub async fn import(
    state: &AppState,
    input: ImportProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let content = crate::configuration::material::import_with_options(
        state.capabilities(),
        input.content,
        input.path,
        input.preserve_rules,
    )?;
    create(
        state,
        CreateProxyConfigInput {
            name: input.name,
            content,
            preserve_rules: Some(input.preserve_rules),
            dns_preference: input.dns_preference,
            activate: input.activate,
        },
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

    if let Some(name) = input.name {
        config.name = validate_name(&name)?;
    }
    let old_dns = config
        .content
        .as_ref()
        .and_then(|v| v.pointer("/runtime/dns"))
        .cloned();
    let mut content_changed = false;
    if let Some(value) = input.preserve_rules {
        content_changed |= config.preserve_rules != Some(value);
        config.preserve_rules = Some(value);
    }
    if let Some(value) = input.dns_preference {
        content_changed |= config.dns_preference != value;
        config.dns_preference = value;
    }
    if let Some(content) = input.content {
        validate_json_content(&content)?;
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
            let url = validate_http_url(&url)?;
            if sub.url != url {
                sub.url = url;
                sub.etag = None;
                sub.last_modified = None;
                sub.content_sha256 = None;
            }
        }
        if let Some(enabled) = patch.enabled {
            sub.enabled = enabled;
        }
        if let Some(reload_after_update) = patch.reload_after_update {
            sub.reload_after_update = reload_after_update;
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
        if let Some(value) = patch.node_filter {
            sub.node_filter = subscription_options::validate_node_filter(&value)?;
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
        if before.format != sub.format
            || before.user_agent != sub.user_agent
            || before.node_filter != sub.node_filter
            || before.decrypt_secret != sub.decrypt_secret
            || before.send_device_id != sub.send_device_id
            || before.use_proxy != sub.use_proxy
            || content_changed
        {
            sub.etag = None;
            sub.last_modified = None;
            sub.content_sha256 = None;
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
    let node_filter = input
        .node_filter
        .as_deref()
        .map(subscription_options::validate_node_filter)
        .transpose()?
        .flatten();
    let website_url = input
        .website_url
        .as_deref()
        .map(subscription_options::validate_website_url)
        .transpose()?
        .flatten();

    let now = now_unix_ms();
    let position = next_position(state)?;
    let mut config = ProxyConfig {
        id: new_config_id(),
        name,
        position,
        content: None,
        preserve_rules: input.preserve_rules,
        subscription: Some(SubscriptionOptions {
            pending_apply: None,
            url,
            enabled: input.enabled,
            reload_after_update: input.reload_after_update,
            update_interval_secs: input.update_interval_secs,
            format: SubscriptionFormat::parse(input.format.as_deref()),
            user_agent: normalize_optional_string(input.user_agent),
            use_proxy: input.use_proxy,
            node_filter,
            website_url,
            probe_after_update: input.probe_after_update,
            send_device_id: input.send_device_id,
            fetch_site_icon: input.fetch_site_icon,
            site_icon_data_url: None,
            last_resolved_user_agent: None,
            has_decrypt_secret: decrypt_secret.is_some(),
            decrypt_secret,
            etag: None,
            last_modified: None,
            content_sha256: None,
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

    state.db().upsert_proxy_config(&mut config, None, false)?;
    state.sync_memory_from_db()?;

    let id = config.id.clone();
    match sync_subscription_observed(state, &id, observer).await {
        Ok(mut outcome) => {
            if input.activate && outcome.config.content.is_some() {
                notify_sync(observer, &id, SubscriptionSyncStage::ApplyingConfig);
                let apply_outcome = set_active(state, Some(id)).await?;
                outcome.apply_outcome = Some(apply_outcome);
            }
            Ok(outcome)
        }
        Err(_) => {
            // Initial download failed: keep the created subscription-backed
            // ProxyConfig (content: None, last_error populated) for retry/delete.
            let saved = state
                .get_proxy_config(&id)?
                .ok_or_else(|| AppError::not_found("proxy_config", id))?;
            Ok(SyncProxyConfigOutcome {
                config: redact_for_ui(saved),
                content_updated: false,
                rule_sets_updated: 0,
                apply_outcome: None,
            })
        }
    }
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
    sync_subscription_observed(state, id, None).await
}

pub(crate) async fn sync_subscription_observed(
    state: &AppState,
    id: &str,
    observer: SubscriptionSyncObserver<'_>,
) -> AppResult<SyncProxyConfigOutcome> {
    let token = state.sync_registry().try_begin(id).ok_or_else(|| {
        AppError::conflict(
            "proxy_config",
            id.to_string(),
            "subscription sync is already in progress for this configuration",
        )
    })?;

    let snapshot = state
        .get_proxy_config(id)?
        .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?;
    require_refresh_admitted(&snapshot)?;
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
    let capabilities = state.capabilities().clone();
    let url = sub.url.clone();
    let route = match subscription_route(state, sub.use_proxy) {
        Ok(value) => value,
        Err(error) => {
            record_sync_error_if_valid(state, &token, &snapshot, &error.message);
            return Err(error);
        }
    };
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
    let candidates = subscription_user_agents(&sub);
    let last_agent = sub.last_resolved_user_agent.clone();
    let validator = if snapshot.content.is_some() {
        Validators {
            etag: sub.etag.clone(),
            last_modified: sub.last_modified.clone(),
        }
    } else {
        Validators::default()
    };

    notify_sync(observer, id, SubscriptionSyncStage::FetchingConfig);
    let fetch_result = tokio::task::spawn_blocking(move || {
        use znet_client_capabilities::network::{self, ConditionalGetBatch, RouteResolveError};
        use znet_client_core::capability::Error as CapabilityError;
        let headers = if send_device_id {
            subscription_options::anonymous_device_headers_in_dir(&data_dir)?
        } else {
            BTreeMap::new()
        };
        let batch = ConditionalGetBatch::default();
        let request = |ua: &str, route: &RouteResolver| {
            let lease = znet_client_capabilities::subscription::web_read(
                &capabilities,
                "builtin.subscription",
                MAX_SUBSCRIPTION_BYTES,
            )
            .map_err(RouteResolveError::Capability)?;
            let empty = Validators::default();
            let bound = if last_agent.as_deref() == Some(ua) {
                &validator
            } else {
                &empty
            };
            network::get_conditional_in_batch_with_route_resolver_and_headers(
                &lease,
                &url,
                ua,
                MAX_SUBSCRIPTION_BYTES,
                &[
                    "etag",
                    "last-modified",
                    "subscription-userinfo",
                    "content-encoding",
                ],
                bound,
                &headers,
                Some(&batch),
                |hop| route(hop),
            )?
            .take(&lease)
            .map(|response| (response, lease))
            .map_err(RouteResolveError::Capability)
        };
        let mut chosen_route = fetch_route;
        let mut fallback_route = fallback_route;
        let count = candidates.len();
        for (i, ua) in candidates.into_iter().enumerate() {
            let mut response = request(&ua, &chosen_route);
            if matches!(
                response,
                Err(RouteResolveError::Capability(CapabilityError::Transport))
            ) {
                if let Some(fallback) = fallback_route.take() {
                    chosen_route = fallback;
                    response = request(&ua, &chosen_route);
                }
            }
            let (mut response, lease) = response.map_err(|error| match error {
                RouteResolveError::Route(error) => error,
                RouteResolveError::Capability(CapabilityError::BudgetExceeded) => {
                    AppError::invalid_argument("订阅响应超过大小上限，请精简订阅后重试")
                }
                _ => AppError::internal("订阅下载失败，未应用新配置"),
            })?;
            let retry = matches!(response.status, 204 | 400 | 403 | 406 | 415 | 422)
                || (response.status == 200 && response.body.is_empty());
            if retry && i + 1 < count {
                continue;
            }
            if response.status != 304 {
                subscription_body::decode(
                    &mut response,
                    MAX_SUBSCRIPTION_BYTES,
                    &lease,
                    &fetch_token,
                )?;
            }
            // A valid compressed member may contain no payload.
            if response.status == 200 && response.body.is_empty() && i + 1 < count {
                continue;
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
    })
    .await
    .map_err(|e| AppError::internal(format!("subscription fetch task panicked: {e}")))?;

    let (response, site_icon, fetched_user_agent, route) = match fetch_result {
        Ok(resp) => resp,
        Err(error) => {
            record_sync_error_if_valid(state, &token, &snapshot, &error.message);
            return Err(error);
        }
    };

    if !token.is_valid() {
        return Err(AppError::conflict(
            "proxy_config",
            id.to_string(),
            "configuration was deleted or detached while downloading",
        ));
    }

    let now = now_unix_ms();
    let etag = response.headers.get("etag").cloned();
    let last_modified = response.headers.get("last-modified").cloned();

    if response.status == 304 && !response.sent_conditional_headers {
        let error = AppError::invalid_argument("订阅服务器返回未经条件请求验证的 304 响应");
        record_sync_error_if_valid(state, &token, &snapshot, &error.message);
        return Err(error);
    }
    if response.status == 304 {
        // Even when the subscription body is 304 Not Modified, check and
        // update associated remote rule sets.
        let mut next_rule_sets = snapshot.rule_sets.clone();
        let mut rule_sets_updated = 0usize;
        let total = next_rule_sets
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
        for rs in &mut next_rule_sets {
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
                    Err(error) => rs.last_error = Some(error.message),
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
        let committed = state.db().update_proxy_config_tx(id, |cfg| {
            if !token.is_valid() || !subscription_snapshot_matches(cfg, &snapshot) {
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
                s.site_icon_data_url = site_icon.clone().or_else(|| s.site_icon_data_url.clone());
                s.last_resolved_user_agent = Some(fetched_user_agent.clone());
                s.last_error = None;
            }
            cfg.rule_sets = next_rule_sets.clone();
            cfg.updated_at_unix_ms = now;
            Ok(true)
        })?;

        let Some(updated_cfg) = committed else {
            return Err(AppError::conflict(
                "proxy_config",
                id.to_string(),
                "configuration or subscription changed while syncing",
            ));
        };
        let _ = state.db().clear_scheduler_state(id);
        state.sync_memory_from_db()?;

        let apply_outcome = if rule_sets_updated > 0 {
            runtime_apply::apply_subscription_refresh(
                state,
                &snapshot,
                &updated_cfg,
                ApplyTrigger::RuleSetUpdated,
                || {
                    notify_sync(observer, id, SubscriptionSyncStage::ApplyingConfig);
                },
            )
            .await?
        } else {
            None
        };

        return Ok(SyncProxyConfigOutcome {
            config: get(state, id)?,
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
    let body_sha256 = rule_artifact::sha256_hex(&response.body);
    let (parsed, has_providers) = match async {
        let text = subscription_body::text(response.body)?;
        let text = match sub.decrypt_secret.as_ref() {
            Some(secret) => subscription_options::decrypt_subscription_payload(&text, &secret.0)?,
            None => text,
        };
        let providers = subscription_parser::parse_provider_source(&text, sub.format)
            .map_err(|_| AppError::invalid_argument("Clash 配置中的代理提供者无效"))?;
        let has_providers = providers.is_some();
        let mut parsed = if let Some(provider_source) = providers {
            let dependencies = provider_source
                .requests()
                .map(|(name, url)| (name.to_owned(), url.to_owned()))
                .collect();
            let fetched = fetch_subscription_providers(
                state,
                std::sync::Arc::downgrade(&token),
                dependencies,
                &sub,
                &fetched_user_agent,
                route.clone(),
            )
            .await?;
            if !token.is_valid() {
                return Err(AppError::conflict(
                    "proxy_config",
                    id,
                    "订阅已变化，未应用代理提供者结果",
                ));
            }
            provider_source
                .resolve(fetched, snapshot.preserve_rules != Some(false))
                .map_err(|_| AppError::invalid_argument("Clash 配置或代理提供者内容无效"))?
        } else {
            subscription_parser::parse_remote_content(&text, sub.format)?
        };
        if snapshot.preserve_rules == Some(false) {
            parsed.remote_rule_sets.clear();
        }
        if let Some(filter) = sub.node_filter.as_deref() {
            let pending: Vec<String> = parsed
                .remote_rule_sets
                .iter()
                .map(|rule| rule.tag.clone())
                .collect();
            subscription_options::apply_node_filter_with_pending_rule_sets(
                &mut parsed.content,
                filter,
                &pending,
            )?;
            parsed.node_count = subscription_parser::count_proxy_nodes(&parsed.content);
        }
        Ok::<_, AppError>((parsed, has_providers))
    }
    .await
    {
        Ok(p) => p,
        Err(error) => {
            record_sync_error_if_valid(state, &token, &snapshot, &error.message);
            return Err(error);
        }
    };

    let (synced_rule_sets, rule_sets_updated) =
        match rule_artifact::sync_remote_rule_sets_for_config_observed(
            state.capabilities().clone(),
            state.db().clone(),
            &parsed.remote_rule_sets,
            &snapshot.rule_sets,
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
            Ok(res) => res,
            Err(error) => {
                record_sync_error_if_valid(state, &token, &snapshot, &error.message);
                return Err(error);
            }
        };

    // Validate full composed config BEFORE committing replacement.
    let mut candidate = snapshot.clone();
    candidate.content = Some(parsed.content.clone());
    candidate.rule_sets = synced_rule_sets.clone();
    let app = state.get_app_config()?;
    if let Err(error) = compose::build_runtime_config(&app, &candidate, state.db().data_dir(), None)
        .and_then(|bundle| compose::validate_kernel_candidate(&bundle))
    {
        record_sync_error_if_valid(state, &token, &snapshot, &error.message);
        return Err(error);
    }

    let capabilities = subscription_parser::inspect_capabilities(Some(&parsed.content));

    // Atomic commit inside SQLite IMMEDIATE transaction:
    // - Checks token.is_valid() AND row still exists AND still has subscription.
    // - Replaces `content` and `rule_sets` (remote overwrites local routes).
    // - Preserves `id`, user subscription settings, and latest `selections`!
    notify_sync(observer, id, SubscriptionSyncStage::SavingConfig);
    let committed = state.db().update_proxy_config_tx(id, |cfg| {
        if !token.is_valid() || !subscription_snapshot_matches(cfg, &snapshot) {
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
            s.last_checked_at_unix_ms = Some(now);
            s.last_updated_at_unix_ms = Some(now);
            s.site_icon_data_url = site_icon.clone().or_else(|| s.site_icon_data_url.clone());
            s.last_resolved_user_agent = Some(fetched_user_agent.clone());
            s.last_error = None;
            s.node_count = Some(parsed.node_count);
            if let Some(info) = &userinfo {
                s.upload_bytes = info.upload;
                s.download_bytes = info.download;
                s.total_bytes = info.total;
                s.expire_at_unix_ms = info.expire_secs.map(|sec| sec.saturating_mul(1000));
            }
        }
        Ok(true)
    })?;

    let Some(updated_cfg) = committed else {
        return Err(AppError::conflict(
            "proxy_config",
            id.to_string(),
            "configuration was deleted or detached while downloading",
        ));
    };
    let _ = state.db().clear_scheduler_state(id);
    state.sync_memory_from_db()?;

    let apply_outcome = runtime_apply::apply_subscription_refresh(
        state,
        &snapshot,
        &updated_cfg,
        ApplyTrigger::SubscriptionUpdated,
        || {
            notify_sync(observer, id, SubscriptionSyncStage::ApplyingConfig);
        },
    )
    .await?;

    Ok(SyncProxyConfigOutcome {
        config: get(state, id)?,
        content_updated: true,
        rule_sets_updated,
        apply_outcome,
    })
}

async fn fetch_subscription_providers(
    state: &AppState,
    token: std::sync::Weak<crate::state::sync_registry::SyncToken>,
    dependencies: Vec<(String, String)>,
    sub: &SubscriptionOptions,
    user_agent: &str,
    route: RouteResolver,
) -> AppResult<Vec<(String, String)>> {
    use znet_client_capabilities::network::{self, ConditionalGetBatch, TargetAddressPolicy};
    let manager = state.capabilities().clone();
    let ua = user_agent.to_owned();
    let fixed_agent = sub.user_agent.is_some();
    let source_origin = network::origin(&sub.url).ok();
    tokio::task::spawn_blocking(move || {
        let batch = ConditionalGetBatch::default();
        let mut remaining = MAX_SUBSCRIPTION_BYTES;
        let mut decoded_remaining = MAX_SUBSCRIPTION_BYTES;
        let mut fetched = Vec::new();
        for (name, url) in dependencies {
            if remaining == 0 || decoded_remaining == 0 {
                return Err(AppError::invalid_argument("订阅代理提供者响应总量超过上限"));
            }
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
                    return Err(AppError::invalid_argument("订阅代理提供者响应总量超过上限"));
                }
                Err(_) => continue,
            };
            remaining -= response.body.len();
            if response.status == 200 {
                subscription_body::decode(&mut response, decoded_remaining, &lease, &token)?;
                decoded_remaining -= response.body.len();
                fetched.push((name, subscription_body::text(response.body)?));
            }
        }
        Ok(fetched)
    })
    .await
    .map_err(|_| AppError::internal("代理提供者读取未完成"))?
}

pub async fn sync_all_subscriptions(
    state: &AppState,
    app: &AppHandle,
) -> AppResult<SyncAllOutcome> {
    let targets: Vec<(String, String)> = state
        .get_proxy_configs()?
        .into_iter()
        .filter(|cfg| cfg.subscription.is_some() && !cfg.is_managed())
        .map(|cfg| (cfg.id, cfg.name))
        .collect();

    let total = targets.len();
    let mut succeeded = 0usize;
    let mut errors = Vec::new();

    for (id, name) in targets {
        match sync_subscription(state, &id).await {
            Ok(result) => match result.apply_outcome.as_ref().map(check_switch).transpose() {
                Ok(_) => {
                    maybe_probe_after_sync(app, state, &result).await;
                    succeeded += 1;
                }
                Err(e) => errors.push(SyncFailureItem {
                    id,
                    name,
                    message: e.message,
                }),
            },
            Err(error) => errors.push(SyncFailureItem {
                id,
                name,
                message: error.message,
            }),
        }
    }

    Ok(SyncAllOutcome {
        total,
        succeeded,
        failed: errors.len(),
        errors,
    })
}

pub(crate) async fn maybe_probe_after_sync(
    app: &AppHandle,
    state: &AppState,
    result: &SyncProxyConfigOutcome,
) {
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
    if current.is_managed() {
        return Err(AppError::invalid_argument(
            "plugin-managed configurations cannot be detached directly",
        ));
    }
    if current.subscription.is_none() {
        return Ok(redact_for_ui(current));
    }

    state.sync_registry().cancel(id);
    let _ = state.db().clear_scheduler_state(id);

    let updated = state
        .db()
        .update_proxy_config_tx(id, |cfg| {
            cfg.subscription = None;
            cfg.updated_at_unix_ms = now_unix_ms();
            Ok(true)
        })?
        .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?;

    state.sync_memory_from_db()?;
    Ok(redact_for_ui(updated))
}

// ── Active Switch & Removal ──

pub async fn set_active(state: &AppState, id: Option<String>) -> AppResult<ApplyOutcome> {
    let _guard = state.runtime_apply_lock().lock().await;
    runtime_apply::require_no_pending_activation(&state.get_app_config()?)?;
    if let Some(target_id) = id {
        let cfg = state
            .get_proxy_config(&target_id)?
            .ok_or_else(|| AppError::not_found("proxy_config", target_id))?;
        if cfg.content.is_none() {
            return Err(AppError::invalid_argument(
                "cannot activate a configuration that has not been downloaded yet",
            ));
        }
        return runtime_apply::switch_locked(state, cfg, None).await;
    }
    #[cfg(target_os = "android")]
    if let Some(active) = state.get_active_proxy_config()? {
        require_refresh_admitted(&active)?;
        stop_for_selection(state, &active.id, false).await?;
    }
    #[cfg(not(target_os = "android"))]
    {
        core_process::stop_if_running(state).await?;
        state.db().set_active_proxy_config(None)?;
    }
    state.sync_memory_from_db()?;
    Ok(ApplyOutcome::not_submitted(
        ApplyTrigger::SwitchConfig,
        None,
        "active proxy configuration cleared",
    ))
}

#[cfg(target_os = "android")]
async fn stop_for_selection(state: &AppState, id: &str, remove: bool) -> AppResult<bool> {
    let current = state
        .get_proxy_config(id)?
        .ok_or_else(|| AppError::not_found("proxy_config", id))?;
    let intent = crate::models::app_config::PendingProxyConfigActivation {
        target_id: current.id,
        target_revision: current.revision,
        started_at_unix_ms: now_unix_ms(),
    };
    state
        .db()
        .compare_exchange_pending_activation(None, Some(intent.clone()))?;
    state.sync_memory_from_db()?;
    match crate::mobile_host::android_vpn::stop_profile_for_removal(id).await {
        Ok(stopped) => {
            state.db().commit_confirmed_profile_stop(&intent, remove)?;
            Ok(stopped)
        }
        Err(error) if matches!(error.code, "conflict" | "config_apply_not_submitted") => {
            state
                .db()
                .compare_exchange_pending_activation(Some(&intent), None)?;
            state.sync_memory_from_db()?;
            Err(error)
        }
        Err(_) => Err(AppError {
            code: "config_apply_uncertain",
            message: "Android 停止结果未确认，未改动保存选择".into(),
            details: None,
        }),
    }
}

/// Return an error before reporting a replacement as successful. Offline
/// selection is committed locally and will be applied by the next startup.
fn check_switch(outcome: &ApplyOutcome) -> AppResult<()> {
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
    if input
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
    // Fence an in-flight download only after the request passed the guards.
    state.sync_registry().cancel(&input.id);

    if !was_active {
        // Inactive config: pure local SQLite delete; NEVER touches kernel or runtime_apply_lock.
        if !state.db().delete_proxy_config(&input.id, None)? {
            return Err(AppError::not_found("proxy_config", input.id));
        }
        state.sync_memory_from_db()?;
        return Ok(RemoveProxyConfigOutcome {
            removed_id: input.id,
            was_active: false,
            next_active_id: app.active_proxy_config_id,
            stopped_runtime: false,
        });
    }

    let _guard = state.runtime_apply_lock().lock().await;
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
        let replacement = state
            .get_proxy_config(replacement_id)?
            .ok_or_else(|| AppError::not_found("proxy_config", replacement_id.clone()))?;
        if replacement.content.is_none() {
            return Err(AppError::invalid_argument(
                "replacement configuration has no valid content",
            ));
        }
        let result = runtime_apply::switch_locked(state, replacement, Some(&input.id)).await?;
        check_switch(&result)?;
        Ok(RemoveProxyConfigOutcome {
            removed_id: input.id,
            was_active: true,
            next_active_id: Some(replacement_id.clone()),
            stopped_runtime: false,
        })
    } else {
        #[cfg(target_os = "android")]
        let stopped = stop_for_selection(state, &input.id, true).await?;
        #[cfg(not(target_os = "android"))]
        let stopped = core_process::stop_if_running(state).await?;
        #[cfg(not(target_os = "android"))]
        state.db().delete_proxy_config(&input.id, Some(None))?;
        state.sync_memory_from_db()?;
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
    let snapshot = state
        .get_proxy_config(config_id)?
        .ok_or_else(|| AppError::not_found("proxy_config", config_id.to_string()))?;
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

    let committed = state
        .db()
        .update_proxy_config_tx(config_id, |cfg| {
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
        Some(runtime_apply::apply_active(state, ApplyTrigger::RuleSetUpdated).await?)
    } else {
        None
    };

    Ok((redact_for_ui(committed), apply_outcome))
}

pub async fn update_all_rule_sets(
    state: &AppState,
    config_id: &str,
) -> AppResult<(RuleSetUpdateSummary, Option<ApplyOutcome>)> {
    let snapshot = state
        .get_proxy_config(config_id)?
        .ok_or_else(|| AppError::not_found("proxy_config", config_id.to_string()))?;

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
            Err(error) => {
                failed += 1;
                rs.last_error = Some(error.message.clone());
                errors.push(format!("{}: {}", rs.tag, error.message));
            }
        }
    }

    let _ = state.db().update_proxy_config_tx(config_id, |cfg| {
        cfg.rule_sets = next_rule_sets.clone();
        cfg.updated_at_unix_ms = now_unix_ms();
        Ok(true)
    })?;
    state.sync_memory_from_db()?;

    let apply_outcome = if updated > 0 && is_active_config(state, config_id)? {
        Some(runtime_apply::apply_active(state, ApplyTrigger::RuleSetUpdated).await?)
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
                s.last_checked_at_unix_ms = Some(now);
                s.last_updated_at_unix_ms = Some(now);
                s.last_error = None;
                s.node_count = Some(parsed.node_count);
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
                use_proxy: None,
                node_filter: None,
                website_url: None,
                probe_after_update: None,
                send_device_id: None,
                fetch_site_icon: None,
                site_icon_data_url: None,
                last_resolved_user_agent: None,
                decrypt_secret: None,
                has_decrypt_secret: false,
                url,
                enabled: false,
                reload_after_update: true,
                update_interval_secs: 0,
                format,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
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

    state.sync_registry().cancel(id);
    let was_active = is_active_config(state, id)?;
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
        stopped_runtime = core_process::stop_if_running(state).await?;
        state.db().delete_proxy_config(id, Some(None))?;
    } else {
        state.db().delete_proxy_config(id, None)?;
    }

    state.sync_memory_from_db()?;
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
    let now = now_unix_ms();
    let due_ids = collect_due_config_ids(state, now).unwrap_or_default();
    for id in due_ids.into_iter().take(max_targets) {
        if state.is_shutting_down() || !still_admitted() {
            break;
        }
        if state.sync_registry().is_in_flight(&id) {
            continue;
        }
        match sync_subscription(state, &id).await {
            Ok(result) => {
                if let Some(handle) = app {
                    maybe_probe_after_sync(handle, state, &result).await;
                    let _ = handle.emit("proxy-configs:updated", &id);
                }
            }
            Err(_) => {
                let _ = record_scheduler_failure(state, &id, now_unix_ms());
            }
        }
    }
}

pub(crate) fn collect_due_config_ids(state: &AppState, now_ms: u64) -> AppResult<Vec<String>> {
    let configs = state.get_proxy_configs()?;
    let retries = state.db().load_scheduler_states()?;
    let mut due = Vec::new();
    for cfg in configs {
        if cfg.is_managed() {
            continue;
        }
        let Some(sub) = &cfg.subscription else {
            continue;
        };
        if !sub.enabled || sub.update_interval_secs < 60 || sub.pending_apply.is_some() {
            continue;
        }
        if let Some(retry) = retries.get(&cfg.id) {
            if now_ms < retry.next_attempt_at_unix_ms {
                continue;
            }
        }
        let last = sub
            .last_checked_at_unix_ms
            .or(sub.last_updated_at_unix_ms)
            .unwrap_or(0);
        if now_ms.saturating_sub(last) >= sub.update_interval_secs.saturating_mul(1000) {
            due.push(cfg.id);
        }
    }
    Ok(due)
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

fn record_sync_error_if_valid(
    state: &AppState,
    token: &crate::state::sync_registry::SyncToken,
    snapshot: &ProxyConfig,
    message: &str,
) {
    let now = now_unix_ms();
    let _ = state.db().update_proxy_config_tx(token.config_id(), |cfg| {
        if !token.is_valid() || !subscription_snapshot_matches(cfg, snapshot) {
            return Ok(false);
        }
        if let Some(sub) = cfg.subscription.as_mut() {
            sub.last_checked_at_unix_ms = Some(now);
            sub.last_error = Some(message.to_string());
        }
        cfg.updated_at_unix_ms = now;
        Ok(true)
    });
    let _ = state.sync_memory_from_db();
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

fn subscription_user_agents(sub: &SubscriptionOptions) -> Vec<String> {
    const CLASH: &str = "Clash.Meta";
    const SING_BOX: &str = "sing-box/1.11.0";
    const V2RAY: &str = "v2rayN/7.0";
    const SURGE: &str = "Surge/5";
    const ROCKET: &str = "Shadowrocket/2099";
    const FALLBACK: &[&str] = &[
        CLASH,
        "mihomo/1.19.28",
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
        .filter(|ua| *ua == SURGE || FALLBACK.contains(ua));
    for ua in cached
        .into_iter()
        .chain(std::iter::once(preferred))
        .chain(FALLBACK.iter().copied())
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
    use crate::models::route_editor::{RouteRuleRow, SaveRoutesInput};
    use serde_json::json;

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
    async fn detach_subscription_preserves_content_and_stops_scheduling() {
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
                use_proxy: None,
                node_filter: None,
                website_url: None,
                probe_after_update: None,
                send_device_id: None,
                fetch_site_icon: None,
                site_icon_data_url: None,
                last_resolved_user_agent: None,
                decrypt_secret: None,
                has_decrypt_secret: false,
                url: "https://example.invalid/sub".into(),
                enabled: true,
                reload_after_update: true,
                update_interval_secs: 600,
                format: SubscriptionFormat::Auto,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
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

        let detached = detach_subscription(&state, "sub-detach-1").unwrap();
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
