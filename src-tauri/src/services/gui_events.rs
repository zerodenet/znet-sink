use serde_json::Value;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use znet_engine_client::Subscription;

use crate::errors::{AppError, AppResult};
use crate::events::emitter::{
    emit_gui_event, emit_gui_event_status, GUI_EVENT_NAME, GUI_EVENT_STATUS_NAME,
};
use crate::kernel::connection;
use crate::kernel::observation::{traffic_once, FlowObservation};
use crate::kernel::zero::events;
use crate::models::gui_core::{
    GuiConnection, GuiEvent, GuiEventData, GuiEventPayload, GuiEventStatus, GuiEventSubscription,
};
use crate::state::app_state::AppState;

mod pump;
mod reads;

use pump::{End, Health, Update};

pub(crate) fn stop(state: &AppState) -> u64 {
    let (generation, _binding) = state.observations().stop();
    crate::services::traffic_aggregator::stop_stream();
    generation
}

pub fn start(
    app: AppHandle,
    subscription: Subscription,
    event_types: Option<Vec<String>>,
) -> AppResult<GuiEventSubscription> {
    let filter = connection::event_filter::EventFilter::new(event_types)?;
    let generation = subscription.generation;
    tauri::async_runtime::spawn_blocking(move || {
        let result = subscribe_and_forward_events(app.clone(), &subscription, &filter);

        match result {
            Ok(()) => {
                let status = if subscription.is_current() {
                    "disconnected"
                } else {
                    "stopped"
                };
                emit_status(&app, generation, status, None, None);
            }
            Err(error) => {
                let status = if error.is_unavailable() {
                    "offline"
                } else {
                    "error"
                };
                emit_status(&app, generation, status, Some(error), None);
            }
        }
    });

    Ok(GuiEventSubscription {
        generation,
        event_name: GUI_EVENT_NAME,
        status_event_name: GUI_EVENT_STATUS_NAME,
    })
}

const MIN_RECONNECT_BACKOFF: Duration = Duration::from_secs(1);
const MAX_RECONNECT_BACKOFF: Duration = Duration::from_secs(5);
// Push events (`flow.*`) keep the live connection table up to date with low
// latency; this periodic snapshot reconcile is a 30s safety net when flows are
// active or changed (idle zero-session runtimes skip it; gaps/reconnects resync immediately).
const ACTIVE_FLOW_RECONCILE_INTERVAL: Duration = Duration::from_secs(30);
const DEVICE_LOAD_FALLBACK_INTERVAL: Duration = Duration::from_secs(5);
// Only reader-side push silence is evidence of a stalled subscription.
// A failed observation read is not a reason to interrupt healthy pushes.
const PUSH_STREAM_SILENCE_REBIND: Duration = Duration::from_secs(20);
const MAX_EVENT_CLOCK_SKEW_MS: u64 = 3_000;

fn should_reconcile_active_flows(last_active_sessions: u64, flows_dirty: bool) -> bool {
    last_active_sessions > 0 || flows_dirty
}

fn snapshot_active_sessions(snapshot: &Value) -> u64 {
    snapshot
        .get("stats")
        .filter(|v| !v.is_null())
        .map(crate::kernel::zero::parsing::parse_stats)
        .map(|stats| stats.active_sessions)
        .unwrap_or(0)
}

/// Keep rate calculation and UI freshness checks aligned with the host wall
/// clock even if a delayed/skewed kernel event arrives after sleep/wake.
fn effective_traffic_sampled_at(occurred_at: Option<u64>, received_at: u64) -> u64 {
    match occurred_at {
        Some(ts) if ts.abs_diff(received_at) <= MAX_EVENT_CLOCK_SKEW_MS => ts,
        _ => received_at,
    }
}

fn subscribe_and_forward_events(
    app: AppHandle,
    subscription: &Subscription,
    filter: &connection::event_filter::EventFilter,
) -> AppResult<()> {
    let generation = subscription.generation;
    let endpoint = subscription.binding.endpoint.clone();
    let timeout = subscription.binding.timeout;
    let mut backoff = MIN_RECONNECT_BACKOFF;

    let mut visibility = Visibility::default();
    while subscription.is_current() && !app.state::<AppState>().is_shutting_down() {
        let conn = match connection::get_or_connect(endpoint.clone(), timeout) {
            Ok(conn) => conn,
            Err(error) => {
                emit_status(&app, generation, "offline", Some(error), None);
                sleep_interruptible(subscription, backoff);
                backoff = next_reconnect_backoff(backoff);
                continue;
            }
        };
        if !subscription.is_current() {
            break;
        }
        let adapter = app.state::<AppState>().active_kernel();
        // Run the reactor on the existing blocking forwarder, never on an
        // async executor worker that might be needed to finish a read.
        let end = tauri::async_runtime::block_on(pump::drive(
            subscription,
            conn.connection_id(),
            conn.subscribe_events(),
            || {
                let alive = if !conn.is_alive() {
                    false
                } else {
                    !app.state::<AppState>().is_shutting_down()
                };
                let last_push = conn.last_push();
                let pending = last_push.elapsed() >= PUSH_STREAM_SILENCE_REBIND
                    && conn.has_pending_requests();
                Health {
                    alive,
                    visible: visibility.sample(&app),
                    last_push,
                    pending,
                    control_deadline: pending.then(|| conn.pending_control_deadline()).flatten(),
                    received_recently: conn.received_within(PUSH_STREAM_SILENCE_REBIND),
                }
            },
            |kind| {
                reads::read(
                    kind,
                    subscription.binding.clone(),
                    conn.clone(),
                    adapter.clone(),
                )
            },
            |update| {
                if !subscription.is_current() || !conn.is_alive() {
                    return Duration::ZERO;
                }
                if matches!(update, Update::Baseline(_)) {
                    backoff = MIN_RECONNECT_BACKOFF;
                }
                dispatch(&app, subscription, filter, update)
            },
        ));
        if !subscription.is_current()
            || app.state::<AppState>().is_shutting_down()
            || end == End::Stopped
        {
            return Ok(());
        }
        if end == End::Silent && conn.last_push().elapsed() >= PUSH_STREAM_SILENCE_REBIND {
            conn.retire();
        }
        emit_status(&app, generation, "reconnecting", None, None);
        sleep_interruptible(subscription, backoff);
        backoff = next_reconnect_backoff(backoff);
    }
    Ok(())
}

// Query native visibility on the UI thread. Coalesce checks even when that
// thread stalls; the receiver must never wait on is_visible/is_minimized.
#[derive(Default)]
struct Visibility {
    last: Option<Instant>,
    pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
    visible: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Visibility {
    fn sample(&mut self, app: &AppHandle) -> bool {
        use std::sync::atomic::Ordering;
        if self
            .last
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
            && !self.pending.swap(true, Ordering::AcqRel)
        {
            self.last = Some(Instant::now());
            let visible = self.visible.clone();
            let pending = self.pending.clone();
            let handle = app.clone();
            if app
                .run_on_main_thread(move || {
                    let shown = handle.get_webview_window("main").is_some_and(|w| {
                        w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false)
                    });
                    visible.store(shown, Ordering::Release);
                    pending.store(false, Ordering::Release);
                })
                .is_err()
            {
                self.pending.store(false, Ordering::Release);
            }
        }
        self.visible.load(Ordering::Acquire)
    }
}

fn dispatch(
    app: &AppHandle,
    subscription: &Subscription,
    filter: &connection::event_filter::EventFilter,
    update: Update,
) -> Duration {
    let generation = subscription.generation;
    let mut ui_time = Duration::ZERO;
    match update {
        Update::Event(frame, event) => {
            ui_time = forward_event(app, generation, filter, &frame, event)
        }
        Update::BaselineFailed(error) => {
            emit_status(app, generation, "reconnecting", Some(error), None)
        }
        Update::Baseline(snapshot) => {
            apply_snapshot(app, subscription, &snapshot);
            emit_status(app, generation, "subscribed", None, Some(snapshot));
        }
        Update::Traffic(stats) => crate::services::traffic_sampler::handle_stats_sample(
            app,
            &stats,
            crate::services::common::now_unix_ms(),
            generation,
        ),
        Update::Flows(items) => {
            crate::services::overview_aggregator::seed_connections(generation, &items);
            if crate::services::overview_aggregator::connections_detail_subscribed() {
                emit_connection_snapshot(app, generation, items);
            }
        }
        Update::Device(snapshot) => {
            if let Ok(payload) = serde_json::to_value(&snapshot) {
                emit_gui_event(
                    app,
                    GuiEventPayload {
                        generation,
                        event: GuiEvent {
                            event_type: "deviceLoad.sampled".to_string(),
                            source_event_type: "gui.deviceLoadPoll".to_string(),
                            event_id: None,
                            sequence: None,
                            sequence_exact: None,
                            core_instance_id: (!snapshot.core_instance_id.is_empty())
                                .then_some(snapshot.core_instance_id),
                            occurred_at_unix_ms: Some(snapshot.sampled_at_unix_ms),
                            payload: GuiEventData::DeviceLoadSampled(payload),
                        },
                    },
                );
            }
        }
        Update::Gap(reason) => {
            emit_status(
                app,
                generation,
                "reconnecting",
                Some(AppError {
                    code: "event_gap",
                    message: "事件读取存在缺口，正在重新读取权威快照".into(),
                    details: Some(serde_json::json!({"reason": reason})),
                }),
                None,
            );
        }
        Update::Tick => {
            crate::services::traffic_aggregator::tick(app);
        }
    }
    crate::services::overview_aggregator::flush_if_due(app, generation, Instant::now(), false);
    ui_time
}

fn forward_event(
    app: &AppHandle,
    generation: u64,
    filter: &connection::event_filter::EventFilter,
    source_event: &Value,
    event: GuiEvent,
) -> Duration {
    match &event.payload {
        GuiEventData::PolicyProbeCompleted(probe) => {
            crate::services::probe::record_policy_probe_completed(app, probe);
            crate::services::runtime_state::schedule_refresh(
                app,
                crate::services::runtime_state::RefreshScope::Full,
            );
        }
        GuiEventData::ProbeInvalidated => {
            let _ = app.emit("client-core:probe-invalidated", ());
            if event.source_event_type != "probe.progress" {
                crate::services::runtime_state::schedule_refresh(
                    app,
                    crate::services::runtime_state::RefreshScope::Full,
                );
            }
        }
        GuiEventData::PolicySelected(_) => {
            // `policy.selected` is an authoritative runtime-state
            // invalidation even when no probe-completion payload is
            // present (notably on older Zero revisions). NodesTab
            // listens to this existing Client Core signal and then
            // re-queries the authoritative NodeScreen snapshot.
            let state = app.state::<AppState>();
            let _ = app.emit(
                crate::services::probe::CLIENT_CORE_UPDATED_EVENT,
                state.client_core_snapshot(),
            );
            crate::services::runtime_state::schedule_refresh(
                app,
                crate::services::runtime_state::RefreshScope::Full,
            );
        }
        GuiEventData::Connection(conn) => {
            crate::services::overview_aggregator::apply_connection_event(
                generation,
                &event.event_type,
                conn,
            );
        }
        GuiEventData::Connections(conns) => {
            crate::services::overview_aggregator::seed_connections(generation, conns);
        }
        GuiEventData::DnsQueryCompleted(val) => {
            crate::services::overview_aggregator::apply_dns_query_value(generation, val);
        }
        GuiEventData::TrafficStats(stats) => {
            let received_at = crate::services::common::now_unix_ms();
            let effective_sampled_at =
                effective_traffic_sampled_at(event.occurred_at_unix_ms, received_at);
            crate::services::traffic_sampler::handle_stats_sample(
                app,
                stats,
                effective_sampled_at,
                generation,
            );
        }
        GuiEventData::TrafficObservation(data) => {
            crate::services::traffic_aggregator::apply_kernel_event(app, &event.event_type, data);
        }
        _ => {}
    }
    if matches!(
        event.event_type.as_str(),
        "tun.statusChanged"
            | "tun.error"
            | "core.configChanged"
            | "core.statusChanged"
            | "stack.statusChanged"
    ) {
        crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(app);
        crate::services::runtime_state::schedule_refresh(
            app,
            crate::services::runtime_state::RefreshScope::Full,
        );
        if matches!(
            event.event_type.as_str(),
            "tun.statusChanged" | "tun.error" | "core.statusChanged"
        ) {
            crate::capture::dns::wake();
        }
    }
    if event.event_type == "core.configChanged" {
        if let Some(state) = app.try_state::<crate::state::app_state::AppState>() {
            let _ = app.emit(
                crate::services::probe::CLIENT_CORE_UPDATED_EVENT,
                state.client_core_snapshot(),
            );
        }
    }
    let detail_allowed = match event.event_type.as_str() {
        "connection.started"
        | "connection.updated"
        | "connection.closed"
        | "connection.snapshot" => {
            crate::services::overview_aggregator::connections_detail_subscribed()
        }
        "dns.queryCompleted" => crate::services::overview_aggregator::dns_detail_subscribed(),
        "traffic.scopesSampled" | "traffic.hostInterfacesSampled" | "traffic.reset" => false,
        _ => true,
    };
    if !detail_allowed || !filter.matches(source_event, Some(&event.event_type)) {
        return Duration::ZERO;
    }
    let event = project_for_ui(event);
    let started = Instant::now();
    emit_gui_event(app, GuiEventPayload { generation, event });
    started.elapsed()
}

fn instance(value: &Value) -> Option<&str> {
    value
        .get("core_instance_id")
        .or_else(|| value.get("coreInstanceId"))
        .and_then(Value::as_str)
}

fn event_matches_runtime(event: &Value, runtime: &Value) -> bool {
    match instance(event) {
        Some(id) => instance(runtime) == Some(id),
        // Older event envelopes lack identity; the pinned transport is then
        // the available isolation boundary, until the next baseline read.
        None => true,
    }
}

/// Preserve unknown type/reason/public facts, but never let its untyped raw
/// summary bypass the existing credential/configuration redaction boundary.
fn project_for_ui(mut event: GuiEvent) -> GuiEvent {
    if let GuiEventData::Unknown(payload) = &mut event.payload {
        payload.summary = payload
            .summary
            .as_ref()
            .map(crate::kernel::redaction::sensitive);
        event.source_event_type = crate::kernel::redaction::text(&event.source_event_type);
        event.event_id = event
            .event_id
            .as_deref()
            .map(crate::kernel::redaction::text);
        event.core_instance_id = event
            .core_instance_id
            .as_deref()
            .map(crate::kernel::redaction::text);
    }
    event
}

fn next_reconnect_backoff(current: Duration) -> Duration {
    (current * 2).min(MAX_RECONNECT_BACKOFF)
}

fn apply_snapshot(app: &AppHandle, subscription: &Subscription, snapshot: &Value) {
    if subscription.is_current() {
        if let Some(stats_value) = snapshot.get("stats").filter(|v| !v.is_null()) {
            let stats = crate::kernel::zero::parsing::parse_stats(stats_value);
            crate::services::traffic_sampler::handle_stats_sample(
                app,
                &stats,
                crate::services::common::now_unix_ms(),
                subscription.generation,
            );
        }
        if let Some(policies) = snapshot.get("policies").filter(|v| !v.is_null()) {
            let groups = crate::kernel::zero::parsing::parse_policy_groups(policies);
            crate::services::probe::reconcile_policy_snapshot(app, &groups);
        }
        if let Some(items) = snapshot
            .pointer("/connections/items")
            .and_then(Value::as_array)
        {
            let parsed: Vec<GuiConnection> = items
                .iter()
                .filter_map(crate::kernel::zero::parsing::parse_connection)
                .collect();
            crate::services::overview_aggregator::seed_connections(
                subscription.generation,
                &parsed,
            );
            crate::services::overview_aggregator::flush_if_due(
                app,
                subscription.generation,
                Instant::now(),
                true,
            );
        }
        crate::services::runtime_state::schedule_refresh(
            app,
            crate::services::runtime_state::RefreshScope::Full,
        );
    }
}

fn emit_connection_snapshot(app: &AppHandle, generation: u64, connections: Vec<GuiConnection>) {
    if !app
        .state::<AppState>()
        .observations()
        .is_current(generation)
    {
        return;
    }
    emit_gui_event(
        app,
        GuiEventPayload {
            generation,
            event: GuiEvent {
                event_type: "connection.snapshot".to_string(),
                source_event_type: "gui.activeFlowsReconcile".to_string(),
                event_id: None,
                sequence: None,
                sequence_exact: None,
                core_instance_id: None,
                occurred_at_unix_ms: Some(crate::services::common::now_unix_ms()),
                payload: GuiEventData::Connections(connections),
            },
        },
    );
}

/// Sleep for `total`, waking early if the subscription generation is
/// superseded — so `stop` takes effect promptly instead of waiting out the
/// full reconnect backoff.
fn sleep_interruptible(subscription: &Subscription, total: Duration) {
    let step = Duration::from_millis(200);
    let mut waited = Duration::ZERO;
    while waited < total {
        if !subscription.is_current() {
            return;
        }
        let sleep = step.min(total - waited);
        std::thread::sleep(sleep);
        waited += sleep;
    }
}

fn emit_status(
    app: &AppHandle,
    generation: u64,
    status: &'static str,
    error: Option<AppError>,
    response: Option<Value>,
) {
    if !app
        .state::<AppState>()
        .observations()
        .is_current(generation)
    {
        return;
    }
    if status != "subscribed" {
        crate::services::traffic_sampler::clear_runtime_traffic_state(app);
        crate::services::overview_aggregator::reset(Some(app), generation);
    }
    crate::services::runtime_state::note_stream_status(app, status);
    crate::services::traffic_aggregator::note_stream_status(app, status);
    emit_gui_event_status(
        app,
        GuiEventStatus {
            generation,
            status,
            error,
            response,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{
        effective_traffic_sampled_at, event_matches_runtime, project_for_ui,
        should_reconcile_active_flows,
    };
    use serde_json::json;

    #[test]
    fn unknown_gui_event_secret_canaries_are_removed_before_ui_delivery_without_hiding_metadata() {
        let source = json!({"event_type":"future.public-event","event_id":"https://example.test/path?token=event-id-canary",
            "core_instance_id":"actual-current-instance","sequence":u64::MAX,
            "payload":{"config":{"password":"body-config-canary"},"credentials":"body-credentials-canary",
                "private_key":"body-private-key-canary","url":"https://example.test/?token=body-url-canary",
                "message":"request failed https://example.test/?token=message-url-canary","public_count":5}});
        let event = project_for_ui(crate::kernel::zero::events::normalize_event(&source));
        let serialized = serde_json::to_string(&event).unwrap();
        for canary in [
            "event-id-canary",
            "body-config-canary",
            "body-credentials-canary",
            "body-private-key-canary",
            "body-url-canary",
            "message-url-canary",
        ] {
            assert!(
                !serialized.contains(canary),
                "secret leaked before GUI event delivery"
            );
        }
        assert_eq!(event.source_event_type, "future.public-event");
        assert_eq!(
            event.core_instance_id.as_deref(),
            Some("actual-current-instance")
        );
        assert_eq!(
            event.sequence_exact.as_deref(),
            Some("18446744073709551615")
        );
        let crate::models::gui_core::GuiEventData::Unknown(payload) = event.payload else {
            panic!("unknown event must remain visible");
        };
        assert_eq!(
            payload.message.as_deref(),
            Some("unsupported zero event type")
        );
        assert_eq!(payload.summary.unwrap()["public_count"], 5);
    }

    #[test]
    fn event_identity_must_match_the_bound_runtime_when_present() {
        let runtime = json!({"core_instance_id":"current"});
        assert!(event_matches_runtime(
            &json!({"core_instance_id":"current"}),
            &runtime
        ));
        assert!(!event_matches_runtime(
            &json!({"core_instance_id":"old"}),
            &runtime
        ));
        assert!(event_matches_runtime(
            &json!({"coreInstanceId":"current"}),
            &runtime
        ));
        assert!(event_matches_runtime(
            &json!({"event_type":"legacy"}),
            &runtime
        ));
    }

    #[test]
    fn idle_zero_session_runtime_skips_periodic_active_flow_reconcile() {
        assert!(!should_reconcile_active_flows(0, false));
        assert!(should_reconcile_active_flows(0, true));
        assert!(should_reconcile_active_flows(3, false));
        assert!(should_reconcile_active_flows(3, true));
    }

    #[test]
    fn skewed_event_timestamp_normalizes_to_host_clock_for_rate_sampling() {
        let now = 1_796_980_000_000_u64;
        assert_eq!(
            effective_traffic_sampled_at(Some(now - 500), now),
            now - 500
        );
        assert_eq!(effective_traffic_sampled_at(Some(now - 15_000), now), now);
        assert_eq!(effective_traffic_sampled_at(Some(now + 15_000), now), now);
        assert_eq!(effective_traffic_sampled_at(None, now), now);
    }
}

#[cfg(all(test, unix))]
pub(crate) mod ipc_tests;
