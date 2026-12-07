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

    let profile = ProxyConfigProfile {
        policy_selections: previous
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.policy_selections.clone())
            .unwrap_or_default(),
        id: id.clone(),
        name,
        kernel,
        format,
        path,
        content: input.content,
        active,
        managed_source: previous
            .iter()
            .find(|profile| profile.id == id)
            .and_then(|profile| profile.managed_source.clone()),
        updated_at_unix_ms,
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
    let parsed = crate::configuration::material::import(
        manager,
        input.content,
        normalize_optional(input.path.clone()),
    )?;
    Ok(ProxyConfigUpsert {
        id: input.id,
        name: input.name,
        kernel: input.kernel,
        format: Some(normalize_config_format(input.format)?),
        path: input.path,
        content: Some(parsed),
        active: input.active,
    })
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
    let runtime_changed = previous_active.map(|item| (&item.id, &item.content))
        != next_active.map(|item| (&item.id, &item.content));
    let running = core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    if !running || !runtime_changed {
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
    let effective = crate::services::rule_overlay::compose_effective_candidate_with_app(
        state.inner(),
        &source,
        Some(&active.id),
        &app,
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
    // durable barrier. Only proven pre-side-effect rejections or verified
    // rollbacks revert the unapplied journal row cleanly.
    let receipt = match crate::configuration::capture_apply::apply_profile(
        state.inner(),
        &source,
        Some(&active.id),
        effective,
        options,
    )
    .await
    {
        Ok(receipt) => receipt,
        Err(error) => {
            if crate::configuration::capture_apply::is_proven_unapplied(&error) {
                let _ = crate::services::ordinary_subscription_recovery::abort_unapplied_locked(
                    state.inner(),
                    &record,
                    &error.message,
                );
            }
            return Err(error);
        }
    };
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
        crate::configuration::local_edits::resolve_for_state(state, app, Some(profile), source)?;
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
    let runtime_changed = previous_active
        .as_ref()
        .map(|item| (&item.id, &item.content))
        != next_active.as_ref().map(|item| (&item.id, &item.content));
    let running = core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;

    if !running || !runtime_changed {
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
    let content = crate::services::rule_overlay::compose_effective_config_for(
        state.inner(),
        &content,
        Some(&next_active.id),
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
    let running = core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalProxyEndpoint {
    pub host: String,
    pub port: u16,
}

pub fn extract_local_proxy(config: &Value) -> Option<LocalProxyEndpoint> {
    config
        .get("inbounds")
        .and_then(Value::as_array)
        .and_then(|inbounds| inbounds.iter().find_map(extract_inbound_endpoint))
}

pub fn parse_config_content(content: &str) -> AppResult<Value> {
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::invalid_argument(
            "proxy config content must not be empty",
        ));
    }

    serde_json::from_str(content).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("proxy config must be valid JSON: {error}"),
        details: None,
    })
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
    let protocol = inbound
        .get("protocol")?
        .get("type")?
        .as_str()?
        .trim()
        .to_ascii_lowercase();
    if !matches!(protocol.as_str(), "mixed" | "http" | "socks5") {
        return None;
    }
    let listen = inbound.get("listen")?;
    let port = listen.get("port")?.as_u64()?;
    let port = u16::try_from(port).ok().filter(|port| *port != 0)?;
    let host = listen
        .get("address")
        .and_then(Value::as_str)
        .unwrap_or("127.0.0.1")
        .trim();
    if host.is_empty() {
        return None;
    }

    Some(LocalProxyEndpoint {
        host: match host {
            "0.0.0.0" | "::" | "[::]" => "127.0.0.1".to_string(),
            _ => host.to_string(),
        },
        port,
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
            updated_at_unix_ms: 1,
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
}
