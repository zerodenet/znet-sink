use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::errors::{AppError, AppResult};
use crate::services::atomic_file;

#[derive(Serialize, Deserialize)]
struct BackupEntry {
    name: String,
    existed: bool,
}

fn default_receipt_kernel_id() -> String {
    crate::kernel::DEFAULT_KERNEL_ID.to_string()
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    #[serde(default = "default_receipt_kernel_id")]
    kernel_id: String,
    target: PathBuf,
    state: String,
    owner_pid: u32,
    entries: Vec<BackupEntry>,
}

/// A durable copy of every file touched by an upgrade. Kept on disk after
/// success and after a failed rollback so recovery never depends on staging.
pub struct BundleTransaction {
    backup: PathBuf,
    receipt: Receipt,
}

static ACTIVE: OnceLock<Mutex<BTreeSet<PathBuf>>> = OnceLock::new();

fn active() -> &'static Mutex<BTreeSet<PathBuf>> {
    ACTIVE.get_or_init(|| Mutex::new(BTreeSet::new()))
}

impl Drop for BundleTransaction {
    fn drop(&mut self) {
        if let Ok(mut active) = active().lock() {
            active.remove(&self.backup);
        }
    }
}

/// Only an in-memory live transaction may launch its uncommitted candidate.
/// PID equality is insufficient after an interrupted upgrade or PID reuse.
pub fn ensure_no_interrupted_upgrade(backup_root: &Path) -> AppResult<()> {
    ensure_no_interrupted_upgrade_for(backup_root, None)
}

/// Check interrupted upgrade receipts scoped to `kernel_id` when provided.
/// Receipts belonging to a different kernel do not block starting an unrelated
/// kernel, while corrupted or unreadable receipts always fail closed.
pub fn ensure_no_interrupted_upgrade_for(
    backup_root: &Path,
    kernel_id: Option<&str>,
) -> AppResult<()> {
    let target_kernel = kernel_id.map(crate::kernel::normalize_kernel_id);
    let directories = match fs::read_dir(backup_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(storage_error(error)),
    };
    for entry in directories {
        let entry = entry.map_err(storage_error)?;
        // Finder and other tools may leave unrelated ordinary files here.
        // Keep examining upgrade-* entries and symlinks as before, so an
        // interrupted transaction cannot be hidden by changing its type.
        let file_type = entry.file_type().map_err(storage_error)?;
        let is_upgrade = entry.file_name().to_string_lossy().starts_with("upgrade-");
        if file_type.is_file() && !is_upgrade {
            continue;
        }
        let backup = entry.path();
        // Windows reports file/receipt.json as NotFound while Unix reports
        // NotADirectory. Do not let either error classify a damaged reserved
        // transaction entry as an unrelated backup without a receipt.
        if is_upgrade && !file_type.is_dir() {
            return Err(AppError {
                code: "kernel_upgrade_recovery_required",
                message: format!("内核升级备份类型异常，请先检查备份：{}", backup.display()),
                details: Some(serde_json::json!({"backupPath": backup})),
            });
        }
        if active()
            .lock()
            .map_err(|_| AppError::internal("kernel transaction lock poisoned"))?
            .contains(&backup)
        {
            continue;
        }
        let receipt_path = backup.join("receipt.json");
        let bytes = match fs::read(&receipt_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if is_upgrade {
                    return Err(AppError {
                        code: "kernel_upgrade_recovery_required",
                        message: format!("内核升级记录缺失，请先检查备份：{}", backup.display()),
                        details: Some(serde_json::json!({"backupPath": backup})),
                    });
                }
                continue;
            }
            Err(error) => return Err(storage_error(error)),
        };
        let receipt: Receipt = serde_json::from_slice(&bytes).map_err(|_| AppError {
            code: "kernel_upgrade_recovery_required",
            message: format!("内核升级记录无法读取，请先检查备份：{}", backup.display()),
            details: Some(serde_json::json!({"backupPath": backup})),
        })?;
        if let Some(expected_kernel) = target_kernel.as_deref() {
            if crate::kernel::normalize_kernel_id(&receipt.kernel_id) != expected_kernel {
                continue;
            }
        }
        if !matches!(
            receipt.state.as_str(),
            "committed" | "rolled_back" | "cancelled"
        ) {
            return Err(AppError {
                code: "kernel_upgrade_recovery_required",
                message: format!(
                    "检测到未完成的内核升级，已暂停启动和再次升级；请先从备份恢复：{}",
                    backup.display()
                ),
                details: Some(serde_json::json!({
                    "backupPath": backup,
                    "state": receipt.state,
                    "kernelId": receipt.kernel_id
                })),
            });
        }
    }
    Ok(())
}

impl BundleTransaction {
    pub fn prepare(target: &Path, backup_root: &Path, names: &[String]) -> AppResult<Self> {
        ensure_no_interrupted_upgrade(backup_root)?;
        fs::create_dir_all(backup_root).map_err(storage_error)?;
        let workspace = tempfile::Builder::new()
            .prefix("upgrade-")
            .tempdir_in(backup_root)
            .map_err(storage_error)?;
        let mut entries = Vec::new();
        for name in names.iter().collect::<BTreeSet<_>>() {
            if !super::safe_runtime_file_name(name) {
                return Err(AppError::invalid_argument(
                    "invalid kernel backup file name",
                ));
            }
            let path = target.join(name);
            let existed = match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => true,
                Ok(_) => return Err(super::runtime_file_conflict(&path)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(storage_error(error)),
            };
            if existed {
                atomic_file::copy(&path, &workspace.path().join("files").join(name))
                    .map_err(storage_error)?;
            }
            entries.push(BackupEntry {
                name: name.clone(),
                existed,
            });
        }
        let receipt = Receipt {
            kernel_id: default_receipt_kernel_id(),
            target: target.to_owned(),
            state: "pending".into(),
            owner_pid: std::process::id(),
            entries,
        };
        write_receipt(workspace.path(), &receipt)?;
        let backup = workspace.keep();
        active()
            .lock()
            .map_err(|_| AppError::internal("kernel transaction lock poisoned"))?
            .insert(backup.clone());
        Ok(Self { backup, receipt })
    }

    pub fn backup_path(&self) -> &Path {
        &self.backup
    }

    pub fn preserve_config(&self, config: &crate::models::app_config::AppConfig) -> AppResult<()> {
        let bytes = serde_json::to_vec_pretty(config)
            .map_err(|error| AppError::internal(error.to_string()))?;
        atomic_file::write(&self.backup.join("previous-app-config.json"), &bytes)
            .map_err(storage_error)
    }

    pub fn commit(&mut self) -> AppResult<()> {
        self.receipt.state = "committed".into();
        write_receipt(&self.backup, &self.receipt)?;
        if let Some(backup_root) = self.backup.parent() {
            prune_old_backups(backup_root, &self.backup);
        }
        Ok(())
    }

    /// Cancel preparation before any install/stop mutation. Never rewrite a
    /// binary that may still be running just because saving its config failed.
    pub fn cancel_prepared(&mut self) -> AppResult<()> {
        self.receipt.state = "cancelled".into();
        write_receipt(&self.backup, &self.receipt)
    }

    pub fn rollback(&mut self) -> AppResult<()> {
        self.restore_files()?;
        self.mark_rolled_back()
    }

    fn restore_files(&self) -> AppResult<()> {
        let _files = super::install::lock_installed_files()?;
        let mut failures = Vec::new();
        for entry in &self.receipt.entries {
            let target = self.receipt.target.join(&entry.name);
            let result = if entry.existed {
                let source = self.backup.join("files").join(&entry.name);
                restore_file(&source, &target)
            } else {
                match fs::remove_file(&target) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(storage_error(error)),
                }
            };
            if let Err(error) = result {
                failures.push(format!("{}: {}", entry.name, error.message));
            }
        }
        if !failures.is_empty() {
            return Err(AppError::internal(format!(
                "kernel rollback incomplete; backup retained at {}: {}",
                self.backup.display(),
                failures.join("; ")
            )));
        }
        Ok(())
    }

    fn mark_rolled_back(&mut self) -> AppResult<()> {
        self.receipt.state = "rolled_back".into();
        write_receipt(&self.backup, &self.receipt)?;
        if let Some(backup_root) = self.backup.parent() {
            prune_old_backups(backup_root, &self.backup);
        }
        Ok(())
    }
}

pub struct InterruptedUpgradeReport {
    pub backup_path: PathBuf,
    pub state: String,
    pub can_restore_backup: bool,
    pub message: String,
}

#[derive(Debug)]
pub struct RecoveredInterruptedUpgrade {
    pub backup_path: PathBuf,
    pub restored_files: bool,
    pub restored_config: bool,
    pub previous_app_config: Option<crate::models::app_config::AppConfig>,
}

/// Inspect `backup_root` for any non-active interrupted upgrade entry that
/// currently blocks kernel startup or new upgrades.
pub fn inspect_interrupted_upgrade(
    backup_root: &Path,
) -> AppResult<Option<InterruptedUpgradeReport>> {
    match ensure_no_interrupted_upgrade(backup_root) {
        Ok(()) => Ok(None),
        Err(error) if error.code == "kernel_upgrade_recovery_required" => {
            let backup_path = error
                .details
                .as_ref()
                .and_then(|d| d.get("backupPath"))
                .and_then(|v| v.as_str())
                .map(PathBuf::from)
                .unwrap_or_else(|| backup_root.to_path_buf());
            let receipt_state = error
                .details
                .as_ref()
                .and_then(|d| d.get("state"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let can_restore_backup = receipt_state.is_some()
                && backup_path.is_dir()
                && backup_path.join("receipt.json").is_file();
            Ok(Some(InterruptedUpgradeReport {
                backup_path,
                state: receipt_state.unwrap_or_else(|| "damaged".to_string()),
                can_restore_backup,
                message: error.message,
            }))
        }
        Err(error) => Err(error),
    }
}

/// Recover all interrupted upgrade entries under `backup_root`.
/// - Valid non-terminal `receipt.json` entries are rolled back to their
///   preserved backup files and marked `rolled_back`.
/// - Corrupted/damaged `upgrade-*` entries without a parseable receipt are
///   quarantined to `recovered-<name>` (outside the `upgrade-*` prefix) so
///   the user is never permanently deadlocked while keeping forensic evidence.
#[cfg(test)]
pub fn recover_interrupted_upgrade(
    backup_root: &Path,
) -> AppResult<Option<RecoveredInterruptedUpgrade>> {
    recover_interrupted_upgrade_with(backup_root, |_| Ok(()))
}

pub fn recover_interrupted_upgrade_with<F>(
    backup_root: &Path,
    restore_config: F,
) -> AppResult<Option<RecoveredInterruptedUpgrade>>
where
    F: FnOnce(crate::models::app_config::AppConfig) -> AppResult<()>,
{
    let Some(report) = inspect_interrupted_upgrade(backup_root)? else {
        return Ok(None);
    };
    let backup = report.backup_path;
    let receipt_path = backup.join("receipt.json");
    let config_backup_path = backup.join("previous-app-config.json");

    if report.can_restore_backup {
        // Parse receipt and backup app config strictly BEFORE mutating files
        // or marking the transaction rolled_back.
        let bytes = fs::read(&receipt_path).map_err(storage_error)?;
        let receipt: Receipt = serde_json::from_slice(&bytes)
            .map_err(|e| AppError::internal(format!("failed to parse upgrade receipt: {e}")))?;
        let previous_app_config = match fs::read(&config_backup_path) {
            Ok(config_bytes) => {
                let parsed =
                    serde_json::from_slice::<crate::models::app_config::AppConfig>(&config_bytes)
                        .map_err(|error| {
                        AppError::internal(format!(
                            "备份中的旧应用配置已损坏，未标记恢复完成（备份保留于 {}）：{error}",
                            backup.display()
                        ))
                    })?;
                Some(parsed)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(AppError::internal(format!(
                    "无法读取备份中的旧应用配置，未标记恢复完成（备份保留于 {}）：{error}",
                    backup.display()
                )));
            }
        };

        let mut tx = BundleTransaction {
            backup: backup.clone(),
            receipt,
        };
        tx.restore_files()?;

        let mut restored_config = false;
        if let Some(previous) = previous_app_config.clone() {
            restore_config(previous).map_err(|error| {
                AppError::internal(format!(
                    "旧内核文件已还原，但旧应用配置写回失败，未标记恢复完成（备份保留于 {}）：{}",
                    backup.display(),
                    error.message
                ))
            })?;
            restored_config = true;
        }

        // Only mark the transaction terminal after both files and config succeed.
        tx.mark_rolled_back()?;
        return Ok(Some(RecoveredInterruptedUpgrade {
            backup_path: backup,
            restored_files: true,
            restored_config,
            previous_app_config,
        }));
    }

    // Quarantine damaged non-restorable entry out of the blocking `upgrade-*` namespace
    // and move any unreadable `receipt.json` aside so forensic data is preserved without
    // continuing to block `ensure_no_interrupted_upgrade`.
    let file_name = backup
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "upgrade-unknown".to_string());
    let quarantine = backup_root.join(format!("recovered-{file_name}"));
    if quarantine.exists() {
        let _ = fs::remove_dir_all(&quarantine).or_else(|_| fs::remove_file(&quarantine));
    }
    fs::rename(&backup, &quarantine).map_err(storage_error)?;
    let quarantined_receipt = quarantine.join("receipt.json");
    if quarantined_receipt.exists() {
        let _ = fs::rename(
            &quarantined_receipt,
            quarantine.join("receipt-damaged.json"),
        );
    }
    Ok(Some(RecoveredInterruptedUpgrade {
        backup_path: quarantine,
        restored_files: false,
        restored_config: false,
        previous_app_config: None,
    }))
}

pub(super) fn replace_file(source: &Path, target: &Path) -> AppResult<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        match atomic_file::copy(source, target) {
            Ok(()) => return Ok(()),
            Err(error) => {
                // Windows may briefly retain an image/scanner handle after
                // child exit. Never retry unrelated errors or remove the old
                // executable to force a replacement through an active lock.
                let retryable = cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33));
                if !retryable || std::time::Instant::now() >= deadline {
                    return Err(AppError {
                        code: "kernel_upgrade_storage_failed",
                        message: format!(
                            "无法替换内核文件 '{}'（来源 '{}'）：{error}",
                            target.display(),
                            source.display()
                        ),
                        details: Some(serde_json::json!({
                            "operation": "replace", "sourcePath": source,
                            "targetPath": target, "osError": error.raw_os_error(),
                        })),
                    });
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

fn restore_file(source: &Path, target: &Path) -> AppResult<()> {
    // Failed atomic publication leaves the old generation intact. In
    // particular, a locked Windows executable must not turn an unchanged
    // installation into a failed rollback. Still restore changed permissions.
    if let Ok(metadata) = fs::symlink_metadata(target) {
        if metadata.is_file()
            && !metadata.file_type().is_symlink()
            && restorable_permissions_match(
                metadata.permissions(),
                fs::metadata(source).map_err(storage_error)?.permissions(),
            )
            && super::files_are_identical(source, target)?
        {
            return Ok(());
        }
    }
    replace_file(source, target)
}

fn restorable_permissions_match(left: fs::Permissions, right: fs::Permissions) -> bool {
    // Windows Permissions equality also compares archive/temporary attributes;
    // those differ for a persisted backup without changing file access.
    #[cfg(windows)]
    {
        left.readonly() == right.readonly()
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

fn write_receipt(backup: &Path, receipt: &Receipt) -> AppResult<()> {
    let content = serde_json::to_vec_pretty(receipt)
        .map_err(|error| AppError::internal(error.to_string()))?;
    atomic_file::write(&backup.join("receipt.json"), &content).map_err(storage_error)
}

fn prune_old_backups(backup_root: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(backup_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep {
            continue;
        }
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("upgrade-") {
            continue;
        }
        if active()
            .lock()
            .map(|set| set.contains(&path))
            .unwrap_or(true)
        {
            continue;
        }
        let receipt_path = path.join("receipt.json");
        let terminal = fs::read(&receipt_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Receipt>(&bytes).ok())
            .is_some_and(|r| matches!(r.state.as_str(), "committed" | "rolled_back" | "cancelled"));
        if terminal {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn storage_error(error: std::io::Error) -> AppError {
    AppError::internal(format!("kernel upgrade storage failed: {error}"))
}

#[cfg(test)]
#[path = "transaction_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "transaction_windows_tests.rs"]
mod windows_tests;
