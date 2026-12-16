use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};

use super::{
    apply_dialer_proxy_chains, decode_base64, fold_ws_max_early_data, is_reserved_ws_header,
    is_valid_grpc_authority, prune_empty_clash_groups, string_field, ConvertedClashProxy,
};

/// Returns true when a parsed JSON value matches the sing-box configuration schema
/// (top-level object with a non-empty `outbounds` array of flat sing-box outbound objects)
/// and is distinctly NOT a Zero native configuration (which uses `outbound_groups` and
/// nested `outbound.protocol` objects).
pub(crate) fn looks_like_singbox_config(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if obj.contains_key("outbound_groups") {
        return false;
    }
    let Some(outbounds) = obj.get("outbounds").and_then(Value::as_array) else {
        return false;
    };
    if outbounds.is_empty() {
        return false;
    }

    // Zero outbounds wrap protocol fields under a nested `protocol` object.
    if outbounds.iter().any(|item| {
        item.as_object()
            .is_some_and(|o| o.get("protocol").is_some_and(Value::is_object))
    }) {
        return false;
    }

    outbounds.iter().any(|item| {
        let Some(o) = item.as_object() else {
            return false;
        };
        let Some(kind) = o.get("type").and_then(Value::as_str) else {
            return false;
        };
        match kind.trim().to_ascii_lowercase().as_str() {
            "vless" | "vmess" | "trojan" | "shadowsocks" | "ss" | "hysteria2" | "hy2" | "socks"
            | "socks5" | "http" => o.contains_key("server") && o.contains_key("server_port"),
            "wireguard" => {
                o.contains_key("private_key")
                    && (o.contains_key("peers")
                        || (o.contains_key("server") && o.contains_key("server_port")))
            }
            "selector" | "urltest" => o.get("outbounds").is_some_and(Value::is_array),
            _ => false,
        }
    })
}

/// Decode plaintext or Base64-encoded sing-box JSON and convert it to a Zero config value.
pub(crate) fn parse_singbox_text(content: &str) -> AppResult<(Value, &'static str)> {
    let trimmed = strip_bom(content).trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription sing-box JSON must not be empty",
        ));
    }

    if trimmed.starts_with('{') {
        let value: Value = serde_json::from_str(trimmed).map_err(|error| {
            AppError::invalid_argument(format!("subscription sing-box JSON is invalid: {error}"))
        })?;
        if !looks_like_singbox_config(&value) {
            return Err(AppError::invalid_argument(
                "subscription JSON does not match sing-box schema",
            ));
        }
        return Ok((convert_singbox_to_zero(&value)?, "sing-box-converted"));
    }

    let decoded = decode_base64(trimmed)?;
    let decoded_str = String::from_utf8(decoded).map_err(|_| {
        AppError::invalid_argument("subscription decoded sing-box JSON is not valid UTF-8")
    })?;
    let value: Value = serde_json::from_str(strip_bom(&decoded_str).trim()).map_err(|error| {
        AppError::invalid_argument(format!(
            "subscription decoded sing-box JSON is invalid: {error}"
        ))
    })?;
    if !looks_like_singbox_config(&value) {
        return Err(AppError::invalid_argument(
            "subscription decoded JSON does not match sing-box schema",
        ));
    }
    Ok((
        convert_singbox_to_zero(&value)?,
        "sing-box-base64-converted",
    ))
}

/// Convert a parsed sing-box JSON configuration into Zero's native configuration format.
pub(crate) fn convert_singbox_to_zero(root_value: &Value) -> AppResult<Value> {
    convert(root_value, false)
}

pub(super) fn convert_subscription(root_value: &Value) -> AppResult<Value> {
    convert(root_value, true)
}

fn convert(root_value: &Value, strict: bool) -> AppResult<Value> {
    let root = root_value.as_object().ok_or_else(|| {
        AppError::invalid_argument("subscription sing-box root must be a JSON object")
    })?;
    let raw_outbounds = root
        .get("outbounds")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AppError::invalid_argument("subscription sing-box config must contain outbounds array")
        })?;

    let mut declared_user_tags_lower: BTreeSet<String> = BTreeSet::new();
    for entry in raw_outbounds {
        let Some(obj) = entry.as_object() else {
            if strict {
                return Err(AppError::invalid_argument(super::SING_BOX));
            }
            continue;
        };
        let Some(tag) = string_field(obj, "tag") else {
            continue;
        };
        let kind_lower = string_field(obj, "type").map(|s| s.to_ascii_lowercase());
        let is_matching_builtin_alias = match kind_lower.as_deref() {
            Some("direct") => {
                tag.eq_ignore_ascii_case("direct") || tag.eq_ignore_ascii_case("pass")
            }
            Some("block") => {
                tag.eq_ignore_ascii_case("block") || tag.eq_ignore_ascii_case("reject")
            }
            _ => false,
        };
        if !is_matching_builtin_alias {
            declared_user_tags_lower.insert(tag.to_ascii_lowercase());
        }
    }

    let mut special_aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_proxy_tags: BTreeSet<String> = BTreeSet::new();
    let mut skipped_outbound_tags: BTreeSet<String> = BTreeSet::new();
    let mut converted_proxies: Vec<ConvertedClashProxy> = Vec::new();
    let mut raw_groups: Vec<&Map<String, Value>> = Vec::new();
    let mut skipped_incompatible_transport: usize = 0;

    for entry in raw_outbounds {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let tag = string_field(obj, "tag");
        let Some(kind_raw) = string_field(obj, "type") else {
            if strict {
                return Err(AppError::invalid_argument(super::SING_BOX));
            }
            if let Some(t) = tag {
                if !special_aliases.contains_key(&t) && !seen_proxy_tags.contains(&t) {
                    skipped_outbound_tags.insert(t.clone());
                }
                warn_skipped_singbox_outbound();
            }
            continue;
        };
        let kind = kind_raw.to_ascii_lowercase();

        match kind.as_str() {
            "direct" => {
                if let Some(t) = tag {
                    if !is_tag_skipped(&t, &skipped_outbound_tags) {
                        special_aliases.insert(t, "direct".to_string());
                    }
                }
            }
            "block" => {
                if let Some(t) = tag {
                    if !is_tag_skipped(&t, &skipped_outbound_tags) {
                        special_aliases.insert(t, "block".to_string());
                    }
                }
            }
            "dns" => {
                if let Some(t) = tag {
                    skipped_outbound_tags.insert(t);
                }
            }
            "selector" | "urltest" => {
                raw_groups.push(obj);
            }
            _ => {
                let Some(tag) = tag else {
                    if strict {
                        return Err(AppError::invalid_argument(super::SING_BOX));
                    }
                    warn_skipped_singbox_outbound();
                    continue;
                };
                if tag.eq_ignore_ascii_case("direct") || tag.eq_ignore_ascii_case("block") {
                    if strict {
                        return Err(AppError::invalid_argument(super::SING_BOX));
                    }
                    skipped_outbound_tags.insert(tag.clone());
                    warn_skipped_singbox_outbound();
                    continue;
                }
                let protocol = match build_singbox_protocol(&kind, obj) {
                    Ok(protocol) => protocol,
                    Err(reason) => {
                        if strict {
                            return Err(AppError::invalid_argument(super::SING_BOX));
                        }
                        if reason.contains("transport") || reason.contains("REALITY") {
                            skipped_incompatible_transport += 1;
                        }
                        skipped_outbound_tags.insert(tag.clone());
                        warn_skipped_singbox_outbound();
                        continue;
                    }
                };
                if !seen_proxy_tags.insert(tag.clone()) {
                    if strict {
                        return Err(AppError::invalid_argument(super::SING_BOX));
                    }
                    continue;
                }
                let detour = string_field(obj, "detour");
                let mut outbound = Map::new();
                outbound.insert("tag".to_string(), Value::String(tag.clone()));
                outbound.insert("protocol".to_string(), Value::Object(protocol));
                converted_proxies.push(ConvertedClashProxy {
                    tag,
                    outbound: Value::Object(outbound),
                    dialer_proxy: detour,
                });
            }
        }
    }

    if converted_proxies.is_empty() {
        if skipped_incompatible_transport > 0 {
            return Err(AppError::invalid_argument(
                "subscription sing-box config nodes declare incompatible explicit transport (for example VLESS REALITY only supports TCP); refusing to downgrade to raw TCP",
            ));
        }
        return Err(AppError::invalid_argument(
            "subscription sing-box config contains no supported proxy nodes",
        ));
    }

    // Pre-scan declared groups before converting any group so every skipped group tag
    // (reserved built-in name, duplicate/collision, or missing/empty members) is registered
    // in `skipped_outbound_tags` before earlier groups resolve references.
    let mut known_tags = seen_proxy_tags.clone();
    let mut eligible_groups: Vec<(String, &Map<String, Value>)> = Vec::new();
    let mut seen_group_tags: BTreeSet<String> = BTreeSet::new();
    for group in raw_groups {
        let tag = string_field(group, "tag");
        let kind = string_field(group, "type")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let explicit_default = if kind == "selector" {
            parse_singbox_selector_default(group, tag.as_deref().unwrap_or("<unnamed>"))?
        } else {
            None
        };
        let Some(tag) = tag else {
            continue;
        };
        if tag.eq_ignore_ascii_case("direct") || tag.eq_ignore_ascii_case("block") {
            if !special_aliases.contains_key(&tag) {
                skipped_outbound_tags.insert(tag.clone());
            }
            warn_skipped_singbox_outbound();
            continue;
        }
        if seen_proxy_tags.contains(&tag) || !seen_group_tags.insert(tag.clone()) {
            continue;
        }
        let has_members = group
            .get("outbounds")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty());
        if !has_members {
            if let Some(default_raw) = explicit_default {
                return Err(AppError::invalid_argument(format!(
                    "sing-box 策略组 '{tag}' 显式声明的默认出口 '{default_raw}' 不可用或已被跳过，已拒绝更新并保留旧配置"
                )));
            }
            skipped_outbound_tags.insert(tag);
            continue;
        }
        known_tags.insert(tag.clone());
        eligible_groups.push((tag, group));
    }

    let mut outbound_groups: Vec<Value> = Vec::new();
    let mut declared_group_tags: Vec<String> = Vec::new();
    let mut explicit_group_defaults: Vec<(String, String)> = Vec::new();
    for (tag, group) in eligible_groups {
        declared_group_tags.push(tag.clone());
        if let Some(converted) = convert_singbox_group(
            group,
            &tag,
            &known_tags,
            &special_aliases,
            &skipped_outbound_tags,
            &declared_user_tags_lower,
        )? {
            if let Some(default_tag) = converted.get("default").and_then(Value::as_str) {
                explicit_group_defaults.push((tag.clone(), default_tag.to_string()));
            }
            outbound_groups.push(converted);
        } else {
            skipped_outbound_tags.insert(tag);
        }
    }

    prune_empty_clash_groups(&mut outbound_groups, &seen_proxy_tags, &mut known_tags);
    for group_tag in declared_group_tags {
        if !outbound_groups
            .iter()
            .any(|group| group.get("tag").and_then(Value::as_str) == Some(group_tag.as_str()))
        {
            skipped_outbound_tags.insert(group_tag);
        }
    }

    for (group_tag, default_tag) in explicit_group_defaults {
        let preserved = outbound_groups.iter().any(|group| {
            group.get("tag").and_then(Value::as_str) == Some(group_tag.as_str())
                && group
                    .get("outbounds")
                    .and_then(Value::as_array)
                    .is_some_and(|members| {
                        members
                            .iter()
                            .filter_map(Value::as_str)
                            .any(|member| member == default_tag)
                    })
        });
        if !preserved {
            return Err(AppError::invalid_argument(format!(
                "sing-box 策略组 '{group_tag}' 显式声明的默认出口 '{default_tag}' 因成员不可用而被移除，已拒绝更新并保留旧配置"
            )));
        }
    }

    // Resolve detour references that point to a custom-tagged direct/block outbound only when
    // that tag has never been recorded as skipped and is not an active proxy/group tag.
    for proxy in &mut converted_proxies {
        if let Some(ref detour) = proxy.dialer_proxy {
            if is_tag_skipped(detour, &skipped_outbound_tags) || known_tags.contains(detour) {
                continue;
            }
            if let Some(mapped) = special_aliases.get(detour) {
                if mapped == "direct" {
                    proxy.dialer_proxy = None;
                } else {
                    proxy.dialer_proxy = Some(mapped.clone());
                }
            }
        }
    }

    let (outbounds, dropped_relay_tags) = apply_dialer_proxy_chains(
        converted_proxies,
        &mut outbound_groups,
        &mut known_tags,
        &skipped_outbound_tags,
    )?;

    let raw_final_target = match root
        .get("route")
        .and_then(Value::as_object)
        .and_then(|route| route.get("final"))
    {
        None => None,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(AppError::invalid_argument(
                    "sing-box 显式声明的 route.final 不能为空字符串，已拒绝更新并保留旧配置",
                ));
            }
            Some(trimmed.to_string())
        }
        Some(_) => {
            return Err(AppError::invalid_argument(
                "sing-box 显式声明的 route.final 必须为非空字符串（不支持数组、对象、数字、布尔或空值），已拒绝更新并保留旧配置",
            ));
        }
    };

    // Resolve explicit route.final strictly (fail closed if skipped/unavailable);
    // only derive a fallback when route.final is omitted.
    let final_outbound = match raw_final_target {
        Some(target) => {
            let trimmed = target.trim();
            if dropped_relay_tags.contains(trimmed)
                || (!special_aliases.contains_key(trimmed)
                    && !known_tags.contains(trimmed)
                    && dropped_relay_tags
                        .iter()
                        .any(|tag| tag.eq_ignore_ascii_case(trimmed)))
            {
                return Err(AppError::invalid_argument(format!(
                    "sing-box 默认出口 '{target}' 指向校验失败的 detour 中转节点，已拒绝更新并保留旧配置"
                )));
            }
            if skipped_outbound_tags.contains(trimmed) {
                return Err(AppError::invalid_argument(format!(
                    "sing-box 显式声明的默认出口 '{target}' 不可用或已被跳过，已拒绝更新并保留旧配置"
                )));
            }
            resolve_singbox_ref(
                trimmed,
                &known_tags,
                &special_aliases,
                &skipped_outbound_tags,
                &declared_user_tags_lower,
            )
            .ok_or_else(|| {
                AppError::invalid_argument(format!(
                    "sing-box 显式声明的默认出口 '{target}' 不可用或已被跳过，已拒绝更新并保留旧配置"
                ))
            })?
        }
        None => outbound_groups
            .first()
            .and_then(|group| group.get("tag").and_then(Value::as_str))
            .or_else(|| {
                outbounds
                    .iter()
                    .filter(|node| !crate::services::proxy_config::subscription_options::is_builtin_or_special_outbound(node))
                    .find_map(|node| node.get("tag").and_then(Value::as_str))
            })
            .unwrap_or("direct")
            .to_string(),
    };

    Ok(json!({
        "outbounds": outbounds,
        "outbound_groups": outbound_groups,
        "route": {
            "rule_sets": [],
            "rules": [],
            "final": { "type": "route", "outbound": final_outbound }
        }
    }))
}

fn strip_bom(input: &str) -> &str {
    input.strip_prefix('\u{feff}').unwrap_or(input)
}

fn warn_skipped_singbox_outbound() {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.singbox.outbound_skipped",
        None,
    );
}

fn is_tag_skipped(tag: &str, skipped_outbound_tags: &BTreeSet<String>) -> bool {
    skipped_outbound_tags.contains(tag)
        || skipped_outbound_tags
            .iter()
            .any(|skipped| skipped.eq_ignore_ascii_case(tag))
}

fn resolve_singbox_ref(
    raw: &str,
    known_tags: &BTreeSet<String>,
    aliases: &BTreeMap<String, String>,
    skipped_outbound_tags: &BTreeSet<String>,
    declared_user_tags_lower: &BTreeSet<String>,
) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || skipped_outbound_tags.contains(trimmed) {
        return None;
    }
    if let Some(mapped) = aliases.get(trimmed) {
        if !is_tag_skipped(trimmed, skipped_outbound_tags) {
            return Some(mapped.clone());
        }
        return None;
    }
    if known_tags.contains(trimmed) {
        return Some(trimmed.to_string());
    }
    let trimmed_lower = trimmed.to_ascii_lowercase();
    if declared_user_tags_lower.contains(&trimmed_lower)
        || is_tag_skipped(trimmed, skipped_outbound_tags)
    {
        return None;
    }
    match trimmed.to_ascii_uppercase().as_str() {
        "DIRECT" | "PASS" => Some("direct".to_string()),
        "BLOCK" | "REJECT" => Some("block".to_string()),
        _ => None,
    }
}

fn parse_singbox_selector_default(
    group: &Map<String, Value>,
    tag: &str,
) -> AppResult<Option<String>> {
    match group.get("default") {
        None => Ok(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(AppError::invalid_argument(format!(
                    "sing-box 策略组 '{tag}' 显式声明的 default 不能为空字符串，已拒绝更新并保留旧配置"
                )));
            }
            Ok(Some(trimmed.to_string()))
        }
        Some(_) => Err(AppError::invalid_argument(format!(
            "sing-box 策略组 '{tag}' 显式声明的 default 必须为非空字符串，已拒绝更新并保留旧配置"
        ))),
    }
}

fn convert_singbox_group(
    group: &Map<String, Value>,
    tag: &str,
    known_tags: &BTreeSet<String>,
    aliases: &BTreeMap<String, String>,
    skipped_outbound_tags: &BTreeSet<String>,
    declared_user_tags_lower: &BTreeSet<String>,
) -> AppResult<Option<Value>> {
    let Some(kind) = string_field(group, "type").map(|s| s.to_ascii_lowercase()) else {
        return Ok(None);
    };
    let explicit_default = if kind == "selector" {
        parse_singbox_selector_default(group, tag)?
    } else {
        None
    };
    let Some(raw_members) = group.get("outbounds").and_then(Value::as_array) else {
        if let Some(default_raw) = explicit_default {
            return Err(AppError::invalid_argument(format!(
                "sing-box 策略组 '{tag}' 显式声明的默认出口 '{default_raw}' 不可用或已被跳过，已拒绝更新并保留旧配置"
            )));
        }
        return Ok(None);
    };

    let mut members = Vec::new();
    let mut seen = BTreeSet::new();
    for member in raw_members.iter().filter_map(Value::as_str) {
        if let Some(resolved) = resolve_singbox_ref(
            member,
            known_tags,
            aliases,
            skipped_outbound_tags,
            declared_user_tags_lower,
        ) {
            if resolved != tag && seen.insert(resolved.clone()) {
                members.push(Value::String(resolved));
            }
        }
    }
    if members.is_empty() {
        if let Some(default_raw) = explicit_default {
            return Err(AppError::invalid_argument(format!(
                "sing-box 策略组 '{tag}' 显式声明的默认出口 '{default_raw}' 不可用或已被跳过，已拒绝更新并保留旧配置"
            )));
        }
        return Ok(None);
    }

    let mut converted = Map::new();
    converted.insert("tag".to_string(), Value::String(tag.to_string()));
    match kind.as_str() {
        "selector" => {
            converted.insert("type".to_string(), json!("selector"));
            converted.insert("outbounds".to_string(), Value::Array(members));
            if let Some(default_raw) = explicit_default {
                let Some(default_tag) = resolve_singbox_ref(
                    &default_raw,
                    known_tags,
                    aliases,
                    skipped_outbound_tags,
                    declared_user_tags_lower,
                )
                .filter(|resolved| seen.contains(resolved)) else {
                    return Err(AppError::invalid_argument(format!(
                        "sing-box 策略组 '{tag}' 显式声明的默认出口 '{default_raw}' 不可用或已被跳过，已拒绝更新并保留旧配置"
                    )));
                };
                converted.insert("default".to_string(), Value::String(default_tag));
            }
        }
        "urltest" => {
            converted.insert("type".to_string(), json!("url_test"));
            converted.insert("outbounds".to_string(), Value::Array(members));
            if let Some(url) = string_field(group, "url") {
                if url.starts_with("http://") {
                    converted.insert("url".to_string(), Value::String(url));
                } else if let Some(rest) = url.strip_prefix("https://") {
                    converted.insert("url".to_string(), Value::String(format!("http://{rest}")));
                }
            }
            if let Some(interval) = group.get("interval").and_then(parse_duration_seconds) {
                converted.insert("interval_seconds".to_string(), json!(interval));
            }
            if let Some(tolerance) = group.get("tolerance").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|raw| raw.trim().parse().ok()))
            }) {
                converted.insert("tolerance_ms".to_string(), json!(tolerance));
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(Value::Object(converted)))
}

fn parse_duration_seconds(value: &Value) -> Option<u64> {
    if let Some(secs) = value.as_u64() {
        return (secs > 0).then_some(secs);
    }
    let raw = value.as_str()?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(secs) = raw.parse::<u64>() {
        return (secs > 0).then_some(secs);
    }
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut total_secs = 0u64;
    let mut parsed_any = false;
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
        let amount: u64 = raw[start..i].parse().ok()?;
        let unit_start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let unit = &raw[unit_start..i];
        let multiplier = match unit {
            "h" | "H" => 3600,
            "m" | "M" => 60,
            "s" | "S" => 1,
            "ms" | "MS" => {
                total_secs = total_secs.saturating_add(amount / 1000);
                parsed_any = true;
                continue;
            }
            _ => return None,
        };
        total_secs = total_secs.saturating_add(amount.saturating_mul(multiplier));
        parsed_any = true;
    }
    (parsed_any && total_secs > 0).then_some(total_secs)
}

fn singbox_server_port(obj: &Map<String, Value>) -> Option<(String, u16)> {
    let server = string_field(obj, "server")?;
    let port = obj
        .get("server_port")
        .or_else(|| obj.get("port"))
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        })
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p != 0)?;
    Some((server, port))
}

pub(super) fn build_singbox_protocol(
    kind: &str,
    obj: &Map<String, Value>,
) -> Result<Map<String, Value>, &'static str> {
    match kind {
        "vless" => build_singbox_vless(obj),
        "vmess" => build_singbox_vmess(obj),
        "trojan" => build_singbox_trojan(obj),
        "shadowsocks" | "ss" => {
            build_singbox_shadowsocks(obj).ok_or("unsupported or incomplete shadowsocks outbound")
        }
        "hysteria2" | "hy2" => {
            build_singbox_hysteria2(obj).ok_or("unsupported or incomplete hysteria2 outbound")
        }
        "socks" | "socks5" => {
            build_singbox_socks(obj).ok_or("unsupported or incomplete socks outbound")
        }
        "http" => build_singbox_http(obj).ok_or("unsupported or incomplete http outbound"),
        "wireguard" => {
            build_singbox_wireguard(obj).ok_or("unsupported or incomplete wireguard outbound")
        }
        _ => Err("unsupported outbound type"),
    }
}

fn has_singbox_non_tcp_transport(obj: &Map<String, Value>) -> bool {
    let Some(raw_transport) = obj.get("transport") else {
        return false;
    };
    if raw_transport.is_null() {
        return false;
    }
    let Some(transport) = raw_transport.as_object() else {
        return true;
    };
    if transport.is_empty() {
        return false;
    }
    match string_field(transport, "type").map(|s| s.to_ascii_lowercase()) {
        Some(kind) if matches!(kind.as_str(), "tcp" | "raw") => false,
        _ => true,
    }
}

fn build_singbox_vless(obj: &Map<String, Value>) -> Result<Map<String, Value>, &'static str> {
    let (server, port) = singbox_server_port(obj).ok_or("vless missing server or port")?;
    let id = string_field(obj, "uuid")
        .or_else(|| string_field(obj, "id"))
        .ok_or("vless missing uuid")?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vless"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    if let Some(flow) = string_field(obj, "flow") {
        p.insert("flow".to_string(), json!(flow));
    }
    if let Some(reality) = build_singbox_reality(obj) {
        // Zero VLESS forbids setting both `tls` and `reality`, and `reality`
        // supports raw TCP only. Never silently strip non-TCP transport to TCP.
        if has_singbox_non_tcp_transport(obj) {
            return Err("VLESS REALITY does not support non-TCP transport");
        }
        p.insert("reality".to_string(), Value::Object(reality));
    } else {
        if let Some(tls) = build_singbox_tls(obj) {
            p.insert("tls".to_string(), Value::Object(tls));
        }
        attach_singbox_transport(obj, &mut p, true)?;
    }
    Ok(p)
}

fn build_singbox_vmess(obj: &Map<String, Value>) -> Result<Map<String, Value>, &'static str> {
    let (server, port) = singbox_server_port(obj).ok_or("vmess missing server or port")?;
    let id = string_field(obj, "uuid")
        .or_else(|| string_field(obj, "id"))
        .ok_or("vmess missing uuid")?;
    let cipher = string_field(obj, "security")
        .or_else(|| string_field(obj, "cipher"))
        .unwrap_or_else(|| "auto".to_string());
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vmess"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    p.insert("cipher".to_string(), json!(cipher));
    if let Some(tls) = build_singbox_tls(obj) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    attach_singbox_transport(obj, &mut p, false)?;
    Ok(p)
}

fn build_singbox_trojan(obj: &Map<String, Value>) -> Result<Map<String, Value>, &'static str> {
    let (server, port) = singbox_server_port(obj).ok_or("trojan missing server or port")?;
    let password = string_field(obj, "password").ok_or("trojan missing password")?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("trojan"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(tls) = singbox_enabled_tls_obj(obj) {
        if let Some(sni) = string_field(tls, "server_name") {
            p.insert("sni".to_string(), json!(sni));
        }
        if tls.get("insecure").and_then(Value::as_bool) == Some(true) {
            p.insert("insecure".to_string(), json!(true));
        }
        if let Some(fp) = extract_singbox_utls_fingerprint(tls) {
            p.insert("client_fingerprint".to_string(), json!(fp));
        }
    }
    attach_singbox_transport(obj, &mut p, false)?;
    Ok(p)
}

fn build_singbox_shadowsocks(obj: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = singbox_server_port(obj)?;
    let cipher = string_field(obj, "method")
        .or_else(|| string_field(obj, "cipher"))
        .unwrap_or_else(|| "aes-256-gcm".to_string());
    let password = obj
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut p = Map::new();
    p.insert("type".to_string(), json!("shadowsocks"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("cipher".to_string(), json!(cipher));
    p.insert("password".to_string(), json!(password));
    if let Some(command) = string_field(obj, "plugin").filter(|c| !c.contains('\0')) {
        let mut plugin = Map::new();
        plugin.insert("command".to_string(), json!(command));
        if let Some(opts) = string_field(obj, "plugin_opts").filter(|o| !o.contains('\0')) {
            plugin.insert("options".to_string(), json!(opts));
        }
        p.insert("plugin".to_string(), Value::Object(plugin));
    }
    Some(p)
}

fn build_singbox_hysteria2(obj: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = singbox_server_port(obj)?;
    let password = string_field(obj, "password")?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("hysteria2"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));

    if let Some(up_mbps) = obj
        .get("up_mbps")
        .and_then(Value::as_u64)
        .filter(|v| *v > 0)
    {
        p.insert("up_bps".to_string(), json!(up_mbps.saturating_mul(125_000)));
    }
    if let Some(down_mbps) = obj
        .get("down_mbps")
        .and_then(Value::as_u64)
        .filter(|v| *v > 0)
    {
        p.insert(
            "down_bps".to_string(),
            json!(down_mbps.saturating_mul(125_000)),
        );
    }

    if let Some(tls) = singbox_enabled_tls_obj(obj) {
        if let Some(sni) = string_field(tls, "server_name") {
            p.insert("server_name".to_string(), json!(sni));
        }
        if tls.get("insecure").and_then(Value::as_bool) == Some(true) {
            p.insert("insecure".to_string(), json!(true));
        }
        if let Some(fp) = extract_singbox_utls_fingerprint(tls) {
            p.insert("client_fingerprint".to_string(), json!(fp));
        }
    }

    if let Some(obfs) = obj.get("obfs").and_then(Value::as_object) {
        let obfs_type = string_field(obfs, "type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if obfs_type == "salamander" {
            if let Some(obfs_pw) = string_field(obfs, "password") {
                p.insert(
                    "transport".to_string(),
                    json!({
                        "obfs": {
                            "type": "salamander",
                            "password": obfs_pw
                        }
                    }),
                );
            }
        }
    }
    Some(p)
}

fn build_singbox_socks(obj: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = singbox_server_port(obj)?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("socks5"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    if let Some(username) = string_field(obj, "username") {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = string_field(obj, "password") {
        p.insert("password".to_string(), json!(password));
    }
    Some(p)
}

fn build_singbox_http(obj: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = singbox_server_port(obj)?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("http"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    if let Some(username) = string_field(obj, "username") {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = string_field(obj, "password") {
        p.insert("password".to_string(), json!(password));
    }
    if singbox_enabled_tls_obj(obj).is_some() {
        p.insert("tls".to_string(), json!(true));
    }
    Some(p)
}

fn build_singbox_wireguard(obj: &Map<String, Value>) -> Option<Map<String, Value>> {
    let private_key = string_field(obj, "private_key")?;
    let addresses = string_or_array(obj.get("local_address").or_else(|| obj.get("address")));
    if addresses.is_empty() {
        return None;
    }

    let mut peers = Vec::new();
    if let Some(raw_peers) = obj.get("peers").and_then(Value::as_array) {
        for raw_peer in raw_peers {
            let Some(peer_obj) = raw_peer.as_object() else {
                continue;
            };
            let Some((server, port)) = singbox_server_port(peer_obj) else {
                continue;
            };
            let Some(public_key) = string_field(peer_obj, "public_key") else {
                continue;
            };
            let allowed_ips = {
                let list = string_or_array(peer_obj.get("allowed_ips"));
                if list.is_empty() {
                    vec!["0.0.0.0/0".to_string(), "::/0".to_string()]
                } else {
                    list
                }
            };
            let mut peer = Map::new();
            peer.insert("public_key".to_string(), json!(public_key));
            peer.insert(
                "endpoint".to_string(),
                json!(format_endpoint(&server, port)),
            );
            peer.insert("allowed_ips".to_string(), json!(allowed_ips));
            if let Some(psk) = string_field(peer_obj, "pre_shared_key") {
                peer.insert("pre_shared_key".to_string(), json!(psk));
            }
            if let Some(keepalive) = peer_obj
                .get("persistent_keepalive_interval")
                .or_else(|| peer_obj.get("keepalive_secs"))
                .and_then(Value::as_u64)
                .and_then(|v| u16::try_from(v).ok())
            {
                peer.insert("keepalive_secs".to_string(), json!(keepalive));
            }
            if let Some(reserved) = parse_wireguard_reserved(peer_obj.get("reserved")) {
                peer.insert("reserved".to_string(), json!(reserved));
            }
            peers.push(Value::Object(peer));
        }
    } else if let (Some((server, port)), Some(public_key)) = (
        singbox_server_port(obj),
        string_field(obj, "peer_public_key").or_else(|| string_field(obj, "public_key")),
    ) {
        let mut peer = Map::new();
        peer.insert("public_key".to_string(), json!(public_key));
        peer.insert(
            "endpoint".to_string(),
            json!(format_endpoint(&server, port)),
        );
        peer.insert("allowed_ips".to_string(), json!(["0.0.0.0/0", "::/0"]));
        if let Some(psk) = string_field(obj, "pre_shared_key") {
            peer.insert("pre_shared_key".to_string(), json!(psk));
        }
        if let Some(reserved) = parse_wireguard_reserved(obj.get("reserved")) {
            peer.insert("reserved".to_string(), json!(reserved));
        }
        peers.push(Value::Object(peer));
    }

    if peers.is_empty() {
        return None;
    }

    let mut p = Map::new();
    p.insert("type".to_string(), json!("wireguard"));
    p.insert("private_key".to_string(), json!(private_key));
    p.insert("addresses".to_string(), json!(addresses));
    if let Some(mtu) = obj
        .get("mtu")
        .and_then(Value::as_u64)
        .and_then(|v| u16::try_from(v).ok())
        .filter(|v| *v > 0)
    {
        p.insert("mtu".to_string(), json!(mtu));
    }
    p.insert("peers".to_string(), Value::Array(peers));
    Some(p)
}

fn format_endpoint(server: &str, port: u16) -> String {
    if server.contains(':') && !server.starts_with('[') {
        format!("[{server}]:{port}")
    } else {
        format!("{server}:{port}")
    }
}

fn parse_wireguard_reserved(value: Option<&Value>) -> Option<Vec<u8>> {
    let value = value?;
    if let Some(arr) = value.as_array() {
        let bytes: Option<Vec<u8>> = arr
            .iter()
            .map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
            .collect();
        let bytes = bytes?;
        return (!bytes.is_empty()).then_some(bytes);
    }
    if let Some(encoded) = value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        let bytes = decode_base64(encoded).ok()?;
        return (!bytes.is_empty()).then_some(bytes);
    }
    None
}

fn string_or_array(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Vec::new()
            } else {
                vec![trimmed.to_string()]
            }
        }
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn singbox_enabled_tls_obj(obj: &Map<String, Value>) -> Option<&Map<String, Value>> {
    let tls = obj.get("tls")?.as_object()?;
    if tls.get("enabled").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    // sing-box requires `tls.enabled: true` to enable TLS.
    if tls.get("enabled").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    Some(tls)
}

fn extract_singbox_utls_fingerprint(tls: &Map<String, Value>) -> Option<String> {
    let utls = tls.get("utls").and_then(Value::as_object)?;
    if utls.get("enabled").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    string_field(utls, "fingerprint").filter(|fp| !fp.eq_ignore_ascii_case("none"))
}

fn build_singbox_reality(obj: &Map<String, Value>) -> Option<Map<String, Value>> {
    let tls = singbox_enabled_tls_obj(obj)?;
    let reality = tls.get("reality").and_then(Value::as_object)?;
    if reality.get("enabled").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let public_key = string_field(reality, "public_key")?;
    let mut out = Map::new();
    out.insert("public_key".to_string(), json!(public_key));
    if let Some(short_id) = string_field(reality, "short_id") {
        out.insert("short_id".to_string(), json!(short_id));
    }
    if let Some(server_name) = string_field(tls, "server_name") {
        out.insert("server_name".to_string(), json!(server_name));
    }
    if let Some(fp) = extract_singbox_utls_fingerprint(tls) {
        out.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(out)
}

fn build_singbox_tls(obj: &Map<String, Value>) -> Option<Map<String, Value>> {
    let tls = singbox_enabled_tls_obj(obj)?;
    let mut out = Map::new();
    if let Some(server_name) = string_field(tls, "server_name") {
        out.insert("server_name".to_string(), json!(server_name));
    }
    if tls.get("insecure").and_then(Value::as_bool) == Some(true) {
        out.insert("insecure".to_string(), json!(true));
    }
    if tls.get("disable_sni").and_then(Value::as_bool) == Some(true) {
        out.insert("disable_sni".to_string(), json!(true));
    }
    let alpn = string_or_array(tls.get("alpn"));
    if !alpn.is_empty() {
        out.insert("alpn".to_string(), json!(alpn));
    }
    if let Some(fp) = extract_singbox_utls_fingerprint(tls) {
        out.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(out)
}

fn extract_header_value(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        return Some(s.to_string());
    }
    value
        .as_array()
        .and_then(|arr| arr.iter().find_map(Value::as_str))
        .map(ToString::to_string)
}

fn attach_singbox_transport(
    obj: &Map<String, Value>,
    protocol: &mut Map<String, Value>,
    allow_vless_extras: bool,
) -> Result<(), &'static str> {
    let Some(raw_transport) = obj.get("transport") else {
        return Ok(());
    };
    if raw_transport.is_null() {
        return Ok(());
    }
    let Some(transport) = raw_transport.as_object() else {
        return Err("invalid explicit transport object");
    };
    if transport.is_empty() {
        return Ok(());
    }
    let Some(kind) = string_field(transport, "type").map(|s| s.to_ascii_lowercase()) else {
        return Err("explicit transport missing type");
    };
    match kind.as_str() {
        "tcp" | "raw" => Ok(()),
        "ws" => {
            let mut ws = Map::new();
            let raw_path = string_field(transport, "path").unwrap_or_else(|| "/".to_string());
            let max_early_data = transport
                .get("max_early_data")
                .and_then(Value::as_u64)
                .filter(|v| *v > 0);
            let effective_path = match max_early_data {
                Some(ed) => fold_ws_max_early_data(&raw_path, ed),
                None => raw_path,
            };
            ws.insert("path".to_string(), json!(effective_path));

            let mut ws_host = string_field(transport, "host");
            let mut custom_headers = Map::new();
            if let Some(headers) = transport.get("headers").and_then(Value::as_object) {
                for (key, value) in headers {
                    let Some(val_str) = extract_header_value(value) else {
                        continue;
                    };
                    let key_lower = key.to_ascii_lowercase();
                    if key_lower == "host" {
                        let trimmed = val_str.trim();
                        if ws_host.is_none() && !trimmed.is_empty() {
                            ws_host = Some(trimmed.to_string());
                        }
                    } else if !is_reserved_ws_header(&key_lower) {
                        custom_headers.insert(key.clone(), Value::String(val_str));
                    }
                }
            }
            if let Some(host) = ws_host {
                ws.insert("host".to_string(), json!(host));
            }
            if !custom_headers.is_empty() {
                ws.insert("headers".to_string(), Value::Object(custom_headers));
            }
            protocol.insert("ws".to_string(), Value::Object(ws));
            Ok(())
        }
        "grpc" => {
            let Some(service_name) = string_field(transport, "service_name") else {
                return Err("grpc transport missing service_name");
            };
            let mut grpc = Map::new();
            grpc.insert("service_names".to_string(), json!([service_name]));
            if let Some(authority) = string_field(transport, "authority")
                .or_else(|| string_field(transport, "host"))
                .filter(|v| is_valid_grpc_authority(v))
            {
                grpc.insert("authority".to_string(), json!(authority));
            }
            protocol.insert("grpc".to_string(), Value::Object(grpc));
            Ok(())
        }
        "httpupgrade" if allow_vless_extras => {
            let mut hu = Map::new();
            hu.insert(
                "path".to_string(),
                json!(string_field(transport, "path").unwrap_or_else(|| "/".to_string())),
            );
            let mut hu_host = string_field(transport, "host");
            let mut custom_headers = Map::new();
            if let Some(headers) = transport.get("headers").and_then(Value::as_object) {
                for (key, value) in headers {
                    let Some(val_str) = extract_header_value(value) else {
                        continue;
                    };
                    let key_lower = key.to_ascii_lowercase();
                    if key_lower == "host" {
                        let trimmed = val_str.trim();
                        if hu_host.is_none() && !trimmed.is_empty() {
                            hu_host = Some(trimmed.to_string());
                        }
                    } else if !is_reserved_ws_header(&key_lower) {
                        custom_headers.insert(key.clone(), Value::String(val_str));
                    }
                }
            }
            if let Some(host) = hu_host {
                hu.insert("host".to_string(), json!(host));
            }
            if !custom_headers.is_empty() {
                hu.insert("headers".to_string(), Value::Object(custom_headers));
            }
            protocol.insert("http_upgrade".to_string(), Value::Object(hu));
            Ok(())
        }
        "http" if allow_vless_extras => {
            let mut h2 = Map::new();
            h2.insert(
                "path".to_string(),
                json!(string_field(transport, "path").unwrap_or_else(|| "/".to_string())),
            );
            if let Some(host) = string_or_array(transport.get("host")).into_iter().next() {
                h2.insert("host".to_string(), json!(host));
            }
            protocol.insert("h2".to_string(), Value::Object(h2));
            Ok(())
        }
        _ => Err("unsupported explicit transport type"),
    }
}
