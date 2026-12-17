use std::collections::{HashMap, HashSet};

use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};

const RESERVED_TAGS: &[&str] = &["direct", "block", "Proxy"];
const DEFAULT_PROXY_GROUP_TAG: &str = "Proxy";

const SUPPORTED_SCHEMES: &[&str] = &[
    "vmess://",
    "ss://",
    "trojan://",
    "vless://",
    "hysteria2://",
    "hy2://",
];

/// Returns true if the trimmed content begins with a supported proxy node URI scheme.
pub(crate) fn looks_like_uri_list_text(content: &str) -> bool {
    let trimmed = strip_bom(content).trim();
    trimmed
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .is_some_and(starts_with_supported_scheme)
}

const BASE64_BUDGET_EXCEEDED_MESSAGE: &str = "base64 payload exceeds maximum allowed size (8 MiB)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base64DecodeError {
    PayloadTooLarge,
    Invalid(&'static str),
}

/// Decodes Base64 content into UTF-8 text if its first non-empty line looks like a
/// proxy URI (e.g., `vmess://`, `ss://`, etc., or any `scheme://` line so invalid/
/// unsupported URI lines still produce a specific URI parse error rather than a
/// generic format mismatch). Propagates an explicit 8 MiB Base64 budget error.
pub(crate) fn decode_base64_uri_list_text(content: &str) -> AppResult<Option<String>> {
    decode_list(content, ListKind::Subscription)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ListKind {
    Subscription,
    Provider,
}

impl ListKind {
    fn lines(self, text: &str) -> impl Iterator<Item = (usize, &str)> {
        strip_bom(text)
            .lines()
            .enumerate()
            .filter_map(move |(idx, raw)| {
                let line = raw.trim();
                // Only a standalone hash or hash + whitespace is a comment. Don't
                // swallow directives, arbitrary prose, or a URI's tag fragment.
                let comment = self == Self::Provider
                    && line
                        .strip_prefix('#')
                        .is_some_and(|s| s.is_empty() || s.starts_with([' ', '\t']));
                (!line.is_empty() && !comment).then_some((idx + 1, line))
            })
    }
}

pub(super) fn looks_like_provider_list(text: &str, inventory: bool) -> bool {
    ListKind::Provider
        .lines(text)
        .next()
        .is_some_and(|(_, line)| {
            starts_with_supported_scheme(line)
                || line
                    .split_once("://")
                    .is_some_and(|(s, _)| s.eq_ignore_ascii_case("http"))
                || (inventory && looks_like_uri_line(line))
        })
}

pub(super) fn decode_list(content: &str, kind: ListKind) -> AppResult<Option<String>> {
    let decoded = match decode_flexible_base64(content) {
        Ok(bytes) => bytes,
        Err(Base64DecodeError::PayloadTooLarge) => {
            return Err(AppError::invalid_argument(BASE64_BUDGET_EXCEEDED_MESSAGE));
        }
        Err(Base64DecodeError::Invalid(_)) => return Ok(None),
    };
    let Ok(text) = String::from_utf8(decoded) else {
        return Ok(None);
    };
    let Some((_, first)) = kind.lines(&text).next() else {
        return Ok(None);
    };
    if looks_like_uri_line(first) {
        Ok(Some(text))
    } else {
        Ok(None)
    }
}

/// Parse a Base64-encoded proxy node URI list into a Zero native config JSON value.
pub(crate) fn parse_base64_uri_list(content: &str) -> AppResult<Value> {
    let decoded = decode_flexible_base64(content).map_err(|err| match err {
        Base64DecodeError::PayloadTooLarge => {
            AppError::invalid_argument(BASE64_BUDGET_EXCEEDED_MESSAGE)
        }
        Base64DecodeError::Invalid(reason) => AppError::invalid_argument(format!(
            "subscription Base64 URI list could not be decoded: {reason}"
        )),
    })?;
    let text = String::from_utf8(decoded).map_err(|_| {
        AppError::invalid_argument("subscription decoded URI list is not valid UTF-8")
    })?;
    parse_raw_uri_list(&text)
}

/// Parse a plaintext newline-separated proxy node URI list into Zero outbound objects
/// (without built-in `direct`/`block` entries or a synthetic `Proxy` group).
pub(crate) fn parse_raw_uri_list_outbounds(content: &str) -> AppResult<Vec<Value>> {
    parse_lines(content, None)
}

pub(super) fn parse_lines(
    content: &str,
    skipped: Option<&mut dyn FnMut(&str)>,
) -> AppResult<Vec<Value>> {
    parse_list(content, ListKind::Subscription, skipped)
}

pub(super) fn parse_list(
    content: &str,
    kind: ListKind,
    mut skipped: Option<&mut dyn FnMut(&str)>,
) -> AppResult<Vec<Value>> {
    let mut outbounds = Vec::new();
    let mut used_tags: HashSet<String> = RESERVED_TAGS.iter().map(|s| (*s).to_string()).collect();
    let mut next_suffix_by_base: HashMap<String, usize> = HashMap::new();
    let mut http_slots = Vec::new();

    for (line_no, line) in kind.lines(content) {
        let (base_tag, protocol) = match parse_single_uri(line, line_no, kind) {
            Ok(node) => node,
            Err(error) => {
                let Some(record) = skipped.as_deref_mut() else {
                    return Err(error);
                };
                record(line.split_once("://").map_or("", |(scheme, _)| scheme));
                continue;
            }
        };
        // Reserve existing members (including generated suffixes) first. A new
        // HTTP link must not silently take over a saved selection by tag.
        let tag = if kind == ListKind::Provider
            && protocol.get("type").and_then(Value::as_str) == Some("http")
        {
            http_slots.push((outbounds.len(), line_no));
            base_tag
        } else {
            disambiguate_tag(base_tag, &mut used_tags, &mut next_suffix_by_base)
        };
        let mut outbound = Map::new();
        outbound.insert("tag".to_string(), Value::String(tag));
        outbound.insert("protocol".to_string(), Value::Object(protocol));
        outbounds.push(Value::Object(outbound));
    }

    if !http_slots.is_empty() {
        for (slot, line_no) in http_slots {
            let tag = outbounds[slot]["tag"].as_str().unwrap();
            if !used_tags.insert(tag.to_owned()) {
                let Some(record) = skipped.as_deref_mut() else {
                    return Err(line_error(line_no, "ambiguous HTTP proxy tag"));
                };
                record("http");
                outbounds[slot] = Value::Null;
            }
        }
        outbounds.retain(|node| !node.is_null());
    }
    if outbounds.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription URI list contains no proxy nodes",
        ));
    }

    Ok(outbounds)
}

/// Parse a plaintext newline-separated proxy node URI list into a Zero native config JSON value.
pub(crate) fn parse_raw_uri_list(content: &str) -> AppResult<Value> {
    let parsed_nodes = parse_raw_uri_list_outbounds(content)?;
    config(parsed_nodes)
}

pub(super) fn config(parsed_nodes: Vec<Value>) -> AppResult<Value> {
    let mut outbounds = Vec::with_capacity(parsed_nodes.len() + 2);
    outbounds.push(json!({ "tag": "direct", "protocol": { "type": "direct" } }));
    outbounds.push(json!({ "tag": "block", "protocol": { "type": "block" } }));
    let node_tags: Vec<String> = parsed_nodes
        .iter()
        .filter_map(|node| node.get("tag").and_then(Value::as_str).map(str::to_string))
        .collect();
    outbounds.extend(parsed_nodes);

    let config = json!({
        "outbounds": outbounds,
        "outbound_groups": [
            {
                "tag": DEFAULT_PROXY_GROUP_TAG,
                "type": "selector",
                "outbounds": node_tags,
            }
        ],
        "route": {
            "rule_sets": [],
            "rules": [],
            "final": { "type": "route", "outbound": DEFAULT_PROXY_GROUP_TAG }
        }
    });

    // Validate against Zero's native schema/reference rules (no rule_sets or
    // geoip_database are emitted here, so validation performs zero disk I/O).
    let serialized = serde_json::to_string(&config).map_err(|_| {
        AppError::internal("failed to serialize converted URI list subscription config")
    })?;
    zero_config::RuntimeConfig::parse(&serialized).map_err(|_| {
        AppError::invalid_argument(
            "subscription URI list produced a configuration that failed Zero schema validation",
        )
    })?;

    Ok(config)
}

fn strip_bom(input: &str) -> &str {
    input.strip_prefix('\u{feff}').unwrap_or(input)
}

fn starts_with_supported_scheme(line: &str) -> bool {
    SUPPORTED_SCHEMES.iter().any(|scheme| {
        line.len() >= scheme.len()
            && line.is_char_boundary(scheme.len())
            && line[..scheme.len()].eq_ignore_ascii_case(scheme)
    })
}

pub(super) fn looks_like_uri_line(line: &str) -> bool {
    if starts_with_supported_scheme(line) {
        return true;
    }
    if let Some((scheme, _)) = line.split_once("://") {
        !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    } else {
        false
    }
}

fn disambiguate_tag(
    base: String,
    used_tags: &mut HashSet<String>,
    next_suffix_by_base: &mut HashMap<String, usize>,
) -> String {
    let base = base.trim();
    let candidate = if base.is_empty() { "node" } else { base };
    if used_tags.insert(candidate.to_string()) {
        return candidate.to_string();
    }
    let next_suffix = next_suffix_by_base
        .entry(candidate.to_string())
        .or_insert(2);
    loop {
        let suffix = *next_suffix;
        *next_suffix += 1;
        let next = format!("{candidate} ({suffix})");
        if used_tags.insert(next.clone()) {
            return next;
        }
    }
}

fn line_error(line_no: usize, detail: &str) -> AppError {
    AppError::invalid_argument(format!("subscription URI line {line_no}: {detail}"))
}

fn parse_single_uri(
    line: &str,
    line_no: usize,
    kind: ListKind,
) -> AppResult<(String, Map<String, Value>)> {
    let Some((scheme_raw, rest)) = line.split_once("://") else {
        return Err(line_error(line_no, "missing URI scheme"));
    };
    let scheme = scheme_raw.trim().to_ascii_lowercase();
    match scheme.as_str() {
        "http" if kind == ListKind::Provider && scheme_raw.eq_ignore_ascii_case("http") => {
            provider_http(rest).ok_or_else(|| line_error(line_no, "invalid HTTP proxy share link"))
        }
        "vmess" => parse_vmess_uri(rest, line_no),
        "ss" => parse_ss_uri(rest, line_no),
        "trojan" => parse_trojan_uri(rest, line_no),
        "vless" => parse_vless_uri(rest, line_no),
        "hysteria2" | "hy2" => parse_hysteria2_uri(rest, line_no),
        _ => Err(line_error(line_no, "unsupported proxy URI scheme")),
    }
}

// A bare web URL is ambiguous. Require paired credentials, explicit port
// and tag. Never interpret paths, query options or HTTPS
// (the reference clients disable verification) as a plain CONNECT proxy.
fn provider_http(rest: &str) -> Option<(String, Map<String, Value>)> {
    let (authority, fragment) = rest.split_once('#')?;
    let (encoded, endpoint) = authority.split_once('@')?;
    if authority.contains(['/', '?']) || fragment.contains('#') {
        return None;
    }
    // Concord emits individually escaped user:pass, not Base64. Require a
    // literal delimiter; decoded extra colons would be ambiguous there.
    let decoded = if encoded.contains(':') {
        if !encoded
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~$&+,;=:%".contains(&b))
        {
            return None;
        }
        percent_bytes(encoded, true)?
    } else {
        general_purpose::STANDARD
            .decode(encoded)
            .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(encoded))
            .ok()?
    };
    let pair = std::str::from_utf8(&decoded).ok()?;
    let (user, pass) = pair.split_once(':')?;
    if pass.contains(':')
        || [user, pass]
            .iter()
            .any(|v| v.is_empty() || v.trim() != *v || v.chars().any(char::is_control))
    {
        return None;
    }
    let (host, port) = endpoint.rsplit_once(':')?;
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port = port.parse::<u16>().ok().filter(|p| *p != 0)?;
    let host = if let Some(ip) = host.strip_prefix('[') {
        let ip = ip.strip_suffix(']')?;
        ip.parse::<std::net::Ipv6Addr>().ok()?;
        ip
    } else {
        if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            host.parse::<std::net::Ipv4Addr>().ok()?;
        }
        if host.len() > 253
            || host.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return None;
        }
        host
    };
    let tag = String::from_utf8(percent_bytes(fragment, true)?).ok()?;
    if tag.is_empty()
        || tag.trim() != tag
        || tag.chars().any(char::is_control)
        || matches!(
            tag.to_ascii_lowercase().as_str(),
            "direct" | "block" | "pass" | "reject"
        )
    {
        return None;
    }
    let fields = json!({"server":host,"port":port,"username":user,"password":pass});
    Some((tag, super::build_http(fields.as_object()?)?))
}

// ── vmess:// ──

fn parse_vmess_uri(rest: &str, line_no: usize) -> AppResult<(String, Map<String, Value>)> {
    let (encoded, fragment_tag) = split_fragment(rest);
    let decoded = decode_flexible_base64(encoded).map_err(|err| match err {
        Base64DecodeError::PayloadTooLarge => line_error(line_no, BASE64_BUDGET_EXCEEDED_MESSAGE),
        Base64DecodeError::Invalid(_) => line_error(line_no, "vmess payload is not valid base64"),
    })?;
    let json_text = String::from_utf8(decoded)
        .map_err(|_| line_error(line_no, "vmess payload is not valid UTF-8"))?;
    let value: Value = serde_json::from_str(strip_bom(&json_text).trim())
        .map_err(|_| line_error(line_no, "vmess payload is not valid JSON"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| line_error(line_no, "vmess JSON payload must be an object"))?;

    let server = json_non_empty_string(obj, "add")
        .ok_or_else(|| line_error(line_no, "vmess node is missing server address"))?;
    let port = json_port(obj, "port")
        .ok_or_else(|| line_error(line_no, "vmess node has missing or invalid port"))?;
    let id = json_non_empty_string(obj, "id")
        .ok_or_else(|| line_error(line_no, "vmess node is missing UUID id"))?;

    let tag = json_non_empty_string(obj, "ps")
        .or_else(|| fragment_tag.filter(|s| !s.is_empty()))
        .unwrap_or_else(|| format!("{server}:{port}"));

    let cipher = json_non_empty_string(obj, "scy")
        .or_else(|| json_non_empty_string(obj, "cipher"))
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "auto".to_string());

    let net = json_non_empty_string(obj, "net")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "tcp".to_string());
    let header_type = json_non_empty_string(obj, "type")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let host = json_non_empty_string(obj, "host");
    let path = json_non_empty_string(obj, "path");

    let mut protocol = Map::new();
    protocol.insert("type".to_string(), json!("vmess"));
    protocol.insert("server".to_string(), json!(server));
    protocol.insert("port".to_string(), json!(port));
    protocol.insert("id".to_string(), json!(id));
    protocol.insert("cipher".to_string(), json!(cipher));

    match net.as_str() {
        "" | "tcp" | "raw" | "none" => {
            if !header_type.is_empty() && header_type != "none" {
                return Err(line_error(
                    line_no,
                    "vmess TCP header obfuscation type is not supported",
                ));
            }
        }
        "ws" => {
            let mut ws = Map::new();
            ws.insert(
                "path".to_string(),
                json!(path.unwrap_or_else(|| "/".to_string())),
            );
            if let Some(ws_host) = host.as_deref().and_then(first_non_empty_csv) {
                ws.insert("host".to_string(), json!(ws_host));
            }
            protocol.insert("ws".to_string(), Value::Object(ws));
        }
        "grpc" => {
            let service_name =
                path.ok_or_else(|| line_error(line_no, "vmess gRPC node is missing service name"))?;
            let mut grpc = Map::new();
            grpc.insert("service_names".to_string(), json!([service_name]));
            if header_type == "multi" {
                grpc.insert("multi_mode".to_string(), json!(true));
            }
            if let Some(authority) = host.as_deref().filter(|h| is_valid_grpc_authority(h)) {
                grpc.insert("authority".to_string(), json!(authority));
            }
            protocol.insert("grpc".to_string(), Value::Object(grpc));
        }
        _ => {
            return Err(line_error(
                line_no,
                "vmess transport network is not supported",
            ));
        }
    }

    let tls_enabled = obj.get("tls").map(is_vmess_tls_enabled).unwrap_or(false);
    if tls_enabled {
        let mut tls = Map::new();
        let sni = json_non_empty_string(obj, "sni")
            .or_else(|| host.as_deref().and_then(first_non_empty_csv));
        if let Some(server_name) = sni {
            tls.insert("server_name".to_string(), json!(server_name));
        }
        if let Some(alpn) = json_non_empty_string(obj, "alpn") {
            let items = split_csv(&alpn);
            if !items.is_empty() {
                tls.insert("alpn".to_string(), json!(items));
            }
        }
        if let Some(fp) =
            json_non_empty_string(obj, "fp").filter(|fp| !fp.eq_ignore_ascii_case("none"))
        {
            tls.insert("client_fingerprint".to_string(), json!(fp));
        }
        if json_truthy(obj, "skip-cert-verify")
            || json_truthy(obj, "allowInsecure")
            || json_truthy(obj, "insecure")
        {
            tls.insert("insecure".to_string(), json!(true));
        }
        protocol.insert("tls".to_string(), Value::Object(tls));
    }

    Ok((tag, protocol))
}

// ── ss:// ──

fn parse_ss_uri(rest: &str, line_no: usize) -> AppResult<(String, Map<String, Value>)> {
    let (without_frag, fragment_tag) = split_fragment(rest);
    let (main_part, query_str) = split_query(without_frag);
    let query = parse_query_params(query_str);

    let (method, password, server, port) = if let Some((userinfo_raw, host_part_raw)) =
        main_part.rsplit_once('@')
    {
        // SIP002: ss://base64(method:password)@host:port[/][?query][#tag]
        // Also supports plaintext method:password@host:port (e.g. Shadowsocks 2022).
        let host_port_str = strip_trailing_path(host_part_raw);
        let (server, port) =
            split_host_port(host_port_str).map_err(|reason| line_error(line_no, reason))?;

        let (method, password) = if userinfo_raw.contains(':') {
            let (m, p) = userinfo_raw
                .split_once(':')
                .ok_or_else(|| line_error(line_no, "shadowsocks userinfo is malformed"))?;
            (percent_decode(m), percent_decode(p))
        } else {
            let decoded_userinfo = percent_decode(userinfo_raw);
            if let Some((m, p)) = decoded_userinfo.split_once(':') {
                (m.to_string(), p.to_string())
            } else {
                let bytes = decode_flexible_base64(&decoded_userinfo).map_err(|err| match err {
                    Base64DecodeError::PayloadTooLarge => {
                        line_error(line_no, BASE64_BUDGET_EXCEEDED_MESSAGE)
                    }
                    Base64DecodeError::Invalid(_) => {
                        line_error(line_no, "shadowsocks userinfo is not valid base64")
                    }
                })?;
                let decoded_text = String::from_utf8(bytes)
                    .map_err(|_| line_error(line_no, "shadowsocks userinfo is not valid UTF-8"))?;
                let (m, p) = decoded_text.split_once(':').ok_or_else(|| {
                    line_error(line_no, "shadowsocks userinfo must be method:password")
                })?;
                (m.to_string(), p.to_string())
            }
        };
        (method, password, server, port)
    } else {
        // Legacy: ss://base64(method:password@host:port)[#tag]
        // Percent-decode and Base64-decode BEFORE stripping any '/' path because standard Base64
        // uses '/' in its alphabet; only strip trailing path after separating host:port.
        let decoded_b64 = percent_decode(main_part);
        let bytes = decode_flexible_base64(&decoded_b64)
            .or_else(|err| match err {
                Base64DecodeError::PayloadTooLarge => Err(Base64DecodeError::PayloadTooLarge),
                Base64DecodeError::Invalid(_) => decoded_b64
                    .strip_suffix('/')
                    .ok_or(Base64DecodeError::Invalid("invalid base64"))
                    .and_then(decode_flexible_base64),
            })
            .map_err(|err| match err {
                Base64DecodeError::PayloadTooLarge => {
                    line_error(line_no, BASE64_BUDGET_EXCEEDED_MESSAGE)
                }
                Base64DecodeError::Invalid(_) => {
                    line_error(line_no, "legacy shadowsocks URI is not valid base64")
                }
            })?;
        let decoded_text = String::from_utf8(bytes)
            .map_err(|_| line_error(line_no, "legacy shadowsocks URI is not valid UTF-8"))?;
        let (userinfo, host_port_str) = decoded_text.rsplit_once('@').ok_or_else(|| {
            line_error(line_no, "legacy shadowsocks URI is missing '@' separator")
        })?;
        let (method, password) = userinfo.split_once(':').ok_or_else(|| {
            line_error(
                line_no,
                "legacy shadowsocks URI must contain method:password",
            )
        })?;
        let (server, port) = split_host_port(strip_trailing_path(host_port_str))
            .map_err(|reason| line_error(line_no, reason))?;
        (method.to_string(), password.to_string(), server, port)
    };

    let cipher = method.trim().to_string();
    if cipher.is_empty() {
        return Err(line_error(line_no, "shadowsocks cipher method is empty"));
    }

    let tag = fragment_tag
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{server}:{port}"));

    let mut protocol = Map::new();
    protocol.insert("type".to_string(), json!("shadowsocks"));
    protocol.insert("server".to_string(), json!(server));
    protocol.insert("port".to_string(), json!(port));
    protocol.insert("cipher".to_string(), json!(cipher));
    protocol.insert("password".to_string(), json!(password));

    if let Some(plugin_raw) = query_get(&query, &["plugin"]) {
        let (command, options) = match plugin_raw.split_once(';') {
            Some((cmd, opts)) => (cmd.trim(), Some(opts.trim())),
            None => (plugin_raw.trim(), None),
        };
        if command.is_empty() || command.contains('\0') || options.is_some_and(|o| o.contains('\0'))
        {
            return Err(line_error(
                line_no,
                "shadowsocks plugin parameter is invalid",
            ));
        }
        let mut plugin_obj = Map::new();
        plugin_obj.insert("command".to_string(), json!(command));
        if let Some(opts) = options.filter(|o| !o.is_empty()) {
            plugin_obj.insert("options".to_string(), json!(opts));
        }
        protocol.insert("plugin".to_string(), Value::Object(plugin_obj));
    }
    if let Some(header_type) = find_unsupported_tcp_header_type(&query) {
        return Err(line_error(
            line_no,
            &format!("shadowsocks TCP header obfuscation type '{header_type}' is not supported"),
        ));
    }

    Ok((tag, protocol))
}

// ── trojan:// ──

fn parse_trojan_uri(rest: &str, line_no: usize) -> AppResult<(String, Map<String, Value>)> {
    let (without_frag, fragment_tag) = split_fragment(rest);
    let (authority, query_str) = split_query(without_frag);
    let query = parse_query_params(query_str);

    let (password_raw, host_part_raw) = authority
        .rsplit_once('@')
        .ok_or_else(|| line_error(line_no, "trojan URI is missing '@' separator"))?;
    let password = percent_decode(password_raw);
    if password.is_empty() {
        return Err(line_error(line_no, "trojan URI is missing password"));
    }
    let (server, port) = split_host_port(strip_trailing_path(host_part_raw))
        .map_err(|reason| line_error(line_no, reason))?;

    let tag = fragment_tag
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{server}:{port}"));

    let mut protocol = Map::new();
    protocol.insert("type".to_string(), json!("trojan"));
    protocol.insert("server".to_string(), json!(server));
    protocol.insert("port".to_string(), json!(port));
    protocol.insert("password".to_string(), json!(password));

    if let Some(sni) = query_get(&query, &["sni", "peer"]) {
        protocol.insert("sni".to_string(), json!(sni));
    }
    if query_bool(&query, &["allowinsecure", "insecure", "skip-cert-verify"]) {
        protocol.insert("insecure".to_string(), json!(true));
    }
    if let Some(fp) = query_get(&query, &["fp", "client-fingerprint"])
        .filter(|fp| !fp.eq_ignore_ascii_case("none"))
    {
        protocol.insert("client_fingerprint".to_string(), json!(fp));
    }

    if let Some(header_type) = find_unsupported_tcp_header_type(&query) {
        return Err(line_error(
            line_no,
            &format!("trojan TCP header obfuscation type '{header_type}' is not supported"),
        ));
    }

    let transport = query_get(&query, &["type"])
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "tcp".to_string());
    match transport.as_str() {
        "" | "tcp" | "original" | "raw" | "none" => {}
        "ws" => {
            let mut ws = Map::new();
            ws.insert(
                "path".to_string(),
                json!(query_get(&query, &["path"]).unwrap_or_else(|| "/".to_string())),
            );
            if let Some(host) = query_get(&query, &["host"]) {
                ws.insert("host".to_string(), json!(host));
            }
            protocol.insert("ws".to_string(), Value::Object(ws));
        }
        "grpc" => {
            let service_name = query_get(&query, &["servicename", "path"])
                .ok_or_else(|| line_error(line_no, "trojan gRPC node is missing serviceName"))?;
            let mut grpc = Map::new();
            grpc.insert("service_names".to_string(), json!([service_name]));
            if query_get(&query, &["mode"]).is_some_and(|mode| mode.eq_ignore_ascii_case("multi")) {
                grpc.insert("multi_mode".to_string(), json!(true));
            }
            if let Some(authority) =
                query_get(&query, &["authority", "host"]).filter(|h| is_valid_grpc_authority(h))
            {
                grpc.insert("authority".to_string(), json!(authority));
            }
            protocol.insert("grpc".to_string(), Value::Object(grpc));
        }
        _ => {
            return Err(line_error(
                line_no,
                "trojan transport type is not supported",
            ));
        }
    }

    Ok((tag, protocol))
}

// ── vless:// ──

fn parse_vless_uri(rest: &str, line_no: usize) -> AppResult<(String, Map<String, Value>)> {
    let (without_frag, fragment_tag) = split_fragment(rest);
    let (authority, query_str) = split_query(without_frag);
    let query = parse_query_params(query_str);

    let (id_raw, host_part_raw) = authority
        .rsplit_once('@')
        .ok_or_else(|| line_error(line_no, "vless URI is missing '@' separator"))?;
    let id = percent_decode(id_raw).trim().to_string();
    if id.is_empty() {
        return Err(line_error(line_no, "vless URI is missing UUID"));
    }
    let (server, port) = split_host_port(strip_trailing_path(host_part_raw))
        .map_err(|reason| line_error(line_no, reason))?;

    let tag = fragment_tag
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{server}:{port}"));

    let mut protocol = Map::new();
    protocol.insert("type".to_string(), json!("vless"));
    protocol.insert("server".to_string(), json!(server));
    protocol.insert("port".to_string(), json!(port));
    protocol.insert("id".to_string(), json!(id));

    if let Some(encryption) = query_get(&query, &["encryption"]) {
        if !encryption.eq_ignore_ascii_case("none") {
            protocol.insert("encryption".to_string(), json!(encryption));
        }
    }
    if let Some(flow) = query_get(&query, &["flow"]) {
        protocol.insert("flow".to_string(), json!(flow));
    }

    let security = query_get(&query, &["security"])
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "none".to_string());
    match security.as_str() {
        "" | "none" => {}
        "tls" => {
            let mut tls = Map::new();
            if let Some(sni) = query_get(&query, &["sni"]) {
                tls.insert("server_name".to_string(), json!(sni));
            }
            if query_bool(&query, &["allowinsecure", "insecure", "skip-cert-verify"]) {
                tls.insert("insecure".to_string(), json!(true));
            }
            if let Some(alpn) = query_get(&query, &["alpn"]) {
                let items = split_csv(&alpn);
                if !items.is_empty() {
                    tls.insert("alpn".to_string(), json!(items));
                }
            }
            if let Some(fp) = query_get(&query, &["fp", "client-fingerprint"])
                .filter(|fp| !fp.eq_ignore_ascii_case("none"))
            {
                tls.insert("client_fingerprint".to_string(), json!(fp));
            }
            protocol.insert("tls".to_string(), Value::Object(tls));
        }
        "reality" => {
            let public_key = query_get(&query, &["pbk"])
                .ok_or_else(|| line_error(line_no, "vless REALITY node is missing pbk"))?;
            let mut reality = Map::new();
            reality.insert("public_key".to_string(), json!(public_key));
            if let Some(sid) = query_get(&query, &["sid"]) {
                reality.insert("short_id".to_string(), json!(sid));
            }
            if let Some(sni) = query_get(&query, &["sni"]) {
                reality.insert("server_name".to_string(), json!(sni));
            }
            if let Some(spx) = query_get(&query, &["spx"]) {
                reality.insert("spider_x".to_string(), json!(spx));
            }
            if let Some(fp) = query_get(&query, &["fp", "client-fingerprint"])
                .filter(|fp| !fp.eq_ignore_ascii_case("none"))
            {
                reality.insert("client_fingerprint".to_string(), json!(fp));
            }
            protocol.insert("reality".to_string(), Value::Object(reality));
        }
        _ => {
            return Err(line_error(line_no, "vless security mode is not supported"));
        }
    }

    if let Some(header_type) = find_unsupported_tcp_header_type(&query) {
        return Err(line_error(
            line_no,
            &format!("vless TCP header obfuscation type '{header_type}' is not supported"),
        ));
    }

    let transport = query_get(&query, &["type"])
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "tcp".to_string());
    if security == "reality" && !matches!(transport.as_str(), "" | "tcp" | "raw" | "none") {
        return Err(line_error(
            line_no,
            "vless REALITY only supports TCP transport",
        ));
    }
    match transport.as_str() {
        "" | "tcp" | "raw" | "none" => {}
        "ws" => {
            let mut ws = Map::new();
            ws.insert(
                "path".to_string(),
                json!(query_get(&query, &["path"]).unwrap_or_else(|| "/".to_string())),
            );
            if let Some(host) = query_get(&query, &["host"]) {
                ws.insert("host".to_string(), json!(host));
            }
            protocol.insert("ws".to_string(), Value::Object(ws));
        }
        "grpc" => {
            let service_name = query_get(&query, &["servicename", "path"])
                .ok_or_else(|| line_error(line_no, "vless gRPC node is missing serviceName"))?;
            let mut grpc = Map::new();
            grpc.insert("service_names".to_string(), json!([service_name]));
            if query_get(&query, &["mode"]).is_some_and(|mode| mode.eq_ignore_ascii_case("multi")) {
                grpc.insert("multi_mode".to_string(), json!(true));
            }
            if let Some(authority) =
                query_get(&query, &["authority", "host"]).filter(|h| is_valid_grpc_authority(h))
            {
                grpc.insert("authority".to_string(), json!(authority));
            }
            protocol.insert("grpc".to_string(), Value::Object(grpc));
        }
        "h2" | "http" => {
            let mut h2 = Map::new();
            h2.insert(
                "path".to_string(),
                json!(query_get(&query, &["path"]).unwrap_or_else(|| "/".to_string())),
            );
            if let Some(host) = query_get(&query, &["host"]) {
                h2.insert("host".to_string(), json!(host));
            }
            protocol.insert("h2".to_string(), Value::Object(h2));
        }
        "httpupgrade" => {
            let mut hu = Map::new();
            hu.insert(
                "path".to_string(),
                json!(query_get(&query, &["path"]).unwrap_or_else(|| "/".to_string())),
            );
            if let Some(host) = query_get(&query, &["host"]) {
                hu.insert("host".to_string(), json!(host));
            }
            protocol.insert("http_upgrade".to_string(), Value::Object(hu));
        }
        "xhttp" | "splithttp" => {
            let mut sh = Map::new();
            sh.insert(
                "path".to_string(),
                json!(query_get(&query, &["path"]).unwrap_or_else(|| "/".to_string())),
            );
            if let Some(host) = query_get(&query, &["host"]) {
                sh.insert("host".to_string(), json!(host));
            }
            if let Some(mode) = query_get(&query, &["mode"]) {
                sh.insert("mode".to_string(), json!(mode));
            }
            protocol.insert("split_http".to_string(), Value::Object(sh));
        }
        _ => {
            return Err(line_error(line_no, "vless transport type is not supported"));
        }
    }

    Ok((tag, protocol))
}

// ── hysteria2:// / hy2:// ──

fn parse_hysteria2_uri(rest: &str, line_no: usize) -> AppResult<(String, Map<String, Value>)> {
    let (without_frag, fragment_tag) = split_fragment(rest);
    let (authority, query_str) = split_query(without_frag);
    let query = parse_query_params(query_str);

    let (auth_raw, host_part_raw) = authority
        .rsplit_once('@')
        .ok_or_else(|| line_error(line_no, "hysteria2 URI is missing '@' separator"))?;
    let password = percent_decode(auth_raw);
    if password.is_empty() {
        return Err(line_error(
            line_no,
            "hysteria2 URI is missing auth password",
        ));
    }
    let (server, port) = split_host_port(strip_trailing_path(host_part_raw))
        .map_err(|reason| line_error(line_no, reason))?;

    let tag = fragment_tag
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{server}:{port}"));

    let mut protocol = Map::new();
    protocol.insert("type".to_string(), json!("hysteria2"));
    protocol.insert("server".to_string(), json!(server));
    protocol.insert("port".to_string(), json!(port));
    protocol.insert("password".to_string(), json!(password));

    if let Some(sni) = query_get(&query, &["sni"]) {
        protocol.insert("server_name".to_string(), json!(sni));
    }
    if query_bool(&query, &["insecure", "allowinsecure", "skip-cert-verify"]) {
        protocol.insert("insecure".to_string(), json!(true));
    }
    if let Some(fp) = query_get(&query, &["fp", "client-fingerprint"])
        .filter(|fp| !fp.eq_ignore_ascii_case("none"))
    {
        protocol.insert("client_fingerprint".to_string(), json!(fp));
    }

    if let Some(obfs) = query_get(&query, &["obfs"]) {
        let obfs_lower = obfs.to_ascii_lowercase();
        if obfs_lower != "none" {
            if obfs_lower != "salamander" {
                return Err(line_error(line_no, "hysteria2 obfs type is not supported"));
            }
            let obfs_password =
                query_get(&query, &["obfs-password", "obfs_password"]).ok_or_else(|| {
                    line_error(line_no, "hysteria2 salamander obfs requires obfs-password")
                })?;
            protocol.insert(
                "transport".to_string(),
                json!({
                    "obfs": {
                        "type": "salamander",
                        "password": obfs_password
                    }
                }),
            );
        }
    }

    Ok((tag, protocol))
}

// ── low-level URI & encoding helpers ──

fn is_base64_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'-' | b'_' | b'=')
}

fn decode_flexible_base64(content: &str) -> Result<Vec<u8>, Base64DecodeError> {
    const MAX_DECODED_BYTES: usize = znet_client_capabilities::network::MAX_BODY_BYTES;

    let mut non_ws_len: usize = 0;
    let mut trailing_pad_len: usize = 0;
    for byte in content.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if !is_base64_byte(byte) {
            return Err(Base64DecodeError::Invalid("invalid base64 alphabet"));
        }
        if byte == b'=' {
            trailing_pad_len += 1;
        } else {
            trailing_pad_len = 0;
        }
        non_ws_len += 1;
    }

    let unpadded_len = non_ws_len.saturating_sub(trailing_pad_len);
    if unpadded_len == 0 {
        return Err(Base64DecodeError::Invalid("empty base64 payload"));
    }
    if unpadded_len % 4 == 1 {
        return Err(Base64DecodeError::Invalid("invalid base64 length"));
    }
    let estimated_decoded_bytes = (unpadded_len / 4) * 3
        + match unpadded_len % 4 {
            2 => 1,
            3 => 2,
            _ => 0,
        };
    if estimated_decoded_bytes > MAX_DECODED_BYTES {
        return Err(Base64DecodeError::PayloadTooLarge);
    }

    let compact: String = content
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let trimmed = compact.trim_end_matches('=');
    let decoded = general_purpose::STANDARD_NO_PAD
        .decode(trimmed)
        .or_else(|_| general_purpose::URL_SAFE_NO_PAD.decode(trimmed))
        .map_err(|_| Base64DecodeError::Invalid("invalid base64 alphabet"))?;
    if decoded.len() > MAX_DECODED_BYTES {
        return Err(Base64DecodeError::PayloadTooLarge);
    }
    Ok(decoded)
}

fn split_fragment(input: &str) -> (&str, Option<String>) {
    match input.split_once('#') {
        Some((before, frag)) => {
            let decoded = percent_decode(frag).trim().to_string();
            (before, Some(decoded))
        }
        None => (input, None),
    }
}

fn split_query(input: &str) -> (&str, &str) {
    match input.split_once('?') {
        Some((before, query)) => (before, query),
        None => (input, ""),
    }
}

fn strip_trailing_path(authority: &str) -> &str {
    match authority.split_once('/') {
        Some((host_port, _)) => host_port,
        None => authority,
    }
}

fn split_host_port(authority: &str) -> Result<(String, u16), &'static str> {
    let authority = authority.trim();
    if authority.is_empty() {
        return Err("missing host and port");
    }

    let (host, port_str) = if let Some(rest) = authority.strip_prefix('[') {
        let (ipv6, after_bracket) = rest.split_once(']').ok_or("unclosed IPv6 host bracket")?;
        let port_str = after_bracket
            .strip_prefix(':')
            .ok_or("missing port after IPv6 host")?;
        (ipv6.trim(), port_str.trim())
    } else {
        let (host, port_str) = authority.rsplit_once(':').ok_or("missing port")?;
        (host.trim(), port_str.trim())
    };

    if host.is_empty() {
        return Err("empty server host");
    }
    let port: u16 = port_str
        .parse()
        .ok()
        .filter(|port| *port != 0)
        .ok_or("invalid server port")?;
    Ok((host.to_string(), port))
}

fn parse_query_params(query: &str) -> Vec<(String, String)> {
    if query.is_empty() {
        return Vec::new();
    }
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (
                percent_decode(k).trim().to_ascii_lowercase(),
                percent_decode(v).trim().to_string(),
            ),
            None => (
                percent_decode(pair).trim().to_ascii_lowercase(),
                String::new(),
            ),
        })
        .collect()
}

fn query_get(params: &[(String, String)], keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some((_, value)) = params.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            if !value.is_empty() {
                return Some(value.clone());
            }
        }
    }
    None
}

fn find_unsupported_tcp_header_type(params: &[(String, String)]) -> Option<String> {
    const HEADER_TYPE_KEYS: &[&str] = &["headertype", "header-type", "header_type"];
    params.iter().find_map(|(k, v)| {
        if !HEADER_TYPE_KEYS
            .iter()
            .any(|key| k.eq_ignore_ascii_case(key))
        {
            return None;
        }
        let normalized = v.trim().to_ascii_lowercase();
        (!normalized.is_empty() && normalized != "none").then_some(normalized)
    })
}

fn query_bool(params: &[(String, String)], keys: &[&str]) -> bool {
    query_get(params, keys).is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

fn percent_decode(input: &str) -> String {
    let out = percent_bytes(input, false).expect("permissive decoding preserves malformed escapes");
    match String::from_utf8(out) {
        Ok(valid) => valid,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    }
}

fn percent_bytes(input: &str, strict: bool) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%' && idx + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[idx + 1]), hex_nibble(bytes[idx + 2])) {
                out.push((hi << 4) | lo);
                idx += 3;
                continue;
            }
        }
        if strict && bytes[idx] == b'%' {
            return None;
        }
        out.push(bytes[idx]);
        idx += 1;
    }
    Some(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn json_non_empty_string(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn json_port(obj: &Map<String, Value>, key: &str) -> Option<u16> {
    let raw = obj.get(key)?;
    let num = raw
        .as_u64()
        .or_else(|| raw.as_str().and_then(|s| s.trim().parse::<u64>().ok()))?;
    u16::try_from(num).ok().filter(|p| *p != 0)
}

fn is_vmess_tls_enabled(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "tls" | "true" | "1"),
        Value::Number(n) => n.as_u64() == Some(1),
        _ => false,
    }
}

fn json_truthy(obj: &Map<String, Value>, key: &str) -> bool {
    match obj.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => {
            matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
        }
        Some(Value::Number(n)) => n.as_u64() == Some(1),
        _ => false,
    }
}

fn split_csv(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn first_non_empty_csv(input: &str) -> Option<String> {
    input
        .split(',')
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn is_valid_grpc_authority(value: &str) -> bool {
    !value.is_empty()
        && !value
            .bytes()
            .any(|b| b <= 32 || b >= 127 || b"/?#@".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::super::{parse_subscription_content, ParsedSubscriptionConfig, SubscriptionFormat};
    use super::*;
    use crate::configuration::native_validation;

    const SAMPLE_UUID: &str = "11111111-2222-3333-4444-555555555555";
    // Valid 32-byte X25519 base64url no-pad key for REALITY validation.
    const SAMPLE_REALITY_PBK: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn encode_b64_standard(s: &str) -> String {
        general_purpose::STANDARD.encode(s.as_bytes())
    }

    fn encode_b64_urlsafe_nopad(s: &str) -> String {
        general_purpose::URL_SAFE_NO_PAD.encode(s.as_bytes())
    }

    fn make_vmess(obj: Value) -> String {
        format!(
            "vmess://{}",
            general_purpose::STANDARD.encode(obj.to_string().as_bytes())
        )
    }

    fn assert_native_valid(config: &Value) {
        let text = serde_json::to_string(config).expect("serialize config");
        native_validation::validate_text(&text)
            .expect("generated Zero config must pass native_validation");
    }

    #[test]
    fn parses_all_supported_schemes_and_passes_native_validation() {
        let vmess_ws = make_vmess(json!({
            "v": "2",
            "ps": "HK VMess WS",
            "add": "hk.example.com",
            "port": "443",
            "id": SAMPLE_UUID,
            "aid": "0",
            "scy": "auto",
            "net": "ws",
            "type": "none",
            "host": "cdn.example.com",
            "path": "/ws",
            "tls": "tls",
            "sni": "sni.example.com",
            "alpn": "h2,http/1.1",
            "fp": "chrome"
        }));
        let vmess_grpc = make_vmess(json!({
            "v": "2",
            "ps": "JP VMess gRPC",
            "add": "jp.example.com",
            "port": 8443,
            "id": SAMPLE_UUID,
            "aid": 0,
            "net": "grpc",
            "type": "multi",
            "host": "grpc.example.com",
            "path": "my-grpc-service",
            "tls": "tls"
        }));
        let ss_sip002 = format!(
            "ss://{}@ss1.example.com:8388/?plugin=obfs-local%3Bobfs%3Dhttp%3Bobfs-host%3Dexample.com#SG%20SS%20SIP002",
            encode_b64_urlsafe_nopad("aes-256-gcm:my-secret-pass")
        );
        let ss_legacy = format!(
            "ss://{}#US%20SS%20Legacy",
            encode_b64_standard("chacha20-ietf-poly1305:legacy:pass@us.example.com:9000")
        );
        let ss_ipv6 = format!(
            "ss://{}@[2001:db8::1]:8388#IPv6%20SS",
            encode_b64_standard("aes-128-gcm:ipv6pass")
        );
        let trojan_ws = "trojan://tr%40pass@tr.example.com:443?sni=tr-sni.example.com&type=ws&host=ws.tr.example.com&path=%2Ftrojan&alpn=h2,http/1.1&allowInsecure=1&fp=chrome#TW%20Trojan%20WS";
        let vless_tls_ws = format!(
            "vless://{SAMPLE_UUID}@vl1.example.com:443?security=tls&sni=vl.example.com&type=ws&host=vl.example.com&path=%2Fvl&alpn=http/1.1#DE%20VLESS%20WS"
        );
        let vless_reality = format!(
            "vless://{SAMPLE_UUID}@vl2.example.com:443?security=reality&sni=www.cloudflare.com&pbk={SAMPLE_REALITY_PBK}&sid=abcd1234&flow=xtls-rprx-vision&fp=chrome&type=tcp#NL%20VLESS%20Reality"
        );
        let hy2_a = "hysteria2://hy2pass@hy1.example.com:443?sni=hy1.example.com&obfs=salamander&obfs-password=salamander-pass&insecure=1#UK%20Hy2";
        let hy2_b = "hy2://user:pass@hy2.example.com:8443?sni=hy2.example.com#FR%20Hy2";

        let raw_list = [
            vmess_ws,
            vmess_grpc,
            ss_sip002,
            ss_legacy,
            ss_ipv6,
            trojan_ws.to_string(),
            vless_tls_ws,
            vless_reality,
            hy2_a.to_string(),
            hy2_b.to_string(),
        ]
        .join("\r\n");

        // Encode with standard base64 and verify auto detection.
        let encoded = encode_b64_standard(&raw_list);
        let parsed: ParsedSubscriptionConfig =
            parse_subscription_content(&encoded, SubscriptionFormat::Auto)
                .expect("auto should parse base64 URI list");
        assert_eq!(parsed.format, SubscriptionFormat::Uri);
        assert_native_valid(&parsed.content);

        let outbounds = parsed.content["outbounds"].as_array().unwrap();
        assert_eq!(outbounds.len(), 12); // direct + block + 10 nodes
        assert_eq!(outbounds[0]["tag"], "direct");
        assert_eq!(outbounds[1]["tag"], "block");

        // Verify VMess WS + TLS fields
        let vm = &outbounds[2];
        assert_eq!(vm["tag"], "HK VMess WS");
        assert_eq!(vm["protocol"]["type"], "vmess");
        assert_eq!(vm["protocol"]["port"], 443);
        assert_eq!(vm["protocol"]["ws"]["path"], "/ws");
        assert_eq!(vm["protocol"]["ws"]["host"], "cdn.example.com");
        assert_eq!(vm["protocol"]["tls"]["server_name"], "sni.example.com");
        assert_eq!(vm["protocol"]["tls"]["alpn"], json!(["h2", "http/1.1"]));
        assert_eq!(vm["protocol"]["tls"]["client_fingerprint"], "chrome");

        // Verify VMess gRPC fields
        let vmg = &outbounds[3];
        assert_eq!(
            vmg["protocol"]["grpc"]["service_names"],
            json!(["my-grpc-service"])
        );
        assert_eq!(vmg["protocol"]["grpc"]["multi_mode"], true);
        assert_eq!(vmg["protocol"]["grpc"]["authority"], "grpc.example.com");

        // Verify SS SIP002 + plugin
        let ss1 = &outbounds[4];
        assert_eq!(ss1["tag"], "SG SS SIP002");
        assert_eq!(ss1["protocol"]["type"], "shadowsocks");
        assert_eq!(ss1["protocol"]["cipher"], "aes-256-gcm");
        assert_eq!(ss1["protocol"]["password"], "my-secret-pass");
        assert_eq!(ss1["protocol"]["plugin"]["command"], "obfs-local");
        assert_eq!(
            ss1["protocol"]["plugin"]["options"],
            "obfs=http;obfs-host=example.com"
        );

        // Verify SS legacy with ':' in password
        let ss2 = &outbounds[5];
        assert_eq!(ss2["tag"], "US SS Legacy");
        assert_eq!(ss2["protocol"]["cipher"], "chacha20-ietf-poly1305");
        assert_eq!(ss2["protocol"]["password"], "legacy:pass");
        assert_eq!(ss2["protocol"]["server"], "us.example.com");
        assert_eq!(ss2["protocol"]["port"], 9000);

        // Verify IPv6 SS
        let ss3 = &outbounds[6];
        assert_eq!(ss3["protocol"]["server"], "2001:db8::1");
        assert_eq!(ss3["protocol"]["port"], 8388);

        // Verify Trojan WS (and percent-decoded password + ignored alpn)
        let tr = &outbounds[7];
        assert_eq!(tr["tag"], "TW Trojan WS");
        assert_eq!(tr["protocol"]["password"], "tr@pass");
        assert_eq!(tr["protocol"]["sni"], "tr-sni.example.com");
        assert_eq!(tr["protocol"]["insecure"], true);
        assert_eq!(tr["protocol"]["ws"]["path"], "/trojan");
        assert_eq!(tr["protocol"]["ws"]["host"], "ws.tr.example.com");
        assert!(tr["protocol"].get("alpn").is_none());

        // Verify VLESS Reality
        let vlr = &outbounds[9];
        assert_eq!(vlr["tag"], "NL VLESS Reality");
        assert_eq!(vlr["protocol"]["flow"], "xtls-rprx-vision");
        assert_eq!(vlr["protocol"]["reality"]["public_key"], SAMPLE_REALITY_PBK);
        assert_eq!(vlr["protocol"]["reality"]["short_id"], "abcd1234");
        assert_eq!(
            vlr["protocol"]["reality"]["server_name"],
            "www.cloudflare.com"
        );

        // Verify Hysteria2 + Salamander obfs
        let hy = &outbounds[10];
        assert_eq!(hy["tag"], "UK Hy2");
        assert_eq!(hy["protocol"]["type"], "hysteria2");
        assert_eq!(hy["protocol"]["server_name"], "hy1.example.com");
        assert_eq!(hy["protocol"]["insecure"], true);
        assert_eq!(hy["protocol"]["transport"]["obfs"]["type"], "salamander");
        assert_eq!(
            hy["protocol"]["transport"]["obfs"]["password"],
            "salamander-pass"
        );

        // Verify default Proxy selector group & route final
        let groups = parsed.content["outbound_groups"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["tag"], "Proxy");
        assert_eq!(groups[0]["type"], "selector");
        assert_eq!(groups[0]["outbounds"].as_array().unwrap().len(), 10);
        assert_eq!(parsed.content["route"]["final"]["outbound"], "Proxy");
    }

    #[test]
    fn decodes_urlsafe_unpadded_base64_with_embedded_whitespace_and_bom() {
        let raw = format!(
            "\u{feff}\n\nss://{}@node.example.com:8388#Node%20One\n\n",
            encode_b64_urlsafe_nopad("aes-256-gcm:pass1")
        );
        let unpadded = general_purpose::URL_SAFE_NO_PAD.encode(raw.as_bytes());
        let with_newlines = format!("{}\n{}", &unpadded[..12], &unpadded[12..]);
        let parsed = parse_subscription_content(&with_newlines, SubscriptionFormat::Auto).unwrap();
        assert_eq!(parsed.format, SubscriptionFormat::Uri);
        assert_eq!(parsed.content["outbounds"][2]["tag"], "Node One");
        assert_native_valid(&parsed.content);
    }

    #[test]
    fn disambiguates_duplicate_and_reserved_tags() {
        let raw = [
            "trojan://p1@a.example.com:443#HK",
            "trojan://p2@b.example.com:443#HK",
            "trojan://p3@c.example.com:443#Proxy",
            "trojan://p4@d.example.com:443#direct",
            "trojan://p5@e.example.com:443#block",
        ]
        .join("\n");
        let encoded = encode_b64_standard(&raw);
        let parsed = parse_subscription_content(&encoded, SubscriptionFormat::Uri).unwrap();
        assert_native_valid(&parsed.content);

        let tags: Vec<&str> = parsed.content["outbound_groups"][0]["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            tags,
            vec!["HK", "HK (2)", "Proxy (2)", "direct (2)", "block (2)"]
        );
    }

    #[test]
    fn rejects_mixed_valid_and_invalid_uri_lines_without_silently_dropping() {
        let raw = [
            "trojan://p1@a.example.com:443#Valid",
            "ssr://not-supported-scheme",
        ]
        .join("\n");
        let encoded = encode_b64_standard(&raw);
        let err = parse_subscription_content(&encoded, SubscriptionFormat::Auto).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(err.message.contains("line 2"));
        assert!(err.message.contains("unsupported proxy URI scheme"));
    }

    #[test]
    fn rejects_malformed_uris_and_empty_decoded_lists() {
        // Empty decoded base64 list
        let empty = encode_b64_standard("   \n\r\n  ");
        assert_eq!(
            parse_subscription_content(&empty, SubscriptionFormat::Uri)
                .unwrap_err()
                .code,
            "invalid_argument"
        );

        // Malformed vmess JSON
        let bad_vmess =
            encode_b64_standard(&format!("vmess://{}", encode_b64_standard("{not-json}")));
        let err = parse_subscription_content(&bad_vmess, SubscriptionFormat::Auto).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(err.message.contains("vmess payload is not valid JSON"));

        // Invalid port 0
        let zero_port = encode_b64_standard("trojan://secret@example.com:0#BadPort");
        let err = parse_subscription_content(&zero_port, SubscriptionFormat::Auto).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(err.message.contains("invalid server port"));

        // VLESS REALITY missing pbk
        let missing_pbk = encode_b64_standard(&format!(
            "vless://{SAMPLE_UUID}@example.com:443?security=reality#NoPbk"
        ));
        let err = parse_subscription_content(&missing_pbk, SubscriptionFormat::Auto).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(err.message.contains("missing pbk"));

        // Hysteria2 Salamander password too short (< 4 bytes fails zero_config validation)
        let short_obfs = encode_b64_standard(
            "hy2://pass@example.com:443?obfs=salamander&obfs-password=abc#ShortObfs",
        );
        let err = parse_subscription_content(&short_obfs, SubscriptionFormat::Auto).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
    }

    #[test]
    fn disambiguates_large_duplicate_lists_and_explicit_suffix_collisions() {
        // Explicit suffix collisions: ["HK", "HK (2)", "HK"] -> ["HK", "HK (2)", "HK (3)"]
        let collisions_raw = [
            "trojan://p1@a.example.com:443#HK",
            "trojan://p2@b.example.com:443#HK%20(2)",
            "trojan://p3@c.example.com:443#HK",
            "trojan://p4@d.example.com:443#HK",
        ]
        .join("\n");
        let parsed = parse_raw_uri_list(&collisions_raw).unwrap();
        let tags: Vec<&str> = parsed["outbound_groups"][0]["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(tags, vec!["HK", "HK (2)", "HK (3)", "HK (4)"]);

        // 2,000 identical node names must complete quickly in O(n) amortized time with unique tags.
        let many_raw = (0..2000)
            .map(|i| format!("trojan://p{i}@n{i}.example.com:443#HK"))
            .collect::<Vec<_>>()
            .join("\n");
        let many_parsed = parse_raw_uri_list(&many_raw).unwrap();
        let many_tags: Vec<&str> = many_parsed["outbound_groups"][0]["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(many_tags.len(), 2000);
        assert_eq!(many_tags[0], "HK");
        assert_eq!(many_tags[1], "HK (2)");
        assert_eq!(many_tags[1999], "HK (2000)");
        let unique: HashSet<&str> = many_tags.iter().copied().collect();
        assert_eq!(unique.len(), 2000);
    }

    #[test]
    fn parses_legacy_ss_base64_containing_slash_without_truncating() {
        // Password containing "??" produces '/' in standard Base64 ('?' is 0x3F = 0b00111111).
        let payload = "aes-256-gcm:pw??slash@ss-slash.example.com:8388";
        let encoded_body = encode_b64_standard(payload);
        assert!(
            encoded_body.contains('/'),
            "test fixture must contain '/' in standard Base64: {encoded_body}"
        );

        let uri = format!("ss://{encoded_body}#Slash%20Legacy%20SS");
        let parsed = parse_subscription_content(&uri, SubscriptionFormat::Auto).unwrap();
        assert_eq!(parsed.format, SubscriptionFormat::Uri);
        assert_native_valid(&parsed.content);

        let node = &parsed.content["outbounds"][2];
        assert_eq!(node["tag"], "Slash Legacy SS");
        assert_eq!(node["protocol"]["type"], "shadowsocks");
        assert_eq!(node["protocol"]["cipher"], "aes-256-gcm");
        assert_eq!(node["protocol"]["password"], "pw??slash");
        assert_eq!(node["protocol"]["server"], "ss-slash.example.com");
        assert_eq!(node["protocol"]["port"], 8388);

        // Also ensure a decoded trailing path after host:port is stripped cleanly.
        let payload_with_path = "aes-256-gcm:pw??slash@ss-slash.example.com:8388/extra";
        let encoded_with_path = encode_b64_standard(payload_with_path);
        assert!(encoded_with_path.contains('/'));
        let uri_with_path = format!("ss://{encoded_with_path}#Slash%20Path%20SS");
        let parsed_with_path = parse_raw_uri_list(&uri_with_path).unwrap();
        let node2 = &parsed_with_path["outbounds"][2];
        assert_eq!(node2["protocol"]["server"], "ss-slash.example.com");
        assert_eq!(node2["protocol"]["port"], 8388);
    }

    #[test]
    fn rejects_explicit_tcp_header_type_obfuscation_for_vless_trojan_and_ss() {
        for bad_vless in [
            format!("vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&type=tcp&headerType=http#BadVlessTcpHttp"),
            format!("vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&type=raw&headerType=HTTP#BadVlessRawHttp"),
            format!("vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&headerType=http#BadVlessDefaultTcpHttp"),
            format!("vless://{SAMPLE_UUID}@vl.example.com:443?security=reality&pbk={SAMPLE_REALITY_PBK}&type=tcp&headerType=http#BadVlessRealityHttp"),
        ] {
            let err = parse_raw_uri_list(&bad_vless)
                .expect_err("VLESS explicit headerType != none must be rejected");
            assert_eq!(err.code, "invalid_argument");
            assert!(err.message.contains("header obfuscation"));
        }

        // headerType=none (case-insensitive) remains accepted as bare TCP.
        let good_vless = format!(
            "vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&type=tcp&headerType=None#GoodVlessTcpNone"
        );
        let parsed = parse_raw_uri_list(&good_vless).expect("headerType=None must be accepted");
        assert_native_valid(&parsed);
        assert_eq!(parsed["outbounds"][2]["protocol"]["type"], "vless");

        // Trojan and Shadowsocks also reject explicit TCP headerType != none.
        let bad_trojan = "trojan://pass@tr.example.com:443?type=tcp&headerType=http#BadTrojanHttp";
        let trojan_err = parse_raw_uri_list(bad_trojan)
            .expect_err("Trojan explicit headerType != none must be rejected");
        assert_eq!(trojan_err.code, "invalid_argument");
        assert!(trojan_err.message.contains("header obfuscation"));

        let bad_ss = format!(
            "ss://{}@ss.example.com:8388?headerType=http#BadSsHttp",
            encode_b64_urlsafe_nopad("aes-256-gcm:pass")
        );
        let ss_err = parse_raw_uri_list(&bad_ss)
            .expect_err("Shadowsocks explicit headerType != none must be rejected");
        assert_eq!(ss_err.code, "invalid_argument");
        assert!(ss_err.message.contains("header obfuscation"));
    }

    #[test]
    fn rejects_duplicate_and_aliased_tcp_header_type_query_params() {
        let ss_userinfo = encode_b64_urlsafe_nopad("aes-256-gcm:pass");
        let conflicting_queries = [
            "headerType=none&headerType=http",
            "headerType=NONE&header-type=http",
            "headerType=none&header_type=HTTP",
            "header-type=none&HEADERTYPE=http",
            "header_type=&Header-Type=srtp",
        ];

        for query in conflicting_queries {
            let vless = format!(
                "vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&type=tcp&{query}#ConflictVless"
            );
            let vless_err = parse_raw_uri_list(&vless)
                .expect_err(&format!("VLESS must reject conflicting query: {query}"));
            assert_eq!(vless_err.code, "invalid_argument");
            assert!(vless_err.message.contains("header obfuscation"));

            let trojan =
                format!("trojan://pass@tr.example.com:443?type=tcp&{query}#ConflictTrojan");
            let trojan_err = parse_raw_uri_list(&trojan)
                .expect_err(&format!("Trojan must reject conflicting query: {query}"));
            assert_eq!(trojan_err.code, "invalid_argument");
            assert!(trojan_err.message.contains("header obfuscation"));

            let ss = format!("ss://{ss_userinfo}@ss.example.com:8388?{query}#ConflictSs");
            let ss_err = parse_raw_uri_list(&ss)
                .expect_err(&format!("SS must reject conflicting query: {query}"));
            assert_eq!(ss_err.code, "invalid_argument");
            assert!(ss_err.message.contains("header obfuscation"));
        }

        // Multiple empty / none headerType aliases remain accepted across all three schemes.
        let benign_query = "headerType=none&header-type=None&header_type=";
        for uri in [
            format!("vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&type=tcp&{benign_query}#OkVless"),
            format!("trojan://pass@tr.example.com:443?type=tcp&{benign_query}#OkTrojan"),
            format!("ss://{ss_userinfo}@ss.example.com:8388?{benign_query}#OkSs"),
        ] {
            let parsed = parse_raw_uri_list(&uri)
                .expect("multiple none/empty headerType aliases must remain accepted");
            assert_native_valid(&parsed);
        }
    }

    #[test]
    fn rejects_conflicting_header_type_on_non_tcp_transports_for_trojan_and_vless() {
        let bad_trojan_ws = "trojan://pass@tr.example.com:443?type=ws&path=%2Fws&headerType=none&header_type=http#ConflictTrojanWs";
        let trojan_err = parse_raw_uri_list(bad_trojan_ws)
            .expect_err("Trojan WS with conflicting headerType/header_type must be rejected");
        assert_eq!(trojan_err.code, "invalid_argument");
        assert!(trojan_err.message.contains("header obfuscation"));

        let bad_vless_ws = format!(
            "vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&type=ws&path=%2Fws&headerType=none&header_type=http#ConflictVlessWs"
        );
        let vless_err = parse_raw_uri_list(&bad_vless_ws)
            .expect_err("VLESS WS with conflicting headerType/header_type must be rejected");
        assert_eq!(vless_err.code, "invalid_argument");
        assert!(vless_err.message.contains("header obfuscation"));

        // Control: non-TCP WS URIs with only benign none/empty headerType aliases remain accepted.
        for ok_uri in [
            "trojan://pass@tr.example.com:443?type=ws&path=%2Fws&headerType=none&header_type=#OkTrojanWs"
                .to_string(),
            format!(
                "vless://{SAMPLE_UUID}@vl.example.com:443?security=tls&type=ws&path=%2Fws&headerType=none&header_type=#OkVlessWs"
            ),
        ] {
            let parsed = parse_raw_uri_list(&ok_uri)
                .expect("WS URI with benign none/empty headerType aliases must remain accepted");
            assert_native_valid(&parsed);
        }
    }

    #[test]
    fn rejects_oversized_base64_payload_over_8_mib_budget() {
        // 8 MiB + 1 byte encoded as valid Base64 (11,184,812 'A's decodes to 8,388,609 bytes).
        let oversized_b64 =
            "A".repeat((znet_client_capabilities::network::MAX_BODY_BYTES / 3 + 1) * 4);
        let detect_err = decode_base64_uri_list_text(&oversized_b64)
            .expect_err("decode_base64_uri_list_text must reject Base64 exceeding 8 MiB budget");
        assert_eq!(detect_err.code, "invalid_argument");
        assert!(detect_err.message.contains("8 MiB"));

        let parse_err = parse_base64_uri_list(&oversized_b64)
            .expect_err("parse_base64_uri_list must reject Base64 exceeding 8 MiB budget");
        assert_eq!(parse_err.code, "invalid_argument");
        assert!(parse_err.message.contains("8 MiB"));

        let auto_err = parse_subscription_content(&oversized_b64, SubscriptionFormat::Auto)
            .expect_err("auto subscription parse must propagate 8 MiB Base64 budget error");
        assert_eq!(auto_err.code, "invalid_argument");
        assert!(auto_err.message.contains("8 MiB"));
    }
}
