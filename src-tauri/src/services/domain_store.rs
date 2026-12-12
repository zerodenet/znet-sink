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

pub(crate) fn load_all() -> AppResult<DomainStoreData> {
    load_all_from_dir(&data_dir()?)
}

pub fn load_all_from_dir(dir: &Path) -> AppResult<DomainStoreData> {
    let relational = app_database::load_domain_data(dir)?;
    Ok(DomainStoreData {
        proxy_configs: relational.proxy_configs,
        subscriptions: relational.subscriptions,
        rule_sets: load_rule_sets(&dir.join(RULE_SETS_FILE))?,
    })
}

fn load_rule_sets(path: &Path) -> AppResult<Vec<RuleSetProfile>> {
    let _history = file_history::acquire(path, Domain::RuleSets)?;
    load_rule_sets_body(path)
}

fn load_rule_sets_body(path: &Path) -> AppResult<Vec<RuleSetProfile>> {
    #[cfg(target_os = "android")]
    {
        load_rule_sets_android_strict(path)
    }
    #[cfg(not(target_os = "android"))]
    {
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
}

/// Android v1 has zero legacy rule-set migration branches (S3 / P1-T2-2):
/// - I/O read failures remain fail-closed (`io_error`) and never silently clear data.
/// - Format/deserialization failures first preserve the original file intact by renaming
///   it to `rule-sets.json.legacy-<ts>` (fail-closed if the backup rename itself fails),
///   emit a structured diagnostic, and only then initialize an empty current-schema list
///   so subsequent rule-set writes never overwrite the original file.
#[cfg(any(target_os = "android", test))]
fn load_rule_sets_android_strict(path: &Path) -> AppResult<Vec<RuleSetProfile>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(path).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to read data store: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    match serde_json::from_str::<Vec<RuleSetProfile>>(&content) {
        Ok(items) => Ok(items),
        Err(error) => {
            preserve_legacy_rule_sets_file(path, &error)?;
            Ok(Vec::new())
        }
    }
}

#[cfg(any(target_os = "android", test))]
fn preserve_legacy_rule_sets_file(
    path: &Path,
    parse_error: &serde_json::Error,
) -> AppResult<std::path::PathBuf> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(RULE_SETS_FILE);
    let nonce = super::common::now_unix_ms();
    let mut backup = path.with_file_name(format!("{file_name}.legacy-{nonce}"));
    let mut counter = 1u32;
    while backup.exists() {
        backup = path.with_file_name(format!("{file_name}.legacy-{nonce}-{counter}"));
        counter += 1;
    }
    fs::rename(path, &backup).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to preserve legacy android rule sets file: {error}"),
        details: Some(serde_json::json!({
            "schema": "znet.android-legacy-data.v1",
            "kind": "legacy_rule_sets_json",
            "path": path.display().to_string(),
            "backupPath": backup.display().to_string(),
            "parseError": parse_error.to_string(),
        })),
    })?;
    crate::services::launch_trace::mark("legacy_rule_sets_preserved");
    crate::services::logs::znet_log(
        None,
        crate::models::logs::LogLevel::Warn,
        format!(
            "legacy_rule_sets_unmigrated: path={} preserved_path={} error={parse_error} action=preserved_renamed_legacy",
            path.display(),
            backup.display(),
        ),
    );
    Ok(backup)
}

pub(crate) fn save_subscriptions(items: &[SubscriptionProfile]) -> AppResult<()> {
    save_subscriptions_to_dir(&data_dir()?, items)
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
    if guard.domain() != Domain::RuleSets {
        return Err(AppError::invalid_argument("incorrect file history domain"));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rule_set::RuleSetSourceState;

    fn sample_rule_set(id: &str) -> RuleSetProfile {
        RuleSetProfile {
            id: id.to_string(),
            name: "Fresh Rule Set".to_string(),
            enabled: true,
            built_in: false,
            provenance: None,
            managed_by_subscription_id: None,
            common_binding: None,
            semantic_ir: serde_json::json!({
                "version": 1,
                "name": "Fresh Rule Set",
                "rules": [],
            }),
            source: None,
            source_state: RuleSetSourceState::default(),
            artifact: None,
            updated_at_unix_ms: 100,
            last_sync_at_unix_ms: None,
            last_error: None,
        }
    }

    #[test]
    fn android_strict_rule_sets_load_preserves_corrupt_json_as_legacy_backup_and_never_overwrites_it(
    ) {
        let temp = tempfile::tempdir().expect("tempdir");
        let dir = temp.path();
        let path = dir.join(RULE_SETS_FILE);
        let corrupt_payload = b"[{ \"id\": \"legacy-1\", \"compiledIr\": { broken json";
        fs::write(&path, corrupt_payload).expect("write corrupt rule-sets.json");

        let loaded = {
            let _history = file_history::acquire(&path, Domain::RuleSets).expect("history lock");
            load_rule_sets_android_strict(&path).expect("corrupt json preserved as legacy backup")
        };
        assert!(loaded.is_empty());
        assert!(
            !path.exists(),
            "corrupt original file should be moved out of rule-sets.json before fresh writes"
        );

        let legacy_backups: Vec<_> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|entry| {
                entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("rule-sets.json.legacy-"))
            })
            .collect();
        assert_eq!(legacy_backups.len(), 1, "expected one legacy backup file");
        let backup_path = &legacy_backups[0];
        assert_eq!(
            fs::read(backup_path).expect("read backup"),
            corrupt_payload,
            "legacy backup must retain exact original bytes"
        );

        // Subsequent rule-set writes must create a fresh rule-sets.json without touching backup.
        save_rule_sets_to_dir(dir, &[sample_rule_set("fresh-1")])
            .expect("save fresh rule sets after legacy backup");
        assert!(path.exists());
        let reloaded = load_rule_sets_android_strict(&path).expect("reload fresh rule sets");
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].id, "fresh-1");
        assert_eq!(
            fs::read(backup_path).expect("re-read backup after save"),
            corrupt_payload,
            "subsequent saves must never overwrite or delete the legacy backup"
        );
    }

    #[test]
    fn android_strict_rule_sets_load_propagates_io_errors_without_silently_clearing() {
        let temp = tempfile::tempdir().expect("tempdir");
        let dir = temp.path();
        let path = dir.join(RULE_SETS_FILE);
        // Creating a directory at the file path deterministically forces an OS I/O read error.
        fs::create_dir(&path).expect("create directory at rule-sets.json");

        let err = load_rule_sets_android_strict(&path)
            .expect_err("I/O error must propagate instead of silently returning empty");
        assert_eq!(err.code, "io_error");
        assert!(path.is_dir(), "original path must remain untouched");
        let any_legacy = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("rule-sets.json.legacy-"))
            });
        assert!(
            !any_legacy,
            "I/O failure must not rename or create a legacy backup"
        );
    }
}
