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

/// Ensure parent directories exist on disk for client-managed Tailscale
/// `state_path` entries so first enrollment never fails if Zero expects the
/// directory to exist already.
pub(crate) fn ensure_parent_dirs(rows: &[Value], data_dir: &Path) -> AppResult<()> {
    let managed_root = data_dir.join("endpoint-state").join("tailscale");
    for row in rows {
        if row["protocol"]["type"] != "tailscale" {
            continue;
        }
        let Some(state_path) = row["protocol"].get("state_path").and_then(Value::as_str) else {
            continue;
        };
        let path = Path::new(state_path);
        if path.starts_with(&managed_root) {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|error| {
                    AppError::internal(format!("创建 Tailscale 状态目录失败：{error}"))
                })?;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleIdentityStatus {
    pub exists: bool,
    pub managed: bool,
    pub state_path: Option<String>,
}

fn is_within_managed_tailscale_root(path: &Path, data_dir: &Path) -> bool {
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return false;
    }
    let managed_root = data_dir.join("endpoint-state").join("tailscale");
    let canonical_root =
        std::fs::canonicalize(&managed_root).unwrap_or_else(|_| managed_root.clone());
    path.starts_with(&managed_root) || path.starts_with(&canonical_root)
}

/// Inspect whether a Tailscale device identity file actually exists on disk
/// (non-empty regular file) and whether it lies in the client-managed directory.
/// Never treats a non-empty `state_path` string alone as proof of enrollment.
pub(crate) fn inspect_tailscale_identity(
    state_path: Option<&str>,
    data_dir: &Path,
) -> TailscaleIdentityStatus {
    let Some(trimmed) = state_path.map(str::trim).filter(|s| !s.is_empty()) else {
        return TailscaleIdentityStatus {
            exists: false,
            managed: true,
            state_path: None,
        };
    };
    let path = Path::new(trimmed);
    let has_parent_dir = path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir));
    let managed = is_within_managed_tailscale_root(path, data_dir);
    let exists = !has_parent_dir
        && std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0);
    TailscaleIdentityStatus {
        exists,
        managed,
        state_path: Some(trimmed.to_string()),
    }
}

/// Safely delete a client-managed Tailscale device identity file so the user
/// can re-enroll with a fresh Auth Key without leaving stale node keys behind.
/// Refuses to delete any path outside `<data_dir>/endpoint-state/tailscale/`.
pub(crate) fn reset_managed_state_file(state_path: &str, data_dir: &Path) -> AppResult<bool> {
    let path = Path::new(state_path.trim());
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(AppError::invalid_argument("非法的状态文件路径"));
    }
    if !is_within_managed_tailscale_root(path, data_dir) {
        return Err(AppError::invalid_argument(
            "仅允许重置客户端自动管理的 Tailscale 状态文件",
        ));
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(AppError::internal(format!(
            "删除 Tailscale 状态文件失败：{error}"
        ))),
    }
}

#[cfg(test)]
#[path = "endpoint_state_tests.rs"]
mod tests;
