//! Zero kernel query methods.
//!
//! Each function sends an IPC query and parses the response into a
//! GUI model type. All functions are stateless — they receive
//! `CoreIpcOptions` and return parsed results.

use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};
use crate::kernel::protocol;
use crate::models::core::CoreIpcOptions;
use crate::models::gui_core::{
    GuiConnection, GuiConnectionList, GuiConnectionListOptions, GuiCoreHealth,
    GuiDeviceLoadSnapshot, GuiDnsQueryFilter, GuiDnsQueryRecord, GuiFeatureStatus, GuiPolicyGroup,
    GuiTrafficStats, GuiZeroCapabilities,
};

use super::parsing::{
    normalize_optional, parse_capabilities, parse_connection, parse_connection_list,
    parse_device_load, parse_dns_query_records, parse_feature_runtime_status,
    parse_health_response, parse_policy_groups, parse_stats, response_kernel_version, string_at,
    unwrap_call_result,
};

const DEFAULT_CONNECTION_LIMIT: u32 = 100;
const MAX_CONNECTION_LIMIT: u32 = 500;

pub use znet_engine_client::configuration::RuntimeIdentity as KernelRuntimeIdentity;

/// Read the authoritative identity of the currently reachable Zero runtime.
pub async fn runtime_identity(options: Option<CoreIpcOptions>) -> AppResult<KernelRuntimeIdentity> {
    let value = query_variant(json!({"runtime": {}}), "runtime", options).await?;
    parse_runtime_identity(&value)
}

/// Extract the post-apply identity returned by `config.apply`.
pub fn config_apply_identity(value: &Value) -> AppResult<KernelRuntimeIdentity> {
    parse_runtime_identity(value.get("result").unwrap_or(value))
}

pub(crate) fn parse_runtime_identity(value: &Value) -> AppResult<KernelRuntimeIdentity> {
    let core_instance_id = string_at(value, &["core_instance_id", "coreInstanceId"])
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::internal("core response omitted core_instance_id"))?;
    Ok(KernelRuntimeIdentity { core_instance_id })
}

/// Query detailed kernel health (version, uptime, etc.).
pub async fn core_health(options: Option<CoreIpcOptions>) -> AppResult<GuiCoreHealth> {
    let call = protocol::get_health(options).await?;
    parse_health_response(call.response, call.error)
}

/// Whether an error from `query.health` indicates an older kernel that does
/// not implement the `health` query variant (and therefore warrants a legacy
/// `ping` liveness probe). Transport failures (timeout, disconnect,
/// permission denied, parse errors) must NEVER fall back to `ping`.
pub(crate) fn is_health_query_unsupported(error: &AppError) -> bool {
    if error.code == "unsupported" {
        return true;
    }
    if matches!(error.code, "invalid_argument" | "core_error") {
        let lower = error.message.to_ascii_lowercase();
        return lower.contains("unknown variant")
            || lower.contains("unknown query")
            || lower.contains("unsupported query")
            || lower.contains("unrecognized query")
            || lower.contains("did not match any variant");
    }
    false
}

/// Build an honest legacy health snapshot when an older kernel lacks
/// `query.health` but responds to `ping`. `ping` proves control-plane
/// reachability only — never fabricate `healthy = true` or `forwarding_ready`.
pub(crate) fn health_from_legacy_ping(ping_version: Option<String>) -> GuiCoreHealth {
    GuiCoreHealth {
        process_alive: Some(true),
        healthy: false,
        health_status: Some("unknown".to_string()),
        probe_source: Some("ping_fallback".to_string()),
        engine_version: ping_version,
        ..Default::default()
    }
}

/// Fast liveness check — query `health` directly (1 IPC round-trip) and ONLY
/// fall back to `ping` when an older kernel explicitly does not support
/// `query.health`. Transport timeouts, disconnects, permission errors, and
/// malformed responses are propagated verbatim so callers never mistake them
/// for a healthy kernel.
pub async fn core_readiness_health(options: Option<CoreIpcOptions>) -> AppResult<GuiCoreHealth> {
    let mut health_opts = options.clone().unwrap_or_default();
    health_opts.timeout_ms = Some(health_opts.timeout_ms.unwrap_or(2_000).min(2_000));
    match core_health(Some(health_opts)).await {
        Ok(health) => Ok(health),
        Err(error) if is_health_query_unsupported(&error) => {
            let ping = protocol::ping(options).await?;
            let ping_version = ping.response.as_ref().and_then(response_kernel_version);
            unwrap_call_result(ping.response, ping.error)?;
            Ok(health_from_legacy_ping(ping_version))
        }
        Err(error) => Err(error),
    }
}

/// Query traffic counters.
pub async fn traffic_stats(options: Option<CoreIpcOptions>) -> AppResult<GuiTrafficStats> {
    let value = query_variant(json!({"stats": {}}), "stats", options).await?;
    Ok(parse_stats(&value))
}

/// Query latest host/process device load snapshot (`device_load_v1`).
pub async fn device_load(
    options: Option<CoreIpcOptions>,
) -> AppResult<Option<GuiDeviceLoadSnapshot>> {
    let value = query_variant(json!({"device_load": {}}), "device_load", options).await?;
    if value.is_null() {
        return Ok(None);
    }
    Ok(parse_device_load(&value))
}

/// Query recent DNS completion records (`dns_query_events_v1`).
pub async fn recent_dns_queries(
    filter: Option<GuiDnsQueryFilter>,
    options: Option<CoreIpcOptions>,
) -> AppResult<Vec<GuiDnsQueryRecord>> {
    let filter = filter.unwrap_or_default();
    let mut query = Map::new();
    if let Some(qname) = normalize_optional(filter.qname) {
        query.insert("qname".to_string(), json!(qname));
    }
    if let Some(outcome) = normalize_optional(filter.outcome) {
        query.insert("outcome".to_string(), json!(outcome));
    }
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    query.insert("limit".to_string(), json!(limit));

    let value = query_variant(
        json!({"recent_dns_queries": Value::Object(query)}),
        "recent_dns_queries",
        options,
    )
    .await?;
    Ok(parse_dns_query_records(&value))
}

/// Query kernel capabilities surface.
pub async fn zero_capabilities(options: Option<CoreIpcOptions>) -> AppResult<GuiZeroCapabilities> {
    let value = query_variant(json!({"capabilities": {}}), "capabilities", options).await?;
    Ok(parse_capabilities(&value, None))
}

/// Extract feature keys from capabilities.
pub async fn capability_feature_keys(options: Option<CoreIpcOptions>) -> AppResult<Vec<String>> {
    Ok(zero_capabilities(options).await?.features)
}

/// Query all policy groups.
pub async fn policy_groups(options: Option<CoreIpcOptions>) -> AppResult<Vec<GuiPolicyGroup>> {
    let value = query_variant(json!({"policies": {}}), "policies", options).await?;
    Ok(parse_policy_groups(&value))
}

/// Query active connections (flows).
pub async fn connections(
    list_options: Option<GuiConnectionListOptions>,
    ipc_options: Option<CoreIpcOptions>,
) -> AppResult<GuiConnectionList> {
    let options = list_options.unwrap_or(GuiConnectionListOptions {
        limit: None,
        inbound_tag: None,
        principal_key: None,
    });
    let limit = options
        .limit
        .unwrap_or(DEFAULT_CONNECTION_LIMIT)
        .clamp(1, MAX_CONNECTION_LIMIT);
    let mut filter = Map::new();
    if let Some(inbound_tag) = normalize_optional(options.inbound_tag) {
        filter.insert("inbound_tag".to_string(), json!(inbound_tag));
    }
    if let Some(principal_key) = normalize_optional(options.principal_key) {
        filter.insert("principal_key".to_string(), json!(principal_key));
    }

    let value = query_variant(
        json!({
            "active_flows": {
                "limit": limit,
                "filter": Value::Object(filter),
            }
        }),
        "active_flows",
        ipc_options,
    )
    .await?;

    Ok(parse_connection_list(&value, limit))
}

/// Query a single connection by flow ID.
pub async fn connection_detail(
    flow_id: String,
    options: Option<CoreIpcOptions>,
) -> AppResult<GuiConnection> {
    let flow_id = super::parsing::normalize_non_empty(flow_id, "flowId")?;
    let value = query_variant(json!({"flow": {"flow_id": flow_id}}), "flow", options).await?;
    parse_connection(&value)
        .ok_or_else(|| crate::errors::AppError::invalid_argument("core returned invalid flow"))
}

/// Check if a feature is supported by querying capabilities.
pub async fn feature_status(
    key: &str,
    candidates: &[&str],
    options: Option<CoreIpcOptions>,
) -> AppResult<GuiFeatureStatus> {
    let capabilities = zero_capabilities(options).await?;
    let supported = capabilities.features.iter().any(|feature| {
        candidates
            .iter()
            .any(|candidate| feature.eq_ignore_ascii_case(candidate))
    });

    Ok(GuiFeatureStatus {
        key: key.to_string(),
        supported,
        enabled: false,
        state: if supported {
            "available"
        } else {
            "unsupported"
        }
        .to_string(),
        reason: (!supported).then(|| format!("zero capability does not declare {key}")),
    })
}

/// DNS subsystem status.
pub async fn dns_status(options: Option<CoreIpcOptions>) -> AppResult<GuiFeatureStatus> {
    feature_status("dns", &["dns", "dns-status", "dns-snapshot"], options).await
}

/// TUN status via the documented `tun_status` query variant.
///
/// Falls back to a capability-based feature check when the kernel does not
/// support the `tun_status` query (pre-v0.0.12 kernels).  The legacy
/// `tun.status` command was never a valid kernel method and has been
/// removed — the kernel only exposes `tun.start` / `tun.stop` commands.
pub async fn tun_status(options: Option<CoreIpcOptions>) -> AppResult<GuiFeatureStatus> {
    let fallback = feature_status(
        "tun",
        &["tun", "tun-status", "tun-snapshot"],
        options.clone(),
    )
    .await;

    // Primary: use the documented tun_status query with variant unwrapping
    if let Ok(value) = query_variant(json!({"tun_status": {}}), "tun_status", options.clone()).await
    {
        return Ok(parse_feature_runtime_status(
            "tun",
            &value,
            fallback.as_ref().ok(),
        ));
    }

    fallback
}

/// Network stack status.
pub async fn stack_status(options: Option<CoreIpcOptions>) -> AppResult<GuiFeatureStatus> {
    feature_status("stack", &["system-stack", "stack", "stack-status"], options).await
}

/// Rule engine status.
pub async fn rule_status(options: Option<CoreIpcOptions>) -> AppResult<GuiFeatureStatus> {
    feature_status(
        "rules",
        &["rules", "rule-status", "rule-snapshot", "routing"],
        options,
    )
    .await
}

/// Query the kernel's current config snapshot.
pub async fn query_config(options: Option<CoreIpcOptions>) -> AppResult<Value> {
    query_variant(json!({"config": {}}), "config", options).await
}

/// Query recently completed connections (flows).
pub async fn recent_connections(
    list_options: Option<GuiConnectionListOptions>,
    ipc_options: Option<CoreIpcOptions>,
) -> AppResult<GuiConnectionList> {
    let options = list_options.unwrap_or(GuiConnectionListOptions {
        limit: None,
        inbound_tag: None,
        principal_key: None,
    });
    let limit = options
        .limit
        .unwrap_or(DEFAULT_CONNECTION_LIMIT)
        .clamp(1, MAX_CONNECTION_LIMIT);
    let mut filter = Map::new();
    if let Some(inbound_tag) = normalize_optional(options.inbound_tag) {
        filter.insert("inbound_tag".to_string(), json!(inbound_tag));
    }
    if let Some(principal_key) = normalize_optional(options.principal_key) {
        filter.insert("principal_key".to_string(), json!(principal_key));
    }

    let value = query_variant(
        json!({
            "recent_flows": {
                "limit": limit,
                "filter": Value::Object(filter),
            }
        }),
        "recent_flows",
        ipc_options,
    )
    .await?;

    Ok(parse_connection_list(&value, limit))
}

/// Query event sink delivery status.
pub async fn sinks(options: Option<CoreIpcOptions>) -> AppResult<Value> {
    query_variant(json!({"sinks": {}}), "sinks", options).await
}

/// Query diagnostics overview.
pub async fn diagnostics(options: Option<CoreIpcOptions>) -> AppResult<Value> {
    query_variant(json!({"diagnostics": {}}), "diagnostics", options).await
}

// ── Internal helpers ────────────────────────────────────────────────

/// Execute an IPC query and return only the validated variant payload.
///
/// Raw IPC envelopes remain available through `core_ipc_query`; GUI-facing
/// query consumers should use this boundary so `api_id/ok/id/result` never
/// leaks into application state.
pub async fn query_value(
    request: Value,
    variant: &str,
    options: Option<CoreIpcOptions>,
) -> AppResult<Value> {
    let call = protocol::query(request, options).await?;
    let response = unwrap_call_result(call.response, call.error)?;
    unwrap_query_variant_wrapped(response, variant)
}

pub(crate) async fn query_value_once(variant: &str, options: CoreIpcOptions) -> AppResult<Value> {
    let call = protocol::request_single_shot(
        json!({"type": "query", "request": {variant: {}}}),
        Some(options),
    )
    .await?;
    let response = unwrap_call_result(call.response, call.error)?;
    unwrap_query_variant_wrapped(response, variant)
}

async fn query_variant(
    request: Value,
    variant: &str,
    options: Option<CoreIpcOptions>,
) -> AppResult<Value> {
    query_value(request, variant, options).await
}

/// Unwrap the externally-tagged QueryResponse variant from a `result` value.
/// IPC Query responses wrap data as `result.{variant_key}`, e.g.
/// `result.health`, `result.active_flows`, etc.
/// Falls back to the raw value if the variant key is not present.
pub(super) fn unwrap_query_variant_wrapped(result: Value, variant: &str) -> AppResult<Value> {
    if let Some(obj) = result.as_object() {
        if let Some(variant_data) = obj.get(variant) {
            return Ok(variant_data.clone());
        }
    }
    // Fallback: result is already the inner data (flat/old shape)
    Ok(result)
}
