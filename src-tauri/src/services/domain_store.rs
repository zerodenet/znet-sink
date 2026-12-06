use serde::Deserialize;
use std::fs;
use std::path::Path;

use super::{
    app_database, data_dir,
    file_history::{self, Domain, HistoryToken},
};
use crate::errors::{AppError, AppResult};
use crate::models::{
    proxy_config::ProxyConfigProfile, rule_set::RuleSetProfile, subscription::SubscriptionProfile,
};

const PROXY_CONFIGS_FILE: &str = "proxy-configs.json";
const SUBSCRIPTIONS_FILE: &str = "subscriptions.json";
const RULE_SETS_FILE: &str = "rule-sets.json";

#[derive(Default)]
pub struct DomainStoreData {
    pub proxy_configs: Vec<ProxyConfigProfile>,
    pub subscriptions: Vec<SubscriptionProfile>,
    pub rule_sets: Vec<RuleSetProfile>,
}

pub fn load_all_from_dir(dir: &Path) -> AppResult<DomainStoreData> {
    let mut data = load_relational_data_from_dir(dir)?;
    data.rule_sets = load_rule_sets_from_dir(dir)?;
    Ok(data)
}

pub(crate) fn load_relational_data_from_dir(dir: &Path) -> AppResult<DomainStoreData> {
    let relational = app_database::load_domain_data(dir)?;
    Ok(DomainStoreData {
        proxy_configs: relational.proxy_configs,
        subscriptions: relational.subscriptions,
        rule_sets: Vec::new(),
    })
}

pub(crate) fn load_rule_sets_from_dir(dir: &Path) -> AppResult<Vec<RuleSetProfile>> {
    load_rule_sets(&dir.join(RULE_SETS_FILE))
}

fn load_rule_sets(path: &Path) -> AppResult<Vec<RuleSetProfile>> {
    let _history = file_history::acquire(path, Domain::RuleSets)?;
    load_rule_sets_body(path)
}

fn load_rule_sets_body(path: &Path) -> AppResult<Vec<RuleSetProfile>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(path).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to read data store: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    let mut values: Vec<serde_json::Value> =
        serde_json::from_str(&content).map_err(|error| AppError {
            code: "invalid_argument",
            message: format!("failed to parse data store: {error}"),
            details: Some(serde_json::json!({ "path": path.display().to_string() })),
        })?;
    for value in &mut values {
        let Some(object) = value.as_object_mut() else {
            continue;
        };
        if !object.contains_key("semanticIr") {
            if let Some(ir) = object.remove("compiledIr") {
                object.insert("semanticIr".into(), ir);
            }
        }
        if object
            .get("semanticIr")
            .is_none_or(serde_json::Value::is_null)
        {
            let name = object
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("Migrated");
            object.insert(
                "semanticIr".into(),
                serde_json::json!({ "version": 1, "name": name, "rules": [] }),
            );
        }
        let legacy_format = match object
            .get("format")
            .and_then(|value| value.as_str())
            .unwrap_or("auto")
        {
            "zero" | "zero-rule" | "zero-rule-ir" | "zero-rule-ir-v1" => "zero-rule-ir-v1",
            "clash" | "clash-yaml" | "clash-classical" | "clash-classical-yaml" => {
                "clash-classical-yaml"
            }
            _ => "auto",
        }
        .to_string();
        if let Some(source) = object.get_mut("source") {
            if source.get("url").is_some_and(serde_json::Value::is_string) {
                // Current records carry the adapter and fetch preferences on the source.
                // Only legacy sources need their format filled from the profile.
                if source.get("format").is_none() {
                    source["format"] = serde_json::Value::String(legacy_format);
                }
            } else {
                object.remove("source");
            }
        }
        object.remove("format");
        object.remove("ruleCount");
        object.remove("lastUpdatedAtUnixMs");
    }
    serde_json::from_value(serde_json::Value::Array(values)).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("failed to migrate rule set data: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })
}

pub(crate) fn save_subscriptions(items: &[SubscriptionProfile]) -> AppResult<()> {
    save_subscriptions_to_dir(&data_dir()?, items)
}

pub(crate) fn save_subscriptions_authorized(
    items: &[SubscriptionProfile],
    authorize: &dyn Fn() -> AppResult<()>,
) -> AppResult<()> {
    app_database::save_subscriptions_authorized(&data_dir()?, items, authorize)
}

pub(crate) fn save_rule_sets(items: &[RuleSetProfile]) -> AppResult<()> {
    save_rule_sets_to_dir(&data_dir()?, items)
}

pub fn save_proxy_configs_to_dir(dir: &Path, items: &[ProxyConfigProfile]) -> AppResult<()> {
    app_database::save_proxy_configs(dir, items)
}

pub fn save_subscriptions_to_dir(dir: &Path, items: &[SubscriptionProfile]) -> AppResult<()> {
    app_database::save_subscriptions(dir, items)
}

pub fn save_rule_sets_to_dir(dir: &Path, items: &[RuleSetProfile]) -> AppResult<()> {
    let path = dir.join(RULE_SETS_FILE);
    let content = serde_json::to_vec_pretty(items)
        .map_err(|_| AppError::internal("rule sets encoding failed"))?;
    let mut history = file_history::acquire(&path, Domain::RuleSets)?;
    read_rule_sets_locked(&history)?;
    history.mutate(&content, None, None, || {
        super::atomic_file::write(&path, &content)
            .map_err(|_| AppError::internal("rule sets file could not be published"))
    })?;
    Ok(())
}

pub(crate) fn save_rule_sets_authorized(
    items: &[RuleSetProfile],
    authorize: &dyn Fn() -> AppResult<()>,
) -> AppResult<()> {
    let path = data_dir()?.join(RULE_SETS_FILE);
    let content = serde_json::to_vec_pretty(items)
        .map_err(|_| AppError::internal("rule sets encoding failed"))?;
    let mut history = file_history::acquire(&path, Domain::RuleSets)?;
    read_rule_sets_locked(&history)?;
    authorize()?;
    history.mutate(&content, None, None, || {
        super::atomic_file::write_authorized(&path, &content, authorize)
    })?;
    Ok(())
}

pub(crate) fn save_relational_data(
    proxy_configs: &[ProxyConfigProfile],
    subscriptions: &[SubscriptionProfile],
) -> AppResult<()> {
    app_database::save_domain_data(&data_dir()?, proxy_configs, subscriptions)
}

pub(crate) fn save_relational_data_to_dir(
    dir: &Path,
    profiles: &[ProxyConfigProfile],
    subscriptions: &[SubscriptionProfile],
) -> AppResult<()> {
    app_database::save_domain_data(dir, profiles, subscriptions)
}

pub(crate) fn legacy_proxy_configs_path(dir: &Path) -> std::path::PathBuf {
    dir.join(PROXY_CONFIGS_FILE)
}

pub(crate) fn legacy_subscriptions_path(dir: &Path) -> std::path::PathBuf {
    dir.join(SUBSCRIPTIONS_FILE)
}

pub(crate) fn load_legacy_vec<T>(path: &Path) -> AppResult<Vec<T>>
where
    T: for<'de> Deserialize<'de>,
{
    if !path.exists() {
        return Ok(Vec::new());
    }

    let content = fs::read_to_string(path).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to read data store: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;

    serde_json::from_str(&content).map_err(|error| AppError {
        code: "invalid_argument",
        message: format!("failed to parse data store: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })
}

pub(crate) fn current_rule_set_history(dir: &Path) -> AppResult<HistoryToken> {
    file_history::acquire(&dir.join(RULE_SETS_FILE), Domain::RuleSets)?.token()
}
pub(crate) fn read_rule_sets_locked(guard: &file_history::Guard) -> AppResult<Vec<RuleSetProfile>> {
    if guard.domain() != Domain::RuleSets {
        return Err(AppError::invalid_argument("incorrect file history domain"));
    }
    load_rule_sets_body(guard.path())
}

/// Publish a fixed migration candidate using its original held history guard.
/// Artifact generations stay on disk: an existing runtime may still map them.
pub(crate) fn save_rule_sets_owned_locked(
    guard: &mut file_history::Guard,
    items: &[RuleSetProfile],
    owner: &str,
) -> AppResult<file_history::WriteReceipt> {
    read_rule_sets_locked(guard)?;
    let content = serde_json::to_vec_pretty(items)
        .map_err(|_| AppError::internal("rule sets encoding failed"))?;
    let path = guard.path().to_path_buf();
    guard
        .mutate(&content, None, Some(owner), || {
            super::atomic_file::write(&path, &content)
                .map_err(|_| AppError::internal("rule sets file could not be published"))
        })
        .map(|(_, receipt)| receipt)
}
