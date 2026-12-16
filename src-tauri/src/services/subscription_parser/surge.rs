use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};

use super::{
    apply_dialer_proxy_chains, decode_base64, is_reserved_ws_header, is_valid_grpc_authority,
    prune_empty_clash_groups, ConvertedClashProxy,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurgeSection {
    None,
    Proxy,
    ProxyGroup,
    Rule,
    Other,
}

/// Returns true when the text looks like a Surge / Shadowrocket INI profile
/// containing a `[Proxy]` section with at least one `name = value` definition.
pub(crate) fn looks_like_surge_config(content: &str) -> bool {
    let mut section = SurgeSection::None;
    for raw_line in strip_bom(content).lines() {
        let line = raw_line.trim();
        if line.is_empty() || is_comment_line(line) {
            continue;
        }
        if let Some(header) = parse_section_header(line) {
            section = header;
            continue;
        }
        if section == SurgeSection::Proxy && line.contains('=') {
            return true;
        }
    }
    false
}

/// Try decoding Base64 content as a UTF-8 Surge INI document.
/// Propagates explicit 8 MiB Base64 budget errors instead of swallowing them.
pub(crate) fn decode_base64_surge_config(content: &str) -> AppResult<Option<String>> {
    let decoded = match decode_base64(content) {
        Ok(bytes) => bytes,
        Err(error) if super::is_base64_budget_exceeded_error(&error) => return Err(error),
        Err(_) => return Ok(None),
    };
    let Ok(text) = String::from_utf8(decoded) else {
        return Ok(None);
    };
    if looks_like_surge_config(&text) {
        Ok(Some(text))
    } else {
        Ok(None)
    }
}

/// Parse plaintext or Base64-encoded Surge / Shadowrocket INI into a Zero config value.
pub(crate) fn parse_surge_text(content: &str) -> AppResult<(Value, &'static str)> {
    let trimmed = strip_bom(content).trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription Surge config must not be empty",
        ));
    }
    if looks_like_surge_config(trimmed) {
        return Ok((convert_surge_to_zero(trimmed)?, "surge-converted"));
    }
    if let Some(decoded) = decode_base64_surge_config(trimmed)? {
        return Ok((convert_surge_to_zero(&decoded)?, "surge-base64-converted"));
    }
    Err(AppError::invalid_argument(
        "subscription content does not contain a valid Surge [Proxy] section",
    ))
}

/// Convert a Surge / Shadowrocket INI configuration into Zero's native configuration format.
pub(crate) fn convert_surge_to_zero(content: &str) -> AppResult<Value> {
    convert(content, false)
}

pub(super) fn has_section_first(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !is_comment_line(line))
        .is_some_and(|line| parse_section_header(line).is_some())
}

pub(super) fn convert_subscription(content: &str) -> AppResult<Value> {
    convert(content, true)
}

pub(super) fn inventory_parts(content: &str) -> (Vec<Value>, Vec<&str>, Vec<&str>) {
    let mut section = SurgeSection::None;
    let mut leaves = Vec::new();
    let mut rules = Vec::new();
    let mut groups = Vec::new();
    for line in content.lines().map(str::trim) {
        if line.is_empty() || is_comment_line(line) {
            continue;
        }
        if let Some(header) = parse_section_header(line) {
            section = header;
            continue;
        }
        match section {
            SurgeSection::Rule => rules.push(line),
            SurgeSection::ProxyGroup => groups.push(line),
            SurgeSection::Proxy => {
                let Some((tag, raw)) = line.split_once('=') else {
                    continue;
                };
                let parts = split_csv_preserving_quotes(raw.trim());
                let Some(kind) = parts.first() else { continue };
                if let Some((protocol, None)) =
                    build_surge_protocol(&kind.trim().to_ascii_lowercase(), &parts[1..])
                {
                    leaves.push(json!({"tag":tag.trim(), "protocol":protocol}));
                }
            }
            _ => {}
        }
    }
    (leaves, rules, groups)
}

fn convert(content: &str, strict: bool) -> AppResult<Value> {
    let mut section = SurgeSection::None;
    let mut proxy_lines: Vec<(String, String)> = Vec::new();
    let mut group_lines: Vec<(String, String)> = Vec::new();
    let mut skipped_outbound_tags: BTreeSet<String> = BTreeSet::new();
    let mut final_rule_target: Option<String> = None;

    for raw_line in strip_bom(content).lines() {
        let line = raw_line.trim();
        if line.is_empty() || is_comment_line(line) {
            continue;
        }
        if let Some(header) = parse_section_header(line) {
            section = header;
            continue;
        }
        match section {
            SurgeSection::Proxy => {
                if let Some((lhs, rhs)) = line.split_once('=') {
                    let tag = lhs.trim();
                    let rhs = rhs.trim();
                    if !tag.is_empty() && !rhs.is_empty() {
                        proxy_lines.push((tag.to_string(), rhs.to_string()));
                    } else {
                        if !tag.is_empty() {
                            skipped_outbound_tags.insert(tag.to_string());
                        }
                        warn_skipped_surge_line();
                        if strict {
                            return Err(AppError::invalid_argument(super::SURGE));
                        }
                    }
                } else {
                    warn_skipped_surge_line();
                    if strict {
                        return Err(AppError::invalid_argument(super::SURGE));
                    }
                }
            }
            SurgeSection::ProxyGroup => {
                if let Some((lhs, rhs)) = line.split_once('=') {
                    let tag = lhs.trim();
                    let rhs = rhs.trim();
                    if !tag.is_empty() && !rhs.is_empty() {
                        group_lines.push((tag.to_string(), rhs.to_string()));
                    } else {
                        if !tag.is_empty() {
                            skipped_outbound_tags.insert(tag.to_string());
                        }
                        warn_skipped_surge_line();
                    }
                } else {
                    warn_skipped_surge_line();
                }
            }
            SurgeSection::Rule => {
                let parts: Vec<&str> = line.split(',').map(str::trim).collect();
                if parts
                    .first()
                    .is_some_and(|head| head.eq_ignore_ascii_case("FINAL"))
                {
                    let target = parts.get(1).copied().unwrap_or("");
                    if target.is_empty() {
                        return Err(AppError::invalid_argument(
                            "Surge [Rule] 中显式声明的 FINAL 规则缺少默认出口名称，已拒绝更新并保留旧配置",
                        ));
                    }
                    final_rule_target = Some(target.to_string());
                }
            }
            SurgeSection::None | SurgeSection::Other => {}
        }
    }

    let mut declared_user_tags_lower: BTreeSet<String> = skipped_outbound_tags
        .iter()
        .map(|tag| tag.to_ascii_lowercase())
        .collect();
    for (tag, rhs) in &proxy_lines {
        let tokens = split_csv_preserving_quotes(rhs);
        let kind_lower = tokens.first().map(|s| s.trim().to_ascii_lowercase());
        let is_matching_builtin_alias = match kind_lower.as_deref() {
            Some("direct") => {
                tag.eq_ignore_ascii_case("direct") || tag.eq_ignore_ascii_case("pass")
            }
            Some("reject" | "reject-tinygif" | "reject-drop" | "reject-no-drop") => {
                tag.eq_ignore_ascii_case("block")
                    || tag.eq_ignore_ascii_case("reject")
                    || tag.eq_ignore_ascii_case("reject-tinygif")
                    || tag.eq_ignore_ascii_case("reject-drop")
            }
            _ => false,
        };
        if !is_matching_builtin_alias {
            declared_user_tags_lower.insert(tag.to_ascii_lowercase());
        }
    }
    for (tag, _) in &group_lines {
        declared_user_tags_lower.insert(tag.to_ascii_lowercase());
    }

    let mut special_aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_proxy_tags: BTreeSet<String> = BTreeSet::new();
    let mut proxy_tag_order: Vec<String> = Vec::new();
    let mut converted_proxies: Vec<ConvertedClashProxy> = Vec::new();

    for (tag, rhs) in proxy_lines {
        let tokens = split_csv_preserving_quotes(&rhs);
        let Some(kind_raw) = tokens.first().map(|s| s.trim()) else {
            skipped_outbound_tags.insert(tag.clone());
            warn_skipped_surge_line();
            continue;
        };
        let kind = kind_raw.to_ascii_lowercase();
        match kind.as_str() {
            "direct" => {
                if !is_tag_skipped(&tag, &skipped_outbound_tags) {
                    special_aliases.insert(tag, "direct".to_string());
                }
                continue;
            }
            "reject" | "reject-tinygif" | "reject-drop" | "reject-no-drop" => {
                if !is_tag_skipped(&tag, &skipped_outbound_tags) {
                    special_aliases.insert(tag, "block".to_string());
                }
                continue;
            }
            _ => {}
        }
        if tag.eq_ignore_ascii_case("direct") || tag.eq_ignore_ascii_case("block") {
            if strict {
                return Err(AppError::invalid_argument(super::SURGE));
            }
            skipped_outbound_tags.insert(tag.clone());
            warn_skipped_surge_line();
            continue;
        }
        let Some((protocol, underlying_proxy)) = build_surge_protocol(&kind, &tokens[1..]) else {
            if strict {
                return Err(AppError::invalid_argument(super::SURGE));
            }
            skipped_outbound_tags.insert(tag.clone());
            warn_skipped_surge_line();
            continue;
        };
        if !seen_proxy_tags.insert(tag.clone()) {
            if strict {
                return Err(AppError::invalid_argument(super::SURGE));
            }
            continue;
        }
        proxy_tag_order.push(tag.clone());
        let mut outbound = Map::new();
        outbound.insert("tag".to_string(), Value::String(tag.clone()));
        outbound.insert("protocol".to_string(), Value::Object(protocol));
        converted_proxies.push(ConvertedClashProxy {
            tag,
            outbound: Value::Object(outbound),
            dialer_proxy: underlying_proxy,
        });
    }

    if converted_proxies.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription Surge config contains no supported proxy nodes",
        ));
    }

    // Pre-scan declared groups before converting any group so every skipped group tag
    // (reserved built-in name, duplicate/collision, or unsupported group type) is registered
    // in `skipped_outbound_tags` before earlier groups resolve references.
    let mut known_tags = seen_proxy_tags.clone();
    let mut eligible_groups: Vec<(String, String)> = Vec::new();
    let mut seen_group_tags: BTreeSet<String> = BTreeSet::new();
    for (tag, rhs) in group_lines {
        if tag.eq_ignore_ascii_case("direct") || tag.eq_ignore_ascii_case("block") {
            if !special_aliases.contains_key(&tag) {
                skipped_outbound_tags.insert(tag.clone());
            }
            warn_skipped_surge_line();
            continue;
        }
        if seen_proxy_tags.contains(&tag) || !seen_group_tags.insert(tag.clone()) {
            continue;
        }
        let tokens = split_csv_preserving_quotes(&rhs);
        let kind_supported = tokens
            .first()
            .map(|s| s.trim().to_ascii_lowercase())
            .is_some_and(|kind| {
                matches!(
                    kind.as_str(),
                    "select" | "url-test" | "fallback" | "load-balance"
                )
            });
        if !kind_supported {
            warn_skipped_surge_line();
            skipped_outbound_tags.insert(tag);
            continue;
        }
        known_tags.insert(tag.clone());
        eligible_groups.push((tag, rhs));
    }

    let mut outbound_groups: Vec<Value> = Vec::new();
    let mut declared_group_tags: Vec<String> = Vec::new();
    for (tag, rhs) in eligible_groups {
        declared_group_tags.push(tag.clone());
        if let Some(converted) = convert_surge_proxy_group(
            &tag,
            &rhs,
            &known_tags,
            &special_aliases,
            &skipped_outbound_tags,
            &declared_user_tags_lower,
            &proxy_tag_order,
        )? {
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

    for proxy in &mut converted_proxies {
        if let Some(ref transit) = proxy.dialer_proxy {
            if is_tag_skipped(transit, &skipped_outbound_tags) || known_tags.contains(transit) {
                continue;
            }
            if let Some(mapped) = special_aliases.get(transit) {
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

    // Resolve explicit FINAL strictly (fail closed if skipped/unavailable);
    // only derive a fallback when no FINAL rule was declared.
    let final_outbound = match final_rule_target.as_deref() {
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
                    "Surge 默认出口 '{target}' 指向校验失败的 underlying-proxy 中转节点，已拒绝更新并保留旧配置"
                )));
            }
            if skipped_outbound_tags.contains(trimmed) {
                return Err(AppError::invalid_argument(format!(
                    "Surge 显式声明的默认出口 '{target}' 不可用或已被跳过，已拒绝更新并保留旧配置"
                )));
            }
            resolve_surge_ref(
                trimmed,
                &known_tags,
                &special_aliases,
                &skipped_outbound_tags,
                &declared_user_tags_lower,
            )
            .ok_or_else(|| {
                AppError::invalid_argument(format!(
                    "Surge 显式声明的默认出口 '{target}' 不可用或已被跳过，已拒绝更新并保留旧配置"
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

fn is_comment_line(line: &str) -> bool {
    line.starts_with('#') || line.starts_with(';') || line.starts_with("//")
}

fn parse_section_header(line: &str) -> Option<SurgeSection> {
    if !line.starts_with('[') || !line.ends_with(']') {
        return None;
    }
    let name = line[1..line.len() - 1].trim().to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    Some(match name.as_str() {
        "proxy" => SurgeSection::Proxy,
        "proxy group" => SurgeSection::ProxyGroup,
        "rule" => SurgeSection::Rule,
        _ => SurgeSection::Other,
    })
}

fn warn_skipped_surge_line() {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.surge.entry_skipped",
        None,
    );
}

fn split_csv_preserving_quotes(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut prev_backslash = false;
    for ch in input.chars() {
        if prev_backslash {
            current.push(ch);
            prev_backslash = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            prev_backslash = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if ch == ',' && !in_quotes {
            parts.push(current.trim().to_string());
            current.clear();
            continue;
        }
        current.push(ch);
    }
    parts.push(current.trim().to_string());
    parts
}

fn parse_kv_options(tokens: &[String]) -> (Vec<String>, BTreeMap<String, String>) {
    let mut positional = Vec::new();
    let mut options = BTreeMap::new();
    for token in tokens {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            let key_norm = key.trim().to_ascii_lowercase();
            let val_norm = unquote(value.trim()).to_string();
            if !key_norm.is_empty() {
                options.insert(key_norm, val_norm);
                continue;
            }
        }
        positional.push(unquote(trimmed).to_string());
    }
    (positional, options)
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value)
}

fn opt_non_empty(opts: &BTreeMap<String, String>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(val) = opts.get(*key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn opt_bool(opts: &BTreeMap<String, String>, keys: &[&str]) -> Option<bool> {
    for key in keys {
        if let Some(val) = opts.get(*key) {
            match val.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => return Some(true),
                "false" | "0" | "no" | "off" => return Some(false),
                _ => {}
            }
        }
    }
    None
}

fn surge_server_port(tokens: &[String]) -> Option<(String, u16)> {
    let server = tokens.first()?.trim();
    if server.is_empty() {
        return None;
    }
    let port: u16 = tokens.get(1)?.trim().parse().ok().filter(|p| *p != 0)?;
    Some((server.to_string(), port))
}

fn build_surge_protocol(
    kind: &str,
    args: &[String],
) -> Option<(Map<String, Value>, Option<String>)> {
    let (server, port) = surge_server_port(args)?;
    let (positional, opts) = parse_kv_options(args.get(2..).unwrap_or(&[]));
    let underlying_proxy = opt_non_empty(&opts, &["underlying-proxy", "underlying_proxy"]);

    let protocol = match kind {
        "ss" | "shadowsocks" => build_surge_ss(server, port, &positional, &opts)?,
        "vmess" => build_surge_vmess(server, port, &opts)?,
        "trojan" => build_surge_trojan(server, port, &opts)?,
        "vless" => build_surge_vless(server, port, &opts)?,
        "socks5" | "socks5-tls" => build_surge_socks5(server, port, &positional, &opts),
        "http" | "https" => build_surge_http(kind, server, port, &positional, &opts),
        "hysteria2" | "hy2" => build_surge_hysteria2(server, port, &opts)?,
        _ => return None,
    };
    Some((protocol, underlying_proxy))
}

fn build_surge_ss(
    server: String,
    port: u16,
    positional: &[String],
    opts: &BTreeMap<String, String>,
) -> Option<Map<String, Value>> {
    let cipher = opt_non_empty(opts, &["encrypt-method", "method", "cipher"])
        .or_else(|| positional.first().cloned().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "aes-256-gcm".to_string());
    let password = opt_non_empty(opts, &["password"])
        .or_else(|| positional.get(1).cloned().filter(|s| !s.is_empty()))?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("shadowsocks"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("cipher".to_string(), json!(cipher));
    p.insert("password".to_string(), json!(password));
    Some(p)
}

fn build_surge_vmess(
    server: String,
    port: u16,
    opts: &BTreeMap<String, String>,
) -> Option<Map<String, Value>> {
    let id = opt_non_empty(opts, &["username", "uuid", "id"])?;
    let cipher = opt_non_empty(opts, &["encrypt-method", "cipher", "security"])
        .unwrap_or_else(|| "auto".to_string());
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vmess"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    p.insert("cipher".to_string(), json!(cipher));
    if let Some(tls) = build_surge_tls(opts) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    attach_surge_transport(opts, &mut p)?;
    Some(p)
}

fn build_surge_trojan(
    server: String,
    port: u16,
    opts: &BTreeMap<String, String>,
) -> Option<Map<String, Value>> {
    let password = opt_non_empty(opts, &["password"])?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("trojan"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(sni) = opt_non_empty(opts, &["sni", "servername", "server-name"]) {
        p.insert("sni".to_string(), json!(sni));
    }
    if opt_bool(opts, &["skip-cert-verify", "insecure"]) == Some(true) {
        p.insert("insecure".to_string(), json!(true));
    }
    if let Some(fp) = opt_non_empty(opts, &["client-fingerprint", "fingerprint", "fp"])
        .filter(|fp| !fp.eq_ignore_ascii_case("none"))
    {
        p.insert("client_fingerprint".to_string(), json!(fp));
    }
    attach_surge_transport(opts, &mut p)?;
    Some(p)
}

fn has_surge_non_tcp_transport(opts: &BTreeMap<String, String>) -> bool {
    if let Some(net) = opt_non_empty(opts, &["network"]) {
        if !matches!(net.to_ascii_lowercase().as_str(), "tcp" | "raw") {
            return true;
        }
    }
    opt_bool(opts, &["ws"]) == Some(true)
        || opt_non_empty(opts, &["ws-path", "ws-headers"]).is_some()
        || opt_bool(opts, &["grpc"]) == Some(true)
        || opt_non_empty(opts, &["grpc-service-name", "servicename"]).is_some()
}

fn build_surge_vless(
    server: String,
    port: u16,
    opts: &BTreeMap<String, String>,
) -> Option<Map<String, Value>> {
    let id = opt_non_empty(opts, &["username", "uuid", "id"])?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vless"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    if let Some(encryption) = opt_non_empty(opts, &["encryption"]) {
        if !encryption.eq_ignore_ascii_case("none") {
            p.insert("encryption".to_string(), json!(encryption));
        }
    }
    if let Some(flow) = opt_non_empty(opts, &["flow"]) {
        p.insert("flow".to_string(), json!(flow));
    }
    if let Some(public_key) = opt_non_empty(
        opts,
        &["reality-base64-pubkey", "public-key", "public_key", "pbk"],
    ) {
        if has_surge_non_tcp_transport(opts) {
            return None;
        }
        let mut reality = Map::new();
        reality.insert("public_key".to_string(), json!(public_key));
        if let Some(short_id) = opt_non_empty(
            opts,
            &["reality-hex-shortid", "short-id", "short_id", "sid"],
        ) {
            reality.insert("short_id".to_string(), json!(short_id));
        }
        if let Some(sni) = opt_non_empty(opts, &["sni", "servername", "server-name"]) {
            reality.insert("server_name".to_string(), json!(sni));
        }
        if let Some(fp) = opt_non_empty(opts, &["client-fingerprint", "fingerprint", "fp"])
            .filter(|fp| !fp.eq_ignore_ascii_case("none"))
        {
            reality.insert("client_fingerprint".to_string(), json!(fp));
        }
        p.insert("reality".to_string(), Value::Object(reality));
    } else {
        if let Some(tls) = build_surge_tls(opts) {
            p.insert("tls".to_string(), Value::Object(tls));
        }
        attach_surge_transport(opts, &mut p)?;
    }
    Some(p)
}

fn build_surge_socks5(
    server: String,
    port: u16,
    positional: &[String],
    opts: &BTreeMap<String, String>,
) -> Map<String, Value> {
    let mut p = Map::new();
    p.insert("type".to_string(), json!("socks5"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    let username = opt_non_empty(opts, &["username"])
        .or_else(|| positional.first().cloned().filter(|s| !s.is_empty()));
    let password = opt_non_empty(opts, &["password"])
        .or_else(|| positional.get(1).cloned().filter(|s| !s.is_empty()));
    if let Some(username) = username {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = password {
        p.insert("password".to_string(), json!(password));
    }
    p
}

fn build_surge_http(
    kind: &str,
    server: String,
    port: u16,
    positional: &[String],
    opts: &BTreeMap<String, String>,
) -> Map<String, Value> {
    let mut p = Map::new();
    p.insert("type".to_string(), json!("http"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    let username = opt_non_empty(opts, &["username"])
        .or_else(|| positional.first().cloned().filter(|s| !s.is_empty()));
    let password = opt_non_empty(opts, &["password"])
        .or_else(|| positional.get(1).cloned().filter(|s| !s.is_empty()));
    if let Some(username) = username {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = password {
        p.insert("password".to_string(), json!(password));
    }
    if kind == "https" || opt_bool(opts, &["tls"]) == Some(true) {
        p.insert("tls".to_string(), json!(true));
    }
    p
}

fn build_surge_hysteria2(
    server: String,
    port: u16,
    opts: &BTreeMap<String, String>,
) -> Option<Map<String, Value>> {
    let password = opt_non_empty(opts, &["password"])?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("hysteria2"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(sni) = opt_non_empty(opts, &["sni", "servername", "server-name"]) {
        p.insert("server_name".to_string(), json!(sni));
    }
    if opt_bool(opts, &["skip-cert-verify", "insecure"]) == Some(true) {
        p.insert("insecure".to_string(), json!(true));
    }
    if let Some(obfs) = opt_non_empty(opts, &["obfs"]) {
        if obfs.eq_ignore_ascii_case("salamander") {
            if let Some(obfs_pw) = opt_non_empty(opts, &["obfs-password", "obfs_password"]) {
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

fn build_surge_tls(opts: &BTreeMap<String, String>) -> Option<Map<String, Value>> {
    let explicit_tls = opt_bool(opts, &["tls"]);
    if explicit_tls == Some(false) {
        return None;
    }
    let sni = opt_non_empty(opts, &["sni", "servername", "server-name"]);
    let insecure = opt_bool(opts, &["skip-cert-verify", "insecure"]).filter(|v| *v);
    let fp = opt_non_empty(opts, &["client-fingerprint", "fingerprint", "fp"])
        .filter(|fp| !fp.eq_ignore_ascii_case("none"));
    if explicit_tls != Some(true) && sni.is_none() && insecure.is_none() && fp.is_none() {
        return None;
    }
    let mut tls = Map::new();
    if let Some(server_name) = sni {
        tls.insert("server_name".to_string(), json!(server_name));
    }
    if let Some(insecure) = insecure {
        tls.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(fp) = fp {
        tls.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(tls)
}

fn attach_surge_transport(
    opts: &BTreeMap<String, String>,
    protocol: &mut Map<String, Value>,
) -> Option<()> {
    if let Some(net) = opt_non_empty(opts, &["network"]) {
        if !matches!(
            net.to_ascii_lowercase().as_str(),
            "tcp" | "raw" | "ws" | "grpc"
        ) {
            return None;
        }
    }
    let ws_enabled = opt_bool(opts, &["ws"]) == Some(true)
        || opt_non_empty(opts, &["ws-path", "ws-headers"]).is_some()
        || opt_non_empty(opts, &["network"]).is_some_and(|n| n.eq_ignore_ascii_case("ws"));
    if ws_enabled {
        let mut ws = Map::new();
        let path = opt_non_empty(opts, &["ws-path"]).unwrap_or_else(|| "/".to_string());
        ws.insert("path".to_string(), json!(path));
        let mut ws_host = opt_non_empty(opts, &["ws-host"]);
        let mut custom_headers = Map::new();
        if let Some(headers_raw) = opt_non_empty(opts, &["ws-headers"]) {
            for pair in headers_raw.split('|') {
                let Some((k, v)) = pair.split_once(':') else {
                    continue;
                };
                let key = k.trim();
                let val = v.trim();
                if key.is_empty() || val.is_empty() {
                    continue;
                }
                let key_lower = key.to_ascii_lowercase();
                if key_lower == "host" {
                    if ws_host.is_none() {
                        ws_host = Some(val.to_string());
                    }
                } else if !is_reserved_ws_header(&key_lower) {
                    custom_headers.insert(key.to_string(), Value::String(val.to_string()));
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
        return Some(());
    }

    let grpc_enabled = opt_bool(opts, &["grpc"]) == Some(true)
        || opt_non_empty(opts, &["grpc-service-name", "servicename"]).is_some()
        || opt_non_empty(opts, &["network"]).is_some_and(|n| n.eq_ignore_ascii_case("grpc"));
    if grpc_enabled {
        let service = opt_non_empty(opts, &["grpc-service-name", "servicename"])?;
        let mut grpc = Map::new();
        grpc.insert("service_names".to_string(), json!([service]));
        if let Some(authority) = opt_non_empty(opts, &["grpc-authority", "authority"])
            .filter(|a| is_valid_grpc_authority(a))
        {
            grpc.insert("authority".to_string(), json!(authority));
        }
        protocol.insert("grpc".to_string(), Value::Object(grpc));
    }
    Some(())
}

fn is_surge_group_option_key(key_lower: &str) -> bool {
    matches!(
        key_lower,
        "url"
            | "interval"
            | "tolerance"
            | "timeout"
            | "hidden"
            | "no-alert"
            | "include-all-proxies"
            | "include-other-group"
            | "policy-path"
            | "policy-regex-filter"
            | "update-interval"
            | "evaluate-before-use"
            | "persistent"
            | "external-policy-modifier"
    )
}

fn is_tag_skipped(tag: &str, skipped_outbound_tags: &BTreeSet<String>) -> bool {
    skipped_outbound_tags.contains(tag)
        || skipped_outbound_tags
            .iter()
            .any(|skipped| skipped.eq_ignore_ascii_case(tag))
}

fn resolve_surge_ref(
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
        "REJECT" | "REJECT-TINYGIF" | "REJECT-DROP" | "BLOCK" => Some("block".to_string()),
        _ => None,
    }
}

fn convert_surge_proxy_group(
    tag: &str,
    rhs: &str,
    known_tags: &BTreeSet<String>,
    aliases: &BTreeMap<String, String>,
    skipped_outbound_tags: &BTreeSet<String>,
    declared_user_tags_lower: &BTreeSet<String>,
    proxy_tag_order: &[String],
) -> AppResult<Option<Value>> {
    let tokens = split_csv_preserving_quotes(rhs);
    let Some(kind_raw) = tokens.first().map(|s| s.trim().to_ascii_lowercase()) else {
        return Ok(None);
    };
    let mapped_type = match kind_raw.as_str() {
        "select" => "selector",
        "url-test" => "url_test",
        "fallback" => "fallback",
        "load-balance" => "load_balance",
        _ => {
            warn_skipped_surge_line();
            return Ok(None);
        }
    };

    let mut raw_members = Vec::new();
    let mut opts = BTreeMap::new();
    for token in tokens.iter().skip(1) {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key_lower = k.trim().to_ascii_lowercase();
            if is_surge_group_option_key(&key_lower) {
                opts.insert(key_lower, unquote(v.trim()).to_string());
                continue;
            }
        }
        raw_members.push(unquote(trimmed).to_string());
    }

    let mut members: Vec<Value> = Vec::new();
    let mut seen = BTreeSet::new();
    for member in raw_members {
        if let Some(resolved) = resolve_surge_ref(
            &member,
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

    if opt_bool(&opts, &["include-all-proxies"]) == Some(true) {
        let regex_filter = match opt_non_empty(&opts, &["policy-regex-filter"]) {
            Some(pattern) => Some(
                crate::services::proxy_config::subscription_options::ClashRegex::compile(&pattern)?,
            ),
            None => None,
        };
        let mut step_budget =
            crate::services::proxy_config::subscription_options::MAX_CLASH_REGEX_STEPS_PER_GROUP;
        for node_tag in proxy_tag_order {
            if seen.contains(node_tag) {
                continue;
            }
            if let Some(re) = &regex_filter {
                if !re.is_match_with_budget(node_tag, &mut step_budget)? {
                    continue;
                }
            }
            if known_tags.contains(node_tag) && seen.insert(node_tag.clone()) {
                members.push(Value::String(node_tag.clone()));
            }
        }
    }

    if members.is_empty() {
        return Ok(None);
    }

    let mut converted = Map::new();
    converted.insert("tag".to_string(), Value::String(tag.to_string()));
    converted.insert("type".to_string(), Value::String(mapped_type.to_string()));
    converted.insert("outbounds".to_string(), Value::Array(members));

    if mapped_type == "url_test" {
        if let Some(url) = opt_non_empty(&opts, &["url"]) {
            if url.starts_with("http://") {
                converted.insert("url".to_string(), Value::String(url));
            } else if let Some(rest) = url.strip_prefix("https://") {
                converted.insert("url".to_string(), Value::String(format!("http://{rest}")));
            }
        }
        if let Some(interval) = opt_non_empty(&opts, &["interval"])
            .and_then(|raw| raw.parse::<u64>().ok())
            .filter(|secs| *secs > 0)
        {
            converted.insert("interval_seconds".to_string(), json!(interval));
        }
        if let Some(tolerance) =
            opt_non_empty(&opts, &["tolerance"]).and_then(|raw| raw.parse::<u64>().ok())
        {
            converted.insert("tolerance_ms".to_string(), json!(tolerance));
        }
    }

    Ok(Some(Value::Object(converted)))
}
