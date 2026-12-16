//! Static config file parsing for the Zero kernel.
//!
//! Extracts proxy nodes and policy groups directly from the config JSON
//! on disk. Works even when the kernel is not running — used for the
//! node list and selector dropdown. Runtime status (selected, latency,
//! alive) is layered on top from the kernel's Policies query when connected.

use serde_json::Value;

use crate::models::gui_core::{ConfigProxyNode, GuiPolicyGroup, GuiPolicyMember};

use super::parsing::{string_at, values_from_container};

/// Protocols that are UDP-capable by design — when the config omits an
/// explicit `udp` flag for these, we assume `true` so the node card can
/// show an accurate UDP badge.
const UDP_BY_DEFAULT: &[&str] = &[
    "hysteria",
    "hysteria2",
    "tuic",
    "wireguard",
    "tailscale",
    "shadowsocks",
    "socks",
];

/// Extract proxy nodes from the active proxy config file content.
pub fn proxy_nodes_from_config(config_content: &Value) -> Vec<ConfigProxyNode> {
    let mut outbounds = config_content
        .get("outbounds")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // Canonical endpoints project outbound roles in Zero. Keep them available
    // to selectors and DNS detours even while disabled; admission stays kernel-owned.
    outbounds.extend(
        config_content
            .get("endpoints")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|endpoint| {
                endpoint
                    .pointer("/directions/outbound")
                    .and_then(Value::as_bool)
                    .unwrap_or(endpoint.get("directions").is_none())
            })
            .cloned(),
    );
    outbounds
        .iter()
        .filter_map(|node| {
            let tag = node.get("tag").and_then(|v| v.as_str())?;
            // Zero outbound format: {"tag":"...", "protocol":{"type":"shadowsocks", ...}}
            // Also support flat format: {"tag":"...", "type":"shadowsocks"}
            let protocol = resolve_outbound_protocol(node).to_string();
            let protocol_obj = node.get("protocol").and_then(|p| p.as_object());
            let endpoint = wireguard_endpoint(node);
            let tailscale_server = tailscale_display_server(node);
            Some(ConfigProxyNode {
                tag: tag.to_string(),
                protocol: protocol.clone(),
                is_selector: protocol.eq_ignore_ascii_case("selector"),
                server: protocol_obj
                    .and_then(|o| string_at_obj(o, &["server", "address", "host"]))
                    .or_else(|| string_at(node, &["server", "address", "host"]))
                    .or_else(|| endpoint.as_ref().map(|(host, _)| host.clone()))
                    .or(tailscale_server),
                port: protocol_obj
                    .and_then(|o| u16_at_obj(o, &["port"]))
                    .or_else(|| u16_at_value(node, &["port"]))
                    .or_else(|| endpoint.as_ref().map(|(_, port)| *port)),
                local_addresses: if protocol.eq_ignore_ascii_case("wireguard") {
                    node.get("protocol")
                        .filter(|value| value.is_object())
                        .unwrap_or(node)
                        .get("addresses")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .filter(|address| !address.trim().is_empty())
                        .map(str::to_owned)
                        .collect()
                } else {
                    Vec::new()
                },
                udp: resolve_udp(&protocol, protocol_obj, node),
                network: protocol_obj
                    .and_then(|o| string_at_obj(o, &["network", "transport"]))
                    .map(|n| n.to_lowercase()),
                tls: resolve_tls(protocol_obj, node),
                sni: protocol_obj
                    .and_then(|o| string_at_obj(o, &["sni", "server_name", "serverName"]))
                    .or_else(|| string_at(node, &["sni"])),
                cipher: protocol_obj
                    .and_then(|o| string_at_obj(o, &["cipher", "security", "method"]))
                    .or_else(|| string_at(node, &["cipher"])),
            })
        })
        .collect()
}

/// A single peer has one display endpoint. Multi-peer devices deliberately do
/// not present the first peer as the endpoint for the whole outbound. This is
/// a display projection only; key/endpoint validation remains kernel-owned.
fn wireguard_endpoint(node: &Value) -> Option<(String, u16)> {
    if resolve_outbound_protocol(node) != "wireguard" {
        return None;
    }
    let protocol = node
        .get("protocol")
        .filter(|p| p.is_object())
        .unwrap_or(node);
    let peers = protocol.get("peers")?.as_array()?;
    if peers.len() != 1 {
        return None;
    }
    let endpoint = peers[0].get("endpoint")?.as_str()?;
    let (host, port) = endpoint.rsplit_once(':')?;
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    if host.is_empty() {
        return None;
    }
    Some((host.to_owned(), port.parse().ok()?))
}

fn tailscale_display_server(node: &Value) -> Option<String> {
    if resolve_outbound_protocol(node) != "tailscale" {
        return None;
    }
    let protocol = node
        .get("protocol")
        .filter(|p| p.is_object())
        .unwrap_or(node);
    if let Some(hostname) = protocol
        .get("hostname")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(hostname.to_string());
    }
    let control_url = protocol
        .get("control_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://controlplane.tailscale.com");
    control_url
        .strip_prefix("https://")
        .or_else(|| control_url.strip_prefix("http://"))
        .and_then(|rest| rest.split('/').next())
        .filter(|host| !host.is_empty())
        .map(str::to_string)
}

/// Resolve the protocol name from an outbound definition.
///
/// Zero uses `{"protocol": {"type": "shadowsocks", ...}}` (nested object).
/// Also handles the flat format `{"type": "shadowsocks"}` and the
/// string shorthand `{"protocol": "shadowsocks"}`.
fn resolve_outbound_protocol(node: &Value) -> &str {
    // Nested: node.protocol.type
    node.get("protocol")
        .and_then(|p| p.get("type").and_then(|v| v.as_str()))
        // Flat: node.type
        .or_else(|| node.get("type").and_then(|v| v.as_str()))
        // String: node.protocol (as bare string)
        .or_else(|| node.get("protocol").and_then(|v| v.as_str()))
        .unwrap_or("unknown")
}

/// Resolve UDP support.  Honors an explicit `udp` field when present;
/// otherwise infers from the protocol name for UDP-native transports.
fn resolve_udp(
    protocol: &str,
    protocol_obj: Option<&serde_json::Map<String, Value>>,
    node: &Value,
) -> Option<bool> {
    if let Some(udp) = protocol_obj.and_then(|o| bool_at_obj(o, &["udp"])) {
        return Some(udp);
    }
    if let Some(udp) = bool_at_value(node, &["udp"]) {
        return Some(udp);
    }
    let proto_lower = protocol.to_ascii_lowercase();
    if UDP_BY_DEFAULT.iter().any(|p| proto_lower.contains(p)) {
        return Some(true);
    }
    None
}

/// Resolve TLS usage.  True when `tls` is explicitly enabled, or when
/// TLS-implying fields (`sni`, `alpn`, `insecure`) are present.
fn resolve_tls(
    protocol_obj: Option<&serde_json::Map<String, Value>>,
    node: &Value,
) -> Option<bool> {
    if let Some(tls) = protocol_obj.and_then(|o| bool_at_obj(o, &["tls", "tls_enabled"])) {
        return Some(tls);
    }
    if let Some(tls) = bool_at_value(node, &["tls"]) {
        return Some(tls);
    }
    let has_tls_marker = protocol_obj
        .map(|o| {
            o.contains_key("sni")
                || o.contains_key("alpn")
                || o.contains_key("insecure")
                || o.contains_key("cert")
        })
        .unwrap_or(false);
    if has_tls_marker {
        Some(true)
    } else {
        None
    }
}

// ── Local scalar extractors over `serde_json::Map` ──────────────────
// The shared `parsing::string_at` operates on `&Value`; these thin helpers
// read directly from a `Map` so we can dig into the nested `protocol` object.

fn string_at_obj(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_str).map(String::from))
}

fn u16_at_obj(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u16> {
    keys.iter().find_map(|k| {
        obj.get(*k).and_then(|v| {
            v.as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .or_else(|| v.as_str().and_then(|s| s.parse::<u16>().ok()))
        })
    })
}

fn u16_at_value(value: &Value, keys: &[&str]) -> Option<u16> {
    keys.iter().find_map(|k| {
        value.get(*k).and_then(|v| {
            v.as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .or_else(|| v.as_str().and_then(|s| s.parse::<u16>().ok()))
        })
    })
}

fn bool_at_obj(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<bool> {
    keys.iter().find_map(|k| {
        obj.get(*k).and_then(|v| {
            v.as_bool().or_else(|| {
                v.as_str()
                    .and_then(|s| match s.to_ascii_lowercase().as_str() {
                        "true" | "yes" | "1" => Some(true),
                        "false" | "no" | "0" => Some(false),
                        _ => None,
                    })
            })
        })
    })
}

fn bool_at_value(value: &Value, keys: &[&str]) -> Option<bool> {
    keys.iter().find_map(|k| {
        value.get(*k).and_then(|v| {
            v.as_bool().or_else(|| {
                v.as_str()
                    .and_then(|s| match s.to_ascii_lowercase().as_str() {
                        "true" | "yes" | "1" => Some(true),
                        "false" | "no" | "0" => Some(false),
                        _ => None,
                    })
            })
        })
    })
}

/// Extract policy groups from the active proxy config file content.
pub fn policy_groups_from_config(config_content: &Value) -> Vec<GuiPolicyGroup> {
    let outbound_kinds = outbound_kind_map(config_content);

    values_from_container(
        config_content,
        &[
            "outbound_groups",
            "outboundGroups",
            "policy_groups",
            "policyGroups",
            "policies",
            "proxy-groups",
            "proxy_groups",
            "groups",
        ],
    )
    .into_iter()
    .filter_map(|group| parse_config_policy_group(group, &outbound_kinds))
    .collect()
}

fn parse_config_policy_group(
    value: Value,
    outbound_kinds: &std::collections::HashMap<String, String>,
) -> Option<GuiPolicyGroup> {
    let tag = string_at(&value, &["tag", "name", "id", "policy_tag", "policyTag"])?;
    let selected = string_at(&value, &["selected", "current", "now", "target", "default"]);
    let members = parse_config_policy_members(&value, selected.as_deref(), outbound_kinds);

    Some(GuiPolicyGroup {
        scope: None,
        name: tag,
        kind: string_at(&value, &["type", "kind", "policy_kind", "policyKind"])
            .unwrap_or_else(|| "selector".to_string()),
        selected,
        outbounds: members,
        available: true,
        reason: None,
    })
}

fn parse_config_policy_members(
    value: &Value,
    selected: Option<&str>,
    outbound_kinds: &std::collections::HashMap<String, String>,
) -> Vec<GuiPolicyMember> {
    values_from_container(
        value,
        &[
            "members",
            "targets",
            "children",
            "outbounds",
            "proxies",
            "items",
        ],
    )
    .into_iter()
    .filter_map(|member| parse_config_policy_member(member, selected, outbound_kinds))
    .collect()
}

fn parse_config_policy_member(
    value: Value,
    selected: Option<&str>,
    outbound_kinds: &std::collections::HashMap<String, String>,
) -> Option<GuiPolicyMember> {
    let tag = match &value {
        Value::String(tag) => tag.clone(),
        other => string_at(
            other,
            &["tag", "target_tag", "targetTag", "name", "id", "target"],
        )?,
    };
    let kind = value
        .as_object()
        .and_then(|_| string_at(&value, &["kind", "type", "protocol"]))
        .or_else(|| outbound_kinds.get(&tag).cloned());

    Some(GuiPolicyMember {
        selected: selected.is_some_and(|selected| selected == tag),
        tag,
        kind,
        alive: None,
        delay_ms: None,
        last_checked_unix_ms: None,
        last_error: None,
        failure_kind: None,
    })
}

pub fn outbound_kind_map(value: &Value) -> std::collections::HashMap<String, String> {
    values_from_container(value, &["outbounds", "nodes", "proxies"])
        .into_iter()
        .filter_map(|outbound| {
            let tag = string_at(&outbound, &["tag", "name", "id"])?;
            let kind = resolve_outbound_protocol(&outbound).to_string();
            Some((tag, kind))
        })
        .collect()
}

#[cfg(test)]
#[path = "config_compatibility_tests.rs"]
mod compatibility_tests;
