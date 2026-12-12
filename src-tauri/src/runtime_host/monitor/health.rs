use std::time::Duration;

use serde_json::{json, Value};

use crate::errors::{AppError, AppResult};
use crate::kernel::protocol;
use crate::models::core::{CoreEndpoint, CoreIpcOptions};
use crate::models::logs::{HostDiagnosticEvent, LogLevel, ProcessEvent};
use crate::services::logs;
use crate::state::app_state::AppState;

const MAX_PING_FAILURES: u32 = 3;

pub(super) fn check(
    state: &AppState,
    pid: u32,
    endpoint: &CoreEndpoint,
    timeout: Duration,
    failures: &mut u32,
) -> bool {
    let result = tauri::async_runtime::block_on(ping(endpoint, timeout));
    let unresponsive = record_result(failures, &result);
    let (level, message, error) = match result {
        Ok(()) => (LogLevel::Debug, "kernel IPC ping succeeded", None),
        Err(error) => (LogLevel::Warn, "kernel IPC ping failed", Some(error)),
    };
    let _ = logs::append_host_entry(
        state,
        HostDiagnosticEvent::Process(ProcessEvent::HealthProbe),
        level,
        message.into(),
        Some(json!({
            "stage": "watchdog.ping",
            "pid": pid,
            "consecutiveFailures": failures,
            "error": error,
        })),
    );
    unresponsive
}

async fn ping(endpoint: &CoreEndpoint, timeout: Duration) -> AppResult<()> {
    let call = protocol::ping(Some(options(endpoint, timeout))).await?;
    if let Some(error) = call.error {
        return Err(error);
    }
    let response = call
        .response
        .ok_or_else(|| AppError::internal("kernel IPC ping returned no response"))?;
    if response.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(AppError::core_response(response));
    }
    Ok(())
}

pub(super) fn options(endpoint: &CoreEndpoint, timeout: Duration) -> CoreIpcOptions {
    CoreIpcOptions {
        socket: Some(endpoint.path.clone()),
        timeout_ms: Some(timeout.as_millis() as u64),
    }
}

fn record_result(failures: &mut u32, result: &AppResult<()>) -> bool {
    if result.is_ok() {
        *failures = 0;
    } else {
        *failures = failures.saturating_add(1);
    }
    *failures >= MAX_PING_FAILURES
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
