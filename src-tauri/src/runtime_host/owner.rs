use crate::models::core_process::{CoreProcessState, CoreProcessStatus};
use std::{
    collections::BTreeSet,
    process::Child,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    thread::JoinHandle,
};

#[derive(Default)]
struct DialGateState {
    active_readers: usize,
    draining: bool,
}

/// Synchronizes managed-proxy TCP dial initiation with proxy invalidation/stop.
///
/// Lock-order invariant: `DialGate::state` is NEVER held across `Host::process`,
/// and `close_and_drain` is ALWAYS invoked AFTER `Host::process` has been released.
#[derive(Default)]
pub(crate) struct DialGate {
    state: Mutex<DialGateState>,
    drained: Condvar,
}

impl std::fmt::Debug for DialGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DialGate").finish_non_exhaustive()
    }
}

impl DialGate {
    pub(crate) fn new_open() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(crate) fn new_closed() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(DialGateState {
                active_readers: 0,
                draining: true,
            }),
            drained: Condvar::new(),
        })
    }

    /// Acquire a reader lease if the gate is still open; returns `None` once
    /// invalidation/draining has started.
    pub(crate) fn try_acquire_read(self: &Arc<Self>) -> Option<ManagedProxyDialGuard> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.draining {
            return None;
        }
        state.active_readers += 1;
        Some(ManagedProxyDialGuard {
            gate: Arc::clone(self),
        })
    }

    /// Mark the gate closed so no future dials can enter, then block until all
    /// currently in-flight loopback dial calls drop their `ManagedProxyDialGuard`.
    pub(crate) fn close_and_drain(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.draining = true;
        while state.active_readers > 0 {
            state = self.drained.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Non-blocking close for paths that still hold `Host::process` and cannot block.
    pub(crate) fn close_nonblocking(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.draining = true;
    }
}

pub(crate) struct ManagedProxyDialGuard {
    gate: Arc<DialGate>,
}

impl Drop for ManagedProxyDialGuard {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        state.active_readers = state.active_readers.saturating_sub(1);
        if state.active_readers == 0 {
            self.gate.drained.notify_all();
        }
    }
}

pub(super) struct ManagedCoreProcess {
    pub child: Option<Child>,
    // Private lifecycle evidence, never reconstructed from the UI projection.
    pub reaped_generation: Option<u64>,
    pub clean_stop_generation: Option<u64>,
    pub stop_incomplete: bool,
    pub stderr_handle: Option<JoinHandle<()>>,
    pub status: CoreProcessStatus,
    pub endpoint: Option<crate::models::core::CoreEndpoint>,
    pub core_instance_id: Option<String>,
    pub managed_http_proxy: Option<super::LocalHttpProxyEndpoint>,
    pub managed_local_proxy: Option<(String, u16)>,
    pub blocked_managed_proxy_endpoints: BTreeSet<(String, u16)>,
    pub proxy_alive: Arc<AtomicBool>,
    pub dial_gate: Arc<DialGate>,
    pub legacy_tun_enabled: bool,
}

/// Snapshot of a managed HTTP proxy suspended right before a live `config.apply`.
/// Only restored when the apply fails with a definite pre-dispatch/pre-mutation
/// rejection (proving the owned kernel is still listening on the previous port).
#[derive(Clone, Debug)]
pub(crate) struct SuspendedManagedHttpProxy {
    endpoint_path: String,
    core_instance_id: Option<String>,
    previous_http_proxy: super::LocalHttpProxyEndpoint,
    previous_local_proxy: Option<(String, u16)>,
}

/// Whether a live config-apply error proves the kernel rejected the candidate
/// before mutating listeners (as opposed to an uncertain transport/timeout/conflict outcome).
pub(crate) fn is_definite_pre_apply_rejection(error: &AppError) -> bool {
    !error.is_unavailable()
        && matches!(
            error.code,
            "invalid_argument"
                | "capture_preflight_rejected"
                | "permission_denied"
                | "workspace_validation_failed"
                | "native_validation_failed"
        )
}

impl ManagedCoreProcess {
    fn record_blocked_http_endpoint(&mut self, endpoint: Option<super::LocalHttpProxyEndpoint>) {
        if let Some(super::LocalHttpProxyEndpoint::Http { host, port }) = endpoint {
            self.blocked_managed_proxy_endpoints
                .insert((normalize_proxy_host(&host), port));
        }
    }

    /// Record a newly confirmed active managed HTTP proxy endpoint, marking any
    /// previous distinct HTTP listener as blocked and unblocking the newly
    /// confirmed active listener.
    pub(super) fn record_active_managed_http_proxy(&mut self, next: super::LocalHttpProxyEndpoint) {
        let previous = self.managed_http_proxy.take();
        if previous.as_ref() != Some(&next) {
            self.record_blocked_http_endpoint(previous);
        }
        if let super::LocalHttpProxyEndpoint::Http { ref host, port } = next {
            let active_host = normalize_proxy_host(host);
            let active_is_loopback = is_loopback_or_wildcard_host(&active_host);
            self.blocked_managed_proxy_endpoints
                .retain(|(blocked_host, blocked_port)| {
                    if *blocked_port != port {
                        return true;
                    }
                    if *blocked_host == active_host {
                        return false;
                    }
                    !(active_is_loopback && is_loopback_or_wildcard_host(blocked_host))
                });
        }
        self.managed_http_proxy = Some(next);
    }

    /// Atomically invalidate the managed proxy token, clear endpoint metadata,
    /// record any retired HTTP listener in `blocked_managed_proxy_endpoints`,
    /// mark the current `DialGate` closed, and return it so the caller can call
    /// `close_and_drain()` AFTER releasing `Host::process`.
    pub(super) fn invalidate_and_take_dial_gate(&mut self) -> Arc<DialGate> {
        self.invalidate_managed_http_proxy();
        std::mem::replace(&mut self.dial_gate, DialGate::new_closed())
    }

    /// Suspend the managed HTTP proxy listener BEFORE sending a live `config.apply`
    /// that changes the listening endpoint while the owned child remains alive.
    /// Records the suspended HTTP endpoint in `blocked_managed_proxy_endpoints` so
    /// system/env proxy fallback cannot dial it unguarded, while preserving
    /// `core_instance_id` and `endpoint` so the post-apply receipt can still verify
    /// instance identity before opening a fresh `DialGate`.
    pub(super) fn suspend_managed_http_proxy_for_apply(
        &mut self,
    ) -> (
        Arc<DialGate>,
        Option<super::LocalHttpProxyEndpoint>,
        Option<(String, u16)>,
    ) {
        self.proxy_alive.store(false, Ordering::SeqCst);
        let suspended = self.managed_http_proxy.take();
        let suspended_local = self.managed_local_proxy.take();
        self.record_blocked_http_endpoint(suspended.clone());
        let old_gate = std::mem::replace(&mut self.dial_gate, DialGate::new_closed());
        old_gate.close_nonblocking();
        (old_gate, suspended, suspended_local)
    }

    pub(super) fn invalidate_managed_http_proxy(&mut self) {
        // A read-only liveness check may notice the exit before the watchdog.
        // Close the current gate without forgetting it: lifecycle cleanup
        // still has to drain readers of this exact gate before restarting.
        self.proxy_alive.store(false, Ordering::SeqCst);
        let retired = self.managed_http_proxy.take();
        self.managed_local_proxy = None;
        self.record_blocked_http_endpoint(retired);
        self.core_instance_id = None;
        self.dial_gate.close_nonblocking();
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OwnedManagedHttpProxy {
    pub pid: u32,
    pub generation: u64,
    pub endpoint: super::LocalHttpProxyEndpoint,
    pub proxy_alive: Arc<AtomicBool>,
    pub dial_gate: Arc<DialGate>,
}

impl PartialEq for OwnedManagedHttpProxy {
    fn eq(&self, other: &Self) -> bool {
        self.pid == other.pid
            && self.generation == other.generation
            && self.endpoint == other.endpoint
            && Arc::ptr_eq(&self.proxy_alive, &other.proxy_alive)
            && Arc::ptr_eq(&self.dial_gate, &other.dial_gate)
    }
}

impl Eq for OwnedManagedHttpProxy {}

impl Drop for ManagedCoreProcess {
    fn drop(&mut self) {
        let old_gate = self.invalidate_and_take_dial_gate();
        // No other thread can lock `self` during Drop; drain any in-flight loopback
        // dial BEFORE closing the child's lifetime pipe or killing the child.
        old_gate.close_and_drain();
        if let Some(ref mut child) = self.child {
            eprintln!(
                "[ZNet] shutdown: closing core lifetime pipe (pid={})",
                child.id()
            );
            child.stdin.take();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if std::time::Instant::now() < deadline => {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                    _ => {
                        // This is still scoped to the exact child owned by
                        // this state; never kill processes by executable name.
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
        drop(self.stderr_handle.take());
    }
}

impl Default for ManagedCoreProcess {
    fn default() -> Self {
        Self {
            child: None,
            reaped_generation: None,
            clean_stop_generation: None,
            stop_incomplete: false,
            endpoint: None,
            core_instance_id: None,
            managed_http_proxy: None,
            managed_local_proxy: None,
            blocked_managed_proxy_endpoints: BTreeSet::new(),
            proxy_alive: Arc::new(AtomicBool::new(false)),
            dial_gate: DialGate::new_closed(),
            legacy_tun_enabled: false,
            stderr_handle: None,
            status: CoreProcessStatus {
                state: CoreProcessState::NotStarted,
                pid: None,
                kernel: "zero".to_string(),
                executable_path: None,
                working_dir: None,
                config_path: None,
                endpoint_path: String::new(),
                started_at_unix_ms: None,
                exited_at_unix_ms: None,
                exit_code: None,
                exit_reason: None,
                last_error: None,
            },
        }
    }
}

use crate::errors::{AppError, AppResult};
use std::sync::atomic::AtomicU64;

#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSnapshot {
    pub desired_running: bool,
    pub operation: Option<String>,
    pub generation: u64,
    pub last_error: Option<String>,
}

#[derive(Default)]
pub(crate) struct Host {
    process: Mutex<ManagedCoreProcess>,
    transition: Mutex<()>,
    config_apply_lock: tokio::sync::Mutex<()>,
    generation: AtomicU64,
    diagnostics: Mutex<HostSnapshot>,
    proxy_intent_revision: AtomicU64,
    tun_disable_revision: AtomicU64,
}
impl Host {
    pub(super) fn process(&self) -> &Mutex<ManagedCoreProcess> {
        &self.process
    }
    #[cfg(test)]
    pub(crate) fn install_test_managed_proxy(
        &self,
        child: Child,
        endpoint_path: &str,
        core_instance_id: &str,
        endpoint: super::LocalHttpProxyEndpoint,
    ) {
        self.advance_generation();
        let mut process = self.process.lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(crate::models::core::CoreEndpoint {
            transport: "unix-socket".into(),
            path: endpoint_path.into(),
        });
        process.core_instance_id = Some(core_instance_id.into());
        process.managed_local_proxy = match &endpoint {
            super::LocalHttpProxyEndpoint::Http { host, port } => Some((host.clone(), *port)),
            _ => None,
        };
        process.managed_http_proxy = Some(endpoint);
        process.proxy_alive = Arc::new(AtomicBool::new(true));
        process.dial_gate = DialGate::new_open();
    }
    /// Serialize the full 4-step live runtime config-apply lifecycle
    /// (`pre_invalidate` -> `config.apply` -> `confirm` -> `reopen`) across all
    /// callers so concurrent applies cannot interleave gate drain and reopen.
    pub(crate) async fn lock_config_apply(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.config_apply_lock.lock().await
    }
    /// Return `true` when `proxy_url` targets a managed HTTP proxy listener that
    /// was suspended during a live port switch or retired on core stop/exit/crash.
    /// Used by subscription route resolution to prevent system/env proxy fallback
    /// from dialing an old managed port without a `DialGate`.
    pub(crate) fn is_suspended_or_retired_managed_proxy_url(&self, proxy_url: &str) -> bool {
        let Ok(url) = reqwest::Url::parse(proxy_url.trim()) else {
            return false;
        };
        let Some(host) = url.host_str() else {
            return false;
        };
        let Some(port) = url.port_or_known_default() else {
            return false;
        };
        let cand_host = normalize_proxy_host(host);
        let Ok(process) = self.process.lock() else {
            return false;
        };
        process
            .blocked_managed_proxy_endpoints
            .iter()
            .any(|(blocked_host, blocked_port)| {
                *blocked_port == port
                    && (*blocked_host == cand_host
                        || (is_loopback_or_wildcard_host(blocked_host)
                            && is_loopback_or_wildcard_host(&cand_host)))
            })
    }
    /// Return identity only for the child and endpoint currently owned by this host.
    pub(crate) fn owned_endpoint(&self) -> Option<(u32, String)> {
        let mut process = self.process.lock().ok()?;
        if process.child.as_mut()?.try_wait().ok()?.is_some() {
            process.invalidate_managed_http_proxy();
            return None;
        }
        let child = process.child.as_ref()?;
        let endpoint = process.endpoint.as_ref()?;
        Some((child.id(), endpoint.path.clone()))
    }
    /// Return the confirmed local HTTP proxy listener owned by the currently
    /// running managed child process. Clears and returns `None` if the child
    /// has exited or has no recorded endpoint.
    pub(crate) fn owned_http_proxy(&self) -> Option<OwnedManagedHttpProxy> {
        let mut process = self.process.lock().ok()?;
        match process.child.as_mut()?.try_wait() {
            Ok(None) => {}
            Ok(Some(_)) | Err(_) => {
                process.invalidate_managed_http_proxy();
                return None;
            }
        }
        if !process.proxy_alive.load(Ordering::SeqCst) {
            return None;
        }
        let pid = process.child.as_ref()?.id();
        process.endpoint.as_ref()?;
        let endpoint = process.managed_http_proxy.clone()?;
        Some(OwnedManagedHttpProxy {
            pid,
            generation: self.generation(),
            endpoint,
            proxy_alive: process.proxy_alive.clone(),
            dial_gate: process.dial_gate.clone(),
        })
    }
    /// Acquire a synchronized dial guard for `expected`. While the returned
    /// `ManagedProxyDialGuard` is held, `stop()` / endpoint-change invalidation
    /// cannot proceed past `dial_gate.close_and_drain()`, and once invalidation
    /// begins this method immediately returns `None`.
    pub(crate) fn begin_managed_proxy_dial(
        &self,
        expected: &OwnedManagedHttpProxy,
    ) -> Option<ManagedProxyDialGuard> {
        let guard = expected.dial_gate.try_acquire_read()?;
        if !expected.proxy_alive.load(Ordering::SeqCst) {
            return None;
        }
        if self.owned_http_proxy().as_ref() != Some(expected) {
            return None;
        }
        Some(guard)
    }
    /// Return the live local proxy `(host, port)` currently bound by the running
    /// managed child process (HTTP/mixed or SOCKS5). Returns `None` if no owned
    /// child is alive, or the running child has no local proxy inbound (e.g. bootstrap).
    pub(crate) fn running_local_proxy_endpoint(&self) -> Option<(String, u16)> {
        let mut process = self.process.lock().ok()?;
        match process.child.as_mut()?.try_wait() {
            Ok(None) => {}
            Ok(Some(_)) | Err(_) => {
                process.invalidate_managed_http_proxy();
                return None;
            }
        }
        if !process.proxy_alive.load(Ordering::SeqCst) {
            return None;
        }
        process.endpoint.as_ref()?;
        if let Some(endpoint) = process.managed_local_proxy.clone() {
            return Some(endpoint);
        }
        match process.managed_http_proxy.as_ref() {
            Some(super::LocalHttpProxyEndpoint::Http { host, port }) => Some((host.clone(), *port)),
            _ => None,
        }
    }

    /// Return the live HTTP-capable `(host, port)` currently bound by the running
    /// managed child process. Returns `None` for SOCKS5-only, bootstrap, or stopped.
    pub(crate) fn running_http_proxy_endpoint(&self) -> Option<(String, u16)> {
        match self.owned_http_proxy()?.endpoint {
            super::LocalHttpProxyEndpoint::Http { host, port } => Some((host, port)),
            _ => None,
        }
    }

    /// If `next_config` changes the managed HTTP proxy listening endpoint on this
    /// host's live owned child, close and drain the current `DialGate` BEFORE the
    /// `config.apply` IPC request is sent so no dial can hit the soon-to-be-released
    /// port while the apply is in flight.
    ///
    /// Returns `Some(SuspendedManagedHttpProxy)` when the gate was suspended and
    /// drained, allowing the caller to restore it ONLY on definite pre-apply rejection.
    pub(crate) fn suspend_managed_http_proxy_if_changing(
        &self,
        target_endpoint_path: Option<&str>,
        next_config: &serde_json::Value,
    ) -> Option<SuspendedManagedHttpProxy> {
        let next_endpoint = super::proxy_listener::http_endpoint(next_config);
        let (gate_to_drain, suspended_snapshot) = {
            let Ok(mut process) = self.process.lock() else {
                return None;
            };
            match process.child.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(None) => {}
                    Ok(Some(_)) | Err(_) => {
                        let old_gate = process.invalidate_and_take_dial_gate();
                        drop(process);
                        old_gate.close_and_drain();
                        return None;
                    }
                },
                None => return None,
            }
            let Some(owned_endpoint) = process.endpoint.as_ref() else {
                return None;
            };
            let owned_endpoint_path = owned_endpoint.path.clone();
            if let Some(target_path) = target_endpoint_path {
                if !endpoint_paths_match(&owned_endpoint_path, target_path) {
                    return None;
                }
            }
            if process.managed_http_proxy.as_ref() == Some(&next_endpoint) {
                return None;
            }
            let instance_id = process.core_instance_id.clone();
            let (old_gate, prev_http, prev_local) = process.suspend_managed_http_proxy_for_apply();
            let snapshot = prev_http.map(|previous_http_proxy| SuspendedManagedHttpProxy {
                endpoint_path: owned_endpoint_path,
                core_instance_id: instance_id,
                previous_http_proxy,
                previous_local_proxy: prev_local,
            });
            (Some(old_gate), snapshot)
        };
        if let Some(old_gate) = gate_to_drain {
            old_gate.close_and_drain();
            return suspended_snapshot;
        }
        None
    }

    pub(crate) fn pre_invalidate_managed_http_proxy_if_changing(
        &self,
        target_endpoint_path: Option<&str>,
        next_config: &serde_json::Value,
    ) -> bool {
        self.suspend_managed_http_proxy_if_changing(target_endpoint_path, next_config)
            .is_some()
    }

    /// Restore a previously suspended managed HTTP proxy ONLY when the live apply
    /// failed with a definite pre-apply rejection (proving the owned kernel is still
    /// running on the previous port). Unknown/uncertain failures MUST NOT call this.
    pub(crate) fn restore_suspended_managed_http_proxy(
        &self,
        suspended: Option<SuspendedManagedHttpProxy>,
        error: &AppError,
    ) -> bool {
        if !is_definite_pre_apply_rejection(error) {
            return false;
        }
        let Some(suspended) = suspended else {
            return false;
        };
        let Ok(mut process) = self.process.lock() else {
            return false;
        };
        match process.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => {}
                Ok(Some(_)) | Err(_) => {
                    let old_gate = process.invalidate_and_take_dial_gate();
                    drop(process);
                    old_gate.close_and_drain();
                    return false;
                }
            },
            None => return false,
        }
        let Some(owned_endpoint) = process.endpoint.as_ref() else {
            return false;
        };
        if !endpoint_paths_match(&owned_endpoint.path, &suspended.endpoint_path) {
            return false;
        }
        if process.core_instance_id != suspended.core_instance_id {
            return false;
        }
        if process.managed_http_proxy.is_some() {
            return false;
        }
        process.record_active_managed_http_proxy(suspended.previous_http_proxy);
        process.managed_local_proxy = suspended.previous_local_proxy;
        process.proxy_alive = Arc::new(AtomicBool::new(true));
        process.dial_gate = DialGate::new_open();
        true
    }
    /// Record the confirmed local HTTP proxy listener ONLY when the `config.apply`
    /// receipt binds the exact currently running managed child instance (matching
    /// live child, owned IPC endpoint path, `core_instance_id` when known, and
    /// `pid` when supplied). Never mutates `managed_http_proxy` for applies sent
    /// to an external or mismatched IPC endpoint.
    pub(crate) fn update_managed_http_proxy_for_endpoint(
        &self,
        applied_endpoint_path: &str,
        applied_core_instance_id: Option<&str>,
        applied_pid: Option<u32>,
        config: &serde_json::Value,
    ) -> bool {
        let (updated, old_gate_to_drain) = {
            let Ok(mut process) = self.process.lock() else {
                return false;
            };
            let child_pid = match process.child.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(None) => child.id(),
                    Ok(Some(_)) | Err(_) => {
                        let old_gate = process.invalidate_and_take_dial_gate();
                        drop(process);
                        old_gate.close_and_drain();
                        return false;
                    }
                },
                None => {
                    let old_gate = process.invalidate_and_take_dial_gate();
                    drop(process);
                    old_gate.close_and_drain();
                    return false;
                }
            };
            let Some(owned_endpoint) = process.endpoint.as_ref() else {
                let old_gate = process.invalidate_and_take_dial_gate();
                drop(process);
                old_gate.close_and_drain();
                return false;
            };
            if !endpoint_paths_match(&owned_endpoint.path, applied_endpoint_path) {
                return false;
            }
            if let Some(expected_pid) = applied_pid {
                if child_pid != expected_pid {
                    return false;
                }
            }
            if let Some(owned_instance_id) = process.core_instance_id.as_deref() {
                if applied_core_instance_id.map(str::trim) != Some(owned_instance_id) {
                    return false;
                }
            }
            let next_endpoint = super::proxy_listener::http_endpoint(config);
            let next_local = super::proxy_listener::local_endpoint(config);
            let old_gate = if process.managed_http_proxy.as_ref() != Some(&next_endpoint) {
                // Invalidate and rotate the dial gate for any in-flight dialers bound to the old port.
                process.proxy_alive.store(false, Ordering::SeqCst);
                process.proxy_alive = Arc::new(AtomicBool::new(true));
                let previous = std::mem::replace(&mut process.dial_gate, DialGate::new_open());
                previous.close_nonblocking();
                Some(previous)
            } else {
                None
            };
            process.record_active_managed_http_proxy(next_endpoint);
            process.managed_local_proxy = next_local;
            (true, old_gate)
        };
        if let Some(old_gate) = old_gate_to_drain {
            old_gate.close_and_drain();
        }
        updated
    }
    #[cfg(all(test, unix))]
    pub(crate) fn install_test_managed_http_proxy(
        &self,
        endpoint_path: &str,
        core_instance_id: &str,
        host: &str,
        port: u16,
    ) {
        use std::process::{Command, Stdio};
        let child = Command::new("sh")
            .args(["-c", "read line"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut process = self.process.lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(crate::models::core::CoreEndpoint {
            transport: "unix-socket".into(),
            path: endpoint_path.into(),
        });
        process.core_instance_id = Some(core_instance_id.into());
        process.record_active_managed_http_proxy(super::LocalHttpProxyEndpoint::Http {
            host: host.into(),
            port,
        });
        process.managed_local_proxy = Some((host.into(), port));
        process.proxy_alive = Arc::new(AtomicBool::new(true));
        process.dial_gate = DialGate::new_open();
    }

    #[cfg(all(test, unix))]
    pub(crate) fn stop_test_managed_child(&self) {
        let mut process = self.process.lock().unwrap();
        if let Some(child) = process.child.as_mut() {
            child.stdin.take();
            let _ = child.wait();
        }
    }

    #[cfg(all(test, unix, not(any(target_os = "android", target_os = "ios"))))]
    pub(crate) fn fail_test_stop_wait(state: &crate::state::app_state::AppState) {
        assert!(state
            .runtime_host()
            .run("stop", false, || {
                super::stop::stop_with_wait(None, state, true, None, |_, _| {
                    Err(std::io::ErrorKind::TimedOut.into())
                })
            })
            .is_err());
    }

    /// Configuration admission is stricter than the read-only UI projection.
    /// In particular, wait failure retains the child and cleanup failure can
    /// leave an Exited projection. Neither authorizes an offline commit.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn configuration_state(&self) -> AppResult<CoreProcessState> {
        let process = self
            .process
            .lock()
            .map_err(|_| AppError::internal("managed process state lock poisoned"))?;
        let state = &process.status.state;
        match state {
            CoreProcessState::Running | CoreProcessState::Starting => Ok(state.clone()),
            CoreProcessState::NotStarted | CoreProcessState::Exited
                if !process.stop_incomplete
                    && process.child.is_none()
                    && process.status.pid.is_none()
                    && process.endpoint.is_none() =>
            {
                Ok(state.clone())
            }
            _ => Err(AppError::conflict(
                "proxy_config",
                "selection",
                "请先确认内核已停止并完成清理",
            )),
        }
    }

    pub(crate) fn process_status(&self) -> AppResult<CoreProcessStatus> {
        self.process
            .lock()
            .map(|process| process.status.clone())
            .map_err(|_| AppError::internal("managed process state lock poisoned"))
    }
    pub(crate) fn try_process_status(&self) -> Option<CoreProcessStatus> {
        self.process
            .try_lock()
            .ok()
            .map(|process| process.status.clone())
    }
    pub(crate) fn proxy_intent_revision(&self) -> u64 {
        self.proxy_intent_revision.load(Ordering::SeqCst)
    }

    pub(crate) fn revise_proxy_intent(&self) {
        self.proxy_intent_revision.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn tun_disable_revision(&self) -> u64 {
        self.tun_disable_revision.load(Ordering::SeqCst)
    }

    pub(crate) fn cancel_tun_restore(&self) {
        self.tun_disable_revision.fetch_add(1, Ordering::SeqCst);
        self.remember_tun_state(false);
    }

    pub(crate) fn remember_tun_state(&self, enabled: bool) {
        if let Ok(mut process) = self.process.lock() {
            process.legacy_tun_enabled = enabled;
        }
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    pub(crate) fn advance_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }
    /// A fresh host, an empty PID or a disconnected proxy alone is not a
    /// stop receipt. Exclude the watchdog and transitions through the CAS.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn with_confirmed_stop(
        &self,
        action: impl FnOnce() -> AppResult<()>,
    ) -> AppResult<()> {
        let uncertain = || AppError {
            code: "config_apply_uncertain",
            message: "请先确认内核已停止".into(),
            details: None,
        };
        let _transition = self.transition.try_lock().map_err(|_| uncertain())?;
        let snapshot = self.snapshot();
        let process = self.process.lock().map_err(|_| uncertain())?;
        if snapshot.desired_running
            || process.clean_stop_generation != Some(snapshot.generation)
            || process.reaped_generation != Some(snapshot.generation)
            || process.child.is_some()
            || process.status.pid.is_some()
            || process.endpoint.is_some()
            || process.status.state != CoreProcessState::Exited
        {
            return Err(uncertain());
        }
        drop(process);
        action()
    }

    pub(crate) fn snapshot(&self) -> HostSnapshot {
        let mut snapshot = self
            .diagnostics
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        snapshot.generation = self.generation();
        snapshot
    }
    pub(super) fn run<T>(
        &self,
        name: &str,
        desired: bool,
        action: impl FnOnce() -> AppResult<T>,
    ) -> AppResult<T> {
        let guard = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let mut operation = self.begin(guard, name, Some(desired));
        let result = action();
        operation.finish(&result);
        result
    }
    pub(super) fn monitor_operation(&self, generation: u64) -> Option<Operation<'_>> {
        let guard = self.transition.try_lock().ok()?;
        if self.generation() != generation || !self.snapshot().desired_running {
            return None;
        }
        Some(self.begin(guard, "monitor", None))
    }
    /// Blocking lifecycle acquisition for one-shot crash-recovery steps so a
    /// momentary transition lock cannot silently skip proxy or TUN restoration.
    pub(super) fn recovery_operation(&self, generation: u64) -> Option<Operation<'_>> {
        let guard = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        if self.generation() != generation || !self.snapshot().desired_running {
            return None;
        }
        Some(self.begin(guard, "recovery", None))
    }
    fn begin<'a>(
        &'a self,
        guard: MutexGuard<'a, ()>,
        name: &str,
        desired: Option<bool>,
    ) -> Operation<'a> {
        let mut diagnostic = self.diagnostics.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(desired) = desired {
            diagnostic.desired_running = desired;
        }
        diagnostic.operation = Some(name.into());
        Operation {
            host: self,
            _guard: guard,
            finished: false,
        }
    }
    pub(crate) fn record_error(&self, error: impl Into<String>) {
        self.diagnostics
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_error = Some(error.into());
    }
}

pub(super) struct Operation<'a> {
    host: &'a Host,
    _guard: MutexGuard<'a, ()>,
    finished: bool,
}
impl Operation<'_> {
    pub(super) fn finish<T>(&mut self, result: &Result<T, AppError>) {
        if let Err(error) = result {
            self.host.record_error(error.message.clone());
        }
        self.finished = true;
    }
}
impl Drop for Operation<'_> {
    fn drop(&mut self) {
        let mut diagnostic = self
            .host
            .diagnostics
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        diagnostic.operation = None;
        if !self.finished && std::thread::panicking() {
            diagnostic.last_error = Some("runtime operation panicked".into());
        }
    }
}

fn normalize_proxy_host(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

fn is_loopback_or_wildcard_host(normalized_host: &str) -> bool {
    if matches!(normalized_host, "localhost" | "0.0.0.0" | "::" | "::1") {
        return true;
    }
    normalized_host
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

fn endpoint_paths_match(owned: &str, applied: &str) -> bool {
    let owned = owned.trim();
    let applied = applied.trim();
    if owned.is_empty() || applied.is_empty() {
        return false;
    }
    if owned.starts_with(r"\\.\pipe\") || applied.starts_with(r"\\.\pipe\") {
        return owned.eq_ignore_ascii_case(applied);
    }
    if owned == applied {
        return true;
    }
    let owned_path = std::path::Path::new(owned);
    let applied_path = std::path::Path::new(applied);
    if let (Ok(owned_canon), Ok(applied_canon)) = (
        std::fs::canonicalize(owned_path),
        std::fs::canonicalize(applied_path),
    ) {
        return owned_canon == applied_canon;
    }
    if let (Some(owned_parent), Some(owned_name), Some(applied_parent), Some(applied_name)) = (
        owned_path.parent(),
        owned_path.file_name(),
        applied_path.parent(),
        applied_path.file_name(),
    ) {
        if owned_name == applied_name {
            if let (Ok(a), Ok(b)) = (
                std::fs::canonicalize(owned_parent),
                std::fs::canonicalize(applied_parent),
            ) {
                return a == b;
            }
        }
    }
    owned_path.components().collect::<std::path::PathBuf>()
        == applied_path.components().collect::<std::path::PathBuf>()
}

#[cfg(test)]
#[path = "owner_tests.rs"]
mod tests;
