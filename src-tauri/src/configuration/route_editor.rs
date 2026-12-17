//! Direct route-rule editor operating directly on `ProxyConfig.content.route`.
//!
//! Eliminates `AppConfig.profile_edits[id].routeRules`, `ruleSetReferences`,
//! and `sourceDigest`. Route display, editing, persistence, and runtime
//! execution all read from the exact same `ProxyConfig.content.route` object.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};
use zero_config::RouteActionConfig;

use crate::configuration::runtime_apply::{self, ApplyTrigger};
use crate::configuration::{route_integrity, targets};
use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::{ProxyRuleSet, ProxyRuleSetSource};
use crate::models::route_editor::{
    RouteEditorSnapshot, RouteRuleRow, SaveRoutesInput, SaveRoutesOutcome,
};
use crate::services::common::now_unix_ms;
use crate::services::{rule_artifact, subscription_parser};
use crate::state::app_state::AppState;

const MAX_ROUTE_RULES: usize = 2000;

/// Build a route-editor snapshot directly from `ProxyConfig.content.route`
/// paired with the unified target catalog for that exact `config_id`.
pub fn snapshot(state: &AppState, config_id: &str) -> AppResult<RouteEditorSnapshot> {
    let app = state.get_app_config()?;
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
    let catalog = targets::catalog_for_config(&app, Some(&config));

    Ok(RouteEditorSnapshot {
        config_id: config.id,
        config_name: config.name,
        revision: config.revision,
        read_only_reason,
        rules,
        final_action,
        targets: catalog.targets,
        target_conflicts: catalog.conflicts,
        rule_sets: config.rule_sets,
        user_rule_sets: app.user_rule_sets,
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
                clash_conversion_verified: false,
                artifact_sha256: Some(builtin.artifact_sha256.clone()),
                entry_count: Some(builtin.entry_count),
                last_checked_at_unix_ms: Some(builtin.updated_at_unix_ms),
                last_updated_at_unix_ms: Some(builtin.updated_at_unix_ms),
                last_error: None,
            });
        }
    }

    let app = state.get_app_config()?;
    let catalog = targets::catalog_for_config(&app, Some(&config));
    validate_route_rows(&input.rules, &catalog)?;
    validate_final_action(&input.final_action, &catalog)?;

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
        let mut seen_tags: BTreeSet<String> = BTreeSet::new();
        for rs in &rule_sets {
            if rs.artifact_sha256.is_some() {
                let path = rule_artifact::verify_profile_artifact(state.db().data_dir(), rs)?;
                rs_entries.push(json!({
                    "tag": rs.tag,
                    "type": "file",
                    "format": "zrs",
                    "path": path.to_string_lossy(),
                }));
                seen_tags.insert(rs.tag.clone());
            }
        }
        // Include verified client-owned rule sets so profile route rules can
        // reference them cleanly without copying them into ProxyConfig.
        for rs in &app.user_rule_sets {
            if seen_tags.contains(&rs.tag) {
                continue;
            }
            if let Ok(path) = rule_artifact::verify_user_artifact(state.db().data_dir(), rs) {
                rs_entries.push(json!({
                    "tag": rs.tag,
                    "type": "file",
                    "format": "zrs",
                    "path": path.to_string_lossy(),
                }));
                seen_tags.insert(rs.tag.clone());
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
                    .is_none_or(|t| !managed_tags.contains(t) && !seen_tags.contains(t))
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
                placement: Default::default(),
            }
        })
        .collect()
}

fn parse_route_action(action: &Value, context: &str) -> AppResult<RouteActionConfig> {
    let parsed: RouteActionConfig = serde_json::from_value(action.clone()).map_err(|error| {
        AppError::invalid_argument(format!(
            "{context} 必须是合法的 Zero RouteActionConfig（direct / reject / route）：{error}"
        ))
    })?;
    if let RouteActionConfig::Route { outbound } = &parsed {
        if outbound.trim().is_empty() {
            return Err(AppError::invalid_argument(format!(
                "{context} 的 route 动作必须指定非空出站目标"
            )));
        }
    }
    Ok(parsed)
}

fn validate_action_target(
    action: &RouteActionConfig,
    catalog: &targets::ConfigTargetCatalog,
    context: &str,
) -> AppResult<()> {
    let RouteActionConfig::Route { outbound } = action else {
        return Ok(());
    };
    let outbound = outbound.trim();
    let by_tag: BTreeMap<&str, &targets::UnifiedTargetEntry> = catalog
        .targets
        .iter()
        .map(|entry| (entry.tag.as_str(), entry))
        .collect();
    if let Some(entry) = by_tag.get(outbound) {
        if entry.availability == "inbound_only" {
            return Err(AppError::invalid_argument(format!(
                "{context} 指向仅入站端点「{outbound}」，仅入站端点不可作为路由出口目标"
            )));
        }
        if entry.availability == "conflict" {
            return Err(AppError::invalid_argument(format!(
                "{context} 指向存在名称冲突的目标「{outbound}」，请先重命名解决冲突"
            )));
        }
    }
    Ok(())
}

pub(crate) fn validate_route_rows_public(
    rows: &[RouteRuleRow],
    catalog: &targets::ConfigTargetCatalog,
) -> AppResult<()> {
    validate_route_rows(rows, catalog)
}

fn validate_route_rows(
    rows: &[RouteRuleRow],
    catalog: &targets::ConfigTargetCatalog,
) -> AppResult<()> {
    for (idx, row) in rows.iter().enumerate() {
        let context = format!("路由规则 #{}", idx + 1);
        let obj = row
            .rule
            .as_object()
            .ok_or_else(|| AppError::invalid_argument(format!("{context} 必须是 JSON 对象")))?;
        if obj.get("condition").is_none() {
            return Err(AppError::invalid_argument(format!(
                "{context} 缺少 condition 字段"
            )));
        }
        let action_value = obj
            .get("action")
            .ok_or_else(|| AppError::invalid_argument(format!("{context} 缺少 action 字段")))?;
        let action = parse_route_action(action_value, &context)?;
        if row.enabled {
            validate_action_target(&action, catalog, &context)?;
        }
    }
    Ok(())
}

fn validate_final_action(action: &Value, catalog: &targets::ConfigTargetCatalog) -> AppResult<()> {
    let parsed = parse_route_action(action, "route.final")?;
    validate_action_target(&parsed, catalog, "route.final")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::app_config::AppConfig;
    use crate::models::proxy_config::ProxyConfig;
    use crate::services::app_database::AppDatabase;
    use base64::{engine::general_purpose::STANDARD, Engine};

    fn wg(tag: &str, enabled: bool, inbound: bool, outbound: bool, byte: u8) -> Value {
        let mut obj = json!({
            "tag": tag,
            "enabled": enabled,
            "directions": { "inbound": inbound, "outbound": outbound },
            "protocol": {
                "type": "wireguard",
                "private_key": STANDARD.encode([byte; 32]),
                "addresses": ["10.9.0.2/32"],
                "peers": [{
                    "public_key": STANDARD.encode([byte + 1; 32]),
                    "endpoint": "198.51.100.10:51820",
                    "allowed_ips": ["192.168.1.0/24"]
                }]
            }
        });
        if inbound {
            obj["listen"] = json!({ "address": "0.0.0.0", "port": 51820 });
        }
        obj
    }

    #[test]
    fn route_action_config_round_trip_accepts_direct_reject_route_and_rejects_block() {
        assert_eq!(
            parse_route_action(&json!({"type": "direct"}), "test").unwrap(),
            RouteActionConfig::Direct
        );
        assert_eq!(
            parse_route_action(&json!({"type": "reject"}), "test").unwrap(),
            RouteActionConfig::Reject
        );
        assert_eq!(
            parse_route_action(&json!({"type": "route", "outbound": "Starters"}), "test").unwrap(),
            RouteActionConfig::Route {
                outbound: "Starters".to_string()
            }
        );
        assert!(parse_route_action(&json!({"type": "block"}), "test").is_err());
    }

    #[tokio::test]
    async fn dog_sub_snapshot_exposes_local_starters_rejects_inbound_only_and_never_copies_endpoint_definition(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();

        let mut dog_sub = ProxyConfig {
            preserve_rules: None,
            id: "dog-sub".to_string(),
            name: "dog-sub".to_string(),
            position: 0,
            content: Some(json!({
                "outbounds": [
                    { "tag": "direct", "protocol": { "type": "direct" } },
                    { "tag": "hk-1", "protocol": { "type": "socks5", "server": "1.2.3.4", "port": 1080 } }
                ],
                "outbound_groups": [
                    { "tag": "Proxy", "type": "selector", "outbounds": ["hk-1"] }
                ],
                "route": {
                    "rule_sets": [],
                    "rules": [],
                    "final": { "type": "route", "outbound": "Proxy" }
                }
            })),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        db.upsert_proxy_config(&mut dog_sub, None, false).unwrap();

        let mut app = AppConfig::default();
        app.active_proxy_config_id = Some("dog-sub".to_string());
        app.user_endpoints = vec![
            wg("Starters", true, false, true, 11),
            wg("Listen-only", true, true, false, 12),
        ];
        db.save_app_config(&app).unwrap();
        drop(db);

        let state = AppState::open_in_dir(dir.path()).unwrap();
        let snap = snapshot(&state, "dog-sub").unwrap();

        let starters = snap.targets.iter().find(|t| t.tag == "Starters").unwrap();
        assert_eq!(starters.source, "local_endpoint");
        assert!(starters.outbound_usable);

        let listen = snap
            .targets
            .iter()
            .find(|t| t.tag == "Listen-only")
            .unwrap();
        assert!(!listen.outbound_usable);
        assert_eq!(listen.availability, "inbound_only");

        // Reject saving an enabled rule targeting inbound-only Listen-only
        let bad = save(
            &state,
            SaveRoutesInput {
                config_id: "dog-sub".to_string(),
                expected_revision: snap.revision,
                rules: vec![RouteRuleRow {
                    id: "new-1".to_string(),
                    enabled: true,
                    rule: json!({
                        "condition": { "type": "domain", "values": ["corp.internal"] },
                        "action": { "type": "route", "outbound": "Listen-only" }
                    }),
                    placement: Default::default(),
                }],
                final_action: json!({ "type": "route", "outbound": "Proxy" }),
                attach_builtin_rule_set_ids: Vec::new(),
            },
        )
        .await;
        assert!(bad.is_err());

        // Save rule targeting local endpoint Starters -> succeeds & re-opens identically
        let saved = save(
            &state,
            SaveRoutesInput {
                config_id: "dog-sub".to_string(),
                expected_revision: snap.revision,
                rules: vec![RouteRuleRow {
                    id: "new-1".to_string(),
                    enabled: true,
                    rule: json!({
                        "condition": { "type": "domain", "values": ["corp.internal"] },
                        "action": { "type": "route", "outbound": "Starters" }
                    }),
                    placement: Default::default(),
                }],
                final_action: json!({ "type": "route", "outbound": "Proxy" }),
                attach_builtin_rule_set_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.revision, snap.revision + 1);

        // Persisted ProxyConfig must keep native outbound tag and NOT copy local endpoint definition
        let reloaded_cfg = state.get_proxy_config("dog-sub").unwrap().unwrap();
        assert!(reloaded_cfg
            .content
            .as_ref()
            .unwrap()
            .get("endpoints")
            .is_none());

        let reopened = snapshot(&state, "dog-sub").unwrap();
        assert_eq!(reopened.rules.len(), 1);
        assert_eq!(
            reopened.rules[0]
                .rule
                .pointer("/action/outbound")
                .and_then(Value::as_str),
            Some("Starters")
        );

        // Composing final runtime config merges Starters and keeps the route pointing to Starters
        let bundle = crate::configuration::compose::build_runtime_config(
            &app,
            &reloaded_cfg,
            dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/route/rules/0/action/outbound")
                .and_then(Value::as_str),
            Some("Starters")
        );
        assert!(bundle
            .kernel_config
            .pointer("/endpoints")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|ep| ep["tag"] == "Starters"));
    }

    #[tokio::test]
    async fn route_editor_readback_preserves_rule_set_no_resolve() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let zrs = rule_artifact::compile_rule_payload(
            b"payload:\n  - DOMAIN-SUFFIX,example.org\n",
            "clash-classical-yaml",
            "custom",
        )
        .unwrap();
        let meta = rule_artifact::store_verified_zrs(&db, &Default::default(), &zrs).unwrap();
        let mut cfg = ProxyConfig {
            preserve_rules: None,
            id: "nr-sub".to_string(),
            name: "nr-sub".to_string(),
            position: 0,
            content: Some(json!({
                "outbounds": [
                    { "tag": "direct", "protocol": { "type": "direct" } },
                    { "tag": "hk-1", "protocol": { "type": "socks5", "server": "1.2.3.4", "port": 1080 } }
                ],
                "outbound_groups": [
                    { "tag": "Proxy", "type": "selector", "outbounds": ["hk-1"] }
                ],
                "route": {
                    "rule_sets": [],
                    "rules": [
                        {
                            "condition": { "type": "rule_set", "tag": "custom", "no_resolve": true },
                            "action": { "type": "route", "outbound": "Proxy" }
                        },
                        {
                            "condition": { "type": "domain", "values": ["keep.example"] },
                            "action": { "type": "route", "outbound": "Proxy" }
                        }
                    ],
                    "final": { "type": "route", "outbound": "Proxy" }
                }
            })),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: vec![ProxyRuleSet {
                tag: "custom".into(),
                name: "custom".into(),
                source: ProxyRuleSetSource::Remote {
                    url: "https://example.invalid/custom.yaml".into(),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                },
                read_only: true,
                etag: None,
                last_modified: None,
                raw_sha256: None,
                clash_conversion_verified: true,
                artifact_sha256: Some(meta.sha256.clone()),
                entry_count: Some(meta.entry_count),
                last_checked_at_unix_ms: None,
                last_updated_at_unix_ms: None,
                last_error: None,
            }],
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        db.upsert_proxy_config(&mut cfg, None, false).unwrap();
        let mut app = AppConfig::default();
        app.active_proxy_config_id = Some("nr-sub".to_string());
        db.save_app_config(&app).unwrap();
        drop(db);

        let state = AppState::open_in_dir(dir.path()).unwrap();
        let snap = snapshot(&state, "nr-sub").unwrap();
        assert_eq!(snap.rules.len(), 2);
        assert_eq!(
            snap.rules[0].rule["condition"],
            json!({"type":"rule_set", "tag":"custom", "no_resolve":true})
        );
        let saved = save(
            &state,
            SaveRoutesInput {
                config_id: "nr-sub".to_string(),
                expected_revision: snap.revision,
                rules: snap.rules.clone(),
                final_action: snap.final_action.clone(),
                attach_builtin_rule_set_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.revision, snap.revision + 1);
        drop(state);

        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        let readback = snapshot(&reopened, "nr-sub").unwrap();
        assert_eq!(
            readback.rules[0].rule["condition"],
            json!({"type":"rule_set", "tag":"custom", "no_resolve":true})
        );
        assert_eq!(
            readback.rules[1].rule["condition"],
            json!({"type":"domain", "values":["keep.example"]})
        );
        let cfg = reopened.get_proxy_config("nr-sub").unwrap().unwrap();
        let bundle =
            crate::configuration::compose::build_runtime_config(&app, &cfg, dir.path(), None)
                .unwrap();
        crate::configuration::compose::validate_kernel_candidate(&bundle).unwrap();
        assert_eq!(
            bundle.kernel_config.pointer("/route/rules/0/condition"),
            Some(&json!({"type":"rule_set", "tag":"custom", "no_resolve":true}))
        );
    }
}
