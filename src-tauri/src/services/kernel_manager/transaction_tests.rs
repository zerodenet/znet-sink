use super::*;

#[test]
fn unrelated_files_in_backup_root_do_not_block_launch() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir(&backups).unwrap();
    fs::write(backups.join(".DS_Store"), b"Finder metadata").unwrap();
    ensure_no_interrupted_upgrade(&backups).unwrap();

    fs::write(dir.path().join("zero"), b"old").unwrap();
    let transaction = BundleTransaction::prepare(dir.path(), &backups, &["zero".into()]).unwrap();
    drop(transaction);
    assert_eq!(
        ensure_no_interrupted_upgrade(&backups).unwrap_err().code,
        "kernel_upgrade_recovery_required"
    );
}

#[test]
fn malformed_upgrade_entry_still_blocks_launch() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir(&backups).unwrap();
    fs::write(backups.join("upgrade-broken"), b"not a backup directory").unwrap();
    assert_eq!(
        ensure_no_interrupted_upgrade(&backups).unwrap_err().code,
        "kernel_upgrade_recovery_required"
    );
}

#[test]
fn reserved_upgrade_directory_without_receipt_blocks_launch() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir_all(backups.join("upgrade-incomplete")).unwrap();
    assert_eq!(
        ensure_no_interrupted_upgrade(&backups).unwrap_err().code,
        "kernel_upgrade_recovery_required"
    );
    assert!(BundleTransaction::prepare(dir.path(), &backups, &["zero".into()]).is_err());
}

#[test]
fn unrelated_backup_directory_without_receipt_does_not_block_launch() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir_all(backups.join("unrelated")).unwrap();
    ensure_no_interrupted_upgrade(&backups).unwrap();
}

#[cfg(unix)]
#[test]
fn symlink_to_pending_upgrade_still_blocks_launch() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::write(dir.path().join("zero"), b"old").unwrap();
    let transaction = BundleTransaction::prepare(dir.path(), &backups, &["zero".into()]).unwrap();
    std::os::unix::fs::symlink(transaction.backup_path(), backups.join("backup-link")).unwrap();
    assert_eq!(
        ensure_no_interrupted_upgrade(&backups).unwrap_err().code,
        "kernel_upgrade_recovery_required"
    );
}

#[test]
fn interrupted_upgrade_blocks_launch_and_overwrite_even_with_same_owner_pid() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::write(dir.path().join("zero"), b"old").unwrap();
    let transaction = BundleTransaction::prepare(dir.path(), &backups, &["zero".into()]).unwrap();
    ensure_no_interrupted_upgrade(&backups).unwrap();
    drop(transaction); // Losing the live transaction cannot be hidden by owner_pid equality.
    let error = ensure_no_interrupted_upgrade(&backups).unwrap_err();
    assert_eq!(error.code, "kernel_upgrade_recovery_required");
    assert!(error.details.unwrap()["backupPath"].is_string());
    assert!(BundleTransaction::prepare(dir.path(), &backups, &["zero".into()]).is_err());
    assert_eq!(fs::read(dir.path().join("zero")).unwrap(), b"old");
}

#[test]
fn completed_or_rolled_back_upgrades_allow_the_next_launch() {
    for commit in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        let mut transaction =
            BundleTransaction::prepare(dir.path(), &backups, &["zero".into()]).unwrap();
        if commit {
            transaction.commit().unwrap();
        } else {
            transaction.rollback().unwrap();
        }
        drop(transaction);
        ensure_no_interrupted_upgrade(&backups).unwrap();
    }
}

#[test]
fn cancelled_preparation_never_rewrites_the_running_installation() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    let binary = dir.path().join("zero");
    fs::write(&binary, b"old").unwrap();
    let mut transaction =
        BundleTransaction::prepare(dir.path(), &backups, &["zero".into()]).unwrap();
    fs::create_dir(transaction.backup_path().join("previous-app-config.json")).unwrap();
    assert!(transaction
        .preserve_config(&crate::models::app_config::AppConfig::default())
        .is_err());
    fs::write(&binary, b"still owned externally").unwrap();
    transaction.cancel_prepared().unwrap();
    drop(transaction);
    ensure_no_interrupted_upgrade(&backups).unwrap();
    assert_eq!(fs::read(binary).unwrap(), b"still owned externally");
}

#[test]
fn failed_upgrade_restores_binary_companions_and_manifest_and_removes_new_files() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("core");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("zero"), b"old binary").unwrap();
    fs::write(target.join("wintun.dll"), b"old companion").unwrap();
    fs::write(target.join("manifest"), b"old manifest").unwrap();
    fs::write(target.join("personal-file"), b"leave alone").unwrap();
    let names = ["zero", "wintun.dll", "manifest", "new-companion"].map(str::to_owned);
    let mut transaction =
        BundleTransaction::prepare(&target, &dir.path().join("backups"), &names).unwrap();
    for name in &names {
        fs::write(target.join(name), b"candidate").unwrap();
    }
    transaction.rollback().unwrap();
    assert_eq!(fs::read(target.join("zero")).unwrap(), b"old binary");
    assert_eq!(
        fs::read(target.join("wintun.dll")).unwrap(),
        b"old companion"
    );
    assert_eq!(fs::read(target.join("manifest")).unwrap(), b"old manifest");
    assert_eq!(
        fs::read(target.join("personal-file")).unwrap(),
        b"leave alone"
    );
    assert!(!target.join("new-companion").exists());
    transaction.rollback().unwrap();
}

#[test]
fn successful_upgrade_retains_recoverable_previous_version() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("core");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("zero"), b"old binary").unwrap();
    let mut transaction =
        BundleTransaction::prepare(&target, &dir.path().join("backups"), &["zero".into()]).unwrap();
    let backup = transaction.backup_path().to_owned();
    fs::write(target.join("zero"), b"new binary").unwrap();
    transaction.commit().unwrap();
    drop(transaction);
    assert_eq!(fs::read(backup.join("files/zero")).unwrap(), b"old binary");
    let receipt: Receipt =
        serde_json::from_slice(&fs::read(backup.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt.state, "committed");
}

#[test]
fn backup_failure_cannot_change_the_working_installation() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("zero"), b"old binary").unwrap();
    assert!(
        BundleTransaction::prepare(dir.path(), &dir.path().join("zero"), &["zero".into()]).is_err()
    );
    assert_eq!(fs::read(dir.path().join("zero")).unwrap(), b"old binary");
}

#[test]
fn incomplete_rollback_retains_pending_receipt_and_backup() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("zero"), b"old binary").unwrap();
    let mut transaction =
        BundleTransaction::prepare(dir.path(), &dir.path().join("backups"), &["zero".into()])
            .unwrap();
    fs::remove_file(dir.path().join("zero")).unwrap();
    fs::create_dir(dir.path().join("zero")).unwrap();
    assert!(transaction.rollback().is_err());
    assert_eq!(
        fs::read(transaction.backup_path().join("files/zero")).unwrap(),
        b"old binary"
    );
    let receipt: Receipt =
        serde_json::from_slice(&fs::read(transaction.backup_path().join("receipt.json")).unwrap())
            .unwrap();
    assert_eq!(receipt.state, "pending");
}

#[cfg(unix)]
#[test]
fn rollback_preserves_executable_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("zero");
    fs::write(&binary, b"old binary").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    let mut transaction =
        BundleTransaction::prepare(dir.path(), &dir.path().join("backups"), &["zero".into()])
            .unwrap();
    // Even byte-identical reinstall must restore the previous permission mode.
    fs::write(&binary, b"old binary").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o600)).unwrap();
    transaction.rollback().unwrap();
    assert_eq!(
        fs::metadata(&binary).unwrap().permissions().mode() & 0o777,
        0o755
    );
}

#[test]
fn interrupted_pending_upgrade_can_be_inspected_and_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("core");
    let backups = dir.path().join("backups");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("zero"), b"old binary").unwrap();

    let tx = BundleTransaction::prepare(&target, &backups, &["zero".into()]).unwrap();
    fs::write(target.join("zero"), b"broken candidate").unwrap();
    // Simulate a process crash while receipt is still `pending`.
    drop(tx);

    let report = inspect_interrupted_upgrade(&backups).unwrap().unwrap();
    assert_eq!(report.state, "pending");
    assert!(report.can_restore_backup);

    let recovered = recover_interrupted_upgrade(&backups).unwrap().unwrap();
    assert!(recovered.restored_files);
    assert_eq!(fs::read(target.join("zero")).unwrap(), b"old binary");
    assert!(ensure_no_interrupted_upgrade(&backups).is_ok());
}

#[test]
fn damaged_upgrade_entry_is_quarantined_by_explicit_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    let broken = backups.join("upgrade-broken");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("receipt.json"), b"{not json").unwrap();

    let report = inspect_interrupted_upgrade(&backups).unwrap().unwrap();
    assert!(!report.can_restore_backup);

    let recovered = recover_interrupted_upgrade(&backups).unwrap().unwrap();
    assert!(!recovered.restored_files);
    assert!(!recovered.restored_config);
    assert!(recovered.backup_path.exists());
    assert!(ensure_no_interrupted_upgrade(&backups).is_ok());
}

#[test]
fn corrupt_or_failing_config_restore_keeps_receipt_pending_until_actually_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("core");
    let backups = dir.path().join("backups");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("zero"), b"old binary").unwrap();

    let tx = BundleTransaction::prepare(&target, &backups, &["zero".into()]).unwrap();
    let backup_dir = tx.backup_path().to_path_buf();
    fs::write(target.join("zero"), b"new binary").unwrap();
    // Corrupt previous-app-config.json must fail recovery BEFORE marking rolled_back.
    fs::write(backup_dir.join("previous-app-config.json"), b"{corrupt").unwrap();
    drop(tx);

    assert!(recover_interrupted_upgrade_with(&backups, |_| Ok(())).is_err());
    // Receipt remains pending so recovery is not falsely reported complete.
    assert!(inspect_interrupted_upgrade(&backups).unwrap().is_some());

    // Replace with valid previous app config, but simulate config DB write-back failure.
    let valid_cfg = crate::models::app_config::AppConfig::default();
    fs::write(
        backup_dir.join("previous-app-config.json"),
        serde_json::to_vec(&valid_cfg).unwrap(),
    )
    .unwrap();
    let err = recover_interrupted_upgrade_with(&backups, |_| {
        Err(AppError::internal("simulated db write error"))
    })
    .unwrap_err();
    assert!(err.message.contains("旧应用配置写回失败"));
    // Receipt must STILL remain pending so the user can retry once DB is writable.
    assert!(inspect_interrupted_upgrade(&backups).unwrap().is_some());

    // Now succeed: both files and config restore, receipt becomes terminal, and retry is no-op.
    let outcome = recover_interrupted_upgrade_with(&backups, |_| Ok(()))
        .unwrap()
        .unwrap();
    assert!(outcome.restored_files);
    assert!(outcome.restored_config);
    assert_eq!(fs::read(target.join("zero")).unwrap(), b"old binary");
    assert!(ensure_no_interrupted_upgrade(&backups).is_ok());
    assert!(recover_interrupted_upgrade_with(&backups, |_| Ok(()))
        .unwrap()
        .is_none());
}
