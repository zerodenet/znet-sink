use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::core_config::CoreConfigSnapshot;
use crate::models::core_process::CoreProcessStatus;
use crate::services::system_proxy::SystemProxyStatus;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiCoreOverview {
    pub process: CoreProcessStatus,
    pub available: bool,
    pub health: Option<GuiCoreHealth>,
    /// Kernel config snapshot (listeners, outbounds, rules count, etc.)
    pub config: Option<serde_json::Value>,
    pub stats: GuiTrafficStats,
    pub policy_groups: Vec<GuiPolicyGroup>,
    pub capabilities: GuiZeroCapabilities,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionStatus {
    pub connected: bool,
    pub stage: String,
    pub core_available: bool,
    pub process: CoreProcessStatus,
    pub system_proxy: Option<SystemProxyStatus>,
    pub system_proxy_owned: bool,
    pub health: Option<GuiCoreHealth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_probe_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_probe_error_code: Option<String>,
    pub stats: GuiTrafficStats,
    pub active_proxy_config_id: Option<String>,
    pub local_proxy_host: String,
    pub local_proxy_port: u16,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GuiProxyMode {
    Global,
    Rule,
    Direct,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiSetProxyModeInput {
    pub mode: GuiProxyMode,
    pub global_outbound: Option<String>,
    pub expected_scope: Option<crate::client_core::ClientScope>,
    pub restart_core: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiProxyModeStatus {
    pub mode: Option<GuiProxyMode>,
    pub active_proxy_config_id: Option<String>,
    pub global_outbound: Option<String>,
    pub rule_count: usize,
    pub has_route: bool,
    pub exported: bool,
    pub core_running: bool,
    pub restarted_core: bool,
    pub system_proxy_enabled: bool,
    pub requires_reconnect: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiSelfTestSnapshot {
    pub ready: bool,
    /// Human-readable messages for blocking (Fail) checks.
    pub blocking_issues: Vec<String>,
    pub warning_count: usize,
    pub active_proxy_config_id: Option<String>,
    pub active_proxy_config_name: Option<String>,
    pub core_config: CoreConfigSnapshot,
    pub proxy_mode: GuiProxyModeStatus,
    pub connection: GuiConnectionStatus,
    pub checks: Vec<GuiSelfTestCheck>,
    pub suggested_flow: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiSelfTestCheck {
    pub key: String,
    pub status: GuiSelfTestCheckStatus,
    pub message: String,
    pub details: Option<Value>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GuiSelfTestCheckStatus {
    Pass,
    Warn,
    Fail,
}

fn is_zero_usize(value: &usize) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GuiConfigApplyHealth {
    pub succeeded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollback_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub recorded_at_unix_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiCoreHealth {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_alive: Option<bool>,
    pub healthy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe_source: Option<String>,
    pub engine_version: Option<String>,
    pub started_at_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_generation: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forwarding_ready: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub degraded_reasons: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub isolated_components: usize,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub isolated_inbounds: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending_cleanup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_config_apply: Option<GuiConfigApplyHealth>,
    pub outbound_devices: Vec<GuiOutboundDeviceHealth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_link: Option<GuiControlLinkHealth>,
}

impl GuiCoreHealth {
    /// Whether forwarding is ready to serve traffic.
    ///
    /// Prefers the explicit `forwarding_ready` contract field; on older kernels
    /// that omit `forwarding_ready`, falls back to `healthy` unless health
    /// itself is unconfirmed (`health_status == "unknown"`).
    pub fn effective_forwarding_ready(&self) -> Option<bool> {
        if let Some(ready) = self.forwarding_ready {
            return Some(ready);
        }
        if self.health_status.as_deref() == Some("unknown") {
            return None;
        }
        Some(self.healthy)
    }

    pub fn is_health_unknown(&self) -> bool {
        self.health_status.as_deref() == Some("unknown")
    }

    pub fn is_degraded(&self) -> bool {
        if self.is_health_unknown() {
            return false;
        }
        !self.healthy
            || self.forwarding_ready == Some(false)
            || !self.degraded_reasons.is_empty()
            || self.isolated_components > 0
            || self.isolated_inbounds > 0
            || self.pending_cleanup
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GuiControlLinkHealth {
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_subscription: Option<String>,
    pub consecutive_failures: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_backoff_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiOutboundDeviceHealth {
    pub tag: String,
    pub peer_index: u64,
    pub state: String,
    pub last_handshake_age_ms: Option<u64>,
    pub last_authenticated_packet_age_ms: Option<u64>,
    pub endpoint_resolution_failed: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiDeviceCapacity {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub accounting_basis: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiProcessLoad {
    pub rss_bytes: Option<u64>,
    pub cgroup_memory_bytes: Option<u64>,
    pub cgroup_memory_limit_bytes: Option<u64>,
    pub accounting_basis: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiDeviceInterfaceLoad {
    pub name: String,
    pub display_name: Option<String>,
    pub accounting_basis: String,
    pub rx_bytes_per_second: Option<f64>,
    pub tx_bytes_per_second: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiDeviceLoadSnapshot {
    pub core_instance_id: String,
    pub sampled_at_unix_ms: u64,
    pub window_ms: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub cpu_accounting_basis: String,
    pub memory: Option<GuiDeviceCapacity>,
    pub filesystem: Option<GuiDeviceCapacity>,
    pub network: Option<Vec<GuiDeviceInterfaceLoad>>,
    pub process: Option<GuiProcessLoad>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiDnsQueryFilter {
    pub qname: Option<String>,
    pub outcome: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiDnsQueryRecord {
    pub query_id: u64,
    pub occurred_at_unix_ms: u64,
    pub origin: String,
    pub qname: String,
    pub qtype: String,
    pub server_tag: Option<String>,
    pub outcome: String,
    pub rcode: Option<String>,
    pub answers: Vec<String>,
    pub ttl_secs: Option<u32>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiPassiveRelayHealthChangedEvent {
    pub policy_tag: String,
    pub member_tag: String,
    pub target: String,
    pub port: u16,
    pub state: String,
    pub quarantine_duration_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiTrafficStats {
    pub active_sessions: u64,
    pub total_started: u64,
    pub completed_sessions: u64,
    pub failed_sessions: u64,
    pub blocked_sessions: u64,
    pub direct_sessions: u64,
    pub chained_sessions: u64,
    pub bytes_up: u64,
    pub bytes_down: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiTrafficRates {
    pub upload_bps: u64,
    pub download_bps: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiTrafficSnapshot {
    pub totals: GuiTrafficStats,
    pub rates: GuiTrafficRates,
    pub sampled_at_unix_ms: u64,
    pub interval_ms: Option<u64>,
    pub source: String,
    pub stable: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiZeroCapabilities {
    pub available: bool,
    pub api_version: Option<String>,
    pub schema_version: Option<String>,
    /// Independently versioned stable contracts published by Zero V1.
    pub contracts: Option<GuiApiContractVersions>,
    /// Stable machine-readable core error code catalog.
    pub error_codes: Vec<String>,
    /// Cross-protocol limitations that apply to the current kernel build.
    pub global_limitations: Vec<String>,
    pub features: Vec<String>,
    pub permissions: Vec<String>,
    pub traffic_statistics: Option<Value>,
    pub adapters: Vec<GuiCapabilityEndpoint>,
    pub sinks: Vec<GuiCapabilityEndpoint>,
    /// Protocol capability matrix — inbound/outbound TCP/UDP support,
    /// MUX status, and limitation codes.
    pub protocols: Vec<GuiProtocolCapability>,
    /// Build-time compiled features (e.g. "tun", "shadowsocks").
    pub build_features: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiCapabilityEndpoint {
    pub kind: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiApiContractVersions {
    pub capabilities: GuiContractVersionRange,
    pub control_api: GuiContractVersionRange,
    pub config_schema: GuiContractVersionRange,
    pub error_codes: GuiContractVersionRange,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiContractVersionRange {
    pub current: u64,
    pub minimum_supported: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiCapabilityState {
    pub supported: bool,
    pub level: String,
    pub notes: Vec<String>,
}

/// Protocol capability entry from the kernel's capabilities response.
/// Reports whether a specific protocol is supported, partial, or experimental,
/// along with TCP/UDP inbound/outbound support and any limitations.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiProtocolCapability {
    /// Protocol name (e.g. "shadowsocks", "vmess", "trojan").
    pub name: String,
    /// "supported" | "partial" | "experimental"
    pub status: String,
    pub compiled: Option<bool>,
    pub feature: Option<String>,
    pub compatibility_baseline: Option<String>,
    pub transports: Vec<String>,
    pub inbound_tcp: bool,
    pub inbound_udp: bool,
    pub outbound_tcp: bool,
    pub outbound_udp: bool,
    pub mux: bool,
    pub inbound_tcp_state: GuiCapabilityState,
    pub inbound_udp_state: GuiCapabilityState,
    pub outbound_tcp_state: GuiCapabilityState,
    pub outbound_udp_state: GuiCapabilityState,
    pub mux_state: GuiCapabilityState,
    /// Opaque limitation codes from the kernel (e.g. "no_udp_relay").
    pub limitations: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiPolicyGroup {
    pub name: String,
    pub kind: String,
    pub selected: Option<String>,
    pub outbounds: Vec<GuiPolicyMember>,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiPolicyMember {
    pub tag: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub selected: bool,
    pub alive: Option<bool>,
    pub delay_ms: Option<u64>,
    pub last_checked_unix_ms: Option<u64>,
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_kind: Option<crate::client_core::ProbeFailureKind>,
}

/// Proxy node extracted from the active proxy config file (static data).
/// Available even when the core isn't running — used for the node list
/// and selector dropdown.  Runtime status (selected, latency, alive) is
/// layered on top from the core's Policies query when connected.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigProxyNode {
    pub tag: String,
    pub protocol: String,
    pub is_selector: bool,
    /// Server hostname / IP (from `protocol.server`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Remote port (from `protocol.port`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Configured local tunnel addresses, distinct from remote peer endpoints.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub local_addresses: Vec<String>,
    /// Whether the outbound supports UDP relay (from `protocol.udp`).
    /// Defaults to `Some(true)` for protocols that are UDP-capable by design
    /// (e.g. `hysteria*`, `tuic`, `wireguard`) when the field is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub udp: Option<bool>,
    /// Transport network type: `tcp`, `ws`, `grpc`, `h2`, etc.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    /// Whether TLS is enabled on the outbound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls: Option<bool>,
    /// Server Name Indication (from `protocol.sni`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sni: Option<String>,
    /// Cipher / encryption algorithm (from `protocol.cipher` / `security`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cipher: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionListOptions {
    pub limit: Option<u32>,
    pub inbound_tag: Option<String>,
    pub principal_key: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionList {
    pub items: Vec<GuiConnection>,
    pub total: Option<u64>,
    pub limit: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionNetworkInterface {
    pub name: String,
    pub index: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionEgressContext {
    pub generation: Option<u64>,
    pub address_family: Option<String>,
    pub tun_active: Option<bool>,
    pub configured_interface: Option<GuiConnectionNetworkInterface>,
    pub unavailable_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionRouteLookup {
    pub status: Option<String>,
    pub source_address: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionSocketBinding {
    pub mode: Option<String>,
    pub reason: Option<String>,
    pub interface_bound: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionAddressFamilyFallback {
    pub from: Option<String>,
    pub to: Option<String>,
    pub reason: Option<String>,
    pub trigger_egress_generation: Option<u64>,
    pub unavailable_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionAttempt {
    pub remote_address: String,
    pub local_address: Option<String>,
    pub stage: String,
    pub outcome: String,
    pub interface_bound: bool,
    pub error_kind: Option<String>,
    pub os_error: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionNetworkContext {
    pub local_address: Option<String>,
    pub remote_address: Option<String>,
    pub resolved_candidates: Vec<String>,
    pub connection_attempts: Vec<GuiConnectionAttempt>,
    pub address_family_policy: Option<String>,
    pub address_family_fallback: Option<GuiConnectionAddressFamilyFallback>,
    pub selected_interface: Option<GuiConnectionNetworkInterface>,
    pub egress: Option<GuiConnectionEgressContext>,
    pub route_lookup: Option<GuiConnectionRouteLookup>,
    pub socket_binding: Option<GuiConnectionSocketBinding>,
    pub connect_stage: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnection {
    pub flow_id: String,
    pub revision: Option<u64>,
    pub state: Option<String>,
    pub network: String,
    pub source: Option<String>,
    pub source_ip: Option<String>,
    pub source_port: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mac: Option<String>,
    pub process_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_uid: Option<u64>,
    pub process_name: Option<String>,
    pub process_path: Option<String>,
    pub destination: String,
    pub target_host: Option<String>,
    pub target_ip: Option<String>,
    pub target_port: Option<u64>,
    pub original_ip: Option<String>,
    pub host_source: Option<String>,
    pub fake_ip_reverse_status: Option<String>,
    pub sniffed_host: Option<String>,
    pub inbound_tag: Option<String>,
    pub inbound_protocol: Option<String>,
    pub outbound_tag: Option<String>,
    pub outbound_protocol: Option<String>,
    pub remote_destination: Option<String>,
    pub network_context: Option<GuiConnectionNetworkContext>,
    pub policy_tag: Option<String>,
    pub route_mode: Option<String>,
    pub route_action: Option<String>,
    pub matched_rule_index: Option<u64>,
    pub matched_rule: Option<String>,
    pub selection_chain: Vec<String>,
    pub relay_chain: Vec<String>,
    pub outcome: Option<String>,
    pub close_reason: Option<String>,
    pub failure_stage: Option<String>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub inbound_rx_bytes: Option<u64>,
    pub inbound_tx_bytes: Option<u64>,
    pub outbound_rx_bytes: Option<u64>,
    pub outbound_tx_bytes: Option<u64>,
    pub throughput_up_bps: Option<u64>,
    pub throughput_down_bps: Option<u64>,
    pub started_at_unix_ms: Option<u64>,
    pub last_activity_at_unix_ms: Option<u64>,
    pub ended_at_unix_ms: Option<u64>,
    pub updated_at_unix_ms: Option<u64>,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TraceRouteContext {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sni: Option<String>,
    #[serde(default, alias = "source_ip", skip_serializing_if = "Option::is_none")]
    pub source_ip: Option<String>,
    #[serde(
        default,
        alias = "source_port",
        skip_serializing_if = "Option::is_none"
    )]
    pub source_port: Option<u16>,
    #[serde(default, alias = "source_mac", skip_serializing_if = "Option::is_none")]
    pub source_mac: Option<String>,
    #[serde(
        default,
        alias = "app_protocol",
        skip_serializing_if = "Option::is_none"
    )]
    pub app_protocol: Option<String>,
    #[serde(
        default,
        alias = "process_name",
        skip_serializing_if = "Option::is_none"
    )]
    pub process_name: Option<String>,
    #[serde(
        default,
        alias = "process_path",
        skip_serializing_if = "Option::is_none"
    )]
    pub process_path: Option<String>,
    #[serde(
        default,
        alias = "process_uid",
        skip_serializing_if = "Option::is_none"
    )]
    pub process_uid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal: Option<String>,
    #[serde(
        default,
        alias = "resolved_ips",
        skip_serializing_if = "Option::is_none"
    )]
    pub resolved_ips: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiPolicySelectionResult {
    pub policy_tag: String,
    pub target_tag: String,
    pub selected: Option<String>,
    pub accepted: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiTargetProbeResult {
    pub target_tag: String,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub server: Option<String>,
    pub port: Option<u64>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConnectionCloseResult {
    pub flow_id: String,
    pub closed: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiFeatureStatus {
    pub key: String,
    pub supported: bool,
    pub enabled: bool,
    pub state: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiFakeIpClearInput {
    pub domain: Option<String>,
    pub ip: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiFakeIpClearResult {
    pub core_instance_id: Option<String>,
    pub config_revision: Option<u64>,
    pub enabled: bool,
    pub scope: String,
    pub domain: Option<String>,
    pub ip: Option<String>,
    pub removed_mappings: u64,
    pub removed_addresses: u64,
    pub live_mappings: u64,
    pub retired_addresses: u64,
}

/// A single impact item from `config.plan_apply` — one section of config
/// that will be affected by the proposed change.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConfigImpactItem {
    /// Top-level config section (e.g. "outbounds", "listeners", "rules", "tun").
    pub section: String,
    /// Specific tags/identifiers within the section that changed.
    pub tags: Vec<String>,
    /// Human-readable description of the change.
    pub detail: String,
}

/// Result of `config.plan_apply` — a dry-run impact analysis before
/// actually applying a config change to the running kernel.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConfigPlanApplyResult {
    /// Whether the proposed config is syntactically and semantically valid.
    pub valid: bool,
    /// Sections that can be hot-reloaded without restarting the kernel.
    pub hot_reload: Vec<GuiConfigImpactItem>,
    /// Sections that require a kernel restart to take effect.
    pub requires_restart: Vec<GuiConfigImpactItem>,
    /// Non-blocking warnings about side effects.
    pub warnings: Vec<String>,
    /// Validation errors (present when `valid` is false).
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiEventSubscription {
    pub generation: u64,
    pub event_name: &'static str,
    pub status_event_name: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiEventPayload {
    pub generation: u64,
    pub event: GuiEvent,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiEventStatus {
    pub generation: u64,
    pub status: &'static str,
    pub error: Option<crate::errors::AppError>,
    pub response: Option<Value>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiEvent {
    pub event_type: String,
    pub source_event_type: String,
    pub event_id: Option<String>,
    pub sequence: Option<u64>,
    pub sequence_exact: Option<String>,
    pub core_instance_id: Option<String>,
    pub occurred_at_unix_ms: Option<u64>,
    pub payload: GuiEventData,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", content = "data", rename_all = "camelCase")]
pub enum GuiEventData {
    CoreStatus(GuiCoreHealth),
    CoreWarning(GuiWarningEvent),
    ConfigChanged(GuiConfigChangedEvent),
    Connection(Box<GuiConnection>),
    Connections(Vec<GuiConnection>),
    ProbeInvalidated,
    PolicySelected(GuiPolicySelectedEvent),
    PolicyProbeCompleted(GuiPolicyProbeCompletedEvent),
    TrafficStats(GuiTrafficStats),
    TrafficObservation(Value),
    /// TUN virtual network interface lifecycle (v0.0.5+)
    TunStatus(GuiTunStatusEvent),
    /// Network stack status change — SystemStack / proxy stack (v0.0.5+)
    StackStatus(GuiStackStatusEvent),
    /// IPC client connection lifecycle (v0.0.11+)
    IpcStatus(GuiIpcStatusEvent),
    /// Zero v2 endpoint, DNS, passive relay, packet route & device load observations
    EndpointStateChanged(Value),
    EndpointStatsSampled(Value),
    DnsQueryCompleted(Value),
    PassiveRelayHealthChanged(Value),
    DeviceLoadSampled(Value),
    PacketRouteClosed(Value),
    Unknown(GuiUnknownEvent),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiWarningEvent {
    pub code: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiPolicySelectedEvent {
    pub policy_tag: String,
    pub policy_kind: Option<String>,
    pub selected: String,
    pub previous: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiConfigChangedEvent {
    pub changed_at_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiPolicyProbeCompletedEvent {
    pub operation_id: Option<String>,
    pub policy_tag: String,
    pub trigger: Option<String>,
    pub url: Option<String>,
    pub started_at_unix_ms: Option<u64>,
    pub completed_at_unix_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub selected: Option<String>,
    pub members: Vec<GuiPolicyMember>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiTunStatusEvent {
    /// "started" | "stopped" | "error"
    pub state: String,
    pub interface_name: Option<String>,
    pub address: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiStackStatusEvent {
    /// "started" | "stopped" | "degraded"
    pub state: String,
    /// "system" (SystemStack) | "proxy" | "mixed"
    pub mode: Option<String>,
    pub message: Option<String>,
}

/// IPC client connection lifecycle event (ipc.connected / ipc.disconnected).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiIpcStatusEvent {
    /// Number of active IPC connections after this event.
    pub active: u32,
    /// Named pipe path (Windows) or peer address (Unix).
    pub pipe: Option<String>,
    /// Error details on abnormal disconnection.
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiUnknownEvent {
    pub message: Option<String>,
    pub summary: Option<Value>,
}
