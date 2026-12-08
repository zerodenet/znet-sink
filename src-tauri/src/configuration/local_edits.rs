//! Sparse global client settings and profile-owned endpoint/rule preferences.
use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppConfigPatch};
use crate::services::{app_config, common::lock, proxy_config};
use crate::state::app_state::AppState;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) type Edits = BTreeMap<String, Value>;
mod migration;
mod patch;
pub(crate) use migration::migrate_legacy;
pub(crate) use patch::prepare_patch;

fn profile_scoped(key: &str) -> bool {
    matches!(key, "endpoints" | "routeRules" | "ruleSetReferences")
}

fn field_allows_null(key: &str) -> bool {
    matches!(key, "tun.name" | "tun.secondaryAddr")
}

fn allowed_tun_field(field: &str) -> bool {
    matches!(
        field,
        "name"
            | "tag"
            | "addr"
            | "secondaryAddr"
            | "mtu"
            | "includeCidrs"
            | "excludeCidrs"
            | "dualStack"
            | "dnsHijack"
            | "sniff"
            | "sniffOverrideDestination"
            | "autoRoute"
            | "strictRoute"
    )
}

pub(crate) fn context(state: &AppState) -> AppResult<(Option<String>, Value)> {
    let profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.active)
        .cloned();
    Ok(profile
        .filter(|profile| profile.content.is_some())
        .map(|profile| (Some(profile.id), profile.content.unwrap()))
        .unwrap_or_else(|| (None, json!({}))))
}

pub(crate) fn resolve(
    app: &AppConfig,
    id: Option<&str>,
    base: &Value,
) -> AppResult<(AppConfig, Value)> {
    let mut app = app.clone();
    migrate_legacy(&mut app, id);
    // Legacy choices are migrated at load/import; defaults cannot override profiles.
    app.overrides = Default::default();
    let mut source = base.clone();
    let mut edits = app.client_edits.clone().unwrap_or_default();
    if edits.contains_key("routeRules") || edits.contains_key("ruleSetReferences") {
        return Err(AppError::invalid_argument(
            "路由规则覆盖属于原配置，不能作为全局客户端设置使用",
        ));
    }
    for key in ["endpoints", "routeRules", "ruleSetReferences"] {
        if let Some(value) = id
            .and_then(|id| app.profile_edits.get(id))
            .and_then(|edits| edits.get(key))
        {
            edits.insert(key.into(), value.clone());
        }
    }
    if let Some(metadata) = edits.remove("routeRules") {
        // The digest is of the complete original source, before global edits.
        source = super::route_rules::apply(base, &metadata)?;
    }
    if let Some(metadata) = edits.remove("ruleSetReferences") {
        source = super::rule_references::apply(base, &source, &metadata)?;
    }
    for (key, value) in &edits {
        match key.as_str() {
            "endpoints" => super::endpoints::apply(&mut source, value)?,
            "localProxy.host" | "localProxy.port" => {
                let normalized = if key.ends_with("host") {
                    let host = value.as_str().ok_or_else(|| {
                        AppError::invalid_argument("监听地址必须是有效的 IP 地址或 localhost")
                    })?;
                    json!(app_config::validate_local_proxy_host(host)?)
                } else {
                    let port = value
                        .as_u64()
                        .and_then(|port| u16::try_from(port).ok())
                        .ok_or_else(|| {
                            AppError::invalid_argument(
                                "localProxy.port must be between 1 and 65535",
                            )
                        })?;
                    app_config::validate_port(port, "localProxy.port")?;
                    json!(port)
                };
                if id.is_none() && source.get("inbounds").is_none() {
                    if key.ends_with("host") {
                        app.local_proxy.host = normalized.as_str().unwrap().to_owned();
                    } else {
                        app.local_proxy.port = normalized.as_u64().unwrap() as u16;
                    }
                    continue;
                }
                proxy_config::project_endpoint(&mut source, &app.local_proxy, false)?;
                let Some(entry) = source
                    .get_mut("inbounds")
                    .and_then(Value::as_array_mut)
                    .and_then(|inbounds| {
                        inbounds.iter_mut().find(|v| {
                            matches!(
                                v.pointer("/protocol/type").and_then(Value::as_str),
                                Some("mixed" | "http" | "socks5")
                            )
                        })
                    })
                else {
                    continue;
                };
                let listen = entry
                    .as_object_mut()
                    .ok_or_else(|| AppError::invalid_argument("inbound must be an object"))?
                    .entry("listen")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or_else(|| AppError::invalid_argument("listen must be an object"))?;
                let field = if key.ends_with("host") {
                    "address"
                } else {
                    "port"
                };
                listen.insert(field.into(), normalized);
            }
            "urlTest.url" => {
                let url = value
                    .as_str()
                    .ok_or_else(|| AppError::invalid_argument("测速 URL 必须是有效的字符串"))?;
                let normalized = crate::services::url_test::normalize_url(url)?;
                object(&mut source, "runtime")?
                    .insert("latency_test_url".into(), json!(normalized));
            }
            "urlTest.toleranceMs" => {
                if let Some(groups) = source
                    .get_mut("outbound_groups")
                    .and_then(Value::as_array_mut)
                {
                    for group in groups
                        .iter_mut()
                        .filter(|v| matches!(v["type"].as_str(), Some("url_test" | "urltest")))
                    {
                        group["tolerance_ms"] = value.clone();
                    }
                }
                app.url_test.tolerance_ms = value
                    .as_u64()
                    .ok_or_else(|| AppError::invalid_argument("invalid tolerance"))?;
            }
            "runtime.udpUpstreamIdleTimeoutSeconds" => {
                let timeout = value.as_u64().filter(|value| *value > 0).ok_or_else(|| {
                    AppError::invalid_argument("UDP 上游空闲时间必须是大于 0 的整数秒")
                })?;
                object(&mut source, "runtime")?
                    .insert("udp_upstream_idle_timeout_seconds".into(), json!(timeout));
                app.runtime.udp_upstream_idle_timeout_seconds = timeout;
            }
            "dns" => {
                app.dns = serde_json::from_value(value.clone()).map_err(invalid)?;
                app.overrides.dns = true;
                app.tun.dns_hijack = app.dns.dns_hijack;
                let runtime = object(&mut source, "runtime")?;
                let tun = runtime
                    .entry("tun")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or_else(|| AppError::invalid_argument("runtime.tun must be an object"))?;
                tun.insert("dns_hijack".into(), json!(app.dns.dns_hijack));
            }
            "bypass" => {
                app.bypass = Some(serde_json::from_value(value.clone()).map_err(invalid)?);
                crate::services::bypass::normalize(&mut app)?;
                app.overrides.bypass = true;
            }
            "routing.injectCommonRules" => {
                app.routing.inject_common_rules = value
                    .as_bool()
                    .ok_or_else(|| AppError::invalid_argument("invalid rule setting"))?;
                app.overrides.rules = true;
            }
            key if key.starts_with("tun.") => {
                let field = &key[4..];
                if !allowed_tun_field(field) {
                    return Err(AppError::invalid_argument(format!(
                        "不支持的本地修改字段：{key}"
                    )));
                }
                if value.is_null() && !field_allows_null(key) {
                    return Err(AppError::invalid_argument(format!("{key} 不能为空")));
                }
                if matches!(field, "autoRoute" | "strictRoute") && !value.is_boolean() {
                    return Err(AppError::invalid_argument(format!(
                        "{key} must be a boolean"
                    )));
                }
                let mut normalized_value = value.clone();
                if field == "addr" {
                    let raw = value.as_str().ok_or_else(|| {
                        AppError::invalid_argument("tun.addr must use CIDR notation")
                    })?;
                    let trimmed = raw.trim();
                    crate::services::kernel_settings::validate_cidr(trimmed, key)?;
                    normalized_value = json!(trimmed);
                }
                if field == "secondaryAddr" && !value.is_null() {
                    let raw = value.as_str().ok_or_else(|| {
                        AppError::invalid_argument("tun.secondaryAddr must use CIDR notation")
                    })?;
                    let trimmed = raw.trim();
                    crate::services::kernel_settings::validate_cidr(trimmed, key)?;
                    normalized_value = json!(trimmed);
                }
                let runtime = object(&mut source, "runtime")?;
                let tun = runtime
                    .entry("tun")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or_else(|| AppError::invalid_argument("runtime.tun must be an object"))?;
                tun.insert(snake(field), normalized_value);
            }
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "不支持的本地修改字段：{key}"
                )))
            }
        }
    }
    Ok((app, source))
}

fn object<'a>(
    value: &'a mut Value,
    key: &str,
) -> AppResult<&'a mut serde_json::Map<String, Value>> {
    value
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("配置必须为对象"))?
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument(format!("{key} must be an object")))
}
fn invalid(e: serde_json::Error) -> AppError {
    AppError::invalid_argument(e.to_string())
}
pub(crate) fn snake(key: &str) -> String {
    let mut result = String::new();
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            result.push('_');
            result.push(c.to_ascii_lowercase());
        } else {
            result.push(c);
        }
    }
    result
}

#[cfg(test)]
pub(crate) fn candidate(
    previous: &AppConfig,
    id: &str,
    changes: Edits,
    reset: &[String],
) -> AppResult<AppConfig> {
    candidate_for_context(previous, Some(id), changes, reset)
}

pub(crate) fn candidate_for_context(
    previous: &AppConfig,
    id: Option<&str>,
    changes: Edits,
    reset: &[String],
) -> AppResult<AppConfig> {
    let mut next = previous.clone();
    migrate_legacy(&mut next, id);
    for key in reset {
        if profile_scoped(key) {
            let Some(profile_id) = id else {
                return Err(AppError::invalid_argument(
                    "请先选择一份配置，再修改配置专属设置",
                ));
            };
            if let Some(edits) = next.profile_edits.get_mut(profile_id) {
                edits.remove(key);
            }
        } else {
            next.client_edits.as_mut().unwrap().remove(key);
        }
    }
    let mut validated_changes = Vec::with_capacity(changes.len());
    let mut touched_tun_or_dns = reset
        .iter()
        .any(|key| key == "dns" || key.starts_with("tun."));
    for (key, value) in changes {
        if profile_scoped(&key) && id.is_none() {
            return Err(AppError::invalid_argument(
                "请先选择一份配置，再修改配置专属设置",
            ));
        }
        if key == "dns" || key.starts_with("tun.") {
            touched_tun_or_dns = true;
        }
        validate_field(previous, &key, &value)?;
        let value = if key == "localProxy.host" {
            let raw = value
                .as_str()
                .ok_or_else(|| AppError::invalid_argument("监听地址不能为空"))?;
            json!(app_config::validate_local_proxy_host(raw)?)
        } else if key == "tun.addr" {
            let raw = value
                .as_str()
                .ok_or_else(|| AppError::invalid_argument("tun.addr must use CIDR notation"))?;
            json!(raw.trim())
        } else if key == "tun.secondaryAddr" && !value.is_null() {
            let raw = value.as_str().ok_or_else(|| {
                AppError::invalid_argument("tun.secondaryAddr must use CIDR notation")
            })?;
            json!(raw.trim())
        } else {
            value
        };
        validated_changes.push((key, value));
    }
    prune_invalid_client_edits(&mut next);
    for (key, value) in validated_changes {
        if profile_scoped(&key) {
            let profile_id = id.expect("profile id checked above");
            next.profile_edits
                .entry(profile_id.to_owned())
                .or_default()
                .insert(key, value);
        } else {
            next.client_edits.as_mut().unwrap().insert(key, value);
        }
    }
    if let Some(profile_id) = id {
        if next
            .profile_edits
            .get(profile_id)
            .is_some_and(BTreeMap::is_empty)
        {
            next.profile_edits.remove(profile_id);
        }
    }
    if touched_tun_or_dns {
        validate_combined_tun_and_dns(&next, id, &json!({}))?;
    }
    Ok(next)
}

fn validate_field(app: &AppConfig, key: &str, value: &Value) -> AppResult<()> {
    if key == "endpoints" {
        return super::endpoints::validate(value);
    }
    if key == "routeRules" {
        return super::route_rules::validate(value);
    }
    if key == "ruleSetReferences" {
        return super::rule_references::validate_metadata(value);
    }
    let (section, field) = key.split_once('.').unwrap_or((key, ""));
    let allowed = match section {
        "localProxy" => matches!(field, "host" | "port"),
        "urlTest" => matches!(field, "url" | "toleranceMs"),
        "runtime" => field == "udpUpstreamIdleTimeoutSeconds",
        "tun" => allowed_tun_field(field),
        "routing" => field == "injectCommonRules",
        "dns" | "bypass" => field.is_empty(),
        _ => false,
    };
    if !allowed {
        return Err(AppError::invalid_argument(format!(
            "不支持的本地修改字段：{key}"
        )));
    }
    if value.is_null() && !field_allows_null(key) {
        if key == "localProxy.host" {
            return Err(AppError::invalid_argument("监听地址不能为空"));
        }
        return Err(AppError::invalid_argument(format!("{key} 不能为空")));
    }
    if matches!(key, "tun.autoRoute" | "tun.strictRoute") {
        if !value.is_boolean() {
            return Err(AppError::invalid_argument(format!(
                "{key} must be a boolean"
            )));
        }
        return Ok(());
    }
    if key == "tun.addr" {
        let raw = value
            .as_str()
            .ok_or_else(|| AppError::invalid_argument("tun.addr must use CIDR notation"))?;
        crate::services::kernel_settings::validate_cidr(raw, key)?;
    }
    if key == "tun.secondaryAddr" && !value.is_null() {
        let raw = value.as_str().ok_or_else(|| {
            AppError::invalid_argument("tun.secondaryAddr must use CIDR notation")
        })?;
        crate::services::kernel_settings::validate_cidr(raw, key)?;
    }
    if key == "dns" {
        if !value.is_object() {
            return Err(AppError::invalid_argument("dns must be an object"));
        }
        let parsed: crate::models::app_config::AppDnsConfig =
            serde_json::from_value(value.clone()).map_err(invalid)?;
        if let Some(ref dns_config) = parsed.config {
            dns_config.validate_client_shape()?;
        } else if parsed.enabled {
            return Err(AppError::invalid_argument(
                "dns.config is required when dns.enabled is true",
            ));
        }
    }
    if key == "bypass" && !value.is_object() {
        return Err(AppError::invalid_argument("bypass must be an object"));
    }
    let mut patch = json!({});
    patch[section] = if field.is_empty() {
        value.clone()
    } else {
        json!({field:value})
    };
    let patch: AppConfigPatch = serde_json::from_value(patch).map_err(invalid)?;
    app_config::prepare_update(app, patch)?;
    Ok(())
}

pub(crate) fn validate_client_edits(app: &AppConfig, edits: &Edits) -> AppResult<()> {
    for (key, value) in edits {
        if profile_scoped(key) {
            return Err(AppError::invalid_argument(
                "端点与路由规则偏好不能作为全局客户端设置导入",
            ));
        }
        validate_field(app, key, value)?;
    }
    Ok(())
}

pub(super) fn prune_invalid_client_edits(app: &mut AppConfig) {
    if let Some(edits) = app.client_edits.take() {
        let valid = edits
            .into_iter()
            .filter(|(key, value)| {
                !profile_scoped(key) && validate_field(app, key, value).is_ok()
            })
            .collect();
        app.client_edits = Some(valid);
    }
}

pub(crate) fn sanitize_for_read(saved: &AppConfig, id: Option<&str>) -> AppConfig {
    sanitize_for_read_with_source(saved, id, None)
}

pub(crate) fn sanitize_for_read_with_source(
    saved: &AppConfig,
    id: Option<&str>,
    base: Option<&Value>,
) -> AppConfig {
    let mut cleaned = saved.clone();
    migrate_legacy(&mut cleaned, id);
    prune_invalid_client_edits(&mut cleaned);
    if let Some(profile_id) = id {
        if let Some(edits) = cleaned.profile_edits.get_mut(profile_id) {
            // Retain only structurally valid profile-scoped keys.
            edits.retain(|key, value| match key.as_str() {
                "endpoints" => super::endpoints::validate(value).is_ok(),
                "routeRules" => super::route_rules::validate(value).is_ok(),
                "ruleSetReferences" => super::rule_references::validate_metadata(value).is_ok(),
                _ => false,
            });
            // When source material is available, also strip profile_edits whose
            // sourceDigest mismatches `base` or that fail application against `base`.
            if let Some(base) = base {
                let mut current_source = base.clone();
                if let Some(meta) = edits.get("routeRules").cloned() {
                    match super::route_rules::apply(base, &meta) {
                        Ok(projected) => current_source = projected,
                        Err(_) => {
                            edits.remove("routeRules");
                        }
                    }
                }
                if let Some(meta) = edits.get("ruleSetReferences").cloned() {
                    match super::rule_references::apply(base, &current_source, &meta) {
                        Ok(projected) => current_source = projected,
                        Err(_) => {
                            edits.remove("ruleSetReferences");
                        }
                    }
                }
                if let Some(meta) = edits.get("endpoints").cloned() {
                    let mut probe = current_source;
                    if super::endpoints::apply(&mut probe, &meta).is_err() {
                        edits.remove("endpoints");
                    }
                }
            }
            if edits.is_empty() {
                cleaned.profile_edits.remove(profile_id);
            }
        }
    }
    cleaned
}

fn cidr_pair_overlaps(
    a_ip: std::net::IpAddr,
    a_prefix: u8,
    b_ip: std::net::IpAddr,
    b_prefix: u8,
) -> bool {
    match (a_ip, b_ip) {
        (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) => {
            let prefix = a_prefix.min(b_prefix);
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(a) & mask) == (u32::from(b) & mask)
        }
        (std::net::IpAddr::V6(a), std::net::IpAddr::V6(b)) => {
            let prefix = a_prefix.min(b_prefix);
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(a) & mask) == (u128::from(b) & mask)
        }
        _ => false,
    }
}

/// Combined validation for TUN dual-stack address-family mutual exclusion,
/// `!dualStack` forbidding `secondaryAddr`, and Fake-IP vs TUN subnet/owned-IP overlap.
pub(crate) fn validate_combined_tun_and_dns(
    saved: &AppConfig,
    id: Option<&str>,
    base: &Value,
) -> AppResult<()> {
    let (app, source) = resolve(saved, id, base)?;
    let params = super::preferences::tun_params_for(&app, &source, app.tun.clone())?;
    let dual_stack = params["dual_stack"].as_bool().unwrap_or(app.tun.dual_stack);
    let primary_raw = params["addr"]
        .as_str()
        .unwrap_or(&app.tun.addr)
        .trim();
    let (primary_ip, primary_prefix) =
        crate::services::kernel_settings::validate_cidr(primary_raw, "tun.addr")?;
    let mut tun_cidrs = vec![(primary_ip, primary_prefix)];
    let mut owned = vec![primary_ip];

    let secondary_raw = params
        .get("secondary_addr")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(secondary_raw) = secondary_raw {
        if !dual_stack {
            return Err(AppError::invalid_argument(
                "关闭双栈时不能配置 TUN 第二地址 (tun.secondaryAddr)",
            ));
        }
        let (secondary_ip, secondary_prefix) =
            crate::services::kernel_settings::validate_cidr(secondary_raw, "tun.secondaryAddr")?;
        if primary_ip.is_ipv4() == secondary_ip.is_ipv4() {
            return Err(AppError::invalid_argument(
                "TUN 双栈主地址与第二地址必须分属 IPv4 和 IPv6 不同地址族",
            ));
        }
        tun_cidrs.push((secondary_ip, secondary_prefix));
        owned.push(secondary_ip);
    } else if dual_stack {
        let default_secondary: (std::net::IpAddr, u8) = if primary_ip.is_ipv4() {
            ("fd66::1".parse().expect("client IPv6 default"), 126)
        } else {
            ("10.66.0.1".parse().expect("client IPv4 default"), 30)
        };
        tun_cidrs.push(default_secondary);
        owned.push(default_secondary.0);
    }
    owned.extend(
        owned
            .clone()
            .into_iter()
            .filter_map(crate::services::kernel_settings::next_ip),
    );

    if let Some(dns) = app.dns.config.as_ref().filter(|_| app.dns.enabled) {
        dns.validate_tun_owned_addresses(&owned)?;
        if let crate::models::dns_config::ClientDnsAnswer::FakeIp {
            cidr, ipv6_cidr, ..
        } = &dns.answer
        {
            let (fake_v4_ip, fake_v4_prefix) =
                crate::services::kernel_settings::validate_cidr(cidr, "dns.config.answer.cidr")?;
            for &(tun_ip, tun_prefix) in &tun_cidrs {
                if cidr_pair_overlaps(fake_v4_ip, fake_v4_prefix, tun_ip, tun_prefix) {
                    return Err(AppError::invalid_argument(
                        "Fake-IP IPv4 网段与 TUN 网段存在重叠，请调整网段",
                    ));
                }
            }
            if let Some(v6_raw) = ipv6_cidr.as_deref() {
                let (fake_v6_ip, fake_v6_prefix) = crate::services::kernel_settings::validate_cidr(
                    v6_raw,
                    "dns.config.answer.ipv6_cidr",
                )?;
                for &(tun_ip, tun_prefix) in &tun_cidrs {
                    if cidr_pair_overlaps(fake_v6_ip, fake_v6_prefix, tun_ip, tun_prefix) {
                        return Err(AppError::invalid_argument(
                            "Fake-IP IPv6 网段与 TUN 网段存在重叠，请调整网段",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn settings(saved: &AppConfig, id: Option<&str>, base: &Value) -> AppResult<Value> {
    settings_with_options(saved, id, base, false)
}

pub(crate) fn settings_with_options(
    saved: &AppConfig,
    id: Option<&str>,
    base: &Value,
    prefer_profile_dns: bool,
) -> AppResult<Value> {
    let cleaned = sanitize_for_read_with_source(saved, id, Some(base));
    settings_strict_with_options(&cleaned, id, base, prefer_profile_dns)
}

pub(crate) fn settings_strict(
    saved: &AppConfig,
    id: Option<&str>,
    base: &Value,
) -> AppResult<Value> {
    settings_strict_with_options(saved, id, base, false)
}

pub(crate) fn settings_strict_with_options(
    saved: &AppConfig,
    id: Option<&str>,
    base: &Value,
    prefer_profile_dns: bool,
) -> AppResult<Value> {
    let (app, source) = resolve(saved, id, base)?;
    let mut settings = serde_json::to_value(&app).map_err(invalid)?;
    let mut listener_view = source.clone();
    proxy_config::project_endpoint(&mut listener_view, &app.local_proxy, false)?;
    let listen = listener_view
        .get("inbounds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|entry| {
            matches!(
                entry.pointer("/protocol/type").and_then(Value::as_str),
                Some("mixed" | "http" | "socks5")
            )
        })
        .and_then(|entry| entry.get("listen"));
    let fallback_local_proxy = listen.is_none() && id.is_none() && source.get("inbounds").is_none();
    settings["localProxy"]["host"] = listen
        .and_then(|v| v.get("address"))
        .cloned()
        .unwrap_or_else(|| {
            if fallback_local_proxy {
                json!(app_config::validate_local_proxy_host(&app.local_proxy.host)
                    .unwrap_or_else(|_| "127.0.0.1".to_string()))
            } else {
                json!("")
            }
        });
    settings["localProxy"]["port"] =
        listen
            .and_then(|v| v.get("port"))
            .cloned()
            .unwrap_or_else(|| {
                if fallback_local_proxy {
                    json!(app.local_proxy.port)
                } else {
                    json!(0)
                }
            });
    settings["urlTest"]["url"] = source
        .pointer("/runtime/latency_test_url")
        .cloned()
        .unwrap_or_else(|| json!(app.url_test.url));
    settings["runtime"]["udpUpstreamIdleTimeoutSeconds"] = source
        .pointer("/runtime/udp_upstream_idle_timeout_seconds")
        .cloned()
        .unwrap_or_else(|| json!(app.runtime.udp_upstream_idle_timeout_seconds));
    let tolerances: Vec<Value> = source
        .get("outbound_groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|group| matches!(group["type"].as_str(), Some("url_test" | "urltest")))
        .map(|group| {
            group
                .get("tolerance_ms")
                .cloned()
                .unwrap_or_else(|| json!(app.url_test.tolerance_ms))
        })
        .collect();
    if let Some(first) = tolerances
        .first()
        .filter(|first| tolerances.iter().all(|v| v == *first))
    {
        settings["urlTest"]["toleranceMs"] = first.clone();
    }
    let params = super::preferences::tun_params_for(&app, &source, app.tun.clone())?;
    if let Some(tun) = settings["tun"].as_object_mut() {
        for (key, value) in tun {
            if let Some(selected) = params.get(snake(key)) {
                *value = selected.clone();
            }
        }
    }
    let use_profile_dns = (prefer_profile_dns || !app.overrides.dns)
        && source.pointer("/runtime/dns").is_some_and(Value::is_object);
    if use_profile_dns {
        if let Some(dns) = source.pointer("/runtime/dns") {
            settings["dns"] = json!({"enabled":true,"config":dns,"dnsHijack":params["dns_hijack"]});
        }
    }
    Ok(settings)
}

pub(crate) fn view(state: &AppState) -> AppResult<Value> {
    let (id, base) = context(state)?;
    let saved = lock(state.app_config(), "app_config")?.clone();
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns(
        state,
        id.as_deref(),
        Some(&base),
    )?;
    let mut migrated = saved.clone();
    migrate_legacy(&mut migrated, id.as_deref());
    let edited_fields: Vec<String> = migrated
        .client_edits
        .as_ref()
        .map(|edits| edits.keys().cloned().collect())
        .unwrap_or_default();
    let cleaned = sanitize_for_read_with_source(&saved, id.as_deref(), Some(&base));
    let settings = settings_strict_with_options(&cleaned, id.as_deref(), &base, prefer_profile_dns)?;
    let (app, source) = resolve(&cleaned, id.as_deref(), &base)?;
    let tolerances: Vec<Value> = source
        .get("outbound_groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|group| matches!(group["type"].as_str(), Some("url_test" | "urltest")))
        .map(|group| {
            group
                .get("tolerance_ms")
                .cloned()
                .unwrap_or_else(|| json!(app.url_test.tolerance_ms))
        })
        .collect();
    let source_endpoint = id
        .as_ref()
        .and_then(|_| super::preferences::endpoint_for(&cleaned, &base).ok());
    Ok(json!({
        "profileId": id.as_deref().unwrap_or(""),
        "settings": settings,
        "editedFields": edited_fields,
        "sourceEndpoint": source_endpoint,
        "sourceBypass": base.pointer("/route/bypass"),
        "groupTolerances": tolerances,
    }))
}

#[cfg(test)]
#[path = "local_edits_tests.rs"]
mod tests;
