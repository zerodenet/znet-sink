use crate::{
    control::{Operation, Request},
    ControlHandle, Error, Identity, Phase, RuntimeConfig, SocketProtector, Status,
};
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::os::fd::OwnedFd;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};
use zero_api::{CommandService, QueryService};
use zero_engine::EngineHandle;
use zero_proxy::{Proxy, ProxyHandle};

// Full-feature Zero config/protocol paths need an explicit native stack budget;
// production ownership must not depend on test-harness RUST_MIN_STACK.
const NATIVE_STACK_BYTES: usize = 16 * 1024 * 1024;
const READY_WAIT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONCURRENT_DIAGNOSTIC_COMMANDS: usize = 24;
const MAX_QUEUED_DIAGNOSTIC_COMMANDS: usize = 48; // Includes running commands.

/// Explicit external TUN lifecycle state so an unconfirmed `stop_tun` fault never
/// drops the host's knowledge of the active TUN controller before retirement is
/// positively confirmed.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExternalTunState {
    Detached = 0,
    Attached = 1,
    Detaching = 2,
}

impl ExternalTunState {
    fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Attached,
            2 => Self::Detaching,
            _ => Self::Detached,
        }
    }
}

/// Drive one retryable external-TUN detach transition (`Attached -> Detaching -> Detached`).
///
/// - Never transitions to `Detached` before `stop_tun` confirms `Ok(())`.
/// - If `stop_tun` fails, remains `Detaching` and keeps `protected_egress` pinned so a
///   retry still drives the original TUN controller.
/// - Restores the non-TUN protector (if present) only after confirmed close.
pub(crate) async fn drive_external_tun_detach<FStop, FutStop, FClear, EStop, EClear>(
    tun_state: &AtomicU8,
    protected_egress: &AtomicBool,
    stop_tun: FStop,
    restore_protector: FClear,
) -> Result<(), &'static str>
where
    FStop: FnOnce() -> FutStop,
    FutStop: std::future::Future<Output = Result<(), EStop>>,
    FClear: FnOnce() -> Result<bool, EClear>,
{
    let current = ExternalTunState::from_u8(tun_state.load(Ordering::Acquire));
    if current != ExternalTunState::Detached {
        tun_state.store(ExternalTunState::Detaching as u8, Ordering::Release);
        if stop_tun().await.is_err() {
            // Retain `Detaching` and protector pin so retry still reaches the original TUN controller.
            return Err(ERR_RUNTIME_TUN_STOP_FAILED);
        }
        tun_state.store(ExternalTunState::Detached as u8, Ordering::Release);
    }
    if protected_egress.load(Ordering::Acquire) {
        let restored = restore_protector().map_err(|_| ERR_RUNTIME_TUN_STOP_FAILED)?;
        protected_egress.store(restored, Ordering::Release);
    }
    Ok(())
}

fn mutates_host_config_revision(command: &zero_api::CommandRequest) -> bool {
    matches!(
        command,
        zero_api::CommandRequest::ConfigApply(_)
            | zero_api::CommandRequest::ConfigApplyRuntime(_)
            | zero_api::CommandRequest::PolicySelect(_)
            | zero_api::CommandRequest::ModeSet(_)
    )
}

fn is_concurrent_diagnostic_command(command: &zero_api::CommandRequest) -> bool {
    matches!(
        command,
        zero_api::CommandRequest::DiagnosticsProbeOutbound(_)
            | zero_api::CommandRequest::DiagnosticsProbeTarget(_)
            | zero_api::CommandRequest::DiagnosticsDnsLookup(_)
            | zero_api::CommandRequest::DiagnosticsDnsCache(_)
            | zero_api::CommandRequest::DiagnosticsFakeipLookup(_)
            | zero_api::CommandRequest::DiagnosticsTraceRoute(_)
    )
}

const ERR_RUNTIME_EXECUTOR_UNAVAILABLE: &str = "runtime_executor_unavailable";
const ERR_RUNTIME_PANICKED: &str = "runtime_panicked";
const ERR_RUNTIME_CONFIG_INVALID: &str = "runtime_config_invalid";
const ERR_RUNTIME_FEATURE_DISABLED: &str = "runtime_feature_disabled";
const ERR_RUNTIME_SYSTEM_DNS_DISALLOWED: &str = "runtime_system_dns_disallowed";
const ERR_RUNTIME_PROTECTOR_FAILED: &str = "runtime_protector_failed";
const ERR_RUNTIME_START_FAILED: &str = "runtime_start_failed";
#[cfg(any(target_os = "linux", target_os = "android"))]
const ERR_RUNTIME_TUN_FAILED: &str = "runtime_tun_failed";
const ERR_RUNTIME_TUN_STOP_FAILED: &str = "runtime_tun_stop_failed";
const ERR_RUNTIME_STOP_FAILED: &str = "runtime_stop_failed";

#[cfg(any(target_os = "linux", target_os = "android"))]
pub struct ExternalTunSpec {
    pub fd: OwnedFd,
    pub addr: String,
    pub mask: String,
    pub secondary_addr: Option<String>,
    pub mtu: u16,
    pub tag: String,
    pub dual_stack: bool,
    pub dns_hijack: bool,
}

#[derive(Default)]
pub struct StartOptions {
    pub protector: Option<Arc<dyn SocketProtector>>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub external_tun: Option<ExternalTunSpec>,
    /// When `true`, any desktop `runtime.tun` section is cleared instead of
    /// failing with `NativeTunAdapterUnavailable`, because the mobile host
    /// supplies an external platform TUN descriptor.
    pub strip_desktop_tun: bool,
    /// When `true`, wait for `RunningProxy::wait_ready` before resolving start.
    pub wait_ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeEvidenceSnapshot {
    pub phase: Phase,
    pub identity: Option<Identity>,
    pub proxy_running: bool,
    pub external_tun_attached: bool,
    pub protected_egress: bool,
    pub dns_hijack: bool,
    pub dns_confirmed: bool,
    pub network_generation: u64,
    pub last_error: Option<String>,
    /// Closed-set startup failure stage token. Never carries raw error text.
    pub failure_stage: Option<&'static str>,
    /// Milliseconds from RuntimeOwner creation to the recorded failure stage.
    pub failure_stage_ms: Option<u64>,
}

/// Only these fixed tokens may cross the native/host boundary as a failure stage.
pub const RUNTIME_FAILURE_STAGES: &[&str] = &[
    "executor_unavailable",
    "system_dns_disallowed",
    "proxy_new",
    "protector",
    "wait_ready_timeout",
    "wait_ready_failed",
    "tun_attach",
    "runtime_panicked",
    "start_verified",
    "start_verified_proxy",
    "start_verified_tun",
    "bridge_timeout",
    "native_start_exception",
    "invalid_start_receipt",
];

/// Closed-set failure evidence carried alongside an Android start error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeFailureEvidence {
    pub stage: Option<&'static str>,
    pub stage_ms: Option<u64>,
}

#[cfg(target_os = "android")]
impl RuntimeFailureEvidence {
    pub(crate) fn from_shared(shared: Arc<Shared>) -> Self {
        let recorded = shared.failure_stage.lock().ok().and_then(|guard| *guard);
        Self {
            stage: recorded.map(|(stage, _)| stage),
            stage_ms: recorded.map(|(_, ms)| ms),
        }
    }
}

#[cfg(test)]
struct DiagnosticGate {
    entered: tokio::sync::Semaphore,
    release: tokio::sync::Semaphore,
}

pub(crate) struct Shared {
    #[cfg(test)]
    diagnostic_gate: std::sync::OnceLock<Arc<DiagnosticGate>>,
    pub(crate) status: watch::Sender<Status>,
    stop: watch::Sender<bool>,
    config_revision: AtomicU64,
    external_tun_state: AtomicU8,
    protected_egress: AtomicBool,
    dns_hijack: AtomicBool,
    dns_confirmed: AtomicBool,
    network_generation: AtomicU64,
    fetch_port: std::sync::atomic::AtomicU16,
    last_error: Mutex<Option<String>>,
    started: Instant,
    failure_stage: Mutex<Option<(&'static str, u64)>>,
}

impl Shared {
    pub(crate) fn external_tun_state(&self) -> ExternalTunState {
        ExternalTunState::from_u8(self.external_tun_state.load(Ordering::Acquire))
    }

    pub(crate) fn evidence_snapshot(&self) -> RuntimeEvidenceSnapshot {
        let status = self.status.borrow().clone();
        let proxy_running = status.phase == Phase::Spawned;
        RuntimeEvidenceSnapshot {
            phase: status.phase,
            identity: status.identity,
            proxy_running,
            external_tun_attached: proxy_running
                && self.external_tun_state() != ExternalTunState::Detached,
            protected_egress: proxy_running && self.protected_egress.load(Ordering::Acquire),
            dns_hijack: proxy_running && self.dns_hijack.load(Ordering::Acquire),
            dns_confirmed: proxy_running && self.dns_confirmed.load(Ordering::Acquire),
            network_generation: self.network_generation.load(Ordering::Acquire),
            last_error: self.last_error.lock().ok().and_then(|guard| guard.clone()),
            failure_stage: self
                .failure_stage
                .lock()
                .ok()
                .and_then(|guard| guard.map(|(stage, _)| stage)),
            failure_stage_ms: self
                .failure_stage
                .lock()
                .ok()
                .and_then(|guard| guard.map(|(_, ms)| ms)),
        }
    }

    fn set_last_error(&self, detail: Option<String>) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = detail;
        }
    }

    fn mark_failure_stage(&self, stage: &'static str) {
        debug_assert!(RUNTIME_FAILURE_STAGES.contains(&stage));
        if let Ok(mut guard) = self.failure_stage.lock() {
            if guard.is_none() {
                *guard = Some((
                    stage,
                    u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
                ));
            }
        }
    }
}

/// Host lifetime owner. No executor or RunningProxy lives in a UI handle.
/// Dropping the owner requests graceful shutdown; use shutdown().await for a
/// confirmed receipt. Dropping only UI handles never requests shutdown.
pub struct RuntimeOwner {
    shared: Arc<Shared>,
    requests: mpsc::Sender<Request>,
    thread: Option<thread::JoinHandle<()>>,
}

impl RuntimeOwner {
    pub async fn start(config: RuntimeConfig) -> Result<Self, Error> {
        Self::start_with_options(config, StartOptions::default()).await
    }

    pub async fn start_with_options(
        config: RuntimeConfig,
        options: StartOptions,
    ) -> Result<Self, Error> {
        Self::start_with_options_with_executor(config, options, None, build_owner_executor)
            .await
            .map_err(|(error, _)| error)
    }

    #[cfg(target_os = "android")]
    pub(crate) async fn start_android(
        config: RuntimeConfig,
        options: StartOptions,
        detached_protector: Arc<dyn SocketProtector>,
    ) -> Result<Self, Error> {
        Self::start_android_with_stage(config, options, detached_protector)
            .await
            .map_err(|(error, _)| error)
    }

    /// Android start that preserves the closed-set failure stage on error so a
    /// receipt can distinguish wait_ready timeout, explicit startup failure and
    /// post-start verification failure without exposing core error text.
    #[cfg(target_os = "android")]
    pub(crate) async fn start_android_with_stage(
        config: RuntimeConfig,
        options: StartOptions,
        detached_protector: Arc<dyn SocketProtector>,
    ) -> Result<Self, (Error, Option<RuntimeFailureEvidence>)> {
        Self::start_with_options_with_executor(
            config,
            options,
            Some(detached_protector),
            build_owner_executor,
        )
        .await
        .map_err(|(error, shared)| (error, shared.map(RuntimeFailureEvidence::from_shared)))
    }

    async fn start_with_options_with_executor<F>(
        mut config: RuntimeConfig,
        options: StartOptions,
        detached_protector: Option<Arc<dyn SocketProtector>>,
        build_executor: F,
    ) -> Result<Self, (Error, Option<Arc<Shared>>)>
    where
        F: FnOnce() -> std::io::Result<tokio::runtime::Runtime> + Send + 'static,
    {
        if config.runtime.tun.is_some() {
            if options.strip_desktop_tun {
                config.runtime.tun = None;
            } else {
                drop(options);
                return Err((Error::NativeTunAdapterUnavailable, None));
            }
        }
        let protector_active = options.protector.is_some();
        if protector_active && config_uses_system_dns(&config) {
            drop(options);
            return Err((Error::SystemDnsDisallowed, None));
        }
        let dns_configured = has_explicit_protected_dns(&config, protector_active);
        let (status, _) = watch::channel(Status {
            phase: Phase::Starting,
            identity: None,
            issue: None,
        });
        let (stop, stop_rx) = watch::channel(false);
        let shared = Arc::new(Shared {
            #[cfg(test)]
            diagnostic_gate: Default::default(),
            status,
            stop,
            config_revision: AtomicU64::new(1),
            external_tun_state: AtomicU8::new(ExternalTunState::Detached as u8),
            protected_egress: AtomicBool::new(false),
            dns_hijack: AtomicBool::new(false),
            dns_confirmed: AtomicBool::new(false),
            network_generation: AtomicU64::new(0),
            fetch_port: std::sync::atomic::AtomicU16::new(0),
            last_error: Mutex::new(None),
            started: Instant::now(),
            failure_stage: Mutex::new(None),
        });
        let (requests, receive) = mpsc::channel(64);
        let (startup, started) = oneshot::channel();
        let background = shared.clone();
        let thread = thread::Builder::new()
            .name("znet-proxy-owner".into())
            .stack_size(NATIVE_STACK_BYTES)
            .spawn(move || {
                let executor = match build_executor() {
                    Ok(executor) => executor,
                    Err(_) => {
                        // Release external TUN OwnedFd and SocketProtector BEFORE publishing
                        // Phase::Failed or waking the caller with Err(ExecutorUnavailable).
                        drop(options);
                        drop(detached_protector);
                        drop(config);
                        background.set_last_error(Some(ERR_RUNTIME_EXECUTOR_UNAVAILABLE.into()));
                        background.mark_failure_stage("executor_unavailable");
                        publish(
                            &background,
                            Phase::Failed,
                            None,
                            Some(Error::ExecutorUnavailable),
                        );
                        let _ = startup.send(Err(Error::ExecutorUnavailable));
                        return;
                    }
                };
                // Hold the startup oneshot outside `catch_unwind` and `executor`
                // so startup `Err` (or panic) is ONLY delivered AFTER `running`,
                // TUN, protector cleanup, and `drop(executor)` have fully finished.
                let startup_slot = Arc::new(Mutex::new(Some(startup)));
                let startup_for_run = Arc::clone(&startup_slot);
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    executor.block_on(run(
                        config,
                        dns_configured,
                        options,
                        detached_protector,
                        background.clone(),
                        receive,
                        stop_rx,
                        startup_for_run,
                    ))
                }));
                // Tokio shutdown_timeout cannot confirm completion of leaked
                // blocking tasks. Drop on this owner thread and publish Stopped
                // / Failed (and send any startup Err) only after actual disposal.
                drop(executor);
                purge_allocator_memory(true);
                match outcome {
                    Ok(Ok(identity)) => publish(&background, Phase::Stopped, Some(identity), None),
                    Ok(Err(error)) => {
                        let identity = background.status.borrow().identity.clone();
                        publish(&background, Phase::Failed, identity, Some(error.clone()));
                        if let Some(tx) = startup_slot
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .take()
                        {
                            let _ = tx.send(Err(error));
                        }
                    }
                    Err(_) => {
                        background.set_last_error(Some(ERR_RUNTIME_PANICKED.into()));
                        background.mark_failure_stage("runtime_panicked");
                        let identity = background.status.borrow().identity.clone();
                        publish(
                            &background,
                            Phase::Failed,
                            identity,
                            Some(Error::CoreFailure),
                        );
                        if let Some(tx) = startup_slot
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .take()
                        {
                            let _ = tx.send(Err(Error::CoreFailure));
                        }
                    }
                }
            })
            .map_err(|_| (Error::ExecutorUnavailable, None))?;
        // The owner is constructed before waiting: cancellation of start
        // drops it and still requests cleanup of a proxy that may have spawned.
        let owner = Self {
            shared: shared.clone(),
            requests,
            thread: Some(thread),
        };
        match started
            .await
            .map_err(|_| (Error::ResultUnknown, Some(shared.clone())))?
        {
            Ok(()) => Ok(owner),
            Err(error) => Err((error, Some(shared))),
        }
    }

    pub fn control(&self) -> ControlHandle {
        ControlHandle {
            shared: self.shared.clone(),
            requests: self.requests.clone(),
        }
    }

    pub fn status(&self) -> Status {
        self.shared.status.borrow().clone()
    }

    pub fn evidence(&self) -> RuntimeEvidenceSnapshot {
        self.shared.evidence_snapshot()
    }

    pub(crate) fn fetch_port(&self) -> Option<u16> {
        let port = self.shared.fetch_port.load(Ordering::Acquire);
        (port != 0).then_some(port)
    }

    pub async fn notify_network_changed(&self) -> Result<u64, Error> {
        self.control().notify_network_changed().await
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub async fn attach_external_tun(
        &self,
        protector: Arc<dyn SocketProtector>,
        external_tun: ExternalTunSpec,
    ) -> Result<RuntimeEvidenceSnapshot, Error> {
        self.control()
            .attach_external_tun(protector, external_tun)
            .await
    }

    pub async fn detach_external_tun(&self) -> Result<RuntimeEvidenceSnapshot, Error> {
        self.control().detach_external_tun().await
    }

    pub async fn shutdown(&mut self) -> Result<Status, Error> {
        let mut status = self.shared.status.subscribe();
        if matches!(status.borrow().phase, Phase::Starting | Phase::Spawned) {
            self.shared
                .status
                .send_modify(|status| status.phase = Phase::Stopping);
            self.shared.stop.send_replace(true);
        }
        loop {
            let snapshot = status.borrow().clone();
            match snapshot.phase {
                Phase::Stopped => return Ok(snapshot),
                Phase::Failed => return Err(snapshot.issue.unwrap_or(Error::CoreFailure)),
                _ => status.changed().await.map_err(|_| Error::ResultUnknown)?,
            }
        }
    }

    /// Android may reuse the proxy-only slot after an engine shutdown error
    /// only if the owner thread has actually disposed its executor and no
    /// external TUN was left attached or detaching. Do not infer this from a
    /// failed snapshot's `external_tun_attached`, which is false outside Spawned.
    #[cfg(any(target_os = "android", test))]
    pub(crate) async fn shutdown_android(&mut self) -> Result<Status, Error> {
        let result = self.shutdown().await;
        if !matches!(result, Err(Error::CoreFailure))
            || self.shared.external_tun_state() != ExternalTunState::Detached
            || self.evidence().last_error.as_deref() != Some(ERR_RUNTIME_STOP_FAILED)
        {
            return result;
        }
        let Some(thread) = self.thread.take() else {
            return result;
        };
        if !matches!(
            tokio::task::spawn_blocking(move || thread.join()).await,
            Ok(Ok(()))
        ) {
            return result;
        }
        let mut status = self.status();
        status.phase = Phase::Stopped;
        status.issue = None;
        Ok(status)
    }
}

impl Drop for RuntimeOwner {
    fn drop(&mut self) {
        if matches!(self.status().phase, Phase::Starting | Phase::Spawned) {
            self.shared
                .status
                .send_modify(|status| status.phase = Phase::Stopping);
            self.shared.stop.send_replace(true);
        }
        // The thread owns the real shutdown future even if a caller times out.
        // Detaching the JoinHandle does not abort it or claim completion.
        self.thread.take();
    }
}

fn build_owner_executor() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("znet-proxy-io")
        .thread_stack_size(NATIVE_STACK_BYTES)
        .enable_all()
        .build()
}

/// Ask Android Bionic/Scudo to return unused dirty heap pages to the OS via
/// `mallopt(M_PURGE_ALL / M_PURGE)`. Resolved via `dlsym(RTLD_DEFAULT, "mallopt")`
/// so linking stays compatible with Android API 24+ while activating on API 26+.
/// No-op on non-Android platforms.
pub(crate) fn purge_allocator_memory(aggressive: bool) {
    #[cfg(target_os = "android")]
    {
        use std::ffi::{c_char, c_int, c_void};
        use std::sync::OnceLock;

        type MalloptFn = unsafe extern "C" fn(c_int, c_int) -> c_int;
        const M_PURGE: c_int = -101;
        const M_PURGE_ALL: c_int = -104;
        // Android Bionic dlfcn.h: RTLD_DEFAULT is NULL on LP64, (void*)-1 on LP32.
        #[cfg(target_pointer_width = "64")]
        const RTLD_DEFAULT: *mut c_void = std::ptr::null_mut();
        #[cfg(target_pointer_width = "32")]
        const RTLD_DEFAULT: *mut c_void = usize::MAX as *mut c_void;

        extern "C" {
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }

        static MALLOPT: OnceLock<Option<MalloptFn>> = OnceLock::new();
        let func = *MALLOPT.get_or_init(|| {
            // SAFETY: null-terminated ASCII symbol name passed to standard POSIX dlsym.
            let ptr = unsafe { dlsym(RTLD_DEFAULT, c"mallopt".as_ptr()) };
            if ptr.is_null() {
                None
            } else {
                // SAFETY: Android Bionic's `mallopt` has signature `extern "C" fn(c_int, c_int) -> c_int`.
                Some(unsafe { std::mem::transmute::<*mut c_void, MalloptFn>(ptr) })
            }
        });
        if let Some(mallopt) = func {
            // SAFETY: M_PURGE_ALL (-104) and M_PURGE (-101) ignore the second argument and
            // safely return 0 if unsupported by the active allocator/API level.
            unsafe {
                if !aggressive || mallopt(M_PURGE_ALL, 0) == 0 {
                    let _ = mallopt(M_PURGE, 0);
                }
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = aggressive;
}

fn config_uses_system_dns(config: &RuntimeConfig) -> bool {
    config
        .runtime
        .dns
        .as_ref()
        .is_some_and(|dns| dns.uses_system_dns())
}

fn raw_json_uses_system_dns(config: &serde_json::Value) -> bool {
    config
        .pointer("/runtime/dns/servers")
        .and_then(serde_json::Value::as_object)
        .is_some_and(|servers| {
            servers.values().any(|server| {
                server
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("system"))
            })
        })
}

fn has_explicit_protected_dns(config: &RuntimeConfig, protector_active: bool) -> bool {
    let Some(dns) = config.runtime.dns.as_ref() else {
        return false;
    };
    if dns.servers.is_empty() {
        return false;
    }
    if protector_active && dns.uses_system_dns() {
        return false;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn evaluate_runtime_dns_confirmation(
    dns_configured: bool,
    caps_dns_ready: bool,
    hijack_blocked: bool,
    tun_running: bool,
    tun_healthy: bool,
    tun_dns_hijack: bool,
    has_address_family_policy: bool,
    requested_tun_dns_hijack: Option<bool>,
) -> (bool, bool) {
    let actual_hijack = tun_running && tun_healthy && tun_dns_hijack;
    if !dns_configured || !caps_dns_ready || !has_address_family_policy {
        return (actual_hijack, false);
    }
    match requested_tun_dns_hijack {
        Some(true) => {
            if !hijack_blocked && actual_hijack {
                (true, true)
            } else {
                (actual_hijack, false)
            }
        }
        Some(false) => {
            if tun_running && tun_healthy && !tun_dns_hijack {
                (false, true)
            } else {
                (actual_hijack, false)
            }
        }
        None => {
            if !hijack_blocked {
                (actual_hijack, true)
            } else {
                (actual_hijack, false)
            }
        }
    }
}

fn confirm_runtime_dns(
    handle: &ProxyHandle,
    dns_configured: bool,
    requested_tun_dns_hijack: Option<bool>,
) -> (bool, bool) {
    let tun_snapshot =
        match handle.query(zero_api::QueryRequest::TunStatus(zero_api::TunStatusQuery)) {
            Ok(zero_api::QueryResponse::TunStatus(snapshot)) => snapshot,
            _ => return (false, false),
        };
    let (caps_dns_ready, hijack_blocked) =
        match handle.query(zero_api::QueryRequest::Capabilities(Default::default())) {
            Ok(zero_api::QueryResponse::Capabilities(caps)) => {
                let has_build = caps
                    .build_features
                    .iter()
                    .any(|feature| feature.eq_ignore_ascii_case("dns"));
                let has_runtime = caps.features.iter().any(|feature| {
                    feature.eq_ignore_ascii_case("dns_split_dispatch")
                        || feature.eq_ignore_ascii_case("tun_dns_hijack_udp_tcp")
                });
                let blocked = caps
                    .global_limitations
                    .iter()
                    .any(|lim| lim.eq_ignore_ascii_case("tun_dns_hijack_unavailable"));
                (has_build && has_runtime, blocked)
            }
            _ => (false, true),
        };
    evaluate_runtime_dns_confirmation(
        dns_configured,
        caps_dns_ready,
        hijack_blocked,
        tun_snapshot.running,
        tun_snapshot.healthy,
        tun_snapshot.dns_hijack,
        tun_snapshot.address_family_policy.is_some(),
        requested_tun_dns_hijack,
    )
}

fn summarize_shutdown_error(error: &zero_engine::EngineError) -> &'static str {
    use std::io::ErrorKind;
    match error {
        zero_engine::EngineError::Io(io_err) => match io_err.kind() {
            ErrorKind::TimedOut => "io_timed_out",
            ErrorKind::BrokenPipe => "io_broken_pipe",
            ErrorKind::ConnectionReset => "io_connection_reset",
            ErrorKind::NotFound => "io_not_found",
            ErrorKind::WouldBlock => "io_would_block",
            ErrorKind::PermissionDenied => "io_permission_denied",
            ErrorKind::InvalidInput => "io_invalid_input",
            ErrorKind::UnexpectedEof => "io_unexpected_eof",
            _ => "io_other",
        },
        zero_engine::EngineError::InboundTaskExited => "inbound_task_exited",
        zero_engine::EngineError::UrlTestTaskExited => "urltest_task_exited",
        zero_engine::EngineError::InvalidUrlTestGroup { .. } => "invalid_urltest_group",
        zero_engine::EngineError::CompiledFeatureDisabled { .. } => "compiled_feature_disabled",
        _ => "engine_error",
    }
}

fn publish(shared: &Shared, phase: Phase, identity: Option<Identity>, issue: Option<Error>) {
    shared.status.send_replace(Status {
        phase,
        identity,
        issue,
    });
}

type StartupSlot = Arc<Mutex<Option<oneshot::Sender<Result<(), Error>>>>>;

#[allow(clippy::too_many_arguments)]
async fn run(
    config: RuntimeConfig,
    mut dns_configured: bool,
    options: StartOptions,
    detached_protector: Option<Arc<dyn SocketProtector>>,
    shared: Arc<Shared>,
    mut receive: mpsc::Receiver<Request>,
    mut stop: watch::Receiver<bool>,
    startup_slot: StartupSlot,
) -> Result<Identity, Error> {
    let StartOptions {
        protector,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        external_tun,
        strip_desktop_tun: _,
        wait_ready,
    } = options;
    let mut protector_active = protector.is_some();

    if protector_active && config_uses_system_dns(&config) {
        drop(protector);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        drop(external_tun);
        shared.set_last_error(Some(ERR_RUNTIME_SYSTEM_DNS_DISALLOWED.into()));
        shared.mark_failure_stage("system_dns_disallowed");
        return Err(Error::SystemDnsDisallowed);
    }

    // Register compiled feature flags so `QueryRequest::Capabilities` reports
    // authentic `build_features` matching the embedded Zero Core build.
    zero_engine::register_build_features(crate::compiled_build_features());

    let proxy = match Proxy::new(config) {
        Ok(proxy) => proxy,
        Err(error) => {
            drop(protector);
            #[cfg(any(target_os = "linux", target_os = "android"))]
            drop(external_tun);
            let (issue, redacted) = if matches!(
                error,
                zero_engine::EngineError::CompiledFeatureDisabled { .. }
            ) {
                (Error::UncompiledProtocol, ERR_RUNTIME_FEATURE_DISABLED)
            } else {
                (Error::InvalidConfiguration, ERR_RUNTIME_CONFIG_INVALID)
            };
            shared.set_last_error(Some(redacted.into()));
            shared.mark_failure_stage("proxy_new");
            return Err(issue);
        }
    };
    let identity = Identity {
        core_instance_id: proxy.engine().core_instance_id().into(),
        config_revision: shared.config_revision.load(Ordering::Acquire),
    };
    let handle = ProxyHandle::new(EngineHandle::new(proxy.engine().clone()), proxy.clone());

    // Install SocketProtector strictly BEFORE spawning so zero outbound sockets
    // can ever be created unprotected during startup or probe initialization.
    if let Some(protector) = protector {
        if handle.set_socket_protector(Some(protector)).is_err() {
            #[cfg(any(target_os = "linux", target_os = "android"))]
            drop(external_tun);
            drop(handle);
            drop(proxy);
            shared.set_last_error(Some(ERR_RUNTIME_PROTECTOR_FAILED.into()));
            shared.mark_failure_stage("protector");
            return Err(Error::CoreFailure);
        }
        shared.protected_egress.store(true, Ordering::Release);
    }
    shared
        .network_generation
        .store(handle.network_generation(), Ordering::Release);

    // This is the real network runtime, retained until shutdown is awaited.
    let running = proxy.spawn();

    #[cfg(any(target_os = "linux", target_os = "android"))]
    let need_ready = wait_ready || external_tun.is_some();
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let need_ready = wait_ready;

    if need_ready {
        let deadline = tokio::time::Instant::now() + READY_WAIT_TIMEOUT;
        let ready_result = running.wait_ready(deadline).await;
        if let Err(ref ready_error) = ready_result {
            let timed_out = matches!(
                ready_error,
                zero_engine::EngineError::Io(io) if io.kind() == std::io::ErrorKind::TimedOut
            );
            shared.mark_failure_stage(if timed_out {
                "wait_ready_timeout"
            } else {
                "wait_ready_failed"
            });
        }
        if ready_result.is_err() {
            #[cfg(any(target_os = "linux", target_os = "android"))]
            drop(external_tun);
            let _ = running.shutdown().await;
            if shared.protected_egress.swap(false, Ordering::AcqRel) {
                let _ = handle.set_socket_protector(None);
            }
            drop(handle);
            drop(proxy);
            shared.set_last_error(Some(ERR_RUNTIME_START_FAILED.into()));
            return Err(Error::CoreFailure);
        }
        if let Some(address) = running.local_inbound_addr(crate::android_bridge::FETCH_INBOUND_TAG) {
            if address.ip() == std::net::Ipv4Addr::LOCALHOST {
                shared.fetch_port.store(address.port(), Ordering::Release);
            }
        }
    }

    #[allow(unused_mut)]
    let mut requested_tun_dns_hijack: Option<bool> = None;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if let Some(tun) = external_tun {
        let tun_dns_hijack = tun.dns_hijack;
        let interface = zero_proxy::TunInterfaceOptions {
            name: Some("tun0"),
            addr: &tun.addr,
            mask: &tun.mask,
            secondary_addr: tun.secondary_addr.as_deref(),
        };
        let tun_options = zero_proxy::TunRuntimeOptions {
            auto_route: false,
            include_cidrs: Vec::new(),
            exclude_cidrs: Vec::new(),
            dual_stack: tun.dual_stack,
            strict_route: false,
            dns_hijack: tun_dns_hijack,
        };
        if handle
            .start_tun_with_fd(tun.fd, interface, tun.mtu, &tun.tag, tun_options)
            .await
            .is_err()
        {
            let _ = running.shutdown().await;
            if shared.protected_egress.swap(false, Ordering::AcqRel) {
                let _ = handle.set_socket_protector(None);
            }
            drop(handle);
            drop(proxy);
            shared.set_last_error(Some(ERR_RUNTIME_TUN_FAILED.into()));
            shared.mark_failure_stage("tun_attach");
            return Err(Error::CoreFailure);
        }
        shared
            .external_tun_state
            .store(ExternalTunState::Attached as u8, Ordering::Release);
        requested_tun_dns_hijack = Some(tun_dns_hijack);
    }

    let (dns_hijack, dns_confirmed) =
        confirm_runtime_dns(&handle, dns_configured, requested_tun_dns_hijack);
    shared.dns_hijack.store(dns_hijack, Ordering::Release);
    shared.dns_confirmed.store(dns_confirmed, Ordering::Release);

    if !*stop.borrow() {
        publish(&shared, Phase::Spawned, Some(identity.clone()), None);
    }
    if let Some(tx) = startup_slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        let _ = tx.send(Ok(()));
    }
    #[cfg(test)]
    if let Some(resume) = tests::BEFORE_FIRST_TASK_POLL.take() {
        resume.recv().expect("early-stop caller dropped");
        assert!(*stop.borrow(), "owner must have received stop before bind");
    }
    let diagnostic_semaphore = Arc::new(tokio::sync::Semaphore::new(
        MAX_CONCURRENT_DIAGNOSTIC_COMMANDS,
    ));
    let diagnostic_queue_budget =
        Arc::new(tokio::sync::Semaphore::new(MAX_QUEUED_DIAGNOSTIC_COMMANDS));
    let mut diagnostic_tasks = tokio::task::JoinSet::new();
    let mut completed_diagnostics_since_purge: usize = 0;
    let mut last_diagnostic_purge = std::time::Instant::now()
        .checked_sub(Duration::from_secs(10))
        .unwrap_or_else(std::time::Instant::now);
    let purge_in_flight = Arc::new(AtomicBool::new(false));
    loop {
        if *stop.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = stop.changed() => break,
            Some(_) = diagnostic_tasks.join_next(), if !diagnostic_tasks.is_empty() => {
                completed_diagnostics_since_purge =
                    completed_diagnostics_since_purge.saturating_add(1);
                let drained = diagnostic_tasks.is_empty();
                let elapsed = last_diagnostic_purge.elapsed();
                if (drained
                    && completed_diagnostics_since_purge >= 16
                    && elapsed >= Duration::from_secs(2))
                    || (completed_diagnostics_since_purge >= 64
                        && elapsed >= Duration::from_secs(4))
                {
                    completed_diagnostics_since_purge = 0;
                    last_diagnostic_purge = std::time::Instant::now();
                    if !purge_in_flight.swap(true, Ordering::AcqRel) {
                        let flag = Arc::clone(&purge_in_flight);
                        tokio::task::spawn_blocking(move || {
                            purge_allocator_memory(drained);
                            flag.store(false, Ordering::Release);
                        });
                    }
                }
            }
            request = receive.recv() => {
                let Some(request) = request else { break; };
                if *stop.borrow() {
                    request.reject(Error::NotSubmitted);
                    continue;
                }
                if request.abandoned() {
                    continue;
                }
                let actual = Identity {
                    core_instance_id: proxy.engine().core_instance_id().into(),
                    config_revision: shared.config_revision.load(Ordering::Acquire),
                };
                if let Some(expected) = &request.expected {
                    if expected != &actual {
                        request.reject(Error::StaleIdentity);
                        continue;
                    }
                }
                match request.operation {
                    Operation::Query(query, reply) => {
                        let _ = reply.send(handle.query(query).map_err(|error| Error::Api(error.code)));
                    }
                    Operation::Command(command, mut reply) => {
                        if is_concurrent_diagnostic_command(&command) {
                            while diagnostic_tasks.try_join_next().is_some() {
                                completed_diagnostics_since_purge =
                                    completed_diagnostics_since_purge.saturating_add(1);
                            }
                            // Bound enqueued diagnostic tasks as well as active ones so
                            // producer bursts fail closed with `Busy` instead of growing
                            // unbounded waiter tasks inside `diagnostic_tasks`.
                            let Ok(queue_permit) =
                                Arc::clone(&diagnostic_queue_budget).try_acquire_owned()
                            else {
                                let _ = reply.send(Err(Error::Busy));
                                continue;
                            };
                            let handle_clone = handle.clone();
                            let permits = Arc::clone(&diagnostic_semaphore);
                            #[cfg(test)]
                            let gate = shared.diagnostic_gate.get().cloned();
                            let mut stop_for_task = stop.clone();
                            diagnostic_tasks.spawn(async move {
                                let _queue_permit = queue_permit;
                                let permit = tokio::select! {
                                    biased;
                                    _ = stop_for_task.changed() => {
                                        let _ = reply.send(Err(Error::NotSubmitted));
                                        return;
                                    }
                                    _ = reply.closed() => {
                                        return;
                                    }
                                    acquired = permits.acquire_owned() => match acquired {
                                        Ok(permit) => permit,
                                        Err(_) => {
                                            let _ = reply.send(Err(Error::NotSubmitted));
                                            return;
                                        }
                                    },
                                };
                                if *stop_for_task.borrow() || reply.is_closed() {
                                    drop(permit);
                                    let _ = reply.send(Err(Error::NotSubmitted));
                                    return;
                                }
                                let result = tokio::select! {
                                    biased;
                                    _ = stop_for_task.changed() => Err(Error::NotSubmitted),
                                    _ = reply.closed() => {
                                        // Caller timed out or dropped its waiter: drop the
                                        // in-flight future promptly so Zero Core cancels this
                                        // caller's waiter while leaving coalesced waiters and
                                        // core cleanup intact.
                                        drop(permit);
                                        return;
                                    }
                                    executed = async {
                                        #[cfg(test)]
                                        if let Some(gate) = gate {
                                            gate.entered.add_permits(1);
                                            gate.release.acquire().await.unwrap().forget();
                                        }
                                        handle_clone.execute_acknowledged(command).await
                                    } => {
                                        executed.map_err(|error| Error::Api(error.code))
                                    }
                                };
                                drop(permit);
                                let _ = reply.send(result);
                            });
                            continue;
                        }
                        let applied_dns_configured = match &command {
                            zero_api::CommandRequest::ConfigApply(cfg)
                            | zero_api::CommandRequest::ConfigApplyRuntime(cfg) => {
                                let parsed = RuntimeConfig::parse(&cfg.config.to_string());
                                if protector_active {
                                    let uses_system = parsed
                                        .as_ref()
                                        .is_ok_and(config_uses_system_dns)
                                        || raw_json_uses_system_dns(&cfg.config);
                                    if uses_system {
                                        shared.set_last_error(Some(
                                            ERR_RUNTIME_SYSTEM_DNS_DISALLOWED.into(),
                                        ));
                                        let _ = reply.send(Err(Error::SystemDnsDisallowed));
                                        continue;
                                    }
                                }
                                Some(
                                    parsed
                                        .map(|parsed_cfg| {
                                            has_explicit_protected_dns(
                                                &parsed_cfg,
                                                protector_active,
                                            )
                                        })
                                        .unwrap_or(false),
                                )
                            }
                            _ => None,
                        };
                        let advances_revision = mutates_host_config_revision(&command);
                        // Drain an already-dispatched acknowledged operation;
                        // caller cancellation is not kernel cancellation.
                        let result = handle
                            .execute_acknowledged(command)
                            .await
                            .map_err(|error| Error::Api(error.code));
                        if advances_revision && result.as_ref().is_ok_and(|resp| resp.accepted) {
                            shared.config_revision.fetch_add(1, Ordering::AcqRel);
                        }
                        if let Some(next_dns_configured) = applied_dns_configured {
                            if result.as_ref().is_ok_and(|resp| resp.accepted) {
                                dns_configured = next_dns_configured;
                                let (next_hijack, next_confirmed) = confirm_runtime_dns(
                                    &handle,
                                    dns_configured,
                                    requested_tun_dns_hijack,
                                );
                                shared.dns_hijack.store(next_hijack, Ordering::Release);
                                shared.dns_confirmed.store(next_confirmed, Ordering::Release);
                            }
                        }
                        // Publish the actual post-operation identity before waking
                        // the caller. A receipt waiter may run on another executor
                        // immediately inside send(), including for an error result.
                        // Preserve a concurrent native owner's stopping phase.
                        let next_revision = shared.config_revision.load(Ordering::Acquire);
                        shared.status.send_modify(|status| {
                            status.identity = Some(Identity {
                                core_instance_id: proxy.engine().core_instance_id().into(),
                                config_revision: next_revision,
                            });
                        });
                        let _ = reply.send(result);
                    }
                    Operation::NotifyNetworkChanged(reply) => {
                        let generation = handle.notify_network_changed();
                        shared.network_generation.store(generation, Ordering::Release);
                        let _ = reply.send(generation);
                    }
                    #[cfg(any(target_os = "linux", target_os = "android"))]
                    Operation::AttachExternalTun {
                        protector,
                        external_tun,
                        reply,
                    } => {
                        if shared.external_tun_state() != ExternalTunState::Detached {
                            drop(external_tun);
                            drop(protector);
                            let _ = reply.send(Err(Error::Busy));
                            continue;
                        }
                        if config_uses_system_dns(&proxy.engine().config()) {
                            drop(external_tun);
                            drop(protector);
                            shared.set_last_error(Some(ERR_RUNTIME_SYSTEM_DNS_DISALLOWED.into()));
                            let _ = reply.send(Err(Error::SystemDnsDisallowed));
                            continue;
                        }
                        if handle.set_socket_protector(Some(protector)).is_err() {
                            drop(external_tun);
                            shared.set_last_error(Some(ERR_RUNTIME_PROTECTOR_FAILED.into()));
                            let _ = reply.send(Err(Error::CoreFailure));
                            continue;
                        }
                        protector_active = true;
                        shared.protected_egress.store(true, Ordering::Release);
                        shared
                            .network_generation
                            .store(handle.network_generation(), Ordering::Release);

                        let has_dns_servers = proxy
                            .engine()
                            .config()
                            .runtime
                            .dns
                            .as_ref()
                            .is_some_and(|dns| !dns.servers.is_empty());
                        let tun_dns_hijack = external_tun.dns_hijack && has_dns_servers;
                        let interface = zero_proxy::TunInterfaceOptions {
                            name: Some("tun0"),
                            addr: &external_tun.addr,
                            mask: &external_tun.mask,
                            secondary_addr: external_tun.secondary_addr.as_deref(),
                        };
                        let tun_options = zero_proxy::TunRuntimeOptions {
                            auto_route: false,
                            include_cidrs: Vec::new(),
                            exclude_cidrs: Vec::new(),
                            dual_stack: external_tun.dual_stack,
                            strict_route: false,
                            dns_hijack: tun_dns_hijack,
                        };
                        if handle
                            .start_tun_with_fd(
                                external_tun.fd,
                                interface,
                                external_tun.mtu,
                                &external_tun.tag,
                                tun_options,
                            )
                            .await
                            .is_err()
                        {
                            // Clearing first checks the kernel's external-TUN pin. Never replace
                            // VpnService protection if failed startup still retains that TUN.
                            if handle.set_socket_protector(None).is_ok() {
                                protector_active = detached_protector.is_some()
                                    && handle.set_socket_protector(detached_protector.clone()).is_ok();
                                shared.protected_egress.store(protector_active, Ordering::Release);
                            } else {
                                shared.external_tun_state.store(
                                    ExternalTunState::Detaching as u8,
                                    Ordering::Release,
                                );
                            }
                            shared
                                .network_generation
                                .store(handle.network_generation(), Ordering::Release);
                            shared.set_last_error(Some(ERR_RUNTIME_TUN_FAILED.into()));
                            let _ = reply.send(Err(Error::CoreFailure));
                            continue;
                        }
                        shared
                            .external_tun_state
                            .store(ExternalTunState::Attached as u8, Ordering::Release);
                        requested_tun_dns_hijack = Some(tun_dns_hijack);
                        dns_configured =
                            has_explicit_protected_dns(&proxy.engine().config(), true);
                        let (next_hijack, next_confirmed) = confirm_runtime_dns(
                            &handle,
                            dns_configured,
                            requested_tun_dns_hijack,
                        );
                        shared.dns_hijack.store(next_hijack, Ordering::Release);
                        shared.dns_confirmed.store(next_confirmed, Ordering::Release);
                        shared.set_last_error(None);
                        shared
                            .network_generation
                            .store(handle.network_generation(), Ordering::Release);
                        let _ = reply.send(Ok(shared.evidence_snapshot()));
                    }
                    Operation::DetachExternalTun { reply } => {
                        let detach_result = drive_external_tun_detach(
                            &shared.external_tun_state,
                            &shared.protected_egress,
                            || handle.stop_tun(),
                            || handle.set_socket_protector(detached_protector.clone())
                                .map(|()| detached_protector.is_some()),
                        )
                        .await;
                        shared
                            .network_generation
                            .store(handle.network_generation(), Ordering::Release);
                        match detach_result {
                            Ok(()) => {
                                protector_active = shared.protected_egress.load(Ordering::Acquire);
                                requested_tun_dns_hijack = None;
                                shared.dns_hijack.store(false, Ordering::Release);
                                shared.dns_confirmed.store(false, Ordering::Release);
                                shared.set_last_error(None);
                                let _ = reply.send(Ok(shared.evidence_snapshot()));
                            }
                            Err(code) => {
                                shared.set_last_error(Some(code.into()));
                                let _ = reply.send(Err(Error::CoreFailure));
                            }
                        }
                    }
                }
            }
        }
    }
    receive.close();
    while let Some(request) = receive.recv().await {
        request.reject(Error::NotSubmitted);
    }
    // Give concurrent diagnostic tasks a brief window to exit cleanly on the
    // stop signal before force-aborting any remaining futures.
    let drain_deadline = tokio::time::Instant::now() + Duration::from_millis(250);
    while !diagnostic_tasks.is_empty() {
        match tokio::time::timeout_at(drain_deadline, diagnostic_tasks.join_next()).await {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    diagnostic_tasks.shutdown().await;
    publish(
        &shared,
        Phase::Stopping,
        Some(Identity {
            core_instance_id: proxy.engine().core_instance_id().into(),
            config_revision: shared.config_revision.load(Ordering::Acquire),
        }),
        None,
    );
    // Let Zero Core's unified shutdown orchestration own the TUN close sequence once
    // while keeping the SocketProtector pinned until retirement is confirmed. Only
    // mark TUN detached and clear the protector pin after `running.shutdown().await`
    // positively confirms retirement.
    if shared.external_tun_state() != ExternalTunState::Detached {
        shared
            .external_tun_state
            .store(ExternalTunState::Detaching as u8, Ordering::Release);
    }
    let result = running.shutdown().await;
    match &result {
        Ok(()) => {
            shared
                .external_tun_state
                .store(ExternalTunState::Detached as u8, Ordering::Release);
            shared.dns_hijack.store(false, Ordering::Release);
            shared.dns_confirmed.store(false, Ordering::Release);
            if shared.protected_egress.swap(false, Ordering::AcqRel) {
                let _ = handle.set_socket_protector(None);
            }
            // Positive final retirement clears any historical detach work error so
            // the runtime slot can be safely reused.
            shared.set_last_error(None);
        }
        Err(error) => {
            eprintln!(
                "[znet-mobile-runtime] proxy runtime shutdown failed: kind={}",
                summarize_shutdown_error(error)
            );
            shared.dns_hijack.store(false, Ordering::Release);
            shared.dns_confirmed.store(false, Ordering::Release);
            // Keep external_tun_state (if Detaching) and protector pin unconfirmed on
            // unconfirmed retirement; `RuntimeSlot` will fence the slot fail-closed.
            shared.set_last_error(Some(ERR_RUNTIME_STOP_FAILED.into()));
        }
    }
    let final_identity = Identity {
        core_instance_id: proxy.engine().core_instance_id().into(),
        config_revision: shared.config_revision.load(Ordering::Acquire),
    };
    drop(handle);
    drop(proxy);
    publish(
        &shared,
        Phase::Disposing,
        Some(final_identity.clone()),
        None,
    );
    match result {
        Ok(()) => Ok(final_identity),
        Err(_) => Err(Error::CoreFailure),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::Future,
        io,
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc as channel,
        },
        task::{Context, Wake, Waker},
        time::Duration,
    };
    use zero_api::{AuthContext, Permission};
    use zero_proxy::RawSocketDescriptor;

    thread_local! {
        pub(super) static BEFORE_FIRST_TASK_POLL: std::cell::Cell<Option<channel::Receiver<()>>> =
            const { std::cell::Cell::new(None) };
    }

    #[tokio::test]
    async fn stop_before_listener_preparation_confirms_clean_shutdown() {
        let reserved = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let config = RuntimeConfig::parse(&serde_json::json!({
            "inbounds": [{
                "tag": "loopback-in",
                "listen": {"address": "127.0.0.1", "port": reserved.local_addr().unwrap().port()},
                "udp": {"enabled": false},
                "protocol": {"type": "direct", "target": "127.0.0.1", "port": 443}
            }],
            "route": {"rules": [], "final": {"type": "direct"}}
        }).to_string()).unwrap();
        // Only this control uses a current-thread executor: spawn cannot poll
        // the proxy while the owner is still in its first block_on poll.
        let (resume, paused) = channel::channel();
        let mut owner = RuntimeOwner::start_with_options_with_executor(
            config,
            StartOptions::default(),
            None,
            move || {
                BEFORE_FIRST_TASK_POLL.set(Some(paused));
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
            },
        )
        .await
        .map_err(|(error, _)| error)
        .unwrap();
        assert_eq!(owner.status().phase, Phase::Spawned);
        let stopped = tokio::time::timeout(Duration::from_secs(10), async {
            // Poll shutdown first so it sends stop before releasing the owner.
            let (result, ()) = tokio::join!(biased; owner.shutdown(), async move {
                resume.send(()).unwrap();
            });
            result.unwrap()
        })
        .await
        .unwrap();
        assert_eq!(stopped.phase, Phase::Stopped);
        assert_eq!(stopped.issue, None);
    }

    struct ReceiptWake {
        control: ControlHandle,
        notified: channel::Sender<Identity>,
    }
    impl Wake for ReceiptWake {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            // This runs synchronously when the command receipt wakes its caller,
            // rather than after the owner happens to get another scheduling turn.
            let _ = self.notified.send(self.control.status().identity.unwrap());
        }
    }

    #[derive(Default)]
    struct MockProtector {
        fail: AtomicBool,
        calls: AtomicUsize,
    }

    impl SocketProtector for MockProtector {
        fn protect_fd(&self, _fd: RawSocketDescriptor) -> io::Result<()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "mock protect denied",
                ));
            }
            Ok(())
        }
    }

    #[test]
    fn command_receipt_wake_observes_published_actual_revision() {
        let ui = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut owner = ui
            .block_on(RuntimeOwner::start(
                RuntimeConfig::parse(r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#)
                    .unwrap(),
            ))
            .unwrap();
        let control = owner.control();
        let before = control.status().identity.unwrap();
        let admin = AuthContext {
            subject: Some("native-owner-ordering-test".into()),
            permissions: vec![Permission::Admin],
        };
        let command = serde_json::from_value(serde_json::json!({
            "method":"mode.set","params":{"mode":"direct"}
        }))
        .unwrap();
        let mut pending = Box::pin(control.command(&before, &admin, command));
        let (notified, receive) = channel::channel();
        let waker = Waker::from(Arc::new(ReceiptWake {
            control: control.clone(),
            notified,
        }));
        let observed = owner.shared.status.borrow();
        let first = pending.as_mut().poll(&mut Context::from_waker(&waker));
        assert!(first.is_pending());
        drop(observed);
        let at_wake = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(at_wake.core_instance_id, before.core_instance_id);
        assert!(at_wake.config_revision > before.config_revision);
        let receipt = ui.block_on(pending).unwrap();
        assert!(receipt.accepted);
        ui.block_on(owner.shutdown()).unwrap();
    }

    #[tokio::test]
    async fn start_with_protector_strips_desktop_tun_tracks_evidence_and_advances_network_generation(
    ) {
        let protector = Arc::new(MockProtector::default());
        #[cfg(feature = "dns")]
        let config_json = serde_json::json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } },
            "runtime": {
                "tun": {
                    "name": "desktop-only-tun",
                    "addr": "10.66.0.1/24",
                    "tag": "tun-in",
                    "auto_route": true,
                    "dns_hijack": true
                },
                "dns": {
                    "servers": {
                        "local": { "type": "udp", "host": "127.0.0.1", "port": 5353 }
                    },
                    "default_server": "local"
                }
            }
        });
        #[cfg(not(feature = "dns"))]
        let config_json = serde_json::json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } },
            "runtime": {
                "tun": {
                    "name": "desktop-only-tun",
                    "addr": "10.66.0.1/24",
                    "tag": "tun-in",
                    "auto_route": true,
                    "dns_hijack": false
                }
            }
        });
        let config = RuntimeConfig::parse(&config_json.to_string()).unwrap();
        let mut owner = RuntimeOwner::start_with_options(
            config,
            StartOptions {
                protector: Some(protector.clone()),
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: None,
                strip_desktop_tun: true,
                wait_ready: true,
            },
        )
        .await
        .unwrap();

        let evidence = owner.evidence();
        assert!(evidence.proxy_running);
        assert!(evidence.protected_egress);
        assert_eq!(evidence.dns_confirmed, cfg!(feature = "dns"));
        assert!(!evidence.external_tun_attached);
        let gen0 = evidence.network_generation;
        assert!(gen0 >= 1);

        let gen1 = owner.notify_network_changed().await.unwrap();
        assert!(gen1 > gen0);
        assert_eq!(owner.evidence().network_generation, gen1);

        let stopped = owner.shutdown().await.unwrap();
        assert_eq!(stopped.phase, Phase::Stopped);
        let after = owner.evidence();
        assert!(!after.proxy_running);
        assert!(!after.protected_egress);
    }

    #[tokio::test]
    async fn capabilities_query_reports_authentic_compiled_build_features() {
        let config =
            RuntimeConfig::parse(r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#).unwrap();
        let mut owner = RuntimeOwner::start_with_options(
            config,
            StartOptions {
                wait_ready: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let control = owner.control();
        let identity = control.status().identity.unwrap();
        let auth = AuthContext {
            subject: Some("capabilities-test".into()),
            permissions: vec![Permission::Read],
        };
        let response = control
            .query(
                &identity,
                &auth,
                zero_api::QueryRequest::Capabilities(Default::default()),
            )
            .await
            .unwrap();
        let zero_api::QueryResponse::Capabilities(caps) = response else {
            panic!("expected capabilities response");
        };
        assert_eq!(caps.build_features, crate::compiled_build_features());
        assert_eq!(
            caps.build_features.iter().any(|f| f == "dns"),
            cfg!(feature = "dns")
        );
        assert_eq!(
            caps.features.iter().any(|f| f == "dns_split_dispatch"),
            cfg!(feature = "dns")
        );
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn dns_confirmed_is_false_without_configured_dns_and_clears_on_shutdown() {
        let protector = Arc::new(MockProtector::default());
        let config =
            RuntimeConfig::parse(r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#).unwrap();
        let mut owner = RuntimeOwner::start_with_options(
            config,
            StartOptions {
                protector: Some(protector),
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: None,
                strip_desktop_tun: true,
                wait_ready: true,
            },
        )
        .await
        .unwrap();

        let evidence = owner.evidence();
        assert!(evidence.proxy_running);
        assert!(evidence.protected_egress);
        assert!(!evidence.dns_confirmed);

        let stopped = owner.shutdown().await.unwrap();
        assert_eq!(stopped.phase, Phase::Stopped);
        let after = owner.evidence();
        assert!(!after.proxy_running);
        assert!(!after.protected_egress);
        assert!(!after.dns_hijack);
        assert!(!after.dns_confirmed);
    }

    #[test]
    fn has_explicit_protected_dns_rejects_system_dns_when_protector_is_active() {
        let system_dns_cfg = RuntimeConfig::parse(
            &serde_json::json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } },
                "runtime": {
                    "dns": {
                        "servers": {
                            "sys": { "type": "system" },
                            "remote": { "type": "udp", "host": "1.1.1.1", "port": 53 }
                        },
                        "default_server": "sys"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        assert!(system_dns_cfg
            .runtime
            .dns
            .as_ref()
            .unwrap()
            .uses_system_dns());
        assert!(!has_explicit_protected_dns(&system_dns_cfg, true));
        assert!(has_explicit_protected_dns(&system_dns_cfg, false));

        let explicit_udp_cfg = RuntimeConfig::parse(
            &serde_json::json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } },
                "runtime": {
                    "dns": {
                        "servers": {
                            "remote": { "type": "udp", "host": "1.1.1.1", "port": 53 }
                        },
                        "default_server": "remote"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        assert!(!explicit_udp_cfg
            .runtime
            .dns
            .as_ref()
            .unwrap()
            .uses_system_dns());
        assert!(has_explicit_protected_dns(&explicit_udp_cfg, true));
    }

    #[tokio::test]
    async fn runtime_config_apply_refreshes_and_invalidates_dns_confirmed() {
        let protector = Arc::new(MockProtector::default());
        let initial_json = serde_json::json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } },
            "runtime": {
                "dns": {
                    "servers": {
                        "local": { "type": "udp", "host": "127.0.0.1", "port": 5353 }
                    },
                    "default_server": "local"
                }
            }
        });
        let config = RuntimeConfig::parse(&initial_json.to_string()).unwrap();
        let mut owner = RuntimeOwner::start_with_options(
            config,
            StartOptions {
                protector: Some(protector),
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: None,
                strip_desktop_tun: true,
                wait_ready: true,
            },
        )
        .await
        .unwrap();

        assert_eq!(owner.evidence().dns_confirmed, cfg!(feature = "dns"));
        assert!(!owner.evidence().dns_hijack);

        // Apply a runtime config without DNS servers -> dns_confirmed must invalidate to false.
        let control = owner.control();
        let identity = control.status().identity.unwrap();
        let admin = AuthContext {
            subject: Some("dns-refresh-test".into()),
            permissions: vec![Permission::Admin],
        };
        let command = serde_json::from_value(serde_json::json!({
            "method": "config.apply_runtime",
            "params": {
                "config": {
                    "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                    "route": { "rules": [], "final": { "type": "direct" } }
                }
            }
        }))
        .unwrap();
        let receipt = control.command(&identity, &admin, command).await.unwrap();
        assert!(receipt.accepted);
        assert!(!owner.evidence().dns_confirmed);
        assert!(!owner.evidence().dns_hijack);

        owner.shutdown().await.unwrap();
    }

    #[test]
    fn evaluate_runtime_dns_confirmation_supports_disabled_hijack_honestly() {
        // Explicit dns_hijack = false with healthy non-hijacking external TUN + configured DNS
        // reports actual_hijack=false (never lying true) AND dns_confirmed=true so mobile
        // transitions to TakenOver instead of getting stuck in Recovering.
        assert_eq!(
            evaluate_runtime_dns_confirmation(
                true,
                true,
                false,
                true,
                true,
                false,
                true,
                Some(false)
            ),
            (false, true)
        );
        // Even if hijack capability is blocked, dns_hijack = false still confirms non-hijacked DNS.
        assert_eq!(
            evaluate_runtime_dns_confirmation(
                true,
                true,
                true,
                true,
                true,
                false,
                true,
                Some(false)
            ),
            (false, true)
        );
        // Mismatched TUN state (still hijacking or unhealthy or unconfigured DNS) fails closed.
        assert_eq!(
            evaluate_runtime_dns_confirmation(
                true,
                true,
                false,
                true,
                true,
                true,
                true,
                Some(false)
            ),
            (true, false)
        );
        assert_eq!(
            evaluate_runtime_dns_confirmation(
                false,
                true,
                false,
                true,
                true,
                false,
                true,
                Some(false)
            ),
            (false, false)
        );
        assert_eq!(
            evaluate_runtime_dns_confirmation(
                true,
                true,
                false,
                false,
                false,
                false,
                true,
                Some(false)
            ),
            (false, false)
        );
        // Explicit dns_hijack = true requires running + healthy + hijacking TUN + unblocked hijack.
        assert_eq!(
            evaluate_runtime_dns_confirmation(
                true,
                true,
                false,
                true,
                true,
                true,
                true,
                Some(true)
            ),
            (true, true)
        );
        assert_eq!(
            evaluate_runtime_dns_confirmation(
                true,
                true,
                false,
                true,
                true,
                false,
                true,
                Some(true)
            ),
            (false, false)
        );
    }

    #[tokio::test]
    async fn protector_rejects_system_dns_before_spawn_and_before_config_apply() {
        let protector = Arc::new(MockProtector::default());
        let system_dns_cfg = RuntimeConfig::parse(
            &serde_json::json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } },
                "runtime": {
                    "dns": {
                        "servers": {
                            "sys": { "type": "system" }
                        },
                        "default_server": "sys"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let start_err = RuntimeOwner::start_with_options(
            system_dns_cfg,
            StartOptions {
                protector: Some(protector.clone()),
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: None,
                strip_desktop_tun: true,
                wait_ready: true,
            },
        )
        .await
        .err()
        .expect("system DNS must be rejected before spawn when protector is active");
        assert_eq!(start_err, Error::SystemDnsDisallowed);

        // Start cleanly with protected explicit UDP DNS, then attempt ConfigApplyRuntime with system DNS.
        let valid_cfg = RuntimeConfig::parse(
            &serde_json::json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } },
                "runtime": {
                    "dns": {
                        "servers": {
                            "remote": { "type": "udp", "host": "1.1.1.1", "port": 53 }
                        },
                        "default_server": "remote"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        let mut owner = RuntimeOwner::start_with_options(
            valid_cfg,
            StartOptions {
                protector: Some(protector),
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: None,
                strip_desktop_tun: true,
                wait_ready: true,
            },
        )
        .await
        .unwrap();
        let before = owner.status().identity.unwrap();
        let control = owner.control();
        let admin = AuthContext {
            subject: Some("system-dns-reject-test".into()),
            permissions: vec![Permission::Admin],
        };
        let apply_sys_cmd = serde_json::from_value(serde_json::json!({
            "method": "config.apply_runtime",
            "params": {
                "config": {
                    "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                    "route": { "rules": [], "final": { "type": "direct" } },
                    "runtime": {
                        "dns": {
                            "servers": {
                                "sys": { "type": "system" }
                            },
                            "default_server": "sys"
                        }
                    }
                }
            }
        }))
        .unwrap();
        let apply_err = control
            .command(&before, &admin, apply_sys_cmd)
            .await
            .unwrap_err();
        assert_eq!(apply_err, Error::SystemDnsDisallowed);
        // Revision and dns_confirmed must remain intact because command was rejected pre-submission.
        assert_eq!(owner.status().identity.unwrap(), before);
        assert_eq!(owner.evidence().dns_confirmed, cfg!(feature = "dns"));
        assert_eq!(
            owner.evidence().last_error.as_deref(),
            Some(ERR_RUNTIME_SYSTEM_DNS_DISALLOWED)
        );

        owner.shutdown().await.unwrap();
    }

    struct SlowDropProbeProtector {
        dropped: Arc<AtomicBool>,
        drop_delay: Duration,
    }

    impl SocketProtector for SlowDropProbeProtector {
        fn protect_fd(&self, _fd: RawSocketDescriptor) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for SlowDropProbeProtector {
        fn drop(&mut self) {
            thread::sleep(self.drop_delay);
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn executor_build_failure_drops_start_options_before_reporting_error_and_failed_phase() {
        let dropped = Arc::new(AtomicBool::new(false));
        let protector: Arc<dyn SocketProtector> = Arc::new(SlowDropProbeProtector {
            dropped: Arc::clone(&dropped),
            drop_delay: Duration::from_millis(40),
        });
        let config =
            RuntimeConfig::parse(r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#).unwrap();

        let err = RuntimeOwner::start_with_options_with_executor(
            config,
            StartOptions {
                protector: Some(protector),
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: None,
                strip_desktop_tun: true,
                wait_ready: true,
            },
            None,
            || Err(io::Error::other("injected executor build failure")),
        )
        .await
        .err()
        .expect("injected executor build failure must return Err");

        // Immediately upon receiving Err(ExecutorUnavailable), StartOptions (including
        // SocketProtector and any external TUN OwnedFd) MUST already be fully dropped.
        assert!(
            dropped.load(Ordering::SeqCst),
            "StartOptions must be dropped before caller receives Err(ExecutorUnavailable)"
        );
        let (error, shared) = err;
        assert_eq!(error, Error::ExecutorUnavailable);
        let shared = shared.expect("shared state must be returned for phase inspection");
        let status = shared.status.borrow().clone();
        assert_eq!(status.phase, Phase::Failed);
        assert_eq!(status.issue, Some(Error::ExecutorUnavailable));
        assert_eq!(
            shared.evidence_snapshot().last_error.as_deref(),
            Some(ERR_RUNTIME_EXECUTOR_UNAVAILABLE)
        );
    }

    #[tokio::test]
    async fn diagnostic_outbound_probes_run_concurrently_without_blocking_queries() {
        let _serial = diagnostic_probe_test_lock().await;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        use tokio::sync::{Barrier, Notify};

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let first_connected = Arc::new(Notify::new());
        let first_connected_srv = Arc::clone(&first_connected);
        let barrier = Arc::new(Barrier::new(3));
        let barrier_srv = Arc::clone(&barrier);

        let server = tokio::spawn(async move {
            let mut handlers = Vec::new();
            for index in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                if index == 0 {
                    first_connected_srv.notify_one();
                }
                let gate = Arc::clone(&barrier_srv);
                handlers.push(tokio::spawn(async move {
                    let mut req = Vec::with_capacity(512);
                    let mut buf = [0u8; 512];
                    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                        match socket.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => req.extend_from_slice(&buf[..n]),
                        }
                    }
                    // All 3 outbound probes MUST be in flight concurrently to pass this barrier.
                    gate.wait().await;
                    let _ = socket
                        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    let _ = socket.flush().await;
                    let _ = socket.shutdown().await;
                    // Drain until peer closes to avoid sending TCP RST before client reads 204.
                    let _ = tokio::time::timeout(
                        Duration::from_millis(200),
                        socket.read(&mut buf),
                    )
                    .await;
                }));
            }
            for h in handlers {
                let _ = h.await;
            }
        });

        let config = RuntimeConfig::parse(
            r#"{"outbounds":[{"tag":"direct-1","protocol":{"type":"direct"}},{"tag":"direct-2","protocol":{"type":"direct"}},{"tag":"direct-3","protocol":{"type":"direct"}}],"route":{"rules":[],"final":{"type":"direct"}}}"#,
        )
        .unwrap();
        let mut owner = RuntimeOwner::start_with_options(
            config,
            StartOptions {
                wait_ready: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let control = owner.control();
        let identity = control.status().identity.unwrap();
        let admin = AuthContext {
            subject: Some("concurrent-probe-test".into()),
            permissions: vec![Permission::Admin, Permission::Read],
        };
        let make_probe_cmd = |tag: &str| -> zero_api::CommandRequest {
            // Multiple direct aliases can resolve to the same runtime target.
            // Distinct URLs keep this a concurrency test, not coalescing test.
            let probe_url = format!("http://{addr}/generate_204?probe={tag}");
            serde_json::from_value(serde_json::json!({
                "method": "diagnostics.probe_outbound",
                "params": {
                    "target_tag": tag,
                    "url": probe_url,
                }
            }))
            .unwrap()
        };

        // Start probe #1 first and wait until it is blocked inside the mock server.
        let c1 = control.clone();
        let id1 = identity.clone();
        let auth1 = admin.clone();
        let cmd1 = make_probe_cmd("direct-1");
        let probe1 = tokio::spawn(async move { c1.command(&id1, &auth1, cmd1).await });

        tokio::time::timeout(Duration::from_secs(5), first_connected.notified())
            .await
            .expect("first probe must connect to mock server");

        // While probe #1 is blocked in-flight, a read Query MUST complete immediately without waiting.
        let caps_resp = tokio::time::timeout(
            Duration::from_secs(2),
            control.query(
                &identity,
                &admin,
                zero_api::QueryRequest::Capabilities(Default::default()),
            ),
        )
        .await
        .expect("query must not be blocked by in-flight diagnostic probe")
        .expect("capabilities query must succeed");
        assert!(matches!(
            caps_resp,
            zero_api::QueryResponse::Capabilities(_)
        ));

        // Now launch probes #2 and #3 concurrently; all 3 can ONLY finish if they run in parallel.
        let c2 = control.clone();
        let id2 = identity.clone();
        let auth2 = admin.clone();
        let cmd2 = make_probe_cmd("direct-2");
        let probe2 = tokio::spawn(async move { c2.command(&id2, &auth2, cmd2).await });

        let c3 = control.clone();
        let id3 = identity.clone();
        let auth3 = admin.clone();
        let cmd3 = make_probe_cmd("direct-3");
        let probe3 = tokio::spawn(async move { c3.command(&id3, &auth3, cmd3).await });

        let (r1, r2, r3) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(probe1, probe2, probe3)
        })
        .await
        .expect("all 3 concurrent probes must pass the 3-way barrier without serializing");

        for (idx, res) in [r1, r2, r3].into_iter().enumerate() {
            let response = res
                .expect("probe task must not panic")
                .unwrap_or_else(|e| panic!("probe #{idx} failed: {e:?}"));
            assert!(response.accepted, "probe #{idx} must be accepted");
            let payload = response.result.expect("probe response must carry result");
            assert_eq!(
                payload.get("reachable").and_then(|v| v.as_bool()),
                Some(true),
                "probe #{idx} must report reachable=true: {payload}"
            );
        }

        server.await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[cfg(all(
        feature = "mixed",
        feature = "shadowsocks",
        feature = "hysteria2",
        feature = "trojan",
        feature = "vmess",
        feature = "vless",
        feature = "dns"
    ))]
    #[tokio::test]
    async fn full_lifecycle_mode_switch_probes_failed_sessions_and_shutdown_succeeds() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpStream;

        // Allocate an ephemeral loopback port for mixed inbound and a stalling TCP server.
        let probe_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mixed_port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let stall_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stall_port = stall_listener.local_addr().unwrap().port();
        let _stall_task = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((sock, _)) = stall_listener.accept().await {
                held.push(sock);
            }
        });

        let mut outbounds = vec![
            serde_json::json!({ "tag": "direct", "protocol": { "type": "direct" } }),
            serde_json::json!({ "tag": "block", "protocol": { "type": "block" } }),
        ];
        let mut node_tags = Vec::new();
        // Build 31 realistic multi-protocol nodes (SS, Hysteria2, Trojan, VMess, VLESS) pointing to closed loopback ports.
        for i in 0..7 {
            let tag = format!("ss-node-{i}");
            node_tags.push(tag.clone());
            outbounds.push(serde_json::json!({
                "tag": tag,
                "protocol": {
                    "type": "shadowsocks",
                    "server": "127.0.0.1",
                    "port": 19000 + i,
                    "cipher": "aes-128-gcm",
                    "password": "test-password"
                }
            }));
        }
        for i in 0..6 {
            let tag = format!("hy2-node-{i}");
            node_tags.push(tag.clone());
            outbounds.push(serde_json::json!({
                "tag": tag,
                "protocol": {
                    "type": "hysteria2",
                    "server": "127.0.0.1",
                    "port": 19100 + i,
                    "password": "test-password",
                    "server_name": "example.com",
                    "insecure": true
                }
            }));
        }
        for i in 0..6 {
            let tag = format!("trojan-node-{i}");
            node_tags.push(tag.clone());
            outbounds.push(serde_json::json!({
                "tag": tag,
                "protocol": {
                    "type": "trojan",
                    "server": "127.0.0.1",
                    "port": 19200 + i,
                    "password": "test-password",
                    "sni": "example.com",
                    "insecure": true
                }
            }));
        }
        for i in 0..6 {
            let tag = format!("vmess-node-{i}");
            node_tags.push(tag.clone());
            outbounds.push(serde_json::json!({
                "tag": tag,
                "protocol": {
                    "type": "vmess",
                    "server": "127.0.0.1",
                    "port": 19300 + i,
                    "id": "00000000-0000-0000-0000-000000000001",
                    "cipher": "auto"
                }
            }));
        }
        for i in 0..6 {
            let tag = format!("vless-node-{i}");
            node_tags.push(tag.clone());
            outbounds.push(serde_json::json!({
                "tag": tag,
                "protocol": {
                    "type": "vless",
                    "server": "127.0.0.1",
                    "port": 19400 + i,
                    "id": "00000000-0000-0000-0000-000000000002"
                }
            }));
        }
        assert_eq!(node_tags.len(), 31);

        let mut selector_members = vec!["auto".to_string()];
        selector_members.extend(node_tags.iter().cloned());
        let outbound_groups = vec![
            serde_json::json!({
                "tag": "auto",
                "type": "url_test",
                "outbounds": node_tags,
                "url": "http://127.0.0.1:1/generate_204",
                "interval_seconds": 300,
                "tolerance_ms": 50
            }),
            serde_json::json!({
                "tag": "proxy",
                "type": "selector",
                "outbounds": selector_members,
                "default": "auto"
            }),
        ];

        let config_json = serde_json::json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.1", "port": mixed_port },
                "protocol": { "type": "mixed" }
            }],
            "outbounds": outbounds,
            "outbound_groups": outbound_groups,
            "route": {
                "rules": [],
                "final": { "type": "route", "outbound": "proxy" }
            },
            "runtime": {
                "dns": {
                    "servers": {
                        "remote-doh": { "type": "doh", "host": "127.0.0.1", "port": stall_port, "path": "/dns-query" },
                        "remote-udp": { "type": "udp", "host": "127.0.0.1", "port": 1 }
                    },
                    "default_server": "remote-doh"
                }
            }
        });
        let config = RuntimeConfig::parse(&config_json.to_string()).unwrap();
        let protector = Arc::new(MockProtector::default());
        let mut owner = RuntimeOwner::start_with_options(
            config,
            StartOptions {
                protector: Some(protector),
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: None,
                strip_desktop_tun: true,
                wait_ready: true,
            },
        )
        .await
        .unwrap();

        let control = owner.control();
        let admin = AuthContext {
            subject: Some("shutdown-repro".into()),
            permissions: vec![Permission::Admin, Permission::Read],
        };

        // 1. Switch modes (rule -> global -> direct -> rule)
        for (mode, outbound) in [("global", Some("proxy")), ("direct", None), ("rule", None)] {
            let id = control.status().identity.unwrap();
            let params = match outbound {
                Some(tag) => serde_json::json!({ "mode": mode, "outbound": tag }),
                None => serde_json::json!({ "mode": mode }),
            };
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "mode.set",
                "params": params
            }))
            .unwrap();
            let resp = control.command(&id, &admin, cmd).await.unwrap();
            assert!(resp.accepted);
        }

        // 2. Select multiple nodes including Hysteria2 / SS / Trojan / VMess / VLESS and trigger
        // both failed sessions (connection refused to closed port) and active hanging sessions.
        let mut active_client_streams = Vec::new();
        for tag in [
            "hy2-node-0",
            "ss-node-0",
            "trojan-node-0",
            "vmess-node-0",
            "vless-node-0",
        ] {
            let id = control.status().identity.unwrap();
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "policies.select",
                "params": { "policy_tag": "proxy", "target_tag": tag }
            }))
            .unwrap();
            let resp = control.command(&id, &admin, cmd).await.unwrap();
            assert!(resp.accepted, "policies.select for {tag} must succeed");
            if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", mixed_port)).await {
                use tokio::io::AsyncReadExt;
                let _ = stream
                    .write_all(b"CONNECT 127.0.0.1:1 HTTP/1.1\r\nHost: 127.0.0.1:1\r\n\r\n")
                    .await;
                let mut buf = [0u8; 256];
                let _ =
                    tokio::time::timeout(Duration::from_millis(200), stream.read(&mut buf)).await;
                active_client_streams.push(stream);
            }
        }
        // Also fire invalid `policies.probe` calls (matching the prior manual_policy bug)
        // plus valid `policies.probe` on `auto`, plus a stalling `diagnostics.probe_outbound`.
        for bad_tag in ["hy2-node-0", "ss-node-0", "direct"] {
            let id = control.status().identity.unwrap();
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "policies.probe",
                "params": { "policy_tag": bad_tag }
            }))
            .unwrap();
            let err = control.command(&id, &admin, cmd).await.unwrap_err();
            assert_eq!(err, Error::Api(zero_api::ApiErrorCode::NotFound));
        }
        {
            let id = control.status().identity.unwrap();
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "policies.probe",
                "params": { "policy_tag": "auto" }
            }))
            .unwrap();
            let resp = control.command(&id, &admin, cmd).await.unwrap();
            assert!(resp.accepted);
        }
        {
            let c = control.clone();
            let id_c = control.status().identity.unwrap();
            let auth_c = admin.clone();
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "diagnostics.dns_lookup",
                "params": { "hostname": "example.com" }
            }))
            .unwrap();
            tokio::spawn(async move {
                let _ = c.command(&id_c, &auth_c, cmd).await;
            });
        }
        {
            let c = control.clone();
            let id_c = control.status().identity.unwrap();
            let auth_c = admin.clone();
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "diagnostics.probe_outbound",
                "params": {
                    "target_tag": "direct",
                    "url": format!("http://127.0.0.1:{stall_port}/generate_204")
                }
            }))
            .unwrap();
            tokio::spawn(async move {
                let _ = c.command(&id_c, &auth_c, cmd).await;
            });
        }
        // Also open an active session routed via direct to a stalling local server.
        {
            let id = control.status().identity.unwrap();
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "mode.set",
                "params": { "mode": "direct" }
            }))
            .unwrap();
            let _ = control.command(&id, &admin, cmd).await;
            if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", mixed_port)).await {
                let req = format!(
                    "CONNECT 127.0.0.1:{stall_port} HTTP/1.1\r\nHost: 127.0.0.1:{stall_port}\r\n\r\n"
                );
                let _ = stream.write_all(req.as_bytes()).await;
                active_client_streams.push(stream);
            }
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "mode.set",
                "params": { "mode": "rule" }
            }))
            .unwrap();
            let _ = control.command(&id, &admin, cmd).await;
        }
        let _keep_alive_until_shutdown = active_client_streams;

        // 3. Fire concurrent outbound probes (including failing nodes) and leave one in-flight during shutdown
        let id = control.status().identity.unwrap();
        for tag in ["hy2-node-0", "ss-node-0", "trojan-node-0", "vmess-node-0"] {
            let c = control.clone();
            let id_c = id.clone();
            let auth_c = admin.clone();
            let cmd = serde_json::from_value(serde_json::json!({
                "method": "diagnostics.probe_outbound",
                "params": { "target_tag": tag, "url": "http://127.0.0.1:1/generate_204" }
            }))
            .unwrap();
            tokio::spawn(async move {
                let _ = c.command(&id_c, &auth_c, cmd).await;
            });
        }
        tokio::time::sleep(Duration::from_millis(80)).await;

        // 4. Shutdown MUST complete cleanly with Ok(Stopped) and never report runtime_stop_failed.
        let stopped = owner
            .shutdown()
            .await
            .expect("owner.shutdown() must succeed cleanly");
        assert_eq!(stopped.phase, Phase::Stopped);
        assert_eq!(owner.evidence().last_error, None);
    }

    #[tokio::test]
    async fn p1_03_external_tun_detach_fault_retains_detaching_and_retry_drives_original_controller(
    ) {
        let tun_state = AtomicU8::new(ExternalTunState::Attached as u8);
        let protected_egress = AtomicBool::new(true);
        let stop_calls = AtomicUsize::new(0);
        let clear_calls = AtomicUsize::new(0);

        // First detach attempt fails in stop_tun: MUST stay `Detaching` and keep protector pinned.
        let err = drive_external_tun_detach(
            &tun_state,
            &protected_egress,
            || {
                stop_calls.fetch_add(1, Ordering::SeqCst);
                async { Err::<(), _>("tun_close_timeout") }
            },
            || {
                clear_calls.fetch_add(1, Ordering::SeqCst);
                Ok::<bool, &str>(false)
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err, ERR_RUNTIME_TUN_STOP_FAILED);
        assert_eq!(stop_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            clear_calls.load(Ordering::SeqCst),
            0,
            "protector pin must NOT be cleared before TUN close is confirmed"
        );
        assert_eq!(
            ExternalTunState::from_u8(tun_state.load(Ordering::Acquire)),
            ExternalTunState::Detaching
        );
        assert!(
            protected_egress.load(Ordering::Acquire),
            "protected_egress must remain true while TUN close is unconfirmed"
        );

        // Retry MUST invoke stop_tun again on the original controller; on confirmed Ok(()),
        // it transitions to Detached and clears the protector pin.
        drive_external_tun_detach(
            &tun_state,
            &protected_egress,
            || {
                stop_calls.fetch_add(1, Ordering::SeqCst);
                async { Ok::<(), &str>(()) }
            },
            || {
                clear_calls.fetch_add(1, Ordering::SeqCst);
                Ok::<bool, &str>(false)
            },
        )
        .await
        .expect("retry after transient TUN stop fault must confirm detachment");
        assert_eq!(stop_calls.load(Ordering::SeqCst), 2);
        assert_eq!(clear_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            ExternalTunState::from_u8(tun_state.load(Ordering::Acquire)),
            ExternalTunState::Detached
        );
        assert!(!protected_egress.load(Ordering::Acquire));

        // Subsequent detach on already-Detached state is a clean no-op (does not re-drive stop_tun).
        drive_external_tun_detach(
            &tun_state,
            &protected_egress,
            || {
                stop_calls.fetch_add(1, Ordering::SeqCst);
                async { Ok::<(), &str>(()) }
            },
            || {
                clear_calls.fetch_add(1, Ordering::SeqCst);
                Ok::<bool, &str>(false)
            },
        )
        .await
        .unwrap();
        assert_eq!(stop_calls.load(Ordering::SeqCst), 2);
        assert_eq!(clear_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn external_tun_detach_preserves_default_network_protection() {
        let tun_state = AtomicU8::new(ExternalTunState::Attached as u8);
        let protected_egress = AtomicBool::new(true);
        let closed = AtomicBool::new(false);

        drive_external_tun_detach(
            &tun_state,
            &protected_egress,
            || async {
                closed.store(true, Ordering::Release);
                Ok::<(), &str>(())
            },
            || {
                assert!(closed.load(Ordering::Acquire));
                Ok::<bool, &str>(true)
            },
        )
        .await
        .unwrap();
        assert!(protected_egress.load(Ordering::Acquire));
        assert_eq!(
            ExternalTunState::from_u8(tun_state.load(Ordering::Acquire)),
            ExternalTunState::Detached
        );
    }

    /// Serialize unit tests that saturate the process-global `MAX_PROBE_OPERATIONS` (8)
    /// semaphore in `zero_runtime::reserve_probe()` so parallel `cargo test` threads
    /// cannot deadlock each other on the shared 8-permit limiter.
    async fn diagnostic_probe_test_lock() -> tokio::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::Mutex::new(())).lock().await
    }

    #[tokio::test]
    async fn p1_07_timed_out_diagnostic_caller_cancels_in_flight_probe_and_bounds_queue() {
        let _serial = diagnostic_probe_test_lock().await;
        use tokio::io::AsyncReadExt;

        // 1. Create a stalling TCP listener that accepts connections and notifies us when a
        //    probe connects, then waits until the client drops/closes the socket (EOF).
        let stall_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stall_port = stall_listener.local_addr().unwrap().port();
        let (connected_tx, connected_rx) = tokio::sync::oneshot::channel::<()>();
        let (closed_tx, mut closed_rx) = tokio::sync::oneshot::channel::<()>();
        let accept_task = tokio::spawn(async move {
            let (mut sock, _) = stall_listener.accept().await.unwrap();
            let _ = connected_tx.send(());
            let mut buf = [0u8; 256];
            loop {
                match sock.read(&mut buf).await {
                    Ok(0) | Err(_) => {
                        let _ = closed_tx.send(());
                        break;
                    }
                    Ok(_) => {}
                }
            }
        });

        let config_json = serde_json::json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } }
        });
        let mut owner = RuntimeOwner::start_with_options(
            RuntimeConfig::parse(&config_json.to_string()).unwrap(),
            StartOptions {
                wait_ready: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let control = owner.control();
        let identity = control.status().identity.unwrap();
        let admin = AuthContext {
            subject: Some("p1-07-cancel-test".into()),
            permissions: vec![Permission::Admin, Permission::Read],
        };

        // Start a stalling diagnostic probe with a short caller timeout so the caller
        // drops its oneshot receiver while the probe is actively waiting on the socket.
        let stall_cmd: zero_api::CommandRequest = serde_json::from_value(serde_json::json!({
            "method": "diagnostics.probe_outbound",
            "params": {
                "target_tag": "direct",
                "url": format!("http://127.0.0.1:{stall_port}/generate_204")
            }
        }))
        .unwrap();

        let probe_handle = {
            let c = control.clone();
            let id = identity.clone();
            let auth = admin.clone();
            let connected = tokio::time::timeout(Duration::from_secs(3), connected_rx);
            tokio::spawn(async move {
                {
                    // One caller deadline, including admission and connect. If both
                    // signals are ready, a late accept cannot prove an in-flight call.
                    let call = tokio::time::timeout(
                        Duration::from_millis(120),
                        c.command(&id, &auth, stall_cmd),
                    );
                    tokio::pin!(call);
                    tokio::select! {
                        biased;
                        result = &mut call => match result {
                            Ok(_) => panic!("probe returned before accept"),
                            Err(_) => panic!("caller timed out before accept"),
                        },
                        receipt = connected => {
                            receipt.expect("probe must connect").expect("accept task dropped");
                        }
                    }
                    tokio::select! {
                        biased;
                        _ = &mut closed_rx => panic!("probe closed before caller timeout"),
                        result = &mut call => assert!(result.is_err(), "probe returned early"),
                    }
                } // Drop the timed-out command (including its reply receiver) now.
                tokio::time::timeout(Duration::from_secs(2), closed_rx)
                    .await
                    .expect("dropping diagnostic caller must close the same socket within 2s")
                    .expect("closed channel dropped");
            })
        };
        probe_handle.await.unwrap();
        accept_task.await.unwrap();

        let burst_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let burst_addr = burst_listener.local_addr().unwrap();
        let probe = |index: usize| {
            serde_json::from_value(serde_json::json!({
                "method": "diagnostics.probe_outbound",
                "params": {
                    "target_tag": "direct",
                    "url": format!("http://{burst_addr}/burst-{index}")
                }
            }))
            .unwrap()
        };

        // Send in mailbox order so overflow cannot be mistaken for any of the first 48.
        let gate = Arc::new(DiagnosticGate {
            entered: tokio::sync::Semaphore::new(0),
            release: tokio::sync::Semaphore::new(0),
        });
        assert!(owner.shared.diagnostic_gate.set(gate.clone()).is_ok());
        let mut waiters = (0..48)
            .map(|index| {
                let (reply, receive) = oneshot::channel();
                owner
                    .requests
                    .try_send(Request {
                        expected: Some(identity.clone()),
                        operation: Operation::Command(probe(index), reply),
                    })
                    .unwrap_or_else(|_| panic!("owner mailbox must accept diagnostic {index}"));
                receive
            })
            .collect::<Vec<_>>();
        tokio::time::timeout(Duration::from_secs(3), gate.entered.acquire_many(24))
            .await
            .expect("24 commands must enter execution before Core admission")
            .unwrap()
            .forget();
        assert!(tokio::time::timeout(Duration::from_millis(50), gate.entered.acquire())
            .await
            .is_err(), "the 25th command must wait");
        gate.release.add_permits(48);
        let _held_sockets = tokio::time::timeout(Duration::from_secs(3), async {
            let mut held = Vec::new();
            for _ in 0..8 {
                held.push(burst_listener.accept().await.unwrap().0);
            }
            held
        })
        .await
        .expect("8 actual Core probes must reach the server concurrently");
        assert!(
            tokio::time::timeout(Duration::from_millis(50), burst_listener.accept())
                .await
                .is_err(),
            "the ninth probe must wait for Core admission"
        );
        assert_eq!(gate.entered.available_permits(), 0);

        let overflow = tokio::time::timeout(
            Duration::from_secs(1),
            control.command(&identity, &admin, probe(48)),
        )
        .await
        .expect("49th diagnostic command must return promptly");
        assert!(matches!(overflow, Err(Error::Busy)));
        for (index, reply) in waiters.iter_mut().enumerate() {
            assert!(
                matches!(reply.try_recv(), Err(oneshot::error::TryRecvError::Empty)),
                "diagnostic {} must be admitted and still pending",
                index + 1
            );
        }

        tokio::time::timeout(
            Duration::from_secs(1),
            control.query(
                &identity,
                &admin,
                zero_api::QueryRequest::Capabilities(Default::default()),
            ),
        )
        .await
        .expect("query must not wait for a diagnostic slot")
        .unwrap();
        let stopped = tokio::time::timeout(Duration::from_secs(3), owner.shutdown())
            .await
            .expect("stop must not wait for the probe deadline")
            .unwrap();
        assert_eq!(stopped.phase, Phase::Stopped);
        for reply in waiters {
            assert!(matches!(reply.await, Ok(Err(Error::NotSubmitted))));
        }
    }

    #[tokio::test]
    async fn diagnostic_probe_outbound_passes_through_structured_diagnostics_json() {
        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed_listener.local_addr().unwrap().port();
        drop(closed_listener);

        let http_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_port = http_listener.local_addr().unwrap().port();
        let http_server = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            if let Ok((mut socket, _)) = http_listener.accept().await {
                let mut req = [0_u8; 512];
                let _ = socket.read(&mut req).await;
                let _ = socket
                    .write_all(b"HTTP/1.1 9X9 Bad canary-mobile.invalid\r\n\r\n")
                    .await;
                let _ = socket.shutdown().await;
            }
        });

        let config = RuntimeConfig::parse(
            r#"{
                "inbounds": [],
                "outbounds": [{ "tag": "direct-probe", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } }
            }"#,
        )
        .unwrap();
        let mut owner = RuntimeOwner::start_with_options(
            config,
            StartOptions {
                wait_ready: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let control = owner.control();
        let identity = control.status().identity.unwrap();
        let admin = AuthContext {
            subject: Some("mobile-probe-diag-test".into()),
            permissions: vec![Permission::Admin],
        };

        let connect_cmd: zero_api::CommandRequest = serde_json::from_value(serde_json::json!({
            "method": "diagnostics.probe_outbound",
            "params": {
                "target_tag": "direct-probe",
                "url": format!("http://127.0.0.1:{closed_port}/generate_204"),
            }
        }))
        .unwrap();
        let connect_resp = control.command(&identity, &admin, connect_cmd).await.unwrap();
        let connect_json = serde_json::to_value(&connect_resp).unwrap();
        assert_eq!(connect_json["result"]["failure_stage"], "connect_socket", "{connect_json}");
        assert_eq!(connect_json["result"]["dial_operation"], "connect_socket", "{connect_json}");
        assert_eq!(connect_json["result"]["dial_io_kind"], "connection_refused", "{connect_json}");

        let http_cmd: zero_api::CommandRequest = serde_json::from_value(serde_json::json!({
            "method": "diagnostics.probe_outbound",
            "params": {
                "target_tag": "direct-probe",
                "url": format!("http://127.0.0.1:{http_port}/generate_204"),
            }
        }))
        .unwrap();
        let http_resp = control.command(&identity, &admin, http_cmd).await.unwrap();
        let http_json = serde_json::to_value(&http_resp).unwrap();
        assert_eq!(http_json["result"]["failure_stage"], "http", "{http_json}");
        assert!(http_json["result"].get("dial_operation").is_none(), "{http_json}");
        assert_eq!(http_json["result"]["dial_io_kind"], "invalid_data", "{http_json}");
        assert!(!http_json["result"]["failure_stage"].as_str().unwrap().contains("canary-mobile.invalid"));

        let _ = http_server.await;
        let stopped = owner.shutdown().await.unwrap();
        assert_eq!(stopped.phase, Phase::Stopped);
    }
}
#[tokio::test]
async fn android_reuses_only_disposed_proxy_without_an_unconfirmed_tun() {
    for tun in [ExternalTunState::Detached, ExternalTunState::Detaching] {
        let config = RuntimeConfig::parse(
            r#"{"inbounds":[],"route":{"rules":[],"final":{"type":"direct"}}}"#,
        )
        .unwrap();
        let mut owner = RuntimeOwner::start_with_options(config, StartOptions::default())
            .await
            .unwrap();
        let retired = owner.shutdown().await.unwrap();
        // Model the same completed owner with an engine drain error instead
        // of a clean receipt. The actual owner thread still has to join.
        owner
            .shared
            .external_tun_state
            .store(tun as u8, Ordering::Release);
        owner
            .shared
            .set_last_error(Some(ERR_RUNTIME_STOP_FAILED.into()));
        publish(
            &owner.shared,
            Phase::Failed,
            retired.identity,
            Some(Error::CoreFailure),
        );
        let result = owner.shutdown_android().await;
        if tun == ExternalTunState::Detached {
            assert_eq!(result.unwrap().phase, Phase::Stopped);
            assert!(owner.thread.is_none());
        } else {
            assert!(matches!(result, Err(Error::CoreFailure)));
            assert!(owner.thread.is_some());
        }
    }
}
