use std::fs;
use std::path::Path;

use crate::client_core::{ClientScope, ProbeObservation};
use crate::errors::{AppError, AppResult};
use crate::state::app_state::AppState;

const PROBE_HISTORY_FILE: &str = "probe-history.json";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeHistorySnapshot {
    scope: ClientScope,
    observations: Vec<ProbeObservation>,
}

pub(crate) fn snapshot(state: &AppState) -> ProbeHistorySnapshot {
    let (snapshot, diagnostics) = collect_snapshot(state);
    crate::services::file_logger::emit("debug", "probe", "probe.history.hydrate", Some(serde_json::json!({
        "source": "observation", "config_revision": snapshot.scope.config_revision,
        "hits": snapshot.observations.len(), "other_profile": diagnostics.0, "other_revision": diagnostics.1,
    })));
    snapshot
}

/// Zero-I/O probe history projection for `mobile_bootstrap_snapshot`.
/// Uses the exact same revision-scoped filtering as [`snapshot`] without synchronous file logging.
pub(crate) fn snapshot_for_bootstrap(state: &AppState) -> ProbeHistorySnapshot {
    collect_snapshot(state).0
}

fn collect_snapshot(state: &AppState) -> (ProbeHistorySnapshot, (usize, usize)) {
    let (scope, observations, diagnostics) = state.current_client_probe_history();
    let mut latest = std::collections::HashMap::new();
    for mut observation in observations {
        if observation.policy_tag.as_ref().is_some_and(|tag| tag != &observation.target_tag)
            && observation.selected_tag.is_some()
        {
            // Legacy member records can carry their parent's selection. It
            // does not represent this member's selection (see node_screen).
            observation.selected_tag = None;
        }
        latest.insert(observation.target_tag.clone(), observation);
    }
    (
        ProbeHistorySnapshot {
            scope,
            observations: latest.into_values().collect(),
        },
        diagnostics,
    )
}

pub(crate) fn load() -> AppResult<Vec<ProbeObservation>> {
    load_from_dir(&super::data_dir()?)
}

pub(crate) fn save(observations: &[ProbeObservation]) -> AppResult<()> {
    save_to_dir(&super::data_dir()?, observations)
}

fn load_from_dir(dir: &Path) -> AppResult<Vec<ProbeObservation>> {
    let path = dir.join(PROBE_HISTORY_FILE);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&path).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to read probe history: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    serde_json::from_str(&content).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("failed to parse probe history: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })
}

fn save_to_dir(dir: &Path, observations: &[ProbeObservation]) -> AppResult<()> {
    fs::create_dir_all(dir).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to create probe history directory: {error}"),
        details: Some(serde_json::json!({ "path": dir.display().to_string() })),
    })?;
    let path = dir.join(PROBE_HISTORY_FILE);
    let content = serde_json::to_vec(observations).map_err(|error| {
        AppError::internal(format!("failed to serialize probe history: {error}"))
    })?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to write probe history: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    use std::io::Write;
    temp.write_all(&content).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to write probe history: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    temp.as_file().sync_all().map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to sync probe history: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    temp.persist(&path).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to write probe history: {}", error.error),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{load_from_dir, save_to_dir};
    use crate::client_core::{
        ClientScope, ConfigRevision, CoreInstanceId, ProbeJobKind, ProbeObservation,
        ProbeObservationSource, ProfileId,
    };
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "znet-sink-probe-history-{label}-{}-{nonce}",
            std::process::id()
        ))
    }

    fn observation(profile: &str, revision: u64, tag: &str) -> ProbeObservation {
        ProbeObservation {
            scope: ClientScope {
                profile_id: Some(ProfileId(profile.to_string())),
                config_revision: ConfigRevision(revision),
                core_instance_id: CoreInstanceId(3),
            },
            job_kind: ProbeJobKind::ManualPolicy,
            target_tag: tag.to_string(),
            reachable: true,
            latency_ms: Some(42),
            message: None,
            source: ProbeObservationSource::ManualPolicy,
            observed_at_unix_ms: 1_000,
            policy_tag: Some(tag.to_string()),
            selected_tag: Some(tag.to_string()),
        }
    }

    #[test]
    fn scoped_history_round_trips_without_losing_identity_or_source() {
        let dir = temp_dir("roundtrip");
        let expected = vec![
            observation("profile-a", 10, "shared"),
            observation("profile-b", 20, "shared"),
        ];

        save_to_dir(&dir, &expected).unwrap();
        assert_eq!(load_from_dir(&dir).unwrap(), expected);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_history_file_loads_as_empty() {
        let dir = temp_dir("missing");
        assert!(load_from_dir(&dir).unwrap().is_empty());
    }

    #[test]
    fn legacy_file_hydrates_24_current_rows_among_2048_other_profile_rows() {
        use crate::models::proxy_config::ProxyConfigProfile;
        use crate::state::app_state::AppState;

        let dir = tempfile::tempdir().unwrap();
        let profile = ProxyConfigProfile {
            id: "current".into(),
            name: "G11 fixture".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(serde_json::json!({"route": {"final": {"type": "direct"}}})),
            active: true,
            policy_selections: Default::default(),
            preserve_rules: None,
            prefer_profile_dns: None,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let state = AppState::with_domain_data(
            Default::default(),
            vec![profile],
            vec![],
            vec![],
            vec![],
        );
        let scope = state.client_core_snapshot().scope;
        let revision = scope.config_revision.0;
        let mut old_rows: Vec<_> = (0..2_048)
            .map(|i| observation("other", revision, &format!("node-{i}")))
            .collect();
        for i in (0..24).rev() {
            let tag = format!("node-{i}");
            let mut row = observation("current", revision, &tag);
            row.observed_at_unix_ms += i;
            // Exercise the legacy member/parent selection cleanup in the
            // real host snapshot as well as the underlying lossless query.
            if i == 0 {
                row.policy_tag = Some("parent".into());
            }
            let mut stale = observation("current", revision ^ 1, &tag);
            stale.latency_ms = Some(999);
            old_rows.extend([row, stale]);
        }

        let mut legacy = serde_json::to_value(&old_rows).unwrap();
        for (value, row) in legacy.as_array_mut().unwrap().iter_mut().zip(&old_rows) {
            value["scope"]["configRevision"] = serde_json::json!(row.scope.config_revision.0);
        }
        let file = dir.path().join(super::PROBE_HISTORY_FILE);
        let legacy_bytes = serde_json::to_vec_pretty(&legacy).unwrap();
        fs::write(&file, &legacy_bytes).unwrap();

        let start = std::time::Instant::now();
        let loaded = load_from_dir(dir.path()).unwrap();
        let load_elapsed = start.elapsed();
        assert_eq!(loaded, old_rows);
        let start = std::time::Instant::now();
        state.restore_client_probe_observations(loaded);
        let restore_elapsed = start.elapsed();
        let mut expected: Vec<_> = old_rows
            .into_iter()
            .filter(|row| {
                row.scope.profile_id == scope.profile_id
                    && row.scope.config_revision == scope.config_revision
            })
            .collect();
        expected.sort_by_key(|row| row.observed_at_unix_ms);
        let (actual_scope, actual, diagnostics) = state.current_client_probe_history();
        assert_eq!(actual_scope, scope);
        assert_eq!(actual.len(), 24);
        assert_eq!(actual, expected);
        assert_eq!(diagnostics, (2_048, 24));

        expected[0].selected_tag = None;
        let start = std::time::Instant::now();
        let mut projected = super::snapshot(&state).observations;
        let snapshot_elapsed = start.elapsed();
        projected.sort_by_key(|row| row.observed_at_unix_ms);
        assert_eq!(projected, expected);
        assert_eq!(fs::read(file).unwrap(), legacy_bytes);
        println!(
            "legacy host fixture: JSON load {load_elapsed:?}, restore/index {restore_elapsed:?}, indexed snapshot {snapshot_elapsed:?}"
        );
    }
}
