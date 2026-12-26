use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::errors::{AppError, AppResult};
use crate::models::core::{CoreEndpoint, CoreIpcOptions};
use crate::models::logs::{HostDiagnosticEvent, LogLevel, ProcessEvent};
use crate::services::logs;
use crate::state::app_state::AppState;

const MAX_PING_FAILURES: u32 = 3;
const SILENCE: Duration = super::PING_INTERVAL.saturating_mul(MAX_PING_FAILURES);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Probe {
    Responsive,
    ClientBusy,
    AccessDenied,
    EndpointUnavailable,
    ResponseTimeout,
    ControlUnconfirmed,
    Forwarding,
    NoProgress,
}

fn classify(error: &AppError) -> Probe {
    let details = error.details.as_ref().unwrap_or(&Value::Null);
    match error.code {
        "permission_denied" | "insufficient_os_privilege" => Probe::AccessDenied,
        "not_found" | "core_unavailable" => Probe::EndpointUnavailable,
        // Only the transport's own response deadline proves the request
        // reached the read stage. Server errors and connect/write timeouts
        // (including a busy pipe) are not evidence of a hang.
        "timeout"
            if matches!(
                details["ioStage"].as_str(),
                Some("failed to read IPC response" | "read response")
            ) =>
        {
            Probe::ResponseTimeout
        }
        "timeout" | "resource_exhausted" => Probe::ClientBusy,
        _ if details["error"]["code"] == "resource_exhausted" => Probe::ClientBusy,
        _ => Probe::ControlUnconfirmed,
    }
}

pub(super) struct History {
    last_progress: Instant,
    last_probe: Option<Instant>,
    failures: u32,
    last: Probe,
    confirmation: Option<Probe>,
    sample: Option<u64>,
}

impl History {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            last_progress: now,
            last_probe: None,
            failures: 0,
            last: Probe::Responsive,
            confirmation: None,
            sample: None,
        }
    }

    fn observe(&mut self, probe: Probe, now: Instant) -> bool {
        // Do not carry old votes across sleep or a long configuration operation.
        if self
            .last_probe
            .is_some_and(|previous| now.duration_since(previous) > 2 * super::PING_INTERVAL)
        {
            self.failures = 0;
        }
        self.last_probe = Some(now);
        self.last = probe;
        self.confirmation = None;
        if probe == Probe::ResponseTimeout {
            self.failures = self.failures.saturating_add(1);
        } else {
            self.failures = 0;
            if matches!(probe, Probe::Responsive | Probe::Forwarding) {
                self.last_progress = now;
            }
        }
        self.failures >= MAX_PING_FAILURES && now.duration_since(self.last_progress) >= SILENCE
    }

    fn confirm(&mut self, second: Probe, now: Instant) {
        if second == Probe::ResponseTimeout
            && self.failures >= MAX_PING_FAILURES
            && now.duration_since(self.last_progress) >= SILENCE
        {
            self.last = Probe::NoProgress;
        } else {
            self.observe(second, now);
            self.failures = 0;
        }
        self.confirmation = Some(second);
    }

    pub(super) fn stalled(&self) -> bool {
        self.last == Probe::NoProgress
    }
    pub(super) fn responsive(&self) -> bool {
        self.last == Probe::Responsive
    }

    pub(super) fn summary(&self) -> Value {
        json!({"classification":self.last_probe.map(|_|self.last), "consecutiveTimeouts":self.failures,
            "confirmation":self.confirmation,"lastProgressAgeMs":self.last_progress.elapsed().as_millis()})
    }

    // The stream can veto a kill, never authorize one. Ignore stale samples
    // and never let replay of the same sample extend the grace period.
    pub(super) fn fresh_sample(&self, state: &AppState) -> Option<u64> {
        let sample = state.traffic_sample().try_lock().ok()?;
        let sample = sample.as_ref()?;
        let now = crate::services::common::now_unix_ms();
        let time = sample.sampled_at_unix_ms;
        if time > now
            || now - time > super::PING_INTERVAL.as_millis() as u64
            || self.sample.is_some_and(|previous| time <= previous)
            || sample.kernel_id != state.active_kernel_id()
        {
            return None;
        }
        Some(time)
    }

    fn recent_sample(&mut self, state: &AppState) -> bool {
        let Some(time) = self.fresh_sample(state) else {
            return false;
        };
        self.sample = Some(time);
        true
    }
}

// Do not hold the lifecycle lock indefinitely behind a queued blocking
// worker. An expired outer deadline is ambiguous and can never vote to kill.
fn bounded<F: std::future::Future<Output = AppResult<()>>>(timeout: Duration, probe: F) -> Probe {
    tauri::async_runtime::block_on(async {
        match tokio::time::timeout(timeout + Duration::from_millis(500), probe).await {
            Ok(Ok(())) => Probe::Responsive,
            Ok(Err(error)) => classify(&error),
            Err(_) => Probe::ClientBusy,
        }
    })
}

pub(super) fn check(
    state: &AppState,
    pid: u32,
    endpoint: &CoreEndpoint,
    timeout: Duration,
    history: &mut History,
) {
    let generation = state.core_process_monitor_generation();
    let adapter = state.active_kernel();
    let probe = match &adapter {
        Ok(adapter) => bounded(
            timeout,
            adapter.probe_watchdog_liveness(options(endpoint, timeout)),
        ),
        Err(error) => classify(error),
    };
    if state.is_shutting_down() || state.core_process_monitor_generation() != generation {
        return;
    }
    let confirm = history.observe(probe, Instant::now());
    if probe == Probe::ResponseTimeout && history.recent_sample(state) {
        history.observe(Probe::Forwarding, Instant::now());
    } else if confirm {
        if let Ok(adapter) = adapter {
            let second = bounded(
                timeout,
                adapter.probe_watchdog_identity(pid, options(endpoint, timeout)),
            );
            let progress = second == Probe::ResponseTimeout
                && (local_progress(state) || history.recent_sample(state));
            history.confirm(
                if progress { Probe::Forwarding } else { second },
                Instant::now(),
            );
        }
    }
    if state.is_shutting_down() || state.core_process_monitor_generation() != generation {
        return;
    }
    let _ = logs::append_host_entry(
        state,
        HostDiagnosticEvent::Process(ProcessEvent::HealthProbe),
        if probe == Probe::Responsive {
            LogLevel::Debug
        } else {
            LogLevel::Warn
        },
        "kernel watchdog liveness".into(),
        Some(
            json!({"stage":"watchdog.ping","pid":pid,"generation":generation,
            "ping":probe,"progress":history.summary()}),
        ),
    );
}

// TCP connect alone can complete against a stopped process's listen backlog.
// Ask for SOCKS method selection on loopback only; no destination, credentials,
// or outbound traffic. A response is a veto, not proof of usable routing.
fn local_progress(state: &AppState) -> bool {
    use std::io::{Read, Write};
    use std::net::{IpAddr, SocketAddr, TcpStream};
    let Ok(config) = state.get_app_config() else {
        return false;
    };
    let proxy = config.system_proxy.local_proxy;
    let ip = match proxy.host.as_str() {
        "localhost" | "0.0.0.0" => IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        "::" | "[::]" | "[::1]" => IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
        host => match host.parse::<IpAddr>() {
            Ok(ip) => ip,
            Err(_) => return false,
        },
    };
    if !ip.is_loopback() || proxy.port == 0 {
        return false;
    }
    let limit = Duration::from_millis(500);
    let Ok(mut stream) = TcpStream::connect_timeout(&SocketAddr::new(ip, proxy.port), limit) else {
        return false;
    };
    let mut reply = [0; 2];
    stream.set_write_timeout(Some(limit)).is_ok()
        && stream.set_read_timeout(Some(limit)).is_ok()
        && stream.write_all(&[5, 1, 0]).is_ok()
        && stream.read_exact(&mut reply).is_ok()
        && reply[0] == 5
}

pub(super) fn options(endpoint: &CoreEndpoint, timeout: Duration) -> CoreIpcOptions {
    CoreIpcOptions {
        socket: Some(endpoint.path.clone()),
        timeout_ms: Some(timeout.as_millis().clamp(1, u64::MAX as u128) as u64),
    }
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
