//! One outbound job maps to one shared operation, even for nested targets.
use super::{shared, PROBE_JOB_UPDATED_EVENT};
use crate::{
    client_core::{
        ProbeJobSnapshot, ProbeJobState, ProbeObservationSource, ProbeTargetResult, SharedProgress,
    },
    kernel::probes::{Operation, Query, Run, Snapshot},
    services::{common, core_config, url_test},
    state::app_state::AppState,
};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

fn terminal(op: &Operation) -> Option<ProbeJobState> {
    match op.status.as_str() {
        "running" => None,
        "completed" => Some(ProbeJobState::Completed),
        "partial_failure" => Some(ProbeJobState::PartiallyFailed),
        "failed" => Some(ProbeJobState::Failed),
        "timed_out" => Some(ProbeJobState::TimedOut),
        "cancelled" | "superseded" => Some(ProbeJobState::Cancelled),
        _ => Some(ProbeJobState::Failed),
    }
}

fn results(snapshot: &Snapshot, id: &str) -> Vec<ProbeTargetResult> {
    snapshot
        .targets
        .iter()
        .filter_map(|row| {
            let sample = row.latest.as_ref()?;
            if sample.operation_id != id || !shared::measured(sample) {
                return None;
            }
            Some(ProbeTargetResult {
                target_tag: row.target_tag.clone(),
                reachable: sample.latency_ms.is_some(),
                latency_ms: sample.latency_ms,
                observed_at_unix_ms: sample.completed_at_unix_ms,
                source: ProbeObservationSource::ManualOutbound,
                message: None,
            })
        })
        .collect()
}

/// Return false only after confirming that the running kernel lacks v1.
/// An ambiguous submission must never be replayed via diagnostics.
pub(super) async fn try_shared(app: &AppHandle, job: &ProbeJobSnapshot) -> bool {
    let state = app.state::<AppState>();
    let runtime = state.probe_runtime();
    let Some(first) = job.target_tags.first() else {
        return true;
    };
    let setup = state.active_kernel().and_then(|adapter| {
        let options = core_config::ipc_options_from_app_config(&state.get_app_config()?.core);
        Ok((adapter, options, url_test::configured_url(&state)?))
    });
    let mut progress = SharedProgress {
        operation_id: format!(
            "sink-{}-{}-{}",
            std::process::id(),
            job.started_at_unix_ms,
            job.id.0
        ),
        completed: 0,
        total: job.target_tags.len(),
    };
    let publish = |progress: &SharedProgress, items, done| {
        if let Some(update) = state.update_shared_probe(job, progress.clone(), items, done) {
            let _ = app.emit(PROBE_JOB_UPDATED_EVENT, update);
        }
    };
    let ready = match setup {
        Ok((adapter, options, url)) => match shared::supported(adapter.as_ref(), &options).await {
            Ok(false) => return false,
            Ok(true) => Some((adapter, options, url)),
            Err(_) => None,
        },
        Err(_) => None,
    };
    let Some(_lease) = runtime.acquire_batch(job.id, first).await else {
        return true;
    };
    let Some((adapter, options, url)) = ready else {
        publish(&progress, vec![], Some(ProbeJobState::Failed));
        return true;
    };
    let Some(mut cancelled) = runtime.cancellation(job.id) else {
        return true;
    };
    if *cancelled.borrow() || state.client_core_snapshot().scope != job.scope {
        return true;
    }
    publish(&progress, vec![], None);
    let id = progress.operation_id.clone();
    let budget = job
        .deadline_at_unix_ms
        .saturating_sub(common::now_unix_ms())
        .clamp(1, 600_000);
    let operation_scope = format!("job:{}:outbound", job.id.0);
    let run = crate::services::native_operation::execute_async(
        &state,
        "kernel.probe",
        &operation_scope,
        Duration::from_millis(budget + 5000),
        adapter.run_probes(
            Run {
                tags: job.target_tags.clone(),
                operation_id: id.clone(),
                url: url.clone(),
                timeout_ms: budget,
            },
            options.clone(),
        ),
    );
    tokio::pin!(run);
    let mut stopping = false;
    loop {
        let receipt = tokio::select! {
            biased;
            reply = &mut run => Some(reply),
            _ = cancelled.changed(), if !stopping => {
                stopping = true;
                let _ = adapter.cancel_probes(id.clone(), options.clone()).await;
                continue;
            }
            _ = tokio::time::sleep(Duration::from_millis(350)) => None,
        };
        // The command acknowledges terminal state only. Reconcile progress
        // independently while it runs, and recover a lost final response by ID.
        let page = adapter
            .probe_snapshot(
                Query {
                    tags: job.target_tags.clone(),
                    operation_id: Some(id.clone()),
                    url: url.clone(),
                    history: false,
                },
                options.clone(),
            )
            .await
            .ok();
        let operation = page
            .as_ref()
            .and_then(|p| p.operations.iter().find(|op| op.operation_id == id))
            .or_else(|| {
                receipt
                    .as_ref()?
                    .as_ref()
                    .ok()
                    .filter(|op| op.operation_id == id)
            });
        let items = page.as_ref().map(|p| results(p, &id)).unwrap_or_default();
        if let Some(op) = operation {
            progress.completed = op.completed;
            progress.total = op.total;
            let done = terminal(op);
            publish(&progress, items, done);
            if done.is_some() {
                break;
            }
            if stopping {
                let _ = adapter.cancel_probes(id.clone(), options.clone()).await;
            }
        }
        if receipt.is_some() {
            publish(&progress, vec![], Some(ProbeJobState::Failed));
            break;
        }
    }
    let _ = app.emit("client-core:probe-invalidated", ());
    crate::services::runtime_state::schedule_refresh(
        app,
        crate::services::runtime_state::RefreshScope::Full,
    );
    true
}
