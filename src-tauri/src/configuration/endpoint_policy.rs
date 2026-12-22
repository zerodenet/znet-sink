//! Protocol-agnostic endpoint-owned routing, DNS split, and capture-exclusion
//! policy model, conflict detection, pure derivation, and read-only inspection.
//!
//! Single source of truth:
//! - Policy declarations live directly on their owning endpoint (`policy` + `dns`
//!   fields in `AppConfig.user_endpoints`).
//! - Runtime derivation strips all client-only fields before handing JSON to Zero
//!   and never mutates persisted subscription/profile payloads.
//! - Every page (Endpoints, Route Rules, DNS, Network/TUN, Diagnostics) consumes
//!   the exact same effective derivation via `inspect()`.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::ProxyConfig;
use crate::services::bypass::{
    self, coalesce_cidr_nets, parse_cidr_net, CidrNet, SystemProxyPlatform, MAX_TUN_EXCLUDE_CIDRS,
    MAX_WINDOWS_PROXY_OVERRIDE_LEN,
};

const MAX_CAPTURE_CIDRS_PER_ENDPOINT: usize = 64;
const MAX_DNS_DOMAINS_PER_ENDPOINT: usize = 64;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EndpointPolicy {
    #[serde(default)]
    pub capture_cidrs: Vec<String>,
    #[serde(default)]
    pub dns_domains: Vec<String>,
    /// How TUN-originated traffic captured by this endpoint is forwarded.
    /// `translate` (default) rewrites the TUN source address to the tunnel
    /// address; `preserve_source` emits explicit native `packet` forwarding
    /// for peers that authorize the original address and provide a return route.
    #[serde(default)]
    pub capture_mode: EndpointCaptureMode,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EndpointCaptureMode {
    #[default]
    Translate,
    PreserveSource,
}

impl EndpointCaptureMode {
    pub const fn route_mode(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::PreserveSource => "packet",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PolicyCapabilities {
    pub capture_cidrs: bool,
    pub dns_domains: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveEndpointCapture {
    pub tag: String,
    pub cidrs: Vec<String>,
    pub capture_mode: EndpointCaptureMode,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointPolicySummary {
    pub tag: String,
    pub protocol: String,
    pub configured_enabled: bool,
    pub effective_enabled: bool,
    pub inbound: bool,
    pub outbound: bool,
    pub active: bool,
    pub inactive_reason: Option<String>,
    pub capture_cidrs: Vec<String>,
    pub capture_mode: EndpointCaptureMode,
    pub dns_servers: Vec<String>,
    pub dns_domains: Vec<String>,
    pub search_domains: Vec<String>,
    pub use_as_default: bool,
    pub capabilities: PolicyCapabilities,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DerivedRouteEntry {
    pub id: String,
    pub endpoint_tag: String,
    pub protocol: String,
    pub cidrs: Vec<String>,
    pub outbound: String,
    pub route_mode: String,
    pub active: bool,
    pub inactive_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DerivedDnsServerEntry {
    pub server_tag: String,
    pub endpoint_tag: String,
    pub address: String,
    pub port: u16,
    pub detour: Option<String>,
    pub use_as_default: bool,
    pub active: bool,
    pub inactive_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DerivedDnsDispatchEntry {
    pub id: String,
    pub endpoint_tag: String,
    pub server_tag: String,
    pub domains: Vec<String>,
    pub active: bool,
    pub inactive_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubtractedBypassEntry {
    pub cidr: String,
    pub endpoint_tag: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveBypassPlan {
    pub saved_rules: Vec<String>,
    pub subtracted_cidrs: Vec<SubtractedBypassEntry>,
    pub effective_tun_exclude_cidrs: Vec<String>,
    pub tun_exclude_count: usize,
    pub tun_exclude_limit: usize,
    pub tun_exclude_error: Option<String>,
    pub platform: String,
    pub effective_system_proxy_bypass: Vec<String>,
    pub unsupported_system_proxy_cidrs: Vec<String>,
    pub windows_proxy_override_length: usize,
    pub windows_proxy_override_limit: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PolicyConflictNotice {
    pub scope: String,
    pub severity: String,
    pub endpoint_tag: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointPoliciesInspection {
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub endpoints: Vec<EndpointPolicySummary>,
    pub derived_routes: Vec<DerivedRouteEntry>,
    pub derived_dns_servers: Vec<DerivedDnsServerEntry>,
    pub derived_dns_dispatches: Vec<DerivedDnsDispatchEntry>,
    pub bypass_plan: EffectiveBypassPlan,
    pub conflicts: Vec<PolicyConflictNotice>,
}

pub(crate) fn capabilities_for_protocol(protocol: &str) -> PolicyCapabilities {
    match protocol {
        "wireguard" | "tailscale" => PolicyCapabilities {
            capture_cidrs: true,
            dns_domains: true,
        },
        _ => PolicyCapabilities {
            capture_cidrs: false,
            dns_domains: false,
        },
    }
}

pub(crate) fn parse_policy(row: &Value) -> AppResult<Option<EndpointPolicy>> {
    let Some(raw) = row.get("policy") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    serde_json::from_value(raw.clone()).map(Some).map_err(|_| {
        AppError::invalid_argument(
            "端点策略配置无效，仅支持 capture_cidrs、dns_domains 和 capture_mode",
        )
    })
}

pub(crate) fn strip_client_fields(row: &Value) -> Value {
    let mut row = row.clone();
    if let Some(obj) = row.as_object_mut() {
        obj.remove("dns");
        obj.remove("policy");
    }
    row
}

pub(crate) fn has_policy_or_dns(row: &Value) -> bool {
    if row.get("dns").is_some_and(|v| !v.is_null()) {
        return true;
    }
    matches!(
        parse_policy(row),
        Ok(Some(policy))
            if !policy.capture_cidrs.is_empty()
                || !policy.dns_domains.is_empty()
                || policy.capture_mode != EndpointCaptureMode::Translate
    )
}

pub(crate) fn is_active_outbound(row: &Value) -> bool {
    row["enabled"] != false && row["directions"]["outbound"] != false
}

fn inactive_reason(row: &Value) -> Option<String> {
    if row["enabled"] == false {
        return Some("端点已停用".to_string());
    }
    if row["directions"]["outbound"] == false {
        return Some("端点仅入站（未启用出站）".to_string());
    }
    None
}

/// Overlay `ProxyConfig.endpoint_preferences` onto `AppConfig.user_endpoints`
/// so composition, bypass subtraction, DNS preflight, and UI inspection all
/// observe the exact same effective enabled/direction state.
pub(crate) fn effective_user_endpoints(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> Vec<Value> {
    let Some(proxy) = proxy_config else {
        return app.user_endpoints.clone();
    };
    if proxy.endpoint_preferences.is_empty() {
        return app.user_endpoints.clone();
    }
    app.user_endpoints
        .iter()
        .map(|row| {
            let mut next = row.clone();
            let Some(obj) = next.as_object_mut() else {
                return next;
            };
            let Some(tag) = obj.get("tag").and_then(Value::as_str).map(str::to_string) else {
                return next;
            };
            let Some(pref) = proxy.endpoint_preferences.get(&tag) else {
                return next;
            };
            let proto = obj
                .get("protocol")
                .and_then(|v| v.get("type"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !proto.eq_ignore_ascii_case(&pref.protocol) {
                return next;
            }
            if let Some(enabled) = pref.enabled {
                obj.insert("enabled".to_string(), Value::Bool(enabled));
            }
            if let Some(dirs) = &pref.directions {
                let dir_obj = obj
                    .entry("directions".to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(map) = dir_obj.as_object_mut() {
                    if let Some(inbound) = dirs.inbound {
                        map.insert("inbound".to_string(), Value::Bool(inbound));
                    }
                    if let Some(outbound) = dirs.outbound {
                        map.insert("outbound".to_string(), Value::Bool(outbound));
                    }
                }
            }
            next
        })
        .collect()
}

fn is_loopback_or_unspecified(cidr: CidrNet) -> bool {
    let loopback_v4 = CidrNet::from_ip_prefix(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 0)), 8);
    let unspec_v4 = CidrNet::from_ip_prefix(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 32);
    let loopback_v6 = CidrNet::from_ip_prefix(IpAddr::V6(Ipv6Addr::LOCALHOST), 128);
    let unspec_v6 = CidrNet::from_ip_prefix(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 128);
    cidrs_overlap(cidr, loopback_v4)
        || cidrs_overlap(cidr, unspec_v4)
        || cidrs_overlap(cidr, loopback_v6)
        || cidrs_overlap(cidr, unspec_v6)
}

fn cidrs_overlap(a: CidrNet, b: CidrNet) -> bool {
    a.contains(b) || b.contains(a)
}

fn normalize_domain_suffix(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim().trim_matches('.').to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 253
        || !trimmed.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(AppError::invalid_argument(format!(
            "端点 DNS 分流域名 `{raw}` 无效，请填写合法域名后缀（如 corp.example.com）"
        )));
    }
    Ok(trimmed)
}

fn domains_overlap(a: &str, b: &str) -> bool {
    a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}"))
}

fn wireguard_peer_literal_ips(row: &Value) -> Vec<IpAddr> {
    row["protocol"]["peers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|peer| peer.get("endpoint").and_then(Value::as_str))
        .filter_map(|endpoint| {
            let (host, _) = endpoint.rsplit_once(':')?;
            let host = host.trim().trim_matches(['[', ']']);
            host.parse::<IpAddr>().ok()
        })
        .collect()
}

fn normalize_and_validate_single_policy(
    row: &Value,
) -> AppResult<(Vec<CidrNet>, Vec<String>, EndpointCaptureMode)> {
    let Some(policy) = parse_policy(row)? else {
        return Ok((Vec::new(), Vec::new(), EndpointCaptureMode::Translate));
    };
    let tag = row["tag"].as_str().unwrap_or("<unnamed>");
    let protocol = row
        .pointer("/protocol/type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let caps = capabilities_for_protocol(protocol);

    if !policy.capture_cidrs.is_empty() && !caps.capture_cidrs {
        return Err(AppError::invalid_argument(format!(
            "端点 `{tag}` 的协议 `{protocol}` 暂不支持声明接管网段"
        )));
    }
    if !policy.dns_domains.is_empty() && !caps.dns_domains {
        return Err(AppError::invalid_argument(format!(
            "端点 `{tag}` 的协议 `{protocol}` 暂不支持声明 DNS 分流域名"
        )));
    }

    if policy.capture_cidrs.len() > MAX_CAPTURE_CIDRS_PER_ENDPOINT {
        return Err(AppError::invalid_argument(format!(
            "端点 `{tag}` 最多声明 {MAX_CAPTURE_CIDRS_PER_ENDPOINT} 条接管网段"
        )));
    }
    if policy.dns_domains.len() > MAX_DNS_DOMAINS_PER_ENDPOINT {
        return Err(AppError::invalid_argument(format!(
            "端点 `{tag}` 最多声明 {MAX_DNS_DOMAINS_PER_ENDPOINT} 条 DNS 分流域名"
        )));
    }

    let mut nets = Vec::with_capacity(policy.capture_cidrs.len());
    for raw in &policy.capture_cidrs {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let net = parse_cidr_net(trimmed)?.ok_or_else(|| {
            AppError::invalid_argument(format!(
                "端点 `{tag}` 的接管网段 `{trimmed}` 无效，请填写 IP 或 CIDR（如 192.168.1.0/24）"
            ))
        })?;
        match net {
            CidrNet::V4 { prefix: 0, .. } | CidrNet::V6 { prefix: 0, .. } => {
                return Err(AppError::invalid_argument(format!(
                    "端点 `{tag}` 的接管网段不能使用全网段 `{trimmed}`；如需全局出站请在路由默认动作（route.final）中设置"
                )));
            }
            _ => {}
        }
        if is_loopback_or_unspecified(net) {
            return Err(AppError::invalid_argument(format!(
                "端点 `{tag}` 的接管网段 `{trimmed}` 不能覆盖本机回环或未指定地址"
            )));
        }
        nets.push(net);
    }
    let nets = coalesce_cidr_nets(nets);

    // `preserve_source` is only enforceable by an active outbound endpoint.
    // An inbound-only or disabled endpoint is an inactive declaration: it must
    // stay representable so per-profile direction switches can revoke its
    // derived packet rule without blocking configuration apply. Active
    // outbound-only preserve_source remains rejected.
    if policy.capture_mode == EndpointCaptureMode::PreserveSource
        && !nets.is_empty()
        && is_active_outbound(row)
    {
        let bidirectional = row
            .pointer("/directions/inbound")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !bidirectional {
            return Err(AppError::invalid_argument(format!(
                "端点 `{tag}` 选择保留原始源地址时需同时启用入站与出站（双向端点）；仅出站端点请使用默认的地址转换，或开启入站后再使用原地址转发"
            )));
        }
    }

    if protocol == "wireguard" && !nets.is_empty() {
        for peer_ip in wireguard_peer_literal_ips(row) {
            let peer_net =
                CidrNet::from_ip_prefix(peer_ip, if peer_ip.is_ipv4() { 32 } else { 128 });
            if nets.iter().any(|net| net.contains(peer_net)) {
                return Err(AppError::invalid_argument(format!(
                    "端点 `{tag}` 的接管网段不能包含自身 WireGuard Peer 外层地址 `{peer_ip}`，否则会导致隧道回环"
                )));
            }
        }
    }

    let mut domains = Vec::with_capacity(policy.dns_domains.len());
    let mut seen_domains = HashSet::new();
    for raw in &policy.dns_domains {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let normalized = normalize_domain_suffix(trimmed)?;
        if seen_domains.insert(normalized.clone()) {
            domains.push(normalized);
        }
    }

    if !domains.is_empty() {
        let has_dns_servers = row
            .pointer("/dns/servers")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty());
        if !has_dns_servers {
            return Err(AppError::invalid_argument(format!(
                "端点 `{tag}` 声明了 DNS 分流域名，请先为该端点配置至少一个 DNS 服务器 IP"
            )));
        }
    }

    Ok((nets, domains, policy.capture_mode))
}

/// Validate per-endpoint policy declarations AND cross-endpoint conflicts
/// among active outbound endpoints.
pub(crate) fn validate_all(rows: &[Value]) -> AppResult<()> {
    let mut active_cidrs: Vec<(String, Vec<CidrNet>)> = Vec::new();
    let mut active_domains: Vec<(String, Vec<String>)> = Vec::new();

    for row in rows {
        let (nets, domains, _) = normalize_and_validate_single_policy(row)?;
        if !is_active_outbound(row) {
            continue;
        }
        let tag = row["tag"].as_str().unwrap_or("<unnamed>").to_string();
        if !nets.is_empty() {
            for (other_tag, other_nets) in &active_cidrs {
                for &net in &nets {
                    for &other_net in other_nets {
                        if cidrs_overlap(net, other_net) {
                            return Err(AppError::invalid_argument(format!(
                                "端点 `{tag}` 的接管网段 `{}` 与已启用端点 `{other_tag}` 的 `{}` 重叠，请调整网段或停用其中一个端点",
                                net.format(),
                                other_net.format()
                            )));
                        }
                    }
                }
            }
            active_cidrs.push((tag.clone(), nets));
        }
        if !domains.is_empty() {
            for (other_tag, other_domains) in &active_domains {
                for domain in &domains {
                    for other_domain in other_domains {
                        if domains_overlap(domain, other_domain) {
                            return Err(AppError::invalid_argument(format!(
                                "端点 `{tag}` 的 DNS 分流域名 `{domain}` 与已启用端点 `{other_tag}` 的 `{other_domain}` 冲突或存在嵌套覆盖，请调整域名或停用其中一个端点"
                            )));
                        }
                    }
                }
            }
            active_domains.push((tag, domains));
        }
    }
    Ok(())
}

/// Return active outbound endpoint capture CIDRs after conflict validation.
pub(crate) fn active_capture_cidrs(rows: &[Value]) -> AppResult<Vec<ActiveEndpointCapture>> {
    validate_all(rows)?;
    let mut result = Vec::new();
    for row in rows {
        if !is_active_outbound(row) {
            continue;
        }
        let (nets, _, capture_mode) = normalize_and_validate_single_policy(row)?;
        if nets.is_empty() {
            continue;
        }
        let tag = row["tag"]
            .as_str()
            .ok_or_else(|| AppError::invalid_argument("端点名称无效"))?
            .to_string();
        result.push(ActiveEndpointCapture {
            tag,
            cidrs: nets.into_iter().map(CidrNet::format).collect(),
            capture_mode,
        });
    }
    Ok(result)
}

/// Return active outbound endpoint DNS split domains `(endpoint_tag, domains)`.
pub(crate) fn active_dns_domains(row: &Value) -> AppResult<Vec<String>> {
    if !is_active_outbound(row) {
        return Ok(Vec::new());
    }
    let (_, domains, _) = normalize_and_validate_single_policy(row)?;
    Ok(domains)
}

/// Prepend derived IP-CIDR route rules for all active outbound endpoints that
/// declare `policy.capture_cidrs` into `config.route.rules`.
pub(crate) fn apply_routes(config: &mut Value, effective_endpoints: &[Value]) -> AppResult<()> {
    let captures = active_capture_cidrs(effective_endpoints)?;
    if captures.is_empty() {
        return Ok(());
    }
    let root = config
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("配置必须为对象"))?;
    let route = root
        .entry("route".to_string())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("route 必须为对象"))?;
    let rules = route
        .entry("rules".to_string())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| AppError::invalid_argument("route.rules 必须为数组"))?;

    let mut derived = Vec::with_capacity(captures.len());
    for capture in captures {
        derived.push(json!({
            "condition": {
                "type": "ip",
                "values": capture.cidrs,
            },
            "action": {
                "type": "route",
                "outbound": capture.tag,
            },
            "mode": capture.capture_mode.route_mode(),
        }));
    }
    derived.append(rules);
    *rules = derived;
    Ok(())
}

/// Build the unified, read-only endpoint-policy inspection view consumed by
/// Endpoints, Route Rules, DNS, Network/TUN, and Diagnostics pages.
pub(crate) fn inspect(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> AppResult<EndpointPoliciesInspection> {
    let effective = effective_user_endpoints(app, proxy_config);
    let mut endpoints = Vec::with_capacity(effective.len());
    let mut derived_routes = Vec::new();
    let mut derived_dns_servers = Vec::new();
    let mut derived_dns_dispatches = Vec::new();
    let mut subtracted_cidrs = Vec::new();
    let mut conflicts = Vec::new();

    if let Err(err) = validate_all(&effective) {
        conflicts.push(PolicyConflictNotice {
            scope: "policy".to_string(),
            severity: "error".to_string(),
            endpoint_tag: String::new(),
            message: err.message,
        });
    }

    for (idx, eff_row) in effective.iter().enumerate() {
        let orig_row = app.user_endpoints.get(idx).unwrap_or(eff_row);
        let tag = eff_row["tag"].as_str().unwrap_or_default().to_string();
        let protocol = eff_row
            .pointer("/protocol/type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let configured_enabled = orig_row["enabled"] != false;
        let effective_enabled = eff_row["enabled"] != false;
        let inbound = eff_row
            .pointer("/directions/inbound")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let outbound = eff_row
            .pointer("/directions/outbound")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let reason = inactive_reason(eff_row);
        let active = reason.is_none();
        let caps = capabilities_for_protocol(&protocol);

        let (capture_cidrs, dns_domains, capture_mode) =
            match normalize_and_validate_single_policy(eff_row) {
                Ok((nets, domains, capture_mode)) => (
                    nets.into_iter().map(CidrNet::format).collect(),
                    domains,
                    capture_mode,
                ),
                Err(err) => {
                    conflicts.push(PolicyConflictNotice {
                        scope: "policy".to_string(),
                        severity: "error".to_string(),
                        endpoint_tag: tag.clone(),
                        message: err.message,
                    });
                    let raw = parse_policy(eff_row).ok().flatten().unwrap_or_default();
                    (raw.capture_cidrs, raw.dns_domains, raw.capture_mode)
                }
            };

        let dns_servers: Vec<String> = eff_row
            .pointer("/dns/servers")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let search_domains: Vec<String> = eff_row
            .pointer("/dns/search_domains")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let use_as_default = eff_row
            .pointer("/dns/use_as_default")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if !capture_cidrs.is_empty() {
            derived_routes.push(DerivedRouteEntry {
                id: format!("endpoint-route:{tag}"),
                endpoint_tag: tag.clone(),
                protocol: protocol.clone(),
                cidrs: capture_cidrs.clone(),
                outbound: tag.clone(),
                route_mode: capture_mode.route_mode().to_string(),
                active,
                inactive_reason: reason.clone(),
            });
            if active {
                for cidr in &capture_cidrs {
                    subtracted_cidrs.push(SubtractedBypassEntry {
                        cidr: cidr.clone(),
                        endpoint_tag: tag.clone(),
                    });
                }
            }
        }

        for (server_idx, address) in dns_servers.iter().enumerate() {
            let detour = address
                .parse::<IpAddr>()
                .ok()
                .filter(|ip| super::user_endpoints::dns_uses_endpoint(eff_row, *ip))
                .map(|_| tag.clone());
            derived_dns_servers.push(DerivedDnsServerEntry {
                server_tag: super::endpoint_dns::server_tag(&tag, server_idx),
                endpoint_tag: tag.clone(),
                address: address.clone(),
                port: 53,
                detour,
                use_as_default: use_as_default && server_idx == 0,
                active,
                inactive_reason: reason.clone(),
            });
        }

        if !dns_domains.is_empty() && !dns_servers.is_empty() {
            derived_dns_dispatches.push(DerivedDnsDispatchEntry {
                id: format!("endpoint-dns-dispatch:{tag}"),
                endpoint_tag: tag.clone(),
                server_tag: super::endpoint_dns::server_tag(&tag, 0),
                domains: dns_domains.clone(),
                active,
                inactive_reason: reason.clone(),
            });
        }

        endpoints.push(EndpointPolicySummary {
            tag,
            protocol,
            configured_enabled,
            effective_enabled,
            inbound,
            outbound,
            active,
            inactive_reason: reason,
            capture_cidrs,
            capture_mode,
            dns_servers,
            dns_domains,
            search_domains,
            use_as_default,
            capabilities: caps,
        });
    }

    // Check for manual route/DNS overlaps in active profile (advisory warnings;
    // never steal ownership of manual rules).
    if let Some(content) = proxy_config.and_then(|p| p.content.as_ref()) {
        collect_manual_overlaps(content, &endpoints, &mut conflicts);
    }

    let cut_strings: Vec<String> = subtracted_cidrs.iter().map(|s| s.cidr.clone()).collect();
    let (effective_tun_exclude_cidrs, tun_exclude_error) =
        match bypass::tun_exclude_cidrs_with_cuts(app, &cut_strings) {
            Ok(cidrs) => (cidrs, None),
            Err(err) => (Vec::new(), Some(err.message)),
        };
    let platform = SystemProxyPlatform::current();
    let proxy_projection =
        bypass::project_system_proxy_bypass_with_cuts(app, &cut_strings, platform).unwrap_or(
            bypass::SystemProxyBypassProjection {
                patterns: Vec::new(),
                unsupported: Vec::new(),
            },
        );
    let windows_proxy_override_length = proxy_projection.patterns.join(";").len();

    Ok(EndpointPoliciesInspection {
        profile_id: proxy_config.map(|p| p.id.clone()),
        profile_name: proxy_config.map(|p| p.name.clone()),
        endpoints,
        derived_routes,
        derived_dns_servers,
        derived_dns_dispatches,
        bypass_plan: EffectiveBypassPlan {
            saved_rules: app.system_proxy.bypass_rules.clone(),
            subtracted_cidrs,
            tun_exclude_count: effective_tun_exclude_cidrs.len(),
            effective_tun_exclude_cidrs,
            tun_exclude_limit: MAX_TUN_EXCLUDE_CIDRS,
            tun_exclude_error,
            platform: match platform {
                SystemProxyPlatform::Windows => "windows",
                SystemProxyPlatform::Macos => "macos",
                SystemProxyPlatform::Linux => "linux",
            }
            .to_string(),
            effective_system_proxy_bypass: proxy_projection.patterns,
            unsupported_system_proxy_cidrs: proxy_projection.unsupported,
            windows_proxy_override_length,
            windows_proxy_override_limit: MAX_WINDOWS_PROXY_OVERRIDE_LEN,
        },
        conflicts,
    })
}

fn collect_manual_overlaps(
    content: &Value,
    endpoints: &[EndpointPolicySummary],
    conflicts: &mut Vec<PolicyConflictNotice>,
) {
    let active_endpoints: Vec<&EndpointPolicySummary> =
        endpoints.iter().filter(|e| e.active).collect();
    if let Some(rules) = content.pointer("/route/rules").and_then(Value::as_array) {
        for (idx, rule) in rules.iter().enumerate() {
            if rule
                .get("condition")
                .and_then(|c| c.get("type"))
                .and_then(Value::as_str)
                == Some("ip")
            {
                let rule_cidrs: Vec<CidrNet> = rule
                    .pointer("/condition/values")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter_map(|s| parse_cidr_net(s).ok().flatten())
                    .collect();
                for ep in &active_endpoints {
                    for ep_cidr_str in &ep.capture_cidrs {
                        if let Ok(Some(ep_cidr)) = parse_cidr_net(ep_cidr_str) {
                            if rule_cidrs.iter().any(|r| cidrs_overlap(*r, ep_cidr)) {
                                conflicts.push(PolicyConflictNotice {
                                    scope: "route".to_string(),
                                    severity: "warning".to_string(),
                                    endpoint_tag: ep.tag.clone(),
                                    message: format!(
                                        "手工路由规则 #{} 与端点「{}」接管网段 {} 存在重叠；端点派生规则优先匹配，未自动修改手工规则",
                                        idx + 1,
                                        ep.tag,
                                        ep_cidr_str
                                    ),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(dispatches) = content
        .pointer("/runtime/dns/dispatch")
        .and_then(Value::as_array)
    {
        for (idx, rule) in dispatches.iter().enumerate() {
            if rule
                .get("condition")
                .and_then(|c| c.get("type"))
                .and_then(Value::as_str)
                == Some("domain")
            {
                let rule_domains: Vec<String> = rule
                    .pointer("/condition/values")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().trim_matches('.').to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                for ep in &active_endpoints {
                    for ep_domain in &ep.dns_domains {
                        if rule_domains.iter().any(|d| domains_overlap(d, ep_domain)) {
                            conflicts.push(PolicyConflictNotice {
                                scope: "dns".to_string(),
                                severity: "warning".to_string(),
                                endpoint_tag: ep.tag.clone(),
                                message: format!(
                                    "手工 DNS 分流规则 #{} 与端点「{}」分流域名 {} 重叠；端点分流优先匹配，未自动接管手工规则",
                                    idx + 1,
                                    ep.tag,
                                    ep_domain
                                ),
                            });
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};

    fn wg(tag: &str, enabled: bool, outbound: bool, policy: Value, dns: Option<Value>) -> Value {
        let mut row = json!({
            "tag": tag,
            "enabled": enabled,
            "directions": { "inbound": false, "outbound": outbound },
            "protocol": {
                "type": "wireguard",
                "private_key": STANDARD.encode([1; 32]),
                "addresses": ["10.10.0.2/32"],
                "peers": [{
                    "public_key": STANDARD.encode([2; 32]),
                    "endpoint": "203.0.113.10:51820",
                    "allowed_ips": ["192.168.1.0/24", "10.20.0.0/16"]
                }]
            },
            "policy": policy
        });
        if let Some(dns) = dns {
            row["dns"] = dns;
        }
        row
    }

    #[test]
    fn rejects_overlapping_capture_cidrs_and_nested_dns_domains_between_active_endpoints() {
        let a = wg(
            "office-a",
            true,
            true,
            json!({ "capture_cidrs": ["192.168.1.0/24"], "dns_domains": ["corp.example.com"] }),
            Some(json!({ "servers": ["192.168.1.180"], "use_as_default": false })),
        );
        let b_cidr = wg(
            "office-b",
            true,
            true,
            json!({ "capture_cidrs": ["192.168.1.128/25"] }),
            None,
        );
        let err = validate_all(&[a.clone(), b_cidr]).unwrap_err();
        assert!(err.message.contains("office-a") && err.message.contains("office-b"));

        let b_domain = wg(
            "office-c",
            true,
            true,
            json!({ "dns_domains": ["db.corp.example.com"] }),
            Some(json!({ "servers": ["10.20.0.53"], "use_as_default": false })),
        );
        let err = validate_all(&[a.clone(), b_domain]).unwrap_err();
        assert!(err.message.contains("office-a") && err.message.contains("office-c"));

        // Disabled second endpoint does NOT conflict until enabled.
        let b_disabled = wg(
            "office-disabled",
            false,
            true,
            json!({ "capture_cidrs": ["192.168.1.0/24"], "dns_domains": ["corp.example.com"] }),
            Some(json!({ "servers": ["192.168.1.180"], "use_as_default": false })),
        );
        validate_all(&[a, b_disabled]).unwrap();
    }

    #[test]
    fn rejects_loopback_full_tunnel_peer_loop_missing_dns_and_unadapted_protocol() {
        let loopback = wg(
            "bad-loop",
            true,
            true,
            json!({ "capture_cidrs": ["127.0.0.1/32"] }),
            None,
        );
        assert!(validate_all(&[loopback]).is_err());

        let full = wg(
            "bad-full",
            true,
            true,
            json!({ "capture_cidrs": ["0.0.0.0/0"] }),
            None,
        );
        assert!(validate_all(&[full]).is_err());

        let peer_loop = wg(
            "bad-peer",
            true,
            true,
            json!({ "capture_cidrs": ["203.0.113.0/24"] }),
            None,
        );
        assert!(validate_all(&[peer_loop]).is_err());

        let no_dns = wg(
            "bad-dns",
            true,
            true,
            json!({ "dns_domains": ["corp.example.com"] }),
            None,
        );
        assert!(validate_all(&[no_dns]).is_err());

        // Protocol extension boundary: unadapted protocol must explicitly fail.
        let future_proto = json!({
            "tag": "future-mesh",
            "enabled": true,
            "directions": { "inbound": false, "outbound": true },
            "protocol": { "type": "future-mesh" },
            "policy": { "capture_cidrs": ["10.99.0.0/24"] }
        });
        assert!(validate_all(&[future_proto]).is_err());
    }

    #[test]
    fn apply_routes_prepends_active_endpoint_rules_and_skips_inactive() {
        let active = wg(
            "office",
            true,
            true,
            json!({ "capture_cidrs": ["192.168.1.0/24"] }),
            None,
        );
        let disabled = wg(
            "backup",
            false,
            true,
            json!({ "capture_cidrs": ["10.99.0.0/24"] }),
            None,
        );
        let mut config = json!({
            "route": {
                "rules": [
                    { "condition": { "type": "domain", "values": ["example.org"] }, "action": { "type": "direct" } }
                ],
                "final": { "type": "direct" }
            }
        });
        apply_routes(&mut config, &[active, disabled]).unwrap();
        let rules = config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["condition"]["type"], "ip");
        assert_eq!(rules[0]["condition"]["values"], json!(["192.168.1.0/24"]));
        assert_eq!(rules[0]["action"]["outbound"], "office");
        assert_eq!(rules[0]["mode"], "translate");
        assert_eq!(rules[1]["condition"]["type"], "domain");
        assert!(rules[1].get("mode").is_none());
    }

    #[test]
    fn capture_rules_emit_explicit_translate_and_preserve_source_requires_bidirectional() {
        let outbound_only = wg(
            "wg-out",
            true,
            true,
            json!({ "capture_cidrs": ["192.168.1.0/24"] }),
            None,
        );
        let mut config = json!({
            "route": {
                "rules": [
                    { "condition": { "type": "domain", "values": ["manual.example"] }, "action": { "type": "direct" } }
                ],
                "final": { "type": "direct" }
            }
        });
        apply_routes(&mut config, std::slice::from_ref(&outbound_only)).unwrap();
        let rules = config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["mode"], "translate");
        assert_eq!(rules[0]["action"]["outbound"], "wg-out");
        assert_eq!(rules[1]["condition"]["type"], "domain");
        assert!(rules[1].get("mode").is_none());

        // Existing saved configs without capture_mode keep the explicit translate default.
        let report = inspect(
            &AppConfig {
                user_endpoints: vec![outbound_only.clone()],
                ..AppConfig::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(
            report.endpoints[0].capture_mode,
            EndpointCaptureMode::Translate
        );
        assert_eq!(report.derived_routes[0].route_mode, "translate");

        // Preserve-source on outbound-only endpoints is rejected explicitly.
        let mut bad = outbound_only.clone();
        bad["policy"] = json!({
            "capture_cidrs": ["192.168.1.0/24"],
            "capture_mode": "preserve_source"
        });
        let err = validate_all(&[bad]).unwrap_err();
        assert!(err.message.contains("保留原始源地址"));
        assert!(err.message.contains("双向端点"));

        // Bidirectional explicit preserve-source emits packet mode; manual rules stay untouched.
        let mut bidirectional = wg(
            "wg-both",
            true,
            true,
            json!({
                "capture_cidrs": ["192.168.2.0/24"],
                "capture_mode": "preserve_source"
            }),
            None,
        );
        bidirectional["directions"] = json!({ "inbound": true, "outbound": true });
        let mut config = json!({
            "route": {
                "rules": [
                    { "condition": { "type": "ip", "values": ["192.168.2.0/24"] }, "action": { "type": "direct" }, "mode": "flow" }
                ],
                "final": { "type": "direct" }
            }
        });
        apply_routes(&mut config, &[bidirectional.clone()]).unwrap();
        let rules = config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules[0]["mode"], "packet");
        assert_eq!(rules[0]["action"]["outbound"], "wg-both");
        assert_eq!(rules[1]["mode"], "flow");

        let report = inspect(
            &AppConfig {
                user_endpoints: vec![bidirectional],
                ..AppConfig::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(
            report.derived_routes[0].route_mode, "packet",
            "preview must match the emitted rule mode"
        );
    }

    #[test]
    fn preserve_source_direction_switch_revokes_and_rederives_packet_rule() {
        use crate::configuration::compose;
        use crate::models::proxy_config::{EndpointDirections, EndpointPreference};
        use std::collections::BTreeMap;

        let mut endpoint = wg(
            "wg-both",
            true,
            true,
            json!({
                "capture_cidrs": ["192.168.2.0/24"],
                "capture_mode": "preserve_source"
            }),
            None,
        );
        endpoint["directions"] = json!({ "inbound": true, "outbound": true });
        endpoint["listen"] = json!({ "address": "0.0.0.0", "port": 51820 });
        let mut app = AppConfig::default();
        app.user_endpoints = vec![endpoint];

        let mut proxy = ProxyConfig {
            id: "sub-1".into(),
            name: "dog-sub".into(),
            position: 0,
            content: Some(json!({
                "outbounds": [{ "tag": "proxy-node", "type": "direct" }],
                "route": {
                    "rules": [
                        { "condition": { "type": "ip", "values": ["10.88.0.0/24"] }, "action": { "type": "direct" } }
                    ],
                    "final": { "type": "route", "outbound": "proxy-node" }
                }
            })),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
            capabilities: Default::default(),
        };

        // 1. Bidirectional endpoint derives a packet-mode route.
        let bundle = compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
            .expect("bidirectional preserve_source must compose");
        let rules = bundle.kernel_config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["condition"]["values"], json!(["192.168.2.0/24"]));
        assert_eq!(rules[0]["action"]["outbound"], "wg-both");
        assert_eq!(rules[0]["mode"], "packet");
        assert_eq!(rules[1]["action"]["type"], "direct");
        let report = inspect(&app, Some(&proxy)).unwrap();
        assert_eq!(report.derived_routes.len(), 1);
        assert!(report.derived_routes[0].active);
        assert_eq!(report.derived_routes[0].route_mode, "packet");
        assert!(report.conflicts.is_empty());

        // 2. Per-profile preference disables outbound but keeps inbound: the
        // inactive preserve_source declaration must not block revoking rules.
        proxy.endpoint_preferences.insert(
            "wg-both".into(),
            EndpointPreference {
                protocol: "wireguard".into(),
                enabled: Some(true),
                directions: Some(EndpointDirections {
                    inbound: Some(true),
                    outbound: Some(false),
                }),
            },
        );
        let bundle_off =
            compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
                .expect("inbound-only preserve_source declaration must compose");
        let rules_off = bundle_off.kernel_config["route"]["rules"]
            .as_array()
            .unwrap();
        assert_eq!(rules_off.len(), 1);
        assert_eq!(rules_off[0]["action"]["type"], "direct");
        let endpoint_off = bundle_off.kernel_config["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["tag"] == "wg-both")
            .unwrap();
        assert_eq!(endpoint_off["directions"]["inbound"], true);
        assert_eq!(endpoint_off["directions"]["outbound"], false);
        let report_off = inspect(&app, Some(&proxy)).unwrap();
        assert!(!report_off.derived_routes[0].active);
        assert!(report_off.derived_routes[0].inactive_reason.is_some());
        assert_eq!(report_off.derived_routes[0].route_mode, "packet");
        assert!(report_off.conflicts.is_empty());

        // 3. Restoring both directions re-derives the packet-mode route.
        proxy.endpoint_preferences.insert(
            "wg-both".into(),
            EndpointPreference {
                protocol: "wireguard".into(),
                enabled: Some(true),
                directions: Some(EndpointDirections {
                    inbound: Some(true),
                    outbound: Some(true),
                }),
            },
        );
        let bundle_on =
            compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
                .expect("restoring bidirectional preserve_source must compose");
        let rules_on = bundle_on.kernel_config["route"]["rules"]
            .as_array()
            .unwrap();
        assert_eq!(rules_on.len(), 2);
        assert_eq!(rules_on[0]["action"]["outbound"], "wg-both");
        assert_eq!(rules_on[0]["mode"], "packet");
        let report_on = inspect(&app, Some(&proxy)).unwrap();
        assert!(report_on.derived_routes[0].active);
        assert_eq!(report_on.derived_routes[0].route_mode, "packet");

        // 4. An active outbound-only preserve_source endpoint is still rejected,
        // both via per-profile direction overrides and persisted directions.
        proxy.endpoint_preferences.insert(
            "wg-both".into(),
            EndpointPreference {
                protocol: "wireguard".into(),
                enabled: Some(true),
                directions: Some(EndpointDirections {
                    inbound: Some(false),
                    outbound: Some(true),
                }),
            },
        );
        let err = compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
            .unwrap_err();
        assert!(err.message.contains("保留原始源地址"));
        assert!(err.message.contains("双向端点"));

        proxy.endpoint_preferences.clear();
        app.user_endpoints[0]["directions"] = json!({ "inbound": false, "outbound": true });
        let err = compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
            .unwrap_err();
        assert!(err.message.contains("保留原始源地址"));
        assert!(err.message.contains("双向端点"));
    }

    #[test]
    fn full_compose_and_toggle_lifecycle_for_endpoint_policy() {
        use crate::configuration::compose;
        use crate::models::proxy_config::{EndpointDirections, EndpointPreference};
        use std::collections::BTreeMap;

        let office = wg(
            "office",
            true,
            true,
            json!({
                "capture_cidrs": ["192.168.1.0/24"],
                "dns_domains": ["corp.example.com"]
            }),
            Some(json!({
                "servers": ["192.168.1.180"],
                "search_domains": ["office.local"],
                "use_as_default": false
            })),
        );
        let mut app = AppConfig::default();
        app.user_endpoints = vec![office];
        app.system_proxy.bypass_rules = vec![
            "127.0.0.0/8".into(),
            "192.168.0.0/16".into(),
            "localhost".into(),
            "<local>".into(),
        ];
        let mut proxy = ProxyConfig {
            id: "sub-1".into(),
            name: "dog-sub".into(),
            position: 0,
            content: Some(json!({
                "outbounds": [{ "tag": "proxy-node", "type": "direct" }],
                "route": {
                    "rules": [
                        { "condition": { "type": "ip", "values": ["192.168.1.10/32"] }, "action": { "type": "direct" } }
                    ],
                    "final": { "type": "route", "outbound": "proxy-node" }
                },
                "runtime": {
                    "dns": {
                        "servers": { "alidns": { "type": "udp", "host": "223.5.5.5", "port": 53 } },
                        "default_server": "alidns",
                        "dispatch": [],
                        "answer": { "type": "real" }
                    }
                }
            })),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
            capabilities: Default::default(),
        };
        let original_content = proxy.content.clone();

        // 1. Enabled + outbound: route, DNS server + dispatch, and TUN/bypass subtraction all apply.
        let bundle = compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
            .expect("compose with active endpoint policy");
        assert_eq!(
            proxy.content, original_content,
            "source content must never be mutated"
        );
        let ep = bundle.kernel_config["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["tag"] == "office")
            .unwrap();
        assert!(ep.get("dns").is_none());
        assert!(ep.get("policy").is_none());

        let rules = bundle.kernel_config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules[0]["condition"]["type"], "ip");
        assert_eq!(rules[0]["condition"]["values"], json!(["192.168.1.0/24"]));
        assert_eq!(rules[0]["action"]["outbound"], "office");
        assert_eq!(rules[0]["mode"], "translate");

        let dispatch = bundle.kernel_config["runtime"]["dns"]["dispatch"]
            .as_array()
            .unwrap();
        assert_eq!(dispatch.len(), 1);
        assert_eq!(dispatch[0]["condition"]["type"], "domain");
        assert_eq!(
            dispatch[0]["condition"]["values"],
            json!(["corp.example.com"])
        );
        assert_eq!(
            dispatch[0]["server"],
            crate::configuration::endpoint_dns::server_tag("office", 0)
        );
        assert_eq!(
            bundle.kernel_config["runtime"]["dns"]["default_server"],
            "alidns"
        );

        let tun_excludes: Vec<&str> = bundle.tun_params["exclude_cidrs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(tun_excludes.contains(&"192.168.0.0/24"));
        assert!(tun_excludes.contains(&"192.168.2.0/23"));
        assert!(tun_excludes.contains(&"192.168.128.0/17"));
        assert!(!tun_excludes.contains(&"192.168.0.0/16"));
        assert!(!tun_excludes.contains(&"192.168.1.0/24"));
        assert!(!bundle
            .system_proxy
            .bypass
            .contains(&"192.168.*".to_string()));
        assert!(!bundle
            .system_proxy
            .bypass
            .contains(&"192.168.1.*".to_string()));

        // Inspection reports active derivation + manual overlap warning without altering manual rule.
        let report = inspect(&app, Some(&proxy)).unwrap();
        assert_eq!(report.derived_routes.len(), 1);
        assert!(report.derived_routes[0].active);
        assert_eq!(
            report.endpoints[0].capture_mode,
            EndpointCaptureMode::Translate
        );
        assert_eq!(report.derived_routes[0].route_mode, "translate");
        assert_eq!(report.derived_dns_dispatches.len(), 1);
        assert!(report.derived_dns_dispatches[0].active);
        assert_eq!(report.bypass_plan.subtracted_cidrs.len(), 1);
        assert!(report
            .conflicts
            .iter()
            .any(|c| c.scope == "route" && c.severity == "warning"));

        // 2. Disable outbound via per-profile endpoint_preferences -> all derived items revoke cleanly.
        proxy.endpoint_preferences.insert(
            "office".into(),
            EndpointPreference {
                protocol: "wireguard".into(),
                enabled: Some(true),
                directions: Some(EndpointDirections {
                    inbound: Some(true),
                    outbound: Some(false),
                }),
            },
        );
        let bundle_off =
            compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
                .expect("compose with outbound-disabled endpoint");
        let rules_off = bundle_off.kernel_config["route"]["rules"]
            .as_array()
            .unwrap();
        assert_eq!(rules_off.len(), 1);
        assert_eq!(rules_off[0]["action"]["type"], "direct");
        let dispatch_off = bundle_off.kernel_config["runtime"]["dns"]["dispatch"]
            .as_array()
            .unwrap();
        assert!(dispatch_off.is_empty());
        let tun_excludes_off: Vec<&str> = bundle_off.tun_params["exclude_cidrs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(tun_excludes_off.contains(&"192.168.0.0/16"));

        let report_off = inspect(&app, Some(&proxy)).unwrap();
        assert!(!report_off.derived_routes[0].active);
        assert!(report_off.derived_routes[0].inactive_reason.is_some());
        assert!(report_off.bypass_plan.subtracted_cidrs.is_empty());

        // 3. Re-enable the endpoint: the same explicit mode is derived again.
        proxy.endpoint_preferences.clear();
        let bundle_on =
            compose::build_runtime_config(&app, &proxy, std::path::Path::new("."), None)
                .expect("compose after re-enabling endpoint policy");
        let rules_on = bundle_on.kernel_config["route"]["rules"]
            .as_array()
            .unwrap();
        assert_eq!(rules_on[0]["mode"], "translate");
        assert_eq!(rules_on[0]["action"]["outbound"], "office");
        let report_on = inspect(&app, Some(&proxy)).unwrap();
        assert!(report_on.derived_routes[0].active);
    }
}
