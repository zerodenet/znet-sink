//! Android JNI exports for `org.zerodenet.znetsink.nativeio.NativeVpnRuntime`.
//!
//! Security & resource-safety invariants:
//! 1. `extern "system"` JNI entry points are wrapped in
//!    `std::panic::catch_unwind` so a Rust panic can NEVER unwind across FFI;
//!    caught panics clear any pending Java exception and return structured JSON/0.
//! 2. `nativeStart` receives `android.os.ParcelFileDescriptor`, detaches the raw
//!    FD inside `catch_unwind`, and immediately wraps it in `OwnedFd::from_raw_fd`
//!    so every early exit or panic closes the descriptor strictly once, while any
//!    failure before `detachFd()` is closed by Kotlin's `parcelFd.use { ... }`.
//! 3. `JniSocketProtector` is strictly fail-closed: only a clean JNI call returning
//!    `JNI_TRUE` with no pending Java exception yields `Ok(())`.
//! 4. `SocketProtector` is installed strictly before `Proxy::spawn()` and remains
//!    installed until after `RunningProxy::shutdown().await` completes.
//! 5. Global runtime ownership uses an explicit fail-closed state machine
//!    (`Idle` / `Starting` / `Running` / `Stopping`): a timed-out `nativeStop`
//!    stays `Stopping`, subsequent stops wait or report `stopped: false`, and
//!    any `nativeStart` while `Stopping` fails closed without starting a second core.

use std::io;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jni::objects::{GlobalRef, JClass, JMethodID, JObject, JString, JValue};
use jni::signature::{Primitive, ReturnType};
use jni::sys::jvalue;
use jni::sys::{jint, jlong, jstring};
use jni::{JNIEnv, JavaVM};
use zero_api::{AuthContext, CommandRequest, Permission, QueryRequest};

use crate::android_bridge::{
    owner_shutdown_to_stop_outcome, prepare_android_config_with_dns_hijack,
    prepare_android_probe_runtime_config, runtime_error_code, sanitize_json_error,
    sanitize_last_error, validate_tun_params, AndroidFetchSessions, BeginStartOutcome,
    ControlEnvelope, FetchStartReceipt, FetchStopReceipt, RuntimeSlot, RuntimeSlotState,
    SnapshotReceipt, StartReceipt, StartWithTimeoutError, StopOutcome, StopReceipt,
    DEFAULT_TUN_TAG, PREVIOUS_RUNTIME_STOP_UNCONFIRMED, START_TIMEOUT_IN_PROGRESS,
    STOP_TIMEOUT_IN_PROGRESS,
};
use crate::{
    core_version, ControlHandle, ExternalTunSpec, RawSocketDescriptor, RuntimeFailureEvidence,
    RuntimeOwner, SocketProtector, StartOptions,
};

const BRIDGE_CALL_TIMEOUT: Duration = Duration::from_secs(30);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);

fn attach_stage_evidence(
    mut receipt: StartReceipt,
    evidence: Option<RuntimeFailureEvidence>,
) -> StartReceipt {
    if let Some(evidence) = evidence {
        if let Some(stage) = evidence.stage {
            if crate::owner::RUNTIME_FAILURE_STAGES.contains(&stage) {
                receipt.failure_stage = Some(stage.to_owned());
                receipt.failure_stage_ms = evidence.stage_ms;
            }
        }
    }
    receipt
}

struct ActiveAndroidRuntime {
    owner: RuntimeOwner,
    control: ControlHandle,
    profile_id: String,
    managed_http_proxy_port: Option<u16>,
}

struct ActiveProbeRuntime {
    owner: RuntimeOwner,
    control: ControlHandle,
    #[allow(dead_code)]
    profile_id: String,
}

static ACTIVE: OnceLock<RuntimeSlot<ActiveAndroidRuntime>> = OnceLock::new();
static PROBE_ACTIVE: OnceLock<RuntimeSlot<ActiveProbeRuntime>> = OnceLock::new();
static FETCH: OnceLock<AndroidFetchSessions> = OnceLock::new();
static BRIDGE_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn active_slot() -> &'static RuntimeSlot<ActiveAndroidRuntime> {
    ACTIVE.get_or_init(RuntimeSlot::new)
}

fn probe_slot() -> &'static RuntimeSlot<ActiveProbeRuntime> {
    PROBE_ACTIVE.get_or_init(RuntimeSlot::new)
}

fn fetch_sessions() -> &'static AndroidFetchSessions {
    FETCH.get_or_init(AndroidFetchSessions::default)
}

fn bridge_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    if let Some(rt) = BRIDGE_RT.get() {
        return Ok(rt);
    }
    let created = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("znet-jni-bridge")
        .enable_all()
        .build()
        .map_err(|error| format!("failed to initialize JNI bridge runtime: {error}"))?;
    let _ = BRIDGE_RT.set(created);
    BRIDGE_RT
        .get()
        .ok_or_else(|| "JNI bridge runtime unavailable".to_owned())
}

/// Fail-closed bridge to VpnService.protect or the default-network binder.
struct JniSocketProtector {
    vm: Arc<JavaVM>,
    endpoint: GlobalRef,
    // JNI method IDs are valid only while their defining class is live.
    _class: GlobalRef,
    protect: JMethodID,
    label: &'static str,
    default_network: bool,
    skip_loopback_tcp: bool,
}

impl JniSocketProtector {
    fn new_default(env: &mut JNIEnv<'_>, endpoint: &JObject<'_>) -> Result<Self, String> {
        Self::lookup(env, endpoint, "Android default network", true)
    }

    fn new_vpn(env: &mut JNIEnv<'_>, endpoint: &JObject<'_>) -> Result<Self, String> {
        Self::lookup(env, endpoint, "VpnService.protect(fd)", false)
    }

    fn lookup(
        env: &mut JNIEnv<'_>,
        endpoint: &JObject<'_>,
        label: &'static str,
        default_network: bool,
    ) -> Result<Self, String> {
        if endpoint.is_null() {
            return Err(format!("{label} socket protector unavailable"));
        }
        let result = env.with_local_frame(4, |env| -> jni::errors::Result<Self> {
            let class = env.get_object_class(endpoint)?;
            let (method, signature) = if default_network { ("protectStatus", "(I)I") } else { ("protect", "(I)Z") };
            let protect = env.get_method_id(&class, method, signature)?;
            Ok(Self {
                vm: Arc::new(env.get_java_vm()?),
                endpoint: env.new_global_ref(endpoint)?,
                _class: env.new_global_ref(class)?,
                protect,
                label,
                default_network,
                skip_loopback_tcp: false,
            })
        });
        if env.exception_check().unwrap_or(true) {
            let _ = env.exception_clear();
            return Err(format!("{label} socket protector lookup failed"));
        }
        result.map_err(|_| format!("{label} socket protector unavailable"))
    }

    fn for_isolated_session(env: &mut JNIEnv<'_>, endpoint: &JObject<'_>) -> Result<Self, String> {
        let mut protector = Self::new_default(env, endpoint)?;
        // The concrete loopback socket never traverses a physical network.
        // All other sockets still invoke this Java receiver; it selects the
        // current Network at call time. Rust caches no Network or bind result.
        protector.skip_loopback_tcp = true;
        Ok(protector)
    }

    fn attempt(&self, fd: RawSocketDescriptor) -> io::Result<jint> {
        if fd < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot protect negative file descriptor",
            ));
        }
        let mut env = self.vm.attach_current_thread_as_daemon().map_err(|error| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("JNI attach failed in protect_fd: {error}"),
            )
        })?;
        // SAFETY: the method was resolved on this exact receiver's class as
        // an instance method with the return type selected below; both globals
        // outlive the call. This frame returns before any retry can await.
        let primitive = if self.default_network { Primitive::Int } else { Primitive::Boolean };
        let call_result = unsafe {
            env.call_method_unchecked(
                &self.endpoint,
                self.protect,
                ReturnType::Primitive(primitive),
                &[jvalue { i: fd }],
            )
        };
        if env.exception_check().unwrap_or(true) {
            let _ = env.exception_clear();
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} socket protection threw a Java exception", self.label),
            ));
        }
        match call_result.and_then(|value| {
            if self.default_network { value.i() } else { value.z().map(|allowed| if allowed { 0 } else { -1 }) }
        }) {
            Ok(status) => Ok(status),
            Err(error) => {
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_clear();
                }
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("{} socket protection JNI error: {error}", self.label),
                ))
            }
        }
    }
}

impl SocketProtector for JniSocketProtector {
    fn tun_package_name(
        &self,
        protocol: u8,
        local: std::net::SocketAddr,
        remote: std::net::SocketAddr,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send + '_>> {
        Box::pin(async move {
            if self.default_network || !matches!(protocol, 6 | 17) || local.is_ipv4() != remote.is_ipv4() {
                return None;
            }
            let vm = self.vm.clone();
            let service = self.endpoint.clone();
            crate::package_lookup::bounded(move || {
                let mut env = vm.attach_current_thread_as_daemon().ok()?;
                let result = env.with_local_frame(12, |env| -> jni::errors::Result<Option<String>> {
                    let (src, src_scope) = raw_address(local);
                    let (dst, dst_scope) = raw_address(remote);
                    let src = env.byte_array_from_slice(&src)?;
                    let dst = env.byte_array_from_slice(&dst)?;
                    let value = env.call_method(
                        &service,
                        "tunPackageName",
                        "(I[BII[BII)Ljava/lang/String;",
                        &[
                            JValue::Int(protocol.into()),
                            JValue::Object(&src),
                            JValue::Int(local.port().into()),
                            JValue::Int(src_scope),
                            JValue::Object(&dst),
                            JValue::Int(remote.port().into()),
                            JValue::Int(dst_scope),
                        ],
                    )?.l()?;
                    if value.is_null() {
                        return Ok(None);
                    }
                    let value = JString::from(value);
                    let name: String = env.get_string(&value)?.into();
                    Ok((!name.is_empty()).then_some(name))
                });
                if env.exception_check().unwrap_or(true) {
                    let _ = env.exception_clear();
                    return None;
                }
                result.ok().flatten()
            }).await
        })
    }

    fn requires_loopback_tcp_protection(&self) -> bool {
        !self.skip_loopback_tcp
    }

    fn protect_fd(&self, fd: RawSocketDescriptor) -> io::Result<()> {
        let start = std::time::Instant::now();
        let status = self.attempt(fd);
        if start.elapsed() >= crate::protect_retry::BUDGET {
            return Err(crate::protect_retry::expired());
        }
        match status? {
            0 => Ok(()),
            status => Err(crate::protect_retry::rejected(status)),
        }
    }

    fn protect_fd_async<'a>(
        &'a self,
        fd: std::os::fd::BorrowedFd<'a>,
        deadline: Option<tokio::time::Instant>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<()>> + Send + 'a>> {
        use std::os::fd::AsRawFd;
        Box::pin(crate::protect_retry::protect(deadline, move || self.attempt(fd.as_raw_fd())))
    }
}

fn raw_address(addr: std::net::SocketAddr) -> (Vec<u8>, jint) {
    match addr {
        std::net::SocketAddr::V4(v4) => (v4.ip().octets().to_vec(), 0),
        std::net::SocketAddr::V6(v6) => (v6.ip().octets().to_vec(), v6.scope_id() as jint),
    }
}

fn to_jstring(env: &mut JNIEnv<'_>, text: &str) -> jstring {
    match env.new_string(text) {
        Ok(value) => value.into_raw(),
        Err(_) => {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            std::ptr::null_mut()
        }
    }
}

fn jni_string_guard<'local>(
    env: &mut JNIEnv<'local>,
    panic_fallback: impl FnOnce() -> String,
    body: impl FnOnce(&mut JNIEnv<'local>) -> String,
) -> jstring {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let output = body(env);
        to_jstring(env, &output)
    })) {
        Ok(ptr) => ptr,
        Err(_) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = env.exception_clear();
            let fallback = panic_fallback();
            to_jstring(env, &fallback)
        }))
        .unwrap_or(std::ptr::null_mut()),
    }
}

fn read_jstring(env: &mut JNIEnv<'_>, value: JString<'_>) -> Result<String, String> {
    if value.is_null() {
        return Err("null JNI string argument".to_owned());
    }
    env.get_string(&value).map(Into::into).map_err(|error| {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        format!("failed to read JNI string: {error}")
    })
}

fn read_optional_jstring(
    env: &mut JNIEnv<'_>,
    value: JString<'_>,
) -> Result<Option<String>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let text = read_jstring(env, value)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_owned()))
    }
}

fn detach_tun_fd<'local>(
    env: &mut JNIEnv<'local>,
    tun_pfd: &JObject<'local>,
) -> Result<OwnedFd, String> {
    if tun_pfd.is_null() {
        return Err("tunPfd must not be null".to_owned());
    }
    let call_result = env.call_method(tun_pfd, "detachFd", "()I", &[]);
    if env.exception_check().unwrap_or(true) {
        let _ = env.exception_clear();
        return Err("ParcelFileDescriptor.detachFd() threw a Java exception".to_owned());
    }
    let raw_fd = call_result.and_then(|value| value.i()).map_err(|error| {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        format!("ParcelFileDescriptor.detachFd() JNI error: {error}")
    })?;
    if raw_fd < 0 {
        return Err(format!("invalid negative TUN file descriptor: {raw_fd}"));
    }
    // SAFETY: `ParcelFileDescriptor.detachFd()` succeeded with no pending Java
    // exception and transferred sole ownership of this non-negative FD to Rust.
    Ok(unsafe { OwnedFd::from_raw_fd(raw_fd as RawFd) })
}

async fn shutdown_owner_outcome(mut owner: RuntimeOwner) -> StopOutcome {
    let prev_identity = owner.status().identity;
    let shutdown_result = owner.shutdown_android().await;
    let last_error = owner.evidence().last_error;
    owner_shutdown_to_stop_outcome(shutdown_result, prev_identity, last_error.as_deref())
}

fn stop_active_runtime(rt: &tokio::runtime::Runtime) -> StopReceipt {
    active_slot().stop_with_timeout(
        rt,
        SHUTDOWN_TIMEOUT,
        |active| {
            let id = active.owner.status().identity;
            (
                id.as_ref().map(|i| i.core_instance_id.clone()),
                id.as_ref().map(|i| i.config_revision.to_string()),
            )
        },
        |active| shutdown_owner_outcome(active.owner),
    )
}

fn stop_probe_runtime(rt: &tokio::runtime::Runtime) -> StopReceipt {
    probe_slot().stop_with_timeout(
        rt,
        SHUTDOWN_TIMEOUT,
        |active| {
            let id = active.owner.status().identity;
            (
                id.as_ref().map(|i| i.core_instance_id.clone()),
                id.as_ref().map(|i| i.config_revision.to_string()),
            )
        },
        |active| shutdown_owner_outcome(active.owner),
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeCoreVersion<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    jni_string_guard(&mut env, String::new, |_env| core_version().to_owned())
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeStart<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    vpn_service: JObject<'local>,
    tun_pfd: JObject<'local>,
    profile_id: JString<'local>,
    config_json: JString<'local>,
    tun_mtu: jint,
    tun_ipv4: JString<'local>,
    tun_ipv6: JString<'local>,
    dns_hijack: jint,
    default_network: JObject<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            serde_json::to_string(&StartReceipt::err("native panic in nativeStart")).unwrap_or_else(
                |_| r#"{"ok":false,"error":"native panic in nativeStart"}"#.to_owned(),
            )
        },
        |env| {
            let explicit_dns_hijack = match dns_hijack {
                v if v > 0 => Some(true),
                0 => Some(false),
                _ => None,
            };
            let receipt = start_inner(
                env,
                vpn_service,
                tun_pfd,
                profile_id,
                config_json,
                tun_mtu,
                tun_ipv4,
                tun_ipv6,
                explicit_dns_hijack,
                default_network,
            );
            serde_json::to_string(&receipt).unwrap_or_else(|_| {
                r#"{"ok":false,"error":"failed to serialize start receipt"}"#.to_owned()
            })
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn start_inner<'local>(
    env: &mut JNIEnv<'local>,
    vpn_service: JObject<'local>,
    tun_pfd: JObject<'local>,
    profile_id: JString<'local>,
    config_json: JString<'local>,
    tun_mtu: jint,
    tun_ipv4: JString<'local>,
    tun_ipv6: JString<'local>,
    explicit_dns_hijack: Option<bool>,
    default_network: JObject<'local>,
) -> StartReceipt {
    // Proxy-only mode passes both `vpn_service` and `tun_pfd` as null so the
    // embedded Zero Core proxy can run independently without attaching Android VPN/TUN.
    let proxy_only = vpn_service.is_null() && tun_pfd.is_null();
    let fd = if proxy_only {
        None
    } else {
        if vpn_service.is_null() {
            return StartReceipt::err("vpnService must not be null");
        }
        // Detach and immediately wrap in `OwnedFd` right after entering `catch_unwind`
        // so every early return or panic closes the descriptor strictly once.
        match detach_tun_fd(env, &tun_pfd) {
            Ok(fd) => Some(fd),
            Err(error) => return StartReceipt::err(error),
        }
    };
    let profile_id = match read_jstring(env, profile_id) {
        Ok(value) if !value.trim().is_empty() => value.trim().to_owned(),
        Ok(_) => return StartReceipt::err("profileId must not be empty"),
        Err(error) => return StartReceipt::err(error),
    };
    let config_json = match read_jstring(env, config_json) {
        Ok(value) => value,
        Err(error) => return StartReceipt::err(error),
    };
    let tun_ipv4 = match read_jstring(env, tun_ipv4) {
        Ok(value) => value,
        Err(error) => return StartReceipt::err(error),
    };
    let tun_ipv6 = match read_optional_jstring(env, tun_ipv6) {
        Ok(value) => value,
        Err(error) => return StartReceipt::err(error),
    };

    let (mtu, ipv4, ipv6) = match validate_tun_params(tun_mtu, &tun_ipv4, tun_ipv6.as_deref()) {
        Ok(validated) => validated,
        Err(error) => return StartReceipt::err(error),
    };
    let prepared = match prepare_android_config_with_dns_hijack(&config_json, explicit_dns_hijack) {
        Ok(prepared) => prepared,
        Err(error) => return StartReceipt::err(error),
    };
    drop(config_json);

    let default_protector: Arc<dyn SocketProtector> =
        match JniSocketProtector::new_default(env, &default_network) {
            Ok(protector) => Arc::new(protector),
            Err(error) => return StartReceipt::err(error),
        };
    let protector = if proxy_only {
        default_protector.clone()
    } else {
        match JniSocketProtector::new_vpn(env, &vpn_service) {
            Ok(protector) => Arc::new(protector),
            Err(error) => return StartReceipt::err(error),
        }
    };

    let rt = match bridge_runtime() {
        Ok(rt) => rt,
        Err(error) => return StartReceipt::err(error),
    };

    // Reserve the slot fail-closed: if a previous stop is still in progress,
    // reject immediately instead of starting a second concurrent runtime.
    let start_generation = match active_slot().begin_start(profile_id.clone()) {
        Ok(BeginStartOutcome::Ready(generation)) => generation,
        Ok(BeginStartOutcome::MustStopRunning) => {
            let stop_receipt = stop_active_runtime(rt);
            if !(stop_receipt.ok && stop_receipt.stopped) {
                return StartReceipt::err(
                    stop_receipt
                        .error
                        .unwrap_or_else(|| STOP_TIMEOUT_IN_PROGRESS.to_owned()),
                );
            }
            match active_slot().begin_start(profile_id.clone()) {
                Ok(BeginStartOutcome::Ready(generation)) => generation,
                Ok(BeginStartOutcome::MustStopRunning) => {
                    return StartReceipt::err("previous_runtime_still_running");
                }
                Err(error) => return StartReceipt::err(error),
            }
        }
        Err(error) => return StartReceipt::err(error),
    };

    let dual_stack = ipv6.is_some();
    let options = StartOptions {
        protector: Some(protector),
        external_tun: fd.map(|fd| ExternalTunSpec {
            fd,
            addr: ipv4,
            mask: String::new(),
            secondary_addr: ipv6,
            mtu,
            tag: DEFAULT_TUN_TAG.to_owned(),
            dual_stack,
            dns_hijack: prepared.dns_hijack,
        }),
        strip_desktop_tun: true,
        wait_ready: true,
    };

    let owner = match active_slot().start_with_timeout(
        start_generation,
        rt,
        BRIDGE_CALL_TIMEOUT,
        RuntimeOwner::start_android_with_stage(
            prepared.runtime_config,
            options,
            default_protector,
        ),
        shutdown_owner_outcome,
    ) {
        Ok(owner) => owner,
        Err(StartWithTimeoutError::Failed((error, stage_evidence))) => {
            let receipt = StartReceipt::err(runtime_error_code(&error));
            return attach_stage_evidence(receipt, stage_evidence);
        }
        Err(StartWithTimeoutError::TimedOut) => {
            let receipt = StartReceipt::err(START_TIMEOUT_IN_PROGRESS);
            return receipt.with_fixed_stage("bridge_timeout", None);
        }
        Err(StartWithTimeoutError::Panicked) => {
            return StartReceipt::err("start_task_panicked");
        }
    };

    let evidence = owner.evidence();
    let start_verified = if proxy_only {
        evidence.proxy_running
    } else {
        evidence.proxy_running && evidence.external_tun_attached && evidence.protected_egress
    };
    if !start_verified {
        let detail = sanitize_last_error(evidence.last_error.as_deref())
            .unwrap_or_else(|| "runtime_start_failed".to_owned());
        let id = evidence.identity.clone();
        let _ = active_slot().fail_starting_with_shutdown(
            start_generation,
            owner,
            rt,
            SHUTDOWN_TIMEOUT,
            id.as_ref().map(|i| i.core_instance_id.clone()),
            id.as_ref().map(|i| i.config_revision.to_string()),
            shutdown_owner_outcome,
        );
        let receipt = StartReceipt::err(detail);
        let verified_stage = if proxy_only { "start_verified_proxy" } else { "start_verified_tun" };
        return receipt
            .with_owner_stage(&evidence)
            .with_fixed_stage_if_missing(verified_stage, None);
    }

    let receipt = StartReceipt::ok(
        profile_id.clone(),
        &evidence,
        prepared.managed_http_proxy_port,
    );
    let control = owner.control();
    let active = ActiveAndroidRuntime {
        owner,
        control,
        profile_id,
        managed_http_proxy_port: prepared.managed_http_proxy_port,
    };
    if let Err(uncommitted) = active_slot().commit_started(start_generation, active) {
        let id = uncommitted.owner.status().identity;
        let _ = active_slot().fail_starting_with_shutdown(
            start_generation,
            uncommitted.owner,
            rt,
            SHUTDOWN_TIMEOUT,
            id.as_ref().map(|i| i.core_instance_id.clone()),
            id.as_ref().map(|i| i.config_revision.to_string()),
            shutdown_owner_outcome,
        );
        return StartReceipt::err("runtime start superseded before commit");
    }
    receipt
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeAttachTun<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    vpn_service: JObject<'local>,
    tun_pfd: JObject<'local>,
    tun_mtu: jint,
    tun_ipv4: JString<'local>,
    tun_ipv6: JString<'local>,
    dns_hijack: jint,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            serde_json::to_string(&StartReceipt::err("native panic in nativeAttachTun"))
                .unwrap_or_else(|_| {
                    r#"{"ok":false,"error":"native panic in nativeAttachTun"}"#.to_owned()
                })
        },
        |env| {
            let explicit_dns_hijack = dns_hijack != 0;
            let receipt = attach_tun_inner(
                env,
                vpn_service,
                tun_pfd,
                tun_mtu,
                tun_ipv4,
                tun_ipv6,
                explicit_dns_hijack,
            );
            serde_json::to_string(&receipt).unwrap_or_else(|_| {
                r#"{"ok":false,"error":"failed to serialize attach receipt"}"#.to_owned()
            })
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn attach_tun_inner<'local>(
    env: &mut JNIEnv<'local>,
    vpn_service: JObject<'local>,
    tun_pfd: JObject<'local>,
    tun_mtu: jint,
    tun_ipv4: JString<'local>,
    tun_ipv6: JString<'local>,
    dns_hijack: bool,
) -> StartReceipt {
    if vpn_service.is_null() {
        return StartReceipt::err("vpnService must not be null");
    }
    let fd = match detach_tun_fd(env, &tun_pfd) {
        Ok(fd) => fd,
        Err(error) => return StartReceipt::err(error),
    };
    let tun_ipv4 = match read_jstring(env, tun_ipv4) {
        Ok(value) => value,
        Err(error) => return StartReceipt::err(error),
    };
    let tun_ipv6 = match read_optional_jstring(env, tun_ipv6) {
        Ok(value) => value,
        Err(error) => return StartReceipt::err(error),
    };
    let (mtu, ipv4, ipv6) = match validate_tun_params(tun_mtu, &tun_ipv4, tun_ipv6.as_deref()) {
        Ok(validated) => validated,
        Err(error) => return StartReceipt::err(error),
    };
    let protector = match JniSocketProtector::new_vpn(env, &vpn_service) {
        Ok(protector) => Arc::new(protector),
        Err(error) => return StartReceipt::err(error),
    };
    let rt = match bridge_runtime() {
        Ok(rt) => rt,
        Err(error) => return StartReceipt::err(error),
    };
    let running = active_slot().with_state(|state| match state {
        RuntimeSlotState::Running { runtime, .. } => Ok((
            runtime.control.clone(),
            runtime.profile_id.clone(),
            runtime.managed_http_proxy_port,
        )),
        RuntimeSlotState::Starting { .. } => Err("runtime_start_in_progress"),
        RuntimeSlotState::Stopping(_) => Err("previous_runtime_stop_in_progress"),
        RuntimeSlotState::Fenced { .. } => Err(PREVIOUS_RUNTIME_STOP_UNCONFIRMED),
        RuntimeSlotState::Idle => Err("not_running"),
    });
    let (control, profile_id, managed_http_proxy_port) = match running {
        Ok(info) => info,
        Err(code) => return StartReceipt::err(code),
    };
    let dual_stack = ipv6.is_some();
    let spec = ExternalTunSpec {
        fd,
        addr: ipv4,
        mask: String::new(),
        secondary_addr: ipv6,
        mtu,
        tag: DEFAULT_TUN_TAG.to_owned(),
        dual_stack,
        dns_hijack,
    };
    match rt.block_on(async {
        tokio::time::timeout(
            BRIDGE_CALL_TIMEOUT,
            control.attach_external_tun(protector, spec),
        )
        .await
    }) {
        Ok(Ok(evidence))
            if evidence.proxy_running
                && evidence.external_tun_attached
                && evidence.protected_egress =>
        {
            StartReceipt::ok(profile_id, &evidence, managed_http_proxy_port)
        }
        Ok(Ok(evidence)) => StartReceipt::err(
            sanitize_last_error(evidence.last_error.as_deref())
                .unwrap_or_else(|| "runtime_tun_failed".to_owned()),
        ),
        Ok(Err(error)) => StartReceipt::err(runtime_error_code(&error)),
        Err(_) => StartReceipt::err(START_TIMEOUT_IN_PROGRESS),
    }
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeDetachTun<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            r#"{"ok":false,"stopped":false,"wasRunning":false,"error":"native panic in nativeDetachTun"}"#
                .to_owned()
        },
        |_env| {
            let receipt = detach_tun_inner();
            serde_json::to_string(&receipt)
                .unwrap_or_else(|_| r#"{"ok":false,"stopped":false,"wasRunning":false}"#.to_owned())
        },
    )
}

fn detach_tun_inner() -> StopReceipt {
    let rt = match bridge_runtime() {
        Ok(rt) => rt,
        Err(error) => {
            return StopReceipt {
                ok: false,
                stopped: false,
                was_running: false,
                core_instance_id: None,
                config_revision: None,
                error: Some(error),
            };
        }
    };
    let target = active_slot().with_state(|state| match state {
        RuntimeSlotState::Idle => Ok(None),
        RuntimeSlotState::Running { runtime, .. } => {
            let evidence = runtime.owner.evidence();
            let id = evidence.identity.clone();
            Ok(Some((
                runtime.control.clone(),
                evidence.external_tun_attached,
                id.as_ref().map(|i| i.core_instance_id.clone()),
                id.as_ref().map(|i| i.config_revision.to_string()),
            )))
        }
        RuntimeSlotState::Starting { .. } => Err(("runtime_start_in_progress", None, None)),
        RuntimeSlotState::Stopping(stopping) => Err((
            STOP_TIMEOUT_IN_PROGRESS,
            stopping.core_instance_id.clone(),
            stopping.config_revision.clone(),
        )),
        RuntimeSlotState::Fenced {
            core_instance_id,
            config_revision,
            ..
        } => Err((
            PREVIOUS_RUNTIME_STOP_UNCONFIRMED,
            core_instance_id.clone(),
            config_revision.clone(),
        )),
    });
    let (control, had_tun, core_instance_id, config_revision) = match target {
        Ok(None) => {
            return StopReceipt {
                ok: true,
                stopped: true,
                was_running: false,
                core_instance_id: None,
                config_revision: None,
                error: None,
            };
        }
        Ok(Some(info)) => info,
        Err((code, core_instance_id, config_revision)) => {
            return StopReceipt {
                ok: false,
                stopped: false,
                was_running: true,
                core_instance_id,
                config_revision,
                error: Some(code.to_owned()),
            };
        }
    };
    match rt.block_on(async {
        tokio::time::timeout(SHUTDOWN_TIMEOUT, control.detach_external_tun()).await
    }) {
        Ok(Ok(evidence)) => {
            let id = evidence.identity;
            StopReceipt {
                ok: true,
                stopped: !evidence.external_tun_attached,
                was_running: had_tun,
                core_instance_id: id
                    .as_ref()
                    .map(|i| i.core_instance_id.clone())
                    .or(core_instance_id),
                config_revision: id
                    .as_ref()
                    .map(|i| i.config_revision.to_string())
                    .or(config_revision),
                error: None,
            }
        }
        Ok(Err(error)) => StopReceipt {
            ok: false,
            stopped: false,
            was_running: had_tun,
            core_instance_id,
            config_revision,
            error: Some(runtime_error_code(&error).to_owned()),
        },
        Err(_) => StopReceipt {
            ok: false,
            stopped: false,
            was_running: had_tun,
            core_instance_id,
            config_revision,
            error: Some(STOP_TIMEOUT_IN_PROGRESS.to_owned()),
        },
    }
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeStop<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            r#"{"ok":false,"stopped":false,"wasRunning":false,"error":"native panic in nativeStop"}"#
                .to_owned()
        },
        |_env| {
            let receipt = match bridge_runtime() {
                Ok(rt) => stop_active_runtime(rt),
                Err(error) => StopReceipt {
                    ok: false,
                    stopped: false,
                    was_running: false,
                    core_instance_id: None,
                    config_revision: None,
                    error: Some(error),
                },
            };
            serde_json::to_string(&receipt)
                .unwrap_or_else(|_| r#"{"ok":false,"stopped":false,"wasRunning":false}"#.to_owned())
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeStopExpected<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    expected_instance: JString<'local>,
    expected_revision: JString<'local>,
) -> jstring {
    jni_string_guard(&mut env,
        || r#"{"ok":false,"stopped":false,"wasRunning":false,"error":"native-stop-unconfirmed"}"#.into(),
        |env| {
            let result = (|| {
                let instance = read_jstring(env, expected_instance)?;
                let revision = read_jstring(env, expected_revision)?;
                let rt = bridge_runtime()?;
                Ok::<_, String>(active_slot().stop_with_timeout_expected(
                    rt, SHUTDOWN_TIMEOUT, Some((&instance, &revision)),
                    |active| {
                        let id = active.owner.status().identity;
                        (id.as_ref().map(|i| i.core_instance_id.clone()),
                         id.as_ref().map(|i| i.config_revision.to_string()))
                    },
                    |active| shutdown_owner_outcome(active.owner),
                ))
            })();
            match result {
                Ok(receipt) => serde_json::to_string(&receipt).unwrap_or_else(|_| r#"{"ok":false,"stopped":false,"error":"invalid-stop-receipt"}"#.into()),
                Err(_) => r#"{"ok":false,"stopped":false,"wasRunning":false,"error":"native-stop-unconfirmed"}"#.into(),
            }
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeNotifyNetworkChanged<
    'local,
>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jlong {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(rt) = bridge_runtime() else {
            return -1;
        };
        let control = active_slot().with_state(|state| match state {
            RuntimeSlotState::Running { runtime, .. } => Some(runtime.control.clone()),
            _ => None,
        });
        let Some(control) = control else {
            return 0;
        };
        match rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), control.notify_network_changed()).await
        }) {
            Ok(Ok(generation)) => generation as jlong,
            _ => -1,
        }
    })) {
        Ok(generation) => generation,
        Err(_) => {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = env.exception_clear();
            }));
            -1
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeSnapshot<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            serde_json::to_string(&SnapshotReceipt::failed("native panic in nativeSnapshot"))
                .unwrap_or_else(|_| {
                    r#"{"phase":"failed","proxyRunning":false,"lastError":"native panic in nativeSnapshot"}"#
                        .to_owned()
                })
        },
        |_env| {
            let snapshot = active_slot().with_state(|state| match state {
                RuntimeSlotState::Idle => SnapshotReceipt::stopped(),
                RuntimeSlotState::Starting { profile_id, .. } => {
                    SnapshotReceipt::starting(profile_id.clone())
                }
                RuntimeSlotState::Running { runtime, .. } => {
                    let evidence = runtime.owner.evidence();
                    SnapshotReceipt::from_evidence(
                        Some(runtime.profile_id.clone()),
                        runtime.managed_http_proxy_port,
                        &evidence,
                    )
                }
                RuntimeSlotState::Stopping(stopping) => SnapshotReceipt::stopping(
                    stopping.core_instance_id.clone(),
                    stopping.config_revision.clone(),
                    Some(stopping.reason.clone()),
                ),
                RuntimeSlotState::Fenced { error, .. } => SnapshotReceipt::failed(error.clone()),
            });
            serde_json::to_string(&snapshot)
                .unwrap_or_else(|_| r#"{"phase":"failed","proxyRunning":false}"#.to_owned())
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeQuery<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    request_json: JString<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            serde_json::to_string(&ControlEnvelope::err(
                "panic",
                "native panic in nativeQuery",
            ))
            .unwrap_or_else(|_| {
                r#"{"ok":false,"error":{"code":"panic","message":"native panic in nativeQuery"}}"#
                    .to_owned()
            })
        },
        |env| {
            let envelope = match read_jstring(env, request_json) {
                Ok(text) => execute_query(&text),
                Err(error) => ControlEnvelope::err("invalid_argument", error),
            };
            serde_json::to_string(&envelope).unwrap_or_else(|_| {
                r#"{"ok":false,"error":{"code":"internal","message":"serialize failed"}}"#
                    .to_owned()
            })
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeCommand<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    request_json: JString<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            serde_json::to_string(&ControlEnvelope::err(
                "panic",
                "native panic in nativeCommand",
            ))
            .unwrap_or_else(|_| {
                r#"{"ok":false,"error":{"code":"panic","message":"native panic in nativeCommand"}}"#
                    .to_owned()
            })
        },
        |env| {
            let envelope = match read_jstring(env, request_json) {
                Ok(text) => execute_command(&text),
                Err(error) => ControlEnvelope::err("invalid_argument", error),
            };
            serde_json::to_string(&envelope).unwrap_or_else(|_| {
                r#"{"ok":false,"error":{"code":"internal","message":"serialize failed"}}"#
                    .to_owned()
            })
        },
    )
}

fn active_control_handle() -> Result<ControlHandle, ControlEnvelope> {
    active_slot().with_state(|state| match state {
        RuntimeSlotState::Running { runtime, .. } => Ok(runtime.control.clone()),
        RuntimeSlotState::Stopping(_) => Err(ControlEnvelope::err(
            "stopping",
            "mobile runtime shutdown is in progress",
        )),
        RuntimeSlotState::Starting { .. } => Err(ControlEnvelope::err(
            "starting",
            "mobile runtime startup is in progress",
        )),
        RuntimeSlotState::Fenced { error, .. } => Err(ControlEnvelope::err(
            PREVIOUS_RUNTIME_STOP_UNCONFIRMED,
            error.clone(),
        )),
        RuntimeSlotState::Idle => Err(ControlEnvelope::err(
            "not_running",
            "mobile runtime is not running",
        )),
    })
}

fn execute_query(request_json: &str) -> ControlEnvelope {
    let request: QueryRequest = match serde_json::from_str(request_json) {
        Ok(request) => request,
        Err(error) => {
            return ControlEnvelope::err("invalid_argument", sanitize_json_error("query", &error))
        }
    };
    let rt = match bridge_runtime() {
        Ok(rt) => rt,
        Err(error) => return ControlEnvelope::err("executor_unavailable", error),
    };
    let control = match active_control_handle() {
        Ok(control) => control,
        Err(envelope) => return envelope,
    };
    let Some(identity) = control.status().identity else {
        return ControlEnvelope::err("not_running", "mobile runtime has no active identity");
    };
    if let Some(snapshot) = crate::android_bridge::net_telemetry_query(&request) {
        return match snapshot {
            Ok(mut value) => {
                value["network_generation"] = control.evidence().network_generation.into();
                value["network_switch"] = serde_json::json!(
                    crate::android_bridge::switch_sample(&identity.core_instance_id)
                );
                ControlEnvelope::ok(
                    serde_json::json!({"diagnostics.net_telemetry": value}),
                    identity.core_instance_id,
                    identity.config_revision,
                )
            }
            Err(error) => ControlEnvelope::err("invalid_argument", error),
        };
    }
    let auth = AuthContext {
        subject: Some("android-vpn-host".to_owned()),
        permissions: vec![Permission::Read],
    };
    match rt.block_on(async {
        tokio::time::timeout(
            BRIDGE_CALL_TIMEOUT,
            control.query(&identity, &auth, request),
        )
        .await
    }) {
        Ok(Ok(response)) => match serde_json::to_value(&response) {
            Ok(value) => {
                ControlEnvelope::ok(value, identity.core_instance_id, identity.config_revision)
            }
            Err(error) => {
                ControlEnvelope::err("internal", format!("serialize query response: {error}"))
            }
        },
        Ok(Err(error)) => ControlEnvelope::from_runtime_error(error),
        Err(_) => ControlEnvelope::err("timeout", "mobile runtime query timed out"),
    }
}

fn execute_command(request_json: &str) -> ControlEnvelope {
    let request: CommandRequest = match serde_json::from_str(request_json) {
        Ok(request) => request,
        Err(error) => {
            if let Some(command) = crate::android_bridge::net_telemetry_command(request_json) {
                use crate::android_bridge::NetTelemetryCommand;
                let command = match command {
                    Ok(command) => command,
                    Err(error) => return ControlEnvelope::err("invalid_argument", error),
                };
                let control = match active_control_handle() {
                    Ok(control) => control,
                    Err(envelope) => return envelope,
                };
                let Some(identity) = control.status().identity else {
                    return ControlEnvelope::err("not_running", "mobile runtime has no active identity");
                };
                let telemetry = zero_proxy::net_telemetry::global();
                let response = match command {
                    NetTelemetryCommand::SetEnabled(enabled) => {
                        telemetry.set_enabled(enabled);
                        serde_json::json!({"accepted": true, "enabled": enabled})
                    }
                    NetTelemetryCommand::RecordSwitch(sample) => {
                        if sample.network_generation != control.evidence().network_generation {
                            return ControlEnvelope::err("stale_identity", "network generation changed after the ACK");
                        }
                        let enabled = telemetry.is_enabled();
                        if enabled {
                            crate::android_bridge::record_switch_sample(&identity.core_instance_id, sample);
                        }
                        serde_json::json!({"accepted": true, "recorded": enabled, "enabled": enabled})
                    }
                };
                return ControlEnvelope::ok(
                    response,
                    identity.core_instance_id,
                    identity.config_revision,
                );
            }
            return ControlEnvelope::err("invalid_argument", sanitize_json_error("command", &error))
        }
    };
    let rt = match bridge_runtime() {
        Ok(rt) => rt,
        Err(error) => return ControlEnvelope::err("executor_unavailable", error),
    };
    let control = match active_control_handle() {
        Ok(control) => control,
        Err(envelope) => return envelope,
    };
    let Some(identity) = control.status().identity else {
        return ControlEnvelope::err("not_running", "mobile runtime has no active identity");
    };
    let auth = AuthContext {
        subject: Some("android-vpn-host".to_owned()),
        permissions: vec![Permission::Admin],
    };
    match rt.block_on(async {
        tokio::time::timeout(
            BRIDGE_CALL_TIMEOUT,
            control.command(&identity, &auth, request),
        )
        .await
    }) {
        Ok(Ok(response)) => {
            let latest = control.status().identity.unwrap_or(identity);
            match serde_json::to_value(&response) {
                Ok(value) => {
                    ControlEnvelope::ok(value, latest.core_instance_id, latest.config_revision)
                }
                Err(error) => {
                    ControlEnvelope::err("internal", format!("serialize command response: {error}"))
                }
            }
        }
        Ok(Err(error)) => ControlEnvelope::from_runtime_error(error),
        Err(_) => ControlEnvelope::err("timeout", "mobile runtime command timed out"),
    }
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeFetchStart<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    profile_id: JString<'local>,
    config_json: JString<'local>,
    default_network: JObject<'local>,
    ttl_seconds: jint,
) -> jstring {
    const FALLBACK: &str = r#"{"ok":false,"error":"fetch_start_unconfirmed"}"#;
    jni_string_guard(
        &mut env,
        || FALLBACK.to_owned(),
        |env| {
            let start = || -> Result<FetchStartReceipt, String> {
                let profile_id = read_jstring(env, profile_id)?;
                let config = read_jstring(env, config_json)?;
                let protector = Arc::new(JniSocketProtector::for_isolated_session(
                    env,
                    &default_network,
                )?);
                let rt = bridge_runtime()?;
                rt.block_on(async {
                    tokio::time::timeout(
                        BRIDGE_CALL_TIMEOUT,
                        fetch_sessions().start(profile_id, config, protector, ttl_seconds),
                    )
                    .await
                    .map_err(|_| "fetch_start_timeout_in_progress".to_owned())
                })
            };
            let receipt = start().unwrap_or_else(FetchStartReceipt::err);
            serde_json::to_string(&receipt).unwrap_or_else(|_| FALLBACK.to_owned())
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeFetchStop<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    instance: JString<'local>,
) -> jstring {
    const FALLBACK: &str =
        r#"{"ok":false,"stopped":false,"wasRunning":true,"error":"fetch_stop_unconfirmed"}"#;
    jni_string_guard(
        &mut env,
        || FALLBACK.to_owned(),
        |env| {
            let receipt = match read_jstring(env, instance)
                .and_then(|id| bridge_runtime().map(|rt| (id, rt)))
            {
                Ok((id, rt)) => rt.block_on(async {
                    tokio::time::timeout(SHUTDOWN_TIMEOUT, fetch_sessions().stop(id.clone()))
                        .await
                        .unwrap_or_else(|_| {
                            FetchStopReceipt::err(
                                (!id.is_empty()).then_some(id),
                                true,
                                "fetch_stop_timeout_in_progress",
                            )
                        })
                }),
                Err(error) => FetchStopReceipt::err(None, false, error),
            };
            serde_json::to_string(&receipt).unwrap_or_else(|_| FALLBACK.to_owned())
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeProbeStart<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    profile_id: JString<'local>,
    config_json: JString<'local>,
    default_network: JObject<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            serde_json::to_string(&StartReceipt::err("native panic in nativeProbeStart"))
                .unwrap_or_else(|_| {
                    r#"{"ok":false,"error":"native panic in nativeProbeStart"}"#.to_owned()
                })
        },
        |env| {
            let receipt = probe_start_inner(env, profile_id, config_json, default_network);
            serde_json::to_string(&receipt).unwrap_or_else(|_| {
                r#"{"ok":false,"error":"failed to serialize probe start receipt"}"#.to_owned()
            })
        },
    )
}

fn probe_start_inner<'local>(
    env: &mut JNIEnv<'local>,
    profile_id: JString<'local>,
    config_json: JString<'local>,
    default_network: JObject<'local>,
) -> StartReceipt {
    let profile_id = match read_jstring(env, profile_id) {
        Ok(value) if !value.trim().is_empty() => value.trim().to_owned(),
        Ok(_) => return StartReceipt::err("profileId must not be empty"),
        Err(error) => return StartReceipt::err(error),
    };
    let config_json = match read_jstring(env, config_json) {
        Ok(value) => value,
        Err(error) => return StartReceipt::err(error),
    };
    let runtime_config = match prepare_android_probe_runtime_config(&config_json) {
        Ok(cfg) => cfg,
        Err(error) => return StartReceipt::err(error),
    };
    drop(config_json);
    let rt = match bridge_runtime() {
        Ok(rt) => rt,
        Err(error) => return StartReceipt::err(error),
    };

    let protector = match JniSocketProtector::for_isolated_session(env, &default_network) {
        Ok(protector) => Arc::new(protector),
        Err(error) => return StartReceipt::err(error),
    };
    let start_generation = match probe_slot().begin_start(profile_id.clone()) {
        Ok(BeginStartOutcome::Ready(generation)) => generation,
        Ok(BeginStartOutcome::MustStopRunning) => {
            let stop_receipt = stop_probe_runtime(rt);
            if !(stop_receipt.ok && stop_receipt.stopped) {
                return StartReceipt::err(
                    stop_receipt
                        .error
                        .unwrap_or_else(|| STOP_TIMEOUT_IN_PROGRESS.to_owned()),
                );
            }
            match probe_slot().begin_start(profile_id.clone()) {
                Ok(BeginStartOutcome::Ready(generation)) => generation,
                Ok(BeginStartOutcome::MustStopRunning) => {
                    return StartReceipt::err("previous_probe_runtime_still_running");
                }
                Err(error) => return StartReceipt::err(error),
            }
        }
        Err(error) => return StartReceipt::err(error),
    };

    let options = StartOptions {
        protector: Some(protector),
        external_tun: None,
        strip_desktop_tun: true,
        wait_ready: true,
    };

    let owner = match probe_slot().start_with_timeout(
        start_generation,
        rt,
        BRIDGE_CALL_TIMEOUT,
        RuntimeOwner::start_with_options(runtime_config, options),
        shutdown_owner_outcome,
    ) {
        Ok(owner) => owner,
        Err(StartWithTimeoutError::Failed(error)) => {
            return StartReceipt::err(runtime_error_code(&error));
        }
        Err(StartWithTimeoutError::TimedOut) => {
            return StartReceipt::err(START_TIMEOUT_IN_PROGRESS);
        }
        Err(StartWithTimeoutError::Panicked) => {
            return StartReceipt::err("start_task_panicked");
        }
    };

    let evidence = owner.evidence();
    if !evidence.proxy_running {
        let detail = sanitize_last_error(evidence.last_error.as_deref())
            .unwrap_or_else(|| "runtime_start_failed".to_owned());
        let id = evidence.identity;
        let _ = probe_slot().fail_starting_with_shutdown(
            start_generation,
            owner,
            rt,
            SHUTDOWN_TIMEOUT,
            id.as_ref().map(|i| i.core_instance_id.clone()),
            id.as_ref().map(|i| i.config_revision.to_string()),
            shutdown_owner_outcome,
        );
        return StartReceipt::err(detail);
    }

    let receipt = StartReceipt::ok(profile_id.clone(), &evidence, None);
    let control = owner.control();
    let active = ActiveProbeRuntime {
        owner,
        control,
        profile_id,
    };
    if let Err(uncommitted) = probe_slot().commit_started(start_generation, active) {
        let id = uncommitted.owner.status().identity;
        let _ = probe_slot().fail_starting_with_shutdown(
            start_generation,
            uncommitted.owner,
            rt,
            SHUTDOWN_TIMEOUT,
            id.as_ref().map(|i| i.core_instance_id.clone()),
            id.as_ref().map(|i| i.config_revision.to_string()),
            shutdown_owner_outcome,
        );
        return StartReceipt::err("probe runtime start superseded before commit");
    }
    receipt
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeProbeCommand<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    method: JString<'local>,
    params_json: JString<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            serde_json::to_string(&ControlEnvelope::err(
                "panic",
                "native panic in nativeProbeCommand",
            ))
            .unwrap_or_else(|_| {
                r#"{"ok":false,"error":{"code":"panic","message":"native panic in nativeProbeCommand"}}"#
                    .to_owned()
            })
        },
        |env| {
            let envelope = match (read_jstring(env, method), read_jstring(env, params_json)) {
                (Ok(method), Ok(params_json)) => execute_probe_command(&method, &params_json),
                (Err(error), _) | (_, Err(error)) => {
                    ControlEnvelope::err("invalid_argument", error)
                }
            };
            serde_json::to_string(&envelope).unwrap_or_else(|_| {
                r#"{"ok":false,"error":{"code":"internal","message":"serialize failed"}}"#
                    .to_owned()
            })
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_org_zerodenet_znetsink_nativeio_NativeVpnRuntime_nativeProbeStop<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    jni_string_guard(
        &mut env,
        || {
            r#"{"ok":false,"stopped":false,"wasRunning":false,"error":"native panic in nativeProbeStop"}"#
                .to_owned()
        },
        |_env| {
            let receipt = match bridge_runtime() {
                Ok(rt) => stop_probe_runtime(rt),
                Err(error) => StopReceipt {
                    ok: false,
                    stopped: false,
                    was_running: false,
                    core_instance_id: None,
                    config_revision: None,
                    error: Some(error),
                },
            };
            serde_json::to_string(&receipt)
                .unwrap_or_else(|_| r#"{"ok":false,"stopped":false,"wasRunning":false}"#.to_owned())
        },
    )
}

fn probe_control_handle() -> Result<ControlHandle, ControlEnvelope> {
    probe_slot().with_state(|state| match state {
        RuntimeSlotState::Running { runtime, .. } => Ok(runtime.control.clone()),
        RuntimeSlotState::Stopping(_) => Err(ControlEnvelope::err(
            "stopping",
            "probe runtime shutdown is in progress",
        )),
        RuntimeSlotState::Starting { .. } => Err(ControlEnvelope::err(
            "starting",
            "probe runtime startup is in progress",
        )),
        RuntimeSlotState::Fenced { error, .. } => Err(ControlEnvelope::err(
            PREVIOUS_RUNTIME_STOP_UNCONFIRMED,
            error.clone(),
        )),
        RuntimeSlotState::Idle => Err(ControlEnvelope::err(
            "not_running",
            "probe runtime is not running",
        )),
    })
}

fn execute_probe_command(method: &str, params_json: &str) -> ControlEnvelope {
    if method.trim() != "diagnostics.probe_outbound" {
        return ControlEnvelope::err(
            "forbidden",
            "probe runtime only permits diagnostics.probe_outbound",
        );
    }
    let mut params: serde_json::Map<String, serde_json::Value> =
        match serde_json::from_str(params_json) {
            Ok(value) => value,
            Err(error) => {
                return ControlEnvelope::err(
                    "invalid_argument",
                    sanitize_json_error("probe", &error),
                )
            }
        };
    let expected = params.remove("expected_core_instance_id");
    let Some(expected) = expected
        .as_ref()
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
    else {
        return ControlEnvelope::err("invalid_argument", "probe session identity is required");
    };
    let request: CommandRequest = match serde_json::from_value(serde_json::json!({
        "method": "diagnostics.probe_outbound",
        "params": params,
    })) {
        Ok(request) => request,
        Err(error) => {
            return ControlEnvelope::err("invalid_argument", sanitize_json_error("probe", &error))
        }
    };
    if !matches!(request, CommandRequest::DiagnosticsProbeOutbound(_)) {
        return ControlEnvelope::err(
            "forbidden",
            "probe runtime only permits diagnostics.probe_outbound",
        );
    }
    let rt = match bridge_runtime() {
        Ok(rt) => rt,
        Err(error) => return ControlEnvelope::err("executor_unavailable", error),
    };
    let control = match probe_control_handle() {
        Ok(control) => control,
        Err(envelope) => return envelope,
    };
    let Some(identity) = control.status().identity else {
        return ControlEnvelope::err("not_running", "probe runtime has no active identity");
    };
    if identity.core_instance_id != expected {
        return ControlEnvelope::err("stale_identity", "probe runtime identity changed");
    }
    let auth = AuthContext {
        subject: Some("android-probe-host".to_owned()),
        permissions: vec![Permission::Admin],
    };
    match rt.block_on(async {
        tokio::time::timeout(
            BRIDGE_CALL_TIMEOUT,
            control.command(&identity, &auth, request),
        )
        .await
    }) {
        Ok(Ok(response)) => {
            let latest = control.status().identity.unwrap_or(identity);
            match serde_json::to_value(&response) {
                Ok(value) => {
                    ControlEnvelope::ok(value, latest.core_instance_id, latest.config_revision)
                }
                Err(error) => {
                    ControlEnvelope::err("internal", format!("serialize command response: {error}"))
                }
            }
        }
        Ok(Err(error)) => ControlEnvelope::from_runtime_error(error),
        Err(_) => ControlEnvelope::err("timeout", "probe runtime command timed out"),
    }
}
