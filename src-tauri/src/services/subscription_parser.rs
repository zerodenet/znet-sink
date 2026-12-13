//! Pure subscription format parser & Clash-to-Zero converter.
//!
//! Parses Base64 Zero JSON, Clash, sing-box, Surge and URI lists,
//! extracts `Subscription-Userinfo`, normalizes Clash
//! `rule-providers` and Zero `url` rule sets, and computes configuration
//! capabilities without touching persistence or kernel state.

use std::collections::BTreeSet;

use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::{ProxyConfigCapabilities, SubscriptionFormat};

mod providers;
mod relay;
pub(crate) mod singbox;
pub(crate) mod surge;
mod uri_list;

use relay::{
    apply_dialer_proxy_chains, fold_ws_max_early_data, is_reserved_ws_header,
    is_valid_grpc_authority, prune_empty_clash_groups, ConvertedClashProxy,
};

fn is_base64_budget_exceeded_error(error: &AppError) -> bool {
    error.message == BASE64_BUDGET_EXCEEDED_MESSAGE
}

pub(crate) fn parse_base64_third_party_config_if_applicable(
    content: &str,
    parse_clash: impl FnOnce(&str) -> Option<AppResult<Value>>,
) -> Option<AppResult<Value>> {
    let decoded = match decode_base64(content) {
        Ok(bytes) => bytes,
        Err(error) if is_base64_budget_exceeded_error(&error) => return Some(Err(error)),
        Err(_) => return None,
    };
    let decoded = std::str::from_utf8(&decoded).ok()?;
    let text = decoded.trim_start_matches('﻿').trim();
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if singbox::looks_like_singbox_config(&value) {
            return Some(singbox::convert_singbox_to_zero(&value));
        }
        return looks_like_zero_config(&value).then_some(Ok(value));
    }
    if surge::looks_like_surge_config(text) {
        return Some(surge::convert_surge_to_zero(text));
    }
    parse_clash(text)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubscriptionUserinfo {
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire_secs: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRuleSetRef {
    pub tag: String,
    pub url: String,
    pub format: String,
    pub update_interval_secs: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct ParsedSubscriptionConfig {
    pub content: Value,
    pub format: SubscriptionFormat,
    pub remote_rule_sets: Vec<RemoteRuleSetRef>,
    pub node_count: u32,
}

pub(crate) struct ProviderSource {
    clash: Value,
    providers: Vec<providers::ClashProxyProvider>,
}

impl ProviderSource {
    pub(crate) fn requests(&self) -> impl Iterator<Item = (&str, &str)> {
        self.providers
            .iter()
            .map(|p| (p.name.as_str(), p.url.as_str()))
    }

    pub(crate) fn resolve(
        self,
        bodies: Vec<(String, String)>,
        preserve_rules: bool,
    ) -> AppResult<ParsedSubscriptionConfig> {
        let mut resolved = Vec::new();
        let mut budget =
            crate::services::proxy_config::subscription_options::MAX_CLASH_REGEX_STEPS_TOTAL;
        for (name, body) in bodies {
            let Some(provider) = self.providers.iter().find(|provider| provider.name == name)
            else {
                continue;
            };
            let nodes = providers::parse_clash_proxy_provider_payload(&body)?;
            resolved.push((
                name,
                providers::apply_proxy_provider_filters_and_prefix(provider, nodes, &mut budget)?,
            ));
        }
        let mut clash = self.clash;
        if !preserve_rules {
            clash.as_object_mut().unwrap().remove("rules");
        }
        let (content, remote_rule_sets) = compose_clash(&clash, &resolved)?;
        let node_count = count_proxy_nodes(&content);
        if node_count == 0 {
            return Err(AppError::invalid_argument(
                "未能从订阅源及其代理提供者读取可用节点",
            ));
        }
        Ok(ParsedSubscriptionConfig {
            content,
            format: SubscriptionFormat::ClashYaml,
            remote_rule_sets,
            node_count,
        })
    }
}

#[cfg(test)]
#[test]
fn two_provider_payloads_keep_owner_membership_and_fail_without_required_source() {
    let input = r#"
proxy-providers:
  west: { type: http, url: https://west.example/config, prefix: 'west-' }
  east: { type: http, url: https://east.example/config, filter: '^HK' }
proxy-groups:
  - { name: West, type: select, use: [west] }
  - { name: East, type: select, use: [east] }
rules: ['DOMAIN-SUFFIX,example.com,East', 'MATCH,West']
"#;
    let node = || "ss://YWVzLTEyOC1nY206dGVzdA@198.51.100.10:443#HK".to_owned();
    let plan = || {
        parse_provider_source(input, SubscriptionFormat::Auto)
            .unwrap()
            .unwrap()
    };
    let resolved = plan()
        .resolve(vec![("west".into(), node()), ("east".into(), node())], true)
        .unwrap();
    assert_eq!(resolved.node_count, 2);
    assert_eq!(
        resolved.content["outbound_groups"][0]["outbounds"],
        json!(["west-HK"])
    );
    assert_eq!(
        resolved.content["outbound_groups"][1]["outbounds"],
        json!(["HK"])
    );
    assert_eq!(resolved.content["route"]["final"]["outbound"], "West");
    assert!(plan().resolve(vec![("west".into(), node())], true).is_err());
}

pub(crate) fn parse_provider_source(
    content: &str,
    format: SubscriptionFormat,
) -> AppResult<Option<ProviderSource>> {
    if !matches!(
        format,
        SubscriptionFormat::Auto | SubscriptionFormat::ClashYaml
    ) {
        return Ok(None);
    }
    let content = normalized_text(content);
    let yaml = |text: &str| {
        let text = normalized_text(text);
        if text.starts_with('<') {
            return None;
        }
        serde_yaml::from_str::<Value>(text)
            .ok()
            .filter(|value| value.get("proxy-providers").is_some() && !is_response_envelope(value))
    };
    let value = if let Some(value) = yaml(content) {
        value
    } else {
        let decoded = match decode_base64(content) {
            Ok(decoded) => decoded,
            Err(error) if is_base64_budget_exceeded_error(&error) => return Err(error),
            Err(_) => return Ok(None),
        };
        let Some(value) = std::str::from_utf8(&decoded).ok().and_then(yaml) else {
            return Ok(None);
        };
        value
    };
    let root = value
        .as_object()
        .ok_or_else(|| AppError::invalid_argument("invalid Clash provider source"))?;
    let providers = providers::extract_clash_proxy_providers(root)?;
    Ok(Some(ProviderSource {
        clash: value,
        providers,
    }))
}

pub fn parse_subscription_userinfo(header: &str) -> SubscriptionUserinfo {
    let mut info = SubscriptionUserinfo::default();
    for pair in header.split(';') {
        let pair = pair.trim();
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let Ok(value) = value.trim().parse::<u64>() else {
            continue;
        };
        match key {
            "upload" => info.upload = Some(value),
            "download" => info.download = Some(value),
            "total" => info.total = Some(value),
            "expire" => info.expire_secs = Some(value),
            _ => {}
        }
    }
    info
}

pub fn parse_subscription_content(
    content: &str,
    format: SubscriptionFormat,
) -> AppResult<ParsedSubscriptionConfig> {
    let trimmed = normalized_text(content);
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription response must not be empty",
        ));
    }

    let mut parsed = match format {
        SubscriptionFormat::Auto => parse_auto(trimmed)?,
        SubscriptionFormat::ZeroBase64Json => parse_base64_json(trimmed)?,
        SubscriptionFormat::Uri => parse_uri_list(trimmed)?,
        SubscriptionFormat::ClashYaml => {
            parse_clash_yaml(trimmed).or_else(|_| parse_base64_clash_yaml(trimmed))?
        }
    };

    if parsed.format == SubscriptionFormat::ClashYaml {
        apply_clash_urltest_tolerances(trimmed, &mut parsed.content);
    }

    // Also extract any Zero-native `type: "url"` rule sets from `route.rule_sets`.
    let zero_url_rule_sets = extract_zero_url_rule_sets(&parsed.content)?;
    for remote in zero_url_rule_sets {
        if !parsed.remote_rule_sets.iter().any(|r| r.tag == remote.tag) {
            parsed.remote_rule_sets.push(remote);
        }
    }

    parsed.node_count = count_proxy_nodes(&parsed.content);
    Ok(parsed)
}

const HTML: &str = "订阅返回了 HTML 网页，请使用客户端订阅链接而非登录页";
const JSON_RESPONSE: &str = "订阅返回的 JSON 响应不是可用配置，请确认订阅链接有效";
const RAW_ZERO: &str =
    "plaintext Zero JSON subscriptions are not supported; use Base64 Zero JSON (format: zero)";
const CLASH: &str = "Clash 配置无效，请检查格式和协议";
const SING_BOX: &str = "sing-box 配置无效或包含不支持的协议";
const SURGE: &str = "Surge 配置无效或包含不支持的协议";
const UNKNOWN: &str = "无法识别订阅格式，请检查订阅链接是否有效";

// Detailed local parser diagnostics must never become a saved sync error.
pub(crate) fn parse_remote_content(
    content: &str,
    format: SubscriptionFormat,
) -> AppResult<ParsedSubscriptionConfig> {
    parse_subscription_content(content, format).map_err(|error| {
        let hint = match error.message.as_str() {
            HTML
            | JSON_RESPONSE
            | RAW_ZERO
            | CLASH
            | SING_BOX
            | SURGE
            | UNKNOWN
            | BASE64_BUDGET_EXCEEDED_MESSAGE
            | "subscription response must not be empty" => return error,
            msg if msg.starts_with("subscription URI") || format == SubscriptionFormat::Uri => {
                "节点 URI 列表无效，请检查格式和协议"
            }
            _ if format == SubscriptionFormat::ClashYaml => CLASH,
            _ if format == SubscriptionFormat::ZeroBase64Json => "Base64 Zero JSON 配置无效",
            _ => UNKNOWN,
        };
        AppError::invalid_argument(hint)
    })
}

fn normalized_text(text: &str) -> &str {
    text.trim().trim_start_matches('\u{feff}').trim_start()
}

fn is_response_envelope(value: &Value) -> bool {
    value.as_object().is_some_and(|obj| {
        obj.keys().any(|key| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "error"
                    | "errors"
                    | "message"
                    | "error_description"
                    | "error_code"
                    | "success"
                    | "code"
                    | "token"
                    | "access_token"
                    | "refresh_token"
                    | "password"
                    | "credentials"
                    | "authorization"
            )
        })
    })
}

fn parse_auto(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    // Only one transport wrapper. Never reinterpret arbitrary decoded JSON as Zero.
    let bytes = match decode_base64(content) {
        Ok(bytes) => Some(bytes),
        Err(e) if is_base64_budget_exceeded_error(&e) => return Err(e),
        Err(_) => None,
    };
    let decoded = bytes.as_deref().and_then(|b| std::str::from_utf8(b).ok());
    let text = decoded.map(normalized_text).unwrap_or(content);
    if text.starts_with('<') {
        return Err(AppError::invalid_argument(HTML));
    }
    if text.starts_with(['{', '[']) {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            if is_response_envelope(&value) {
                return Err(AppError::invalid_argument(JSON_RESPONSE));
            }
            if singbox::looks_like_singbox_config(&value) {
                return converted_auto(singbox::convert_subscription(&value), SING_BOX);
            }
            if value.get("proxies").is_none() {
                if !looks_like_zero_config(&value) {
                    return Err(AppError::invalid_argument(JSON_RESPONSE));
                }
                if decoded.is_none() {
                    return Err(AppError::invalid_argument(RAW_ZERO));
                }
                return zero_subscription(value);
            }
        }
    }
    if surge::has_section_first(text) && surge::looks_like_surge_config(text) {
        return converted_auto(surge::convert_subscription(text), SURGE);
    }
    if uri_list::looks_like_uri_list_text(text)
        || (decoded.is_some()
            && uri_list::looks_like_uri_line(text.lines().next().unwrap_or_default()))
    {
        return uri_list::parse_raw_uri_list(text).map(uri_subscription);
    }
    // The existing URI decoder also accepts redundant trailing padding.
    if decoded.is_none() && content.ends_with('=') {
        if let Some(uri_text) = uri_list::decode_base64_uri_list_text(content)? {
            return uri_list::parse_raw_uri_list(&uri_text).map(uri_subscription);
        }
    }
    parse_clash_yaml(text).map_err(|_| {
        let hint = if text
            .lines()
            .any(|line| line.trim_start().starts_with("proxies:"))
        {
            CLASH
        } else {
            UNKNOWN
        };
        AppError::invalid_argument(hint)
    })
}

fn converted_auto(
    result: AppResult<Value>,
    hint: &'static str,
) -> AppResult<ParsedSubscriptionConfig> {
    Ok(ParsedSubscriptionConfig {
        content: result.map_err(|_| AppError::invalid_argument(hint))?,
        format: SubscriptionFormat::Auto,
        remote_rule_sets: Vec::new(),
        node_count: 0,
    })
}

pub(crate) fn parse_uri_list_if_applicable(content: &str) -> Option<AppResult<Value>> {
    let content = content.trim();
    if content.is_empty() {
        return None;
    }
    if uri_list::looks_like_uri_list_text(content) {
        return Some(uri_list::parse_raw_uri_list(content));
    }
    match uri_list::decode_base64_uri_list_text(content) {
        Ok(Some(decoded)) => Some(uri_list::parse_raw_uri_list(&decoded)),
        Ok(None) => None,
        Err(error) => Some(Err(error)),
    }
}

fn parse_uri_list(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let parsed = if uri_list::looks_like_uri_list_text(content) {
        uri_list::parse_raw_uri_list(content)
    } else {
        uri_list::parse_base64_uri_list(content)
    }?;
    Ok(uri_subscription(parsed))
}

fn uri_subscription(content: Value) -> ParsedSubscriptionConfig {
    ParsedSubscriptionConfig {
        content,
        format: SubscriptionFormat::Uri,
        remote_rule_sets: Vec::new(),
        node_count: 0,
    }
}

pub fn looks_like_zero_config(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    const KNOWN_KEYS: &[&str] = &[
        "outbounds",
        "outbound_groups",
        "route",
        "inbounds",
        "dns",
        "policy_groups",
        "policies",
    ];
    KNOWN_KEYS.iter().any(|key| object.contains_key(*key))
}

fn parse_base64_json(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let decoded = decode_base64(content)?;
    let decoded = String::from_utf8(decoded).map_err(|error| {
        AppError::invalid_argument(format!(
            "subscription decoded content is not valid UTF-8: {error}"
        ))
    })?;
    let value: Value = serde_json::from_str(normalized_text(&decoded)).map_err(|error| {
        AppError::invalid_argument(format!("subscription decoded JSON is invalid: {error}"))
    })?;
    zero_subscription(value)
}

fn zero_subscription(value: Value) -> AppResult<ParsedSubscriptionConfig> {
    if !looks_like_zero_config(&value)
        || is_response_envelope(&value)
        || singbox::looks_like_singbox_config(&value)
    {
        return Err(AppError::invalid_argument(JSON_RESPONSE));
    }
    Ok(ParsedSubscriptionConfig {
        content: value,
        format: SubscriptionFormat::ZeroBase64Json,
        remote_rule_sets: Vec::new(),
        node_count: 0,
    })
}

fn parse_clash_yaml(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let clash: Value = serde_yaml::from_str(content).map_err(|error| {
        AppError::invalid_argument(format!("subscription Clash YAML is invalid: {error}"))
    })?;
    if is_response_envelope(&clash) {
        return Err(AppError::invalid_argument(JSON_RESPONSE));
    }
    let (value, rule_providers) = convert_clash_to_zero(&clash)?;
    Ok(ParsedSubscriptionConfig {
        content: value,
        format: SubscriptionFormat::ClashYaml,
        remote_rule_sets: rule_providers,
        node_count: 0,
    })
}

fn parse_base64_clash_yaml(content: &str) -> AppResult<ParsedSubscriptionConfig> {
    let decoded = decode_base64(content)?;
    let decoded = String::from_utf8(decoded).map_err(|error| {
        AppError::invalid_argument(format!(
            "subscription decoded content is not valid UTF-8: {error}"
        ))
    })?;
    parse_clash_yaml(normalized_text(&decoded))
}

pub fn extract_zero_url_rule_sets(content: &Value) -> AppResult<Vec<RemoteRuleSetRef>> {
    let Some(rule_sets) = content
        .pointer("/route/rule_sets")
        .and_then(Value::as_array)
    else {
        return Ok(Vec::new());
    };
    let mut extracted = Vec::new();
    for item in rule_sets {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let kind = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if kind != "url" && kind != "remote" {
            continue;
        }
        let tag = string_field(obj, "tag").ok_or_else(|| {
            AppError::invalid_argument("remote rule_set entry must specify a tag")
        })?;
        let url = string_field(obj, "url").ok_or_else(|| {
            AppError::invalid_argument(format!("remote rule_set '{tag}' must specify a url"))
        })?;
        let format = string_field(obj, "format")
            .unwrap_or_else(|| "zrs".to_string())
            .to_ascii_lowercase();
        let update_interval_secs = obj
            .get("update_interval_seconds")
            .or_else(|| obj.get("update_interval_secs"))
            .or_else(|| obj.get("interval"))
            .and_then(value_as_u64)
            .filter(|v| *v > 0);
        extracted.push(RemoteRuleSetRef {
            tag,
            url,
            format,
            update_interval_secs,
        });
    }
    Ok(extracted)
}

pub fn count_proxy_nodes(content: &Value) -> u32 {
    let Some(outbounds) = content.get("outbounds").and_then(Value::as_array) else {
        return 0;
    };
    outbounds
        .iter()
        .filter(|node| is_countable_proxy(resolve_outbound_protocol(node)))
        .count() as u32
}

pub fn inspect_capabilities(content: Option<&Value>) -> ProxyConfigCapabilities {
    let Some(root) = content.and_then(Value::as_object) else {
        return ProxyConfigCapabilities::default();
    };
    let has_proxy_nodes = count_proxy_nodes(&Value::Object(root.clone())) > 0
        || root
            .get("proxies")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty());
    let groups = root
        .get("outbound_groups")
        .or_else(|| root.get("proxy-groups"))
        .or_else(|| root.get("policies"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let has_proxy_groups = !groups.is_empty();
    let has_selector = groups.iter().any(|group| {
        group
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("selector") || t.eq_ignore_ascii_case("select"))
    });
    let has_url_test = groups.iter().any(|group| {
        group.get("type").and_then(Value::as_str).is_some_and(|t| {
            t.eq_ignore_ascii_case("url_test")
                || t.eq_ignore_ascii_case("urltest")
                || t.eq_ignore_ascii_case("url-test")
        })
    });
    let route = root.get("route").and_then(Value::as_object);
    let has_route_rules = route
        .and_then(|r| r.get("rules"))
        .or_else(|| root.get("rules"))
        .and_then(Value::as_array)
        .is_some_and(|rules| !rules.is_empty());
    let has_rule_sets = route
        .and_then(|r| r.get("rule_sets"))
        .or_else(|| root.get("rule_sets"))
        .and_then(Value::as_array)
        .is_some_and(|sets| !sets.is_empty());
    let mut feature_keys = Vec::new();
    if has_proxy_nodes {
        feature_keys.push("proxyNodes".to_string());
    }
    if has_proxy_groups {
        feature_keys.push("proxyGroups".to_string());
    }
    if has_selector {
        feature_keys.push("selector".to_string());
    }
    if has_url_test {
        feature_keys.push("urlTest".to_string());
    }
    if has_route_rules {
        feature_keys.push("routeRules".to_string());
    }
    if has_rule_sets {
        feature_keys.push("ruleSets".to_string());
    }
    if root.get("runtime").and_then(|rt| rt.get("dns")).is_some() {
        feature_keys.push("dns".to_string());
    }
    if root
        .get("endpoints")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty())
    {
        feature_keys.push("endpoints".to_string());
    }
    ProxyConfigCapabilities {
        has_proxy_nodes,
        has_proxy_groups,
        has_route_rules,
        has_rule_sets,
        has_selector,
        has_url_test,
        feature_keys,
    }
}

fn is_countable_proxy(protocol: &str) -> bool {
    const GROUPS_AND_SPECIAL: &[&str] = &[
        "direct",
        "block",
        "dns",
        "selector",
        "urltest",
        "url_test",
        "fallback",
        "loadbalance",
        "load_balance",
        "relay",
    ];
    !GROUPS_AND_SPECIAL
        .iter()
        .any(|kind| protocol.eq_ignore_ascii_case(kind))
}

fn resolve_outbound_protocol(node: &Value) -> &str {
    node.get("protocol")
        .and_then(|p| p.get("type").and_then(Value::as_str))
        .or_else(|| node.get("type").and_then(Value::as_str))
        .or_else(|| node.get("protocol").and_then(Value::as_str))
        .unwrap_or("unknown")
}

pub(crate) fn convert_clash_to_zero(clash: &Value) -> AppResult<(Value, Vec<RemoteRuleSetRef>)> {
    compose_clash(clash, &[])
}

fn compose_clash(
    clash: &Value,
    providers: &[(String, Vec<ConvertedClashProxy>)],
) -> AppResult<(Value, Vec<RemoteRuleSetRef>)> {
    let root = clash.as_object().ok_or_else(|| {
        AppError::invalid_argument("subscription Clash YAML root must be an object")
    })?;

    let proxies = root.get("proxies").and_then(Value::as_array);
    if proxies.is_none() && providers.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription Clash YAML must contain proxies",
        ));
    }

    let mut nodes = Vec::new();
    let mut seen = BTreeSet::from(["direct".to_owned(), "block".to_owned()]);
    let mut inline_tags = Vec::new();
    for proxy in proxies.into_iter().flatten() {
        if let Some(outbound) = convert_clash_proxy(proxy) {
            let tag = outbound["tag"].as_str().unwrap().to_owned();
            if seen.insert(tag.clone()) {
                inline_tags.push(tag.clone());
                let dialer_proxy = proxy
                    .as_object()
                    .and_then(|fields| string_field(fields, "dialer-proxy"));
                nodes.push(ConvertedClashProxy {
                    tag,
                    outbound,
                    dialer_proxy,
                });
            }
        }
    }
    let mut provider_tags = std::collections::BTreeMap::new();
    let mut union = BTreeSet::new();
    let mut all_provider_tags = Vec::new();
    for (name, provider_nodes) in providers {
        let mut tags = Vec::new();
        for proxy in provider_nodes {
            if proxy.tag.eq_ignore_ascii_case("direct") || proxy.tag.eq_ignore_ascii_case("block") {
                continue;
            }
            tags.push(proxy.tag.clone());
            if union.insert(proxy.tag.clone()) {
                all_provider_tags.push(proxy.tag.clone());
            }
            if seen.insert(proxy.tag.clone()) {
                nodes.push(ConvertedClashProxy {
                    tag: proxy.tag.clone(),
                    outbound: proxy.outbound.clone(),
                    dialer_proxy: proxy.dialer_proxy.clone(),
                });
            }
        }
        provider_tags.insert(name.clone(), tags);
    }

    let mut known_tags = seen;
    if let Some(groups) = root.get("proxy-groups").and_then(Value::as_array) {
        for group in groups {
            if let Some(name) = group.as_object().and_then(|o| string_field(o, "name")) {
                known_tags.insert(name);
            }
        }
    }

    let mut outbound_groups = Vec::new();
    let mut regex_steps =
        crate::services::proxy_config::subscription_options::MAX_CLASH_REGEX_STEPS_TOTAL;
    let mut expanded = 0;
    for group in root
        .get("proxy-groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(group) = providers::convert_clash_proxy_group(
            group,
            &known_tags,
            &provider_tags,
            &inline_tags,
            &all_provider_tags,
            &mut regex_steps,
            &mut expanded,
        )? {
            outbound_groups.push(group);
        }
    }
    let (outbounds, _) = apply_dialer_proxy_chains(
        nodes,
        &mut outbound_groups,
        &mut known_tags,
        &BTreeSet::new(),
    )?;
    let tags = outbounds
        .iter()
        .filter_map(|node| node["tag"].as_str())
        .map(str::to_owned)
        .collect();
    prune_empty_clash_groups(&mut outbound_groups, &tags, &mut known_tags);

    let mut rules = Vec::new();
    if let Some(source_rules) = root.get("rules") {
        let source_rules = source_rules
            .as_array()
            .ok_or_else(|| AppError::invalid_argument("subscription rules must be an array"))?;
        for (index, rule) in source_rules.iter().enumerate() {
            let parts = rule
                .as_str()
                .map(|raw| raw.split(',').map(str::trim).collect::<Vec<_>>())
                .unwrap_or_default();
            let is_final = parts
                .first()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("MATCH"));
            if is_final
                && parts.len() == 2
                && index + 1 == source_rules.len()
                && clash_match_outbound(rule, &known_tags).is_some()
            {
                continue;
            }
            if !is_final && parts.len() == 3 {
                if let Some(converted) = convert_clash_rule(rule, &known_tags) {
                    rules.push(converted);
                    continue;
                }
            }
            return Err(AppError::invalid_argument(format!(
                "订阅第 {} 条规则无法完整转换：不支持的规则类型、参数或目标；已拒绝导入以保留原路由策略",
                index + 1
            )));
        }
    }

    let referenced_rule_sets = rules
        .iter()
        .filter_map(|rule| {
            rule.get("condition")
                .and_then(|c| c.get("type"))
                .and_then(Value::as_str)
                .filter(|kind| *kind == "rule_set")
                .and_then(|_| rule.get("condition"))
                .and_then(|c| c.get("tag"))
                .and_then(Value::as_str)
        })
        .map(ToString::to_string)
        .collect::<BTreeSet<_>>();
    let rule_providers = convert_clash_rule_providers(root, &referenced_rule_sets);
    let available_rule_sets = rule_providers
        .iter()
        .map(|provider| provider.tag.clone())
        .collect::<BTreeSet<_>>();
    let missing = referenced_rule_sets
        .difference(&available_rule_sets)
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(AppError::invalid_argument(format!(
            "subscription rule provider definitions are missing or unsupported: {}",
            missing.join(", ")
        )));
    }

    let final_outbound = root
        .get("rules")
        .and_then(Value::as_array)
        .and_then(|rules| {
            rules
                .iter()
                .rev()
                .find_map(|rule| clash_match_outbound(rule, &known_tags))
        })
        .unwrap_or_else(|| {
            outbound_groups
                .first()
                .and_then(|group| group.get("tag").and_then(Value::as_str))
                .unwrap_or("direct")
                .to_string()
        });

    Ok((
        json!({
            "outbounds": outbounds,
            "outbound_groups": outbound_groups,
            "route": {
                "rule_sets": [],
                "rules": rules,
                "final": { "type": "route", "outbound": final_outbound }
            }
        }),
        rule_providers,
    ))
}

fn convert_clash_rule_providers(
    root: &Map<String, Value>,
    referenced: &BTreeSet<String>,
) -> Vec<RemoteRuleSetRef> {
    let Some(providers) = root.get("rule-providers").and_then(Value::as_object) else {
        return Vec::new();
    };

    let mut converted = Vec::with_capacity(referenced.len());
    for tag in referenced {
        let Some(provider) = providers.get(tag).and_then(Value::as_object) else {
            continue;
        };
        let provider_type = string_field(provider, "type")
            .unwrap_or_else(|| "http".to_string())
            .to_ascii_lowercase();
        if provider_type != "http" {
            continue;
        }
        let behavior = string_field(provider, "behavior")
            .unwrap_or_else(|| "classical".to_string())
            .to_ascii_lowercase();
        if behavior != "classical" {
            continue;
        }
        let Some(url) = string_field(provider, "url") else {
            continue;
        };
        let update_interval_secs = provider
            .get("interval")
            .and_then(value_as_u64)
            .filter(|seconds| *seconds > 0);
        converted.push(RemoteRuleSetRef {
            tag: tag.to_string(),
            url: normalize_clash_rule_provider_url(&url),
            format: "clash-classical-yaml".to_string(),
            update_interval_secs,
        });
    }
    converted
}

fn normalize_clash_rule_provider_url(url: &str) -> String {
    const DLER_RAW_PREFIX: &str = "https://raw.dler.io/";
    url.strip_prefix(DLER_RAW_PREFIX)
        .map(|path| format!("https://raw.githubusercontent.com/{path}"))
        .unwrap_or_else(|| url.to_string())
}

fn convert_clash_proxy(proxy: &Value) -> Option<Value> {
    let source = proxy.as_object()?;
    let tag = string_field(source, "name")?;
    let proxy_type = string_field(source, "type")?.to_ascii_lowercase();

    let protocol = match proxy_type.as_str() {
        "ss" | "shadowsocks" => build_shadowsocks(source)?,
        "ssr" => build_shadowsocksr(source)?,
        "vmess" => build_vmess(source)?,
        "vless" => build_vless(source)?,
        "trojan" => build_trojan(source)?,
        "socks5" | "socks" => build_socks(source)?,
        "http" | "https" => build_http(source)?,
        "hysteria2" | "hysteria" => build_hysteria2(source)?,
        "mieru" => build_mieru(source)?,
        _ => return None,
    };

    let mut outbound = Map::new();
    outbound.insert("tag".to_string(), Value::String(tag));
    outbound.insert("protocol".to_string(), Value::Object(protocol));
    Some(Value::Object(outbound))
}

fn build_mieru(source: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(source)?;
    if !(1..=u16::MAX as u64).contains(&port) {
        return None;
    }
    let authentication = string_field(source, "password")?;
    let mut output = Map::from_iter([
        ("type".to_owned(), json!("mieru")),
        ("server".to_owned(), json!(server)),
        ("port".to_owned(), json!(port)),
        ("password".to_owned(), json!(authentication)),
    ]);
    if let Some(username) = string_field(source, "username") {
        output.insert("username".into(), json!(username));
    }
    if let Some(transport) = string_field(source, "transport") {
        let transport = transport.to_ascii_lowercase();
        if !matches!(transport.as_str(), "tcp" | "udp") {
            return None;
        }
        output.insert("transport".into(), json!(transport));
    }
    if let Some(mtu) = source
        .get("mtu")
        .and_then(value_as_u64)
        .filter(|mtu| (1280..=1500).contains(mtu))
    {
        output.insert("mtu".into(), json!(mtu));
    }
    Some(output)
}

fn server_port(source: &Map<String, Value>) -> Option<(String, u64)> {
    let server = string_field(source, "server")?;
    let port = source.get("port").and_then(value_as_u64)?;
    Some((server, port))
}

fn build_shadowsocks(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let cipher = string_field(s, "cipher").unwrap_or_else(|| "chacha20-ietf-poly1305".to_string());
    let mut p = Map::new();
    p.insert("type".to_string(), json!("shadowsocks"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    p.insert("cipher".to_string(), json!(cipher));
    Some(p)
}

fn build_shadowsocksr(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let cipher = string_field(s, "cipher").unwrap_or_else(|| "aes-256-cfb".to_string());
    let mut p = Map::new();
    p.insert("type".to_string(), json!("shadowsocksr"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    p.insert("cipher".to_string(), json!(cipher));
    if let Some(obfs) = string_field(s, "obfs") {
        p.insert("obfs".to_string(), json!(obfs));
    }
    if let Some(protocol) = string_field(s, "protocol") {
        p.insert("protocol".to_string(), json!(protocol));
    }
    if let Some(param) =
        string_field(s, "protocol-param").or_else(|| string_field(s, "protocol_param"))
    {
        p.insert("protocol_param".to_string(), json!(param));
    }
    Some(p)
}

fn build_trojan(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("trojan"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(sni) = resolve_sni(s) {
        p.insert("sni".to_string(), json!(sni));
    }
    if let Some(insecure) = resolve_insecure(s) {
        p.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(fp) = resolve_client_fingerprint(s) {
        p.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(p)
}

fn build_vmess(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let id = string_field(s, "uuid").or_else(|| string_field(s, "id"))?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vmess"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    if let Some(cipher) = string_field(s, "cipher") {
        p.insert("cipher".to_string(), json!(cipher));
    } else if s.get("alterId").or_else(|| s.get("alterid")).is_some() {
        p.insert("cipher".to_string(), json!("auto"));
    }
    if let Some(tls) = build_tls(s) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    if let Some(ws) = build_ws(s) {
        p.insert("ws".to_string(), Value::Object(ws));
    }
    if let Some(grpc) = build_grpc(s) {
        p.insert("grpc".to_string(), Value::Object(grpc));
    }
    Some(p)
}

fn build_vless(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let id = string_field(s, "uuid").or_else(|| string_field(s, "id"))?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("vless"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("id".to_string(), json!(id));
    if let Some(reality) = build_reality(s) {
        p.insert("reality".to_string(), Value::Object(reality));
    }
    if let Some(tls) = build_tls(s) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    if let Some(ws) = build_ws(s) {
        p.insert("ws".to_string(), Value::Object(ws));
    }
    Some(p)
}

fn build_socks(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("socks5"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    if let Some(username) = string_field(s, "username") {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = string_field(s, "password") {
        p.insert("password".to_string(), json!(password));
    }
    Some(p)
}

fn build_http(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let mut p = Map::new();
    p.insert("type".to_string(), json!("http"));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    if let Some(username) = string_field(s, "username") {
        p.insert("username".to_string(), json!(username));
    }
    if let Some(password) = string_field(s, "password") {
        p.insert("password".to_string(), json!(password));
    }
    if s.get("tls").and_then(Value::as_bool) == Some(true) {
        p.insert("tls".to_string(), json!(true));
    }
    Some(p)
}

fn build_hysteria2(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    let password = string_field(s, "password")?;
    let raw_type = string_field(s, "type").unwrap_or_default();
    let type_tag = if raw_type == "hysteria" {
        "hysteria"
    } else {
        "hysteria2"
    };
    let mut p = Map::new();
    p.insert("type".to_string(), json!(type_tag));
    p.insert("server".to_string(), json!(server));
    p.insert("port".to_string(), json!(port));
    p.insert("password".to_string(), json!(password));
    if let Some(insecure) = resolve_insecure(s) {
        p.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(fp) = resolve_client_fingerprint(s) {
        p.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(p)
}

fn build_tls(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let server_name = resolve_sni(s);
    let insecure = resolve_insecure(s);
    let alpn = s.get("alpn").and_then(Value::as_array).cloned();
    let disable_sni = s
        .get("disable-sni")
        .or_else(|| s.get("disable_sni"))
        .and_then(Value::as_bool);
    if server_name.is_none() && insecure.is_none() && alpn.is_none() && disable_sni.is_none() {
        return None;
    }
    let mut tls = Map::new();
    if let Some(server_name) = server_name {
        tls.insert("server_name".to_string(), json!(server_name));
    }
    if let Some(insecure) = insecure {
        tls.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(disable_sni) = disable_sni {
        tls.insert("disable_sni".to_string(), json!(disable_sni));
    }
    if let Some(alpn) = alpn {
        tls.insert("alpn".to_string(), Value::Array(alpn));
    }
    Some(tls)
}

fn build_ws(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let ws = s
        .get("ws-opts")
        .or_else(|| s.get("ws_opts"))
        .and_then(Value::as_object)?;
    let mut w = Map::new();
    if let Some(path) = string_field(ws, "path") {
        w.insert("path".to_string(), json!(path));
    }
    if let Some(headers) = ws.get("headers").and_then(Value::as_object).cloned() {
        w.insert("headers".to_string(), Value::Object(headers));
    }
    if w.is_empty() {
        return None;
    }
    Some(w)
}

fn build_grpc(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let grpc = s
        .get("grpc-opts")
        .or_else(|| s.get("grpc_opts"))
        .and_then(Value::as_object)?;
    let service = string_field(grpc, "grpc-service-name")
        .or_else(|| string_field(grpc, "grpc_service_name"))
        .or_else(|| string_field(grpc, "service-name"))
        .or_else(|| string_field(grpc, "serviceName"));
    let mut g = Map::new();
    if let Some(service) = service {
        g.insert("service_name".to_string(), json!(service));
    }
    if g.is_empty() {
        return None;
    }
    Some(g)
}

fn build_reality(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let r = s
        .get("reality-opts")
        .or_else(|| s.get("reality_opts"))
        .and_then(Value::as_object)?;
    let public_key = string_field(r, "public-key").or_else(|| string_field(r, "public_key"))?;
    let mut reality = Map::new();
    reality.insert("public_key".to_string(), json!(public_key));
    if let Some(short_id) = string_field(r, "short-id").or_else(|| string_field(r, "short_id")) {
        reality.insert("short_id".to_string(), json!(short_id));
    }
    let server_name = string_field(r, "server-name")
        .or_else(|| string_field(r, "server_name"))
        .or_else(|| resolve_sni(s));
    if let Some(server_name) = server_name {
        reality.insert("server_name".to_string(), json!(server_name));
    }
    Some(reality)
}

fn resolve_sni(s: &Map<String, Value>) -> Option<String> {
    string_field(s, "sni")
        .or_else(|| string_field(s, "servername"))
        .or_else(|| string_field(s, "server-name"))
}

fn resolve_insecure(s: &Map<String, Value>) -> Option<bool> {
    s.get("skip-cert-verify")
        .or_else(|| s.get("skip_cert_verify"))
        .or_else(|| s.get("insecure"))
        .and_then(Value::as_bool)
}

fn resolve_client_fingerprint(s: &Map<String, Value>) -> Option<String> {
    string_field(s, "client-fingerprint")
        .or_else(|| string_field(s, "client_fingerprint"))
        .or_else(|| string_field(s, "fingerprint"))
}

fn convert_clash_proxy_group(group: &Value, known_tags: &BTreeSet<String>) -> Option<Value> {
    let source = group.as_object()?;
    let tag = string_field(source, "name")?;
    let group_type = string_field(source, "type")
        .unwrap_or_else(|| "select".to_string())
        .to_ascii_lowercase();

    let members: Vec<Value> = source
        .get("proxies")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|t| normalize_outbound_ref(t, known_tags))
        .map(Value::String)
        .collect();
    if members.is_empty() {
        return None;
    }

    let mapped_type = match group_type.as_str() {
        "url-test" => "url_test",
        "fallback" => "fallback",
        "load-balance" => "load_balance",
        "relay" => "relay",
        _ => "selector",
    };

    let members_key = if mapped_type == "relay" {
        "proxies"
    } else {
        "outbounds"
    };

    let mut converted = Map::new();
    converted.insert("tag".to_string(), Value::String(tag));
    converted.insert("type".to_string(), Value::String(mapped_type.to_string()));
    converted.insert(members_key.to_string(), Value::Array(members));

    match mapped_type {
        "url_test" => {
            if let Some(url) = source.get("url") {
                converted.insert("url".to_string(), url.clone());
            }
            if let Some(interval) = source.get("interval") {
                converted.insert("interval_seconds".to_string(), interval.clone());
            }
            if let Some(tolerance) = source.get("tolerance").and_then(value_as_u64) {
                converted.insert("tolerance_ms".to_string(), Value::from(tolerance));
            }
        }
        "load_balance" => {
            if let Some(strategy) = string_field(source, "strategy") {
                converted.insert("strategy".to_string(), Value::String(strategy));
            }
        }
        _ => {}
    }

    Some(Value::Object(converted))
}

fn convert_clash_rule(rule: &Value, known_tags: &BTreeSet<String>) -> Option<Value> {
    let raw = rule.as_str()?.trim();
    let parts = raw.split(',').map(str::trim).collect::<Vec<_>>();
    if parts.len() < 2 {
        return None;
    }

    let rule_type = parts[0].to_ascii_uppercase();
    if rule_type == "MATCH" {
        return None;
    }

    let outbound = normalize_outbound_ref(parts.last()?, known_tags)?;
    let value = parts.get(1)?.to_string();
    let condition = match rule_type.as_str() {
        "DOMAIN" => json!({ "type": "domain_regex", "values": [exact_domain_regex(&value)] }),
        "DOMAIN-SUFFIX" => json!({ "type": "domain", "values": [value] }),
        "DOMAIN-KEYWORD" => json!({ "type": "domain_keyword", "values": [value] }),
        "IP-CIDR" | "IP-CIDR6" => json!({ "type": "ip", "values": [value] }),
        "GEOIP" => json!({ "type": "geoip", "values": [value] }),
        "RULE-SET" => json!({ "type": "rule_set", "tag": value }),
        _ => return None,
    };

    Some(json!({
        "condition": condition,
        "action": { "type": "route", "outbound": outbound }
    }))
}

fn exact_domain_regex(domain: &str) -> String {
    let mut escaped = String::with_capacity(domain.len() + 8);
    escaped.push_str("(?i)^");
    for character in domain.chars() {
        if matches!(
            character,
            '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '\\'
        ) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped.push('$');
    escaped
}

fn clash_match_outbound(rule: &Value, known_tags: &BTreeSet<String>) -> Option<String> {
    let raw = rule.as_str()?.trim();
    let parts = raw.split(',').map(str::trim).collect::<Vec<_>>();
    if parts
        .first()
        .is_some_and(|part| part.eq_ignore_ascii_case("MATCH"))
    {
        return normalize_outbound_ref(parts.last()?, known_tags);
    }
    None
}

fn normalize_outbound_ref(tag: &str, known_tags: &BTreeSet<String>) -> Option<String> {
    let trimmed = tag.trim();
    if known_tags.contains(trimmed) {
        return Some(trimmed.to_string());
    }
    match trimmed.to_ascii_uppercase().as_str() {
        "DIRECT" | "PASS" => Some("direct".to_string()),
        "REJECT" => Some("block".to_string()),
        _ => None,
    }
}

fn apply_clash_urltest_tolerances(source_content: &str, converted: &mut Value) {
    let Some(source) = parse_clash_source(source_content) else {
        return;
    };
    let Some(source_groups) = source.get("proxy-groups").and_then(Value::as_array) else {
        return;
    };
    let Some(converted_groups) = converted
        .get_mut("outbound_groups")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for source_group in source_groups {
        let Some(group) = source_group.as_object() else {
            continue;
        };
        let is_url_test = group
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("url-test"));
        if !is_url_test {
            continue;
        }
        let Some(name) = group.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(tolerance_ms) = group.get("tolerance").and_then(value_as_u64) else {
            continue;
        };
        if let Some(converted_group) = converted_groups.iter_mut().find(|candidate| {
            candidate.get("tag").and_then(Value::as_str) == Some(name)
                && candidate
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("url_test"))
        }) {
            if let Some(object) = converted_group.as_object_mut() {
                object
                    .entry("tolerance_ms".to_string())
                    .or_insert_with(|| Value::from(tolerance_ms));
            }
        }
    }
}

fn parse_clash_source(content: &str) -> Option<Value> {
    if let Ok(value) = serde_yaml::from_str::<Value>(content) {
        if value.is_object() {
            return Some(value);
        }
    }
    let decoded = decode_base64(content).ok()?;
    let decoded = String::from_utf8(decoded).ok()?;
    serde_yaml::from_str::<Value>(&decoded)
        .ok()
        .filter(Value::is_object)
}

fn string_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn value_as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|raw| raw.trim().parse().ok()))
}

const BASE64_BUDGET_EXCEEDED_MESSAGE: &str = "base64 payload exceeds maximum allowed size (8 MiB)";

pub fn decode_base64(content: &str) -> AppResult<Vec<u8>> {
    use std::borrow::Cow;

    use base64::engine::{DecodePaddingMode, GeneralPurpose};

    const OPTIONAL_PADDING: general_purpose::GeneralPurposeConfig =
        general_purpose::PAD.with_decode_padding_mode(DecodePaddingMode::Indifferent);
    const STANDARD_OPTIONAL: GeneralPurpose =
        GeneralPurpose::new(&base64::alphabet::STANDARD, OPTIONAL_PADDING);
    const URL_SAFE_OPTIONAL: GeneralPurpose =
        GeneralPurpose::new(&base64::alphabet::URL_SAFE, OPTIONAL_PADDING);

    // Bytes in 0x21..=0x7f are never whitespace. Test eight at a time;
    // subtraction or the original high bits flag bytes outside that range.
    fn plain_prefix(bytes: &[u8]) -> usize {
        const HIGH_BITS: u64 = 0x8080_8080_8080_8080;
        const FIRST_PLAIN: u64 = 0x2121_2121_2121_2121;
        let mut chunks = bytes.chunks_exact(8);
        for (i, chunk) in chunks.by_ref().enumerate() {
            let word = u64::from_ne_bytes(chunk.try_into().unwrap());
            if (word | word.wrapping_sub(FIRST_PLAIN)) & HIGH_BITS != 0 {
                return i * 8 + tail_prefix(chunk);
            }
        }
        bytes.len() - chunks.remainder().len() + tail_prefix(chunks.remainder())
    }

    fn tail_prefix(bytes: &[u8]) -> usize {
        bytes
            .iter()
            .position(|&b| !(b'!'..=0x7f).contains(&b))
            .unwrap_or(bytes.len())
    }

    fn decode_into(
        input: &str,
        output: &mut [u8],
        standard: &GeneralPurpose,
        url_safe: &GeneralPurpose,
    ) -> Result<usize, base64::DecodeSliceError> {
        match standard.decode_slice(input, output) {
            Err(base64::DecodeSliceError::DecodeError(_)) => url_safe.decode_slice(input, output),
            result => result,
        }
    }

    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::invalid_argument(
            "subscription response must not be empty",
        ));
    }

    let prefix = plain_prefix(content.as_bytes());
    let mut compact = Cow::Borrowed(content);
    if prefix < content.len() {
        let mut normalized = String::with_capacity(content.len());
        normalized.push_str(&content[..prefix]);
        let mut rest = &content[prefix..];
        while let Some(c) = rest.chars().next() {
            let next = c.len_utf8();
            let end = next + plain_prefix(&rest.as_bytes()[next..]);
            let start = if c.is_whitespace() { next } else { 0 };
            normalized.push_str(&rest[start..end]);
            rest = &rest[end..];
        }
        compact = Cow::Owned(normalized);
    }

    // The estimate rounds up to whole quads. Only the checked decoder knows
    // whether a padded final quad fits the remaining output budget.
    let capacity = base64::decoded_len_estimate(compact.len())
        .min(znet_client_capabilities::network::MAX_BODY_BYTES);
    let mut output = vec![0; capacity];
    let remainder = compact.len() % 4;
    if remainder != 0 {
        // A successful decode with optional padding is unchanged by appending
        // the missing '=' bytes. On failure, replay the original strict decode
        // with those bytes to preserve the exact error and its offset.
        // A one-symbol final quad is never valid, even with optional padding.
        if remainder != 1 {
            match decode_into(
                &compact,
                &mut output,
                &STANDARD_OPTIONAL,
                &URL_SAFE_OPTIONAL,
            ) {
                Ok(len) => {
                    output.truncate(len);
                    return Ok(output);
                }
                Err(base64::DecodeSliceError::OutputSliceTooSmall) => {
                    return Err(AppError::invalid_argument(BASE64_BUDGET_EXCEEDED_MESSAGE));
                }
                Err(base64::DecodeSliceError::DecodeError(_)) => {}
            }
        }
        compact.to_mut().push_str(&"==="[..4 - remainder]);
    }
    let len = decode_into(
        &compact,
        &mut output,
        &general_purpose::STANDARD,
        &general_purpose::URL_SAFE,
    )
    .map_err(|error| match error {
        base64::DecodeSliceError::OutputSliceTooSmall => {
            AppError::invalid_argument(BASE64_BUDGET_EXCEEDED_MESSAGE)
        }
        base64::DecodeSliceError::DecodeError(error) => AppError::invalid_argument(format!(
            "subscription response must be base64 encoded: {error}"
        )),
    })?;
    output.truncate(len);
    Ok(output)
}

#[cfg(test)]
mod base64_tests {
    use super::*;

    #[test]
    fn decoded_budget_counts_bytes_not_padded_quads() {
        let mut bytes = vec![0xff; znet_client_capabilities::network::MAX_BODY_BYTES];
        for engine in [general_purpose::STANDARD, general_purpose::URL_SAFE_NO_PAD] {
            assert_eq!(decode_base64(&engine.encode(&bytes)).unwrap(), bytes);
            bytes.push(0xff);
            let error = decode_base64(&engine.encode(&bytes)).unwrap_err();
            assert_eq!(error.message, BASE64_BUDGET_EXCEEDED_MESSAGE);
            bytes.pop();
        }
    }

    #[test]
    fn decode_base64_preserves_alphabet_padding_and_unicode_errors() {
        // Reference the original padding and decoder order as the error oracle.
        fn expected(content: &str) -> Result<Vec<u8>, String> {
            let mut padded = content.split_whitespace().collect::<String>();
            if padded.is_empty() {
                return Err("subscription response must not be empty".into());
            }
            padded.extend(std::iter::repeat_n('=', (4 - padded.len() % 4) % 4));
            general_purpose::STANDARD
                .decode(&padded)
                .or_else(|_| general_purpose::URL_SAFE.decode(&padded))
                .map_err(|error| format!("subscription response must be base64 encoded: {error}"))
        }

        fn check(content: &str) {
            let actual = decode_base64(content).map_err(|error| {
                assert_eq!(error.code, "invalid_argument");
                assert!(error.details.is_none());
                error.message
            });
            assert_eq!(actual, expected(content), "input: {content:?}");
        }

        // Local suffix enumeration covers valid and invalid tail bits, partial
        // padding, mixed alphabets, Unicode whitespace and non-whitespace.
        let symbols = [
            "A", "D", "/", "_", "=", "\r\n", "\u{000b}", "\u{2003}", "\u{200b}",
        ];
        for len in 0..=4 {
            for mut n in 0..symbols.len().pow(len) {
                let mut suffix = String::new();
                for _ in 0..len {
                    suffix.push_str(symbols[n % symbols.len()]);
                    n /= symbols.len();
                }
                check(&suffix);
                check(&format!("QUJDQUJD\u{202f}QUJDQUJDQUJDQUJDQUJDQUJD{suffix}"));
            }
        }
        for content in [
            "Y Q=",
            "-\u{85}w",
            "+\u{3000}w==",
            "A?AAAAAAAA?",
            "AAAA=AAAAA",
        ] {
            check(content);
        }
    }
}
