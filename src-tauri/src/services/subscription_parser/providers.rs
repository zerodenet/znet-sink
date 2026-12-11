//! Pure, budgeted provider parsing and group expansion. The proxy-config
//! service owns all network I/O and durable publication.
use super::{
    convert_clash_proxy, decode_base64, is_base64_budget_exceeded_error, normalize_outbound_ref,
    string_field, uri_list, ConvertedClashProxy,
};
use crate::errors::{AppError, AppResult};
use crate::services::proxy_config::subscription_options as advanced;
use serde_json::{json, Map, Value};

const MAX_CLASH_PROXY_PROVIDERS: usize = 16;

pub(super) struct ClashProxyProvider {
    pub(super) name: String,
    pub(super) url: String,
    prefix: Option<String>,
    filter: Option<String>,
    exclude_filter: Option<String>,
}

fn valid_http_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

fn convert_clash_proxy_entry(raw: &Value) -> Option<ConvertedClashProxy> {
    let outbound = convert_clash_proxy(raw)?;
    let tag = outbound.get("tag")?.as_str()?.to_owned();
    let dialer_proxy = raw
        .as_object()
        .and_then(|p| string_field(p, "dialer-proxy"));
    Some(ConvertedClashProxy {
        tag,
        outbound,
        dialer_proxy,
    })
}

pub(super) fn extract_clash_proxy_providers(
    root: &Map<String, Value>,
) -> AppResult<Vec<ClashProxyProvider>> {
    let Some(providers) = root.get("proxy-providers").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut extracted = Vec::new();
    for (name, raw_provider) in providers {
        if extracted.len() >= MAX_CLASH_PROXY_PROVIDERS {
            warn_skipped_clash_proxy_provider(
                name,
                &format!("exceeded maximum proxy-providers limit ({MAX_CLASH_PROXY_PROVIDERS})"),
            );
            continue;
        }
        let Some(provider) = raw_provider.as_object() else {
            warn_skipped_clash_proxy_provider(name, "provider definition is not an object");
            continue;
        };
        let provider_type = string_field(provider, "type")
            .unwrap_or_else(|| "http".to_string())
            .to_ascii_lowercase();
        if provider_type != "http" {
            warn_skipped_clash_proxy_provider(
                name,
                &format!("unsupported provider type '{provider_type}'"),
            );
            continue;
        }
        let Some(url) = string_field(provider, "url") else {
            warn_skipped_clash_proxy_provider(name, "provider URL is missing");
            continue;
        };
        if !valid_http_url(&url) {
            warn_skipped_clash_proxy_provider(name, "provider URL is not a valid http(s) URL");
            continue;
        }
        let override_obj = provider.get("override").and_then(Value::as_object);
        let prefix = raw_non_empty_string_field(provider, "prefix")
            .or_else(|| {
                override_obj.and_then(|o| raw_non_empty_string_field(o, "additional-prefix"))
            })
            .or_else(|| {
                override_obj.and_then(|o| raw_non_empty_string_field(o, "additional_prefix"))
            });
        let filter = optional_string_filter_field(provider, "proxy-provider", name, &["filter"])?;
        let exclude_filter = optional_string_filter_field(
            provider,
            "proxy-provider",
            name,
            &["exclude-filter", "exclude_filter"],
        )?;
        extracted.push(ClashProxyProvider {
            name: name.to_string(),
            url,
            prefix,
            filter,
            exclude_filter,
        });
    }
    Ok(extracted)
}

fn warn_skipped_clash_proxy_provider(name: &str, reason: &str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.proxy_provider.definition_skipped",
        Some(json!({
            "providerName": name,
            "reason": reason,
        })),
    );
}

fn raw_non_empty_string_field(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn compile_optional_clash_regex(
    scope: &str,
    owner: &str,
    field: &str,
    pattern: Option<&str>,
) -> AppResult<Option<advanced::ClashRegex>> {
    let Some(pattern) = pattern.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    match advanced::ClashRegex::compile(pattern) {
        Ok(compiled) => Ok(Some(compiled)),
        Err(error) => {
            crate::services::file_logger::emit(
                "warn",
                "subscription",
                "subscription.clash_filter.invalid_regex",
                Some(json!({
                    "scope": scope,
                    "owner": owner,
                    "field": field,
                    "reason": error.message,
                })),
            );
            Err(AppError::invalid_argument(format!(
                "{scope} '{owner}' 的 {field} 正则不受支持或无效：{}",
                error.message
            )))
        }
    }
}

const MAX_CLASH_PROVIDER_PROXIES: usize = 8_192;

pub(super) fn apply_proxy_provider_filters_and_prefix(
    provider: &ClashProxyProvider,
    proxies: Vec<ConvertedClashProxy>,
    total_regex_steps: &mut usize,
) -> AppResult<Vec<ConvertedClashProxy>> {
    if proxies.len() > MAX_CLASH_PROVIDER_PROXIES {
        return Err(AppError::invalid_argument(format!(
            "proxy-provider '{}' 节点数超出安全上限（上限 {MAX_CLASH_PROVIDER_PROXIES}）",
            provider.name
        )));
    }
    let include_re = compile_optional_clash_regex(
        "proxy-provider",
        &provider.name,
        "filter",
        provider.filter.as_deref(),
    )?;
    let exclude_re = compile_optional_clash_regex(
        "proxy-provider",
        &provider.name,
        "exclude-filter",
        provider.exclude_filter.as_deref(),
    )?;
    let prefix = provider.prefix.as_deref().unwrap_or("");
    let mut output = Vec::with_capacity(proxies.len());
    for mut node in proxies {
        if node.tag.chars().count() > advanced::MAX_CLASH_REGEX_INPUT_CHARS {
            return Err(AppError::invalid_argument(format!(
                "proxy-provider '{}' 包含超长节点名（上限 {} 字符）",
                provider.name,
                advanced::MAX_CLASH_REGEX_INPUT_CHARS
            )));
        }
        if let Some(re) = &include_re {
            if !re.is_match_with_budget(&node.tag, total_regex_steps)? {
                continue;
            }
        }
        if let Some(re) = &exclude_re {
            if re.is_match_with_budget(&node.tag, total_regex_steps)? {
                continue;
            }
        }
        if !prefix.is_empty() {
            let prefixed = format!("{prefix}{}", node.tag);
            if prefixed.chars().count() > advanced::MAX_CLASH_REGEX_INPUT_CHARS {
                return Err(AppError::invalid_argument(format!(
                    "proxy-provider '{}' 添加前缀后节点名超长（上限 {} 字符）",
                    provider.name,
                    advanced::MAX_CLASH_REGEX_INPUT_CHARS
                )));
            }
            if let Some(obj) = node.outbound.as_object_mut() {
                obj.insert("tag".to_string(), Value::String(prefixed.clone()));
            }
            node.tag = prefixed;
        }
        output.push(node);
    }
    Ok(output)
}

pub(super) fn parse_clash_proxy_provider_payload(
    content: &str,
) -> AppResult<Vec<ConvertedClashProxy>> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "proxy-provider response must not be empty",
        ));
    }

    // 1. Raw Clash YAML (`proxies:` mapping or top-level YAML sequence of proxy objects).
    if let Some(nodes) = try_parse_clash_yaml_proxy_list(trimmed) {
        return Ok(nodes);
    }

    // 2. Base64-encoded Clash YAML.
    match decode_base64(trimmed) {
        Ok(decoded_bytes) => {
            if let Ok(decoded_text) = String::from_utf8(decoded_bytes) {
                if let Some(nodes) = try_parse_clash_yaml_proxy_list(decoded_text.trim()) {
                    return Ok(nodes);
                }
            }
        }
        Err(error) if is_base64_budget_exceeded_error(&error) => return Err(error),
        Err(_) => {}
    }

    // 3. Base64-encoded URI list (e.g., edgetunnel `&b64`).
    if let Some(decoded_uri_text) = uri_list::decode_base64_uri_list_text(trimmed)? {
        let outbounds = uri_list::parse_raw_uri_list_outbounds(&decoded_uri_text)?;
        return Ok(outbounds
            .into_iter()
            .filter_map(converted_proxy_from_zero_outbound)
            .collect());
    }

    // 4. Plaintext URI list.
    if uri_list::looks_like_uri_list_text(trimmed) {
        let outbounds = uri_list::parse_raw_uri_list_outbounds(trimmed)?;
        return Ok(outbounds
            .into_iter()
            .filter_map(converted_proxy_from_zero_outbound)
            .collect());
    }

    Err(AppError::invalid_argument(
        "proxy-provider content did not match Clash YAML or URI list format",
    ))
}

fn try_parse_clash_yaml_proxy_list(raw: &str) -> Option<Vec<ConvertedClashProxy>> {
    let yaml: Value = serde_yaml::from_str(raw).ok()?;
    let items = yaml
        .as_object()
        .and_then(|obj| obj.get("proxies"))
        .and_then(Value::as_array)
        .or_else(|| yaml.as_array())?;
    let converted: Vec<ConvertedClashProxy> =
        items.iter().filter_map(convert_clash_proxy_entry).collect();
    if converted.is_empty() {
        None
    } else {
        Some(converted)
    }
}

fn converted_proxy_from_zero_outbound(outbound: Value) -> Option<ConvertedClashProxy> {
    let tag = outbound.get("tag").and_then(Value::as_str)?.to_string();
    Some(ConvertedClashProxy {
        tag,
        outbound,
        dialer_proxy: None,
    })
}

pub(super) fn convert_clash_proxy_group(
    group: &Value,
    known_tags: &std::collections::BTreeSet<String>,
    provider_tags: &std::collections::BTreeMap<String, Vec<String>>,
    inline_proxy_tags: &[String],
    all_provider_proxy_tags: &[String],
    total_regex_steps: &mut usize,
    total_group_expansions: &mut usize,
) -> AppResult<Option<Value>> {
    let Some(source) = group.as_object() else {
        return Ok(None);
    };
    let Some(tag) = string_field(source, "name") else {
        return Ok(None);
    };
    let group_type = string_field(source, "type")
        .unwrap_or_else(|| "select".to_string())
        .to_ascii_lowercase();

    let raw_filter = optional_string_filter_field(source, "proxy-group", &tag, &["filter"])?;
    let raw_exclude_filter = optional_string_filter_field(
        source,
        "proxy-group",
        &tag,
        &["exclude-filter", "exclude_filter"],
    )?;
    let include_re =
        compile_optional_clash_regex("proxy-group", &tag, "filter", raw_filter.as_deref())?;
    let exclude_re = compile_optional_clash_regex(
        "proxy-group",
        &tag,
        "exclude-filter",
        raw_exclude_filter.as_deref(),
    )?;
    let mut group_regex_steps = (*total_regex_steps).min(advanced::MAX_CLASH_REGEX_STEPS_PER_GROUP);
    let mut group_expansions = 0usize;

    let mut members: Vec<Value> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();

    if let Some(proxies) = source.get("proxies").and_then(Value::as_array) {
        for raw_member in proxies.iter().filter_map(Value::as_str) {
            if let Some(normalized) = normalize_outbound_ref(raw_member, known_tags) {
                if seen.insert(normalized.clone()) {
                    members.push(Value::String(normalized));
                }
            }
        }
    }

    let mut consider_candidate = |node_tag: &str| -> AppResult<()> {
        if seen.contains(node_tag) || !known_tags.contains(node_tag) {
            return Ok(());
        }
        group_expansions += 1;
        *total_group_expansions += 1;
        if group_expansions > advanced::MAX_CLASH_GROUP_EXPANSION
            || *total_group_expansions > advanced::MAX_CLASH_TOTAL_GROUP_EXPANSIONS
        {
            return Err(AppError::invalid_argument(
                "Clash 代理组节点展开数量超出安全上限，已拒绝此次订阅更新",
            ));
        }
        if include_re.is_some() || exclude_re.is_some() {
            let before = group_regex_steps;
            let matched = {
                let inc_ok = match &include_re {
                    Some(re) => re.is_match_with_budget(node_tag, &mut group_regex_steps)?,
                    None => true,
                };
                let exc_hit = if inc_ok {
                    match &exclude_re {
                        Some(re) => re.is_match_with_budget(node_tag, &mut group_regex_steps)?,
                        None => false,
                    }
                } else {
                    false
                };
                inc_ok && !exc_hit
            };
            let spent = before.saturating_sub(group_regex_steps);
            *total_regex_steps = total_regex_steps.saturating_sub(spent);
            if !matched {
                return Ok(());
            }
        }
        if seen.insert(node_tag.to_string()) {
            members.push(Value::String(node_tag.to_string()));
        }
        Ok(())
    };

    if let Some(use_list) = source.get("use").and_then(Value::as_array) {
        let mut seen_providers = std::collections::BTreeSet::new();
        for provider_name in use_list.iter().filter_map(Value::as_str) {
            let trimmed = provider_name.trim();
            if trimmed.is_empty() || !seen_providers.insert(trimmed) {
                continue;
            }
            if let Some(nodes) = provider_tags.get(trimmed) {
                for node_tag in nodes {
                    consider_candidate(node_tag)?;
                }
            }
        }
    }

    let include_all = source
        .get("include-all")
        .or_else(|| source.get("include_all"))
        .and_then(Value::as_bool)
        == Some(true);
    let include_all_proxies = include_all
        || source
            .get("include-all-proxies")
            .or_else(|| source.get("include_all_proxies"))
            .and_then(Value::as_bool)
            == Some(true);
    let include_all_providers = include_all
        || source
            .get("include-all-providers")
            .or_else(|| source.get("include_all_providers"))
            .and_then(Value::as_bool)
            == Some(true);

    if include_all_proxies {
        for node_tag in inline_proxy_tags {
            consider_candidate(node_tag)?;
        }
    }
    if include_all_providers {
        for node_tag in all_provider_proxy_tags {
            consider_candidate(node_tag)?;
        }
    }

    if members.is_empty() {
        return Ok(None);
    }

    let mapped_type = match group_type.as_str() {
        "url-test" => "url_test",
        "fallback" => "fallback",
        "load-balance" => "load_balance",
        "relay" => "relay",
        _ => "selector",
    };

    // Zero's `relay` group carries its chain under `proxies`; every other
    // group type uses `outbounds`. Both are populated from clash's `proxies`.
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
            if let Some(url) = string_field(source, "url") {
                if url.starts_with("http://") {
                    converted.insert("url".to_string(), Value::String(url));
                } else if let Some(rest) = url.strip_prefix("https://") {
                    converted.insert("url".to_string(), Value::String(format!("http://{rest}")));
                }
            }
            if let Some(interval) = source
                .get("interval")
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|raw| raw.trim().parse().ok()))
                })
                .filter(|secs| *secs > 0)
            {
                converted.insert("interval_seconds".to_string(), json!(interval));
            }
            if let Some(tolerance) = source.get("tolerance").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|raw| raw.trim().parse().ok()))
            }) {
                converted.insert("tolerance_ms".to_string(), json!(tolerance));
            }
        }
        "load_balance" => {
            if let Some(strategy) = string_field(source, "strategy") {
                if let Some(normalized) = normalize_clash_load_balance_strategy(&strategy) {
                    converted.insert(
                        "strategy".to_string(),
                        Value::String(normalized.to_string()),
                    );
                }
            }
        }
        _ => {}
    }

    Ok(Some(Value::Object(converted)))
}

fn normalize_clash_load_balance_strategy(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "round-robin" | "round_robin" => Some("round_robin"),
        "random" => Some("random"),
        // Zero Core's `LoadBalanceStrategy` supports `round_robin` and `random`;
        // normalize Clash's sticky/consistent-hashing strategies to `round_robin`
        // rather than emitting an invalid enum variant.
        "consistent-hashing" | "consistent_hashing" | "sticky-sessions" | "sticky_sessions" => {
            Some("round_robin")
        }
        _ => None,
    }
}

fn optional_string_filter_field(
    map: &Map<String, Value>,
    scope: &str,
    owner: &str,
    keys: &[&str],
) -> AppResult<Option<String>> {
    let mut selected: Option<String> = None;
    for &key in keys {
        let Some(value) = map.get(key) else {
            continue;
        };
        match value {
            Value::Null => {}
            Value::String(raw) => {
                let trimmed = raw.trim();
                if !trimmed.is_empty() && selected.is_none() {
                    selected = Some(trimmed.to_string());
                }
            }
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "{scope} '{owner}' 的 {key} 字段必须为字符串（不支持数组、对象、数字或布尔值），已拒绝此次订阅更新"
                )));
            }
        }
    }
    Ok(selected)
}
