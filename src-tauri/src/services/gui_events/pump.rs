//! One receiver per transport. Rebuild a lost baseline *on* the same receiver;
//! only an actual transport failure or bounded push silence warrants a rebind.
use super::reads::{Completion, Kind, Reads, Reply};
use super::*;
use crate::kernel::connection::{ReceivedEvent, EVENT_CHANNEL_CAPACITY};
use crate::services::traffic_sampler::Recovery;
use serde_json::json;
use std::collections::VecDeque;
use std::future::Future;
use tokio::sync::broadcast::{error::RecvError, Receiver};

fn now() -> Instant {
    tokio::time::Instant::now().into_std()
}

#[derive(Clone, Copy)]
pub(super) struct Trace {
    generation: u64,
    connection: u64,
    epoch: u64,
}

impl Trace {
    pub fn us(self, at: Instant) -> u64 {
        static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        at.saturating_duration_since(*ORIGIN.get_or_init(Instant::now))
            .as_micros() as u64
    }

    pub fn record(self, stage: &str, details: Value) {
        crate::services::file_logger::emit(
            "info",
            "ipc",
            stage,
            Some(json!({
                "generation": self.generation, "connection": self.connection, "epoch": self.epoch,
                "atUs": self.us(now()), "details": details
            })),
        );
    }
}

/// Keep the busiest event in each window, not a log allocation per push.
/// UI time is synchronous host dispatch, not a claim about WebView paint.
#[derive(Default)]
struct Window {
    count: u64,
    peak: usize,
    max_dispatch_us: u64,
    max_handle_us: u64,
    slowest: Option<(Instant, Instant, Instant, Option<u64>)>,
}

impl Window {
    fn observe(
        &mut self,
        event: &ReceivedEvent,
        consumed: Instant,
        depth: usize,
        sequence: Option<u64>,
    ) {
        self.count += 1;
        self.peak = self.peak.max(depth);
        if self.slowest.is_none_or(|(rx, _, taken, _)| {
            consumed.saturating_duration_since(event.received)
                >= taken.saturating_duration_since(rx)
        }) {
            self.slowest = Some((event.received, event.enqueued, consumed, sequence));
        }
    }

    fn flush(&mut self, trace: Trace) {
        if let Some((received, queued, consumed, sequence)) = self.slowest {
            trace.record(
                "push",
                json!({
                    "count": self.count, "peak": self.peak, "sequence": sequence,
                    "receivedUs": trace.us(received), "queuedUs": trace.us(queued),
                    "consumedUs": trace.us(consumed), "maxUiDispatchUs": self.max_dispatch_us,
                    "maxHandlerUs": self.max_handle_us
                }),
            );
        }
        *self = Self::default();
    }
}

pub(super) enum Update {
    Baseline(Value),
    BaselineFailed(AppError),
    Event(ReceivedEvent, GuiEvent),
    Traffic(crate::models::gui_core::GuiTrafficStats),
    Flows(Vec<GuiConnection>),
    Device(crate::models::gui_core::GuiDeviceLoadSnapshot),
    Gap(&'static str),
    Tick,
}

pub(super) struct Health {
    pub alive: bool,
    pub visible: bool,
    pub last_push: Instant,
    pub pending: bool,
    pub control_deadline: Option<Instant>,
    pub received_recently: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum End {
    Stopped,
    Closed,
    Silent,
}

#[derive(Default)]
struct Silence {
    grace: Option<Instant>,
}

impl Silence {
    fn expired(&mut self, at: Instant, silence: Duration, health: &Health) -> bool {
        if silence < PUSH_STREAM_SILENCE_REBIND {
            self.grace = None;
            return false;
        }
        // Do not perpetually renew grace with our own reads. Preserve the
        // original deadline of an already executing mutation (e.g. tun.start).
        let limit = self.grace.get_or_insert_with(|| {
            let remaining =
                (PUSH_STREAM_SILENCE_REBIND + Duration::from_secs(5)).saturating_sub(silence);
            (at + remaining).max(health.control_deadline.unwrap_or(at))
        });
        !health.pending || at >= *limit
    }
}

struct Live {
    runtime: Value,
    sessions: u64,
    flows_dirty: bool,
    reconcile: Instant,
    traffic: Recovery,
    device_due: Option<Instant>,
}

impl Live {
    fn new(snapshot: &Value, at: Instant) -> Self {
        Self {
            runtime: snapshot["runtime"].clone(),
            sessions: snapshot_active_sessions(snapshot),
            flows_dirty: false,
            reconcile: at + ACTIVE_FLOW_RECONCILE_INTERVAL,
            traffic: Recovery::new(at),
            device_due: Some(at),
        }
    }

    fn pushed(&mut self, event: &GuiEvent, received: Instant, reads: &mut Reads) {
        if event.event_type == "core.configChanged" {
            reads.invalidate(Kind::Traffic);
            reads.invalidate(Kind::Flows);
            reads.invalidate(Kind::Device);
        } else if event.event_type == "traffic.reset" {
            reads.invalidate(Kind::Traffic);
        }
        match &event.payload {
            GuiEventData::Connection(_) | GuiEventData::Connections(_) => {
                self.flows_dirty = true;
                reads.invalidate(Kind::Flows);
            }
            GuiEventData::TrafficStats(stats) => {
                reads.invalidate(Kind::Traffic);
                self.sessions = stats.active_sessions;
                self.flows_dirty |= stats.active_sessions > 0;
                let wall = crate::services::common::now_unix_ms();
                self.traffic
                    .pushed(received, event.occurred_at_unix_ms.unwrap_or(wall), wall);
            }
            GuiEventData::DeviceLoadSampled(_) => {
                reads.invalidate(Kind::Device);
                self.device_due = Some(received + DEVICE_LOAD_FALLBACK_INTERVAL);
            }
            _ => {}
        }
    }

    fn reconcile(&mut self, reply: Reply, at: Instant) -> Result<Option<Update>, &'static str> {
        match reply {
            Reply::Traffic(runtime, stats) if event_matches_runtime(&runtime, &self.runtime) => {
                self.sessions = stats.active_sessions;
                if self.sessions > 0
                    && crate::services::overview_aggregator::active_flow_count() == 0
                {
                    self.flows_dirty = true;
                    self.reconcile = at;
                }
                Ok(Some(Update::Traffic(stats)))
            }
            Reply::Flows(runtime, items) if event_matches_runtime(&runtime, &self.runtime) => {
                self.flows_dirty = false;
                Ok(Some(Update::Flows(items)))
            }
            Reply::Device(None) => {
                self.device_due = None;
                Ok(None)
            }
            Reply::Device(Some(device))
                if device.core_instance_id.is_empty()
                    || instance(&self.runtime) == Some(device.core_instance_id.as_str()) =>
            {
                Ok(Some(Update::Device(device)))
            }
            _ => Err("read_instance_changed"),
        }
    }

    fn schedule(&mut self, at: Instant, mut start: impl FnMut(Kind)) {
        if self.traffic.due(at) {
            start(Kind::Traffic);
        }
        if at >= self.reconcile {
            if should_reconcile_active_flows(self.sessions, self.flows_dirty) {
                start(Kind::Flows);
            }
            self.reconcile = at + ACTIVE_FLOW_RECONCILE_INTERVAL;
        }
        if self.device_due.is_some_and(|deadline| at >= deadline) {
            start(Kind::Device);
            self.device_due = Some(at + DEVICE_LOAD_FALLBACK_INTERVAL);
        }
    }
}

#[derive(Default)]
struct Order {
    instance: Option<String>,
    retired: VecDeque<String>,
    last: Option<u64>,
    allow_jump: bool,
}

impl Order {
    fn bind(&mut self, runtime: &Value) {
        let id = instance(runtime).map(str::to_owned);
        if self.instance != id {
            if let Some(old) = self.instance.take() {
                if self.retired.len() == 4 {
                    self.retired.pop_front();
                }
                self.retired.push_back(old);
            }
            self.instance = id;
            self.last = None;
        }
    }

    fn accept(&mut self, frame: &Value, seq: Option<u64>) -> Result<bool, &'static str> {
        if let Some(id) = instance(frame) {
            if Some(id) != self.instance.as_deref() {
                return if self.retired.iter().any(|old| old == id) {
                    Ok(false)
                } else {
                    Err("instance_changed")
                };
            }
        }
        if let Some(seq) = seq {
            if let Some(prev) = self.last {
                if seq <= prev {
                    return Ok(false);
                }
                if !self.allow_jump && seq > prev.saturating_add(1) {
                    return Err("sequence_gap");
                }
            }
            self.allow_jump = false;
            self.last = Some(seq);
        }
        Ok(true)
    }
}

enum Wake {
    Tick,
    Frame(Result<ReceivedEvent, RecvError>),
    Read(Completion),
}

pub(super) async fn drive<F: Future<Output = AppResult<Reply>> + Send + 'static>(
    subscription: &Subscription,
    connection: u64,
    mut rx: Receiver<ReceivedEvent>,
    mut health: impl FnMut() -> Health,
    query: impl Fn(Kind) -> F,
    mut deliver: impl FnMut(Update) -> Duration,
) -> End {
    let mut trace = Trace {
        generation: subscription.generation,
        connection,
        epoch: 1,
    };
    trace.record("subscribe", Value::Null);
    let mut window = Window::default();
    let mut timer = tokio::time::interval(Duration::from_millis(100));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let started = now();
    let mut report = started + Duration::from_secs(30);
    let mut next_tick = started;
    let mut silence = Silence::default();
    let mut order = Order::default();
    let mut visible = true;
    let mut reads = Reads::default();
    let mut live: Option<Live> = None;
    let mut baseline_due = started;
    let mut replay = VecDeque::new();
    let mut last_gap = None;
    let timeout = subscription.binding.timeout;

    let end = loop {
        if !subscription.is_current() {
            break End::Stopped;
        }
        let replaying = live.is_some() && !replay.is_empty();
        let wake = if replaying {
            Wake::Frame(Ok(replay.pop_front().unwrap()))
        } else {
            tokio::select! {
                frame = rx.recv() => Wake::Frame(frame),
                result = reads.next(), if !reads.is_empty() => Wake::Read(result),
                _ = timer.tick() => Wake::Tick,
            }
        };
        if !subscription.is_current() {
            break End::Stopped;
        }
        let at = now();
        if matches!(wake, Wake::Tick | Wake::Read(_)) {
            let status = health();
            if !status.alive {
                break End::Closed;
            }
            let quiet = at.saturating_duration_since(started.max(status.last_push));
            if silence.expired(at, quiet, &status) {
                trace.record(
                    "push_silent",
                    json!({
                        "quietMs": quiet.as_millis(), "pending": status.pending,
                        "recentResponse": status.received_recently, "backlog": rx.len()
                    }),
                );
                break End::Silent;
            }
            if visible != status.visible {
                visible = status.visible;
                if let Some(state) = &mut live {
                    if visible {
                        state.reconcile = at;
                    } else {
                        // Keep the sole push owner for the tray and endpoint
                        // history; no view-only reads survive a hidden window.
                        reads = Reads::default();
                        if matches!(wake, Wake::Read(_)) {
                            continue;
                        }
                    }
                }
            }
        }
        let gap = match wake {
            Wake::Tick => {
                if at >= report {
                    window.flush(trace);
                    report = at + Duration::from_secs(30);
                }
                if let Some(state) = &mut live {
                    if visible && silence.grace.is_none() {
                        state.schedule(at, |kind| reads.start(kind, timeout, trace, &query));
                    }
                    if at >= next_tick {
                        next_tick = at + Duration::from_secs(1);
                        deliver(Update::Tick);
                    }
                } else if at >= baseline_due && reads.is_empty() {
                    reads.start(Kind::Baseline, timeout, trace, &query);
                }
                continue;
            }
            Wake::Frame(Err(RecvError::Closed)) => break End::Closed,
            Wake::Frame(Err(RecvError::Lagged(_))) => "consumer_lag",
            Wake::Frame(Ok(frame)) if connection::is_gap_event(&frame) => "transport_gap",
            Wake::Frame(Ok(frame)) => {
                let Some(state) = &mut live else {
                    // The baseline is a publication barrier, not a blocking
                    // read. Never silently truncate deltas during bootstrap.
                    if replay.len() == EVENT_CHANNEL_CAPACITY {
                        replay.clear();
                        reads.invalidate(Kind::Baseline);
                        trace.record(
                            "baseline_overflow",
                            json!({"limit": EVENT_CHANNEL_CAPACITY}),
                        );
                    }
                    replay.push_back(frame);
                    continue;
                };
                let event = events::normalize_event(&frame);
                window.observe(
                    &frame,
                    at,
                    rx.len().saturating_add(replay.len() + 1),
                    event.sequence,
                );
                match order.accept(&frame, event.sequence) {
                    Ok(false) => continue,
                    Ok(true) => {
                        state.pushed(&event, frame.received, &mut reads);
                        let dispatch = deliver(Update::Event(frame, event));
                        window.max_handle_us = window
                            .max_handle_us
                            .max(now().duration_since(at).as_micros() as u64);
                        window.max_dispatch_us =
                            window.max_dispatch_us.max(dispatch.as_micros() as u64);
                        continue;
                    }
                    Err("instance_changed") if replaying => continue,
                    Err(reason) => {
                        replay.push_front(frame);
                        reason
                    }
                }
            }
            Wake::Read(Completion::WorkerLost) => "worker_failed",
            Wake::Read(Completion::Superseded(kind)) => {
                trace.record("superseded", json!({"kind": format!("{kind:?}")}));
                continue;
            }
            Wake::Read(Completion::Failed(kind, error)) => {
                if kind == Kind::Baseline {
                    baseline_due = at + MIN_RECONNECT_BACKOFF;
                    if last_gap.is_none() {
                        deliver(Update::BaselineFailed(error));
                        last_gap = Some("baseline_failed");
                    }
                    replay.clear();
                } else if kind == Kind::Device && !error.is_unavailable() {
                    if let Some(state) = &mut live {
                        state.device_due = None;
                    }
                }
                continue;
            }
            Wake::Read(Completion::Ready(Reply::Baseline(snapshot))) => {
                let state = Live::new(&snapshot, at);
                order.bind(&state.runtime);
                live = Some(state);
                last_gap = None;
                deliver(Update::Baseline(snapshot));
                continue;
            }
            Wake::Read(Completion::Ready(reply)) => {
                let Some(state) = &mut live else { continue };
                match state.reconcile(reply, at) {
                    Ok(Some(update)) => {
                        deliver(update);
                        continue;
                    }
                    Ok(None) => continue,
                    Err(reason) => reason,
                }
            }
        };

        // No reply can cross this barrier: workers own no app state and
        // their entire completion queue belongs to this one epoch.
        window.flush(trace);
        trace.record("resync", json!({"reason":gap, "backlog":rx.len()}));
        trace.epoch += 1;
        if !matches!(gap, "sequence_gap" | "instance_changed") {
            replay.clear();
        }
        if last_gap.is_none() {
            deliver(Update::Gap(gap));
        }
        last_gap = Some(gap);
        reads = Reads::default();
        live = None;
        baseline_due = at;
        // A snapshot permits the next forward jump, never a rewind.
        order.allow_jump = true;
    };
    window.flush(trace);
    reads.shutdown().await;
    trace.record("end", json!({"reason":format!("{end:?}")}));
    end
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;
