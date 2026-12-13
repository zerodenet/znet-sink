use super::domain::{
    ClientCoreSnapshot, ClientScope, ConfigRevision, CoreInstanceId, ProbeObservation, ProfileId,
    SnapshotRevision, SourceStatus,
};
use std::{collections::HashMap, ops::Deref, sync::OnceLock};

const MAX_RETAINED_OBSERVATIONS: usize = 10_000;
const MAX_OBSERVATIONS_PER_TARGET: usize = 20;

#[derive(Debug, Default)]
struct ProfileObservationIndex {
    count: usize,
    revisions: HashMap<ConfigRevision, Vec<usize>>,
}

/// Keep the canonical (time-ordered) rows for retention and persistence. The
/// index never duplicates observation payloads or changes the order of a bucket.
#[derive(Debug, Default)]
struct ObservationHistory {
    rows: Vec<ProbeObservation>,
    index: OnceLock<HashMap<Option<ProfileId>, ProfileObservationIndex>>,
}

impl Deref for ObservationHistory {
    type Target = [ProbeObservation];

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl ObservationHistory {
    fn profile_index(&self, profile_id: &Option<ProfileId>) -> Option<&ProfileObservationIndex> {
        self.index
            .get_or_init(|| {
                let mut index: HashMap<_, ProfileObservationIndex> = HashMap::new();
                for (position, row) in self.rows.iter().enumerate() {
                    let profile = match index.get_mut(&row.scope.profile_id) {
                        Some(profile) => profile,
                        None => index.entry(row.scope.profile_id.clone()).or_default(),
                    };
                    profile.count += 1;
                    profile
                        .revisions
                        .entry(row.scope.config_revision)
                        .or_default()
                        .push(position);
                }
                index
            })
            .get(profile_id)
    }

    fn positions_for_config(&self, scope: &ClientScope) -> &[usize] {
        self.profile_index(&scope.profile_id)
            .and_then(|profile| profile.revisions.get(&scope.config_revision))
            .map_or(&[], Vec::as_slice)
    }

    // A live insert or eviction can move positions. Rebuild only at the next
    // scoped read, not on every individual probe completion in a batch.
    fn insert(&mut self, position: usize, observation: ProbeObservation) {
        self.index.take();
        self.rows.insert(position, observation);
    }

    fn remove(&mut self, position: usize) {
        self.index.take();
        self.rows.remove(position);
    }
}

/// Revisioned state container for authoritative client workflows.
///
/// Mutations are intentionally expressed as lifecycle facts. Platform code
/// calls these only after a configuration transition or kernel start commits.
#[derive(Debug)]
pub struct ClientCore {
    snapshot: ClientCoreSnapshot,
    observations: ObservationHistory,
}

impl ClientCore {
    pub fn new(active_profile_id: Option<ProfileId>, config_revision: ConfigRevision) -> Self {
        let has_profile = active_profile_id.is_some();
        Self {
            snapshot: ClientCoreSnapshot {
                revision: SnapshotRevision(1),
                scope_generation: SnapshotRevision(1),
                scope: ClientScope {
                    profile_id: active_profile_id,
                    config_revision: if has_profile {
                        config_revision
                    } else {
                        ConfigRevision(0)
                    },
                    core_instance_id: CoreInstanceId(0),
                },
                source_status: SourceStatus::Initializing,
                active_probe_jobs: Vec::new(),
            },
            observations: ObservationHistory::default(),
        }
    }

    pub fn snapshot(&self) -> ClientCoreSnapshot {
        self.snapshot.clone()
    }

    pub fn observations(&self, scope: Option<&ClientScope>) -> Vec<ProbeObservation> {
        self.observations
            .iter()
            .filter(|observation| scope.is_none() || Some(&observation.scope) == scope)
            .cloned()
            .collect()
    }

    pub fn observations_for_config(&self, scope: &ClientScope) -> Vec<ProbeObservation> {
        self.observations
            .positions_for_config(scope)
            .iter()
            .map(|&position| self.observations[position].clone())
            .collect()
    }

    pub fn observation_scope_misses(&self, scope: &ClientScope) -> (usize, usize) {
        let Some(profile) = self.observations.profile_index(&scope.profile_id) else {
            return (self.observations.len(), 0);
        };
        let hits = profile
            .revisions
            .get(&scope.config_revision)
            .map_or(0, Vec::len);
        (
            self.observations.len() - profile.count,
            profile.count - hits,
        )
    }

    pub fn restore_observations(&mut self, observations: Vec<ProbeObservation>) {
        self.observations = ObservationHistory {
            rows: observations
                .into_iter()
                .filter(|row| row.source == row.job_kind.observation_source())
                .collect(),
            ..Default::default()
        };
        self.prune_observations();
        // Build once at restore, so even the first scoped hydration only reads
        // its own bucket. The JSON load and retention pass remain one-time work.
        self.observations
            .profile_index(&self.snapshot.scope.profile_id);
    }

    /// Records at most one result for each requested target. Results from an
    /// older scope or a terminal job are deterministically ignored.
    pub fn record_observation(&mut self, observation: ProbeObservation) -> bool {
        if observation.scope != self.snapshot.scope
            || observation.source != observation.job_kind.observation_source()
        {
            return false;
        }
        let mut matches = 0;
        let mut oldest = None;
        for (index, existing) in self.observations.iter().enumerate() {
            if existing.scope.profile_id != observation.scope.profile_id
                || existing.scope.config_revision != observation.scope.config_revision
                || existing.target_tag != observation.target_tag
            {
                continue;
            }
            if existing.scope == observation.scope
                && existing.source == observation.source
                && existing.observed_at_unix_ms == observation.observed_at_unix_ms
                && existing.latency_ms == observation.latency_ms
                && existing.reachable == observation.reachable
            {
                return false;
            }
            matches += 1;
            oldest.get_or_insert(index);
        }
        let index = self
            .observations
            .partition_point(|prior| prior.observed_at_unix_ms <= observation.observed_at_unix_ms);
        self.observations.insert(index, observation);
        // The store was already bounded before this insertion. At most one
        // per-target and one global eviction are needed, without re-sorting or
        // re-allocating a map of every retained target on every completion.
        if matches >= MAX_OBSERVATIONS_PER_TARGET {
            self.observations
                .remove(oldest.expect("target already at capacity").min(index));
        }
        if self.observations.len() > MAX_RETAINED_OBSERVATIONS {
            self.observations.remove(0);
        }
        self.advance_snapshot();
        true
    }

    /// Commit a new active configuration generation. This is also used when
    /// the active profile remains the same but its content changes.
    pub fn configuration_committed(
        &mut self,
        active_profile_id: Option<ProfileId>,
        config_revision: ConfigRevision,
        _now_unix_ms: u64,
    ) {
        self.snapshot.scope.profile_id = active_profile_id;
        self.snapshot.scope.config_revision = config_revision;
        self.advance_scope_generation();
        self.advance_snapshot();
    }

    /// Commit a newly running kernel instance. Restarts and watchdog recovery
    /// both create a new generation, making old asynchronous results stale.
    pub fn core_instance_started(&mut self, _now_unix_ms: u64) {
        self.snapshot.scope.core_instance_id.0 =
            self.snapshot.scope.core_instance_id.0.saturating_add(1);
        self.snapshot.source_status = SourceStatus::Ready;
        self.advance_scope_generation();
        self.advance_snapshot();
    }

    /// Mark the current kernel generation unavailable immediately. A later
    /// successful start creates the next generation, but jobs are invalidated
    /// at disconnect time rather than drifting into an unrelated timeout.
    pub fn core_instance_lost(&mut self, _now_unix_ms: u64) {
        let status_changed = self.snapshot.source_status != SourceStatus::Offline;
        self.snapshot.source_status = SourceStatus::Offline;
        if status_changed {
            self.advance_scope_generation();
            self.advance_snapshot();
        }
    }

    pub fn set_source_status(&mut self, status: SourceStatus) {
        if self.snapshot.source_status != status {
            self.snapshot.source_status = status;
            self.advance_snapshot();
        }
    }

    fn prune_observations(&mut self) {
        let rows = &mut self.observations.rows;
        rows.sort_by_key(|observation| observation.observed_at_unix_ms);
        if rows.len() > MAX_RETAINED_OBSERVATIONS {
            rows.drain(..rows.len() - MAX_RETAINED_OBSERVATIONS);
        }

        // Enforce the per-target bound from newest to oldest.
        let mut counts = std::collections::HashMap::new();
        rows.reverse();
        rows.retain(|observation| {
            let key = (
                observation.scope.profile_id.clone(),
                observation.scope.config_revision,
                observation.target_tag.clone(),
            );
            let count = counts.entry(key).or_insert(0usize);
            *count += 1;
            *count <= MAX_OBSERVATIONS_PER_TARGET
        });
        rows.reverse();
    }

    pub fn advance_snapshot(&mut self) {
        self.snapshot.revision.0 = self.snapshot.revision.0.saturating_add(1);
    }

    fn advance_scope_generation(&mut self) {
        self.snapshot.scope_generation.0 = self.snapshot.scope_generation.0.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ProbeJobKind, ProbeObservationSource};
    use std::{hint::black_box, time::Instant};

    fn observation(scope: ClientScope, target: usize, time: u64) -> ProbeObservation {
        ProbeObservation {
            scope,
            job_kind: ProbeJobKind::ManualPolicy,
            target_tag: format!("node-{target}"),
            reachable: true,
            latency_ms: Some(time),
            message: None,
            source: ProbeObservationSource::ManualPolicy,
            observed_at_unix_ms: time,
            policy_tag: None,
            selected_tag: None,
        }
    }

    fn fixture(other_rows: usize) -> (ClientCore, ClientScope, Vec<ProbeObservation>) {
        let mut core = ClientCore::new(Some(ProfileId("current".into())), ConfigRevision(u64::MAX));
        let scope = core.snapshot().scope;
        let mut source = Vec::new();
        for i in 0..24 {
            let mut previous_instance = scope.clone();
            previous_instance.core_instance_id = CoreInstanceId(1 + i as u64 % 2);
            source.push(observation(previous_instance, i, i as u64 + 10));
            let mut previous_revision = scope.clone();
            previous_revision.config_revision = ConfigRevision(u64::MAX - 1);
            source.push(observation(previous_revision, i, i as u64 + 50));
        }
        for i in 0..other_rows {
            let mut other = scope.clone();
            other.profile_id = Some(ProfileId(format!("other-{}", i % 16)));
            source.push(observation(other, i, i as u64 + 100));
        }
        source.reverse();
        core.restore_observations(source);
        let all = core.observations(None);
        (core, scope, all)
    }

    // Pre-index implementation, including the separate diagnostic scan.
    fn scan(
        rows: &[ProbeObservation],
        scope: &ClientScope,
    ) -> (Vec<ProbeObservation>, (usize, usize)) {
        let matches = rows
            .iter()
            .filter(|row| {
                row.scope.profile_id == scope.profile_id
                    && row.scope.config_revision == scope.config_revision
            })
            .cloned()
            .collect();
        let mut misses = (0, 0);
        for row in rows {
            if row.scope.profile_id != scope.profile_id {
                misses.0 += 1;
            } else if row.scope.config_revision != scope.config_revision {
                misses.1 += 1;
            }
        }
        (matches, misses)
    }

    #[test]
    fn restored_probe_history_visits_only_the_exact_revision_bucket() {
        for other_rows in [1_024, 8_192] {
            let (mut core, scope, all) = fixture(other_rows);
            let (matches, misses) = scan(&all, &scope);
            assert_eq!(all.len(), other_rows + 48);
            assert_eq!(misses, (other_rows, 24));
            assert_eq!(matches.len(), 24);
            // Both datasets must have exactly the same per-query work: two
            // keyed lookups followed by 24 indexed row reads, not any scan.
            assert!(core.observations.index.get().is_some());
            assert_eq!(core.observations.positions_for_config(&scope).len(), 24);
            assert_eq!(core.observations_for_config(&scope), matches);
            assert_eq!(core.observation_scope_misses(&scope), misses);

            // Live inserts move row offsets. Retention can also evict the
            // oldest row of a target; cached offsets must not survive either.
            for time in 0..25 {
                assert!(core.record_observation(observation(scope.clone(), 0, 1_000 + time)));
            }
            let all = core.observations(None);
            let (matches, misses) = scan(&all, &scope);
            assert_eq!(matches.len(), 23 + MAX_OBSERVATIONS_PER_TARGET);
            assert_eq!(core.observations_for_config(&scope), matches);
            assert_eq!(core.observation_scope_misses(&scope), misses);
            let mut wrong = scope.clone();
            wrong.config_revision = ConfigRevision(0);
            assert!(core.observations_for_config(&wrong).is_empty());
            assert_eq!(
                core.observation_scope_misses(&wrong),
                (other_rows, 47 + MAX_OBSERVATIONS_PER_TARGET)
            );
        }
    }

    #[test]
    #[ignore = "host timing evidence; compare medians explicitly, not in the normal test suite"]
    fn benchmark_restored_probe_history_query_scaling() {
        let (small, small_scope, small_all) = fixture(1_024);
        let (large, large_scope, large_all) = fixture(8_192);
        let queries: [&dyn Fn(); 4] = [
            &|| {
                black_box(scan(black_box(&small_all), black_box(&small_scope)));
            },
            &|| {
                black_box(scan(black_box(&large_all), black_box(&large_scope)));
            },
            &|| {
                black_box(small.observations_for_config(black_box(&small_scope)));
                black_box(small.observation_scope_misses(black_box(&small_scope)));
            },
            &|| {
                black_box(large.observations_for_config(black_box(&large_scope)));
                black_box(large.observation_scope_misses(black_box(&large_scope)));
            },
        ];
        let mut samples = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        for round in 0..9 {
            for i in 0..queries.len() {
                let index = (i + round) % queries.len();
                let start = Instant::now();
                for _ in 0..512 {
                    queries[index]();
                }
                samples[index].push(start.elapsed().as_nanos() as f64 / 512.0);
            }
        }
        let [scan_small, scan_large, index_small, index_large] = samples.map(|mut sample| {
            sample.sort_by(f64::total_cmp);
            sample[sample.len() / 2]
        });
        println!(
            "ns/query 1024 → 8192 unrelated rows: scan {scan_small:.0} → {scan_large:.0} ({:.2}×); index {index_small:.0} → {index_large:.0} ({:.2}×)",
            scan_large / scan_small,
            index_large / index_small
        );
        assert!(
            scan_large > 2.0 * scan_small,
            "control must expose linear scaling"
        );
        assert!(
            index_large < 2.0 * index_small,
            "indexed queries must stay near constant with 8× more unrelated rows"
        );
    }
}
