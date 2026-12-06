//! Compatibility for settings rewritten by builds that omitted the endpoint library.
use std::{fs, path::Path};

use serde_json::Value;

use super::backup_path;
use crate::configuration::user_endpoints;
use crate::errors::{AppError, AppResult};

const FIELD: &str = "userEndpoints";

pub(super) struct Recovery {
    pub(super) content: Vec<u8>,
    pub(super) rows: Vec<Value>,
}

pub(super) fn project(path: &Path, raw: &[u8]) -> AppResult<Option<Recovery>> {
    let mut document: Value = serde_json::from_slice(raw)
        .map_err(|_| AppError::internal("app config decoding failed"))?;
    if document.get(FIELD).is_some() {
        return Ok(None);
    }
    let Some(rows) = saved_rows(path)? else {
        return Ok(None);
    };
    document[FIELD] = Value::Array(rows.clone());
    let content = serde_json::to_vec_pretty(&document)
        .map_err(|_| AppError::internal("app config encoding failed"))?;
    Ok(Some(Recovery { content, rows }))
}

// The immediate settings backup is authoritative when it carries the library.
// Older kernel transactions are considered only when both settings files omit it.
fn saved_rows(path: &Path) -> AppResult<Option<Vec<Value>>> {
    let Some(value) = read_field(&backup_path(path)).or_else(|| rollback_field(path)) else {
        return Ok(None);
    };
    let rows = serde_json::from_value::<Vec<Value>>(value)
        .map_err(|_| AppError::invalid_argument("保存的独立端点库格式无效"))?;
    user_endpoints::validate(&rows)?;
    Ok(Some(rows))
}

fn read_field(path: &Path) -> Option<Value> {
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut document: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    document.as_object_mut()?.remove(FIELD)
}

fn rollback_field(path: &Path) -> Option<Value> {
    let root = path.parent()?.join("kernel-rollback");
    if !fs::symlink_metadata(&root).ok()?.is_dir() {
        return None;
    }
    let mut snapshots = fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with("upgrade-")
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
        .filter_map(|entry| {
            let snapshot = entry.path().join("previous-app-config.json");
            let modified = fs::symlink_metadata(&snapshot).ok()?.modified().ok()?;
            Some((modified, snapshot))
        })
        .collect::<Vec<_>>();
    snapshots.sort_unstable_by(|left, right| right.cmp(left));
    snapshots
        .iter()
        .find_map(|(_, snapshot)| read_field(snapshot))
}
