//! Stable client-owned paths; the kernel alone reads and writes node identities.
use crate::errors::{AppError, AppResult};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

/// Materialize defaults without touching disk or rewriting explicit paths.
/// Returning these paths in the editor preserves the identity when a tag is renamed.
pub(crate) fn materialize(rows: &[Value], data_dir: &Path) -> AppResult<Vec<Value>> {
    let mut rows = rows.to_vec();
    for row in &mut rows {
        if row["protocol"]["type"] != "tailscale"
            || row["protocol"]
                .get("state_path")
                .is_some_and(|v| !v.is_null())
        {
            continue;
        }
        let Some(tag) = row["tag"].as_str().filter(|tag| !tag.is_empty()) else {
            continue; // Keep malformed saved definitions available for repair.
        };
        if !data_dir.is_absolute() {
            return Err(AppError::invalid_argument("端点状态目录必须为绝对路径"));
        }
        // Never place user tags into filesystem paths. No profile ID: these
        // definitions belong to the client, and survive profile switches.
        let key = format!("{:x}", Sha256::digest(format!("tailscale-state-v1:{tag}")));
        let path = data_dir
            .join("endpoint-state")
            .join("tailscale")
            .join(format!("{key}.json"));
        let path = path
            .to_str()
            .ok_or_else(|| AppError::invalid_argument("端点状态目录包含无法编码的字符"))?;
        row["protocol"]["state_path"] = Value::String(path.to_owned());
    }
    Ok(rows)
}

/// Only materialize client-owned endpoints, after source collision validation.
pub(crate) fn apply(config: &mut Value, rows: &[Value], data_dir: &Path) -> AppResult<()> {
    let materialized = materialize(rows, data_dir)?;
    if let Some(endpoints) = config.get_mut("endpoints").and_then(Value::as_array_mut) {
        for endpoint in endpoints {
            if let Some(local) = materialized
                .iter()
                .find(|row| row["tag"] == endpoint["tag"] && row["protocol"]["type"] == "tailscale")
            {
                if let Some(path) = local["protocol"].get("state_path") {
                    endpoint["protocol"]["state_path"] = path.clone();
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "endpoint_state_tests.rs"]
mod tests;
