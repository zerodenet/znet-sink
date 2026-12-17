//! Pure, budgeted provider parsing and group expansion. The proxy-config
//! service owns all network I/O and durable publication.
use super::inventory::InvalidNodes;
use super::{
    clash_target, decode_base64, is_base64_budget_exceeded_error, string_field, uri_list,
    ClashTarget, ConvertedClashProxy, GroupDiagnostic,
};
use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::{MainFailure, SubscriptionDiagnostic};
use crate::models::proxy_config::{NodeReason, NodeSource};
use crate::services::proxy_config::subscription_options as advanced;
use serde_json::{json, Map, Value};

pub(super) const MAX_CLASH_PROXY_PROVIDERS: usize = 16;

pub(super) struct ClashProxyProvider {
    pub(super) name: String,
    pub(super) url: String,
    pub(super) inline_payload: Option<Vec<Value>>,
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

pub(super) fn convert_entry_counted(
    raw: &Value,
    unsupported: &mut usize,
) -> Option<ConvertedClashProxy> {
    if raw
        .get("dialer-proxy")
        .is_some_and(|v| v.as_str().is_none_or(|s| s.trim().is_empty()))
    {
        return None;
    }
    let outbound = super::convert_clash_proxy_counted(raw, unsupported)?;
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

pub(super) fn provider_error(kind: MainFailure, index: Option<usize>) -> AppError {
    let mut error = super::ClashImport::Provider.error("proxy_provider");
    error.details = Some(json!(SubscriptionDiagnostic::Main {
        kind,
        index,
        connect_stage: None,
        group: None,
        node_issues: None,
        declaration: None
    }));
    error
}

// serde_yaml resolves aliases but leaves the YAML merge key in JSON maps.
// Move fields, without recursively expanding aliases. Explicit keys win;
// among defaults the first map wins. Never ignore an unresolved merge.
fn merge_provider_defaults(provider: &mut Map<String, Value>) -> Result<(), MainFailure> {
    let Some(defaults) = provider.remove("<<") else {
        return Ok(());
    };
    let inherits_url = !provider.contains_key("url");
    let maps = match defaults {
        Value::Array(items) => items,
        other => vec![other],
    };
    for item in maps {
        let Value::Object(fields) = item else {
            return Err(MainFailure::ProviderMerge);
        };
        if fields.contains_key("<<") {
            return Err(MainFailure::ProviderMerge);
        }
        for (key, value) in fields {
            provider.entry(key).or_insert(value);
        }
    }
    // A newly reachable URL must not cause e.g. a requested download proxy,
    // header or exclude-type to be silently ignored. Only admit the subset
    // whose effects this extractor can carry through to resolution.
    if inherits_url && provider.contains_key("url") {
        for (key, value) in provider.iter() {
            match key.as_str() {
                "type" | "url" | "filter" | "exclude-filter" | "exclude_filter" => {}
                "prefix" if value.is_string() => {}
                "override"
                    if value.as_object().is_some_and(|map| {
                        !provider.contains_key("prefix")
                            && map.len() == 1
                            && map.get("additional-prefix").is_some_and(Value::is_string)
                    }) => {}
                _ => return Err(MainFailure::ProviderMerge),
            }
        }
        if provider.contains_key("exclude-filter") && provider.contains_key("exclude_filter") {
            return Err(MainFailure::ProviderMerge);
        }
    }
    Ok(())
}

pub(super) fn extract_clash_proxy_providers(
    root: &mut Map<String, Value>,
) -> AppResult<Vec<ClashProxyProvider>> {
    let providers = root
        .get_mut("proxy-providers")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| provider_error(MainFailure::ProviderTable, None))?;
    if providers.len() > MAX_CLASH_PROXY_PROVIDERS {
        return Err(provider_error(MainFailure::ProviderLimit, None));
    }
    let mut extracted = Vec::new();
    for (offset, (name, raw_provider)) in providers.iter_mut().enumerate() {
        extracted.push(declaration(name, raw_provider, offset + 1, false)?);
    }
    Ok(extracted)
}

// Only issue a request if the declared request and filtering semantics can be honored.
pub(super) fn inventory_declaration(
    name: &str,
    raw: &mut Value,
    index: usize,
) -> AppResult<ClashProxyProvider> {
    let p = declaration(name, raw, index, true)?;
    let invalid = |kind| provider_error(kind, Some(index));
    if name != name.trim()
        || [
            "proxy",
            "header",
            "headers",
            "exclude-type",
            "exclude_type",
            "override-expr",
            "dialer-proxy",
            "size-limit",
            "size_limit",
        ]
        .iter()
        .any(|key| raw.get(*key).is_some())
        || raw.get("prefix").is_some_and(|v| !v.is_string())
        || (raw.get("exclude-filter").is_some() && raw.get("exclude_filter").is_some())
        || raw.get("override").is_some_and(|v| {
            v.as_object().is_none_or(|o| {
                o.len() > 1
                    || o.iter().any(|(k, v)| {
                        !matches!(k.as_str(), "additional-prefix" | "additional_prefix")
                            || !v.is_string()
                            || raw.get("prefix").is_some()
                    })
            })
        })
    {
        return Err(invalid(MainFailure::ProviderEntry));
    }
    for (pattern, kind) in [
        (&p.filter, MainFailure::ProviderFilter),
        (&p.exclude_filter, MainFailure::ProviderExclude),
    ] {
        if let Some(pattern) = pattern {
            advanced::ClashRegex::compile(pattern).map_err(|_| invalid(kind))?;
        }
    }
    Ok(p)
}

fn declaration(
    name: &str,
    raw_provider: &mut Value,
    index: usize,
    allow_inline: bool,
) -> AppResult<ClashProxyProvider> {
    let invalid = |kind| provider_error(kind, Some(index));
    if name.trim().is_empty() {
        return Err(invalid(MainFailure::ProviderName));
    }
    let provider = raw_provider
        .as_object_mut()
        .ok_or_else(|| invalid(MainFailure::ProviderEntry))?;
    merge_provider_defaults(provider).map_err(invalid)?;
    let kind = provider
        .get("type")
        .map(|v| v.as_str().unwrap_or_default().trim())
        .unwrap_or("http");
    let (url, inline_payload) = if allow_inline && kind.eq_ignore_ascii_case("inline") {
        let Some(Value::Array(items)) = provider.remove("payload") else {
            return Err(invalid(MainFailure::ProviderShape));
        };
        (String::new(), Some(items))
    } else {
        if !kind.eq_ignore_ascii_case("http") {
            return Err(invalid(MainFailure::ProviderType));
        }
        let url = string_field(provider, "url")
            .ok_or_else(|| invalid(MainFailure::ProviderUrlMissing))?;
        if !valid_http_url(&url) || url.len() > 8192 || url.chars().any(char::is_control) {
            return Err(invalid(MainFailure::ProviderUrlInvalid));
        }
        (url, None)
    };
    let override_obj = provider.get("override").and_then(Value::as_object);
    let prefix = raw_non_empty_string_field(provider, "prefix")
        .or_else(|| override_obj.and_then(|o| raw_non_empty_string_field(o, "additional-prefix")))
        .or_else(|| override_obj.and_then(|o| raw_non_empty_string_field(o, "additional_prefix")));
    let filter = optional_string_filter_field(provider, "proxy-provider", name, &["filter"])
        .map_err(|_| invalid(MainFailure::ProviderFilter))?;
    let exclude_filter = optional_string_filter_field(
        provider,
        "proxy-provider",
        name,
        &["exclude-filter", "exclude_filter"],
    )
    .map_err(|_| invalid(MainFailure::ProviderExclude))?;
    Ok(ClashProxyProvider {
        name: name.to_string(),
        url,
        inline_payload,
        prefix,
        filter,
        exclude_filter,
    })
}

#[cfg(test)]
#[test]
fn provider_merge_preserves_precedence_and_safe_diagnostics() {
    use super::{parse_failure, parse_provider_source, SubscriptionFormat};
    let plan = |entry: &str| {
        let source = format!(
            "defaults: &d {{type: http, url: 'https://example.invalid/p', filter: inherited}}
proxy-providers: {{Z: *d, PRIVATE: {entry}}}"
        );
        parse_provider_source(&source, SubscriptionFormat::Auto)
    };
    let valid = plan("{<<: [*d, {type: file}], filter: explicit}")
        .unwrap()
        .unwrap();
    assert_eq!(valid.providers[1].filter.as_deref(), Some("explicit"));
    assert_eq!(valid.providers[1].url, "https://example.invalid/p");
    for (entry, kind) in [
        ("{<<: *d, type: file}", MainFailure::ProviderType),
        (
            "{<<: *d, url: 'file:///PRIVATE'}",
            MainFailure::ProviderUrlInvalid,
        ),
        (
            "{<<: *d, exclude-type: PRIVATE}",
            MainFailure::ProviderMerge,
        ),
        ("{<<: *d, filter: [PRIVATE]}", MainFailure::ProviderFilter),
    ] {
        let error = parse_failure(plan(entry).err().unwrap(), MainFailure::ProviderSource);
        assert!(!error.message.contains("PRIVATE"));
        assert_eq!(
            error.details,
            Some(json!(SubscriptionDiagnostic::Main {
                kind,
                index: Some(2),
                connect_stage: None,
                group: None,
                node_issues: None,
                declaration: None,
            }))
        );
    }
}

#[cfg(test)]
#[test]
fn provider_payload_bom_and_declaration_index() {
    use super::{parse_failure, parse_provider_source, SubscriptionFormat};
    use base64::{engine::general_purpose, Engine as _};
    let body = "proxies: [{name: node, type: socks5, server: example.invalid, port: 1080}]";
    let encoded = format!("\u{feff}{}", general_purpose::STANDARD.encode(body));
    assert_eq!(
        parse_clash_proxy_provider_payload(&encoded, 1)
            .unwrap()
            .len(),
        1
    );
    let source = "proxy-providers: {Z: &d {url: 'https://example.invalid/p'}, PRIVATE: *d}";
    let plan = parse_provider_source(source, SubscriptionFormat::Auto)
        .unwrap()
        .unwrap();
    let error = plan
        .resolve(
            vec![
                ("PRIVATE".into(), "{message: PRIVATE, proxies: []}".into()),
                ("Z".into(), body.into()),
            ],
            true,
        )
        .unwrap_err();
    let error = parse_failure(error, MainFailure::ProviderResolve);
    assert_eq!(
        error.details,
        Some(json!({
            "source": "main", "kind": "provider_envelope", "index": 2
        }))
    );
}

#[cfg(test)]
#[test]
fn provider_inventory_and_default_group_are_not_silently_replaced() {
    use super::{parse_provider_source, SubscriptionFormat};
    let source = "proxy-providers: {private: {url: 'https://example.invalid/sub'}}
proxies: [{name: inline, type: socks5, server: example.invalid, port: 1080}]
proxy-groups:
  - {name: pool, use: [private], filter: '^missing$'}
  - {name: fallback, proxies: [inline]}";
    let plan = |text: &str| parse_provider_source(text, SubscriptionFormat::Auto);
    let payload = || {
        (
            "private".to_owned(),
            "proxies: [{name: node, type: socks5, server: example.invalid, port: 1080}]".to_owned(),
        )
    };
    let resolve = |suffix: &str, bodies| {
        plan(&format!("{source}{suffix}"))
            .unwrap()
            .unwrap()
            .resolve(bodies, true)
    };
    for (suffix, bodies, reason) in [
        ("", vec![], "provider_missing"),
        ("", vec![payload(), payload()], "provider_missing"),
        ("", vec![payload()], "group_pruned"),
        (
            "\nrules: ['MATCH,pool']",
            vec![payload()],
            "rule_target_group_pruned",
        ),
    ] {
        let error = resolve(suffix, bodies).err().unwrap();
        if reason == "group_pruned" {
            assert_eq!(
                error.details.as_ref().unwrap()["group"],
                json!({"cause":"count","declared_groups":2,"converted_groups":1})
            );
        }
        assert!(error.message.contains(reason));
        assert!(!error.message.contains("private"));
    }
    let valid = resolve("\nrules: ['MATCH,fallback']", vec![payload()]).unwrap();
    assert_eq!(valid.content["route"]["final"]["outbound"], "fallback");
    let bad = source.replace("https://", "file://");
    let error = plan(&bad).err().unwrap();
    assert!(error.message.contains("proxy_provider"));
    assert!(!error.message.contains("private"));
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
                None,
            );
            Err(AppError::invalid_argument(format!(
                "{scope} '{owner}' 的 {field} 正则不受支持或无效：{}",
                error.message
            )))
        }
    }
}

const MAX_CLASH_PROVIDER_PROXIES: usize = 8_192;

pub(super) fn filter_inventory(
    provider: &ClashProxyProvider,
    mut proxies: Vec<ConvertedClashProxy>,
    budget: &mut usize,
    invalid: &mut InvalidNodes,
) -> AppResult<Vec<ConvertedClashProxy>> {
    if proxies.len() > MAX_CLASH_PROVIDER_PROXIES {
        return Err(provider_error(MainFailure::ProviderLimit, None));
    }
    let prefix = provider
        .prefix
        .as_deref()
        .unwrap_or_default()
        .chars()
        .count();
    proxies.retain(|node| {
        let fits = node.tag.chars().count() + prefix <= advanced::MAX_CLASH_REGEX_INPUT_CHARS;
        if !fits {
            invalid.record(
                NodeSource::Provider,
                super::resolve_outbound_protocol(&node.outbound),
                NodeReason::PrefixLimit,
            );
        }
        fits
    });
    apply_proxy_provider_filters_and_prefix(provider, proxies, budget)
}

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
    index: usize,
) -> AppResult<Vec<ConvertedClashProxy>> {
    payload(content, index, None)
}

pub(super) fn payload(
    content: &str,
    index: usize,
    mut skipped: Option<&mut InvalidNodes>,
) -> AppResult<Vec<ConvertedClashProxy>> {
    let invalid = |kind| provider_error(kind, Some(index));
    let trimmed = super::normalized_text(content);
    if trimmed.is_empty() {
        return Err(invalid(MainFailure::ProviderEmpty));
    }

    // 1. Raw Clash YAML (`proxies:` mapping or top-level YAML sequence of proxy objects).
    let mut failure = match try_parse_clash_yaml_proxy_list(trimmed, skipped.as_deref_mut()) {
        Ok(nodes) => return Ok(nodes),
        Err(kind) => kind,
    };

    // 2. Base64-encoded Clash YAML.
    match decode_base64(trimmed) {
        Ok(decoded_bytes) => {
            if let Ok(decoded_text) = String::from_utf8(decoded_bytes) {
                match try_parse_clash_yaml_proxy_list(
                    super::normalized_text(&decoded_text),
                    skipped.as_deref_mut(),
                ) {
                    Ok(nodes) => return Ok(nodes),
                    Err(kind) => failure = kind,
                }
            }
        }
        Err(error) if is_base64_budget_exceeded_error(&error) => return Err(error),
        Err(_) => {}
    }

    // 3. Base64-encoded URI list (e.g., edgetunnel `&b64`).
    if let Some(decoded_uri_text) = uri_list::decode_list(trimmed, uri_list::ListKind::Provider)? {
        let outbounds = provider_uri_lines(&decoded_uri_text, skipped)
            .map_err(|_| invalid(MainFailure::ProviderBase64Uri))?;
        return Ok(outbounds
            .into_iter()
            .filter_map(converted_proxy_from_zero_outbound)
            .collect());
    }

    // 4. Plaintext URI list.
    if uri_list::looks_like_provider_list(trimmed, skipped.is_some()) {
        let outbounds =
            provider_uri_lines(trimmed, skipped).map_err(|_| invalid(MainFailure::ProviderUri))?;
        return Ok(outbounds
            .into_iter()
            .filter_map(converted_proxy_from_zero_outbound)
            .collect());
    }

    Err(invalid(failure))
}

fn provider_uri_lines(text: &str, skipped: Option<&mut InvalidNodes>) -> AppResult<Vec<Value>> {
    match skipped {
        None => uri_list::parse_list(text, uri_list::ListKind::Provider, None),
        Some(stats) => uri_list::parse_list(
            text,
            uri_list::ListKind::Provider,
            Some(&mut |scheme| {
                stats.record(NodeSource::ProviderUri, scheme, NodeReason::Uri);
            }),
        ),
    }
}

#[test]
fn provider_uri_distinguishes_comments_links_and_structured_data() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let node = "ss://YWVzLTEyOC1nY206dGVzdA@192.0.2.1:443#B";
    for (text, tag) in [
        (format!("{node}\n# help: https://example.invalid"), "B"),
        ("HTTP://dTpw@[2001:db8::1]:8080#West".into(), "West"),
        ("http://dTpwYQ==@192.0.2.2:80#East".into(), "East"),
        ("http://u:p@proxy.invalid:8080#P".into(), "P"),
        ("site: https://example.invalid\nproxies: [{name: C, type: http, server: proxy.invalid, port: 80}]".into(), "C"),
    ] {
        for body in [STANDARD.encode(&text), text] {
            let nodes = parse_clash_proxy_provider_payload(&body, 1).unwrap();
            assert_eq!(nodes.len(), 1);
            assert_eq!(nodes[0].tag, tag);
        }
    }
    assert!(parse_clash_proxy_provider_payload("# comment only", 1).is_err());
    for bad in [
        "#!directive",
        "notice",
        "site: https://example.invalid",
        "ss://broken",
        "http://example.invalid:80#tag",
        "http://u:@proxy.invalid:80#tag",
        "http://:p@proxy.invalid:80#tag",
        "http://u:p:q@proxy.invalid:80#tag",
        "http://u%3Ax:p@proxy.invalid:80#tag",
        "http://u:p%3Aq@proxy.invalid:80#tag",
        "http://u:p%FF@proxy.invalid:80#tag",
        "http://u:p%zz@proxy.invalid:80#tag",
        "http://u:p%0A@proxy.invalid:80#tag",
        "http://u:p word@proxy.invalid:80#tag",
        "http://u:p@proxy.invalid:80/path#tag",
        "http://u:p@proxy.invalid:80?x=1#tag",
        "http://u:p@proxy.invalid:80",
        "http://u:p@proxy.invalid#tag",
        "https://u:p@proxy.invalid:443#tag",
        "https://dTpw@example.invalid:443#tag",
        "http://dTpw@example.invalid:80",
        "http://dTpw@example.invalid:80/abc#tag",
        "http://dTpw@example.invalid:80?tls=true#tag",
        "http://dTpw@example.invalid:0#tag",
        "http://dTpw@example.invalid:65536#tag",
        "http://dTpw@example.invalid#tag",
        "http://dTpw@[bad]:80#tag",
        "http://dTpw@a@b:80#tag",
        "http://bad@x:80#tag",
        "http://dTo=@x:80#tag",
        "http://dTpwOg==@x:80#tag",
        "http://dTpw@x:80#%FF",
        "http://dTpw@x:80#%ZZ",
        "http://dTpw@x:80#%0A",
        "http://dTpw@x:80#",
    ] {
        let mixed = format!("{node}\n{bad}");
        for body in [STANDARD.encode(&mixed), mixed] {
            assert!(
                parse_clash_proxy_provider_payload(&body, 1).is_err(),
                "{bad}"
            );
        }
    }
}

fn try_parse_clash_yaml_proxy_list(
    raw: &str,
    skipped: Option<&mut InvalidNodes>,
) -> Result<Vec<ConvertedClashProxy>, MainFailure> {
    let yaml: Value = serde_yaml::from_str(raw).map_err(|_| MainFailure::ProviderFormat)?;
    if super::is_response_envelope(&yaml) {
        return Err(MainFailure::ProviderEnvelope);
    }
    if !yaml.is_array() && !yaml.is_object() {
        return Err(MainFailure::ProviderFormat);
    }
    let items = yaml
        .as_object()
        .and_then(|obj| obj.get("proxies"))
        .and_then(Value::as_array)
        .or_else(|| yaml.as_array())
        .ok_or(MainFailure::ProviderShape)?;
    Ok(convert_items(items, skipped))
}

pub(super) fn convert_items(
    items: &[Value],
    mut skipped: Option<&mut InvalidNodes>,
) -> Vec<ConvertedClashProxy> {
    let converted: Vec<ConvertedClashProxy> = items
        .iter()
        .filter_map(|raw| {
            let mut unsupported = 0;
            let node = convert_entry_counted(raw, &mut unsupported);
            if node.is_none() {
                if let Some(stats) = skipped.as_deref_mut() {
                    stats.rejected(NodeSource::Provider, raw, unsupported != 0);
                }
            }
            node
        })
        .collect();
    if converted.len() < items.len() {
        crate::services::file_logger::emit(
            "warn",
            "subscription",
            "subscription.clash.provider_nodes_skipped",
            Some(json!({"unsupported": items.len() - converted.len()})),
        );
    }
    // A recognized list with no supported nodes is a distinct failure at resolve.
    converted
}

fn converted_proxy_from_zero_outbound(outbound: Value) -> Option<ConvertedClashProxy> {
    let tag = outbound.get("tag").and_then(Value::as_str)?.to_string();
    Some(ConvertedClashProxy {
        tag,
        outbound,
        dialer_proxy: None,
    })
}

pub(super) struct GroupTargets<'a> {
    pub known: &'a std::collections::BTreeSet<String>,
    pub group_index: usize,
    pub problem: &'a mut Option<GroupDiagnostic>,
}

pub(super) fn convert_clash_proxy_group(
    group: &Value,
    targets: GroupTargets<'_>,
    provider_tags: &std::collections::BTreeMap<String, Vec<String>>,
    inline_proxy_tags: &[String],
    total_regex_steps: &mut usize,
    total_group_expansions: &mut usize,
) -> AppResult<Option<Value>> {
    let Some(source) = group.as_object() else {
        return Ok(None);
    };
    let Some(tag) = string_field(source, "name") else {
        return Ok(None);
    };
    let GroupTargets {
        known,
        group_index,
        problem,
    } = targets;
    if tag == "PASS" {
        problem.get_or_insert(GroupDiagnostic::GroupConflict { group_index });
    }
    for key in ["default-selected", "empty-fallback"] {
        if let Some(raw) = source.get(key).and_then(Value::as_str) {
            if clash_target(raw, known).blocks_routing() {
                problem.get_or_insert(GroupDiagnostic::GraphTarget {});
            }
        }
    }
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
        for (index, member) in proxies.iter().enumerate() {
            let Some(raw) = member.as_str() else { continue };
            match clash_target(raw, known) {
                ClashTarget::Outbound(name) => {
                    if seen.insert(name.to_owned()) {
                        members.push(Value::String(name.to_owned()));
                    }
                }
                action @ (ClashTarget::Pass | ClashTarget::UnboundPass) => {
                    problem.get_or_insert(GroupDiagnostic::MemberReference {
                        group_index,
                        member_index: index + 1,
                    });
                    // Preserve the position of a real built-in in the blocked
                    // preview. Never expose an unknown reference as a built-in.
                    if action == ClashTarget::Pass {
                        members.push(json!("PASS"));
                    }
                }
                ClashTarget::Missing => {}
            }
        }
    }

    let mut consider_candidate = |node_tag: &str| -> AppResult<()> {
        if seen.contains(node_tag) || !known.contains(node_tag) {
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

    // All providers replaces use, rather than giving explicitly named
    // providers priority. The tag map iterates in provider-name order.
    let flag = |key: &str, alias: &str| {
        source
            .get(key)
            .or_else(|| source.get(alias))
            .and_then(Value::as_bool)
            == Some(true)
    };
    let include_all = flag("include-all", "include_all");
    let all_providers = include_all || flag("include-all-providers", "include_all_providers");
    if let Some(use_list) = source
        .get("use")
        .and_then(Value::as_array)
        .filter(|_| !all_providers)
    {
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

    if include_all || flag("include-all-proxies", "include_all_proxies") {
        for node_tag in inline_proxy_tags {
            consider_candidate(node_tag)?;
        }
    }
    if all_providers {
        for node_tag in provider_tags.values().flatten() {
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
