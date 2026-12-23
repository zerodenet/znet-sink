//! Read-through projection only. The kernel owns path resolution, sample
//! retention and selection. Events invalidate this view, never patch it.
use crate::{
    client_core::{
        ClientScope, NodeObservationSource, NodeSnapshot, ProbeFailureKind, ProbeJobKind,
        ProbeObservation, ProbeObservationSource, SharedProbeView,
    },
    errors::{AppError, AppResult},
    kernel::{
        probes::{Query, Sample, Snapshot, Target},
        KernelAdapter,
    },
    models::{core::CoreIpcOptions, gui_core::GuiPolicyGroup},
    state::app_state::AppState,
};
use std::collections::HashMap;

pub(crate) async fn supported(
    adapter: &dyn KernelAdapter,
    options: &CoreIpcOptions,
) -> AppResult<bool> {
    match adapter.capability_feature_keys(options.clone()).await {
        Ok(features) => Ok(features.iter().any(|feature| feature == "shared_probes_v1")),
        Err(error) if error.code == "unsupported" => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) async fn read(
    state: &AppState,
    adapter: &dyn KernelAdapter,
    options: &CoreIpcOptions,
    tags: &[String],
    history: bool,
) -> AppResult<Option<Snapshot>> {
    if !supported(adapter, options).await? {
        return Ok(None);
    }
    let url = crate::services::url_test::configured_url(state)?;
    // During a busy batch, fall back to a single latest-only read if the
    // history pages straddle a write. Never stitch different versions.
    for with_history in [history, false] {
        let mut snapshot: Option<Snapshot> = None;
        for chunk in tags.chunks(if with_history { 32 } else { 1024 }) {
            let page = adapter
                .probe_snapshot(
                    Query {
                        tags: chunk.to_vec(),
                        history: with_history,
                        url: url.clone(),
                        operation_id: None,
                    },
                    options.clone(),
                )
                .await?;
            if let Some(current) = &mut snapshot {
                if !same_version(current, &page) {
                    snapshot = None;
                    break;
                }
                current.targets.extend(page.targets);
            } else {
                snapshot = Some(page);
            }
        }
        if snapshot.is_some() || tags.is_empty() {
            return Ok(snapshot);
        }
    }
    Err(AppError::internal("测速记录正在更新，请稍后刷新"))
}

fn same_version(a: &Snapshot, b: &Snapshot) -> bool {
    a.core_instance_id == b.core_instance_id
        && a.config_generation == b.config_generation
        && a.network_generation == b.network_generation
        && a.version == b.version
}

pub(super) fn measured(sample: &Sample) -> bool {
    matches!(
        (sample.outcome.as_str(), sample.latency_ms),
        ("success", Some(_)) | ("failed", None)
    )
}

fn observation(scope: &ClientScope, target: &Target, sample: &Sample) -> ProbeObservation {
    let job_kind = match sample.source.as_str() {
        "single" | "batch" => ProbeJobKind::Outbound,
        "manual" => ProbeJobKind::ManualPolicy,
        _ => ProbeJobKind::ScheduledPolicyObservation,
    };
    ProbeObservation {
        scope: scope.clone(),
        job_kind,
        source: match job_kind {
            ProbeJobKind::Outbound => ProbeObservationSource::ManualOutbound,
            ProbeJobKind::ManualPolicy => ProbeObservationSource::ManualPolicy,
            ProbeJobKind::ScheduledPolicyObservation => ProbeObservationSource::ScheduledPolicy,
        },
        target_tag: target.target_tag.clone(),
        selected_tag: (target.target_tag != target.actual_target)
            .then(|| target.actual_target.clone()),
        reachable: sample.latency_ms.is_some(),
        latency_ms: sample.latency_ms,
        message: None,
        observed_at_unix_ms: sample.completed_at_unix_ms,
        policy_tag: None,
    }
}

pub(crate) fn project_nodes(
    snapshot: Snapshot,
    scope: &ClientScope,
    nodes: &mut [NodeSnapshot],
) -> SharedProbeView {
    let mut view = SharedProbeView {
        core_instance_id: snapshot.core_instance_id,
        config_generation: snapshot.config_generation.to_string(),
        network_generation: snapshot.network_generation.to_string(),
        version: snapshot.version.to_string(),
        actual_targets: Default::default(),
        decisions: snapshot.decisions,
    };
    let targets: HashMap<_, _> = snapshot
        .targets
        .iter()
        .map(|t| (t.target_tag.as_str(), t))
        .collect();
    for target in &snapshot.targets {
        view.actual_targets
            .insert(target.target_tag.clone(), target.actual_target.clone());
    }
    for node in nodes {
        // The old projection has no URL, network generation or path binding.
        node.history.clear();
        node.alive = None;
        node.latency_ms = None;
        node.last_failure_kind = None;
        node.last_observed_at_unix_ms = None;
        node.last_observation_source = None;
        let Some(target) = targets.get(node.tag.as_str()) else {
            continue;
        };
        let Some(latest) = target.latest.as_ref() else {
            continue;
        };
        let mut last_version = None;
        for sample in target
            .history
            .iter()
            .flatten()
            .chain(std::iter::once(latest))
        {
            if sample.version > latest.version
                || last_version.is_some_and(|v| sample.version <= v)
                || !measured(sample)
            {
                continue;
            }
            node.history.push(observation(scope, target, sample));
            last_version = Some(sample.version);
        }
        if !measured(latest) {
            node.last_failure_kind = Some(ProbeFailureKind::LocalRecovering);
            continue;
        }
        node.alive = Some(latest.latency_ms.is_some());
        node.latency_ms = latest.latency_ms;
        node.last_observed_at_unix_ms = Some(latest.completed_at_unix_ms);
        node.last_observation_source = Some(NodeObservationSource::RuntimeSnapshot);
        node.last_failure_kind = latest
            .latency_ms
            .is_none()
            .then_some(ProbeFailureKind::RemoteUnreachable);
    }
    view
}

pub(crate) fn project_groups(snapshot: &Snapshot, groups: &mut [GuiPolicyGroup]) {
    let targets: HashMap<_, _> = snapshot
        .targets
        .iter()
        .map(|t| (t.target_tag.as_str(), t))
        .collect();
    for group in groups {
        if let Some(decision) = snapshot.decisions.iter().find(|d| {
            d.policy_tag == group.name && group.outbounds.iter().any(|m| m.tag == d.selected)
        }) {
            group.selected = Some(decision.selected.clone());
            for member in &mut group.outbounds {
                member.selected = member.tag == decision.selected;
            }
        }
        for member in &mut group.outbounds {
            let sample = targets
                .get(member.tag.as_str())
                .and_then(|t| t.latest.as_ref())
                .filter(|s| measured(s));
            member.delay_ms = sample.and_then(|s| s.latency_ms);
            member.last_checked_unix_ms = sample.map(|s| s.completed_at_unix_ms);
            member.alive = sample.map(|s| s.latency_ms.is_some());
            member.last_error = None;
            member.failure_kind =
                (member.alive == Some(false)).then_some(ProbeFailureKind::RemoteUnreachable);
        }
    }
}

#[cfg(all(test, unix, feature = "tool-node-probe"))]
#[path = "shared_live.rs"]
mod shared_live;
