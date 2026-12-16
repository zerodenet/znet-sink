use super::preflight::{effective_dns, explicit_upstreams, probe};
use super::*;
use crate::kernel::zero::{queries, runtime::observe_tun_once};
use crate::models::core::CoreIpcOptions;
use std::sync::OnceLock;

static WAKE: OnceLock<tokio::sync::Notify> = OnceLock::new();

fn wake_notify() -> &'static tokio::sync::Notify {
    WAKE.get_or_init(tokio::sync::Notify::new)
}

/// Immediately wake the DNS capture controller after a TUN or core lifecycle
/// event instead of waiting for the next background fallback tick.
pub(crate) fn wake() {
    wake_notify().notify_one();
}

async fn owned_runtime(
    pid: u32,
    options: CoreIpcOptions,
) -> AppResult<queries::KernelRuntimeIdentity> {
    let runtime = queries::query_value_once("runtime", options).await?;
    if runtime.get("pid").and_then(serde_json::Value::as_u64) != Some(u64::from(pid)) {
        return Err(AppError::internal("DNS 接管拒绝操作非当前客户端管理的内核"));
    }
    queries::parse_runtime_identity(&runtime)
}

async fn verify_probe_with_retry(
    state: &crate::state::app_state::AppState,
    tun: &GuiTunStatus,
    next: &Target,
    pid: u32,
    options: &CoreIpcOptions,
) -> AppResult<()> {
    const MAX_ATTEMPTS: usize = 3;
    let mut last_error = None;
    let mut baseline_queries = tun.dns_hijacked_queries;
    for attempt in 0..MAX_ATTEMPTS {
        if state.is_shutting_down() {
            return Err(AppError::internal("应用正在退出，已取消 DNS 接管探测"));
        }
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            if state.is_shutting_down() {
                return Err(AppError::internal("应用正在退出，已取消 DNS 接管探测"));
            }
            if let Ok(fresh) = observe_tun_once(options.clone()).await {
                baseline_queries = fresh.dns_hijacked_queries;
            }
        }
        let attempt_result = async {
            let before = owned_runtime(pid, options.clone()).await?;
            let peer = next.server.clone();
            tokio::task::spawn_blocking(move || probe(&peer))
                .await
                .map_err(|e| AppError::internal(e.to_string()))??;
            let after = observe_tun_once(options.clone()).await?;
            if owned_runtime(pid, options.clone()).await? != before {
                return Err(AppError::internal(
                    "DNS 探测期间内核运行配置已变化，未修改系统 DNS",
                ));
            }
            if after.name != tun.name
                || !after.enabled
                || !after.healthy
                || after.dns_hijacked_queries <= baseline_queries
            {
                return Err(AppError::internal(
                    "DNS 探测未被当前 TUN 内核确认拦截，未修改系统 DNS",
                ));
            }
            Ok(())
        }
        .await;
        match attempt_result {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| AppError::internal("DNS 探测失败，未修改系统 DNS")))
}

const UNHEALTHY_TEARDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(12);

async fn reconcile(
    state: &crate::state::app_state::AppState,
    tun: GuiTunStatus,
    pid: u32,
    options: CoreIpcOptions,
    probe_retries: &mut Option<(Target, std::time::Instant, u8)>,
    unhealthy_since: &mut Option<std::time::Instant>,
) -> AppResult<()> {
    if state.is_shutting_down() {
        return Ok(());
    }
    let candidate = target(&tun, pid);
    let Some(next) = (match candidate {
        Ok(next) => {
            *unhealthy_since = None;
            next
        }
        Err(error) => {
            // Avoid churning OS DNS rules during brief TUN route-repair dips
            // while an active DNS guardian is already installed for this child.
            let guard_active_for_child = STATE.lock().ok().is_some_and(|s| {
                s.guard.is_some() && s.target.as_ref().is_some_and(|t| t.pid == pid)
            });
            if guard_active_for_child && tun.enabled && tun.dns_hijack && !tun.healthy {
                let started = *unhealthy_since.get_or_insert_with(std::time::Instant::now);
                if started.elapsed() < UNHEALTHY_TEARDOWN_GRACE {
                    return Ok(());
                }
            }
            *unhealthy_since = None;
            *probe_retries = None;
            let message = error.message.clone();
            tokio::task::spawn_blocking(move || record_failure(&tun, pid, message))
                .await
                .map_err(|e| AppError::internal(e.to_string()))??;
            return Err(error);
        }
    }) else {
        *unhealthy_since = None;
        *probe_retries = None;
        return tokio::task::spawn_blocking(release)
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
    };
    let validation = (|| {
        let (app, active) = state.snapshot_app_and_active()?;
        let dns = effective_dns(&app, active.as_ref())?;
        explicit_upstreams(&dns, &next.server)?;
        Ok::<_, AppError>(())
    })();
    if let Err(error) = validation {
        *probe_retries = None;
        let message = error.message.clone();
        tokio::task::spawn_blocking(move || record_failure(&tun, pid, message))
            .await
            .map_err(|e| AppError::internal(e.to_string()))??;
        return Err(error);
    }
    // Allow automatic backoff recovery for transient preflight probe or
    // guardian-exit failures (e.g. OS route table or wake-from-sleep settle
    // delay) without ever re-prompting OS authorization for failed install().
    if let Some((failed_target, failed_at, count)) = probe_retries.as_ref() {
        let backoff_secs = match *count {
            0 | 1 => 10,
            2 => 15,
            3 => 20,
            _ => 30,
        };
        if failed_target == &next
            && *count < 6
            && failed_at.elapsed() >= std::time::Duration::from_secs(backoff_secs)
        {
            let _ = tokio::task::spawn_blocking(retry_failed).await;
        } else if failed_target != &next {
            *probe_retries = None;
        }
    }
    let existing = STATE
        .lock()
        .map_err(|_| AppError::internal("TUN DNS state lock poisoned"))?
        .target
        .as_ref()
        == Some(&next);
    if !existing {
        let result = verify_probe_with_retry(state, &tun, &next, pid, &options).await;
        if let Err(error) = result {
            let next_count = match probe_retries.as_ref() {
                Some((t, _, count)) if t == &next => count.saturating_add(1),
                _ => 1,
            };
            *probe_retries = Some((next.clone(), std::time::Instant::now(), next_count));
            let message = error.message.clone();
            tokio::task::spawn_blocking(move || {
                let mut current = STATE
                    .lock()
                    .map_err(|_| AppError::internal("TUN DNS state lock poisoned"))?;
                stop(&mut current)?;
                current.target = Some(next);
                current.error = Some(message);
                sync_snapshot(&current);
                Ok::<_, AppError>(())
            })
            .await
            .map_err(|e| AppError::internal(e.to_string()))??;
            return Err(error);
        }
        *probe_retries = None;
    }
    if state.is_shutting_down() {
        return Ok(());
    }
    // Re-check child ownership after unlocked probe before installing/updating
    // OS DNS rules, and never starve global config/TUN mutations.
    if state.runtime_host().owned_endpoint().map(|(p, _)| p) != Some(pid) {
        return Ok(());
    }
    let ensure_result = tokio::task::spawn_blocking(move || ensure(&tun, pid))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    if let Err(error) = &ensure_result {
        // Schedule automatic backoff recovery for transient guardian exits or
        // install timeouts without ever re-prompting on explicit user cancellation.
        let retryable = error.code != "authorization_cancelled"
            && ((existing && error.message.contains("guardian exited"))
                || error.message.contains("超时")
                || error.message.contains("timeout"));
        if retryable {
            let next_count = match probe_retries.as_ref() {
                Some((t, _, count)) if t == &next => count.saturating_add(1),
                _ => 1,
            };
            *probe_retries = Some((next, std::time::Instant::now(), next_count));
        }
    }
    ensure_result
}

/// Reconcile profile-owned and command-owned TUN without holding the global
/// `proxy_config_operation` lock across slow UDP probes or OS helper installs.
/// Only the GUI's current child can authorize a DNS resolver installation.
pub(crate) fn spawn(app: tauri::AppHandle) {
    use tauri::Manager;
    tauri::async_runtime::spawn(async move {
        let mut last_error = None;
        let mut probe_retries: Option<(Target, std::time::Instant, u8)> = None;
        let mut unhealthy_since: Option<std::time::Instant> = None;
        loop {
            let poll_interval = if probe_retries.is_some() || unhealthy_since.is_some() {
                std::time::Duration::from_secs(2)
            } else {
                std::time::Duration::from_secs(5)
            };
            tokio::select! {
                _ = tokio::time::sleep(poll_interval) => {}
                _ = wake_notify().notified() => {}
            }
            let state = app.state::<crate::state::app_state::AppState>();
            if state.is_shutting_down() {
                break;
            }
            // Skip polling while a config/TUN mutation actively holds the lock,
            // then release immediately so DNS probing/install never starves
            // user config edits or shutdown.
            {
                let Ok(_operation) = state.proxy_config_operation().try_lock() else {
                    continue;
                };
            }
            if state.is_shutting_down() {
                break;
            }
            let owned = state.runtime_host().owned_endpoint();
            let supports_zero_tun_dns = state
                .active_kernel_descriptor()
                .is_ok_and(|d| d.capabilities.tun_management && d.capabilities.raw_ipc);
            let owned = if supports_zero_tun_dns { owned } else { None };
            OWNED.store(owned.is_some(), std::sync::atomic::Ordering::Relaxed);
            let result = if let Some((pid, socket)) = owned {
                let options = CoreIpcOptions {
                    socket: Some(socket),
                    timeout_ms: Some(2000),
                };
                match observe_tun_once(options.clone()).await {
                    Ok(tun) => {
                        reconcile(
                            state.inner(),
                            tun,
                            pid,
                            options,
                            &mut probe_retries,
                            &mut unhealthy_since,
                        )
                        .await
                    }
                    // An IPC timeout is unknown, not permission to rewrite DNS.
                    Err(error) => Err(error),
                }
            } else {
                probe_retries = None;
                unhealthy_since = None;
                tokio::task::spawn_blocking(release)
                    .await
                    .unwrap_or_else(|e| Err(AppError::internal(e.to_string())))
            };
            let message = result.err().map(|e| e.message);
            if message != last_error {
                if let Some(message) = &message {
                    crate::services::file_logger::line(&format!("TUN DNS: {message}"));
                }
                last_error = message;
            }
        }
    });
}
