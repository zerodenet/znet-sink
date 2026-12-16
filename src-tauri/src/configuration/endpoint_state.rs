//! Stable client-owned paths; the kernel alone reads and writes node identities.
use crate::errors::{AppError, AppResult};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

/// Upper bound when inspecting a Tailscale `NodeState` JSON file (~300 bytes in practice).
/// Matches Zero's `MAX_STATE_FILE_BYTES` (64 KiB) in `protocols/tailscale/src/state.rs`.
const MAX_TAILSCALE_STATE_BYTES: u64 = 64 * 1024;
const SUPPORTED_STATE_FORMAT_VERSION: u32 = 1;

#[cfg(windows)]
fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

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

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TailscaleIdentityState {
    /// No local identity file exists at the target path.
    Absent,
    /// File exists, is readable, and matches Zero's `NodeState` v1 schema.
    /// This confirms local cryptographic material is structurally usable, not
    /// that the control plane has currently authorized or connected the node.
    ValidLocal,
    /// File exists on disk but is empty, oversized, truncated, malformed JSON,
    /// or missing/invalid required Zero `NodeState` v1 fields.
    Corrupt,
    /// File is valid JSON declaring a schema version newer than v1.
    IncompatibleVersion,
    /// Path is invalid, points to a non-regular file (e.g. directory), or
    /// cannot be read (e.g. permission denied).
    Unreadable,
}

#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleIdentityStatus {
    pub status: TailscaleIdentityState,
    pub file_exists: bool,
    pub local_identity_valid: bool,
    /// Backwards-compatible flag: strictly mirrors `local_identity_valid` so
    /// corrupt, incompatible, or unreadable files are never mistaken for a
    /// reusable local identity.
    pub exists: bool,
    pub managed: bool,
    pub state_path: Option<String>,
    pub format_version: Option<u32>,
    pub reason_code: Option<String>,
}

impl TailscaleIdentityStatus {
    pub(crate) fn absent(managed: bool, state_path: Option<String>) -> Self {
        Self {
            status: TailscaleIdentityState::Absent,
            file_exists: false,
            local_identity_valid: false,
            exists: false,
            managed,
            state_path,
            format_version: None,
            reason_code: None,
        }
    }

    fn build(
        status: TailscaleIdentityState,
        file_exists: bool,
        managed: bool,
        state_path: Option<String>,
        format_version: Option<u32>,
        reason_code: Option<&str>,
    ) -> Self {
        let local_identity_valid = status == TailscaleIdentityState::ValidLocal;
        Self {
            status,
            file_exists,
            local_identity_valid,
            exists: local_identity_valid,
            managed,
            state_path,
            format_version,
            reason_code: reason_code.map(str::to_owned),
        }
    }
}

struct ZeroizedString(String);

impl Drop for ZeroizedString {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl<'de> Deserialize<'de> for ZeroizedString {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self)
    }
}

fn deserialize_present_version<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default, deserialize_with = "deserialize_present_version")]
    version: Option<Value>,
}

#[derive(Deserialize)]
struct NodeStateV1Probe {
    #[serde(default)]
    machine_private: Option<ZeroizedString>,
    #[serde(default)]
    node_private: Option<ZeroizedString>,
    #[serde(default)]
    backend_log_id: Option<ZeroizedString>,
}

fn is_valid_tailscale_private_key(text: &str) -> bool {
    const PREFIX: &str = "privkey:";
    let Some(body) = text
        .get(..PREFIX.len())
        .filter(|head| head.eq_ignore_ascii_case(PREFIX))
        .map(|_| &text[PREFIX.len()..])
    else {
        return false;
    };
    body.len() == 64
        && body.bytes().all(|byte| byte.is_ascii_hexdigit())
        && body.bytes().any(|byte| byte != b'0')
}

fn is_valid_backend_log_id(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_tailscale_state_bytes(
    bytes: &[u8],
    managed: bool,
    state_path: Option<String>,
) -> TailscaleIdentityStatus {
    if bytes.is_empty() {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Corrupt,
            true,
            managed,
            state_path,
            None,
            Some("empty_file"),
        );
    }

    let version_probe: VersionProbe = match serde_json::from_slice(bytes) {
        Ok(probe) => probe,
        Err(_) => {
            return TailscaleIdentityStatus::build(
                TailscaleIdentityState::Corrupt,
                true,
                managed,
                state_path,
                None,
                Some("invalid_json"),
            );
        }
    };

    let format_version = match version_probe.version {
        None => SUPPORTED_STATE_FORMAT_VERSION,
        Some(value) => match value.as_u64().and_then(|num| u32::try_from(num).ok()) {
            Some(0) => {
                return TailscaleIdentityStatus::build(
                    TailscaleIdentityState::Corrupt,
                    true,
                    managed,
                    state_path,
                    Some(0),
                    Some("invalid_version"),
                );
            }
            Some(v) if v > SUPPORTED_STATE_FORMAT_VERSION => {
                return TailscaleIdentityStatus::build(
                    TailscaleIdentityState::IncompatibleVersion,
                    true,
                    managed,
                    state_path,
                    Some(v),
                    Some("unsupported_version"),
                );
            }
            Some(v) => v,
            None => {
                return TailscaleIdentityStatus::build(
                    TailscaleIdentityState::Corrupt,
                    true,
                    managed,
                    state_path,
                    None,
                    Some("invalid_version"),
                );
            }
        },
    };

    let state: NodeStateV1Probe = match serde_json::from_slice(bytes) {
        Ok(parsed) => parsed,
        Err(_) => {
            return TailscaleIdentityStatus::build(
                TailscaleIdentityState::Corrupt,
                true,
                managed,
                state_path,
                Some(format_version),
                Some("invalid_fields"),
            );
        }
    };

    let (Some(machine_private), Some(node_private), Some(backend_log_id)) = (
        state.machine_private.as_ref(),
        state.node_private.as_ref(),
        state.backend_log_id.as_ref(),
    ) else {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Corrupt,
            true,
            managed,
            state_path,
            Some(format_version),
            Some("missing_fields"),
        );
    };

    if !is_valid_tailscale_private_key(&machine_private.0)
        || !is_valid_tailscale_private_key(&node_private.0)
    {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Corrupt,
            true,
            managed,
            state_path,
            Some(format_version),
            Some("invalid_key"),
        );
    }

    if !is_valid_backend_log_id(&backend_log_id.0) {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Corrupt,
            true,
            managed,
            state_path,
            Some(format_version),
            Some("invalid_backend_log_id"),
        );
    }

    TailscaleIdentityStatus::build(
        TailscaleIdentityState::ValidLocal,
        true,
        managed,
        state_path,
        Some(format_version),
        None,
    )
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

/// Inspect a Tailscale device identity file on disk and validate whether it
/// conforms to Zero's `NodeState` v1 format without exposing any secret bytes.
///
/// Distinguishes absent, structurally valid local identity, corrupt/truncated
/// content, unsupported future schema version, and unreadable/permission errors.
pub(crate) fn inspect_tailscale_identity(
    state_path: Option<&str>,
    data_dir: &Path,
) -> TailscaleIdentityStatus {
    let Some(trimmed) = state_path.map(str::trim).filter(|s| !s.is_empty()) else {
        return TailscaleIdentityStatus::absent(true, None);
    };
    let path_str = Some(trimmed.to_string());
    let path = Path::new(trimmed);
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Unreadable,
            false,
            false,
            path_str,
            None,
            Some("invalid_path"),
        );
    }
    let managed = is_within_managed_tailscale_root(path, data_dir);
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return TailscaleIdentityStatus::absent(managed, path_str);
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return TailscaleIdentityStatus::build(
                TailscaleIdentityState::Unreadable,
                false,
                managed,
                path_str,
                None,
                Some("permission_denied"),
            );
        }
        Err(_) => {
            return TailscaleIdentityStatus::build(
                TailscaleIdentityState::Unreadable,
                false,
                managed,
                path_str,
                None,
                Some("io_error"),
            );
        }
    };
    if is_symlink_or_reparse(&metadata) {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Unreadable,
            true,
            managed,
            path_str,
            None,
            Some("symlink"),
        );
    }
    if !metadata.is_file() {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Unreadable,
            false,
            managed,
            path_str,
            None,
            Some("not_a_file"),
        );
    }
    if metadata.len() == 0 {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Corrupt,
            true,
            managed,
            path_str,
            None,
            Some("empty_file"),
        );
    }
    if metadata.len() > MAX_TAILSCALE_STATE_BYTES {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Corrupt,
            true,
            managed,
            path_str,
            None,
            Some("oversized_file"),
        );
    }

    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return TailscaleIdentityStatus::absent(managed, path_str);
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return TailscaleIdentityStatus::build(
                TailscaleIdentityState::Unreadable,
                true,
                managed,
                path_str,
                None,
                Some("permission_denied"),
            );
        }
        Err(_) => {
            return TailscaleIdentityStatus::build(
                TailscaleIdentityState::Unreadable,
                true,
                managed,
                path_str,
                None,
                Some("io_error"),
            );
        }
    };

    let mut raw = Zeroizing::new(Vec::with_capacity(
        usize::try_from(metadata.len()).unwrap_or(512).min(4096),
    ));
    let mut limited = (&mut file).take(MAX_TAILSCALE_STATE_BYTES + 1);
    if let Err(error) = limited.read_to_end(&mut raw) {
        let reason = if error.kind() == std::io::ErrorKind::PermissionDenied {
            "permission_denied"
        } else {
            "io_error"
        };
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Unreadable,
            true,
            managed,
            path_str,
            None,
            Some(reason),
        );
    }
    if raw.len() as u64 > MAX_TAILSCALE_STATE_BYTES {
        return TailscaleIdentityStatus::build(
            TailscaleIdentityState::Corrupt,
            true,
            managed,
            path_str,
            None,
            Some("oversized_file"),
        );
    }

    validate_tailscale_state_bytes(&raw, managed, path_str)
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
    match std::fs::symlink_metadata(path) {
        Ok(meta) if is_symlink_or_reparse(&meta) => {
            return Err(AppError::invalid_argument(
                "拒绝重置符号链接类型的 Tailscale 状态路径",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(AppError::internal(format!(
                "检查 Tailscale 状态文件失败：{error}"
            )));
        }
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
