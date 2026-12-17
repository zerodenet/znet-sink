//! Additive contracts from Zero v0.0.2 and v0.0.3 (api/query/capabilities).
use super::*;
use serde_json::json;

#[test]
fn v002_and_v003_health_keep_liveness_separate_from_peer_reachability() {
    let old = parse_health(&json!({"healthy":true,"engine_build_id":"0.0.2-rc.202609271132"}));
    assert!(old.healthy);
    assert_eq!(old.engine_version.as_deref(), Some("0.0.2-rc.202609271132"));
    assert!(old.outbound_devices.is_empty());
    let current = parse_health(&json!({
        "healthy":true,"engine_build_id":"0.0.3-dev.202609271529",
        "outbound_devices":[
            {"tag":"wg-a","peer_index":0,"state":"awaiting_handshake","endpoint_resolution_failed":false},
            {"tag":"wg-b","peer_index":1,"state":"reachable","last_handshake_age_ms":0,
             "last_authenticated_packet_age_ms":1200,"endpoint_resolution_failed":true},
            {"tag":"future","peer_index":2,"state":"future_state","future_field":true}
        ]
    }));
    assert!(current.healthy);
    assert_eq!(current.outbound_devices.len(), 3);
    assert_eq!(current.outbound_devices[0].state, "awaiting_handshake");
    assert_eq!(current.outbound_devices[0].last_handshake_age_ms, None);
    assert_eq!(current.outbound_devices[1].last_handshake_age_ms, Some(0));
    assert!(current.outbound_devices[1].endpoint_resolution_failed);
    assert_eq!(current.outbound_devices[2].state, "future_state");
    let wire = serde_json::to_value(current).unwrap();
    assert_eq!(wire["outboundDevices"][1]["peerIndex"], 1);
    assert!(wire["outboundDevices"][2].get("future_field").is_none());
}

#[test]
fn absent_and_incomplete_devices_do_not_invent_a_successful_peer() {
    for value in [
        json!({}),
        json!({"outbound_devices":null}),
        json!({"outbound_devices":[{}, {"tag":"wg"}, {"peer_index":0}]}),
    ] {
        assert!(parse_health(&value).outbound_devices.is_empty());
    }
}

#[test]
fn protocol_metadata_preserves_opt_in_and_old_missing_compilation_status() {
    for compiled in [true, false] {
        let caps = parse_capabilities(
            &json!({"protocols":[{
                "protocol":"wireguard", "feature":"wireguard", "compiled":compiled,
                "status":"experimental", "compatibility_baseline":"gotatun_v0.9.2", "transports":["udp"],
                "outbound":{"tcp":{"supported":compiled,"level":"experimental","notes":["shared_peer_tcp_tunnel"]},
                            "udp":{"supported":compiled,"level":"experimental"}},
                "mux":{"supported":false,"level":"not_applicable"}, "limitations":["no_kernel_tun"]
            }]}),
            None,
        );
        let protocol = &caps.protocols[0];
        assert_eq!(protocol.compiled, Some(compiled));
        assert_eq!(protocol.outbound_tcp, compiled);
        assert_eq!(protocol.status, "experimental");
        assert_eq!(
            protocol.compatibility_baseline.as_deref(),
            Some("gotatun_v0.9.2")
        );
        assert_eq!(
            protocol.outbound_tcp_state.notes,
            ["shared_peer_tcp_tunnel"]
        );
        assert_eq!(protocol.transports, ["udp"]);
        assert!(!protocol.mux);
    }
    let old = parse_capabilities(
        &json!({"protocols":[{"name":"socks5","outbound_tcp":true}]}),
        None,
    );
    assert_eq!(old.protocols[0].compiled, None);
    assert!(old.protocols[0].outbound_tcp);
}

/// Run after scripts/check-kernel-compatibility.py has captured both disposable
/// runtimes. Uses the actual wire data, rather than inferred product versions.
#[test]
#[ignore = "requires captures from two real disposable kernels"]
fn real_kernel_version_matrix() {
    let directory = std::env::var("ZNET_KERNEL_COMPATIBILITY_CAPTURES").unwrap();
    for series in ["0.0.2", "0.0.3"] {
        let value: Value = serde_json::from_str(
            &std::fs::read_to_string(
                std::path::Path::new(&directory).join(format!("{series}.json")),
            )
            .unwrap(),
        )
        .unwrap();
        let health = parse_health(&value["health"]);
        assert!(health.healthy);
        assert_eq!(health.engine_version.as_deref(), value["version"].as_str());
        let capabilities = parse_capabilities(&value["capabilities"], None);
        assert!(capabilities.available);
        assert_eq!(capabilities.api_version.as_deref(), Some(zero_api::API_ID));
        assert_eq!(
            capabilities.contracts.as_ref().unwrap().control_api.current,
            u64::from(zero_api::CONTROL_API_VERSION)
        );
        for protocol in &capabilities.protocols {
            let raw = value["capabilities"]["protocols"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["protocol"] == protocol.name)
                .unwrap();
            assert_eq!(protocol.compiled, raw["compiled"].as_bool());
            assert_eq!(protocol.outbound_tcp, raw["outbound"]["tcp"]["supported"]);
            assert_eq!(protocol.status, raw["status"]);
        }
        assert_eq!(parse_stats(&value["stats"]).active_sessions, 0);
        assert!(parse_policy_groups(&value["policies"]).is_empty());
        assert!(
            !super::super::runtime::parse_tun_status(&value["tun_status"])
                .unwrap()
                .enabled
        );
    }
}

#[test]
fn health_response_uses_running_kernel_envelope_version() {
    let health = parse_health_response(
        Some(json!({
            "ok": true, "version": "v0.0.3-dev.202612090001",
            "result": {"health": {"healthy": false, "engine_build_id": "old",
                "started_at_unix_ms": 42}}
        })),
        None,
    )
    .unwrap();
    assert_eq!(
        health.engine_version.as_deref(),
        Some("0.0.3-dev.202612090001")
    );
    assert!(!health.healthy);
    assert_eq!(health.started_at_unix_ms, Some(42));
}

#[test]
fn health_response_preserves_old_kernel_versions_and_unknown_state() {
    for version in [Value::Null, json!(""), json!("  "), json!(7), json!("v")] {
        let health = parse_health_response(
            Some(json!({
                "ok": true, "version": version,
                "result": {"health": {"engine_build_id": "v0.0.2"}}
            })),
            None,
        )
        .unwrap();
        assert_eq!(health.engine_version.as_deref(), Some("0.0.2"));
    }
    let health = parse_health_response(Some(json!({"healthy": true})), None).unwrap();
    assert_eq!(health.engine_version, None);
    let health = parse_health_response(
        Some(json!({
            "ok": true, "result": {"healthy": true, "engine_version": "0.0.2"}
        })),
        None,
    )
    .unwrap();
    assert_eq!(health.engine_version.as_deref(), Some("0.0.2"));
}

#[test]
fn health_response_version_does_not_hide_failed_requests() {
    assert!(parse_health_response(
        Some(json!({
            "ok": false, "version": "0.0.3", "error": {"message": "failed"}
        })),
        None
    )
    .is_err());
    assert!(parse_health_response(
        Some(json!({"ok": true, "version": "0.0.3"})),
        Some(AppError::internal("transport failed"))
    )
    .is_err());
    assert!(parse_health_response(None, None).is_err());
}

#[test]
fn ping_version_is_available_without_health_payload() {
    assert_eq!(
        response_kernel_version(&json!({
            "ok": true, "version": "0.0.3", "result": {"pong": true}
        }))
        .as_deref(),
        Some("0.0.3")
    );
    assert_eq!(response_kernel_version(&json!({"ok": true})), None);
    assert_eq!(
        response_kernel_version(&json!({"ok": false, "version": "0.0.3"})),
        None
    );
}

#[test]
fn health_control_link_is_optional_and_preserves_backward_compatibility() {
    let old = parse_health(&json!({"healthy": true, "engine_version": "0.0.3"}));
    assert!(old.control_link.is_none());
    let old_wire = serde_json::to_value(&old).unwrap();
    assert!(old_wire.get("controlLink").is_none());

    let current = parse_health(&json!({
        "healthy": true,
        "engine_version": "0.0.3-dev.20261214",
        "control_link": {
            "phase": "backoff",
            "connected_url": "wss://ctrl.example.test/v1",
            "active_subscription": "sub-main",
            "consecutive_failures": 3,
            "next_backoff_ms": 8000,
            "last_error": "tls handshake timeout"
        }
    }));
    let link = current.control_link.as_ref().expect("control_link parsed");
    assert_eq!(link.phase, "backoff");
    assert_eq!(
        link.connected_url.as_deref(),
        Some("wss://ctrl.example.test/v1")
    );
    assert_eq!(link.active_subscription.as_deref(), Some("sub-main"));
    assert_eq!(link.consecutive_failures, 3);
    assert_eq!(link.next_backoff_ms, Some(8000));
    assert_eq!(link.last_error.as_deref(), Some("tls handshake timeout"));

    let wire = serde_json::to_value(&current).unwrap();
    assert_eq!(wire["controlLink"]["phase"], "backoff");
    assert_eq!(
        wire["controlLink"]["connectedUrl"],
        "wss://ctrl.example.test/v1"
    );
    assert_eq!(wire["controlLink"]["consecutiveFailures"], 3);
    assert_eq!(wire["controlLink"]["nextBackoffMs"], 8000);
}

#[test]
fn health_isolation_cleanup_and_config_apply_are_optional_and_roundtrip() {
    // Older kernels omitting the new fields keep clean defaults and omit them on wire.
    let old = parse_health(&json!({"healthy": true, "engine_version": "0.0.3"}));
    assert_eq!(old.forwarding_ready, None);
    assert!(old.degraded_reasons.is_empty());
    assert_eq!(old.isolated_components, 0);
    assert_eq!(old.isolated_inbounds, 0);
    assert!(!old.pending_cleanup);
    assert!(old.last_config_apply.is_none());
    let old_wire = serde_json::to_value(&old).unwrap();
    assert!(old_wire.get("isolatedComponents").is_none());
    assert!(old_wire.get("isolatedInbounds").is_none());
    assert!(old_wire.get("pendingCleanup").is_none());
    assert!(old_wire.get("lastConfigApply").is_none());
    assert!(old_wire.get("degradedReasons").is_none());

    // Newer Zero kernels (55c7c951+) emit isolation, cleanup, and last_config_apply.
    let current = parse_health(&json!({
        "healthy": true,
        "engine_version": "0.0.3-dev.20261217",
        "forwarding_ready": false,
        "degraded_reasons": ["isolated_components:1", "pending_resource_cleanup", "last_config_apply_failed:reconcile"],
        "isolated_components": 1,
        "isolated_inbounds": 2,
        "pending_cleanup": true,
        "last_config_apply": {
            "succeeded": false,
            "stage": "reconcile",
            "retryable": false,
            "error": "inbound bind conflict on 127.0.0.1:7890",
            "recorded_at_unix_ms": 1797400000000u64
        }
    }));
    assert_eq!(current.forwarding_ready, Some(false));
    assert_eq!(current.isolated_components, 1);
    assert_eq!(current.isolated_inbounds, 2);
    assert!(current.pending_cleanup);
    assert_eq!(current.degraded_reasons.len(), 3);
    let apply = current
        .last_config_apply
        .as_ref()
        .expect("last_config_apply parsed");
    assert!(!apply.succeeded);
    assert_eq!(apply.stage.as_deref(), Some("reconcile"));
    assert!(!apply.retryable);
    assert_eq!(
        apply.error.as_deref(),
        Some("inbound bind conflict on 127.0.0.1:7890")
    );
    assert_eq!(apply.recorded_at_unix_ms, 1_797_400_000_000);

    let wire = serde_json::to_value(&current).unwrap();
    assert_eq!(wire["forwardingReady"], false);
    assert_eq!(wire["isolatedComponents"], 1);
    assert_eq!(wire["isolatedInbounds"], 2);
    assert_eq!(wire["pendingCleanup"], true);
    assert_eq!(wire["lastConfigApply"]["succeeded"], false);
    assert_eq!(wire["lastConfigApply"]["stage"], "reconcile");
    assert_eq!(wire["lastConfigApply"]["retryable"], false);
    assert_eq!(
        wire["lastConfigApply"]["recordedAtUnixMs"],
        1_797_400_000_000u64
    );
}

#[test]
fn flow_source_mac_and_process_uid_are_optional_and_normalized() {
    let old = parse_connection(&json!({
        "flow_id": "101",
        "network": "tcp",
        "source": { "ip": "192.168.1.20", "port": 54321, "process_name": "curl" },
        "target": { "host": "example.com", "port": 443 }
    }))
    .unwrap();
    assert_eq!(old.source_mac, None);
    assert_eq!(old.process_uid, None);
    let old_wire = serde_json::to_value(&old).unwrap();
    assert!(old_wire.get("sourceMac").is_none());
    assert!(old_wire.get("processUid").is_none());

    let current = parse_connection(&json!({
        "flow_id": "102",
        "network": "udp",
        "source": {
            "ip": "192.168.1.21",
            "port": 51234,
            "mac": "AA-BB-CC-DD-EE-01",
            "process_id": 4321,
            "process_uid": 1000,
            "process_name": "firefox"
        },
        "target": { "host": "cloudflare.com", "port": 443 }
    }))
    .unwrap();
    assert_eq!(current.source_mac.as_deref(), Some("aa:bb:cc:dd:ee:01"));
    assert_eq!(current.process_uid, Some(1000));
    let wire = serde_json::to_value(&current).unwrap();
    assert_eq!(wire["sourceMac"], "aa:bb:cc:dd:ee:01");
    assert_eq!(wire["processUid"], 1000);
}

#[test]
fn health_unified_contract_parses_process_alive_rollback_status_and_unknown_legacy() {
    // Scenario B / C / D / E unified contract fields parse cleanly.
    let scenario_b = parse_health(&json!({
        "process_alive": true,
        "healthy": true,
        "forwarding_ready": true,
        "core_instance_id": "core-inst-7",
        "config_generation": 12,
        "last_config_apply": {
            "succeeded": false,
            "stage": "reconcile",
            "retryable": true,
            "rollback_status": "restored",
            "error": "port 7890 in use",
            "recorded_at_unix_ms": 1797495900000u64
        }
    }));
    assert_eq!(scenario_b.process_alive, Some(true));
    assert!(scenario_b.healthy);
    assert_eq!(scenario_b.health_status.as_deref(), Some("healthy"));
    assert_eq!(scenario_b.effective_forwarding_ready(), Some(true));
    assert_eq!(scenario_b.core_instance_id.as_deref(), Some("core-inst-7"));
    assert_eq!(scenario_b.config_generation, Some(12));
    assert_eq!(
        scenario_b
            .last_config_apply
            .as_ref()
            .and_then(|a| a.rollback_status.as_deref()),
        Some("restored")
    );
    let wire_b = serde_json::to_value(&scenario_b).unwrap();
    assert_eq!(wire_b["processAlive"], true);
    assert_eq!(wire_b["healthStatus"], "healthy");
    assert_eq!(wire_b["coreInstanceId"], "core-inst-7");
    assert_eq!(wire_b["configGeneration"], 12);
    assert_eq!(wire_b["lastConfigApply"]["rollbackStatus"], "restored");

    // Scenario D: degraded forwarding_ready=false keeps explicit degraded state.
    let scenario_d = parse_health(&json!({
        "process_alive": true,
        "healthy": false,
        "forwarding_ready": false,
        "degraded_reasons": ["last_config_apply_failed:prepare", "last_config_apply_failed:prepare"],
        "isolated_components": 1,
        "isolated_inbounds": 2,
        "pending_cleanup": true,
        "last_config_apply": {
            "succeeded": false,
            "stage": "prepare",
            "retryable": true,
            "rollback_status": "not_needed"
        }
    }));
    assert!(!scenario_d.healthy);
    assert_eq!(scenario_d.health_status.as_deref(), Some("degraded"));
    assert_eq!(scenario_d.effective_forwarding_ready(), Some(false));
    assert!(scenario_d.is_degraded());
    assert_eq!(scenario_d.degraded_reasons.len(), 1);
    assert_eq!(
        scenario_d
            .last_config_apply
            .as_ref()
            .and_then(|a| a.rollback_status.as_deref()),
        Some("not_needed")
    );

    // Scenario H: missing `healthy` and missing `rollback_status` are treated as unknown,
    // never fabricated as healthy=true or restored.
    let legacy = parse_health(&json!({
        "engine_version": "0.0.2",
        "last_config_apply": {
            "succeeded": false,
            "stage": "reconcile",
            "retryable": true
        }
    }));
    assert!(!legacy.healthy);
    assert_eq!(legacy.health_status.as_deref(), Some("unknown"));
    assert!(legacy.is_health_unknown());
    assert_eq!(legacy.effective_forwarding_ready(), None);
    assert_eq!(
        legacy
            .last_config_apply
            .as_ref()
            .and_then(|a| a.rollback_status.as_deref()),
        None
    );

    // Malformed non-object health payload returns `invalid_response` instead of defaults.
    let malformed = parse_health_response(
        Some(json!({ "ok": true, "result": { "health": "not-an-object" } })),
        None,
    )
    .unwrap_err();
    assert_eq!(malformed.code, "invalid_response");
}

#[test]
fn readiness_health_ping_fallback_is_strictly_limited_to_unsupported_queries() {
    use super::super::queries::{health_from_legacy_ping, is_health_query_unsupported};

    assert!(is_health_query_unsupported(&AppError::unsupported(
        "health query unsupported"
    )));
    assert!(is_health_query_unsupported(&AppError::invalid_argument(
        "unknown variant `health`"
    )));
    assert!(!is_health_query_unsupported(&AppError {
        code: "timeout",
        message: "IPC timed out".into(),
        details: None,
    }));
    assert!(!is_health_query_unsupported(&AppError {
        code: "connection_closed",
        message: "pipe closed".into(),
        details: None,
    }));
    assert!(!is_health_query_unsupported(&AppError {
        code: "permission_denied",
        message: "access denied".into(),
        details: None,
    }));
    assert!(!is_health_query_unsupported(&AppError {
        code: "invalid_response",
        message: "malformed json".into(),
        details: None,
    }));

    // Ping fallback proves IPC reachability ONLY — never fabricates healthy=true.
    let ping_health = health_from_legacy_ping(Some("0.0.2".to_string()));
    assert!(!ping_health.healthy);
    assert!(ping_health.is_health_unknown());
    assert_eq!(ping_health.probe_source.as_deref(), Some("ping_fallback"));
    assert_eq!(ping_health.effective_forwarding_ready(), None);
    assert_eq!(ping_health.engine_version.as_deref(), Some("0.0.2"));
}
