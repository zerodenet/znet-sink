use std::future::Future;
use std::time::Duration;

use crate::errors::{AppError, AppResult};
use crate::models::zero_runtime::{GuiTunStatus, TunLifecycleState};

pub(crate) async fn restart_intent<Q, F>(
    saved: Option<bool>,
    running: bool,
    query: Q,
) -> AppResult<bool>
where
    Q: FnOnce() -> F,
    F: Future<Output = AppResult<bool>>,
{
    match saved {
        Some(value) => Ok(value),
        None if running => query().await,
        None => Ok(false),
    }
}

// Submit at most one mutation. A lost reply is reconciled through status reads,
// never by starting another overlapping platform operation.
pub(crate) async fn restore<Q, QF, E, EF>(
    query: Q,
    enable: E,
    timeout: Duration,
    interval: Duration,
) -> AppResult<()>
where
    Q: FnMut() -> QF,
    QF: Future<Output = AppResult<GuiTunStatus>>,
    E: FnMut() -> EF,
    EF: Future<Output = AppResult<GuiTunStatus>>,
{
    tokio::time::timeout(timeout, restore_inner(query, enable, timeout, interval))
        .await
        .unwrap_or_else(|_| Err(unconfirmed_timeout(timeout)))
}

async fn restore_inner<Q, QF, E, EF>(
    mut query: Q,
    mut enable: E,
    timeout: Duration,
    interval: Duration,
) -> AppResult<()>
where
    Q: FnMut() -> QF,
    QF: Future<Output = AppResult<GuiTunStatus>>,
    E: FnMut() -> EF,
    EF: Future<Output = AppResult<GuiTunStatus>>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    let mut submitted = false;
    let mut unhealthy_since: Option<tokio::time::Instant> = None;
    const UNHEALTHY_SETTLE_LIMIT: Duration = Duration::from_secs(8);
    loop {
        let result = query().await;
        let error = match result {
            Ok(status)
                if matches!(
                    status.lifecycle_state(),
                    TunLifecycleState::Stopping | TunLifecycleState::Starting
                ) =>
            {
                // An in-flight stop/start must settle before we decide whether
                // TUN needs restoration. Never submit `tun.start` while the
                // kernel still reports `stopping`.
                unhealthy_since = None;
                None
            }
            Ok(status) if status.enabled && status.healthy => return Ok(()),
            Ok(status) if !status.supported => {
                return Err(AppError::invalid_argument(
                    "the current Zero runtime does not support TUN",
                ));
            }
            Ok(status) if status.enabled && !status.healthy => {
                let since = *unhealthy_since.get_or_insert_with(tokio::time::Instant::now);
                if since.elapsed() >= UNHEALTHY_SETTLE_LIMIT {
                    return Err(unconfirmed_timeout(timeout));
                }
                None
            }
            Ok(status) if !status.enabled && !submitted => {
                unhealthy_since = None;
                submitted = true;
                match enable().await {
                    Ok(status) if status.enabled && status.healthy => return Ok(()),
                    Ok(status) if status.enabled && !status.healthy => {
                        unhealthy_since.get_or_insert_with(tokio::time::Instant::now);
                        None
                    }
                    Err(error) if !transient(&error) => return Err(error),
                    Err(error) => Some(error),
                    Ok(_) => None,
                }
            }
            Ok(_) => {
                unhealthy_since = None;
                None
            }
            Err(error) if !transient(&error) => return Err(error),
            Err(error) => Some(error),
        };
        if tokio::time::Instant::now() >= deadline {
            return Err(error.unwrap_or_else(|| unconfirmed_timeout(timeout)));
        }
        tokio::time::sleep(interval).await;
    }
}

fn unconfirmed_timeout(timeout: Duration) -> AppError {
    AppError {
        code: "tun_restore_unconfirmed",
        message: "等待 TUN 就绪超时，本次等待已结束；若仍有系统授权窗口，请取消后重试".into(),
        details: Some(serde_json::json!({
            "timeoutMs": timeout.as_millis(),
            "runtimeOutcome": "unconfirmed",
        })),
    }
}

fn transient(error: &AppError) -> bool {
    matches!(
        error.code,
        "timeout" | "connection_closed" | "core_unavailable" | "io_error"
    )
}

#[cfg(test)]
#[path = "tun_restore_tests.rs"]
mod tests;
