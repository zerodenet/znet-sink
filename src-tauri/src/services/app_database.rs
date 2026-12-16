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
use crate::models::proxy_config::{ProfileOperationGuard, ProxyConfig};
use crate::models::proxy_config::{
    ProfileOperationKind as Kind, ProfileOperationReceipt as Receipt,
    ProfileOperationStatus as Status,
};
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

/// Decoded before committing so the caller can publish without a second
/// fallible read after consuming the runtime reservation.
#[derive(Debug)]
pub(crate) struct ProfileCommit<T> {
    pub app: AppConfig,
    pub configs: Vec<ProxyConfig>,
    pub value: T,
}

fn commit_profiles<T>(tx: Transaction<'_>, dir: &Path, value: T) -> AppResult<ProfileCommit<T>> {
    let configs = load_proxy_configs_tx(&tx, dir)?;
    let app = load_or_init_app_config_tx(&tx, dir, &configs)?;
    commit_and_restrict(tx, dir)?;
    Ok(ProfileCommit {
        app,
        configs,
        value,
    })
}

/// Immutable selection read before awaiting the runtime owner. Recheck both
/// the pointer generation and the old material at reservation and publication.
#[derive(Clone, Copy)]
pub(crate) struct SelectionFence<'a> {
    pub prior: Option<&'a str>,
    pub generation: u64,
    pub prior_revision: Option<u64>,
}

impl SelectionFence<'_> {
    fn check(self, tx: &Transaction<'_>, dir: &Path, app: &AppConfig) -> AppResult<()> {
        if app.selection_generation != self.generation
            || active_id_tx(tx, dir)?.as_deref() != self.prior
            || match self.prior {
                Some(id) => load_proxy_config_by_id_tx(tx, dir, id)?
                    .is_none_or(|row| Some(row.revision) != self.prior_revision),
                None => self.prior_revision.is_some(),
            }
        {
            return Err(AppError::conflict(
                "proxy_config",
                "selection",
                "活动配置已变化",
            ));
        }
        Ok(())
    }
}

/// Persistent SQLite v2 handle owned by `AppState`.
///
/// Opens the connection and verifies integrity once at initialization rather
/// than reopening and running `PRAGMA quick_check` on every request.
pub struct AppDatabase {
    dir: PathBuf,
    conn: Mutex<Connection>,
}

// A bounded, host-only member of the v2 singleton payload. Not an AppConfig
// setting: never accept it from callers or expose it via normal settings reads.
const RECEIPT_LIMIT: usize = 256;

pub(crate) enum ProfileWrite<'a> {
    Edit,
    Refresh(Option<&'a Receipt>),
}

fn clear_scheduler_tx(tx: &Transaction<'_>, dir: &Path, id: &str) -> AppResult<()> {
    tx.execute("DELETE FROM scheduler_state WHERE proxy_config_id=?1", [id])
        .map_err(|e| database_error(dir, e))?;
    Ok(())
}

fn complete_refresh_tx(
    tx: &Transaction<'_>,
    dir: &Path,
    id: &str,
    operation: Option<&Receipt>,
) -> AppResult<()> {
    clear_scheduler_tx(tx, dir, id)?;
    write_receipt_tx(tx, dir, operation, Status::Committed)
}

fn receipts(conn: &Connection, dir: &Path) -> AppResult<Vec<Receipt>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT json_extract(payload_json, '$.profileOperations') FROM app_config WHERE id=1",
            [],
            |row| row.get(0),
        )
        .map_err(|e| database_error(dir, e))?;
    let rows: Vec<Receipt> = serde_json::from_str(raw.as_deref().unwrap_or("[]"))
        .map_err(|_| AppError::internal("操作记录不可读"))?;
    if rows.len() > RECEIPT_LIMIT || rows.iter().any(|r| !valid_operation_id(&r.operation_id)) {
        return Err(AppError::internal("操作记录无效"));
    }
    Ok(rows)
}

fn valid_operation_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn write_receipt_tx(
    tx: &Transaction<'_>,
    dir: &Path,
    op: Option<&Receipt>,
    status: Status,
) -> AppResult<()> {
    let Some(op) = op else { return Ok(()) };
    let conflict = || AppError::conflict("proxy_config", "operation", "操作记录已变化");
    let mut rows = receipts(tx, dir)?;
    let existing = rows.iter_mut().find(|r| r.operation_id == op.operation_id);
    if status == Status::Pending {
        if existing.is_some() || !valid_operation_id(&op.operation_id) {
            return Err(conflict());
        }
        if rows.len() == RECEIPT_LIMIT {
            let expired = rows
                .iter()
                .position(|r| matches!(r.status, Status::Published | Status::Failed))
                .ok_or_else(conflict)?;
            rows.remove(expired);
        }
        rows.push(op.clone());
    } else {
        let row = existing
            .filter(|r| r.kind == op.kind)
            .ok_or_else(conflict)?;
        match (row.status, status) {
            (Status::Pending, Status::Committed | Status::Failed | Status::Unknown)
            | (Status::Committed, Status::Published) => row.status = status,
            // Never downgrade the evidence written atomically with the row
            // if post-commit permissions or publication could not be verified.
            (Status::Committed | Status::Failed, Status::Unknown)
            | (Status::Failed, Status::Failed) => return Ok(()),
            _ => return Err(conflict()),
        }
    }
    let payload =
        serde_json::to_string(&rows).map_err(|_| AppError::internal("操作记录写入失败"))?;
    if tx.execute("UPDATE app_config SET payload_json=json_set(payload_json,'$.profileOperations',json(?1)) WHERE id=1", [payload])
        .map_err(|e| database_error(dir, e))? != 1 {
        return Err(conflict());
    }
    Ok(())
}

impl AppDatabase {
    pub(crate) fn begin_operation(
        &self,
        id: Option<String>,
        kind: Kind,
    ) -> AppResult<Option<Receipt>> {
        let Some(operation_id) = id else {
            return Ok(None);
        };
        let receipt = Receipt {
            operation_id,
            kind,
            status: Status::Pending,
        };
        self.record_operation(&receipt, Status::Pending)?;
        Ok(Some(receipt))
    }

    pub(crate) fn record_operation(&self, receipt: &Receipt, status: Status) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        write_receipt_tx(&tx, &self.dir, Some(receipt), status)?;
        commit_and_restrict(tx, &self.dir)
    }

    pub(crate) fn operation_status(&self, id: &str) -> AppResult<Option<Receipt>> {
        if !valid_operation_id(id) {
            return Err(AppError::invalid_argument("无效操作编号"));
        }
        let conn = self.lock_conn()?;
        Ok(receipts(&conn, &self.dir)?
            .into_iter()
            .find(|r| r.operation_id == id))
    }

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
        let persisted = read_app_payload_tx(&tx, &self.dir)?;
        if persisted.pending_proxy_config_activation != config.pending_proxy_config_activation
            || persisted.selection_generation != config.selection_generation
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
        let existing = load_proxy_config_by_id_tx(&tx, &self.dir, &config.id)?;
        if existing.is_some() || activate || config.subscription.is_some() {
            writable_app_tx(&tx, &self.dir)?;
        }
        if let Some(old) = &existing {
            crate::services::proxy_config::require_refresh_admitted(old)?;
            if let (Some(before), Some(after)) = (&old.subscription, &config.subscription) {
                if before.url != after.url {
                    check_subscription_source(&tx, &self.dir, &config.id, &after.url, false)?;
                }
            }
        }
        let existing_rev = existing.map(|row| row.revision);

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

    /// Check the full validated URL under the same writer reservation as the insert.
    /// Never merge existing rows or return a source identifier on conflict.
    pub(crate) fn insert_subscription(&self, config: &ProxyConfig) -> AppResult<()> {
        let sub = config
            .subscription
            .as_ref()
            .ok_or_else(|| AppError::invalid_argument("subscription required"))?;
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        writable_app_tx(&tx, &self.dir)?;
        check_subscription_source(&tx, &self.dir, &config.id, &sub.url, true)?;
        upsert_proxy_config_tx(&tx, &self.dir, config)?;
        commit_and_restrict(tx, &self.dir)
    }

    pub(crate) fn admitted_profile(
        &self,
        id: &str,
        guard: Option<&ProfileOperationGuard>,
    ) -> AppResult<(ProxyConfig, u64)> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| database_error(&self.dir, e))?;
        let app = writable_app_tx(&tx, &self.dir)?;
        let row = load_proxy_config_by_id_tx(&tx, &self.dir, id)?
            .ok_or_else(|| AppError::not_found("proxy_config", id))?;
        crate::services::proxy_config::require_refresh_admitted(&row)?;
        if let Some(g) = guard {
            check_profile_guard(&tx, &self.dir, &row, g)?;
        }
        Ok((row, app.selection_generation))
    }

    pub(crate) fn check_runtime_snapshot(
        &self,
        app: &AppConfig,
        active: Option<&ProxyConfig>,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| database_error(&self.dir, e))?;
        let current = writable_app_tx(&tx, &self.dir)?;
        if current.selection_generation != app.selection_generation
            || active_id_tx(&tx, &self.dir)? != app.active_proxy_config_id
            || active.map(|p| &p.id) != app.active_proxy_config_id.as_ref()
            || match active {
                Some(row) => load_proxy_config_by_id_tx(&tx, &self.dir, &row.id)?
                    .is_none_or(|saved| saved.revision != row.revision),
                None => false,
            }
        {
            return Err(AppError::conflict(
                "proxy_config",
                "selection",
                "活动配置已变化",
            ));
        }
        Ok(())
    }

    pub(crate) fn guarded_profile(
        &self,
        id: &str,
        guard: &ProfileOperationGuard,
    ) -> AppResult<ProxyConfig> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let current = load_proxy_config_by_id_tx(&tx, &self.dir, id)?
            .ok_or_else(|| AppError::not_found("proxy_config", id))?;
        check_profile_guard(&tx, &self.dir, &current, guard)?;
        Ok(current)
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
        self.update_guarded_profile_tx(id, None, None, transform)
    }

    pub(crate) fn update_guarded_profile_tx<F>(
        &self,
        id: &str,
        guard: Option<&ProfileOperationGuard>,
        generation: Option<u64>,
        transform: F,
    ) -> AppResult<Option<ProxyConfig>>
    where
        F: FnOnce(&mut ProxyConfig) -> AppResult<bool>,
    {
        self.update_profile_tx(id, guard, generation, ProfileWrite::Edit, transform)
    }

    pub(crate) fn update_profile_tx<F>(
        &self,
        id: &str,
        guard: Option<&ProfileOperationGuard>,
        generation: Option<u64>,
        write: ProfileWrite<'_>,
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
        if let Some(guard) = guard {
            check_profile_guard(&tx, &self.dir, &current, guard)?;
        }
        let app = writable_app_tx(&tx, &self.dir)?;
        if generation.is_some_and(|g| app.selection_generation != g) {
            return Err(AppError::conflict("proxy_config", id, "活动配置已变化"));
        }
        crate::services::proxy_config::require_refresh_admitted(&current)?;
        let was_subscribed = current.subscription.is_some();
        let keep = transform(&mut current)?;
        if !keep {
            return Ok(None);
        }
        current.revision = current.revision.saturating_add(1);
        upsert_proxy_config_tx(&tx, &self.dir, &current)?;
        if was_subscribed && current.subscription.is_none() {
            // A paused source must never survive a failed detach without its pause.
            clear_scheduler_tx(&tx, &self.dir, id)?;
        } else if let ProfileWrite::Refresh(operation) = write {
            if current
                .subscription
                .as_ref()
                .is_some_and(|sub| sub.pending_apply.is_none())
            {
                complete_refresh_tx(&tx, &self.dir, id, operation)?;
            }
        }
        commit_and_restrict(tx, &self.dir)?;
        Ok(Some(current))
    }

    #[cfg(test)]
    pub(crate) fn finish_refresh(
        &self,
        id: &str,
        marker: &crate::models::proxy_config::SubscriptionApplyPending,
        candidate: Option<ProxyConfig>,
    ) -> AppResult<ProfileCommit<ProxyConfig>> {
        self.finish_refresh_tracked(id, marker, candidate, None)
    }

    /// Only a bound terminal receipt can consume an active refresh reservation.
    pub(crate) fn finish_refresh_tracked(
        &self,
        id: &str,
        marker: &crate::models::proxy_config::SubscriptionApplyPending,
        candidate: Option<ProxyConfig>,
        operation: Option<&Receipt>,
    ) -> AppResult<ProfileCommit<ProxyConfig>> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let conflict = || AppError::conflict("proxy_config", id, "订阅应用状态已变化");
        let mut current = load_proxy_config_by_id_tx(&tx, &self.dir, id)?.ok_or_else(conflict)?;
        if active_id_tx(&tx, &self.dir)?.as_deref() != Some(id)
            || read_app_payload_tx(&tx, &self.dir)?
                .pending_proxy_config_activation
                .is_some()
            || current.revision.checked_add(1) != Some(marker.candidate_revision)
            || current
                .subscription
                .as_ref()
                .and_then(|s| s.pending_apply.as_ref())
                != Some(marker)
        {
            return Err(conflict());
        }
        let accepted = candidate.is_some();
        if let Some(next) = candidate {
            if next.id != id
                || next.revision != marker.candidate_revision
                || next
                    .subscription
                    .as_ref()
                    .is_none_or(|s| s.pending_apply.is_some())
            {
                return Err(conflict());
            }
            current = next;
        } else {
            let sub = current.subscription.as_mut().ok_or_else(conflict)?;
            sub.pending_apply = None;
            sub.last_checked_at_unix_ms = Some(now_unix_ms());
            sub.last_error = Some("订阅更新未生效，已恢复原内容".into());
            sub.last_error_detail = None;
            sub.last_main_download = None;
            sub.last_error_reason =
                Some(crate::models::proxy_config::SubscriptionFailureReason::RefreshRollback);
            current.revision = marker.candidate_revision;
        }
        upsert_proxy_config_tx(&tx, &self.dir, &current)?;
        if accepted {
            complete_refresh_tx(&tx, &self.dir, id, operation)?;
        } else {
            write_receipt_tx(&tx, &self.dir, operation, Status::Failed)?;
        }
        commit_profiles(tx, &self.dir, current)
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

    #[cfg(test)]
    fn fixture_fence<'a>(&self, prior: Option<&'a str>) -> AppResult<SelectionFence<'a>> {
        let data = self.load_all()?;
        Ok(SelectionFence {
            prior,
            generation: data.app_config.selection_generation,
            prior_revision: data
                .proxy_configs
                .iter()
                .find(|row| Some(row.id.as_str()) == prior)
                .map(|row| row.revision),
        })
    }

    #[cfg(test)]
    pub(crate) fn commit_selection(
        &self,
        prior: Option<&str>,
        target: &str,
        revision: u64,
        remove: Option<&str>,
        expected_pending: Option<&crate::models::app_config::PendingProxyConfigActivation>,
    ) -> AppResult<ProfileCommit<()>> {
        self.commit_selection_fenced(
            self.fixture_fence(prior)?,
            target,
            revision,
            remove,
            expected_pending,
            None,
        )
    }

    pub(crate) fn commit_selection_fenced(
        &self,
        fence: SelectionFence<'_>,
        target: &str,
        revision: u64,
        remove: Option<&str>,
        expected_pending: Option<&crate::models::app_config::PendingProxyConfigActivation>,
        operation: Option<&Receipt>,
    ) -> AppResult<ProfileCommit<()>> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let mut app = read_app_payload_tx(&tx, &self.dir)?;
        fence.check(&tx, &self.dir, &app)?;
        let prior = fence.prior;
        app.active_proxy_config_id = active_id_tx(&tx, &self.dir)?;
        if expected_pending.is_none() {
            writable_app_tx(&tx, &self.dir)
                .map_err(crate::services::proxy_config::admission_error(operation))?;
        }
        if app.active_proxy_config_id.as_deref() != prior
            || app.pending_proxy_config_activation.as_ref() != expected_pending
            || expected_pending
                .is_some_and(|m| m.target_id != target || m.target_revision != revision)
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
        write_receipt_tx(&tx, &self.dir, operation, Status::Committed)?;
        commit_profiles(tx, &self.dir, ())
    }

    /// The runtime owner has verified a stopped runtime under its lifecycle
    /// fence. Abandon exactly one reservation, not a historical apply result.
    pub(crate) fn abandon_stopped(
        &self,
        input: &crate::models::proxy_config::AbandonStoppedInput,
    ) -> AppResult<()> {
        use crate::models::proxy_config::StoppedIntent;
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let mut app = read_app_payload_tx(&tx, &self.dir)?;
        let conflict = || AppError::conflict("proxy_config", &input.id, "未决操作已变化");
        let mut row =
            load_proxy_config_by_id_tx(&tx, &self.dir, &input.id)?.ok_or_else(conflict)?;
        if app.selection_generation != input.expected_selection_generation
            || row.revision != input.expected_revision
            || active_id_tx(&tx, &self.dir)? != app.active_proxy_config_id
        {
            return Err(conflict());
        }
        match input.kind {
            StoppedIntent::Switch => {
                let marker = app
                    .pending_proxy_config_activation
                    .take()
                    .ok_or_else(conflict)?;
                if marker.target_id != row.id
                    || marker.target_revision != row.revision
                    || marker.started_at_unix_ms != input.started_at_unix_ms
                {
                    return Err(conflict());
                }
            }
            StoppedIntent::Refresh => {
                if app.pending_proxy_config_activation.is_some()
                    || app.active_proxy_config_id.as_ref() != Some(&row.id)
                {
                    return Err(conflict());
                }
                let marker = row
                    .subscription
                    .as_mut()
                    .and_then(|s| s.pending_apply.take())
                    .ok_or_else(conflict)?;
                // Only this reservation layout proves the stored row is the old material.
                if row.revision.checked_add(1) != Some(marker.candidate_revision)
                    || marker.started_at_unix_ms != input.started_at_unix_ms
                {
                    return Err(conflict());
                }
                row.revision = marker.candidate_revision;
                upsert_proxy_config_tx(&tx, &self.dir, &row)?;
                // A stopped user's abandoned intent is not permission to
                // immediately refetch. Only a subsequent explicit successful
                // sync (or detaching the subscription) clears this pause.
                tx.execute("INSERT OR REPLACE INTO scheduler_state(proxy_config_id,failed_attempts,next_attempt_at_unix_ms,updated_at_unix_ms) VALUES(?1,0,?2,?3)",
                    params![row.id, i64::MAX, now_unix_ms() as i64])
                    .map_err(|e| database_error(&self.dir,e))?;
            }
        }
        app.selection_generation = app
            .selection_generation
            .checked_add(1)
            .ok_or_else(conflict)?;
        write_app_config_tx(&tx, &self.dir, &app)?;
        commit_and_restrict(tx, &self.dir)
    }

    pub(crate) fn compare_exchange_pending_activation(
        &self,
        previous: Option<&crate::models::app_config::PendingProxyConfigActivation>,
        next: Option<crate::models::app_config::PendingProxyConfigActivation>,
    ) -> AppResult<()> {
        self.change_pending_activation(previous, next, None, None)
    }

    pub(crate) fn reject_selection(
        &self,
        marker: &crate::models::app_config::PendingProxyConfigActivation,
        operation: Option<&Receipt>,
    ) -> AppResult<()> {
        self.change_pending_activation(Some(marker), None, None, operation)
    }

    #[cfg(test)]
    pub(crate) fn begin_selection(
        &self,
        prior: Option<&str>,
        next: crate::models::app_config::PendingProxyConfigActivation,
    ) -> AppResult<()> {
        self.begin_selection_fenced(self.fixture_fence(prior)?, next)
    }

    pub(crate) fn begin_selection_fenced(
        &self,
        fence: SelectionFence<'_>,
        next: crate::models::app_config::PendingProxyConfigActivation,
    ) -> AppResult<()> {
        self.change_pending_activation(None, Some(next), Some(fence), None)
    }

    fn change_pending_activation(
        &self,
        previous: Option<&crate::models::app_config::PendingProxyConfigActivation>,
        next: Option<crate::models::app_config::PendingProxyConfigActivation>,
        expected_selection: Option<SelectionFence<'_>>,
        rejected: Option<&Receipt>,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let mut app = read_app_payload_tx(&tx, &self.dir)?;
        app.active_proxy_config_id = active_id_tx(&tx, &self.dir)?;
        if previous.is_none() {
            writable_app_tx(&tx, &self.dir)?;
        }
        if app.pending_proxy_config_activation.as_ref() != previous {
            return Err(AppError {
                code: "config_apply_uncertain",
                message: "已有未确认的运行配置切换".into(),
                details: None,
            });
        }
        if let (Some(expected), Some(marker)) = (expected_selection, next.as_ref()) {
            expected.check(&tx, &self.dir, &app)?;
            if app.active_proxy_config_id.as_deref() != expected.prior
                || load_proxy_config_by_id_tx(&tx, &self.dir, &marker.target_id)?
                    .is_none_or(|row| row.revision != marker.target_revision)
            {
                return Err(AppError::conflict(
                    "proxy_config",
                    &marker.target_id,
                    "配置状态已变化，请核对",
                ));
            }
        }
        app.pending_proxy_config_activation = next;
        write_app_config_tx(&tx, &self.dir, &app)?;
        write_receipt_tx(&tx, &self.dir, rejected, Status::Failed)?;
        commit_and_restrict(tx, &self.dir)
    }

    pub(crate) fn delete_inactive(
        &self,
        expected: &ProxyConfig,
        generation: u64,
    ) -> AppResult<ProfileCommit<()>> {
        let id = expected.id.as_str();
        let conflict = || AppError::conflict("proxy_config", id, "删除范围已变化");
        let revision = i64::try_from(expected.revision).map_err(|_| conflict())?;
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let app = writable_app_tx(&tx, &self.dir)?;
        let row = load_proxy_config_by_id_tx(&tx, &self.dir, id)?
            .ok_or_else(|| AppError::not_found("proxy_config", id))?;
        crate::services::proxy_config::require_refresh_admitted(&row)?;
        if row.managed_source != expected.managed_source
            || row.created_at_unix_ms != expected.created_at_unix_ms
            || row.revision != expected.revision
            || app.selection_generation != generation
            || active_id_tx(&tx, &self.dir)?.as_deref() == Some(id)
        {
            return Err(conflict());
        }
        if tx
            .execute(
                "DELETE FROM proxy_configs WHERE id=?1 AND revision=?2",
                params![id, revision],
            )
            .map_err(|e| database_error(&self.dir, e))?
            != 1
        {
            return Err(conflict());
        }
        commit_profiles(tx, &self.dir, ())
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
        writable_app_tx(&tx, &self.dir)?;
        if let Some(current) = load_proxy_config_by_id_tx(&tx, &self.dir, id)? {
            crate::services::proxy_config::require_refresh_admitted(&current)?;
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
        generation: u64,
        operation: Option<&Receipt>,
    ) -> AppResult<ProfileCommit<()>> {
        let mut conn = self.lock_conn()?;
        let tx = immediate_transaction(&mut conn, &self.dir)?;
        let mut app = read_app_payload_tx(&tx, &self.dir)?;
        if app.selection_generation != generation
            || active_id_tx(&tx, &self.dir)?.as_deref() != Some(intent.target_id.as_str())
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
        write_receipt_tx(&tx, &self.dir, operation, Status::Committed)?;
        commit_profiles(tx, &self.dir, ())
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
                "SELECT EXISTS(SELECT 1 FROM proxy_configs WHERE id = ?1 AND has_subscription = 1)",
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
                 updated_at_unix_ms = excluded.updated_at_unix_ms
             WHERE scheduler_state.next_attempt_at_unix_ms != 9223372036854775807",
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

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_RESTRICTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn restrict_database_permissions(path: &Path) -> AppResult<()> {
    #[cfg(test)]
    if FAIL_NEXT_RESTRICTION.with(|next| next.replace(false)) {
        return Err(AppError::internal(
            "injected post-commit restriction failure",
        ));
    }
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
    let mut config = config.clone();
    if active_id_tx(tx, dir)? != config.active_proxy_config_id {
        config.selection_generation = config
            .selection_generation
            .checked_add(1)
            .ok_or_else(|| AppError::internal("selection generation exhausted"))?;
    }
    let payload_json = serde_json::to_string(&config)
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
             payload_json = CASE WHEN json_type(app_config.payload_json, '$.profileOperations') IS NULL
                THEN excluded.payload_json ELSE json_set(excluded.payload_json, '$.profileOperations',
                    json_extract(app_config.payload_json, '$.profileOperations')) END,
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

fn check_subscription_source(
    tx: &Transaction<'_>,
    dir: &Path,
    id: &str,
    url: &str,
    inserting: bool,
) -> AppResult<()> {
    let duplicate: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM proxy_configs WHERE (id = ?1 AND ?3) OR
        (id <> ?1 AND has_subscription = 1 AND json_extract(payload_json, '$.subscription.url') = ?2))",
        params![id, url, inserting], |row| row.get(0),
    ).map_err(|e| database_error(dir, e))?;
    if duplicate {
        return Err(AppError {
            code: "conflict",
            message: "订阅已存在，请核对已保存配置".into(),
            details: Some(serde_json::json!({"reason":"subscription_duplicate"})),
        });
    }
    Ok(())
}

fn check_profile_guard(
    tx: &Transaction<'_>,
    dir: &Path,
    current: &ProxyConfig,
    guard: &ProfileOperationGuard,
) -> AppResult<()> {
    let app = writable_app_tx(tx, dir)?;
    crate::services::proxy_config::require_refresh_admitted(current)?;
    let active = active_id_tx(tx, dir)?;
    if current.revision != guard.expected_revision
        || active != guard.expected_active_id
        || guard
            .expected_url
            .as_ref()
            .is_some_and(|url| current.subscription.as_ref().map(|s| &s.url) != Some(url))
        || guard
            .expected_selection_generation
            .is_some_and(|expected| expected != app.selection_generation)
        || (guard.recover_empty
            && (current.is_managed()
                || current.content.is_some()
                || active.as_ref() == Some(&current.id)
                || !current
                    .subscription
                    .as_ref()
                    .and_then(|s| s.last_error.as_deref())
                    .is_some_and(|m| !m.trim().is_empty())))
    {
        return Err(AppError::conflict(
            "proxy_config",
            &current.id,
            "配置状态已变化，请核对",
        ));
    }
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

fn writable_app_tx(tx: &Transaction<'_>, dir: &Path) -> AppResult<AppConfig> {
    let cfg = read_app_payload_tx(tx, dir)?;
    if let Some(id) = active_id_tx(tx, dir)? {
        if let Some(active) = load_proxy_config_by_id_tx(tx, dir, &id)? {
            crate::services::proxy_config::require_refresh_admitted(&active)?;
        }
    }
    if cfg.pending_proxy_config_activation.is_some() {
        return Err(AppError {
            code: "config_apply_uncertain",
            message: "上一项配置切换尚未确认".into(),
            details: None,
        });
    }
    Ok(cfg)
}

fn set_active_id_tx(tx: &Transaction<'_>, dir: &Path, active_id: Option<&str>) -> AppResult<()> {
    let mut cfg = writable_app_tx(tx, dir)?;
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
    fn ledger_full_unknown_survives_reopen_and_rejects_new_and_duplicate_ids() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        db.load_all().unwrap();
        for n in 0..256 {
            let op = db
                .begin_operation(Some(format!("{n:032x}")), Kind::Refresh)
                .unwrap()
                .unwrap();
            db.record_operation(&op, Status::Unknown).unwrap();
        }
        let before = receipts(&db.lock_conn().unwrap(), dir.path()).unwrap();
        assert_eq!(before.len(), 256);
        assert!(before.iter().all(|r| r.status == Status::Unknown));
        drop(db);
        let db = AppDatabase::open_in(dir.path()).unwrap();
        for n in [0, 256] {
            let err = db
                .begin_operation(Some(format!("{n:032x}")), Kind::Switch)
                .unwrap_err();
            assert_eq!(err.code, "conflict");
        }
        assert!(receipts(&db.lock_conn().unwrap(), dir.path()).unwrap() == before);
    }

    #[test]
    fn ledger_last_slot_serializes_writers_and_only_terminals_expire() {
        use std::sync::{Arc, Barrier};
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        db.load_all().unwrap();
        let id = |n: usize| format!("{n:032x}");
        let begin = |n| {
            db.begin_operation(Some(id(n)), Kind::Refresh)
                .unwrap()
                .unwrap()
        };
        let first = begin(0);
        db.record_operation(&first, Status::Committed).unwrap();
        let second = begin(1);
        for n in 2..255 {
            db.record_operation(&begin(n), Status::Unknown).unwrap();
        }
        let snapshot = || receipts(&db.lock_conn().unwrap(), dir.path()).unwrap();
        let protected = snapshot();
        assert_eq!(protected.len(), 255);
        let barrier = Arc::new(Barrier::new(2));
        let writers = [255, 256].map(|n| {
            let other = AppDatabase::open_in(dir.path()).unwrap();
            let barrier = barrier.clone();
            let key = id(n);
            std::thread::spawn(move || {
                barrier.wait();
                other.begin_operation(Some(key), Kind::Switch)
            })
        });
        let results = writers.map(|w| w.join().unwrap());
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(
            results.into_iter().find_map(Result::err).unwrap().code,
            "conflict"
        );
        let full = snapshot();
        assert_eq!(full.len(), 256);
        assert!(full.starts_with(&protected));
        assert!(db.begin_operation(Some(id(257)), Kind::Refresh).is_err());
        assert!(snapshot() == full);
        db.record_operation(&first, Status::Published).unwrap();
        db.record_operation(&second, Status::Failed).unwrap();
        for n in [0, 1] {
            assert!(db.begin_operation(Some(id(n)), Kind::Switch).is_err());
        }
        begin(257);
        begin(258);
        let after = snapshot();
        assert_eq!(after.len(), 256);
        assert!(after.starts_with(&full[2..]));
        assert!(db.begin_operation(Some(id(259)), Kind::Refresh).is_err());
    }

    #[test]
    fn final_owner_rejection_is_atomic_and_unknown_never_replays() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        db.load_all().unwrap();
        db.upsert_proxy_config(&mut sample_config("a", "A"), None, false)
            .unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let op = db.begin_operation(Some(id.into()), Kind::Switch).unwrap();
        let mut marker = crate::models::app_config::PendingProxyConfigActivation {
            target_id: "a".into(),
            target_revision: 1,
            started_at_unix_ms: 1,
        };
        db.begin_selection(None, marker.clone()).unwrap();
        marker.started_at_unix_ms = 2;
        assert!(db.reject_selection(&marker, op.as_ref()).is_err());
        assert_eq!(
            db.operation_status(id).unwrap().unwrap().status,
            Status::Pending
        );
        marker.started_at_unix_ms = 1;
        db.reject_selection(&marker, op.as_ref()).unwrap();
        let lost = "abcdef0123456789abcdef0123456789";
        let op = db
            .begin_operation(Some(lost.into()), Kind::Refresh)
            .unwrap()
            .unwrap();
        db.record_operation(&op, Status::Unknown).unwrap();
        let other = AppDatabase::open_in(dir.path()).unwrap();
        assert!(other
            .load_all()
            .unwrap()
            .app_config
            .pending_proxy_config_activation
            .is_none());
        assert_eq!(
            other.operation_status(id).unwrap().unwrap().status,
            Status::Failed
        );
        assert_eq!(
            other.operation_status(lost).unwrap().unwrap().status,
            Status::Unknown
        );
        assert!(other
            .begin_operation(Some(lost.into()), Kind::Refresh)
            .is_err());
        assert!(other.record_operation(&op, Status::Published).is_err());
    }

    #[test]
    fn final_owner_committed_receipt_survives_restriction_failure_without_publication() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        db.load_all().unwrap();
        db.upsert_proxy_config(&mut sample_config("next", "private-marker"), None, false)
            .unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        assert!(db.operation_status(id).unwrap().is_none());
        assert!(db.operation_status("private-marker").is_err());
        let op = db
            .begin_operation(Some(id.into()), Kind::Switch)
            .unwrap()
            .unwrap();
        assert_eq!(
            db.operation_status(id).unwrap().unwrap().status,
            Status::Pending
        );
        let fence = db.fixture_fence(None).unwrap();
        FAIL_NEXT_RESTRICTION.with(|next| next.set(true));
        let err = db
            .commit_selection_fenced(fence, "next", 1, None, None, Some(&op))
            .unwrap_err();
        assert!(err.message.contains("injected"));
        db.record_operation(&op, Status::Unknown).unwrap();
        drop(db);
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let app = db.load_all().unwrap().app_config;
        assert_eq!(app.active_proxy_config_id.as_deref(), Some("next"));
        db.save_app_config(&app).unwrap();
        let wire = serde_json::to_value(db.operation_status(id).unwrap()).unwrap();
        assert_eq!(
            wire,
            json!({"operationId":id, "kind":"switch", "status":"committed"})
        );
        assert!(db.begin_operation(Some(id.into()), Kind::Refresh).is_err());
        assert!(serde_json::to_value(app)
            .unwrap()
            .get("profileOperations")
            .is_none());
    }

    #[test]
    fn final_owner_refresh_rollback_restarts_interval_and_retains_backoff() {
        use crate::models::proxy_config::SubscriptionApplyPending;
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = sample_config("a", "A");
        row.subscription = Some(
            serde_json::from_value(json!({"url":"https://example.invalid", "enabled":true,
            "updateIntervalSecs":60,"lastCheckedAtUnixMs":1}))
            .unwrap(),
        );
        db.upsert_proxy_config(&mut row, None, true).unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let op = db.begin_operation(Some(id.into()), Kind::Refresh).unwrap();
        let marker = SubscriptionApplyPending {
            candidate_revision: 3,
            started_at_unix_ms: 5,
        };
        db.update_proxy_config_tx("a", |row| {
            row.subscription.as_mut().unwrap().pending_apply = Some(marker.clone());
            Ok(true)
        })
        .unwrap();
        let before = now_unix_ms();
        let saved = db
            .finish_refresh_tracked("a", &marker, None, op.as_ref())
            .unwrap()
            .value;
        assert_eq!(saved.revision, 3);
        assert_eq!(saved.content, row.content);
        assert!(saved.subscription.unwrap().last_checked_at_unix_ms.unwrap() >= before);
        let state = crate::state::app_state::AppState::open_in_dir(dir.path()).unwrap();
        assert_eq!(
            state.db().operation_status(id).unwrap().unwrap().status,
            Status::Failed
        );
        let due = |now| crate::services::proxy_config::collect_due_config_ids(&state, now).unwrap();
        assert!(due(before + 59_999).is_empty());
        assert_eq!(due(now_unix_ms() + 60_000), vec!["a"]);
        let mut retry = SchedulerRetryState {
            proxy_config_id: "a".into(),
            failed_attempts: 0,
            next_attempt_at_unix_ms: i64::MAX as u64,
            updated_at_unix_ms: before,
        };
        db.save_scheduler_state(&retry).unwrap();
        retry.next_attempt_at_unix_ms = 1;
        db.save_scheduler_state(&retry).unwrap();
        assert!(due(u64::MAX).is_empty());
    }

    #[test]
    fn subscription_insert_serializes_independent_writers_without_reusing_rows() {
        use std::sync::{Arc, Barrier};
        let dir = tempfile::tempdir().unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let writers = ["a", "b"].map(|id| {
            let db = AppDatabase::open_in(dir.path()).unwrap();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut row = sample_config(id, id);
                row.content = None;
                row.subscription = Some(
                    serde_json::from_value(json!({
                        "url":"https://example.invalid/sub?q=private-marker"
                    }))
                    .unwrap(),
                );
                barrier.wait();
                db.insert_subscription(&row)
            })
        });
        let results = writers.map(|w| w.join().unwrap());
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        let error = results.into_iter().find_map(Result::err).unwrap();
        assert_eq!(error.code, "conflict");
        assert_eq!(
            error.details,
            Some(json!({"reason":"subscription_duplicate"}))
        );
        assert!(!serde_json::to_string(&error)
            .unwrap()
            .contains("private-marker"));
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut rows = db.load_all().unwrap().proxy_configs;
        assert_eq!(rows.len(), 1);
        let mut next = rows.pop().unwrap();
        assert_eq!(next.revision, 1);
        next.id = "c".into();
        next.subscription.as_mut().unwrap().url.push_str("&other=1");
        db.insert_subscription(&next).unwrap();
        assert_eq!(db.load_all().unwrap().proxy_configs.len(), 2);
        next.subscription.as_mut().unwrap().url =
            "https://example.invalid/sub?q=private-marker".into();
        let conflict = db
            .upsert_proxy_config(&mut next, Some(1), false)
            .unwrap_err();
        assert_eq!(
            conflict.details,
            Some(json!({"reason":"subscription_duplicate"}))
        );
        assert!(!conflict.message.contains("private-marker"));
        let unchanged = db
            .load_all()
            .unwrap()
            .proxy_configs
            .into_iter()
            .find(|r| r.id == "c")
            .unwrap();
        assert_eq!(unchanged.revision, 1);
        assert!(unchanged.subscription.unwrap().url.ends_with("&other=1"));
    }

    #[test]
    fn guarded_source_and_generation_reject_substitution_and_selection_aba() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = sample_config("a", "A");
        let url = "https://example.invalid/sub?q=1";
        row.subscription = Some(serde_json::from_value(json!({"url":url})).unwrap());
        db.insert_subscription(&row).unwrap();
        let (_, generation) = db.admitted_profile("a", None).unwrap();
        let mut guard = ProfileOperationGuard {
            expected_revision: row.revision,
            expected_active_id: None,
            expected_selection_generation: Some(generation),
            expected_url: Some(format!("{url}2")),
            recover_empty: false,
        };
        assert_eq!(
            db.admitted_profile("a", Some(&guard)).unwrap_err().code,
            "conflict"
        );
        guard.expected_url = Some(url.into());
        db.admitted_profile("a", Some(&guard)).unwrap();
        let peer = AppDatabase::open_in(dir.path()).unwrap();
        peer.set_active_proxy_config(Some("a")).unwrap();
        peer.set_active_proxy_config(None).unwrap();
        assert_eq!(
            db.guarded_profile("a", &guard).unwrap_err().code,
            "conflict"
        );
        assert_eq!(
            db.update_guarded_profile_tx("a", None, Some(generation), |_| panic!("stale write"))
                .unwrap_err()
                .code,
            "conflict"
        );
        assert_eq!(db.load_all().unwrap().proxy_configs, vec![row]);
    }

    #[test]
    fn refresh_receipt_cas_survives_final_write_failure_and_reopen() {
        use crate::models::proxy_config::SubscriptionApplyPending;
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = sample_config("a", "A");
        row.subscription =
            Some(serde_json::from_value(json!({"url":"https://example.invalid"})).unwrap());
        db.upsert_proxy_config(&mut row, None, true).unwrap();
        let marker = SubscriptionApplyPending {
            candidate_revision: 3,
            started_at_unix_ms: 5,
        };
        db.update_proxy_config_tx("a", |current| {
            current.subscription.as_mut().unwrap().pending_apply = Some(marker.clone());
            Ok(true)
        })
        .unwrap();
        let mut candidate = row.clone();
        candidate.revision = 3;
        candidate.content = Some(json!({"changed":true}));
        let mut stale = marker.clone();
        stale.started_at_unix_ms += 1;
        assert!(db
            .finish_refresh("a", &stale, Some(candidate.clone()))
            .is_err());
        db.lock_conn().unwrap().execute_batch("CREATE TEMP TRIGGER refuse_update BEFORE UPDATE ON proxy_configs BEGIN SELECT RAISE(ABORT,'write rejected'); END;").unwrap();
        assert!(db
            .finish_refresh("a", &marker, Some(candidate.clone()))
            .is_err());
        drop(db);
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let saved = db.load_all().unwrap().proxy_configs.pop().unwrap();
        assert_eq!(saved.content, row.content);
        assert_eq!(
            saved.subscription.unwrap().pending_apply.as_ref(),
            Some(&marker)
        );
        assert!(db.set_active_proxy_config(None).is_err());
        assert!(db.delete_proxy_config("a", Some(None)).is_err());
        assert_eq!(
            db.finish_refresh("a", &marker, Some(candidate.clone()))
                .unwrap()
                .value,
            candidate
        );
        assert!(db.finish_refresh("a", &marker, None).is_err());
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
        assert_eq!(
            db.begin_selection(None, intent.clone()).unwrap_err().code,
            "conflict"
        );
        let mut outdated = intent.clone();
        outdated.target_revision += 1;
        assert_eq!(
            db.begin_selection(Some("a"), outdated).unwrap_err().code,
            "conflict"
        );
        db.begin_selection(Some("a"), intent.clone()).unwrap();
        drop(db);
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let current = db.load_all().unwrap().app_config;
        assert_eq!(current.active_proxy_config_id.as_deref(), Some("a"));
        assert_eq!(
            current.pending_proxy_config_activation.as_ref(),
            Some(&intent)
        );
        assert!(db.save_app_config(&stale).is_err());
        assert_eq!(
            db.update_proxy_config_tx("b", |_| Ok(true))
                .unwrap_err()
                .code,
            "config_apply_uncertain"
        );
        let guard = ProfileOperationGuard {
            expected_selection_generation: None,
            expected_url: None,
            expected_revision: 1,
            expected_active_id: Some("a".into()),
            recover_empty: false,
        };
        assert_eq!(
            db.guarded_profile("b", &guard).unwrap_err().code,
            "config_apply_uncertain"
        );
        assert_eq!(
            db.update_guarded_profile_tx("b", Some(&guard), None, |_| panic!("unexpected write"))
                .unwrap_err()
                .code,
            "config_apply_uncertain"
        );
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
            last_main_download: None,
            last_parsed_source: None,
            pending_apply: None,
            routing_state: None,
            node_warning: None,
            last_error_reason: None,
            last_error_detail: None,
            website_url: None,
            probe_after_update: None,
            send_device_id: None,
            fetch_site_icon: None,
            site_icon_data_url: None,
            decrypt_secret: None,
            has_decrypt_secret: false,
            url: "https://example.invalid/sub".into(),
            enabled: true,
            update_interval_secs: 3600,
            format: SubscriptionFormat::Auto,
            user_agent: None,
            etag: None,
            last_modified: None,
            content_sha256: None,
            clash_rules_verified: false,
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
