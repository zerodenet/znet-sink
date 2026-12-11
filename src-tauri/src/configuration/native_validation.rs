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
    validate_text_inner(text, &BTreeSet::new(), None, false).map(|(value, _)| value)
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

fn validate_existing_profile_inner(
    text: &str,
    source: &Value,
    authorized_paths: &BTreeSet<String>,
) -> AppResult<(Value, zero_config::RuntimeConfig)> {
    let geoip = source
        .pointer("/route/geoip_database")
        .and_then(Value::as_str);
    validate_text_inner(text, authorized_paths, geoip, true)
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

fn validate_text_inner(
    text: &str,
    authorized_paths: &BTreeSet<String>,
    source_geoip: Option<&str>,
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
    let parse_source = if has_top_level_hosts {
        let mut stripped = value.clone();
        if let Some(root) = stripped.as_object_mut() {
            root.remove("hosts");
        }
        std::borrow::Cow::Owned(stripped.to_string())
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    // Deserialize the original text (or hosts-stripped shadow), not Value: native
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
        || has_geoip
        || has_rule_sets
        || (allow_https_probe_urls && has_https_probe_url(&typed));
    if !needs_shadow {
        // No authorized file dependency or compatibility projection needs a
        // parse shadow. This validates schema and references, not runtime
        // permissions, credentials, or compiled protocol support.
        let runtime = zero_config::RuntimeConfig::parse(text).map_err(native_error)?;
        return Ok((value, runtime));
    }
    // Preserve the source path in the candidate. Only runtime preflight opens
    // the GeoIP database; the native parser can still validate GeoIP conditions.
    let mut shadow = value.clone();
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
            "route.rule_sets" => "配置引用了未登记的规则集，草稿已保留",
            _ => "配置包含此入口无法读取的文件依赖，草稿已保留",
        }
    } else if reason == "text_budget_exceeded" {
        "配置文本超过16MiB预算，草稿保留"
    } else if reason == "invalid_api" && path == "api.control" {
        "源配置的 api.control 字段无效。若由客户端管理控制入口，请移除该字段。草稿已保留。"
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
        InvalidApi(reason) if reason.contains("api.control") || reason.contains("api control") => {
            ("api.control", "invalid_api")
        }
        InvalidApi(_) => ("api", "invalid_api"),
        InvalidMode(_) => ("mode", "invalid_mode"),
        InvalidDns(_) => ("runtime.dns", "invalid_dns"),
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
