//! DNS reconciliation and detour resolution for final runtime config composition.

use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::errors::{AppError, AppResult};
use crate::models::dns_config::{ClientDnsConfig, CLIENT_DNS_DETOUR_ROUTE_FINAL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DnsOwner {
    Profile,
    Client,
    Disabled,
}

pub(crate) fn choose_owner(
    has_profile_dns: bool,
    prefer_profile: bool,
    prefer_client: bool,
    client_disabled: bool,
) -> DnsOwner {
    if has_profile_dns && (!prefer_client || prefer_profile) {
        DnsOwner::Profile
    } else if client_disabled {
        DnsOwner::Disabled
    } else {
        DnsOwner::Client
    }
}

/// Ensure `/runtime/dns` is populated without conflict:
/// - If the proxy configuration already declares `/runtime/dns`, preserve it
///   and resolve any `detour: "__route_final__"` placeholders.
/// - Otherwise inject the client's `AppConfig.dns` and resolve detours.
pub(crate) fn reconcile_dns(config: &mut Value, client_dns: &ClientDnsConfig) -> AppResult<()> {
    let existing = config.pointer("/runtime/dns").cloned();
    let mut resolved = match existing {
        Some(dns) if !dns.is_null() => dns,
        _ => serde_json::to_value(client_dns).map_err(|error| {
            AppError::internal(format!("failed to serialize client DNS config: {error}"))
        })?,
    };
    resolve_dns_detours(config, &mut resolved)?;
    validate_kernel_dns_shape(&resolved)?;

    let root = config
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("proxy config must be a JSON object"))?;
    let runtime = root
        .entry("runtime".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let runtime = runtime
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("runtime must be a JSON object"))?;
    runtime.insert("dns".to_string(), resolved);
    Ok(())
}

pub(crate) fn validate_kernel_dns_shape(dns: &Value) -> AppResult<()> {
    serde_json::from_value::<zero_config::DnsConfig>(dns.clone()).map_err(|_| AppError {
        code: "invalid_argument",
        message: "DNS 配置包含内核不支持的字段或值。请修正 DNS 配置后重试。".into(),
        details: Some(serde_json::json!({
            "field": "runtime.dns",
            "reason": "kernel_dns_schema",
        })),
    })?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RouteFinalDnsDetour {
    Direct,
    Outbound(String),
}

pub(crate) fn resolve_dns_detours(config: &Value, dns: &mut Value) -> AppResult<()> {
    let route_targets = route_target_tags(config);
    let servers = dns
        .get_mut("servers")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| AppError::invalid_argument("DNS servers must be a JSON object"))?;
    let follows_route_final = servers.values().any(|server| {
        server.get("detour").and_then(Value::as_str) == Some(CLIENT_DNS_DETOUR_ROUTE_FINAL)
    });
    let route_final = follows_route_final
        .then(|| route_final_dns_detour(config, &route_targets))
        .transpose()?;

    for (name, server) in servers {
        let Some(server) = server.as_object_mut() else {
            return Err(AppError::invalid_argument(format!(
                "DNS server `{name}` must be a JSON object"
            )));
        };
        let Some(detour) = server
            .get("detour")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(str::to_owned)
        else {
            continue;
        };
        if detour.is_empty() {
            return Err(AppError::invalid_argument(format!(
                "DNS server `{name}` has an empty detour"
            )));
        }
        if detour == CLIENT_DNS_DETOUR_ROUTE_FINAL {
            match route_final.as_ref().expect("route.final was resolved") {
                RouteFinalDnsDetour::Direct => {
                    server.remove("detour");
                }
                RouteFinalDnsDetour::Outbound(tag) => {
                    server.insert("detour".to_string(), Value::String(tag.clone()));
                }
            }
        } else if !route_targets.contains(&detour) {
            return Err(AppError::invalid_argument(format!(
                "DNS server `{name}` references undefined detour `{detour}` in the target proxy config"
            )));
        }
    }
    Ok(())
}

fn route_target_tags(config: &Value) -> HashSet<String> {
    let mut targets = HashSet::from(["direct".to_owned(), "block".to_owned()]);
    targets.extend(
        ["outbounds", "outbound_groups"]
            .into_iter()
            .filter_map(|key| config.get(key).and_then(Value::as_array))
            .flatten()
            .filter_map(|target| target.get("tag").and_then(Value::as_str))
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned),
    );
    targets.extend(
        config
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
            .filter_map(|endpoint| endpoint.get("tag").and_then(Value::as_str))
            .map(str::to_owned),
    );
    targets
}

fn route_final_dns_detour(
    config: &Value,
    route_targets: &HashSet<String>,
) -> AppResult<RouteFinalDnsDetour> {
    let final_route = config
        .pointer("/route/final")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            AppError::invalid_argument(
                "DNS detour follows route.final, but the target proxy config has no route.final",
            )
        })?;
    match final_route.get("type").and_then(Value::as_str) {
        Some("direct") => Ok(RouteFinalDnsDetour::Direct),
        Some("route") => {
            let outbound = final_route
                .get("outbound")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .ok_or_else(|| {
                    AppError::invalid_argument(
                        "target proxy config route.final requires a non-empty outbound",
                    )
                })?;
            if !route_targets.contains(outbound) {
                return Err(AppError::invalid_argument(format!(
                    "target proxy config route.final references undefined outbound `{outbound}`"
                )));
            }
            Ok(RouteFinalDnsDetour::Outbound(outbound.to_owned()))
        }
        Some(kind) => Err(AppError::invalid_argument(format!(
            "DNS detour cannot follow target proxy config route.final of type `{kind}`"
        ))),
        None => Err(AppError::invalid_argument(
            "target proxy config route.final requires a type",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn off_and_inheritance_are_distinct_and_profile_preference_keeps_source_dns() {
        use DnsOwner::{Client, Disabled, Profile};
        assert_eq!(choose_owner(false, false, true, false), Client);
        assert_eq!(choose_owner(false, true, true, true), Disabled);
        assert_eq!(choose_owner(true, true, true, true), Profile);
        assert_eq!(choose_owner(true, false, true, true), Disabled);
        assert_eq!(choose_owner(true, false, false, false), Profile);
        assert_eq!(choose_owner(true, false, true, false), Client);
    }

    #[test]
    fn native_dns_schema_does_not_silently_strip_the_rejected_cache_key() {
        let mut dns = serde_json::to_value(ClientDnsConfig::recommended_default()).unwrap();
        dns["cache"] = json!({"max_entries":256,"enabled":false});
        let error = validate_kernel_dns_shape(&dns).unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert_eq!(error.details.unwrap()["reason"], "kernel_dns_schema");
        assert_eq!(dns["cache"]["enabled"], false);
        dns["cache"].as_object_mut().unwrap().remove("enabled");
        validate_kernel_dns_shape(&dns).unwrap();
    }

    #[test]
    fn profile_dns_wins_without_mutating_the_client_default() {
        let client = ClientDnsConfig::recommended_default();
        let saved_client = client.clone();
        let mut config = json!({"runtime": {"dns": {
            "servers": {"profile": {"type": "udp", "host": "192.0.2.53"}},
            "default_server": "profile"
        }}});
        let profile_dns = config.pointer("/runtime/dns").cloned();
        reconcile_dns(&mut config, &client).unwrap();
        assert_eq!(config.pointer("/runtime/dns"), profile_dns.as_ref());
        assert_eq!(client, saved_client);
    }

    #[test]
    fn absent_or_null_profile_dns_inherits_and_is_not_an_off_state() {
        let client = ClientDnsConfig::recommended_default();
        for mut config in [
            json!({"route":{"final":{"type":"direct"}}}),
            json!({"route":{"final":{"type":"direct"}},"runtime":{"dns":null}}),
        ] {
            reconcile_dns(&mut config, &client).unwrap();
            assert_eq!(
                config.pointer("/runtime/dns/default_server"),
                Some(&json!(client.default_server)),
            );
            assert!(config.pointer("/runtime/dns/servers").unwrap().is_object());
        }
    }

    #[test]
    fn declared_but_invalid_profile_dns_is_rejected_not_silently_replaced() {
        let mut config = json!({"runtime":{"dns":{"servers":[]}}});
        let before = config.clone();
        let error =
            reconcile_dns(&mut config, &ClientDnsConfig::recommended_default()).unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert_eq!(config, before);
    }
}
