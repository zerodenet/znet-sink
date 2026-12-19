//! Single, pure, deterministic final runtime configuration generator.
//!
//! Takes the singleton `AppConfig`, the active `ProxyConfig`, and the data
//! directory containing verified content-addressed rule artifacts, and produces
//! a complete `RuntimeConfigBundle` (Zero kernel JSON, TUN start parameters,
//! and OS system-proxy parameters).
//!
//! Invariants:
//! - Deterministic: identical inputs always produce identical output.
//! - Pure: never mutates `ProxyConfig` or `AppConfig` persisted business data.
//! - Complete: strips GUI-only fields, injects managed core log sink, resolves
//!   all content-addressed `.zrs` paths, applies selections, merges client user
//!   endpoints, reconciles DNS, and validates route integrity in ONE place.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::configuration::{
    dns, endpoint_dns, endpoint_policy, hosts, route_integrity, user_endpoints,
};
use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::{EndpointPreference, ProxyConfig, ProxyRuleSet};
use crate::models::route_editor::RouteRuleRow;
use crate::models::rule_set::UserRuleSet;
use crate::services::{bypass, rule_artifact, user_rules};

#[derive(Clone, Debug, PartialEq)]
pub struct SystemProxyParams {
    pub host: String,
    pub port: u16,
    pub bypass: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeConfigBundle {
    pub kernel_config: Value,
    pub tun_params: Value,
    pub system_proxy: SystemProxyParams,
}

/// Pure single entry point for generating the final Zero runtime configuration.
pub fn build_runtime_config(
    app: &AppConfig,
    proxy_config: &ProxyConfig,
    data_dir: &Path,
    managed_log_path: Option<&Path>,
) -> AppResult<RuntimeConfigBundle> {
    crate::services::proxy_config::require_routing_ready(proxy_config)?;
    let raw = proxy_config.content.as_ref().ok_or_else(|| {
        AppError::invalid_argument(format!(
            "proxy config '{}' has no content yet; update or edit it first",
            proxy_config.name
        ))
    })?;
    if !raw.is_object() {
        return Err(AppError::invalid_argument(
            "proxy config content must be a JSON object",
        ));
    }

    let mut config = raw.clone();
    let preserve_rules = proxy_config.preserve_rules != Some(false);
    if !preserve_rules {
        crate::services::proxy_config::subscription_options::strip_imported_route_rules(
            &mut config,
        );
    }

    // 1. Merge client-maintained user endpoints (e.g., WireGuard/Tailscale)
    //    alongside the proxy configuration's own endpoints, then apply per-config
    //    endpoint preferences.
    let effective_endpoints = endpoint_policy::effective_user_endpoints(app, Some(proxy_config));
    user_endpoints::merge(&mut config, &app.user_endpoints)?;
    super::endpoint_state::apply(&mut config, &app.user_endpoints, data_dir)?;
    apply_endpoint_preferences(&mut config, &proxy_config.endpoint_preferences)?;

    // 2. Ensure a local proxy inbound exists and extract effective listener.
    let (proxy_host, proxy_port) = ensure_local_inbound(&mut config, app)?;
    let (sniff, override_destination) = resolve_tun_sniff(&app.system_proxy.tun, Some(raw));
    apply_listener_sniff(&mut config, sniff, override_destination);

    // 3. Remove `/runtime/tun` from Zero JSON (TUN is managed via `tun.start` IPC).
    strip_runtime_tun(&mut config);

    // 4. Compose base DNS, endpoint projections and static hosts.
    compose_dns_layers(&mut config, app, Some(proxy_config), &effective_endpoints)?;

    // 5. Fill default url_test and UDP idle timeout only where absent.
    apply_runtime_defaults(&mut config, app);

    // 6. Apply saved selector choices from `ProxyConfig.selections`.
    apply_selections(&mut config, &proxy_config.selections)?;

    // 7. Materialize verified content-addressed `.zrs` paths into `/route/rule_sets`.
    materialize_rule_sets(
        &mut config,
        if preserve_rules {
            &proxy_config.rule_sets
        } else {
            &[]
        },
        &app.user_rule_sets,
        &app.user_route_rules,
        data_dir,
    )?;

    // 7b. Exclude rules marked disabled in the direct route editor, layer active
    //     client custom route rules (before_profile / after_profile), and
    //     finally prepend active endpoint-owned capture CIDR routes.
    //     Effective priority:
    //       endpoint-derived -> client before_profile -> profile -> client after_profile -> final.
    crate::configuration::route_editor::strip_disabled_rules_for_runtime(&mut config);
    user_rules::apply_user_route_rules(&mut config, app)?;
    endpoint_policy::apply_routes(&mut config, &effective_endpoints)?;

    // 8. Validate route & DNS rule_set reference integrity.
    route_integrity::validate(&config)?;

    // 9. Strip GUI-only metadata and inject managed core log sink uniformly.
    let mut kernel_config = strip_gui_only_fields(&config);
    if let Some(log_path) = managed_log_path {
        crate::services::core_config::inject_managed_core_log_at_path(
            &mut kernel_config,
            log_path,
        )?;
    }

    // 10. Derive platform TUN start params and OS system-proxy params after
    //     subtracting active endpoint capture CIDRs.
    let tun_params = build_tun_params_for_profile(app, Some(proxy_config))?;
    let system_proxy = SystemProxyParams {
        host: proxy_host,
        port: proxy_port,
        bypass: bypass::system_proxy_bypass_for_profile(app, Some(proxy_config))?,
    };

    Ok(RuntimeConfigBundle {
        kernel_config,
        tun_params,
        system_proxy,
    })
}

pub(crate) fn validate_kernel_candidate(bundle: &RuntimeConfigBundle) -> AppResult<()> {
    zero_config::RuntimeConfig::parse(&bundle.kernel_config.to_string()).map_err(|error| {
        let reason = match error {
            zero_config::ConfigError::ParseConfig(_) => "kernel_config_schema",
            zero_config::ConfigError::InvalidDns(_) => "kernel_dns_validation",
            _ => "kernel_config_validation",
        };
        let message = if reason == "kernel_dns_validation" {
            "组合后的 DNS 配置未通过内核校验。请核对 DNS 设置后重试。"
        } else {
            "组合后的配置未通过内核校验。请编辑配置或选择其他可用配置。"
        };
        AppError {
            code: "invalid_argument",
            message: message.into(),
            details: Some(serde_json::json!({ "reason": reason })),
        }
    })?;
    Ok(())
}

/// Shared pure DNS composition pipeline used by runtime generation, DNS
/// inspection, and OS DNS-capture preflight so all three resolve the exact
/// same endpoint + preference + detour target set.
pub(crate) fn compose_effective_dns(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> AppResult<Value> {
    let mut config = proxy_config
        .and_then(|cfg| cfg.content.clone())
        .unwrap_or_else(|| json!({}));
    if !config.is_object() {
        return Err(AppError::invalid_argument(
            "proxy config content must be a JSON object",
        ));
    }
    let effective_endpoints = endpoint_policy::effective_user_endpoints(app, proxy_config);
    user_endpoints::merge(&mut config, &app.user_endpoints)?;
    if let Some(cfg) = proxy_config {
        apply_endpoint_preferences(&mut config, &cfg.endpoint_preferences)?;
    }
    compose_dns_layers(&mut config, app, proxy_config, &effective_endpoints)?;
    config
        .pointer("/runtime/dns")
        .cloned()
        .ok_or_else(|| AppError::internal("当前内核配置未启用独立 DNS，未修改系统解析入口"))
}

pub(crate) fn profile_dns_wins(app: &AppConfig, profile: Option<&ProxyConfig>) -> bool {
    let has_profile_dns = profile
        .and_then(|cfg| cfg.content.as_ref())
        .and_then(|v| v.pointer("/runtime/dns"))
        .is_some_and(|value| !value.is_null());
    dns::select_base_dns_source(
        profile.map(|cfg| cfg.dns_preference).unwrap_or_default(),
        app.dns_customized,
        has_profile_dns,
    )
    .uses_profile()
}

fn compose_dns_layers(
    config: &mut Value,
    app: &AppConfig,
    profile: Option<&ProxyConfig>,
    endpoints: &[Value],
) -> AppResult<()> {
    let profile_dns_hosts = config.pointer("/runtime/dns/hosts").cloned();
    // Explicit off suppresses only the client resolver, including client fallback.
    if app.dns_disabled && !profile_dns_wins(app, profile) {
        if let Some(runtime) = config.get_mut("runtime") {
            runtime
                .as_object_mut()
                .ok_or_else(|| AppError::invalid_argument("runtime must be a JSON object"))?
                .remove("dns");
        }
    } else {
        dns::reconcile_dns(
            config,
            &app.dns,
            app.dns_customized,
            profile.map(|cfg| cfg.dns_preference).unwrap_or_default(),
        )?;
    }
    endpoint_dns::apply(config, endpoints)?;
    hosts::apply_hosts_with_profile_dns_hosts(config, app, profile_dns_hosts.as_ref())
}

/// Build runtime config from an ephemeral/protected raw JSON payload (used by
/// `plugins_protected_load`), reusing the exact same pure pipeline.
pub fn build_protected_runtime_config(
    app: &AppConfig,
    raw_content: &Value,
    data_dir: &Path,
    managed_log_path: Option<&Path>,
) -> AppResult<RuntimeConfigBundle> {
    let ephemeral = ProxyConfig {
        preserve_rules: None,
        id: "protected-runtime".to_string(),
        name: "Protected Runtime".to_string(),
        position: 0,
        content: Some(raw_content.clone()),
        subscription: None,
        selections: BTreeMap::new(),
        rule_sets: Vec::new(),
        endpoint_preferences: BTreeMap::new(),
        dns_preference: Default::default(),
        managed_source: None,
        revision: 1,
        created_at_unix_ms: 0,
        updated_at_unix_ms: 0,
        capabilities: Default::default(),
    };
    build_runtime_config(app, &ephemeral, data_dir, managed_log_path)
}

pub fn build_tun_params(app: &AppConfig) -> AppResult<Value> {
    build_tun_params_for_profile(app, None)
}

pub fn build_tun_params_for_profile(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> AppResult<Value> {
    let tun = &app.system_proxy.tun;
    let exclude_cidrs = bypass::tun_exclude_cidrs_for_profile(app, proxy_config)?;
    let mask = crate::services::kernel_settings::cidr_to_mask(&tun.addr);
    let mut params = Map::new();
    params.insert("tag".into(), json!(tun.tag));
    params.insert("addr".into(), json!(tun.addr));
    params.insert("mask".into(), json!(mask));
    params.insert("mtu".into(), json!(tun.mtu));
    params.insert("auto_route".into(), json!(true));
    params.insert("strict_route".into(), json!(true));
    params.insert("dual_stack".into(), json!(tun.dual_stack));
    params.insert("dns_hijack".into(), json!(tun.dns_hijack));
    let (sniff, override_destination) = resolve_tun_sniff(
        tun,
        proxy_config.and_then(|profile| profile.content.as_ref()),
    );
    params.insert("sniff".into(), json!(sniff));
    params.insert(
        "sniff_override_destination".into(),
        json!(override_destination),
    );
    if let Some(name) = tun.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.insert("name".into(), json!(name));
    }
    if tun.dual_stack {
        if let Some(secondary) = tun
            .secondary_addr
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            params.insert("secondary_addr".into(), json!(secondary));
        }
    }
    params.insert("include_cidrs".into(), json!(tun.include_cidrs));
    params.insert("exclude_cidrs".into(), json!(exclude_cidrs));
    Ok(Value::Object(params))
}

pub(crate) fn apply_endpoint_preferences(
    config: &mut Value,
    prefs: &BTreeMap<String, EndpointPreference>,
) -> AppResult<()> {
    if prefs.is_empty() {
        return Ok(());
    }
    let Some(endpoints) = config.get_mut("endpoints").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for endpoint in endpoints.iter_mut() {
        let Some(obj) = endpoint.as_object_mut() else {
            continue;
        };
        let Some(tag) = obj.get("tag").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        let Some(pref) = prefs.get(&tag) else {
            continue;
        };
        let proto = obj
            .get("protocol")
            .and_then(|v| v.get("type"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !proto.eq_ignore_ascii_case(&pref.protocol) {
            continue;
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
    }
    Ok(())
}

pub(crate) fn effective_local_proxy(
    app: &AppConfig,
    profile: &ProxyConfig,
) -> AppResult<(String, u16)> {
    let source = profile
        .content
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| AppError::invalid_argument("代理配置没有可用的内容"))?;
    let mut listener = json!({});
    if let Some(inbounds) = source.get("inbounds") {
        listener["inbounds"] = inbounds.clone();
    }
    ensure_local_inbound(&mut listener, app)
}

fn ensure_local_inbound(config: &mut Value, app: &AppConfig) -> AppResult<(String, u16)> {
    let target_host = &app.system_proxy.local_proxy.host;
    let target_port = app.system_proxy.local_proxy.port;
    let root = config
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("proxy config must be a JSON object"))?;

    let inbounds = root
        .entry("inbounds".to_string())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| AppError::invalid_argument("inbounds must be an array"))?;

    let is_local_proxy_proto = |inbound: &Value| {
        matches!(
            inbound
                .pointer("/protocol/type")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            "mixed" | "http" | "socks5"
        )
    };
    let matches_target = |inbound: &Value| {
        let host = inbound
            .pointer("/listen/address")
            .and_then(Value::as_str)
            .map(str::trim);
        let port = inbound
            .pointer("/listen/port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok());
        host == Some(target_host.as_str()) && port == Some(target_port)
    };

    // If an inbound already listens on the client's configured local proxy
    // endpoint, reuse it as-is.
    if inbounds
        .iter()
        .any(|inbound| is_local_proxy_proto(inbound) && matches_target(inbound))
    {
        return Ok((target_host.clone(), target_port));
    }

    // Otherwise rebind the primary mixed (or first http/socks5) inbound from
    // the profile to the client's authoritative `AppConfig.system_proxy.local_proxy`
    // so subscription-bundled ports never diverge from client system-proxy settings.
    let preferred_index = inbounds
        .iter()
        .position(|inbound| {
            inbound.pointer("/protocol/type").and_then(Value::as_str) == Some("mixed")
        })
        .or_else(|| inbounds.iter().position(is_local_proxy_proto));

    if let Some(index) = preferred_index {
        if let Some(obj) = inbounds[index].as_object_mut() {
            obj.insert(
                "listen".to_string(),
                json!({ "address": target_host, "port": target_port }),
            );
            return Ok((target_host.clone(), target_port));
        }
    }

    inbounds.push(json!({
        "tag": "znet-sink-mixed-in",
        "listen": { "address": target_host, "port": target_port },
        "protocol": { "type": "mixed" }
    }));
    Ok((target_host.clone(), target_port))
}

fn resolve_tun_sniff(
    tun: &crate::models::app_config::AppTunConfig,
    content: Option<&Value>,
) -> (bool, bool) {
    let resolve = |setting: Option<bool>, field: &str| {
        setting
            .or_else(|| {
                content
                    .and_then(|v| v.pointer(field))
                    .and_then(Value::as_bool)
            })
            .unwrap_or(true)
    };
    (
        resolve(tun.sniff, "/runtime/tun/sniff"),
        resolve(
            tun.sniff_override_destination,
            "/runtime/tun/sniff_override_destination",
        ),
    )
}

fn apply_listener_sniff(config: &mut Value, sniff: bool, override_destination: bool) {
    if let Some(inbounds) = config.get_mut("inbounds").and_then(Value::as_array_mut) {
        for inbound in inbounds {
            if matches!(
                inbound.pointer("/protocol/type").and_then(Value::as_str),
                Some("mixed" | "http" | "socks5")
            ) {
                inbound["sniff"] = json!(sniff);
                inbound["sniff_override_destination"] = json!(override_destination);
            }
        }
    }
}

fn strip_runtime_tun(config: &mut Value) {
    if let Some(runtime) = config.get_mut("runtime").and_then(Value::as_object_mut) {
        runtime.remove("tun");
    }
}

fn apply_runtime_defaults(config: &mut Value, app: &AppConfig) {
    if let Some(root) = config.as_object_mut() {
        let runtime = root
            .entry("runtime".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(rt) = runtime.as_object_mut() {
            rt.entry("latency_test_url".to_string())
                .or_insert_with(|| json!(app.core.url_test.url));
            rt.entry("udp_upstream_idle_timeout_seconds".to_string())
                .or_insert_with(|| json!(app.core.udp_upstream_idle_timeout_seconds));
        }

        if let Some(groups) = root
            .get_mut("outbound_groups")
            .and_then(Value::as_array_mut)
        {
            for group in groups {
                let Some(obj) = group.as_object_mut() else {
                    continue;
                };
                let is_url_test = obj.get("type").and_then(Value::as_str).is_some_and(|t| {
                    t.eq_ignore_ascii_case("url_test") || t.eq_ignore_ascii_case("urltest")
                });
                if is_url_test {
                    obj.entry("url".to_string())
                        .or_insert_with(|| json!(app.core.url_test.url));
                    obj.entry("tolerance_ms".to_string())
                        .or_insert_with(|| json!(app.core.url_test.tolerance_ms));
                }
            }
        }
    }
}

pub(crate) fn apply_selections(
    config: &mut Value,
    selections: &BTreeMap<String, String>,
) -> AppResult<()> {
    if selections.is_empty() {
        return Ok(());
    }
    // Own the keys so the composed copy can be mutated below. An ambiguous tag
    // is never a valid fallback, even when only one declaration is enabled.
    let mut targets = BTreeMap::<String, (usize, bool)>::new();
    for kind in ["outbounds", "outbound_groups", "endpoints"] {
        for row in config[kind].as_array().into_iter().flatten() {
            let Some(tag) = row["tag"].as_str().filter(|tag| !tag.is_empty()) else {
                continue;
            };
            let endpoint_usable = row["enabled"].as_bool() != Some(false)
                && row.pointer("/directions/outbound").and_then(Value::as_bool) != Some(false);
            let entry = targets.entry(tag.to_owned()).or_default();
            entry.0 += 1;
            entry.1 = kind != "endpoints" || endpoint_usable;
        }
    }
    let Some(groups) = config
        .get_mut("outbound_groups")
        .and_then(Value::as_array_mut)
    else {
        return Ok(());
    };
    for group in groups {
        let Some(obj) = group.as_object_mut() else {
            continue;
        };
        let is_selector = obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("selector"));
        if !is_selector {
            continue;
        }
        let Some(tag) = obj.get("tag").and_then(Value::as_str) else {
            continue;
        };
        let Some(selected) = selections.get(tag) else {
            continue;
        };
        let error = || {
            AppError::invalid_argument(format!("selector '{tag}' has no unambiguous usable member"))
        };
        if !matches!(targets.get(tag), Some((1, _))) {
            return Err(error());
        }
        let mut usable = obj
            .get("outbounds")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|member| *member != tag && targets.get(*member) == Some(&(1, true)));
        let first = usable.next().ok_or_else(error)?;
        let effective = if first == selected || usable.any(|member| member == selected) {
            selected.as_str()
        } else {
            first
        };
        obj.insert("selected".into(), Value::String(effective.to_owned()));
    }
    Ok(())
}

fn materialize_rule_sets(
    config: &mut Value,
    rule_sets: &[ProxyRuleSet],
    user_rule_sets: &[UserRuleSet],
    user_route_rules: &[RouteRuleRow],
    data_dir: &Path,
) -> AppResult<()> {
    let mut referenced_tags = std::collections::BTreeSet::new();
    for row in user_route_rules {
        if row.enabled {
            if let Some(cond) = row.rule.get("condition") {
                user_rules::collect_referenced_rule_set_tags(cond, &mut referenced_tags);
            }
        }
    }
    if let Some(dispatches) = config
        .pointer("/runtime/dns/dispatch")
        .and_then(Value::as_array)
    {
        for dispatch in dispatches {
            if let Some(cond) = dispatch.get("condition") {
                user_rules::collect_referenced_rule_set_tags(cond, &mut referenced_tags);
            }
        }
    }
    if rule_sets.is_empty() && user_rule_sets.is_empty() && referenced_tags.is_empty() {
        return Ok(());
    }
    let root = config
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("proxy config must be a JSON object"))?;
    let route = root
        .entry("route".to_string())
        .or_insert_with(|| json!({ "rule_sets": [], "rules": [], "final": { "type": "direct" } }))
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("route must be a JSON object"))?;
    let array = route
        .entry("rule_sets".to_string())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| AppError::invalid_argument("route.rule_sets must be an array"))?;

    // Collect verified client-owned rule sets first (P1 beats same-tag profile
    // rule sets so explicit local rule sets are never silently shadowed).
    let mut verified_user_rule_sets = Vec::new();
    let mut override_tags: HashSet<&str> = rule_sets.iter().map(|r| r.tag.as_str()).collect();
    for rs in user_rule_sets {
        if let Ok(path) = rule_artifact::verify_user_artifact(data_dir, rs) {
            override_tags.insert(rs.tag.as_str());
            verified_user_rule_sets.push((rs.tag.clone(), path));
        }
    }

    // Remove stale/remote entries for tags materialized from content-addressed artifacts.
    array.retain(|entry| {
        entry
            .get("tag")
            .and_then(Value::as_str)
            .is_none_or(|tag| !override_tags.contains(tag))
    });

    let mut present_tags: HashSet<String> = array
        .iter()
        .filter_map(|entry| entry.get("tag").and_then(Value::as_str))
        .map(str::to_string)
        .collect();

    for (tag, path) in verified_user_rule_sets {
        if present_tags.contains(&tag) {
            continue;
        }
        array.push(json!({
            "tag": tag,
            "type": "file",
            "format": "zrs",
            "path": path.to_string_lossy(),
        }));
        present_tags.insert(tag);
    }

    for rs in rule_sets {
        if present_tags.contains(&rs.tag) {
            continue;
        }
        let path = rule_artifact::verify_profile_artifact(data_dir, rs)?;
        array.push(json!({
            "tag": rs.tag,
            "type": "file",
            "format": "zrs",
            "path": path.to_string_lossy(),
        }));
        present_tags.insert(rs.tag.clone());
    }

    // Materialize built-in rule sets ONLY when explicitly referenced by client
    // custom route rules or the effective DNS dispatch and not already declared.
    for tag in referenced_tags {
        if present_tags.contains(&tag) {
            continue;
        }
        if let Some(sha) = user_rules::resolve_builtin_artifact_sha(&tag) {
            if let Ok(path) = rule_artifact::verify_cached_artifact(data_dir, &sha) {
                array.push(json!({
                    "tag": tag,
                    "type": "file",
                    "format": "zrs",
                    "path": path.to_string_lossy(),
                }));
                present_tags.insert(tag);
            }
        }
    }

    Ok(())
}

pub fn strip_gui_only_fields(config: &Value) -> Value {
    let mut cleaned = config.clone();
    if let Some(root) = cleaned.as_object_mut() {
        root.remove("schema_version");
        // Top-level mode is part of the Zero runtime contract.
        if let Some(route) = root.get_mut("route").and_then(Value::as_object_mut) {
            route.remove("mode");
        }
    }
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::proxy_config::ProxyRuleSetSource;
    use crate::services::app_database::AppDatabase;

    fn sample_proxy_config() -> ProxyConfig {
        ProxyConfig {
            preserve_rules: None,
            id: "cfg-1".into(),
            name: "Main".into(),
            position: 0,
            content: Some(json!({
                "outbounds": [
                    { "tag": "direct", "protocol": { "type": "direct" } },
                    { "tag": "block", "protocol": { "type": "block" } },
                    { "tag": "hk-1", "protocol": { "type": "socks5", "server": "1.2.3.4", "port": 1080 } },
                    { "tag": "jp-1", "protocol": { "type": "socks5", "server": "5.6.7.8", "port": 1080 } }
                ],
                "outbound_groups": [
                    { "tag": "Proxy", "type": "selector", "outbounds": ["hk-1", "jp-1"] }
                ],
                "route": {
                    "rule_sets": [],
                    "rules": [],
                    "final": { "type": "route", "outbound": "Proxy" }
                }
            })),
            subscription: None,
            selections: BTreeMap::from([("Proxy".to_string(), "jp-1".to_string())]),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    #[test]
    fn preserves_mode_and_appends_managed_log_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = sample_proxy_config();
        let content = cfg.content.as_mut().unwrap();
        content["mode"] = json!({"type":"direct"});
        content["runtime"] = json!({"log":{"files":[{"path":"custom.log"}]}});
        let path = dir.path().join("managed.log");
        let mut value = build_runtime_config(&AppConfig::default(), &cfg, dir.path(), Some(&path))
            .unwrap()
            .kernel_config;
        crate::services::core_config::inject_managed_core_log_at_path(&mut value, &path).unwrap();
        assert_eq!(value["mode"]["type"], "direct");
        assert!(value.pointer("/runtime/log/file").is_none());
        let files = value["runtime"]["log"]["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0]["path"], "custom.log");
        assert_eq!(files[1]["max_files"], 5);
    }

    #[test]
    fn build_runtime_config_is_deterministic_and_does_not_mutate_source() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppConfig::default();
        let cfg = sample_proxy_config();
        let snapshot_before = serde_json::to_string(&cfg).unwrap();

        let bundle_1 = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();
        let bundle_2 = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();

        assert_eq!(bundle_1, bundle_2);
        assert_eq!(serde_json::to_string(&cfg).unwrap(), snapshot_before);
        assert_eq!(
            bundle_1
                .kernel_config
                .pointer("/outbound_groups/0/selected")
                .and_then(Value::as_str),
            Some("jp-1")
        );
        // Client DNS injected when proxy config doesn't define its own DNS.
        assert!(bundle_1
            .kernel_config
            .pointer("/runtime/dns/servers")
            .is_some());
        // Local mixed inbound auto-inserted using AppConfig.system_proxy.local_proxy.
        assert_eq!(
            bundle_1.system_proxy.port,
            app.system_proxy.local_proxy.port
        );
    }

    #[test]
    fn selector_refresh_retains_choice_and_temporarily_falls_back_in_group_order() {
        let mut profile = sample_proxy_config();
        let source = profile.content.as_mut().unwrap();
        source["outbound_groups"] = json!([
            {"tag":"Proxy","type":"selector","outbounds":["missing","Auto","hk-1"],"selected":"hk-1"},
            {"tag":"Auto","type":"urltest","outbounds":["hk-1"],"selected":"hk-1"}
        ]);
        profile.selections.insert("Auto".into(), "ignored".into());
        let mut effective = source.clone();
        apply_selections(&mut effective, &profile.selections).unwrap();
        assert_eq!(effective["outbound_groups"][0]["selected"], "Auto");
        assert_eq!(effective["outbound_groups"][1]["selected"], "hk-1");
        assert_eq!(profile.selections["Proxy"], "jp-1");
        assert_eq!(source["outbound_groups"][0]["selected"], "hk-1");

        source["outbound_groups"][0]["outbounds"] = json!(["Auto", "jp-1"]);
        source["outbounds"][3]["protocol"]["port"] = json!(9443);
        let mut effective = source.clone();
        apply_selections(&mut effective, &profile.selections).unwrap();
        assert_eq!(effective["outbound_groups"][0]["selected"], "jp-1");
    }

    #[test]
    fn selector_does_not_guess_when_all_members_are_missing_or_ambiguous() {
        let profile = sample_proxy_config();
        let mut config = profile.content.unwrap();
        config["outbound_groups"][0]["outbounds"] = json!(["missing", "jp-1"]);
        config["outbounds"]
            .as_array_mut()
            .unwrap()
            .push(json!({"tag":"jp-1"}));
        let error = apply_selections(&mut config, &profile.selections).unwrap_err();
        assert!(error.message.contains("no unambiguous usable member"));
        assert!(config["outbound_groups"][0].get("selected").is_none());
    }

    #[test]
    fn build_runtime_config_preserves_proxy_config_dns_and_resolves_rule_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let zrs = rule_artifact::compile_rule_payload(
            b"payload:\n  - DOMAIN-SUFFIX,example.org\n",
            "clash-classical-yaml",
            "custom",
        )
        .unwrap();
        let meta = rule_artifact::store_verified_zrs(&db, &Default::default(), &zrs).unwrap();

        let mut cfg = sample_proxy_config();
        cfg.content.as_mut().unwrap()["runtime"] = json!({
            "dns": {
                "servers": { "local": { "type": "udp", "host": "8.8.8.8", "port": 53 } },
                "default_server": "local",
                "dispatch": [],
                "answer": { "type": "real" }
            }
        });
        cfg.content.as_mut().unwrap()["route"]["rules"] = json!([
            {
                "condition": { "type": "rule_set", "tag": "custom" },
                "action": { "type": "route", "outbound": "Proxy" }
            }
        ]);
        cfg.rule_sets.push(ProxyRuleSet {
            tag: "custom".into(),
            name: "custom".into(),
            source: ProxyRuleSetSource::Remote {
                url: "https://example.invalid/custom.yaml".into(),
                format: "clash-classical-yaml".into(),
                update_interval_secs: None,
                user_agent: None,
            },
            read_only: true,
            etag: None,
            last_modified: None,
            raw_sha256: None,
            clash_conversion_verified: false,
            artifact_sha256: Some(meta.sha256.clone()),
            entry_count: Some(meta.entry_count),
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        });

        let app = AppConfig::default();
        assert!(build_runtime_config(&app, &cfg, dir.path(), None).is_err());
        cfg.rule_sets[0].clash_conversion_verified = true;
        let bundle = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/runtime/dns/default_server")
                .and_then(Value::as_str),
            Some("local")
        );
        let rs_path = bundle
            .kernel_config
            .pointer("/route/rule_sets/0/path")
            .and_then(Value::as_str)
            .unwrap();
        assert!(rs_path.ends_with(&format!("{}.zrs", meta.sha256)));
    }

    #[test]
    fn build_runtime_config_materializes_domain_and_ipcidr_rule_sets_without_reordering_routes() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let domain_zrs = rule_artifact::compile_rule_payload(
            b"payload:\n  - example.org\n  - +.example.net\n",
            "clash-domain-yaml",
            "domain",
        )
        .unwrap();
        let ip_zrs = rule_artifact::compile_rule_payload(
            b"10.0.0.0/8\n2001:db8::/32\n",
            "clash-ipcidr-text",
            "ip",
        )
        .unwrap();
        let domain_meta =
            rule_artifact::store_verified_zrs(&db, &Default::default(), &domain_zrs).unwrap();
        let ip_meta = rule_artifact::store_verified_zrs(&db, &Default::default(), &ip_zrs).unwrap();
        let rule_set =
            |tag: &str, format: &str, meta: &crate::models::rule_set::RuleArtifactMeta| {
                ProxyRuleSet {
                    tag: tag.into(),
                    name: tag.into(),
                    source: ProxyRuleSetSource::Remote {
                        url: format!("https://example.invalid/{tag}").into(),
                        format: format.into(),
                        update_interval_secs: None,
                        user_agent: None,
                    },
                    read_only: true,
                    etag: None,
                    last_modified: None,
                    raw_sha256: None,
                    clash_conversion_verified: true,
                    artifact_sha256: Some(meta.sha256.clone()),
                    entry_count: Some(meta.entry_count),
                    last_checked_at_unix_ms: None,
                    last_updated_at_unix_ms: None,
                    last_error: None,
                }
            };
        let mut cfg = sample_proxy_config();
        cfg.content.as_mut().unwrap()["route"]["rules"] = json!([
            {
                "condition": { "type": "rule_set", "tag": "domain" },
                "action": { "type": "route", "outbound": "Proxy" }
            },
            {
                "condition": { "type": "rule_set", "tag": "ip", "no_resolve": true },
                "action": { "type": "route", "outbound": "direct" }
            },
            {
                "condition": { "type": "domain", "values": ["keep.example"] },
                "action": { "type": "route", "outbound": "jp-1" }
            }
        ]);
        cfg.content.as_mut().unwrap()["route"]["final"] =
            json!({"type": "route", "outbound": "hk-1"});
        cfg.rule_sets = vec![
            rule_set("domain", "clash-domain-yaml", &domain_meta),
            rule_set("ip", "clash-ipcidr-text", &ip_meta),
        ];
        let bundle = build_runtime_config(&AppConfig::default(), &cfg, dir.path(), None).unwrap();
        validate_kernel_candidate(&bundle).unwrap();
        assert_eq!(
            bundle.kernel_config.pointer("/route/rules"),
            Some(&json!([
                {
                    "condition": { "type": "rule_set", "tag": "domain" },
                    "action": { "type": "route", "outbound": "Proxy" }
                },
                {
                    "condition": { "type": "rule_set", "tag": "ip", "no_resolve": true },
                    "action": { "type": "route", "outbound": "direct" }
                },
                {
                    "condition": { "type": "domain", "values": ["keep.example"] },
                    "action": { "type": "route", "outbound": "jp-1" }
                }
            ]))
        );
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/route/final/outbound")
                .and_then(Value::as_str),
            Some("hk-1")
        );
        let rule_sets = bundle
            .kernel_config
            .pointer("/route/rule_sets")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(rule_sets.len(), 2);
        assert_eq!(rule_sets[0]["tag"], "domain");
        assert_eq!(rule_sets[1]["tag"], "ip");
        assert!(rule_sets[0]["path"]
            .as_str()
            .unwrap()
            .ends_with(&format!("{}.zrs", domain_meta.sha256)));
        assert!(rule_sets[1]["path"]
            .as_str()
            .unwrap()
            .ends_with(&format!("{}.zrs", ip_meta.sha256)));
    }

    #[test]
    fn build_runtime_config_preserves_rule_set_no_resolve_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let zrs = rule_artifact::compile_rule_payload(
            b"payload:\n  - DOMAIN-SUFFIX,example.org\n",
            "clash-classical-yaml",
            "custom",
        )
        .unwrap();
        let meta = rule_artifact::store_verified_zrs(&db, &Default::default(), &zrs).unwrap();

        let mut cfg = sample_proxy_config();
        cfg.content.as_mut().unwrap()["route"]["rules"] = json!([
            {
                "condition": { "type": "rule_set", "tag": "custom", "no_resolve": true },
                "action": { "type": "route", "outbound": "Proxy" }
            },
            {
                "condition": { "type": "rule_set", "tag": "custom" },
                "action": { "type": "route", "outbound": "direct" }
            }
        ]);
        cfg.rule_sets.push(ProxyRuleSet {
            tag: "custom".into(),
            name: "custom".into(),
            source: ProxyRuleSetSource::Remote {
                url: "https://example.invalid/custom.yaml".into(),
                format: "clash-classical-yaml".into(),
                update_interval_secs: None,
                user_agent: None,
            },
            read_only: true,
            etag: None,
            last_modified: None,
            raw_sha256: None,
            clash_conversion_verified: true,
            artifact_sha256: Some(meta.sha256.clone()),
            entry_count: Some(meta.entry_count),
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        });
        let before = serde_json::to_string(&cfg).unwrap();
        let bundle = build_runtime_config(&AppConfig::default(), &cfg, dir.path(), None).unwrap();
        validate_kernel_candidate(&bundle).unwrap();
        assert_eq!(serde_json::to_string(&cfg).unwrap(), before);
        assert_eq!(
            bundle.kernel_config.pointer("/route/rules/0/condition"),
            Some(&json!({"type":"rule_set", "tag":"custom", "no_resolve":true}))
        );
        assert_eq!(
            bundle.kernel_config.pointer("/route/rules/1/condition"),
            Some(&json!({"type":"rule_set", "tag":"custom"}))
        );
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/route/rules/0/action/outbound")
                .and_then(Value::as_str),
            Some("Proxy")
        );
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/route/rules/1/action/outbound")
                .and_then(Value::as_str),
            Some("direct")
        );
    }

    #[test]
    fn disabled_client_dns_respects_profile_preference_and_suppresses_fallback() {
        use crate::models::proxy_config::ProxyDnsPreference;

        let dir = tempfile::tempdir().unwrap();
        let app = AppConfig {
            dns_customized: true,
            dns_disabled: true,
            ..Default::default()
        };
        let mut cfg = sample_proxy_config();
        cfg.content.as_mut().unwrap()["runtime"] = json!({"dns": {
            "servers": {"profile": {"type": "udp", "host": "192.0.2.53", "port": 53}},
            "default_server": "profile"
        }});
        let runtime_dns = |cfg: &ProxyConfig| {
            build_runtime_config(&app, cfg, dir.path(), None)
                .unwrap()
                .kernel_config
                .pointer("/runtime/dns")
                .cloned()
        };
        assert_eq!(runtime_dns(&cfg), None);
        cfg.dns_preference = ProxyDnsPreference::UseProfile;
        let dns = compose_effective_dns(&app, Some(&cfg)).unwrap();
        assert_eq!(dns["default_server"], "profile");
        assert_eq!(runtime_dns(&cfg), Some(dns));
        cfg.content.as_mut().unwrap()["runtime"] = json!({});
        assert_eq!(runtime_dns(&cfg), None);
    }

    #[test]
    fn dns_precedence_matrix_and_hosts_preservation() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = sample_proxy_config();
        cfg.content.as_mut().unwrap()["runtime"] = json!({
            "dns": {
                "servers": {
                    "alidns": { "type": "udp", "host": "223.5.5.5", "port": 53 }
                },
                "default_server": "alidns",
                "dispatch": [],
                "answer": { "type": "real" },
                "hosts": {
                    "sub.internal": ["10.0.0.10"],
                    "override.internal": ["10.0.0.20"]
                }
            }
        });

        // 1. Auto + client NOT customized (P3) -> P2 subscription DNS wins.
        let mut app = AppConfig::default();
        assert!(!app.dns_customized);
        let p2_bundle = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();
        assert_eq!(
            p2_bundle
                .kernel_config
                .pointer("/runtime/dns/default_server")
                .and_then(Value::as_str),
            Some("alidns")
        );
        assert_eq!(
            p2_bundle
                .kernel_config
                .pointer("/runtime/dns/answer/type")
                .and_then(Value::as_str),
            Some("real")
        );

        // 2. Auto + client explicitly customized (P1) -> P1 client DNS (Cloudflare + Fake-IP + $route_final) wins
        //    AND profile `runtime.dns.hosts` is preserved under client manual hosts.
        app.dns_customized = true;
        app.hosts
            .entries
            .push(crate::models::hosts::ClientHostsEntry {
                id: "h1".into(),
                pattern: "override.internal".into(),
                addresses: vec!["10.9.9.9".into()],
                enabled: true,
                comment: None,
            });
        let p1_bundle = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();
        assert_eq!(
            p1_bundle
                .kernel_config
                .pointer("/runtime/dns/default_server")
                .and_then(Value::as_str),
            Some("cloudflare")
        );
        assert_eq!(
            p1_bundle
                .kernel_config
                .pointer("/runtime/dns/answer/type")
                .and_then(Value::as_str),
            Some("fake_ip")
        );
        assert_eq!(
            p1_bundle
                .kernel_config
                .pointer("/runtime/dns/servers/cloudflare/detour")
                .and_then(Value::as_str),
            Some("Proxy")
        );
        assert_eq!(
            p1_bundle
                .kernel_config
                .pointer("/runtime/dns/hosts/sub.internal"),
            Some(&json!(["10.0.0.10"]))
        );
        assert_eq!(
            p1_bundle
                .kernel_config
                .pointer("/runtime/dns/hosts/override.internal"),
            Some(&json!(["10.9.9.9"]))
        );

        // 3. Explicit per-profile `use-profile` overrides P1 client DNS.
        cfg.dns_preference = crate::models::proxy_config::ProxyDnsPreference::UseProfile;
        let forced_profile = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();
        assert_eq!(
            forced_profile
                .kernel_config
                .pointer("/runtime/dns/default_server")
                .and_then(Value::as_str),
            Some("alidns")
        );

        // 4. Explicit per-profile `use-client` forces client DNS even when `dns_customized == false`.
        app.dns_customized = false;
        cfg.dns_preference = crate::models::proxy_config::ProxyDnsPreference::UseClient;
        let forced_client = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();
        assert_eq!(
            forced_client
                .kernel_config
                .pointer("/runtime/dns/default_server")
                .and_then(Value::as_str),
            Some("cloudflare")
        );
    }

    #[test]
    fn local_proxy_port_and_user_rule_set_take_precedence_over_subscription() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let sub_zrs = rule_artifact::compile_rule_payload(
            b"payload:\n  - DOMAIN-SUFFIX,sub.example\n",
            "clash-classical-yaml",
            "shared-rs",
        )
        .unwrap();
        let publisher = Default::default();
        let sub_meta = rule_artifact::store_verified_zrs(&db, &publisher, &sub_zrs).unwrap();
        let user_zrs = rule_artifact::compile_rule_payload(
            b"payload:\n  - DOMAIN-SUFFIX,user.example\n",
            "clash-classical-yaml",
            "shared-rs",
        )
        .unwrap();
        let user_meta = rule_artifact::store_verified_zrs(&db, &publisher, &user_zrs).unwrap();

        let mut cfg = sample_proxy_config();
        cfg.content.as_mut().unwrap()["inbounds"] = json!([
            {
                "tag": "sub-mixed",
                "listen": { "address": "127.0.0.1", "port": 10808 },
                "protocol": { "type": "mixed" }
            }
        ]);
        cfg.rule_sets.push(ProxyRuleSet {
            tag: "shared-rs".into(),
            name: "Sub Shared".into(),
            source: ProxyRuleSetSource::Remote {
                url: "https://example.invalid/sub.yaml".into(),
                format: "clash-classical-yaml".into(),
                update_interval_secs: None,
                user_agent: None,
            },
            read_only: true,
            etag: None,
            last_modified: None,
            raw_sha256: None,
            clash_conversion_verified: false,
            artifact_sha256: Some(sub_meta.sha256.clone()),
            entry_count: Some(sub_meta.entry_count),
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        });

        let mut app = AppConfig::default();
        app.system_proxy.local_proxy.host = "127.0.0.1".into();
        app.system_proxy.local_proxy.port = 17890;
        app.user_rule_sets.push(UserRuleSet {
            tag: "shared-rs".into(),
            name: "User Shared".into(),
            source: crate::models::rule_set::UserRuleSetSource::Local {
                rules_text: "DOMAIN-SUFFIX,user.example".into(),
            },
            etag: None,
            last_modified: None,
            raw_sha256: Some(user_meta.sha256.clone()),
            clash_conversion_verified: false,
            artifact_sha256: Some(user_meta.sha256.clone()),
            entry_count: Some(user_meta.entry_count),
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        });

        let bundle = build_runtime_config(&app, &cfg, dir.path(), None).unwrap();
        assert_eq!(bundle.system_proxy.port, 17890);
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/inbounds/0/listen/port")
                .and_then(Value::as_u64),
            Some(17890)
        );
        let rs_path = bundle
            .kernel_config
            .pointer("/route/rule_sets/0/path")
            .and_then(Value::as_str)
            .unwrap();
        assert!(
            rs_path.ends_with(&format!("{}.zrs", user_meta.sha256)),
            "expected client user_rule_sets artifact to override same-tag profile rule_set, got {rs_path}"
        );
    }
}

#[cfg(test)]
#[test]
fn tun_sniff_inherits_profile_until_explicitly_overridden_and_only_touches_local_listeners() {
    let mut app = AppConfig::default();
    let source = json!({"runtime":{"tun":{"sniff":false,"sniff_override_destination":false}}});
    let tun = &mut app.system_proxy.tun;
    assert_eq!(resolve_tun_sniff(tun, Some(&source)), (false, false));
    assert_eq!(resolve_tun_sniff(tun, None), (true, true));
    tun.sniff = Some(true);
    let (sniff, destination) = resolve_tun_sniff(tun, Some(&source));
    assert_eq!((sniff, destination), (true, false));
    let mut config = json!({"inbounds":[
        {"protocol":{"type":"mixed"}}, {"protocol":{"type":"tun"}}
    ]});
    apply_listener_sniff(&mut config, sniff, destination);
    assert_eq!(config["inbounds"][0]["sniff"], true);
    assert_eq!(config["inbounds"][0]["sniff_override_destination"], false);
    assert!(config["inbounds"][1].get("sniff").is_none());
}
