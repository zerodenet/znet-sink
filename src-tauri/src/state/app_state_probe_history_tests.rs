use super::*;
use crate::client_core::{ProbeJobKind, ProbeObservationSource};
use crate::services::probe_history::{load_from_dir, save_to_dir};
use std::{sync::mpsc, time::Duration};

fn host() -> AppState {
    let state = AppState::default();
    let mut config: ProxyConfig = serde_json::from_value(serde_json::json!({
        "id": "synthetic-history", "name": "Synthetic history",
        "createdAtUnixMs": 1, "updatedAtUnixMs": 1,
        "content": {"outbounds": [
            {"tag": "first", "protocol": {"type": "direct"}},
            {"tag": "second", "protocol": {"type": "direct"}}
        ]}
    }))
    .unwrap();
    state
        .db()
        .upsert_proxy_config(&mut config, None, true)
        .unwrap();
    state.sync_memory_from_db().unwrap();
    state
}

fn observation(state: &AppState, target: &str, time: u64) -> ProbeObservation {
    ProbeObservation {
        scope: state.client_core_snapshot().scope,
        job_kind: ProbeJobKind::ScheduledPolicyObservation,
        target_tag: target.into(),
        reachable: true,
        latency_ms: Some(1),
        message: None,
        source: ProbeObservationSource::ScheduledPolicy,
        observed_at_unix_ms: time,
        policy_tag: Some("synthetic-policy".into()),
        selected_tag: None,
    }
}

#[test]
fn probe_history_writer_serializes_before_snapshot_and_restart_keeps_newest_rows() {
    let state = host();
    let first = observation(&state, "first", 1);
    state.restore_client_probe_observations(vec![first]);
    let (entered, wait_entered) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let older = state.clone();
    let old_writer = std::thread::spawn(move || {
        older.persist_probe_history_with(|rows| {
            assert_eq!(rows.len(), 1);
            entered.send(()).unwrap();
            wait_release.recv_timeout(Duration::from_secs(10)).unwrap();
            save_to_dir(older.db().data_dir(), rows)
        })
    });
    wait_entered.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(
        state.client_core.try_lock().is_ok(),
        "slow I/O must not retain the core lock"
    );
    let second = observation(&state, "second", 2);
    let newer = state.clone();
    let (mutated, wait_mutated) = mpsc::channel();
    let new_writer = std::thread::spawn(move || {
        assert!(newer.client_core.lock().unwrap().record_observation(second));
        mutated.send(()).unwrap();
        newer.persist_probe_history_with(|rows| save_to_dir(newer.db().data_dir(), rows))
    });
    wait_mutated.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(state.current_client_probe_history().1.len(), 2);
    release.send(()).unwrap();
    old_writer.join().unwrap().unwrap();
    new_writer.join().unwrap().unwrap();
    let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
    crate::application::restore_persisted_probe_observations_only(&reopened);
    let mut tags: Vec<_> = reopened
        .current_client_probe_history()
        .1
        .into_iter()
        .map(|r| r.target_tag)
        .collect();
    tags.sort();
    assert_eq!(tags, ["first", "second"]);
}

#[cfg(feature = "tool-node-probe")]
#[test]
fn slow_probe_history_save_does_not_block_cancel_or_admit_late_result() {
    use crate::client_core::{ProbeJobState, ProbeTargetResult, StartProbeRequest};
    let state = host();
    let job = state
        .start_client_probe(StartProbeRequest {
            kind: ProbeJobKind::Outbound,
            target_tags: vec!["first".into()],
            timeout_ms: None,
        })
        .unwrap()
        .job;
    let (entered, wait_entered) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let saving = state.clone();
    let writer = std::thread::spawn(move || {
        saving.persist_probe_history_with(|rows| {
            entered.send(()).unwrap();
            wait_release.recv_timeout(Duration::from_secs(10)).unwrap();
            save_to_dir(saving.db().data_dir(), rows)
        })
    });
    wait_entered.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(state.client_core.try_lock().is_ok());
    let cancelled = state.cancel_client_probe(job.id).unwrap();
    assert_eq!(cancelled.state, ProbeJobState::Cancelled);
    assert!(state
        .record_client_probe_result_in_memory(
            job.id,
            &job.scope,
            ProbeTargetResult {
                target_tag: "first".into(),
                reachable: true,
                latency_ms: Some(1),
                message: None,
                source: ProbeObservationSource::ManualOutbound,
                observed_at_unix_ms: 3,
                diagnostics: Default::default(),
            }
        )
        .is_none());
    assert_eq!(state.get_client_probe_job(job.id).unwrap(), cancelled);
    assert!(state.current_client_probe_history().1.is_empty());
    release.send(()).unwrap();
    writer.join().unwrap().unwrap();
    let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
    crate::application::restore_persisted_probe_observations_only(&reopened);
    assert!(reopened.current_client_probe_history().1.is_empty());
}

#[test]
fn failed_probe_history_publication_preserves_disk_and_returns_error() {
    let state = host();
    state.restore_client_probe_observations(vec![observation(&state, "first", 1)]);
    state
        .persist_probe_history_with(|rows| save_to_dir(state.db().data_dir(), rows))
        .unwrap();
    let second = observation(&state, "second", 2);
    assert!(state.client_core.lock().unwrap().record_observation(second));
    let error = state
        .persist_probe_history_with(|_| Err(AppError::internal("synthetic disk failure")))
        .unwrap_err();
    assert_eq!(error.code, "internal");
    assert_eq!(load_from_dir(state.db().data_dir()).unwrap().len(), 1);
    assert!(state.client_core.try_lock().is_ok());
    state
        .persist_probe_history_with(|rows| save_to_dir(state.db().data_dir(), rows))
        .unwrap();
    assert_eq!(load_from_dir(state.db().data_dir()).unwrap().len(), 2);
}
