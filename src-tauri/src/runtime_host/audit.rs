//! Fixed classifications only. Never copy command lines, paths or IPC payloads.
use crate::errors::AppResult;
use crate::models::logs::{HostDiagnosticEvent, LogLevel, ProcessEvent};
use crate::services::logs;
use crate::state::app_state::AppState;
use serde_json::{json, Value};
use std::process::ExitStatus;

pub(super) fn decision(state: &AppState, action: &'static str, fields: Value) -> AppResult<()> {
    logs::append_host_entry(
        state,
        HostDiagnosticEvent::Process(ProcessEvent::LifecycleDecision),
        LogLevel::Info,
        format!("managed kernel: {action}"),
        Some(fields),
    )
    .map(|_| ())
    .inspect_err(|_| {
        state
            .runtime_host()
            .record_error("could not persist managed kernel decision");
    })
}

pub(super) fn exit(status: ExitStatus) -> Value {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    json!({"exitCode":status.code(), "signal":signal,"reaped":true})
}

// In a final-owner drop there is no AppState handle left for append_host_entry.
// Use the same bounded private store, closed event and sequence. Never retain
// an AppState in the child (that would make a reference cycle).
impl super::Host {
    pub(crate) fn finish_on_drop(&self, last_id: u64, limit: usize) {
        let Ok(mut process) = self.process().lock() else {
            return;
        };
        if process.status.started_at_unix_ms.is_none() {
            return;
        }
        let Some(mut child) = process.child.take() else {
            return;
        };
        let pid = child.id();
        let generation = self.generation();
        let event = HostDiagnosticEvent::Process(ProcessEvent::LifecycleDecision);
        let record = |id, message: &str, fields| {
            let entry = crate::models::logs::LogEntry {
                id,
                diagnostic_event: Some(event),
                source: event.source(),
                level: LogLevel::Info,
                occurred_at_unix_ms: crate::services::common::now_unix_ms(),
                message: message.into(),
                fields: Some(fields),
            };
            if crate::services::log_store::append(&entry, limit).is_err() {
                eprintln!("[ZNet] could not persist last-owner cleanup");
            }
        };
        record(
            last_id.saturating_add(1),
            "managed kernel: last owner stop",
            json!({"trigger":"owner_drop","generation":generation,"pid":pid,"progress":process.last_probe}),
        );
        let exit = super::stop::stop_owned_child(&mut child, std::time::Duration::from_secs(2));
        record(
            last_id.saturating_add(2),
            "managed kernel: last owner cleanup",
            json!({"trigger":"owner_drop","generation":generation,"pid":pid,"exit":exit.ok().map(self::exit)}),
        );
    }
}

#[cfg(all(test, unix))]
#[test]
fn final_owner_records_the_fallback_before_lifetime_eof() {
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let state = AppState::default();
    let child = Command::new("sh")
        .args(["-c", "read line; grep -q owner_drop \"$1\"", "sh"])
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut process = state.runtime_host().process().lock().unwrap();
        process.status.started_at_unix_ms = Some(1);
        process.child = Some(child);
    }
    crate::services::log_store::with_test_path(&path, || drop(state));
    let logs = std::fs::read_to_string(path).unwrap();
    let receipt: Value = serde_json::from_str(logs.lines().last().unwrap()).unwrap();
    assert_eq!(receipt["fields"]["exit"]["exitCode"], 0);
    assert_eq!(receipt["fields"]["exit"]["reaped"], true);
}
