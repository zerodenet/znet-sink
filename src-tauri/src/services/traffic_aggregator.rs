//! Host-owned Traffic Observation V1 aggregator and state machine.
//!
//! Moves pagination, exact u64 monotonic rate calculation, 120-second chart
//! history, stream gap recovery, and background polling out of the WebView into
//! Rust. Raw kernel `stats.scopes_sampled` / `stats.host_interfaces_sampled`
//! events are ingested directly inside `gui_events.rs` before UI-detail
//! filtering (eliminating false sequence gaps caused by filtered connection/DNS
//! events) and emitted as a single ready-to-render `gui:traffic-view` snapshot
//! only while an Endpoints or Traffic UI consumer is active.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::errors::{AppError, AppResult};
use crate::models::core::CoreIpcOptions;
use crate::services::{
    common, core_config,
    traffic_observation::{self, ListInput, ResetInput},
};
use crate::state::app_state::AppState;

pub const TRAFFIC_VIEW_EVENT: &str = "gui:traffic-view";

const MAX_HISTORY_SCOPES: usize = 64;
const MAX_POINTS: usize = 121;
const WINDOW_MS: u64 = 120_000;
const MAX_BUFFERED_EVENTS: usize = 16_384;
const MAX_CONFLICT_ROUNDS: usize = 3;
const MAX_PAGES_PER_ROUND: usize = 256;
const SAMPLE_EMIT_MIN_INTERVAL: Duration = Duration::from_millis(400);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficPoint {
    pub at: u64,
    pub values: HashMap<String, Option<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap_reason: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedRow {
    pub snapshot: Value,
    pub rates: HashMap<String, Option<f64>>,
    pub points: VecDeque<TrafficPoint>,
    pub seen_at: u64,
    pub baseline_valid: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficViewPayload {
    pub discovery: Option<Value>,
    pub rows: HashMap<String, ObservedRow>,
    pub order: Vec<String>,
    pub loading: bool,
    pub stale: bool,
    pub streaming: bool,
    pub resetting: bool,
    pub error: Option<Value>,
    pub result: Option<String>,
}

struct TrafficAggregatorInner {
    active: bool,
    /// Once the kernel event stream is subscribed or any UI consumer connects,
    /// host-owned sampling and reconciliation keep running even while the page
    /// is unopened/hidden so endpoint history is ready on the first visit.
    engaged: bool,
    subscribed: bool,
    permission_denied: bool,
    revision: u64,
    in_flight: bool,
    cancel_sync: Option<tokio::sync::oneshot::Sender<()>>,
    pending_recovery: bool,
    pending_rediscover: bool,
    discovery: Option<Value>,
    rows: HashMap<String, ObservedRow>,
    order: Vec<String>,
    watched: Vec<String>,
    watched_set: HashSet<String>,
    instance: Option<String>,
    registry: Option<String>,
    retired_instances: Vec<String>,
    retired_epochs: HashMap<String, Vec<String>>,
    buffered_events: HashMap<String, Value>,
    loading: bool,
    stale: bool,
    streaming: bool,
    resetting: bool,
    error: Option<Value>,
    result: Option<String>,
    last_query_ms: u64,
    last_attempt_ms: u64,
    last_emit_at: Option<Instant>,
    dirty_emit: bool,
}

impl Default for TrafficAggregatorInner {
    fn default() -> Self {
        Self {
            active: false,
            engaged: false,
            subscribed: false,
            permission_denied: false,
            revision: 0,
            in_flight: false,
            cancel_sync: None,
            pending_recovery: false,
            pending_rediscover: false,
            discovery: None,
            rows: HashMap::new(),
            order: Vec::new(),
            watched: Vec::new(),
            watched_set: HashSet::new(),
            instance: None,
            registry: None,
            retired_instances: Vec::new(),
            retired_epochs: HashMap::new(),
            buffered_events: HashMap::new(),
            loading: false,
            stale: true,
            streaming: false,
            resetting: false,
            error: None,
            result: None,
            last_query_ms: 0,
            last_attempt_ms: 0,
            last_emit_at: None,
            dirty_emit: false,
        }
    }
}

static AGGREGATOR: OnceLock<Mutex<TrafficAggregatorInner>> = OnceLock::new();

fn store() -> &'static Mutex<TrafficAggregatorInner> {
    AGGREGATOR.get_or_init(|| Mutex::new(TrafficAggregatorInner::default()))
}

fn ipc_options(app: &AppHandle) -> AppResult<CoreIpcOptions> {
    let state = app
        .try_state::<AppState>()
        .ok_or_else(|| AppError::internal("missing AppState for traffic aggregator"))?;
    Ok(core_config::ipc_options_from_app_config(
        &state.get_app_config()?.core,
    ))
}

fn parse_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse::<u64>().ok()
        }
        _ => None,
    }
}

fn parse_opt_str<'a>(value: Option<&'a Value>) -> Option<&'a str> {
    value.and_then(Value::as_str).filter(|s| !s.is_empty())
}

pub fn scope_key(scope: &Value) -> Option<String> {
    let kind = scope.get("kind")?.as_str()?;
    let arr = match kind {
        "global" => json!(["global"]),
        "host_interface" => json!(["host_interface", scope.get("name")?.as_str()?]),
        "inbound" => json!(["inbound", scope.get("tag")?.as_str()?]),
        "outbound" => json!(["outbound", scope.get("tag")?.as_str()?]),
        "endpoint" => json!(["endpoint", scope.get("endpoint_id")?.as_str()?]),
        "peer" => json!([
            "peer",
            scope.get("endpoint_id")?.as_str()?,
            scope.get("peer_id")?.as_str()?
        ]),
        _ => return None,
    };
    serde_json::to_string(&arr).ok()
}

fn discovery_supported(discovery: Option<&Value>) -> bool {
    let Some(d) = discovery else { return false };
    if d.get("supported").and_then(Value::as_bool) != Some(true) {
        return false;
    }
    let Some(caps) = d.get("capabilities") else {
        return false;
    };
    if caps.get("available").and_then(Value::as_bool) != Some(true) {
        return false;
    }
    let has_feature = caps
        .get("features")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|v| v.as_str() == Some("traffic_observation_v1"))
        });
    let ts = caps.get("trafficStatistics");
    let contract_ok = ts
        .and_then(|v| v.get("contract_version"))
        .and_then(Value::as_u64)
        == Some(1);
    let has_queries = ts
        .and_then(|v| v.get("queries"))
        .and_then(Value::as_array)
        .is_some_and(|q| {
            q.iter().any(|v| v.as_str() == Some("traffic_stat"))
                && q.iter().any(|v| v.as_str() == Some("traffic_stats"))
        });
    has_feature && contract_ok && has_queries
}

fn discovery_sampling_supported(discovery: Option<&Value>) -> bool {
    if !discovery_supported(discovery) {
        return false;
    }
    let Some(caps) = discovery.and_then(|d| d.get("capabilities")) else {
        return false;
    };
    let has_feature = caps
        .get("features")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|v| v.as_str() == Some("traffic_scopes_sampling_v1"))
        });
    let ts = caps.get("trafficStatistics");
    let auto = ts
        .and_then(|v| v.get("automatic_sampling"))
        .and_then(Value::as_bool)
        == Some(true);
    let has_event = ts
        .and_then(|v| v.get("events"))
        .and_then(Value::as_array)
        .is_some_and(|ev| {
            ev.iter()
                .any(|v| v.as_str() == Some("stats.scopes_sampled"))
        });
    has_feature && auto && has_event
}

fn discovery_host_supported(discovery: Option<&Value>) -> bool {
    if !discovery_supported(discovery) {
        return false;
    }
    let Some(caps) = discovery.and_then(|d| d.get("capabilities")) else {
        return false;
    };
    let has_feature = caps
        .get("features")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|v| v.as_str() == Some("traffic_host_interface_statistics_v1"))
        });
    let host_sampling = caps
        .get("trafficStatistics")
        .and_then(|v| v.get("host_interface_sampling"))
        .and_then(Value::as_bool)
        == Some(true);
    let min_supported = caps
        .get("contracts")
        .and_then(|v| v.get("capabilities"))
        .and_then(|v| v.get("minimumSupported"))
        .and_then(Value::as_u64)
        == Some(1);
    let current = caps
        .get("contracts")
        .and_then(|v| v.get("capabilities"))
        .and_then(|v| v.get("current"))
        .and_then(Value::as_u64)
        .is_some_and(|v| v >= 1);
    has_feature && host_sampling && min_supported && current
}

fn is_endpoint_scope(snapshot: &Value) -> bool {
    snapshot
        .get("scope")
        .and_then(|s| s.get("kind"))
        .and_then(Value::as_str)
        == Some("endpoint")
}

fn plane_metric(plane: Option<&Value>, key: &str) -> Option<u64> {
    let plane = plane?;
    let available = plane.get("available_metrics")?.as_array()?;
    if !available.iter().any(|v| v.as_str() == Some(key)) {
        return None;
    }
    parse_u64(plane.get("counters")?.get(key))
}

fn compute_rate(delta: u64, elapsed_ns: u64) -> f64 {
    if elapsed_ns == 0 {
        return 0.0;
    }
    // Exact fixed-point micro-B/s using u128 when within range; fallback to f64 for huge deltas.
    if let Some(scaled) = (delta as u128).checked_mul(1_000_000_000_000_000u128) {
        (scaled / (elapsed_ns as u128)) as f64 / 1_000_000.0
    } else {
        (delta as f64) * 1_000_000_000.0 / (elapsed_ns as f64)
    }
}

fn same_period(prev: &Value, next: &Value) -> bool {
    parse_opt_str(prev.get("core_instance_id")) == parse_opt_str(next.get("core_instance_id"))
        && parse_opt_str(prev.get("stats_epoch")) == parse_opt_str(next.get("stats_epoch"))
        && parse_u64(prev.get("generation")) == parse_u64(next.get("generation"))
}

fn observe_snapshot(
    previous: Option<&ObservedRow>,
    snapshot: Value,
    retain_history: bool,
    now_ms: u64,
) -> ObservedRow {
    let same = previous.is_some_and(|p| same_period(&p.snapshot, &snapshot));
    let before = if same {
        previous.filter(|p| p.baseline_valid).map(|p| &p.snapshot)
    } else {
        None
    };

    let is_host = snapshot
        .get("scope")
        .and_then(|s| s.get("kind"))
        .and_then(Value::as_str)
        == Some("host_interface");

    let clock = if is_host {
        parse_u64(snapshot.get("source_sampled_at_monotonic_ns"))
    } else {
        parse_u64(snapshot.get("sampled_at_monotonic_ns"))
    };
    let prior_clock = before.and_then(|b| {
        if is_host {
            parse_u64(b.get("source_sampled_at_monotonic_ns"))
        } else {
            parse_u64(b.get("sampled_at_monotonic_ns"))
        }
    });

    let elapsed = match (clock, prior_clock) {
        (Some(c), Some(p)) if c > p => c - p,
        _ => 0,
    };

    let mut rates: HashMap<String, Option<f64>> = HashMap::new();
    let mut saw_counter_reset = false;
    let mut saw_counter_missing = false;

    if let Some(planes) = snapshot.get("planes").and_then(Value::as_array) {
        let before_planes = before
            .and_then(|b| b.get("planes"))
            .and_then(Value::as_array);
        for plane in planes {
            let Some(plane_name) = plane.get("plane").and_then(Value::as_str) else {
                continue;
            };
            let prev_plane = before_planes.and_then(|bp| {
                bp.iter()
                    .find(|p| p.get("plane").and_then(Value::as_str) == Some(plane_name))
            });

            let mut candidate_keys: HashSet<&str> =
                ["bytes_up", "bytes_down", "rx_bytes", "tx_bytes"]
                    .into_iter()
                    .collect();
            if let Some(avail) = plane.get("available_metrics").and_then(Value::as_array) {
                for m in avail.iter().filter_map(Value::as_str) {
                    if m.ends_with("bytes") || m.starts_with("bytes_") {
                        candidate_keys.insert(m);
                    }
                }
            }

            for key in candidate_keys {
                let current = plane_metric(Some(plane), key);
                let old = plane_metric(prev_plane, key);
                if current.is_none() {
                    saw_counter_missing = true;
                } else if let (Some(c), Some(o)) = (current, old) {
                    if c < o {
                        saw_counter_reset = true;
                    }
                }
                let rate = match (elapsed > 0, current, old) {
                    (true, Some(c), Some(o)) if c >= o => Some(compute_rate(c - o, elapsed)),
                    _ => None,
                };
                rates.insert(format!("{plane_name}.{key}"), rate);
            }
        }
    }

    let has_any_rate = rates.values().any(Option::is_some);
    let gap_reason = if has_any_rate {
        None
    } else if !same && previous.is_some() {
        Some("generation_changed")
    } else if before.is_none() {
        Some("baseline")
    } else if saw_counter_reset {
        Some("counter_reset")
    } else if saw_counter_missing {
        Some("counter_missing")
    } else {
        Some("sampling_gap")
    };

    let at = parse_u64(snapshot.get("sampled_at_unix_ms")).unwrap_or(now_ms);
    let mut points = if retain_history {
        let mut pts = if same {
            previous.map(|p| p.points.clone()).unwrap_or_default()
        } else {
            VecDeque::new()
        };
        pts.push_back(TrafficPoint {
            at,
            values: rates.clone(),
            interval_ms: Some((elapsed as f64) / 1_000_000.0),
            gap_reason,
        });
        while let Some(front) = pts.front() {
            if front.at > at || at.saturating_sub(front.at) > WINDOW_MS || pts.len() > MAX_POINTS {
                pts.pop_front();
            } else {
                break;
            }
        }
        pts
    } else {
        VecDeque::new()
    };
    if !retain_history {
        points.clear();
    }

    ObservedRow {
        snapshot,
        rates,
        points,
        seen_at: now_ms,
        baseline_valid: true,
    }
}

fn rebaseline_row(row: &mut ObservedRow) {
    row.rates.clear();
    row.baseline_valid = false;
}

impl TrafficAggregatorInner {
    fn snapshot_payload(&self) -> TrafficViewPayload {
        TrafficViewPayload {
            discovery: self.discovery.clone(),
            rows: self.rows.clone(),
            order: self.order.clone(),
            loading: self.loading,
            stale: self.stale,
            streaming: self.streaming,
            resetting: self.resetting,
            error: self.error.clone(),
            result: self.result.clone(),
        }
    }

    fn invalidate_all(&mut self) {
        for row in self.rows.values_mut() {
            rebaseline_row(row);
        }
        self.revision = self.revision.wrapping_add(1);
        self.stale = true;
    }

    fn retire_epoch(&mut self, key: &str, epoch: String) {
        let entry = self.retired_epochs.entry(key.to_string()).or_default();
        if !entry.contains(&epoch) {
            entry.push(epoch);
            if entry.len() > 8 {
                let excess = entry.len() - 8;
                entry.drain(0..excess);
            }
        }
    }

    fn update_watched(&mut self, keys: Vec<String>) -> bool {
        let mut active_slice = Vec::new();
        let mut active_set = HashSet::new();
        for key in keys.into_iter().take(MAX_HISTORY_SCOPES) {
            if active_set.insert(key.clone()) {
                active_slice.push(key);
            }
        }
        let mut next: Vec<String> = self
            .watched
            .iter()
            .filter(|k| !active_set.contains(*k))
            .cloned()
            .collect();
        next.extend(active_slice);
        if next.len() > MAX_HISTORY_SCOPES {
            let excess = next.len() - MAX_HISTORY_SCOPES;
            next.drain(0..excess);
        }
        if next == self.watched {
            self.watched_set = next.iter().cloned().collect();
            return false;
        }
        self.watched_set = next.iter().cloned().collect();
        self.watched = next;
        let mut pruned = false;
        for (key, row) in self.rows.iter_mut() {
            if !self.watched_set.contains(key) && !row.points.is_empty() {
                row.points.clear();
                pruned = true;
            }
        }
        pruned
    }

    fn auto_watch_endpoints(&mut self, scopes: &[Value]) {
        for snap in scopes {
            if self.watched.len() >= MAX_HISTORY_SCOPES {
                break;
            }
            if !is_endpoint_scope(snap) {
                continue;
            }
            let Some(key) = snap.get("scope").and_then(scope_key) else {
                continue;
            };
            if self.watched_set.insert(key.clone()) {
                self.watched.push(key);
            }
        }
    }

    fn accept_inventory(&mut self, page: Value, now_ms: u64) -> AppResult<()> {
        let instance = parse_opt_str(page.get("core_instance_id"))
            .ok_or_else(|| AppError::internal("missing core_instance_id in traffic page"))?
            .to_string();
        if self.retired_instances.contains(&instance) {
            return Err(AppError::internal("忽略已退出内核实例的快照"));
        }
        if let Some(prev_instance) = self.instance.as_ref() {
            if prev_instance != &instance {
                self.retired_instances.push(prev_instance.clone());
                if self.retired_instances.len() > 4 {
                    let excess = self.retired_instances.len() - 4;
                    self.retired_instances.drain(0..excess);
                }
                self.retired_epochs.clear();
                self.buffered_events.clear();
                self.rows.clear();
                self.order.clear();
            }
        }

        let scopes = page
            .get("scopes")
            .and_then(Value::as_array)
            .ok_or_else(|| AppError::internal("missing scopes in traffic page"))?;

        for snap in scopes {
            if let (Some(key), Some(epoch)) = (
                snap.get("scope").and_then(scope_key),
                parse_opt_str(snap.get("stats_epoch")),
            ) {
                if self
                    .retired_epochs
                    .get(&key)
                    .is_some_and(|list| list.iter().any(|e| e == epoch))
                {
                    return Err(AppError::internal("忽略已结束统计周期的快照"));
                }
            }
        }

        self.instance = Some(instance);
        self.registry = parse_u64(page.get("registry_revision")).map(|v| v.to_string());
        self.auto_watch_endpoints(scopes);

        let mut next_rows: HashMap<String, ObservedRow> = HashMap::with_capacity(scopes.len());
        let mut next_order: Vec<String> = Vec::with_capacity(scopes.len());

        for snap in scopes {
            let Some(key) = snap.get("scope").and_then(scope_key) else {
                continue;
            };
            let retired_prev_epoch = self.rows.get(&key).and_then(|p| {
                let next_epoch = parse_opt_str(snap.get("stats_epoch"))?;
                let prev_epoch = parse_opt_str(p.snapshot.get("stats_epoch"))?;
                (prev_epoch != next_epoch).then(|| prev_epoch.to_string())
            });
            if let Some(prev_epoch) = retired_prev_epoch {
                self.retire_epoch(&key, prev_epoch);
            }
            let prev = self.rows.get(&key);
            let same = prev.is_some_and(|p| same_period(&p.snapshot, snap));
            let next_mono = parse_u64(snap.get("sampled_at_monotonic_ns")).unwrap_or(0);
            let prev_mono = prev
                .and_then(|p| parse_u64(p.snapshot.get("sampled_at_monotonic_ns")))
                .unwrap_or(0);
            let row = if same && prev.is_some_and(|p| p.baseline_valid) && next_mono <= prev_mono {
                prev.unwrap().clone()
            } else {
                observe_snapshot(prev, snap.clone(), self.watched_set.contains(&key), now_ms)
            };
            next_rows.insert(key.clone(), row);
            next_order.push(key);
        }

        self.retired_epochs.retain(|k, _| next_rows.contains_key(k));
        // Watched scopes are bounded by `update_watched`. A transient absence
        // from one inventory page must not permanently lose watch status.
        self.rows = next_rows;
        self.order = next_order;
        self.last_query_ms = now_ms;
        self.stale = false;
        self.error = None;
        Ok(())
    }

    /// Returns `(changed, needs_recovery_sync, rediscover_needed)`.
    fn apply_sample_batch(&mut self, snapshots: &[Value], now_ms: u64) -> (bool, bool, bool) {
        if snapshots.is_empty() {
            return (false, false, false);
        }
        let host_ok = discovery_host_supported(self.discovery.as_ref());
        let mut changed = false;
        for snap in snapshots {
            let is_host = snap
                .get("scope")
                .and_then(|s| s.get("kind"))
                .and_then(Value::as_str)
                == Some("host_interface");
            if is_host && !host_ok {
                continue;
            }
            let Some(key) = snap.get("scope").and_then(scope_key) else {
                continue;
            };
            if let Some(epoch) = parse_opt_str(snap.get("stats_epoch")) {
                if self
                    .retired_epochs
                    .get(&key)
                    .is_some_and(|list| list.iter().any(|e| e == epoch))
                {
                    continue;
                }
            }
            let Some(prev) = self.rows.get(&key) else {
                // Unknown scope arrived via event -> recover inventory.
                return (changed, true, true);
            };
            if !same_period(&prev.snapshot, snap) {
                return (changed, true, true);
            }
            let next_mono = parse_u64(snap.get("sampled_at_monotonic_ns")).unwrap_or(0);
            let prev_mono = parse_u64(prev.snapshot.get("sampled_at_monotonic_ns")).unwrap_or(0);
            if next_mono <= prev_mono {
                continue;
            }
            let retain = self.watched_set.contains(&key);
            let updated = observe_snapshot(Some(prev), snap.clone(), retain, now_ms);
            self.rows.insert(key, updated);
            changed = true;
        }
        (changed, false, false)
    }

    fn apply_kernel_event_inner(
        &mut self,
        event_type: &str,
        data: &Value,
        now_ms: u64,
    ) -> (bool, bool, bool) {
        if self.discovery.is_some() && !discovery_supported(self.discovery.as_ref()) {
            return (false, false, false);
        }
        let Some(instance) = parse_opt_str(data.get("core_instance_id")) else {
            return (false, false, false);
        };
        if self.retired_instances.iter().any(|id| id == instance) {
            return (false, false, false);
        }
        if self.instance.as_deref() != Some(instance) {
            self.invalidate_all();
            self.pending_recovery = true;
            self.pending_rediscover = true;
            return (true, true, true);
        }

        let is_reset = event_type == "traffic.reset";
        if !is_reset {
            let incoming_rev = parse_u64(data.get("registry_revision"));
            let current_rev = self.registry.as_deref().and_then(|s| s.parse::<u64>().ok());
            if incoming_rev != current_rev {
                if let (Some(inc), Some(cur)) = (incoming_rev, current_rev) {
                    if inc < cur {
                        return (false, false, false);
                    }
                }
                if !self.stale {
                    self.revision = self.revision.wrapping_add(1);
                    self.stale = true;
                }
                self.pending_recovery = true;
                self.pending_rediscover = true;
                return (true, true, true);
            }
        }

        let Some(snapshots) = data
            .get(if is_reset { "snapshots" } else { "scopes" })
            .and_then(Value::as_array)
        else {
            return (false, false, false);
        };

        if self.in_flight || self.resetting || self.stale {
            for snap in snapshots {
                if let Some(key) = snap.get("scope").and_then(scope_key) {
                    if self.buffered_events.len() < MAX_BUFFERED_EVENTS {
                        self.buffered_events.insert(key, snap.clone());
                    } else {
                        self.pending_recovery = true;
                    }
                }
            }
            return (false, false, false);
        }

        let (changed, needs_recover, rediscover) = self.apply_sample_batch(snapshots, now_ms);
        if needs_recover {
            self.invalidate_all();
            self.pending_recovery = true;
            self.pending_rediscover = self.pending_rediscover || rediscover;
            return (true, true, rediscover);
        }
        (changed, false, false)
    }
}

fn emit_view_if_active(app: &AppHandle, force: bool) {
    let payload = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        if !guard.active {
            guard.dirty_emit = false;
            return;
        }
        let now = Instant::now();
        if !force {
            if let Some(last) = guard.last_emit_at {
                if now.duration_since(last) < SAMPLE_EMIT_MIN_INTERVAL {
                    guard.dirty_emit = true;
                    return;
                }
            }
        }
        guard.last_emit_at = Some(now);
        guard.dirty_emit = false;
        guard.snapshot_payload()
    };
    let _ = app.emit(TRAFFIC_VIEW_EVENT, payload);
}

fn spawn_sync(app: &AppHandle, rediscover: bool) {
    let (revision, effective_rediscover, cancelled) = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        if guard.resetting || guard.in_flight {
            guard.pending_recovery = true;
            guard.pending_rediscover = guard.pending_rediscover || rediscover;
            return;
        }
        let effective_rediscover = rediscover || guard.pending_rediscover;
        guard.pending_recovery = false;
        guard.pending_rediscover = false;
        guard.in_flight = true;
        guard.loading = true;
        guard.last_attempt_ms = common::now_unix_ms();
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        guard.cancel_sync = Some(cancel);
        (guard.revision, effective_rediscover, cancelled)
    };
    emit_view_if_active(app, true);

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            biased;
            _ = cancelled => {
                let follow_up = store().lock().ok().and_then(|mut guard| finish_sync_finally(&mut guard));
                if let Some(rediscover) = follow_up {
                    spawn_sync(&app_handle, rediscover);
                }
            }
            _ = run_sync_task(&app_handle, revision, effective_rediscover) => {}
        }
    });
}

async fn fetch_full_inventory(
    options: CoreIpcOptions,
    limit: usize,
    include_host: bool,
) -> AppResult<Value> {
    let limit = limit.clamp(1, 64);
    for _round in 0..MAX_CONFLICT_ROUNDS {
        let mut scopes: Vec<Value> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut offset: usize = 0;
        let mut first_page: Option<Value> = None;
        let mut expected_instance: Option<String> = None;
        let mut expected_registry: Option<String> = None;
        let mut conflict = false;

        for _page_idx in 0..MAX_PAGES_PER_ROUND {
            let input = ListInput {
                offset,
                limit: Some(limit),
                scopes: Vec::new(),
                include_host_interfaces: include_host,
                expected_core_instance_id: expected_instance.clone(),
                expected_registry_revision: expected_registry.clone(),
            };
            match traffic_observation::page(input, options.clone()).await {
                Ok(page) => {
                    if first_page.is_none() {
                        expected_instance =
                            parse_opt_str(page.get("core_instance_id")).map(str::to_string);
                        expected_registry =
                            parse_u64(page.get("registry_revision")).map(|v| v.to_string());
                        first_page = Some(page.clone());
                    }
                    if let Some(items) = page.get("scopes").and_then(Value::as_array) {
                        for item in items {
                            if let Some(key) = item.get("scope").and_then(scope_key) {
                                if seen.insert(key) {
                                    scopes.push(item.clone());
                                }
                            }
                        }
                    }
                    match page.get("next_offset").and_then(Value::as_u64) {
                        Some(next) if (next as usize) > offset => {
                            offset = next as usize;
                        }
                        _ => {
                            let mut combined = first_page.unwrap_or(page);
                            combined["scopes"] = Value::Array(scopes);
                            combined["total"] =
                                json!(combined["scopes"].as_array().map(|a| a.len()).unwrap_or(0));
                            combined["next_offset"] = Value::Null;
                            return Ok(combined);
                        }
                    }
                }
                Err(err) if err.code == "conflict" && expected_instance.is_some() => {
                    conflict = true;
                    break;
                }
                Err(err) => return Err(err),
            }
        }
        if !conflict {
            break;
        }
    }
    Err(AppError::internal("统计范围目录持续变化，请稍后刷新"))
}

async fn run_sync_task(app: &AppHandle, revision: u64, rediscover: bool) -> AppResult<()> {
    let options = match ipc_options(app) {
        Ok(opts) => opts,
        Err(err) => {
            finish_sync_error(app, revision, rediscover, err);
            return Ok(());
        }
    };

    let need_discover = {
        let Ok(guard) = store().lock() else {
            return Ok(());
        };
        rediscover || guard.discovery.is_none()
    };

    if need_discover {
        match traffic_observation::discover(options.clone()).await {
            Ok(mut discovery) => {
                let Ok(mut guard) = store().lock() else {
                    return Ok(());
                };
                if guard.revision != revision {
                    let next = finish_sync_finally(&mut guard);
                    drop(guard);
                    if let Some(rediscover) = next {
                        spawn_sync(app, rediscover);
                    }
                    return Ok(());
                }
                if guard.permission_denied {
                    discovery["admin"] = json!(false);
                }
                guard.streaming =
                    guard.subscribed && discovery_sampling_supported(Some(&discovery));
                guard.discovery = Some(discovery);
            }
            Err(err) => {
                finish_sync_error(app, revision, rediscover, err);
                return Ok(());
            }
        }
    }

    let (is_supported, max_page_size, include_host) = {
        let Ok(mut guard) = store().lock() else {
            return Ok(());
        };
        if guard.revision != revision {
            let next = finish_sync_finally(&mut guard);
            drop(guard);
            if let Some(rediscover) = next {
                spawn_sync(app, rediscover);
            }
            return Ok(());
        }
        if !discovery_supported(guard.discovery.as_ref()) {
            guard.rows.clear();
            guard.order.clear();
            guard.stale = false;
            guard.error = None;
            finish_sync_finally(&mut guard);
            drop(guard);
            emit_view_if_active(app, true);
            return Ok(());
        }
        let max_size = guard
            .discovery
            .as_ref()
            .and_then(|d| d.get("capabilities"))
            .and_then(|c| c.get("trafficStatistics"))
            .and_then(|t| t.get("maximum_page_size"))
            .and_then(Value::as_u64)
            .unwrap_or(64) as usize;
        let host = discovery_host_supported(guard.discovery.as_ref());
        (true, max_size, host)
    };

    if !is_supported {
        return Ok(());
    }

    match fetch_full_inventory(options, max_page_size, include_host).await {
        Ok(page) => {
            let now_ms = common::now_unix_ms();
            let follow_up = {
                let Ok(mut guard) = store().lock() else {
                    return Ok(());
                };
                if guard.revision == revision {
                    if let Err(err) = guard.accept_inventory(page, now_ms) {
                        guard.invalidate_all();
                        guard.error = Some(serde_json::to_value(&err).unwrap_or_else(
                            |_| json!({ "code": err.code, "message": err.message }),
                        ));
                    }
                }
                finish_sync_finally(&mut guard)
            };
            emit_view_if_active(app, true);
            if let Some(next_rediscover) = follow_up {
                spawn_sync(app, next_rediscover);
            }
        }
        Err(err) => {
            finish_sync_error(app, revision, rediscover, err);
        }
    }
    Ok(())
}

fn finish_sync_error(app: &AppHandle, revision: u64, rediscover: bool, err: AppError) {
    let follow_up = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        if guard.revision == revision {
            guard.invalidate_all();
            let is_unsupported = err.code == "unsupported";
            guard.error = Some(
                serde_json::to_value(&err)
                    .unwrap_or_else(|_| json!({ "code": err.code, "message": err.message })),
            );
            if is_unsupported {
                guard.discovery = None;
                guard.streaming = false;
                if !rediscover {
                    guard.pending_recovery = true;
                    guard.pending_rediscover = true;
                }
            }
        }
        finish_sync_finally(&mut guard)
    };
    emit_view_if_active(app, true);
    if let Some(next_rediscover) = follow_up {
        spawn_sync(app, next_rediscover);
    }
}

fn finish_sync_finally(guard: &mut TrafficAggregatorInner) -> Option<bool> {
    guard.cancel_sync = None;
    guard.in_flight = false;
    guard.loading = false;
    if !guard.subscribed && !guard.active {
        return None;
    }
    if guard.engaged && guard.pending_recovery && !guard.resetting {
        let next_rediscover = guard.pending_rediscover;
        guard.pending_recovery = false;
        guard.pending_rediscover = false;
        return Some(next_rediscover);
    }
    if !guard.stale && !guard.resetting && !guard.buffered_events.is_empty() {
        let buffered: Vec<Value> = guard.buffered_events.drain().map(|(_, v)| v).collect();
        let now_ms = common::now_unix_ms();
        let (_, needs_recover, rediscover) = guard.apply_sample_batch(&buffered, now_ms);
        if needs_recover && guard.engaged {
            guard.invalidate_all();
            return Some(rediscover);
        }
    }
    None
}

// ── Public lifecycle hooks called by `gui_events.rs` ─────────────────────────

impl TrafficAggregatorInner {
    fn note_stream_status_inner(&mut self, status: &str) -> (bool, bool) {
        let subscribed = status == "subscribed";
        if subscribed {
            // Engage background sampling as soon as the kernel event stream is
            // live so endpoint curves already carry recent history before the
            // user ever opens the Endpoints menu. `active` stays false until a
            // UI consumer subscribes, so no WebView events are emitted in the
            // background.
            self.engaged = true;
        }
        let streaming = subscribed && discovery_sampling_supported(self.discovery.as_ref());
        let changed = subscribed != self.subscribed || streaming != self.streaming;
        self.subscribed = subscribed;
        self.streaming = streaming;
        if changed || matches!(status, "reconnecting" | "subscribed" | "stopped" | "error") {
            self.invalidate_all();
            // The old inventory and its buffered samples belong to the old
            // stream. The single-flight slot is released by the task itself.
            self.cancel_sync.take();
            self.buffered_events.clear();
            self.pending_recovery = subscribed;
            self.pending_rediscover = subscribed;
            (self.engaged && !self.resetting && subscribed, true)
        } else {
            (false, false)
        }
    }

    fn should_skip_background_tick(&self) -> bool {
        !self.engaged || self.resetting || self.in_flight || (!self.active && !self.subscribed)
    }
}

pub fn note_stream_status(app: &AppHandle, status: &str) {
    let (should_sync, rediscover) = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        guard.note_stream_status_inner(status)
    };
    emit_view_if_active(app, true);
    if should_sync {
        spawn_sync(app, rediscover);
    }
}

pub(crate) fn stop_stream() {
    if let Ok(mut guard) = store().lock() {
        guard.note_stream_status_inner("stopped");
    }
}

pub fn apply_kernel_event(app: &AppHandle, event_type: &str, data: &Value) {
    let now_ms = common::now_unix_ms();
    let (changed, needs_sync, rediscover, is_reset) = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        let (changed, needs_sync, rediscover) =
            guard.apply_kernel_event_inner(event_type, data, now_ms);
        (
            changed,
            needs_sync && guard.engaged && !guard.resetting,
            rediscover,
            event_type == "traffic.reset",
        )
    };
    if changed {
        emit_view_if_active(app, is_reset || needs_sync);
    }
    if needs_sync {
        spawn_sync(app, rediscover);
    }
}

/// Called periodically (~1s) from `gui_events.rs`'s existing event loop.
/// Handles coalesced delayed emits, query-only polling, and watched-scope
/// staleness checks in Rust with zero JS timers.
pub fn tick(app: &AppHandle) {
    let now_ms = common::now_unix_ms();
    let (emit_force, sync_rediscover) = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        if guard.should_skip_background_tick() {
            return;
        }
        let mut force_emit = guard.dirty_emit;
        if !discovery_supported(guard.discovery.as_ref()) {
            if !guard.active {
                return;
            }
            let interval = if guard.discovery.is_some() {
                30_000
            } else {
                3_000
            };
            if now_ms.saturating_sub(guard.last_attempt_ms) >= interval {
                return_sync(&mut guard, true);
                drop(guard);
                spawn_sync(app, true);
                return;
            }
            if force_emit {
                drop(guard);
                emit_view_if_active(app, true);
            }
            return;
        }

        let ts = guard
            .discovery
            .as_ref()
            .and_then(|d| d.get("capabilities"))
            .and_then(|c| c.get("trafficStatistics"));
        let sample_page_size = ts
            .and_then(|v| v.get("sample_page_size"))
            .and_then(Value::as_u64)
            .unwrap_or(64)
            .max(1);
        let sample_interval_ms = ts
            .and_then(|v| v.get("sample_interval_ms"))
            .and_then(Value::as_u64)
            .unwrap_or(1000)
            .max(1000);
        let total_scopes = guard.order.len().max(1) as u64;
        let round_ms = total_scopes.div_ceil(sample_page_size) * sample_interval_ms;
        let stale_after = (round_ms * 3).max(10_000);

        let check_keys: Vec<String> = if !guard.watched.is_empty() {
            guard
                .order
                .iter()
                .filter(|k| guard.watched_set.contains(*k))
                .cloned()
                .collect()
        } else {
            guard.order.clone()
        };

        let stale_keys: Vec<String> = if guard.streaming {
            check_keys
                .iter()
                .filter(|k| {
                    guard
                        .rows
                        .get(*k)
                        .is_some_and(|r| now_ms.saturating_sub(r.seen_at) > stale_after)
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        if !stale_keys.is_empty() {
            for key in &stale_keys {
                if let Some(row) = guard.rows.get_mut(key) {
                    rebaseline_row(row);
                }
            }
            guard.stale = stale_keys.len() == check_keys.len();
            force_emit = true;
        }

        let reconcile_interval = if guard.streaming { 120_000 } else { 3_000 };
        let should_refresh = (!stale_keys.is_empty()
            || now_ms.saturating_sub(guard.last_query_ms) >= reconcile_interval)
            && now_ms.saturating_sub(guard.last_attempt_ms) >= 3_000;

        (force_emit, if should_refresh { Some(false) } else { None })
    };

    if emit_force {
        emit_view_if_active(app, true);
    }
    if let Some(rediscover) = sync_rediscover {
        spawn_sync(app, rediscover);
    }
}

fn return_sync(_guard: &mut TrafficAggregatorInner, _rediscover: bool) {}

// ── Tauri command entrypoints ────────────────────────────────────────────────

pub fn subscribe_view(
    app: &AppHandle,
    active: bool,
    watched_keys: Vec<String>,
) -> AppResult<TrafficViewPayload> {
    let (payload, needs_sync, rediscover) = {
        let Ok(mut guard) = store().lock() else {
            return Err(AppError::internal("traffic aggregator lock poisoned"));
        };
        let was_active = guard.active;
        guard.active = active;
        if active {
            guard.engaged = true;
            guard.update_watched(watched_keys);
        } else {
            guard.dirty_emit = false;
        }
        let needs_sync = active
            && !guard.in_flight
            && !guard.resetting
            && (!was_active
                && (guard.discovery.is_none()
                    || guard.stale
                    || guard.rows.is_empty()
                    || guard.pending_recovery));
        let rediscover = guard.discovery.is_none() || guard.pending_rediscover;
        if needs_sync {
            guard.pending_recovery = false;
            guard.pending_rediscover = false;
        }
        (guard.snapshot_payload(), needs_sync, rediscover)
    };
    if needs_sync {
        spawn_sync(app, rediscover);
    }
    Ok(payload)
}

pub fn refresh_view(app: &AppHandle, rediscover: bool) -> AppResult<TrafficViewPayload> {
    let payload = {
        let Ok(guard) = store().lock() else {
            return Err(AppError::internal("traffic aggregator lock poisoned"));
        };
        guard.snapshot_payload()
    };
    spawn_sync(app, rediscover);
    Ok(payload)
}

pub async fn reset_view(
    app: &AppHandle,
    input: ResetInput,
    options: CoreIpcOptions,
) -> AppResult<TrafficViewPayload> {
    let target_keys: Vec<String> = input
        .targets
        .iter()
        .filter_map(|t| scope_key(&t.scope.wire()))
        .collect();
    {
        let Ok(mut guard) = store().lock() else {
            return Err(AppError::internal("traffic aggregator lock poisoned"));
        };
        if guard.resetting || guard.in_flight {
            return Ok(guard.snapshot_payload());
        }
        guard.resetting = true;
        guard.result = None;
        guard.error = None;
        guard.revision = guard.revision.wrapping_add(1);
    }
    emit_view_if_active(app, true);

    let outcome = traffic_observation::reset(input, options).await;
    let now_ms = common::now_unix_ms();

    let payload = {
        let Ok(mut guard) = store().lock() else {
            return Err(AppError::internal("traffic aggregator lock poisoned"));
        };
        match outcome {
            Ok(receipt) => {
                if let Some(snapshots) = receipt.get("snapshots").and_then(Value::as_array) {
                    for snap in snapshots {
                        if let Some(key) = snap.get("scope").and_then(scope_key) {
                            if let Some(prev_epoch) = guard
                                .rows
                                .get(&key)
                                .and_then(|r| parse_opt_str(r.snapshot.get("stats_epoch")))
                                .map(str::to_string)
                            {
                                guard.retire_epoch(&key, prev_epoch);
                            }
                            let retain = guard.watched_set.contains(&key);
                            let fresh = observe_snapshot(None, snap.clone(), retain, now_ms);
                            guard.rows.insert(key, fresh);
                        }
                    }
                    guard.result = Some(format!("已清空 {} 个统计范围", snapshots.len()));
                }
            }
            Err(err) => {
                if err.code == "permission_denied" {
                    guard.permission_denied = true;
                    if let Some(disc) = guard.discovery.as_mut() {
                        disc["admin"] = json!(false);
                    }
                }
                for key in &target_keys {
                    if let Some(row) = guard.rows.get_mut(key) {
                        rebaseline_row(row);
                    }
                }
                let reason = match err.code {
                    "permission_denied" => Some("权限不足，无法清空统计"),
                    "conflict" => Some("统计实例、周期或版本已变化，请重新选择"),
                    "not_found" => Some("所选统计范围已不存在"),
                    "invalid_argument" => Some("清空请求不适用于当前统计范围"),
                    "unsupported" => Some("当前内核不支持此统计清空操作"),
                    _ => None,
                };
                guard.stale = true;
                guard.error = Some(
                    serde_json::to_value(&err)
                        .unwrap_or_else(|_| json!({ "code": err.code, "message": err.message })),
                );
                guard.result = Some(match reason {
                    Some(r) => format!("{r}。正在查询当前统计，不会自动重试。"),
                    None => "清空未获确认，正在查询当前统计。不会自动重试。".to_string(),
                });
            }
        }
        guard.buffered_events.clear();
        guard.resetting = false;
        guard.pending_recovery = false;
        guard.snapshot_payload()
    };

    emit_view_if_active(app, true);
    spawn_sync(app, false);
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot(
        scope: Value,
        mono_ns: u64,
        unix_ms: u64,
        down: u64,
        up: u64,
        epoch: &str,
    ) -> Value {
        json!({
            "scope": scope,
            "core_instance_id": "core-1",
            "generation": "1",
            "stats_epoch": epoch,
            "epoch_started_at_unix_ms": "1000",
            "capture_started_at_unix_ms": "1000",
            "sampled_at_monotonic_ns": mono_ns.to_string(),
            "sampled_at_unix_ms": unix_ms.to_string(),
            "planes": [{
                "plane": "flow",
                "accounting_basis": "logical",
                "source_roles": ["outbound"],
                "counters": {
                    "bytes_down": down.to_string(),
                    "bytes_up": up.to_string()
                },
                "available_metrics": ["bytes_down", "bytes_up"],
                "resettable_metrics": ["bytes_down", "bytes_up"]
            }],
            "activity": {
                "active_stream_flows": "2",
                "active_datagram_flows": "1",
                "active_packet_routes": "0"
            },
            "reset_policy": "all_available_cumulative_no_cascade"
        })
    }

    fn supported_discovery() -> Value {
        json!({
            "supported": true,
            "transport": "ipc",
            "admin": true,
            "capabilities": {
                "available": true,
                "features": [
                    "traffic_observation_v1",
                    "traffic_scopes_sampling_v1",
                    "traffic_host_interface_statistics_v1"
                ],
                "contracts": {
                    "capabilities": { "current": 1, "minimumSupported": 1 }
                },
                "trafficStatistics": {
                    "contract_version": 1,
                    "queries": ["traffic_stat", "traffic_stats"],
                    "events": ["stats.scopes_sampled", "stats.reset"],
                    "automatic_sampling": true,
                    "sample_interval_ms": 1000,
                    "sample_page_size": 64,
                    "maximum_page_size": 64,
                    "host_interface_sampling": true
                }
            }
        })
    }

    #[test]
    fn computes_exact_u128_rates_and_retains_history_only_for_watched_scopes() {
        let scope = json!({ "kind": "endpoint", "endpoint_id": "MacHome" });
        let key = scope_key(&scope).unwrap();
        let s1 = sample_snapshot(scope.clone(), 1_000_000_000, 10_000, 1000, 500, "ep-1");
        let s2 = sample_snapshot(scope.clone(), 3_000_000_000, 12_000, 5000, 1500, "ep-1");

        let r1 = observe_snapshot(None, s1, true, 10_000);
        assert_eq!(r1.points.len(), 1);
        assert_eq!(r1.points[0].gap_reason, Some("baseline"));

        let r2 = observe_snapshot(Some(&r1), s2, true, 12_000);
        assert_eq!(r2.points.len(), 2);
        assert_eq!(r2.points[1].gap_reason, None);
        assert_eq!(
            r2.rates.get("flow.bytes_down").copied().flatten(),
            Some(2000.0)
        );
        assert_eq!(
            r2.rates.get("flow.bytes_up").copied().flatten(),
            Some(500.0)
        );

        // Unwatched scope retains zero history points.
        let r_unwatched = observe_snapshot(Some(&r1), r2.snapshot.clone(), false, 12_000);
        assert!(r_unwatched.points.is_empty());
        assert_eq!(key, r#"["endpoint","MacHome"]"#);
    }

    #[test]
    fn continuous_sample_events_never_rebaseline_without_real_gap() {
        let mut inner = TrafficAggregatorInner::default();
        inner.discovery = Some(supported_discovery());
        inner.active = true;
        inner.subscribed = true;
        inner.streaming = true;

        let scope = json!({ "kind": "endpoint", "endpoint_id": "MacHome" });
        let key = scope_key(&scope).unwrap();
        inner.update_watched(vec![key.clone()]);

        let init_page = json!({
            "core_instance_id": "core-1",
            "registry_revision": "10",
            "sampled_at_unix_ms": "10000",
            "scopes": [sample_snapshot(scope.clone(), 1_000_000_000, 10_000, 1000, 200, "ep-1")],
            "total": 1,
            "next_offset": null
        });
        inner.accept_inventory(init_page, 10_000).unwrap();

        // Simulate two consecutive scopes_sampled events (even if unrelated connection/DNS events
        // were filtered in gui_events.rs between them).
        let ev1 = json!({
            "core_instance_id": "core-1",
            "registry_revision": "10",
            "sampled_at_unix_ms": "12000",
            "scopes": [sample_snapshot(scope.clone(), 3_000_000_000, 12_000, 5000, 600, "ep-1")],
            "total": 1,
            "next_offset": null
        });
        let (changed1, sync1, _) =
            inner.apply_kernel_event_inner("traffic.scopesSampled", &ev1, 12_000);
        assert!(changed1);
        assert!(!sync1);

        let ev2 = json!({
            "core_instance_id": "core-1",
            "registry_revision": "10",
            "sampled_at_unix_ms": "14000",
            "scopes": [sample_snapshot(scope.clone(), 5_000_000_000, 14_000, 9000, 1000, "ep-1")],
            "total": 1,
            "next_offset": null
        });
        let (changed2, sync2, _) =
            inner.apply_kernel_event_inner("traffic.scopesSampled", &ev2, 14_000);
        assert!(changed2);
        assert!(!sync2);

        let row = inner.rows.get(&key).unwrap();
        assert_eq!(row.points.len(), 3);
        assert!(row.points[1].gap_reason.is_none());
        assert!(row.points[2].gap_reason.is_none());
        assert_eq!(
            row.rates.get("flow.bytes_down").copied().flatten(),
            Some(2000.0)
        );
    }

    #[test]
    fn older_registry_revision_event_is_ignored_without_triggering_recovery() {
        let mut inner = TrafficAggregatorInner::default();
        inner.discovery = Some(supported_discovery());
        let scope = json!({ "kind": "global" });
        let init_page = json!({
            "core_instance_id": "core-1",
            "registry_revision": "5",
            "sampled_at_unix_ms": "10000",
            "scopes": [sample_snapshot(scope.clone(), 1_000_000_000, 10_000, 1000, 200, "ep-1")],
            "total": 1,
            "next_offset": null
        });
        inner.accept_inventory(init_page, 10_000).unwrap();

        let old_ev = json!({
            "core_instance_id": "core-1",
            "registry_revision": "4",
            "sampled_at_unix_ms": "11000",
            "scopes": [sample_snapshot(scope, 2_000_000_000, 11_000, 2000, 400, "ep-1")],
            "total": 1,
            "next_offset": null
        });
        let (changed, sync, _) =
            inner.apply_kernel_event_inner("traffic.scopesSampled", &old_ev, 11_000);
        assert!(!changed);
        assert!(!sync);
        assert!(!inner.stale);
    }

    #[test]
    fn hidden_page_keeps_host_sampling_and_preserves_peak_history_across_tabs() {
        let scope = json!({ "kind": "endpoint", "endpoint_id": "wg-a" });
        let key = scope_key(&scope).unwrap();
        let mut inner = TrafficAggregatorInner::default();
        inner.discovery = Some(supported_discovery());
        inner.active = true;
        inner.engaged = true;
        inner.subscribed = true;
        inner.streaming = true;
        inner.update_watched(vec![key.clone()]);

        let page = |mono_ns: u64, t: u64, down: u64, up: u64| {
            json!({
                "core_instance_id": "core-1",
                "registry_revision": "10",
                "sampled_at_unix_ms": t.to_string(),
                "scopes": [sample_snapshot(scope.clone(), mono_ns, t, down, up, "ep-1")],
                "total": 1,
                "next_offset": null
            })
        };
        let event = |mono_ns: u64, t: u64, down: u64, up: u64| {
            json!({
                "core_instance_id": "core-1",
                "registry_revision": "10",
                "scopes": [sample_snapshot(scope.clone(), mono_ns, t, down, up, "ep-1")]
            })
        };

        inner
            .accept_inventory(page(1_000_000_000, 10_000, 1_000, 500), 10_000)
            .unwrap();
        let (changed, _, _) = inner.apply_kernel_event_inner(
            "traffic.scopesSampled",
            &event(3_000_000_000, 12_000, 5_000, 600),
            12_000,
        );
        assert!(changed);
        let peak_at = inner.rows[&key].points.back().unwrap().at;
        assert_eq!(
            inner.rows[&key].points.back().unwrap().values["flow.bytes_down"],
            Some(2000.0)
        );

        // UI leaves the endpoint page: Rust subscription becomes inactive but
        // host-owned sampling stays engaged.
        inner.active = false;
        inner.dirty_emit = false;
        assert_eq!(inner.snapshot_payload().rows[&key].points.len(), 2);

        // A stream resync invalidates baselines while hidden; samples continue
        // through the periodic query path / events without dropping history.
        inner.invalidate_all();
        let (changed, _, _) = inner.apply_kernel_event_inner(
            "traffic.scopesSampled",
            &event(5_000_000_000, 14_000, 5_000, 700),
            14_000,
        );
        assert!(
            !changed,
            "stale state buffers events instead of applying them"
        );
        assert!(!inner.rows[&key].points.is_empty());

        // Returning to the page: activation restores watch scope and the
        // first frame already carries the previous non-zero peak.
        inner.active = true;
        inner.update_watched(vec![key.clone()]);
        let first_frame = inner.snapshot_payload();
        assert!(first_frame.rows[&key]
            .points
            .iter()
            .any(|p| p.at == peak_at && p.values["flow.bytes_down"] == Some(2000.0)));

        // The refresh inventory and next sample continue the same window.
        inner
            .accept_inventory(page(7_000_000_000, 16_000, 6_000, 800), 16_000)
            .unwrap();
        let (changed, _, _) = inner.apply_kernel_event_inner(
            "traffic.scopesSampled",
            &event(9_000_000_000, 18_000, 7_000, 900),
            18_000,
        );
        assert!(changed);
        let row = &inner.rows[&key];
        assert!(row
            .points
            .iter()
            .any(|p| p.at == peak_at && p.values["flow.bytes_down"] == Some(2000.0)));
        assert_eq!(row.points.back().unwrap().at, 18_000);
        assert!(row.points.len() >= 3);
    }

    #[test]
    fn background_stream_initializes_and_retains_endpoint_history_before_first_visit() {
        let global_scope = json!({ "kind": "global" });
        let endpoint_scope = json!({ "kind": "endpoint", "endpoint_id": "wg-bg" });
        let global_key = scope_key(&global_scope).unwrap();
        let endpoint_key = scope_key(&endpoint_scope).unwrap();

        let mut inner = TrafficAggregatorInner::default();
        assert!(!inner.active);
        assert!(!inner.engaged);
        assert!(inner.watched.is_empty());

        // Kernel event stream becomes subscribed while the user has never
        // opened the Endpoints tab (`active` remains false).
        let (should_sync, rediscover) = inner.note_stream_status_inner("subscribed");
        assert!(should_sync);
        assert!(rediscover);
        assert!(inner.engaged);
        assert!(!inner.active);
        assert!(inner.subscribed);

        // Initial background sync discovers support and ingests inventory.
        inner.discovery = Some(supported_discovery());
        inner.streaming = true;
        let init_page = json!({
            "core_instance_id": "core-1",
            "registry_revision": "10",
            "sampled_at_unix_ms": "10000",
            "scopes": [
                sample_snapshot(global_scope.clone(), 1_000_000_000, 10_000, 1_000, 500, "ep-g"),
                sample_snapshot(endpoint_scope.clone(), 1_000_000_000, 10_000, 1_000, 500, "ep-1")
            ],
            "total": 2,
            "next_offset": null
        });
        inner.accept_inventory(init_page, 10_000).unwrap();
        assert!(inner.watched_set.contains(&endpoint_key));
        assert!(!inner.watched_set.contains(&global_key));

        // Background samples arrive while the Endpoints tab is still unopened.
        let ev1 = json!({
            "core_instance_id": "core-1",
            "registry_revision": "10",
            "scopes": [
                sample_snapshot(global_scope.clone(), 3_000_000_000, 12_000, 3_000, 700, "ep-g"),
                sample_snapshot(endpoint_scope.clone(), 3_000_000_000, 12_000, 5_000, 1_500, "ep-1")
            ]
        });
        let (changed1, sync1, _) =
            inner.apply_kernel_event_inner("traffic.scopesSampled", &ev1, 12_000);
        assert!(changed1);
        assert!(!sync1);

        let ev2 = json!({
            "core_instance_id": "core-1",
            "registry_revision": "10",
            "scopes": [
                sample_snapshot(global_scope, 5_000_000_000, 14_000, 4_000, 800, "ep-g"),
                sample_snapshot(endpoint_scope.clone(), 5_000_000_000, 14_000, 6_000, 1_700, "ep-1")
            ]
        });
        let (changed2, sync2, _) =
            inner.apply_kernel_event_inner("traffic.scopesSampled", &ev2, 14_000);
        assert!(changed2);
        assert!(!sync2);

        // Only endpoint scopes retain background points; global remains unwatched.
        assert_eq!(inner.rows[&endpoint_key].points.len(), 3);
        assert!(inner.rows[&global_key].points.is_empty());

        // User opens the Endpoints menu for the first time: EndpointsTab first
        // subscribes with an empty watched list before catalog loads.
        inner.active = true;
        inner.update_watched(Vec::new());
        let first_open = inner.snapshot_payload();
        assert_eq!(first_open.rows[&endpoint_key].points.len(), 3);
        assert_eq!(
            first_open.rows[&endpoint_key].points[1].values["flow.bytes_down"],
            Some(2000.0)
        );
        assert_eq!(
            first_open.rows[&endpoint_key].points[2].values["flow.bytes_down"],
            Some(500.0)
        );

        // Once NetworkEndpointsPanel watches the endpoint explicitly, subsequent
        // samples keep extending the same curve.
        inner.update_watched(vec![endpoint_key.clone()]);
        let ev3 = json!({
            "core_instance_id": "core-1",
            "registry_revision": "10",
            "scopes": [
                sample_snapshot(endpoint_scope, 7_000_000_000, 16_000, 8_000, 2_100, "ep-1")
            ]
        });
        let (changed3, sync3, _) =
            inner.apply_kernel_event_inner("traffic.scopesSampled", &ev3, 16_000);
        assert!(changed3);
        assert!(!sync3);
        assert_eq!(inner.rows[&endpoint_key].points.len(), 4);
        assert_eq!(
            inner.rows[&endpoint_key].points.back().unwrap().values["flow.bytes_down"],
            Some(1000.0)
        );
    }

    #[test]
    fn disconnect_cancels_inventory_without_a_zombie_follow_up() {
        let mut inner = TrafficAggregatorInner::default();
        inner.note_stream_status_inner("subscribed");
        let (cancel, mut cancelled) = tokio::sync::oneshot::channel();
        inner.cancel_sync = Some(cancel);
        inner.in_flight = true;
        inner.buffered_events.insert("old".into(), json!({}));
        let revision = inner.revision;
        inner.note_stream_status_inner("reconnecting");
        assert_ne!(inner.revision, revision);
        assert!(matches!(
            cancelled.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed)
        ));
        assert!(inner.buffered_events.is_empty());
        assert_eq!(finish_sync_finally(&mut inner), None);
        assert!(inner.should_skip_background_tick());
        inner.note_stream_status_inner("subscribed");
        assert_eq!(finish_sync_finally(&mut inner), Some(true));
        assert_eq!(finish_sync_finally(&mut inner), None);
    }

    #[test]
    fn tick_skips_background_polling_when_offline_and_inactive() {
        let mut inner = TrafficAggregatorInner::default();
        assert!(inner.should_skip_background_tick());

        inner.engaged = true;
        inner.active = false;
        inner.subscribed = false;
        assert!(inner.should_skip_background_tick());

        inner.subscribed = true;
        assert!(!inner.should_skip_background_tick());

        inner.subscribed = false;
        inner.active = true;
        assert!(!inner.should_skip_background_tick());
    }
}
