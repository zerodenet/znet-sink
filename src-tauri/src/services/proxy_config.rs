use serde_json::Value;
use tauri::{AppHandle, Manager, State};

use crate::errors::{AppError, AppResult};
use crate::kernel::adapter::KernelAdapter;
use crate::kernel::zero::ZeroAdapter;
use crate::models::core_process::CoreProcessState;
use crate::models::proxy_config::{
    ProxyConfigCapabilities, ProxyConfigImport, ProxyConfigProfile, ProxyConfigUpsert,
};
use crate::models::subscription::{ManagedSubscriptionSource, SubscriptionProfile};
use crate::services::common::{
    generated_store_id, lock, normalize_optional, normalize_required, now_unix_ms,
};
use crate::services::{core_config, core_process, system_proxy_guard};
use crate::state::app_state::AppState;

fn normalize_config_format(input: Option<String>) -> AppResult<String> {
    let Some(format) = normalize_optional(input) else {
        return Ok("json".to_string());
    };

    if format.trim().eq_ignore_ascii_case("json") {
        Ok("json".to_string())
    } else {
        Err(AppError::invalid_argument(
            "proxy config format must be json",
        ))
    }
}

fn normalize_active_flag(items: &mut [ProxyConfigProfile]) {
    let mut active_index = None;
    for (index, item) in items.iter_mut().enumerate() {
        if item.active {
            if active_index.is_none() {
                active_index = Some(index);
            } else {
                item.active = false;
            }
        }
    }

    // No active profile is a durable user choice after confirmed stop/removal.
}

pub fn list(state: State<'_, AppState>) -> AppResult<Vec<ProxyConfigProfile>> {
    Ok(lock(state.proxy_configs(), "proxy_config")?.clone())
}

pub fn get(state: State<'_, AppState>, id: String) -> AppResult<ProxyConfigProfile> {
    let id = normalize_required(id, "id")?;
    lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.id == id)
        .cloned()
        .ok_or_else(|| AppError::not_found("proxy_config", id))
}

pub fn upsert(
    state: State<'_, AppState>,
    input: ProxyConfigUpsert,
) -> AppResult<ProxyConfigProfile> {
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    let (next, profile) = build_upsert_profiles(&previous, input)?;
    persist_profile_transition(state.inner(), &previous, next)?;
    Ok(profile)
}

pub(crate) fn build_upsert_profiles(
    previous: &[ProxyConfigProfile],
    input: ProxyConfigUpsert,
) -> AppResult<(Vec<ProxyConfigProfile>, ProxyConfigProfile)> {
    let name = normalize_required(input.name, "name")?;
    let id = normalize_optional(input.id).unwrap_or_else(|| generated_store_id("proxy-config"));
    let kernel = normalize_optional(input.kernel).unwrap_or_else(|| "zero".to_string());
    let format = normalize_config_format(input.format)?;
    let path = normalize_optional(input.path);
    let active = input.active.unwrap_or_else(|| {
        previous
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.active)
            .unwrap_or(previous.is_empty())
    });
    let updated_at_unix_ms = now_unix_ms();
    let capabilities = analyze_capabilities(input.content.as_ref());

    let existing_profile = previous.iter().find(|profile| profile.id == id);
    // Creation time is written once: a brand-new configuration starts at the
    // upsert time, while renames, content edits and subscription syncs keep the
    // original value for the lifetime of the record.
    let created_at_unix_ms = existing_profile
        .map(|profile| profile.created_at_unix_ms)
        .unwrap_or(updated_at_unix_ms);
    let profile = ProxyConfigProfile {
        policy_selections: existing_profile
            .map(|profile| profile.policy_selections.clone())
            .unwrap_or_default(),
        id: id.clone(),
        name,
        kernel,
        format,
        path,
        content: input.content,
        active,
        managed_source: existing_profile.and_then(|profile| profile.managed_source.clone()),
        preserve_rules: input
            .preserve_rules
            .or_else(|| existing_profile.and_then(|profile| profile.preserve_rules)),
        prefer_profile_dns: input
            .prefer_profile_dns
            .or_else(|| existing_profile.and_then(|profile| profile.prefer_profile_dns)),
        updated_at_unix_ms,
        created_at_unix_ms,
        capabilities,
    };

    let mut profiles = previous.to_vec();
    if profile.active {
        for item in profiles.iter_mut() {
            item.active = false;
        }
    }

    match profiles.iter_mut().find(|item| item.id == id) {
        Some(existing) => {
            *existing = profile.clone();
        }
        None => profiles.push(profile.clone()),
    }
    normalize_active_flag(&mut profiles);
    let profile = profiles
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .ok_or_else(|| AppError::internal("failed to persist proxy config"))?;
    Ok((profiles, profile))
}

pub(crate) use crate::configuration::persistence::commit as persist_profile_transition;

pub fn import(
    state: State<'_, AppState>,
    input: ProxyConfigImport,
) -> AppResult<ProxyConfigProfile> {
    let input = import_to_upsert(state.capabilities(), input)?;
    upsert(state, input)
}

fn import_to_upsert(
    manager: &znet_client_core::capability::Manager,
    input: ProxyConfigImport,
) -> AppResult<ProxyConfigUpsert> {
    let preserve_rules = input.preserve_rules != Some(false);
    let mut parsed = crate::configuration::material::import_with_options(
        manager,
        input.content,
        normalize_optional(input.path.clone()),
        preserve_rules,
    )?;
    if !preserve_rules {
        crate::services::subscription::advanced::strip_imported_route_rules(&mut parsed);
    }
    Ok(ProxyConfigUpsert {
        id: input.id,
        name: input.name,
        kernel: input.kernel,
        format: Some(normalize_config_format(input.format)?),
        path: input.path,
        content: Some(parsed),
        active: input.active,
        preserve_rules: input.preserve_rules,
        prefer_profile_dns: input.prefer_profile_dns,
    })
}

/// Compose and natively validate a candidate Zero profile BEFORE persisting it
/// over previously confirmed material (covers `reload_after_update == false`,
/// non-running updates, and post-prune writebacks).
pub(crate) fn validate_profile_before_persist(
    state: &AppState,
    next_profiles: &[ProxyConfigProfile],
    next_subscriptions: &[SubscriptionProfile],
    profile: &ProxyConfigProfile,
) -> AppResult<()> {
    if profile.kernel != "zero" {
        return Ok(());
    }
    let Some(source) = profile.content.as_ref() else {
        return Ok(());
    };
    let app = lock(state.app_config(), "app_config")?.clone();
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns_from(
        next_profiles,
        next_subscriptions,
        Some(&profile.id),
        Some(source),
    );
    let preserve_rules = crate::configuration::composition::resolve_preserve_rules_from(
        next_profiles,
        next_subscriptions,
        Some(&profile.id),
        Some(source),
    );
    let effective_source = if preserve_rules {
        source.clone()
    } else {
        let mut stripped = source.clone();
        crate::services::subscription::advanced::strip_imported_route_rules(&mut stripped);
        stripped
    };
    let candidate =
        crate::services::rule_overlay::compose_effective_candidate_with_app_and_options(
            state,
            &effective_source,
            Some(&profile.id),
            &app,
            crate::configuration::composition::CompositionOptions { prefer_profile_dns },
        )?;
    validate_composed_zero_candidate(&candidate.config)?;
    Ok(())
}

/// Async variant of `validate_profile_before_persist` that offloads CPU-heavy
/// JSON serialization and `RuntimeConfig::parse` off the Tokio executor thread.
pub(crate) async fn validate_profile_before_persist_async(
    state: &AppState,
    next_profiles: &[ProxyConfigProfile],
    next_subscriptions: &[SubscriptionProfile],
    profile: &ProxyConfigProfile,
) -> AppResult<()> {
    if profile.kernel != "zero" {
        return Ok(());
    }
    let Some(source) = profile.content.as_ref() else {
        return Ok(());
    };
    let app = lock(state.app_config(), "app_config")?.clone();
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns_from(
        next_profiles,
        next_subscriptions,
        Some(&profile.id),
        Some(source),
    );
    let preserve_rules = crate::configuration::composition::resolve_preserve_rules_from(
        next_profiles,
        next_subscriptions,
        Some(&profile.id),
        Some(source),
    );
    let effective_source = if preserve_rules {
        source.clone()
    } else {
        let mut stripped = source.clone();
        crate::services::subscription::advanced::strip_imported_route_rules(&mut stripped);
        stripped
    };
    let candidate =
        crate::services::rule_overlay::compose_effective_candidate_with_app_and_options(
            state,
            &effective_source,
            Some(&profile.id),
            &app,
            crate::configuration::composition::CompositionOptions { prefer_profile_dns },
        )?;
    let config_value = candidate.config;
    tauri::async_runtime::spawn_blocking(move || validate_composed_zero_candidate(&config_value))
        .await
        .map_err(|error| AppError::internal(format!("profile validation worker failed: {error}")))?
}

fn validate_composed_zero_candidate(config: &Value) -> AppResult<()> {
    zero_config::RuntimeConfig::parse(&config.to_string()).map_err(|error| {
        crate::services::file_logger::emit(
            "warn",
            "proxy_config",
            "proxy_config.zero_native_validation_failed",
            Some(serde_json::json!({
                "errorKind": zero_config_error_kind(&error),
            })),
        );
        AppError::invalid_argument(user_facing_zero_validation_message(&error))
    })?;
    Ok(())
}

fn user_facing_zero_validation_message(error: &zero_config::ConfigError) -> &'static str {
    use zero_config::ConfigError::*;
    match error {
        ParseConfig(_) | UnsupportedSchemaVersion { .. } => {
            "配置内容校验未通过（存在不支持的协议或字段格式错误），未应用新配置"
        }
        InvalidOutbound(_) => "配置内容校验未通过（部分代理节点参数无效或不受支持），未应用新配置",
        InvalidOutboundGroup(_) => "配置内容校验未通过（策略组配置或节点引用无效），未应用新配置",
        InvalidRuleSet(_) | UndefinedRuleSetTag { .. } => {
            "配置内容校验未通过（规则集定义缺失或不可用），未应用新配置"
        }
        InvalidRouteAction(_) | InvalidRuleCondition(_) | UndefinedRouteTargetTag { .. } => {
            "配置内容校验未通过（分流规则格式或目标出口无效），未应用新配置"
        }
        InvalidDns(_) => "配置内容校验未通过（DNS 配置参数无效），未应用新配置",
        InvalidInbound(_) | DuplicateInboundListen { .. } => {
            "配置内容校验未通过（本地代理端口或入站配置无效），未应用新配置"
        }
        EmptyTag { .. } | DuplicateTag { .. } | DuplicateRouteTargetTag { .. } => {
            "配置内容校验未通过（存在空白或重复的节点/策略组名称），未应用新配置"
        }
        InvalidRuntime(_)
        | InvalidApi(_)
        | InvalidMode(_)
        | ReadConfig { .. }
        | ReadRuleSet { .. } => "配置内容校验未通过，未应用新配置",
    }
}

fn zero_config_error_kind(error: &zero_config::ConfigError) -> &'static str {
    use zero_config::ConfigError::*;
    match error {
        ParseConfig(_) => "parse_config",
        UnsupportedSchemaVersion { .. } => "unsupported_schema_version",
        InvalidInbound(_) | DuplicateInboundListen { .. } => "invalid_inbound",
        InvalidOutbound(_) => "invalid_outbound",
        InvalidOutboundGroup(_) => "invalid_outbound_group",
        InvalidRuntime(_) => "invalid_runtime",
        InvalidApi(_) => "invalid_api",
        InvalidMode(_) => "invalid_mode",
        InvalidDns(_) => "invalid_dns",
        InvalidRuleSet(_) | UndefinedRuleSetTag { .. } => "invalid_rule_set",
        InvalidRouteAction(_) | InvalidRuleCondition(_) | UndefinedRouteTargetTag { .. } => {
            "invalid_route_or_reference"
        }
        EmptyTag { .. } | DuplicateTag { .. } | DuplicateRouteTargetTag { .. } => {
            "invalid_or_duplicate_tag"
        }
        ReadConfig { .. } | ReadRuleSet { .. } => "read_dependency",
    }
}

pub async fn upsert_runtime(
    app_handle: AppHandle,
    input: ProxyConfigUpsert,
) -> AppResult<ProxyConfigProfile> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    upsert_runtime_locked(app_handle.clone(), input).await
}

/// Ordinary active-source replacement with a durable confirmed-apply journal.
/// Cases requiring an OS system-proxy retarget retain the existing transaction
/// and compensation chain; they are not claimed as local-only recoverable.
pub(crate) async fn upsert_ordinary_subscription_runtime(
    app_handle: AppHandle,
    input: ProxyConfigUpsert,
    expected_source: &SubscriptionProfile,
    next_source: SubscriptionProfile,
) -> AppResult<(ProxyConfigProfile, Option<SubscriptionProfile>)> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    crate::services::ordinary_subscription_recovery::require_sync_allowed(
        state.inner(),
        &expected_source.id,
    )?;
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    let (next, profile) = build_upsert_profiles(&previous, input.clone())?;
    if profile.managed_source.is_some() || expected_source.managed_source.is_some() {
        return Err(AppError::invalid_argument(
            "普通订阅不能修改托管或受保护配置",
        ));
    }
    let previous_active = previous.iter().find(|profile| profile.active);
    let next_active = next.iter().find(|profile| profile.active);
    let runtime_changed = previous_active.map(|item| {
        (
            &item.id,
            &item.content,
            item.prefer_profile_dns,
            item.preserve_rules,
        )
    }) != next_active.map(|item| {
        (
            &item.id,
            &item.content,
            item.prefer_profile_dns,
            item.preserve_rules,
        )
    });
    let running = core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    // When reload_after_update is explicitly disabled, compose & validate with
    // zero_config BEFORE persisting, and if the kernel is running, preserve the
    // running config_revision & runtime_bridge without hot-reloading.
    if expected_source.reload_after_update == Some(false)
        || next_source.reload_after_update == Some(false)
    {
        let previous_subscriptions = lock(state.subscriptions(), "subscription")?.clone();
        let mut next_subscriptions = previous_subscriptions.clone();
        if let Some(slot) = next_subscriptions
            .iter_mut()
            .find(|item| item.id == expected_source.id)
        {
            *slot = next_source.clone();
        } else {
            return Err(AppError::not_found(
                "subscription",
                expected_source.id.clone(),
            ));
        }
        validate_profile_before_persist_async(state.inner(), &next, &next_subscriptions, &profile)
            .await?;
        if running {
            crate::configuration::persistence::commit_relational_preserving_runtime(
                state.inner(),
                &previous,
                &previous_subscriptions,
                next,
                next_subscriptions,
            )?;
        } else {
            crate::configuration::persistence::commit_relational(
                state.inner(),
                &previous,
                &previous_subscriptions,
                next,
                next_subscriptions,
            )?;
        }
        return Ok((profile, Some(next_source)));
    }
    if !running || !runtime_changed {
        let subscriptions = lock(state.subscriptions(), "subscription")?.clone();
        validate_profile_before_persist_async(state.inner(), &next, &subscriptions, &profile)
            .await?;
        let profile = upsert_runtime_locked(app_handle.clone(), input).await?;
        return Ok((profile, None));
    }
    let active = next_active
        .filter(|active| active.id == profile.id)
        .ok_or_else(|| AppError::invalid_argument("普通订阅应用目标不是当前配置"))?;
    let source = active
        .content
        .clone()
        .ok_or_else(|| AppError::invalid_argument("普通订阅没有有效配置正文"))?;
    let app = lock(state.app_config(), "app_config")?.clone();
    let rules_fingerprint = crate::services::app_database::ordinary_recovery::fingerprint(&*lock(
        state.rule_sets(),
        "rule_set",
    )?)?;
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns_from(
        &next,
        std::slice::from_ref(&next_source),
        Some(&active.id),
        Some(&source),
    );
    let effective =
        crate::services::rule_overlay::compose_effective_candidate_with_app_and_options(
            state.inner(),
            &source,
            Some(&active.id),
            &app,
            crate::configuration::composition::CompositionOptions { prefer_profile_dns },
        )?
        .config;
    if !ordinary_local_recovery_has_no_proxy_retarget(state.inner(), &app, &source, &active.id)? {
        let profile = upsert_runtime_locked(app_handle.clone(), input).await?;
        return Ok((profile, None));
    }
    let options = ipc_options(state.inner())?;
    ZeroAdapter::new()
        .validate_config(effective.clone(), options.clone())
        .await?;
    let capture = crate::configuration::capture_apply::candidate_capture_parameters(
        state.inner(),
        &source,
        Some(&active.id),
    )?;
    let record = crate::services::ordinary_subscription_recovery::prepare_locked(
        state.inner(),
        expected_source,
        profile.clone(),
        next_source,
        &effective,
        &capture,
        &app,
        &rules_fingerprint,
    )?;
    let record = crate::services::ordinary_subscription_recovery::mark_apply_pending_locked(
        state.inner(),
        record,
    )?;
    // A dispatched request or confirmation persistence failure leaves the
    // durable barrier. Never compensate/replay this ordinary journal path.
    let receipt = crate::configuration::capture_apply::apply_profile(
        state.inner(),
        &source,
        Some(&active.id),
        effective,
        options,
    )
    .await?;
    let confirmed = crate::services::ordinary_subscription_recovery::confirm_locked(
        state.inner(),
        &record,
        &receipt,
    )?;
    let subscription = crate::services::ordinary_subscription_recovery::finish_confirmed_locked(
        state.inner(),
        confirmed,
    )?;
    Ok((profile, Some(subscription)))
}

fn ordinary_local_recovery_has_no_proxy_retarget(
    state: &AppState,
    app: &crate::models::app_config::AppConfig,
    source: &Value,
    profile: &str,
) -> AppResult<bool> {
    if !system_proxy_guard::is_enabled_by_guard()? {
        return Ok(true);
    }
    let current = crate::configuration::preferences::proxy_settings(state)?;
    let (resolved_app, resolved_source) =
        crate::configuration::local_edits::resolve(app, Some(profile), source)?;
    let (host, port) =
        crate::configuration::preferences::endpoint_for(&resolved_app, &resolved_source)?;
    let bypass =
        if !resolved_app.overrides.bypass && resolved_source.pointer("/route/bypass").is_some() {
            Vec::new()
        } else {
            resolved_app.local_proxy.bypass.clone()
        };
    if current != (host.clone(), port, bypass.clone()) {
        return Ok(false);
    }
    let actual = crate::services::system_proxy::status_fresh()?;
    Ok(actual.enabled
        && actual.host == host
        && actual.port == port
        && crate::services::system_proxy::bypass_matches(&bypass)?)
}

pub(crate) async fn upsert_runtime_locked(
    app_handle: AppHandle,
    input: ProxyConfigUpsert,
) -> AppResult<ProxyConfigProfile> {
    upsert_runtime_transition(app_handle, input, None, ProfilePublication::ProfilesOnly).await
}

pub(crate) async fn upsert_managed_subscription_runtime_locked(
    app_handle: AppHandle,
    input: ProxyConfigUpsert,
    owner: ManagedSubscriptionSource,
    previous_subscriptions: Vec<SubscriptionProfile>,
    next_subscriptions: Vec<SubscriptionProfile>,
) -> AppResult<ProxyConfigProfile> {
    upsert_runtime_transition(
        app_handle,
        input,
        Some(owner),
        ProfilePublication::Relational {
            previous_subscriptions,
            next_subscriptions,
        },
    )
    .await
}

enum ProfilePublication {
    ProfilesOnly,
    Relational {
        previous_subscriptions: Vec<SubscriptionProfile>,
        next_subscriptions: Vec<SubscriptionProfile>,
    },
}

impl ProfilePublication {
    fn commit(
        &self,
        state: &AppState,
        previous: &[ProxyConfigProfile],
        next: Vec<ProxyConfigProfile>,
    ) -> AppResult<()> {
        match self {
            Self::ProfilesOnly => persist_profile_transition(state, previous, next),
            Self::Relational {
                previous_subscriptions,
                next_subscriptions,
            } => crate::configuration::persistence::commit_relational(
                state,
                previous,
                previous_subscriptions,
                next,
                next_subscriptions.clone(),
            ),
        }
    }

    fn restore(&self, state: &AppState, previous: &[ProxyConfigProfile]) -> AppResult<()> {
        match self {
            Self::ProfilesOnly => restore_profiles(state, previous),
            Self::Relational {
                previous_subscriptions,
                ..
            } => {
                let current_profiles = lock(state.proxy_configs(), "proxy_config")?.clone();
                let current_subscriptions = lock(state.subscriptions(), "subscription")?.clone();
                crate::configuration::persistence::commit_relational(
                    state,
                    &current_profiles,
                    &current_subscriptions,
                    previous.to_vec(),
                    previous_subscriptions.clone(),
                )
            }
        }
    }
}

/// Shared ownership projection for UI/runtime and OS job local publication.
pub(super) fn prepare_owned_upsert(
    previous: &[ProxyConfigProfile],
    input: ProxyConfigUpsert,
    managed_owner: Option<ManagedSubscriptionSource>,
) -> AppResult<(Vec<ProxyConfigProfile>, ProxyConfigProfile)> {
    let (mut next, mut profile) = build_upsert_profiles(previous, input)?;
    let previous_target = previous.iter().find(|item| item.id == profile.id);
    match (
        &managed_owner,
        previous_target.and_then(|item| item.managed_source.as_ref()),
    ) {
        (Some(expected), Some(actual)) if !actual.same_namespace(expected) => {
            return Err(managed_config_ownership_conflict(
                &profile.id,
                expected,
                Some(actual),
            ));
        }
        (Some(expected), None) if previous_target.is_some() => {
            return Err(managed_config_ownership_conflict(
                &profile.id,
                expected,
                None,
            ));
        }
        (None, Some(_)) => {
            return Err(AppError::conflict(
                "proxy_config",
                profile.id,
                "managed proxy configuration is owned by its plugin source",
            ));
        }
        _ => {}
    }
    if let Some(owner) = managed_owner {
        profile.managed_source = Some(owner.clone());
        let target = next
            .iter_mut()
            .find(|item| item.id == profile.id)
            .ok_or_else(|| AppError::internal("failed to prepare managed proxy config"))?;
        target.managed_source = Some(owner);
    }
    Ok((next, profile))
}

async fn upsert_runtime_transition(
    app_handle: AppHandle,
    input: ProxyConfigUpsert,
    managed_owner: Option<ManagedSubscriptionSource>,
    publication: ProfilePublication,
) -> AppResult<ProxyConfigProfile> {
    let state = app_handle.state::<AppState>();
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    let previous_active = previous.iter().find(|profile| profile.active).cloned();
    let (next, profile) = prepare_owned_upsert(&previous, input, managed_owner)?;
    let next_active = next.iter().find(|item| item.active).cloned();
    let runtime_changed = previous_active.as_ref().map(|item| {
        (
            &item.id,
            &item.content,
            item.prefer_profile_dns,
            item.preserve_rules,
        )
    }) != next_active.as_ref().map(|item| {
        (
            &item.id,
            &item.content,
            item.prefer_profile_dns,
            item.preserve_rules,
        )
    });
    let running = core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;

    if !running || !runtime_changed {
        let current_subscriptions = match &publication {
            ProfilePublication::Relational {
                next_subscriptions, ..
            } => next_subscriptions.clone(),
            ProfilePublication::ProfilesOnly => {
                lock(state.subscriptions(), "subscription")?.clone()
            }
        };
        validate_profile_before_persist(state.inner(), &next, &current_subscriptions, &profile)?;
        publication.commit(state.inner(), &previous, next)?;
        if let Err(mut error) = retarget_active(state.clone()) {
            append_recovery(
                &mut error,
                "profile storage",
                publication.restore(state.inner(), &previous),
            );
            append_recovery(&mut error, "system proxy", retarget_active(state.clone()));
            return Err(error);
        }
        return get(state, profile.id);
    }

    let next_active = next_active.ok_or_else(|| {
        AppError::invalid_argument("a running kernel requires an active proxy config")
    })?;
    let content = next_active.content.clone().ok_or_else(|| {
        AppError::invalid_argument("cannot apply a proxy config without parsed content")
    })?;
    let source = content.clone();
    let current_subscriptions = match &publication {
        ProfilePublication::Relational {
            next_subscriptions, ..
        } => next_subscriptions.clone(),
        ProfilePublication::ProfilesOnly => lock(state.subscriptions(), "subscription")?.clone(),
    };
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns_from(
        &next,
        &current_subscriptions,
        Some(&next_active.id),
        Some(&source),
    );
    let preserve_rules = crate::configuration::composition::resolve_preserve_rules_from(
        &next,
        &current_subscriptions,
        Some(&next_active.id),
        Some(&source),
    );
    let compose_base = if preserve_rules {
        content
    } else {
        let mut stripped = content;
        crate::services::subscription::advanced::strip_imported_route_rules(&mut stripped);
        stripped
    };
    let content = crate::services::rule_overlay::compose_effective_config_for_with_options(
        state.inner(),
        &compose_base,
        Some(&next_active.id),
        crate::configuration::composition::CompositionOptions { prefer_profile_dns },
    )?;
    let options = ipc_options(state.inner())?;
    let adapter = ZeroAdapter::new();
    adapter
        .validate_config(content.clone(), options.clone())
        .await?;
    match crate::configuration::capture_apply::apply_profile(
        state.inner(),
        &source,
        Some(&next_active.id),
        content,
        options,
    )
    .await
    {
        Ok(receipt) => {
            if let Err(mut error) = publication.commit(state.inner(), &previous, next) {
                append_recovery(&mut error, "runtime", receipt.restore(state.inner()).await);
                return Err(error);
            }
            if let Err(mut error) = retarget_active(state.clone()) {
                append_recovery(
                    &mut error,
                    "profile storage",
                    publication.restore(state.inner(), &previous),
                );
                append_recovery(&mut error, "runtime", receipt.restore(state.inner()).await);
                append_recovery(&mut error, "system proxy", retarget_active(state.clone()));
                return Err(error);
            }
            get(state, profile.id)
        }
        Err(error) => Err(error),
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
        details: Some(serde_json::json!({
            "resource": "proxy_config",
            "id": id,
            "expectedOwner": expected,
            "actualOwner": actual,
        })),
    }
}

pub async fn import_runtime(
    app_handle: AppHandle,
    input: ProxyConfigImport,
) -> AppResult<ProxyConfigProfile> {
    let state = app_handle.state::<AppState>();
    let input = import_to_upsert(state.capabilities(), input)?;
    upsert_runtime(app_handle, input).await
}

pub fn set_active(state: State<'_, AppState>, id: String) -> AppResult<ProxyConfigProfile> {
    let id = normalize_required(id, "id")?;
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    if !previous.iter().any(|profile| profile.id == id) {
        return Err(AppError::not_found("proxy_config", id));
    }
    let mut next = previous.clone();
    for profile in next.iter_mut() {
        profile.active = profile.id == id;
    }
    normalize_active_flag(&mut next);
    let active = next
        .iter()
        .find(|profile| profile.active)
        .cloned()
        .ok_or_else(|| AppError::internal("failed to activate proxy config"))?;
    persist_profile_transition(state.inner(), &previous, next)?;

    Ok(active)
}

/// Mirror a hot-applied config into the active profile's `content`.
///
/// Called after confirmed runtime application so that config-derived views
/// and the next managed startup both use the selected material.
/// Re-derives capabilities and bumps
/// `updated_at`. No-op when no profile is active.
pub fn update_active_content(state: &AppState, content: Value) -> AppResult<()> {
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    let mut next = previous.clone();
    let Some(active) = next.iter_mut().find(|profile| profile.active) else {
        return Ok(());
    };
    active.capabilities = analyze_capabilities(Some(&content));
    active.content = Some(content);
    active.updated_at_unix_ms = now_unix_ms();
    persist_profile_transition(state, &previous, next)?;
    Ok(())
}

pub fn remove(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let id = normalize_required(id, "id")?;
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    if let Some(removed) = previous.iter().find(|profile| profile.id == id) {
        legacy_removal_admission(removed, None)?;
    }
    let mut next = previous.clone();
    next.retain(|profile| profile.id != id);
    if next.len() == previous.len() {
        return Err(AppError::not_found("proxy_config", id));
    }
    normalize_active_flag(&mut next);
    persist_profile_transition(state.inner(), &previous, next)?;

    Ok(())
}

pub async fn activate_runtime(app_handle: AppHandle, id: String) -> AppResult<ProxyConfigProfile> {
    #[cfg(target_os = "android")]
    let _vpn_lifecycle = crate::mobile_host::android_vpn::lock_vpn_lifecycle().await;
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    let id = normalize_required(id, "id")?;
    let boundary = crate::services::profile_switch::capture(state.inner(), &id).await?;
    let active = activate_runtime_locked(app_handle.clone(), id).await?;
    if let Some((options, boundary)) = boundary {
        crate::services::profile_switch::reconcile(state.inner(), options, boundary).await;
    }
    Ok(active)
}

async fn activate_runtime_locked(
    app_handle: AppHandle,
    id: String,
) -> AppResult<ProxyConfigProfile> {
    let state = app_handle.state::<AppState>();
    let (previous_active, target) = {
        let profiles = lock(state.proxy_configs(), "proxy_config")?;
        let target = profiles
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found("proxy_config", id.clone()))?;
        let previous = profiles.iter().find(|profile| profile.active).cloned();
        (previous, target)
    };
    #[cfg(target_os = "android")]
    {
        let applied_live = crate::mobile_host::android_vpn::apply_profile_if_running_under_locks(
            app_handle.clone(),
            state.inner(),
            &target,
        )
        .await?;
        let active = match set_active(state.clone(), id) {
            Ok(active) => active,
            Err(error) => {
                if applied_live {
                    if let Some(prev) = previous_active.as_ref() {
                        let _ =
                            crate::mobile_host::android_vpn::apply_profile_if_running_under_locks(
                                app_handle.clone(),
                                state.inner(),
                                prev,
                            )
                            .await;
                    }
                }
                return Err(error);
            }
        };
        if let Err(error) = retarget_active(state.clone()) {
            rollback_stopped_activation(state.clone(), previous_active.as_ref());
            if applied_live {
                if let Some(prev) = previous_active.as_ref() {
                    let _ = crate::mobile_host::android_vpn::apply_profile_if_running_under_locks(
                        app_handle.clone(),
                        state.inner(),
                        prev,
                    )
                    .await;
                }
            }
            return Err(error);
        }
        return Ok(active);
    }
    #[cfg(not(target_os = "android"))]
    {
        let running =
            core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
        if !running {
            let active = set_active(state.clone(), id)?;
            if let Err(error) = retarget_active(state.clone()) {
                rollback_stopped_activation(state.clone(), previous_active.as_ref());
                return Err(error);
            }
            return Ok(active);
        }

        let content = target.content.clone().ok_or_else(|| {
            AppError::invalid_argument("cannot activate a proxy config without parsed content")
        })?;
        let source = content.clone();
        let content = crate::services::rule_overlay::compose_effective_config_for(
            state.inner(),
            &content,
            Some(&target.id),
        )?;
        let options = ipc_options(state.inner())?;
        let adapter = ZeroAdapter::new();
        adapter
            .validate_config(content.clone(), options.clone())
            .await?;
        match crate::configuration::capture_apply::apply_profile(
            state.inner(),
            &source,
            Some(&target.id),
            content,
            options,
        )
        .await
        {
            Ok(receipt) => match set_active(state.clone(), id) {
                Ok(active) => {
                    if let Err(mut error) = retarget_active(state.clone()) {
                        rollback_hot_activation(
                            state.clone(),
                            previous_active.as_ref(),
                            &receipt,
                            &mut error,
                        )
                        .await;
                        return Err(error);
                    }
                    Ok(active)
                }
                Err(mut error) => {
                    rollback_hot_activation(
                        state.clone(),
                        previous_active.as_ref(),
                        &receipt,
                        &mut error,
                    )
                    .await;
                    Err(error)
                }
            },
            Err(error) => Err(error),
        }
    }
}

pub async fn remove_runtime(app_handle: AppHandle, id: String) -> AppResult<()> {
    remove_runtime_owned(app_handle, id, None).await
}

pub(crate) async fn remove_managed_runtime(
    app_handle: AppHandle,
    id: String,
    owner: ManagedSubscriptionSource,
) -> AppResult<()> {
    remove_runtime_owned(app_handle, id, Some(owner)).await
}

async fn remove_runtime_owned(
    app_handle: AppHandle,
    id: String,
    managed_owner: Option<ManagedSubscriptionSource>,
) -> AppResult<()> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    let id = normalize_required(id, "id")?;
    let (removed, replacement) = {
        let profiles = lock(state.proxy_configs(), "proxy_config")?;
        let removed = profiles
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found("proxy_config", id.clone()))?;
        let replacement = removed
            .active
            .then(|| profiles.iter().find(|profile| profile.id != id).cloned())
            .flatten();
        (removed, replacement)
    };
    let removed_edits = lock(state.app_config(), "app_config")?
        .profile_edits
        .get(&removed.id)
        .cloned();
    match (&managed_owner, removed.managed_source.as_ref()) {
        (Some(expected), Some(actual)) if actual.same_namespace(expected) => {}
        (Some(expected), actual) => {
            return Err(managed_config_ownership_conflict(
                &removed.id,
                expected,
                actual,
            ));
        }
        (None, Some(_)) => {
            return Err(AppError::conflict(
                "proxy_config",
                removed.id,
                "managed proxy configuration can only be removed by its owning plugin source",
            ));
        }
        (None, None) => {}
    }
    legacy_removal_admission(&removed, managed_owner.as_ref())?;
    if !removed.active {
        return remove(state.clone(), id);
    }

    let running = core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    let managed_proxy_enabled = if cfg!(any(target_os = "android", target_os = "ios")) {
        false // This host owns no desktop proxy; this is not VPN state.
    } else {
        system_proxy_guard::is_enabled_by_guard().unwrap_or(false)
    };
    let Some(replacement) = replacement else {
        if running {
            stop_core(app_handle.clone()).await?;
        } else if managed_proxy_enabled {
            system_proxy_guard::disable_with_guard()?;
        }
        if let Err(error) = remove_with_replacement(state.clone(), id, None) {
            if running {
                let _ = restart_core(app_handle.clone()).await;
            }
            let _ = restore_managed_system_proxy_if_needed(state.inner(), managed_proxy_enabled);
            return Err(error);
        }
        return Ok(());
    };

    if !running {
        remove_with_replacement(state.clone(), id, Some(&replacement.id))?;
        retarget_managed_system_proxy(state.inner())?;
        return Ok(());
    }

    let content = replacement.content.clone().ok_or_else(|| {
        AppError::invalid_argument("cannot promote a proxy config without parsed content")
    })?;
    let source = content.clone();
    let content = crate::services::rule_overlay::compose_effective_config_for(
        state.inner(),
        &content,
        Some(&replacement.id),
    )?;
    let options = ipc_options(state.inner())?;
    let adapter = ZeroAdapter::new();
    adapter
        .validate_config(content.clone(), options.clone())
        .await?;
    match crate::configuration::capture_apply::apply_profile(
        state.inner(),
        &source,
        Some(&replacement.id),
        content,
        options,
    )
    .await
    {
        Ok(receipt) => {
            if let Err(mut error) =
                remove_with_replacement(state.clone(), id, Some(&replacement.id))
            {
                append_recovery(&mut error, "runtime", receipt.restore(state.inner()).await);
                return Err(error);
            }
            if let Err(mut error) = retarget_managed_system_proxy(state.inner()) {
                // Restore client intent as well as the removed profile before
                // recomposing its runtime during a failed deletion rollback.
                append_recovery(
                    &mut error,
                    "local endpoint preferences",
                    (|| {
                        let mut app = lock(state.app_config(), "app_config")?.clone();
                        crate::configuration::endpoints::restore_profile(
                            &mut app,
                            &removed.id,
                            removed_edits.as_ref(),
                        );
                        crate::configuration::endpoints::store(state.inner(), app)
                    })(),
                );
                append_recovery(
                    &mut error,
                    "profile storage",
                    restore_removed_profile(state.clone(), removed.clone()),
                );
                append_recovery(&mut error, "runtime", receipt.restore(state.inner()).await);
                append_recovery(
                    &mut error,
                    "system proxy",
                    retarget_managed_system_proxy(state.inner()),
                );
                return Err(error);
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn legacy_removal_admission(
    removed: &ProxyConfigProfile,
    owner: Option<&ManagedSubscriptionSource>,
) -> AppResult<()> {
    if removed.active && owner.is_none() {
        let mut error = AppError::invalid_argument(
            "删除使用中的普通配置需要明确选择替代或停止；请从配置列表重新打开删除预检",
        );
        error.details = Some(
            serde_json::json!({"requiredPreviewCommand":"profile_removal_preview","requiredCommitCommand":"profile_removal_commit"}),
        );
        return Err(error);
    }
    if removed.active && cfg!(any(target_os = "android", target_os = "ios")) {
        return Err(AppError::invalid_argument(
            "平台 VPN/服务状态未确认，不能删除使用中的托管配置；请通过来源管理重新核对",
        ));
    }
    Ok(())
}
fn planned_removal(
    previous: &[ProxyConfigProfile],
    id: &str,
    replacement: Option<&str>,
) -> AppResult<Vec<ProxyConfigProfile>> {
    let removed = previous
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::not_found("proxy_config", id))?;
    if replacement.is_some_and(|r| r == id || !previous.iter().any(|p| p.id == r)) {
        return Err(AppError::invalid_argument("删除计划中的替代配置无效"));
    }
    Ok(previous
        .iter()
        .filter(|p| p.id != id)
        .cloned()
        .map(|mut p| {
            if removed.active {
                p.active = replacement == Some(p.id.as_str());
            }
            p
        })
        .collect())
}
fn remove_with_replacement(
    state: State<'_, AppState>,
    id: String,
    replacement: Option<&str>,
) -> AppResult<()> {
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    let next = planned_removal(&previous, &id, replacement)?;
    persist_profile_transition(state.inner(), &previous, next)
}

fn append_recovery(error: &mut AppError, component: &str, recovery: AppResult<()>) {
    if let Err(rollback) = recovery {
        error.message.push_str(&format!(
            "; {component} rollback failed: {}",
            rollback.message
        ));
        if component == "runtime" {
            error.code = "config_apply_uncertain";
        }
        error.details = Some(serde_json::json!({"cause":error.details,
            "recovery":{"component":component,"code":rollback.code,"message":rollback.message}}));
    }
}

fn ipc_options(state: &AppState) -> AppResult<crate::models::core::CoreIpcOptions> {
    let config = lock(state.app_config(), "app_config")?;
    Ok(core_config::ipc_options_from_app_config(&config.core))
}

#[cfg(not(target_os = "android"))]
async fn rollback_hot_activation(
    state: State<'_, AppState>,
    previous: Option<&ProxyConfigProfile>,
    receipt: &crate::configuration::capture_apply::Receipt,
    error: &mut AppError,
) {
    let Some(previous) = previous else {
        return;
    };
    append_recovery(error, "runtime", receipt.restore(state.inner()).await);
    append_recovery(
        error,
        "profile storage",
        set_active(state.clone(), previous.id.clone()).map(|_| ()),
    );
    append_recovery(error, "system proxy", retarget_active(state));
}

fn rollback_stopped_activation(state: State<'_, AppState>, previous: Option<&ProxyConfigProfile>) {
    let Some(previous) = previous else {
        return;
    };
    if set_active(state.clone(), previous.id.clone()).is_ok() {
        let _ = retarget_managed_system_proxy(state.inner());
    }
}

fn retarget_active(state: State<'_, AppState>) -> AppResult<()> {
    retarget_managed_system_proxy(state.inner())
}

fn restore_removed_profile(
    state: State<'_, AppState>,
    removed: ProxyConfigProfile,
) -> AppResult<()> {
    let previous = lock(state.proxy_configs(), "proxy_config")?.clone();
    let mut next = previous.clone();
    if removed.active {
        for profile in &mut next {
            profile.active = false;
        }
    }
    next.push(removed.clone());
    normalize_active_flag(&mut next);
    persist_profile_transition(state.inner(), &previous, next)?;
    Ok(())
}

pub(crate) fn restore_profiles(state: &AppState, previous: &[ProxyConfigProfile]) -> AppResult<()> {
    let current = lock(state.proxy_configs(), "proxy_config")?.clone();
    persist_profile_transition(state, &current, previous.to_vec())
}

async fn restart_core(app_handle: AppHandle) -> AppResult<()> {
    crate::commands::core_process::restart_managed(app_handle)
        .await?
        .require_restored()
        .map(|_| ())
}

async fn stop_core(app_handle: AppHandle) -> AppResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app_handle.state::<AppState>();
        core_process::stop(app_handle.clone(), state).map(|_| ())
    })
    .await
    .map_err(|error| AppError::internal(format!("core stop task failed: {error}")))?
}

fn local_proxy_endpoint(state: &AppState) -> AppResult<(String, u16, Vec<String>)> {
    crate::configuration::preferences::proxy_settings(state)
}

pub(crate) fn retarget_managed_system_proxy(state: &AppState) -> AppResult<()> {
    znet_client_core::mobile::desktop_profile_effect(
        cfg!(any(target_os = "android", target_os = "ios")),
        || {
            if !system_proxy_guard::is_enabled_by_guard()? {
                return Ok(());
            }
            let (host, port, bypass) = local_proxy_endpoint(state)?;
            system_proxy_guard::enable_with_guard_and_bypass(&host, port, &bypass)
        },
    )
    .map(|_| ())
}

fn enable_managed_system_proxy(state: &AppState) -> AppResult<()> {
    let (host, port, bypass) = local_proxy_endpoint(state)?;
    system_proxy_guard::enable_with_guard_and_bypass(&host, port, &bypass)
}

fn restore_managed_system_proxy_if_needed(state: &AppState, was_enabled: bool) -> AppResult<()> {
    if was_enabled && !system_proxy_guard::is_enabled_by_guard().unwrap_or(false) {
        enable_managed_system_proxy(state)?;
    }
    Ok(())
}

pub fn analyze_capabilities(config: Option<&Value>) -> ProxyConfigCapabilities {
    let mut capabilities = ProxyConfigCapabilities::default();
    let Some(config) = config else {
        return capabilities;
    };

    capabilities.has_proxy_nodes = has_non_empty_array(config, &["proxies", "outbounds"]);
    capabilities.has_proxy_groups = has_non_empty_array(
        config,
        &["proxy-groups", "proxy_groups", "policy_groups", "policies"],
    );
    capabilities.has_route_rules =
        has_non_empty_nested_array(config, &[&["rules"], &["route", "rules"]]);
    capabilities.has_rule_sets = has_non_empty_array(
        config,
        &["rule-providers", "rule_providers", "rule_sets", "ruleSets"],
    );
    capabilities.has_selector = contains_kind(config, &["select", "selector"]);
    capabilities.has_url_test = contains_kind(config, &["url-test", "urltest", "url_test"]);

    capabilities.feature_keys = [
        ("proxyNodes", capabilities.has_proxy_nodes),
        ("proxyGroups", capabilities.has_proxy_groups),
        ("routing", capabilities.has_route_rules),
        ("ruleSets", capabilities.has_rule_sets),
        ("selector", capabilities.has_selector),
        ("urlTest", capabilities.has_url_test),
    ]
    .into_iter()
    .filter(|(_, enabled)| *enabled)
    .map(|(key, _)| key.to_string())
    .collect();

    capabilities
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalProxyProtocol {
    Mixed,
    Http,
    Socks5,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalProxyEndpoint {
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LocalProxyInbound {
    host: String,
    port: u16,
    protocol: LocalProxyProtocol,
}

pub fn extract_local_proxy(config: &Value) -> Option<LocalProxyEndpoint> {
    config
        .get("inbounds")
        .and_then(Value::as_array)
        .and_then(|inbounds| inbounds.iter().find_map(extract_inbound_endpoint))
}

/// Extract an HTTP-capable local proxy inbound (`mixed` or `http`), skipping pure `socks5`.
pub fn extract_local_http_proxy(config: &Value) -> Option<LocalProxyEndpoint> {
    config
        .get("inbounds")
        .and_then(Value::as_array)
        .and_then(|inbounds| {
            inbounds
                .iter()
                .filter_map(extract_inbound_with_protocol)
                .find(|inbound| {
                    matches!(
                        inbound.protocol,
                        LocalProxyProtocol::Mixed | LocalProxyProtocol::Http
                    )
                })
                .map(|inbound| LocalProxyEndpoint {
                    host: inbound.host,
                    port: inbound.port,
                })
        })
}

pub fn parse_config_content(content: &str) -> AppResult<Value> {
    parse_config_content_with_options(content, true)
}

pub(crate) fn parse_config_content_with_options(
    content: &str,
    preserve_rules: bool,
) -> AppResult<Value> {
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::invalid_argument(
            "proxy config content must not be empty",
        ));
    }

    match serde_json::from_str::<Value>(content) {
        Ok(value) => {
            if crate::services::subscription::looks_like_singbox_config(&value) {
                return crate::services::subscription::convert_singbox_config(&value);
            }
            Ok(value)
        }
        Err(error) => {
            if crate::services::subscription::looks_like_surge_config(content) {
                return crate::services::subscription::parse_surge_config_value(content);
            }
            if !content.starts_with('{') && !content.starts_with('[') {
                if let Some(clash_result) = try_parse_local_clash_yaml(content, preserve_rules) {
                    return clash_result;
                }
                if let Some(third_party_result) =
                    crate::services::subscription::parse_base64_third_party_config_if_applicable(
                        content,
                        preserve_rules,
                        try_parse_local_clash_yaml,
                    )
                {
                    return third_party_result;
                }
                if let Some(uri_result) =
                    crate::services::subscription::parse_uri_list_if_applicable(content)
                {
                    return uri_result;
                }
            }
            Err(AppError {
                code: "invalid_argument",
                message: format!("proxy config must be valid JSON: {error}"),
                details: None,
            })
        }
    }
}

fn try_parse_local_clash_yaml(content: &str, preserve_rules: bool) -> Option<AppResult<Value>> {
    let yaml_root = serde_yaml::from_str::<Value>(content).ok()?;
    let obj = yaml_root.as_object()?;
    let has_inline_proxies = obj
        .get("proxies")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    let proxy_provider_names: std::collections::BTreeSet<&str> = obj
        .get("proxy-providers")
        .and_then(Value::as_object)
        .map(|items| items.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let has_proxy_providers = !proxy_provider_names.is_empty();
    let references_proxy_providers = has_proxy_providers
        && obj
            .get("proxy-groups")
            .and_then(Value::as_array)
            .is_some_and(|groups| {
                groups.iter().any(|group| {
                    let Some(g) = group.as_object() else {
                        return false;
                    };
                    let includes_providers = g
                        .get("include-all")
                        .or_else(|| g.get("include_all"))
                        .or_else(|| g.get("include-all-providers"))
                        .or_else(|| g.get("include_all_providers"))
                        .and_then(Value::as_bool)
                        == Some(true);
                    let uses_provider =
                        g.get("use").and_then(Value::as_array).is_some_and(|uses| {
                            uses.iter()
                                .filter_map(Value::as_str)
                                .any(|name| proxy_provider_names.contains(name.trim()))
                        });
                    includes_providers || uses_provider
                })
            });
    if has_proxy_providers && (!has_inline_proxies || references_proxy_providers) {
        return Some(Err(AppError::invalid_argument(
            "本地 YAML 包含未解析的远端 proxy-providers 依赖，请改用远程订阅链接导入",
        )));
    }
    if obj.contains_key("proxies") || has_proxy_providers {
        let parsed = match crate::services::subscription::parse_subscription_content_with_options(
            content,
            "clash",
            preserve_rules,
        ) {
            Ok(parsed) => parsed,
            Err(error) => return Some(Err(error)),
        };
        if parsed.has_proxy_providers() {
            return Some(Err(AppError::invalid_argument(
                "本地 YAML 包含未解析的远端 proxy-providers 依赖，请改用远程订阅链接导入",
            )));
        }
        if preserve_rules && parsed.has_rule_providers() {
            return Some(Err(AppError::invalid_argument(
                "本地 YAML 包含远端 rule-providers 依赖，请改用远程订阅链接导入或移除远端规则集引用",
            )));
        }
        return Some(Ok(parsed.content));
    }
    None
}

fn has_non_empty_array(config: &Value, keys: &[&str]) -> bool {
    keys.iter().any(|key| {
        config
            .get(*key)
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    })
}

fn extract_inbound_endpoint(inbound: &Value) -> Option<LocalProxyEndpoint> {
    extract_inbound_with_protocol(inbound).map(|inbound| LocalProxyEndpoint {
        host: inbound.host,
        port: inbound.port,
    })
}

fn extract_inbound_with_protocol(inbound: &Value) -> Option<LocalProxyInbound> {
    let protocol = match inbound
        .get("protocol")?
        .get("type")?
        .as_str()?
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "mixed" => LocalProxyProtocol::Mixed,
        "http" => LocalProxyProtocol::Http,
        "socks5" => LocalProxyProtocol::Socks5,
        _ => return None,
    };
    let listen = inbound.get("listen")?;
    let port = listen.get("port")?.as_u64()?;
    let port = u16::try_from(port).ok().filter(|port| *port != 0)?;
    let raw_host = listen
        .get("address")
        .and_then(Value::as_str)
        .unwrap_or("127.0.0.1");
    let host = crate::services::system_proxy::strip_ipv6_brackets(raw_host);
    if host.is_empty() {
        return None;
    }

    Some(LocalProxyInbound {
        host: match host {
            "0.0.0.0" | "::" => "127.0.0.1".to_string(),
            _ => host.to_string(),
        },
        port,
        protocol,
    })
}

pub(crate) fn ensure_managed_system_proxy_compatible(content: Option<&Value>) -> AppResult<()> {
    znet_client_core::mobile::desktop_profile_effect(
        cfg!(any(target_os = "android", target_os = "ios")),
        || {
            if system_proxy_guard::is_enabled_by_guard()?
                && content.is_none_or(|v| v.get("inbounds").is_some() && extract_local_proxy(v).is_none())
            {
                return Err(AppError::invalid_argument(
                    "disable the GUI-managed system proxy before activating a config without a local proxy inbound",
                ));
            }
            Ok(())
        },
    )
    .map(|_| ())
}

fn has_non_empty_nested_array(config: &Value, paths: &[&[&str]]) -> bool {
    paths.iter().any(|path| {
        path.iter()
            .try_fold(config, |value, key| value.get(*key))
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    })
}

fn contains_kind(value: &Value, candidates: &[&str]) -> bool {
    match value {
        Value::Object(object) => {
            if let Some(kind) = object
                .get("type")
                .or_else(|| object.get("kind"))
                .and_then(Value::as_str)
            {
                if candidates
                    .iter()
                    .any(|candidate| kind.eq_ignore_ascii_case(candidate))
                {
                    return true;
                }
            }

            object
                .values()
                .any(|value| contains_kind(value, candidates))
        }
        Value::Array(items) => items.iter().any(|value| contains_kind(value, candidates)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        build_upsert_profiles, extract_local_proxy, ProxyConfigProfile, ProxyConfigUpsert,
    };

    fn profile(id: &str, active: bool) -> ProxyConfigProfile {
        ProxyConfigProfile {
            policy_selections: Default::default(),
            id: id.to_string(),
            name: id.to_string(),
            kernel: "zero".to_string(),
            format: "json".to_string(),
            path: None,
            content: Some(json!({ "id": id })),
            active,
            managed_source: None,
            preserve_rules: None,
            prefer_profile_dns: None,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    fn upsert(id: &str, active: Option<bool>) -> ProxyConfigUpsert {
        ProxyConfigUpsert {
            id: Some(id.to_string()),
            name: format!("{id}-updated"),
            kernel: None,
            format: None,
            path: None,
            content: Some(json!({ "updated": true })),
            active,
            preserve_rules: None,
            prefer_profile_dns: None,
        }
    }

    #[test]
    fn ordinary_active_legacy_remove_requires_fixed_preview() {
        assert!(super::legacy_removal_admission(&profile("current", true), None).is_err());
        assert!(super::legacy_removal_admission(&profile("inactive", false), None).is_ok());
    }
    #[test]
    fn managed_deletion_publishes_exact_chosen_marker_and_stop_preserves_no_active() {
        let previous = vec![
            profile("current", true),
            profile("first", false),
            profile("chosen", false),
        ];
        let next = super::planned_removal(&previous, "current", Some("chosen")).unwrap();
        assert_eq!(next.iter().find(|p| p.active).unwrap().id, "chosen");
        let stopped = super::planned_removal(&previous, "current", None).unwrap();
        assert!(stopped.iter().all(|p| !p.active));
        let (edited, _) = build_upsert_profiles(&stopped, upsert("first", None)).unwrap();
        assert!(edited.iter().all(|p| !p.active));
    }

    #[test]
    fn new_config_records_creation_time_and_later_updates_preserve_it() {
        let before = crate::services::common::now_unix_ms();
        let (profiles, created) = build_upsert_profiles(
            &[],
            ProxyConfigUpsert {
                id: None,
                name: "Fresh".into(),
                kernel: None,
                format: None,
                path: None,
                content: Some(json!({ "outbounds": [] })),
                active: None,
                preserve_rules: None,
                prefer_profile_dns: None,
            },
        )
        .unwrap();
        let after = crate::services::common::now_unix_ms();
        assert_eq!(profiles.len(), 1);
        assert!(created.created_at_unix_ms > 0);
        assert!((before..=after).contains(&created.created_at_unix_ms));
        assert_eq!(created.created_at_unix_ms, created.updated_at_unix_ms);

        // A rename is an update: only the modification time moves.
        std::thread::sleep(std::time::Duration::from_millis(3));
        let (renamed_profiles, renamed) = build_upsert_profiles(
            &profiles,
            ProxyConfigUpsert {
                id: Some(created.id.clone()),
                name: "Renamed".into(),
                kernel: None,
                format: None,
                path: None,
                content: created.content.clone(),
                active: None,
                preserve_rules: None,
                prefer_profile_dns: None,
            },
        )
        .unwrap();
        assert_eq!(renamed.name, "Renamed");
        assert_eq!(renamed.created_at_unix_ms, created.created_at_unix_ms);
        assert!(renamed.updated_at_unix_ms > created.updated_at_unix_ms);

        // Replacing the content of an existing id keeps the creation time too.
        std::thread::sleep(std::time::Duration::from_millis(3));
        let (_, edited) = build_upsert_profiles(
            &renamed_profiles,
            ProxyConfigUpsert {
                id: Some(created.id.clone()),
                name: "Renamed".into(),
                kernel: None,
                format: None,
                path: None,
                content: Some(json!({ "outbounds": [{ "tag": "direct" }] })),
                active: None,
                preserve_rules: None,
                prefer_profile_dns: None,
            },
        )
        .unwrap();
        assert_ne!(edited.content, renamed.content);
        assert_eq!(edited.created_at_unix_ms, created.created_at_unix_ms);
        assert!(edited.updated_at_unix_ms > renamed.updated_at_unix_ms);
    }

    #[test]
    fn upsert_same_id_keeps_creation_time_from_the_existing_profile() {
        let mut original = profile("kept", false);
        original.created_at_unix_ms = 1_600_000_000_000;
        original.updated_at_unix_ms = 1_600_000_000_000;
        let (_, updated) = build_upsert_profiles(&[original], upsert("kept", None)).unwrap();
        assert_eq!(updated.created_at_unix_ms, 1_600_000_000_000);
        assert!(updated.updated_at_unix_ms > 1_600_000_000_000);
    }

    #[test]
    fn replacing_configuration_content_keeps_its_selector_preferences() {
        let mut original = profile("kept", true);
        original
            .policy_selections
            .insert("Proxy".into(), "chosen".into());
        let (_, updated) = build_upsert_profiles(&[original], upsert("kept", None)).unwrap();
        assert_eq!(updated.policy_selections["Proxy"], "chosen");
    }

    #[test]
    fn editing_active_profile_without_flag_preserves_activation() {
        let previous = vec![profile("inactive", false), profile("active", true)];
        let (next, updated) = build_upsert_profiles(&previous, upsert("active", None)).unwrap();

        assert!(updated.active);
        assert_eq!(next.iter().filter(|profile| profile.active).count(), 1);
        assert!(
            next.iter()
                .find(|profile| profile.id == "active")
                .unwrap()
                .active
        );
    }

    #[test]
    fn activating_profile_deactivates_every_other_profile() {
        let previous = vec![profile("first", true), profile("second", false)];
        let (next, updated) =
            build_upsert_profiles(&previous, upsert("second", Some(true))).unwrap();

        assert!(updated.active);
        assert!(
            !next
                .iter()
                .find(|profile| profile.id == "first")
                .unwrap()
                .active
        );
        assert_eq!(next.iter().filter(|profile| profile.active).count(), 1);
    }

    #[test]
    fn local_proxy_ignores_server_inbounds_and_normalizes_wildcard_listen() {
        let config = json!({
            "inbounds": [
                {
                    "tag": "server",
                    "listen": { "address": "0.0.0.0", "port": 443 },
                    "protocol": { "type": "trojan", "password": "secret" }
                },
                {
                    "tag": "mixed-in",
                    "listen": { "address": "0.0.0.0", "port": 7890 },
                    "protocol": { "type": "mixed" }
                }
            ]
        });

        let endpoint = extract_local_proxy(&config).unwrap();
        assert_eq!(endpoint.host, "127.0.0.1");
        assert_eq!(endpoint.port, 7890);
    }

    #[test]
    fn server_only_config_has_no_system_proxy_endpoint() {
        let config = json!({
            "inbounds": [{
                "tag": "server",
                "listen": { "address": "0.0.0.0", "port": 443 },
                "protocol": { "type": "vless", "users": [] }
            }]
        });

        assert_eq!(extract_local_proxy(&config), None);
    }

    #[test]
    fn extract_local_proxy_strips_ipv6_brackets_and_normalizes_wildcard() {
        for (address, expected_host) in [
            ("[::1]", "::1"),
            (" [::1] ", "::1"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("[::]", "127.0.0.1"),
            ("::", "127.0.0.1"),
            ("0.0.0.0", "127.0.0.1"),
        ] {
            let config = json!({
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": address, "port": 7890 },
                    "protocol": { "type": "mixed" }
                }]
            });
            let endpoint = extract_local_proxy(&config).unwrap();
            assert_eq!(endpoint.host, expected_host, "address={address}");
            assert_eq!(endpoint.port, 7890);

            let http_endpoint = super::extract_local_http_proxy(&config).unwrap();
            assert_eq!(http_endpoint.host, expected_host, "address={address}");
            assert_eq!(http_endpoint.port, 7890);
        }
    }

    #[test]
    fn local_import_honors_preserve_rules_false_and_persists_prefer_profile_dns() {
        use crate::models::app_config::AppConfig;
        use crate::models::dns_config::ClientDnsConfig;
        use crate::models::proxy_config::ProxyConfigImport;
        use crate::state::app_state::AppState;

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
        let manager = znet_client_core::capability::Manager::default();
        let upsert_input = super::import_to_upsert(
            &manager,
            ProxyConfigImport {
                id: Some("local-adv".into()),
                name: "Local Adv".into(),
                kernel: Some("zero".into()),
                format: Some("json".into()),
                path: None,
                content: Some(raw.to_string()),
                active: Some(true),
                preserve_rules: Some(false),
                prefer_profile_dns: Some(true),
            },
        )
        .unwrap();

        let content = upsert_input.content.as_ref().unwrap();
        assert!(content.pointer("/route/rules").is_none());
        assert!(content.pointer("/route/rule_sets").is_none());
        assert_eq!(upsert_input.preserve_rules, Some(false));
        assert_eq!(upsert_input.prefer_profile_dns, Some(true));

        let (profiles, saved) = build_upsert_profiles(&[], upsert_input).unwrap();
        assert_eq!(saved.preserve_rules, Some(false));
        assert_eq!(saved.prefer_profile_dns, Some(true));

        // Subsequent upsert omitting those optional fields preserves stored values.
        let mut edit = upsert("local-adv", Some(true));
        edit.content = saved.content.clone();
        let (_, edited) = build_upsert_profiles(&profiles, edit).unwrap();
        assert_eq!(edited.preserve_rules, Some(false));
        assert_eq!(edited.prefer_profile_dns, Some(true));

        // Composing effective config via rule_overlay preserves profile DNS over global DNS.
        let mut app = AppConfig::default();
        app.overrides.dns = true;
        app.dns.enabled = true;
        app.dns.config = Some(
            serde_json::from_value::<ClientDnsConfig>(json!({
                "servers": {
                    "global-dns": { "type": "udp", "host": "1.1.1.1", "port": 53 }
                },
                "default_server": "global-dns"
            }))
            .unwrap(),
        );
        let state = AppState::with_domain_data(app, vec![saved.clone()], vec![], vec![], vec![]);
        let effective = crate::services::rule_overlay::compose_effective_config_for(
            &state,
            saved.content.as_ref().unwrap(),
            Some(&saved.id),
        )
        .unwrap();
        assert!(effective
            .pointer("/runtime/dns/servers/profile-dns")
            .is_some());
        assert!(effective
            .pointer("/runtime/dns/servers/global-dns")
            .is_none());
    }

    #[test]
    fn validate_profile_before_persist_rejects_invalid_and_preserve_rules_false_strips_in_composition(
    ) {
        let valid_content = json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.1", "port": 7890 },
                "protocol": { "type": "mixed" }
            }],
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } },
                { "tag": "HK", "protocol": { "type": "trojan", "server": "1.1.1.1", "port": 443, "password": "p" } }
            ],
            "route": {
                "rules": [{
                    "condition": { "type": "domain", "values": ["example.com"] },
                    "action": { "type": "route", "outbound": "HK" }
                }],
                "final": { "type": "route", "outbound": "HK" }
            }
        });
        let valid_profile = ProxyConfigProfile {
            preserve_rules: Some(false),
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            id: "local-strip".into(),
            name: "Local Strip".into(),
            kernel: "zero".into(),
            format: "zero-json".into(),
            path: None,
            content: Some(valid_content.clone()),
            active: true,
            managed_source: None,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let state = crate::state::app_state::AppState::with_domain_data(
            crate::models::app_config::AppConfig::default(),
            vec![valid_profile.clone()],
            vec![],
            vec![],
            vec![],
        );
        super::validate_profile_before_persist(
            &state,
            &[valid_profile.clone()],
            &[],
            &valid_profile,
        )
        .unwrap();

        // Runtime composition honors preserve_rules=Some(false) on local profiles.
        let effective = crate::services::rule_overlay::compose_effective_config_for(
            &state,
            &valid_content,
            Some("local-strip"),
        )
        .unwrap();
        let rules = effective
            .pointer("/route/rules")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        assert!(
            rules.is_empty(),
            "preserve_rules=false on local profile must strip imported rules during composition"
        );

        // Invalid candidate (dangling route.final) must be rejected before persistence.
        let mut invalid_profile = valid_profile;
        invalid_profile.content = Some(json!({
            "inbounds": [],
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "route", "outbound": "NonExistent" } }
        }));
        assert!(super::validate_profile_before_persist(
            &state,
            &[invalid_profile.clone()],
            &[],
            &invalid_profile
        )
        .is_err());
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
        let err = super::parse_config_content(yaml).unwrap_err();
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

        let parsed_sb = super::parse_config_content(&singbox_json).unwrap();
        assert_eq!(parsed_sb["outbounds"][2]["tag"], "HK-Local-SB");
        assert_eq!(parsed_sb["outbounds"][2]["protocol"]["type"], "vless");
        assert_eq!(parsed_sb["outbound_groups"][0]["tag"], "Proxy");
        zero_config::RuntimeConfig::parse(&parsed_sb.to_string())
            .expect("locally imported sing-box JSON must pass Zero Core RuntimeConfig::parse");

        // Base64-encoded sing-box JSON also imports locally.
        let sb_b64 = general_purpose::STANDARD.encode(singbox_json.as_bytes());
        let parsed_sb_b64 = super::parse_config_content(&sb_b64).unwrap();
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
        let parsed_surge = super::parse_config_content(surge_ini).unwrap();
        assert_eq!(parsed_surge["outbounds"][2]["tag"], "SG-Local");
        assert_eq!(parsed_surge["outbounds"][2]["protocol"]["type"], "trojan");
        assert_eq!(parsed_surge["outbound_groups"][0]["tag"], "Proxy");
        zero_config::RuntimeConfig::parse(&parsed_surge.to_string())
            .expect("locally imported Surge INI must pass Zero Core RuntimeConfig::parse");

        // Base64-encoded Surge INI also imports locally.
        let surge_b64 = general_purpose::STANDARD.encode(surge_ini.as_bytes());
        let parsed_surge_b64 = super::parse_config_content(&surge_b64).unwrap();
        assert_eq!(parsed_surge_b64, parsed_surge);

        // Zero native JSON still imports directly without alteration.
        let zero_native = json!({
            "inbounds": [],
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } }
            ],
            "route": { "final": { "type": "direct" } }
        });
        let parsed_zero = super::parse_config_content(&zero_native.to_string()).unwrap();
        assert_eq!(parsed_zero, zero_native);

        // A-09(a): Local import supports bounded Base64-encoded Zero native JSON.
        let zero_b64 = general_purpose::STANDARD.encode(zero_native.to_string().as_bytes());
        let parsed_zero_b64 = super::parse_config_content(&zero_b64).unwrap();
        assert_eq!(parsed_zero_b64, zero_native);

        // Non-Zero arbitrary Base64 JSON is still rejected.
        let non_zero_b64 = general_purpose::STANDARD.encode(br#"{"hello":"world"}"#);
        assert!(super::parse_config_content(&non_zero_b64).is_err());

        // Remote subscription boundary STILL strictly rejects plaintext Zero JSON.
        assert!(
            crate::services::subscription::parse_subscription_content_with_options(
                &zero_native.to_string(),
                "auto",
                true,
            )
            .is_err()
        );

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
        let mixed_err = super::parse_config_content(mixed_clash_yaml)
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
        let rule_err = super::parse_config_content(rule_provider_clash)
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
        let imported = super::parse_config_content(&wrapped_b64)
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
        let stripped = super::parse_config_content_with_options(&wrapped_b64, false)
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
        let pp_err = super::parse_config_content(&remote_proxy_provider_b64)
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
        let rp_err = super::parse_config_content(&remote_rule_provider_b64)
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
        let probe_err =
            crate::services::subscription::parse_base64_third_party_config_if_applicable(
                &oversized_b64,
                true,
                super::try_parse_local_clash_yaml,
            )
            .expect(
                "oversized Base64 must terminate probe with Some(Err), not fall through as None",
            )
            .expect_err("oversized Base64 probe must return Err");
        assert_eq!(probe_err.code, "invalid_argument");
        assert!(
            probe_err.message.contains("8 MiB"),
            "expected 8 MiB budget error, got: {}",
            probe_err.message
        );

        // 2. Full local import entry point must return the 8 MiB budget error directly.
        let local_err = super::parse_config_content(&oversized_b64)
            .expect_err("local import of >8 MiB Base64 payload must fail with budget error");
        assert_eq!(local_err.code, "invalid_argument");
        assert!(
            local_err.message.contains("8 MiB"),
            "expected 8 MiB budget error without falling into URI decode, got: {}",
            local_err.message
        );

        // 3. Defense-in-depth: direct URI list Base64 probe also enforces the 8 MiB budget.
        let uri_err = crate::services::subscription::parse_uri_list_if_applicable(&oversized_b64)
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
