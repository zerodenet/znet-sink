//! Platform-independent bridge helpers and wire receipts shared by the Android JNI layer
//! and host unit tests.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::{core_version, Error, Phase, RuntimeConfig, RuntimeEvidenceSnapshot};

mod fetch;
#[cfg(any(target_os = "android", test))]
mod net_telemetry;
#[cfg(target_os = "android")]
pub(crate) use net_telemetry::{
    net_telemetry_command, net_telemetry_query, record_switch_sample, switch_sample,
    NetTelemetryCommand,
};
pub(crate) use fetch::FETCH_INBOUND_TAG;
pub use fetch::{prepare_android_fetch_config, AndroidFetchSessions, FetchStartReceipt, FetchStopReceipt};

pub const MIN_TUN_MTU: u16 = 1280;
pub const MAX_TUN_MTU: u16 = 9000;
pub const DEFAULT_TUN_TAG: &str = "tun-in";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartReceipt {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    pub core_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_http_proxy_port: Option<u16>,
    pub external_tun_attached: bool,
    pub protected_egress: bool,
    pub dns_hijack: bool,
    pub dns_confirmed: bool,
    pub network_generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_stage_ms: Option<u64>,
}

impl StartReceipt {
    /// Attach a closed-set failure stage recorded by RuntimeOwner. Only fixed
    /// tokens from the owner allowlist are accepted; arbitrary text is dropped.
    pub fn with_owner_stage(mut self, evidence: &RuntimeEvidenceSnapshot) -> Self {
        if let Some(stage) = evidence.failure_stage {
            if crate::owner::RUNTIME_FAILURE_STAGES.contains(&stage) {
                self.failure_stage = Some(stage.to_owned());
                self.failure_stage_ms = evidence.failure_stage_ms;
            }
        }
        self
    }

    /// Attach a fixed stage token only if it is in the closed allowlist.
    pub(crate) fn with_fixed_stage(mut self, stage: &'static str, ms: Option<u64>) -> Self {
        if crate::owner::RUNTIME_FAILURE_STAGES.contains(&stage) {
            self.failure_stage = Some(stage.to_owned());
            self.failure_stage_ms = ms;
        }
        self
    }

    /// Attach a fixed stage only when no owner-recorded stage is present.
    pub(crate) fn with_fixed_stage_if_missing(
        mut self,
        stage: &'static str,
        ms: Option<u64>,
    ) -> Self {
        if self.failure_stage.is_none()
            && crate::owner::RUNTIME_FAILURE_STAGES.contains(&stage)
        {
            self.failure_stage = Some(stage.to_owned());
            self.failure_stage_ms = ms;
        }
        self
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            core_instance_id: None,
            config_revision: None,
            profile_id: None,
            core_version: core_version().to_owned(),
            managed_http_proxy_port: None,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 0,
            failure_stage: None,
            failure_stage_ms: None,
        }
    }

    pub fn ok(
        profile_id: String,
        evidence: &RuntimeEvidenceSnapshot,
        managed_http_proxy_port: Option<u16>,
    ) -> Self {
        let (core_instance_id, config_revision) = match &evidence.identity {
            Some(id) => (
                Some(id.core_instance_id.clone()),
                Some(id.config_revision.to_string()),
            ),
            None => (None, None),
        };
        Self {
            ok: true,
            error: None,
            core_instance_id,
            config_revision,
            profile_id: Some(profile_id),
            core_version: core_version().to_owned(),
            managed_http_proxy_port,
            external_tun_attached: evidence.external_tun_attached,
            protected_egress: evidence.protected_egress,
            dns_hijack: evidence.dns_hijack,
            dns_confirmed: evidence.dns_confirmed,
            network_generation: evidence.network_generation,
            failure_stage: None,
            failure_stage_ms: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopReceipt {
    pub ok: bool,
    pub stopped: bool,
    pub was_running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotReceipt {
    pub phase: String,
    pub proxy_running: bool,
    pub external_tun_attached: bool,
    pub protected_egress: bool,
    pub dns_hijack: bool,
    pub dns_confirmed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_revision: Option<String>,
    pub core_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_http_proxy_port: Option<u16>,
    pub network_generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl SnapshotReceipt {
    pub fn stopped() -> Self {
        Self {
            phase: Phase::Stopped.as_str().to_owned(),
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            core_instance_id: None,
            profile_id: None,
            config_revision: None,
            core_version: core_version().to_owned(),
            managed_http_proxy_port: None,
            network_generation: 0,
            last_error: None,
        }
    }

    pub fn starting(profile_id: String) -> Self {
        Self {
            phase: Phase::Starting.as_str().to_owned(),
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            core_instance_id: None,
            profile_id: Some(profile_id),
            config_revision: None,
            core_version: core_version().to_owned(),
            managed_http_proxy_port: None,
            network_generation: 0,
            last_error: None,
        }
    }

    pub fn stopping(
        core_instance_id: Option<String>,
        config_revision: Option<String>,
        last_error: Option<String>,
    ) -> Self {
        Self {
            phase: Phase::Stopping.as_str().to_owned(),
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            core_instance_id,
            profile_id: None,
            config_revision,
            core_version: core_version().to_owned(),
            managed_http_proxy_port: None,
            network_generation: 0,
            last_error,
        }
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            phase: Phase::Failed.as_str().to_owned(),
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            core_instance_id: None,
            profile_id: None,
            config_revision: None,
            core_version: core_version().to_owned(),
            managed_http_proxy_port: None,
            network_generation: 0,
            last_error: Some(message.into()),
        }
    }

    pub fn from_evidence(
        profile_id: Option<String>,
        managed_http_proxy_port: Option<u16>,
        evidence: &RuntimeEvidenceSnapshot,
    ) -> Self {
        let (core_instance_id, config_revision) = match &evidence.identity {
            Some(id) => (
                Some(id.core_instance_id.clone()),
                Some(id.config_revision.to_string()),
            ),
            None => (None, None),
        };
        Self {
            phase: evidence.phase.as_str().to_owned(),
            proxy_running: evidence.proxy_running,
            external_tun_attached: evidence.external_tun_attached,
            protected_egress: evidence.protected_egress,
            dns_hijack: evidence.dns_hijack,
            dns_confirmed: evidence.dns_confirmed,
            core_instance_id,
            profile_id: evidence.proxy_running.then_some(profile_id).flatten(),
            config_revision,
            core_version: core_version().to_owned(),
            managed_http_proxy_port: evidence
                .proxy_running
                .then_some(managed_http_proxy_port)
                .flatten(),
            network_generation: evidence.network_generation,
            last_error: sanitize_last_error(evidence.last_error.as_deref()),
        }
    }
}

pub fn runtime_error_code(error: &Error) -> &'static str {
    match error {
        Error::ExecutorUnavailable => "runtime_executor_unavailable",
        Error::InvalidConfiguration => "runtime_config_invalid",
        Error::UncompiledProtocol => "runtime_feature_disabled",
        Error::SystemDnsDisallowed => "runtime_system_dns_disallowed",
        Error::NativeTunAdapterUnavailable => "unsupported",
        Error::CoreFailure => "runtime_start_failed",
        Error::Forbidden => "forbidden",
        Error::StaleIdentity => "stale_identity",
        Error::Busy => "busy",
        Error::NotSubmitted => "not_running",
        Error::ResultUnknown => "result_unknown",
        Error::Api(_) => "api_error",
    }
}

/// Sanitize any runtime `last_error` string before exposing it in snapshots or
/// receipts so raw Zero Core error messages (which may echo user tags, domains,
/// addresses, or ports) can never leak across the bridge.
pub fn sanitize_last_error(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    let is_known_code = raw.starts_with("runtime_")
        || raw.starts_with("config_")
        || raw.starts_with("previous_runtime_")
        || matches!(
            raw,
            STOP_TIMEOUT_IN_PROGRESS
                | START_TIMEOUT_IN_PROGRESS
                | "stop_task_terminated_unexpectedly"
                | "start_task_panicked"
                | "native_panic"
        );
    let safe_chars = raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'=' | b'.'));
    if is_known_code && safe_chars && raw.len() <= 128 {
        Some(raw.to_owned())
    } else {
        Some("runtime_error".to_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlError {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlEnvelope {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ControlError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_revision: Option<String>,
}

impl ControlEnvelope {
    pub fn ok(result: Value, core_instance_id: String, config_revision: u64) -> Self {
        Self {
            ok: true,
            result: Some(result),
            error: None,
            core_instance_id: Some(core_instance_id),
            config_revision: Some(config_revision.to_string()),
        }
    }

    pub fn err(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: None,
            error: Some(ControlError {
                code: code.into(),
                message: message.into(),
            }),
            core_instance_id: None,
            config_revision: None,
        }
    }

    pub fn from_runtime_error(error: Error) -> Self {
        let code = runtime_error_code(&error);
        let message = match &error {
            Error::Api(api_code) => format!("api_error:{api_code:?}"),
            _ => code.to_owned(),
        };
        Self::err(code, message)
    }
}

#[derive(Clone, Debug)]
pub struct PreparedAndroidConfig {
    pub runtime_config: RuntimeConfig,
    pub managed_http_proxy_port: Option<u16>,
    pub dns_hijack: bool,
}

/// Parse raw Zero Core JSON config for Android VPN execution, removing any
/// desktop `runtime.tun` block so Zero Core never attempts `/dev/net/tun`
/// creation directly.
pub fn prepare_android_config(config_json: &str) -> Result<PreparedAndroidConfig, String> {
    prepare_android_config_with_dns_hijack(config_json, None)
}

pub(crate) fn sanitize_json_error(stage: &str, error: &serde_json::Error) -> String {
    let category = match error.classify() {
        serde_json::error::Category::Io => "io",
        serde_json::error::Category::Syntax => "syntax",
        serde_json::error::Category::Data => "data",
        serde_json::error::Category::Eof => "eof",
    };
    format!(
        "config_json_{stage}_error:category={category}:line={}:column={}",
        error.line(),
        error.column()
    )
}

fn sanitize_config_error(error: &zero_config::ConfigError) -> String {
    use zero_config::ConfigError;
    match error {
        ConfigError::UnsupportedSchemaVersion { found, supported } => {
            format!("config_unsupported_schema_version:found={found}:supported={supported}")
        }
        ConfigError::ReadConfig { .. } => "config_io_error:field=config".to_owned(),
        ConfigError::ReadRuleSet { .. } => "config_io_error:field=route.rule_sets".to_owned(),
        ConfigError::ParseConfig(err) => sanitize_json_error("parse", err),
        ConfigError::EmptyTag { scope } => format!("config_empty_tag:scope={scope}"),
        ConfigError::DuplicateTag { scope, .. } => format!("config_duplicate_tag:scope={scope}"),
        ConfigError::DuplicateInboundListen { .. } => {
            "config_duplicate_inbound_listen:field=inbounds".to_owned()
        }
        ConfigError::InvalidRuleCondition(_) => "config_invalid_field:field=route.rules".to_owned(),
        ConfigError::InvalidInbound(_) => "config_invalid_field:field=inbounds".to_owned(),
        ConfigError::InvalidOutbound(_) => "config_invalid_field:field=outbounds".to_owned(),
        ConfigError::InvalidRuleSet(_) => "config_invalid_field:field=route.rule_sets".to_owned(),
        ConfigError::InvalidRouteAction(_) => "config_invalid_field:field=route".to_owned(),
        ConfigError::InvalidOutboundGroup(_) => {
            "config_invalid_field:field=outbound_groups".to_owned()
        }
        ConfigError::InvalidRuntime(_) => "config_invalid_field:field=runtime".to_owned(),
        ConfigError::InvalidApi(_) => "config_invalid_field:field=api".to_owned(),
        ConfigError::InvalidMode(_) => "config_invalid_field:field=mode".to_owned(),
        ConfigError::DuplicateRouteTargetTag { .. } => {
            "config_duplicate_route_target:field=outbounds".to_owned()
        }
        ConfigError::UndefinedRouteTargetTag { .. } => {
            "config_undefined_route_target:field=route".to_owned()
        }
        ConfigError::UndefinedRuleSetTag { .. } => {
            "config_undefined_rule_set:field=route.rules".to_owned()
        }
        ConfigError::InvalidDns(_) => "config_invalid_field:field=runtime.dns".to_owned(),
        ConfigError::InvalidHosts(_) => "config_invalid_field:field=hosts".to_owned(),
    }
}

/// Parse raw Zero Core JSON config for Android VPN execution while honoring an
/// explicit `dns_hijack` preference extracted before desktop `runtime.tun`
/// stripping. Explicit `Some(false)` is NEVER overridden to `true` even when
/// `runtime.dns.servers` is non-empty.
///
/// Errors are strictly sanitized to stable codes, field paths, and error
/// categories so raw configuration snippets or credentials never leak into
/// start receipts.
pub fn prepare_android_config_with_dns_hijack(
    config_json: &str,
    explicit_dns_hijack: Option<bool>,
) -> Result<PreparedAndroidConfig, String> {
    let mut value: Value =
        serde_json::from_str(config_json).map_err(|error| sanitize_json_error("parse", &error))?;
    let root = value
        .as_object_mut()
        .ok_or_else(|| "config_invalid_root:field=root:category=type".to_owned())?;

    let (tun_dns_hijack, has_dns_servers) =
        if let Some(runtime) = root.get_mut("runtime").and_then(Value::as_object_mut) {
            let tun_flag = runtime
                .remove("tun")
                .and_then(|tun| tun.get("dns_hijack").and_then(Value::as_bool));
            // Only enable DNS hijack when runtime.dns is configured; Zero Core
            // enforces non-empty DNS servers for protected TUN hijack.
            let has_servers = runtime
                .get("dns")
                .and_then(|dns| dns.get("servers"))
                .and_then(Value::as_object)
                .is_some_and(|servers| !servers.is_empty());
            (tun_flag, has_servers)
        } else {
            (None, false)
        };

    let dns_hijack = match explicit_dns_hijack.or(tun_dns_hijack) {
        Some(false) => false,
        Some(true) | None => has_dns_servers,
    };

    let managed_http_proxy_port = detect_managed_http_proxy_port(&value);
    let sanitized_json =
        serde_json::to_string(&value).map_err(|error| sanitize_json_error("serialize", &error))?;
    drop(value);
    let runtime_config =
        RuntimeConfig::parse(&sanitized_json).map_err(|error| sanitize_config_error(&error))?;
    drop(sanitized_json);

    Ok(PreparedAndroidConfig {
        runtime_config,
        managed_http_proxy_port,
        dns_hijack,
    })
}

fn build_probe_config_json(config_json: &str) -> Result<String, String> {
    let mut value: Value =
        serde_json::from_str(config_json).map_err(|error| sanitize_json_error("parse", &error))?;
    let root = value
        .as_object_mut()
        .ok_or_else(|| "config_invalid_root:field=root:category=type".to_owned())?;

    let mut probe_root = serde_json::Map::new();
    if let Some(schema_version) = root.remove("schema_version") {
        probe_root.insert("schema_version".to_owned(), schema_version);
    }
    probe_root.insert("inbounds".to_owned(), Value::Array(Vec::new()));
    if let Some(outbounds) = root.remove("outbounds") {
        probe_root.insert("outbounds".to_owned(), outbounds);
    }
    if let Some(groups) = root.remove("outbound_groups") {
        probe_root.insert("outbound_groups".to_owned(), groups);
    }
    probe_root.insert(
        "route".to_owned(),
        serde_json::json!({
            "rules": [],
            "final": { "type": "direct" }
        }),
    );
    let mut runtime = serde_json::Map::new();
    if let Some(mut source) = root.remove("runtime") {
        if let Some(source_obj) = source.as_object_mut() {
            // Do not silently discard an incompatible host budget during projection.
            if source_obj.contains_key("latency_test_timeout_ms") {
                return Err("config_invalid_field:field=runtime.latency_test_timeout_ms".into());
            }
            for key in [
                "latency_test_mode",
                "diagnostic_max_operations",
                "latency_test_url",
                "event_log_capacity",
                "event_log_stats_max_bytes",
                "device_load_sample_interval_seconds",
            ] {
                if let Some(v) = source_obj.remove(key) {
                    runtime.insert(key.into(), v);
                }
            }
            if let Some(mut dns_val) = source_obj.remove("dns") {
                let dns_obj = dns_val
                    .as_object_mut()
                    .ok_or_else(|| "config_invalid:field=runtime.dns:category=type".to_owned())?;
                // Probe DNS has no traffic dispatch, rule-set assets or Fake-IP state.
                let mut dns = serde_json::Map::new();
                for key in ["servers", "default_server", "policy"] {
                    if let Some(v) = dns_obj.remove(key) {
                        dns.insert(key.to_owned(), v);
                    }
                }
                runtime.insert("dns".into(), Value::Object(dns));
            }
        }
    }
    if !runtime.is_empty() {
        probe_root.insert("runtime".to_owned(), Value::Object(runtime));
    }
    drop(value);

    serde_json::to_string(&Value::Object(probe_root))
        .map_err(|error| sanitize_json_error("serialize", &error))
}

/// Prepare a minimal, port-free, rule-free Zero Core JSON config strictly for
/// temporary offline outbound latency probing on Android (no VpnService, no TUN,
/// no listening inbounds, no external rule-set disk I/O).
pub fn prepare_android_probe_config(config_json: &str) -> Result<String, String> {
    let sanitized_json = build_probe_config_json(config_json)?;
    let config =
        RuntimeConfig::parse(&sanitized_json).map_err(|error| sanitize_config_error(&error))?;
    if config
        .runtime
        .dns
        .as_ref()
        .is_some_and(|dns| dns.uses_system_dns())
    {
        return Err("runtime_system_dns_disallowed".to_owned());
    }
    Ok(sanitized_json)
}

/// Single-parse variant used by Android JNI `nativeProbeStart` to avoid
/// deserializing 1024-node configs twice in memory.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn prepare_android_probe_runtime_config(
    config_json: &str,
) -> Result<RuntimeConfig, String> {
    let sanitized_json = build_probe_config_json(config_json)?;
    let config =
        RuntimeConfig::parse(&sanitized_json).map_err(|error| sanitize_config_error(&error))?;
    drop(sanitized_json);
    if config
        .runtime
        .dns
        .as_ref()
        .is_some_and(|dns| dns.uses_system_dns())
    {
        return Err("runtime_system_dns_disallowed".to_owned());
    }
    Ok(config)
}

pub const STOP_TIMEOUT_IN_PROGRESS: &str = "stop_timeout_in_progress";
pub const START_TIMEOUT_IN_PROGRESS: &str = "start_timeout_in_progress";
pub const PREVIOUS_RUNTIME_STOP_UNCONFIRMED: &str = "previous_runtime_stop_unconfirmed";

/// Map the authoritative `RuntimeOwner::shutdown()` result into a `StopOutcome`.
///
/// - Confirmed retirement (`Ok(status)` -> `Phase::Stopped`): `ok = true, stopped = true`.
/// - Unconfirmed retirement (`Err(error)` -> `Phase::Failed` / `ResultUnknown`):
///   `ok = false, stopped = false` so `RuntimeSlot` fences the slot fail-closed instead
///   of falsely reporting `stopped: true` or recycling the slot to `Idle`.
pub fn owner_shutdown_to_stop_outcome(
    shutdown_result: Result<crate::Status, Error>,
    prev_identity: Option<crate::Identity>,
    last_error: Option<&str>,
) -> StopOutcome {
    match shutdown_result {
        Ok(status) => {
            let id = status.identity.or(prev_identity);
            StopOutcome {
                ok: true,
                stopped: true,
                core_instance_id: id.as_ref().map(|i| i.core_instance_id.clone()),
                config_revision: id.as_ref().map(|i| i.config_revision.to_string()),
                error: None,
            }
        }
        Err(error) => {
            let detail = sanitize_last_error(last_error)
                .unwrap_or_else(|| runtime_error_code(&error).to_owned());
            StopOutcome {
                ok: false,
                stopped: false,
                core_instance_id: prev_identity.as_ref().map(|i| i.core_instance_id.clone()),
                config_revision: prev_identity
                    .as_ref()
                    .map(|i| i.config_revision.to_string()),
                error: Some(detail),
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartWithTimeoutError<E> {
    Failed(E),
    TimedOut,
    Panicked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopOutcome {
    pub ok: bool,
    pub stopped: bool,
    pub core_instance_id: Option<String>,
    pub config_revision: Option<String>,
    pub error: Option<String>,
}

pub struct StoppingHandle {
    pub generation: u64,
    pub core_instance_id: Option<String>,
    pub config_revision: Option<String>,
    pub reason: String,
    pub done_rx: tokio::sync::watch::Receiver<Option<StopOutcome>>,
}

pub enum RuntimeSlotState<R> {
    Idle,
    Starting {
        generation: u64,
        profile_id: String,
    },
    Running {
        generation: u64,
        runtime: R,
    },
    Stopping(StoppingHandle),
    /// Previous runtime shutdown returned without confirming retirement (`stopped == false`).
    /// Keeps the slot fenced so no replacement runtime can overlap unretired resources and
    /// subsequent stops never fabricate an empty-slot `stopped = true`.
    Fenced {
        generation: u64,
        core_instance_id: Option<String>,
        config_revision: Option<String>,
        error: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum BeginStartOutcome {
    Ready(u64),
    MustStopRunning,
}

/// Fail-closed lifecycle slot shared by the Android JNI runtime and host tests.
/// Never drops an active runtime from the slot before `shutdown().await` actually
/// finishes: if waiting times out, the slot remains `Stopping`, subsequent stops
/// continue waiting (never falsely reporting `stopped: true`), and any new start
/// is rejected fail-closed until teardown confirms completion.
pub struct RuntimeSlot<R> {
    state: Arc<Mutex<RuntimeSlotState<R>>>,
    next_generation: AtomicU64,
}

impl<R> Default for RuntimeSlot<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R> RuntimeSlot<R> {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(RuntimeSlotState::Idle)),
            next_generation: AtomicU64::new(1),
        }
    }

    pub fn with_state<T>(&self, f: impl FnOnce(&RuntimeSlotState<R>) -> T) -> T {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&guard)
    }

    pub fn begin_start(&self, profile_id: String) -> Result<BeginStartOutcome, String> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*guard {
            RuntimeSlotState::Idle => {
                let generation = self.next_generation.fetch_add(1, Ordering::AcqRel);
                *guard = RuntimeSlotState::Starting {
                    generation,
                    profile_id,
                };
                Ok(BeginStartOutcome::Ready(generation))
            }
            RuntimeSlotState::Running { .. } => Ok(BeginStartOutcome::MustStopRunning),
            RuntimeSlotState::Stopping(_) => Err("previous_runtime_stop_in_progress".to_owned()),
            RuntimeSlotState::Starting { .. } => Err("runtime_start_in_progress".to_owned()),
            RuntimeSlotState::Fenced { .. } => Err(PREVIOUS_RUNTIME_STOP_UNCONFIRMED.to_owned()),
        }
    }

    pub fn commit_started(&self, generation: u64, runtime: R) -> Result<(), R> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(&*guard, RuntimeSlotState::Starting { generation: g, .. } if *g == generation) {
            *guard = RuntimeSlotState::Running {
                generation,
                runtime,
            };
            Ok(())
        } else {
            Err(runtime)
        }
    }

    pub fn abort_start(&self, generation: u64) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(&*guard, RuntimeSlotState::Starting { generation: g, .. } if *g == generation) {
            *guard = RuntimeSlotState::Idle;
        }
    }
}

impl<R: Send + 'static> RuntimeSlot<R> {
    pub fn stop_with_timeout<F, Fut>(
        &self,
        rt: &tokio::runtime::Runtime,
        timeout: Duration,
        identity_of: impl Fn(&R) -> (Option<String>, Option<String>),
        shutdown_fn: F,
    ) -> StopReceipt
    where
        F: FnOnce(R) -> Fut + Send + 'static,
        Fut: Future<Output = StopOutcome> + Send + 'static,
    {
        self.stop_with_timeout_expected(rt, timeout, None, identity_of, shutdown_fn)
    }

    /// Validate the expected instance under the same lock that transfers ownership
    /// to Stopping. A stale request never takes or shuts down the newer runtime.
    pub fn stop_with_timeout_expected<F, Fut>(
        &self,
        rt: &tokio::runtime::Runtime,
        timeout: Duration,
        expected: Option<(&str, &str)>,
        identity_of: impl Fn(&R) -> (Option<String>, Option<String>),
        shutdown_fn: F,
    ) -> StopReceipt
    where
        F: FnOnce(R) -> Fut + Send + 'static,
        Fut: Future<Output = StopOutcome> + Send + 'static,
    {
        let wait_target = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((instance, revision)) = expected {
                let matches = match &*guard {
                    RuntimeSlotState::Running { runtime, .. } => {
                        let observed = identity_of(runtime);
                        !instance.is_empty() && !revision.is_empty()
                            && observed.0.as_deref() == Some(instance)
                            && observed.1.as_deref() == Some(revision)
                    }
                    _ => false,
                };
                if !matches {
                    return StopReceipt {
                        ok: false, stopped: false, was_running: false,
                        core_instance_id: None, config_revision: None,
                        error: Some("stale_identity".into()),
                    };
                }
            }
            match std::mem::replace(&mut *guard, RuntimeSlotState::Idle) {
                RuntimeSlotState::Idle => {
                    return StopReceipt {
                        ok: true,
                        stopped: true,
                        was_running: false,
                        core_instance_id: None,
                        config_revision: None,
                        error: None,
                    };
                }
                RuntimeSlotState::Starting {
                    generation,
                    profile_id,
                } => {
                    *guard = RuntimeSlotState::Starting {
                        generation,
                        profile_id,
                    };
                    return StopReceipt {
                        ok: false,
                        stopped: false,
                        was_running: true,
                        core_instance_id: None,
                        config_revision: None,
                        error: Some("runtime_start_in_progress".to_owned()),
                    };
                }
                RuntimeSlotState::Fenced {
                    generation,
                    core_instance_id,
                    config_revision,
                    error,
                } => {
                    let receipt = StopReceipt {
                        ok: false,
                        stopped: false,
                        was_running: true,
                        core_instance_id: core_instance_id.clone(),
                        config_revision: config_revision.clone(),
                        error: Some(error.clone()),
                    };
                    *guard = RuntimeSlotState::Fenced {
                        generation,
                        core_instance_id,
                        config_revision,
                        error,
                    };
                    return receipt;
                }
                RuntimeSlotState::Stopping(stopping) => {
                    let rx = stopping.done_rx.clone();
                    let core_instance_id = stopping.core_instance_id.clone();
                    let config_revision = stopping.config_revision.clone();
                    *guard = RuntimeSlotState::Stopping(stopping);
                    (rx, core_instance_id, config_revision)
                }
                RuntimeSlotState::Running { runtime, .. } => {
                    let (core_instance_id, config_revision) = identity_of(&runtime);
                    let stop_gen = self.next_generation.fetch_add(1, Ordering::AcqRel);
                    let (done_tx, done_rx) =
                        tokio::sync::watch::channel::<Option<StopOutcome>>(None);
                    *guard = RuntimeSlotState::Stopping(StoppingHandle {
                        generation: stop_gen,
                        core_instance_id: core_instance_id.clone(),
                        config_revision: config_revision.clone(),
                        reason: STOP_TIMEOUT_IN_PROGRESS.to_owned(),
                        done_rx: done_rx.clone(),
                    });
                    let slot = Arc::clone(&self.state);
                    rt.spawn(async move {
                        let outcome = shutdown_fn(runtime).await;
                        finalize_stopping_slot(&slot, stop_gen, &outcome);
                        let _ = done_tx.send(Some(outcome));
                    });
                    (done_rx, core_instance_id, config_revision)
                }
            }
        };

        let (done_rx, core_instance_id, config_revision) = wait_target;
        await_stop_outcome(rt, done_rx, timeout, core_instance_id, config_revision)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fail_starting_with_shutdown<T, F, Fut>(
        &self,
        starting_generation: u64,
        failed_runtime: T,
        rt: &tokio::runtime::Runtime,
        timeout: Duration,
        core_instance_id: Option<String>,
        config_revision: Option<String>,
        shutdown_fn: F,
    ) -> StopReceipt
    where
        T: Send + 'static,
        F: FnOnce(T) -> Fut + Send + 'static,
        Fut: Future<Output = StopOutcome> + Send + 'static,
    {
        let stop_gen = self.next_generation.fetch_add(1, Ordering::AcqRel);
        let (done_tx, done_rx) = tokio::sync::watch::channel::<Option<StopOutcome>>(None);
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if matches!(
                &*guard,
                RuntimeSlotState::Starting { generation, .. } if *generation == starting_generation
            ) {
                *guard = RuntimeSlotState::Stopping(StoppingHandle {
                    generation: stop_gen,
                    core_instance_id: core_instance_id.clone(),
                    config_revision: config_revision.clone(),
                    reason: STOP_TIMEOUT_IN_PROGRESS.to_owned(),
                    done_rx: done_rx.clone(),
                });
            }
        }
        let slot = Arc::clone(&self.state);
        rt.spawn(async move {
            let outcome = shutdown_fn(failed_runtime).await;
            finalize_stopping_slot(&slot, stop_gen, &outcome);
            let _ = done_tx.send(Some(outcome));
        });
        await_stop_outcome(rt, done_rx, timeout, core_instance_id, config_revision)
    }

    /// Spawn a startup operation on `rt` so external timeout NEVER drops the
    /// future owning `T` (e.g. `RuntimeOwner`) and NEVER reverts the slot back
    /// to `Idle` prematurely.
    ///
    /// If waiting exceeds `timeout`, the slot transitions atomically from
    /// `Starting(starting_generation)` to `Stopping` with a `done` watch
    /// channel and sets the cancellation flag; when the spawned start task
    /// eventually resolves `Ok(started)`, it immediately runs `shutdown_fn`
    /// and transitions to `Idle` only after teardown actually completes.
    pub fn start_with_timeout<T, E, StartFut, ShutdownFn, ShutdownFut>(
        &self,
        starting_generation: u64,
        rt: &tokio::runtime::Runtime,
        timeout: Duration,
        start_fut: StartFut,
        shutdown_fn: ShutdownFn,
    ) -> Result<T, StartWithTimeoutError<E>>
    where
        T: Send + 'static,
        E: Send + 'static,
        StartFut: Future<Output = Result<T, E>> + Send + 'static,
        ShutdownFn: Fn(T) -> ShutdownFut + Send + Sync + 'static,
        ShutdownFut: Future<Output = StopOutcome> + Send + 'static,
    {
        let stop_gen = self.next_generation.fetch_add(1, Ordering::AcqRel);
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (result_tx, mut result_rx) = tokio::sync::oneshot::channel::<Result<T, E>>();
        let (done_tx, done_rx) = tokio::sync::watch::channel::<Option<StopOutcome>>(None);
        let done_tx = Arc::new(done_tx);
        let shutdown_fn = Arc::new(shutdown_fn);

        let task_slot = Arc::clone(&self.state);
        let task_cancel = Arc::clone(&cancel_flag);
        let task_done_tx = Arc::clone(&done_tx);
        let task_shutdown_fn = Arc::clone(&shutdown_fn);
        rt.spawn(async move {
            let start_result = start_fut.await;
            let cleanup_target = {
                let mut guard = task_slot
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let timed_out = task_cancel.load(Ordering::Acquire)
                    || matches!(
                        &*guard,
                        RuntimeSlotState::Stopping(s) if s.generation == stop_gen
                    );
                if timed_out {
                    Some(start_result)
                } else {
                    match result_tx.send(start_result) {
                        Ok(()) => None,
                        Err(unsent) => {
                            if matches!(
                                &*guard,
                                RuntimeSlotState::Starting { generation, .. }
                                    if *generation == starting_generation
                            ) {
                                *guard = RuntimeSlotState::Stopping(StoppingHandle {
                                    generation: stop_gen,
                                    core_instance_id: None,
                                    config_revision: None,
                                    reason: START_TIMEOUT_IN_PROGRESS.to_owned(),
                                    done_rx: task_done_tx.subscribe(),
                                });
                            }
                            Some(unsent)
                        }
                    }
                }
            };

            if let Some(abandoned_result) = cleanup_target {
                let outcome = match abandoned_result {
                    Ok(started) => (task_shutdown_fn)(started).await,
                    Err(_) => StopOutcome {
                        ok: true,
                        stopped: true,
                        core_instance_id: None,
                        config_revision: None,
                        error: None,
                    },
                };
                finalize_stopping_slot(&task_slot, stop_gen, &outcome);
                let _ = task_done_tx.send(Some(outcome));
            }
        });

        match rt.block_on(async { tokio::time::timeout(timeout, &mut result_rx).await }) {
            Ok(Ok(Ok(started))) => Ok(started),
            Ok(Ok(Err(error))) => {
                self.abort_start(starting_generation);
                Err(StartWithTimeoutError::Failed(error))
            }
            Ok(Err(_)) => {
                self.abort_start(starting_generation);
                Err(StartWithTimeoutError::Panicked)
            }
            Err(_) => {
                let late_started = {
                    let mut guard = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    cancel_flag.store(true, Ordering::Release);
                    match result_rx.try_recv() {
                        Ok(Ok(started)) => {
                            if matches!(
                                &*guard,
                                RuntimeSlotState::Starting { generation, .. }
                                    if *generation == starting_generation
                            ) {
                                *guard = RuntimeSlotState::Stopping(StoppingHandle {
                                    generation: stop_gen,
                                    core_instance_id: None,
                                    config_revision: None,
                                    reason: START_TIMEOUT_IN_PROGRESS.to_owned(),
                                    done_rx: done_rx.clone(),
                                });
                            }
                            Some(started)
                        }
                        Ok(Err(error)) => {
                            if matches!(
                                &*guard,
                                RuntimeSlotState::Starting { generation, .. }
                                    if *generation == starting_generation
                            ) {
                                *guard = RuntimeSlotState::Idle;
                            }
                            let _ = done_tx.send(Some(StopOutcome {
                                ok: true,
                                stopped: true,
                                core_instance_id: None,
                                config_revision: None,
                                error: None,
                            }));
                            return Err(StartWithTimeoutError::Failed(error));
                        }
                        Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                            if matches!(
                                &*guard,
                                RuntimeSlotState::Starting { generation, .. }
                                    if *generation == starting_generation
                            ) {
                                *guard = RuntimeSlotState::Idle;
                            }
                            let _ = done_tx.send(Some(StopOutcome {
                                ok: false,
                                stopped: true,
                                core_instance_id: None,
                                config_revision: None,
                                error: Some("start_task_panicked".to_owned()),
                            }));
                            return Err(StartWithTimeoutError::Panicked);
                        }
                        Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                            if matches!(
                                &*guard,
                                RuntimeSlotState::Starting { generation, .. }
                                    if *generation == starting_generation
                            ) {
                                *guard = RuntimeSlotState::Stopping(StoppingHandle {
                                    generation: stop_gen,
                                    core_instance_id: None,
                                    config_revision: None,
                                    reason: START_TIMEOUT_IN_PROGRESS.to_owned(),
                                    done_rx: done_rx.clone(),
                                });
                            }
                            None
                        }
                    }
                };
                if let Some(started) = late_started {
                    let cleanup_slot = Arc::clone(&self.state);
                    let cleanup_done_tx = Arc::clone(&done_tx);
                    let cleanup_shutdown_fn = Arc::clone(&shutdown_fn);
                    rt.spawn(async move {
                        let outcome = (cleanup_shutdown_fn)(started).await;
                        finalize_stopping_slot(&cleanup_slot, stop_gen, &outcome);
                        let _ = cleanup_done_tx.send(Some(outcome));
                    });
                }
                Err(StartWithTimeoutError::TimedOut)
            }
        }
    }
}

fn finalize_stopping_slot<R>(
    slot: &Arc<Mutex<RuntimeSlotState<R>>>,
    stop_gen: u64,
    outcome: &StopOutcome,
) {
    let mut guard = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let is_matching = matches!(
        &*guard,
        RuntimeSlotState::Stopping(s) if s.generation == stop_gen
    );
    if !is_matching {
        return;
    }
    if outcome.stopped {
        *guard = RuntimeSlotState::Idle;
    } else {
        let (fallback_id, fallback_rev) = match &*guard {
            RuntimeSlotState::Stopping(s) => {
                (s.core_instance_id.clone(), s.config_revision.clone())
            }
            _ => (None, None),
        };
        let error = sanitize_last_error(outcome.error.as_deref())
            .unwrap_or_else(|| PREVIOUS_RUNTIME_STOP_UNCONFIRMED.to_owned());
        *guard = RuntimeSlotState::Fenced {
            generation: stop_gen,
            core_instance_id: outcome.core_instance_id.clone().or(fallback_id),
            config_revision: outcome.config_revision.clone().or(fallback_rev),
            error,
        };
    }
}

fn await_stop_outcome(
    rt: &tokio::runtime::Runtime,
    mut done_rx: tokio::sync::watch::Receiver<Option<StopOutcome>>,
    timeout: Duration,
    core_instance_id: Option<String>,
    config_revision: Option<String>,
) -> StopReceipt {
    if let Some(outcome) = done_rx.borrow().clone() {
        return StopReceipt {
            ok: outcome.ok,
            stopped: outcome.stopped,
            was_running: true,
            core_instance_id: outcome.core_instance_id.or(core_instance_id),
            config_revision: outcome.config_revision.or(config_revision),
            error: outcome.error,
        };
    }
    let waited = rt.block_on(async {
        tokio::time::timeout(timeout, async {
            loop {
                if let Some(outcome) = done_rx.borrow().clone() {
                    return Ok(outcome);
                }
                if done_rx.changed().await.is_err() {
                    return Err(());
                }
            }
        })
        .await
    });
    match waited {
        Ok(Ok(outcome)) => StopReceipt {
            ok: outcome.ok,
            stopped: outcome.stopped,
            was_running: true,
            core_instance_id: outcome.core_instance_id.or(core_instance_id),
            config_revision: outcome.config_revision.or(config_revision),
            error: outcome.error,
        },
        Ok(Err(())) => StopReceipt {
            ok: false,
            stopped: false,
            was_running: true,
            core_instance_id,
            config_revision,
            error: Some("stop_task_terminated_unexpectedly".to_owned()),
        },
        Err(_) => StopReceipt {
            ok: false,
            stopped: false,
            was_running: true,
            core_instance_id,
            config_revision,
            error: Some(STOP_TIMEOUT_IN_PROGRESS.to_owned()),
        },
    }
}

#[path = "managed_http.rs"]
mod managed_http;
pub use managed_http::detect_managed_http_proxy_port;

/// Validate external TUN parameters passed from Android `VpnService`.
pub fn validate_tun_params(
    tun_mtu: i32,
    tun_ipv4: &str,
    tun_ipv6: Option<&str>,
) -> Result<(u16, String, Option<String>), String> {
    if !(i32::from(MIN_TUN_MTU)..=i32::from(MAX_TUN_MTU)).contains(&tun_mtu) {
        return Err(format!(
            "tunMtu {tun_mtu} out of range ({MIN_TUN_MTU}..={MAX_TUN_MTU})"
        ));
    }
    let ipv4 = tun_ipv4.trim();
    validate_cidr(ipv4, false)?;
    let ipv6 = match tun_ipv6.map(str::trim).filter(|s| !s.is_empty()) {
        Some(value) => {
            validate_cidr(value, true)?;
            Some(value.to_owned())
        }
        None => None,
    };
    Ok((tun_mtu as u16, ipv4.to_owned(), ipv6))
}

fn validate_cidr(cidr: &str, expect_v6: bool) -> Result<(), String> {
    let (addr_str, prefix_str) = cidr
        .split_once('/')
        .ok_or_else(|| format!("TUN address `{cidr}` must use CIDR notation"))?;
    let addr: IpAddr = addr_str
        .parse()
        .map_err(|_| format!("invalid TUN IP address `{addr_str}`"))?;
    if addr.is_ipv6() != expect_v6 {
        return Err(format!("TUN address `{cidr}` has unexpected IP family"));
    }
    let prefix: u8 = prefix_str
        .parse()
        .map_err(|_| format!("invalid TUN prefix `{prefix_str}`"))?;
    let max_prefix = if expect_v6 { 128 } else { 32 };
    if prefix == 0 || prefix > max_prefix {
        return Err(format!("TUN prefix /{prefix} out of range"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_receipt_failure_stage_is_closed_set_and_never_leaks_raw_text() {
        let sentinel = "node-private.example/secret-token";
        // Positive control: a recorded allowlisted stage is carried with its ms.
        let mut evidence = RuntimeEvidenceSnapshot {
            phase: Phase::Failed,
            identity: None,
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 0,
            last_error: Some(sentinel.to_owned()),
            failure_stage: Some("wait_ready_timeout"),
            failure_stage_ms: Some(12849),
        };
        let receipt = StartReceipt::err("runtime_start_failed").with_owner_stage(&evidence);
        assert_eq!(receipt.failure_stage.as_deref(), Some("wait_ready_timeout"));
        assert_eq!(receipt.failure_stage_ms, Some(12849));
        let serialized = serde_json::to_string(&receipt).unwrap();
        assert!(!serialized.contains(sentinel));
        assert!(!serialized.contains("node-private"));

        // Negative control: an arbitrary raw stage token is discarded.
        evidence.failure_stage = Some(sentinel);
        evidence.failure_stage_ms = Some(999);
        let receipt = StartReceipt::err("runtime_start_failed").with_owner_stage(&evidence);
        assert_eq!(receipt.failure_stage, None);
        assert_eq!(receipt.failure_stage_ms, None);
        let serialized = serde_json::to_string(&receipt).unwrap();
        assert!(!serialized.contains(sentinel));

        // Fixed stage helpers also refuse non-allowlisted tokens.
        let receipt = StartReceipt::err("runtime_start_failed")
            .with_fixed_stage(sentinel, Some(1))
            .with_fixed_stage_if_missing(sentinel, Some(2));
        assert_eq!(receipt.failure_stage, None);
    }

    #[test]
    fn android_diagnostic_bridge_contract() {
        let mut input = serde_json::json!({
            "outbounds":[{"tag":"node-a","protocol":{"type":"direct"}}],
            "route":{"final":{"type":"route","outbound":"node-a"}}
        });
        for (runtime, expected) in [
            (serde_json::json!({}), 8),
            (serde_json::json!({"diagnostic_max_operations":null}), 8),
            (serde_json::json!({"diagnostic_max_operations":1}), 1),
            (serde_json::json!({"diagnostic_max_operations":3}), 3),
            (serde_json::json!({"diagnostic_max_operations":8}), 8),
        ] {
            input["runtime"] = runtime;
            let valid = input.to_string();
            let main = prepare_android_config(&valid).unwrap();
            let probe = prepare_android_probe_runtime_config(&valid).unwrap();
            for config in [main.runtime_config, probe] {
                assert_eq!(config.runtime.effective_diagnostic_max_operations(), expected);
            }
            prepare_android_fetch_config(&valid).unwrap().assert_diagnostic_limit(expected);
        }
        for runtime in [
            serde_json::json!({"diagnostic_max_operations":0}),
            serde_json::json!({"diagnostic_max_operations":-1}),
            serde_json::json!({"diagnostic_max_operations":9}),
            serde_json::json!({"diagnostic_max_operations":24}),
            serde_json::json!({"diagnostic_max_operations":1.5}),
            serde_json::json!({"diagnostic_max_operations":"1"}),
            serde_json::json!({"diagnostic_max_operations":true}),
            serde_json::json!({"latency_test_timeout_ms":5000}),
        ] {
            input["runtime"] = runtime;
            let invalid = input.to_string();
            assert!(prepare_android_config(&invalid).is_err());
            assert!(prepare_android_probe_runtime_config(&invalid).is_err());
            assert!(prepare_android_fetch_config(&invalid).is_err());
        }

        // scripts/test-android-diagnostic-contract.sh supplies the actual host output.
        if let Some(path) = std::env::var_os("ZNET_TEST_ANDROID_REQUESTS") {
            let cases: Vec<(String, Option<bool>, String, String)> =
                serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
            let limits = [8, 8, 1, 2, 3, 4, 5, 6, 7, 8];
            assert_eq!(cases.len(), limits.len());
            for ((main, hijack, probe, fetch), expected) in cases.into_iter().zip(limits) {
                let online = prepare_android_config_with_dns_hijack(&main, hijack).unwrap();
                let offline = prepare_android_probe_runtime_config(&probe).unwrap();
                for config in [online.runtime_config, offline] {
                    assert_eq!(config.runtime.diagnostic_max_operations, Some(expected));
                }
                prepare_android_fetch_config(&fetch).unwrap().assert_diagnostic_limit(expected);
            }
            println!("verified {} generated Android requests", limits.len() * 3);
        }
    }

    #[test]
    fn invalid_hosts_reports_only_the_top_level_field() {
        let error = zero_config::ConfigError::InvalidHosts("fixture.invalid".into());
        assert_eq!(sanitize_config_error(&error), "config_invalid_field:field=hosts");
    }

    #[test]
    fn expected_stop_rejects_stale_or_fenced_owners_without_shutdown() {
        use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let slot = RuntimeSlot::new();
        let generation = match slot.begin_start("fixture".into()).unwrap() {
            BeginStartOutcome::Ready(generation) => generation,
            _ => panic!("expected idle slot"),
        };
        slot.commit_started(generation, "current").unwrap();
        let shutdowns = Arc::new(AtomicUsize::new(0));
        for expected in [("old", "7"), ("current", "6")] {
            let calls = shutdowns.clone();
            let receipt = slot.stop_with_timeout_expected(&rt, Duration::from_secs(1), Some(expected),
                |id| (Some((*id).into()), Some("7".into())),
                move |_| async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    unreachable!("stale request cannot shut down the owner")
                });
            assert!(!receipt.ok);
            assert_eq!(receipt.error.as_deref(), Some("stale_identity"));
            assert_eq!(shutdowns.load(Ordering::SeqCst), 0);
        }
        let calls = shutdowns.clone();
        let receipt = slot.stop_with_timeout_expected(&rt, Duration::from_secs(1), Some(("current", "7")),
            |id| (Some((*id).into()), Some("7".into())), move |_| async move {
                calls.fetch_add(1, Ordering::SeqCst);
                StopOutcome { ok:true, stopped:true, core_instance_id:Some("current".into()), config_revision:Some("7".into()), error:None }
            });
        assert!(receipt.ok && receipt.stopped);
        assert_eq!(shutdowns.load(Ordering::SeqCst), 1);
        *slot.state.lock().unwrap() = RuntimeSlotState::Fenced {
            generation: 9, core_instance_id:Some("current".into()), config_revision:Some("7".into()), error:"failed".into(),
        };
        let receipt = slot.stop_with_timeout_expected(&rt, Duration::from_secs(1), Some(("current", "7")),
            |_| unreachable!("fenced owner cannot be admitted"), |_| async { unreachable!() });
        assert!(!receipt.ok && !receipt.stopped);
        assert_eq!(shutdowns.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn core_version_is_authentic_non_empty_semver() {
        let version = core_version();
        assert!(!version.is_empty());
        assert!(!version.contains("placeholder"));
        assert!(!version.contains("unknown"));
        assert!(version.chars().next().unwrap().is_ascii_digit());
    }

    #[test]
    fn prepare_android_config_strips_desktop_tun_and_detects_mixed_port() {
        let raw = serde_json::json!({
            "inbounds": [
                {
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 7890 },
                    "protocol": { "type": "mixed" }
                }
            ],
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } },
            "runtime": {
                "tun": {
                    "name": "znet-desktop",
                    "addr": "10.66.0.1/24",
                    "tag": "tun-in",
                    "auto_route": true,
                    "dns_hijack": true
                },
                "dns": {
                    "servers": {
                        "local": { "type": "udp", "host": "1.1.1.1", "port": 53 }
                    },
                    "default_server": "local"
                }
            }
        });
        let prepared = prepare_android_config(&raw.to_string()).unwrap();
        assert!(prepared.runtime_config.runtime.tun.is_none());
        assert_eq!(prepared.managed_http_proxy_port, Some(7890));
        assert!(prepared.dns_hijack);
    }

    #[test]
    fn validate_tun_params_rejects_invalid_mtu_and_cidrs() {
        assert_eq!(
            validate_tun_params(1500, "172.19.0.1/30", None).unwrap(),
            (1500, "172.19.0.1/30".into(), None)
        );
        assert_eq!(
            validate_tun_params(1400, "172.19.0.1/30", Some("fdfe:dcba:9876::1/126")).unwrap(),
            (
                1400,
                "172.19.0.1/30".into(),
                Some("fdfe:dcba:9876::1/126".into())
            )
        );
        assert!(validate_tun_params(500, "172.19.0.1/30", None).is_err());
        assert!(validate_tun_params(9001, "172.19.0.1/30", None).is_err());
        assert!(validate_tun_params(1500, "172.19.0.1", None).is_err());
        assert!(validate_tun_params(1500, "fdfe::1/126", None).is_err());
        assert!(validate_tun_params(1500, "172.19.0.1/30", Some("10.0.0.1/24")).is_err());
    }

    #[test]
    fn prepared_http_port_requires_ipv4_coverage_even_when_ports_match() {
        for (socks, http, expected) in
            [("127.0.0.1", "::1", None), ("::1", "127.0.0.1", Some(8080))]
        {
            let raw = serde_json::json!({
                "inbounds": [
                    {"tag":"socks", "protocol":{"type":"socks5"}, "listen":{"address":socks,"port":8080}},
                    {"tag":"web", "protocol":{"type":"http"}, "listen":{"address":http,"port":8080}}
                ],
                "outbounds": [{"tag":"direct", "protocol":{"type":"direct"}}],
                "route": {"final":{"type":"direct"}}
            });
            let prepared = prepare_android_config(&raw.to_string()).unwrap();
            assert_eq!(prepared.managed_http_proxy_port, expected);
        }
    }

    #[test]
    fn detect_managed_http_proxy_port_ignores_non_local_and_prefers_mixed() {
        let cfg = serde_json::json!({
            "inbounds": [
                {
                    "tag": "lan-only",
                    "listen": { "address": "192.168.1.5", "port": 8080 },
                    "protocol": { "type": "http" }
                },
                {
                    "tag": "http-in",
                    "listen": { "address": "127.0.0.1", "port": 7891 },
                    "protocol": { "type": "http" }
                },
                {
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 7890 },
                    "protocol": { "type": "mixed" }
                }
            ]
        });
        assert_eq!(detect_managed_http_proxy_port(&cfg), Some(7890));
    }

    #[test]
    fn prepare_android_config_with_dns_hijack_honors_explicit_false_over_non_empty_dns_servers() {
        let raw = serde_json::json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } },
            "runtime": {
                "dns": {
                    "servers": {
                        "local": { "type": "udp", "host": "1.1.1.1", "port": 53 }
                    },
                    "default_server": "local"
                }
            }
        });
        let explicit_false =
            prepare_android_config_with_dns_hijack(&raw.to_string(), Some(false)).unwrap();
        assert!(!explicit_false.dns_hijack);

        let explicit_true =
            prepare_android_config_with_dns_hijack(&raw.to_string(), Some(true)).unwrap();
        assert!(explicit_true.dns_hijack);

        let default_with_servers =
            prepare_android_config_with_dns_hijack(&raw.to_string(), None).unwrap();
        assert!(default_with_servers.dns_hijack);

        let no_dns = serde_json::json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } }
        });
        let true_without_servers =
            prepare_android_config_with_dns_hijack(&no_dns.to_string(), Some(true)).unwrap();
        assert!(!true_without_servers.dns_hijack);
    }

    #[test]
    fn runtime_slot_stop_timeout_stays_stopping_blocks_start_and_recovers_after_real_completion() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let slot: RuntimeSlot<&'static str> = RuntimeSlot::new();

        // Start -> Running
        let gen = match slot.begin_start("profile-a".into()).unwrap() {
            BeginStartOutcome::Ready(g) => g,
            other => panic!("expected Ready, got {other:?}"),
        };
        slot.commit_started(gen, "inst-1").unwrap();

        // Trigger a stop whose underlying shutdown blocks until released.
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let first_stop = slot.stop_with_timeout(
            &rt,
            Duration::from_millis(50),
            |id| (Some((*id).to_owned()), Some("7".to_owned())),
            move |id| async move {
                let _ = release_rx.await;
                StopOutcome {
                    ok: true,
                    stopped: true,
                    core_instance_id: Some(id.to_owned()),
                    config_revision: Some("7".to_owned()),
                    error: None,
                }
            },
        );
        assert!(!first_stop.ok);
        assert!(!first_stop.stopped);
        assert!(first_stop.was_running);
        assert_eq!(first_stop.error.as_deref(), Some(STOP_TIMEOUT_IN_PROGRESS));

        // Slot MUST still be Stopping: a new start is rejected fail-closed.
        let start_err = slot.begin_start("profile-b".into()).unwrap_err();
        assert_eq!(start_err, "previous_runtime_stop_in_progress");

        // Second stop while still hanging MUST still return stopped=false (never falsely idle).
        let second_stop = slot.stop_with_timeout(
            &rt,
            Duration::from_millis(40),
            |_| unreachable!("already Stopping"),
            |_| async move { unreachable!("already Stopping") },
        );
        assert!(!second_stop.ok);
        assert!(!second_stop.stopped);
        assert!(second_stop.was_running);
        assert_eq!(second_stop.error.as_deref(), Some(STOP_TIMEOUT_IN_PROGRESS));

        // Release real shutdown: third stop observes confirmed completion and Idle slot.
        let _ = release_tx.send(());
        let final_stop = slot.stop_with_timeout(
            &rt,
            Duration::from_secs(2),
            |_| unreachable!("already Stopping"),
            |_| async move { unreachable!("already Stopping") },
        );
        assert!(final_stop.ok);
        assert!(final_stop.stopped);
        assert_eq!(final_stop.core_instance_id.as_deref(), Some("inst-1"));

        // Now Idle: fresh start succeeds.
        assert!(matches!(
            slot.begin_start("profile-b".into()).unwrap(),
            BeginStartOutcome::Ready(_)
        ));
    }

    #[test]
    fn runtime_slot_start_timeout_stays_stopping_runs_late_shutdown_and_blocks_replacement() {
        use std::sync::atomic::AtomicBool;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let slot: RuntimeSlot<&'static str> = RuntimeSlot::new();

        let start_gen = match slot.begin_start("profile-slow".into()).unwrap() {
            BeginStartOutcome::Ready(g) => g,
            other => panic!("expected Ready, got {other:?}"),
        };

        let (start_release_tx, start_release_rx) = tokio::sync::oneshot::channel::<()>();
        let (shutdown_entered_tx, shutdown_entered_rx) = tokio::sync::oneshot::channel::<()>();
        let (shutdown_release_tx, shutdown_release_rx) = tokio::sync::oneshot::channel::<()>();
        let shutdown_entered_tx = Arc::new(Mutex::new(Some(shutdown_entered_tx)));
        let shutdown_release_rx = Arc::new(tokio::sync::Mutex::new(Some(shutdown_release_rx)));
        let shutdown_ran = Arc::new(AtomicBool::new(false));
        let shutdown_ran_clone = Arc::clone(&shutdown_ran);

        let start_res: Result<&'static str, StartWithTimeoutError<&'static str>> = slot
            .start_with_timeout(
                start_gen,
                &rt,
                Duration::from_millis(50),
                async move {
                    let _ = start_release_rx.await;
                    Ok("late-owner-1")
                },
                move |owner_id| {
                    let entered = Arc::clone(&shutdown_entered_tx);
                    let release = Arc::clone(&shutdown_release_rx);
                    let ran = Arc::clone(&shutdown_ran_clone);
                    async move {
                        ran.store(true, Ordering::SeqCst);
                        if let Some(tx) = entered.lock().unwrap().take() {
                            let _ = tx.send(());
                        }
                        if let Some(rx) = release.lock().await.take() {
                            let _ = rx.await;
                        }
                        StopOutcome {
                            ok: true,
                            stopped: true,
                            core_instance_id: Some(owner_id.to_owned()),
                            config_revision: Some("1".to_owned()),
                            error: None,
                        }
                    }
                },
            );
        assert_eq!(start_res, Err(StartWithTimeoutError::TimedOut));

        // Slot MUST be Stopping (NEVER Idle): reject concurrent start and do not falsely report stopped.
        assert_eq!(
            slot.begin_start("profile-concurrent".into()).unwrap_err(),
            "previous_runtime_stop_in_progress"
        );
        let stop_during_hang = slot.stop_with_timeout(
            &rt,
            Duration::from_millis(40),
            |_| unreachable!("slot is Stopping"),
            |_| async move { unreachable!("slot is Stopping") },
        );
        assert!(!stop_during_hang.ok);
        assert!(!stop_during_hang.stopped);
        assert!(stop_during_hang.was_running);

        // Unblock start_fut: background task MUST NOT drop owner; it must enter shutdown_fn.
        let _ = start_release_tx.send(());
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), shutdown_entered_rx)
                .await
                .expect("timed out waiting for late owner shutdown")
                .expect("shutdown_entered channel dropped");
        });
        assert!(shutdown_ran.load(Ordering::SeqCst));

        // While shutdown_fn is still running, slot MUST still be Stopping.
        assert_eq!(
            slot.begin_start("profile-still-stopping".into())
                .unwrap_err(),
            "previous_runtime_stop_in_progress"
        );
        let stop_during_teardown = slot.stop_with_timeout(
            &rt,
            Duration::from_millis(40),
            |_| unreachable!("slot is Stopping"),
            |_| async move { unreachable!("slot is Stopping") },
        );
        assert!(!stop_during_teardown.ok);
        assert!(!stop_during_teardown.stopped);

        // Release shutdown_fn: stop now confirms completion and transitions slot to Idle.
        let _ = shutdown_release_tx.send(());
        let confirmed_stop = slot.stop_with_timeout(
            &rt,
            Duration::from_secs(2),
            |_| unreachable!("slot is Stopping"),
            |_| async move { unreachable!("slot is Stopping") },
        );
        assert!(confirmed_stop.ok);
        assert!(confirmed_stop.stopped);
        assert_eq!(
            confirmed_stop.core_instance_id.as_deref(),
            Some("late-owner-1")
        );

        // Now Idle: fresh start is admitted.
        assert!(matches!(
            slot.begin_start("profile-fresh".into()).unwrap(),
            BeginStartOutcome::Ready(_)
        ));
    }

    #[test]
    fn prepare_android_config_sanitizes_errors_without_leaking_credentials() {
        let secret = "super-secret-token-xyz-987654";
        let malformed_json = format!(r#"{{"password":"{secret}", broken"#);
        let err1 = prepare_android_config(&malformed_json).unwrap_err();
        assert!(
            !err1.contains(secret),
            "error must not leak raw input: {err1}"
        );
        assert!(err1.starts_with("config_json_parse_error:"));

        let invalid_outbound = serde_json::json!({
            "outbounds": [
                {
                    "tag": secret,
                    "protocol": { "type": "unknown_proto", "password": secret }
                }
            ],
            "route": { "rules": [], "final": { "type": "route", "outbound": secret } }
        });
        let err2 = prepare_android_config(&invalid_outbound.to_string()).unwrap_err();
        assert!(
            !err2.contains(secret),
            "error must not leak credentials: {err2}"
        );
        assert!(err2.starts_with("config_"));
    }

    #[test]
    fn runtime_slot_start_timeout_delayed_err_keeps_stopping_until_cleanup_finishes() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let slot: RuntimeSlot<&'static str> = RuntimeSlot::new();

        let start_gen = match slot.begin_start("profile-fail-slow".into()).unwrap() {
            BeginStartOutcome::Ready(g) => g,
            other => panic!("expected Ready, got {other:?}"),
        };

        let (cleanup_done_tx, cleanup_done_rx) = tokio::sync::oneshot::channel::<()>();
        let start_res: Result<&'static str, StartWithTimeoutError<&'static str>> = slot
            .start_with_timeout(
                start_gen,
                &rt,
                Duration::from_millis(50),
                async move {
                    // Simulate owner.rs delaying startup Err until running/TUN/protector
                    // cleanup and drop(executor) have fully finished.
                    let _ = cleanup_done_rx.await;
                    Err("runtime_tun_failed")
                },
                |_never_started| async move {
                    unreachable!("Err start must not invoke owner shutdown_fn")
                },
            );
        assert_eq!(start_res, Err(StartWithTimeoutError::TimedOut));

        // While cleanup is still blocked before start_fut yields Err:
        // 1. Slot MUST stay Stopping and reject new starts fail-closed.
        assert_eq!(
            slot.begin_start("profile-overlap".into()).unwrap_err(),
            "previous_runtime_stop_in_progress"
        );
        // 2. Concurrent stop MUST wait on Stopping barrier and NEVER report empty-slot false success.
        let stop_while_cleaning = slot.stop_with_timeout(
            &rt,
            Duration::from_millis(40),
            |_| unreachable!("slot is Stopping"),
            |_| async move { unreachable!("slot is Stopping") },
        );
        assert!(!stop_while_cleaning.ok);
        assert!(!stop_while_cleaning.stopped);
        assert!(stop_while_cleaning.was_running);
        assert_eq!(
            stop_while_cleaning.error.as_deref(),
            Some(STOP_TIMEOUT_IN_PROGRESS)
        );

        // Release blocked cleanup so start_fut finally delivers Err after disposal completes.
        let _ = cleanup_done_tx.send(());
        let confirmed_stop = slot.stop_with_timeout(
            &rt,
            Duration::from_secs(2),
            |_| unreachable!("slot is Stopping"),
            |_| async move { unreachable!("slot is Stopping") },
        );
        assert!(confirmed_stop.ok);
        assert!(confirmed_stop.stopped);

        // Only after cleanup finishes does the slot transition to Idle and admit a new start.
        assert!(matches!(
            slot.begin_start("profile-after-cleanup".into()).unwrap(),
            BeginStartOutcome::Ready(_)
        ));
    }

    #[test]
    fn snapshot_and_control_envelope_redact_raw_core_errors() {
        let leaked = "dial tcp secret-node.example.com:8443 failed for tag my-private-node";
        let evidence = RuntimeEvidenceSnapshot {
            phase: Phase::Failed,
            identity: None,
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 0,
            last_error: Some(leaked.to_owned()),
            failure_stage: None,
            failure_stage_ms: None,
        };
        let snap = SnapshotReceipt::from_evidence(None, None, &evidence);
        assert_eq!(snap.last_error.as_deref(), Some("runtime_error"));
        assert!(!snap.last_error.as_deref().unwrap().contains("secret-node"));

        assert_eq!(
            sanitize_last_error(Some("runtime_tun_failed")).as_deref(),
            Some("runtime_tun_failed")
        );
        assert_eq!(
            sanitize_last_error(Some("runtime_system_dns_disallowed")).as_deref(),
            Some("runtime_system_dns_disallowed")
        );

        let env = ControlEnvelope::from_runtime_error(Error::SystemDnsDisallowed);
        assert!(!env.ok);
        assert_eq!(
            env.error.as_ref().unwrap().code,
            "runtime_system_dns_disallowed"
        );
        assert_eq!(
            env.error.as_ref().unwrap().message,
            "runtime_system_dns_disallowed"
        );
    }

    #[test]
    fn p1_03_unconfirmed_shutdown_error_keeps_stopped_false_and_fences_slot_instead_of_idle() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let slot: RuntimeSlot<&'static str> = RuntimeSlot::new();

        // 1. owner_shutdown_to_stop_outcome MUST map Err -> ok=false, stopped=false
        let prev_id = Some(crate::Identity {
            core_instance_id: "inst-unconfirmed".to_owned(),
            config_revision: 9,
        });
        let unconfirmed_outcome = owner_shutdown_to_stop_outcome(
            Err(Error::CoreFailure),
            prev_id.clone(),
            Some("runtime_stop_failed"),
        );
        assert!(!unconfirmed_outcome.ok);
        assert!(
            !unconfirmed_outcome.stopped,
            "unconfirmed shutdown error must NEVER report stopped=true"
        );
        assert_eq!(
            unconfirmed_outcome.error.as_deref(),
            Some("runtime_stop_failed")
        );

        // 2. Confirmed shutdown Ok(Stopped) -> ok=true, stopped=true
        let confirmed_outcome = owner_shutdown_to_stop_outcome(
            Ok(crate::Status {
                phase: Phase::Stopped,
                identity: prev_id.clone(),
                issue: None,
            }),
            prev_id,
            None,
        );
        assert!(confirmed_outcome.ok);
        assert!(confirmed_outcome.stopped);
        assert_eq!(confirmed_outcome.error, None);

        // 3. When shutdown_fn returns stopped=false, RuntimeSlot MUST fence the slot
        //    and NEVER recycle to Idle.
        let gen = match slot.begin_start("profile-fence".into()).unwrap() {
            BeginStartOutcome::Ready(g) => g,
            other => panic!("expected Ready, got {other:?}"),
        };
        slot.commit_started(gen, "inst-unconfirmed").unwrap();

        let first_stop = slot.stop_with_timeout(
            &rt,
            Duration::from_secs(2),
            |id| (Some((*id).to_owned()), Some("9".to_owned())),
            |id| async move {
                owner_shutdown_to_stop_outcome(
                    Err(Error::CoreFailure),
                    Some(crate::Identity {
                        core_instance_id: id.to_owned(),
                        config_revision: 9,
                    }),
                    Some("runtime_stop_failed"),
                )
            },
        );
        assert!(!first_stop.ok);
        assert!(!first_stop.stopped);
        assert!(first_stop.was_running);
        assert_eq!(first_stop.error.as_deref(), Some("runtime_stop_failed"));

        // Slot MUST be Fenced: new start is rejected fail-closed!
        assert_eq!(
            slot.begin_start("profile-overlap".into()).unwrap_err(),
            PREVIOUS_RUNTIME_STOP_UNCONFIRMED
        );

        // Subsequent stop on Fenced slot MUST still report ok=false, stopped=false (never empty-slot ok=true!)
        let second_stop = slot.stop_with_timeout(
            &rt,
            Duration::from_secs(1),
            |_| unreachable!("slot is Fenced"),
            |_| async move { unreachable!("slot is Fenced") },
        );
        assert!(!second_stop.ok);
        assert!(!second_stop.stopped);
        assert!(second_stop.was_running);
        assert_eq!(second_stop.error.as_deref(), Some("runtime_stop_failed"));

        // Sanitizer allows PREVIOUS_RUNTIME_STOP_UNCONFIRMED without folding it.
        assert_eq!(
            sanitize_last_error(Some(PREVIOUS_RUNTIME_STOP_UNCONFIRMED)).as_deref(),
            Some(PREVIOUS_RUNTIME_STOP_UNCONFIRMED)
        );
    }
}
