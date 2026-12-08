//! Direct route-rule editor operating directly on `ProxyConfig.content.route`.
//!
//! Eliminates `AppConfig.profile_edits[id].routeRules`, `ruleSetReferences`,
//! and `sourceDigest`. Route display, editing, persistence, and runtime
//! execution all read from the exact same `ProxyConfig.content.route` object.

use std::collections::BTreeSet;

use serde_json::{json, Map, Value};

use crate::configuration::route_integrity;
use crate::configuration::runtime_apply::{self, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::{ProxyRuleSet, ProxyRuleSetSource};
use crate::models::route_editor::{
    RouteEditorSnapshot, RouteRuleRow, RouteTargetOption, SaveRoutesInput, SaveRoutesOutcome,
};
use crate::services::common::now_unix_ms;
use crate::services::{rule_artifact, subscription_parser};
use crate::state::app_state::AppState;

const MAX_ROUTE_RULES: usize = 2000;

/// Build a route-editor snapshot directly from `ProxyConfig.content.route`.
pub fn snapshot(state: &AppState, config_id: &str) -> AppResult<RouteEditorSnapshot> {
    let config = state
        .get_proxy_config(config_id)?
        .ok_or_else(|| AppError::not_found("proxy_config", config_id.to_string()))?;
    let builtins = state.get_builtin_rule_sets()?;

    let read_only_reason = if config.is_managed() {
        Some("插件托管配置禁止直接修改路由规则".to_string())
    } else if config.content.is_none() {
        Some("配置尚未获取有效内容，请先更新订阅".to_string())
    } else {
        None
    };

    let content = config.content.as_ref();
    let rules = extract_route_rows(content);
    let final_action = content
        .and_then(|c| c.pointer("/route/final"))
        .cloned()
        .unwrap_or_else(|| json!({ "type": "direct" }));
    let targets = extract_targets(content);

    Ok(RouteEditorSnapshot {
        config_id: config.id,
        config_name: config.name,
        revision: config.revision,
        read_only_reason,
        rules,
        final_action,
        targets,
        rule_sets: config.rule_sets,
        builtin_rule_sets: builtins,
    })
}

/// Validate and save route changes directly into `ProxyConfig.content.route`.
///
/// - Uses optimistic concurrency (`expected_revision`) in SQLite.
/// - Attaches any newly referenced read-only built-in rule sets to
///   `ProxyConfig.rule_sets`.
/// - If the edited config is currently active and Zero is running, triggers
///   the single `runtime_apply::apply_active` path.
pub async fn save(state: &AppState, input: SaveRoutesInput) -> AppResult<SaveRoutesOutcome> {
    if input.rules.len() > MAX_ROUTE_RULES {
        return Err(AppError::invalid_argument(format!(
            "route rules exceed maximum limit of {MAX_ROUTE_RULES}"
        )));
    }

    let mut config = state
        .get_proxy_config(&input.config_id)?
        .ok_or_else(|| AppError::not_found("proxy_config", input.config_id.clone()))?;

    if config.is_managed() {
        return Err(AppError::invalid_argument(
            "cannot edit route rules of a plugin-managed proxy configuration",
        ));
    }

    let mut content = config.content.clone().ok_or_else(|| {
        AppError::invalid_argument("proxy configuration has no content to edit routes on")
    })?;

    let builtins = state.get_builtin_rule_sets()?;
    let mut rule_sets = config.rule_sets.clone();

    // Attach requested built-in rule sets (read-only) if not already declared.
    for builtin_id in &input.attach_builtin_rule_set_ids {
        let builtin = builtins
            .iter()
            .find(|b| b.id == *builtin_id)
            .ok_or_else(|| AppError::not_found("builtin_rule_set", builtin_id.clone()))?;
        if !rule_sets.iter().any(|rs| rs.tag == builtin.id) {
            rule_sets.push(ProxyRuleSet {
                tag: builtin.id.clone(),
                name: builtin.name.clone(),
                source: ProxyRuleSetSource::Builtin {
                    id: builtin.id.clone(),
                },
                read_only: true,
                etag: None,
                last_modified: None,
                raw_sha256: None,
                artifact_sha256: Some(builtin.artifact_sha256.clone()),
                entry_count: Some(builtin.entry_count),
                last_checked_at_unix_ms: Some(builtin.updated_at_unix_ms),
                last_updated_at_unix_ms: Some(builtin.updated_at_unix_ms),
                last_error: None,
            });
        }
    }

    validate_route_rows(&input.rules)?;
    validate_final_action(&input.final_action)?;

    // Write rules directly into `content.route`.
    let root = content
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("proxy config content must be a JSON object"))?;
    let route = root
        .entry("route".to_string())
        .or_insert_with(|| json!({ "rule_sets": [], "rules": [], "final": { "type": "direct" } }))
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("route must be a JSON object"))?;

    let mut stored_rules = Vec::with_capacity(input.rules.len());
    for row in &input.rules {
        let mut rule_obj = row
            .rule
            .as_object()
            .ok_or_else(|| AppError::invalid_argument("each route rule must be a JSON object"))?
            .clone();
        if row.enabled {
            rule_obj.remove("disabled");
        } else {
            rule_obj.insert("disabled".to_string(), Value::Bool(true));
        }
        stored_rules.push(Value::Object(rule_obj));
    }
    route.insert("rules".to_string(), Value::Array(stored_rules));
    route.insert("final".to_string(), input.final_action.clone());

    // Build candidate `route.rule_sets` entries for validation & integrity check.
    let mut candidate_for_check = content.clone();
    {
        let mut rs_entries = Vec::new();
        for rs in &rule_sets {
            if let Some(sha) = &rs.artifact_sha256 {
                let path = rule_artifact::verify_cached_artifact(state.db().data_dir(), sha)?;
                rs_entries.push(json!({
                    "tag": rs.tag,
                    "type": "file",
                    "format": "zrs",
                    "path": path.to_string_lossy(),
                }));
            }
        }
        // Keep any inline/file rule_sets already present in content that aren't in `rule_sets`.
        let managed_tags: BTreeSet<&str> = rule_sets.iter().map(|r| r.tag.as_str()).collect();
        if let Some(existing_arr) = content
            .pointer("/route/rule_sets")
            .and_then(Value::as_array)
        {
            for item in existing_arr {
                if item
                    .get("tag")
                    .and_then(Value::as_str)
                    .is_none_or(|t| !managed_tags.contains(t))
                {
                    rs_entries.push(item.clone());
                }
            }
        }
        candidate_for_check["route"]["rule_sets"] = Value::Array(rs_entries);
    }

    // Validate only enabled rules for Zero syntax & route_integrity.
    strip_disabled_rules_for_runtime(&mut candidate_for_check);
    route_integrity::validate(&candidate_for_check)?;

    config.content = Some(content);
    config.rule_sets = rule_sets;
    config.capabilities = subscription_parser::inspect_capabilities(config.content.as_ref());
    config.updated_at_unix_ms = now_unix_ms();

    state
        .db()
        .upsert_proxy_config(&mut config, Some(input.expected_revision), false)?;
    state.sync_memory_from_db()?;

    let is_active =
        state.get_app_config()?.active_proxy_config_id.as_deref() == Some(config.id.as_str());

    let apply_outcome = if is_active {
        Some(runtime_apply::apply_active(state, ApplyTrigger::RouteEdited).await?)
    } else {
        None
    };

    let applied = apply_outcome
        .as_ref()
        .is_some_and(|o| o.status == runtime_apply::ApplyStatus::Succeeded);

    Ok(SaveRoutesOutcome {
        config_id: config.id,
        revision: config.revision,
        applied,
        apply_outcome,
    })
}

/// Remove rules marked `"disabled": true` when composing final Zero runtime JSON.
pub(crate) fn strip_disabled_rules_for_runtime(config: &mut Value) {
    if let Some(rules) = config
        .pointer_mut("/route/rules")
        .and_then(Value::as_array_mut)
    {
        rules.retain(|rule| {
            !rule
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        });
        for rule in rules.iter_mut() {
            if let Some(obj) = rule.as_object_mut() {
                obj.remove("disabled");
            }
        }
    }
}

fn extract_route_rows(content: Option<&Value>) -> Vec<RouteRuleRow> {
    let Some(rules) = content
        .and_then(|c| c.pointer("/route/rules"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    rules
        .iter()
        .enumerate()
        .map(|(idx, rule)| {
            let enabled = !rule
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut clean = rule.clone();
            if let Some(obj) = clean.as_object_mut() {
                obj.remove("disabled");
            }
            RouteRuleRow {
                id: format!("rule-{}", idx + 1),
                enabled,
                rule: clean,
            }
        })
        .collect()
}

fn extract_targets(content: Option<&Value>) -> Vec<RouteTargetOption> {
    let mut targets = vec![
        RouteTargetOption {
            kind: "builtin".into(),
            tag: "direct".into(),
            label: "直连 (direct)".into(),
        },
        RouteTargetOption {
            kind: "builtin".into(),
            tag: "block".into(),
            label: "拦截 (block)".into(),
        },
    ];
    let Some(root) = content.and_then(Value::as_object) else {
        return targets;
    };
    let mut seen = BTreeSet::from(["direct".to_string(), "block".to_string()]);
    for (section, kind) in [
        ("outbound_groups", "group"),
        ("outbounds", "outbound"),
        ("endpoints", "endpoint"),
    ] {
        if let Some(items) = root.get(section).and_then(Value::as_array) {
            for item in items {
                if let Some(tag) = item.get("tag").and_then(Value::as_str) {
                    let trimmed = tag.trim();
                    if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                        targets.push(RouteTargetOption {
                            kind: kind.into(),
                            tag: trimmed.to_string(),
                            label: trimmed.to_string(),
                        });
                    }
                }
            }
        }
    }
    targets
}

fn validate_route_rows(rows: &[RouteRuleRow]) -> AppResult<()> {
    for (idx, row) in rows.iter().enumerate() {
        let obj = row.rule.as_object().ok_or_else(|| {
            AppError::invalid_argument(format!("route rule #{} must be a JSON object", idx + 1))
        })?;
        if obj.get("condition").is_none() {
            return Err(AppError::invalid_argument(format!(
                "route rule #{} is missing 'condition'",
                idx + 1
            )));
        }
        if obj.get("action").is_none() {
            return Err(AppError::invalid_argument(format!(
                "route rule #{} is missing 'action'",
                idx + 1
            )));
        }
    }
    Ok(())
}

fn validate_final_action(action: &Value) -> AppResult<()> {
    let obj: &Map<String, Value> = action
        .as_object()
        .ok_or_else(|| AppError::invalid_argument("route.final must be a JSON object"))?;
    match obj.get("type").and_then(Value::as_str) {
        Some("direct") | Some("block") | Some("reject") => Ok(()),
        Some("route") => {
            let outbound = obj
                .get("outbound")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if outbound.is_empty() {
                return Err(AppError::invalid_argument(
                    "route.final of type 'route' requires a non-empty outbound",
                ));
            }
            Ok(())
        }
        _ => Err(AppError::invalid_argument(
            "route.final must specify a valid action type ('direct', 'block', or 'route')",
        )),
    }
}
