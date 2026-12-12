use super::*;
use crate::state::app_state::AppState;

#[test]
fn exhausted_probe_budget_does_not_block_another_client_instance() {
    let first = AppState::default();
    let second = AppState::default();
    let pool = first.probe_runtime().semaphore();
    let permits = pool
        .clone()
        .try_acquire_many_owned(MAX_CONCURRENT_PROBES as u32)
        .unwrap();
    assert!(pool.clone().try_acquire_owned().is_err());
    assert!(second
        .probe_runtime()
        .semaphore()
        .try_acquire_owned()
        .is_ok());
    drop(permits);
    assert_eq!(pool.available_permits(), MAX_CONCURRENT_PROBES);
}

#[test]
fn identical_job_ids_and_cleanup_are_isolated_between_instances() {
    let first = AppState::default();
    let second = AppState::default();
    let job = ProbeJobId(1);
    first.probe_runtime().remember(job, "auto", "first".into());
    second
        .probe_runtime()
        .remember(job, "auto", "second".into());
    first.probe_runtime().forget_job(job);
    assert_eq!(first.probe_runtime().expected(job, "auto"), None);
    assert_eq!(
        second.probe_runtime().expected(job, "auto").as_deref(),
        Some("second")
    );
}

use crate::client_core::{
    ClientScope, ConfigRevision, CoreInstanceId, ProbeJobKind, ProbeJobState, ProfileId,
    StartProbeRequest,
};
fn scope() -> ClientScope {
    ClientScope {
        profile_id: Some(ProfileId("test".into())),
        config_revision: ConfigRevision(1),
        core_instance_id: CoreInstanceId(1),
    }
}
fn request(tags: Vec<String>) -> StartProbeRequest {
    StartProbeRequest {
        kind: ProbeJobKind::Outbound,
        target_tags: tags,
        timeout_ms: Some(30_000),
    }
}
fn start(runtime: &ProbeRuntime, tags: &[&str]) -> ProbeJobId {
    runtime
        .start(
            &scope(),
            request(tags.iter().map(|s| s.to_string()).collect()),
            1,
        )
        .unwrap()
        .job
        .id
}

#[tokio::test]
async fn cancelling_queued_work_wakes_waiters_without_releasing_submitted_capacity() {
    let runtime = ProbeRuntime::default();
    let id = start(&runtime, &["sent", "queued"]);
    let running = runtime.acquire(id, "sent").await.unwrap();
    let occupied = runtime
        .semaphore()
        .try_acquire_many_owned((MAX_CONCURRENT_PROBES - 1) as u32)
        .unwrap();
    let waiting = runtime.acquire(id, "queued");
    tokio::pin!(waiting);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(10), &mut waiting)
            .await
            .is_err()
    );
    runtime.cancel_execution(id);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), &mut waiting)
            .await
            .unwrap()
            .is_none()
    );
    let snapshot = runtime.snapshot();
    assert_eq!(
        (snapshot.queued, snapshot.in_flight, snapshot.draining),
        (0, 1, 1)
    );
    assert_eq!(runtime.semaphore().available_permits(), 0);
    drop(running);
    assert_eq!(runtime.snapshot().jobs, 0);
    assert_eq!(runtime.semaphore().available_permits(), 1);
    drop(occupied);
}

#[tokio::test]
async fn cancelling_the_head_turn_notifies_the_next_job() {
    use std::future::Future;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Poll, Wake, Waker};

    struct Notified(AtomicBool);
    impl Wake for Notified {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    let runtime = ProbeRuntime::default();
    let head = start(&runtime, &["head"]);
    let next = start(&runtime, &["next"]);
    let occupied = runtime
        .semaphore()
        .try_acquire_many_owned(MAX_CONCURRENT_PROBES as u32)
        .unwrap();
    let mut head_waiter = std::pin::pin!(runtime.acquire(head, "head"));
    let mut next_waiter = std::pin::pin!(runtime.acquire(next, "next"));
    let mut head_cx = Context::from_waker(Waker::noop());
    let notified = Arc::new(Notified(AtomicBool::new(false)));
    let next_waker = Waker::from(notified.clone());
    let mut next_cx = Context::from_waker(&next_waker);
    assert!(head_waiter.as_mut().poll(&mut head_cx).is_pending());
    assert!(next_waiter.as_mut().poll(&mut next_cx).is_pending());

    runtime.cancel_execution(head);
    assert!(matches!(head_waiter.as_mut().poll(&mut head_cx), Poll::Ready(None)));
    assert!(notified.0.load(Ordering::SeqCst), "the queue head must wake its successor even with no free permits");
    assert!(next_waiter.as_mut().poll(&mut next_cx).is_pending());
    drop(occupied);
    let Poll::Ready(Some(lease)) = next_waiter.as_mut().poll(&mut next_cx) else {
        panic!("next job must acquire as soon as capacity returns");
    };
    drop(lease);
    assert_eq!(runtime.snapshot().jobs, 0);
}

#[test]
fn admits_1024_targets_without_allocating_execution_entries() {
    let runtime = ProbeRuntime::default();
    let tags: Vec<_> = (0..1024)
        .map(|n| format!("node-{n}"))
        .collect();
    let first = runtime.start(&scope(), request(tags.clone()), 1).unwrap();
    let controls = runtime.controls.lock().unwrap();
    let control = controls.get(&first.job.id).unwrap();
    assert_eq!(control.remaining, 1024);
    assert_eq!(control.targets.capacity(), 0);
    drop(controls);
    // Budget the stored tags, start acknowledgement and runner's snapshot,
    // including separate backing allocations for each String.
    let owned_tag_bytes = first.job.target_tags.capacity() * std::mem::size_of::<String>()
        + first.job.target_tags.iter().map(|tag| tag.capacity()).sum::<usize>();
    assert!(3 * owned_tag_bytes + std::mem::size_of::<Control>() < 1024 * 1024);
    let mut repeated = tags;
    repeated.push(" node-0 ".into());
    assert!(
        !runtime
            .start(&scope(), request(repeated), 2)
            .unwrap()
            .created
    );
    runtime.cancel_execution(first.job.id);
    runtime.jobs.lock().unwrap().cancel_probe(first.job.id, 3);
    assert!(
        runtime
            .start(&scope(), request(vec!["extra".into()]), 4)
            .unwrap()
            .created
    );
    assert_eq!(runtime.snapshot().queued, 1);
}

#[test]
fn rejects_2049_targets_with_an_actionable_error() {
    let runtime = ProbeRuntime::default();
    let tags = (0..2049).map(|n| format!("node-{n}")).collect();
    let err = runtime.start(&scope(), request(tags), 1).unwrap_err();
    assert_eq!(err.code, "probe_job_too_large");
    assert!(err.message.contains("2048") && err.message.contains("分批"));
    assert_eq!(runtime.snapshot().jobs, 0);
}

#[tokio::test]
async fn parallel_jobs_alternate_at_the_dispatch_boundary() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let runtime = ProbeRuntime::default();
    let a = start(&runtime, &["a1", "a2"]);
    let b = start(&runtime, &["b1", "b2"]);
    let occupied = runtime.semaphore().try_acquire_many_owned(23).unwrap();
    let slot = runtime.semaphore().try_acquire_owned().unwrap();
    let mut a1 = std::pin::pin!(runtime.acquire(a, "a1"));
    let mut a2 = std::pin::pin!(runtime.acquire(a, "a2"));
    let mut b1 = std::pin::pin!(runtime.acquire(b, "b1"));
    let mut b2 = std::pin::pin!(runtime.acquire(b, "b2"));
    let mut cx = Context::from_waker(Waker::noop());
    for future in [&mut a1, &mut a2, &mut b1, &mut b2] {
        assert!(future.as_mut().poll(&mut cx).is_pending());
    }
    drop(slot);
    let Poll::Ready(Some(lease)) = a1.as_mut().poll(&mut cx) else { panic!("first A slot") };
    drop(lease);
    assert!(a2.as_mut().poll(&mut cx).is_pending(), "A must yield to B");
    let Poll::Ready(Some(lease)) = b1.as_mut().poll(&mut cx) else { panic!("first B slot") };
    drop(lease);
    drop(tokio::time::timeout(std::time::Duration::from_secs(1), a2).await.unwrap().unwrap());
    drop(tokio::time::timeout(std::time::Duration::from_secs(1), b2).await.unwrap().unwrap());
    assert_eq!(runtime.snapshot().jobs, 0);
    drop(occupied);
}

#[tokio::test]
async fn config_invalidation_stops_queue_but_preserves_inflight_operation_until_retired() {
    let runtime = ProbeRuntime::default();
    let id = start(&runtime, &["sent", "queued"]);
    let lease = runtime.acquire(id, "sent").await.unwrap();
    runtime.remember(id, "sent", "op".into());
    runtime.invalidate(ProbeJobState::InvalidatedByConfigChange, 10);
    assert!(runtime.acquire(id, "queued").await.is_none());
    assert_eq!(runtime.expected(id, "sent").as_deref(), Some("op"));
    assert_eq!(runtime.snapshot().draining, 1);
    drop(lease);
    assert_eq!(runtime.expected(id, "sent"), None);
    assert_eq!(runtime.snapshot().jobs, 0);
    assert_eq!(
        runtime.semaphore().available_permits(),
        MAX_CONCURRENT_PROBES
    );
}

#[tokio::test]
async fn dropping_waiter_reclaims_queue_and_core_loss_retires_policy_wait() {
    let runtime = ProbeRuntime::default();
    let id = start(&runtime, &["pending"]);
    let occupied = runtime
        .semaphore()
        .try_acquire_many_owned(MAX_CONCURRENT_PROBES as u32)
        .unwrap();
    assert!(tokio::time::timeout(
        std::time::Duration::from_millis(10),
        runtime.acquire(id, "pending")
    )
    .await
    .is_err());
    assert_eq!(runtime.snapshot().jobs, 0);
    drop(occupied);
    let id = start(&runtime, &["sent"]);
    let lease = runtime.acquire(id, "sent").await.unwrap();
    runtime.remember(id, "sent", "op".into());
    runtime.invalidate(ProbeJobState::InvalidatedByCoreRestart, 10);
    assert_eq!(runtime.expected(id, "sent"), None);
    assert_eq!(
        runtime
            .jobs
            .lock()
            .unwrap()
            .get_probe_job(id)
            .unwrap()
            .state,
        ProbeJobState::InvalidatedByCoreRestart
    );
    drop(lease);
    assert_eq!(runtime.snapshot().jobs, 0);
}

fn host() -> AppState {
    let profile = crate::models::proxy_config::ProxyConfigProfile {
        preserve_rules: None,
        prefer_profile_dns: None,
        policy_selections: Default::default(),
        id: "test".into(),
        name: "test".into(),
        kernel: "zero".into(),
        format: "json".into(),
        path: None,
        content: Some(serde_json::json!({})),
        active: true,
        updated_at_unix_ms: 1,
        created_at_unix_ms: 1,
        capabilities: Default::default(),
    };
    AppState::with_domain_data(Default::default(), vec![profile], vec![], vec![], vec![])
}
#[tokio::test]
async fn host_lifecycle_invalidates_owned_jobs_and_does_not_reuse_old_scope() {
    let state = host();
    state.client_core_instance_started();
    let first = state
        .start_client_probe(request(vec!["a".into(), "b".into()]))
        .unwrap()
        .job;
    let lease = state.probe_runtime().acquire(first.id, "a").await.unwrap();
    state.client_core_configuration_committed(None);
    assert_eq!(
        state.get_client_probe_job(first.id).unwrap().state,
        ProbeJobState::InvalidatedByConfigChange
    );
    assert!(state.client_core_snapshot().active_probe_jobs.is_empty());
    assert!(state.probe_runtime().acquire(first.id, "b").await.is_none());
    assert_eq!(state.probe_runtime().snapshot().draining, 1);
    let late = crate::client_core::ProbeTargetResult {
        target_tag: "a".into(),
        reachable: true,
        latency_ms: Some(1),
        message: None,
        source: crate::client_core::ProbeObservationSource::ManualOutbound,
        observed_at_unix_ms: crate::services::common::now_unix_ms(),
        diagnostics: Default::default(),
    };
    assert!(state
        .record_client_probe_result(first.id, &first.scope, late)
        .is_none());
    drop(lease);
    assert_eq!(state.probe_runtime().snapshot().jobs, 0);
}
#[tokio::test]
async fn host_cancel_advances_snapshot_and_core_loss_preserves_terminal_state() {
    let state = host();
    let job = state
        .start_client_probe(request(vec!["a".into()]))
        .unwrap()
        .job;
    let lease = state.probe_runtime().acquire(job.id, "a").await.unwrap();
    state.probe_runtime().remember(job.id, "a", "op".into());
    let before = state.client_core_snapshot().revision;
    assert_eq!(
        state.cancel_client_probe(job.id).unwrap().state,
        ProbeJobState::Cancelled
    );
    assert!(state.client_core_snapshot().revision > before);
    assert_eq!(
        state.probe_runtime().expected(job.id, "a").as_deref(),
        Some("op")
    );
    state.client_core_instance_lost();
    assert_eq!(
        state.get_client_probe_job(job.id).unwrap().state,
        ProbeJobState::Cancelled
    );
    assert_eq!(state.probe_runtime().expected(job.id, "a"), None);
    drop(lease);
    let second = state
        .start_client_probe(request(vec!["b".into()]))
        .unwrap()
        .job;
    state.client_core_instance_started();
    assert_eq!(
        state.get_client_probe_job(second.id).unwrap().state,
        ProbeJobState::InvalidatedByCoreRestart
    );
    assert_eq!(state.probe_runtime().snapshot().jobs, 0);
}

#[test]
fn delayed_acknowledgement_cannot_resurrect_completed_or_disconnected_policy_work() {
    let runtime = ProbeRuntime::default();
    let id = start(&runtime, &["auto"]);
    runtime.remember(id, "auto", "request-id".into());
    runtime.acknowledge(id, "auto", "kernel-id".into());
    assert_eq!(runtime.expected(id, "auto").as_deref(), Some("kernel-id"));
    runtime.forget(id, "auto");
    runtime.acknowledge(id, "auto", "late-id".into());
    assert_eq!(runtime.expected(id, "auto"), None);
    runtime.remember(id, "auto", "request-id".into());
    runtime.invalidate(ProbeJobState::InvalidatedByCoreRestart, 10);
    runtime.acknowledge(id, "auto", "late-id".into());
    assert_eq!(runtime.expected(id, "auto"), None);
}
