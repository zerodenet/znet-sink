//! Policy selections come from Zero; displayed probe results include newer
//! client diagnostics, just as the node screen does. This never changes Zero's
//! health state or its automatic selection.
use std::collections::{HashMap, HashSet};

use crate::client_core::{ClientScope, ProbeObservation};
use crate::errors::AppResult;
use crate::models::gui_core::GuiPolicyGroup;
use crate::state::app_state::AppState;

pub(crate) async fn snapshot(state: &AppState) -> AppResult<Vec<GuiPolicyGroup>> {
    let client = state.client_core_snapshot();
    let scope = client.scope;
    let adapter = state.active_kernel()?;
    let content = state.get_active_proxy_config()?.and_then(|p| p.content);
    let kinds = content
        .as_ref()
        .map(|content| adapter.outbound_kind_map(content))
        .unwrap_or_default();
    let options = super::core_config::ipc_options_from_app_config(&state.get_app_config()?.core);
    // A static configuration is not a successful runtime observation. Let the
    // caller retain its last snapshot with an error if the active kernel cannot be read.
    let mut groups = adapter.policy_groups(options.clone()).await?;
    state.ensure_client_scope_generation(&scope, client.scope_generation.0)?;
    for group in &mut groups {
        for member in &mut group.outbounds {
            if member.kind.is_none() || member.kind.as_deref() == Some("unknown") {
                member.kind = kinds.get(&member.tag).cloned();
            }
        }
    }
    let tags = groups
        .iter()
        .flat_map(|g| g.outbounds.iter().map(|m| m.tag.clone()))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if let Some(snapshot) =
        super::probe::shared::read(state, adapter.as_ref(), &options, &tags, false).await?
    {
        state.ensure_client_scope_generation(&scope, client.scope_generation.0)?;
        super::probe::shared::project_groups(&snapshot, &mut groups);
        return Ok(groups);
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
