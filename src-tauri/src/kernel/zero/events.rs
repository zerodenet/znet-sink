//! Zero kernel event normalization.
//!
//! Maps raw `ApiEvent` JSON from the kernel into typed `GuiEvent`
//! payloads. The IPC transport delivers opaque JSON; this module
//! adds the kernel-specific interpretation layer.

use serde_json::Value;

use crate::models::gui_core::{
    GuiConfigChangedEvent, GuiCoreHealth, GuiEvent, GuiEventData, GuiIpcStatusEvent,
    GuiPolicyMember, GuiPolicyProbeCompletedEvent, GuiPolicySelectedEvent, GuiStackStatusEvent,
    GuiTunStatusEvent, GuiUnknownEvent, GuiWarningEvent,
};

use super::parsing::{
    normalize_version, parse_connection, parse_device_load, parse_dns_query_record,
    parse_passive_relay_health, parse_stats, string_at, u64_at,
};

/// Normalize a raw kernel event into a typed `GuiEvent`.
pub fn normalize_event(source: &Value) -> GuiEvent {
    let source_event_type = string_at(source, &["event_type", "eventType", "type"])
        .unwrap_or_else(|| "unknown".to_string());
    let payload = source.get("payload").unwrap_or(source);

    GuiEvent {
        event_type: gui_event_type(&source_event_type).to_string(),
        source_event_type,
        event_id: string_at(source, &["event_id", "eventId"]),
        sequence: u64_at(source, &["sequence"]),
        sequence_exact: u64_at(source, &["sequence"]).map(|v| v.to_string()),
        core_instance_id: string_at(source, &["core_instance_id"]),
        occurred_at_unix_ms: u64_at(source, &["occurred_at_unix_ms", "occurredAtUnixMs"]),
        payload: normalize_payload(
            string_at(source, &["event_type", "eventType", "type"])
                .as_deref()
                .unwrap_or("unknown"),
            payload,
        ),
    }
}

/// Map a kernel event type to a GUI event type.
pub fn gui_event_type(source_event_type: &str) -> &'static str {
    match source_event_type {
        "engine.started" | "engine.stopped" => "core.statusChanged",
        "engine.warning" => "core.warning",
        "config.changed" => "core.configChanged",
        "flow.started" => "connection.started",
        "flow.routed" => "connection.updated",
        "flow.updated" => "connection.updated",
        "flow.completed" => "connection.closed",
        "flow.snapshot" => "connection.snapshot",
        "probe.changed" | "probe.progress" | "policy.evaluated" => "probe.invalidated",
        "policy.selected" => "policy.selected",
        "policy.probe.completed" => "policy.probeCompleted",
        "policy.passive_relay_health.changed" => "policy.passiveRelayHealthChanged",
        "stats.sampled" => "traffic.sampled",
        "stats.scopes_sampled" => "traffic.scopesSampled",
        "stats.host_interfaces_sampled" => "traffic.hostInterfacesSampled",
        "stats.device_load_sampled" => "deviceLoad.sampled",
        "stats.reset" => "traffic.reset",
        "dns.query.completed" => "dns.queryCompleted",
        "packet_route.closed" => "packetRoute.closed",
        "endpoint.state_changed" => "endpoint.stateChanged",
        "endpoint.stats_sampled" => "endpoint.statsSampled",
        // TUN virtual network interface
        "tun.started" | "tun.stopped" => "tun.statusChanged",
        "tun.error" => "tun.error",
        // Network stack (SystemStack / proxy)
        "stack.started" | "stack.stopped" | "stack.degraded" => "stack.statusChanged",
        // IPC client connection lifecycle (v0.0.11+)
        "ipc.connected" => "core.ipcStatus",
        "ipc.disconnected" => "core.ipcStatus",
        _ => "core.unknownEvent",
    }
}

fn normalize_payload(source_event_type: &str, payload: &Value) -> GuiEventData {
    match source_event_type {
        "engine.started" => GuiEventData::CoreStatus(GuiCoreHealth {
            healthy: true,
            engine_version: normalize_version(string_at(
                payload,
                &["build_id", "version", "engine_version"],
            )),
            started_at_unix_ms: u64_at(payload, &["started_at_unix_ms", "startedAtUnixMs"]),
            ..Default::default()
        }),
        "engine.stopped" => GuiEventData::CoreStatus(GuiCoreHealth {
            healthy: false,
            engine_version: normalize_version(string_at(
                payload,
                &["build_id", "version", "engine_version"],
            )),
            started_at_unix_ms: u64_at(payload, &["started_at_unix_ms", "startedAtUnixMs"]),
            ..Default::default()
        }),
        "engine.warning" => GuiEventData::CoreWarning(GuiWarningEvent {
            code: string_at(payload, &["code"]),
            message: string_at(payload, &["message"]).unwrap_or_else(|| "core warning".to_string()),
        }),
        "config.changed" => GuiEventData::ConfigChanged(GuiConfigChangedEvent {
            changed_at_unix_ms: u64_at(payload, &["changed_at_unix_ms", "changedAtUnixMs"]),
        }),
        "flow.started" | "flow.routed" | "flow.updated" | "flow.completed" => {
            parse_connection(payload)
                .map(Box::new)
                .map(GuiEventData::Connection)
                .unwrap_or_else(|| unknown_payload("invalid flow event payload", payload))
        }
        "flow.snapshot" => {
            let connections = payload
                .get("records")
                .and_then(Value::as_array)
                .map(|records| records.iter().filter_map(parse_connection).collect())
                .unwrap_or_default();
            GuiEventData::Connections(connections)
        }
        "probe.changed" | "probe.progress" | "policy.evaluated" => GuiEventData::ProbeInvalidated,
        "policy.selected" => parse_policy_selected(payload)
            .map(GuiEventData::PolicySelected)
            .unwrap_or_else(|| unknown_payload("invalid policy.selected event payload", payload)),
        "policy.probe.completed" => parse_policy_probe_completed(payload)
            .map(GuiEventData::PolicyProbeCompleted)
            .unwrap_or_else(|| {
                unknown_payload("invalid policy.probe.completed event payload", payload)
            }),
        "policy.passive_relay_health.changed" => GuiEventData::PassiveRelayHealthChanged(
            parse_passive_relay_health(payload)
                .and_then(|parsed| serde_json::to_value(parsed).ok())
                .unwrap_or_else(|| payload.clone()),
        ),
        "stats.sampled" => GuiEventData::TrafficStats(parse_stats(payload)),
        "stats.scopes_sampled" | "stats.host_interfaces_sampled" | "stats.reset" => {
            GuiEventData::TrafficObservation(super::traffic::wire::exact(payload.clone()))
        }
        "stats.device_load_sampled" => GuiEventData::DeviceLoadSampled(
            parse_device_load(payload)
                .and_then(|parsed| serde_json::to_value(parsed).ok())
                .unwrap_or_else(|| payload.clone()),
        ),
        "dns.query.completed" => GuiEventData::DnsQueryCompleted(
            parse_dns_query_record(payload)
                .and_then(|parsed| serde_json::to_value(parsed).ok())
                .unwrap_or_else(|| payload.clone()),
        ),
        "packet_route.closed" => GuiEventData::PacketRouteClosed(payload.clone()),
        "endpoint.state_changed" => GuiEventData::EndpointStateChanged(payload.clone()),
        "endpoint.stats_sampled" => GuiEventData::EndpointStatsSampled(payload.clone()),
        // TUN virtual network interface events
        "tun.started" => GuiEventData::TunStatus(GuiTunStatusEvent {
            state: "started".to_string(),
            interface_name: string_at(
                payload,
                &[
                    "interface_name",
                    "interfaceName",
                    "name",
                    "tun_name",
                    "tunName",
                ],
            ),
            address: string_at(payload, &["address", "addr", "ip", "bind"]),
            message: None,
        }),
        "tun.stopped" => GuiEventData::TunStatus(GuiTunStatusEvent {
            state: "stopped".to_string(),
            interface_name: string_at(
                payload,
                &[
                    "interface_name",
                    "interfaceName",
                    "name",
                    "tun_name",
                    "tunName",
                ],
            ),
            address: None,
            message: string_at(payload, &["message", "reason"]),
        }),
        "tun.error" => GuiEventData::TunStatus(GuiTunStatusEvent {
            state: "error".to_string(),
            interface_name: string_at(
                payload,
                &[
                    "interface_name",
                    "interfaceName",
                    "name",
                    "tun_name",
                    "tunName",
                ],
            ),
            address: None,
            message: string_at(payload, &["message", "error", "reason"])
                .or_else(|| Some("TUN interface error".to_string())),
        }),
        // Network stack status (SystemStack / proxy stack)
        "stack.started" => GuiEventData::StackStatus(GuiStackStatusEvent {
            state: "started".to_string(),
            mode: string_at(payload, &["mode", "stack_mode", "stackMode"]),
            message: None,
        }),
        "stack.stopped" => GuiEventData::StackStatus(GuiStackStatusEvent {
            state: "stopped".to_string(),
            mode: string_at(payload, &["mode", "stack_mode", "stackMode"]),
            message: string_at(payload, &["message", "reason"]),
        }),
        "stack.degraded" => GuiEventData::StackStatus(GuiStackStatusEvent {
            state: "degraded".to_string(),
            mode: string_at(payload, &["mode", "stack_mode", "stackMode"]),
            message: string_at(payload, &["message", "reason"])
                .or_else(|| Some("stack operating in degraded mode".to_string())),
        }),
        // IPC client connection lifecycle (v0.0.11+)
        "ipc.connected" => GuiEventData::IpcStatus(GuiIpcStatusEvent {
            active: u64_at(payload, &["active"]).unwrap_or(0) as u32,
            pipe: string_at(payload, &["pipe", "path", "peer"]),
            error: None,
        }),
        "ipc.disconnected" => GuiEventData::IpcStatus(GuiIpcStatusEvent {
            active: u64_at(payload, &["active"]).unwrap_or(0) as u32,
            pipe: string_at(payload, &["pipe", "path", "peer"]),
            error: string_at(payload, &["error"]),
        }),
        _ => unknown_payload("unsupported zero event type", payload),
    }
}

fn parse_policy_selected(payload: &Value) -> Option<GuiPolicySelectedEvent> {
    Some(GuiPolicySelectedEvent {
        policy_tag: string_at(payload, &["policy_tag", "policyTag"])?,
        policy_kind: string_at(payload, &["policy_kind", "policyKind"]),
        selected: string_at(payload, &["selected"])?,
        previous: string_at(payload, &["previous"]),
    })
}

fn parse_policy_probe_completed(payload: &Value) -> Option<GuiPolicyProbeCompletedEvent> {
    // Zero v0.0.16-dev.3 keeps the compatibility `selected` field and also
    // publishes the authoritative URLTest selection decision under
    // `selection`. Prefer the compatibility field when present, but accept the
    // nested final selection so the client can move to the dev.3 contract
    // without losing older-core compatibility.
    let selected = string_at(payload, &["selected"]).or_else(|| {
        payload
            .get("selection")
            .and_then(|selection| string_at(selection, &["selected"]))
    });
    let members = payload
        .get("members")
        .and_then(Value::as_array)
        .map(|members| {
            members
                .iter()
                .filter_map(|member| parse_policy_probe_member(member, selected.as_deref()))
                .collect()
        })
        .unwrap_or_default();

    Some(GuiPolicyProbeCompletedEvent {
        operation_id: string_at(payload, &["operation_id", "operationId"]),
        policy_tag: string_at(payload, &["policy_tag", "policyTag"])?,
        trigger: string_at(payload, &["trigger"]),
        url: string_at(payload, &["url"]),
        started_at_unix_ms: u64_at(payload, &["started_at_unix_ms", "startedAtUnixMs"]),
        completed_at_unix_ms: u64_at(payload, &["completed_at_unix_ms", "completedAtUnixMs"]),
        duration_ms: u64_at(payload, &["duration_ms", "durationMs"]),
        selected,
        members,
    })
}

/// Normalize legacy Zero trigger spellings at the kernel boundary so the
/// application layer only decides workflow semantics from one predicate.
pub fn policy_probe_is_automatic(trigger: Option<&str>) -> bool {
    trigger.is_some_and(|trigger| {
        matches!(
            trigger.trim().to_ascii_lowercase().as_str(),
            "startup" | "scheduled" | "schedule" | "timer" | "interval" | "periodic"
        )
    })
}

fn parse_policy_probe_member(payload: &Value, selected: Option<&str>) -> Option<GuiPolicyMember> {
    let tag = string_at(payload, &["target_tag", "targetTag", "tag", "name"])?;
    let alive = payload
        .get("healthy")
        .and_then(Value::as_bool)
        .or_else(|| payload.get("alive").and_then(Value::as_bool));
    let last_error = string_at(payload, &["error", "last_error", "lastError"]);
    let failure_kind = if alive == Some(false) || last_error.is_some() {
        Some(crate::client_core::classify_probe_failure(
            None,
            last_error.as_deref(),
        ))
    } else {
        None
    };
    Some(GuiPolicyMember {
        selected: selected.is_some_and(|selected| selected == tag),
        tag,
        kind: string_at(payload, &["kind", "type", "protocol"]),
        alive,
        delay_ms: u64_at(payload, &["latency_ms", "latencyMs", "delay_ms", "delayMs"]),
        last_checked_unix_ms: u64_at(
            payload,
            &[
                "last_checked_unix_ms",
                "lastCheckedUnixMs",
                "checked_at_unix_ms",
            ],
        ),
        last_error,
        failure_kind,
    })
}

fn unknown_payload(message: &'static str, payload: &Value) -> GuiEventData {
    GuiEventData::Unknown(GuiUnknownEvent {
        message: Some(message.to_string()),
        summary: Some(payload.clone()),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{parse_policy_probe_completed, policy_probe_is_automatic};

    #[test]
    fn scheduled_trigger_compatibility_is_normalized_at_zero_boundary() {
        for trigger in [
            "startup",
            "scheduled",
            "schedule",
            "timer",
            "interval",
            "periodic",
        ] {
            assert!(policy_probe_is_automatic(Some(trigger)));
        }
        assert!(!policy_probe_is_automatic(Some("manual")));
        assert!(!policy_probe_is_automatic(None));
    }

    #[test]
    fn dev3_nested_selection_is_accepted_as_final_urltest_selection() {
        let event = parse_policy_probe_completed(&json!({
            "policy_tag": "Auto Select",
            "trigger": "scheduled",
            "selection": {
                "previous_selected": "HK",
                "selected": "US",
                "best_candidate": "US",
                "switched": true,
                "reason": "better_beyond_tolerance"
            },
            "members": [
                { "target_tag": "HK", "healthy": true, "latency_ms": 90 },
                { "target_tag": "US", "healthy": true, "latency_ms": 50 }
            ]
        }))
        .expect("dev.3 policy probe event should parse");

        assert_eq!(event.selected.as_deref(), Some("US"));
        assert_eq!(event.members.len(), 2);
        assert!(!event.members[0].selected);
        assert!(event.members[1].selected);
    }

    #[test]
    fn zero_v2_runtime_events_map_to_typed_gui_events() {
        for (source_type, expected_gui_type) in [
            ("endpoint.state_changed", "endpoint.stateChanged"),
            ("endpoint.stats_sampled", "endpoint.statsSampled"),
            ("dns.query.completed", "dns.queryCompleted"),
            (
                "policy.passive_relay_health.changed",
                "policy.passiveRelayHealthChanged",
            ),
            ("stats.device_load_sampled", "deviceLoad.sampled"),
            ("packet_route.closed", "packetRoute.closed"),
        ] {
            let normalized = super::normalize_event(&json!({
                "event_type": source_type,
                "payload": { "ok": true }
            }));
            assert_eq!(normalized.event_type, expected_gui_type);
            assert!(
                !matches!(
                    normalized.payload,
                    crate::models::gui_core::GuiEventData::Unknown(_)
                ),
                "event `{source_type}` should not fall back to Unknown"
            );
        }
    }

    #[test]
    fn zero_v2_observation_events_normalize_to_camel_case_dtos() {
        let device = super::normalize_event(&json!({
            "event_type": "stats.device_load_sampled",
            "payload": {
                "core_instance_id": "inst-1",
                "sampled_at_unix_ms": 1700000000000_u64,
                "window_ms": 2000,
                "cpu_percent": 14.5,
                "cpu_accounting_basis": "windows_system_times",
                "memory": {
                    "used_bytes": 4000,
                    "total_bytes": 8000,
                    "available_bytes": 4000,
                    "accounting_basis": "windows_global_memory_status"
                },
                "process": {
                    "rss_bytes": 32_000_000,
                    "accounting_basis": "process_working_set"
                }
            }
        }));
        let crate::models::gui_core::GuiEventData::DeviceLoadSampled(payload) = device.payload
        else {
            panic!("expected DeviceLoadSampled");
        };
        assert_eq!(payload["coreInstanceId"], "inst-1");
        assert_eq!(payload["cpuPercent"], 14.5);
        assert_eq!(payload["memory"]["usedBytes"], 4000);
        assert_eq!(payload["process"]["rssBytes"], 32_000_000);

        let dns = super::normalize_event(&json!({
            "event_type": "dns.query.completed",
            "payload": {
                "query_id": 42,
                "occurred_at_unix_ms": 1700000001000_u64,
                "origin": "wire",
                "qname": "vending.test.starmerx.com",
                "qtype": "A",
                "server_tag": "endpoint-starters-dns-0",
                "outcome": "upstream_answer",
                "rcode": "NOERROR",
                "answers": ["192.168.1.119"],
                "ttl_secs": 60,
                "latency_ms": 18
            }
        }));
        let crate::models::gui_core::GuiEventData::DnsQueryCompleted(payload) = dns.payload else {
            panic!("expected DnsQueryCompleted");
        };
        assert_eq!(payload["queryId"], 42);
        assert_eq!(payload["serverTag"], "endpoint-starters-dns-0");
        assert_eq!(payload["answers"][0], "192.168.1.119");
        assert_eq!(payload["latencyMs"], 18);

        let relay = super::normalize_event(&json!({
            "event_type": "policy.passive_relay_health.changed",
            "payload": {
                "policy_tag": "Auto",
                "member_tag": "JP-01",
                "target": "example.com",
                "port": 443,
                "state": "quarantined",
                "quarantine_duration_ms": 30000
            }
        }));
        let crate::models::gui_core::GuiEventData::PassiveRelayHealthChanged(payload) =
            relay.payload
        else {
            panic!("expected PassiveRelayHealthChanged");
        };
        assert_eq!(payload["policyTag"], "Auto");
        assert_eq!(payload["memberTag"], "JP-01");
        assert_eq!(payload["state"], "quarantined");
        assert_eq!(payload["quarantineDurationMs"], 30000);
    }
}
