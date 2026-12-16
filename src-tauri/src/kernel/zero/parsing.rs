//! Pure JSON parsing helpers for Zero kernel responses.
//!
//! All functions are pure (no I/O, no state). They accept a `&Value`
//! and return parsed GUI model types. This separation makes the
//! parsing logic trivially testable without kernel IPC.

#[cfg(feature = "tool-dns")]
use crate::models::gui_core::GuiFakeIpClearResult;
#[cfg(feature = "tool-node-probe")]
use crate::models::gui_core::GuiTargetProbeResult;
use serde_json::Value;

use crate::errors::{AppError, AppResult};
use crate::models::gui_core::{
    GuiApiContractVersions, GuiCapabilityEndpoint, GuiCapabilityState, GuiConfigImpactItem,
    GuiConfigPlanApplyResult, GuiConnection, GuiConnectionAddressFamilyFallback,
    GuiConnectionCloseResult, GuiConnectionEgressContext, GuiConnectionList,
    GuiConnectionNetworkContext, GuiConnectionNetworkInterface, GuiConnectionRouteLookup,
    GuiConnectionSocketBinding, GuiContractVersionRange, GuiControlLinkHealth, GuiCoreHealth,
    GuiDeviceCapacity, GuiDeviceInterfaceLoad, GuiDeviceLoadSnapshot, GuiDnsQueryRecord,
    GuiFeatureStatus, GuiOutboundDeviceHealth, GuiPassiveRelayHealthChangedEvent, GuiPolicyGroup,
    GuiPolicyMember, GuiPolicySelectionResult, GuiProcessLoad, GuiProtocolCapability,
    GuiTrafficStats, GuiZeroCapabilities,
};

// ── Response envelope helpers ───────────────────────────────────────

/// Unwrap a `CoreCallResult`'s optional response/error into a raw `Value`.
pub fn unwrap_call_result(response: Option<Value>, error: Option<AppError>) -> AppResult<Value> {
    if let Some(error) = error {
        return Err(error);
    }

    let response = response.ok_or_else(|| AppError::internal("core returned no response"))?;
    unwrap_core_envelope(response)
}

/// Strip the `{"ok":bool, "result":...}` envelope.
///
/// If `ok` is `false`, returns an error. Otherwise returns the `result`
/// field (or the raw object if no envelope is detected).
pub fn unwrap_core_envelope(response: Value) -> AppResult<Value> {
    let Some(object) = response.as_object() else {
        return Ok(response);
    };

    if let Some(false) = object.get("ok").and_then(Value::as_bool) {
        return Err(AppError::core_response(Value::Object(object.clone())));
    }
    if object.contains_key("ok") {
        return Ok(object.get("result").cloned().unwrap_or(Value::Null));
    }

    Ok(Value::Object(object.clone()))
}

/// Strip the `{"ok":bool, "result":{variant_key:...}}` envelope AND
/// unwrap the externally-tagged QueryResponse variant.
///
/// IPC Query responses use `result.health`, `result.active_flows`, etc.
/// This helper strips both the envelope and the variant wrapper.
/// Falls back to the raw `result` when the variant key is not present
/// (backward-compatible with older kernels or flat shapes).
///
/// Production code uses the split approach (unwrap_core_envelope + local
/// variant unwrapping in queries.rs). This combined helper is kept for
/// test ergonomics.
#[allow(dead_code)]
pub fn unwrap_query_variant(response: Value, variant: &str) -> AppResult<Value> {
    let inner = unwrap_core_envelope(response)?;

    // Try to unwrap the variant key: result.{variant}
    if let Some(obj) = inner.as_object() {
        if let Some(variant_data) = obj.get(variant) {
            return Ok(variant_data.clone());
        }
    }

    // Fallback: result is already the inner data (flat shape or old kernel)
    Ok(inner)
}

// ── Parsers ─────────────────────────────────────────────────────────

/// Read product metadata before the generic envelope decoder discards it.
/// Never use locally compiled API constants as the connected kernel's version.
pub(super) fn response_kernel_version(response: &Value) -> Option<String> {
    if response.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    normalize_version(normalize_optional(
        response
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_owned),
    ))
    .filter(|version| !version.is_empty())
}

pub(super) fn parse_health_response(
    response: Option<Value>,
    error: Option<AppError>,
) -> AppResult<GuiCoreHealth> {
    let version = response.as_ref().and_then(response_kernel_version);
    let result = unwrap_call_result(response, error)?;
    let mut health = parse_health(result.get("health").unwrap_or(&result));
    health.engine_version = version.or(health.engine_version);
    Ok(health)
}

pub fn parse_health(value: &Value) -> GuiCoreHealth {
    GuiCoreHealth {
        healthy: bool_at(value, &["healthy"]).unwrap_or(true),
        engine_version: normalize_version(string_at(
            value,
            &[
                "engine_build_id",
                "engine_version",
                "engineVersion",
                "version",
            ],
        )),
        started_at_unix_ms: u64_at(
            value,
            &["started_at_unix_ms", "startedAtUnixMs", "started_at"],
        ),
        outbound_devices: value
            .get("outbound_devices")
            .or_else(|| value.get("outboundDevices"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|device| {
                Some(GuiOutboundDeviceHealth {
                    tag: string_at(device, &["tag"])?,
                    peer_index: u64_at(device, &["peer_index", "peerIndex"])?,
                    state: string_at(device, &["state"]).unwrap_or_else(|| "unknown".into()),
                    last_handshake_age_ms: u64_at(
                        device,
                        &["last_handshake_age_ms", "lastHandshakeAgeMs"],
                    ),
                    last_authenticated_packet_age_ms: u64_at(
                        device,
                        &[
                            "last_authenticated_packet_age_ms",
                            "lastAuthenticatedPacketAgeMs",
                        ],
                    ),
                    endpoint_resolution_failed: bool_at(
                        device,
                        &["endpoint_resolution_failed", "endpointResolutionFailed"],
                    )
                    .unwrap_or(false),
                })
            })
            .collect(),
        control_link: value
            .get("control_link")
            .or_else(|| value.get("controlLink"))
            .and_then(|link| {
                let phase = string_at(link, &["phase"])?;
                Some(GuiControlLinkHealth {
                    phase,
                    connected_url: string_at(link, &["connected_url", "connectedUrl"]),
                    active_subscription: string_at(
                        link,
                        &["active_subscription", "activeSubscription"],
                    ),
                    consecutive_failures: u64_at(
                        link,
                        &["consecutive_failures", "consecutiveFailures"],
                    )
                    .unwrap_or(0),
                    next_backoff_ms: u64_at(link, &["next_backoff_ms", "nextBackoffMs"]),
                    last_error: string_at(link, &["last_error", "lastError"]),
                })
            }),
    }
}

pub fn parse_stats(value: &Value) -> GuiTrafficStats {
    let stats = nested_value(value, &["stats"]).unwrap_or(value);
    GuiTrafficStats {
        active_sessions: u64_at(stats, &["active_sessions", "activeSessions"]).unwrap_or(0),
        total_started: u64_at(stats, &["total_started", "totalStarted"]).unwrap_or(0),
        completed_sessions: u64_at(stats, &["completed_sessions", "completedSessions"])
            .unwrap_or(0),
        failed_sessions: u64_at(stats, &["failed_sessions", "failedSessions"]).unwrap_or(0),
        blocked_sessions: u64_at(stats, &["blocked_sessions", "blockedSessions"]).unwrap_or(0),
        direct_sessions: u64_at(stats, &["direct_sessions", "directSessions"]).unwrap_or(0),
        chained_sessions: u64_at(stats, &["chained_sessions", "chainedSessions"]).unwrap_or(0),
        bytes_up: u64_at(stats, &["bytes_up", "bytesUp", "upload", "tx"]).unwrap_or(0),
        bytes_down: u64_at(stats, &["bytes_down", "bytesDown", "download", "rx"]).unwrap_or(0),
    }
}

fn f64_at(value: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
    })
}

fn parse_device_capacity(value: &Value) -> Option<GuiDeviceCapacity> {
    if !value.is_object() {
        return None;
    }
    Some(GuiDeviceCapacity {
        used_bytes: u64_at(value, &["used_bytes", "usedBytes"])?,
        total_bytes: u64_at(value, &["total_bytes", "totalBytes"])?,
        available_bytes: u64_at(value, &["available_bytes", "availableBytes"])?,
        accounting_basis: string_at(value, &["accounting_basis", "accountingBasis"])
            .unwrap_or_default(),
    })
}

fn parse_process_load(value: &Value) -> Option<GuiProcessLoad> {
    if !value.is_object() {
        return None;
    }
    let load = GuiProcessLoad {
        rss_bytes: u64_at(value, &["rss_bytes", "rssBytes"]),
        cgroup_memory_bytes: u64_at(value, &["cgroup_memory_bytes", "cgroupMemoryBytes"]),
        cgroup_memory_limit_bytes: u64_at(
            value,
            &["cgroup_memory_limit_bytes", "cgroupMemoryLimitBytes"],
        ),
        accounting_basis: string_at(value, &["accounting_basis", "accountingBasis"])
            .unwrap_or_default(),
    };
    let populated = load.rss_bytes.is_some()
        || load.cgroup_memory_bytes.is_some()
        || load.cgroup_memory_limit_bytes.is_some()
        || !load.accounting_basis.is_empty();
    populated.then_some(load)
}

pub fn parse_device_load(value: &Value) -> Option<GuiDeviceLoadSnapshot> {
    let snapshot = value
        .get("device_load")
        .or_else(|| value.get("deviceLoad"))
        .unwrap_or(value);
    if !snapshot.is_object() {
        return None;
    }
    let sampled_at_unix_ms = u64_at(snapshot, &["sampled_at_unix_ms", "sampledAtUnixMs"])?;
    let network = snapshot
        .get("network")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(GuiDeviceInterfaceLoad {
                        name: string_at(item, &["name"])?,
                        display_name: string_at(item, &["display_name", "displayName"]),
                        accounting_basis: string_at(item, &["accounting_basis", "accountingBasis"])
                            .unwrap_or_default(),
                        rx_bytes_per_second: f64_at(
                            item,
                            &["rx_bytes_per_second", "rxBytesPerSecond"],
                        ),
                        tx_bytes_per_second: f64_at(
                            item,
                            &["tx_bytes_per_second", "txBytesPerSecond"],
                        ),
                    })
                })
                .collect()
        });
    Some(GuiDeviceLoadSnapshot {
        core_instance_id: string_at(snapshot, &["core_instance_id", "coreInstanceId"])
            .unwrap_or_default(),
        sampled_at_unix_ms,
        window_ms: u64_at(snapshot, &["window_ms", "windowMs"]),
        cpu_percent: f64_at(snapshot, &["cpu_percent", "cpuPercent"]),
        cpu_accounting_basis: string_at(snapshot, &["cpu_accounting_basis", "cpuAccountingBasis"])
            .unwrap_or_default(),
        memory: snapshot.get("memory").and_then(parse_device_capacity),
        filesystem: snapshot.get("filesystem").and_then(parse_device_capacity),
        network,
        process: snapshot.get("process").and_then(parse_process_load),
    })
}

pub fn parse_dns_query_record(value: &Value) -> Option<GuiDnsQueryRecord> {
    if !value.is_object() {
        return None;
    }
    let qname = string_at(value, &["qname"])?;
    Some(GuiDnsQueryRecord {
        query_id: u64_at(value, &["query_id", "queryId"]).unwrap_or(0),
        occurred_at_unix_ms: u64_at(value, &["occurred_at_unix_ms", "occurredAtUnixMs"])
            .unwrap_or(0),
        origin: string_at(value, &["origin"]).unwrap_or_else(|| "wire".to_string()),
        qname,
        qtype: string_at(value, &["qtype"]).unwrap_or_else(|| "A".to_string()),
        server_tag: string_at(value, &["server_tag", "serverTag"]),
        outcome: string_at(value, &["outcome"]).unwrap_or_else(|| "upstream_answer".to_string()),
        rcode: string_at(value, &["rcode"]),
        answers: string_array_at(value, &["answers"]),
        ttl_secs: u64_at(value, &["ttl_secs", "ttlSecs"]).and_then(|v| u32::try_from(v).ok()),
        latency_ms: u64_at(value, &["latency_ms", "latencyMs"]).unwrap_or(0),
        error: string_at(value, &["error"]),
    })
}

pub fn parse_dns_query_records(value: &Value) -> Vec<GuiDnsQueryRecord> {
    let items = value
        .as_array()
        .or_else(|| value.get("records").and_then(Value::as_array))
        .or_else(|| value.get("recent_dns_queries").and_then(Value::as_array))
        .or_else(|| value.get("recentDnsQueries").and_then(Value::as_array));
    items
        .into_iter()
        .flatten()
        .filter_map(parse_dns_query_record)
        .collect()
}

pub fn parse_passive_relay_health(value: &Value) -> Option<GuiPassiveRelayHealthChangedEvent> {
    if !value.is_object() {
        return None;
    }
    let policy_tag = string_at(value, &["policy_tag", "policyTag"])?;
    let member_tag = string_at(value, &["member_tag", "memberTag"])?;
    let state = string_at(value, &["state"])?;
    Some(GuiPassiveRelayHealthChangedEvent {
        policy_tag,
        member_tag,
        target: string_at(value, &["target"]).unwrap_or_default(),
        port: u64_at(value, &["port"])
            .and_then(|v| u16::try_from(v).ok())
            .unwrap_or(0),
        state,
        quarantine_duration_ms: u64_at(value, &["quarantine_duration_ms", "quarantineDurationMs"]),
    })
}

pub fn parse_capabilities(value: &Value, error: Option<String>) -> GuiZeroCapabilities {
    GuiZeroCapabilities {
        available: error.is_none(),
        api_version: string_at(value, &["api_id", "api_version", "apiVersion"]),
        schema_version: string_at(value, &["schema_id", "schema_version", "schemaVersion"]),
        contracts: parse_contract_versions(value),
        error_codes: string_array_at(value, &["error_codes", "errorCodes"]),
        global_limitations: string_array_at(value, &["global_limitations", "globalLimitations"]),
        features: string_array_at(value, &["features"]),
        permissions: string_array_at(value, &["permissions"]),
        traffic_statistics: value
            .get("traffic_statistics")
            .filter(|v| !v.is_null())
            .cloned(),
        adapters: endpoint_array_at(value, "adapters"),
        sinks: endpoint_array_at(value, "sinks"),
        protocols: protocol_array_at(value, "protocols"),
        build_features: string_array_at(value, &["build_features", "buildFeatures"]),
        error,
    }
}

fn parse_contract_versions(value: &Value) -> Option<GuiApiContractVersions> {
    let contracts = value.get("contracts")?;
    Some(GuiApiContractVersions {
        capabilities: parse_contract_version_range(contracts, &["capabilities"]),
        control_api: parse_contract_version_range(contracts, &["control_api", "controlApi"]),
        config_schema: parse_contract_version_range(contracts, &["config_schema", "configSchema"]),
        error_codes: parse_contract_version_range(contracts, &["error_codes", "errorCodes"]),
    })
}

fn parse_contract_version_range(value: &Value, keys: &[&str]) -> GuiContractVersionRange {
    let range = keys.iter().find_map(|key| value.get(*key));
    GuiContractVersionRange {
        current: range
            .and_then(|range| u64_at(range, &["current"]))
            .unwrap_or(0),
        minimum_supported: range
            .and_then(|range| u64_at(range, &["minimum_supported", "minimumSupported"]))
            .unwrap_or(0),
    }
}

pub fn parse_policy_groups(value: &Value) -> Vec<GuiPolicyGroup> {
    values_from_container(
        value,
        &[
            "policies",
            "policy_groups",
            "policyGroups",
            "groups",
            "outbounds",
            "items",
        ],
    )
    .into_iter()
    .filter_map(parse_policy_group)
    .collect()
}

fn parse_policy_group(value: Value) -> Option<GuiPolicyGroup> {
    let tag = string_at(&value, &["policy_tag", "policyTag", "tag", "name", "id"])?;
    let selected = string_at(&value, &["selected", "current", "now", "target"]);
    let members = parse_policy_members(&value, selected.as_deref());

    Some(GuiPolicyGroup {
        scope: None,
        name: tag,
        kind: string_at(&value, &["policy_kind", "policyKind", "kind", "type"])
            .unwrap_or_else(|| "unknown".to_string()),
        selected,
        outbounds: members,
        available: bool_at(&value, &["available", "healthy"]).unwrap_or(true),
        reason: string_at(&value, &["reason", "error", "message"]),
    })
}

fn parse_policy_members(value: &Value, selected: Option<&str>) -> Vec<GuiPolicyMember> {
    // Membership and probe observations are separate parts of the Zero API.
    // An empty url_test_members must never hide a selector's outbounds.
    let member_keys = [
        "outbounds",
        "members",
        "targets",
        "children",
        "proxies",
        "items",
    ];
    let members = member_keys
        .iter()
        .find_map(|key| value.get(*key).filter(|v| v.is_array() || v.is_object()));
    let probes = value
        .get("url_test_members")
        .filter(|v| v.is_array() || v.is_object());
    let Some(source) = members.or(probes) else {
        return Vec::new();
    };
    let observations: Vec<_> = probes
        .map(|v| values_from_container(v, &[]))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| parse_policy_member(v, selected))
        .collect();
    values_from_container(source, &[])
        .into_iter()
        .filter_map(|v| parse_policy_member(v, selected))
        .map(|mut member| {
            if let Some(probe) = observations.iter().find(|probe| probe.tag == member.tag) {
                member.kind = probe.kind.clone().or(member.kind);
                member.alive = probe.alive.or(member.alive);
                member.delay_ms = probe.delay_ms.or(member.delay_ms);
                member.last_checked_unix_ms =
                    probe.last_checked_unix_ms.or(member.last_checked_unix_ms);
                member.last_error = probe.last_error.clone().or(member.last_error);
                member.failure_kind = if member.alive == Some(false) || member.last_error.is_some()
                {
                    probe.failure_kind.or_else(|| {
                        Some(crate::client_core::classify_probe_failure(
                            None,
                            member.last_error.as_deref(),
                        ))
                    })
                } else {
                    None
                };
            }
            member
        })
        .collect()
}

fn parse_policy_member(value: Value, selected: Option<&str>) -> Option<GuiPolicyMember> {
    let tag = match &value {
        Value::String(tag) => tag.clone(),
        other => string_at(other, &["member_tag", "tag", "name", "id", "target"])?,
    };
    let source = if value.is_object() { Some(value) } else { None };
    let kind = source
        .as_ref()
        .and_then(|value| string_at(value, &["kind", "type", "protocol"]));
    let alive = source
        .as_ref()
        .and_then(|value| bool_at(value, &["alive", "healthy", "available"]));
    let delay_ms = source
        .as_ref()
        .and_then(|value| u64_at(value, &["delay_ms", "delayMs", "latency", "latency_ms"]));
    let last_checked_unix_ms = source.as_ref().and_then(|value| {
        u64_at(
            value,
            &[
                "last_checked_unix_ms",
                "lastCheckedUnixMs",
                "checked_at_unix_ms",
            ],
        )
    });
    let last_error = source
        .as_ref()
        .and_then(|value| string_at(value, &["last_error", "lastError", "error"]));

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
        kind,
        alive,
        delay_ms,
        last_checked_unix_ms,
        last_error,
        failure_kind,
    })
}

#[test]
fn policy_receipt_cannot_infer_acceptance_or_selection_from_request() {
    for value in [
        serde_json::json!({}),
        serde_json::json!({"selected":"t"}),
        serde_json::json!({"accepted":true,"target_tag":"t"}),
        serde_json::json!({"accepted":"true","selected":"t"}),
        serde_json::json!({"accepted":true,"result":{"selected":"other"}}),
        serde_json::json!({"accepted":true,"result":{"selected":"t","policy_tag":"other"}}),
    ] {
        assert!(parse_policy_selection(&value, "g".into(), "t".into()).is_err());
    }
    for accepted in [false, true] {
        let value = serde_json::json!({"accepted":accepted,"result":{"selected":"t","message":"synthetic"}});
        let result = parse_policy_selection(&value, "g".into(), "t".into()).unwrap();
        assert_eq!(result.accepted, accepted);
        assert!(result.message.is_none());
    }
}

pub fn parse_policy_selection(
    value: &Value,
    policy_tag: String,
    target_tag: String,
) -> AppResult<GuiPolicySelectionResult> {
    let invalid = || AppError::internal("策略选择回执未确认");
    let accepted = value["accepted"].as_bool().ok_or_else(invalid)?;
    let result = value.get("result").unwrap_or(value);
    for object in [value, result] {
        for (key, expected) in [
            ("policy_tag", &policy_tag),
            ("policyTag", &policy_tag),
            ("target_tag", &target_tag),
            ("targetTag", &target_tag),
        ] {
            if object
                .get(key)
                .is_some_and(|v| v.as_str() != Some(expected))
            {
                return Err(invalid());
            }
        }
        if object
            .get("accepted")
            .is_some_and(|v| v.as_bool() != Some(accepted))
            || (accepted
                && object
                    .get("selected")
                    .is_some_and(|v| v.as_str() != Some(&target_tag)))
        {
            return Err(invalid());
        }
    }
    if accepted && result["selected"].as_str() != Some(&target_tag) {
        return Err(invalid());
    }
    Ok(GuiPolicySelectionResult {
        policy_tag,
        selected: accepted.then(|| target_tag.clone()),
        target_tag,
        accepted,
        message: None,
    })
}

#[cfg(feature = "tool-node-probe")]
pub fn parse_target_probe(value: &Value, target_tag: String) -> GuiTargetProbeResult {
    let result = nested_value(value, &["result"]).unwrap_or(value);
    let token = |key: &str, allowed: &[&str]| {
        result
            .get(key)
            .and_then(Value::as_str)
            .filter(|candidate| allowed.contains(candidate))
            .map(str::to_owned)
    };
    GuiTargetProbeResult {
        target_tag: string_at(result, &["target_tag", "targetTag"]).unwrap_or(target_tag),
        reachable: bool_at(result, &["reachable", "healthy", "available"]).unwrap_or(false),
        latency_ms: u64_at(
            result,
            &["latency_ms", "latencyMs", "delay_ms", "delayMs", "latency"],
        ),
        server: string_at(result, &["server", "address", "host"]),
        port: u64_at(result, &["port"]),
        message: string_at(result, &["message", "reason", "error"]),
        latency_kind: string_at(result, &["latency_kind", "latencyKind"])
            .filter(|kind| matches!(kind.as_str(), "unified" | "end_to_end")),
        cold_latency_ms: u64_at(result, &["cold_latency_ms", "coldLatencyMs"]),
        transport_setup_ms: u64_at(result, &["transport_setup_ms", "transportSetupMs"]),
        admission_wait_ms: u64_at(result, &["admission_wait_ms", "admissionWaitMs"]),
        diagnostics: crate::client_core::ProbeDialDiagnostics {
            failure_stage: token(
                "failure_stage",
                &[
                    "resolve_node",
                    "connect_socket",
                    "tls",
                    "protocol",
                    "http",
                    "protect",
                ],
            ),
            dial_operation: token(
                "dial_operation",
                &[
                    "resolve_node",
                    "resolve_direct_target",
                    "select_egress",
                    "validate_dial_policy",
                    "create_socket",
                    "protect_socket",
                    "bind_source",
                    "bind_interface",
                    "connect_socket",
                    "configure_socket",
                    "connect_timeout",
                    "target_capacity",
                ],
            ),
            dial_io_kind: token(
                "dial_io_kind",
                &[
                    "connection_refused",
                    "connection_reset",
                    "connection_aborted",
                    "not_connected",
                    "addr_in_use",
                    "addr_not_available",
                    "broken_pipe",
                    "would_block",
                    "invalid_input",
                    "invalid_data",
                    "timed_out",
                    "interrupted",
                    "unsupported",
                    "unexpected_eof",
                    "permission_denied",
                    "not_found",
                    "already_exists",
                    "host_unreachable",
                    "network_unreachable",
                    "network_down",
                    "other",
                ],
            ),
        },
    }
}

#[cfg(all(test, feature = "tool-node-probe"))]
#[test]
fn probe_dial_diagnostics_only_forward_contract_tokens() {
    let probe = parse_target_probe(
        &serde_json::json!({"result": {
            "failure_stage": "connect_socket",
            "dial_operation": "https://canary.example:443",
            "dial_io_kind": "connection_refused",
        }}),
        "probe".into(),
    );
    let wire = serde_json::to_value(probe).unwrap();
    assert_eq!(wire["failureStage"], "connect_socket");
    assert_eq!(wire["dialIoKind"], "connection_refused");
    assert!(wire.get("dialOperation").is_none());
    let probe = parse_target_probe(&serde_json::json!({"dial_operation": null}), "probe".into());
    assert_eq!(probe.diagnostics, Default::default());
}

pub fn parse_connection_list(value: &Value, limit: u32) -> GuiConnectionList {
    let items = values_from_container(value, &["flows", "connections", "items", "data", "active"])
        .into_iter()
        .filter_map(|value| parse_connection(&value))
        .collect::<Vec<_>>();

    GuiConnectionList {
        total: u64_at(value, &["total", "count"]),
        items,
        limit,
    }
}

pub fn parse_connection(value: &Value) -> Option<GuiConnection> {
    let value = nested_value(value, &["record"]).unwrap_or(value);
    let flow_id = string_at(
        value,
        &["flow_id", "flowId", "id", "connection_id", "connectionId"],
    )?;
    let target = nested_value(value, &["target"]);
    let host = target
        .and_then(|target| string_at(target, &["host", "address", "value"]))
        .or_else(|| string_at(value, &["host", "destination", "dest", "remote", "address"]));
    let port = target
        .and_then(|target| u64_at(target, &["port"]))
        .or_else(|| {
            u64_at(
                value,
                &["port", "dest_port", "destPort", "remote_port", "remotePort"],
            )
        });
    let destination = endpoint_display(host.as_deref(), port).unwrap_or_else(|| "-".to_string());
    let source_info = nested_value(value, &["source"]);
    let source_ip = source_info
        .and_then(|source| string_at(source, &["ip", "address", "host"]))
        .or_else(|| string_at(value, &["source_ip", "sourceIp", "client_ip", "clientIp"]));
    let source_port = source_info
        .and_then(|source| u64_at(source, &["port"]))
        .or_else(|| {
            u64_at(
                value,
                &["source_port", "sourcePort", "client_port", "clientPort"],
            )
        });
    let source = endpoint_display(source_ip.as_deref(), source_port)
        .or_else(|| string_at(value, &["source", "client", "local"]));
    let traffic = nested_value(value, &["traffic"]).unwrap_or(value);
    let timing = nested_value(value, &["timing"]).unwrap_or(value);
    let throughput = nested_value(value, &["throughput"]).unwrap_or(value);
    let inbound = nested_value(value, &["inbound"]);
    let path = nested_value(value, &["path"]);
    let outbound = path
        .and_then(|path| nested_value(path, &["outbound"]))
        .or_else(|| nested_value(value, &["outbound"]));
    let route = nested_value(value, &["route"]);
    let result = nested_value(value, &["result"]);
    let failure = result.and_then(|result| nested_value(result, &["failure"]));
    let network_context = path
        .and_then(|path| path.get("network").or_else(|| path.get("networkContext")))
        .and_then(parse_connection_network_context);
    let remote = path
        .and_then(|path| nested_value(path, &["remote"]))
        .or_else(|| failure.and_then(|failure| nested_value(failure, &["remote"])));
    let remote_host = remote.and_then(|remote| string_at(remote, &["host", "address", "ip"]));
    let remote_port = remote.and_then(|remote| u64_at(remote, &["port"]));
    let selection_chain = route
        .and_then(|route| {
            route
                .get("selection_chain")
                .or_else(|| route.get("selectionChain"))
        })
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let relay_chain = path
        .and_then(|path| path.get("relay_chain").or_else(|| path.get("relayChain")))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .map(ToOwned::to_owned)
                        .or_else(|| string_at(item, &["tag", "name"]))
                })
                .collect()
        })
        .unwrap_or_default();
    let matched_rule = route.and_then(|route| {
        route
            .get("matched_rule")
            .or_else(|| route.get("matchedRule"))
    });

    Some(GuiConnection {
        flow_id,
        revision: u64_at(value, &["revision"]),
        state: string_at(value, &["state"]),
        network: string_at(value, &["network", "protocol", "type"])
            .unwrap_or_else(|| "tcp".to_string()),
        source,
        source_ip,
        source_port,
        source_mac: source_info
            .and_then(|source| string_at(source, &["mac", "source_mac", "sourceMac"]))
            .or_else(|| string_at(value, &["source_mac", "sourceMac"]))
            .map(|mac| mac.trim().to_ascii_lowercase().replace('-', ":")),
        process_id: source_info
            .and_then(|source| u64_at(source, &["process_id", "processId", "pid"])),
        process_uid: source_info
            .and_then(|source| u64_at(source, &["process_uid", "processUid"]))
            .or_else(|| u64_at(value, &["process_uid", "processUid"])),
        process_name: source_info
            .and_then(|source| string_at(source, &["process_name", "processName", "process"])),
        process_path: source_info
            .and_then(|source| string_at(source, &["process_path", "processPath"])),
        destination,
        target_host: host,
        target_ip: target.and_then(|target| {
            string_at(target, &["resolved_ip", "resolvedIp"]).or_else(|| {
                let family = string_at(target, &["family"])?;
                (family == "ipv4" || family == "ipv6")
                    .then(|| string_at(target, &["value"]))
                    .flatten()
            })
        }),
        target_port: port,
        original_ip: target.and_then(|target| string_at(target, &["original_ip", "originalIp"])),
        host_source: target.and_then(|target| string_at(target, &["host_source", "hostSource"])),
        fake_ip_reverse_status: target.and_then(|target| {
            string_at(target, &["fake_ip_reverse_status", "fakeIpReverseStatus"])
        }),
        sniffed_host: target.and_then(|target| string_at(target, &["sniffed_host", "sniffedHost"])),
        inbound_tag: inbound
            .and_then(|inbound| string_at(inbound, &["tag", "protocol"]))
            .or_else(|| string_at(value, &["inbound_tag", "inboundTag"])),
        inbound_protocol: inbound.and_then(|inbound| string_at(inbound, &["protocol", "type"])),
        outbound_tag: outbound
            .and_then(|outbound| string_at(outbound, &["tag", "protocol"]))
            .or_else(|| string_at(value, &["outbound_tag", "outboundTag"])),
        outbound_protocol: outbound.and_then(|outbound| string_at(outbound, &["protocol", "type"])),
        remote_destination: endpoint_display(remote_host.as_deref(), remote_port).or_else(|| {
            network_context
                .as_ref()
                .and_then(|network| network.remote_address.clone())
        }),
        network_context,
        policy_tag: nested_value(value, &["policy"])
            .and_then(|policy| string_at(policy, &["tag", "policy_tag", "policyTag"]))
            .or_else(|| route.and_then(|route| string_at(route, &["target"])))
            .or_else(|| string_at(value, &["policy_tag", "policyTag"])),
        route_mode: route
            .and_then(|route| string_at(route, &["mode"]))
            .or_else(|| string_at(value, &["route_mode", "routeMode", "mode"])),
        route_action: route.and_then(|route| string_at(route, &["action"])),
        matched_rule_index: matched_rule.and_then(|rule| u64_at(rule, &["index"])),
        matched_rule: matched_rule.and_then(|rule| string_at(rule, &["condition", "rule"])),
        selection_chain,
        relay_chain,
        outcome: result
            .and_then(|result| string_at(result, &["outcome"]))
            .or_else(|| string_at(value, &["outcome", "status"])),
        close_reason: result
            .and_then(|result| string_at(result, &["close_reason", "closeReason"]))
            .or_else(|| string_at(value, &["close_reason", "closeReason"])),
        failure_stage: failure.and_then(|failure| string_at(failure, &["stage"])),
        failure_code: failure.and_then(|failure| string_at(failure, &["code"])),
        failure_message: failure.and_then(|failure| string_at(failure, &["message", "error"])),
        bytes_up: u64_at(traffic, &["bytes_up", "bytesUp", "tx"]).unwrap_or(0),
        bytes_down: u64_at(traffic, &["bytes_down", "bytesDown", "rx"]).unwrap_or(0),
        inbound_rx_bytes: u64_at(traffic, &["inbound_rx_bytes", "inboundRxBytes"]),
        inbound_tx_bytes: u64_at(traffic, &["inbound_tx_bytes", "inboundTxBytes"]),
        outbound_rx_bytes: u64_at(traffic, &["outbound_rx_bytes", "outboundRxBytes"]),
        outbound_tx_bytes: u64_at(traffic, &["outbound_tx_bytes", "outboundTxBytes"]),
        throughput_up_bps: u64_at(
            throughput,
            &[
                "upload_bps",
                "uploadBps",
                "throughput_up_bps",
                "throughputUpBps",
            ],
        ),
        throughput_down_bps: u64_at(
            throughput,
            &[
                "download_bps",
                "downloadBps",
                "throughput_down_bps",
                "throughputDownBps",
            ],
        ),
        started_at_unix_ms: u64_at(
            timing,
            &["started_at_unix_ms", "startedAtUnixMs", "started_at"],
        ),
        last_activity_at_unix_ms: u64_at(
            timing,
            &["last_activity_at_unix_ms", "lastActivityAtUnixMs"],
        ),
        ended_at_unix_ms: u64_at(
            timing,
            &[
                "ended_at_unix_ms",
                "endedAtUnixMs",
                "finished_at_unix_ms",
                "finishedAtUnixMs",
            ],
        ),
        updated_at_unix_ms: u64_at(
            throughput,
            &[
                "sampled_at_unix_ms",
                "sampledAtUnixMs",
                "snapshot_at_unix_ms",
                "updatedAtUnixMs",
                "updated_at",
            ],
        ),
        duration_ms: u64_at(timing, &["duration_ms", "durationMs"]),
    })
}

fn parse_connection_network_context(value: &Value) -> Option<GuiConnectionNetworkContext> {
    value.as_object()?;
    let resolved_candidates = value
        .get("resolved_candidates")
        .or_else(|| value.get("resolvedCandidates"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_network_address).collect())
        .unwrap_or_default();
    let connection_attempts = value
        .get("connection_attempts")
        .or_else(|| value.get("connectionAttempts"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|attempt| {
                    let remote_address = attempt
                        .get("remote_address")
                        .or_else(|| attempt.get("remoteAddress"))
                        .and_then(parse_network_address)?;
                    Some(crate::models::gui_core::GuiConnectionAttempt {
                        remote_address,
                        local_address: attempt
                            .get("local_address")
                            .or_else(|| attempt.get("localAddress"))
                            .and_then(parse_network_address),
                        stage: string_at(attempt, &["stage"]).unwrap_or_default(),
                        outcome: string_at(attempt, &["outcome"]).unwrap_or_default(),
                        interface_bound: bool_at(attempt, &["interface_bound", "interfaceBound"])
                            .unwrap_or(false),
                        error_kind: string_at(attempt, &["error_kind", "errorKind"]),
                        os_error: attempt
                            .get("os_error")
                            .or_else(|| attempt.get("osError"))
                            .and_then(Value::as_i64),
                        error: string_at(attempt, &["error"]),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let selected_interface = value
        .get("selected_interface")
        .or_else(|| value.get("selectedInterface"))
        .and_then(parse_network_interface);
    let egress = value.get("egress").and_then(|egress| {
        egress.as_object()?;
        Some(GuiConnectionEgressContext {
            generation: u64_at(egress, &["generation"]),
            address_family: string_at(egress, &["address_family", "addressFamily"]),
            tun_active: bool_at(egress, &["tun_active", "tunActive"]),
            configured_interface: egress
                .get("configured_interface")
                .or_else(|| egress.get("configuredInterface"))
                .and_then(parse_network_interface),
            unavailable_reason: string_at(egress, &["unavailable_reason", "unavailableReason"]),
        })
    });
    let route_lookup = value
        .get("route_lookup")
        .or_else(|| value.get("routeLookup"))
        .and_then(|lookup| {
            lookup.as_object()?;
            Some(GuiConnectionRouteLookup {
                status: string_at(lookup, &["status"]),
                source_address: string_at(lookup, &["source_address", "sourceAddress"]),
                error: string_at(lookup, &["error"]),
            })
        });
    let socket_binding = value
        .get("socket_binding")
        .or_else(|| value.get("socketBinding"))
        .and_then(|binding| {
            binding.as_object()?;
            Some(GuiConnectionSocketBinding {
                mode: string_at(binding, &["mode"]),
                reason: string_at(binding, &["reason"]),
                interface_bound: bool_at(binding, &["interface_bound", "interfaceBound"]),
            })
        });
    let address_family_fallback = value
        .get("address_family_fallback")
        .or_else(|| value.get("addressFamilyFallback"))
        .and_then(|fallback| {
            fallback.as_object()?;
            let fallback = GuiConnectionAddressFamilyFallback {
                from: string_at(fallback, &["from"]),
                to: string_at(fallback, &["to"]),
                reason: string_at(fallback, &["reason"]),
                trigger_egress_generation: u64_at(
                    fallback,
                    &["trigger_egress_generation", "triggerEgressGeneration"],
                ),
                unavailable_reason: string_at(
                    fallback,
                    &["unavailable_reason", "unavailableReason"],
                ),
            };
            let populated = fallback.from.is_some()
                || fallback.to.is_some()
                || fallback.reason.is_some()
                || fallback.trigger_egress_generation.is_some()
                || fallback.unavailable_reason.is_some();
            populated.then_some(fallback)
        });

    let context = GuiConnectionNetworkContext {
        local_address: value
            .get("local_address")
            .or_else(|| value.get("localAddress"))
            .and_then(parse_network_address),
        remote_address: value
            .get("remote_address")
            .or_else(|| value.get("remoteAddress"))
            .and_then(parse_network_address),
        resolved_candidates,
        connection_attempts,
        address_family_policy: string_at(value, &["address_family_policy", "addressFamilyPolicy"]),
        address_family_fallback,
        selected_interface,
        egress,
        route_lookup,
        socket_binding,
        connect_stage: string_at(value, &["connect_stage", "connectStage"]),
    };

    let populated = context.local_address.is_some()
        || context.remote_address.is_some()
        || !context.resolved_candidates.is_empty()
        || !context.connection_attempts.is_empty()
        || context.address_family_policy.is_some()
        || context.address_family_fallback.is_some()
        || context.selected_interface.is_some()
        || context.egress.is_some()
        || context.route_lookup.is_some()
        || context.socket_binding.is_some()
        || context.connect_stage.is_some();
    populated.then_some(context)
}

fn parse_network_interface(value: &Value) -> Option<GuiConnectionNetworkInterface> {
    Some(GuiConnectionNetworkInterface {
        name: string_at(value, &["name"])?,
        index: u64_at(value, &["index"]),
    })
}

fn parse_network_address(value: &Value) -> Option<String> {
    let host = string_at(value, &["host", "address", "ip", "value"]);
    let port = u64_at(value, &["port"]);
    endpoint_display(host.as_deref(), port)
}

fn endpoint_display(host: Option<&str>, port: Option<u64>) -> Option<String> {
    match (host, port) {
        (Some(host), Some(port)) => {
            let host = crate::services::system_proxy::strip_ipv6_brackets(host);
            if host.contains(':') && !host.starts_with('[') {
                Some(format!("[{host}]:{port}"))
            } else {
                Some(format!("{host}:{port}"))
            }
        }
        (Some(host), None) => Some(host.to_owned()),
        (None, Some(port)) => Some(port.to_string()),
        (None, None) => None,
    }
}

pub fn parse_connection_close(
    value: &Value,
    flow_id: String,
) -> AppResult<GuiConnectionCloseResult> {
    let uncertain = || AppError {
        code: "connection_close_unknown",
        message: "连接关闭回执缺失或不匹配；结果未确认，不会自动重放".into(),
        details: None,
    };
    match value.get("accepted").and_then(Value::as_bool) {
        Some(false) => {
            return Err(AppError {
                code: "connection_close_rejected",
                message: "内核明确拒绝连接关闭，未计为成功".into(),
                details: None,
            })
        }
        Some(true) => {}
        None => return Err(uncertain()),
    }
    let result = value
        .get("result")
        .and_then(Value::as_object)
        .ok_or_else(uncertain)?;
    if result.get("flow_id").and_then(Value::as_str) != Some(flow_id.as_str()) {
        return Err(uncertain());
    }
    let closed = result
        .get("closed")
        .and_then(Value::as_bool)
        .ok_or_else(uncertain)?;
    Ok(GuiConnectionCloseResult {
        flow_id,
        closed,
        message: None,
    })
}

#[cfg(feature = "tool-dns")]
pub fn parse_fake_ip_clear(value: &Value) -> GuiFakeIpClearResult {
    let result = nested_value(value, &["result"]).unwrap_or(value);
    GuiFakeIpClearResult {
        core_instance_id: string_at(result, &["core_instance_id", "coreInstanceId"]),
        config_revision: u64_at(result, &["config_revision", "configRevision"]),
        enabled: bool_at(result, &["enabled"]).unwrap_or(false),
        scope: string_at(result, &["scope"]).unwrap_or_else(|| "all".to_string()),
        domain: string_at(result, &["domain"]),
        ip: string_at(result, &["ip"]),
        removed_mappings: u64_at(result, &["removed_mappings", "removedMappings"]).unwrap_or(0),
        removed_addresses: u64_at(result, &["removed_addresses", "removedAddresses"]).unwrap_or(0),
        live_mappings: u64_at(result, &["live_mappings", "liveMappings"]).unwrap_or(0),
        retired_addresses: u64_at(result, &["retired_addresses", "retiredAddresses"]).unwrap_or(0),
    }
}

pub fn parse_feature_runtime_status(
    key: &str,
    value: &Value,
    fallback: Option<&GuiFeatureStatus>,
) -> GuiFeatureStatus {
    let status = nested_value(value, &["result"])
        .or_else(|| nested_value(value, &["status"]))
        .or_else(|| nested_value(value, &[key]))
        .unwrap_or(value);
    let enabled = bool_at(status, &["running", "enabled", "active"])
        .or_else(|| {
            string_at(status, &["state", "status"]).map(|state| {
                matches!(
                    state.to_ascii_lowercase().as_str(),
                    "running" | "started" | "active" | "enabled"
                )
            })
        })
        .unwrap_or(false);
    let state = string_at(status, &["state", "status"])
        .unwrap_or_else(|| if enabled { "running" } else { "stopped" }.to_string());
    let reason = string_at(status, &["reason", "message", "error"])
        .or_else(|| fallback.and_then(|fallback| fallback.reason.clone()));

    GuiFeatureStatus {
        key: key.to_string(),
        supported: fallback.map(|fallback| fallback.supported).unwrap_or(true),
        enabled,
        state,
        reason,
    }
}

/// Parse `config.plan_apply` response into a structured impact analysis.
///
/// Expected kernel response shape:
/// ```json
/// {
///   "valid": true,
///   "hot_reload": [{ "section": "outbounds", "tags": [...], "detail": "..." }],
///   "requires_restart": [{ "section": "listeners", "tags": [...], "detail": "..." }],
///   "warnings": ["..."],
///   "errors": ["..."]
/// }
/// ```
///
/// The parser is tolerant — missing fields default to empty; unknown keys
/// are ignored. This lets the kernel evolve the response format without
/// breaking older GUI builds.
pub fn parse_plan_apply_result(value: &Value) -> GuiConfigPlanApplyResult {
    let result = nested_value(value, &["result"]).unwrap_or(value);

    GuiConfigPlanApplyResult {
        valid: bool_at(result, &["valid"]).unwrap_or(true),
        hot_reload: parse_impact_items(result, "hot_reload"),
        requires_restart: parse_impact_items(result, "requires_restart"),
        warnings: string_array_at(result, &["warnings"]),
        errors: string_array_at(result, &["errors"]),
    }
}

fn parse_impact_items(value: &Value, key: &str) -> Vec<GuiConfigImpactItem> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(GuiConfigImpactItem {
                        section: string_at(item, &["section", "key", "name"])?,
                        tags: string_array_at(item, &["tags", "affected"]),
                        detail: string_at(item, &["detail", "description", "message"])
                            .unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// ── Utility functions ───────────────────────────────────────────────

pub fn nested_value<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, key| value.get(*key))
}

pub fn string_at(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        value.get(*key).and_then(|value| match value {
            Value::String(value) => Some(value.clone()),
            Value::Number(value) => Some(value.to_string()),
            Value::Bool(value) => Some(value.to_string()),
            _ => None,
        })
    })
}

pub fn string_array_at(value: &Value, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_array))
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn u64_at(value: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|key| {
        value.get(*key).and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_i64().and_then(|value| u64::try_from(value).ok()))
                .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        })
    })
}

pub fn bool_at(value: &Value, keys: &[&str]) -> Option<bool> {
    keys.iter().find_map(|key| {
        value.get(*key).and_then(|value| {
            value.as_bool().or_else(|| {
                value
                    .as_str()
                    .and_then(|value| match value.to_ascii_lowercase().as_str() {
                        "true" | "yes" | "1" => Some(true),
                        "false" | "no" | "0" => Some(false),
                        _ => None,
                    })
            })
        })
    })
}

/// Strip leading 'v' from version strings so all comparisons are prefix-free.
pub fn normalize_version(version: Option<String>) -> Option<String> {
    version.map(|v| v.strip_prefix('v').unwrap_or(&v).to_string())
}

pub fn normalize_non_empty(value: String, field: &'static str) -> AppResult<String> {
    let value = value.trim().to_string();
    if value.is_empty() {
        return Err(AppError::invalid_argument(format!(
            "{field} must not be empty"
        )));
    }
    Ok(value)
}

pub fn normalize_optional(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let value = value.trim().to_string();
        (!value.is_empty()).then_some(value)
    })
}

pub fn values_from_container(value: &Value, keys: &[&str]) -> Vec<Value> {
    if let Some(array) = value.as_array() {
        return array.clone();
    }

    for key in keys {
        if let Some(candidate) = value.get(*key) {
            if let Some(array) = candidate.as_array() {
                return array.clone();
            }
            if let Some(object) = candidate.as_object() {
                return object.values().cloned().collect();
            }
        }
    }

    value
        .as_object()
        .map(|object| object.values().cloned().collect())
        .unwrap_or_default()
}

fn endpoint_array_at(value: &Value, key: &str) -> Vec<GuiCapabilityEndpoint> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(GuiCapabilityEndpoint {
                        kind: string_at(item, &["kind", "type", "name"])?,
                        enabled: bool_at(item, &["enabled"]).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn protocol_array_at(value: &Value, key: &str) -> Vec<GuiProtocolCapability> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let inbound_tcp_state = protocol_capability_state(
                        item,
                        &["inbound", "tcp"],
                        &["inbound_tcp", "inboundTcp"],
                    );
                    let inbound_udp_state = protocol_capability_state(
                        item,
                        &["inbound", "udp"],
                        &["inbound_udp", "inboundUdp"],
                    );
                    let outbound_tcp_state = protocol_capability_state(
                        item,
                        &["outbound", "tcp"],
                        &["outbound_tcp", "outboundTcp"],
                    );
                    let outbound_udp_state = protocol_capability_state(
                        item,
                        &["outbound", "udp"],
                        &["outbound_udp", "outboundUdp"],
                    );
                    let mux_state = protocol_capability_state(item, &["mux"], &["mux"]);
                    Some(GuiProtocolCapability {
                        name: string_at(item, &["name", "protocol"])?,
                        status: string_at(item, &["status"])
                            .unwrap_or_else(|| "supported".to_string()),
                        compiled: bool_at(item, &["compiled"]),
                        feature: string_at(item, &["feature"]),
                        compatibility_baseline: string_at(
                            item,
                            &["compatibility_baseline", "compatibilityBaseline"],
                        ),
                        transports: string_array_at(item, &["transports"]),
                        inbound_tcp: inbound_tcp_state.supported,
                        inbound_udp: inbound_udp_state.supported,
                        outbound_tcp: outbound_tcp_state.supported,
                        outbound_udp: outbound_udp_state.supported,
                        mux: mux_state.supported,
                        inbound_tcp_state,
                        inbound_udp_state,
                        outbound_tcp_state,
                        outbound_udp_state,
                        mux_state,
                        limitations: string_array_at(item, &["limitations"]),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn protocol_capability_state(
    item: &Value,
    nested_path: &[&str],
    legacy_keys: &[&str],
) -> GuiCapabilityState {
    if let Some(state) = nested_value(item, nested_path).filter(|value| value.is_object()) {
        let supported = bool_at(state, &["supported"]).unwrap_or(false);
        return GuiCapabilityState {
            supported,
            level: string_at(state, &["level"]).unwrap_or_else(|| {
                if supported {
                    "supported"
                } else {
                    "unsupported"
                }
                .to_string()
            }),
            notes: string_array_at(state, &["notes"]),
        };
    }

    let supported = bool_at(item, legacy_keys).unwrap_or(false);
    GuiCapabilityState {
        supported,
        level: if supported {
            "supported"
        } else {
            "unsupported"
        }
        .to_string(),
        notes: Vec::new(),
    }
}

#[cfg(test)]
#[path = "parsing_policy_tests.rs"]
mod policy_tests;

#[cfg(test)]
#[path = "compatibility_tests.rs"]
mod compatibility_tests;

#[cfg(test)]
#[path = "flow_close_parsing_tests.rs"]
mod flow_close_tests;

#[cfg(test)]
mod endpoint_display_tests {
    use super::endpoint_display;

    #[test]
    fn endpoint_display_never_double_brackets_ipv6_hosts() {
        assert_eq!(
            endpoint_display(Some("[::1]"), Some(7890)).as_deref(),
            Some("[::1]:7890")
        );
        assert_eq!(
            endpoint_display(Some(" [2001:db8::1] "), Some(443)).as_deref(),
            Some("[2001:db8::1]:443")
        );
        assert_eq!(
            endpoint_display(Some("::1"), Some(7890)).as_deref(),
            Some("[::1]:7890")
        );
        assert_eq!(
            endpoint_display(Some("127.0.0.1"), Some(7890)).as_deref(),
            Some("127.0.0.1:7890")
        );
        assert_eq!(
            endpoint_display(Some("[::1]"), None).as_deref(),
            Some("[::1]")
        );
        assert_eq!(endpoint_display(None, Some(443)).as_deref(), Some("443"));
        assert_eq!(endpoint_display(None, None), None);
    }
}
