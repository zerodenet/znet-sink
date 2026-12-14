use super::restore_persisted_runtime_state;
use crate::{
    client_core::{
        ClientScope, ConfigRevision, CoreInstanceId, ProbeJobId, ProbeJobKind, ProbeJobSnapshot,
        ProbeJobState, ProbeObservation, ProbeObservationSource, ProbeTargetResult, ProfileId,
    },
    models::tool_job::{ToolJobId, ToolJobKind, ToolJobSnapshot, ToolJobState},
    services::{probe_history, probe_job_store, tool_job_store, with_test_data_dir},
    state::app_state::AppState,
};

#[test]
fn first_probe_admission_restores_ids_before_delayed_maintenance_and_is_not_erased() {
    let dir = tempfile::tempdir().unwrap();
    with_test_data_dir(dir.path(), || {
        let initial = AppState::open_in_dir(dir.path()).unwrap();
        let mut profile = serde_json::from_value(serde_json::json!({
            "id":"startup-fixture", "name":"Synthetic startup", "createdAtUnixMs":1,
            "updatedAtUnixMs":1, "content":{"outbounds":[{"tag":"direct", "protocol":{"type":"direct"}}]}
        })).unwrap();
        initial
            .db()
            .upsert_proxy_config(&mut profile, None, true)
            .unwrap();
        initial.sync_memory_from_db().unwrap();
        let old = initial
            .start_client_probe(crate::client_core::StartProbeRequest {
                kind: ProbeJobKind::Outbound,
                target_tags: vec!["old".into()],
                timeout_ms: Some(30_000),
            })
            .unwrap()
            .job;
        initial.persist_client_probe_results();
        // A second client must not load or rewrite this client's job revision.
        let other = AppState::default();
        other.probe_runtime().ensure_restored(&other).unwrap();
        assert!(other.list_client_probe_jobs(None).is_empty());
        let restarted = AppState::open_in_dir(dir.path()).unwrap();
        // Deterministically place the user's click before the deferred Ready task.
        let current = restarted
            .start_client_probe(crate::client_core::StartProbeRequest {
                kind: ProbeJobKind::Outbound,
                target_tags: vec!["direct".into()],
                timeout_ms: Some(30_000),
            })
            .unwrap()
            .job;
        assert!(current.id.0 > old.id.0);
        assert_eq!(
            restarted.get_client_probe_job(old.id).unwrap().state,
            ProbeJobState::InvalidatedByCoreRestart
        );
        super::restore_deferred_runtime_jobs(&restarted);
        assert_eq!(restarted.get_client_probe_job(current.id).unwrap(), current);
        assert_eq!(current.state, ProbeJobState::Running);
    });
}

#[test]
fn corrupt_job_history_blocks_only_its_owner_and_cannot_be_overwritten() {
    for broken in ["builtin.probe-jobs", "builtin.tool-jobs"] {
        let dir = tempfile::tempdir().unwrap();
        with_test_data_dir(dir.path(), || {
            let state = AppState::open_in_dir(dir.path()).unwrap();
            let mut profile = serde_json::from_value(serde_json::json!({
                "id":"startup-fixture", "name":"Synthetic startup", "createdAtUnixMs":1,
                "updatedAtUnixMs":1, "content":{"outbounds":[{"tag":"direct", "protocol":{"type":"direct"}}]}
            })).unwrap();
            state
                .db()
                .upsert_proxy_config(&mut profile, None, true)
                .unwrap();
            state.sync_memory_from_db().unwrap();
            let db = rusqlite::Connection::open(state.db().db_path()).unwrap();
            db.execute(
                "INSERT INTO capability_values(owner,key,value,revision) VALUES(?1,'history',x'ff',1)",
                [broken],
            ).unwrap();
            super::restore_mobile_jobs_and_catalog(&state).unwrap();
            assert!(!state.builtin_rule_sets().read().unwrap().is_empty());
            let probe = state.start_client_probe(crate::client_core::StartProbeRequest {
                kind: ProbeJobKind::Outbound,
                target_tags: vec!["direct".into()],
                timeout_ms: Some(30_000),
            });
            let tool = state.start_client_tool_job(crate::models::tool_job::StartToolJobRequest {
                expected_scope: None,
                expected_client_revision: None,
                kind: ToolJobKind::DnsCache,
                params: serde_json::json!({"limit": 50}),
                timeout_ms: None,
            });
            assert_eq!(probe.is_err(), broken == "builtin.probe-jobs");
            assert_eq!(tool.is_err(), broken == "builtin.tool-jobs");
            assert_eq!(
                state.probe_runtime().checkpoint(&state).is_err(),
                probe.is_err()
            );
            assert_eq!(
                state
                    .tool_runtime()
                    .checkpoint(state.capabilities())
                    .is_err(),
                tool.is_err()
            );
            let value: Vec<u8> = db
                .query_row(
                    "SELECT value FROM capability_values WHERE owner=?1 AND key='history'",
                    [broken],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(value, [0xff]);
        });
    }
}

#[test]
fn cold_restart_restores_runtime_history_and_checkpoint_revisions() {
    let dir = tempfile::tempdir().unwrap();
    with_test_data_dir(dir.path(), || {
        let scope = ClientScope {
            profile_id: Some(ProfileId("probe-fixture".into())),
            config_revision: ConfigRevision(1),
            core_instance_id: CoreInstanceId(1),
        };
        let source = ProbeObservationSource::ManualOutbound;
        let kind = ProbeJobKind::Outbound;
        let tags: Vec<_> = (0..450).map(|i| format!("fixture-node-{i:03}")).collect();
        let results: Vec<_> = tags[..449]
            .iter()
            .map(|tag| ProbeTargetResult {
                diagnostics: Default::default(),
                target_tag: tag.clone(),
                reachable: true,
                latency_ms: Some(42),
                message: Some("https://fixture.invalid/detail".into()),
                source,
                observed_at_unix_ms: 2,
            })
            .collect();
        let observation = ProbeObservation {
            scope: scope.clone(),
            job_kind: kind,
            target_tag: results.last().unwrap().target_tag.clone(),
            reachable: true,
            latency_ms: Some(42),
            message: None,
            source,
            observed_at_unix_ms: 2,
            policy_tag: None,
            selected_tag: None,
        };
        let probe_id = ProbeJobId(7);
        let probe = ProbeJobSnapshot {
            id: probe_id,
            scope: scope.clone(),
            kind,
            state: ProbeJobState::Running,
            target_tags: tags,
            completed: results.len(),
            succeeded: results.len(),
            failed: 0,
            results,
            started_at_unix_ms: 1,
            updated_at_unix_ms: 2,
            deadline_at_unix_ms: 30_001,
        };
        assert!(serde_json::to_vec(&probe).unwrap().len() > 60 * 1024);
        let tool = ToolJobSnapshot {
            id: ToolJobId(8),
            scope: scope.clone(),
            kind: ToolJobKind::DnsLookup,
            state: ToolJobState::Running,
            subject: "fixture.invalid".into(),
            params: serde_json::json!({}),
            result: None,
            error: None,
            created_at_unix_ms: 1,
            started_at_unix_ms: Some(1),
            updated_at_unix_ms: 2,
            deadline_at_unix_ms: 30_001,
        };
        let (mut probe_revision, mut tool_revision) = (None, None);
        {
            let initial = AppState::open_in_dir(dir.path()).unwrap();
            probe_history::save_to_dir(initial.db().data_dir(), std::slice::from_ref(&observation))
                .unwrap();
            probe_job_store::save(&initial, &[probe], &mut probe_revision).unwrap();
            tool_job_store::save(
                initial.capabilities(),
                std::slice::from_ref(&tool),
                &mut tool_revision,
            )
            .unwrap();
        }
        let connection = rusqlite::Connection::open_with_flags(
            dir.path()
                .join(crate::services::app_database::DATABASE_FILE),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let saved_bytes: i64 = connection
            .query_row(
                "SELECT length(value) FROM capability_values WHERE owner=?1 AND key=?2",
                ["builtin.probe-jobs", "history"],
                |row| row.get(0),
            )
            .unwrap();
        assert!((1..=60 * 1024).contains(&saved_bytes));
        drop(connection);
        let probe_revision = probe_revision.unwrap();
        let tool_revision = tool_revision.unwrap();

        // A fresh runtime has no checkpoint revision and cannot overwrite the existing row.
        let restarted = AppState::open_in_dir(dir.path()).unwrap();
        assert!(restarted
            .tool_runtime()
            .checkpoint(restarted.capabilities())
            .is_err());
        restore_persisted_runtime_state(&restarted);
        assert_eq!(
            restarted.client_probe_observations_for_config(&scope),
            [observation],
        );
        let probe = restarted.get_client_probe_job(probe_id).unwrap();
        assert_eq!(probe.state, ProbeJobState::InvalidatedByCoreRestart);
        assert_eq!(probe.target_tags.len(), 450);
        assert_eq!(
            (probe.completed, probe.succeeded, probe.failed),
            (449, 449, 0)
        );
        assert!((400..probe.completed).contains(&probe.results.len()));
        assert_eq!(probe.results[0].latency_ms, Some(42));
        assert_eq!(probe.results[0].message, None);
        let (persisted, recovered_probe_revision) = probe_job_store::load(&restarted).unwrap();
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].id, probe.id);
        assert_eq!(persisted[0].state, probe.state);
        assert_eq!(persisted[0].completed, probe.completed);
        assert!(recovered_probe_revision.unwrap() > probe_revision);

        let recovered = restarted.tool_runtime().get(tool.id).unwrap();
        assert_eq!(recovered.state, ToolJobState::Failed);
        assert_eq!(recovered.error.unwrap().code, "client_restarted");
        let (_, recovered_tool_revision) = tool_job_store::load(restarted.capabilities()).unwrap();
        let recovered_tool_revision = recovered_tool_revision.unwrap();
        assert!(recovered_tool_revision > tool_revision);
        restarted
            .tool_runtime()
            .checkpoint(restarted.capabilities())
            .unwrap();
        let (persisted, next_tool_revision) =
            tool_job_store::load(restarted.capabilities()).unwrap();
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].id, tool.id);
        assert_eq!(persisted[0].state, ToolJobState::Failed);
        assert!(next_tool_revision.unwrap() > recovered_tool_revision);
    });
}
