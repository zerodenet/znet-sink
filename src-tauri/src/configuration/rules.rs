use crate::errors::{AppError, AppResult};
use crate::models::{
    gui_core::GuiProxyMode,
    rule_set::{CommonRuleAction, RuleSetProfile},
};
use crate::services::{proxy_mode, rule_set};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
const COMMON_TAG_PREFIX: &str = "gui-common-";

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ComposeResult {
    pub config: Value,
    pub injected_count: usize,
}

pub(crate) fn compose_with(
    base: &Value,
    enabled: bool,
    profiles: &[RuleSetProfile],
    verify_artifact: impl Fn(&RuleSetProfile, &crate::models::rule_set::ZrsArtifact) -> AppResult<()>,
) -> AppResult<ComposeResult> {
    let mut config = base.clone();
    strip_common_overlay(&mut config)?;
    materialize_builtin_route_rule_sets(&mut config, profiles, &verify_artifact)?;
    let mode = proxy_mode::detect_route_mode(base).map(|detected| match detected.mode {
        GuiProxyMode::Global => "global".to_string(),
        GuiProxyMode::Rule => "rule".to_string(),
        GuiProxyMode::Direct => "direct".to_string(),
    });
    if !enabled {
        crate::configuration::route_integrity::validate(&config)?;
        return Ok(ComposeResult {
            config,
            injected_count: 0,
        });
    }
    if mode.as_deref() != Some("rule") {
        crate::configuration::route_integrity::validate(&config)?;
        return Ok(ComposeResult {
            config,
            injected_count: 0,
        });
    }

    let mut selected = eligible_profiles(profiles).collect::<Vec<_>>();
    selected.sort_by_key(|profile| {
        let binding = profile
            .common_binding
            .as_ref()
            .expect("eligible profile has binding");
        (binding.order, profile.id.as_str())
    });
    if selected.is_empty() {
        crate::configuration::route_integrity::validate(&config)?;
        return Ok(ComposeResult {
            config,
            injected_count: 0,
        });
    }

    let root = config
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("proxy config must be a JSON object"))?;
    let route = object_field(root, "route")?;
    let final_action = route
        .get("final")
        .cloned()
        .unwrap_or_else(|| json!({ "type": "direct" }));
    let rule_sets = array_field(route, "rule_sets")?;
    let mut definitions = Vec::with_capacity(selected.len());
    let mut rules = Vec::with_capacity(selected.len());
    for profile in selected {
        let artifact = profile
            .artifact
            .as_ref()
            .expect("eligible profile has artifact");
        verify_artifact(profile, artifact)?;
        let tag = common_tag(&profile.id);
        definitions
            .push(json!({ "tag": tag, "type": "file", "path": artifact.path, "format": "zrs" }));
        let binding_action = &profile
            .common_binding
            .as_ref()
            .expect("eligible profile has binding")
            .action;
        let action = match binding_action {
            CommonRuleAction::Final => final_action.clone(),
            CommonRuleAction::Proxy => json!({
                "type": "route",
                "outbound": proxy_mode::resolve_global_outbound(base, None)
            }),
            CommonRuleAction::Direct => json!({ "type": "direct" }),
            CommonRuleAction::Reject => json!({ "type": "reject" }),
        };
        let mut rule = json!({ "condition": { "type": "rule_set", "tag": tag }, "action": action });
        // Following the final route includes its data path. Omitting this on
        // older configs also keeps their schema unchanged (no synthetic auto).
        if matches!(binding_action, CommonRuleAction::Final) {
            if let Some(mode) = base.pointer("/route/final_mode") {
                rule["mode"] = mode.clone();
            }
        }
        rules.push(rule);
    }
    let injected_count = rules.len();
    rule_sets.extend(definitions);
    let existing_rules = array_field(route, "rules")?;
    // Subscription rules are usually more specific than GUI-wide rules
    // (for example, an AI service group versus the broad built-in GFW
    // domain set). Preserve those semantics by evaluating the subscription
    // first and using common rules only as a fallback before `route.final`.
    existing_rules.extend(rules);
    crate::configuration::route_integrity::validate(&config)?;
    Ok(ComposeResult {
        config,
        injected_count,
    })
}

pub(crate) fn eligible_profiles(
    profiles: &[RuleSetProfile],
) -> impl Iterator<Item = &RuleSetProfile> {
    profiles.iter().filter(|profile| {
        profile.enabled
            && profile.managed_by_subscription_id.is_none()
            && !rule_set::is_managed_subscription_rule_set_id(&profile.id)
            && profile.artifact.is_some()
            && profile
                .common_binding
                .as_ref()
                .is_some_and(|binding| binding.enabled)
    })
}

pub(crate) fn common_tag(id: &str) -> String {
    let digest = Sha256::digest(id.as_bytes());
    let suffix = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{COMMON_TAG_PREFIX}{suffix}")
}

fn strip_common_overlay(config: &mut Value) -> AppResult<()> {
    let Some(root) = config.as_object_mut() else {
        return Err(AppError::invalid_argument(
            "proxy config must be a JSON object",
        ));
    };
    let Some(route) = root.get_mut("route").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let generated_tags = route
        .get("rule_sets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("tag").and_then(Value::as_str))
        .filter(|tag| tag.starts_with(COMMON_TAG_PREFIX))
        .map(str::to_owned)
        .collect::<std::collections::BTreeSet<_>>();
    if let Some(items) = route.get_mut("rule_sets").and_then(Value::as_array_mut) {
        items.retain(|item| {
            !item
                .get("tag")
                .and_then(Value::as_str)
                .is_some_and(|tag| tag.starts_with(COMMON_TAG_PREFIX))
        });
    }
    if let Some(items) = route.get_mut("rules").and_then(Value::as_array_mut) {
        // A common projection appends exactly one simple rule per generated
        // definition. Keep earlier explicit source references, including rules
        // whose entire condition is the same tag. A prefix alone is not proof
        // that a source policy belongs to the generated overlay.
        for tag in generated_tags {
            let condition = json!({"type":"rule_set","tag":tag});
            if let Some(index) = items
                .iter()
                .rposition(|item| item.get("condition") == Some(&condition))
            {
                items.remove(index);
            }
        }
    }
    Ok(())
}

pub(crate) fn materialize_builtin_route_rule_sets(
    config: &mut Value,
    profiles: &[RuleSetProfile],
    verify_artifact: impl Fn(&RuleSetProfile, &crate::models::rule_set::ZrsArtifact) -> AppResult<()>,
) -> AppResult<()> {
    let mut referenced = std::collections::BTreeSet::new();
    if let Some(rules) = config.pointer("/route/rules").and_then(Value::as_array) {
        for rule in rules {
            if let Some(condition) = rule.get("condition") {
                collect_builtin_subscription_rule_set_tags(condition, &mut referenced);
            }
        }
    }
    if let Some(bypass) = config.pointer("/route/bypass").and_then(Value::as_array) {
        for condition in bypass {
            collect_builtin_subscription_rule_set_tags(condition, &mut referenced);
        }
    }
    if referenced.is_empty() {
        return Ok(());
    }

    let mut updates = Vec::with_capacity(referenced.len());
    for tag in referenced {
        let Some(builtin_id) =
            crate::services::builtin_rules::builtin_id_for_subscription_tag(&tag)
        else {
            continue;
        };
        let profile = profiles
            .iter()
            .find(|profile| profile.built_in && profile.id == builtin_id)
            .ok_or_else(|| {
                AppError::invalid_argument(format!(
                    "规则集 '{builtin_id}' 的 ZRS 资产不可用，请先检查内置规则"
                ))
            })?;
        let artifact = profile.artifact.as_ref().ok_or_else(|| {
            AppError::invalid_argument(format!("规则集 '{}' 的 ZRS 资产尚未就绪", profile.name))
        })?;
        verify_artifact(profile, artifact)?;
        updates.push((tag, artifact.path.clone()));
    }

    let root = config
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("proxy config must be a JSON object"))?;
    let route = object_field(root, "route")?;
    let definitions = array_field(route, "rule_sets")?;
    for (tag, path) in updates {
        let definition = json!({
            "tag": tag,
            "type": "file",
            "path": path,
            "format": "zrs",
        });
        if let Some(existing) = definitions
            .iter_mut()
            .find(|item| item.get("tag").and_then(Value::as_str) == Some(tag.as_str()))
        {
            *existing = definition;
        } else {
            definitions.push(definition);
        }
    }
    Ok(())
}

fn collect_builtin_subscription_rule_set_tags(
    value: &Value,
    tags: &mut std::collections::BTreeSet<String>,
) {
    match value {
        Value::Object(object) => {
            if object.get("type").and_then(Value::as_str) == Some("rule_set") {
                if let Some(tag) = object.get("tag").and_then(Value::as_str) {
                    if crate::services::builtin_rules::builtin_id_for_subscription_tag(tag)
                        .is_some()
                    {
                        tags.insert(tag.to_string());
                    }
                }
            }
            for child in object.values() {
                collect_builtin_subscription_rule_set_tags(child, tags);
            }
        }
        Value::Array(values) => {
            for child in values {
                collect_builtin_subscription_rule_set_tags(child, tags);
            }
        }
        _ => {}
    }
}

fn object_field<'a>(
    root: &'a mut Map<String, Value>,
    key: &str,
) -> AppResult<&'a mut Map<String, Value>> {
    if !root.get(key).is_some_and(Value::is_object) {
        root.insert(key.to_string(), Value::Object(Map::new()));
    }
    root.get_mut(key)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| AppError::invalid_argument(format!("{key} must be an object")))
}

fn array_field<'a>(root: &'a mut Map<String, Value>, key: &str) -> AppResult<&'a mut Vec<Value>> {
    if !root.contains_key(key) {
        root.insert(key.to_string(), Value::Array(Vec::new()));
    }
    root.get_mut(key)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| AppError::invalid_argument(format!("route.{key} must be an array")))
}

#[cfg(test)]
#[path = "rules_compatibility_tests.rs"]
mod compatibility_tests;
