use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use super::{data_dir, text_encoding};
use crate::errors::{AppError, AppResult};
use crate::models::logs::{LogEntry, LogPage, LogQuery};

const LOGS_FILE: &str = "logs.jsonl";
const MIN_PERSISTED_LOG_ENTRIES: usize = 5_000;
const LOG_ROTATE_EVERY: u64 = 100;
static LOG_FILE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

pub(crate) fn storage(limit: usize) -> super::local_data::LocalStoreStorage {
    let _guard = LOG_FILE_LOCK.lock().expect("log file mutex poisoned");
    super::local_data::inspect(
        "logs",
        data_dir().map(|root| {
            let paths = vec![root.join(LOGS_FILE)];
            (root, paths)
        }),
        None,
        Some(persisted_limit(limit)),
        None,
        "append-rotation",
    )
}

pub(crate) fn load_recent(limit: usize) -> AppResult<Vec<LogEntry>> {
    let _guard = LOG_FILE_LOCK.lock().expect("log file mutex poisoned");
    load_recent_from_path(&logs_path()?, limit)
}

pub(crate) fn append(entry: &LogEntry, limit: usize) -> AppResult<()> {
    let _guard = LOG_FILE_LOCK.lock().expect("log file mutex poisoned");
    let path = logs_path()?;
    append_to_path(&path, entry)?;
    if entry.id.is_multiple_of(LOG_ROTATE_EVERY) {
        rotate_path(&path, persisted_limit(limit))?;
    }
    // The lifecycle owner must know a decision survived the write (and
    // possible rotation) before signalling a child. Ordinary logs stay cheap.
    if matches!(
        entry.diagnostic_event,
        Some(crate::models::logs::HostDiagnosticEvent::Process(
            crate::models::logs::ProcessEvent::LifecycleDecision
        ))
    ) {
        OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|f| f.sync_data())
            .map_err(|_| AppError::internal("failed to sync process decision"))?;
    }
    Ok(())
}

/// Read only fixed IDs from authoritative private JSONL; bound the retained
/// result and each decoded line. Oversized/malformed selected rows fail closed
/// through a missing identity rather than copying their arbitrary body.
pub(crate) fn read_selection(ids: &std::collections::BTreeSet<u64>) -> AppResult<Vec<LogEntry>> {
    use std::io::BufRead as _;
    let _guard = LOG_FILE_LOCK.lock().expect("log file mutex poisoned");
    let path = logs_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = fs::File::open(path).map_err(|_| AppError::internal("日志读取失败，原列表保留"))?;
    let mut reader = BufReader::new(file);
    let mut rows = BTreeMap::new();
    loop {
        let mut line = Vec::new();
        let mut oversized = false;
        loop {
            let buffer = reader
                .fill_buf()
                .map_err(|_| AppError::internal("日志读取失败，原列表保留"))?;
            if buffer.is_empty() {
                break;
            }
            let count = buffer
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(buffer.len(), |index| index + 1);
            let ended = buffer[count - 1] == b'\n';
            if !oversized {
                if line.len().saturating_add(count) > 2 * 1024 * 1024 {
                    oversized = true;
                    line.clear();
                } else {
                    line.extend_from_slice(&buffer[..count]);
                }
            }
            reader.consume(count);
            if ended {
                break;
            }
        }
        if !oversized && line.is_empty() {
            break;
        }
        if oversized {
            continue;
        }
        if let Ok(mut entry) = serde_json::from_slice::<LogEntry>(&line) {
            if ids.contains(&entry.id) {
                repair_log_entry(&mut entry);
                rows.insert(entry.id, entry);
            }
        }
    }
    Ok(rows.into_values().collect())
}

pub(crate) fn rotate(limit: usize) -> AppResult<()> {
    let _guard = LOG_FILE_LOCK.lock().expect("log file mutex poisoned");
    rotate_path(&logs_path()?, persisted_limit(limit))
}

pub(crate) fn clear() -> AppResult<()> {
    let _guard = LOG_FILE_LOCK.lock().expect("log file mutex poisoned");
    let path = logs_path()?;
    if !path.exists() {
        return Ok(());
    }

    fs::write(&path, "").map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to clear logs: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })
}

pub(crate) fn query_page(query: &LogQuery) -> AppResult<LogPage> {
    let _guard = LOG_FILE_LOCK.lock().expect("log file mutex poisoned");
    query_page_from_path(&logs_path()?, query)
}

pub fn load_recent_from_path(path: &Path, limit: usize) -> AppResult<Vec<LogEntry>> {
    if limit == 0 || !path.exists() {
        return Ok(Vec::new());
    }

    let file = fs::File::open(path).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to read logs: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    let reader = BufReader::new(file);
    let mut entries = BTreeMap::new();

    for line in reader.lines() {
        let line = line.map_err(|error| AppError {
            code: "io_error",
            message: format!("failed to read logs: {error}"),
            details: Some(serde_json::json!({ "path": path.display().to_string() })),
        })?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<LogEntry>(line) {
            Ok(mut entry) => {
                repair_log_entry(&mut entry);
                entries.insert(entry.id, entry);
            }
            Err(error) => {
                return Err(AppError {
                    code: "invalid_argument",
                    message: format!("failed to parse logs: {error}"),
                    details: Some(serde_json::json!({ "path": path.display().to_string() })),
                });
            }
        }
    }

    while entries.len() > limit {
        entries.pop_first();
    }

    Ok(entries.into_values().collect())
}

pub fn query_page_from_path(path: &Path, query: &LogQuery) -> AppResult<LogPage> {
    let limit = query.limit.unwrap_or(200);
    if limit == 0 || !path.exists() {
        return Ok(LogPage {
            items: Vec::new(),
            has_more: false,
            oldest_available_id: None,
        });
    }

    let file = fs::File::open(path).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to read logs: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })?;
    let reader = BufReader::new(file);
    let before_id = query.before_id.unwrap_or(u64::MAX);
    let mut oldest_available_id = None;
    let mut entries = BTreeMap::new();

    for line in reader.lines() {
        let line = line.map_err(|error| AppError {
            code: "io_error",
            message: format!("failed to read logs: {error}"),
            details: Some(serde_json::json!({ "path": path.display().to_string() })),
        })?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        // A partial final write after a crash or a record from an older app
        // version must not make the complete log page unreadable. Startup
        // already treats persisted history as best-effort; queries should be
        // equally tolerant and return every valid record around a bad line.
        let Ok(mut entry) = serde_json::from_str::<LogEntry>(line) else {
            continue;
        };
        repair_log_entry(&mut entry);

        if query
            .source
            .as_ref()
            .is_some_and(|source| &entry.source != source)
        {
            continue;
        }
        if query
            .level
            .as_ref()
            .is_some_and(|level| &entry.level != level)
        {
            continue;
        }
        if query
            .min_level
            .as_ref()
            .is_some_and(|min_level| !level_meets(&entry.level, min_level))
        {
            continue;
        }

        oldest_available_id =
            Some(oldest_available_id.map_or(entry.id, |oldest: u64| oldest.min(entry.id)));

        if entry.id >= before_id {
            continue;
        }

        entries.insert(entry.id, entry);
        while entries.len() > limit {
            entries.pop_first();
        }
    }

    let items = entries.into_values().collect::<Vec<_>>();
    let has_more = match (oldest_available_id, items.first()) {
        (Some(oldest), Some(first)) => first.id > oldest,
        _ => false,
    };

    Ok(LogPage {
        items,
        has_more,
        oldest_available_id,
    })
}

fn repair_log_entry(entry: &mut LogEntry) {
    text_encoding::repair_string(&mut entry.message);
    if let Some(fields) = entry.fields.as_mut() {
        text_encoding::repair_json_strings(fields);
    }
}

fn level_meets(level: &crate::models::logs::LogLevel, min: &crate::models::logs::LogLevel) -> bool {
    use crate::models::logs::LogLevel;

    fn rank(level: &LogLevel) -> u8 {
        match level {
            LogLevel::Trace => 0,
            LogLevel::Debug => 1,
            LogLevel::Info => 2,
            LogLevel::Warn => 3,
            LogLevel::Error => 4,
        }
    }

    rank(level) >= rank(min)
}

pub fn append_to_path(path: &Path, entry: &LogEntry) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| AppError {
            code: "io_error",
            message: format!("failed to create logs directory: {error}"),
            details: Some(serde_json::json!({ "path": parent.display().to_string() })),
        })?;
    }

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| AppError {
            code: "io_error",
            message: format!("failed to open logs: {error}"),
            details: Some(serde_json::json!({ "path": path.display().to_string() })),
        })?;

    let content = serde_json::to_string(entry).map_err(|error| AppError {
        code: "internal",
        message: format!("failed to serialize log entry: {error}"),
        details: None,
    })?;

    writeln!(file, "{content}").map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to write logs: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })
}

pub fn rotate_path(path: &Path, limit: usize) -> AppResult<()> {
    if !path.exists() {
        return Ok(());
    }

    if limit == 0 {
        return fs::write(path, "").map_err(|error| AppError {
            code: "io_error",
            message: format!("failed to rotate logs: {error}"),
            details: Some(serde_json::json!({ "path": path.display().to_string() })),
        });
    }

    let page = query_page_from_path(
        path,
        &LogQuery {
            limit: Some(limit),
            ..LogQuery::default()
        },
    )?;
    if !page.has_more {
        return Ok(());
    }

    let mut content = String::new();
    for entry in page.items {
        let line = serde_json::to_string(&entry).map_err(|error| AppError {
            code: "internal",
            message: format!("failed to serialize log entry: {error}"),
            details: None,
        })?;
        content.push_str(&line);
        content.push('\n');
    }

    fs::write(path, content).map_err(|error| AppError {
        code: "io_error",
        message: format!("failed to rotate logs: {error}"),
        details: Some(serde_json::json!({ "path": path.display().to_string() })),
    })
}

#[cfg(test)]
thread_local! {
    static TEST_LOG_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
/// Exercise actual writers without process-wide environment changes or sharing
/// a history file with concurrent tests. Never compiled into application builds.
#[cfg(test)]
pub(crate) fn with_test_path<T>(path: &Path, action: impl FnOnce() -> T) -> T {
    struct Restore(Option<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_LOG_PATH.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(TEST_LOG_PATH.with(|slot| slot.replace(Some(path.to_owned()))));
    action()
}
fn logs_path() -> AppResult<PathBuf> {
    #[cfg(test)]
    if let Some(path) = TEST_LOG_PATH.with(|slot| slot.borrow().clone()) {
        return Ok(path);
    }
    Ok(data_dir()?.join(LOGS_FILE))
}

fn persisted_limit(limit: usize) -> usize {
    limit.max(MIN_PERSISTED_LOG_ENTRIES)
}

#[cfg(test)]
mod tests {
    use crate::models::logs::{LogLevel, LogQuery, LogSource};

    use super::*;

    #[test]
    fn plugin_entries_persist_and_filter_separately() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.jsonl");
        for (id, source) in [
            (1, LogSource::App),
            (2, LogSource::Plugin),
            (3, LogSource::Core),
        ] {
            append_to_path(
                &path,
                &LogEntry {
                    diagnostic_event: None,
                    id,
                    source,
                    level: LogLevel::Info,
                    message: format!("entry-{id}"),
                    fields: (id == 2).then(|| serde_json::json!({"pluginId":"org.example.plugin","componentId":"worker"})),
                    occurred_at_unix_ms: id,
                },
            )
            .unwrap();
        }
        let page = query_page_from_path(
            &path,
            &LogQuery {
                source: Some(LogSource::Plugin),
                ..LogQuery::default()
            },
        )
        .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, 2);
        assert_eq!(
            page.items[0].fields.as_ref().unwrap()["pluginId"],
            "org.example.plugin"
        );
        assert_eq!(load_recent_from_path(&path, 3).unwrap().len(), 3);
    }

    #[test]
    fn log_store_appends_and_loads_recent_entries() {
        let dir = std::env::temp_dir().join(format!("znet-log-store-{}", std::process::id()));
        let path = dir.join("logs.jsonl");

        for id in 1..=3 {
            append_to_path(
                &path,
                &LogEntry {
                    diagnostic_event: None,
                    id,
                    source: LogSource::App,
                    level: LogLevel::Info,
                    message: format!("entry-{id}"),
                    fields: None,
                    occurred_at_unix_ms: id,
                },
            )
            .unwrap();
        }

        let entries = load_recent_from_path(&path, 2).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, 2);
        assert_eq!(entries[1].id, 3);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn log_store_rotates_file_to_recent_entries() {
        let dir =
            std::env::temp_dir().join(format!("znet-log-store-rotate-{}", std::process::id()));
        let path = dir.join("logs.jsonl");

        for id in 1..=5 {
            append_to_path(
                &path,
                &LogEntry {
                    diagnostic_event: None,
                    id,
                    source: LogSource::Core,
                    level: LogLevel::Error,
                    message: format!("entry-{id}"),
                    fields: None,
                    occurred_at_unix_ms: id,
                },
            )
            .unwrap();
        }

        rotate_path(&path, 3).unwrap();

        let content = fs::read_to_string(&path).unwrap();
        assert_eq!(content.lines().count(), 3);

        let entries = load_recent_from_path(&path, 10).unwrap();
        assert_eq!(
            entries.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec![3, 4, 5]
        );

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn log_store_does_not_rewrite_a_file_under_the_limit() {
        let dir =
            std::env::temp_dir().join(format!("znet-log-store-no-rotate-{}", std::process::id()));
        let path = dir.join("logs.jsonl");

        append_to_path(
            &path,
            &LogEntry {
                diagnostic_event: None,
                id: 1,
                source: LogSource::App,
                level: LogLevel::Info,
                message: "entry-1".to_string(),
                fields: None,
                occurred_at_unix_ms: 1,
            },
        )
        .unwrap();
        let original = fs::read(&path).unwrap();

        rotate_path(&path, 2).unwrap();

        assert_eq!(fs::read(&path).unwrap(), original);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn log_store_queries_filtered_page() {
        let dir = std::env::temp_dir().join(format!("znet-log-query-{}", std::process::id()));
        let path = dir.join("logs.jsonl");

        for id in 1..=6 {
            append_to_path(
                &path,
                &LogEntry {
                    diagnostic_event: None,
                    id,
                    source: if id % 2 == 0 {
                        LogSource::Core
                    } else {
                        LogSource::App
                    },
                    level: if id % 3 == 0 {
                        LogLevel::Error
                    } else {
                        LogLevel::Info
                    },
                    message: format!("entry-{id}"),
                    fields: None,
                    occurred_at_unix_ms: id,
                },
            )
            .unwrap();
        }

        let page = query_page_from_path(
            &path,
            &LogQuery {
                source: Some(LogSource::App),
                limit: Some(2),
                ..LogQuery::default()
            },
        )
        .unwrap();

        assert_eq!(
            page.items.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec![3, 5]
        );
        assert!(page.has_more);
        assert_eq!(page.oldest_available_id, Some(1));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn log_store_deduplicates_ids_and_keeps_the_latest_occurrence() {
        let dir = std::env::temp_dir().join(format!("znet-log-deduplicate-{}", std::process::id()));
        let path = dir.join("logs.jsonl");

        for (id, message) in [
            (10627, "before"),
            (10628, "stale duplicate"),
            (10629, "after"),
            (10628, "latest duplicate"),
        ] {
            append_to_path(
                &path,
                &LogEntry {
                    diagnostic_event: None,
                    id,
                    source: LogSource::App,
                    level: LogLevel::Info,
                    message: message.to_string(),
                    fields: None,
                    occurred_at_unix_ms: id,
                },
            )
            .unwrap();
        }

        let page = query_page_from_path(&path, &LogQuery::default()).unwrap();
        assert_eq!(
            page.items
                .iter()
                .map(|entry| (entry.id, entry.message.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (10627, "before"),
                (10628, "latest duplicate"),
                (10629, "after"),
            ]
        );

        let recent = load_recent_from_path(&path, 10).unwrap();
        assert_eq!(
            recent
                .iter()
                .map(|entry| (entry.id, entry.message.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (10627, "before"),
                (10628, "latest duplicate"),
                (10629, "after"),
            ]
        );

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn log_store_queries_minimum_severity() {
        let dir = std::env::temp_dir().join(format!("znet-log-min-level-{}", std::process::id()));
        let path = dir.join("logs.jsonl");
        let levels = [
            LogLevel::Trace,
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
        ];

        for (index, level) in levels.into_iter().enumerate() {
            append_to_path(
                &path,
                &LogEntry {
                    diagnostic_event: None,
                    id: index as u64 + 1,
                    source: LogSource::Core,
                    level,
                    message: format!("entry-{}", index + 1),
                    fields: None,
                    occurred_at_unix_ms: index as u64 + 1,
                },
            )
            .unwrap();
        }

        let page = query_page_from_path(
            &path,
            &LogQuery {
                min_level: Some(LogLevel::Info),
                ..LogQuery::default()
            },
        )
        .unwrap();

        assert_eq!(
            page.items.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec![3, 4, 5]
        );

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn log_store_repairs_historical_mojibake_when_reading() {
        let dir = std::env::temp_dir().join(format!("znet-log-mojibake-{}", std::process::id()));
        let path = dir.join("logs.jsonl");
        let expected = "🇸🇬 新加坡测速完成";
        let mojibake: String = expected
            .as_bytes()
            .iter()
            .copied()
            .map(char::from)
            .collect();

        append_to_path(
            &path,
            &LogEntry {
                diagnostic_event: None,
                id: 1,
                source: LogSource::Core,
                level: LogLevel::Info,
                message: mojibake.clone(),
                fields: Some(serde_json::json!({ "raw_line": mojibake })),
                occurred_at_unix_ms: 1,
            },
        )
        .unwrap();

        let entries = load_recent_from_path(&path, 10).unwrap();
        assert_eq!(entries[0].message, expected);
        assert_eq!(entries[0].fields.as_ref().unwrap()["raw_line"], expected);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn log_store_query_skips_corrupt_records() {
        let dir =
            std::env::temp_dir().join(format!("znet-log-corrupt-query-{}", std::process::id()));
        let path = dir.join("logs.jsonl");

        append_to_path(
            &path,
            &LogEntry {
                diagnostic_event: None,
                id: 1,
                source: LogSource::App,
                level: LogLevel::Info,
                message: "before".to_string(),
                fields: None,
                occurred_at_unix_ms: 1,
            },
        )
        .unwrap();
        use std::io::Write as _;
        writeln!(
            fs::OpenOptions::new().append(true).open(&path).unwrap(),
            "{{not valid json"
        )
        .unwrap();
        append_to_path(
            &path,
            &LogEntry {
                diagnostic_event: None,
                id: 2,
                source: LogSource::Core,
                level: LogLevel::Error,
                message: "after".to_string(),
                fields: None,
                occurred_at_unix_ms: 2,
            },
        )
        .unwrap();

        let page = query_page_from_path(&path, &LogQuery::default()).unwrap();
        assert_eq!(
            page.items.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec![1, 2]
        );

        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn closed_host_events_roundtrip_through_real_jsonl_and_rotation() {
        use crate::models::logs::{HostDiagnosticEvent as Event, ProcessEvent};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.jsonl");
        for id in 1..=3 {
            let entry = LogEntry {
                id,
                source: LogSource::App,
                level: LogLevel::Info,
                message: "private-original-canary".into(),
                fields: Some(serde_json::json!({"opaque":"private-field-canary"})),
                occurred_at_unix_ms: id,
                diagnostic_event: Some(Event::Process(ProcessEvent::Started)),
            };
            append_to_path(&path, &entry).unwrap();
        }
        rotate_path(&path, 2).unwrap();
        let reopened = load_recent_from_path(&path, 10).unwrap();
        assert_eq!(
            reopened.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert!(reopened
            .iter()
            .all(|entry| entry.diagnostic_event == Some(Event::Process(ProcessEvent::Started))));
        let page = query_page_from_path(&path, &LogQuery::default()).unwrap();
        assert_eq!(page.items.len(), 2);
        assert!(page
            .items
            .iter()
            .all(|entry| entry.diagnostic_event.is_some()));
    }
    #[test]
    fn unknown_malformed_and_legacy_classification_preserve_history_without_promotion() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.jsonl");
        for (index, classification) in [
            serde_json::Value::Null,
            serde_json::json!("secret-canary"),
            serde_json::json!({"kind":"future-secret-canary","event":"started"}),
            serde_json::json!({"kind":"process","event":"started","extra":"secret-canary"}),
            serde_json::json!({"kind":"plugin","event":{"action":"run","outcome":"secret-canary"}}),
        ]
        .into_iter()
        .enumerate()
        {
            let mut record = serde_json::json!({"id":index+1,"source":"app","level":"info","message":"historical secret-canary",
                "fields":{"__znetHostDiagnosticV1":{"schema":"host-action-outcome.v1","action":"run","outcome":"ok"}},"occurredAtUnixMs":1});
            if index != 0 {
                record["diagnosticEvent"] = classification;
            }
            use std::io::Write as _;
            writeln!(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .unwrap(),
                "{}",
                record
            )
            .unwrap();
        }
        let reopened = load_recent_from_path(&path, 10).unwrap();
        assert_eq!(reopened.len(), 5);
        assert!(reopened
            .iter()
            .all(|entry| entry.diagnostic_event.is_none()));
        assert!(reopened
            .iter()
            .all(|entry| entry.message == "historical secret-canary"));
        let page = query_page_from_path(&path, &LogQuery::default()).unwrap();
        assert_eq!(page.items.len(), 5);
        assert!(page
            .items
            .iter()
            .all(|entry| entry.diagnostic_event.is_none()));
        rotate_path(&path, 3).unwrap();
        assert_eq!(load_recent_from_path(&path, 10).unwrap().len(), 3);
    }
}
