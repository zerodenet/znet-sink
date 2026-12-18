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

use crate::configuration::runtime_apply::{self, ApplyOutcome, ApplyTrigger};
use crate::configuration::{compose, material, native_validation};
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
        config.content_redacted = config.content.is_some().then_some(true);
        config.content = None;
    } else {
        config.content_redacted = None;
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
        subscription: None,
        selections: BTreeMap::new(),
        rule_sets: Vec::new(),
        endpoint_preferences: BTreeMap::new(),
        dns_preference: Default::default(),
        proxy_mode: None,
        content_redacted: None,
        managed_source: None,
        revision: 1,
        created_at_unix_ms: now,
        updated_at_unix_ms: now,
        capabilities,
    };

    // Verify the new configuration composes and passes native Zero schema validation before saving.
    let app = state.get_app_config()?;
    validate_composed_candidate(&app, &config, state.db().data_dir())?;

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
    let prepared = material::prepare_import(state.capabilities(), input.content, input.path)?;
    if let Some(raw_json_text) = prepared.raw_json_text.as_deref() {
        native_validation::reject_duplicate_json_keys(raw_json_text)?;
    }

    if prepared.remote_rule_sets.is_empty() {
        return create(
            state,
            CreateProxyConfigInput {
                name: input.name,
                content: prepared.content,
                activate: input.activate,
            },
        )
        .await;
    }

    let name = validate_name(&input.name)?;
    validate_json_content(&prepared.content)?;
    let (synced_rule_sets, _) = rule_artifact::sync_remote_rule_sets_for_config(
        state.capabilities().clone(),
        state.db().clone(),
        &prepared.remote_rule_sets,
        &[],
    )
    .await?;

    let now = now_unix_ms();
    let position = next_position(state)?;
    let capabilities = subscription_parser::inspect_capabilities(Some(&prepared.content));
    let mut config = ProxyConfig {
        id: new_config_id(),
        name,
        position,
        content: Some(prepared.content),
        subscription: None,
        selections: BTreeMap::new(),
        rule_sets: synced_rule_sets,
        endpoint_preferences: BTreeMap::new(),
        dns_preference: Default::default(),
        proxy_mode: None,
        content_redacted: None,
        managed_source: None,
        revision: 1,
        created_at_unix_ms: now,
        updated_at_unix_ms: now,
        capabilities,
    };

    let app = state.get_app_config()?;
    validate_composed_candidate(&app, &config, state.db().data_dir())?;

    state.db().upsert_proxy_config(&mut config, None, false)?;
    state.sync_memory_from_db()?;

    let apply_outcome = if input.activate {
        Some(set_active(state, Some(config.id.clone())).await?)
    } else {
        None
    };
    Ok((redact_for_ui(config), apply_outcome))
}

pub async fn update(
    state: &AppState,
    input: UpdateProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let needs_runtime_lock = input.content.is_some() && is_active_config(state, &input.id)?;
    let _operation = if needs_runtime_lock {
        Some(state.runtime_apply_lock().lock().await)
    } else {
        None
    };
    let previous = state
        .get_proxy_config(&input.id)?
        .ok_or_else(|| AppError::not_found("proxy_config", input.id.clone()))?;
    let mut config = previous.clone();

    if config.is_managed() {
        return Err(AppError::invalid_argument(
            "plugin-managed proxy configurations cannot be modified directly",
        ));
    }

    if let Some(name) = input.name {
        config.name = validate_name(&name)?;
    }
    let mut content_changed = false;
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
        if let Some(url) = patch.url {
            let url = validate_http_url(&url)?;
            if sub.url != url {
                sub.url = url;
                sub.etag = None;
                sub.last_modified = None;
                sub.content_sha256 = None;
                if !subscription_blocks_auto_sync(sub) {
                    sub.clear_error_state();
                }
            }
        }
        if let Some(enabled) = patch.enabled {
            sub.enabled = enabled;
        }
        if let Some(interval) = patch.update_interval_secs {
            validate_interval(interval)?;
            sub.update_interval_secs = interval;
        }
        if let Some(format) = patch.format {
            let parsed_format = SubscriptionFormat::parse(Some(&format));
            if sub.format != parsed_format {
                sub.format = parsed_format;
                if !subscription_blocks_auto_sync(sub) {
                    sub.clear_error_state();
                }
            }
        }
        if let Some(ua) = patch.user_agent {
            sub.user_agent = normalize_optional_string(ua);
        }
    }

    if content_changed {
        let app = state.get_app_config()?;
        validate_composed_candidate(&app, &config, state.db().data_dir())?;
    }
    config.updated_at_unix_ms = now_unix_ms();

    state
        .db()
        .upsert_proxy_config(&mut config, input.expected_revision, false)?;
    state.sync_memory_from_db()?;

    let is_active =
        state.get_app_config()?.active_proxy_config_id.as_deref() == Some(config.id.as_str());
    let apply_outcome = if is_active && content_changed {
        let mut outcome = if _operation.is_some() {
            runtime_apply::apply_active_locked(state, ApplyTrigger::ConfigEdited).await?
        } else {
            runtime_apply::apply_active(state, ApplyTrigger::ConfigEdited).await?
        };
        if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Failed {
            let reason = outcome
                .message
                .clone()
                .unwrap_or_else(|| "内核拒绝应用修改后的配置".to_string());
            let rolled_back = state
                .db()
                .update_proxy_config_tx(&config.id, |cfg| {
                    cfg.name = previous.name.clone();
                    cfg.content = previous.content.clone();
                    cfg.subscription = previous.subscription.clone();
                    cfg.capabilities = previous.capabilities.clone();
                    cfg.updated_at_unix_ms = now_unix_ms();
                    Ok(true)
                })?
                .unwrap_or(previous);
            let _ = state.sync_memory_from_db();
            outcome.local_rolled_back = Some(true);
            outcome.message = Some(outcome.describe_local_restore(&reason));
            return Ok((redact_for_ui(rolled_back), Some(outcome)));
        }
        Some(outcome)
    } else {
        None
    };

    Ok((redact_for_ui(config), apply_outcome))
}

// ── Unified Subscription Operations (Attribute on ProxyConfig) ──

/// Add a subscription by creating a `ProxyConfig` carrying `SubscriptionOptions`,
/// then immediately attempting its initial download, parse, rule-set fetch, and
/// validation.
///
/// If the initial download or validation fails, the `ProxyConfig` is retained
/// with `content: None` and `last_error` populated so the user can retry or
/// delete it without introducing any separate subscription entity.
pub async fn add_subscription(
    state: &AppState,
    input: AddSubscriptionInput,
) -> AppResult<SyncProxyConfigOutcome> {
    let name = validate_name(&input.name)?;
    let url = validate_http_url(&input.url)?;
    validate_interval(input.update_interval_secs)?;

    let now = now_unix_ms();
    let position = next_position(state)?;
    let mut config = ProxyConfig {
        id: new_config_id(),
        name,
        position,
        content: None,
        subscription: Some(SubscriptionOptions {
            url,
            enabled: input.enabled,
            update_interval_secs: input.update_interval_secs,
            format: SubscriptionFormat::parse(input.format.as_deref()),
            user_agent: normalize_optional_string(input.user_agent),
            etag: None,
            last_modified: None,
            content_sha256: None,
            last_updated_at_unix_ms: None,
            last_checked_at_unix_ms: None,
            last_error: None,
            last_error_phase: None,
            last_error_rolled_back: None,
            last_error_local_rolled_back: None,
            last_error_runtime_rollback_status: None,
            last_error_retryable: None,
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
        dns_preference: Default::default(),
        proxy_mode: None,
        content_redacted: None,
        managed_source: None,
        revision: 1,
        created_at_unix_ms: now,
        updated_at_unix_ms: now,
        capabilities: Default::default(),
    };

    state.db().upsert_proxy_config(&mut config, None, false)?;
    state.sync_memory_from_db()?;

    let id = config.id.clone();
    match sync_subscription(state, &id).await {
        Ok(mut outcome) => {
            if input.activate && outcome.config.content.is_some() {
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
    if snapshot.is_managed() {
        return Err(AppError::invalid_argument(
            "plugin-managed configurations are synchronized by their owning plugin",
        ));
    }
    let sub = snapshot.subscription.clone().ok_or_else(|| {
        AppError::invalid_argument("this proxy configuration does not have a subscription")
    })?;

    let capabilities = state.capabilities().clone();
    let url = sub.url.clone();
    let ua = sub
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(DEFAULT_USER_AGENT)
        .to_string();
    let validator = if snapshot.content.is_some() {
        Validators {
            etag: sub.etag.clone(),
            last_modified: sub.last_modified.clone(),
        }
    } else {
        Validators::default()
    };

    let fetch_result = tokio::task::spawn_blocking(move || {
        let lease = znet_client_capabilities::subscription::web_read(
            &capabilities,
            "builtin.subscription",
            MAX_SUBSCRIPTION_BYTES,
        )
        .map_err(|e| {
            AppError::internal(format!("subscription fetch capability unavailable: {e}"))
        })?;
        znet_client_capabilities::network::get_conditional(
            &lease,
            &url,
            &ua,
            MAX_SUBSCRIPTION_BYTES,
            &["etag", "last-modified", "subscription-userinfo"],
            &validator,
        )
        .and_then(|res| res.take(&lease))
        .map_err(|e| AppError::internal(format!("failed to download subscription: {e}")))
    })
    .await
    .map_err(|e| AppError::internal(format!("subscription fetch task panicked: {e}")))?;

    let response = match fetch_result {
        Ok(resp) => resp,
        Err(error) => {
            record_sync_error_if_valid(state, &token, &error.message);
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

    if response.status == 304 {
        // Even when the subscription body is 304 Not Modified, check and
        // update associated remote rule sets.
        let mut next_rule_sets = snapshot.rule_sets.clone();
        let mut rule_sets_updated = 0usize;
        let mut rule_set_errors = Vec::new();
        for rs in &mut next_rule_sets {
            if matches!(
                rs.source,
                crate::models::proxy_config::ProxyRuleSetSource::Remote { .. }
            ) {
                match rule_artifact::refresh_remote_rule_set(
                    state.capabilities().clone(),
                    state.db().clone(),
                    rs,
                )
                .await
                {
                    Ok(true) => rule_sets_updated += 1,
                    Ok(false) => {}
                    Err(error) => {
                        rs.last_error = Some(error.message.clone());
                        rule_set_errors.push(format!("{}: {}", rs.tag, error.message));
                    }
                }
            }
        }

        let _apply_guard = if rule_sets_updated > 0 && is_active_config(state, id)? {
            Some(state.runtime_apply_lock().lock().await)
        } else {
            None
        };
        let mut previous_rule_sets = None;
        let rule_set_err_summary = if rule_set_errors.is_empty() {
            None
        } else {
            Some(format!(
                "rule set refresh failed: {}",
                rule_set_errors.join("; ")
            ))
        };
        let committed = state.db().update_proxy_config_tx(id, |cfg| {
            if !token.is_valid() || cfg.subscription.is_none() {
                return Ok(false);
            }
            previous_rule_sets = Some(cfg.rule_sets.clone());
            if let Some(s) = cfg.subscription.as_mut() {
                if etag.is_some() {
                    s.etag = etag.clone();
                }
                if last_modified.is_some() {
                    s.last_modified = last_modified.clone();
                }
                s.last_checked_at_unix_ms = Some(now);
                // HTTP 304 does not confirm recovery of the running kernel.
                if !subscription_blocks_auto_sync(s) {
                    s.clear_error_state();
                    s.last_error = rule_set_err_summary.clone();
                    s.last_error_phase = rule_set_err_summary
                        .as_ref()
                        .map(|_| "rule_set".to_string());
                }
            }
            cfg.rule_sets = next_rule_sets.clone();
            cfg.updated_at_unix_ms = now;
            Ok(true)
        })?;

        let Some(updated_cfg) = committed else {
            return Err(AppError::conflict(
                "proxy_config",
                id.to_string(),
                "configuration was deleted or detached while syncing",
            ));
        };
        let _ = state.db().clear_scheduler_state(id);
        state.sync_memory_from_db()?;

        if rule_sets_updated > 0 && is_active_config(state, id)? {
            let mut outcome = if _apply_guard.is_some() {
                runtime_apply::apply_active_locked(state, ApplyTrigger::RuleSetUpdated).await?
            } else {
                runtime_apply::apply_active(state, ApplyTrigger::RuleSetUpdated).await?
            };
            if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Failed {
                let raw_reason = outcome
                    .message
                    .clone()
                    .unwrap_or_else(|| "内核拒绝应用更新后的规则集".to_string());
                outcome.local_rolled_back = Some(true);
                let rolled_back = state
                    .db()
                    .update_proxy_config_tx(id, |cfg| {
                        if let Some(prev_rs) = &previous_rule_sets {
                            cfg.rule_sets = prev_rs.clone();
                        }
                        if let Some(s) = cfg.subscription.as_mut() {
                            apply_runtime_failure_to_subscription(
                                s,
                                &outcome,
                                true,
                                raw_reason.clone(),
                            );
                        }
                        cfg.updated_at_unix_ms = now_unix_ms();
                        Ok(true)
                    })?
                    .unwrap_or(updated_cfg);
                let _ = state.sync_memory_from_db();
                outcome.message = Some(outcome.describe_local_restore(&raw_reason));
                return Ok(SyncProxyConfigOutcome {
                    config: redact_for_ui(rolled_back),
                    content_updated: false,
                    rule_sets_updated: 0,
                    apply_outcome: Some(outcome),
                });
            }
            if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Unknown {
                let err_msg = outcome
                    .message
                    .clone()
                    .unwrap_or_else(|| "配置应用结果尚未确认".to_string());
                let marked = state
                    .db()
                    .update_proxy_config_tx(id, |cfg| {
                        if let Some(s) = cfg.subscription.as_mut() {
                            apply_runtime_failure_to_subscription(
                                s,
                                &outcome,
                                false,
                                err_msg.clone(),
                            );
                        }
                        cfg.updated_at_unix_ms = now_unix_ms();
                        Ok(true)
                    })?
                    .unwrap_or(updated_cfg);
                let _ = state.sync_memory_from_db();
                return Ok(SyncProxyConfigOutcome {
                    config: redact_for_ui(marked),
                    content_updated: false,
                    rule_sets_updated,
                    apply_outcome: Some(outcome),
                });
            }
            return Ok(SyncProxyConfigOutcome {
                config: redact_for_ui(state.get_proxy_config(id)?.unwrap_or(updated_cfg)),
                content_updated: false,
                rule_sets_updated,
                apply_outcome: Some(outcome),
            });
        }

        return Ok(SyncProxyConfigOutcome {
            config: redact_for_ui(updated_cfg),
            content_updated: false,
            rule_sets_updated,
            apply_outcome: None,
        });
    }

    if !(200..300).contains(&response.status) {
        let msg = format!("subscription server returned HTTP {}", response.status);
        record_sync_error_with_phase(state, &token, "download", &msg);
        return Err(AppError::internal(msg));
    }

    let userinfo = response
        .headers
        .get("subscription-userinfo")
        .map(|v| subscription_parser::parse_subscription_userinfo(v));
    let body_sha256 = rule_artifact::sha256_hex(&response.body);
    let text = match String::from_utf8(response.body) {
        Ok(t) => t,
        Err(error) => {
            let msg = format!("subscription body is not valid UTF-8: {error}");
            record_sync_error_with_phase(state, &token, "parse", &msg);
            return Err(AppError::invalid_argument(msg));
        }
    };

    let parsed = match subscription_parser::parse_subscription_content(&text, sub.format) {
        Ok(p) => p,
        Err(error) => {
            record_sync_error_with_phase(state, &token, "parse", &error.message);
            return Err(error);
        }
    };

    let (synced_rule_sets, rule_sets_updated) =
        match rule_artifact::sync_remote_rule_sets_for_config(
            state.capabilities().clone(),
            state.db().clone(),
            &parsed.remote_rule_sets,
            &snapshot.rule_sets,
        )
        .await
        {
            Ok(res) => res,
            Err(error) => {
                record_sync_error_with_phase(state, &token, "rule_set", &error.message);
                return Err(error);
            }
        };

    // Validate full composed config (including native schema checks) BEFORE committing replacement.
    let mut candidate = snapshot.clone();
    candidate.content = Some(parsed.content.clone());
    candidate.rule_sets = synced_rule_sets.clone();
    let app = state.get_app_config()?;
    if let Err(error) = validate_composed_candidate(&app, &candidate, state.db().data_dir()) {
        record_sync_error_with_phase(state, &token, "validation", &error.message);
        return Err(error);
    }

    let capabilities = subscription_parser::inspect_capabilities(Some(&parsed.content));

    // Acquire `runtime_apply_lock` ONLY for the short local commit + apply step
    // when this configuration is active (never while downloading).
    let _apply_guard = if is_active_config(state, id)? {
        Some(state.runtime_apply_lock().lock().await)
    } else {
        None
    };

    // Atomic commit inside SQLite IMMEDIATE transaction:
    // - Checks token.is_valid() AND row still exists AND still has subscription.
    // - Replaces `content` and `rule_sets` (remote overwrites local routes).
    // - Preserves `id`, user subscription settings, and latest `selections`!
    let mut previous_snapshot: Option<ProxyConfig> = None;
    let committed = state.db().update_proxy_config_tx(id, |cfg| {
        if !token.is_valid() || cfg.subscription.is_none() {
            return Ok(false);
        }
        previous_snapshot = Some(cfg.clone());
        cfg.content = Some(parsed.content.clone());
        cfg.rule_sets = synced_rule_sets.clone();
        cfg.capabilities = capabilities.clone();
        cfg.updated_at_unix_ms = now;
        if let Some(s) = cfg.subscription.as_mut() {
            s.etag = etag.clone();
            s.last_modified = last_modified.clone();
            s.content_sha256 = Some(body_sha256.clone());
            s.last_checked_at_unix_ms = Some(now);
            s.last_updated_at_unix_ms = Some(now);
            if !subscription_blocks_auto_sync(s) {
                s.clear_error_state();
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

    let apply_outcome = if is_active_config(state, id)? {
        let mut outcome = if _apply_guard.is_some() {
            runtime_apply::apply_active_locked(state, ApplyTrigger::SubscriptionUpdated).await?
        } else {
            runtime_apply::apply_active(state, ApplyTrigger::SubscriptionUpdated).await?
        };
        if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Failed {
            let raw_reason = outcome
                .message
                .clone()
                .unwrap_or_else(|| "内核拒绝应用更新后的订阅配置".to_string());
            let local_restored = previous_snapshot.is_some();
            outcome.local_rolled_back = Some(local_restored);
            let rolled_back = if let Some(prev) = previous_snapshot {
                state
                    .db()
                    .update_proxy_config_tx(id, |cfg| {
                        cfg.content = prev.content.clone();
                        cfg.rule_sets = prev.rule_sets.clone();
                        cfg.capabilities = prev.capabilities.clone();
                        if let (Some(curr_sub), Some(prev_sub)) =
                            (cfg.subscription.as_mut(), prev.subscription.as_ref())
                        {
                            curr_sub.etag = prev_sub.etag.clone();
                            curr_sub.last_modified = prev_sub.last_modified.clone();
                            curr_sub.content_sha256 = prev_sub.content_sha256.clone();
                            curr_sub.last_updated_at_unix_ms = prev_sub.last_updated_at_unix_ms;
                            curr_sub.node_count = prev_sub.node_count;
                            curr_sub.last_checked_at_unix_ms = Some(now);
                            apply_runtime_failure_to_subscription(
                                curr_sub,
                                &outcome,
                                true,
                                raw_reason.clone(),
                            );
                        }
                        cfg.updated_at_unix_ms = now_unix_ms();
                        Ok(true)
                    })?
                    .unwrap_or(updated_cfg)
            } else {
                state
                    .db()
                    .update_proxy_config_tx(id, |cfg| {
                        if let Some(curr_sub) = cfg.subscription.as_mut() {
                            curr_sub.last_checked_at_unix_ms = Some(now);
                            apply_runtime_failure_to_subscription(
                                curr_sub,
                                &outcome,
                                false,
                                raw_reason.clone(),
                            );
                        }
                        cfg.updated_at_unix_ms = now_unix_ms();
                        Ok(true)
                    })?
                    .unwrap_or(updated_cfg)
            };
            let _ = state.sync_memory_from_db();
            if local_restored {
                outcome.message = Some(outcome.describe_local_restore(&raw_reason));
            }
            return Ok(SyncProxyConfigOutcome {
                config: redact_for_ui(rolled_back),
                content_updated: false,
                rule_sets_updated: 0,
                apply_outcome: Some(outcome),
            });
        }
        if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Unknown {
            let err_msg = outcome
                .message
                .clone()
                .unwrap_or_else(|| "配置应用结果尚未确认".to_string());
            let marked = state
                .db()
                .update_proxy_config_tx(id, |cfg| {
                    if let Some(s) = cfg.subscription.as_mut() {
                        apply_runtime_failure_to_subscription(s, &outcome, false, err_msg.clone());
                    }
                    cfg.updated_at_unix_ms = now_unix_ms();
                    Ok(true)
                })?
                .unwrap_or(updated_cfg);
            let _ = state.sync_memory_from_db();
            return Ok(SyncProxyConfigOutcome {
                config: redact_for_ui(marked),
                content_updated: true,
                rule_sets_updated,
                apply_outcome: Some(outcome),
            });
        }
        Some(outcome)
    } else {
        None
    };

    Ok(SyncProxyConfigOutcome {
        config: redact_for_ui(state.get_proxy_config(id)?.unwrap_or(updated_cfg)),
        content_updated: true,
        rule_sets_updated,
        apply_outcome,
    })
}

pub async fn sync_all_subscriptions(state: &AppState) -> AppResult<SyncAllOutcome> {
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
                Ok(_) => succeeded += 1,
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

/// Remove the subscription attribute from a `ProxyConfig`, preserving its
/// existing content and turning it into an ordinary configuration.
pub fn detach_subscription(state: &AppState, id: &str) -> AppResult<ProxyConfig> {
    let current = state
        .get_proxy_config(id)?
        .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?;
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
    core_process::stop_if_running(state).await?;
    state.db().set_active_proxy_config(None)?;
    state.sync_memory_from_db()?;
    Ok(ApplyOutcome::not_submitted(
        ApplyTrigger::SwitchConfig,
        None,
        "active proxy configuration cleared",
    ))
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

    // Immediately fence any in-flight subscription download so it can never
    // resurrect this configuration.
    state.sync_registry().cancel(&input.id);

    let app = state.get_app_config()?;
    let was_active = app.active_proxy_config_id.as_deref() == Some(input.id.as_str());

    if !was_active {
        // Inactive config: pure local SQLite delete; NEVER touches kernel or runtime_apply_lock.
        state.db().delete_proxy_config(&input.id, None)?;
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
        let stopped = core_process::stop_if_running(state).await?;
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

    let _apply_guard = if changed && is_active_config(state, config_id)? {
        Some(state.runtime_apply_lock().lock().await)
    } else {
        None
    };

    let mut previous_rule_set = None;
    let committed = state
        .db()
        .update_proxy_config_tx(config_id, |cfg| {
            if let Some(slot) = cfg.rule_sets.iter_mut().find(|rs| rs.tag == tag) {
                previous_rule_set = Some(slot.clone());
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
        let outcome = if _apply_guard.is_some() {
            runtime_apply::apply_active_locked(state, ApplyTrigger::RuleSetUpdated).await?
        } else {
            runtime_apply::apply_active(state, ApplyTrigger::RuleSetUpdated).await?
        };
        if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Failed {
            let err_msg = outcome.message.clone();
            let rolled_back = state
                .db()
                .update_proxy_config_tx(config_id, |cfg| {
                    if let (Some(slot), Some(prev)) = (
                        cfg.rule_sets.iter_mut().find(|rs| rs.tag == tag),
                        previous_rule_set.as_ref(),
                    ) {
                        *slot = prev.clone();
                        slot.last_error = err_msg.clone();
                        cfg.updated_at_unix_ms = now_unix_ms();
                        Ok(true)
                    } else {
                        Ok(false)
                    }
                })?
                .unwrap_or(committed);
            let _ = state.sync_memory_from_db();
            return Ok((redact_for_ui(rolled_back), Some(outcome)));
        }
        Some(outcome)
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

    let _apply_guard = if updated > 0 && is_active_config(state, config_id)? {
        Some(state.runtime_apply_lock().lock().await)
    } else {
        None
    };

    let mut previous_rule_sets = None;
    let _ = state.db().update_proxy_config_tx(config_id, |cfg| {
        previous_rule_sets = Some(cfg.rule_sets.clone());
        cfg.rule_sets = next_rule_sets.clone();
        cfg.updated_at_unix_ms = now_unix_ms();
        Ok(true)
    })?;
    state.sync_memory_from_db()?;

    let apply_outcome = if updated > 0 && is_active_config(state, config_id)? {
        let outcome = if _apply_guard.is_some() {
            runtime_apply::apply_active_locked(state, ApplyTrigger::RuleSetUpdated).await?
        } else {
            runtime_apply::apply_active(state, ApplyTrigger::RuleSetUpdated).await?
        };
        if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Failed {
            let err_msg = outcome
                .message
                .clone()
                .unwrap_or_else(|| "规则集应用失败，已恢复原版本".into());
            let _ = state.db().update_proxy_config_tx(config_id, |cfg| {
                if let Some(prev) = &previous_rule_sets {
                    cfg.rule_sets = prev.clone();
                    cfg.updated_at_unix_ms = now_unix_ms();
                    Ok(true)
                } else {
                    Ok(false)
                }
            });
            let _ = state.sync_memory_from_db();
            errors.push(err_msg);
            return Ok((
                RuleSetUpdateSummary {
                    total,
                    updated: 0,
                    unchanged,
                    failed: failed + updated,
                    errors,
                },
                Some(outcome),
            ));
        }
        Some(outcome)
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

    let preview_cfg = match existing {
        Some(mut prev) => {
            prev.name = name.clone();
            prev.content = Some(parsed.content.clone());
            prev.rule_sets = synced_rule_sets.clone();
            prev.managed_source = Some(managed_source.clone());
            prev.capabilities = capabilities.clone();
            prev.updated_at_unix_ms = now;
            if let Some(s) = prev.subscription.as_mut() {
                s.url = url.clone();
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
            id: id.clone(),
            name: name.clone(),
            position: next_position(state)?,
            content: Some(parsed.content.clone()),
            subscription: Some(SubscriptionOptions {
                url: url.clone(),
                enabled: false,
                update_interval_secs: 0,
                format,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                last_updated_at_unix_ms: Some(now),
                last_checked_at_unix_ms: Some(now),
                last_error: None,
                last_error_phase: None,
                last_error_rolled_back: None,
                last_error_local_rolled_back: None,
                last_error_runtime_rollback_status: None,
                last_error_retryable: None,
                node_count: Some(parsed.node_count),
                upload_bytes: None,
                download_bytes: None,
                used_bytes: input.used_bytes,
                total_bytes: input.total_bytes,
                expire_at_unix_ms: input.expire_at_unix_ms,
            }),
            selections: BTreeMap::new(),
            rule_sets: synced_rule_sets.clone(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: Some(managed_source.clone()),
            revision: 1,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
            capabilities: capabilities.clone(),
        },
    };

    let app_cfg = state.get_app_config()?;
    validate_composed_candidate(&app_cfg, &preview_cfg, state.db().data_dir())?;
    authorize()?;

    // Acquire `runtime_apply_lock` ONLY for the short local DB commit + apply
    // phase when this managed config is currently active.
    let _apply_guard = if app.is_some() && is_active_config(state, &id)? {
        Some(state.runtime_apply_lock().lock().await)
    } else {
        None
    };

    // Use atomic transactional update for existing managed configs so
    // concurrent `selections`, `dns_preference`, `endpoint_preferences`, and
    // `proxy_mode` updates are never clobbered by a plugin sync.
    let mut previous_snapshot: Option<ProxyConfig> = None;
    let mut cfg = if let Some(updated) = state.db().update_proxy_config_tx(&id, |prev| {
        previous_snapshot = Some(prev.clone());
        prev.name = name.clone();
        prev.content = Some(parsed.content.clone());
        prev.rule_sets = synced_rule_sets.clone();
        prev.managed_source = Some(managed_source.clone());
        prev.capabilities = capabilities.clone();
        prev.updated_at_unix_ms = now;
        if let Some(s) = prev.subscription.as_mut() {
            s.url = url.clone();
            s.format = format;
            s.last_checked_at_unix_ms = Some(now);
            s.last_updated_at_unix_ms = Some(now);
            s.clear_error_state();
            s.node_count = Some(parsed.node_count);
            s.used_bytes = input.used_bytes.or(s.used_bytes);
            s.total_bytes = input.total_bytes.or(s.total_bytes);
            s.expire_at_unix_ms = input.expire_at_unix_ms.or(s.expire_at_unix_ms);
        }
        Ok(true)
    })? {
        updated
    } else {
        let mut fresh = preview_cfg;
        state.db().upsert_proxy_config(&mut fresh, None, false)?;
        fresh
    };
    state.sync_memory_from_db()?;

    if app.is_some() && is_active_config(state, &id)? {
        let outcome = if _apply_guard.is_some() {
            runtime_apply::apply_active_locked(state, ApplyTrigger::SubscriptionUpdated).await?
        } else {
            runtime_apply::apply_active(state, ApplyTrigger::SubscriptionUpdated).await?
        };
        if let Err(err) = check_switch(&outcome) {
            // Roll back persisted DB & memory state ONLY on explicit kernel
            // rejection (`ApplyStatus::Failed`). On `Unknown`/`InProgress` the
            // kernel may already have committed the replacement, so never roll back.
            if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Failed {
                rollback_managed_config_after_rejection(
                    state,
                    &id,
                    previous_snapshot.as_ref(),
                    now,
                    &outcome,
                );
            } else if outcome.status == crate::configuration::runtime_apply::ApplyStatus::Unknown {
                let raw_reason = outcome
                    .message
                    .clone()
                    .unwrap_or_else(|| "配置应用结果尚未确认".to_string());
                let _ = state.db().update_proxy_config_tx(&id, |cfg| {
                    if let Some(sub) = cfg.subscription.as_mut() {
                        sub.last_checked_at_unix_ms = Some(now);
                        apply_runtime_failure_to_subscription(
                            sub,
                            &outcome,
                            false,
                            raw_reason.clone(),
                        );
                    }
                    cfg.updated_at_unix_ms = now_unix_ms();
                    Ok(true)
                });
                let _ = state.sync_memory_from_db();
            }
            return Err(err);
        }
    }
    if let Some(handle) = app {
        let _ = handle.emit("proxy-configs:updated", &id);
    }

    // Refresh returned copy if needed without exposing sealed content.
    cfg.content_redacted = None;
    Ok(redact_for_ui(cfg))
}

fn rollback_managed_config_after_rejection(
    state: &AppState,
    id: &str,
    previous: Option<&ProxyConfig>,
    checked_at_unix_ms: u64,
    outcome: &runtime_apply::ApplyOutcome,
) {
    let raw_reason = outcome
        .message
        .clone()
        .unwrap_or_else(|| "内核拒绝应用托管订阅配置".to_string());
    match previous {
        Some(prev) => {
            let _ = state.db().update_proxy_config_tx(id, |cfg| {
                cfg.name = prev.name.clone();
                cfg.content = prev.content.clone();
                cfg.rule_sets = prev.rule_sets.clone();
                cfg.managed_source = prev.managed_source.clone();
                cfg.capabilities = prev.capabilities.clone();
                if let (Some(curr_sub), Some(prev_sub)) =
                    (cfg.subscription.as_mut(), prev.subscription.as_ref())
                {
                    curr_sub.url = prev_sub.url.clone();
                    curr_sub.format = prev_sub.format;
                    curr_sub.last_updated_at_unix_ms = prev_sub.last_updated_at_unix_ms;
                    curr_sub.node_count = prev_sub.node_count;
                    curr_sub.used_bytes = prev_sub.used_bytes;
                    curr_sub.total_bytes = prev_sub.total_bytes;
                    curr_sub.expire_at_unix_ms = prev_sub.expire_at_unix_ms;
                    curr_sub.last_checked_at_unix_ms = Some(checked_at_unix_ms);
                    apply_runtime_failure_to_subscription(
                        curr_sub,
                        outcome,
                        true,
                        raw_reason.clone(),
                    );
                }
                cfg.updated_at_unix_ms = now_unix_ms();
                Ok(true)
            });
        }
        None => {
            let _ = state.db().delete_proxy_config(id, None);
        }
    }
    let _ = state.sync_memory_from_db();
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

pub(crate) async fn run_scheduler_tick(state: &AppState, app: Option<&AppHandle>) {
    let now = now_unix_ms();
    let due_ids = collect_due_config_ids(state, now).unwrap_or_default();
    for id in due_ids {
        if state.is_shutting_down() {
            break;
        }
        if state.sync_registry().is_in_flight(&id) {
            continue;
        }
        match sync_subscription(state, &id).await {
            Ok(outcome) => {
                if let Some(apply) = outcome.apply_outcome.as_ref() {
                    if matches!(
                        apply.status,
                        crate::configuration::runtime_apply::ApplyStatus::Failed
                            | crate::configuration::runtime_apply::ApplyStatus::Unknown
                    ) {
                        let _ = record_scheduler_failure(state, &id, now_unix_ms());
                    }
                }
                if let Some(handle) = app {
                    let _ = handle.emit("proxy-configs:updated", &id);
                }
            }
            Err(_) => {
                let _ = record_scheduler_failure(state, &id, now_unix_ms());
                if let Some(handle) = app {
                    let _ = handle.emit("proxy-configs:updated", &id);
                }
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
        if !sub.enabled || sub.update_interval_secs < 60 {
            continue;
        }
        // Pause scheduled auto-retries whenever the previous runtime apply
        // outcome is uncertain, runtime rollback failed/unconfirmed, or the
        // kernel explicitly reported that safe retry is not permitted.
        if subscription_blocks_auto_sync(sub) {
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

fn record_sync_error_if_valid(
    state: &AppState,
    token: &crate::state::sync_registry::SyncToken,
    message: &str,
) {
    record_sync_error_with_phase(state, token, "download", message);
}

fn record_sync_error_with_phase(
    state: &AppState,
    token: &crate::state::sync_registry::SyncToken,
    phase: &str,
    message: &str,
) {
    let now = now_unix_ms();
    let _ = state.db().update_proxy_config_tx(token.config_id(), |cfg| {
        if !token.is_valid() || cfg.subscription.is_none() {
            return Ok(false);
        }
        if let Some(sub) = cfg.subscription.as_mut() {
            sub.last_checked_at_unix_ms = Some(now);
            // The manual caller receives the download/validation error directly.
            // Keep a persisted runtime veto until a confirmed apply clears it.
            if !subscription_blocks_auto_sync(sub) {
                sub.clear_error_state();
                sub.last_error = Some(message.to_string());
                sub.last_error_phase = Some(phase.to_string());
            }
        }
        cfg.updated_at_unix_ms = now;
        Ok(true)
    });
    let _ = state.sync_memory_from_db();
}

/// Record correlated runtime-apply failure metadata on a subscription without
/// conflating local DB restore with kernel runtime rollback.
pub(crate) fn apply_runtime_failure_to_subscription(
    sub: &mut SubscriptionOptions,
    outcome: &runtime_apply::ApplyOutcome,
    local_rolled_back: bool,
    raw_reason: String,
) {
    // Another rejected candidate is not recovery of an earlier live fault.
    if subscription_blocks_auto_sync(sub) && !outcome.blocks_auto_retry() {
        return;
    }
    sub.last_error = Some(raw_reason);
    sub.last_error_phase = Some(outcome.subscription_error_phase().to_string());
    sub.last_error_local_rolled_back = Some(local_rolled_back);
    sub.last_error_runtime_rollback_status = outcome
        .runtime_rollback_status
        .map(|status| status.as_str().to_string());
    sub.last_error_retryable = outcome.retryable;
    sub.last_error_rolled_back = Some(local_rolled_back && outcome.runtime_rollback_proven_safe());
}

/// Returns `true` when scheduled auto-sync MUST pause until the user completes
/// an explicit recovery (uncertain outcome, rollback failed/unconfirmed, or
/// kernel explicitly marked the state non-retryable).
pub(crate) fn subscription_blocks_auto_sync(sub: &SubscriptionOptions) -> bool {
    if sub.last_error_retryable == Some(false) {
        return true;
    }
    matches!(
        sub.last_error_phase.as_deref(),
        Some(
            "runtime_apply_unknown"
                | "runtime_apply_rollback_failed"
                | "runtime_apply_rollback_unconfirmed"
                | "runtime_apply_non_retryable"
        )
    ) || matches!(
        sub.last_error_runtime_rollback_status.as_deref(),
        Some("failed" | "unconfirmed")
    )
}

/// Lift persisted `runtime_apply_*` error restrictions and scheduler backoff on
/// a profile once a subsequent runtime apply (e.g. kernel restart, edit,
/// manual sync, or profile re-activation) succeeds cleanly.
pub(crate) fn clear_runtime_apply_errors_for_profile(state: &AppState, config_id: &str) {
    let mut cleared = false;
    let _ = state.db().update_proxy_config_tx(config_id, |cfg| {
        let Some(sub) = cfg.subscription.as_mut() else {
            return Ok(false);
        };
        let is_runtime_apply_error = sub
            .last_error_phase
            .as_deref()
            .is_some_and(|phase| phase.starts_with("runtime_apply_"))
            || sub.last_error_runtime_rollback_status.is_some()
            || sub.last_error_retryable == Some(false);
        if !is_runtime_apply_error {
            return Ok(false);
        }
        sub.clear_error_state();
        cfg.updated_at_unix_ms = now_unix_ms();
        cleared = true;
        Ok(true)
    });
    if cleared {
        let _ = state.db().clear_scheduler_state(config_id);
        let _ = state.sync_memory_from_db();
    }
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

fn validate_composed_candidate(
    app: &crate::models::app_config::AppConfig,
    config: &ProxyConfig,
    data_dir: &std::path::Path,
) -> AppResult<()> {
    let bundle = compose::build_runtime_config(app, config, data_dir, None)?;
    native_validation::validate_composed_runtime_config(&bundle.kernel_config, data_dir)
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
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "imported configuration content must not be empty",
        ));
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if value.is_object() {
            return Ok(value);
        }
    }
    let parsed =
        subscription_parser::parse_subscription_content(trimmed, SubscriptionFormat::Auto)?;
    Ok(parsed.content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::route_editor::{RouteRuleRow, SaveRoutesInput};
    use serde_json::json;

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
            id: "sub-detach-1".into(),
            name: "Sub".into(),
            position: 0,
            content: Some(sample_json("node-1")),
            subscription: Some(SubscriptionOptions {
                url: "https://example.invalid/sub".into(),
                enabled: true,
                update_interval_secs: 600,
                format: SubscriptionFormat::Auto,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                last_updated_at_unix_ms: None,
                last_checked_at_unix_ms: None,
                last_error: None,
                last_error_phase: None,
                last_error_rolled_back: None,
                last_error_local_rolled_back: None,
                last_error_runtime_rollback_status: None,
                last_error_retryable: None,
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
            proxy_mode: None,
            content_redacted: None,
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

    #[tokio::test]
    async fn import_uses_capability_lease_and_rejects_invalid_schema_and_duplicate_keys() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();

        // 1. Invalid schema JSON (even when structurally object-shaped) is rejected before touching SQLite.
        let mut bad_schema = sample_json("bad-node");
        bad_schema["unknown_top_field"] = json!(123);
        let invalid_err = import(
            &state,
            ImportProxyConfigInput {
                name: "Bad Schema".into(),
                content: Some(bad_schema.to_string()),
                path: None,
                activate: false,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(invalid_err.code, "native_validation_failed");
        assert!(list(&state).unwrap().is_empty());

        // 2. Duplicate keys in raw JSON are rejected before saving.
        let dup_json = r#"{"outbounds":[{"tag":"direct","protocol":{"type":"direct"}}],"route":{"rules":[],"final":{"type":"direct"}},"route":{"rules":[],"final":{"type":"direct"}}}"#;
        let dup_err = import(
            &state,
            ImportProxyConfigInput {
                name: "Dup Keys".into(),
                content: Some(dup_json.into()),
                path: None,
                activate: false,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(dup_err.code, "native_validation_failed");
        assert!(list(&state).unwrap().is_empty());

        // 3. Valid file import runs through capability lease (`file.read` + `configuration.prepare`).
        let file_path = dir.path().join("valid-import.json");
        std::fs::write(&file_path, sample_json("file-node").to_string()).unwrap();
        let (imported, _) = import(
            &state,
            ImportProxyConfigInput {
                name: "From File".into(),
                content: None,
                path: Some(file_path.to_string_lossy().into_owned()),
                activate: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(imported.name, "From File");
        let ops = state.capabilities().operations();
        assert!(ops.iter().any(|op| op.capability == "file.read"));
        assert!(ops
            .iter()
            .any(|op| op.capability == "configuration.prepare"));
    }

    #[tokio::test]
    async fn managed_config_rollback_restores_db_and_memory_preserving_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let id = managed_config_id("zboard", "prov-1", "sub-1");
        let now = now_unix_ms();

        let mut original = ProxyConfig {
            id: id.clone(),
            name: "Managed V1".into(),
            position: 0,
            content: Some(sample_json("node-v1")),
            subscription: Some(SubscriptionOptions {
                url: "https://example.invalid/managed".into(),
                enabled: false,
                update_interval_secs: 0,
                format: SubscriptionFormat::Auto,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                last_updated_at_unix_ms: Some(now),
                last_checked_at_unix_ms: Some(now),
                last_error: None,
                last_error_phase: None,
                last_error_rolled_back: None,
                last_error_local_rolled_back: None,
                last_error_runtime_rollback_status: None,
                last_error_retryable: None,
                node_count: Some(1),
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
            }),
            selections: BTreeMap::from([("Proxy".into(), "node-v1".into())]),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: crate::models::proxy_config::ProxyDnsPreference::UseClient,
            proxy_mode: Some(crate::models::proxy_config::ProxyModePreference {
                mode: crate::models::gui_core::GuiProxyMode::Rule,
                global_outbound: None,
            }),
            content_redacted: None,
            managed_source: Some(ManagedSource {
                plugin_id: "zboard".into(),
                provider_id: "prov-1".into(),
                remote_subscription_id: "sub-1".into(),
                revision: Some("rev-1".into()),
                source_name: Some("ZBoard".into()),
                sealed: true,
            }),
            revision: 1,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
            capabilities: Default::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut original, None, false)
            .unwrap();
        state.sync_memory_from_db().unwrap();

        // Simulate writing a new managed payload into SQLite before kernel rejection.
        state
            .db()
            .update_proxy_config_tx(&id, |cfg| {
                cfg.name = "Managed V2".into();
                cfg.content = Some(sample_json("node-v2-rejected"));
                Ok(true)
            })
            .unwrap();
        state.sync_memory_from_db().unwrap();

        let mut failed_outcome = runtime_apply::ApplyOutcome::from_error(
            ApplyTrigger::SubscriptionUpdated,
            Some(id.clone()),
            &AppError::internal("kernel rejected v2"),
        );
        failed_outcome.runtime_rollback_status =
            Some(runtime_apply::RuntimeRollbackStatus::Restored);
        failed_outcome.retryable = Some(true);
        rollback_managed_config_after_rejection(
            &state,
            &id,
            Some(&original),
            now + 5000,
            &failed_outcome,
        );

        // Memory, DB, and a fresh reopen all match the original V1 content & user preferences.
        let in_mem = state.get_proxy_config(&id).unwrap().unwrap();
        assert_eq!(in_mem.name, "Managed V1");
        assert_eq!(in_mem.content, Some(sample_json("node-v1")));
        assert_eq!(
            in_mem.selections.get("Proxy").map(String::as_str),
            Some("node-v1")
        );
        assert_eq!(
            in_mem.dns_preference,
            crate::models::proxy_config::ProxyDnsPreference::UseClient
        );
        assert_eq!(
            in_mem.subscription.as_ref().unwrap().last_error.as_deref(),
            Some("kernel rejected v2")
        );

        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        let on_disk = reopened.get_proxy_config(&id).unwrap().unwrap();
        assert_eq!(on_disk.content, Some(sample_json("node-v1")));
    }

    #[test]
    fn scheduler_pauses_auto_retry_while_apply_outcome_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let now = now_unix_ms();
        let mut cfg = ProxyConfig {
            id: "sub-unknown".into(),
            name: "Unknown Apply Sub".into(),
            position: 0,
            content: Some(serde_json::json!({"outbounds": []})),
            subscription: Some(SubscriptionOptions {
                url: "https://example.test/sub".into(),
                enabled: true,
                update_interval_secs: 60,
                format: SubscriptionFormat::Auto,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                last_updated_at_unix_ms: Some(now - 3_600_000),
                last_checked_at_unix_ms: Some(now - 3_600_000),
                last_error: Some("配置已保存，但内核应用状态尚未确认".into()),
                last_error_phase: Some("runtime_apply_unknown".into()),
                last_error_rolled_back: Some(false),
                last_error_local_rolled_back: None,
                last_error_runtime_rollback_status: None,
                last_error_retryable: None,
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
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: now - 3_600_000,
            updated_at_unix_ms: now - 3_600_000,
            capabilities: Default::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut cfg, None, false)
            .unwrap();
        state.sync_memory_from_db().unwrap();
        assert!(
            collect_due_config_ids(&state, now).unwrap().is_empty(),
            "unknown apply state must pause automatic retry until user checks state"
        );

        // Once the error is a regular download failure (not unknown), scheduler resumes normally.
        state
            .db()
            .update_proxy_config_tx("sub-unknown", |c| {
                c.subscription.as_mut().unwrap().last_error_phase = Some("download".into());
                Ok(true)
            })
            .unwrap();
        state.sync_memory_from_db().unwrap();
        assert_eq!(
            collect_due_config_ids(&state, now).unwrap(),
            vec!["sub-unknown".to_string()]
        );
    }

    #[tokio::test]
    async fn editing_subscription_url_clears_stale_error_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let now = now_unix_ms();
        let mut cfg = ProxyConfig {
            id: "sub-edit".into(),
            name: "Sub".into(),
            position: 0,
            content: Some(serde_json::json!({"outbounds": []})),
            subscription: Some(SubscriptionOptions {
                url: "https://old.example.test/sub".into(),
                enabled: true,
                update_interval_secs: 3600,
                format: SubscriptionFormat::Auto,
                user_agent: None,
                etag: Some("\"v1\"".into()),
                last_modified: None,
                content_sha256: None,
                last_updated_at_unix_ms: Some(now - 10_000),
                last_checked_at_unix_ms: Some(now - 10_000),
                last_error: Some("subscription server returned HTTP 502".into()),
                last_error_phase: Some("download".into()),
                last_error_rolled_back: Some(false),
                last_error_local_rolled_back: None,
                last_error_runtime_rollback_status: None,
                last_error_retryable: None,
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
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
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

        let (updated, _) = update(
            &state,
            UpdateProxyConfigInput {
                id: "sub-edit".into(),
                expected_revision: Some(1),
                name: None,
                content: None,
                subscription: Some(crate::models::proxy_config::SubscriptionOptionsPatch {
                    url: Some("https://new.example.test/sub".into()),
                    enabled: None,
                    update_interval_secs: None,
                    format: None,
                    user_agent: None,
                }),
            },
        )
        .await
        .unwrap();

        let sub = updated.subscription.unwrap();
        assert_eq!(sub.url, "https://new.example.test/sub");
        assert_eq!(sub.last_error, None);
        assert_eq!(sub.last_error_phase, None);
        assert_eq!(sub.last_error_rolled_back, None);
        assert_eq!(sub.etag, None);
    }

    #[test]
    fn local_db_restore_never_masquerades_as_kernel_rollback_and_blocks_unsafe_auto_sync() {
        use crate::configuration::runtime_apply::{
            ApplyOutcome, ApplyStatus, RuntimeRollbackStatus,
        };

        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let now = now_unix_ms();

        let make_sub = |id: &str| ProxyConfig {
            id: id.into(),
            name: id.into(),
            position: 0,
            content: Some(serde_json::json!({"outbounds": []})),
            subscription: Some(SubscriptionOptions {
                url: "https://example.test/sub".into(),
                enabled: true,
                update_interval_secs: 60,
                format: SubscriptionFormat::Auto,
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                last_updated_at_unix_ms: Some(now - 3_600_000),
                last_checked_at_unix_ms: Some(now - 3_600_000),
                last_error: None,
                last_error_phase: None,
                last_error_rolled_back: None,
                last_error_local_rolled_back: None,
                last_error_runtime_rollback_status: None,
                last_error_retryable: None,
                node_count: Some(3),
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
            }),
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: now - 3_600_000,
            updated_at_unix_ms: now - 3_600_000,
            capabilities: Default::default(),
        };

        // Scenario 3 & 5 & 8: local DB restored, but kernel rollback FAILED & retryable=false.
        let mut sub_failed = make_sub("sub-rollback-failed");
        let outcome_failed = ApplyOutcome {
            status: ApplyStatus::Failed,
            trigger: ApplyTrigger::SubscriptionUpdated,
            profile_id: Some("sub-rollback-failed".into()),
            core_instance_id: None,
            config_revision: None,
            message: Some("proxy rollback failed".into()),
            stage: Some("rollback".into()),
            runtime_rollback_status: Some(RuntimeRollbackStatus::Failed),
            retryable: Some(false),
            local_rolled_back: Some(true),
        };
        apply_runtime_failure_to_subscription(
            sub_failed.subscription.as_mut().unwrap(),
            &outcome_failed,
            true,
            "proxy rollback failed".into(),
        );
        let sub_meta = sub_failed.subscription.as_ref().unwrap();
        assert_eq!(
            sub_meta.last_error_phase.as_deref(),
            Some("runtime_apply_rollback_failed")
        );
        assert_eq!(sub_meta.last_error_local_rolled_back, Some(true));
        assert_eq!(sub_meta.last_error_rolled_back, Some(false));
        assert_eq!(
            sub_meta.last_error_runtime_rollback_status.as_deref(),
            Some("failed")
        );
        assert_eq!(sub_meta.last_error_retryable, Some(false));
        assert!(subscription_blocks_auto_sync(sub_meta));

        state
            .db()
            .upsert_proxy_config(&mut sub_failed, None, true)
            .unwrap();
        state.sync_memory_from_db().unwrap();
        assert!(
            collect_due_config_ids(&state, now).unwrap().is_empty(),
            "rollback_failed + retryable=false MUST pause scheduled auto-sync"
        );

        // Scenario 4: rollback_unconfirmed also pauses auto-sync.
        let mut sub_unconfirmed = make_sub("sub-unconfirmed");
        let outcome_unconfirmed = ApplyOutcome {
            status: ApplyStatus::Failed,
            trigger: ApplyTrigger::SubscriptionUpdated,
            profile_id: Some("sub-unconfirmed".into()),
            core_instance_id: None,
            config_revision: None,
            message: Some("rollback unconfirmed".into()),
            stage: Some("rollback".into()),
            runtime_rollback_status: Some(RuntimeRollbackStatus::Unconfirmed),
            retryable: Some(false),
            local_rolled_back: Some(true),
        };
        apply_runtime_failure_to_subscription(
            sub_unconfirmed.subscription.as_mut().unwrap(),
            &outcome_unconfirmed,
            true,
            "rollback unconfirmed".into(),
        );
        assert_eq!(
            sub_unconfirmed
                .subscription
                .as_ref()
                .unwrap()
                .last_error_rolled_back,
            Some(false)
        );
        assert!(subscription_blocks_auto_sync(
            sub_unconfirmed.subscription.as_ref().unwrap()
        ));

        // Scenario 1: kernel confirmed restored + retryable=true -> safe rejection, scheduler stays eligible.
        let mut sub_restored = make_sub("sub-restored");
        let outcome_restored = ApplyOutcome {
            status: ApplyStatus::Failed,
            trigger: ApplyTrigger::SubscriptionUpdated,
            profile_id: Some("sub-restored".into()),
            core_instance_id: None,
            config_revision: None,
            message: Some("port conflict".into()),
            stage: Some("reconcile".into()),
            runtime_rollback_status: Some(RuntimeRollbackStatus::Restored),
            retryable: Some(true),
            local_rolled_back: Some(true),
        };
        apply_runtime_failure_to_subscription(
            sub_restored.subscription.as_mut().unwrap(),
            &outcome_restored,
            true,
            "port conflict".into(),
        );
        assert_eq!(
            sub_restored
                .subscription
                .as_ref()
                .unwrap()
                .last_error_rolled_back,
            Some(true)
        );
        assert!(!subscription_blocks_auto_sync(
            sub_restored.subscription.as_ref().unwrap()
        ));

        // A later manual download failure cannot authorize scheduled runtime retries.
        let token = state
            .sync_registry()
            .try_begin("sub-rollback-failed")
            .unwrap();
        record_sync_error_if_valid(&state, &token, "HTTP 502");
        drop(token);
        let later = now + 3_600_000;
        assert!(collect_due_config_ids(&state, later).unwrap().is_empty());
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        assert!(collect_due_config_ids(&reopened, later).unwrap().is_empty());
        let persisted = reopened
            .get_proxy_config("sub-rollback-failed")
            .unwrap()
            .unwrap();
        drop(reopened);
        let mut metadata = persisted.subscription.unwrap();
        assert_eq!(metadata.last_error_retryable, Some(false));
        assert_eq!(
            metadata.last_error_runtime_rollback_status.as_deref(),
            Some("failed")
        );

        let rejected = ApplyOutcome::pre_apply_failed(
            ApplyTrigger::SubscriptionUpdated,
            Some("sub-rollback-failed".into()),
            &AppError::invalid_argument("invalid candidate"),
        );
        apply_runtime_failure_to_subscription(&mut metadata, &rejected, true, "invalid".into());
        assert!(subscription_blocks_auto_sync(&metadata));

        // Scenario 9: effective recovery clears runtime_apply_* restriction & resumes auto-sync.
        clear_runtime_apply_errors_for_profile(&state, "sub-rollback-failed");
        let recovered = state
            .get_proxy_config("sub-rollback-failed")
            .unwrap()
            .unwrap();
        let rec_sub = recovered.subscription.as_ref().unwrap();
        assert_eq!(rec_sub.last_error, None);
        assert_eq!(rec_sub.last_error_phase, None);
        assert_eq!(rec_sub.last_error_retryable, None);
        assert_eq!(rec_sub.last_error_runtime_rollback_status, None);
        assert_eq!(
            collect_due_config_ids(&state, later).unwrap(),
            vec!["sub-rollback-failed".to_string()]
        );

        // Unrelated download errors are NOT cleared by runtime apply recovery.
        state
            .db()
            .update_proxy_config_tx("sub-rollback-failed", |c| {
                let s = c.subscription.as_mut().unwrap();
                s.last_error = Some("HTTP 502".into());
                s.last_error_phase = Some("download".into());
                Ok(true)
            })
            .unwrap();
        state.sync_memory_from_db().unwrap();
        clear_runtime_apply_errors_for_profile(&state, "sub-rollback-failed");
        assert_eq!(
            state
                .get_proxy_config("sub-rollback-failed")
                .unwrap()
                .unwrap()
                .subscription
                .unwrap()
                .last_error_phase
                .as_deref(),
            Some("download")
        );
    }
}
