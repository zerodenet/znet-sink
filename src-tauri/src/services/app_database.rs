use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};

use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::ProxyConfigProfile;
use crate::models::subscription::SubscriptionProfile;

use super::domain_store;

const DATABASE_FILE: &str = "znet-sink.db";
const SCHEMA_VERSION: i32 = 6;

#[cfg(not(target_os = "android"))]
pub(crate) mod inspection;
pub(crate) mod ordinary_recovery;
pub(crate) mod storage;
pub(crate) mod workspace_recovery;
const APPLICATION_ID: i32 = 0x5A4E_4554; // "ZNET"
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RECORD_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_SUBSCRIPTION_URL_BYTES: usize = 8 * 1024;

const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS app_metadata (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS proxy_configs (
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) BETWEEN 1 AND 512),
    position INTEGER NOT NULL CHECK (position >= 0),
    active INTEGER NOT NULL CHECK (active IN (0, 1)),
    payload_json TEXT NOT NULL
        CHECK (json_valid(payload_json) AND length(payload_json) <= 16777216)
) STRICT;

CREATE UNIQUE INDEX IF NOT EXISTS proxy_configs_single_active
    ON proxy_configs(active) WHERE active = 1;
CREATE INDEX IF NOT EXISTS proxy_configs_position
    ON proxy_configs(position);

CREATE TABLE IF NOT EXISTS subscriptions (
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) BETWEEN 1 AND 512),
    position INTEGER NOT NULL CHECK (position >= 0),
    source_url TEXT NOT NULL
        CHECK (length(source_url) BETWEEN 1 AND 8192),
    target_proxy_config_id TEXT,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    payload_json TEXT NOT NULL
        CHECK (json_valid(payload_json) AND length(payload_json) <= 16777216),
    FOREIGN KEY (target_proxy_config_id) REFERENCES proxy_configs(id)
        ON UPDATE CASCADE ON DELETE SET NULL DEFERRABLE INITIALLY DEFERRED
) STRICT;

CREATE INDEX IF NOT EXISTS subscriptions_position
    ON subscriptions(position);
CREATE INDEX IF NOT EXISTS subscriptions_source_url
    ON subscriptions(source_url);
CREATE INDEX IF NOT EXISTS subscriptions_target_proxy_config
    ON subscriptions(target_proxy_config_id);
"#;

pub(crate) struct RelationalDomainData {
    pub proxy_configs: Vec<ProxyConfigProfile>,
    pub subscriptions: Vec<SubscriptionProfile>,
}

pub(crate) fn load_domain_data(dir: &Path) -> AppResult<RelationalDomainData> {
    let mut connection = open(dir)?;
    #[cfg(not(target_os = "android"))]
    import_legacy_json_once(&mut connection, dir)?;
    #[cfg(target_os = "android")]
    diagnose_legacy_json_without_migration(dir);
    let transaction = immediate_transaction(&mut connection)?;
    #[allow(unused_mut)]
    let mut proxy_configs = load_proxy_configs(&transaction)?;
    let subscriptions = load_subscriptions(&transaction)?;
    #[cfg(not(target_os = "android"))]
    if crate::services::policy_selection::inherit_legacy_selections(
        &mut proxy_configs,
        &subscriptions,
    ) {
        replace_proxy_configs(&transaction, &proxy_configs)?;
    }
    commit_and_restrict(transaction, dir)?;
    Ok(RelationalDomainData {
        proxy_configs,
        subscriptions,
    })
}

pub(crate) fn save_proxy_configs(dir: &Path, items: &[ProxyConfigProfile]) -> AppResult<()> {
    let mut connection = open(dir)?;
    #[cfg(not(target_os = "android"))]
    import_legacy_json_once(&mut connection, dir)?;
    let transaction = immediate_transaction(&mut connection)?;
    replace_proxy_configs(&transaction, items)?;
    commit_and_restrict(transaction, dir)
}

pub(crate) fn save_subscriptions(dir: &Path, items: &[SubscriptionProfile]) -> AppResult<()> {
    let mut connection = open(dir)?;
    #[cfg(not(target_os = "android"))]
    import_legacy_json_once(&mut connection, dir)?;
    let transaction = immediate_transaction(&mut connection)?;
    replace_subscriptions(&transaction, items)?;
    commit_and_restrict(transaction, dir)
}

pub(crate) fn save_domain_data(
    dir: &Path,
    proxy_configs: &[ProxyConfigProfile],
    subscriptions: &[SubscriptionProfile],
) -> AppResult<()> {
    let mut connection = open(dir)?;
    #[cfg(not(target_os = "android"))]
    import_legacy_json_once(&mut connection, dir)?;
    let transaction = immediate_transaction(&mut connection)?;
    replace_proxy_configs(&transaction, proxy_configs)?;
    replace_subscriptions(&transaction, subscriptions)?;
    commit_and_restrict(transaction, dir)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DbFileIdentity {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

fn verified_databases() -> &'static Mutex<HashMap<PathBuf, DbFileIdentity>> {
    static VERIFIED: OnceLock<Mutex<HashMap<PathBuf, DbFileIdentity>>> = OnceLock::new();
    VERIFIED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn canonical_db_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(unix)]
fn file_identity(path: &Path) -> Option<DbFileIdentity> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(path).ok()?;
    Some(DbFileIdentity {
        dev: meta.dev(),
        ino: meta.ino(),
    })
}

#[cfg(not(unix))]
fn file_identity(_path: &Path) -> Option<DbFileIdentity> {
    None
}

fn is_verified_database(path: &Path, identity: Option<DbFileIdentity>) -> bool {
    let Some(identity) = identity else {
        return false;
    };
    let key = canonical_db_key(path);
    verified_databases()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .is_some_and(|cached| *cached == identity)
}

fn mark_database_verified(path: &Path, identity: Option<DbFileIdentity>) {
    let Some(identity) = identity else {
        return;
    };
    let key = canonical_db_key(path);
    verified_databases()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, identity);
}

pub(super) fn invalidate_verified_database(dir: &Path) {
    let path = database_path(dir);
    let key = canonical_db_key(&path);
    let mut map = verified_databases()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.remove(&key);
    map.remove(&path);
}

#[cfg(test)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TestDbCounters {
    pub quick_checks: u64,
    pub write_transactions: u64,
}

#[cfg(test)]
fn test_db_counters_map() -> &'static Mutex<HashMap<PathBuf, TestDbCounters>> {
    static COUNTERS: OnceLock<Mutex<HashMap<PathBuf, TestDbCounters>>> = OnceLock::new();
    COUNTERS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(test)]
fn record_test_quick_check(dir: &Path) {
    let key = canonical_db_key(&database_path(dir));
    test_db_counters_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key)
        .or_default()
        .quick_checks += 1;
}

#[cfg(test)]
fn record_test_write_transaction(dir: &Path) {
    let key = canonical_db_key(&database_path(dir));
    test_db_counters_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key)
        .or_default()
        .write_transactions += 1;
}

#[cfg(test)]
pub(crate) fn test_db_counters_for_dir(dir: &Path) -> TestDbCounters {
    let key = canonical_db_key(&database_path(dir));
    test_db_counters_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .copied()
        .unwrap_or_default()
}

fn has_expected_schema_header(connection: &Connection) -> bool {
    let app_id: i32 = match connection.pragma_query_value(None, "application_id", |row| row.get(0))
    {
        Ok(value) => value,
        Err(_) => return false,
    };
    let version: i32 = match connection.pragma_query_value(None, "user_version", |row| row.get(0)) {
        Ok(value) => value,
        Err(_) => return false,
    };
    app_id == APPLICATION_ID && version == SCHEMA_VERSION
}

fn open(dir: &Path) -> AppResult<Connection> {
    fs::create_dir_all(dir).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to create application data directory: {error}"),
        details: Some(serde_json::json!({ "path": dir.display().to_string() })),
    })?;
    let path = database_path(dir);
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_FULL_MUTEX;
    let mut connection =
        Connection::open_with_flags(&path, flags).map_err(|error| database_error(dir, error))?;
    configure_connection(&connection, dir)?;
    let identity = file_identity(&path);
    let fast_verified = is_verified_database(&path, identity)
        && has_expected_schema_header(&connection);
    if !fast_verified {
        #[cfg(target_os = "android")]
        {
            if let Some(legacy_version) = detect_android_legacy_schema_version(&connection, dir)? {
                drop(connection);
                preserve_legacy_android_database(&path, legacy_version)?;
                connection = Connection::open_with_flags(&path, flags)
                    .map_err(|error| database_error(dir, error))?;
                configure_connection(&connection, dir)?;
            }
        }
        if let Err(error) = migrate_schema(&mut connection, dir) {
            invalidate_verified_database(dir);
            return Err(error);
        }
        if let Err(error) = verify_integrity(&connection, dir) {
            invalidate_verified_database(dir);
            return Err(error);
        }
        mark_database_verified(&path, file_identity(&path).or(identity));
    }
    restrict_database_permissions(&path)?;
    Ok(connection)
}

fn configure_connection(connection: &Connection, dir: &Path) -> AppResult<()> {
    connection
        .busy_timeout(BUSY_TIMEOUT)
        .map_err(|error| database_error(dir, error))?;
    for (config, enabled) in [
        (DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, true),
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_WRITABLE_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_DQS_DDL, false),
        (DbConfig::SQLITE_DBCONFIG_DQS_DML, false),
    ] {
        connection
            .set_db_config(config, enabled)
            .map_err(|error| database_error(dir, error))?;
    }
    let journal_mode: String = connection
        .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if !journal_mode.eq_ignore_ascii_case("wal") {
        return Err(AppError::internal("failed to enable SQLite WAL mode"));
    }
    for (name, value) in [
        ("synchronous", "FULL"),
        ("secure_delete", "ON"),
        ("temp_store", "MEMORY"),
        ("wal_autocheckpoint", "1000"),
        ("journal_size_limit", "16777216"),
    ] {
        connection
            .pragma_update(None, name, value)
            .map_err(|error| database_error(dir, error))?;
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn detect_android_legacy_schema_version(connection: &Connection, dir: &Path) -> AppResult<Option<i32>> {
    let application_id: i32 = connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if application_id != 0 && application_id != APPLICATION_ID {
        return Err(AppError::invalid_argument(
            "application database belongs to a different application",
        ));
    }
    let version: i32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if version > 0 && version < SCHEMA_VERSION {
        Ok(Some(version))
    } else {
        Ok(None)
    }
}

/// Android v1 has zero legacy schema migration code (S3): when an older schema is
/// encountered, preserve the original database file and its `-wal`/`-shm` sidecars
/// intact (never delete them), emit a structured diagnostic, and let the caller
/// initialize a fresh current-schema DB.
///
/// Fail-closed (P2-T2-1): if a `-wal` or `-shm` sidecar exists and cannot be moved
/// aside, roll back any already-renamed files and return `io_error` so SQLite never
/// opens a fresh DB on top of stale WAL frames.
#[cfg(any(target_os = "android", test))]
fn preserve_legacy_android_database(path: &Path, legacy_version: i32) -> AppResult<PathBuf> {
    preserve_legacy_android_database_with_renamer(path, legacy_version, |src, dst| {
        fs::rename(src, dst)
    })
}

#[cfg(any(target_os = "android", test))]
fn preserve_legacy_android_database_with_renamer<R>(
    path: &Path,
    legacy_version: i32,
    mut rename_fn: R,
) -> AppResult<PathBuf>
where
    R: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    let sidecar_path = |base: &Path, suffix: &str| PathBuf::from(format!("{}{}", base.display(), suffix));
    let candidate_conflicts = |candidate: &Path| {
        candidate.exists()
            || sidecar_path(candidate, "-wal").exists()
            || sidecar_path(candidate, "-shm").exists()
    };

    let mut backup = path.with_file_name(format!("znet-sink.db.legacy-v{legacy_version}"));
    if candidate_conflicts(&backup) {
        let nonce = crate::services::common::now_unix_ms();
        backup = path.with_file_name(format!("znet-sink.db.legacy-v{legacy_version}-{nonce}"));
        let mut counter = 1u32;
        while candidate_conflicts(&backup) {
            backup = path.with_file_name(format!(
                "znet-sink.db.legacy-v{legacy_version}-{nonce}-{counter}"
            ));
            counter += 1;
        }
    }

    rename_fn(path, &backup).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to preserve legacy android database: {error}"),
        details: Some(serde_json::json!({
            "schema": "znet.android-legacy-data.v1",
            "kind": "legacy_sqlite_schema",
            "foundVersion": legacy_version,
            "supportedVersion": SCHEMA_VERSION,
            "path": path.display().to_string(),
        })),
    })?;

    let mut moved: Vec<(PathBuf, PathBuf)> = vec![(path.to_path_buf(), backup.clone())];
    for suffix in ["-wal", "-shm"] {
        let src = sidecar_path(path, suffix);
        match fs::symlink_metadata(&src) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                for (orig, dst) in moved.iter().rev() {
                    let _ = fs::rename(dst, orig);
                }
                return Err(AppError {
                    code: "io_error",
                    message: format!(
                        "failed to inspect legacy android database sidecar ({suffix}): {error}"
                    ),
                    details: Some(serde_json::json!({
                        "schema": "znet.android-legacy-data.v1",
                        "kind": "legacy_sqlite_sidecar",
                        "sidecar": suffix,
                        "foundVersion": legacy_version,
                        "supportedVersion": SCHEMA_VERSION,
                        "path": src.display().to_string(),
                    })),
                });
            }
            Ok(_) => {}
        }
        let dst = sidecar_path(&backup, suffix);
        if let Err(error) = rename_fn(&src, &dst) {
            for (orig, moved_dst) in moved.iter().rev() {
                let _ = fs::rename(moved_dst, orig);
            }
            return Err(AppError {
                code: "io_error",
                message: format!(
                    "failed to preserve legacy android database sidecar ({suffix}): {error}"
                ),
                details: Some(serde_json::json!({
                    "schema": "znet.android-legacy-data.v1",
                    "kind": "legacy_sqlite_sidecar",
                    "sidecar": suffix,
                    "foundVersion": legacy_version,
                    "supportedVersion": SCHEMA_VERSION,
                    "path": src.display().to_string(),
                    "backupPath": dst.display().to_string(),
                })),
            });
        }
        moved.push((src, dst));
    }

    crate::services::launch_trace::mark(format!("legacy_sqlite_preserved_v{legacy_version}"));
    crate::services::logs::znet_log(
        None,
        crate::models::logs::LogLevel::Warn,
        format!(
            "legacy_sqlite_schema_unmigrated: found_version={legacy_version} expected_version={SCHEMA_VERSION} preserved_path={}",
            backup.display()
        ),
    );
    Ok(backup)
}

/// Android v1 never migrates or deletes legacy JSON files (S3). If present, record
/// one structured diagnostic and proceed with the current SQLite schema.
#[cfg(target_os = "android")]
fn diagnose_legacy_json_without_migration(dir: &Path) {
    let legacy_proxy = domain_store::legacy_proxy_configs_path(dir);
    let legacy_subs = domain_store::legacy_subscriptions_path(dir);
    if legacy_proxy.exists() || legacy_subs.exists() {
        crate::services::launch_trace::mark("legacy_json_ignored");
        crate::services::logs::znet_log(
            None,
            crate::models::logs::LogLevel::Info,
            format!(
                "legacy_json_unmigrated: proxy_configs_exists={} subscriptions_exists={} action=preserved_unmodified",
                legacy_proxy.exists(),
                legacy_subs.exists(),
            ),
        );
    }
}

fn migrate_schema(connection: &mut Connection, dir: &Path) -> AppResult<()> {
    let application_id: i32 = connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if application_id != 0 && application_id != APPLICATION_ID {
        return Err(AppError::invalid_argument(
            "application database belongs to a different application",
        ));
    }
    let version: i32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if version > SCHEMA_VERSION {
        return Err(AppError::invalid_argument(format!(
            "application database schema {version} is newer than supported schema {SCHEMA_VERSION}"
        )));
    }
    if version == SCHEMA_VERSION {
        return Ok(());
    }

    let transaction = immediate_transaction(connection)?;
    if version == 0 {
        transaction
            .execute_batch(SCHEMA_V1)
            .map_err(|error| database_error(dir, error))?;
        transaction
            .pragma_update(None, "application_id", APPLICATION_ID)
            .map_err(|error| database_error(dir, error))?;
        transaction
            .pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(|error| database_error(dir, error))?;
    }
    transaction
        .execute_batch(storage::SCHEMA)
        .map_err(|error| database_error(dir, error))?;
    #[cfg(not(target_os = "android"))]
    transaction
        .execute_batch(workspace_recovery::SCHEMA)
        .map_err(|error| database_error(dir, error))?;
    #[cfg(target_os = "android")]
    transaction
        .execute_batch(workspace_recovery::RELATIONAL_EPOCH_SCHEMA)
        .map_err(|error| database_error(dir, error))?;
    transaction
        .execute_batch(ordinary_recovery::SCHEMA)
        .map_err(|error| database_error(dir, error))?;
    #[cfg(not(target_os = "android"))]
    if version < 6 {
        backfill_proxy_config_creation_time(&transaction, dir)?;
    }
    transaction
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(|error| database_error(dir, error))?;
    commit_and_restrict(transaction, dir)
}

#[cfg(not(target_os = "android"))]
/// v6: seed `createdAtUnixMs` for configurations stored before the field
/// existed. The row's last modification time is the only creation hint old
/// data carries, so it becomes the backfilled creation time. The JSON predicate
/// keeps the step idempotent: rows that already carry the field are untouched,
/// so reopening an upgraded database never rewrites a real creation time.
const PROXY_CONFIG_BACKFILL_CREATION_TIME_SQL: &str = r#"
UPDATE proxy_configs SET payload_json = json_set(
    payload_json, '$.createdAtUnixMs',
    COALESCE(json_extract(payload_json, '$.updatedAtUnixMs'), 0))
WHERE json_valid(payload_json)
  AND COALESCE(json_type(payload_json, '$.createdAtUnixMs'), 'null') = 'null'"#;

#[cfg(not(target_os = "android"))]
fn backfill_proxy_config_creation_time(transaction: &Transaction<'_>, dir: &Path) -> AppResult<()> {
    transaction
        .execute(PROXY_CONFIG_BACKFILL_CREATION_TIME_SQL, [])
        .map_err(|error| database_error(dir, error))?;
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn import_legacy_json_once(connection: &mut Connection, dir: &Path) -> AppResult<()> {
    let imported = connection
        .query_row(
            "SELECT value FROM app_metadata WHERE key = 'legacy_json_imported'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| database_error(dir, error))?
        .is_some();
    if imported {
        return Ok(());
    }

    let mut proxy_configs: Vec<ProxyConfigProfile> =
        domain_store::load_legacy_vec(&domain_store::legacy_proxy_configs_path(dir))?;
    normalize_active_profile(&mut proxy_configs);
    // Legacy JSON rows predate the creation-time field, so the imported record
    // keeps its last modification time as its creation time.
    for profile in &mut proxy_configs {
        if profile.created_at_unix_ms == 0 {
            profile.created_at_unix_ms = profile.updated_at_unix_ms;
        }
    }
    let proxy_ids = proxy_configs
        .iter()
        .map(|profile| profile.id.as_str())
        .collect::<HashSet<_>>();
    let mut subscriptions: Vec<SubscriptionProfile> =
        domain_store::load_legacy_vec(&domain_store::legacy_subscriptions_path(dir))?;
    for subscription in &mut subscriptions {
        if subscription
            .target_proxy_config_id
            .as_deref()
            .is_some_and(|id| !proxy_ids.contains(id))
        {
            subscription.target_proxy_config_id = None;
        }
    }

    let transaction = immediate_transaction(connection)?;
    let row_count: i64 = transaction
        .query_row(
            "SELECT (SELECT count(*) FROM proxy_configs) + (SELECT count(*) FROM subscriptions)",
            [],
            |row| row.get(0),
        )
        .map_err(|error| database_error(dir, error))?;
    if row_count == 0 {
        replace_proxy_configs(&transaction, &proxy_configs)?;
        replace_subscriptions(&transaction, &subscriptions)?;
    }
    transaction
        .execute(
            "INSERT INTO app_metadata(key, value) VALUES('legacy_json_imported', '1')",
            [],
        )
        .map_err(|error| database_error(dir, error))?;
    commit_and_restrict(transaction, dir)
}

fn load_proxy_configs(connection: &Connection) -> AppResult<Vec<ProxyConfigProfile>> {
    let mut statement = connection
        .prepare("SELECT payload_json FROM proxy_configs ORDER BY position")
        .map_err(|error| database_error_from_connection(connection, error))?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| database_error_from_connection(connection, error))?;
    let mut result = Vec::new();
    for row in rows {
        let payload = row.map_err(|error| database_error_from_connection(connection, error))?;
        result.push(serde_json::from_str(&payload).map_err(|error| {
            AppError::internal(format!(
                "failed to decode proxy_configs database record: {error}"
            ))
        })?);
    }
    Ok(result)
}

fn load_subscriptions(connection: &Connection) -> AppResult<Vec<SubscriptionProfile>> {
    let mut statement = connection
        .prepare(
            "SELECT payload_json, source_url, target_proxy_config_id \
             FROM subscriptions ORDER BY position",
        )
        .map_err(|error| database_error_from_connection(connection, error))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|error| database_error_from_connection(connection, error))?;
    let mut result = Vec::new();
    for row in rows {
        let (payload, source_url, target_proxy_config_id) =
            row.map_err(|error| database_error_from_connection(connection, error))?;
        let mut profile: SubscriptionProfile = serde_json::from_str(&payload).map_err(|error| {
            AppError::internal(format!(
                "failed to decode subscriptions database record: {error}"
            ))
        })?;
        profile.url = source_url;
        profile.target_proxy_config_id = target_proxy_config_id;
        result.push(profile);
    }
    Ok(result)
}

/// Whole-record replacement that never re-writes a stored creation time. A
/// caller that carries a real `createdAtUnixMs` wins; a zero/absent value in
/// the incoming payload keeps the stored one, so renames, content edits,
/// subscription syncs and recovery rewrites cannot move the import time.
const PROXY_CONFIG_UPSERT_SQL: &str = r#"
INSERT INTO proxy_configs(id, position, active, payload_json) VALUES(?1, ?2, ?3, ?4)
ON CONFLICT(id) DO UPDATE SET
    position=excluded.position, active=excluded.active,
    payload_json = CASE
        WHEN COALESCE(json_extract(excluded.payload_json, '$.createdAtUnixMs'), 0) > 0
            THEN excluded.payload_json
        ELSE json_set(excluded.payload_json, '$.createdAtUnixMs',
            COALESCE(json_extract(proxy_configs.payload_json, '$.createdAtUnixMs'), 0))
    END"#;

fn replace_proxy_configs(
    transaction: &Transaction<'_>,
    items: &[ProxyConfigProfile],
) -> AppResult<()> {
    transaction
        .execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS incoming_proxy_configs(id TEXT PRIMARY KEY) WITHOUT ROWID;\
             DELETE FROM incoming_proxy_configs;\
             UPDATE proxy_configs SET active = 0 WHERE active = 1;",
        )
        .map_err(database_error_without_path)?;
    let mut insert = transaction
        .prepare_cached(PROXY_CONFIG_UPSERT_SQL)
        .map_err(database_error_without_path)?;
    let mut mark = transaction
        .prepare_cached("INSERT INTO incoming_proxy_configs(id) VALUES(?1)")
        .map_err(database_error_without_path)?;
    for (position, profile) in items.iter().enumerate() {
        let payload = serialize_record("proxy config", profile)?;
        insert
            .execute(params![
                profile.id,
                position as i64,
                profile.active,
                payload
            ])
            .map_err(database_error_without_path)?;
        mark.execute(params![profile.id])
            .map_err(database_error_without_path)?;
    }
    drop(insert);
    drop(mark);
    transaction
        .execute(
            "DELETE FROM proxy_configs \
             WHERE NOT EXISTS (SELECT 1 FROM incoming_proxy_configs WHERE id = proxy_configs.id)",
            [],
        )
        .map_err(database_error_without_path)?;
    workspace_recovery::advance_epoch(transaction)?;
    Ok(())
}

fn replace_subscriptions(
    transaction: &Transaction<'_>,
    items: &[SubscriptionProfile],
) -> AppResult<()> {
    transaction
        .execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS incoming_subscriptions(id TEXT PRIMARY KEY) WITHOUT ROWID;\
             DELETE FROM incoming_subscriptions;",
        )
        .map_err(database_error_without_path)?;
    let mut insert = transaction
        .prepare_cached(
            "INSERT INTO subscriptions(\
                 id, position, source_url, target_proxy_config_id, enabled, payload_json\
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(id) DO UPDATE SET \
                 position=excluded.position, source_url=excluded.source_url, \
                 target_proxy_config_id=excluded.target_proxy_config_id, \
                 enabled=excluded.enabled, payload_json=excluded.payload_json",
        )
        .map_err(database_error_without_path)?;
    let mut mark = transaction
        .prepare_cached("INSERT INTO incoming_subscriptions(id) VALUES(?1)")
        .map_err(database_error_without_path)?;
    for (position, profile) in items.iter().enumerate() {
        if profile.url.len() > MAX_SUBSCRIPTION_URL_BYTES {
            return Err(AppError::invalid_argument(
                "subscription URL exceeds the storage limit",
            ));
        }
        let payload = serialize_record("subscription", profile)?;
        insert
            .execute(params![
                profile.id,
                position as i64,
                profile.url,
                profile.target_proxy_config_id,
                profile.enabled,
                payload
            ])
            .map_err(database_error_without_path)?;
        mark.execute(params![profile.id])
            .map_err(database_error_without_path)?;
    }
    drop(insert);
    drop(mark);
    transaction
        .execute(
            "DELETE FROM subscriptions \
             WHERE NOT EXISTS (SELECT 1 FROM incoming_subscriptions WHERE id = subscriptions.id)",
            [],
        )
        .map_err(database_error_without_path)?;
    workspace_recovery::advance_epoch(transaction)?;
    Ok(())
}

fn serialize_record<T: serde::Serialize>(kind: &str, value: &T) -> AppResult<String> {
    let payload = serde_json::to_string(value).map_err(|error| {
        AppError::internal(format!(
            "failed to serialize {kind} database record: {error}"
        ))
    })?;
    if payload.len() > MAX_RECORD_JSON_BYTES {
        return Err(AppError::invalid_argument(format!(
            "{kind} exceeds the storage limit"
        )));
    }
    Ok(payload)
}

fn normalize_active_profile(items: &mut [ProxyConfigProfile]) {
    let mut active_seen = false;
    for item in items.iter_mut() {
        if item.active && !active_seen {
            active_seen = true;
        } else {
            item.active = false;
        }
    }
    if !active_seen {
        if let Some(first) = items.first_mut() {
            first.active = true;
        }
    }
}

fn verify_integrity(connection: &Connection, dir: &Path) -> AppResult<()> {
    #[cfg(test)]
    record_test_quick_check(dir);
    let result: String = connection
        .pragma_query_value(None, "quick_check", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if result != "ok" {
        invalidate_verified_database(dir);
        return Err(AppError::internal(
            "application database integrity check failed",
        ));
    }
    Ok(())
}

fn immediate_transaction(connection: &mut Connection) -> AppResult<Transaction<'_>> {
    connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(database_error_without_path)
}

fn commit_and_restrict(transaction: Transaction<'_>, dir: &Path) -> AppResult<()> {
    transaction
        .commit()
        .map_err(|error| database_error(dir, error))?;
    #[cfg(test)]
    record_test_write_transaction(dir);
    restrict_database_permissions(&database_path(dir))
}

fn database_path(dir: &Path) -> PathBuf {
    dir.join(DATABASE_FILE)
}

fn database_error(dir: &Path, error: rusqlite::Error) -> AppError {
    invalidate_verified_database(dir);
    AppError {
        code: "io_error",
        message: format!("application database operation failed: {error}"),
        details: Some(serde_json::json!({ "path": database_path(dir).display().to_string() })),
    }
}

fn database_error_from_connection(connection: &Connection, error: rusqlite::Error) -> AppError {
    if let Some(path) = connection.path() {
        if let Some(parent) = Path::new(path).parent() {
            invalidate_verified_database(parent);
        }
    }
    let path = connection
        .path()
        .map(str::to_string)
        .unwrap_or_else(|| DATABASE_FILE.to_string());
    AppError {
        code: "io_error",
        message: format!("application database operation failed: {error}"),
        details: Some(serde_json::json!({ "path": path })),
    }
}

fn database_error_without_path(error: rusqlite::Error) -> AppError {
    AppError {
        code: "io_error",
        message: format!("application database operation failed: {error}"),
        details: None,
    }
}

#[cfg(unix)]
fn restrict_database_permissions(path: &Path) -> AppResult<()> {
    use std::os::unix::fs::PermissionsExt;

    for candidate in [
        path.to_path_buf(),
        PathBuf::from(format!("{}-wal", path.display())),
        PathBuf::from(format!("{}-shm", path.display())),
    ] {
        if candidate.exists() {
            fs::set_permissions(&candidate, fs::Permissions::from_mode(0o600)).map_err(
                |error| AppError {
                    code: "io_error",
                    message: format!("failed to restrict database permissions: {error}"),
                    details: Some(serde_json::json!({ "path": candidate.display().to_string() })),
                },
            )?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict_database_permissions(_path: &Path) -> AppResult<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("znet-sink-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn database_connections_enable_hardening_controls() {
        let dir = test_dir("sqlite-hardening");
        let connection = open(&dir).unwrap();

        let journal_mode: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        let synchronous: i32 = connection
            .pragma_query_value(None, "synchronous", |row| row.get(0))
            .unwrap();
        let secure_delete: i32 = connection
            .pragma_query_value(None, "secure_delete", |row| row.get(0))
            .unwrap();
        assert_eq!(journal_mode, "wal");
        assert_eq!(synchronous, 2);
        assert_eq!(secure_delete, 1);
        assert!(connection
            .db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY)
            .unwrap());
        assert!(connection
            .db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE)
            .unwrap());
        assert!(!connection
            .db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA)
            .unwrap());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let database = database_path(&dir);
            for candidate in [
                database.clone(),
                PathBuf::from(format!("{}-wal", database.display())),
                PathBuf::from(format!("{}-shm", database.display())),
            ] {
                if candidate.exists() {
                    assert_eq!(
                        fs::metadata(candidate).unwrap().permissions().mode() & 0o777,
                        0o600
                    );
                }
            }
        }

        drop(connection);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn schema_v5_backfills_config_creation_time_from_updated_at() {
        let dir = test_dir("sqlite-created-at-backfill");
        fs::create_dir_all(&dir).unwrap();
        let path = database_path(&dir);
        let legacy_payload = legacy_payload("legacy-config", 1_700_000_000_123);
        {
            let connection = Connection::open(&path).unwrap();
            connection.execute_batch(SCHEMA_V1).unwrap();
            connection
                .pragma_update(None, "application_id", APPLICATION_ID)
                .unwrap();
            connection
                .execute(
                    "INSERT INTO proxy_configs(id, position, active, payload_json) \
                     VALUES(?1, 0, 1, ?2)",
                    params!["legacy-config", legacy_payload],
                )
                .unwrap();
            // The database exactly as the previous schema version left it.
            connection.pragma_update(None, "user_version", 5).unwrap();
        }

        let migrated = load_domain_data(&dir).unwrap();
        assert_eq!(migrated.proxy_configs.len(), 1);
        assert_eq!(
            migrated.proxy_configs[0].created_at_unix_ms,
            1_700_000_000_123
        );
        assert_eq!(
            migrated.proxy_configs[0].updated_at_unix_ms,
            1_700_000_000_123
        );
        assert_eq!(stored_schema_version(&path), SCHEMA_VERSION);
        assert_eq!(
            stored_payload(&path, "legacy-config")["createdAtUnixMs"],
            serde_json::json!(1_700_000_000_123u64)
        );

        // Reopening an already migrated database is a no-op for stored fields.
        let before = stored_payload(&path, "legacy-config");
        let reopened = load_domain_data(&dir).unwrap();
        assert_eq!(
            reopened.proxy_configs[0].created_at_unix_ms,
            1_700_000_000_123
        );
        assert_eq!(stored_payload(&path, "legacy-config"), before);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_json_config_uses_its_updated_time_as_creation_time() {
        let dir = test_dir("sqlite-legacy-created-at");
        fs::create_dir_all(&dir).unwrap();
        let payload = legacy_payload("legacy-json", 1_600_000_000_000);
        fs::write(
            domain_store::legacy_proxy_configs_path(&dir),
            format!("[{payload}]"),
        )
        .unwrap();

        let imported = load_domain_data(&dir).unwrap();
        assert_eq!(imported.proxy_configs.len(), 1);
        assert_eq!(
            imported.proxy_configs[0].created_at_unix_ms,
            1_600_000_000_000
        );
        assert_eq!(
            imported.proxy_configs[0].updated_at_unix_ms,
            1_600_000_000_000
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_an_existing_config_never_overwrites_its_creation_time() {
        let dir = test_dir("sqlite-created-at-preserved");
        let mut original = proxy_profile("kept-config");
        original.created_at_unix_ms = 1_700_000_000_000;
        original.updated_at_unix_ms = 1_700_000_000_000;
        save_proxy_configs(&dir, &[original]).unwrap();

        let mut renamed = proxy_profile("kept-config");
        renamed.name = "Renamed".into();
        renamed.updated_at_unix_ms = 1_700_000_123_456;
        // Even a caller that forgot the field may not erase a stored creation time.
        renamed.created_at_unix_ms = 0;
        save_proxy_configs(&dir, &[renamed]).unwrap();

        let reloaded = load_domain_data(&dir).unwrap();
        assert_eq!(reloaded.proxy_configs[0].name, "Renamed");
        assert_eq!(
            reloaded.proxy_configs[0].created_at_unix_ms,
            1_700_000_000_000
        );
        assert_eq!(
            reloaded.proxy_configs[0].updated_at_unix_ms,
            1_700_000_123_456
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// A v5 record: the payload has no `createdAtUnixMs` key at all.
    fn legacy_payload(id: &str, updated_at: u64) -> String {
        let mut value = serde_json::to_value(proxy_profile(id)).unwrap();
        value["updatedAtUnixMs"] = serde_json::json!(updated_at);
        value.as_object_mut().unwrap().remove("createdAtUnixMs");
        assert!(value.get("createdAtUnixMs").is_none());
        serde_json::to_string(&value).unwrap()
    }

    fn stored_schema_version(path: &Path) -> i32 {
        let connection = Connection::open(path).unwrap();
        connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    fn stored_payload(path: &Path, id: &str) -> Value {
        let connection = Connection::open(path).unwrap();
        let payload: String = connection
            .query_row(
                "SELECT payload_json FROM proxy_configs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str(&payload).unwrap()
    }

    #[test]
    fn legacy_json_import_is_idempotent_and_repairs_orphan_targets() {
        let dir = test_dir("sqlite-legacy-import");
        fs::create_dir_all(&dir).unwrap();
        let proxy = proxy_profile("proxy-1");
        let orphan = subscription_profile(
            "subscription-1",
            "https://example.com/original",
            Some("missing-proxy".to_string()),
        );
        fs::write(
            domain_store::legacy_proxy_configs_path(&dir),
            serde_json::to_vec(&vec![proxy]).unwrap(),
        )
        .unwrap();
        fs::write(
            domain_store::legacy_subscriptions_path(&dir),
            serde_json::to_vec(&vec![orphan]).unwrap(),
        )
        .unwrap();

        let imported = load_domain_data(&dir).unwrap();
        assert_eq!(imported.proxy_configs.len(), 1);
        assert_eq!(imported.subscriptions.len(), 1);
        assert!(imported.subscriptions[0].target_proxy_config_id.is_none());

        let changed = subscription_profile(
            "subscription-1",
            "https://example.com/changed",
            Some("proxy-1".to_string()),
        );
        fs::write(
            domain_store::legacy_subscriptions_path(&dir),
            serde_json::to_vec(&vec![changed]).unwrap(),
        )
        .unwrap();
        let reloaded = load_domain_data(&dir).unwrap();
        assert_eq!(
            reloaded.subscriptions[0].url,
            "https://example.com/original"
        );
        assert!(reloaded.subscriptions[0].target_proxy_config_id.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_relationship_does_not_partially_replace_subscriptions() {
        let dir = test_dir("sqlite-transaction-rollback");
        let proxy = proxy_profile("proxy-1");
        save_proxy_configs(&dir, &[proxy]).unwrap();
        let valid = subscription_profile(
            "subscription-1",
            "https://example.com/valid",
            Some("proxy-1".to_string()),
        );
        save_subscriptions(&dir, &[valid]).unwrap();

        let invalid = subscription_profile(
            "subscription-1",
            "https://example.com/not-committed",
            Some("missing-proxy".to_string()),
        );
        assert!(save_subscriptions(&dir, &[invalid]).is_err());
        let reloaded = load_domain_data(&dir).unwrap();
        assert_eq!(reloaded.subscriptions[0].url, "https://example.com/valid");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn relational_first_create_inserts_config_before_foreign_key_subscription() {
        let dir = test_dir("sqlite-selected-first-create");
        let proxy = proxy_profile("selected-config");
        let subscription = subscription_profile(
            "selected-subscription",
            "https://selected.example.com",
            Some(proxy.id.clone()),
        );
        save_domain_data(&dir, &[proxy], &[subscription]).unwrap();
        let reloaded = load_domain_data(&dir).unwrap();
        assert_eq!(reloaded.proxy_configs.len(), 1);
        assert_eq!(reloaded.subscriptions.len(), 1);
        assert_eq!(
            reloaded.subscriptions[0].target_proxy_config_id.as_deref(),
            Some("selected-config")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_insert_failure_rolls_back_subscription_insert() {
        let dir = test_dir("sqlite-selected-config-failure");
        let mut invalid_proxy = proxy_profile("selected-config");
        invalid_proxy.id.clear();
        let subscription = subscription_profile(
            "selected-subscription",
            "https://selected.example.com",
            Some(String::new()),
        );
        assert!(save_domain_data(&dir, &[invalid_proxy], &[subscription]).is_err());
        let reloaded = load_domain_data(&dir).unwrap();
        assert!(reloaded.proxy_configs.is_empty());
        assert!(reloaded.subscriptions.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn subscription_insert_failure_rolls_back_config_insert() {
        let dir = test_dir("sqlite-selected-subscription-failure");
        let proxy = proxy_profile("selected-config");
        let subscription = subscription_profile("selected-subscription", "", Some(proxy.id.clone()));
        assert!(save_domain_data(&dir, &[proxy], &[subscription]).is_err());
        let reloaded = load_domain_data(&dir).unwrap();
        assert!(reloaded.proxy_configs.is_empty());
        assert!(reloaded.subscriptions.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn selected_delete_snapshot_preserves_manual_and_foreign_records() {
        let dir = test_dir("sqlite-selected-delete-isolation");
        let manual_proxy = proxy_profile("manual-config");
        let mut selected_proxy = proxy_profile("selected-config");
        selected_proxy.active = false;
        let mut foreign_proxy = proxy_profile("foreign-config");
        foreign_proxy.active = false;
        let manual_subscription = subscription_profile(
            "manual-subscription",
            "https://manual.example.com",
            Some(manual_proxy.id.clone()),
        );
        let selected_subscription = subscription_profile(
            "selected-subscription",
            "https://selected.example.com",
            Some(selected_proxy.id.clone()),
        );
        let foreign_subscription = subscription_profile(
            "foreign-subscription",
            "https://foreign.example.com",
            Some(foreign_proxy.id.clone()),
        );
        save_domain_data(
            &dir,
            &[manual_proxy.clone(), selected_proxy, foreign_proxy.clone()],
            &[
                manual_subscription.clone(),
                selected_subscription,
                foreign_subscription.clone(),
            ],
        )
        .unwrap();
        save_domain_data(
            &dir,
            &[manual_proxy, foreign_proxy],
            &[manual_subscription, foreign_subscription],
        )
        .unwrap();
        let reloaded = load_domain_data(&dir).unwrap();
        assert_eq!(
            reloaded
                .proxy_configs
                .iter()
                .map(|profile| profile.id.as_str())
                .collect::<Vec<_>>(),
            vec!["manual-config", "foreign-config"]
        );
        assert_eq!(
            reloaded
                .subscriptions
                .iter()
                .map(|profile| profile.id.as_str())
                .collect::<Vec<_>>(),
            vec!["manual-subscription", "foreign-subscription"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn configuration_choices_upgrade_once_and_survive_removing_all_sources() {
        let dir = test_dir("sqlite-configuration-choices-upgrade");
        let mut profile = proxy_profile("original-config");
        profile
            .policy_selections
            .insert("Client".into(), "existing".into());
        let mut first = subscription_profile("first", "https://one.test", Some(profile.id.clone()));
        first
            .policy_selections
            .insert("Proxy".into(), "chosen".into());
        first
            .policy_selections
            .insert("Client".into(), "source-cannot-overwrite".into());
        let mut second =
            subscription_profile("second", "https://two.test", Some(profile.id.clone()));
        second
            .policy_selections
            .insert("Proxy".into(), "other".into());
        let sources = vec![first, second];
        save_domain_data(&dir, &[profile], &sources).unwrap();
        let migrated = load_domain_data(&dir).unwrap();
        assert_eq!(migrated.proxy_configs[0].id, "original-config");
        assert_eq!(
            migrated.proxy_configs[0].policy_selections["Proxy"],
            "chosen"
        );
        assert_eq!(
            migrated.proxy_configs[0].policy_selections["Client"],
            "existing"
        );
        assert_eq!(
            serde_json::to_value(&migrated.subscriptions).unwrap(),
            serde_json::to_value(&sources).unwrap()
        );
        let repeated = load_domain_data(&dir).unwrap();
        assert_eq!(
            serde_json::to_value(&repeated.proxy_configs).unwrap(),
            serde_json::to_value(&migrated.proxy_configs).unwrap()
        );
        save_domain_data(&dir, &migrated.proxy_configs, &[]).unwrap();
        let detached = load_domain_data(&dir).unwrap();
        assert_eq!(
            detached.proxy_configs[0].policy_selections["Proxy"],
            "chosen"
        );
        assert!(detached.subscriptions.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserve_legacy_android_database_moves_main_and_wal_shm_sidecars() {
        let temp = tempfile::tempdir().expect("tempdir");
        let db = temp.path().join(DATABASE_FILE);
        let wal = PathBuf::from(format!("{}-wal", db.display()));
        let shm = PathBuf::from(format!("{}-shm", db.display()));
        fs::write(&db, b"legacy-db-bytes").expect("write db");
        fs::write(&wal, b"legacy-wal-bytes").expect("write wal");
        fs::write(&shm, b"legacy-shm-bytes").expect("write shm");

        let backup =
            preserve_legacy_android_database(&db, 4).expect("preserve db and wal/shm sidecars");
        assert!(!db.exists());
        assert!(!wal.exists());
        assert!(!shm.exists());
        assert_eq!(fs::read(&backup).expect("read backup db"), b"legacy-db-bytes");
        assert_eq!(
            fs::read(format!("{}-wal", backup.display())).expect("read backup wal"),
            b"legacy-wal-bytes"
        );
        assert_eq!(
            fs::read(format!("{}-shm", backup.display())).expect("read backup shm"),
            b"legacy-shm-bytes"
        );
    }

    #[test]
    fn preserve_legacy_android_database_fails_closed_when_sidecar_rename_fails() {
        let temp = tempfile::tempdir().expect("tempdir");
        let db = temp.path().join(DATABASE_FILE);
        let wal = PathBuf::from(format!("{}-wal", db.display()));
        let shm = PathBuf::from(format!("{}-shm", db.display()));
        fs::write(&db, b"legacy-db-bytes").expect("write db");
        fs::write(&wal, b"legacy-wal-bytes").expect("write wal");
        fs::write(&shm, b"legacy-shm-bytes").expect("write shm");

        let err = preserve_legacy_android_database_with_renamer(&db, 4, |src, dst| {
            if src.to_string_lossy().ends_with("-wal") {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated wal rename failure",
                ));
            }
            fs::rename(src, dst)
        })
        .expect_err("sidecar rename failure must fail closed");

        assert_eq!(err.code, "io_error");
        assert!(err.message.contains("-wal"));
        // Main DB rolled back cleanly; neither original DB nor sidecars deleted.
        assert_eq!(fs::read(&db).expect("db rolled back"), b"legacy-db-bytes");
        assert_eq!(fs::read(&wal).expect("wal intact"), b"legacy-wal-bytes");
        assert_eq!(fs::read(&shm).expect("shm intact"), b"legacy-shm-bytes");
    }

    fn proxy_profile(id: &str) -> ProxyConfigProfile {
        ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            id: id.to_string(),
            name: "Local".to_string(),
            kernel: "zero".to_string(),
            format: "json".to_string(),
            path: None,
            content: Some(serde_json::json!({ "outbounds": [] })),
            active: true,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    fn subscription_profile(
        id: &str,
        url: &str,
        target_proxy_config_id: Option<String>,
    ) -> SubscriptionProfile {
        SubscriptionProfile {
            node_filter: None,
            website_url: None,
            decrypt_password: None,
            has_decrypt_password: false,
            reload_after_update: None,
            probe_after_update: None,
            send_device_id: None,
            preserve_rules: None,
            prefer_profile_dns: None,
            fetch_site_icon: None,
            site_icon_data_url: None,
            id: id.to_string(),
            name: "Remote".to_string(),
            url: url.to_string(),
            enabled: true,
            kernel: "zero".to_string(),
            format: "auto".to_string(),
            target_proxy_config_id,
            policy_selections: Default::default(),
            update_interval_secs: None,
            user_agent: None,
            last_resolved_user_agent: None,
            use_proxy: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
            total_bytes: None,
            expire_at_unix_ms: None,
            updated_at_unix_ms: 1,
            last_sync_at_unix_ms: None,
            last_error: None,
        }
    }
}

#[cfg(test)]
mod graph_epoch_tests;
