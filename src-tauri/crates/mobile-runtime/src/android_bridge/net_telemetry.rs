use serde_json::{json, Value};
use zero_api::QueryRequest;
use zero_proxy::net_telemetry;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(crate) struct SwitchSample {
    pub(crate) network_generation: u64,
    event_elapsed_ns: u64,
    notify_elapsed_ns: u64,
    ack_elapsed_ns: u64,
    fast_path: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NetTelemetryCommand {
    SetEnabled(bool),
    RecordSwitch(SwitchSample),
}

#[cfg(target_os = "android")]
static SWITCH_SAMPLE: std::sync::Mutex<Option<(String, SwitchSample)>> =
    std::sync::Mutex::new(None);

#[cfg(target_os = "android")]
pub(crate) fn record_switch_sample(instance: &str, sample: SwitchSample) {
    let mut last = SWITCH_SAMPLE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if last.as_ref().is_some_and(|(id, previous)| {
        id == instance && previous.ack_elapsed_ns >= sample.ack_elapsed_ns
    }) {
        return;
    }
    *last = Some((instance.to_owned(), sample));
}

#[cfg(target_os = "android")]
pub(crate) fn switch_sample(instance: &str) -> Option<SwitchSample> {
    SWITCH_SAMPLE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .filter(|(id, _)| id == instance)
        .map(|(_, sample)| *sample)
}

pub(crate) fn net_telemetry_query(request: &QueryRequest) -> Option<Result<Value, &'static str>> {
    let QueryRequest::Unknown(value) = request else {
        return None;
    };
    let params = value.get("diagnostics.net_telemetry")?;
    if !params.as_object().is_some_and(|obj| obj.is_empty())
        || !value.as_object().is_some_and(|obj| obj.len() == 1)
    {
        return Some(Err("net telemetry query takes an empty object"));
    }
    let telemetry = net_telemetry::global();
    let s = telemetry.snapshot();
    let flows: Vec<_> = zero_proxy::recent_network_timings()
        .into_iter()
        .map(|flow| {
            json!({
                "flow_id": flow.flow_id.to_string(),
                "network_generation": flow.network_generation,
                "dns_ns": flow.dns_ns,
                "dial_ns": flow.dial_ns,
                "tls_ns": flow.tls_ns,
                "sniff_ns": flow.sniff_ns,
                "first_response_ns": flow.first_response_ns,
            })
        })
        .collect();
    Some(Ok(json!({
        "enabled": telemetry.is_enabled(),
        "flows": flows,
        "dns_family_wait_cancelled": s.dns_family_wait_cancelled,
        "tls_handshakes": s.tls_handshakes,
        "tls_resumed_handshakes": s.tls_resumed_handshakes,
        "tun_rx_packets": s.tun_rx_packets,
        "tun_rx_bytes": s.tun_rx_bytes,
        "rx_credit_pause_count": s.rx_credit_pause_count,
        "rx_credit_pause_nanos": s.rx_credit_pause_nanos,
        "rx_credit_paused_now": s.rx_credit_paused_now,
        "tun_tx_submitted_packets": s.tun_tx_submitted_packets,
        "tun_tx_submitted_bytes": s.tun_tx_submitted_bytes,
        "tun_tx_eagain_count": s.tun_tx_eagain_count,
        "credit_tx_occupied_frames": s.credit_tx_occupied_frames,
        "credit_tx_occupied_bytes": s.credit_tx_occupied_bytes,
        "credit_tx_limit_frames": s.credit_tx_limit_frames,
        "credit_tx_limit_bytes": s.credit_tx_limit_bytes,
        "credit_meta_occupied_allocs": s.credit_meta_occupied_allocs,
        "credit_meta_limit_allocs": s.credit_meta_limit_allocs,
        "credit_return_count": s.credit_return_count,
        "credit_waiter_count": s.credit_waiter_count,
        "tcp_ack_processed": s.tcp_ack_processed,
        "tcp_retransmit_count": s.tcp_retransmit_count,
        "tcp_rto_retransmit_count": s.tcp_rto_retransmit_count,
        "tcp_output_backpressure_count": s.tcp_output_backpressure_count,
        "tcp_last_rto_ms": s.tcp_last_rto_ms,
        "tcp_last_peer_rwnd": s.tcp_last_peer_rwnd,
        "tcp_last_cwnd": s.tcp_last_cwnd,
        "tcp_last_srtt_us": s.tcp_last_srtt_us,
        "tcp_last_in_flight_bytes": s.tcp_last_in_flight_bytes,
        "tcp_application_limited_samples": s.tcp_application_limited_samples,
        "tcp_application_limited_nanos": s.tcp_application_limited_nanos,
        "tcp_rwnd_limited_nanos": s.tcp_rwnd_limited_nanos,
        "tcp_window_observed_nanos": s.tcp_window_observed_nanos,
        "quota_driver_timer_wakes": s.quota_driver_timer_wakes,
        "statistics_sampler_timer_wakes": s.statistics_sampler_timer_wakes,
    })))
}

/// This is a bridge-local diagnostic toggle, not a persisted core setting.
pub(crate) fn net_telemetry_command(
    request: &str,
) -> Option<Result<NetTelemetryCommand, &'static str>> {
    let value: Value = serde_json::from_str(request).ok()?;
    match value.get("method")?.as_str()? {
        "diagnostics.set_net_telemetry" => Some(
            value
                .pointer("/params/enabled")
                .and_then(Value::as_bool)
                .map(NetTelemetryCommand::SetEnabled)
                .ok_or("net telemetry command requires a boolean params.enabled"),
        ),
        "diagnostics.net_switch_trace" => Some(switch_command(value)),
        _ => None,
    }
}

fn switch_command(mut value: Value) -> Result<NetTelemetryCommand, &'static str> {
    let params = value
        .get_mut("params")
        .ok_or("network switch trace requires params")?;
    let sample: SwitchSample = serde_json::from_value(params.take())
        .map_err(|_| "network switch trace has invalid timestamps or generation")?;
    if sample.event_elapsed_ns > sample.notify_elapsed_ns
        || sample.notify_elapsed_ns > sample.ack_elapsed_ns
        || sample.network_generation == 0
        || value.get("event_elapsed_ns").and_then(Value::as_u64) != Some(sample.event_elapsed_ns)
    {
        return Err("network switch trace timestamps or generation are inconsistent");
    }
    Ok(NetTelemetryCommand::RecordSwitch(sample))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_wire_contract() {
        let query = serde_json::from_str(r#"{"diagnostics.net_telemetry":{}}"#).unwrap();
        let snapshot = net_telemetry_query(&query).unwrap().unwrap();
        assert!(snapshot["rx_credit_pause_count"].is_u64());
        let bad_query = serde_json::from_str(r#"{"diagnostics.net_telemetry":true}"#).unwrap();
        assert!(net_telemetry_query(&bad_query).unwrap().is_err());
        let standard = serde_json::from_str(r#"{"diagnostics":{}}"#).unwrap();
        assert!(net_telemetry_query(&standard).is_none());
        assert_eq!(
            net_telemetry_command(
                r#"{"method":"diagnostics.set_net_telemetry","params":{"enabled":true}}"#
            ),
            Some(Ok(NetTelemetryCommand::SetEnabled(true)))
        );
        assert!(
            net_telemetry_command(r#"{"method":"diagnostics.set_net_telemetry"}"#)
                .unwrap()
                .is_err()
        );
        let trace = r#"{"method":"diagnostics.net_switch_trace","event_elapsed_ns":12,"params":{"event_elapsed_ns":12,"notify_elapsed_ns":15,"ack_elapsed_ns":25,"network_generation":4,"fast_path":true}}"#;
        assert!(matches!(
            net_telemetry_command(trace),
            Some(Ok(NetTelemetryCommand::RecordSwitch(_)))
        ));
        assert!(net_telemetry_command(
            &trace.replace("\"ack_elapsed_ns\":25", "\"ack_elapsed_ns\":10")
        )
        .unwrap()
        .is_err());
    }
}
