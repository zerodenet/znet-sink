//! Text-editor admission for ordinary Zero configuration material.
//!
//! This is schema/reference validation, not runtime compatibility or permission
//! to read credentials, contact servers, create listeners, or apply a profile.
//! The pinned native validator compiles routing/DNS and can read rule/GeoIP
//! files. Inspect the typed schema first and isolate existing file references
//! from compilation during editing. Keep the original JSON value, including omitted defaults
//! and lossless u64 values; never export the normalized/materialized schema.
use crate::{
    errors::{AppError, AppResult},
    models::rule_set::RuleArtifactMeta,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use zero_config::{RuleConditionConfig, RuleSetFormatConfig, RuleSetSourceType};

pub(crate) const VALIDATION_SCOPE: &str = "schema-and-references";
const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn normalize_rule_set_path_key(path: &str) -> String {
    let trimmed = path.trim();
    #[cfg(windows)]
    {
        trimmed.replace('\\', "/").to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        trimmed.to_string()
    }
}

pub(crate) fn authorized_rule_set_paths(
    data_dir: &std::path::Path,
    artifacts: &[RuleArtifactMeta],
) -> BTreeSet<String> {
    artifacts
        .iter()
        .map(|artifact| {
            normalize_rule_set_path_key(
                &crate::services::rule_artifact::artifact_path(data_dir, &artifact.sha256)
                    .to_string_lossy(),
            )
        })
        .filter(|path| !path.is_empty())
        .collect()
}

pub(crate) fn validate_text(text: &str) -> AppResult<Value> {
    validate_text_inner(text, &BTreeSet::new(), None, None, false).map(|(value, _)| value)
}

pub(crate) fn validate_existing_profile(
    text: &str,
    source: &Value,
    authorized_paths: &BTreeSet<String>,
) -> AppResult<Value> {
    validate_existing_profile_inner(text, source, authorized_paths).map(|(value, _)| value)
}

pub(crate) fn parse_existing_profile(
    text: &str,
    source: &Value,
    authorized_paths: &BTreeSet<String>,
) -> AppResult<zero_config::RuntimeConfig> {
    validate_existing_profile_inner(text, source, authorized_paths).map(|(_, runtime)| runtime)
}

/// Reject duplicate keys anywhere in a raw JSON document before `serde_json::Value`
/// silently applies last-key-wins semantics. Never echoes key names in errors.
pub(crate) fn reject_duplicate_json_keys(text: &str) -> AppResult<()> {
    use serde::de::{Deserialize, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
    use std::fmt;

    struct UniqueJson;
    struct UniqueVisitor;

    impl<'de> Deserialize<'de> for UniqueJson {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            deserializer.deserialize_any(UniqueVisitor)
        }
    }

    impl<'de> DeserializeSeed<'de> for UniqueJson {
        type Value = ();
        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            deserializer.deserialize_any(UniqueVisitor).map(|_| ())
        }
    }

    impl<'de> Visitor<'de> for UniqueVisitor {
        type Value = UniqueJson;
        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a valid JSON value without duplicate object keys")
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(UniqueJson)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(UniqueJson)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(UniqueJson)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(UniqueJson)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(UniqueJson)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(UniqueJson)
        }
        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            while seq.next_element_seed(UniqueJson)?.is_some() {}
            Ok(UniqueJson)
        }
        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: MapAccess<'de>,
        {
            let mut seen = BTreeSet::new();
            while let Some(key) = map.next_key::<String>()? {
                if !seen.insert(key) {
                    return Err(serde::de::Error::custom("duplicate key"));
                }
                map.next_value_seed(UniqueJson)?;
            }
            Ok(UniqueJson)
        }
    }

    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str::<UniqueJson>(text)
        .map(|_| ())
        .map_err(json_error)
}

/// Validate a composed runtime configuration produced by `compose::build_runtime_config`
/// against the pinned native `zero_config::RuntimeConfig` schema & reference checks
/// without opening rule-set or GeoIP/ASN files on disk.
pub(crate) fn validate_composed_runtime_config(
    config: &Value,
    data_dir: &std::path::Path,
) -> AppResult<()> {
    let artifact_root = data_dir.join("rule-artifacts");
    let canonical_root =
        std::fs::canonicalize(&artifact_root).unwrap_or_else(|_| artifact_root.clone());
    let mut authorized_paths = BTreeSet::new();
    if let Some(rule_sets) = config.pointer("/route/rule_sets").and_then(Value::as_array) {
        for entry in rule_sets {
            let is_file = entry.get("type").and_then(Value::as_str) == Some("file");
            let is_zrs = entry.get("format").and_then(Value::as_str) == Some("zrs");
            if let (true, true, Some(raw_path)) =
                (is_file, is_zrs, entry.get("path").and_then(Value::as_str))
            {
                let trimmed = raw_path.trim();
                let path = std::path::Path::new(trimmed);
                let has_parent = path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir));
                if !trimmed.is_empty() && !has_parent {
                    let resolved = if path.is_absolute() {
                        path.to_path_buf()
                    } else {
                        artifact_root.join(path)
                    };
                    let canonical = std::fs::canonicalize(&resolved).unwrap_or(resolved);
                    if canonical.starts_with(&canonical_root) {
                        authorized_paths.insert(normalize_rule_set_path_key(trimmed));
                    }
                }
            }
        }
    }
    let geoip = config
        .pointer("/route/geoip_database")
        .and_then(Value::as_str);
    let asn = config
        .pointer("/route/asn_database")
        .and_then(Value::as_str);
    let text =
        serde_json::to_string(config).map_err(|_| failure("", "invalid_json_or_schema", None))?;
    validate_text_inner(&text, &authorized_paths, geoip, asn, true).map(|_| ())
}

fn validate_existing_profile_inner(
    text: &str,
    source: &Value,
    authorized_paths: &BTreeSet<String>,
) -> AppResult<(Value, zero_config::RuntimeConfig)> {
    let geoip = source
        .pointer("/route/geoip_database")
        .and_then(Value::as_str);
    let asn = source
        .pointer("/route/asn_database")
        .and_then(Value::as_str);
    validate_text_inner(text, authorized_paths, geoip, asn, true)
}

fn check_rule_set_condition_refs(
    condition: &RuleConditionConfig,
    defined_tags: &BTreeSet<String>,
) -> AppResult<()> {
    match condition {
        RuleConditionConfig::RuleSet { tag } => {
            if tag.trim().is_empty() || !defined_tags.contains(tag) {
                return Err(failure("route.rule_sets", "invalid_rule_set", None));
            }
            Ok(())
        }
        RuleConditionConfig::And { items } | RuleConditionConfig::Or { items } => {
            for item in items {
                check_rule_set_condition_refs(item, defined_tags)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn replace_rule_set_conditions(condition: &mut Value) {
    let Some(object) = condition.as_object_mut() else {
        return;
    };
    match object.get("type").and_then(Value::as_str) {
        Some("rule_set") => {
            *condition = json!({
                "type": "domain",
                "values": ["authorized-rule-set.invalid"]
            });
        }
        Some("and" | "or") => {
            if let Some(items) = object.get_mut("items").and_then(Value::as_array_mut) {
                for item in items {
                    replace_rule_set_conditions(item);
                }
            }
        }
        _ => {}
    }
}

fn has_https_probe_url(typed: &zero_config::RuntimeConfig) -> bool {
    if typed
        .runtime
        .latency_test_url
        .as_deref()
        .is_some_and(|url| url.starts_with("https://"))
    {
        return true;
    }
    typed.outbound_groups.iter().any(|group| {
        matches!(
            &group.group,
            zero_config::OutboundGroupKind::UrlTest { url: Some(url), .. }
                if url.starts_with("https://")
        )
    })
}

fn normalize_https_probe_url_for_shadow(value: &mut Value) {
    let Some(raw) = value.as_str() else {
        return;
    };
    if raw.starts_with("https://") && crate::services::url_test::normalize_url(raw).is_ok() {
        *value = Value::String(format!("http://{}", &raw["https://".len()..]));
    }
}

fn is_valid_mac_address(raw: &str) -> bool {
    let trimmed = raw.trim();
    let sep = if trimmed.contains(':') {
        ':'
    } else if trimmed.contains('-') {
        '-'
    } else {
        return false;
    };
    if sep == ':' && trimmed.contains('-') {
        return false;
    }
    let parts: Vec<&str> = trimmed.split(sep).collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn validate_non_empty_string_values(object: &serde_json::Map<String, Value>) -> bool {
    let Some(values) = object.get("values").and_then(Value::as_array) else {
        return false;
    };
    !values.is_empty()
        && values
            .iter()
            .all(|item| item.as_str().is_some_and(|s| !s.trim().is_empty()))
}

fn validate_u32_values(object: &serde_json::Map<String, Value>) -> bool {
    let Some(values) = object.get("values").and_then(Value::as_array) else {
        return false;
    };
    !values.is_empty()
        && values
            .iter()
            .all(|item| item.as_u64().and_then(|v| u32::try_from(v).ok()).is_some())
}

fn validate_and_shadow_forward_condition(
    condition: &mut Value,
    in_dns_dispatch: bool,
    shadowed: &mut bool,
) -> AppResult<()> {
    let Some(object) = condition.as_object_mut() else {
        return Ok(());
    };
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .map(str::to_owned);
    match kind.as_deref() {
        Some("and" | "or") => {
            if let Some(items) = object.get_mut("items").and_then(Value::as_array_mut) {
                for item in items {
                    validate_and_shadow_forward_condition(item, in_dns_dispatch, shadowed)?;
                }
            }
            Ok(())
        }
        Some("not") => {
            let inner = object
                .get("item")
                .or_else(|| object.get("condition"))
                .cloned()
                .ok_or_else(|| {
                    failure(
                        if in_dns_dispatch {
                            "runtime.dns"
                        } else {
                            "route"
                        },
                        if in_dns_dispatch {
                            "invalid_dns"
                        } else {
                            "invalid_route_or_reference"
                        },
                        None,
                    )
                })?;
            let mut inner = inner;
            validate_and_shadow_forward_condition(&mut inner, in_dns_dispatch, shadowed)?;
            *condition = inner;
            *shadowed = true;
            Ok(())
        }
        Some("domain_exact") => {
            if !validate_non_empty_string_values(object) {
                return Err(failure(
                    if in_dns_dispatch {
                        "runtime.dns"
                    } else {
                        "route"
                    },
                    if in_dns_dispatch {
                        "invalid_dns"
                    } else {
                        "invalid_route_or_reference"
                    },
                    None,
                ));
            }
            object.insert("type".to_string(), json!("domain"));
            *shadowed = true;
            Ok(())
        }
        Some(
            kind @ ("source_mac"
            | "process_path_regex"
            | "process_uid"
            | "ip_version"
            | "ip_is_private"
            | "source_ip_is_private"
            | "source_geoip"
            | "asn"
            | "principal"
            | "spiffe_trust_domain"),
        ) => {
            if in_dns_dispatch {
                return Err(failure("runtime.dns", "invalid_dns", None));
            }
            let valid = match kind {
                "source_mac" => object
                    .get("values")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| {
                        !arr.is_empty()
                            && arr
                                .iter()
                                .all(|v| v.as_str().is_some_and(is_valid_mac_address))
                    }),
                "process_uid" | "asn" => validate_u32_values(object),
                "ip_version" => object
                    .get("values")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| {
                        !arr.is_empty()
                            && arr.iter().all(|v| matches!(v.as_u64(), Some(4) | Some(6)))
                    }),
                "ip_is_private" | "source_ip_is_private" => match object.get("value") {
                    None => true,
                    Some(Value::Bool(_)) => true,
                    Some(_) => false,
                },
                "process_path_regex" | "source_geoip" | "principal" | "spiffe_trust_domain" => {
                    validate_non_empty_string_values(object)
                }
                _ => false,
            };
            if !valid {
                return Err(failure("route", "invalid_route_or_reference", None));
            }
            *condition = json!({
                "type": "domain",
                "values": ["forward-compat-condition.invalid"]
            });
            *shadowed = true;
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_and_shadow_forward_fields(
    value: &Value,
    source_asn: Option<&str>,
) -> AppResult<Option<Value>> {
    let mut candidate = value.clone();
    let mut modified = false;

    if let Some(endpoints) = candidate.get_mut("endpoints").and_then(Value::as_array_mut) {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        for (index, endpoint) in endpoints.iter_mut().enumerate() {
            let is_tailscale =
                endpoint.pointer("/protocol/type").and_then(Value::as_str) == Some("tailscale");
            if !is_tailscale {
                continue;
            }
            // Validate Tailscale endpoint using the exact client/Zero validation rules,
            // then substitute a schema-compatible WireGuard placeholder in the parse
            // shadow while keeping `tag`, `enabled`, and `directions` so pinned
            // `zero_config` still verifies tag uniqueness, routes, and DNS detours.
            crate::configuration::user_endpoints::validate(std::slice::from_ref(endpoint))
                .map_err(|_| failure("endpoints", "invalid_outbound", None))?;
            if let Some(obj) = endpoint.as_object_mut() {
                let inbound = obj
                    .get("directions")
                    .and_then(|d| d.get("inbound"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if inbound && obj.get("listen").is_none() {
                    obj.insert(
                        "listen".to_string(),
                        json!({ "address": "127.0.0.1", "port": 0 }),
                    );
                }
                let seed = ((index % 250) + 1) as u8;
                obj.insert(
                    "protocol".to_string(),
                    json!({
                        "type": "wireguard",
                        "private_key": STANDARD.encode([seed; 32]),
                        "addresses": [format!("100.64.0.{seed}/32")],
                        "peers": [{
                            "public_key": STANDARD.encode([seed.wrapping_add(1); 32]),
                            "endpoint": "192.0.2.1:51820",
                            "allowed_ips": ["100.64.0.0/10"]
                        }]
                    }),
                );
                modified = true;
            }
        }
    }

    if let Some(asn_value) = candidate.pointer("/route/asn_database").cloned() {
        if !asn_value.is_null() {
            let Some(path) = asn_value.as_str() else {
                return Err(failure("route.asn_database", "invalid_rule_set", None));
            };
            if source_asn != Some(path) {
                return Err(failure(
                    "route.asn_database",
                    "dependency_authorization_required",
                    None,
                ));
            }
            if path.trim().is_empty() {
                return Err(failure("route.asn_database", "invalid_rule_set", None));
            }
        }
        if let Some(route) = candidate.get_mut("route").and_then(Value::as_object_mut) {
            route.remove("asn_database");
            modified = true;
        }
    }

    if let Some(rules) = candidate
        .pointer_mut("/route/rules")
        .and_then(Value::as_array_mut)
    {
        for rule in rules {
            if let Some(condition) = rule.get_mut("condition") {
                validate_and_shadow_forward_condition(condition, false, &mut modified)?;
            }
        }
    }

    if let Some(bypass) = candidate
        .pointer_mut("/route/bypass")
        .and_then(Value::as_array_mut)
    {
        for condition in bypass {
            validate_and_shadow_forward_condition(condition, false, &mut modified)?;
        }
    }

    if let Some(dispatch) = candidate
        .pointer_mut("/runtime/dns/dispatch")
        .and_then(Value::as_array_mut)
    {
        for rule in dispatch {
            if let Some(condition) = rule.get_mut("condition") {
                validate_and_shadow_forward_condition(condition, true, &mut modified)?;
            }
        }
    }

    Ok(modified.then_some(candidate))
}

fn validate_text_inner(
    text: &str,
    authorized_paths: &BTreeSet<String>,
    source_geoip: Option<&str>,
    source_asn: Option<&str>,
    allow_https_probe_urls: bool,
) -> AppResult<(Value, zero_config::RuntimeConfig)> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(failure("", "text_budget_exceeded", None));
    }
    // Match the native parser: allow one leading BOM, not arbitrary trimming.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = serde_json::from_str(text).map_err(json_error)?;
    // Support Zero v2 top-level `hosts` even while pinned `zero-config` predates it:
    // validate using the exact Zero hosts rules, then strip it from the parse shadow.
    let has_top_level_hosts = value.get("hosts").is_some();
    if let Some(top_hosts) = value.get("hosts") {
        if !top_hosts.is_null() {
            crate::configuration::hosts::parse_json_hosts_map(top_hosts, "hosts")
                .map_err(|_| failure("hosts", "invalid_hosts", None))?;
        }
    }
    let forward_shadow = validate_and_shadow_forward_fields(&value, source_asn)?;
    let has_forward_route = forward_shadow.is_some();
    let parse_source = if has_top_level_hosts || has_forward_route {
        let mut stripped = forward_shadow.unwrap_or_else(|| value.clone());
        if has_top_level_hosts {
            if let Some(root) = stripped.as_object_mut() {
                root.remove("hosts");
            }
        }
        std::borrow::Cow::Owned(stripped.to_string())
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    // Deserialize the original text (or hosts/forward-route-stripped shadow), not Value: native
    // duplicate-field errors must not be erased by Value's last-key-wins object construction.
    let typed: zero_config::RuntimeConfig =
        serde_json::from_str(&parse_source).map_err(json_error)?;
    let has_geoip = typed.route.geoip_database.is_some();
    if let Some(path) = typed.route.geoip_database.as_deref() {
        if source_geoip != Some(path) {
            return Err(failure(
                "route.geoip_database",
                "dependency_authorization_required",
                None,
            ));
        }
        if path.trim().is_empty() {
            return Err(failure("route.geoip_database", "invalid_rule_set", None));
        }
    }
    let has_rule_sets = !typed.route.rule_sets.is_empty();
    if has_rule_sets {
        let mut defined_tags = BTreeSet::new();
        for rule_set in &typed.route.rule_sets {
            let authorized = rule_set.source_type == RuleSetSourceType::File
                && rule_set.format == RuleSetFormatConfig::Zrs
                && !authorized_paths.is_empty()
                && authorized_paths.contains(&normalize_rule_set_path_key(&rule_set.path));
            if !authorized {
                return Err(failure(
                    "route.rule_sets",
                    "dependency_authorization_required",
                    None,
                ));
            }
            if rule_set.tag.trim().is_empty() || !defined_tags.insert(rule_set.tag.clone()) {
                return Err(failure("route.rule_sets", "invalid_rule_set", None));
            }
        }
        for rule in &typed.route.rules {
            check_rule_set_condition_refs(&rule.condition, &defined_tags)?;
        }
        for condition in &typed.route.bypass {
            check_rule_set_condition_refs(condition, &defined_tags)?;
        }
        if let Some(dns) = &typed.runtime.dns {
            for rule in &dns.dispatch {
                check_rule_set_condition_refs(&rule.condition, &defined_tags)?;
            }
        }
    }
    let needs_shadow = has_top_level_hosts
        || has_forward_route
        || has_geoip
        || has_rule_sets
        || (allow_https_probe_urls && has_https_probe_url(&typed));
    if !needs_shadow {
        // At pinned zero-config e74561f, these are the complete filesystem-read
        // sources reachable from RuntimeConfig::parse. TLS, env credentials,
        // mutable output files and compiled protocol support are runtime concerns;
        // acceptance here deliberately makes no claim about them.
        let runtime = zero_config::RuntimeConfig::parse(text).map_err(native_error)?;
        return Ok((value, runtime));
    }
    // Preserve the source path in the candidate. Only runtime preflight opens
    // the GeoIP/ASN database; the native parser can still validate GeoIP conditions.
    let mut shadow: Value = serde_json::from_str(&parse_source).map_err(json_error)?;
    if has_top_level_hosts {
        if let Some(root) = shadow.as_object_mut() {
            root.remove("hosts");
        }
    }
    if has_geoip {
        if let Some(route) = shadow.get_mut("route").and_then(Value::as_object_mut) {
            route.remove("geoip_database");
        }
    }
    // Authorized ZRS dependencies are also checked without reading their files.
    if has_rule_sets {
        if let Some(route) = shadow.get_mut("route").and_then(Value::as_object_mut) {
            route.insert("rule_sets".into(), json!([]));
            if let Some(rules) = route.get_mut("rules").and_then(Value::as_array_mut) {
                for rule in rules {
                    if let Some(condition) = rule.get_mut("condition") {
                        replace_rule_set_conditions(condition);
                    }
                }
            }
            if let Some(bypass) = route.get_mut("bypass").and_then(Value::as_array_mut) {
                for condition in bypass {
                    replace_rule_set_conditions(condition);
                }
            }
        }
        if let Some(dispatch) = shadow
            .pointer_mut("/runtime/dns/dispatch")
            .and_then(Value::as_array_mut)
        {
            for rule in dispatch {
                if let Some(condition) = rule.get_mut("condition") {
                    replace_rule_set_conditions(condition);
                }
            }
        }
    }
    if allow_https_probe_urls {
        if let Some(url) = shadow.pointer_mut("/runtime/latency_test_url") {
            normalize_https_probe_url_for_shadow(url);
        }
        if let Some(groups) = shadow
            .get_mut("outbound_groups")
            .and_then(Value::as_array_mut)
        {
            for group in groups {
                if group.get("type").and_then(Value::as_str) == Some("url_test") {
                    if let Some(url) = group.get_mut("url") {
                        normalize_https_probe_url_for_shadow(url);
                    }
                }
            }
        }
    }
    let runtime = zero_config::RuntimeConfig::parse(&shadow.to_string()).map_err(native_error)?;
    Ok((value, runtime))
}

fn failure(path: &'static str, reason: &'static str, position: Option<(usize, usize)>) -> AppError {
    let (line, column) = position.map_or((None, None), |(l, c)| (Some(l), Some(c)));
    let message = if reason == "dependency_authorization_required" {
        match path {
            "route.geoip_database" => "GeoIP 数据库路径未由原配置提供，草稿已保留",
            "route.asn_database" => "ASN 数据库路径未由原配置提供，草稿已保留",
            "route.rule_sets" => "配置引用了未登记的规则集，草稿已保留",
            _ => "配置包含此入口无法读取的文件依赖，草稿已保留",
        }
    } else if reason == "text_budget_exceeded" {
        "配置文本超过16MiB预算，草稿保留"
    } else {
        "Zero 原生配置的语法、字段、类型或引用不合法，草稿保留"
    };
    AppError {
        code: "native_validation_failed",
        message: message.into(),
        details: Some(json!({
            "validation_scope": VALIDATION_SCOPE,
            "errors": [{"field_path": path, "reasonCode": reason,
                "message": message, "line": line, "column": column}]
        })),
    }
}

fn json_error(error: serde_json::Error) -> AppError {
    // Never expose serde's message: unknown names, enum values and input text
    // can contain credentials or URL tokens. Positions contain no material.
    failure(
        "",
        "invalid_json_or_schema",
        Some((error.line(), error.column())),
    )
}

fn native_error(error: zero_config::ConfigError) -> AppError {
    use zero_config::ConfigError::*;
    let (path, reason) = match error {
        ParseConfig(error) => return json_error(error),
        UnsupportedSchemaVersion { .. } => ("schema_version", "unsupported_schema_version"),
        InvalidInbound(_) | DuplicateInboundListen { .. } => ("inbounds", "invalid_inbound"),
        InvalidOutbound(_) => ("outbounds", "invalid_outbound"),
        InvalidOutboundGroup(_) => ("outbound_groups", "invalid_outbound_group"),
        InvalidRuntime(_) => ("runtime", "invalid_runtime"),
        InvalidApi(_) => ("api", "invalid_api"),
        InvalidMode(_) => ("mode", "invalid_mode"),
        InvalidDns(_) => ("runtime.dns", "invalid_dns"),
        InvalidHosts(_) => ("hosts", "invalid_hosts"),
        InvalidRuleSet(_) | UndefinedRuleSetTag { .. } => ("route.rule_sets", "invalid_rule_set"),
        InvalidRouteAction(_) | InvalidRuleCondition(_) | UndefinedRouteTargetTag { .. } => {
            ("route", "invalid_route_or_reference")
        }
        EmptyTag { .. } | DuplicateTag { .. } | DuplicateRouteTargetTag { .. } => {
            ("", "invalid_or_duplicate_tag")
        }
        // Unexpected file access must fail closed as well, without echoing its
        // path or the OS message. Never downgrade it to accepted schema.
        ReadConfig { .. } | ReadRuleSet { .. } => ("", "dependency_authorization_required"),
    };
    failure(path, reason, None)
}

#[cfg(test)]
#[path = "native_validation_tests.rs"]
mod tests;
