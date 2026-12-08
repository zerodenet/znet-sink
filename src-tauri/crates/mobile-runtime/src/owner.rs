use crate::{
    control::{Operation, Request},
    ControlHandle, Error, Identity, Phase, RuntimeConfig, SocketProtector, Status,
};
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::os::fd::OwnedFd;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};
use zero_api::{CommandService, QueryService};
use zero_engine::EngineHandle;
use zero_proxy::{Proxy, ProxyHandle};

// Full-feature Zero config/protocol paths need an explicit native stack budget;
// production ownership must not depend on test-harness RUST_MIN_STACK.
const NATIVE_STACK_BYTES: usize = 16 * 1024 * 1024;
const READY_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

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
}

pub(crate) struct Shared {
    pub(crate) status: watch::Sender<Status>,
    stop: watch::Sender<bool>,
    external_tun_attached: AtomicBool,
    protected_egress: AtomicBool,
    dns_hijack: AtomicBool,
    dns_confirmed: AtomicBool,
    network_generation: AtomicU64,
    last_error: Mutex<Option<String>>,
}

impl Shared {
    pub(crate) fn evidence_snapshot(&self) -> RuntimeEvidenceSnapshot {
        let status = self.status.borrow().clone();
        let proxy_running = status.phase == Phase::Spawned;
        RuntimeEvidenceSnapshot {
            phase: status.phase,
            identity: status.identity,
            proxy_running,
            external_tun_attached: proxy_running
                && self.external_tun_attached.load(Ordering::Acquire),
            protected_egress: proxy_running && self.protected_egress.load(Ordering::Acquire),
            dns_hijack: proxy_running && self.dns_hijack.load(Ordering::Acquire),
            dns_confirmed: proxy_running && self.dns_confirmed.load(Ordering::Acquire),
            network_generation: self.network_generation.load(Ordering::Acquire),
            last_error: self.last_error.lock().ok().and_then(|guard| guard.clone()),
        }
    }

    fn set_last_error(&self, detail: Option<String>) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = detail;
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
        Self::start_with_options_with_executor(config, options, build_owner_executor)
            .await
            .map_err(|(error, _)| error)
    }

    async fn start_with_options_with_executor<F>(
        mut config: RuntimeConfig,
        options: StartOptions,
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
            status,
            stop,
            external_tun_attached: AtomicBool::new(false),
            protected_egress: AtomicBool::new(false),
            dns_hijack: AtomicBool::new(false),
            dns_confirmed: AtomicBool::new(false),
            network_generation: AtomicU64::new(0),
            last_error: Mutex::new(None),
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
                        drop(config);
                        background.set_last_error(Some(ERR_RUNTIME_EXECUTOR_UNAVAILABLE.into()));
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

fn publish(shared: &Shared, phase: Phase, identity: Option<Identity>, issue: Option<Error>) {
    shared.status.send_replace(Status {
        phase,
        identity,
        issue,
    });
}

type StartupSlot = Arc<Mutex<Option<oneshot::Sender<Result<(), Error>>>>>;

async fn run(
    config: RuntimeConfig,
    mut dns_configured: bool,
    options: StartOptions,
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
            return Err(issue);
        }
    };
    let identity = Identity {
        core_instance_id: proxy.engine().core_instance_id().into(),
        config_revision: proxy.engine().config_revision(),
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
        if running.wait_ready(deadline).await.is_err() {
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
            return Err(Error::CoreFailure);
        }
        shared.external_tun_attached.store(true, Ordering::Release);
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
    loop {
        if *stop.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = stop.changed() => break,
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
                    config_revision: proxy.engine().config_revision(),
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
                    Operation::Command(command, reply) => {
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
                        // Drain an already-dispatched acknowledged operation;
                        // caller cancellation is not kernel cancellation.
                        let result = handle
                            .execute_acknowledged(command)
                            .await
                            .map_err(|error| Error::Api(error.code));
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
                        shared.status.send_modify(|status| {
                            status.identity = Some(Identity {
                                core_instance_id: proxy.engine().core_instance_id().into(),
                                config_revision: proxy.engine().config_revision(),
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
                        if shared.external_tun_attached.load(Ordering::Acquire) {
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
                            if shared.protected_egress.swap(false, Ordering::AcqRel) {
                                let _ = handle.set_socket_protector(None);
                            }
                            protector_active = false;
                            shared
                                .network_generation
                                .store(handle.network_generation(), Ordering::Release);
                            shared.set_last_error(Some(ERR_RUNTIME_TUN_FAILED.into()));
                            let _ = reply.send(Err(Error::CoreFailure));
                            continue;
                        }
                        shared.external_tun_attached.store(true, Ordering::Release);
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
                        let mut stop_tun_failed = false;
                        if shared.external_tun_attached.swap(false, Ordering::AcqRel)
                            && handle.stop_tun().await.is_err()
                        {
                            shared.set_last_error(Some(ERR_RUNTIME_TUN_STOP_FAILED.into()));
                            stop_tun_failed = true;
                        }
                        requested_tun_dns_hijack = None;
                        shared.dns_hijack.store(false, Ordering::Release);
                        shared.dns_confirmed.store(false, Ordering::Release);
                        if !stop_tun_failed
                            && shared.protected_egress.swap(false, Ordering::AcqRel)
                        {
                            if handle.set_socket_protector(None).is_err() {
                                shared.protected_egress.store(true, Ordering::Release);
                                shared.set_last_error(Some(ERR_RUNTIME_TUN_STOP_FAILED.into()));
                                stop_tun_failed = true;
                            } else {
                                protector_active = false;
                            }
                        }
                        shared
                            .network_generation
                            .store(handle.network_generation(), Ordering::Release);
                        if stop_tun_failed {
                            let _ = reply.send(Err(Error::CoreFailure));
                        } else {
                            shared.set_last_error(None);
                            let _ = reply.send(Ok(shared.evidence_snapshot()));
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
    publish(
        &shared,
        Phase::Stopping,
        Some(Identity {
            core_instance_id: proxy.engine().core_instance_id().into(),
            config_revision: proxy.engine().config_revision(),
        }),
        None,
    );
    // Stop external TUN first and wait for native descriptor closure, then shut down
    // the proxy runtime while keeping the SocketProtector active until all in-flight
    // network tasks have drained. Only clear the protector AFTER shutdown completes.
    let mut stop_tun_failed = false;
    if shared.external_tun_attached.swap(false, Ordering::AcqRel)
        && handle.stop_tun().await.is_err()
    {
        shared.set_last_error(Some(ERR_RUNTIME_TUN_STOP_FAILED.into()));
        stop_tun_failed = true;
    }
    shared.dns_hijack.store(false, Ordering::Release);
    shared.dns_confirmed.store(false, Ordering::Release);
    let result = running.shutdown().await;
    if shared.protected_egress.swap(false, Ordering::AcqRel) {
        let _ = handle.set_socket_protector(None);
    }
    if result.is_err() {
        shared.set_last_error(Some(ERR_RUNTIME_STOP_FAILED.into()));
    }
    let final_identity = Identity {
        core_instance_id: proxy.engine().core_instance_id().into(),
        config_revision: proxy.engine().config_revision(),
    };
    drop(handle);
    drop(proxy);
    publish(
        &shared,
        Phase::Disposing,
        Some(final_identity.clone()),
        None,
    );
    match (stop_tun_failed, result) {
        (false, Ok(())) => Ok(final_identity),
        _ => Err(Error::CoreFailure),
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
        let mut owner = RuntimeOwner::start(config).await.unwrap();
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
}
