use std::process::Child;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::errors::{AppError, AppResult};
use crate::kernel::KernelAdapter;
use crate::models::core::{CoreEndpoint, CoreIpcOptions};

pub(super) fn wait_for_ready(
    child: &mut Child,
    endpoint: &CoreEndpoint,
    adapter: &dyn KernelAdapter,
) -> AppResult<()> {
    let pid = child.id();
    wait(
        || {
            child
                .try_wait()
                .map(|status| status.is_none())
                .map_err(|error| {
                    AppError::internal(format!("failed to inspect core startup: {error}"))
                })
        },
        |timeout| probe_with_adapter(adapter, endpoint, pid, timeout),
        Duration::from_secs(15),
        Duration::from_millis(100),
        Duration::from_millis(300),
    )
}

fn probe_with_adapter(
    adapter: &dyn KernelAdapter,
    endpoint: &CoreEndpoint,
    pid: u32,
    timeout: Duration,
) -> AppResult<()> {
    let options = CoreIpcOptions {
        socket: Some(endpoint.path.clone()),
        timeout_ms: Some(timeout.as_millis().clamp(1, u64::MAX as u128) as u64),
    };
    tauri::async_runtime::block_on(adapter.probe_managed_readiness(pid, options))
}

fn wait(
    mut alive: impl FnMut() -> AppResult<bool>,
    mut probe: impl FnMut(Duration) -> AppResult<()>,
    timeout: Duration,
    interval: Duration,
    stable_for: Duration,
) -> AppResult<()> {
    let deadline = Instant::now() + timeout;
    let mut healthy_since = None;
    let mut last_probe_error = None;
    loop {
        if !alive()? {
            return Err(AppError::internal(
                "core process exited before IPC became ready",
            ));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(readiness_timeout(last_probe_error));
        }
        match probe(remaining.min(Duration::from_millis(500))) {
            Ok(()) => {
                last_probe_error = None;
                if !alive()? {
                    return Err(AppError::internal(
                        "core process exited during IPC readiness check",
                    ));
                }
                // This confirms only sustained control-plane availability.
                // The host uses an empty bootstrap and must subsequently
                // confirm config.apply_runtime before reporting running.
                let since = healthy_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= stable_for {
                    return Ok(());
                }
            }
            Err(error) if Instant::now() >= deadline => {
                return Err(readiness_timeout(Some(error)));
            }
            Err(error) => {
                healthy_since = None;
                last_probe_error = Some(error);
            }
        }
        std::thread::sleep(interval.min(deadline.saturating_duration_since(Instant::now())));
    }
}

fn readiness_timeout(cause: Option<AppError>) -> AppError {
    let mut error = AppError::internal(match &cause {
        Some(cause) => format!("core IPC readiness timed out: {}", cause.message),
        None => "core IPC readiness timed out".into(),
    });
    error.details = cause.map(|cause| json!({"lastProbeError": cause}));
    error
}

#[cfg(test)]
#[path = "readiness_tests.rs"]
mod tests;
