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
    GuiConnection, GuiConnectionListOptions, GuiEvent, GuiEventData, GuiEventPayload,
    GuiEventStatus, GuiEventSubscription,
};
use crate::state::app_state::AppState;

pub(crate) fn stop(state: &AppState) -> u64 {
    let (generation, _binding) = state.observations().stop();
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
const EVENT_RECEIVER_POLL_INTERVAL: Duration = Duration::from_millis(50);
// Push events (`flow.*`) keep the live connection table up to date with low
// latency; this periodic snapshot reconcile is a 30s safety net when flows are
// active or changed (idle zero-session runtimes skip it; gaps/reconnects resync immediately).
const ACTIVE_FLOW_RECONCILE_INTERVAL: Duration = Duration::from_secs(30);
const DEVICE_LOAD_FALLBACK_INTERVAL: Duration = Duration::from_secs(5);
// Zero emits `stats.sampled` every 1s on a healthy subscription. If no kernel
// push event arrives for 20s while request/response queries still keep the
// socket open, or if traffic recovery queries fail 5 consecutive times, the
// subscription itself has stalled and must be rebound.
const PUSH_STREAM_SILENCE_REBIND: Duration = Duration::from_secs(20);
const TRAFFIC_RECOVERY_REBIND_FAILURES: u32 = 5;
const MAX_EVENT_CLOCK_SKEW_MS: u64 = 3_000;

fn should_reconcile_active_flows(last_active_sessions: u64, flows_dirty: bool) -> bool {
    last_active_sessions > 0 || flows_dirty
}

fn should_retire_after_reconcile_failure(
    has_pending_requests: bool,
    received_recently: bool,
) -> bool {
    !has_pending_requests && !received_recently
}

fn should_retire_silent_push_stream(
    push_silence: Duration,
    consecutive_traffic_failures: u32,
    has_pending_requests: bool,
) -> bool {
    !has_pending_requests
        && (push_silence >= PUSH_STREAM_SILENCE_REBIND
            || consecutive_traffic_failures >= TRAFFIC_RECOVERY_REBIND_FAILURES)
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

    // Reconnect loop — see `core_events::subscribe_and_forward_events` for
    // the rationale. Lets the GUI event stream self-heal after the watchdog
    // restarts the kernel.
    loop {
        if !subscription.is_current() {
            return Ok(());
        }

        let conn = match connection::get_or_connect(endpoint.clone(), timeout) {
            Ok(conn) => conn,
            Err(error) => {
                emit_status(&app, generation, "offline", Some(error), None);
                sleep_interruptible(subscription, backoff);
                backoff = next_reconnect_backoff(backoff);
                continue;
            }
        };
        // Register before snapshot queries so events arriving during resync
        // remain buffered for this consumer instead of being dropped.
        let mut receiver = conn.subscribe_events();
        let observer = FlowObservation::from_connection(subscription.binding.clone(), conn.clone());
        let snapshot = match resync_snapshot(&app, subscription, &observer) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                if error.is_unavailable()
                    && should_retire_after_reconcile_failure(
                        conn.has_pending_requests(),
                        conn.received_within(ACTIVE_FLOW_RECONCILE_INTERVAL + timeout),
                    )
                {
                    conn.retire();
                }
                emit_status(&app, generation, "reconnecting", Some(error), None);
                sleep_interruptible(subscription, backoff);
                backoff = next_reconnect_backoff(backoff);
                continue;
            }
        };
        let mut runtime = snapshot.get("runtime").cloned().unwrap_or_default();
        let mut last_active_sessions = snapshot_active_sessions(&snapshot);
        backoff = MIN_RECONNECT_BACKOFF;
        emit_status(&app, generation, "subscribed", None, Some(snapshot));
        let mut next_active_flow_reconcile = Instant::now() + ACTIVE_FLOW_RECONCILE_INTERVAL;
        let mut flows_dirty = false;
        let mut last_push_event_at = Instant::now();
        let mut traffic_recovery = crate::services::traffic_sampler::Recovery::new(Instant::now());
        let mut traffic_error = None;
        let mut traffic_recovery_failures: u32 = 0;
        let mut last_device_load_at = Instant::now() - DEVICE_LOAD_FALLBACK_INTERVAL;
        let mut device_load_supported: Option<bool> = None;
        let mut raw_kernel_sequences: std::collections::HashMap<String, u64> =
            std::collections::HashMap::new();
        let mut next_traffic_aggregator_tick = Instant::now() + Duration::from_secs(1);

        let mut closed = false;
        while subscription.is_current() {
            // This forwarder keeps the old connection (and therefore its
            // broadcast sender) alive. The receiver cannot report `Closed`
            // merely because the shared transport was retired by the watchdog
            // or another failed IPC request. Observe transport liveness
            // explicitly and move onto the replacement subscription.
            if !conn.is_alive() {
                closed = true;
                break;
            }

            let receiver_idle = match receiver.try_recv() {
                Ok(source_event) => {
                    if !subscription.is_current() {
                        return Ok(());
                    }
                    if connection::is_gap_event(&source_event) {
                        raw_kernel_sequences.clear();
                        crate::services::traffic_aggregator::note_raw_kernel_gap(&app);
                        emit_status(
                            &app,
                            generation,
                            "reconnecting",
                            Some(AppError {
                                code: "event_gap",
                                message: "事件超出传输预算，正在重新读取权威快照".into(),
                                details: None,
                            }),
                            None,
                        );
                        receiver = conn.subscribe_events();
                        match resync_snapshot(&app, subscription, &observer) {
                            Ok(snapshot) => {
                                runtime = snapshot.get("runtime").cloned().unwrap_or_default();
                                last_active_sessions = snapshot_active_sessions(&snapshot);
                                last_push_event_at = Instant::now();
                                traffic_recovery_failures = 0;
                                emit_status(&app, generation, "subscribed", None, Some(snapshot));
                                continue;
                            }
                            Err(_) => {
                                closed = true;
                                break;
                            }
                        }
                    }
                    if !event_matches_runtime(&source_event, &runtime) {
                        // A peer can replace its runtime without closing IPC.
                        // Acquire a new baseline before forwarding that instance.
                        closed = true;
                        break;
                    }
                    last_push_event_at = Instant::now();
                    let event = events::normalize_event(&source_event);
                    if let (Some(seq), Some(instance_id)) =
                        (event.sequence, event.core_instance_id.as_deref())
                    {
                        if let Some(prev) = raw_kernel_sequences.get(instance_id).copied() {
                            if seq > prev.saturating_add(1) {
                                crate::services::traffic_aggregator::note_raw_kernel_gap(&app);
                            }
                        }
                        if raw_kernel_sequences.len() >= 4
                            && !raw_kernel_sequences.contains_key(instance_id)
                        {
                            raw_kernel_sequences.clear();
                        }
                        raw_kernel_sequences.insert(instance_id.to_string(), seq);
                    }
                    match &event.payload {
                        GuiEventData::PolicyProbeCompleted(probe) => {
                            crate::services::probe::record_policy_probe_completed(&app, probe);
                            crate::services::runtime_state::schedule_refresh(
                                &app,
                                crate::services::runtime_state::RefreshScope::Full,
                            );
                        }
                        GuiEventData::ProbeInvalidated => {
                            let _ = app.emit("client-core:probe-invalidated", ());
                            if event.source_event_type != "probe.progress" {
                                crate::services::runtime_state::schedule_refresh(
                                    &app,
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
                                &app,
                                crate::services::runtime_state::RefreshScope::Full,
                            );
                        }
                        GuiEventData::Connection(conn) => {
                            flows_dirty = true;
                            crate::services::overview_aggregator::apply_connection_event(
                                generation,
                                &event.event_type,
                                conn,
                            );
                        }
                        GuiEventData::Connections(conns) => {
                            flows_dirty = true;
                            crate::services::overview_aggregator::seed_connections(
                                generation, conns,
                            );
                        }
                        GuiEventData::DnsQueryCompleted(val) => {
                            crate::services::overview_aggregator::apply_dns_query_value(
                                generation, val,
                            );
                        }
                        GuiEventData::DeviceLoadSampled(_) => {
                            last_device_load_at = Instant::now();
                            device_load_supported = Some(true);
                        }
                        GuiEventData::TrafficStats(stats) => {
                            last_active_sessions = stats.active_sessions;
                            traffic_recovery_failures = 0;
                            if stats.active_sessions > 0
                                && crate::services::overview_aggregator::active_flow_count() == 0
                            {
                                flows_dirty = true;
                            }
                            // Zero already emits `stats.sampled` every second.
                            // Reuse the normalized typed payload for tray rates,
                            // traffic-ball updates and the one-off snapshot baseline
                            // instead of issuing a second periodic stats query.
                            let received_at = crate::services::common::now_unix_ms();
                            let raw_sampled_at = event.occurred_at_unix_ms.unwrap_or(received_at);
                            let effective_sampled_at = effective_traffic_sampled_at(
                                event.occurred_at_unix_ms,
                                received_at,
                            );
                            traffic_recovery.pushed(Instant::now(), raw_sampled_at, received_at);
                            crate::services::traffic_sampler::handle_stats_sample(
                                &app,
                                stats,
                                effective_sampled_at,
                                generation,
                            );
                        }
                        GuiEventData::TrafficObservation(data) => {
                            crate::services::traffic_aggregator::apply_kernel_event(
                                &app,
                                &event.event_type,
                                data,
                            );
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
                        crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(&app);
                        crate::services::runtime_state::schedule_refresh(
                            &app,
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
                        "dns.queryCompleted" => {
                            crate::services::overview_aggregator::dns_detail_subscribed()
                        }
                        "traffic.scopesSampled"
                        | "traffic.hostInterfacesSampled"
                        | "traffic.reset" => false,
                        _ => true,
                    };
                    if detail_allowed && filter.matches(&source_event, Some(&event.event_type)) {
                        emit_gui_event(
                            &app,
                            GuiEventPayload {
                                generation,
                                event: project_for_ui(event),
                            },
                        );
                    }
                    false
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {
                    raw_kernel_sequences.clear();
                    crate::services::traffic_aggregator::note_raw_kernel_gap(&app);
                    emit_status(
                        &app,
                        generation,
                        "reconnecting",
                        Some(AppError {
                            code: "event_gap",
                            message: "事件读取存在缺口，正在重新读取权威快照".into(),
                            details: None,
                        }),
                        None,
                    );
                    receiver = conn.subscribe_events();
                    // A lagged receiver has lost one or more flow deltas.
                    // Re-establish an authoritative baseline instead of
                    // silently leaving the live connection page stale.
                    match resync_snapshot(&app, subscription, &observer) {
                        Ok(snapshot) => {
                            runtime = snapshot.get("runtime").cloned().unwrap_or_default();
                            last_active_sessions = snapshot_active_sessions(&snapshot);
                            last_push_event_at = Instant::now();
                            traffic_recovery_failures = 0;
                            emit_status(&app, generation, "subscribed", None, Some(snapshot))
                        }
                        Err(error) => {
                            emit_status(&app, generation, "reconnecting", Some(error), None);
                            closed = true;
                            break;
                        }
                    }
                    next_active_flow_reconcile = Instant::now() + ACTIVE_FLOW_RECONCILE_INTERVAL;
                    false
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Closed) => {
                    closed = true;
                    break;
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Empty) => true,
            };

            if traffic_recovery.due(Instant::now()) {
                if should_retire_silent_push_stream(
                    last_push_event_at.elapsed(),
                    traffic_recovery_failures,
                    conn.has_pending_requests(),
                ) {
                    crate::services::file_logger::line(&format!(
                        "event push stream stalled (silent={}s, traffic_recovery_failures={}) while transport remained open; retiring transport to re-subscribe",
                        last_push_event_at.elapsed().as_secs(),
                        traffic_recovery_failures,
                    ));
                    conn.retire();
                    closed = true;
                    break;
                }
                // A live transport and successful flow queries do not prove
                // that traffic pushes are still arriving. Recover only this
                // missing observation without immediately tearing down the stream;
                // fall back to the pinned connection if the short single-shot
                // probe fails under high CPU load.
                let result =
                    match tauri::async_runtime::block_on(traffic_once(&subscription.binding)) {
                        Ok(ok) => Ok(ok),
                        Err(short_err) => {
                            tauri::async_runtime::block_on(observer.traffic()).or(Err(short_err))
                        }
                    };
                if !subscription.is_current() {
                    return Ok(());
                }
                match result {
                    Ok((identity, stats)) => {
                        if !event_matches_runtime(&identity, &runtime) {
                            closed = true;
                            break;
                        }
                        traffic_recovery_failures = 0;
                        last_active_sessions = stats.active_sessions;
                        if stats.active_sessions > 0
                            && crate::services::overview_aggregator::active_flow_count() == 0
                        {
                            flows_dirty = true;
                            next_active_flow_reconcile = Instant::now();
                        }
                        crate::services::traffic_sampler::handle_stats_sample(
                            &app,
                            &stats,
                            crate::services::common::now_unix_ms(),
                            generation,
                        );
                        traffic_error = None;
                    }
                    Err(error) => {
                        traffic_recovery_failures = traffic_recovery_failures.saturating_add(1);
                        if traffic_error.as_ref() != Some(&error.message) {
                            crate::services::file_logger::line(&format!(
                                "traffic recovery query failed: {}",
                                error.message
                            ));
                            traffic_error = Some(error.message);
                        }
                    }
                }
            }

            if Instant::now() >= next_active_flow_reconcile {
                if should_reconcile_active_flows(last_active_sessions, flows_dirty) {
                    // Flow pushes remain the low-latency path, but the active-flow
                    // query is the authoritative state. Reconcile it periodically
                    // when sessions are active so a dropped/quiet push stream cannot
                    // freeze the live page, while staying silent on an idle runtime.
                    match resync_active_connections(&observer) {
                        Ok(connections) => {
                            flows_dirty = false;
                            crate::services::overview_aggregator::seed_connections(
                                generation,
                                &connections,
                            );
                            if crate::services::overview_aggregator::connections_detail_subscribed()
                            {
                                emit_connection_snapshot(&app, generation, connections);
                            }
                        }
                        Err(error) if error.is_unavailable() => {
                            // A kernel may serialize a long command such as
                            // `tun.start`, causing this cheap read to hit its own
                            // shorter deadline. Never close the shared transport
                            // while another request is still legitimately pending,
                            // or while events/responses have arrived recently.
                            let received_recently =
                                conn.received_within(ACTIVE_FLOW_RECONCILE_INTERVAL + timeout);
                            if should_retire_after_reconcile_failure(
                                conn.has_pending_requests(),
                                received_recently,
                            ) {
                                conn.retire();
                                closed = true;
                                break;
                            }
                        }
                        Err(_) => {
                            // A supported kernel can still reject a particular
                            // query. Keep event delivery alive in that case.
                        }
                    }
                }
                next_active_flow_reconcile = Instant::now() + ACTIVE_FLOW_RECONCILE_INTERVAL;
            }

            if device_load_supported != Some(false)
                && last_device_load_at.elapsed() >= DEVICE_LOAD_FALLBACK_INTERVAL
            {
                last_device_load_at = Instant::now();
                let query_result = match app.try_state::<AppState>() {
                    Some(state) => match state.active_kernel() {
                        Ok(adapter) if adapter.descriptor().capabilities.device_load => {
                            let opts = state
                                .get_app_config()
                                .ok()
                                .map(|cfg| {
                                    crate::services::core_config::ipc_options_from_app_config(
                                        &cfg.core,
                                    )
                                })
                                .unwrap_or_default();
                            tauri::async_runtime::block_on(adapter.device_load(opts))
                        }
                        Ok(_) => Ok(None),
                        Err(error) => Err(error),
                    },
                    None => Ok(None),
                };
                match query_result {
                    Ok(Some(snapshot)) => {
                        device_load_supported = Some(true);
                        if subscription.is_current() {
                            if let Ok(payload) = serde_json::to_value(&snapshot) {
                                emit_gui_event(
                                    &app,
                                    GuiEventPayload {
                                        generation,
                                        event: GuiEvent {
                                            event_type: "deviceLoad.sampled".to_string(),
                                            source_event_type: "gui.deviceLoadPoll".to_string(),
                                            event_id: None,
                                            sequence: None,
                                            sequence_exact: None,
                                            core_instance_id: None,
                                            occurred_at_unix_ms: Some(snapshot.sampled_at_unix_ms),
                                            payload: GuiEventData::DeviceLoadSampled(payload),
                                        },
                                    },
                                );
                            }
                        }
                    }
                    Ok(None) => {
                        device_load_supported = Some(false);
                    }
                    Err(error) if !error.is_unavailable() => {
                        device_load_supported = Some(false);
                    }
                    Err(_) => {}
                }
            }

            crate::services::overview_aggregator::flush_if_due(
                &app,
                generation,
                Instant::now(),
                false,
            );
            if Instant::now() >= next_traffic_aggregator_tick {
                next_traffic_aggregator_tick = Instant::now() + Duration::from_secs(1);
                crate::services::traffic_aggregator::tick(&app);
            }

            // Drain bursts without adding latency or an artificial events/sec
            // ceiling. Only back off when the local broadcast queue is empty.
            if receiver_idle {
                std::thread::sleep(EVENT_RECEIVER_POLL_INTERVAL);
            }
        }

        if !subscription.is_current() {
            return Ok(());
        }
        if closed {
            emit_status(&app, generation, "reconnecting", None, None);
            sleep_interruptible(subscription, backoff);
            backoff = next_reconnect_backoff(backoff);
        }
    }
}

fn event_matches_runtime(event: &Value, runtime: &Value) -> bool {
    let instance = |value: &Value| {
        value
            .get("core_instance_id")
            .or_else(|| value.get("coreInstanceId"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    match instance(event) {
        Some(id) => instance(runtime).as_deref() == Some(id.as_str()),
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

fn resync_snapshot(
    app: &AppHandle,
    subscription: &Subscription,
    observer: &FlowObservation,
) -> AppResult<Value> {
    let snapshot = tauri::async_runtime::block_on(observer.snapshot())?;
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
    Ok(snapshot)
}

fn resync_active_connections(observer: &FlowObservation) -> AppResult<Vec<GuiConnection>> {
    tauri::async_runtime::block_on(observer.active(Some(GuiConnectionListOptions {
        limit: Some(500),
        inbound_tag: None,
        principal_key: None,
    })))
    .map(|connections| connections.items)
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
        should_reconcile_active_flows, should_retire_after_reconcile_failure,
        should_retire_silent_push_stream, PUSH_STREAM_SILENCE_REBIND,
        TRAFFIC_RECOVERY_REBIND_FAILURES,
    };
    use serde_json::json;
    use std::time::Duration;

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
    fn reconcile_timeout_never_retires_a_busy_or_recent_connection() {
        assert!(!should_retire_after_reconcile_failure(true, false));
        assert!(!should_retire_after_reconcile_failure(false, true));
        assert!(!should_retire_after_reconcile_failure(true, true));
        assert!(should_retire_after_reconcile_failure(false, false));
    }

    #[test]
    fn idle_zero_session_runtime_skips_periodic_active_flow_reconcile() {
        assert!(!should_reconcile_active_flows(0, false));
        assert!(should_reconcile_active_flows(0, true));
        assert!(should_reconcile_active_flows(3, false));
        assert!(should_reconcile_active_flows(3, true));
    }

    #[test]
    fn silent_push_stream_retires_after_threshold_unless_requests_are_in_flight() {
        assert!(!should_retire_silent_push_stream(
            Duration::from_secs(19),
            0,
            false
        ));
        assert!(!should_retire_silent_push_stream(
            PUSH_STREAM_SILENCE_REBIND,
            0,
            true
        ));
        assert!(should_retire_silent_push_stream(
            PUSH_STREAM_SILENCE_REBIND,
            0,
            false
        ));
        assert!(!should_retire_silent_push_stream(
            Duration::from_secs(1),
            TRAFFIC_RECOVERY_REBIND_FAILURES - 1,
            false
        ));
        assert!(should_retire_silent_push_stream(
            Duration::from_secs(1),
            TRAFFIC_RECOVERY_REBIND_FAILURES,
            false
        ));
        assert!(!should_retire_silent_push_stream(
            Duration::from_secs(1),
            TRAFFIC_RECOVERY_REBIND_FAILURES,
            true
        ));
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
