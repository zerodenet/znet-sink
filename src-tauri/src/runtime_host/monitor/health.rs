use std::time::Duration;

use serde_json::json;
#[cfg(test)]
use serde_json::Value;

#[cfg(test)]
use crate::errors::AppError;
use crate::errors::AppResult;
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
    let result = match state.active_kernel() {
        Ok(adapter) => tauri::async_runtime::block_on(
            adapter.probe_watchdog_liveness(options(endpoint, timeout)),
        ),
        Err(error) => Err(error),
    };
    let unresponsive = record_result(failures, &result);
    let (level, message, error) = match result {
        Ok(()) => (
            LogLevel::Debug,
            "kernel watchdog liveness probe succeeded",
            None,
        ),
        Err(error) => (
            LogLevel::Warn,
            "kernel watchdog liveness probe failed",
            Some(error),
        ),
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

pub(super) fn options(endpoint: &CoreEndpoint, timeout: Duration) -> CoreIpcOptions {
    CoreIpcOptions {
        socket: Some(endpoint.path.clone()),
        timeout_ms: Some(timeout.as_millis().clamp(1, u64::MAX as u128) as u64),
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
async fn ping(endpoint: &CoreEndpoint, timeout: Duration) -> AppResult<()> {
    let adapter = crate::kernel::KernelRegistry::with_builtin_defaults()
        .resolve(crate::kernel::DEFAULT_KERNEL_ID)?;
    adapter
        .probe_watchdog_liveness(options(endpoint, timeout))
        .await
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
