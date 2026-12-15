//! Single host-owned read-only target catalog and endpoint impact inspector.
//!
//! Reuses the exact endpoint merge and per-config preference rules from
//! `compose.rs` and `user_endpoints.rs` so route actions, `route.final`,
//! DNS detours, policy groups, and diagnostics share one authoritative target
//! inventory scoped strictly to the requested `config_id`.
//!
//! Security boundary: never emits private keys or raw endpoint payloads.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::configuration::{compose, endpoint_dns, user_endpoints};
use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::ProxyConfig;
use crate::state::app_state::AppState;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TargetDirections {
    pub inbound: bool,
    pub outbound: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedTargetEntry {
    /// RouteActionConfig action kind: `"direct"`, `"reject"`, or `"route"`.
    pub kind: String,
    /// Stable native tag (e.g. `"direct"`, `"reject"`, `"Starters"`, `"Proxy"`, `"hk-1"`).
    pub tag: String,
    /// Human-readable display label.
    pub label: String,
    /// Target category: `"builtin"`, `"endpoint"`, `"group"`, `"outbound"`, or `"inbound"`.
    pub target_type: String,
    /// Origin: `"builtin"`, `"local_endpoint"`, or `"proxy_config"`.
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    pub enabled: bool,
    pub directions: TargetDirections,
    /// Usable as an outbound/egress exit (route action, route.final, DNS detour, policy group member).
    pub outbound_usable: bool,
    /// Usable as an inbound source (route `inbound` condition, diagnostics inbound selector).
    pub inbound_usable: bool,
    /// `"available"` | `"disabled"` | `"inbound_only"` | `"conflict"`.
    pub availability: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TargetConflict {
    pub tag: String,
    pub sources: Vec<String>,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigTargetCatalog {
    pub config_id: Option<String>,
    pub config_name: Option<String>,
    pub targets: Vec<UnifiedTargetEntry>,
    pub conflicts: Vec<TargetConflict>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointReferenceImpact {
    pub scope: String,
    pub config_id: Option<String>,
    pub config_name: String,
    pub location: String,
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointImpactReport {
    pub tag: String,
    pub references: Vec<EndpointReferenceImpact>,
}

fn effective_directions(row: &Value) -> TargetDirections {
    let directions = row.get("directions");
    let inbound = directions
        .and_then(|d| d.get("inbound"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let outbound = directions
        .and_then(|d| d.get("outbound"))
        .and_then(Value::as_bool)
        .unwrap_or(directions.is_none());
    TargetDirections { inbound, outbound }
}

fn endpoint_protocol(row: &Value) -> Option<String> {
    row.pointer("/protocol/type")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn build_endpoint_entry(
    row: &Value,
    source: &'static str,
    conflict_reason: Option<String>,
) -> Option<UnifiedTargetEntry> {
    let tag = row.get("tag").and_then(Value::as_str)?.trim().to_string();
    if tag.is_empty() {
        return None;
    }
    let protocol = endpoint_protocol(row);
    let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let directions = effective_directions(row);

    let (availability, reason) = if let Some(msg) = conflict_reason {
        ("conflict".to_string(), Some(msg))
    } else if !enabled {
        (
            "disabled".to_string(),
            Some("端点已停用；已有引用会保留并标注，重新启用后生效".to_string()),
        )
    } else if !directions.outbound {
        (
            "inbound_only".to_string(),
            Some("仅入站端点不可作为路由出口、route.final 或 DNS detour 目标".to_string()),
        )
    } else {
        ("available".to_string(), None)
    };

    let is_conflict = availability == "conflict";
    let outbound_usable = !is_conflict && enabled && directions.outbound;
    let inbound_usable = !is_conflict && enabled && directions.inbound;

    let origin_suffix = if source == "local_endpoint" {
        "本地"
    } else {
        "配置"
    };
    let status_suffix = match availability.as_str() {
        "conflict" => " · 名称冲突",
        "disabled" => " · 已停用",
        "inbound_only" => " · 仅入站",
        _ => "",
    };
    let label = format!("端点 · {tag}（{origin_suffix}{status_suffix}）");

    Some(UnifiedTargetEntry {
        kind: "route".to_string(),
        tag,
        label,
        target_type: "endpoint".to_string(),
        source: source.to_string(),
        protocol,
        enabled,
        directions,
        outbound_usable,
        inbound_usable,
        availability,
        reason,
    })
}

/// Build a read-only unified target catalog scoped strictly to `proxy_config`
/// plus client-owned `app.user_endpoints`.
pub fn catalog_for_config(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> ConfigTargetCatalog {
    let mut targets = vec![
        UnifiedTargetEntry {
            kind: "direct".to_string(),
            tag: "direct".to_string(),
            label: "直连 (direct)".to_string(),
            target_type: "builtin".to_string(),
            source: "builtin".to_string(),
            protocol: None,
            enabled: true,
            directions: TargetDirections {
                inbound: false,
                outbound: true,
            },
            outbound_usable: true,
            inbound_usable: false,
            availability: "available".to_string(),
            reason: None,
        },
        UnifiedTargetEntry {
            kind: "reject".to_string(),
            tag: "reject".to_string(),
            label: "拒绝 (reject)".to_string(),
            target_type: "builtin".to_string(),
            source: "builtin".to_string(),
            protocol: None,
            enabled: true,
            directions: TargetDirections {
                inbound: false,
                outbound: true,
            },
            outbound_usable: true,
            inbound_usable: false,
            availability: "available".to_string(),
            reason: None,
        },
    ];

    let mut conflicts: Vec<TargetConflict> = Vec::new();
    let mut non_endpoint_tags: BTreeMap<String, &'static str> = BTreeMap::new();

    // Clone only the target config content (never borrow active config) and apply
    // this config's endpoint preferences so enabled/directions match compose.rs.
    let mut config_content = proxy_config.and_then(|c| c.content.clone());
    if let (Some(content), Some(cfg)) = (config_content.as_mut(), proxy_config) {
        let _ = compose::apply_endpoint_preferences(content, &cfg.endpoint_preferences);
    }

    if let Some(root) = config_content.as_ref().and_then(Value::as_object) {
        for (section, label) in [
            ("inbounds", "inbounds"),
            ("outbounds", "outbounds"),
            ("outbound_groups", "outbound_groups"),
        ] {
            if let Some(items) = root.get(section).and_then(Value::as_array) {
                for item in items {
                    if let Some(tag) = item.get("tag").and_then(Value::as_str).map(str::trim) {
                        if !tag.is_empty() {
                            non_endpoint_tags.entry(tag.to_string()).or_insert(label);
                        }
                    }
                }
            }
        }
    }

    // Collect proxy-config declared endpoints (with per-config preferences already applied).
    let mut config_endpoints: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(items) = config_content
        .as_ref()
        .and_then(|c| c.get("endpoints"))
        .and_then(Value::as_array)
    {
        for item in items {
            if let Some(tag) = item.get("tag").and_then(Value::as_str).map(str::trim) {
                if !tag.is_empty() {
                    config_endpoints
                        .entry(tag.to_string())
                        .or_insert_with(|| item.clone());
                }
            }
        }
    }

    // Collect local user endpoints and reconcile conflicts with proxy-config declarations.
    let mut local_entries: Vec<UnifiedTargetEntry> = Vec::new();
    let mut handled_config_endpoint_tags: BTreeSet<String> = BTreeSet::new();
    let mut conflicted_tags: BTreeSet<String> = BTreeSet::new();

    for raw_local in &app.user_endpoints {
        let Some(tag) = raw_local
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let normalized_local = endpoint_dns::kernel_endpoint(raw_local);
        let mut conflict_msg: Option<String> = None;

        if let Some(section) = non_endpoint_tags.get(tag) {
            let msg = format!("本地端点「{tag}」与配置内的 {section} 同名冲突，请重命名本地端点");
            conflicts.push(TargetConflict {
                tag: tag.to_string(),
                sources: vec!["local_endpoint".to_string(), (*section).to_string()],
                message: msg.clone(),
            });
            conflict_msg = Some(msg);
            conflicted_tags.insert(tag.to_string());
        } else if let Some(cfg_ep) = config_endpoints.get(tag) {
            if user_endpoints::same_definition(cfg_ep, &normalized_local) {
                // Identical definition coalesces cleanly just like user_endpoints::merge.
                handled_config_endpoint_tags.insert(tag.to_string());
            } else {
                let msg = format!("本地端点「{tag}」与配置内端点同名且定义不同，请重命名避免冲突");
                conflicts.push(TargetConflict {
                    tag: tag.to_string(),
                    sources: vec!["local_endpoint".to_string(), "proxy_config".to_string()],
                    message: msg.clone(),
                });
                conflict_msg = Some(msg);
                conflicted_tags.insert(tag.to_string());
                handled_config_endpoint_tags.insert(tag.to_string());
            }
        }

        if let Some(entry) = build_endpoint_entry(raw_local, "local_endpoint", conflict_msg) {
            local_entries.push(entry);
        }
    }
    local_entries.sort_by(|a, b| a.tag.cmp(&b.tag));

    let mut proxy_endpoint_entries: Vec<UnifiedTargetEntry> = Vec::new();
    for (tag, ep) in &config_endpoints {
        if handled_config_endpoint_tags.contains(tag) {
            continue;
        }
        let conflict_msg = non_endpoint_tags
            .get(tag)
            .map(|section| format!("配置端点「{tag}」与 {section} 同名冲突"));
        if let Some(msg) = &conflict_msg {
            conflicts.push(TargetConflict {
                tag: tag.clone(),
                sources: vec![
                    "proxy_config".to_string(),
                    non_endpoint_tags[tag].to_string(),
                ],
                message: msg.clone(),
            });
            conflicted_tags.insert(tag.clone());
        }
        if let Some(entry) = build_endpoint_entry(ep, "proxy_config", conflict_msg) {
            proxy_endpoint_entries.push(entry);
        }
    }
    proxy_endpoint_entries.sort_by(|a, b| a.tag.cmp(&b.tag));

    // Order: builtins -> local endpoints -> proxy config endpoints -> groups -> outbounds.
    let mut seen_tags: BTreeSet<String> =
        BTreeSet::from(["direct".to_string(), "reject".to_string()]);
    for entry in local_entries.into_iter().chain(proxy_endpoint_entries) {
        if seen_tags.insert(entry.tag.clone()) {
            targets.push(entry);
        }
    }

    if let Some(root) = config_content.as_ref().and_then(Value::as_object) {
        // Policy groups
        if let Some(groups) = root.get("outbound_groups").and_then(Value::as_array) {
            for item in groups {
                let Some(tag) = item
                    .get("tag")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if !seen_tags.insert(tag.to_string()) {
                    continue;
                }
                let group_type = item
                    .get("type")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let is_conflict = conflicted_tags.contains(tag);
                targets.push(UnifiedTargetEntry {
                    kind: "route".to_string(),
                    tag: tag.to_string(),
                    label: format!("策略组 · {tag}"),
                    target_type: "group".to_string(),
                    source: "proxy_config".to_string(),
                    protocol: group_type,
                    enabled: true,
                    directions: TargetDirections {
                        inbound: false,
                        outbound: true,
                    },
                    outbound_usable: !is_conflict,
                    inbound_usable: false,
                    availability: if is_conflict {
                        "conflict".to_string()
                    } else {
                        "available".to_string()
                    },
                    reason: is_conflict.then(|| format!("策略组「{tag}」与本地端点同名冲突")),
                });
            }
        }

        // Outbound nodes
        if let Some(outbounds) = root.get("outbounds").and_then(Value::as_array) {
            for item in outbounds {
                let Some(tag) = item
                    .get("tag")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if tag == "direct" || tag == "reject" || !seen_tags.insert(tag.to_string()) {
                    continue;
                }
                let protocol = endpoint_protocol(item);
                let is_conflict = conflicted_tags.contains(tag);
                let label = match protocol.as_deref() {
                    Some(proto) => format!("出站 · {tag} ({proto})"),
                    None => format!("出站 · {tag}"),
                };
                targets.push(UnifiedTargetEntry {
                    kind: "route".to_string(),
                    tag: tag.to_string(),
                    label,
                    target_type: "outbound".to_string(),
                    source: "proxy_config".to_string(),
                    protocol,
                    enabled: true,
                    directions: TargetDirections {
                        inbound: false,
                        outbound: true,
                    },
                    outbound_usable: !is_conflict,
                    inbound_usable: false,
                    availability: if is_conflict {
                        "conflict".to_string()
                    } else {
                        "available".to_string()
                    },
                    reason: is_conflict.then(|| format!("出站「{tag}」与本地端点同名冲突")),
                });
            }
        }
    }

    ConfigTargetCatalog {
        config_id: proxy_config.map(|c| c.id.clone()),
        config_name: proxy_config.map(|c| c.name.clone()),
        targets,
        conflicts,
    }
}

/// Resolve the unified target catalog for an explicit `config_id` (or the active
/// config when `config_id` is `None`). Never falls back to the active config when
/// a non-existent explicit `config_id` is requested.
pub fn catalog_for_state(
    state: &AppState,
    config_id: Option<&str>,
) -> AppResult<ConfigTargetCatalog> {
    let app = state.get_app_config()?;
    let target_config = match config_id {
        Some(id) => Some(
            state
                .get_proxy_config(id)?
                .ok_or_else(|| AppError::not_found("proxy_config", id.to_string()))?,
        ),
        None => state.get_active_proxy_config()?,
    };
    Ok(catalog_for_config(&app, target_config.as_ref()))
}

/// Inspect every persisted reference to `endpoint_tag` across `AppConfig.dns`
/// and all `ProxyConfig` entries before disabling, deleting, or renaming an
/// endpoint. Never mutates or rewrites references.
pub fn inspect_endpoint_impact(
    state: &AppState,
    endpoint_tag: &str,
) -> AppResult<EndpointImpactReport> {
    let tag = endpoint_tag.trim();
    if tag.is_empty() {
        return Err(AppError::invalid_argument("端点名称不能为空"));
    }
    let app = state.get_app_config()?;
    let configs = state.get_proxy_configs()?;
    Ok(collect_endpoint_impact(&app, &configs, tag))
}

pub fn collect_endpoint_impact(
    app: &AppConfig,
    configs: &[ProxyConfig],
    tag: &str,
) -> EndpointImpactReport {
    let mut references = Vec::new();

    // 1. Client default DNS (`AppConfig.dns`)
    for (server_name, server) in &app.dns.servers {
        let detour = match server {
            crate::models::dns_config::ClientDnsServer::Udp { detour, .. }
            | crate::models::dns_config::ClientDnsServer::Doh { detour, .. }
            | crate::models::dns_config::ClientDnsServer::Dot { detour, .. }
            | crate::models::dns_config::ClientDnsServer::Doq { detour, .. } => {
                detour.as_deref().map(str::trim)
            }
            crate::models::dns_config::ClientDnsServer::System { .. } => None,
        };
        if detour == Some(tag) {
            references.push(EndpointReferenceImpact {
                scope: "app_config".to_string(),
                config_id: None,
                config_name: "客户端默认 DNS".to_string(),
                location: format!("dns.servers.{server_name}.detour"),
                summary: format!("客户端默认 DNS 服务器「{server_name}」通过「{tag}」转发"),
            });
        }
    }

    // 1b. Client custom route rules (`AppConfig.user_route_rules`)
    for (idx, row) in app.user_route_rules.iter().enumerate() {
        if row.rule.pointer("/action/type").and_then(Value::as_str) == Some("route")
            && row.rule.pointer("/action/outbound").and_then(Value::as_str) == Some(tag)
        {
            references.push(EndpointReferenceImpact {
                scope: "app_config".to_string(),
                config_id: None,
                config_name: "客户端自定义路由".to_string(),
                location: format!("user_route_rules[{}].action", idx + 1),
                summary: format!(
                    "客户端自定义路由规则 #{}（{}）指向「{}」",
                    idx + 1,
                    if row.enabled {
                        "已启用"
                    } else {
                        "已停用"
                    },
                    tag
                ),
            });
        }
    }

    // 2. Every ProxyConfig (route.rules, route.final, runtime.dns, outbound_groups)
    for cfg in configs {
        let Some(content) = cfg.content.as_ref() else {
            continue;
        };
        if let Some(rules) = content.pointer("/route/rules").and_then(Value::as_array) {
            for (idx, rule) in rules.iter().enumerate() {
                if rule.pointer("/action/type").and_then(Value::as_str) == Some("route")
                    && rule.pointer("/action/outbound").and_then(Value::as_str) == Some(tag)
                {
                    let disabled = rule
                        .get("disabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    references.push(EndpointReferenceImpact {
                        scope: "proxy_config".to_string(),
                        config_id: Some(cfg.id.clone()),
                        config_name: cfg.name.clone(),
                        location: format!("route.rules[{}]", idx),
                        summary: format!(
                            "配置「{}」第 {} 条路由规则{}指向「{}」",
                            cfg.name,
                            idx + 1,
                            if disabled { "（已停用）" } else { "" },
                            tag
                        ),
                    });
                }
            }
        }
        if content.pointer("/route/final/type").and_then(Value::as_str) == Some("route")
            && content
                .pointer("/route/final/outbound")
                .and_then(Value::as_str)
                == Some(tag)
        {
            references.push(EndpointReferenceImpact {
                scope: "proxy_config".to_string(),
                config_id: Some(cfg.id.clone()),
                config_name: cfg.name.clone(),
                location: "route.final".to_string(),
                summary: format!("配置「{}」默认出口 (route.final) 指向「{}」", cfg.name, tag),
            });
        }
        if let Some(servers) = content
            .pointer("/runtime/dns/servers")
            .and_then(Value::as_object)
        {
            for (server_name, server) in servers {
                if server.get("detour").and_then(Value::as_str).map(str::trim) == Some(tag) {
                    references.push(EndpointReferenceImpact {
                        scope: "proxy_config".to_string(),
                        config_id: Some(cfg.id.clone()),
                        config_name: cfg.name.clone(),
                        location: format!("runtime.dns.servers.{server_name}.detour"),
                        summary: format!(
                            "配置「{}」DNS 服务器「{}」通过「{}」转发",
                            cfg.name, server_name, tag
                        ),
                    });
                }
            }
        }
        if let Some(groups) = content.get("outbound_groups").and_then(Value::as_array) {
            for group in groups {
                let group_tag = group
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or("未命名策略组");
                let has_member = group
                    .get("outbounds")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|m| m.as_str() == Some(tag)));
                if has_member {
                    references.push(EndpointReferenceImpact {
                        scope: "proxy_config".to_string(),
                        config_id: Some(cfg.id.clone()),
                        config_name: cfg.name.clone(),
                        location: format!("outbound_groups.{group_tag}"),
                        summary: format!(
                            "配置「{}」策略组「{}」包含成员「{}」",
                            cfg.name, group_tag, tag
                        ),
                    });
                }
            }
        }
    }

    EndpointImpactReport {
        tag: tag.to_string(),
        references,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::proxy_config::{EndpointDirections, EndpointPreference};
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::json;

    fn wg_endpoint(tag: &str, enabled: bool, inbound: bool, outbound: bool, key_byte: u8) -> Value {
        json!({
            "tag": tag,
            "enabled": enabled,
            "directions": { "inbound": inbound, "outbound": outbound },
            "protocol": {
                "type": "wireguard",
                "private_key": STANDARD.encode([key_byte; 32]),
                "addresses": ["10.10.0.2/32"],
                "peers": [{
                    "public_key": STANDARD.encode([key_byte.wrapping_add(1); 32]),
                    "endpoint": "198.51.100.1:51820",
                    "allowed_ips": ["192.168.1.0/24"]
                }]
            }
        })
    }

    fn proxy_cfg(id: &str, name: &str, content: Value) -> ProxyConfig {
        ProxyConfig {
            id: id.to_string(),
            name: name.to_string(),
            position: 0,
            content: Some(content),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    #[test]
    fn merges_local_and_config_endpoints_filters_inbound_only_flags_disabled_and_conflicts_without_leaking_keys(
    ) {
        let secret_key = STANDARD.encode([42u8; 32]);
        let mut app = AppConfig::default();
        app.user_endpoints = vec![
            wg_endpoint("Starters", true, false, true, 42),
            wg_endpoint("Listen-local", true, true, false, 43),
            wg_endpoint("Shared-conflict", true, false, true, 44),
        ];

        let mut cfg = proxy_cfg(
            "dog-sub",
            "dog-sub",
            json!({
                "endpoints": [
                    wg_endpoint("Cfg-disabled", true, false, true, 50),
                    wg_endpoint("Shared-conflict", true, false, true, 51),
                ],
                "outbound_groups": [
                    { "tag": "Proxy", "type": "selector", "outbounds": ["hk-1"] }
                ],
                "outbounds": [
                    { "tag": "direct", "protocol": { "type": "direct" } },
                    { "tag": "hk-1", "protocol": { "type": "vless" } }
                ],
                "route": { "rules": [], "final": { "type": "route", "outbound": "Proxy" } }
            }),
        );
        // Per-config preference disables Cfg-disabled
        cfg.endpoint_preferences.insert(
            "Cfg-disabled".to_string(),
            EndpointPreference {
                protocol: "wireguard".to_string(),
                enabled: Some(false),
                directions: Some(EndpointDirections {
                    inbound: Some(false),
                    outbound: Some(true),
                }),
            },
        );

        let catalog = catalog_for_config(&app, Some(&cfg));

        // Security: never serialize private keys into catalog
        let serialized = serde_json::to_string(&catalog).unwrap();
        assert!(!serialized.contains(&secret_key));
        assert!(!serialized.contains("private_key"));

        // Builtins match Zero RouteActionConfig ("direct" and "reject")
        assert_eq!(catalog.targets[0].kind, "direct");
        assert_eq!(catalog.targets[0].tag, "direct");
        assert_eq!(catalog.targets[1].kind, "reject");
        assert_eq!(catalog.targets[1].tag, "reject");

        let by_tag = |t: &str| catalog.targets.iter().find(|e| e.tag == t).unwrap();

        let starters = by_tag("Starters");
        assert_eq!(starters.source, "local_endpoint");
        assert_eq!(starters.target_type, "endpoint");
        assert!(starters.outbound_usable);
        assert!(!starters.inbound_usable);
        assert_eq!(starters.availability, "available");

        let listen_only = by_tag("Listen-local");
        assert!(!listen_only.outbound_usable);
        assert!(listen_only.inbound_usable);
        assert_eq!(listen_only.availability, "inbound_only");

        let cfg_disabled = by_tag("Cfg-disabled");
        assert_eq!(cfg_disabled.source, "proxy_config");
        assert!(!cfg_disabled.enabled);
        assert!(!cfg_disabled.outbound_usable);
        assert_eq!(cfg_disabled.availability, "disabled");

        let conflict = by_tag("Shared-conflict");
        assert!(!conflict.outbound_usable);
        assert_eq!(conflict.availability, "conflict");
        assert_eq!(catalog.conflicts.len(), 1);
        assert_eq!(catalog.conflicts[0].tag, "Shared-conflict");
    }

    #[test]
    fn inactive_config_never_borrows_active_config_targets() {
        let mut app = AppConfig::default();
        app.active_proxy_config_id = Some("active".to_string());
        app.user_endpoints = vec![wg_endpoint("Starters", true, false, true, 10)];

        let inactive = proxy_cfg(
            "inactive",
            "Inactive",
            json!({
                "outbounds": [{ "tag": "inactive-node", "protocol": { "type": "socks5" } }],
                "outbound_groups": []
            }),
        );

        let catalog = catalog_for_config(&app, Some(&inactive));
        assert_eq!(catalog.config_id.as_deref(), Some("inactive"));
        assert!(catalog.targets.iter().any(|t| t.tag == "Starters"));
        assert!(catalog.targets.iter().any(|t| t.tag == "inactive-node"));
        assert!(!catalog.targets.iter().any(|t| t.tag == "active-only-node"));
    }

    #[test]
    fn endpoint_impact_report_lists_all_references_without_mutating() {
        let mut app = AppConfig::default();
        app.dns.servers.insert(
            "office".to_string(),
            crate::models::dns_config::ClientDnsServer::Udp {
                host: "192.168.1.180".to_string(),
                port: 53,
                bootstrap: Vec::new(),
                detour: Some("Starters".to_string()),
                extra: BTreeMap::new(),
            },
        );
        let cfg = proxy_cfg(
            "dog-sub",
            "dog-sub",
            json!({
                "outbound_groups": [{ "tag": "OfficeGroup", "type": "selector", "outbounds": ["Starters"] }],
                "route": {
                    "rules": [{ "condition": { "type": "domain", "values": ["corp.internal"] }, "action": { "type": "route", "outbound": "Starters" } }],
                    "final": { "type": "route", "outbound": "Starters" }
                },
                "runtime": {
                    "dns": {
                        "servers": { "corp": { "type": "udp", "host": "192.168.1.180", "port": 53, "detour": "Starters" } },
                        "default_server": "corp"
                    }
                }
            }),
        );

        let report = collect_endpoint_impact(&app, &[cfg], "Starters");
        assert_eq!(report.references.len(), 5);
        assert!(report
            .references
            .iter()
            .any(|r| r.location == "dns.servers.office.detour"));
        assert!(report
            .references
            .iter()
            .any(|r| r.location == "route.rules[0]"));
        assert!(report
            .references
            .iter()
            .any(|r| r.location == "route.final"));
        assert!(report
            .references
            .iter()
            .any(|r| r.location == "runtime.dns.servers.corp.detour"));
        assert!(report
            .references
            .iter()
            .any(|r| r.location == "outbound_groups.OfficeGroup"));
    }

    #[test]
    fn tailscale_local_endpoint_appears_in_catalog_without_leaking_auth_key() {
        let mut app = AppConfig::default();
        app.user_endpoints = vec![json!({
            "tag": "ts-home",
            "enabled": true,
            "directions": { "inbound": true, "outbound": true },
            "protocol": {
                "type": "tailscale",
                "control_url": "https://controlplane.tailscale.com",
                "auth_key": "tskey-auth-super-secret-value",
                "hostname": "my-desktop",
                "ephemeral": true
            }
        })];
        let cfg = proxy_cfg("dog-sub", "dog-sub", json!({ "outbounds": [] }));
        let catalog = catalog_for_config(&app, Some(&cfg));
        let ts = catalog
            .targets
            .iter()
            .find(|t| t.tag == "ts-home")
            .expect("tailscale local endpoint present");
        assert_eq!(ts.protocol.as_deref(), Some("tailscale"));
        assert_eq!(ts.source, "local_endpoint");
        assert!(ts.outbound_usable);
        assert!(ts.inbound_usable);
        let serialized = serde_json::to_string(&catalog).unwrap();
        assert!(!serialized.contains("tskey-auth-super-secret-value"));
    }
}
