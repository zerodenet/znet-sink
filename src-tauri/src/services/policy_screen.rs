//! Policy selections come from Zero; displayed probe results include newer
//! client diagnostics, just as the node screen does. This never changes Zero's
//! health state or its automatic selection.
use std::collections::{HashMap, HashSet};

use crate::client_core::{ClientScope, ProbeObservation};
use crate::errors::{AppError, AppResult};
use crate::kernel::{adapter::KernelAdapter, zero::ZeroAdapter};
use crate::models::core::CoreIpcOptions;
use crate::models::gui_core::{GuiPolicyGroup, GuiPolicySelectionResult};
use crate::models::proxy_config::{ProfileOperationGuard, ProxyConfig};
use crate::state::app_state::AppState;

fn policy_conflict() -> AppError {
    AppError::conflict(
        "policy_groups",
        "",
        "运行策略组与保存配置不一致，请应用配置后刷新",
    )
}

fn policy_kind(kind: &str) -> &str {
    match kind {
        "select" => "selector",
        "urltest" => "url_test",
        other => other,
    }
}

// Native revision and client digest belong to different domains. Use the
// former only to fence one live read, never as a saved row revision.
#[cfg(any(target_os = "android", test))]
fn require_same_runtime(
    scope: &ClientScope,
    before: &tauri_plugin_znet_native_io::VpnNativeSnapshot,
    after: &tauri_plugin_znet_native_io::VpnNativeSnapshot,
) -> AppResult<()> {
    if !before.proxy_running
        || !after.proxy_running
        || before.profile_id.as_ref().is_none_or(|id| {
            id.trim().is_empty() || scope.profile_id.as_ref().map(|p| &p.0) != Some(id)
        })
        || before
            .core_instance_id
            .as_ref()
            .is_none_or(|id| id.trim().is_empty())
        || before
            .config_revision
            .as_ref()
            .is_none_or(|rev| rev.trim().is_empty())
        || after.profile_id != before.profile_id
        || after.core_instance_id != before.core_instance_id
        || after.config_revision != before.config_revision
    {
        return Err(policy_conflict());
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub(crate) async fn native_snapshot() -> AppResult<tauri_plugin_znet_native_io::VpnNativeSnapshot> {
    tauri::async_runtime::spawn_blocking(crate::mobile_host::android_vpn::native_snapshot)
        .await
        .map_err(|_| policy_conflict())?
}

#[cfg(target_os = "android")]
pub(crate) async fn confirm_native_read(
    scope: &ClientScope,
    before: &tauri_plugin_znet_native_io::VpnNativeSnapshot,
) -> AppResult<()> {
    require_same_runtime(scope, before, &native_snapshot().await?)
}

// Keep topology and the live choice even when measurements cannot be attributed.
pub(crate) fn retain_bound_health(groups: &mut [GuiPolicyGroup], since: Option<u64>) {
    for group in groups {
        if since.is_none() {
            group.reason = None;
        }
        for member in &mut group.outbounds {
            if since.is_none() {
                member.kind = None;
            }
            if !since
                .zip(member.last_checked_unix_ms)
                .is_some_and(|(start, at)| at > start)
            {
                member.alive = None;
                member.delay_ms = None;
                member.last_checked_unix_ms = None;
                member.last_error = None;
                member.failure_kind = None;
            }
        }
    }
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn native_observation_since(
    state: &AppState,
    scope: &ClientScope,
    native: &tauri_plugin_znet_native_io::VpnNativeSnapshot,
) -> Option<u64> {
    require_same_runtime(scope, native, native).ok()?;
    state.observation_since(
        scope,
        native.core_instance_id.as_deref()?,
        native.config_revision.as_deref(),
    )
}

#[cfg(not(target_os = "android"))]
pub(crate) async fn observation_since(
    state: &AppState,
    scope: &ClientScope,
    options: CoreIpcOptions,
) -> Option<u64> {
    let identity = crate::kernel::zero::queries::runtime_identity(Some(options))
        .await
        .ok()?;
    state.observation_since(scope, &identity.core_instance_id, None)
}

pub(crate) async fn read_groups(
    observation_owner: Option<&AppState>,
    scope: &ClientScope,
    options: CoreIpcOptions,
) -> AppResult<Vec<GuiPolicyGroup>> {
    #[cfg(target_os = "android")]
    let before = native_snapshot().await?;
    let mut groups = ZeroAdapter::new().policy_groups(options.clone()).await?;
    #[cfg(target_os = "android")]
    let since = {
        confirm_native_read(scope, &before).await?;
        observation_owner.and_then(|state| native_observation_since(state, scope, &before))
    };
    #[cfg(not(target_os = "android"))]
    let since = if let Some(state) = observation_owner.filter(|_| {
        groups
            .iter()
            .any(|g| g.outbounds.iter().any(|m| m.last_checked_unix_ms.is_some()))
    }) {
        observation_since(state, scope, options).await
    } else {
        None
    };
    retain_bound_health(&mut groups, since);
    Ok(groups)
}

pub(crate) fn require_saved_member(
    active: &ProxyConfig,
    policy: &str,
    target: &str,
) -> AppResult<()> {
    let groups = active
        .content
        .as_ref()
        .and_then(|content| content["outbound_groups"].as_array())
        .ok_or_else(policy_conflict)?;
    let mut matches = groups.iter().filter(|g| g["tag"].as_str() == Some(policy));
    let group = matches.next().ok_or_else(policy_conflict)?;
    if matches.next().is_some()
        || group["type"].as_str().map(policy_kind) != Some("selector")
        || !group["outbounds"].as_array().is_some_and(|members| {
            members
                .iter()
                .filter(|m| m.as_str() == Some(target))
                .count()
                == 1
        })
    {
        return Err(AppError::invalid_argument("策略组不支持该节点的手动选择"));
    }
    Ok(())
}

/// Zero exposes policy topology, not the saved document digest. Compare the
/// whole batch before attaching a scope, including when the requested member
/// survived a refresh. Selection, health and automatic choices are live state.
pub(crate) fn require_matching_groups(
    content: Option<&serde_json::Value>,
    groups: &[GuiPolicyGroup],
) -> AppResult<()> {
    let saved = match content.and_then(|c| c.get("outbound_groups")) {
        Some(value) => value.as_array().ok_or_else(policy_conflict)?.as_slice(),
        None => &[],
    };
    if saved.len() != groups.len() {
        return Err(policy_conflict());
    }
    let mut live = groups
        .iter()
        .map(|g| (g.name.as_str(), g))
        .collect::<HashMap<_, _>>();
    if live.len() != groups.len() {
        return Err(policy_conflict());
    }
    for group in saved {
        let tag = group["tag"].as_str().ok_or_else(policy_conflict)?;
        let running = live.remove(tag).ok_or_else(policy_conflict)?;
        let kind = policy_kind(group["type"].as_str().ok_or_else(policy_conflict)?);
        let key = if kind == "relay" {
            "proxies"
        } else {
            "outbounds"
        };
        let members = group[key].as_array().ok_or_else(policy_conflict)?;
        if kind != policy_kind(&running.kind)
            || !members
                .iter()
                .map(|m| m.as_str())
                .eq(running.outbounds.iter().map(|m| Some(m.tag.as_str())))
        {
            return Err(policy_conflict());
        }
    }
    Ok(())
}

pub(crate) async fn snapshot(state: &AppState) -> AppResult<Vec<GuiPolicyGroup>> {
    let client = state.client_core_snapshot();
    let scope = client.scope;
    let content = state.get_active_proxy_config()?.and_then(|p| p.content);
    let kinds = content
        .as_ref()
        .map(crate::kernel::zero::config::outbound_kind_map)
        .unwrap_or_default();
    let options = super::core_config::ipc_options_from_app_config(&state.get_app_config()?.core);
    // A static configuration is not a successful runtime observation. Let the
    // caller retain its last snapshot with an error if Zero cannot be read.
    let mut groups = read_groups(Some(state), &scope, options).await?;
    state.ensure_client_scope_generation(&scope, client.scope_generation.0)?;
    require_matching_groups(content.as_ref(), &groups)?;
    for group in &mut groups {
        group.scope = Some(scope.clone());
        for member in &mut group.outbounds {
            if member.kind.is_none() || member.kind.as_deref() == Some("unknown") {
                member.kind = kinds.get(&member.tag).cloned();
            }
        }
    }
    let started_at = state
        .runtime_host()
        .process_status()?
        .started_at_unix_ms
        .unwrap_or(0);
    overlay_observations(
        &mut groups,
        &scope,
        started_at,
        &state.client_probe_observations_for_config(&scope),
    );
    Ok(groups)
}

/// Another connection can reserve or switch while Zero is answering. Fence the
/// original row in the write transaction; never retarget or replay a selection.
pub(crate) fn remember_selection(
    state: &AppState,
    scope: &ClientScope,
    generation: u64,
    active: &ProxyConfig,
    selection_generation: u64,
    result: &GuiPolicySelectionResult,
) -> AppResult<()> {
    let guard = ProfileOperationGuard {
        expected_active_id: Some(active.id.clone()),
        expected_revision: active.revision,
        expected_selection_generation: Some(selection_generation),
        expected_url: None,
        recover_empty: false,
    };
    let changed = || AppError::internal("策略所属配置已变化");
    let saved = state.with_client_scope_generation(scope, generation, || {
        state
            .db()
            .update_guarded_profile_tx(&active.id, Some(&guard), None, |row| {
                row.selections
                    .insert(result.policy_tag.clone(), result.target_tag.clone());
                row.updated_at_unix_ms = super::common::now_unix_ms();
                Ok(true)
            })?
            .ok_or_else(changed)
    })?;
    state.sync_selection_memory_from_db()?;
    let (app, current) = state.snapshot_app_and_active()?;
    if app.selection_generation != selection_generation
        || !current.is_some_and(|row| row.id == saved.id && row.revision == saved.revision)
    {
        return Err(changed());
    }
    state.ensure_client_scope_generation(scope, generation)
}

fn overlay_observations(
    groups: &mut [GuiPolicyGroup],
    scope: &ClientScope,
    started_at: u64,
    observations: &[ProbeObservation],
) {
    let policy_tags: HashSet<_> = groups.iter().map(|g| g.name.clone()).collect();
    let mut latest: HashMap<&str, &ProbeObservation> = HashMap::new();
    for observation in observations {
        // Historical samples remain in node history, but cannot clear a live
        // warning after a profile/configuration/kernel replacement. A group
        // diagnostic cannot prove its current selected leaf is reachable.
        if observation.scope != *scope
            || observation.observed_at_unix_ms < started_at
            || policy_tags.contains(&observation.target_tag)
        {
            continue;
        }
        let previous = latest.get(observation.target_tag.as_str());
        if previous.is_none_or(|previous| {
            observation.observed_at_unix_ms > previous.observed_at_unix_ms
                || observation.observed_at_unix_ms == previous.observed_at_unix_ms
                    && !observation.reachable
        }) {
            latest.insert(&observation.target_tag, observation);
        }
    }
    for member in groups.iter_mut().flat_map(|g| &mut g.outbounds) {
        let Some(observation) = latest.get(member.tag.as_str()) else {
            continue;
        };
        if member.last_checked_unix_ms.is_some_and(|at| {
            at > observation.observed_at_unix_ms
                || at == observation.observed_at_unix_ms
                    && (member.alive == Some(false) || observation.reachable)
        }) {
            continue;
        }
        member.alive = Some(observation.reachable);
        member.delay_ms = observation
            .reachable
            .then_some(observation.latency_ms)
            .flatten();
        member.last_checked_unix_ms = Some(observation.observed_at_unix_ms);
        member.last_error = observation.message.clone();
        member.failure_kind = if observation.reachable {
            None
        } else {
            Some(crate::client_core::classify_probe_failure(
                None,
                observation.message.as_deref(),
            ))
        };
    }
}

#[cfg(test)]
#[path = "policy_screen_tests.rs"]
mod tests;
