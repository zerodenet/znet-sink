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
use crate::models::proxy_config::{
    ClassicalKind, DeclarationBehavior as ClashRuleProviderBehavior, DeclarationDiagnostic,
    DeclarationFormat, DeclarationStage, GroupDiagnostic, MainFailure, ParsedFormat, ParsedSource,
    RuleOptionKind, SubscriptionDiagnostic,
};
use crate::models::proxy_config::{ProxyConfigCapabilities, SubscriptionFormat};

mod inventory;
pub(crate) use inventory::{
    parse_negotiated_inventory, parse_remote_inventory, parse_remote_inventory_diagnosed,
    remote_provider_requests,
};

fn branch(parsed_format: ParsedFormat, base64_wrapped: bool) -> ParsedSource {
    ParsedSource {
        parsed_format,
        base64_wrapped,
    }
}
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
        // A partial inventory must never replace a previously usable snapshot.
        let missing = || ClashImport::Provider.error("provider_missing");
        let expected: BTreeSet<_> = self.providers.iter().map(|p| p.name.as_str()).collect();
        let received: BTreeSet<_> = bodies.iter().map(|(name, _)| name.as_str()).collect();
        if bodies.len() != expected.len() || received != expected {
            return Err(missing());
        }
        let groups = self.clash["proxy-groups"].as_array();
        for group in groups.into_iter().flatten() {
            if let Some(dependencies) = group.get("use") {
                for dependency in dependencies.as_array().ok_or_else(missing)? {
                    if !expected.contains(dependency.as_str().ok_or_else(missing)?.trim()) {
                        return Err(missing());
                    }
                }
            }
        }
        let declared_groups = groups.map_or(0, Vec::len);
        let mut resolved = Vec::new();
        let mut budget =
            crate::services::proxy_config::subscription_options::MAX_CLASH_REGEX_STEPS_TOTAL;
        for (name, body) in bodies {
            let (offset, provider) = self
                .providers
                .iter()
                .enumerate()
                .find(|(_, p)| p.name == name)
                .ok_or_else(missing)?;
            let nodes = providers::parse_clash_proxy_provider_payload(&body, offset + 1)?;
            if nodes.is_empty() {
                return Err(ClashImport::Provider.error("no_usable_nodes"));
            }
            let before = nodes.len();
            let filtered =
                providers::apply_proxy_provider_filters_and_prefix(provider, nodes, &mut budget)
                    .map_err(|_| ClashImport::Provider.error("group_filter"))?;
            crate::services::file_logger::emit(
                "info",
                "subscription",
                "subscription.clash.provider_filtered",
                Some(json!({"parsed": before, "filtered": before - filtered.len()})),
            );
            resolved.push((name, filtered));
        }
        let mut clash = self.clash;
        if !preserve_rules {
            clash.as_object_mut().unwrap().remove("rules");
        }
        let (content, remote_rule_sets) = compose_clash(&clash, &resolved, ClashImport::Provider)?;
        let retained = content["outbound_groups"].as_array().map_or(0, Vec::len);
        crate::services::file_logger::emit(
            "info",
            "subscription",
            "subscription.clash.provider_resolved",
            Some(json!({
                "providers": resolved.len(), "groups": declared_groups, "retained": retained,
                "rules": content["route"]["rules"].as_array().map_or(0, Vec::len),
            })),
        );
        // compose_clash already reports explicit rule targets. Guard implicit final too.
        if retained < declared_groups {
            let explicit_final = clash["rules"]
                .as_array()
                .and_then(|rules| rules.last())
                .and_then(Value::as_str)
                .and_then(|rule| rule.split_once(','))
                .is_some_and(|(kind, _)| kind.trim().eq_ignore_ascii_case("MATCH"));
            let first = clash["proxy-groups"][0]["name"].as_str().map(str::trim);
            if !explicit_final && first != content["outbound_groups"][0]["tag"].as_str() {
                return Err(group_failure(
                    ClashImport::Provider.error("group_pruned"),
                    GroupDiagnostic::Count {
                        declared_groups,
                        converted_groups: retained,
                    },
                ));
            }
        }
        let node_count = count_proxy_nodes(&content);
        if node_count == 0 {
            return Err(ClashImport::Provider.error("no_usable_nodes"));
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
    let Some((mut value, _)) = clash_source(content, format, ClashScan::Providers)? else {
        return Ok(None);
    };
    let providers = providers::extract_clash_proxy_providers(value.as_object_mut().unwrap())?;
    Ok(Some(ProviderSource {
        clash: value,
        providers,
    }))
}

enum ClashScan<'a> {
    Inventory,
    Providers,
    Discover(&'a mut Option<(Value, bool)>),
}

fn clash_source(
    content: &str,
    format: SubscriptionFormat,
    mut scan: ClashScan<'_>,
) -> AppResult<Option<(Value, bool)>> {
    if !matches!(
        format,
        SubscriptionFormat::Auto | SubscriptionFormat::ClashYaml
    ) {
        return Ok(None);
    }
    let content = normalized_text(content);
    let mut yaml = |text: &str, wrapped: bool| {
        let text = normalized_text(text);
        if text.starts_with('<') {
            return None;
        }
        let value = serde_yaml::from_str::<Value>(text).ok()?;
        if value.get("proxy-providers").is_some() {
            return (!is_response_envelope(&value)).then_some(value);
        }
        if value.get("proxies").is_none() || is_response_envelope(&value) {
            return None;
        }
        match &mut scan {
            ClashScan::Inventory => return Some(value),
            ClashScan::Providers => {}
            // Retain only an untouched inline inventory. Fall through so the
            // original provider scan still checks Base64 and its byte budget.
            ClashScan::Discover(slot) => {
                slot.get_or_insert((value, wrapped));
            }
        }
        None
    };
    let value = if let Some(value) = yaml(content, false) {
        (value, false)
    } else {
        let decoded = match decode_base64(content) {
            Ok(decoded) => decoded,
            Err(error) if is_base64_budget_exceeded_error(&error) => return Err(error),
            Err(_) => return Ok(None),
        };
        let Some(value) = std::str::from_utf8(&decoded)
            .ok()
            .and_then(|s| yaml(s, true))
        else {
            return Ok(None);
        };
        (value, true)
    };
    Ok(Some(value))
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
    parse_content(content, format, true, &mut None).map_err(|failure| match failure {
        ParseFailure::Clash(error) | ParseFailure::Other(error) => error,
    })
}

// Only the Clash path constructs fixed diagnostics at the failure site.
// Never infer that a local error is safe from its prefix.
enum ParseFailure {
    Clash(AppError),
    Other(AppError),
}

impl From<AppError> for ParseFailure {
    fn from(error: AppError) -> Self {
        Self::Other(error)
    }
}

fn parse_content(
    content: &str,
    format: SubscriptionFormat,
    preserve_rules: bool,
    source: &mut Option<ParsedSource>,
) -> Result<ParsedSubscriptionConfig, ParseFailure> {
    let trimmed = normalized_text(content);
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument("subscription response must not be empty").into());
    }

    let mut parsed = match format {
        SubscriptionFormat::Auto => parse_auto(trimmed, preserve_rules, source)?,
        SubscriptionFormat::ZeroBase64Json => {
            let parsed = parse_base64_json(trimmed)?;
            *source = Some(branch(ParsedFormat::ZeroBase64Json, true));
            parsed
        }
        SubscriptionFormat::Uri => parse_uri_list(trimmed, source)?,
        SubscriptionFormat::ClashYaml => {
            parse_clash_yaml(trimmed, preserve_rules, true, source, false)
                .map_err(ParseFailure::Clash)?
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
    parse_remote_content_with_options(content, format, true)
}

pub(crate) fn parse_remote_content_with_options(
    content: &str,
    format: SubscriptionFormat,
    preserve_rules: bool,
) -> AppResult<ParsedSubscriptionConfig> {
    parse_remote_diagnosed(content, format, preserve_rules, &mut None)
}

fn parse_remote_diagnosed(
    content: &str,
    format: SubscriptionFormat,
    preserve_rules: bool,
    source: &mut Option<ParsedSource>,
) -> AppResult<ParsedSubscriptionConfig> {
    let parsed = parse_content(content, format, preserve_rules, source).map_err(|failure| {
        let error = match failure {
            ParseFailure::Clash(error) => return error,
            ParseFailure::Other(error) => error,
        };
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
    })?;
    if parsed.format == SubscriptionFormat::ClashYaml && parsed.node_count == 0 {
        return Err(clash_error("no_usable_nodes"));
    }
    Ok(parsed)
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

fn parse_auto(
    content: &str,
    preserve_rules: bool,
    source: &mut Option<ParsedSource>,
) -> Result<ParsedSubscriptionConfig, ParseFailure> {
    // Only one transport wrapper. Never reinterpret arbitrary decoded JSON as Zero.
    let bytes = match decode_base64(content) {
        Ok(bytes) => Some(bytes),
        Err(e) if is_base64_budget_exceeded_error(&e) => return Err(e.into()),
        Err(_) => None,
    };
    let decoded = bytes.as_deref().and_then(|b| std::str::from_utf8(b).ok());
    let text = decoded.map(normalized_text).unwrap_or(content);
    if text.starts_with('<') {
        return Err(AppError::invalid_argument(HTML).into());
    }
    if text.starts_with(['{', '[']) {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            if is_response_envelope(&value) {
                return Err(AppError::invalid_argument(JSON_RESPONSE).into());
            }
            if singbox::looks_like_singbox_config(&value) {
                *source = Some(branch(ParsedFormat::SingBox, decoded.is_some()));
                return Ok(converted_auto(
                    singbox::convert_subscription(&value),
                    SING_BOX,
                )?);
            }
            if value.get("proxies").is_none() {
                if !looks_like_zero_config(&value) {
                    return Err(AppError::invalid_argument(JSON_RESPONSE).into());
                }
                if decoded.is_none() {
                    return Err(AppError::invalid_argument(RAW_ZERO).into());
                }
                let parsed = zero_subscription(value)?;
                *source = Some(branch(ParsedFormat::ZeroBase64Json, true));
                return Ok(parsed);
            }
        }
    }
    if surge::has_section_first(text) && surge::looks_like_surge_config(text) {
        *source = Some(branch(ParsedFormat::Surge, decoded.is_some()));
        return Ok(converted_auto(surge::convert_subscription(text), SURGE)?);
    }
    if uri_list::looks_like_uri_list_text(text)
        || (decoded.is_some()
            && uri_list::looks_like_uri_line(text.lines().next().unwrap_or_default()))
    {
        *source = Some(branch(ParsedFormat::Uri, decoded.is_some()));
        return Ok(uri_subscription(uri_list::parse_raw_uri_list(text)?));
    }
    // The existing URI decoder also accepts redundant trailing padding.
    if decoded.is_none() && content.ends_with('=') {
        if let Some(uri_text) = uri_list::decode_base64_uri_list_text(content)? {
            *source = Some(branch(ParsedFormat::Uri, true));
            return Ok(uri_subscription(uri_list::parse_raw_uri_list(&uri_text)?));
        }
    }
    parse_clash_yaml(text, preserve_rules, false, source, decoded.is_some())
        .map_err(ParseFailure::Clash)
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

fn parse_uri_list(
    content: &str,
    source: &mut Option<ParsedSource>,
) -> AppResult<ParsedSubscriptionConfig> {
    let plain = uri_list::looks_like_uri_list_text(content);
    let parsed = if plain {
        uri_list::parse_raw_uri_list(content)
    } else {
        uri_list::parse_base64_uri_list(content)
    }?;
    *source = Some(branch(ParsedFormat::Uri, !plain));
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

// Only match complete, host-owned constants. Never parse a diagnostic from
// an exception, a provider name or a formatted rule position.
pub(crate) fn parse_failure(mut error: AppError, fallback: MainFailure) -> AppError {
    if error.details.is_none() {
        let kind = match error.message.as_str() {
            HTML => MainFailure::Html,
            JSON_RESPONSE => MainFailure::JsonResponse,
            RAW_ZERO => MainFailure::PlainZero,
            CLASH => MainFailure::Clash,
            SING_BOX => MainFailure::SingBox,
            SURGE => MainFailure::Surge,
            UNKNOWN => MainFailure::UnknownFormat,
            BASE64_BUDGET_EXCEEDED_MESSAGE => MainFailure::TooLarge,
            "subscription response must not be empty" => MainFailure::EmptyBody,
            "节点 URI 列表无效，请检查格式和协议" => MainFailure::Uri,
            "Base64 Zero JSON 配置无效" => MainFailure::Base64,
            _ => fallback,
        };
        error.details = Some(json!(SubscriptionDiagnostic::Main {
            kind,
            index: None,
            connect_stage: None,
            group: None,
            node_issues: None,
            declaration: None
        }));
    }
    error
}

fn clash_error(reason: &'static str) -> AppError {
    ClashImport::Remote {
        preserve_rules: true,
    }
    .error(reason)
}

fn parse_clash_yaml(
    content: &str,
    preserve_rules: bool,
    explicit: bool,
    source: &mut Option<ParsedSource>,
    mut wrapped: bool,
) -> AppResult<ParsedSubscriptionConfig> {
    let syntax = || clash_error("yaml_syntax");
    let clash = match serde_yaml::from_str::<Value>(content) {
        Ok(value) if value.get("proxies").is_some() => value,
        result => {
            let recognized = content
                .lines()
                .any(|line| line.trim_start().starts_with("proxies:"));
            if recognized || !explicit {
                return Err(if recognized {
                    if result.is_err() {
                        syntax()
                    } else {
                        AppError::invalid_argument(CLASH)
                    }
                } else {
                    AppError::invalid_argument(UNKNOWN)
                });
            }
            // Only unrecognized explicit input may still be transport-wrapped.
            let bytes = decode_base64(content).map_err(|error| {
                if is_base64_budget_exceeded_error(&error) {
                    error
                } else {
                    syntax()
                }
            })?;
            let text = std::str::from_utf8(&bytes).map_err(|_| syntax())?;
            wrapped = true;
            serde_yaml::from_str(normalized_text(text)).map_err(|_| syntax())?
        }
    };
    if is_response_envelope(&clash) {
        return Err(AppError::invalid_argument(JSON_RESPONSE));
    }
    if clash.get("proxies").is_some() {
        *source = Some(branch(ParsedFormat::ClashYaml, wrapped));
    }
    let (value, rule_providers) =
        compose_clash(&clash, &[], ClashImport::Remote { preserve_rules })?;
    Ok(ParsedSubscriptionConfig {
        content: value,
        format: SubscriptionFormat::ClashYaml,
        remote_rule_sets: rule_providers,
        node_count: 0,
    })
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
    compose_clash(clash, &[], ClashImport::Local)
}

#[derive(Clone, Copy)]
enum ClashImport {
    Local,
    Provider,
    Remote { preserve_rules: bool },
}

fn group_failure(mut error: AppError, detail: GroupDiagnostic) -> AppError {
    error.details = Some(json!(SubscriptionDiagnostic::Main {
        kind: MainFailure::GroupPruned,
        index: None,
        declaration: None,
        connect_stage: None,
        group: detail.valid().then_some(detail),
        node_issues: None,
    }));
    error
}

impl ClashImport {
    fn stage(self) -> &'static str {
        match self {
            Self::Provider => "provider / ",
            _ => "",
        }
    }

    fn error(self, reason: &'static str) -> AppError {
        self.error_at(reason, None)
    }

    fn kind(reason: &'static str) -> MainFailure {
        match reason {
            "rule_arity_list" => MainFailure::RuleList,
            "rule_arity_non_string" => MainFailure::RuleNonString,
            "rule_arity_final_position" => MainFailure::RuleFinalPosition,
            "yaml_syntax" => MainFailure::YamlSyntax,
            "no_usable_nodes" => MainFailure::NoUsableNodes,
            "proxy_provider" => MainFailure::ProxyProvider,
            "provider_missing" => MainFailure::ProviderMissing,
            "group_filter" => MainFailure::GroupFilter,
            "group_pruned" => MainFailure::GroupPruned,
            "relay" => MainFailure::Relay,
            "rule_arity" => MainFailure::RuleArity,
            "rule_target_group_pruned" => MainFailure::RuleTargetGroupPruned,
            "rule_target_missing" => MainFailure::RuleTargetMissing,
            "rule_kind" => MainFailure::RuleKind,
            "rule_option" => MainFailure::RuleOption,
            "rule_provider_missing" => MainFailure::RuleProviderMissing,
            "rule_provider_type" => MainFailure::RuleProviderType,
            "rule_provider_behavior" => MainFailure::RuleProviderBehavior,
            "rule_provider_format" => MainFailure::RuleProviderFormat,
            "rule_provider_url" => MainFailure::RuleProviderUrl,
            _ => MainFailure::Parse,
        }
    }

    fn error_at(self, reason: &'static str, index: Option<usize>) -> AppError {
        self.diagnostic_at(reason, index, None)
    }

    fn diagnostic_at(
        self,
        reason: &'static str,
        index: Option<usize>,
        declaration: Option<DeclarationDiagnostic>,
    ) -> AppError {
        let kind = Self::kind(reason);
        let position = index
            .map(|n| {
                if kind == MainFailure::GroupFilter {
                    format!("，第 {n} 个分组")
                } else {
                    format!("，第 {n} 条规则")
                }
            })
            .unwrap_or_default();
        let mut error =
            AppError::invalid_argument(format!("{CLASH}（{}{reason}{position}）", self.stage()));
        error.details = Some(json!(SubscriptionDiagnostic::Main {
            kind,
            index,
            connect_stage: None,
            group: None,
            node_issues: None,
            declaration
        }));
        error
    }
}

fn compose_clash(
    clash: &Value,
    providers: &[(String, Vec<ConvertedClashProxy>)],
    import: ClashImport,
) -> AppResult<(Value, Vec<RemoteRuleSetRef>)> {
    compose_clash_inner(clash, providers, import, None)
}

fn compose_clash_inner(
    clash: &Value,
    providers: &[(String, Vec<ConvertedClashProxy>)],
    import: ClashImport,
    inventory_warning: Option<&mut Option<AppError>>,
) -> AppResult<(Value, Vec<RemoteRuleSetRef>)> {
    let root = clash
        .as_object()
        .ok_or_else(|| AppError::invalid_argument(CLASH))?;
    let proxies = root.get("proxies").and_then(Value::as_array);
    if proxies.is_none() && providers.is_empty() {
        return Err(if root.contains_key("proxy-providers") {
            import.error("no_usable_nodes")
        } else {
            super::proxy_config::main_failure(
                AppError::invalid_argument(CLASH),
                MainFailure::ProxyList,
            )
        });
    }

    let mut unsupported = 0usize;
    let mut unsupported_protocol = 0usize;
    let mut duplicate = 0usize;
    let mut nodes = Vec::new();
    let mut seen = BTreeSet::from(["direct".to_owned(), "block".to_owned()]);
    let mut inline_tags = Vec::new();
    for proxy in proxies.into_iter().flatten() {
        if let Some(outbound) = convert_clash_proxy_counted(proxy, &mut unsupported_protocol) {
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
            } else {
                duplicate += 1;
            }
        } else {
            unsupported += 1;
        }
    }
    let mut provider_tags = std::collections::BTreeMap::new();
    for (name, provider_nodes) in providers {
        let mut tags = Vec::new();
        for proxy in provider_nodes {
            if proxy.tag.eq_ignore_ascii_case("direct") || proxy.tag.eq_ignore_ascii_case("block") {
                duplicate += 1;
                continue;
            }
            tags.push(proxy.tag.clone());
            if seen.insert(proxy.tag.clone()) {
                nodes.push(ConvertedClashProxy {
                    tag: proxy.tag.clone(),
                    outbound: proxy.outbound.clone(),
                    dialer_proxy: proxy.dialer_proxy.clone(),
                });
            } else {
                duplicate += 1;
            }
        }
        provider_tags.insert(name.clone(), tags);
    }

    if unsupported + duplicate > 0 {
        crate::services::file_logger::emit(
            "warn",
            "subscription",
            "subscription.clash.nodes_skipped",
            Some(json!({"unsupported": unsupported, "duplicate": duplicate})),
        );
    }
    if nodes.is_empty() && !matches!(import, ClashImport::Local) {
        let mut error = import.error("no_usable_nodes");
        if unsupported + duplicate > 0 {
            error.details = Some(json!(SubscriptionDiagnostic::Main {
                kind: MainFailure::Nodes {
                    unsupported: unsupported_protocol,
                    invalid: unsupported - unsupported_protocol,
                    duplicate,
                },
                index: None,
                connect_stage: None,
                group: None,
                node_issues: None,
                declaration: None,
            }));
        }
        return Err(error);
    }
    let mut known_tags = seen;
    let mut declared_groups = BTreeSet::new();
    if let Some(groups) = root.get("proxy-groups").and_then(Value::as_array) {
        for group in groups {
            if let Some(name) = group.as_object().and_then(|o| string_field(o, "name")) {
                declared_groups.insert(name.clone());
                known_tags.insert(name);
            }
        }
    }

    let mut outbound_groups = Vec::new();
    let mut group_problem = None;
    let mut regex_steps =
        crate::services::proxy_config::subscription_options::MAX_CLASH_REGEX_STEPS_TOTAL;
    let mut expanded = 0;
    for (index, group) in root
        .get("proxy-groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        if let Some(group) = providers::convert_clash_proxy_group(
            group,
            providers::GroupTargets {
                known: &known_tags,
                group_index: index + 1,
                problem: &mut group_problem,
            },
            &provider_tags,
            &inline_tags,
            &mut regex_steps,
            &mut expanded,
        )
        .map_err(|_| import.error_at("group_filter", Some(index + 1)))?
        {
            outbound_groups.push(group);
        }
    }
    // A declared but empty group is not a dialer. Consult the same live
    // names the relay builder will see, not the forward-declaration set.
    if nodes.iter().any(|node| node.dialer_proxy.is_some()) {
        let live = nodes
            .iter()
            .map(|node| node.tag.clone())
            .chain(
                outbound_groups
                    .iter()
                    .filter_map(|g| string_field(g.as_object()?, "tag")),
            )
            .collect();
        if nodes
            .iter()
            .filter_map(|node| node.dialer_proxy.as_deref())
            .any(|name| clash_target(name, &live).blocks_routing())
        {
            return Err(import.error("relay"));
        }
    }
    let (outbounds, _) = apply_dialer_proxy_chains(
        nodes,
        &mut outbound_groups,
        &mut known_tags,
        &BTreeSet::new(),
    )
    .map_err(|_| import.error("relay"))?;
    let mut tags: BTreeSet<_> = outbounds
        .iter()
        .filter_map(|node| node["tag"].as_str())
        .map(str::to_owned)
        .collect();
    let route = match group_problem {
        Some(problem) => Err(group_failure(import.error("group_pruned"), problem)),
        None => {
            prune_empty_clash_groups(&mut outbound_groups, &tags, &mut known_tags);
            compose_clash_route(
                root,
                import,
                &known_tags,
                &declared_groups,
                &outbound_groups,
            )
        }
    };
    match route {
        Ok((route, sets)) => Ok((
            json!({"outbounds":outbounds,"outbound_groups":outbound_groups,"route":route}),
            sets,
        )),
        Err(error) => {
            // Only a blocked inventory may keep the graph without a route.
            // Strict imports still reject the entire candidate.
            let Some(warning) = inventory_warning else {
                return Err(error);
            };
            warning.get_or_insert(error);
            inventory::preview_groups(&mut outbound_groups, &mut tags);
            Ok((
                json!({"outbounds":outbounds,"outbound_groups":outbound_groups}),
                Vec::new(),
            ))
        }
    }
}

fn compose_clash_route(
    root: &Map<String, Value>,
    import: ClashImport,
    known_tags: &BTreeSet<String>,
    declared_groups: &BTreeSet<String>,
    outbound_groups: &[Value],
) -> AppResult<(Value, Vec<RemoteRuleSetRef>)> {
    let preserve_rules = !matches!(
        import,
        ClashImport::Remote {
            preserve_rules: false
        }
    );
    let mut rules = Vec::new();
    let mut final_target = None;
    let mut referenced_rule_sets: Vec<(String, usize)> = Vec::new();
    if let Some(source_rules) = root.get("rules") {
        let source_rules = source_rules
            .as_array()
            .ok_or_else(|| import.error("rule_arity_list"))?;
        for (index, rule) in source_rules.iter().enumerate() {
            let raw = rule.as_str().unwrap_or_default();
            let mut parts = raw.split(',').map(str::trim);
            let kind = parts.next().unwrap_or_default();
            let is_final = kind.eq_ignore_ascii_case("MATCH");
            let is_logic = matches!(kind.to_ascii_uppercase().as_str(), "AND" | "OR" | "NOT");
            if !preserve_rules && !is_final {
                continue;
            }
            let fail_with = |reason, option, path, condition| {
                let reason = if rule.is_string() {
                    reason
                } else {
                    "rule_arity_non_string"
                };
                let mut error = import.error_at(reason, Some(index + 1));
                error.details = Some(json!(SubscriptionDiagnostic::Rule {
                    kind: ClashImport::kind(reason),
                    index: index + 1,
                    category: if rule.is_string() {
                        ClassicalKind::classify(&kind.to_ascii_uppercase())
                    } else {
                        ClassicalKind::NonString
                    },
                    fields: if rule.is_string() {
                        raw.matches(',').count() + 1
                    } else {
                        0
                    },
                    option,
                    path,
                    condition,
                    node_issues: None,
                }));
                error
            };
            let fail = |reason| fail_with(reason, None, None, None);
            let target = |tag: &str| match clash_target(tag, known_tags) {
                ClashTarget::Outbound(name) => Ok(name.to_owned()),
                ClashTarget::Pass => Err(fail("rule_kind")),
                ClashTarget::Missing | ClashTarget::UnboundPass
                    if declared_groups.contains(tag) =>
                {
                    Err(fail("rule_target_group_pruned"))
                }
                ClashTarget::Missing | ClashTarget::UnboundPass => Err(fail("rule_target_missing")),
            };
            if is_logic {
                let rule = split_clash_logic_rule(raw).ok_or_else(|| fail("rule_arity"))?;
                let condition =
                    convert_clash_logic(rule.kind, rule.payload, 1, &[]).map_err(|failure| {
                        fail_with(
                            match failure.reason {
                                ClashLogicFailureKind::Arity => "rule_arity",
                                ClashLogicFailureKind::Option => "rule_option",
                                ClashLogicFailureKind::Kind => "rule_kind",
                            },
                            failure.option,
                            Some(failure.path),
                            Some(failure.condition),
                        )
                    })?;
                let mut visited = BTreeSet::new();
                collect_clash_logic_rule_sets(&condition, &mut visited);
                for tag in visited {
                    record_referenced_rule_set(&mut referenced_rule_sets, tag, index + 1);
                }
                rules.push(json!({
                    "condition": condition,
                    "action": { "type": "route", "outbound": target(rule.target)? }
                }));
                continue;
            }
            let value = parts.next().ok_or_else(|| fail("rule_arity"))?;
            if is_final {
                if parts.next().is_some() {
                    return Err(fail("rule_arity"));
                }
                if index + 1 != source_rules.len() {
                    return Err(fail("rule_arity_final_position"));
                }
                final_target = Some(target(value)?);
                continue;
            }
            let tag = parts.next().ok_or_else(|| fail("rule_arity"))?;
            let kind = kind.to_ascii_uppercase();
            let option = parts.next();
            let extra = parts.next();
            let no_resolve = match (kind.as_str(), option, extra) {
                (_, None, None) => false,
                ("IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET", Some("no-resolve"), None) => true,
                (_, _, Some(_)) => return Err(fail("rule_arity")),
                (_, Some(value), None) => {
                    let option = (kind == "RULE-SET").then(|| RuleOptionKind::classify(value));
                    return Err(fail_with("rule_option", option, None, None));
                }
            };
            let outbound = target(tag)?;
            let condition =
                clash_leaf(&kind, value, false, no_resolve).map_err(|_| fail("rule_kind"))?;
            if kind == "RULE-SET" {
                record_referenced_rule_set(&mut referenced_rule_sets, value.to_owned(), index + 1);
            }
            rules.push(json!({
                "condition": condition,
                "action": { "type": "route", "outbound": outbound }
            }));
        }
    }
    let rule_providers = convert_clash_rule_providers(root, &referenced_rule_sets, import)?;
    let final_outbound = final_target.unwrap_or_else(|| {
        outbound_groups
            .first()
            .and_then(|group| group.get("tag").and_then(Value::as_str))
            .unwrap_or("direct")
            .to_string()
    });

    Ok((
        json!({
            "rule_sets": [],
            "rules": rules,
            "final": { "type": "route", "outbound": final_outbound }
        }),
        rule_providers,
    ))
}

fn record_referenced_rule_set(referenced: &mut Vec<(String, usize)>, tag: String, index: usize) {
    if !referenced.iter().any(|(existing, _)| existing == &tag) {
        referenced.push((tag, index));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClashRuleProviderFormat {
    Auto,
    Yaml,
    Text,
    DomainSet,
    Mrs,
}

fn clash_rule_provider_declaration(
    provider: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, ()> {
    match provider.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => {
            let trimmed = value.trim();
            Ok((!trimmed.is_empty()).then(|| trimmed.to_ascii_lowercase()))
        }
        Some(_) => Err(()),
    }
}

fn clash_rule_provider_format_token(
    behavior: ClashRuleProviderBehavior,
    format: ClashRuleProviderFormat,
) -> &'static str {
    match (behavior, format) {
        (ClashRuleProviderBehavior::Classical, ClashRuleProviderFormat::Yaml) => {
            "clash-classical-yaml"
        }
        (ClashRuleProviderBehavior::Classical, ClashRuleProviderFormat::Text) => {
            "clash-classical-text"
        }
        (ClashRuleProviderBehavior::Classical, ClashRuleProviderFormat::Auto) => {
            "clash-classical-auto"
        }
        (ClashRuleProviderBehavior::Domain, ClashRuleProviderFormat::Yaml) => "clash-domain-yaml",
        (ClashRuleProviderBehavior::Domain, ClashRuleProviderFormat::Text) => "clash-domain-text",
        (ClashRuleProviderBehavior::Domain, ClashRuleProviderFormat::DomainSet) => {
            "clash-domain-domain-set"
        }
        (ClashRuleProviderBehavior::Domain, ClashRuleProviderFormat::Auto) => "clash-domain-auto",
        (ClashRuleProviderBehavior::IpCidr, ClashRuleProviderFormat::Yaml) => "clash-ipcidr-yaml",
        (ClashRuleProviderBehavior::IpCidr, ClashRuleProviderFormat::Text) => "clash-ipcidr-text",
        (ClashRuleProviderBehavior::IpCidr, ClashRuleProviderFormat::Auto) => "clash-ipcidr-auto",
        (ClashRuleProviderBehavior::Auto, ClashRuleProviderFormat::Yaml) => "clash-auto-yaml",
        (ClashRuleProviderBehavior::Auto, ClashRuleProviderFormat::Text) => "clash-auto-text",
        (ClashRuleProviderBehavior::Auto, ClashRuleProviderFormat::Auto) => "clash-auto-auto",
        (ClashRuleProviderBehavior::Domain, ClashRuleProviderFormat::Mrs) => "clash-domain-mrs",
        (ClashRuleProviderBehavior::IpCidr, ClashRuleProviderFormat::Mrs) => "clash-ipcidr-mrs",
        (_, ClashRuleProviderFormat::DomainSet | ClashRuleProviderFormat::Mrs) => {
            unreachable!("invalid provider behavior for this format")
        }
    }
}

fn convert_clash_rule_providers(
    root: &Map<String, Value>,
    referenced: &[(String, usize)],
    import: ClashImport,
) -> AppResult<Vec<RemoteRuleSetRef>> {
    let providers = root.get("rule-providers").and_then(Value::as_object);
    let mut converted = Vec::with_capacity(referenced.len());
    for (tag, index) in referenced {
        let index = *index;
        let fail = |reason| import.error_at(reason, Some(index));
        let Some(provider) = providers
            .and_then(|map| map.get(tag))
            .and_then(Value::as_object)
        else {
            return Err(fail("rule_provider_missing"));
        };
        let provider_type = string_field(provider, "type")
            .unwrap_or_else(|| "http".to_string())
            .to_ascii_lowercase();
        if provider_type != "http" {
            return Err(fail("rule_provider_type"));
        }
        let behavior = match clash_rule_provider_declaration(provider, "behavior") {
            Ok(None) => ClashRuleProviderBehavior::Auto,
            Ok(Some(value)) if value == "domain" => ClashRuleProviderBehavior::Domain,
            Ok(Some(value)) if value == "ipcidr" => ClashRuleProviderBehavior::IpCidr,
            Ok(Some(value)) if value == "classical" => ClashRuleProviderBehavior::Classical,
            _ => return Err(fail("rule_provider_behavior")),
        };
        let format_error = |format_class| {
            import.diagnostic_at(
                "rule_provider_format",
                Some(index),
                Some(DeclarationDiagnostic {
                    stage: DeclarationStage::Declaration,
                    format_class,
                    behavior_class: behavior,
                }),
            )
        };
        let format = match clash_rule_provider_declaration(provider, "format") {
            Ok(None) => ClashRuleProviderFormat::Auto,
            Ok(Some(value)) if value == "yaml" => ClashRuleProviderFormat::Yaml,
            Ok(Some(value)) if value == "text" => ClashRuleProviderFormat::Text,
            Ok(Some(value)) if value == "domain-set" => ClashRuleProviderFormat::DomainSet,
            Ok(Some(value))
                if value == "mrs"
                    && matches!(
                        behavior,
                        ClashRuleProviderBehavior::Domain | ClashRuleProviderBehavior::IpCidr
                    ) =>
            {
                ClashRuleProviderFormat::Mrs
            }
            Ok(Some(value)) if value == "mrs" => {
                return Err(format_error(DeclarationFormat::DeclaredMrs))
            }
            Ok(Some(_)) => return Err(format_error(DeclarationFormat::UnknownToken)),
            Err(()) => return Err(format_error(DeclarationFormat::NonString)),
        };
        let behavior = match (behavior, format) {
            (ClashRuleProviderBehavior::Auto, ClashRuleProviderFormat::DomainSet) => {
                ClashRuleProviderBehavior::Domain
            }
            (
                ClashRuleProviderBehavior::Classical | ClashRuleProviderBehavior::IpCidr,
                ClashRuleProviderFormat::DomainSet,
            ) => return Err(format_error(DeclarationFormat::DeclaredDomainSet)),
            (behavior, _) => behavior,
        };
        let format = clash_rule_provider_format_token(behavior, format);
        let Some(url) = string_field(provider, "url") else {
            return Err(fail("rule_provider_url"));
        };
        let update_interval_secs = provider
            .get("interval")
            .and_then(value_as_u64)
            .filter(|seconds| *seconds > 0);
        converted.push(RemoteRuleSetRef {
            tag: tag.to_string(),
            url,
            format: format.to_string(),
            update_interval_secs,
        });
    }
    Ok(converted)
}

fn convert_clash_proxy(proxy: &Value) -> Option<Value> {
    convert_clash_proxy_counted(proxy, &mut 0)
}

fn convert_clash_proxy_counted(proxy: &Value, unsupported_protocol: &mut usize) -> Option<Value> {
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
        _ => {
            *unsupported_protocol += 1;
            return None;
        }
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
    // A subscription cannot authorize a local SIP003 executable.
    if string_field(s, "plugin").is_some() {
        return None;
    }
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
    build_clash_transport(s, &mut p)?;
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
    build_clash_transport(s, &mut p)?;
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
    if let Some(flow) = string_field(s, "flow") {
        p.insert("flow".into(), json!(flow));
    }
    // Clash also sets tls for REALITY. Invalid options must not fall back to ordinary TLS.
    if s.contains_key("reality-opts") || s.contains_key("reality_opts") {
        p.insert("reality".into(), Value::Object(build_reality(s)?));
    } else if let Some(tls) = build_tls(s) {
        p.insert("tls".to_string(), Value::Object(tls));
    }
    build_clash_transport(s, &mut p)?;
    Some(p)
}

fn build_socks(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let (server, port) = server_port(s)?;
    if !(1..=u16::MAX as u64).contains(&port) {
        return None;
    }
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
        // HTTP CONNECT needs a ClientTlsConfig, not a boolean. Do not
        // accept a newly supported TLS profile by ignoring extra options.
        p.insert("tls".into(), Value::Object(clash_http_tls(s)?));
    }
    Some(p)
}

fn clash_http_tls(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut tls = Map::new();
    for (key, value) in s {
        let target = match key.as_str() {
            "name" | "type" | "server" | "port" | "tls" | "dialer-proxy" => continue,
            "username" | "password" => {
                let text = value.as_str()?;
                if text.is_empty() || text.trim() != text {
                    return None;
                }
                continue;
            }
            "sni" | "servername" | "server-name" => {
                let name = value.as_str()?;
                if name.is_empty() || name.trim() != name {
                    return None;
                }
                "server_name"
            }
            "skip-cert-verify" | "skip_cert_verify" | "insecure" if value.is_boolean() => {
                "insecure"
            }
            "disable-sni" | "disable_sni" if value.is_boolean() => "disable_sni",
            "alpn" if value.as_array()?.iter().all(Value::is_string) => "alpn",
            _ => return None,
        };
        if tls.insert(target.to_string(), value.clone()).is_some() {
            return None;
        }
    }
    Some(tls)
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
    if let Some(name) = resolve_sni(s) {
        p.insert("server_name".into(), json!(name));
    }
    if let Some(kind) = string_field(s, "obfs") {
        if kind != "salamander" {
            return None;
        }
        let secret = string_field(s, "obfs-password")?;
        p.insert(
            "transport".into(),
            json!({"obfs":{"type":kind, "password":secret}}),
        );
    }
    if let Some(insecure) = resolve_insecure(s) {
        p.insert("insecure".to_string(), json!(insecure));
    }
    if let Some(fp) = resolve_client_fingerprint(s) {
        p.insert("client_fingerprint".to_string(), json!(fp));
    }
    Some(p)
}

fn build_tls(s: &Map<String, Value>) -> Option<Map<String, Value>> {
    if s.get("tls") == Some(&Value::Bool(false)) {
        return None;
    }
    let server_name = resolve_sni(s);
    let insecure = resolve_insecure(s);
    let alpn = s.get("alpn").and_then(Value::as_array).cloned();
    let disable_sni = s
        .get("disable-sni")
        .or_else(|| s.get("disable_sni"))
        .and_then(Value::as_bool);
    if s.get("tls") != Some(&Value::Bool(true))
        && server_name.is_none()
        && insecure.is_none()
        && alpn.is_none()
        && disable_sni.is_none()
    {
        return None;
    }
    let mut tls = Map::new();
    if let Some(fp) = resolve_client_fingerprint(s) {
        tls.insert("client_fingerprint".into(), json!(fp));
    }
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

fn build_clash_transport(s: &Map<String, Value>, protocol: &mut Map<String, Value>) -> Option<()> {
    let network = string_field(s, "network").map(|v| v.to_ascii_lowercase());
    let ws = s.get("ws-opts").or_else(|| s.get("ws_opts"));
    let grpc = s.get("grpc-opts").or_else(|| s.get("grpc_opts"));
    match (network.as_deref(), ws, grpc) {
        (None | Some("tcp" | "raw"), None, None) => return Some(()),
        (Some("ws"), None, None) => {
            protocol.insert("ws".into(), json!({}));
        }
        (None | Some("ws"), Some(opts), None) => {
            protocol.insert("ws".into(), Value::Object(build_ws(opts.as_object()?)?));
        }
        (None | Some("grpc"), None, Some(opts)) => {
            protocol.insert("grpc".into(), Value::Object(build_grpc(opts.as_object()?)?));
        }
        _ => return None,
    }
    // The kernel only supports REALITY over raw TCP.
    (!protocol.contains_key("reality")).then_some(())
}

fn build_ws(ws: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut w = Map::new();
    if let Some(path) = string_field(ws, "path") {
        w.insert("path".to_string(), json!(path));
    }
    if ws.contains_key("host") {
        w.insert("host".into(), json!(string_field(ws, "host")?));
    }
    if let Some(headers) = ws.get("headers") {
        let mut extras = Map::new();
        for (name, value) in headers.as_object()? {
            if name.eq_ignore_ascii_case("host") {
                if value.as_str()?.trim().is_empty() || w.contains_key("host") {
                    return None;
                }
                w.insert("host".into(), value.clone());
            } else {
                extras.insert(name.clone(), value.clone());
            }
        }
        w.insert("headers".into(), Value::Object(extras));
    }
    Some(w)
}

fn build_grpc(grpc: &Map<String, Value>) -> Option<Map<String, Value>> {
    let service = string_field(grpc, "grpc-service-name")
        .or_else(|| string_field(grpc, "grpc_service_name"))
        .or_else(|| string_field(grpc, "service-name"))
        .or_else(|| string_field(grpc, "serviceName"))?;
    let mut g = Map::new();
    g.insert("service_names".into(), json!([service]));
    if let Some(authority) = string_field(grpc, "authority") {
        g.insert("authority".into(), json!(authority));
    }
    if let Some(multi) = grpc.get("multi-mode").or_else(|| grpc.get("multi_mode")) {
        g.insert("multi_mode".into(), json!(multi.as_bool()?));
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
    if let Some(fp) = resolve_client_fingerprint(r).or_else(|| resolve_client_fingerprint(s)) {
        reality.insert("client_fingerprint".into(), json!(fp));
    }
    if let Some(value) = r.get("short-id").or_else(|| r.get("short_id")) {
        let short_id = value.as_str()?;
        reality.insert("short_id".to_string(), json!(short_id));
    }
    let server_name = string_field(r, "server-name")
        .or_else(|| string_field(r, "server_name"))
        .or_else(|| resolve_sni(r))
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

const MAX_CLASH_LOGIC_DEPTH: usize = 32;

struct ClashLogicRule<'a> {
    kind: &'a str,
    payload: &'a str,
    target: &'a str,
}

/// Concord 1a5fa602 splits a logic rule at the last top-level comma; commas
/// inside parentheses and quoted payloads stay in the logic body.
fn split_clash_logic_rule(raw: &str) -> Option<ClashLogicRule<'_>> {
    let (kind, rest) = raw.split_once(',')?;
    let kind = kind.trim();
    let mut quoted = false;
    let mut depth = 0usize;
    let mut last = None;
    for (index, character) in rest.char_indices() {
        match character {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => last = Some(index),
            _ => {}
        }
    }
    if quoted || depth != 0 {
        return None;
    }
    let at = last?;
    Some(ClashLogicRule {
        kind,
        payload: rest[..at].trim(),
        target: rest[at + 1..].trim(),
    })
}

fn split_clash_logic_operand_fields(raw: &str) -> Option<(&str, &str)> {
    let (kind, payload) = raw.split_once(',')?;
    Some((kind.trim(), payload.trim()))
}

/// Strip one balanced `(...)` wrapper used by `AND,((A),(B)),T`.
fn logic_payload(text: &str) -> Option<&str> {
    let text = text.trim();
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    let mut quoted = false;
    let mut depth = 0usize;
    for character in inner.chars() {
        match character {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    (!quoted && depth == 0 && !inner.trim().is_empty()).then_some(inner.trim())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClashLogicFailureKind {
    Arity,
    Option,
    Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClashLogicFailure {
    reason: ClashLogicFailureKind,
    /// One-based operand positions from the outer logical rule to the failing condition.
    path: Vec<usize>,
    condition: ClassicalKind,
    option: Option<RuleOptionKind>,
}

impl ClashLogicFailure {
    fn at(reason: ClashLogicFailureKind, path: &[usize], condition: ClassicalKind) -> Self {
        Self {
            reason,
            path: path.to_vec(),
            condition,
            option: None,
        }
    }

    fn with_option(mut self, option: RuleOptionKind) -> Self {
        self.option = Some(option);
        self
    }
}

type ClashLogicResult<T> = Result<T, ClashLogicFailure>;

fn split_clash_logic_operands(text: &str) -> Option<Vec<&str>> {
    let mut operands = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        if !rest.starts_with('(') {
            return None;
        }
        let mut quoted = false;
        let mut depth = 0usize;
        let mut end = None;
        for (index, character) in rest.char_indices() {
            match character {
                '"' => quoted = !quoted,
                _ if quoted => {}
                '(' => depth += 1,
                ')' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        end = Some(index + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        if quoted {
            return None;
        }
        let end = end?;
        let operand = rest[..end].trim();
        if operand.is_empty() {
            return None;
        }
        operands.push(operand);
        rest = rest[end..].trim_start();
        if rest.is_empty() {
            break;
        }
        rest = rest.strip_prefix(',')?.trim_start();
        if rest.is_empty() {
            return None;
        }
    }
    (!operands.is_empty()).then_some(operands)
}

fn clash_ports(value: &str) -> Option<Vec<Value>> {
    let mut ports = Vec::new();
    for (index, part) in value.split('/').enumerate() {
        // Concord counts fields before skipping empty separators.
        if index >= 28 {
            return None;
        }
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut bounds = part.split('-');
        let parse = |raw: &str| {
            let raw = raw.trim_matches(['[', ']', ' ']);
            (!raw.starts_with('+'))
                .then(|| raw.parse::<u16>().ok())
                .flatten()
        };
        let first = parse(bounds.next()?)?;
        let second = match bounds.next() {
            Some(raw) => parse(raw)?,
            None => first,
        };
        if bounds.next().is_some() {
            return None;
        }
        if first == 0 || second == 0 {
            return None;
        }
        let (start, end) = (first.min(second), first.max(second));
        if start == end {
            ports.push(json!(start));
        } else {
            ports.push(json!(format!("{start}-{end}")));
        }
    }
    (!ports.is_empty()).then_some(ports)
}

/// Convert one leaf from a logic payload. Only mappings provable against
/// Concord 1a5fa602 and the pinned Zero `RuleConditionConfig` are accepted.
fn convert_clash_logic_leaf(
    kind: &str,
    payload: &str,
    depth: usize,
    path: &[usize],
) -> ClashLogicResult<Value> {
    let category = ClassicalKind::classify(kind);
    let fail = |reason| ClashLogicFailure::at(reason, path, category);
    let (value, raw_flags) = match payload.split_once(',') {
        Some((value, flags)) => (value.trim(), flags.trim()),
        None => (payload.trim(), ""),
    };
    let mut flags = Vec::new();
    if payload.contains(',') {
        for flag in raw_flags.split(',').map(str::trim) {
            if flag.is_empty() || !matches!(flag, "no-resolve" | "src") || flags.contains(&flag) {
                return Err(
                    fail(ClashLogicFailureKind::Option).with_option(RuleOptionKind::classify(flag))
                );
            }
            flags.push(flag);
        }
    }
    let has_src = flags.contains(&"src");
    let has_no_resolve = flags.contains(&"no-resolve");
    if !flags.is_empty() && depth >= MAX_CLASH_LOGIC_DEPTH {
        return Err(fail(ClashLogicFailureKind::Arity));
    }
    if has_src && !matches!(kind, "IP-CIDR" | "IP-CIDR6") {
        return Err(fail(ClashLogicFailureKind::Option).with_option(RuleOptionKind::Src));
    }
    if has_no_resolve && !has_src && !matches!(kind, "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET")
    {
        return Err(fail(ClashLogicFailureKind::Option).with_option(RuleOptionKind::NoResolve));
    }
    clash_leaf(kind, value, has_src, has_no_resolve).map_err(fail)
}

// Both grammars have already separated their own flags from the payload.
fn clash_leaf(
    kind: &str,
    value: &str,
    has_src: bool,
    has_no_resolve: bool,
) -> Result<Value, ClashLogicFailureKind> {
    use ClashLogicFailureKind::{Arity, Kind};
    if value.is_empty() {
        return Err(Arity);
    }
    let mut condition = match kind {
        "DOMAIN" => json!({ "type": "domain_regex", "values": [exact_domain_regex(value)] }),
        "DOMAIN-SUFFIX" => json!({ "type": "domain", "values": [value] }),
        "DOMAIN-KEYWORD" => json!({ "type": "domain_keyword", "values": [value] }),
        "PROCESS-NAME" if !value.contains('\0') => {
            json!({ "type": "clash_process_name", "values": [value] })
        }
        "IP-CIDR" | "IP-CIDR6" if has_src => {
            json!({ "type": "source_ip", "values": [value] })
        }
        "IP-CIDR" | "IP-CIDR6" => json!({ "type": "ip", "values": [value] }),
        "GEOIP" => json!({ "type": "geoip", "values": [value] }),
        "RULE-SET" => json!({ "type": "rule_set", "tag": value }),
        "SRC-IP-CIDR" => {
            let net = value.parse::<ipnet::IpNet>().map_err(|_| Arity)?;
            if value.split_once('/').ok_or(Arity)?.1 != net.prefix_len().to_string() {
                return Err(Arity);
            }
            json!({ "type": "source_ip", "values": [value] })
        }
        "DST-PORT" => json!({
            "type": "port",
            "values": clash_ports(value).ok_or(Arity)?
        }),
        "SRC-PORT" => json!({
            "type": "source_port",
            "values": clash_ports(value).ok_or(Arity)?
        }),
        "NETWORK" if matches!(value.to_ascii_lowercase().as_str(), "tcp" | "udp") => {
            json!({ "type": "network", "values": [value.to_ascii_lowercase()] })
        }
        _ => return Err(Kind),
    };
    if has_no_resolve && !has_src {
        condition["no_resolve"] = json!(true);
    }
    Ok(condition)
}

/// Convert one `(KIND,...)` operand of a logic payload.
fn convert_clash_logic_operand(
    text: &str,
    depth: usize,
    path: &[usize],
) -> ClashLogicResult<Value> {
    let body = logic_payload(text).ok_or_else(|| {
        ClashLogicFailure::at(ClashLogicFailureKind::Arity, path, ClassicalKind::Logical)
    })?;
    let (kind, payload) = split_clash_logic_operand_fields(body).ok_or_else(|| {
        ClashLogicFailure::at(ClashLogicFailureKind::Arity, path, ClassicalKind::Logical)
    })?;
    convert_clash_logic(kind.trim(), payload.trim(), depth, path)
}

/// Convert a logic rule body with its already-separated kind and payload.
fn convert_clash_logic(
    kind: &str,
    payload: &str,
    depth: usize,
    path: &[usize],
) -> ClashLogicResult<Value> {
    if depth > MAX_CLASH_LOGIC_DEPTH {
        return Err(ClashLogicFailure::at(
            ClashLogicFailureKind::Arity,
            path,
            ClassicalKind::Logical,
        ));
    }
    let kind = kind.to_ascii_uppercase();
    match kind.as_str() {
        "AND" | "OR" => {
            let operands = logic_payload(payload).ok_or_else(|| {
                ClashLogicFailure::at(ClashLogicFailureKind::Arity, path, ClassicalKind::Logical)
            })?;
            let operands = split_clash_logic_operands(operands).ok_or_else(|| {
                ClashLogicFailure::at(ClashLogicFailureKind::Arity, path, ClassicalKind::Logical)
            })?;
            let mut items = Vec::with_capacity(operands.len());
            for (index, operand) in operands.iter().enumerate() {
                let mut child_path = path.to_vec();
                child_path.push(index + 1);
                items.push(convert_clash_logic_operand(
                    operand,
                    depth + 1,
                    &child_path,
                )?);
            }
            Ok(json!({
                "type": if kind == "AND" { "and" } else { "or" },
                "items": items
            }))
        }
        "NOT" => {
            let operands = logic_payload(payload).ok_or_else(|| {
                ClashLogicFailure::at(ClashLogicFailureKind::Arity, path, ClassicalKind::Logical)
            })?;
            let operands = split_clash_logic_operands(operands).ok_or_else(|| {
                ClashLogicFailure::at(ClashLogicFailureKind::Arity, path, ClassicalKind::Logical)
            })?;
            if operands.len() != 1 {
                return Err(ClashLogicFailure::at(
                    ClashLogicFailureKind::Arity,
                    path,
                    ClassicalKind::Logical,
                ));
            }
            let mut child_path = path.to_vec();
            child_path.push(1);
            Ok(json!({
                "type": "not",
                "item": convert_clash_logic_operand(operands[0], depth + 1, &child_path)?
            }))
        }
        _ => convert_clash_logic_leaf(&kind, payload, depth, path),
    }
}

fn collect_clash_logic_rule_sets(condition: &Value, out: &mut BTreeSet<String>) {
    match condition.get("type").and_then(Value::as_str) {
        Some("rule_set") => {
            if let Some(tag) = condition.get("tag").and_then(Value::as_str) {
                out.insert(tag.to_string());
            }
        }
        Some("not") => {
            if let Some(item) = condition.get("item") {
                collect_clash_logic_rule_sets(item, out);
            }
        }
        Some("and" | "or") => {
            if let Some(items) = condition.get("items").and_then(Value::as_array) {
                for item in items {
                    collect_clash_logic_rule_sets(item, out);
                }
            }
        }
        _ => {}
    }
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

// PASS is a control-flow action, never a synonym for an outbound. Concord
// reserves the exact spelling only. Other spellings require an exact tag.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClashTarget<'a> {
    Outbound(&'a str),
    Pass,
    UnboundPass,
    Missing,
}

impl ClashTarget<'_> {
    fn blocks_routing(self) -> bool {
        matches!(self, Self::Pass | Self::UnboundPass)
    }
}

fn clash_target<'a>(raw: &'a str, known: &BTreeSet<String>) -> ClashTarget<'a> {
    let tag = raw.trim();
    if tag == "PASS" {
        ClashTarget::Pass
    } else if known.contains(tag) {
        ClashTarget::Outbound(tag)
    } else if tag.eq_ignore_ascii_case("PASS") {
        ClashTarget::UnboundPass
    } else if tag.eq_ignore_ascii_case("DIRECT") {
        ClashTarget::Outbound("direct")
    } else if tag.eq_ignore_ascii_case("REJECT") {
        ClashTarget::Outbound("block")
    } else {
        ClashTarget::Missing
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
mod clash_protocol_tests {
    use super::*;
    use SubscriptionFormat::Auto;

    const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    const ID: &str = "00000000-0000-4000-8000-000000000001";

    fn checked_group(nodes: &[Value]) -> Value {
        let names: Vec<_> = nodes.iter().map(|n| &n["name"]).collect();
        let body = format!("proxies: {}", json!(nodes));
        let plain = format!(
            "{body}\nproxy-groups: [{{name: Group, type: select, proxies: {}}}]\nrules: ['MATCH,Group']",
            json!(names)
        );
        let provider =
            "proxy-providers: {Pool: {type: http, url: 'https://example.invalid/pool'}}\n\
            proxy-groups: [{name: Group, type: select, use: [Pool]}]\nrules: ['MATCH,Group']";
        let direct = parse_remote_content(&plain, Auto).unwrap();
        let resolved = parse_provider_source(provider, Auto)
            .unwrap()
            .unwrap()
            .resolve(vec![("Pool".into(), body)], true)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        for parsed in [&direct, &resolved] {
            assert_eq!(parsed.node_count as usize, nodes.len());
            let doc = &parsed.content;
            assert_eq!(doc["outbound_groups"][0]["outbounds"], json!(names));
            zero_config::RuntimeConfig::parse(&doc.to_string()).unwrap();
            let bundle = crate::configuration::compose::build_protected_runtime_config(
                &Default::default(),
                doc,
                dir.path(),
                None,
            )
            .unwrap();
            zero_config::RuntimeConfig::parse(&bundle.kernel_config.to_string()).unwrap();
        }
        assert_eq!(direct.content["outbounds"], resolved.content["outbounds"]);
        direct.content
    }

    fn protocol<'a>(doc: &'a Value, tag: &str) -> &'a Value {
        &doc["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|out| out["tag"] == tag)
            .unwrap()["protocol"]
    }

    fn vless() -> Value {
        json!({"name":"R", "type":"vless", "server":"192.0.2.1", "port":443,
            "uuid":ID, "tls":true, "servername":"s.example.invalid", "client-fingerprint":"firefox",
            "flow":"xtls-rprx-vision", "reality-opts":{"public-key":KEY, "short-id":"0011"}})
    }

    #[test]
    fn reality_and_tls_are_exclusive_and_invalid_options_never_downgrade() {
        let mut node = vless();
        let mut doc = checked_group(&[node.clone()]);
        let real = protocol(&doc, "R");
        let uri = format!("vless://{ID}@192.0.2.1:443?security=reality&sni=s.example.invalid&pbk={KEY}&sid=0011&flow=xtls-rprx-vision&fp=firefox&type=tcp#R");
        let from_uri = uri_list::parse_raw_uri_list(&uri).unwrap();
        assert_eq!(protocol(&from_uri, "R"), real);
        assert!(real.get("tls").is_none());
        assert_eq!(real["flow"], "xtls-rprx-vision");
        assert_eq!(
            real["reality"],
            json!({"server_name":"s.example.invalid",
            "public_key":KEY, "short_id":"0011", "client_fingerprint":"firefox"})
        );
        let out = doc["outbounds"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|out| out["tag"] == "R")
            .unwrap();
        out["protocol"]["tls"] = json!({"server_name":"s.example.invalid"});
        assert!(
            matches!(zero_config::RuntimeConfig::parse(&doc.to_string()),
            Err(zero_config::ConfigError::InvalidOutbound(message))
                if message.contains("cannot set both `tls` and `reality`"))
        );

        for network in ["ws", "grpc", "h2"] {
            let mut conflict = node.clone();
            conflict["network"] = json!(network);
            assert!(convert_clash_proxy(&conflict).is_none());
        }
        node["reality-opts"]["server-name"] = json!("nested.example.invalid");
        let nested = checked_group(&[node.clone()]);
        let real = protocol(&nested, "R");
        assert_eq!(real["reality"]["server_name"], "nested.example.invalid");
        assert!(real.get("tls").is_none());
        node.as_object_mut().unwrap().remove("servername");
        checked_group(&[node.clone()]);
        node["servername"] = json!("s.example.invalid");
        for bad in [Value::Null, json!({}), json!({"public-key":" "})] {
            node["reality-opts"] = bad;
            assert!(convert_clash_proxy(&node).is_none());
        }

        let fields = node.as_object_mut().unwrap();
        fields.remove("reality-opts");
        fields.remove("flow");
        node["alpn"] = json!(["h2"]);
        node["skip-cert-verify"] = json!(false);
        let tls = checked_group(&[node.clone()]);
        let protocol = protocol(&tls, "R");
        assert!(protocol.get("reality").is_none());
        assert_eq!(protocol["tls"]["server_name"], "s.example.invalid");
        assert_eq!(protocol["tls"]["client_fingerprint"], "firefox");
        assert_eq!(protocol["tls"]["alpn"], json!(["h2"]));
        assert_eq!(protocol["tls"]["insecure"], false);
        node["tls"] = json!(false);
        assert!(convert_clash_proxy(&node).unwrap()["protocol"]
            .get("tls")
            .is_none());
        let mut plain = json!({"tls":true});
        assert_eq!(build_tls(plain.as_object().unwrap()), Some(Map::new()));
        plain.as_object_mut().unwrap().clear();
        assert!(build_tls(plain.as_object().unwrap()).is_none());
    }

    #[test]
    fn ws_host_header_is_case_insensitive_and_rejects_conflicts_or_invalid_values() {
        let opts = json!({"headers":{"hOsT":"ws.example.invalid", "X-Test":"keep"}});
        let ws = build_ws(opts.as_object().unwrap()).unwrap();
        assert_eq!(ws["host"], "ws.example.invalid");
        assert_eq!(ws["headers"], json!({"X-Test":"keep"}));
        for opts in [
            json!({"host":"one.invalid", "headers":{"Host":"two.invalid"}}),
            json!({"headers":{"Host":"one.invalid", "HOST":"two.invalid"}}),
            json!({"headers":{"host":"  "}}),
            json!({"headers":{"Host":42}}),
            json!({"headers":[]}),
            json!({"host":" "}),
            json!({"host":false}),
        ] {
            assert!(build_ws(opts.as_object().unwrap()).is_none());
        }
    }

    #[test]
    fn clash_http_explicit_tls_preserves_typed_options_and_group_targets() {
        let plain = json!({"name":"A","type":"http","server":"example.invalid","port":8080});
        let secure =
            json!({"name":"B","type":"http","server":"example.invalid","port":443,"tls":true});
        let mut configured = secure.clone();
        configured["name"] = json!("C");
        configured["sni"] = json!("test.invalid");
        configured["skip-cert-verify"] = json!(false);
        configured["alpn"] = json!(["http/1.1"]);
        let input = format!(
            "proxies: {}\nproxy-groups: [{{name: G, proxies: [B,A,C]}}]\nrules: ['MATCH,G']",
            json!([plain, secure, configured])
        );
        let (parsed, issue) = parse_remote_inventory(&input, Auto, true, vec![]).unwrap();
        assert_eq!(parsed.node_count, 3);
        assert!(issue.is_none());
        assert_eq!(
            parsed.content["outbound_groups"][0]["outbounds"],
            json!(["B", "A", "C"])
        );
        assert_eq!(parsed.content["route"]["final"]["outbound"], "G");
        let doc = checked_group(&[plain, secure.clone(), configured.clone()]);
        assert!(protocol(&doc, "A").get("tls").is_none());
        assert_eq!(protocol(&doc, "B")["tls"], json!({}));
        assert_eq!(
            protocol(&doc, "C")["tls"],
            json!({"server_name":"test.invalid","insecure":false,"alpn":["http/1.1"]})
        );
        let runtime = zero_config::RuntimeConfig::parse(&parsed.content.to_string()).unwrap();
        let zero_config::OutboundProtocolConfig::Http { tls: Some(tls), .. } =
            &runtime.outbounds[3].protocol
        else {
            panic!("expected TLS")
        };
        assert!(!tls.insecure);
        assert!(tls.server_name.is_none());
        assert!(!tls.disable_sni);
        let zero_config::OutboundProtocolConfig::Http {
            tls: Some(named), ..
        } = &runtime.outbounds[4].protocol
        else {
            panic!("expected named TLS")
        };
        assert_eq!(named.server_name.as_deref(), Some("test.invalid"));
        assert!(!named.insecure);
        assert!(!named.disable_sni);
        let mut explicit = configured.clone();
        explicit["skip-cert-verify"] = json!(true);
        explicit["disable-sni"] = json!(true);
        let doc = checked_group(&[explicit]);
        assert_eq!(protocol(&doc, "C")["tls"]["insecure"], true);
        assert_eq!(protocol(&doc, "C")["tls"]["disable_sni"], true);
        for (key, value) in [
            ("sni", json!(false)),
            ("servername", json!("other.invalid")),
            ("skip-cert-verify", json!("true")),
            ("alpn", json!(true)),
            ("ca-cert-path", json!("PRIVATE")),
            ("headers", json!({"X-Test":"PRIVATE"})),
        ] {
            let mut malformed = configured.clone();
            malformed[key] = value;
            let invalid = input.replace(&configured.to_string(), &malformed.to_string());
            assert_ne!(invalid, input);
            let (blocked, issue) = parse_remote_inventory(&invalid, Auto, true, vec![]).unwrap();
            assert!(issue.is_some());
            assert!(blocked.content.get("_blocked_source").is_some());
            assert_eq!(blocked.node_count, 2);
        }
    }

    #[test]
    fn six_protocols_validate_alone_and_in_one_selector() {
        let mut nodes = [
            vless(),
            json!({"name":"V", "type":"vmess", "server":"192.0.2.2", "port":443,
                "uuid":ID, "cipher":"auto", "network":"ws",
                "ws-opts":{"path":"/ws", "headers":{"Host":"ws.example.invalid"}}}),
            json!({"name":"S", "type":"ss", "server":"192.0.2.3", "port":443,
                "cipher":"aes-128-gcm", "password":"fixture"}),
            json!({"name":"T", "type":"trojan", "server":"192.0.2.4", "port":443,
                "password":"fixture", "network":"grpc",
                "grpc-opts":{"grpc-service-name":"test", "authority":"g.example.invalid", "multi-mode":true}}),
            json!({"name":"H", "type":"hysteria2", "server":"192.0.2.5", "port":443,
                "password":"fixture", "sni":"h.example.invalid", "obfs":"salamander", "obfs-password":"fixture"}),
            json!({"name":"M", "type":"mieru", "server":"192.0.2.6", "port":443,
                "username":"test", "password":"fixture", "transport":"TCP", "mtu":1400}),
        ];
        for node in &nodes {
            checked_group(std::slice::from_ref(node));
        }
        let doc = checked_group(&nodes);
        nodes.rotate_left(1);
        checked_group(&nodes);
        assert_eq!(protocol(&doc, "V")["ws"]["path"], "/ws");
        assert_eq!(protocol(&doc, "V")["ws"]["host"], "ws.example.invalid");
        assert!(protocol(&doc, "V")["ws"]["headers"].get("Host").is_none());
        assert_eq!(protocol(&doc, "S")["cipher"], "aes-128-gcm");
        assert_eq!(
            protocol(&doc, "T")["grpc"]["service_names"],
            json!(["test"])
        );
        assert_eq!(protocol(&doc, "T")["grpc"]["multi_mode"], true);
        assert_eq!(
            protocol(&doc, "T")["grpc"]["authority"],
            "g.example.invalid"
        );
        assert_eq!(protocol(&doc, "H")["server_name"], "h.example.invalid");
        assert_eq!(
            protocol(&doc, "H")["transport"]["obfs"]["type"],
            "salamander"
        );
        assert_eq!(protocol(&doc, "M")["transport"], "tcp");
        assert_eq!(protocol(&doc, "M")["mtu"], 1400);
        let mut plugin = nodes[1].clone();
        plugin["plugin"] = json!("unsupported");
        assert!(convert_clash_proxy(&plugin).is_none());
    }
}

#[cfg(test)]
mod remote_clash_tests {
    use super::*;
    use SubscriptionFormat::{Auto, ClashYaml};

    const NODE: &str = "proxies: [{name: N, type: socks5, server: example.invalid, port: 443}]";
    const GROUPS: &str = "proxy-groups: [{name: A, type: select, proxies: [N]}, {name: B, type: select, proxies: [A]}]";

    fn safe(error: AppError, reason: &str) {
        assert_eq!(error.code, "invalid_argument");
        let detail = error.details.unwrap();
        let diagnostic: SubscriptionDiagnostic = serde_json::from_value(detail.clone()).unwrap();
        assert_eq!(detail, json!(diagnostic));
        assert!(!error.message.contains("PRIVATE"));
        assert!(error.message.contains(reason), "missing {reason}");
    }

    const PROVIDERS: &str =
        "rule-providers: {R: {type: http, url: 'https://example.invalid/rules'}}";

    #[test]
    fn subscription_clash_pass_is_not_an_outbound() {
        for (rule, reason) in [
            ("DOMAIN,example.invalid,PASS", "rule_kind"),
            ("MATCH,PASS", "rule_kind"),
            ("MATCH,pass", "rule_target_missing"),
            ("RULE-SET,R,PASS,no-resolve", "rule_kind"),
            ("NOT,((OR,((NETWORK,UDP),(RULE-SET,R)))),PASS", "rule_kind"),
            ("NETWORK,UDP,PASS", "rule_kind"),
            ("DST-PORT,80,PASS", "rule_kind"),
            ("SRC-PORT,53,Pass", "rule_target_missing"),
            ("SRC-IP-CIDR,2001:db8::/32,PASS", "rule_kind"),
        ] {
            let text = format!("{NODE}\n{GROUPS}\n{PROVIDERS}\nrules: ['DST-PORT,443,A','{rule}']");
            let error = parse_clash_yaml(&text, true, true, &mut None, false).unwrap_err();
            assert_eq!(error.details.as_ref().unwrap()["index"], 2);
            safe(error, reason);
            let (parsed, warning) = parse_remote_inventory(&text, Auto, true, vec![]).unwrap();
            assert!(warning.is_some());
            assert_eq!(parsed.node_count, 1);
            assert!(parsed.content.get("route").is_none());
            assert!(parsed.remote_rule_sets.is_empty());
            assert_eq!(
                parsed.content["outbound_groups"][1]["outbounds"],
                json!(["A"])
            );
        }
    }

    #[test]
    fn subscription_clash_leaf_grammar_is_shared() {
        for leaf in [
            "NETWORK,UDP",
            "DST-PORT,1/8001-8000/65535",
            "SRC-PORT,53",
            "SRC-IP-CIDR,192.0.2.0/24",
            "SRC-IP-CIDR,2001:db8::/32",
        ] {
            let text = format!(
                "{NODE}\n{GROUPS}\nrules: ['{leaf},A','AND,(({leaf}),(DOMAIN,x.invalid)),B','MATCH,N']"
            );
            let parsed = parse_clash_yaml(&text, true, true, &mut None, false).unwrap();
            let rules = &parsed.content["route"]["rules"];
            assert_eq!(rules[0]["condition"], rules[1]["condition"]["items"][0]);
            assert_eq!(rules[0]["action"]["outbound"], "A");
            assert_eq!(rules[1]["action"]["outbound"], "B");
            zero_config::RuntimeConfig::parse(&parsed.content.to_string()).unwrap();
        }
        for rule in [
            "NETWORK,icmp,A",
            "NETWORK,udp,A,extra",
            "DST-PORT,0,A",
            "DST-PORT,1-65536,A",
            "SRC-PORT,1-2-3,A",
            "SRC-IP-CIDR,192.0.2.1/08,A",
            "SRC-IP-CIDR,2001:db8::/129,A",
            &format!("DST-PORT,{}80,A", "/".repeat(28)),
        ] {
            let text = format!("{NODE}\n{GROUPS}\nrules: ['{rule}','MATCH,N']");
            assert!(parse_clash_yaml(&text, true, true, &mut None, false).is_err());
        }
    }

    #[test]
    fn nested_logic_rules_preserve_operands_flags_order_and_target() {
        let rules = "rules:
  - OR,((AND,((DOMAIN-SUFFIX,keep.example),(NOT,((GEOIP,CN))))),(IP-CIDR,192.0.2.0/24,no-resolve),(RULE-SET,R,no-resolve)),A
  - MATCH,B";
        let plain = format!("{NODE}\n{GROUPS}\n{PROVIDERS}\n{rules}");
        let expected = json!([
            {
                "condition": {"type":"or", "items":[
                    {"type":"and", "items":[
                        {"type":"domain", "values":["keep.example"]},
                        {"type":"not", "item":{"type":"geoip", "values":["CN"]}}
                    ]},
                    {"type":"ip", "values":["192.0.2.0/24"], "no_resolve":true},
                    {"type":"rule_set", "tag":"R", "no_resolve":true}
                ]},
                "action":{"type":"route", "outbound":"A"}
            }
        ]);
        for parsed in [
            parse_remote_content(&plain, Auto).unwrap(),
            parse_remote_content(&general_purpose::STANDARD.encode(&plain), Auto).unwrap(),
        ] {
            assert_eq!(parsed.content["route"]["rules"], expected);
            assert_eq!(parsed.content["route"]["final"]["outbound"], "B");
            assert_eq!(parsed.remote_rule_sets.len(), 1);
            assert_eq!(parsed.remote_rule_sets[0].tag, "R");
        }
        let six_fields = "rules:
  - AND,((DOMAIN,a.example),(IP-CIDR,192.0.2.0/24,no-resolve)),A
  - MATCH,B";
        let plain = format!("{NODE}\n{GROUPS}\n{six_fields}");
        let parsed = parse_remote_content(&plain, Auto).unwrap();
        assert_eq!(
            parsed.content["route"]["rules"][0]["condition"],
            json!({"type":"and", "items":[
                {"type":"domain_regex", "values":["(?i)^a\\.example$"]},
                {"type":"ip", "values":["192.0.2.0/24"], "no_resolve":true}
            ]})
        );
    }

    #[test]
    fn nested_logic_short_circuit_and_leaf_order_are_preserved() {
        let rules = "rules:
  - AND,((IP-CIDR,198.51.100.0/24),(DOMAIN-SUFFIX,skip.example),(DOMAIN,exact.example)),A
  - MATCH,B";
        let plain = format!("{NODE}\n{GROUPS}\n{rules}");
        let parsed = parse_remote_content(&plain, Auto).unwrap();
        let items = parsed.content["route"]["rules"][0]["condition"]["items"]
            .as_array()
            .unwrap();
        assert_eq!(items[0]["type"], "ip");
        assert_eq!(items[1]["type"], "domain");
        assert_eq!(items[1]["values"], json!(["skip.example"]));
        assert_eq!(items[2]["type"], "domain_regex");
    }

    #[test]
    fn malformed_nested_logic_is_still_rejected_without_raw_text() {
        let cases = [
            ("AND,DOMAIN,a,A", "rule_arity"),
            ("AND,((DOMAIN,a),(DOMAIN,b)),A,extra", "rule_arity"),
            ("AND,((DOMAIN,a)(DOMAIN,b)),A", "rule_arity"),
            ("NOT,((DOMAIN,a),(DOMAIN,b)),A", "rule_arity"),
            ("AND,((DOMAIN,a),(MATCH,x)),A", "rule_kind"),
            ("AND,((DOMAIN,a),(DOMAIN,b,src)),A", "rule_option"),
            ("AND,((DOMAIN,a),(DOMAIN,b,)),A", "rule_option"),
            ("AND,((DOMAIN,a),(PRIVATE,b)),A", "rule_kind"),
            (
                "AND,((DOMAIN,a),(DOMAIN,b)),PRIVATE-MISSING",
                "rule_target_missing",
            ),
        ];
        for (case, reason) in cases {
            let plain = format!("{NODE}\n{GROUPS}\n{PROVIDERS}\nrules: ['{case}', 'MATCH,B']");
            let error = parse_remote_content(&plain, Auto).unwrap_err();
            assert!(!error.message.contains("PRIVATE"), "{case}: {error:?}");
            let detail = error.details.clone().unwrap();
            assert_eq!(detail["category"], "logical");
            assert_eq!(detail["fields"], case.matches(',').count() + 1);
            safe(error, reason);
        }
    }

    #[test]
    fn nested_logic_depth_is_bounded() {
        for (leaf, cases) in [
            ("DOMAIN,example.com", [(31usize, true), (32usize, false)]),
            (
                "IP-CIDR,192.0.2.0/24,no-resolve",
                [(30usize, true), (31usize, false)],
            ),
        ] {
            for (depth, accepts) in cases {
                let mut rule = leaf.to_string();
                for _ in 0..depth {
                    rule = format!("NOT,(({rule}))");
                }
                rule.push_str(",A");
                let plain = format!("{NODE}\n{GROUPS}\nrules: ['{rule}', 'MATCH,B']");
                if accepts {
                    assert!(parse_remote_content(&plain, Auto).is_ok(), "depth {depth}");
                } else {
                    let error = parse_remote_content(&plain, Auto).unwrap_err();
                    safe(error, "rule_arity");
                }
            }
        }
    }

    #[test]
    fn nested_logic_supports_proven_leaf_mappings() {
        let rules = "rules:
  - AND,((NETWORK,TCP),(DST-PORT,443/8000-8080),(SRC-PORT,53)),A
  - AND,((SRC-IP-CIDR,192.0.2.0/24),(IP-CIDR,198.51.100.0/24,src)),B
  - AND,((DST-PORT,443-80/53),(SRC-PORT,[ 80 ]-[443])),A
  - MATCH,B";
        let plain = format!("{NODE}\n{GROUPS}\n{rules}");
        let parsed = parse_remote_content(&plain, Auto).unwrap();
        assert_eq!(
            parsed.content["route"]["rules"][0]["condition"],
            json!({"type":"and", "items":[
                {"type":"network", "values":["tcp"]},
                {"type":"port", "values":[443, "8000-8080"]},
                {"type":"source_port", "values":[53]}
            ]})
        );
        assert_eq!(
            parsed.content["route"]["rules"][1]["condition"],
            json!({"type":"and", "items":[
                {"type":"source_ip", "values":["192.0.2.0/24"]},
                {"type":"source_ip", "values":["198.51.100.0/24"]}
            ]})
        );
        assert_eq!(
            parsed.content["route"]["rules"][2]["condition"],
            json!({"type":"and", "items":[
                {"type":"port", "values":["80-443", 53]},
                {"type":"source_port", "values":["80-443"]}
            ]})
        );
        crate::configuration::native_validation::validate_text(&parsed.content.to_string())
            .unwrap();
    }

    #[test]
    fn nested_logic_failure_reports_closed_child_path_and_condition() {
        let cases = [
            (
                "OR,((DOMAIN,a),(AND,((DOMAIN,b),(USER-AGENT,PRIVATE-agent)))),A",
                "rule_kind",
                json!([2, 2]),
                "user_agent",
                None,
            ),
            (
                "AND,((DOMAIN,a),(GEOIP,CN,src)),A",
                "rule_option",
                json!([2]),
                "geoip",
                Some("src"),
            ),
            (
                "AND,((DOMAIN,a),(NOT,((PRIVATE,b)))),A",
                "rule_kind",
                json!([2, 1]),
                "other",
                None,
            ),
            (
                "AND,((DOMAIN,a),(DOMAIN-REGEX,^example$)),A",
                "rule_kind",
                json!([2]),
                "domain_regex",
                None,
            ),
        ];
        for (case, reason, path, condition, option) in cases {
            let plain = format!("{NODE}\n{GROUPS}\n{PROVIDERS}\nrules: ['{case}', 'MATCH,B']");
            let error = parse_remote_content(&plain, Auto).unwrap_err();
            assert!(!error.message.contains("PRIVATE"), "{case}: {error:?}");
            let detail = error.details.clone().unwrap();
            assert_eq!(detail["category"], "logical");
            assert_eq!(detail["path"], path);
            assert_eq!(detail["condition"], condition);
            assert_eq!(
                detail.get("option").cloned(),
                option.map(|value| json!(value))
            );
            safe(error, reason);
        }
    }

    #[test]
    fn no_resolve_is_local_to_each_ip_condition() {
        let rules = "rules:
  - IP-CIDR,192.0.2.0/24,DIRECT,no-resolve
  - PROCESS-NAME,Agent Helper.exe,B
  - IP-CIDR6,2001:db8::/32,A, no-resolve
  - GEOIP,CN,REJECT,no-resolve
  - IP-CIDR,198.51.100.0/24,A
  - GEOIP,JP,B
  - MATCH,B";
        let plain = format!("{NODE}\n{GROUPS}\n{rules}");
        let provider = format!("proxy-providers: {{P: {{type: http, url: 'https://example.invalid/sub'}}}}\nproxy-groups: [{{name: A, type: select, use: [P]}}, {{name: B, type: select, proxies: [A]}}]\n{rules}");
        let plan = parse_provider_source(&provider, Auto).unwrap().unwrap();
        let expected = json!({
            "rules": [
                {"condition": {"type":"ip", "values":["192.0.2.0/24"], "no_resolve":true}, "action":{"type":"route", "outbound":"direct"}},
                {"condition": {"type":"clash_process_name", "values":["Agent Helper.exe"]}, "action":{"type":"route", "outbound":"B"}},
                {"condition": {"type":"ip", "values":["2001:db8::/32"], "no_resolve":true}, "action":{"type":"route", "outbound":"A"}},
                {"condition": {"type":"geoip", "values":["CN"], "no_resolve":true}, "action":{"type":"route", "outbound":"block"}},
                {"condition": {"type":"ip", "values":["198.51.100.0/24"]}, "action":{"type":"route", "outbound":"A"}},
                {"condition": {"type":"geoip", "values":["JP"]}, "action":{"type":"route", "outbound":"B"}}
            ],
            "rule_sets": [],
            "final": {"type":"route", "outbound":"B"}
        });
        for parsed in [
            parse_subscription_content(&plain, ClashYaml).unwrap(),
            parse_remote_content(&plain, Auto).unwrap(),
            parse_remote_content(&general_purpose::STANDARD.encode(&plain), Auto).unwrap(),
            plan.resolve(vec![("P".into(), NODE.into())], true).unwrap(),
        ] {
            assert_eq!(parsed.content["route"], expected);
        }
    }

    #[test]
    fn remote_switch_precedes_conversion_and_keeps_final() {
        for (rule, reason) in [
            ("IP-CIDR,192.0.2.0/24,A,", "rule_option"),
            ("IP-CIDR6,::/0,A,PRIVATE", "rule_option"),
            ("GEOIP,CN,A,no-resolve,no-resolve", "rule_arity"),
            ("GEOIP,CN,no-resolve,A", "rule_option"),
            ("GEOIP,CN,PRIVATE,no-resolve", "rule_target_missing"),
            ("DOMAIN,x,A,no-resolve", "rule_option"),
            ("PROCESS-NAME, ,A", "rule_kind"),
            ("PROCESS-NAME,PRIVATE,A,no-resolve", "rule_option"),
            ("PROCESS-NAME,PRIVATE,A,src,extra", "rule_arity"),
            ("RULE-SET,PRIVATE,A,src", "rule_option"),
            ("RULE-SET,PRIVATE,A,no-resolve,extra", "rule_arity"),
            ("DOMAIN,PRIVATE,A,src", "rule_option"),
            ("DOMAIN,PRIVATE,A,src,extra", "rule_arity"),
            ("PRIVATE,x,A", "rule_kind"),
            ("DOMAIN,x,PRIVATE", "rule_target_missing"),
            ("DOMAIN,x,", "rule_target_missing"),
            ("RULE-SET,PRIVATE,A", "rule_provider"),
        ] {
            let plain = format!("{NODE}\n{GROUPS}\nrules: ['{rule}', 'MATCH,B']");
            for text in [plain.clone(), general_purpose::STANDARD.encode(&plain)] {
                for format in [Auto, ClashYaml] {
                    let error = parse_remote_content(&text, format).unwrap_err();
                    assert_eq!(error.details.as_ref().unwrap()["index"], 1);
                    safe(error, reason);
                    let parsed = parse_remote_content_with_options(&text, format, false).unwrap();
                    assert_eq!(parsed.node_count, 1);
                    assert_eq!(
                        parsed.content["outbound_groups"][1]["outbounds"],
                        json!(["A"])
                    );
                    assert_eq!(parsed.content["route"]["final"]["outbound"], "B");
                    assert_eq!(parsed.content["route"]["rules"], json!([]));
                    assert_eq!(parsed.content["route"]["rule_sets"], json!([]));
                    assert!(parsed.remote_rule_sets.is_empty());
                    let caps = inspect_capabilities(Some(&parsed.content));
                    assert!(!caps.has_route_rules && !caps.has_rule_sets);
                }
            }
        }
    }

    #[test]
    fn strict_rule_set_and_order() {
        let text = format!("{NODE}\n{GROUPS}\nrule-providers: {{R: {{type: http, url: 'https://example.invalid/rules'}}}}\nrules: ['DOMAIN-SUFFIX,x,A', 'RULE-SET,R,B', 'MATCH,REJECT']");
        let plain = text.replace("type: http", "type: http, format: text");
        let parsed = parse_remote_content(&plain, ClashYaml).unwrap();
        assert_eq!(parsed.remote_rule_sets[0].format, "clash-auto-text");
        for unsupported in ["mrs", "null", "unknown"] {
            let invalid = plain.replace("format: text", &format!("format: {unsupported}"));
            safe(
                parse_remote_content(&invalid, ClashYaml).unwrap_err(),
                "rule_provider",
            );
        }
        for preserve in [true, false] {
            let parsed = parse_remote_content_with_options(&text, Auto, preserve).unwrap();
            let route = &parsed.content["route"];
            assert_eq!(route["final"]["outbound"], "block");
            assert_eq!(parsed.remote_rule_sets.len(), usize::from(preserve));
            if preserve {
                assert_eq!(parsed.remote_rule_sets[0].tag, "R");
                assert_eq!(parsed.remote_rule_sets[0].format, "clash-auto-auto");
                assert_eq!(route["rules"][0]["action"]["outbound"], "A");
                assert_eq!(route["rules"][1]["condition"]["tag"], "R");
                assert_eq!(route["rules"][1]["action"]["outbound"], "B");
            } else {
                assert_eq!(route["rules"], json!([]));
            }
        }
    }

    #[test]
    fn rule_provider_behaviors_and_formats_preserve_declared_semantics() {
        let rules = "rules: ['DOMAIN-SUFFIX,keep.example,A', 'RULE-SET,R,B', 'MATCH,A']";
        for (decl, token) in [
            ("{type: http, url: 'https://example.invalid/r'}", "clash-auto-auto"),
            (
                "{type: http, behavior: domain, url: 'https://example.invalid/r'}",
                "clash-domain-auto",
            ),
            (
                "{type: http, behavior: domain, format: yaml, url: 'https://example.invalid/r'}",
                "clash-domain-yaml",
            ),
            (
                "{type: http, behavior: domain, format: text, url: 'https://example.invalid/r'}",
                "clash-domain-text",
            ),
            (
                "{type: http, behavior: domain, format: domain-set, url: 'https://example.invalid/r'}",
                "clash-domain-domain-set",
            ),
            (
                "{type: http, format: domain-set, url: 'https://example.invalid/r'}",
                "clash-domain-domain-set",
            ),
            (
                "{type: http, behavior: ipcidr, format: mrs, url: 'https://example.invalid/r'}",
                "clash-ipcidr-mrs",
            ),
            (
                "{type: http, behavior: ipcidr, format: yaml, url: 'https://example.invalid/r'}",
                "clash-ipcidr-yaml",
            ),
            (
                "{type: http, behavior: ipcidr, format: text, url: 'https://example.invalid/r'}",
                "clash-ipcidr-text",
            ),
            (
                "{type: http, behavior: ipcidr, url: 'https://example.invalid/r'}",
                "clash-ipcidr-auto",
            ),
            (
                "{type: http, behavior: classical, format: yaml, url: 'https://example.invalid/r'}",
                "clash-classical-yaml",
            ),
            (
                "{type: http, behavior: classical, format: text, url: 'https://example.invalid/r'}",
                "clash-classical-text",
            ),
            (
                "{type: http, behavior: classical, url: 'https://example.invalid/r'}",
                "clash-classical-auto",
            ),
            (
                "{type: http, behavior: domain, format: domain-set, url: 'https://example.invalid/r'}",
                "clash-domain-domain-set",
            ),
        ] {
            let plain = format!(
                "{NODE}\n{GROUPS}\nrule-providers: {{R: {decl}}}\n{rules}"
            );
            let parsed = parse_remote_content(&plain, ClashYaml).unwrap();
            assert_eq!(parsed.remote_rule_sets[0].format, token, "{decl}");
            assert_eq!(
                parsed.content["route"]["rules"][1]["condition"],
                json!({"type":"rule_set", "tag":"R"}),
                "{decl}"
            );
            assert_eq!(
                parsed.content["route"]["rules"][1]["action"]["outbound"],
                "B"
            );
            assert_eq!(parsed.content["route"]["final"]["outbound"], "A");
            let marked = plain.replace("RULE-SET,R,B", "RULE-SET,R,B,no-resolve");
            let marked = parse_remote_content(&marked, ClashYaml).unwrap();
            assert_eq!(
                marked.content["route"]["rules"][1]["condition"],
                json!({"type":"rule_set", "tag":"R", "no_resolve":true}),
                "{decl}"
            );
            assert_eq!(
                marked.content["route"]["rules"][1]["action"]["outbound"],
                "B"
            );
        }
        for (decl, reason) in [
            (
                "{type: http, behavior: PRIVATE, url: 'https://example.invalid/r'}",
                "rule_provider_behavior",
            ),
            (
                "{type: http, behavior: [domain], url: 'https://example.invalid/r'}",
                "rule_provider_behavior",
            ),
            (
                "{type: http, behavior: classical, format: domain-set, url: 'https://example.invalid/r'}",
                "rule_provider_format",
            ),
            (
                "{type: http, behavior: ipcidr, format: domain-set, url: 'https://example.invalid/r'}",
                "rule_provider_format",
            ),
            (
                "{type: http, format: mrs, url: 'https://example.invalid/r'}",
                "rule_provider_format",
            ),
            (
                "{type: http, format: PRIVATE, url: 'https://example.invalid/r'}",
                "rule_provider_format",
            ),
            (
                "{type: http, format: [yaml], url: 'https://example.invalid/r'}",
                "rule_provider_format",
            ),
        ] {
            let plain = format!(
                "{NODE}\n{GROUPS}\nrule-providers: {{R: {decl}}}\n{rules}"
            );
            let error = parse_remote_content(&plain, ClashYaml).unwrap_err();
            assert!(!error.message.contains("PRIVATE"), "{decl}: {error:?}");
            safe(error, reason);
        }
    }

    #[test]
    fn declaration_diagnostic_classifies_only_format_failures() {
        for (behavior, class) in [
            ("", "omitted_or_empty"),
            ("behavior: '  ',", "omitted_or_empty"),
            ("behavior: Domain,", "domain"),
            ("behavior: IPCIDR,", "ipcidr"),
            ("behavior: classical,", "classical"),
        ] {
            for (format, category) in [
                ("' Mrs '", "declared_mrs"),
                ("PRIVATE", "unknown_token"),
                ("[PRIVATE]", "non_string"),
                ("null", "non_string"),
                ("domain-set", "declared_domain_set"),
            ] {
                let input = format!("{NODE}\n{GROUPS}\nrule-providers: {{R: {{{behavior} format: {format}, url: 'https://example.invalid/PRIVATE'}}}}\nrules: ['DOMAIN,a.invalid,A','RULE-SET,R,B','RULE-SET,R,A','MATCH,B']");
                let result = parse_remote_content(&input, ClashYaml);
                if category == "declared_mrs" && matches!(class, "domain" | "ipcidr") {
                    let parsed = result.unwrap();
                    assert_eq!(
                        parsed.remote_rule_sets[0].format,
                        format!("clash-{class}-mrs")
                    );
                    continue;
                }
                if format == "domain-set" && matches!(class, "domain" | "omitted_or_empty") {
                    assert!(result.is_ok());
                    continue;
                }
                let error = result.unwrap_err();
                assert_eq!(
                    error.details,
                    Some(json!({
                        "source":"main", "kind":"rule_provider_format", "index":2,
                        "declaration":{"stage":"declaration", "behavior_class":class, "format_class":category}
                    }))
                );
                safe(error, "rule_provider_format");
            }
        }
    }

    #[test]
    fn rule_provider_references_follow_rule_order_and_validate_after_rules() {
        let providers = "rule-providers: {Z: {type: http, behavior: bad, url: 'https://example.invalid/z'}, A: {type: http, format: bad, url: 'https://example.invalid/a'}}";
        let rules = "rules: ['RULE-SET,Z,B', 'RULE-SET,A,B', 'MATCH,A']";
        let plain = format!("{NODE}\n{GROUPS}\n{providers}\n{rules}");
        let error = parse_remote_content(&plain, ClashYaml).unwrap_err();
        let detail = error.details.clone().unwrap();
        assert_eq!(detail["kind"], "rule_provider_behavior");
        assert_eq!(detail["index"], 1);
        safe(error, "rule_provider_behavior");

        let rules = "rules: ['RULE-SET,Z,B', 'DOMAIN,x,PRIVATE', 'MATCH,A']";
        let plain = format!("{NODE}\n{GROUPS}\n{providers}\n{rules}");
        let error = parse_remote_content(&plain, ClashYaml).unwrap_err();
        let detail = error.details.clone().unwrap();
        assert_eq!(detail["kind"], "rule_target_missing");
        assert_eq!(detail["index"], 2);
        safe(error, "rule_target_missing");
    }

    #[test]
    fn final_is_never_silently_replaced() {
        for preserve in [true, false] {
            let parse = |s: &str| parse_remote_content_with_options(s, Auto, preserve);
            for (suffix, expected) in [("", "direct"), (GROUPS, "A"), ("rules: ['MATCH,N']", "N")] {
                assert_eq!(
                    parse(&format!("{NODE}\n{suffix}")).unwrap().content["route"]["final"]
                        ["outbound"],
                    expected
                );
            }
            for (rules, reason) in [
                ("'MATCH,PRIVATE'", "rule_target_missing"),
                ("'MATCH,REJECT-DROP'", "rule_target_missing"),
                ("'MATCH,A', 'DOMAIN,x,A'", "rule_arity"),
                ("'MATCH,A,PRIVATE'", "rule_arity"),
            ] {
                safe(
                    parse(&format!("{NODE}\n{GROUPS}\nrules: [{rules}]")).unwrap_err(),
                    reason,
                );
            }
            let pruned = format!("{NODE}\nproxy-groups: [{{name: A, proxies: [N]}}, {{name: PRIVATE, proxies: [missing]}}, {{name: C, proxies: [PRIVATE]}}]");
            for name in ["PRIVATE", "C"] {
                safe(
                    parse(&format!("{pruned}\nrules: ['MATCH,{name}']")).unwrap_err(),
                    "rule_target_group_pruned",
                );
            }
        }
    }

    #[test]
    fn safe_stages_and_mixed_nodes() {
        for (input, reason) in [
            ("proxies: [PRIVATE".to_string(), "yaml_syntax"),
            (
                format!("{NODE}\nproxy-groups: [{{name: PRIVATE, filter: '[PRIVATE'}}]"),
                "group_filter",
            ),
            (
                NODE.replace("port: 443", "port: 443, dialer-proxy: PRIVATE"),
                "relay",
            ),
            (
                "proxies: [{name: PRIVATE, type: unknown}]".to_string(),
                "no_usable_nodes",
            ),
        ] {
            for text in [input.clone(), general_purpose::STANDARD.encode(&input)] {
                for format in [Auto, ClashYaml] {
                    safe(parse_remote_content(&text, format).unwrap_err(), reason);
                }
            }
        }
        let mixed = NODE.replace("]", ", {name: PRIVATE, type: unknown}, {name: N, type: socks5, server: example.invalid, port: 444}]");
        let parsed = parse_remote_content(&format!("{mixed}\n{GROUPS}"), Auto).unwrap();
        assert_eq!(parsed.node_count, 1);
        assert_eq!(
            parsed.content["outbound_groups"][0]["outbounds"],
            json!(["N"])
        );
    }

    #[test]
    fn group_expansion_and_regex_budgets_are_inclusive() {
        use crate::services::proxy_config::subscription_options as limits;
        let cap = limits::MAX_CLASH_GROUP_EXPANSION;
        let total = limits::MAX_CLASH_TOTAL_GROUP_EXPANSIONS;
        let tags: Vec<_> = (0..=cap).map(|i| format!("N{i}")).collect();
        let known = tags.iter().cloned().collect();
        let expand = |count, mut expanded, filter: &str, steps: &mut usize| {
            providers::convert_clash_proxy_group(
                &json!({"name": "A", "include-all": true, "filter": filter}),
                providers::GroupTargets {
                    known: &known,
                    group_index: 1,
                    problem: &mut None,
                },
                &Default::default(),
                &tags[..count],
                steps,
                &mut expanded,
            )
        };
        let mut steps = limits::MAX_CLASH_REGEX_STEPS_TOTAL;
        let full = expand(cap, total - cap, "", &mut steps).unwrap().unwrap();
        assert_eq!(full["outbounds"].as_array().unwrap().len(), cap);
        assert!(expand(cap + 1, 0, "", &mut steps).is_err());
        assert!(expand(1, total, "", &mut steps).is_err());
        expand(1, 0, "^N", &mut steps).unwrap();
        let cost = limits::MAX_CLASH_REGEX_STEPS_TOTAL - steps;
        assert!(cost > 0);
        let mut exact = cost;
        expand(1, 0, "^N", &mut exact).unwrap();
        assert_eq!(exact, 0);
        let mut short = cost - 1;
        assert!(expand(1, 0, "^N", &mut short).is_err());
    }

    #[test]
    fn provider_stage_does_not_require_a_provider_download() {
        let plain = format!(
            "{NODE}\n{GROUPS}\nrules: ['DOMAIN,x,A', 'IP-CIDR,192.0.2.0/24,A,PRIVATE', 'MATCH,B']"
        );
        assert!(parse_provider_source(&plain, Auto).unwrap().is_none());
        let ordinary = parse_remote_content(&plain, Auto).unwrap_err();
        assert!(!ordinary.message.contains("provider /"));
        safe(ordinary, "rule_option，第 2 条规则");
        let input = format!("proxy-providers: {{}}\n{plain}");
        let plan = parse_provider_source(&input, Auto).unwrap().unwrap();
        assert_eq!(plan.requests().count(), 0);
        safe(
            plan.resolve(vec![], true).unwrap_err(),
            "provider / rule_option，第 2 条规则",
        );
    }

    #[test]
    fn provider_default_resolves_nodes_groups_and_rules() {
        let source = "proxy-providers: {PRIVATE: {type: http, url: 'https://example.invalid/sub', prefix: 'P-', filter: '^N'}}\nproxy-groups: [{name: A, type: url-test, use: [PRIVATE], tolerance: 80}, {name: B, type: select, proxies: [A]}]\nrules: ['DOMAIN,x,A', 'MATCH,B']";
        let body = NODE.replace("]", ", {name: PRIVATE, type: unknown}, {name: N, type: socks5, server: example.invalid, port: 444}, {name: X, type: socks5, server: example.invalid, port: 445}]");
        for text in [source.to_owned(), general_purpose::STANDARD.encode(source)] {
            let resolve = |payload: &str| {
                let plan = parse_provider_source(&text, Auto).unwrap().unwrap();
                assert_eq!(plan.requests().count(), 1);
                plan.resolve(vec![("PRIVATE".into(), payload.into())], true)
            };
            for payload in [body.clone(), general_purpose::STANDARD.encode(&body)] {
                let parsed = resolve(&payload).unwrap();
                assert_eq!(parsed.node_count, 1);
                let groups = &parsed.content["outbound_groups"];
                assert_eq!(groups[0]["outbounds"], json!(["P-N"]));
                assert_eq!(groups[0]["tolerance_ms"], 80);
                assert_eq!(groups[1]["outbounds"], json!(["A"]));
                assert_eq!(
                    parsed.content["route"]["rules"][0]["action"]["outbound"],
                    "A"
                );
                assert_eq!(parsed.content["route"]["final"]["outbound"], "B");
            }
            safe(
                resolve("proxies: [{name: PRIVATE, type: unknown}]").unwrap_err(),
                "no_usable_nodes",
            );
            safe(
                resolve(&NODE.replace("name: N", "name: X")).unwrap_err(),
                "no_usable_nodes",
            );
            safe(resolve("proxies: [PRIVATE").unwrap_err(), "proxy_provider");
        }
    }

    #[test]
    fn rule_set_option_error_adds_only_closed_classification() {
        for (value, expected) in [
            ("src", "src"),
            ("", "empty"),
            ("PRIVATE-option", "other"),
            ("NO-RESOLVE", "other"),
        ] {
            let plain =
                format!("{NODE}\n{GROUPS}\nrules: ['RULE-SET,PRIVATE,A,{value}', 'MATCH,B']");
            let error = parse_remote_content(&plain, Auto).unwrap_err();
            let detail = error.details.clone().unwrap();
            assert_eq!(detail["source"], "rule");
            assert_eq!(detail["kind"], "rule_option");
            assert_eq!(detail["index"], 1);
            assert_eq!(detail["category"], "rule_set");
            assert_eq!(detail["fields"], 4);
            assert_eq!(detail["option"], expected);
            assert!(!detail.to_string().contains("PRIVATE"));
            safe(error, "rule_option");
        }
        let plain = format!("{NODE}\n{GROUPS}\nrules: ['DOMAIN,x,A,no-resolve', 'MATCH,B']");
        let error = parse_remote_content(&plain, Auto).unwrap_err();
        let detail = error.details.clone().unwrap();
        assert_eq!(detail["kind"], "rule_option");
        assert!(detail.get("option").is_none());
        safe(error, "rule_option");
        let old = json!({
            "source": "rule", "kind": "rule_option", "index": 5,
            "category": "rule_set", "fields": 4
        });
        let parsed: SubscriptionDiagnostic = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(json!(parsed), old);
        for (option, expected) in [
            (RuleOptionKind::NoResolve, "no_resolve"),
            (RuleOptionKind::Src, "src"),
            (RuleOptionKind::Empty, "empty"),
            (RuleOptionKind::Other, "other"),
        ] {
            assert_eq!(serde_json::to_value(option).unwrap(), json!(expected));
        }
    }

    #[test]
    fn rule_set_no_resolve_preserves_rule_reference_and_mapping() {
        let providers = "rule-providers: {R: {type: http, url: 'https://example.invalid/rules'}}";
        let rules = "rules:
  - DOMAIN-SUFFIX,keep.example,A
  - RULE-SET,R,B,no-resolve
  - IP-CIDR,192.0.2.0/24,A,no-resolve
  - MATCH,B";
        let plain = format!("{NODE}\n{GROUPS}\n{providers}\n{rules}");
        let provider = format!(
            "proxy-providers: {{P: {{type: http, url: 'https://example.invalid/sub'}}}}\nproxy-groups: [{{name: A, type: select, use: [P]}}, {{name: B, type: select, proxies: [A]}}]\n{providers}\n{rules}"
        );
        let plan = parse_provider_source(&provider, Auto).unwrap().unwrap();
        let expected_rules = json!([
            {"condition": {"type":"domain", "values":["keep.example"]}, "action":{"type":"route", "outbound":"A"}},
            {"condition": {"type":"rule_set", "tag":"R", "no_resolve":true}, "action":{"type":"route", "outbound":"B"}},
            {"condition": {"type":"ip", "values":["192.0.2.0/24"], "no_resolve":true}, "action":{"type":"route", "outbound":"A"}}
        ]);
        for parsed in [
            parse_subscription_content(&plain, ClashYaml).unwrap(),
            parse_remote_content(&plain, Auto).unwrap(),
            parse_remote_content(&general_purpose::STANDARD.encode(&plain), Auto).unwrap(),
            plan.resolve(vec![("P".into(), NODE.into())], true).unwrap(),
        ] {
            assert_eq!(parsed.content["route"]["rules"], expected_rules);
            assert_eq!(parsed.content["route"]["final"]["outbound"], "B");
            assert_eq!(parsed.remote_rule_sets.len(), 1);
            assert_eq!(parsed.remote_rule_sets[0].tag, "R");
            assert_eq!(parsed.content["route"]["rule_sets"], json!([]));
        }
        let unmarked = plain.replace("RULE-SET,R,B,no-resolve", "RULE-SET,R,B");
        let parsed = parse_remote_content(&unmarked, Auto).unwrap();
        assert_eq!(
            parsed.content["route"]["rules"][1]["condition"],
            json!({"type":"rule_set", "tag":"R"})
        );
        let skipped = parse_remote_content_with_options(&plain, Auto, false).unwrap();
        assert_eq!(skipped.content["route"]["rules"], json!([]));
        assert_eq!(skipped.content["route"]["final"]["outbound"], "B");
        assert!(skipped.remote_rule_sets.is_empty());
    }

    #[test]
    fn provider_retains_its_no_rules_default() {
        let text = "proxy-providers: {PRIVATE: {type: http, url: 'https://example.invalid/sub'}}\nproxy-groups: [{name: A, use: [PRIVATE]}]\nrules: ['DOMAIN,x,A,src', 'MATCH,REJECT']";
        let resolve = |body: &str, preserve| {
            parse_provider_source(text, Auto)
                .unwrap()
                .unwrap()
                .resolve(vec![("PRIVATE".into(), body.into())], preserve)
        };
        safe(resolve(NODE, true).unwrap_err(), "rule_option");
        safe(resolve("PRIVATE", false).unwrap_err(), "proxy_provider");
        let parsed = resolve(NODE, false).unwrap();
        assert_eq!(parsed.node_count, 1);
        assert_eq!(parsed.content["route"]["final"]["outbound"], "A");
        assert_eq!(parsed.content["route"]["rules"], json!([]));
    }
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
