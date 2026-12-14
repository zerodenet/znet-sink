//! Unified SQLite v2 persistence store (`znet-sink-v2.db`).
//!
//! Stores the singleton `AppConfig`, independent `ProxyConfig` records,
//! content-addressed `rule_artifacts` index, per-config `scheduler_state`, and
//! capability-leased key-value storage (`capability_values`) inside one
//! WAL-mode SQLite database with strict ACID transactions.
//!
//! Deliberately isolated from legacy v1 files (`znet-sink.db`, `app-config.json`,
//! `rule-sets.json`): no legacy migration or fallback logic exists here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, APP_CONFIG_SCHEMA_VERSION};
use crate::models::proxy_config::ProxyConfig;
use crate::models::rule_set::RuleArtifactMeta;
use crate::services::common::now_unix_ms;

pub(crate) mod storage;

pub const DATABASE_FILE: &str = "znet-sink-v2.db";
const SCHEMA_VERSION: i32 = 1;
const APPLICATION_ID: i32 = 0x5A4E_4532; // "ZNE2"
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RECORD_JSON_BYTES: usize = 16 * 1024 * 1024;

const SCHEMA_V2: &str = r#"
CREATE TABLE IF NOT EXISTS app_config (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    schema_version INTEGER NOT NULL CHECK (schema_version >= 1),
    active_proxy_config_id TEXT
        REFERENCES proxy_configs(id) ON UPDATE CASCADE ON DELETE SET NULL,
    payload_json TEXT NOT NULL
        CHECK (json_valid(payload_json) AND length(payload_json) <= 16777216),
    updated_at_unix_ms INTEGER NOT NULL CHECK (updated_at_unix_ms >= 0)
) STRICT;

CREATE TABLE IF NOT EXISTS proxy_configs (
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) BETWEEN 1 AND 512),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 512),
    position INTEGER NOT NULL CHECK (position >= 0),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    has_subscription INTEGER NOT NULL CHECK (has_subscription IN (0, 1)),
    payload_json TEXT NOT NULL
        CHECK (json_valid(payload_json) AND length(payload_json) <= 16777216),
    created_at_unix_ms INTEGER NOT NULL CHECK (created_at_unix_ms >= 0),
    updated_at_unix_ms INTEGER NOT NULL CHECK (updated_at_unix_ms >= 0)
) STRICT;

CREATE INDEX IF NOT EXISTS proxy_configs_position
    ON proxy_configs(position);

CREATE TABLE IF NOT EXISTS rule_artifacts (
    sha256 TEXT PRIMARY KEY NOT NULL CHECK (length(sha256) = 64),
    file_size INTEGER NOT NULL CHECK (file_size >= 0),
    crc32 INTEGER NOT NULL CHECK (crc32 >= 0),
    major_version INTEGER NOT NULL CHECK (major_version >= 0),
    minor_version INTEGER NOT NULL CHECK (minor_version >= 0),
    entry_count INTEGER NOT NULL CHECK (entry_count >= 0),
    created_at_unix_ms INTEGER NOT NULL CHECK (created_at_unix_ms >= 0)
) STRICT;

CREATE TABLE IF NOT EXISTS scheduler_state (
    proxy_config_id TEXT PRIMARY KEY NOT NULL
        REFERENCES proxy_configs(id) ON DELETE CASCADE,
    failed_attempts INTEGER NOT NULL CHECK (failed_attempts >= 0),
    next_attempt_at_unix_ms INTEGER NOT NULL CHECK (next_attempt_at_unix_ms >= 0),
    updated_at_unix_ms INTEGER NOT NULL CHECK (updated_at_unix_ms >= 0)
) STRICT;
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchedulerRetryState {
    pub proxy_config_id: String,
    pub failed_attempts: u32,
    pub next_attempt_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug)]
pub struct LoadedDatabase {
    pub app_config: AppConfig,
    pub proxy_configs: Vec<ProxyConfig>,
    pub rule_artifacts: Vec<RuleArtifactMeta>,
}

/// Persistent SQLite v2 handle owned by `AppState`.
///
/// Opens the connection and verifies integrity once at initialization rather
/// than reopening and running `PRAGMA quick_check` on every request.
pub struct AppDatabase {
    dir: PathBuf,
    conn: Mutex<Connection>,
}

impl AppDatabase {
    pub fn open_in(dir: &Path) -> AppResult<Self> {
        let conn = open(dir)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            conn: Mutex::new(conn),
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.dir
    }

    pub fn db_path(&self) -> PathBuf {
        database_path(&self.dir)
    }

    fn lock_conn(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::internal("application database mutex is poisoned"))
    }

    pub fn load_all(&self) -> AppResult<LoadedDatabase> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let proxy_configs = load_proxy_configs_tx(&tx, &self.dir)?;
        let app_config = load_or_init_app_config_tx(&tx, &self.dir, &proxy_configs)?;
        let rule_artifacts = load_rule_artifacts_tx(&tx, &self.dir)?;
        commit_and_restrict(tx, &self.dir)?;
        Ok(LoadedDatabase {
            app_config,
            proxy_configs,
            rule_artifacts,
        })
    }

    pub fn save_app_config(&self, config: &AppConfig) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        // Ordinary settings writes must never re-select a stale profile.
        let selection = tx
            .query_row(
                "SELECT active_proxy_config_id FROM app_config WHERE id = 1",
                [],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(|e| database_error(&self.dir, e))?;
        if selection.is_some_and(|id| id != config.active_proxy_config_id) {
            return Err(AppError::conflict(
                "app_config",
                "selection",
                "活动配置已变化，请刷新后重试",
            ));
        }
        if read_app_payload_tx(&tx, &self.dir)?.pending_proxy_config_activation
            != config.pending_proxy_config_activation
        {
            return Err(AppError::conflict(
                "app_config",
                "selection",
                "运行配置切换状态已变化，请刷新后重试",
            ));
        }
        write_app_config_tx(&tx, &self.dir, config)?;
        commit_and_restrict(tx, &self.dir)
    }

    /// Insert or update a single `ProxyConfig` atomically, optionally activating
    /// it in the same transaction. Enforces optimistic concurrency (`expected_revision`)
    /// when updating an existing record.
    pub fn upsert_proxy_config(
        &self,
        config: &mut ProxyConfig,
        expected_revision: Option<u64>,
        activate: bool,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let existing_rev: Option<u64> = tx
            .query_row(
                "SELECT revision FROM proxy_configs WHERE id = ?1",
                [&config.id],
                |row| row.get::<_, i64>(0).map(|v| v as u64),
            )
            .optional()
            .map_err(|e| database_error(&self.dir, e))?;

        match (existing_rev, expected_revision) {
            (Some(current), Some(expected)) if current != expected => {
                return Err(AppError::conflict(
                    "proxy_config",
                    config.id.clone(),
                    format!(
                        "proxy config '{}' was modified concurrently (expected revision {expected}, current {current})",
                        config.id
                    ),
                ));
            }
            (None, Some(_)) => {
                return Err(AppError::not_found("proxy_config", config.id.clone()));
            }
            (Some(current), _) => {
                config.revision = current.saturating_add(1);
            }
            (None, None) => {
                config.revision = config.revision.max(1);
            }
        }

        upsert_proxy_config_tx(&tx, &self.dir, config)?;
        if activate {
            set_active_id_tx(&tx, &self.dir, Some(&config.id))?;
        }
        commit_and_restrict(tx, &self.dir)
    }

    /// Atomically commit a background/manual subscription sync result for `id`.
    ///
    /// Runs `transform` inside the `IMMEDIATE` transaction against the latest
    /// committed row so concurrent selection changes are preserved, and if the
    /// row was deleted or its subscription was detached while downloading,
    /// returns `Ok(None)` without resurrecting the deleted configuration.
    pub fn update_proxy_config_tx<F>(
        &self,
        id: &str,
        transform: F,
    ) -> AppResult<Option<ProxyConfig>>
    where
        F: FnOnce(&mut ProxyConfig) -> AppResult<bool>,
    {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let Some(mut current) = load_proxy_config_by_id_tx(&tx, &self.dir, id)? else {
            return Ok(None);
        };
        let keep = transform(&mut current)?;
        if !keep {
            return Ok(None);
        }
        current.revision = current.revision.saturating_add(1);
        upsert_proxy_config_tx(&tx, &self.dir, &current)?;
        commit_and_restrict(tx, &self.dir)?;
        Ok(Some(current))
    }

    /// Atomically set `app_config.active_proxy_config_id`.
    pub fn set_active_proxy_config(&self, active_id: Option<&str>) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        if let Some(id) = active_id {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM proxy_configs WHERE id = ?1)",
                    [id],
                    |row| row.get::<_, i64>(0).map(|v| v != 0),
                )
                .map_err(|e| database_error(&self.dir, e))?;
            if !exists {
                return Err(AppError::not_found("proxy_config", id.to_string()));
            }
        }
        set_active_id_tx(&tx, &self.dir, active_id)?;
        commit_and_restrict(tx, &self.dir)
    }

    /// Publish only the exact target that was prepared. Never discard the old
    /// profile on a stale selection, competing edit or failed transaction.
    pub(crate) fn commit_selection(
        &self,
        prior: Option<&str>,
        target: &str,
        revision: u64,
        remove: Option<&str>,
        expected_pending: Option<&crate::models::app_config::PendingProxyConfigActivation>,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let mut app = read_app_payload_tx(&tx, &self.dir)?;
        app.active_proxy_config_id = active_id_tx(&tx, &self.dir)?;
        if app.active_proxy_config_id.as_deref() != prior
            || app.pending_proxy_config_activation.as_ref() != expected_pending
            || remove.is_some_and(|id| Some(id) != prior || id == target)
            || load_proxy_config_by_id_tx(&tx, &self.dir, target)?
                .is_none_or(|cfg| cfg.revision != revision || cfg.content.is_none())
        {
            return Err(AppError::conflict(
                "proxy_config",
                target,
                "配置已变化，请刷新后重试",
            ));
        }
        app.active_proxy_config_id = Some(target.to_owned());
        app.pending_proxy_config_activation = None;
        write_app_config_tx(&tx, &self.dir, &app)?;
        if let Some(id) = remove {
            if tx
                .execute("DELETE FROM proxy_configs WHERE id = ?1", [id])
                .map_err(|e| database_error(&self.dir, e))?
                != 1
            {
                return Err(AppError::not_found("proxy_config", id.to_owned()));
            }
        }
        commit_and_restrict(tx, &self.dir)
    }

    pub(crate) fn compare_exchange_pending_activation(
        &self,
        previous: Option<&crate::models::app_config::PendingProxyConfigActivation>,
        next: Option<crate::models::app_config::PendingProxyConfigActivation>,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let mut app = read_app_payload_tx(&tx, &self.dir)?;
        app.active_proxy_config_id = active_id_tx(&tx, &self.dir)?;
        if app.pending_proxy_config_activation.as_ref() != previous {
            return Err(AppError {
                code: "config_apply_uncertain",
                message: "已有未确认的运行配置切换".into(),
                details: None,
            });
        }
        app.pending_proxy_config_activation = next;
        write_app_config_tx(&tx, &self.dir, &app)?;
        commit_and_restrict(tx, &self.dir)
    }

    /// Atomically delete `id` and optionally update `active_proxy_config_id`
    /// (to `Some(next_id)` or `None`). Foreign key `ON DELETE CASCADE` also
    /// removes its `scheduler_state` row atomically.
    pub fn delete_proxy_config(
        &self,
        id: &str,
        next_active: Option<Option<&str>>,
    ) -> AppResult<bool> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        if read_app_payload_tx(&tx, &self.dir)?
            .pending_proxy_config_activation
            .is_some()
        {
            return Err(AppError {
                code: "config_apply_uncertain",
                message: "运行配置操作尚未确认，未删除配置".into(),
                details: None,
            });
        }
        if (active_id_tx(&tx, &self.dir)?.as_deref() == Some(id)) != next_active.is_some() {
            return Err(AppError::conflict(
                "proxy_config",
                id,
                "活动配置已变化，请刷新后重试",
            ));
        }
        if let Some(new_active) = next_active {
            if let Some(next_id) = new_active {
                if next_id == id {
                    return Err(AppError::invalid_argument(
                        "replacement proxy config cannot be the config being deleted",
                    ));
                }
                let exists: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM proxy_configs WHERE id = ?1)",
                        [next_id],
                        |row| row.get::<_, i64>(0).map(|v| v != 0),
                    )
                    .map_err(|e| database_error(&self.dir, e))?;
                if !exists {
                    return Err(AppError::not_found("proxy_config", next_id.to_string()));
                }
            }
            set_active_id_tx(&tx, &self.dir, new_active)?;
        }
        let deleted = tx
            .execute("DELETE FROM proxy_configs WHERE id = ?1", [id])
            .map_err(|e| database_error(&self.dir, e))?;
        commit_and_restrict(tx, &self.dir)?;
        Ok(deleted > 0)
    }

    pub(crate) fn commit_confirmed_profile_stop(
        &self,
        intent: &crate::models::app_config::PendingProxyConfigActivation,
        remove: bool,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let mut app = read_app_payload_tx(&tx, &self.dir)?;
        if active_id_tx(&tx, &self.dir)?.as_deref() != Some(intent.target_id.as_str())
            || app.pending_proxy_config_activation.as_ref() != Some(intent)
            || load_proxy_config_by_id_tx(&tx, &self.dir, &intent.target_id)?
                .is_none_or(|cfg| cfg.revision != intent.target_revision)
        {
            return Err(AppError {
                code: "config_apply_uncertain",
                message: "停止已回执，但删除范围已变化".into(),
                details: None,
            });
        }
        app.pending_proxy_config_activation = None;
        app.active_proxy_config_id = None;
        write_app_config_tx(&tx, &self.dir, &app)?;
        if remove {
            tx.execute(
                "DELETE FROM proxy_configs WHERE id = ?1",
                [&intent.target_id],
            )
            .map_err(|e| database_error(&self.dir, e))?;
        }
        commit_and_restrict(tx, &self.dir)
    }

    /// Record selector preference on the target `ProxyConfig` without touching
    /// any other entity.
    pub fn record_selection(
        &self,
        config_id: &str,
        group: &str,
        member: &str,
    ) -> AppResult<Option<ProxyConfig>> {
        self.update_proxy_config_tx(config_id, |cfg| {
            cfg.selections.insert(group.to_string(), member.to_string());
            cfg.updated_at_unix_ms = now_unix_ms();
            Ok(true)
        })
    }

    // ── Rule artifacts index ──

    pub fn upsert_rule_artifact(&self, meta: &RuleArtifactMeta) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        tx.execute(
            "INSERT INTO rule_artifacts(sha256, file_size, crc32, major_version, minor_version, entry_count, created_at_unix_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(sha256) DO NOTHING",
            params![
                meta.sha256,
                meta.file_size as i64,
                meta.crc32 as i64,
                meta.major_version as i64,
                meta.minor_version as i64,
                meta.entry_count as i64,
                meta.created_at_unix_ms as i64,
            ],
        )
        .map_err(|e| database_error(&self.dir, e))?;
        commit_and_restrict(tx, &self.dir)
    }

    pub fn list_rule_artifacts(&self) -> AppResult<Vec<RuleArtifactMeta>> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let items = load_rule_artifacts_tx(&tx, &self.dir)?;
        commit_and_restrict(tx, &self.dir)?;
        Ok(items)
    }

    pub fn prune_rule_artifacts(&self, keep: &HashSet<String>) -> AppResult<Vec<String>> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let all = load_rule_artifacts_tx(&tx, &self.dir)?;
        let mut removed = Vec::new();
        for item in all {
            if !keep.contains(&item.sha256) {
                tx.execute(
                    "DELETE FROM rule_artifacts WHERE sha256 = ?1",
                    [&item.sha256],
                )
                .map_err(|e| database_error(&self.dir, e))?;
                removed.push(item.sha256);
            }
        }
        commit_and_restrict(tx, &self.dir)?;
        Ok(removed)
    }

    // ── Scheduler retry state ──

    pub fn load_scheduler_states(&self) -> AppResult<BTreeMap<String, SchedulerRetryState>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT proxy_config_id, failed_attempts, next_attempt_at_unix_ms, updated_at_unix_ms
                 FROM scheduler_state",
            )
            .map_err(|e| database_error(&self.dir, e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(SchedulerRetryState {
                    proxy_config_id: row.get(0)?,
                    failed_attempts: row.get::<_, i64>(1)? as u32,
                    next_attempt_at_unix_ms: row.get::<_, i64>(2)? as u64,
                    updated_at_unix_ms: row.get::<_, i64>(3)? as u64,
                })
            })
            .map_err(|e| database_error(&self.dir, e))?;
        let mut map = BTreeMap::new();
        for row in rows {
            let state = row.map_err(|e| database_error(&self.dir, e))?;
            map.insert(state.proxy_config_id.clone(), state);
        }
        Ok(map)
    }

    pub fn save_scheduler_state(&self, state: &SchedulerRetryState) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM proxy_configs WHERE id = ?1)",
                [&state.proxy_config_id],
                |row| row.get::<_, i64>(0).map(|v| v != 0),
            )
            .map_err(|e| database_error(&self.dir, e))?;
        if !exists {
            return Ok(());
        }
        tx.execute(
            "INSERT INTO scheduler_state(proxy_config_id, failed_attempts, next_attempt_at_unix_ms, updated_at_unix_ms)
             VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(proxy_config_id) DO UPDATE SET
                 failed_attempts = excluded.failed_attempts,
                 next_attempt_at_unix_ms = excluded.next_attempt_at_unix_ms,
                 updated_at_unix_ms = excluded.updated_at_unix_ms",
            params![
                state.proxy_config_id,
                state.failed_attempts as i64,
                state.next_attempt_at_unix_ms as i64,
                state.updated_at_unix_ms as i64,
            ],
        )
        .map_err(|e| database_error(&self.dir, e))?;
        commit_and_restrict(tx, &self.dir)
    }

    pub fn clear_scheduler_state(&self, proxy_config_id: &str) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        tx.execute(
            "DELETE FROM scheduler_state WHERE proxy_config_id = ?1",
            [proxy_config_id],
        )
        .map_err(|e| database_error(&self.dir, e))?;
        commit_and_restrict(tx, &self.dir)
    }
}

// ── Internal SQLite Helpers ──

pub(crate) fn database_path(dir: &Path) -> PathBuf {
    dir.join(DATABASE_FILE)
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

pub(super) fn open(dir: &Path) -> AppResult<Connection> {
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
    if !is_verified_database(&path, identity) || !has_expected_schema_header(&connection) {
        init_schema(&mut connection, dir)?;
        verify_integrity(&connection, dir)?;
        mark_database_verified(&path, file_identity(&path));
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

fn init_schema(connection: &mut Connection, dir: &Path) -> AppResult<()> {
    let application_id: i32 = connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if application_id != 0 && application_id != APPLICATION_ID {
        return Err(AppError::invalid_argument(
            "application database belongs to a different application or schema family",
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
    if version == SCHEMA_VERSION && application_id == APPLICATION_ID {
        return Ok(());
    }
    let tx = immediate_transaction(connection, dir)?;
    tx.execute_batch(SCHEMA_V2)
        .map_err(|error| database_error(dir, error))?;
    tx.execute_batch(storage::SCHEMA)
        .map_err(|error| database_error(dir, error))?;
    tx.pragma_update(None, "application_id", APPLICATION_ID)
        .map_err(|error| database_error(dir, error))?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(|error| database_error(dir, error))?;
    commit_and_restrict(tx, dir)
}

fn verify_integrity(connection: &Connection, dir: &Path) -> AppResult<()> {
    #[cfg(test)]
    record_test_quick_check(dir);
    let result: String = connection
        .pragma_query_value(None, "quick_check", |row| row.get(0))
        .map_err(|error| database_error(dir, error))?;
    if !result.eq_ignore_ascii_case("ok") {
        return Err(AppError::internal(format!(
            "application database integrity check failed: {result}"
        )));
    }
    Ok(())
}

fn immediate_transaction<'a>(
    connection: &'a mut Connection,
    dir: &Path,
) -> AppResult<Transaction<'a>> {
    connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| database_error(dir, error))
}

pub(super) fn commit_and_restrict(transaction: Transaction<'_>, dir: &Path) -> AppResult<()> {
    transaction
        .commit()
        .map_err(|error| database_error(dir, error))?;
    #[cfg(test)]
    record_test_write_transaction(dir);
    restrict_database_permissions(&database_path(dir))
}

fn restrict_database_permissions(path: &Path) -> AppResult<()> {
    #[cfg(unix)]
    {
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
                        message: format!("failed to set database permissions: {error}"),
                        details: Some(
                            serde_json::json!({ "path": candidate.display().to_string() }),
                        ),
                    },
                )?;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn load_proxy_configs_tx(tx: &Transaction<'_>, dir: &Path) -> AppResult<Vec<ProxyConfig>> {
    let mut stmt = tx
        .prepare("SELECT payload_json, revision, position FROM proxy_configs ORDER BY position ASC, created_at_unix_ms ASC")
        .map_err(|e| database_error(dir, e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)? as u64,
                row.get::<_, i64>(2)? as u32,
            ))
        })
        .map_err(|e| database_error(dir, e))?;
    let mut items = Vec::new();
    for row in rows {
        let (json_str, revision, position) = row.map_err(|e| database_error(dir, e))?;
        let mut cfg: ProxyConfig = serde_json::from_str(&json_str).map_err(|e| {
            AppError::internal(format!("failed to deserialize proxy_config row: {e}"))
        })?;
        cfg.revision = revision;
        cfg.position = position;
        items.push(cfg);
    }
    Ok(items)
}

fn load_proxy_config_by_id_tx(
    tx: &Transaction<'_>,
    dir: &Path,
    id: &str,
) -> AppResult<Option<ProxyConfig>> {
    let row = tx
        .query_row(
            "SELECT payload_json, revision, position FROM proxy_configs WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, i64>(2)? as u32,
                ))
            },
        )
        .optional()
        .map_err(|e| database_error(dir, e))?;
    match row {
        Some((json_str, revision, position)) => {
            let mut cfg: ProxyConfig = serde_json::from_str(&json_str).map_err(|e| {
                AppError::internal(format!("failed to deserialize proxy_config '{id}': {e}"))
            })?;
            cfg.revision = revision;
            cfg.position = position;
            Ok(Some(cfg))
        }
        None => Ok(None),
    }
}

fn load_or_init_app_config_tx(
    tx: &Transaction<'_>,
    dir: &Path,
    proxy_configs: &[ProxyConfig],
) -> AppResult<AppConfig> {
    let row = tx
        .query_row(
            "SELECT schema_version, active_proxy_config_id, payload_json FROM app_config WHERE id = 1",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? as u32,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|e| database_error(dir, e))?;

    match row {
        Some((schema_version, active_id, json_str)) => {
            if schema_version != APP_CONFIG_SCHEMA_VERSION {
                return Err(AppError::invalid_argument(format!(
                    "unsupported app_config schema_version {schema_version} (expected {APP_CONFIG_SCHEMA_VERSION})"
                )));
            }
            let mut cfg: AppConfig = serde_json::from_str(&json_str).map_err(|e| {
                AppError::internal(format!("failed to deserialize app_config row: {e}"))
            })?;
            cfg.schema_version = schema_version;
            // Authoritative active pointer comes from the FK-enforced column.
            cfg.active_proxy_config_id =
                active_id.filter(|id| proxy_configs.iter().any(|p| p.id == *id));
            Ok(cfg)
        }
        None => {
            let default = AppConfig::default();
            write_app_config_tx(tx, dir, &default)?;
            Ok(default)
        }
    }
}

fn write_app_config_tx(tx: &Transaction<'_>, dir: &Path, config: &AppConfig) -> AppResult<()> {
    if config.schema_version != APP_CONFIG_SCHEMA_VERSION {
        return Err(AppError::invalid_argument(format!(
            "app_config schema_version must be {APP_CONFIG_SCHEMA_VERSION}"
        )));
    }
    let payload_json = serde_json::to_string(config)
        .map_err(|e| AppError::internal(format!("failed to serialize app_config: {e}")))?;
    if payload_json.len() > MAX_RECORD_JSON_BYTES {
        return Err(AppError::invalid_argument(
            "app_config payload exceeds 16 MiB",
        ));
    }
    let now = now_unix_ms() as i64;
    tx.execute(
        "INSERT INTO app_config(id, schema_version, active_proxy_config_id, payload_json, updated_at_unix_ms)
         VALUES(1, ?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET
             schema_version = excluded.schema_version,
             active_proxy_config_id = excluded.active_proxy_config_id,
             payload_json = excluded.payload_json,
             updated_at_unix_ms = excluded.updated_at_unix_ms",
        params![
            config.schema_version as i64,
            config.active_proxy_config_id,
            payload_json,
            now
        ],
    )
    .map_err(|e| database_error(dir, e))?;
    Ok(())
}

fn active_id_tx(tx: &Transaction<'_>, dir: &Path) -> AppResult<Option<String>> {
    tx.query_row(
        "SELECT active_proxy_config_id FROM app_config WHERE id = 1",
        [],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
    .map_err(|e| database_error(dir, e))
}

fn read_app_payload_tx(tx: &Transaction<'_>, dir: &Path) -> AppResult<AppConfig> {
    let row = tx
        .query_row(
            "SELECT payload_json FROM app_config WHERE id = 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| database_error(dir, e))?;
    match row {
        Some(json_str) => serde_json::from_str(&json_str)
            .map_err(|e| AppError::internal(format!("failed to deserialize app_config: {e}"))),
        None => Ok(AppConfig::default()),
    }
}

fn set_active_id_tx(tx: &Transaction<'_>, dir: &Path, active_id: Option<&str>) -> AppResult<()> {
    let mut cfg = read_app_payload_tx(tx, dir)?;
    if cfg.pending_proxy_config_activation.is_some() {
        return Err(AppError {
            code: "config_apply_uncertain",
            message: "上一项配置切换尚未确认".into(),
            details: None,
        });
    }
    cfg.active_proxy_config_id = active_id.map(str::to_string);
    write_app_config_tx(tx, dir, &cfg)
}

fn upsert_proxy_config_tx(tx: &Transaction<'_>, dir: &Path, config: &ProxyConfig) -> AppResult<()> {
    let payload_json = serde_json::to_string(config)
        .map_err(|e| AppError::internal(format!("failed to serialize proxy_config: {e}")))?;
    if payload_json.len() > MAX_RECORD_JSON_BYTES {
        return Err(AppError::invalid_argument(
            "proxy_config payload exceeds 16 MiB",
        ));
    }
    tx.execute(
        "INSERT INTO proxy_configs(id, name, position, revision, has_subscription, payload_json, created_at_unix_ms, updated_at_unix_ms)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET
             name = excluded.name,
             position = excluded.position,
             revision = excluded.revision,
             has_subscription = excluded.has_subscription,
             payload_json = excluded.payload_json,
             updated_at_unix_ms = excluded.updated_at_unix_ms",
        params![
            config.id,
            config.name,
            config.position as i64,
            config.revision as i64,
            if config.subscription.is_some() { 1i64 } else { 0i64 },
            payload_json,
            config.created_at_unix_ms as i64,
            config.updated_at_unix_ms as i64,
        ],
    )
    .map_err(|e| database_error(dir, e))?;
    Ok(())
}

fn load_rule_artifacts_tx(tx: &Transaction<'_>, dir: &Path) -> AppResult<Vec<RuleArtifactMeta>> {
    let mut stmt = tx
        .prepare(
            "SELECT sha256, file_size, crc32, major_version, minor_version, entry_count, created_at_unix_ms
             FROM rule_artifacts",
        )
        .map_err(|e| database_error(dir, e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(RuleArtifactMeta {
                sha256: row.get(0)?,
                file_size: row.get::<_, i64>(1)? as u64,
                crc32: row.get::<_, i64>(2)? as u32,
                major_version: row.get::<_, i64>(3)? as u16,
                minor_version: row.get::<_, i64>(4)? as u16,
                entry_count: row.get::<_, i64>(5)? as u64,
                created_at_unix_ms: row.get::<_, i64>(6)? as u64,
            })
        })
        .map_err(|e| database_error(dir, e))?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|e| database_error(dir, e))?);
    }
    Ok(items)
}

fn database_error(dir: &Path, error: rusqlite::Error) -> AppError {
    invalidate_verified_database(dir);
    AppError {
        code: "database_error",
        message: format!("application database error: {error}"),
        details: Some(serde_json::json!({ "path": database_path(dir).display().to_string() })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::proxy_config::{SubscriptionFormat, SubscriptionOptions};
    use serde_json::json;

    fn sample_config(id: &str, name: &str) -> ProxyConfig {
        ProxyConfig {
            preserve_rules: None,
            id: id.to_string(),
            name: name.to_string(),
            position: 0,
            content: Some(json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "rule_sets": [], "final": { "type": "direct" } }
            })),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1000,
            updated_at_unix_ms: 1000,
            capabilities: Default::default(),
        }
    }

    #[test]
    fn replacement_checks_selection_and_revision_before_delete() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        db.load_all().unwrap();
        db.upsert_proxy_config(&mut sample_config("a", "A"), None, true)
            .unwrap();
        db.upsert_proxy_config(&mut sample_config("b", "B"), None, false)
            .unwrap();
        assert!(db.delete_proxy_config("a", None).is_err());
        assert!(db
            .commit_selection(Some("a"), "b", 2, Some("a"), None)
            .is_err());
        assert!(db.commit_selection(None, "b", 1, None, None).is_err());
        let before = db.load_all().unwrap();
        assert_eq!(
            before.app_config.active_proxy_config_id.as_deref(),
            Some("a")
        );
        assert_eq!(before.proxy_configs.len(), 2);
        db.commit_selection(Some("a"), "b", 1, Some("a"), None)
            .unwrap();
        assert!(db.save_app_config(&before.app_config).is_err());
        let after = db.load_all().unwrap();
        assert_eq!(
            after.app_config.active_proxy_config_id.as_deref(),
            Some("b")
        );
        assert_eq!(after.proxy_configs.len(), 1);
    }

    #[test]
    fn pending_activation_survives_reopen_and_rejects_replay_or_stale_write() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        db.upsert_proxy_config(&mut sample_config("a", "A"), None, true)
            .unwrap();
        db.upsert_proxy_config(&mut sample_config("b", "B"), None, false)
            .unwrap();
        let stale = db.load_all().unwrap().app_config;
        let intent = crate::models::app_config::PendingProxyConfigActivation {
            target_id: "b".into(),
            target_revision: 1,
            started_at_unix_ms: 20,
        };
        db.compare_exchange_pending_activation(None, Some(intent.clone()))
            .unwrap();
        drop(db);
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let current = db.load_all().unwrap().app_config;
        assert_eq!(current.active_proxy_config_id.as_deref(), Some("a"));
        assert_eq!(
            current.pending_proxy_config_activation.as_ref(),
            Some(&intent)
        );
        assert!(db.save_app_config(&stale).is_err());
        assert!(db.commit_selection(Some("a"), "b", 1, None, None).is_err());
        assert!(db
            .compare_exchange_pending_activation(None, Some(intent.clone()))
            .is_err());
        db.commit_selection(Some("a"), "b", 1, None, Some(&intent))
            .unwrap();
        assert!(db
            .load_all()
            .unwrap()
            .app_config
            .pending_proxy_config_activation
            .is_none());
    }

    #[test]
    fn singleton_app_config_and_active_pointer_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();

        let loaded = db.load_all().unwrap();
        assert_eq!(loaded.app_config.schema_version, APP_CONFIG_SCHEMA_VERSION);
        assert_eq!(loaded.app_config.active_proxy_config_id, None);
        assert!(loaded.proxy_configs.is_empty());

        let mut cfg = sample_config("cfg-1", "Alpha");
        db.upsert_proxy_config(&mut cfg, None, true).unwrap();
        assert_eq!(cfg.revision, 1);

        let loaded = db.load_all().unwrap();
        assert_eq!(
            loaded.app_config.active_proxy_config_id.as_deref(),
            Some("cfg-1")
        );
        assert_eq!(loaded.proxy_configs.len(), 1);

        // Deleting last config clears active_proxy_config_id atomically.
        db.delete_proxy_config("cfg-1", Some(None)).unwrap();
        let loaded = db.load_all().unwrap();
        assert_eq!(loaded.app_config.active_proxy_config_id, None);
        assert!(loaded.proxy_configs.is_empty());
    }

    #[test]
    fn cas_prevents_stale_overwrite_and_deleted_resurrection() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();

        let mut cfg = sample_config("sub-1", "Sub");
        cfg.subscription = Some(SubscriptionOptions {
            use_proxy: None,
            last_resolved_user_agent: None,
            pending_apply: None,
            node_filter: None,
            website_url: None,
            probe_after_update: None,
            send_device_id: None,
            fetch_site_icon: None,
            site_icon_data_url: None,
            decrypt_secret: None,
            has_decrypt_secret: false,
            url: "https://example.invalid/sub".into(),
            enabled: true,
            reload_after_update: true,
            update_interval_secs: 3600,
            format: SubscriptionFormat::Auto,
            user_agent: None,
            etag: None,
            last_modified: None,
            content_sha256: None,
            last_updated_at_unix_ms: None,
            last_checked_at_unix_ms: None,
            last_error: None,
            node_count: None,
            upload_bytes: None,
            download_bytes: None,
            used_bytes: None,
            total_bytes: None,
            expire_at_unix_ms: None,
        });
        db.upsert_proxy_config(&mut cfg, None, false).unwrap();

        // Update once -> revision becomes 2.
        let mut updated = cfg.clone();
        updated.name = "Sub v2".into();
        db.upsert_proxy_config(&mut updated, Some(1), false)
            .unwrap();
        assert_eq!(updated.revision, 2);

        // Stale revision 1 must fail with conflict.
        let mut stale = cfg.clone();
        stale.name = "Stale".into();
        let err = db
            .upsert_proxy_config(&mut stale, Some(1), false)
            .unwrap_err();
        assert_eq!(err.code, "conflict");

        // Delete config -> concurrent sync commit must return None and NOT resurrect.
        db.delete_proxy_config("sub-1", None).unwrap();
        let committed = db
            .update_proxy_config_tx("sub-1", |c| {
                c.name = "Resurrected".into();
                Ok(true)
            })
            .unwrap();
        assert!(committed.is_none());
        assert!(db.load_all().unwrap().proxy_configs.is_empty());
    }

    #[test]
    fn persisted_dns_customization_is_independent_of_server_choice() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        for customized in [false, true] {
            let mut app = AppConfig::default();
            app.dns.default_server = "google".to_string();
            app.dns_customized = customized;
            db.save_app_config(&app).unwrap();
            assert_eq!(db.load_all().unwrap().app_config.dns_customized, customized);
        }
    }
}
