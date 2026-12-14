//! Host-side Overview observability aggregator and on-demand detail stream gate.
//!
//! Instead of forwarding every high-frequency `connection.*` and `dns.queryCompleted`
//! event across Tauri IPC to WebView2 when only the Overview tab is visible, this
//! service ingests raw kernel events in Rust (O(1) per event, zero JS main-thread
//! overhead) and emits a single compact `gui:overview-digest` (~1-2 KB) at most
//! once per second when data has changed.
//!
//! When the user opens the Connections tab or the full DNS history dialog, the
//! frontend enables the corresponding detail stream (`gui_set_detail_streams`) and
//! immediately receives an in-memory snapshot without an extra kernel IPC round-trip.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

use crate::events::emitter::emit_gui_event;
use crate::models::gui_core::{
    GuiConnection, GuiDnsQueryRecord, GuiEvent, GuiEventData, GuiEventPayload,
};
use crate::state::app_state::AppState;

pub const OVERVIEW_DIGEST_EVENT: &str = "gui:overview-digest";

const MAX_ACTIVE_FLOWS: usize = 500;
const MAX_CLOSED_FLOWS: usize = 500;
const MAX_DNS_RECORDS: usize = 100;
const MAX_DIGEST_DNS_RECENT: usize = 8;
const MAX_OUTBOUND_BUCKETS: usize = 4;
const MAX_TRAFFIC_RANK_ITEMS: usize = 5;
const DIGEST_FLUSH_INTERVAL: Duration = Duration::from_secs(1);

static CONNECTIONS_DETAIL_SUBSCRIBED: AtomicBool = AtomicBool::new(false);
static DNS_DETAIL_SUBSCRIBED: AtomicBool = AtomicBool::new(false);
static ACTIVE_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DigestBucket {
    pub key: String,
    pub label: String,
    pub count: usize,
    pub percent: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DigestDistribution {
    pub total: usize,
    pub buckets: Vec<DigestBucket>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DigestTrafficRankItem {
    pub label: String,
    pub bytes: u64,
    pub percent: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DigestTrafficRank {
    pub total_bytes: u64,
    pub items: Vec<DigestTrafficRankItem>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestDnsSummary {
    pub total: usize,
    pub buckets: Vec<DigestBucket>,
    pub recent: Vec<GuiDnsQueryRecord>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewObservabilityDigest {
    pub generation: u64,
    pub sampled_at_unix_ms: u64,
    pub active_connections: usize,
    pub outbound_distribution: DigestDistribution,
    pub top_hosts: DigestTrafficRank,
    pub top_processes: DigestTrafficRank,
    pub dns_summary: DigestDnsSummary,
}

#[derive(Clone, Debug)]
struct ClosedFlowSummary {
    flow_id: String,
    host: String,
    process: String,
    bytes: u64,
}

struct AggregatorInner {
    generation: u64,
    active_flows: HashMap<String, GuiConnection>,
    active_order: VecDeque<String>,
    closed_flows: VecDeque<ClosedFlowSummary>,
    recent_dns: VecDeque<GuiDnsQueryRecord>,
    dirty: bool,
    last_emitted_at: Option<Instant>,
}

impl Default for AggregatorInner {
    fn default() -> Self {
        Self {
            generation: 0,
            active_flows: HashMap::new(),
            active_order: VecDeque::new(),
            closed_flows: VecDeque::new(),
            recent_dns: VecDeque::new(),
            dirty: false,
            last_emitted_at: None,
        }
    }
}

static AGGREGATOR: OnceLock<Mutex<AggregatorInner>> = OnceLock::new();

fn store() -> &'static Mutex<AggregatorInner> {
    AGGREGATOR.get_or_init(|| Mutex::new(AggregatorInner::default()))
}

pub fn connections_detail_subscribed() -> bool {
    CONNECTIONS_DETAIL_SUBSCRIBED.load(Ordering::Relaxed)
}

pub fn dns_detail_subscribed() -> bool {
    DNS_DETAIL_SUBSCRIBED.load(Ordering::Relaxed)
}

/// Update whether the frontend currently has an active detail consumer for
/// per-connection deltas (ConnectionsTab) or per-DNS query events (DNS dialog).
///
/// Enabling `connections` immediately emits a single in-memory `connection.snapshot`
/// so ConnectionsTab hydrates instantaneously without a kernel IPC round-trip.
pub fn set_detail_streams(app: &AppHandle, connections: Option<bool>, dns: Option<bool>) {
    if let Some(enabled) = dns {
        DNS_DETAIL_SUBSCRIBED.store(enabled, Ordering::Relaxed);
    }
    if let Some(enabled) = connections {
        let prev = CONNECTIONS_DETAIL_SUBSCRIBED.swap(enabled, Ordering::Relaxed);
        if enabled && !prev {
            emit_cached_connection_snapshot(app);
        }
    }
}

fn emit_cached_connection_snapshot(app: &AppHandle) {
    let generation = ACTIVE_GENERATION.load(Ordering::Relaxed);
    if generation == 0 {
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        if !state.observations().is_current(generation) {
            return;
        }
    }
    let items = {
        let Ok(guard) = store().lock() else {
            return;
        };
        if guard.generation != generation {
            return;
        }
        guard
            .active_order
            .iter()
            .filter_map(|id| guard.active_flows.get(id).cloned())
            .collect::<Vec<_>>()
    };
    emit_gui_event(
        app,
        GuiEventPayload {
            generation,
            event: GuiEvent {
                event_type: "connection.snapshot".to_string(),
                source_event_type: "gui.overviewAggregatorHydrate".to_string(),
                event_id: None,
                sequence: None,
                sequence_exact: None,
                core_instance_id: None,
                occurred_at_unix_ms: Some(crate::services::common::now_unix_ms()),
                payload: GuiEventData::Connections(items),
            },
        },
    );
}

pub fn reset(app: Option<&AppHandle>, generation: u64) {
    ACTIVE_GENERATION.store(generation, Ordering::Relaxed);
    let digest = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        guard.generation = generation;
        guard.active_flows.clear();
        guard.active_order.clear();
        guard.closed_flows.clear();
        guard.recent_dns.clear();
        guard.dirty = false;
        guard.last_emitted_at = Some(Instant::now());
        build_digest_locked(&guard, crate::services::common::now_unix_ms())
    };
    if let Some(app) = app {
        let _ = app.emit(OVERVIEW_DIGEST_EVENT, digest);
    }
}

pub fn seed_connections(generation: u64, items: &[GuiConnection]) {
    ACTIVE_GENERATION.store(generation, Ordering::Relaxed);
    let Ok(mut guard) = store().lock() else {
        return;
    };
    ensure_generation(&mut guard, generation);
    guard.active_flows.clear();
    guard.active_order.clear();
    for item in items.iter().take(MAX_ACTIVE_FLOWS) {
        guard.active_order.push_back(item.flow_id.clone());
        guard
            .active_flows
            .insert(item.flow_id.clone(), item.clone());
    }
    guard.dirty = true;
}

pub fn apply_connection_event(generation: u64, event_type: &str, item: &GuiConnection) {
    ACTIVE_GENERATION.store(generation, Ordering::Relaxed);
    let Ok(mut guard) = store().lock() else {
        return;
    };
    ensure_generation(&mut guard, generation);
    match event_type {
        "connection.closed" => {
            let removed = guard.active_flows.remove(&item.flow_id);
            if removed.is_some() {
                guard.active_order.retain(|id| id != &item.flow_id);
            }
            let bytes = item.bytes_up.saturating_add(item.bytes_down);
            let merged_bytes = removed
                .as_ref()
                .map(|prev| prev.bytes_up.saturating_add(prev.bytes_down).max(bytes))
                .unwrap_or(bytes);
            if merged_bytes > 0 {
                let host = flow_host_label(item);
                let process = flow_process_label(item);
                guard.closed_flows.retain(|c| c.flow_id != item.flow_id);
                guard.closed_flows.push_front(ClosedFlowSummary {
                    flow_id: item.flow_id.clone(),
                    host,
                    process,
                    bytes: merged_bytes,
                });
                while guard.closed_flows.len() > MAX_CLOSED_FLOWS {
                    guard.closed_flows.pop_back();
                }
            }
            guard.dirty = true;
        }
        _ => {
            if let Some(existing) = guard.active_flows.get(&item.flow_id) {
                if is_older_revision(existing.revision, item.revision) {
                    return;
                }
            } else {
                guard.active_order.push_front(item.flow_id.clone());
                while guard.active_order.len() > MAX_ACTIVE_FLOWS {
                    if let Some(evicted) = guard.active_order.pop_back() {
                        guard.active_flows.remove(&evicted);
                    }
                }
            }
            guard
                .active_flows
                .insert(item.flow_id.clone(), item.clone());
            guard.dirty = true;
        }
    }
}

pub fn seed_dns_queries(generation: u64, records: &[GuiDnsQueryRecord]) {
    let Ok(mut guard) = store().lock() else {
        return;
    };
    if generation > 0 {
        ensure_generation(&mut guard, generation);
    }
    let mut existing_ids: HashMap<u64, usize> = HashMap::new();
    let mut merged: Vec<GuiDnsQueryRecord> = guard.recent_dns.iter().cloned().collect();
    for (idx, rec) in merged.iter().enumerate() {
        if rec.query_id > 0 {
            existing_ids.insert(rec.query_id, idx);
        }
    }
    for rec in records {
        if rec.query_id > 0 && existing_ids.contains_key(&rec.query_id) {
            continue;
        }
        if rec.query_id > 0 {
            existing_ids.insert(rec.query_id, merged.len());
        }
        merged.push(rec.clone());
    }
    merged.sort_by(|a, b| {
        b.occurred_at_unix_ms
            .cmp(&a.occurred_at_unix_ms)
            .then_with(|| b.query_id.cmp(&a.query_id))
    });
    merged.truncate(MAX_DNS_RECORDS);
    guard.recent_dns = merged.into();
    guard.dirty = true;
}

pub fn apply_dns_query_value(generation: u64, value: &Value) {
    let Some(record) = crate::kernel::zero::parsing::parse_dns_query_record(value) else {
        return;
    };
    apply_dns_query(generation, record);
}

pub fn apply_dns_query(generation: u64, record: GuiDnsQueryRecord) {
    let Ok(mut guard) = store().lock() else {
        return;
    };
    if generation > 0 {
        ensure_generation(&mut guard, generation);
    }
    if record.query_id > 0 {
        guard
            .recent_dns
            .retain(|item| item.query_id != record.query_id);
    }
    guard.recent_dns.push_front(record);
    while guard.recent_dns.len() > MAX_DNS_RECORDS {
        guard.recent_dns.pop_back();
    }
    guard.dirty = true;
}

pub fn flush_if_due(app: &AppHandle, generation: u64, now: Instant, force: bool) {
    let digest = {
        let Ok(mut guard) = store().lock() else {
            return;
        };
        if !guard.dirty {
            return;
        }
        if !force {
            if let Some(last) = guard.last_emitted_at {
                if now.saturating_duration_since(last) < DIGEST_FLUSH_INTERVAL {
                    return;
                }
            }
        }
        if generation > 0 && guard.generation != generation {
            guard.generation = generation;
        }
        guard.dirty = false;
        guard.last_emitted_at = Some(now);
        build_digest_locked(&guard, crate::services::common::now_unix_ms())
    };
    let _ = app.emit(OVERVIEW_DIGEST_EVENT, digest);
}

pub fn current_digest() -> OverviewObservabilityDigest {
    let Ok(guard) = store().lock() else {
        return OverviewObservabilityDigest::default();
    };
    build_digest_locked(&guard, crate::services::common::now_unix_ms())
}

pub fn active_flow_count() -> usize {
    store()
        .lock()
        .map(|guard| guard.active_flows.len())
        .unwrap_or(0)
}

fn ensure_generation(guard: &mut AggregatorInner, generation: u64) {
    if guard.generation != generation {
        guard.generation = generation;
        guard.active_flows.clear();
        guard.active_order.clear();
        guard.closed_flows.clear();
        guard.recent_dns.clear();
        guard.dirty = true;
    }
}

fn is_older_revision(current: Option<u64>, incoming: Option<u64>) -> bool {
    match (current, incoming) {
        (Some(cur), Some(inc)) => inc < cur,
        _ => false,
    }
}

fn outbound_bucket_label(conn: &GuiConnection) -> String {
    if let Some(tag) = conn
        .outbound_tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return tag.to_string();
    }
    match conn
        .route_action
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("direct") => "direct".to_string(),
        Some("block" | "reject") => "block".to_string(),
        _ => "未分类".to_string(),
    }
}

fn flow_host_label(conn: &GuiConnection) -> String {
    conn.target_host
        .as_deref()
        .or(conn.sniffed_host.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let dest = conn.destination.trim();
            (!dest.is_empty()).then_some(dest)
        })
        .unwrap_or("未知目标")
        .to_string()
}

fn flow_process_label(conn: &GuiConnection) -> String {
    conn.process_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("未知进程")
        .to_string()
}

fn build_digest_locked(
    guard: &AggregatorInner,
    sampled_at_unix_ms: u64,
) -> OverviewObservabilityDigest {
    let active_connections = guard.active_flows.len();

    // 1. Active outbound distribution
    let outbound_distribution = build_outbound_distribution(&guard.active_flows);

    // 2. Top traffic hosts & processes across active + bounded closed flows
    let (top_hosts, top_processes) = build_traffic_ranks(&guard.active_flows, &guard.closed_flows);

    // 3. DNS summary + latest N queries
    let dns_summary = build_dns_summary(&guard.recent_dns);

    OverviewObservabilityDigest {
        generation: guard.generation,
        sampled_at_unix_ms,
        active_connections,
        outbound_distribution,
        top_hosts,
        top_processes,
        dns_summary,
    }
}

fn build_outbound_distribution(active: &HashMap<String, GuiConnection>) -> DigestDistribution {
    let total = active.len();
    if total == 0 {
        return DigestDistribution::default();
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    for conn in active.values() {
        *counts.entry(outbound_bucket_label(conn)).or_insert(0) += 1;
    }
    let mut sorted: Vec<(String, usize)> = counts.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut top: Vec<(String, usize)> = sorted.iter().take(MAX_OUTBOUND_BUCKETS).cloned().collect();
    let rest: usize = sorted
        .iter()
        .skip(MAX_OUTBOUND_BUCKETS)
        .map(|(_, c)| *c)
        .sum();
    if rest > 0 {
        top.push(("其他".to_string(), rest));
    }
    let buckets = top
        .into_iter()
        .map(|(label, count)| DigestBucket {
            key: label.clone(),
            label,
            count,
            percent: ((count as f64 / total as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8,
        })
        .collect();
    DigestDistribution { total, buckets }
}

fn build_traffic_ranks(
    active: &HashMap<String, GuiConnection>,
    closed: &VecDeque<ClosedFlowSummary>,
) -> (DigestTrafficRank, DigestTrafficRank) {
    let mut by_host: HashMap<String, u64> = HashMap::new();
    let mut by_proc: HashMap<String, u64> = HashMap::new();
    let mut total_bytes: u64 = 0;

    for conn in active.values() {
        let bytes = conn.bytes_up.saturating_add(conn.bytes_down);
        if bytes == 0 {
            continue;
        }
        *by_host.entry(flow_host_label(conn)).or_insert(0) += bytes;
        *by_proc.entry(flow_process_label(conn)).or_insert(0) += bytes;
        total_bytes = total_bytes.saturating_add(bytes);
    }
    for item in closed {
        if item.bytes == 0 {
            continue;
        }
        *by_host.entry(item.host.clone()).or_insert(0) += item.bytes;
        *by_proc.entry(item.process.clone()).or_insert(0) += item.bytes;
        total_bytes = total_bytes.saturating_add(item.bytes);
    }

    (
        finalize_rank(by_host, total_bytes),
        finalize_rank(by_proc, total_bytes),
    )
}

fn finalize_rank(map: HashMap<String, u64>, total_bytes: u64) -> DigestTrafficRank {
    if total_bytes == 0 || map.is_empty() {
        return DigestTrafficRank::default();
    }
    let mut sorted: Vec<(String, u64)> = map.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let items = sorted
        .into_iter()
        .take(MAX_TRAFFIC_RANK_ITEMS)
        .map(|(label, bytes)| DigestTrafficRankItem {
            label,
            bytes,
            percent: ((bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0,
        })
        .collect();
    DigestTrafficRank { total_bytes, items }
}

fn build_dns_summary(records: &VecDeque<GuiDnsQueryRecord>) -> DigestDnsSummary {
    let total = records.len();
    if total == 0 {
        return DigestDnsSummary::default();
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    for rec in records {
        let key = if rec.outcome.is_empty() {
            "upstream_answer".to_string()
        } else {
            rec.outcome.clone()
        };
        *counts.entry(key).or_insert(0) += 1;
    }

    const ORDER: &[(&str, &str)] = &[
        ("cache_hit", "缓存命中"),
        ("fake_ip", "Fake-IP"),
        ("upstream_answer", "上游应答"),
        ("nx_domain", "NXDOMAIN"),
        ("error", "解析失败"),
    ];

    let mut buckets = Vec::new();
    for &(key, label) in ORDER {
        if let Some(count) = counts.remove(key) {
            if count > 0 {
                buckets.push(DigestBucket {
                    key: key.to_string(),
                    label: label.to_string(),
                    count,
                    percent: ((count as f64 / total as f64) * 100.0)
                        .round()
                        .clamp(0.0, 100.0) as u8,
                });
            }
        }
    }
    let mut extra: Vec<(String, usize)> = counts.into_iter().collect();
    extra.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (key, count) in extra {
        if count > 0 {
            buckets.push(DigestBucket {
                label: key.clone(),
                key,
                count,
                percent: ((count as f64 / total as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8,
            });
        }
    }

    let recent = records
        .iter()
        .take(MAX_DIGEST_DNS_RECENT)
        .cloned()
        .collect();
    DigestDnsSummary {
        total,
        buckets,
        recent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_conn(id: &str, outbound: &str, host: &str, proc: &str, down: u64) -> GuiConnection {
        GuiConnection {
            flow_id: id.to_string(),
            revision: Some(1),
            state: Some("active".to_string()),
            network: "tcp".to_string(),
            source: None,
            source_ip: None,
            source_port: None,
            source_mac: None,
            process_id: None,
            process_uid: None,
            process_name: Some(proc.to_string()),
            process_path: None,
            destination: format!("{host}:443"),
            target_host: Some(host.to_string()),
            target_ip: None,
            target_port: Some(443),
            original_ip: None,
            host_source: None,
            fake_ip_reverse_status: None,
            sniffed_host: None,
            inbound_tag: None,
            inbound_protocol: None,
            outbound_tag: Some(outbound.to_string()),
            outbound_protocol: None,
            remote_destination: None,
            network_context: None,
            policy_tag: None,
            route_mode: None,
            route_action: None,
            matched_rule_index: None,
            matched_rule: None,
            selection_chain: Vec::new(),
            relay_chain: Vec::new(),
            outcome: None,
            close_reason: None,
            failure_stage: None,
            failure_code: None,
            failure_message: None,
            bytes_up: 100,
            bytes_down: down,
            inbound_rx_bytes: None,
            inbound_tx_bytes: None,
            outbound_rx_bytes: None,
            outbound_tx_bytes: None,
            throughput_up_bps: None,
            throughput_down_bps: None,
            started_at_unix_ms: None,
            last_activity_at_unix_ms: None,
            ended_at_unix_ms: None,
            duration_ms: None,
            updated_at_unix_ms: None,
        }
    }

    #[test]
    fn aggregates_outbound_distribution_top_traffic_and_dns_bounded() {
        let mut inner = AggregatorInner {
            generation: 7,
            ..Default::default()
        };
        let c1 = sample_conn("f1", "Proxy", "cdn.test", "chrome.exe", 900);
        let c2 = sample_conn("f2", "Proxy", "cdn.test", "chrome.exe", 400);
        let c3 = sample_conn("f3", "direct", "api.test", "code.exe", 200);
        inner.active_flows.insert("f1".into(), c1);
        inner.active_flows.insert("f2".into(), c2);
        inner.active_flows.insert("f3".into(), c3);

        for i in 1..=12u64 {
            inner.recent_dns.push_front(GuiDnsQueryRecord {
                query_id: i,
                occurred_at_unix_ms: 1000 + i,
                origin: "wire".into(),
                qname: format!("h{i}.internal"),
                qtype: "A".into(),
                server_tag: Some(if i % 3 == 0 { "hosts" } else { "alidns" }.into()),
                outcome: if i % 2 == 0 {
                    "cache_hit".into()
                } else {
                    "upstream_answer".into()
                },
                rcode: None,
                answers: vec!["10.0.0.1".into()],
                ttl_secs: Some(60),
                latency_ms: 2,
                error: None,
            });
        }

        let digest = build_digest_locked(&inner, 9999);
        assert_eq!(digest.active_connections, 3);
        assert_eq!(digest.outbound_distribution.total, 3);
        assert_eq!(digest.outbound_distribution.buckets[0].label, "Proxy");
        assert_eq!(digest.outbound_distribution.buckets[0].count, 2);
        assert_eq!(digest.top_hosts.items[0].label, "cdn.test");
        assert_eq!(digest.top_hosts.items[0].bytes, 1500);
        assert_eq!(digest.top_processes.items[0].label, "chrome.exe");
        assert_eq!(digest.dns_summary.total, 12);
        assert_eq!(digest.dns_summary.recent.len(), MAX_DIGEST_DNS_RECENT);
        assert_eq!(digest.dns_summary.recent[0].qname, "h12.internal");
    }
}
