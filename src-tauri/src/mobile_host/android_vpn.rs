//! Android native VPN runtime coordination and reconciliation.
//!
//! Pure reconciliation and config preparation helpers compile on every target so
//! desktop `cargo test` verifies them directly; actual Android `NativeIo` calls
//! are gated behind `#[cfg(target_os = "android")]`.

use serde_json::{json, Value};
#[cfg(any(target_os = "android", test))]
use std::time::Instant;
#[cfg(any(target_os = "android", test))]
use tauri_plugin_znet_native_io::VpnFetchStartReceipt;
#[cfg(any(target_os = "android", test))]
use tauri_plugin_znet_native_io::{
    VpnFetchStartRequest, DEFAULT_ANDROID_FETCH_TTL_SECONDS, MAX_ANDROID_FETCH_TTL_SECONDS,
    MIN_ANDROID_FETCH_TTL_SECONDS,
};
use tauri_plugin_znet_native_io::{
    VpnNativeSnapshot, VpnProbeStartRequest, VpnStartReceipt, VpnStartRequest, VpnStopReceipt,
    DEFAULT_ANDROID_TUN_IPV4, DEFAULT_ANDROID_TUN_IPV6, DEFAULT_ANDROID_TUN_MTU,
    MAX_ANDROID_TUN_MTU, MIN_ANDROID_TUN_MTU,
};
use znet_client_core::mobile::{
    reconcile, PlatformEvidence, RuntimeEvidence, RuntimeIdentity, VpnState,
};

// The isolated JNI crate and host must select the same listener from the final candidate.
#[path = "../../crates/mobile-runtime/src/managed_http.rs"]
mod managed_http;

use crate::configuration::compose;
use crate::errors::{AppError, AppResult};
use crate::models::dns_config::ClientDnsConfig;
use crate::models::zero_runtime::{GuiTunFamilyEgress, GuiTunStatus};
use crate::services::common::lock;
use crate::state::app_state::AppState;

use super::{unsupported_capabilities, MobilePlatformSnapshot, MOBILE_RUNTIME_REASON};

// Closed classification for Android connect failures. These tokens cross the
// UI boundary instead of native/core error text, which may contain private
// configuration details.
#[cfg(any(target_os = "android", test))]
const CONNECT_RUNTIME_REASONS: &[&str] = &[
    "runtime_executor_unavailable",
    "runtime_panicked",
    "runtime_config_invalid",
    "runtime_feature_disabled",
    "runtime_system_dns_disallowed",
    "runtime_protector_failed",
    "runtime_start_failed",
    "runtime_tun_failed",
    "runtime_tun_stop_failed",
    "runtime_stop_failed",
    "runtime_error",
    "runtime_start_in_progress",
    "previous_runtime_stop_in_progress",
    "previous_runtime_stop_unconfirmed",
    "previous_runtime_still_running",
    "stop_timeout_in_progress",
    "start_timeout_in_progress",
    "stop_task_terminated_unexpectedly",
    "start_task_panicked",
    "native_panic",
    "runtime_library_load_failed",
    "runtime_library_security_denied",
    "unsupported",
    "forbidden",
    "stale_identity",
    "busy",
    "not_running",
    "result_unknown",
    "api_error",
    "core_start_failed",
    "other_native_exception",
    // Closed-set native startup failure stages (diagnostic-only).
    "executor_unavailable",
    "system_dns_disallowed",
    "proxy_new",
    "protector",
    "wait_ready_timeout",
    "wait_ready_failed",
    "tun_attach",
    "start_verified",
    "start_verified_proxy",
    "start_verified_tun",
    "bridge_timeout",
    "native_start_exception",
    "invalid_start_receipt",
];

#[cfg(any(target_os = "android", test))]
const CONNECT_SERVICE_REASONS: &[&str] = &[
    "activity-unavailable",
    "activity-recreated",
    "invalid-vpn-start-request",
    "invalid-vpn-spec",
    "invalid-profile-id",
    "invalid-config-json",
    "invalid-tun-ipv4",
    "invalid-tun-ipv6",
    "unexpected-vpn-start-field",
    "missing-profile-id",
    "missing-config-json",
    "invalid-tun-mtu",
    "invalid-bypass-mode",
    "invalid-bypass-packages",
    "invalid-bypass-package-entry",
    "invalid-dns-hijack",
    "invalid-dns-servers",
    "invalid-dns-server-entry",
    "invalid-http-proxy-port",
    "bundled-kernel-unavailable",
    "native-start-exception",
    "cancelled-by-stop",
    "invalid-start-receipt",
    "vpn-start-timeout",
    "foreground-service-start-not-allowed",
    "vpn-revoked",
    "superseded",
    "vpn-service-start-failed",
    "vpn-not-authorized",
    "system-proxy-unsupported",
    "empty-whitelist-packages",
    "vpn-prepare-timeout",
    "vpn-prepare-dialog-still-active",
    "vpn-prepare-unavailable",
    "prior-runtime-stop-unconfirmed",
    "vpn-network-callback-failed",
    "vpn-establish-failed",
    "native-start-unconfirmed",
    "service_error",
];

#[cfg(any(target_os = "android", test))]
const CONNECT_PREPARE_REASONS: &[&str] = &[
    "kernel_config_schema",
    "kernel_dns_validation",
    "kernel_config_validation",
    "rule_set_dependency_unavailable",
    "config_empty",
    "switch_preflight",
    "subscription_finalize_failed",
    "active_profile_required",
    "invalid_argument",
    "conflict",
    "internal",
    "not_found",
    "permission_denied",
    "unsupported",
    "result_unknown",
    "config_apply_uncertain",
    "config_apply_failed",
    "timeout",
    "core_unavailable",
    "client_core_error",
    "prepare_failed",
    "admission_failed",
    // Closed-set native startup failure stages (diagnostic-only).
    "runtime_failure_stage",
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

#[cfg(any(target_os = "android", test))]
fn fixed_connect_reason(raw: &str, allowlist: &[&'static str]) -> Option<&'static str> {
    let trimmed = raw.trim();
    allowlist.iter().copied().find(|code| *code == trimmed)
}

#[cfg(any(target_os = "android", test))]
fn connect_failure_classification(
    error: &AppError,
    fallback_stage: &'static str,
) -> (&'static str, &'static str) {
    let details = error.details.as_ref();
    let detail_reason = details
        .and_then(|value| value.get("reason"))
        .and_then(Value::as_str);
    match fallback_stage {
        "service" => {
            let reason = detail_reason.unwrap_or("service_error");
            if reason == "core-start-failed" {
                if let Some(stage) = details
                    .and_then(|value| value.get("failureStage"))
                    .and_then(Value::as_str)
                    .and_then(|raw| fixed_connect_reason(raw, CONNECT_RUNTIME_REASONS))
                    .filter(|stage| {
                        !matches!(*stage, "runtime_start_failed" | "runtime_tun_failed")
                    })
                {
                    return ("runtime", stage);
                }
                if let Some(runtime) = details
                    .and_then(|value| value.get("runtimeReason"))
                    .and_then(Value::as_str)
                    .and_then(|raw| fixed_connect_reason(raw, CONNECT_RUNTIME_REASONS))
                {
                    return ("runtime", runtime);
                }
                if let Some(runtime) = fixed_connect_reason(&error.message, CONNECT_RUNTIME_REASONS)
                {
                    return ("runtime", runtime);
                }
                return ("runtime", "other_native_exception");
            }
            let reason =
                fixed_connect_reason(reason, CONNECT_SERVICE_REASONS).unwrap_or("service_error");
            ("service", reason)
        }
        "invoke" => ("invoke", "native_invoke_failed"),
        "status" => ("status", "status_unconfirmed"),
        "admission" | "prepare" => {
            if let Some(reason) =
                detail_reason.and_then(|raw| fixed_connect_reason(raw, CONNECT_PREPARE_REASONS))
            {
                return (fallback_stage, reason);
            }
            if let Some(code) = fixed_connect_reason(error.code, CONNECT_PREPARE_REASONS) {
                return (fallback_stage, code);
            }
            (
                fallback_stage,
                if fallback_stage == "admission" {
                    "admission_failed"
                } else {
                    "prepare_failed"
                },
            )
        }
        _ => ("status", "status_unconfirmed"),
    }
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Copy, Default)]
struct ConnectStageDurations {
    admission_ms: Option<u64>,
    prepare_ms: Option<u64>,
    start_call_ms: Option<u64>,
    status_ms: Option<u64>,
    total_ms: u64,
    failure_stage_ms: Option<u64>,
}

#[cfg(any(target_os = "android", test))]
impl ConnectStageDurations {
    fn to_json(self) -> Value {
        let mut map = serde_json::Map::new();
        for (key, value) in [
            ("admissionMs", self.admission_ms),
            ("prepareMs", self.prepare_ms),
            ("startCallMs", self.start_call_ms),
            ("statusMs", self.status_ms),
            ("failureStageMs", self.failure_stage_ms),
        ] {
            if let Some(value) = value {
                map.insert(key.to_string(), Value::from(value));
            }
        }
        map.insert("totalMs".to_string(), Value::from(self.total_ms));
        Value::Object(map)
    }
}

#[cfg(any(target_os = "android", test))]
fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(any(target_os = "android", test))]
fn tag_connect_failure_with_timings(
    mut error: AppError,
    stage: &'static str,
    timings: Option<ConnectStageDurations>,
) -> AppError {
    let (stage, reason) = connect_failure_classification(&error, stage);
    let mut object = match error.details.take() {
        Some(Value::Object(map)) => map,
        Some(other) => {
            let mut map = serde_json::Map::new();
            map.insert("originalDetails".to_string(), other);
            map
        }
        None => serde_json::Map::new(),
    };
    object.insert("connectStage".to_string(), Value::String(stage.to_string()));
    object.insert(
        "connectReason".to_string(),
        Value::String(reason.to_string()),
    );
    if let Some(timings) = timings {
        object.insert("connectTimings".to_string(), timings.to_json());
    }
    error.details = Some(Value::Object(object));
    error
}

#[cfg(any(target_os = "android", test))]
fn tag_connect_failure(error: AppError, stage: &'static str) -> AppError {
    tag_connect_failure_with_timings(error, stage, None)
}

#[cfg(any(target_os = "android", test))]
fn map_start_receipt_error(receipt: VpnStartReceipt, fallback_prefix: &str) -> AppError {
    let reason = receipt.reason.as_deref().unwrap_or("vpn-start-failed");
    let failure_stage = receipt
        .failure_stage
        .as_deref()
        .and_then(|raw| fixed_connect_reason(raw, CONNECT_RUNTIME_REASONS))
        .map(ToOwned::to_owned);
    let failure_stage_ms = receipt.failure_stage_ms.filter(|ms| *ms <= 86_400_000);
    let message = receipt.message.or(receipt.error);
    let runtime_reason = message
        .as_deref()
        .filter(|reason| {
            matches!(
                *reason,
                "previous_runtime_stop_unconfirmed"
                    | "runtime_stop_failed"
                    | "previous_runtime_stop_in_progress"
                    | "stop_timeout_in_progress"
            )
        })
        .map(ToOwned::to_owned);
    let message = match (reason, message.as_deref()) {
        (
            "core-start-failed",
            Some("previous_runtime_stop_unconfirmed" | "runtime_stop_failed"),
        ) => "上一次代理未能确认停止，请完全退出应用后重新打开，再连接 VPN".into(),
        (
            "core-start-failed",
            Some("previous_runtime_stop_in_progress" | "stop_timeout_in_progress"),
        ) => "上一次代理正在停止，请稍后重试".into(),
        (_, Some(_)) => message.unwrap_or_default(),
        (_, None) => match reason {
            "vpn-not-authorized" => "已取消 VPN 授权，再次开启可重新申请".to_string(),
            "vpn-prepare-timeout" => "等待系统 VPN 授权超时，请重新点击开启".to_string(),
            "vpn-prepare-dialog-still-active" => {
                "系统 VPN 授权对话框仍在等待处理，请先完成或关闭系统弹窗后再重试".to_string()
            }
            "bundled-kernel-unavailable" => "内置 Zero Core 动态库不可用".to_string(),
            "system-proxy-unsupported" => "当前 Android 版本不支持此网络功能".to_string(),
            "empty-whitelist-packages" => {
                "分应用代理处于「经过代理」模式，所选应用为空或未安装，请至少选择一个已安装应用"
                    .to_string()
            }
            _ => format!("{fallback_prefix}（{reason}）"),
        },
    };
    let code = if reason == "vpn-not-authorized" {
        "permission_denied"
    } else if reason == "system-proxy-unsupported" {
        "unsupported"
    } else {
        "internal"
    };
    // A closed-set native failure stage is more specific than the coarse
    // runtimeReason code; keep both for compatibility but prefer the stage.
    let runtime_reason = failure_stage.clone().or(runtime_reason);
    AppError {
        code,
        message,
        details: Some(json!({
            "reason": reason,
            "runtimeReason": runtime_reason,
            "failureStage": failure_stage,
            "failureStageMs": failure_stage_ms,
        })),
    }
}

#[cfg(any(target_os = "android", test))]
struct ProbeSessionOwners {
    instance: String,
    jobs: std::collections::HashSet<crate::client_core::ProbeJobId>,
}

#[cfg(any(target_os = "android", test))]
impl ProbeSessionOwners {
    fn release_last(&mut self, expected: &str, job: crate::client_core::ProbeJobId) -> bool {
        self.instance == expected && self.jobs.remove(&job) && self.jobs.is_empty()
    }
}

#[cfg(any(target_os = "android", test))]
fn check_probe_start(
    job: crate::client_core::ProbeJobId,
    cancelled: &tokio::sync::watch::Receiver<bool>,
) -> AppResult<()> {
    if *cancelled.borrow() {
        return Err(AppError::conflict(
            "probe_job",
            job.0.to_string(),
            "测速已取消",
        ));
    }
    Ok(())
}

#[cfg(any(target_os = "android", test))]
async fn offline_probe_slot<T>(
    job: crate::client_core::ProbeJobId,
    cancelled: &tokio::sync::watch::Receiver<bool>,
    running: impl std::future::Future<Output = bool>,
    slot: impl std::future::Future<Output = T>,
) -> AppResult<Option<T>> {
    check_probe_start(job, cancelled)?;
    if running.await {
        return Ok(None);
    }
    check_probe_start(job, cancelled)?;
    let slot = slot.await;
    check_probe_start(job, cancelled)?;
    Ok(Some(slot))
}

#[cfg(any(target_os = "android", test))]
fn submit_probe_start<T>(
    job: crate::client_core::ProbeJobId,
    cancelled: &tokio::sync::watch::Receiver<bool>,
    start: impl FnOnce() -> AppResult<T>,
) -> AppResult<T> {
    // Admission is inside the blocking worker, after any recovery stop. Never
    // hold a watch read guard across JNI: cancellation must not wait for a receipt.
    check_probe_start(job, cancelled)?;
    start()
}

#[cfg(target_os = "android")]
mod platform {
    use std::collections::HashSet;
    use std::sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    };
    use std::time::Instant;

    use serde_json::{json, Value};
    use tauri::{AppHandle, State};
    use tauri_plugin_znet_native_io::{NativeIoExt, VpnNativeSnapshot};

    use crate::client_core::ProbeJobId;
    use crate::configuration::compose;
    use crate::errors::{AppError, AppResult};
    use crate::kernel::adapter::KernelAdapter;
    use crate::kernel::zero::ZeroAdapter;
    use crate::models::core::{CoreCallResult, CoreEndpoint};
    use crate::models::core_process::{CoreProcessState, CoreProcessStatus};
    use crate::models::gui_core::{
        GuiConnectionStatus, GuiCoreHealth, GuiCoreOverview, GuiTrafficStats, GuiZeroCapabilities,
    };
    use crate::models::kernel_version::KernelVersionDetect;
    use crate::models::zero_runtime::GuiTunStatus;
    use crate::runtime_host::{DialGate, ManagedProxyDialGuard, OwnedManagedHttpProxy};
    use crate::services::system_proxy::SystemProxyStatus;
    use crate::services::{common::lock, network_probe};
    use crate::state::app_state::AppState;

    use super::{
        map_start_receipt_error, prepare_android_proxy_start_request,
        prepare_android_start_request, prepare_android_system_proxy_start_request,
        reconcile_native_snapshot,
    };

    struct OwnedProxySlot {
        core_instance_id: String,
        port: u16,
        owned: OwnedManagedHttpProxy,
    }

    static ANDROID_APP: OnceLock<AppHandle> = OnceLock::new();
    static OWNED_PROXY: OnceLock<Mutex<Option<OwnedProxySlot>>> = OnceLock::new();
    static VPN_LIFECYCLE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    static PROBE_SESSION_LOCK: OnceLock<tokio::sync::Mutex<Option<ProbeSession>>> = OnceLock::new();
    static PROBE_SESSION_CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();
    static PROXY_GENERATION: AtomicU64 = AtomicU64::new(1);

    fn vpn_lifecycle_lock() -> &'static tokio::sync::Mutex<()> {
        VPN_LIFECYCLE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
    }

    struct ProbeSession {
        profile_id: String,
        config_json: String,
        owners: super::ProbeSessionOwners,
    }

    fn probe_session_lock() -> &'static tokio::sync::Mutex<Option<ProbeSession>> {
        PROBE_SESSION_LOCK.get_or_init(|| tokio::sync::Mutex::new(None))
    }

    pub(crate) struct ProbeSessionLease {
        job: ProbeJobId,
        instance: Option<String>,
    }

    impl ProbeSessionLease {
        pub(crate) fn instance(&self) -> &str {
            self.instance.as_deref().expect("active probe lease")
        }
        pub(crate) async fn release(mut self) {
            if let Some(instance) = self.instance.take() {
                release_probe_session(self.job, instance).await;
            }
        }
    }

    impl Drop for ProbeSessionLease {
        fn drop(&mut self) {
            if let Some(instance) = self.instance.take() {
                let job = self.job;
                tauri::async_runtime::spawn(release_probe_session(job, instance));
            }
        }
    }

    pub(crate) struct FetchSessionLease {
        instance: Option<String>,
        http_proxy_url: String,
    }

    impl std::fmt::Debug for FetchSessionLease {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("FetchSessionLease")
                .field("instance", &self.instance)
                .field("http_proxy_url", &"<redacted>")
                .finish()
        }
    }

    impl FetchSessionLease {
        pub(crate) fn instance(&self) -> &str {
            self.instance.as_deref().unwrap_or("")
        }

        pub(crate) fn http_proxy_url(&self) -> &str {
            &self.http_proxy_url
        }

        pub(crate) async fn release(mut self) -> AppResult<()> {
            let Some(instance) = self.instance.take() else {
                return Ok(());
            };
            stop_fetch_session_instance(instance).await
        }
    }

    impl Drop for FetchSessionLease {
        fn drop(&mut self) {
            if let Some(instance) = self.instance.take() {
                tauri::async_runtime::spawn(async move {
                    let _ = stop_fetch_session_instance(instance).await;
                });
            }
        }
    }

    async fn stop_fetch_session_instance(instance: String) -> AppResult<()> {
        let Ok(app) = app_handle().cloned() else {
            return Ok(());
        };
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            app.native_io()
                .vpn_fetch_stop(&instance)
                .map_err(|_| AppError::internal("临时订阅拉取会话停止结果未确认"))
        })
        .await
        .map_err(|_| AppError::internal("临时订阅拉取会话停止任务异常"))??;
        if !receipt.ok || !receipt.stopped {
            return Err(AppError::internal("临时订阅拉取会话未能确认停止"));
        }
        Ok(())
    }

    pub(crate) async fn start_fetch_session(
        state: &AppState,
        ttl_seconds: u32,
    ) -> AppResult<FetchSessionLease> {
        let request = super::prepare_android_fetch_start_request(state, ttl_seconds)?;
        let app = app_handle()?.clone();
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            app.native_io().vpn_fetch_start(&request).map_err(|error| {
                let code = super::sanitize_fetch_error_code(Some(&error.to_string()));
                crate::services::file_logger::emit(
                    "warn",
                    "android_vpn",
                    "android_fetch_session.invoke_failed",
                    Some(serde_json::json!({ "nativeError": code })),
                );
                AppError {
                    code: "fetch_session_start_failed",
                    message: format!("临时订阅拉取会话启动失败（{code}）"),
                    details: Some(serde_json::json!({ "nativeError": code })),
                }
            })
        })
        .await
        .map_err(|_| {
            crate::services::file_logger::emit(
                "warn",
                "android_vpn",
                "android_fetch_session.task_join_failed",
                Some(serde_json::json!({ "nativeError": "fetch_start_task_aborted" })),
            );
            AppError {
                code: "fetch_session_start_failed",
                message: "临时订阅拉取会话启动任务异常".to_string(),
                details: Some(serde_json::json!({ "nativeError": "fetch_start_task_aborted" })),
            }
        })??;
        let (instance, http_proxy_url) = super::validate_fetch_start_receipt(receipt)?;
        Ok(FetchSessionLease {
            instance: Some(instance),
            http_proxy_url,
        })
    }

    /// Android Bionic `M_PURGE` (`bionic/libc/include/malloc.h`, API 28+):
    /// instructs Scudo / jemalloc to return unused freed pages to the OS kernel.
    const M_PURGE: libc::c_int = -101;
    /// Android Bionic `M_PURGE_ALL` (`bionic/libc/include/malloc.h`, API 31+):
    /// additionally drains per-thread Scudo TSD caches before returning pages
    /// to the OS kernel; unsupported on API 28-30 (returns 0), where we fall
    /// back to `M_PURGE`.
    const M_PURGE_ALL: libc::c_int = -104;

    /// Best-effort allocator purge executed off the async runtime after a
    /// temporary probe runtime or VPN runtime confirms stop. Never called on
    /// hot paths or in loops; failures are logged honestly and never fatal.
    async fn purge_android_native_heap(reason: &'static str) {
        let outcome = tauri::async_runtime::spawn_blocking(move || {
            let started = std::time::Instant::now();
            // Resolve `mallopt` dynamically via dlsym so minSdk 24 builds stay
            // link-compatible (Bionic added `mallopt` in API 26, `M_PURGE` in API 28).
            type MalloptFn = unsafe extern "C" fn(libc::c_int, libc::c_int) -> libc::c_int;
            let sym = unsafe {
                libc::dlsym(
                    libc::RTLD_DEFAULT,
                    b"mallopt\0".as_ptr().cast::<libc::c_char>(),
                )
            };
            if sym.is_null() {
                return (None, "unavailable", started.elapsed().as_millis() as u64);
            }
            // SAFETY: `dlsym` returned the process-global Bionic `mallopt(int, int) -> int`
            // symbol, and `M_PURGE_ALL` (-104) / `M_PURGE` (-101) take only integer arguments.
            let mallopt_fn: MalloptFn = unsafe { std::mem::transmute(sym) };
            let ret_all = unsafe { mallopt_fn(M_PURGE_ALL, 0) };
            if ret_all != 0 {
                return (
                    Some(ret_all),
                    "M_PURGE_ALL",
                    started.elapsed().as_millis() as u64,
                );
            }
            let ret = unsafe { mallopt_fn(M_PURGE, 0) };
            (Some(ret), "M_PURGE", started.elapsed().as_millis() as u64)
        })
        .await;
        match outcome {
            Ok((Some(ret), op, elapsed_ms)) => {
                let ok = ret != 0;
                crate::services::file_logger::emit(
                    if ok { "info" } else { "warn" },
                    "android_vpn",
                    "android_native_heap.purge",
                    Some(json!({
                        "reason": reason,
                        "op": op,
                        "ret": ret,
                        "ok": ok,
                        "elapsedMs": elapsed_ms,
                    })),
                );
            }
            Ok((None, _, elapsed_ms)) => {
                crate::services::file_logger::emit(
                    "warn",
                    "android_vpn",
                    "android_native_heap.purge_unavailable",
                    Some(json!({
                        "reason": reason,
                        "ok": false,
                        "elapsedMs": elapsed_ms,
                    })),
                );
            }
            Err(_) => {
                crate::services::file_logger::emit(
                    "warn",
                    "android_vpn",
                    "android_native_heap.purge_task_failed",
                    Some(json!({
                        "reason": reason,
                        "ok": false,
                    })),
                );
            }
        }
    }

    async fn release_probe_session(job: ProbeJobId, instance: String) {
        let mut slot = probe_session_lock().lock().await;
        let Some(active) = slot.as_mut() else {
            return;
        };
        if !active.owners.release_last(&instance, job) {
            return;
        }
        let confirmed = if let Ok(app) = app_handle().cloned() {
            matches!(tauri::async_runtime::spawn_blocking(move || app.native_io().vpn_probe_stop()).await,
                Ok(Ok(receipt)) if receipt.ok && receipt.stopped)
        } else {
            false
        };
        if confirmed {
            *slot = None;
        } else {
            // An empty owner set with a retained identity fences reuse until
            // the native owner can authoritatively retire it.
            crate::services::file_logger::line("probe session: previous stop unconfirmed");
        }
        PROBE_SESSION_CHANGED.notify_waiters();
        drop(slot);
        if confirmed {
            purge_android_native_heap("vpn_probe_stop").await;
        }
    }

    #[cfg(feature = "tool-node-probe")]
    async fn retire_probe_sessions_before_capture(app: &AppHandle, state: &AppState) {
        use tauri::Emitter;
        loop {
            let changed = PROBE_SESSION_CHANGED.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let jobs = probe_session_lock()
                .lock()
                .await
                .as_ref()
                .map(|active| active.owners.jobs.iter().copied().collect::<Vec<_>>())
                .unwrap_or_default();
            if jobs.is_empty() {
                return;
            }
            for job in jobs {
                if let Some(update) = state.cancel_client_probe(job) {
                    let _ = app.emit(crate::services::probe::PROBE_JOB_UPDATED_EVENT, update);
                }
            }
            changed.await;
        }
    }

    #[cfg(not(feature = "tool-node-probe"))]
    async fn retire_probe_sessions_before_capture(_: &AppHandle, _: &AppState) {}

    pub(crate) async fn start_probe_session(
        state: &AppState,
        job: ProbeJobId,
        targets: &[String],
        mut cancelled: tokio::sync::watch::Receiver<bool>,
    ) -> AppResult<Option<ProbeSessionLease>> {
        let request = super::prepare_android_probe_start_request(state, targets)?;
        let app = app_handle()?.clone();
        loop {
            let changed = PROBE_SESSION_CHANGED.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let lifecycle = tokio::select! {
                guard = vpn_lifecycle_lock().lock() => guard,
                _ = cancelled.changed() => return Err(AppError::conflict("probe_job", job.0.to_string(), "测速已取消")),
            };
            let Some(mut slot) = super::offline_probe_slot(
                job,
                &cancelled,
                async { !idle_before_start().await },
                probe_session_lock().lock(),
            )
            .await?
            else {
                return Err(AppError::conflict(
                    "probe_job",
                    "",
                    "运行状态已变化，请重新测速",
                ));
            };
            if let Some(active) = slot
                .as_mut()
                .filter(|active| !active.owners.jobs.is_empty())
            {
                if active.profile_id == request.profile_id
                    && active.config_json == request.config_json
                {
                    active.owners.jobs.insert(job);
                    return Ok(Some(ProbeSessionLease {
                        job,
                        instance: Some(active.owners.instance.clone()),
                    }));
                }
                drop(slot);
                drop(lifecycle);
                tokio::select! {
                    _ = changed => continue,
                    _ = cancelled.changed() => return Err(AppError::conflict("probe_job", job.0.to_string(), "测速已取消")),
                }
            }
            let recovering = slot.is_some();
            let (app, request) = (app.clone(), request.clone());
            let (receipt, request) = tauri::async_runtime::spawn_blocking(move || {
                super::check_probe_start(job, &cancelled)?;
                if recovering {
                    let receipt = app.native_io().vpn_probe_stop().map_err(|_| {
                        AppError::conflict(
                            "probe_job",
                            job.0.to_string(),
                            "无法确认上一次测速内核已停止",
                        )
                    })?;
                    if !receipt.ok || !receipt.stopped {
                        return Err(AppError::conflict(
                            "probe_job",
                            job.0.to_string(),
                            "无法确认上一次测速内核已停止",
                        ));
                    }
                }
                let receipt = super::submit_probe_start(job, &cancelled, || {
                    app.native_io()
                        .vpn_probe_start(&request)
                        .map_err(|_| AppError::internal("临时测速内核启动结果未确认"))
                })?;
                Ok::<_, AppError>((receipt, request))
            })
            .await
            .map_err(|_| AppError::internal("临时测速内核启动任务异常"))??;
            if !receipt.ok {
                return Err(map_start_receipt_error(receipt, "启动临时测速内核失败"));
            }
            let instance = receipt
                .core_instance_id
                .ok_or_else(|| AppError::internal("临时测速内核未返回身份"))?;
            *slot = Some(ProbeSession {
                profile_id: request.profile_id,
                config_json: request.config_json,
                owners: super::ProbeSessionOwners {
                    instance: instance.clone(),
                    jobs: HashSet::from([job]),
                },
            });
            return Ok(Some(ProbeSessionLease {
                job,
                instance: Some(instance),
            }));
        }
    }

    pub(crate) async fn probe_outbound_via_probe_session(
        job: ProbeJobId,
        expected_instance: String,
        target_tag: String,
        url: Option<String>,
        dispatch: impl FnOnce(&str) -> AppResult<()> + Send + 'static,
    ) -> AppResult<crate::models::gui_core::GuiTargetProbeResult> {
        if !probe_session_lock()
            .lock()
            .await
            .as_ref()
            .is_some_and(|active| {
                active.owners.instance == expected_instance && active.owners.jobs.contains(&job)
            })
        {
            return Err(AppError::conflict(
                "probe_job",
                job.0.to_string(),
                "测速会话已结束",
            ));
        }
        let target_tag = target_tag.trim().to_string();
        if target_tag.is_empty() {
            return Err(AppError::invalid_argument("targetTag must not be empty"));
        }
        let mut params = serde_json::Map::new();
        params.insert(
            "expected_core_instance_id".to_string(),
            json!(expected_instance),
        );
        params.insert("target_tag".to_string(), json!(target_tag));
        if let Some(url) = url.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            params.insert("url".to_string(), json!(url));
        }
        let params_json = serde_json::to_string(&Value::Object(params))
            .map_err(|error| AppError::invalid_argument(error.to_string()))?;
        let app = app_handle()?.clone();
        let dispatch_tag = target_tag.clone();
        let raw = tauri::async_runtime::spawn_blocking(move || {
            dispatch(&dispatch_tag)?;
            app.native_io()
                .vpn_probe_command("diagnostics.probe_outbound", &params_json)
                .map_err(|error| AppError::internal(format!("vpn_probe_command failed: {error}")))
        })
        .await
        .map_err(|error| {
            AppError::internal(format!("vpn_probe_command task panicked: {error}"))
        })??;
        let envelope: Value = serde_json::from_str(&raw).map_err(|error| {
            AppError::internal(format!("invalid native probe control JSON: {error}"))
        })?;
        if !envelope.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            let code = envelope
                .pointer("/error/code")
                .and_then(Value::as_str)
                .unwrap_or("core_error");
            let message = envelope
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("节点延迟测速失败")
                .to_string();
            return Err(AppError {
                code: match code {
                    "timeout" => "timeout",
                    "not_running" => "not_running",
                    "busy" => "busy",
                    "stale_identity" => "stale_identity",
                    "invalid_argument" => "invalid_argument",
                    "forbidden" => "forbidden",
                    _ => "core_error",
                },
                message,
                details: None,
            });
        }
        let result = envelope.get("result").cloned().unwrap_or(Value::Null);
        Ok(crate::kernel::zero::parsing::parse_target_probe(
            &result, target_tag,
        ))
    }

    pub(crate) fn register_app_handle(app_handle: AppHandle) {
        let _ = ANDROID_APP.set(app_handle);
    }

    fn app_handle() -> AppResult<&'static AppHandle> {
        ANDROID_APP
            .get()
            .ok_or_else(|| AppError::internal("Android native host handle is not initialized"))
    }

    fn owned_proxy_mutex() -> &'static Mutex<Option<OwnedProxySlot>> {
        OWNED_PROXY.get_or_init(|| Mutex::new(None))
    }

    fn clear_owned_proxy_slot() {
        let mut guard = owned_proxy_mutex()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        PROFILE_OPERATION_GENERATION.fetch_add(1, Ordering::AcqRel);
        if let Some(previous) = guard.take() {
            previous.owned.proxy_alive.store(false, Ordering::Release);
            previous.owned.dial_gate.close_and_drain();
        }
    }

    fn sync_owned_proxy_slot() -> Option<OwnedManagedHttpProxy> {
        let generation = PROFILE_OPERATION_GENERATION.load(Ordering::Acquire);
        let snapshot = match native_snapshot() {
            Ok(snapshot) => snapshot,
            Err(_) => {
                clear_owned_proxy_slot();
                return None;
            }
        };
        let mut guard = owned_proxy_mutex()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if generation != PROFILE_OPERATION_GENERATION.load(Ordering::Acquire) {
            return None;
        }
        let desired =
            if snapshot.proxy_running && !PROFILE_APPLY_IN_PROGRESS.load(Ordering::Acquire) {
                snapshot
                    .core_instance_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .zip(snapshot.managed_http_proxy_port.filter(|port| *port > 0))
            } else {
                None
            };
        let Some((instance_id, port)) = desired else {
            if let Some(previous) = guard.take() {
                previous.owned.proxy_alive.store(false, Ordering::Release);
                previous.owned.dial_gate.close_and_drain();
            }
            return None;
        };
        if let Some(existing) = guard.as_ref() {
            if existing.core_instance_id == instance_id && existing.port == port {
                return Some(existing.owned.clone());
            }
        }
        if let Some(previous) = guard.take() {
            previous.owned.proxy_alive.store(false, Ordering::Release);
            previous.owned.dial_gate.close_and_drain();
        }
        let endpoint = crate::runtime_host::LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".to_string(),
            port,
        };
        let owned = OwnedManagedHttpProxy {
            pid: std::process::id(),
            generation: PROXY_GENERATION.fetch_add(1, Ordering::AcqRel),
            endpoint,
            proxy_alive: Arc::new(AtomicBool::new(true)),
            dial_gate: DialGate::new_open(),
        };
        *guard = Some(OwnedProxySlot {
            core_instance_id: instance_id.to_owned(),
            port,
            owned: owned.clone(),
        });
        Some(owned)
    }

    pub(crate) fn launch_trace_snapshot(
    ) -> Option<tauri_plugin_znet_native_io::NativeLaunchTraceSnapshot> {
        app_handle()
            .ok()
            .and_then(|app| app.native_io().launch_trace_snapshot().ok())
    }

    pub(crate) fn native_snapshot() -> AppResult<VpnNativeSnapshot> {
        let app = app_handle()?;
        app.native_io().vpn_snapshot().map_err(|error| {
            AppError::internal(format!("failed to read Android VPN snapshot: {error}"))
        })
    }

    pub(crate) fn snapshot() -> super::MobilePlatformSnapshot {
        match native_snapshot() {
            Ok(native) => {
                let _ = sync_owned_proxy_slot();
                reconcile_native_snapshot(&native)
            }
            Err(_) => super::super::snapshot_for("android"),
        }
    }

    pub(crate) fn owned_managed_http_proxy() -> Option<OwnedManagedHttpProxy> {
        sync_owned_proxy_slot()
    }

    pub(crate) fn begin_managed_proxy_dial(
        expected: &OwnedManagedHttpProxy,
    ) -> Option<ManagedProxyDialGuard> {
        let guard = owned_proxy_mutex()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = guard.as_ref()?;
        if &slot.owned != expected {
            return None;
        }
        if !slot.owned.proxy_alive.load(Ordering::Acquire) {
            return None;
        }
        slot.owned.dial_gate.try_acquire_read()
    }

    /// Probe the APK's JNI library on demand, independently of VPN lifecycle.
    /// An unavailable bridge cannot establish whether the library loads.
    pub(crate) fn detect_kernel_version() -> AppResult<KernelVersionDetect> {
        let receipt = app_handle()?
            .native_io()
            .vpn_core_version()
            .map_err(|_| AppError::internal("Android kernel probe unavailable"))?;
        Ok(KernelVersionDetect {
            version: receipt.version.filter(|_| receipt.available),
            source: receipt
                .source
                .ok_or_else(|| AppError::internal("内核来源未确认"))?,
            executable_path: receipt.path,
            executable_exists: receipt.available,
        })
    }

    pub(crate) fn android_endpoint() -> CoreEndpoint {
        crate::kernel::transport::android_default_endpoint()
    }

    /// Dispatch a Zero Core JSON control frame (`ping` / `query` / `command`) directly
    /// through `NativeIo::vpn_query` / `vpn_command` without any desktop socket fallback.
    pub(crate) async fn dispatch_ipc_frame(frame: Value) -> AppResult<CoreCallResult> {
        let endpoint = android_endpoint();
        let request_id = frame
            .get("id")
            .cloned()
            .unwrap_or_else(|| Value::String("android-vpn-req".to_string()));
        let frame_type = frame
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        match frame_type.as_str() {
            "ping" => {
                let snap = tauri::async_runtime::spawn_blocking(native_snapshot)
                    .await
                    .map_err(|error| {
                        AppError::internal(format!("vpn ping task failed: {error}"))
                    })??;
                if snap.proxy_running {
                    Ok(CoreCallResult::from_core_result(
                        endpoint,
                        Some(request_id.clone()),
                        Ok(json!({
                            "api_id": "zero.api.v2",
                            "id": request_id,
                            "ok": true,
                            "result": { "pong": true }
                        })),
                    ))
                } else {
                    Ok(CoreCallResult::from_core_result(
                        endpoint,
                        Some(request_id),
                        Err(AppError {
                            code: "connection_closed",
                            message: "Android Zero Core runtime is not running".to_string(),
                            details: None,
                        }),
                    ))
                }
            }
            "query" => {
                let mut query_request = frame
                    .get("request")
                    .cloned()
                    .ok_or_else(|| AppError::invalid_argument("missing query request payload"))?;
                super::strip_v1_revision_fields_from_query(&mut query_request);
                let request_json = serde_json::to_string(&query_request)
                    .map_err(|error| AppError::invalid_argument(error.to_string()))?;
                let raw = tauri::async_runtime::spawn_blocking(move || {
                    let app = app_handle()?;
                    app.native_io()
                        .vpn_query(&request_json)
                        .map_err(|error| AppError::internal(format!("vpn_query failed: {error}")))
                })
                .await
                .map_err(|error| {
                    AppError::internal(format!("vpn_query task panicked: {error}"))
                })??;
                Ok(envelope_to_call_result(endpoint, request_id, &raw))
            }
            "command" => {
                let method = frame
                    .get("method")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::invalid_argument("missing command method"))?;
                let mut params = frame
                    .get("params")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
                super::strip_v1_revision_fields_from_command_params(&mut params);
                let request_json = serde_json::to_string(&json!({
                    "method": method,
                    "params": params,
                }))
                .map_err(|error| AppError::invalid_argument(error.to_string()))?;
                let raw = tauri::async_runtime::spawn_blocking(move || {
                    let app = app_handle()?;
                    app.native_io()
                        .vpn_command(&request_json)
                        .map_err(|error| AppError::internal(format!("vpn_command failed: {error}")))
                })
                .await
                .map_err(|error| {
                    AppError::internal(format!("vpn_command task panicked: {error}"))
                })??;
                Ok(envelope_to_call_result(endpoint, request_id, &raw))
            }
            other => Err(AppError::invalid_argument(format!(
                "unsupported Android VPN frame type `{other}`"
            ))),
        }
    }

    fn envelope_to_call_result(
        endpoint: CoreEndpoint,
        request_id: Value,
        raw_envelope: &str,
    ) -> CoreCallResult {
        let parsed: Result<Value, AppError> = serde_json::from_str::<Value>(raw_envelope)
            .map_err(|error| {
                AppError::internal(format!("invalid native VPN control JSON: {error}"))
            })
            .map(|envelope| {
                let ok = envelope.get("ok").and_then(Value::as_bool).unwrap_or(false);
                if ok {
                    let mut result = envelope.get("result").cloned().unwrap_or(Value::Null);
                    let host_rev = envelope
                        .get("configRevision")
                        .or_else(|| envelope.get("config_revision"))
                        .and_then(|v| {
                            v.as_u64()
                                .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                        });
                    if let Some(rev) = host_rev {
                        super::inject_host_config_revision_if_missing(&mut result, rev);
                    }
                    json!({
                        "api_id": "zero.api.v2",
                        "id": request_id,
                        "ok": true,
                        "result": result,
                    })
                } else {
                    let error = envelope.get("error").cloned().unwrap_or_else(|| {
                        json!({
                            "code": "internal",
                            "message": "Android VPN control request failed",
                        })
                    });
                    json!({
                        "api_id": "zero.api.v2",
                        "id": request_id,
                        "ok": false,
                        "error": error,
                    })
                }
            });
        CoreCallResult::from_core_result(endpoint, Some(request_id), parsed)
    }

    // Attaching capture to an already running proxy may reuse its old config.
    // Only a confirmed cold start can establish a new observation binding here.
    async fn idle_before_start() -> bool {
        crate::services::policy_screen::native_snapshot()
            .await
            .is_ok_and(|native| super::confirmed_idle(&native))
    }

    async fn bind_fresh_start(
        state: &AppState,
        candidate: &crate::models::proxy_config::ProxyConfig,
        receipt: &tauri_plugin_znet_native_io::VpnStartReceipt,
    ) {
        let Ok(live) = crate::services::policy_screen::native_snapshot().await else {
            return;
        };
        if let Some(instance) = super::confirmed_profile_apply(
            &candidate.id,
            receipt,
            &live,
            receipt.external_tun_attached,
            receipt.system_proxy_attached,
            receipt.http_proxy_port,
            receipt.external_tun_attached && receipt.dns_hijack,
        ) {
            state.bind_observation(candidate, &instance, live.config_revision.as_deref(), false);
        }
    }

    pub(crate) async fn connect(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<GuiConnectionStatus> {
        let _vpn_lifecycle = vpn_lifecycle_lock().lock().await;
        let connect_started = Instant::now();
        let admission_started = connect_started;
        crate::configuration::runtime_apply::admitted_runtime(state.inner()).map_err(|error| {
            super::tag_connect_failure_with_timings(
                error,
                "admission",
                Some(super::ConnectStageDurations {
                    admission_ms: Some(super::elapsed_ms(admission_started)),
                    total_ms: super::elapsed_ms(connect_started),
                    ..Default::default()
                }),
            )
        })?;
        let admission_ms = super::elapsed_ms(admission_started);
        retire_probe_sessions_before_capture(&app_handle, state.inner()).await;
        // Always establish the full VPN. Only Android's API capability controls
        // the additional loopback HTTP hint, including on upgrades.
        let http = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|_| AppError::internal("读取 VPN 状态失败"))??
            .system_proxy_supported;
        let prepare_started = Instant::now();
        let (candidate, start_request) = {
            let _operation = state.proxy_config_operation().lock().await;
            super::prepare_android_start_request_inner(state.inner(), true, http).map_err(
                |error| {
                    super::tag_connect_failure_with_timings(
                        error,
                        "prepare",
                        Some(super::ConnectStageDurations {
                            admission_ms: Some(admission_ms),
                            prepare_ms: Some(super::elapsed_ms(prepare_started)),
                            total_ms: super::elapsed_ms(connect_started),
                            ..Default::default()
                        }),
                    )
                },
            )?
        };
        let prepare_ms = super::elapsed_ms(prepare_started);
        let start_call_started = Instant::now();
        let idle = idle_before_start().await;
        let app_clone = app_handle.clone();
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .native_io()
                .vpn_prepare_and_start(&start_request)
                .map_err(|error| AppError::internal(format!("Android VPN start failed: {error}")))
        })
        .await
        .map_err(|error| {
            super::tag_connect_failure_with_timings(
                AppError::internal(format!("Android proxy start task panicked: {error}")),
                "invoke",
                Some(super::ConnectStageDurations {
                    admission_ms: Some(admission_ms),
                    prepare_ms: Some(prepare_ms),
                    start_call_ms: Some(super::elapsed_ms(start_call_started)),
                    total_ms: super::elapsed_ms(connect_started),
                    ..Default::default()
                }),
            )
        })?
        .map_err(|error| {
            super::tag_connect_failure_with_timings(
                error,
                "invoke",
                Some(super::ConnectStageDurations {
                    admission_ms: Some(admission_ms),
                    prepare_ms: Some(prepare_ms),
                    start_call_ms: Some(super::elapsed_ms(start_call_started)),
                    total_ms: super::elapsed_ms(connect_started),
                    ..Default::default()
                }),
            )
        })?;
        let start_call_ms = super::elapsed_ms(start_call_started);

        if !receipt.ok {
            let failure_stage_ms = receipt.failure_stage_ms.filter(|ms| *ms <= 86_400_000);
            return Err(super::tag_connect_failure_with_timings(
                map_start_receipt_error(receipt, "启动 Android 代理内核失败"),
                "service",
                Some(super::ConnectStageDurations {
                    admission_ms: Some(admission_ms),
                    prepare_ms: Some(prepare_ms),
                    start_call_ms: Some(start_call_ms),
                    status_ms: None,
                    total_ms: super::elapsed_ms(connect_started),
                    failure_stage_ms,
                }),
            ));
        }

        if !super::confirmed_vpn_start(
            receipt.external_tun_attached,
            receipt.system_proxy_attached,
            http,
        ) {
            return Err(AppError::internal("VPN 连接结果未确认，请核对连接状态"));
        }
        if idle {
            bind_fresh_start(&state, &candidate, &receipt).await;
        }
        state.set_unconfirmed_runtime_mode(None);
        let status_started = Instant::now();
        let status = connection_status(state.inner()).await.map_err(|error| {
            super::tag_connect_failure_with_timings(
                error,
                "status",
                Some(super::ConnectStageDurations {
                    admission_ms: Some(admission_ms),
                    prepare_ms: Some(prepare_ms),
                    start_call_ms: Some(start_call_ms),
                    status_ms: Some(super::elapsed_ms(status_started)),
                    total_ms: super::elapsed_ms(connect_started),
                    failure_stage_ms: None,
                }),
            )
        })?;
        network_probe::emit_host_network_changed(&app_handle, "android_vpn.connected");
        Ok(status)
    }

    pub(crate) async fn disconnect(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<GuiConnectionStatus> {
        let mut initial_stop: Option<AppResult<tauri_plugin_znet_native_io::VpnStopReceipt>> = None;
        let _vpn_lifecycle = match vpn_lifecycle_lock().try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                // If connect() is blocked on an interactive VPN permission dialog or start,
                // issue vpn_stop() first to cancel pending prepare/start, then serialize,
                // while RETAINING the first stop result so an empty-slot follow-up stop
                // can NEVER erase an initial teardown failure.
                let app_cancel = app_handle.clone();
                let first = tauri::async_runtime::spawn_blocking(move || {
                    app_cancel.native_io().vpn_stop().map_err(|error| {
                        AppError::internal(format!("Android VPN stop failed: {error}"))
                    })
                })
                .await
                .map_err(|error| {
                    AppError::internal(format!("Android VPN stop task panicked: {error}"))
                })
                .and_then(|res| res);
                initial_stop = Some(first);
                vpn_lifecycle_lock().lock().await
            }
        };
        clear_owned_proxy_slot();
        let app_clone = app_handle.clone();
        let second_stop = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .native_io()
                .vpn_stop()
                .map_err(|error| AppError::internal(format!("Android VPN stop failed: {error}")))
        })
        .await
        .map_err(|error| AppError::internal(format!("Android VPN stop task panicked: {error}")))
        .and_then(|res| res);

        super::reconcile_disconnect_stop_results(initial_stop, second_stop)?;
        purge_android_native_heap("vpn_disconnect").await;

        state.set_unconfirmed_runtime_mode(None);
        let status = connection_status(state.inner()).await?;
        network_probe::emit_host_network_changed(&app_handle, "android_vpn.disconnected");
        Ok(status)
    }

    pub(crate) async fn connection_status(state: &AppState) -> AppResult<GuiConnectionStatus> {
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|error| AppError::internal(format!("vpn snapshot task failed: {error}")))??;
        let _ = sync_owned_proxy_slot();
        let platform = reconcile_native_snapshot(&native);
        let (connected, stage) = super::derive_android_connection_state(&native, &platform);

        let active_proxy_config_id = state.get_active_proxy_config()?.map(|profile| profile.id);
        let (configured_host, configured_port) = super::android_local_proxy_endpoint(state)?;
        let local_proxy_port = native.managed_http_proxy_port.unwrap_or(configured_port);

        let adapter = ZeroAdapter::new();
        let (health, stats) = if native.proxy_running {
            let health = adapter.health(Default::default()).await.ok().or_else(|| {
                Some(GuiCoreHealth {
                    healthy: true,
                    engine_version: native.core_version.clone(),
                    started_at_unix_ms: None,
                    outbound_devices: Vec::new(),
                    control_link: None,
                })
            });
            let stats = adapter
                .traffic_stats(Default::default())
                .await
                .unwrap_or_default();
            (health, stats)
        } else {
            let health = native.core_version.clone().map(|version| GuiCoreHealth {
                healthy: false,
                engine_version: Some(version),
                started_at_unix_ms: None,
                outbound_devices: Vec::new(),
                control_link: None,
            });
            (health, GuiTrafficStats::default())
        };

        let process = CoreProcessStatus {
            state: if native.proxy_running {
                CoreProcessState::Running
            } else {
                CoreProcessState::NotStarted
            },
            pid: native.proxy_running.then_some(std::process::id()),
            kernel: "zero".to_string(),
            executable_path: Some("libznet_mobile_runtime.so".to_string()),
            working_dir: None,
            config_path: None,
            endpoint_path: "android://znet-vpn-service".to_string(),
            started_at_unix_ms: health.as_ref().and_then(|h| h.started_at_unix_ms),
            exited_at_unix_ms: None,
            exit_code: None,
            exit_reason: None,
            last_error: native.last_error.clone(),
        };

        let system_proxy = super::build_android_system_proxy_status(&native);
        let system_proxy_owned = system_proxy.enabled;

        Ok(GuiConnectionStatus {
            connected,
            stage: stage.to_string(),
            core_available: native.bundled_kernel_available,
            process,
            system_proxy: Some(system_proxy),
            system_proxy_owned,
            health,
            stats,
            active_proxy_config_id,
            local_proxy_host: configured_host,
            local_proxy_port,
            last_error: native.last_error,
        })
    }

    pub(crate) async fn core_overview(state: &AppState) -> AppResult<GuiCoreOverview> {
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|error| AppError::internal(format!("vpn snapshot task failed: {error}")))??;
        let process = CoreProcessStatus {
            state: if native.proxy_running {
                CoreProcessState::Running
            } else {
                CoreProcessState::NotStarted
            },
            pid: native.proxy_running.then_some(std::process::id()),
            kernel: "zero".to_string(),
            executable_path: Some("libznet_mobile_runtime.so".to_string()),
            working_dir: None,
            config_path: None,
            endpoint_path: "android://znet-vpn-service".to_string(),
            started_at_unix_ms: None,
            exited_at_unix_ms: None,
            exit_code: None,
            exit_reason: None,
            last_error: native.last_error.clone(),
        };

        if native.proxy_running {
            let adapter = ZeroAdapter::new();
            let result = adapter.core_overview(true, Default::default()).await;
            let health = result.health.or_else(|| {
                Some(GuiCoreHealth {
                    healthy: true,
                    engine_version: native.core_version.clone(),
                    started_at_unix_ms: None,
                    outbound_devices: Vec::new(),
                    control_link: None,
                })
            });
            return Ok(GuiCoreOverview {
                process: CoreProcessStatus {
                    started_at_unix_ms: health.as_ref().and_then(|h| h.started_at_unix_ms),
                    ..process
                },
                available: result.available || native.proxy_running,
                health,
                config: result.config,
                stats: result.stats,
                policy_groups: result.policy_groups,
                capabilities: result.capabilities,
                last_error: result.last_error.or(native.last_error),
            });
        }

        // Even when VPN is idle, report the authentic bundled Zero Core version so
        // AboutView and diagnostics reflect the compiled native core rather than "未接入".
        let (app, active) = state.snapshot_app_and_active()?;
        let policy_groups = active
            .as_ref()
            .filter(|profile| profile.content.is_some())
            .map(|profile| {
                let bundle =
                    compose::build_runtime_config(&app, profile, state.db().data_dir(), None)?;
                ZeroAdapter::new().policy_groups_from_config(&bundle.kernel_config)
            })
            .transpose()?
            .unwrap_or_default();

        Ok(GuiCoreOverview {
            process,
            available: native.bundled_kernel_available,
            health: native.core_version.map(|version| GuiCoreHealth {
                healthy: false,
                engine_version: Some(version),
                started_at_unix_ms: None,
                outbound_devices: Vec::new(),
                control_link: None,
            }),
            config: None,
            stats: GuiTrafficStats::default(),
            policy_groups,
            capabilities: GuiZeroCapabilities::default(),
            last_error: native.last_error,
        })
    }

    pub(crate) async fn tun_status(state: &AppState) -> AppResult<GuiTunStatus> {
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|error| AppError::internal(format!("vpn snapshot task failed: {error}")))??;
        if native.proxy_running {
            if let Ok(mut live) = crate::kernel::zero::runtime::tun_status(None).await {
                live.supported = native.bundled_kernel_available;
                live.enabled = native.external_tun_attached && native.tunnel_established;
                live.healthy = live.enabled && live.healthy;
                live.state = if live.enabled {
                    "running".to_string()
                } else {
                    "stopped".to_string()
                };
                return Ok(live);
            }
        }
        super::build_fallback_tun_status(state, &native)
    }

    pub(crate) async fn tun_enable(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<GuiTunStatus> {
        let _vpn_lifecycle = vpn_lifecycle_lock().lock().await;
        crate::configuration::runtime_apply::admitted_runtime(state.inner())?;
        retire_probe_sessions_before_capture(&app_handle, state.inner()).await;
        let (candidate, start_request) = {
            let _operation = state.proxy_config_operation().lock().await;
            prepare_android_proxy_start_request(state.inner())?
        };
        let idle = idle_before_start().await;
        let app_clone = app_handle.clone();
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .native_io()
                .vpn_prepare_and_start(&start_request)
                .map_err(|error| AppError::internal(format!("Android TUN enable failed: {error}")))
        })
        .await
        .map_err(|error| {
            AppError::internal(format!("Android TUN enable task panicked: {error}"))
        })??;

        if !receipt.ok {
            return Err(map_start_receipt_error(receipt, "连接 VPN 失败"));
        }

        if idle {
            bind_fresh_start(&state, &candidate, &receipt).await;
        }
        state.set_unconfirmed_runtime_mode(None);
        let status = tun_status(state.inner()).await?;
        network_probe::emit_host_network_changed(&app_handle, "android_tun.enabled");
        Ok(status)
    }

    pub(crate) async fn tun_disable(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<GuiTunStatus> {
        let mut initial_stop: Option<AppResult<tauri_plugin_znet_native_io::VpnStopReceipt>> = None;
        let _vpn_lifecycle = match vpn_lifecycle_lock().try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                let app_cancel = app_handle.clone();
                let first = tauri::async_runtime::spawn_blocking(move || {
                    app_cancel.native_io().vpn_detach_tun().map_err(|error| {
                        AppError::internal(format!("Android TUN disable failed: {error}"))
                    })
                })
                .await
                .map_err(|error| {
                    AppError::internal(format!("Android TUN disable task panicked: {error}"))
                })
                .and_then(|res| res);
                initial_stop = Some(first);
                vpn_lifecycle_lock().lock().await
            }
        };
        let app_clone = app_handle.clone();
        let second_stop = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .native_io()
                .vpn_detach_tun()
                .map_err(|error| AppError::internal(format!("Android TUN disable failed: {error}")))
        })
        .await
        .map_err(|error| AppError::internal(format!("Android TUN disable task panicked: {error}")))
        .and_then(|res| res);

        super::reconcile_disconnect_stop_results(initial_stop, second_stop)?;

        let status = tun_status(state.inner()).await?;
        network_probe::emit_host_network_changed(&app_handle, "android_tun.disabled");
        Ok(status)
    }

    pub(crate) async fn is_tun_running() -> AppResult<bool> {
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|error| AppError::internal(format!("vpn snapshot task failed: {error}")))??;
        Ok(native.external_tun_attached && native.tunnel_established)
    }

    /// Rebuild the active Android VPN TUN (or HTTP-Proxy-Only system proxy) descriptor
    /// with the latest persisted per-app routing rules while keeping the independent local
    /// Zero Core proxy alive and preserving any attached Android 10+ system proxy port.
    /// Returns `Ok(true)` if an active session was rebuilt, or `Ok(false)` if idle.
    pub(crate) async fn reapply_tun_if_running(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<bool> {
        let _vpn_lifecycle = vpn_lifecycle_lock().lock().await;
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|error| AppError::internal(format!("vpn snapshot task failed: {error}")))??;
        let tun_active = native.external_tun_attached && native.tunnel_established;
        let sys_proxy_active =
            native.system_proxy_supported && native.system_proxy_attached && native.proxy_running;
        if !tun_active && !sys_proxy_active {
            return Ok(false);
        }
        if tun_active {
            let (_profile_id, mut start_request) = {
                let _operation = state.proxy_config_operation().lock().await;
                prepare_android_start_request(state.inner())?
            };
            if sys_proxy_active {
                start_request.http_proxy_port = native
                    .http_proxy_port
                    .or(native.managed_http_proxy_port)
                    .filter(|port| *port > 0);
            }
            let app_clone = app_handle.clone();
            let receipt = tauri::async_runtime::spawn_blocking(move || {
                app_clone
                    .native_io()
                    .vpn_prepare_and_start(&start_request)
                    .map_err(|error| {
                        AppError::internal(format!(
                            "Android TUN app-bypass reapply failed: {error}"
                        ))
                    })
            })
            .await
            .map_err(|error| {
                AppError::internal(format!("Android TUN reapply task panicked: {error}"))
            })??;

            if !receipt.ok {
                return Err(map_start_receipt_error(
                    receipt,
                    "重新应用分应用代理规则失败",
                ));
            }
        } else {
            let (_profile_id, start_request) = {
                let _operation = state.proxy_config_operation().lock().await;
                prepare_android_system_proxy_start_request(state.inner())?
            };
            let app_clone = app_handle.clone();
            let receipt = tauri::async_runtime::spawn_blocking(move || {
                app_clone
                    .native_io()
                    .vpn_enable_system_proxy(&start_request)
                    .map_err(|error| {
                        AppError::internal(format!(
                            "Android system proxy app-bypass reapply failed: {error}"
                        ))
                    })
            })
            .await
            .map_err(|error| {
                AppError::internal(format!(
                    "Android system proxy reapply task panicked: {error}"
                ))
            })??;

            if !receipt.ok {
                return Err(map_start_receipt_error(
                    receipt,
                    "重新应用分应用代理规则失败",
                ));
            }
        }

        state.set_unconfirmed_runtime_mode(None);
        network_probe::emit_host_network_changed(&app_handle, "android_tun.app_bypass_applied");
        Ok(true)
    }

    pub(crate) async fn system_proxy_status(_state: &AppState) -> AppResult<SystemProxyStatus> {
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|error| AppError::internal(format!("vpn snapshot task failed: {error}")))??;
        let _ = sync_owned_proxy_slot();
        Ok(super::build_android_system_proxy_status(&native))
    }

    pub(crate) async fn system_proxy_enable(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<SystemProxyStatus> {
        let _vpn_lifecycle = vpn_lifecycle_lock().lock().await;
        crate::configuration::runtime_apply::admitted_runtime(state.inner())?;
        retire_probe_sessions_before_capture(&app_handle, state.inner()).await;
        let (candidate, start_request) = {
            let _operation = state.proxy_config_operation().lock().await;
            prepare_android_system_proxy_start_request(state.inner())?
        };
        let idle = idle_before_start().await;
        let app_clone = app_handle.clone();
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .native_io()
                .vpn_enable_system_proxy(&start_request)
                .map_err(|error| {
                    AppError::internal(format!("Android system proxy enable failed: {error}"))
                })
        })
        .await
        .map_err(|error| {
            AppError::internal(format!(
                "Android system proxy enable task panicked: {error}"
            ))
        })??;

        if !receipt.ok {
            return Err(map_start_receipt_error(receipt, "更新 VPN 设置失败"));
        }

        if idle {
            bind_fresh_start(&state, &candidate, &receipt).await;
        }
        state.set_unconfirmed_runtime_mode(None);
        let status = system_proxy_status(state.inner()).await?;
        network_probe::emit_host_network_changed(&app_handle, "system_proxy.enabled");
        Ok(status)
    }

    pub(crate) async fn system_proxy_disable(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<SystemProxyStatus> {
        let mut initial_stop: Option<AppResult<tauri_plugin_znet_native_io::VpnStopReceipt>> = None;
        let _vpn_lifecycle = match vpn_lifecycle_lock().try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                let app_cancel = app_handle.clone();
                let first = tauri::async_runtime::spawn_blocking(move || {
                    app_cancel
                        .native_io()
                        .vpn_disable_system_proxy()
                        .map_err(|error| {
                            AppError::internal(format!(
                                "Android system proxy disable failed: {error}"
                            ))
                        })
                })
                .await
                .map_err(|error| {
                    AppError::internal(format!(
                        "Android system proxy disable task panicked: {error}"
                    ))
                })
                .and_then(|res| res);
                initial_stop = Some(first);
                vpn_lifecycle_lock().lock().await
            }
        };
        let app_clone = app_handle.clone();
        let second_stop = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .native_io()
                .vpn_disable_system_proxy()
                .map_err(|error| {
                    AppError::internal(format!("Android system proxy disable failed: {error}"))
                })
        })
        .await
        .map_err(|error| {
            AppError::internal(format!(
                "Android system proxy disable task panicked: {error}"
            ))
        })
        .and_then(|res| res);

        super::reconcile_disconnect_stop_results(initial_stop, second_stop)?;

        let status = system_proxy_status(state.inner()).await?;
        network_probe::emit_host_network_changed(&app_handle, "system_proxy.disabled");
        Ok(status)
    }

    pub(crate) async fn lock_vpn_lifecycle() -> tokio::sync::MutexGuard<'static, ()> {
        vpn_lifecycle_lock().lock().await
    }

    pub(crate) async fn runtime_status_for_policy_select() -> (bool, Option<String>) {
        match tauri::async_runtime::spawn_blocking(native_snapshot).await {
            Ok(Ok(native)) => (native.proxy_running, native.profile_id),
            _ => (false, None),
        }
    }

    pub(crate) async fn owned_profile_for_policy_select() -> AppResult<Option<String>> {
        let snapshot = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|_| AppError::internal("未能读取 Android 运行配置身份"))??;
        super::owned_profile_from_snapshot(snapshot)
    }

    static PROFILE_APPLY_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
    static PROFILE_OPERATION_GENERATION: AtomicU64 = AtomicU64::new(0);

    struct ProfileApplyGate;
    impl ProfileApplyGate {
        fn enter() -> Self {
            let _slot = owned_proxy_mutex()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            PROFILE_OPERATION_GENERATION.fetch_add(1, Ordering::AcqRel);
            PROFILE_APPLY_IN_PROGRESS.store(true, Ordering::Release);
            Self
        }
    }
    impl Drop for ProfileApplyGate {
        fn drop(&mut self) {
            PROFILE_APPLY_IN_PROGRESS.store(false, Ordering::Release);
        }
    }

    pub(crate) async fn stop_profile_for_removal(profile: &str) -> AppResult<bool> {
        let profile = profile.to_owned();
        // Own the lifecycle guard until the dispatched native action completes,
        // even if the IPC caller stops waiting.
        tauri::async_runtime::spawn(async move { stop_profile_owned(&profile).await })
            .await
            .map_err(|_| super::profile_stop_uncertain())?
    }

    async fn stop_profile_owned(profile: &str) -> AppResult<bool> {
        let _vpn = vpn_lifecycle_lock().try_lock().map_err(|_| {
            AppError::conflict("android_vpn", "capture", "Android VPN 正在切换，未删除配置")
        })?;
        let uncertain = || AppError {
            code: "config_apply_uncertain",
            message: "未确认 Android 已停止原配置；没有删除或重试".into(),
            details: None,
        };
        let not_submitted = || AppError {
            code: "config_apply_not_submitted",
            message: "运行身份未确认，尚未派发停机或删除，请重新核对".into(),
            details: None,
        };
        let before = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|_| not_submitted())?
            .map_err(|_| not_submitted())?;
        if !before.proxy_running {
            if !super::confirmed_idle(&before) {
                return Err(not_submitted());
            }
            return Ok(false);
        }
        if before.profile_id.as_deref() != Some(profile)
            || before.core_instance_id.is_none()
            || before.config_revision.is_none()
        {
            return Err(not_submitted());
        }
        let _gate = ProfileApplyGate::enter();
        clear_owned_proxy_slot();
        let app = app_handle().map_err(|_| not_submitted())?.clone();
        let native = app.clone();
        let instance = before.core_instance_id.clone().ok_or_else(not_submitted)?;
        let revision = before.config_revision.clone().ok_or_else(not_submitted)?;
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            native.native_io().vpn_stop_expected(&instance, &revision)
        })
        .await
        .map_err(|_| uncertain())?
        .map_err(|_| uncertain())?;
        if receipt.error.as_deref() == Some("stale_identity") {
            return Err(AppError::conflict(
                "android_vpn",
                "identity",
                "运行实例已变化，未执行停机或删除",
            ));
        }
        let after = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|_| uncertain())?
            .map_err(|_| uncertain())?;
        if !super::confirmed_profile_stop(&before, &receipt, &after) {
            return Err(uncertain());
        }
        network_probe::emit_host_network_changed(&app, "android_vpn.profile_stop_confirmed");
        Ok(true)
    }

    /// The v2 runtime owner holds the configuration lock. Never wait for a VPN
    /// lifecycle transition that may itself be waiting for that lock.
    pub(crate) async fn apply_profile_if_running(
        state: &AppState,
        target: &crate::models::proxy_config::ProxyConfig,
    ) -> AppResult<Option<crate::kernel::zero::queries::KernelRuntimeIdentity>> {
        let state = state.clone();
        let target = target.clone();
        tauri::async_runtime::spawn(async move { apply_profile_owned(&state, &target).await })
            .await
            .map_err(|_| super::profile_stop_uncertain())?
    }

    async fn apply_profile_owned(
        state: &AppState,
        target: &crate::models::proxy_config::ProxyConfig,
    ) -> AppResult<Option<crate::kernel::zero::queries::KernelRuntimeIdentity>> {
        let _vpn = vpn_lifecycle_lock().try_lock().map_err(|_| {
            AppError::conflict("android_vpn", "capture", "Android VPN 正在切换，未提交配置")
        })?;
        let uncertain = || AppError {
            code: "config_apply_uncertain",
            message: "Android 未确认新配置及 VPN 状态；请核对运行状态，不要重试".into(),
            details: None,
        };
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|_| uncertain())??;
        if !native.proxy_running {
            if !super::confirmed_idle(&native) {
                return Err(uncertain());
            }
            return Ok(None);
        }
        let app = app_handle()?.clone();
        let tun = native.external_tun_attached && native.tunnel_established;
        let proxy = native.system_proxy_attached;
        if native.external_tun_attached != native.tunnel_established
            || (proxy && !native.system_proxy_supported)
        {
            return Err(uncertain());
        }
        let mut request =
            super::prepare_android_start_request_for_profile(state, target, tun || proxy, proxy)?;
        let port = request.http_proxy_port;
        request.reload_config = true;
        // A proxy-only Android session has no TUN DNS capture to confirm.
        let expected_dns_hijack = request.dns_hijack == Some(true) && tun;
        let gate = ProfileApplyGate::enter();
        state.invalidate_observation();
        clear_owned_proxy_slot();
        let native_app = app.clone();
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            let io = native_app.native_io();
            if tun {
                io.vpn_prepare_and_start(&request)
            } else if proxy {
                io.vpn_enable_system_proxy(&request)
            } else {
                io.vpn_start_proxy(&request)
            }
        })
        .await
        .map_err(|_| uncertain())?
        .map_err(|_| uncertain())?;
        if !receipt.ok {
            // Native replacement can already have stopped the previous runtime, even
            // on a negative reply. Never interpret this as a safe rollback/replay.
            return Err(uncertain());
        }
        let observed = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|_| uncertain())?
            .map_err(|_| uncertain())?;
        let core_instance_id = super::confirmed_profile_apply(
            &target.id,
            &receipt,
            &observed,
            tun,
            proxy,
            port,
            expected_dns_hijack,
        )
        .ok_or_else(uncertain)?;
        state.bind_observation(
            target,
            &core_instance_id,
            observed.config_revision.as_deref(),
            false,
        );
        state.set_unconfirmed_runtime_mode(None);
        drop(gate);
        let _ = sync_owned_proxy_slot();
        network_probe::emit_host_network_changed(&app, "android_vpn.profile_switched");
        Ok(Some(crate::kernel::zero::queries::KernelRuntimeIdentity {
            core_instance_id,
        }))
    }
}

#[cfg(target_os = "android")]
pub(crate) use platform::{
    apply_profile_if_running, begin_managed_proxy_dial, connect, connection_status, core_overview,
    detect_kernel_version, disconnect, dispatch_ipc_frame, is_tun_running, launch_trace_snapshot,
    lock_vpn_lifecycle, native_snapshot, owned_managed_http_proxy, owned_profile_for_policy_select,
    probe_outbound_via_probe_session, reapply_tun_if_running, register_app_handle,
    runtime_status_for_policy_select, snapshot, start_fetch_session, start_probe_session,
    stop_profile_for_removal, system_proxy_disable, system_proxy_enable, system_proxy_status,
    tun_disable, tun_enable, tun_status, FetchSessionLease,
};

pub(crate) fn strip_v1_revision_fields_from_query(query: &mut Value) {
    let Some(map) = query.as_object_mut() else {
        return;
    };
    for key in ["traffic_stats", "packet_routes"] {
        if let Some(payload) = map.get_mut(key).and_then(Value::as_object_mut) {
            payload.remove("expected_config_revision");
            payload.remove("expected_intent_revision");
        }
    }
}

pub(crate) fn strip_v1_revision_fields_from_command_params(params: &mut Value) {
    let Some(map) = params.as_object_mut() else {
        return;
    };
    map.remove("expected_config_revision");
    map.remove("expected_intent_revision");
}

pub(crate) fn inject_host_config_revision_if_missing(result: &mut Value, revision: u64) {
    let Some(root) = result.as_object_mut() else {
        return;
    };
    if let Some(runtime) = root.get_mut("runtime").and_then(Value::as_object_mut) {
        runtime
            .entry("config_revision".to_string())
            .or_insert_with(|| json!(revision));
    }
    if let Some(inner) = root.get_mut("result").and_then(Value::as_object_mut) {
        if inner.contains_key("core_instance_id") {
            inner
                .entry("config_revision".to_string())
                .or_insert_with(|| json!(revision));
        }
    }
}

fn profile_stop_uncertain() -> AppError {
    AppError {
        code: "config_apply_uncertain",
        message: "Android 操作结果未确认，请核对运行状态，勿重复执行".into(),
        details: None,
    }
}

pub(crate) fn owned_profile_from_snapshot(
    snapshot: VpnNativeSnapshot,
) -> AppResult<Option<String>> {
    if snapshot.proxy_running {
        return snapshot
            .profile_id
            .filter(|id| !id.trim().is_empty())
            .map(Some)
            .ok_or_else(|| AppError::internal("Android 正在连接，但未确认运行配置身份"));
    }
    if confirmed_idle(&snapshot) {
        Ok(None)
    } else {
        Err(AppError::internal("未确认 Android 内核已停止，未更改配置"))
    }
}

pub(crate) fn confirmed_idle(snapshot: &VpnNativeSnapshot) -> bool {
    snapshot.phase == "stopped"
        && !snapshot.proxy_running
        && !snapshot.tunnel_established
        && !snapshot.external_tun_attached
        && !snapshot.system_proxy_attached
}

fn confirmed_profile_stop(
    before: &VpnNativeSnapshot,
    receipt: &VpnStopReceipt,
    after: &VpnNativeSnapshot,
) -> bool {
    receipt.ok
        && receipt.stopped
        && receipt.was_running
        && before
            .core_instance_id
            .as_ref()
            .is_some_and(|id| !id.trim().is_empty())
        && before
            .config_revision
            .as_ref()
            .is_some_and(|id| !id.trim().is_empty())
        && receipt.core_instance_id == before.core_instance_id
        && receipt.config_revision == before.config_revision
        && confirmed_idle(after)
}

#[test]
fn profile_removal_requires_matching_stop_identity_and_idle_capture() {
    let before: VpnNativeSnapshot = serde_json::from_value(json!({
        "proxyRunning": true, "profileId": "fixture", "coreInstanceId": "instance",
        "configRevision": "7"
    }))
    .unwrap();
    let mut receipt: VpnStopReceipt = serde_json::from_value(json!({
        "ok": true, "stopped": true, "wasRunning": true,
        "coreInstanceId": "instance", "configRevision": "7"
    }))
    .unwrap();
    let mut after: VpnNativeSnapshot = serde_json::from_value(json!({"phase":"stopped"})).unwrap();
    assert!(confirmed_profile_stop(&before, &receipt, &after));
    receipt.config_revision = Some("6".into());
    assert!(!confirmed_profile_stop(&before, &receipt, &after));
    receipt.config_revision = Some("7".into());
    after.external_tun_attached = true;
    assert!(!confirmed_profile_stop(&before, &receipt, &after));
    after.external_tun_attached = false;
    after.phase = "recovering".into();
    assert!(!confirmed_profile_stop(&before, &receipt, &after));
    for value in [
        json!({}),
        json!({"phase":"failed"}),
        json!({"phase":"fenced"}),
        json!({"phase":"stopped","externalTunAttached":true}),
    ] {
        let unknown = serde_json::from_value(value).unwrap();
        assert!(!confirmed_idle(&unknown));
        assert!(!confirmed_profile_stop(&before, &receipt, &unknown));
        assert!(owned_profile_from_snapshot(unknown).is_err());
    }
    after.phase = "stopped".into();
    assert_eq!(owned_profile_from_snapshot(after).unwrap(), None);
}

fn confirmed_profile_apply(
    target: &str,
    receipt: &tauri_plugin_znet_native_io::VpnStartReceipt,
    live: &VpnNativeSnapshot,
    tun: bool,
    system_proxy: bool,
    port: Option<u16>,
    dns_hijack: bool,
) -> Option<String> {
    let instance = receipt
        .core_instance_id
        .as_ref()
        .filter(|id| !id.trim().is_empty())?;
    let revision = receipt
        .config_revision
        .as_ref()
        .filter(|id| !id.trim().is_empty())?;
    if !receipt.ok
        || !live.proxy_running
        || receipt.profile_id.as_deref() != Some(target)
        || live.profile_id.as_deref() != Some(target)
        || live.core_instance_id.as_ref() != Some(instance)
        || live.config_revision.as_ref() != Some(revision)
        || receipt.external_tun_attached != tun
        || live.external_tun_attached != tun
        || live.tunnel_established != tun
        || receipt.system_proxy_attached != system_proxy
        || live.system_proxy_attached != system_proxy
        || (system_proxy
            && (!live.system_proxy_supported
                || port.is_none_or(|port| port == 0)
                || receipt.managed_http_proxy_port != port
                || live.managed_http_proxy_port != port
                || receipt.http_proxy_port != port
                || live.http_proxy_port != port))
        || (tun
            && (!receipt.protected_egress
                || !live.protected_egress
                || receipt.dns_hijack != dns_hijack
                || live.dns_hijack != dns_hijack
                || reconcile_native_snapshot(live).vpn_state != VpnState::TakenOver))
        || (dns_hijack && (!receipt.dns_confirmed || !live.dns_confirmed || !live.dns_hijack))
    {
        return None;
    }
    Some(instance.clone())
}

#[cfg(test)]
#[test]
fn confirmed_android_profile_apply_requires_matching_native_revision_and_capture() {
    let receipt: tauri_plugin_znet_native_io::VpnStartReceipt = serde_json::from_value(json!({
        "ok": true, "profileId": "candidate", "coreInstanceId": "native-instance",
        "configRevision": "native-revision", "systemProxyAttached": true, "httpProxyPort": 7890, "managedHttpProxyPort": 7890,
    }))
    .unwrap();
    let mut live: VpnNativeSnapshot = serde_json::from_value(json!({
        "proxyRunning": true, "profileId": "candidate", "coreInstanceId": "native-instance",
        "configRevision": "native-revision", "systemProxySupported": true,
        "systemProxyAttached": true, "httpProxyPort": 7890, "managedHttpProxyPort": 7890,
    }))
    .unwrap();
    let check = |live: &VpnNativeSnapshot| {
        confirmed_profile_apply("candidate", &receipt, live, false, true, Some(7890), false)
    };
    assert_eq!(check(&live).as_deref(), Some("native-instance"));
    live.managed_http_proxy_port = None;
    assert!(check(&live).is_none());
    live.managed_http_proxy_port = Some(1080);
    assert!(check(&live).is_none());
    live.managed_http_proxy_port = Some(7890);
    live.tunnel_established = true;
    assert!(check(&live).is_none());
    live.tunnel_established = false;
    live.http_proxy_port = Some(7891);
    assert!(check(&live).is_none());
    live.http_proxy_port = Some(7890);
    live.config_revision = Some("different".into());
    assert!(check(&live).is_none());
}

pub(crate) fn clamp_android_mtu(mtu: u16) -> u16 {
    if mtu == 0 {
        DEFAULT_ANDROID_TUN_MTU
    } else {
        mtu.clamp(MIN_ANDROID_TUN_MTU, MAX_ANDROID_TUN_MTU)
    }
}

pub(crate) fn resolve_android_tun_ipv4(configured: &str) -> String {
    let trimmed = configured.trim();
    if let Some((ip, prefix)) = trimmed.split_once('/') {
        if ip.parse::<std::net::Ipv4Addr>().is_ok()
            && prefix.parse::<u8>().is_ok_and(|p| (1..=32).contains(&p))
        {
            return trimmed.to_owned();
        }
    }
    DEFAULT_ANDROID_TUN_IPV4.to_owned()
}

pub(crate) fn resolve_android_tun_ipv6(
    dual_stack: bool,
    configured: Option<&str>,
) -> Option<String> {
    if !dual_stack {
        return None;
    }
    if let Some(trimmed) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((ip, prefix)) = trimmed.split_once('/') {
            if ip.parse::<std::net::Ipv6Addr>().is_ok()
                && prefix.parse::<u8>().is_ok_and(|p| (1..=128).contains(&p))
            {
                return Some(trimmed.to_owned());
            }
        }
    }
    Some(DEFAULT_ANDROID_TUN_IPV6.to_owned())
}

/// Reconcile real Android `ZNetVpnService` + `NativeVpnRuntime` evidence into
/// the authoritative `MobilePlatformSnapshot` via `znet_client_core::mobile::reconcile`.
pub(crate) fn reconcile_native_snapshot(native: &VpnNativeSnapshot) -> MobilePlatformSnapshot {
    if !native.bundled_kernel_available {
        let reconciled = reconcile(None, None);
        return MobilePlatformSnapshot {
            platform: "android",
            mobile: true,
            minimum_android_api: 24,
            runtime_owner: "android-vpn-service",
            bundled_kernel_available: false,
            core_distribution: "bundled-with-application",
            adaptation_state: "not-adapted",
            vpn_supported: false,
            system_proxy_supported: false,
            reason: Some(MOBILE_RUNTIME_REASON),
            kernel_state: reconciled.kernel_state,
            vpn_state: reconciled.vpn_state,
            observation_state: "unsupported",
            core_instance_id: None,
            profile_id: None,
            config_revision: None,
            unsupported_capabilities: unsupported_capabilities(true),
        };
    }

    let runtime_identity = RuntimeIdentity {
        core_instance_id: native.core_instance_id.clone().unwrap_or_default(),
        profile_id: native.profile_id.clone().unwrap_or_default(),
        config_revision: native.config_revision.clone().unwrap_or_default(),
    };
    let runtime_evidence = if native.proxy_running || !runtime_identity.core_instance_id.is_empty()
    {
        Some(RuntimeEvidence {
            identity: runtime_identity.clone(),
            proxy_running: native.proxy_running,
            external_tun_attached: native.external_tun_attached,
            protected_egress: native.protected_egress,
            dns_confirmed: native.dns_confirmed,
        })
    } else {
        None
    };

    let platform_identity = RuntimeIdentity {
        core_instance_id: native.platform_core_instance_id.clone().unwrap_or_default(),
        profile_id: native.platform_profile_id.clone().unwrap_or_default(),
        config_revision: native.platform_config_revision.clone().unwrap_or_default(),
    };
    let platform_evidence = PlatformEvidence {
        identity: platform_identity,
        authorized: native.authorized,
        tunnel_established: native.tunnel_established,
        physical_network_available: native.physical_network_available,
    };

    let reconciled = reconcile(runtime_evidence.as_ref(), Some(&platform_evidence));
    let observation_state = if reconciled.vpn_state == VpnState::TakenOver || native.proxy_running {
        "live"
    } else {
        "idle"
    };
    let (core_instance_id, profile_id, config_revision) = match reconciled.identity {
        Some(id) => (
            Some(id.core_instance_id),
            Some(id.profile_id),
            Some(id.config_revision),
        ),
        None if native.proxy_running => (
            native.core_instance_id.clone(),
            native.profile_id.clone(),
            native.config_revision.clone(),
        ),
        None => (None, None, None),
    };

    MobilePlatformSnapshot {
        platform: "android",
        mobile: true,
        minimum_android_api: 24,
        runtime_owner: "android-vpn-service",
        bundled_kernel_available: true,
        core_distribution: "bundled-with-application",
        adaptation_state: "adapted",
        vpn_supported: true,
        system_proxy_supported: native.system_proxy_supported,
        reason: None,
        kernel_state: reconciled.kernel_state,
        vpn_state: reconciled.vpn_state,
        observation_state,
        core_instance_id,
        profile_id,
        config_revision,
        unsupported_capabilities: Vec::new(),
    }
}

/// Derive Android GUI power connection state strictly from whether the embedded
/// Zero Core proxy runtime is running, independent of whether Android VPN/TUN
/// takeover is attached.
pub(crate) fn derive_android_connection_state(
    native: &VpnNativeSnapshot,
    platform: &MobilePlatformSnapshot,
) -> (bool, &'static str) {
    let connected = native.proxy_running;
    let stage = if native.phase == "stopping" || native.phase == "disposing" {
        "stopping"
    } else if connected {
        if native.tunnel_established && platform.vpn_state == VpnState::Recovering {
            "recovering"
        } else {
            "connected"
        }
    } else {
        "disconnected"
    };
    (connected, stage)
}

/// Fail-closed validation of an Android `vpn_stop` receipt: BOTH `ok` and
/// `stopped` must be `true` before reporting a confirmed stop.
pub(crate) fn validate_stop_receipt(receipt: &VpnStopReceipt) -> AppResult<()> {
    if receipt.ok && receipt.stopped {
        return Ok(());
    }
    let message = receipt
        .error
        .clone()
        .unwrap_or_else(|| "Android VPN 停止未确认，请刷新状态核对".to_string());
    Err(AppError {
        code: "result_unknown",
        message,
        details: Some(json!({
            "ok": receipt.ok,
            "stopped": receipt.stopped,
            "wasRunning": receipt.was_running,
            "stopState": "unconfirmed",
        })),
    })
}

/// Merge the optional unserialized pre-lock `vpn_stop()` result with the
/// serialized post-lock `vpn_stop()` result.
///
/// If the first `vpn_stop()` returned an error, `!ok`, or `!stopped`, a
/// subsequent empty-slot `{ ok: true, stopped: true, wasRunning: false }`
/// receipt MUST NEVER wipe out that failure and turn `disconnect()` into `Ok`.
pub(crate) fn reconcile_disconnect_stop_results(
    initial_stop: Option<AppResult<VpnStopReceipt>>,
    second_stop: AppResult<VpnStopReceipt>,
) -> AppResult<()> {
    let second_outcome = second_stop.and_then(|receipt| validate_stop_receipt(&receipt));
    let Some(first_stop) = initial_stop else {
        return second_outcome;
    };
    let first_outcome = first_stop.and_then(|receipt| validate_stop_receipt(&receipt));
    match (first_outcome, second_outcome) {
        (Ok(()), Ok(())) => Ok(()),
        (Ok(()), Err(second_err)) => Err(second_err),
        (Err(first_err), Ok(())) => Err(first_err),
        (Err(mut first_err), Err(second_err)) => {
            if first_err.message != second_err.message {
                first_err
                    .message
                    .push_str(&format!("; follow-up stop: {}", second_err.message));
            }
            Err(first_err)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedAndroidTunParams {
    pub(crate) mtu: u16,
    pub(crate) ipv4: String,
    pub(crate) dual_stack: bool,
    pub(crate) ipv6: Option<String>,
}

/// Resolve effective TUN parameters through the current configuration owner.
pub(crate) fn resolve_effective_android_tun_params(
    state: &AppState,
) -> AppResult<ResolvedAndroidTunParams> {
    let (app, active) = state.snapshot_app_and_active()?;
    let params = compose::build_tun_params_for_profile(&app, active.as_ref())?;
    Ok(resolve_android_tun_plan(&params, &app.system_proxy.tun))
}

fn resolve_android_tun_plan(
    params: &Value,
    tun_defaults: &crate::models::app_config::AppTunConfig,
) -> ResolvedAndroidTunParams {
    let raw_mtu = params
        .get("mtu")
        .and_then(Value::as_u64)
        .and_then(|value| u16::try_from(value).ok())
        .unwrap_or(tun_defaults.mtu);
    let raw_addr = params
        .get("addr")
        .and_then(Value::as_str)
        .unwrap_or(&tun_defaults.addr);
    let dual_stack = params
        .get("dual_stack")
        .and_then(Value::as_bool)
        .unwrap_or(tun_defaults.dual_stack);
    let secondary_addr = match params.get("secondary_addr") {
        Some(Value::String(value)) => Some(value.as_str()),
        Some(Value::Null) => None,
        _ => tun_defaults.secondary_addr.as_deref(),
    };
    let mtu = clamp_android_mtu(raw_mtu);
    let ipv4 = resolve_android_tun_ipv4(raw_addr);
    let ipv6 = resolve_android_tun_ipv6(dual_stack, secondary_addr);
    ResolvedAndroidTunParams {
        mtu,
        ipv4,
        dual_stack,
        ipv6,
    }
}

pub(crate) fn build_fallback_tun_status(
    state: &AppState,
    native: &VpnNativeSnapshot,
) -> AppResult<GuiTunStatus> {
    let resolved = resolve_effective_android_tun_params(state)?;
    let running = native.proxy_running && native.external_tun_attached && native.tunnel_established;
    let mut addresses = vec![resolved.ipv4.clone()];
    if let Some(ref ipv6) = resolved.ipv6 {
        addresses.push(ipv6.clone());
    }
    Ok(GuiTunStatus {
        key: "tun".to_string(),
        supported: native.bundled_kernel_available,
        enabled: running,
        state: if running {
            "running".to_string()
        } else {
            "stopped".to_string()
        },
        reason: native.last_error.clone(),
        name: Some("tun0".to_string()),
        addr: Some(resolved.ipv4),
        addresses,
        mtu: Some(resolved.mtu),
        tag: Some("tun-in".to_string()),
        healthy: running,
        auto_route: false,
        include_cidrs: None,
        exclude_cidrs: None,
        dual_stack: resolved.dual_stack,
        strict_route: false,
        dns_hijack: native.dns_hijack,
        fake_ip_enabled: false,
        dns_hijacked_queries: 0,
        egress_interface: None,
        egress_interface_v4: None,
        egress_interface_v6: None,
        ipv4_egress: GuiTunFamilyEgress {
            availability: if native.physical_network_available {
                "available".to_string()
            } else {
                "unknown".to_string()
            },
            interface: None,
            reason: None,
        },
        ipv6_egress: GuiTunFamilyEgress {
            availability: "unknown".to_string(),
            interface: None,
            reason: None,
        },
        network_generation: native.network_generation,
        reconciled_network_generation: None,
        lifecycle_phase: Some(native.phase.clone()),
        address_family_policy: None,
        ipv6_to_ipv4_fallbacks: 0,
        last_error: native.last_error.clone(),
        managed_by_config: false,
        host_dns: None,
    })
}

fn is_globally_routable_unicast_v4(v4: std::net::Ipv4Addr) -> bool {
    let [o0, o1, o2, _] = v4.octets();
    // Reject all non-globally-routable IPv4 ranges:
    // - 0.0.0.0/8 ("this network" / unspecified)
    // - 10.0.0.0/8 (RFC 1918 private)
    // - 100.64.0.0/10 (RFC 6598 CGNAT)
    // - 127.0.0.0/8 (loopback)
    // - 169.254.0.0/16 (link-local)
    // - 172.16.0.0/12 (RFC 1918 private)
    // - 192.0.0.0/24 (IETF protocol assignments)
    // - 192.0.2.0/24 (TEST-NET-1 documentation)
    // - 192.168.0.0/16 (RFC 1918 private)
    // - 198.18.0.0/15 (benchmarking / Fake-IP)
    // - 198.51.100.0/24 (TEST-NET-2 documentation)
    // - 203.0.113.0/24 (TEST-NET-3 documentation)
    // - 224.0.0.0/4 (multicast)
    // - 240.0.0.0/4 (Class E reserved, including 240.0.0.1 and 255.255.255.255)
    if o0 == 0
        || o0 == 10
        || (o0 == 100 && (o1 & 0xc0) == 64)
        || o0 == 127
        || (o0 == 169 && o1 == 254)
        || (o0 == 172 && (o1 & 0xf0) == 16)
        || (o0 == 192 && o1 == 0 && o2 == 0)
        || (o0 == 192 && o1 == 0 && o2 == 2)
        || (o0 == 192 && o1 == 168)
        || (o0 == 198 && (o1 & 0xfe) == 18)
        || (o0 == 198 && o1 == 51 && o2 == 100)
        || (o0 == 203 && o1 == 0 && o2 == 113)
        || (o0 & 0xf0) == 224
        || o0 >= 240
    {
        return false;
    }
    true
}

fn is_globally_routable_unicast_v6(v6: std::net::Ipv6Addr) -> bool {
    let [s0, s1, s2, ..] = v6.segments();
    // Accept ONLY global unicast 2000::/3 (rejects ::, ::1, fc00::/7 ULA, fe80::/10, ff00::/8, etc.).
    if (s0 & 0xe000) != 0x2000 {
        return false;
    }
    // Reject documentation 2001:db8::/32
    if s0 == 0x2001 && s1 == 0x0db8 {
        return false;
    }
    // Reject benchmarking 2001:2::/48
    if s0 == 0x2001 && s1 == 0x0002 && s2 == 0x0000 {
        return false;
    }
    // Reject ORCHID 2001:10::/28 and ORCHIDv2 2001:20::/28
    if s0 == 0x2001 && ((s1 & 0xfff0) == 0x0010 || (s1 & 0xfff0) == 0x0020) {
        return false;
    }
    true
}

/// Extract plaintext UDP/TCP port-53 public IP DNS servers from the sanitized
/// candidate config for Android `VpnService.Builder.addDnsServer()` when
/// `dns_hijack` is explicitly disabled (`false`).
///
/// NEVER extracts DoH/DoT/DoQ numeric `host` or `bootstrap` addresses (which
/// may not serve plaintext port-53 DNS), and never returns non-globally-routable
/// or virtual-peer addresses. Falls back to safe public port-53 upstreams
/// (`1.1.1.1` / `2606:4700:4700::1111`).
pub(crate) fn extract_android_tun_dns_servers(candidate: &Value, dual_stack: bool) -> Vec<String> {
    let mut ipv4s: Vec<String> = Vec::new();
    let mut ipv6s: Vec<String> = Vec::new();
    let mut push_public_ip = |raw: &str| {
        let trimmed = raw.trim().trim_matches(|c| c == '[' || c == ']');
        let Ok(ip) = trimmed.parse::<std::net::IpAddr>() else {
            return;
        };
        match ip {
            std::net::IpAddr::V4(v4) => {
                if !is_globally_routable_unicast_v4(v4) {
                    return;
                }
                let text = v4.to_string();
                if !ipv4s.contains(&text) && ipv4s.len() < 4 {
                    ipv4s.push(text);
                }
            }
            std::net::IpAddr::V6(v6) => {
                if !dual_stack || !is_globally_routable_unicast_v6(v6) {
                    return;
                }
                let text = v6.to_string();
                if !ipv6s.contains(&text) && ipv6s.len() < 4 {
                    ipv6s.push(text);
                }
            }
        }
    };

    if let Some(dns) = candidate.pointer("/runtime/dns") {
        let default_tag = dns.get("default_server").and_then(Value::as_str);
        if let Some(servers) = dns.get("servers").and_then(Value::as_object) {
            let mut ordered: Vec<&Value> = Vec::with_capacity(servers.len());
            if let Some(tag) = default_tag {
                if let Some(server) = servers.get(tag) {
                    ordered.push(server);
                }
            }
            for (tag, server) in servers {
                if default_tag != Some(tag.as_str()) {
                    ordered.push(server);
                }
            }
            for server in ordered {
                let is_plaintext_udp_or_tcp = server
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| {
                        kind.eq_ignore_ascii_case("udp") || kind.eq_ignore_ascii_case("tcp")
                    });
                if !is_plaintext_udp_or_tcp {
                    continue;
                }
                let port_is_standard_53 = match server.get("port") {
                    None | Some(Value::Null) => true,
                    Some(port_val) => port_val.as_u64() == Some(53),
                };
                if !port_is_standard_53 {
                    continue;
                }
                if let Some(host) = server.get("host").and_then(Value::as_str) {
                    push_public_ip(host);
                }
            }
        }
    }

    if ipv4s.is_empty() {
        ipv4s.push("1.1.1.1".to_string());
    }
    if dual_stack && ipv6s.is_empty() {
        ipv6s.push("2606:4700:4700::1111".to_string());
    }
    ipv4s.into_iter().chain(ipv6s).collect()
}

/// Resolve persisted Android per-app split-tunnel policy from `AppTunConfig`.
/// Rejects `"whitelist"` mode with zero valid packages instead of silently
/// falling back to proxying all applications.
pub(crate) fn resolve_android_app_bypass(
    tun: &crate::models::app_config::AppTunConfig,
) -> AppResult<(String, Vec<String>)> {
    let mode = match tun.app_bypass_mode.trim().to_ascii_lowercase().as_str() {
        "" | "all" => "all".to_string(),
        "blacklist" => "blacklist".to_string(),
        "whitelist" => "whitelist".to_string(),
        other => {
            return Err(AppError::invalid_argument(format!(
                "不支持的分应用代理模式：{other}"
            )));
        }
    };
    if mode == "all" {
        return Ok((mode, Vec::new()));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut packages = Vec::new();
    for raw in &tun.app_bypass_packages {
        let trimmed = raw.trim();
        if !tauri_plugin_znet_native_io::is_valid_android_package_name(trimmed) {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            packages.push(trimmed.to_string());
            if packages.len() >= tauri_plugin_znet_native_io::MAX_VPN_BYPASS_PACKAGES {
                break;
            }
        }
    }
    if mode == "whitelist" && packages.is_empty() {
        return Err(AppError {
            code: "invalid_argument",
            message: "分应用代理处于「经过代理」模式，请至少选择 1 个应用后再开启或应用 TUN"
                .to_string(),
            details: Some(json!({ "reason": "empty-whitelist-packages" })),
        });
    }
    Ok((mode, packages))
}

/// Compose the active proxy configuration + client settings into a Zero Core JSON
/// configuration ready for Android external-TUN execution, including the persisted
/// per-app VPN split-tunnel policy.
pub(crate) fn prepare_android_start_request(
    state: &AppState,
) -> AppResult<(String, VpnStartRequest)> {
    prepare_android_start_request_inner(state, true, false)
        .map(|(profile, request)| (profile.id, request))
}

/// Compose the start request for proxy-only (non-TUN) Android startup so starting
/// the local mixed proxy is never blocked by TUN per-app whitelist selection.
pub(crate) fn prepare_android_proxy_start_request(
    state: &AppState,
) -> AppResult<(crate::models::proxy_config::ProxyConfig, VpnStartRequest)> {
    prepare_android_start_request_inner(state, false, false)
}

/// Prepare a lightweight probe-session start request from the currently active
/// proxy profile without touching TUN, system proxy, or external rule-set overlays.
pub(crate) fn prepare_android_probe_start_request(
    state: &AppState,
    target_tags: &[String],
) -> AppResult<VpnProbeStartRequest> {
    let (app, active) = crate::configuration::runtime_apply::admitted_runtime(state)?;
    let active = active.ok_or_else(|| AppError::invalid_argument("请先导入配置文件后再测速"))?;
    let content = active
        .content
        .as_ref()
        .ok_or_else(|| AppError::invalid_argument("活动配置缺少内容，请重新导入或同步配置"))?;
    if !content.is_object() {
        return Err(AppError::invalid_argument("活动配置必须是 JSON 对象"));
    }
    let mut candidate = compose::strip_gui_only_fields(content);
    // "Follow route.final" must refer to this temporary runtime, not the live proxy.
    candidate["route"] = json!({"final": {"type": "direct"}});
    compose::apply_selections(&mut candidate, &active.selections)?;
    compose_temporary_android_dns(&app, &active, &mut candidate)?;
    crate::services::url_test::apply_url(&mut candidate, &app.core.url_test.url)?;
    sanitize_android_candidate_config(&mut candidate)?;
    prune_android_probe_groups(&mut candidate, target_tags);
    apply_android_probe_observability_bounds(&mut candidate);
    let config_json = serde_json::to_string(&candidate).map_err(|error| {
        AppError::internal(format!("failed to serialize Android probe config: {error}"))
    })?;
    let request = VpnProbeStartRequest {
        profile_id: active.id,
        config_json,
    };
    if !request.valid() {
        return Err(AppError::invalid_argument("临时测速配置超出允许范围"));
    }
    Ok(request)
}

/// Temporary runtimes retain profile selections and DNS ownership without adding capture.
fn compose_temporary_android_dns(
    app: &crate::models::app_config::AppConfig,
    profile: &crate::models::proxy_config::ProxyConfig,
    candidate: &mut Value,
) -> AppResult<()> {
    if app.dns_disabled && !compose::profile_dns_wins(app, Some(profile)) {
        if let Some(runtime) = candidate.get_mut("runtime").and_then(Value::as_object_mut) {
            runtime.remove("dns");
        }
        return Ok(());
    }
    let mut source = profile.clone();
    source.content = Some(candidate.clone());
    let dns = compose::compose_effective_dns(app, Some(&source))?;
    let root = candidate
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("临时运行配置必须是 JSON 对象"))?;
    let runtime = root.entry("runtime").or_insert_with(|| json!({}));
    runtime
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("runtime 必须是 JSON 对象"))?
        .insert("dns".into(), dns);
    Ok(())
}

/// Temporary offline probe sessions have no event-log or device-load subscribers.
/// Tightening these Core runtime budgets prevents 1 Hz stats snapshots across
/// 1,024 outbounds from accumulating ~94 MiB of in-memory `serde_json::Value` trees.
const ANDROID_PROBE_EVENT_LOG_CAPACITY: u64 = 16;
const ANDROID_PROBE_EVENT_LOG_STATS_MAX_BYTES: u64 = 65_536;
const ANDROID_PROBE_DEVICE_LOAD_INTERVAL_SECONDS: u64 = 0;

fn apply_android_probe_observability_bounds(candidate: &mut Value) {
    if !candidate.get("runtime").is_some_and(Value::is_object) {
        candidate["runtime"] = json!({});
    }
    if let Some(runtime) = candidate.get_mut("runtime").and_then(Value::as_object_mut) {
        runtime.insert(
            "event_log_capacity".to_string(),
            json!(ANDROID_PROBE_EVENT_LOG_CAPACITY),
        );
        runtime.insert(
            "event_log_stats_max_bytes".to_string(),
            json!(ANDROID_PROBE_EVENT_LOG_STATS_MAX_BYTES),
        );
        runtime.insert(
            "device_load_sample_interval_seconds".to_string(),
            json!(ANDROID_PROBE_DEVICE_LOAD_INTERVAL_SECONDS),
        );
    }
}

/// Sanitize a native/plugin fetch error string into a bounded safe error code token.
/// Never retains URLs, credentials, query strings, or free-form payloads.
#[cfg(any(target_os = "android", test))]
pub(crate) fn sanitize_fetch_error_code(raw: Option<&str>) -> String {
    let Some(text) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return "fetch_start_failed".to_string();
    };
    if text.contains("://")
        || text.contains('@')
        || text.contains('?')
        || text.contains('&')
        || text.contains('/')
    {
        return "fetch_start_failed".to_string();
    }
    let cleaned: String = text
        .chars()
        .take(64)
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
        .collect();
    if cleaned.is_empty() {
        "fetch_start_failed".to_string()
    } else {
        cleaned
    }
}

/// Validate a `VpnFetchStartReceipt`, preserving sanitized native error codes in logs
/// and `AppError.details` instead of swallowing failures (P1-B).
#[cfg(any(target_os = "android", test))]
pub(crate) fn validate_fetch_start_receipt(
    receipt: VpnFetchStartReceipt,
) -> AppResult<(String, String)> {
    let instance = receipt
        .instance
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let http_proxy_url = receipt
        .http_proxy_url
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if !receipt.ok || instance.is_none() || http_proxy_url.is_none() {
        let native_code = sanitize_fetch_error_code(receipt.error.as_deref().or_else(|| {
            if receipt.ok {
                Some("fetch_proxy_endpoint_missing")
            } else {
                None
            }
        }));
        crate::services::file_logger::emit(
            "warn",
            "android_vpn",
            "android_fetch_session.start_failed",
            Some(json!({
                "nativeError": native_code,
                "receiptOk": receipt.ok,
            })),
        );
        return Err(AppError {
            code: "fetch_session_start_failed",
            message: format!("临时订阅拉取会话启动失败（{native_code}）"),
            details: Some(json!({ "nativeError": native_code })),
        });
    }
    Ok((instance.unwrap(), http_proxy_url.unwrap()))
}

fn is_non_proxy_outbound_tag_or_type(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "" | "direct" | "block" | "reject" | "dns" | "dns-out" | "dns_out"
    )
}

/// Ensure the candidate config for `nativeFetchStart` has a valid
/// `route.final = {"type":"route","outbound":"<tag>"}` (P1-A).
///
/// When the user's profile defaults to `direct` or `reject`, selects a valid proxy
/// policy group (`select`/`selector`/`url_test`/`urltest`/`fallback`, then
/// `load_balance`) or the first non-direct/block/dns proxy outbound tag so the
/// isolated fetch session routes through a real proxy instead of failing with
/// `fetch_selected_outbound_required`.
#[cfg(any(target_os = "android", test))]
pub(crate) fn ensure_fetch_route_final_outbound(candidate: &mut Value) -> AppResult<String> {
    if let Some(existing) = candidate
        .pointer("/route/final")
        .filter(|route| route.get("type").and_then(Value::as_str) == Some("route"))
        .and_then(|route| route.get("outbound").and_then(Value::as_str))
        .map(str::trim)
        .filter(|tag| !is_non_proxy_outbound_tag_or_type(tag))
    {
        return Ok(existing.to_owned());
    }

    let chosen_group = candidate
        .get("policy_groups")
        .and_then(Value::as_array)
        .and_then(|groups| {
            let preferred = groups.iter().find_map(|group| {
                let kind = group
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                if !matches!(
                    kind.as_str(),
                    "select" | "selector" | "url_test" | "urltest" | "url-test" | "fallback"
                ) {
                    return None;
                }
                group
                    .get("tag")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|tag| !is_non_proxy_outbound_tag_or_type(tag))
                    .map(str::to_owned)
            });
            preferred.or_else(|| {
                groups.iter().find_map(|group| {
                    let kind = group
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase();
                    if !matches!(
                        kind.as_str(),
                        "load_balance" | "load-balance" | "loadbalance"
                    ) {
                        return None;
                    }
                    group
                        .get("tag")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|tag| !is_non_proxy_outbound_tag_or_type(tag))
                        .map(str::to_owned)
                })
            })
        });

    let chosen = chosen_group.or_else(|| {
        candidate
            .get("outbounds")
            .and_then(Value::as_array)
            .and_then(|outbounds| {
                outbounds.iter().find_map(|outbound| {
                    let tag = outbound
                        .get("tag")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or_default();
                    if is_non_proxy_outbound_tag_or_type(tag) {
                        return None;
                    }
                    let proto_type = outbound
                        .pointer("/protocol/type")
                        .and_then(Value::as_str)
                        .or_else(|| outbound.get("protocol").and_then(Value::as_str))
                        .or_else(|| outbound.get("type").and_then(Value::as_str))
                        .unwrap_or_default();
                    if is_non_proxy_outbound_tag_or_type(proto_type) {
                        return None;
                    }
                    Some(tag.to_owned())
                })
            })
    });

    let Some(outbound_tag) = chosen else {
        return Err(AppError {
            code: "fetch_selected_outbound_required",
            message: "当前已导入配置缺少可用于代理拉取的节点或策略组".to_string(),
            details: Some(json!({ "nativeError": "fetch_selected_outbound_required" })),
        });
    };

    if !candidate.get("route").is_some_and(Value::is_object) {
        candidate["route"] = json!({});
    }
    candidate["route"]["final"] = json!({
        "type": "route",
        "outbound": outbound_tag,
    });
    Ok(outbound_tag)
}

/// Prepare a lightweight, TUN-free, main-switch-isolated fetch session request
/// from the currently active (or first usable) imported profile so subscription
/// auto-proxy fallback can route through the user's selected outbound without
/// opening Android VPN/TUN or altering the main proxy switch.
#[cfg(any(target_os = "android", test))]
pub(crate) fn prepare_android_fetch_start_request(
    state: &AppState,
    ttl_seconds: u32,
) -> AppResult<VpnFetchStartRequest> {
    let (app, active) = crate::configuration::runtime_apply::admitted_runtime(state)?;
    let selected =
        match active.filter(|profile| profile.content.as_ref().is_some_and(Value::is_object)) {
            Some(profile) => Some(profile),
            None => state
                .get_proxy_configs()?
                .into_iter()
                .find(|profile| profile.content.as_ref().is_some_and(Value::is_object)),
        }
        .ok_or_else(|| AppError::invalid_argument("当前没有可用于拉取订阅的已导入配置"))?;
    crate::services::proxy_config::require_refresh_admitted(&selected)?;
    let content = selected
        .content
        .as_ref()
        .ok_or_else(|| AppError::invalid_argument("已导入配置缺少内容"))?;
    let mut candidate = compose::strip_gui_only_fields(content);
    compose::apply_selections(&mut candidate, &selected.selections)?;
    compose_temporary_android_dns(&app, &selected, &mut candidate)?;
    sanitize_android_candidate_config(&mut candidate)?;
    ensure_fetch_route_final_outbound(&mut candidate)?;
    let config_json = serde_json::to_string(&candidate).map_err(|error| {
        AppError::internal(format!("failed to serialize Android fetch config: {error}"))
    })?;
    let ttl = if ttl_seconds == 0 {
        DEFAULT_ANDROID_FETCH_TTL_SECONDS
    } else {
        ttl_seconds.clamp(MIN_ANDROID_FETCH_TTL_SECONDS, MAX_ANDROID_FETCH_TTL_SECONDS)
    };
    let request = VpnFetchStartRequest {
        profile_id: selected.id,
        config_json,
        ttl_seconds: ttl,
    };
    if !request.valid() {
        return Err(AppError::invalid_argument("临时拉取会话配置超出允许范围"));
    }
    Ok(request)
}

pub(crate) const ANDROID_PROBE_TIMEOUT_MS: u64 = 5_000;
// Core's process-wide probe ceiling, not the mobile owner's 24 command slots.
pub(crate) const ANDROID_PROBE_CONCURRENCY: usize = 8;

pub(crate) fn android_probe_limits(
    runtime: Option<&serde_json::Map<String, Value>>,
) -> AppResult<(u64, usize)> {
    // Timeouts belong to the host caller, never to Core's RuntimeOptions.
    if runtime.is_some_and(|r| r.contains_key("latency_test_timeout_ms")) {
        return Err(AppError::invalid_argument(
            "不支持 runtime.latency_test_timeout_ms",
        ));
    }
    let concurrency = match runtime.and_then(|r| r.get("diagnostic_max_operations")) {
        // Core deserializes both an omitted field and JSON null as None.
        None | Some(Value::Null) => ANDROID_PROBE_CONCURRENCY,
        Some(value) => value
            .as_u64()
            .filter(|n| (1..=ANDROID_PROBE_CONCURRENCY as u64).contains(n))
            .ok_or_else(|| {
                AppError::invalid_argument("runtime.diagnostic_max_operations 必须为 1–8")
            })? as usize,
    };
    Ok((ANDROID_PROBE_TIMEOUT_MS, concurrency))
}

fn prune_android_probe_groups(candidate: &mut Value, target_tags: &[String]) {
    use std::collections::{HashMap, HashSet};

    fn references(value: &Value, names: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    if matches!(key.as_str(), "dialer_proxy" | "detour") {
                        if let Some(tag) = value.as_str() {
                            names.push(tag.to_owned());
                        }
                    }
                    references(value, names);
                }
            }
            Value::Array(items) => {
                for item in items {
                    references(item, names);
                }
            }
            _ => {}
        }
    }

    let Some(root) = candidate.as_object_mut() else {
        return;
    };
    if !root.get("outbound_groups").is_some_and(Value::is_array) {
        return;
    }
    let Some(Value::Array(mut groups)) = root.remove("outbound_groups") else {
        unreachable!()
    };
    let url_test = |group: &Value| matches!(group["type"].as_str(), Some("url_test" | "urltest"));
    let mut pending: Vec<_> = target_tags
        .iter()
        .map(|tag| tag.trim().to_owned())
        .collect();
    for value in root.values() {
        references(value, &mut pending);
    }
    let retained = {
        let by_tag: HashMap<_, _> = groups
            .iter()
            .filter_map(|group| group["tag"].as_str().map(|tag| (tag, group)))
            .collect();
        pending.extend(
            by_tag
                .iter()
                .filter(|(_, group)| !url_test(group))
                .map(|(tag, _)| (*tag).to_owned()),
        );
        let mut seen = HashSet::new();
        while let Some(tag) = pending.pop() {
            if !seen.insert(tag.clone()) {
                continue;
            }
            if let Some(group) = by_tag.get(tag.as_str()) {
                references(group, &mut pending);
                for key in ["outbounds", "members"] {
                    if let Some(members) = group[key].as_array() {
                        pending.extend(
                            members
                                .iter()
                                .filter_map(Value::as_str)
                                .map(ToOwned::to_owned),
                        );
                    }
                }
            }
        }
        seen
    };
    groups.retain(|group| {
        !url_test(group)
            || group["tag"]
                .as_str()
                .is_none_or(|tag| retained.contains(tag))
    });
    root.insert("outbound_groups".into(), Value::Array(groups));
}

#[cfg(any(target_os = "android", test))]
fn confirmed_vpn_start(tunnel: bool, http_attached: bool, http_supported: bool) -> bool {
    tunnel && http_attached == http_supported
}

#[test]
fn power_requires_vpn_and_respects_android_http_capability() {
    for supported in [false, true] {
        assert!(confirmed_vpn_start(true, supported, supported));
        assert!(!confirmed_vpn_start(true, !supported, supported));
        assert!(!confirmed_vpn_start(false, supported, supported));
        assert!(!confirmed_vpn_start(false, !supported, supported));
    }
}

fn prepare_android_start_request_inner(
    state: &AppState,
    include_tun_app_bypass: bool,
    system_proxy: bool,
) -> AppResult<(crate::models::proxy_config::ProxyConfig, VpnStartRequest)> {
    let active = crate::configuration::runtime_apply::admitted_runtime(state)?
        .1
        .ok_or_else(|| {
            AppError::invalid_argument("当前没有可用的活动配置；请先导入或激活配置后再连接")
        })?;
    let request = prepare_android_start_request_for_profile(
        state,
        &active,
        include_tun_app_bypass,
        system_proxy,
    )?;
    Ok((active, request))
}

pub(crate) fn prepare_android_start_request_for_profile(
    state: &AppState,
    profile: &crate::models::proxy_config::ProxyConfig,
    include_tun_app_bypass: bool,
    system_proxy: bool,
) -> AppResult<VpnStartRequest> {
    let content = profile
        .content
        .as_ref()
        .ok_or_else(|| AppError::invalid_argument("活动配置缺少内容，请重新导入或同步配置"))?;
    if !content.is_object() {
        return Err(AppError::invalid_argument("活动配置必须是 JSON 对象"));
    }

    let app_config = state.get_app_config()?;
    let mut bundle =
        compose::build_runtime_config(&app_config, profile, state.db().data_dir(), None)?;
    // VpnService keeps the default routes, so OS-level exclusions alone would
    // be lost. Route known IPs directly inside Zero for both VPN and HTTP flows.
    // Composition already subtracts active endpoints. Never trigger a DNS
    // lookup for a bypass match or replace subscription-owned exceptions.
    if let Some(cidrs) = bundle.tun_params["exclude_cidrs"]
        .as_array()
        .filter(|v| !v.is_empty())
    {
        let route = bundle
            .kernel_config
            .as_object_mut()
            .and_then(|root| {
                root.entry("route")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
            })
            .ok_or_else(|| AppError::invalid_argument("请检查当前配置的分流规则"))?;
        let bypass = route
            .entry("bypass")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| AppError::invalid_argument("请检查当前配置的直连规则"))?;
        bypass.push(json!({"type":"ip", "values":cidrs, "no_resolve":true}));
    }
    // A later proxy toggle can reuse a running TUN. Pin localhost before
    // validation on both paths: Zero may otherwise fall back to ::1. Leave
    // contested aliases unverified rather than breaking TUN-only startup.
    if let Some(inbounds) = bundle
        .kernel_config
        .get_mut("inbounds")
        .and_then(Value::as_array_mut)
    {
        let occupied: std::collections::HashSet<_> = inbounds
            .iter()
            .filter(|entry| {
                matches!(
                    entry.pointer("/listen/address").and_then(Value::as_str),
                    Some("127.0.0.1" | "0.0.0.0")
                )
            })
            .filter_map(|entry| entry.pointer("/listen/port")?.as_u64())
            .collect();
        for inbound in inbounds {
            if matches!(
                inbound.pointer("/protocol/type").and_then(Value::as_str),
                Some("http" | "mixed")
            ) && inbound.pointer("/listen/address").and_then(Value::as_str) == Some("localhost")
                && inbound
                    .pointer("/listen/port")
                    .and_then(Value::as_u64)
                    .is_some_and(|port| !occupied.contains(&port))
            {
                inbound["listen"]["address"] = json!("127.0.0.1");
            }
        }
    }
    compose::validate_kernel_candidate(&bundle)?;
    let resolved_tun = resolve_android_tun_plan(&bundle.tun_params, &app_config.system_proxy.tun);
    let tun_dns_hijack = bundle.tun_params["dns_hijack"].as_bool().unwrap_or(false);
    let mut candidate = bundle.kernel_config;
    let has_effective_dns = candidate
        .pointer("/runtime/dns")
        .is_some_and(Value::is_object);
    sanitize_android_candidate_config(&mut candidate)?;
    let http_proxy_port = if system_proxy {
        Some(
            managed_http::detect_managed_http_proxy_port(&candidate).ok_or_else(|| {
                AppError::invalid_argument("无法使用本机网络地址，请检查 VPN 与网络设置")
            })?,
        )
    } else {
        None
    };
    // Main Android instances serve live traffic/flow snapshots, not event-log history.
    // Apply these defaults only to the generated candidate; explicit profile values win.
    if let Some(runtime) = candidate.get_mut("runtime").and_then(Value::as_object_mut) {
        for (key, default) in [
            ("event_log_capacity", 64),
            ("event_log_stats_max_bytes", 262_144),
            ("device_load_sample_interval_seconds", 0),
        ] {
            runtime.entry(key).or_insert_with(|| json!(default));
        }
    }

    // The Android sanitizer adds a protected internal resolver even when DNS
    // mode was explicitly disabled. Do not advertise it as the VPN DNS then.
    let dns_hijack = Some(has_effective_dns && tun_dns_hijack);
    let tun_mtu = resolved_tun.mtu;
    let tun_ipv4 = resolved_tun.ipv4;
    let tun_ipv6 = resolved_tun.ipv6;
    let dns_servers = if has_effective_dns && dns_hijack == Some(false) {
        extract_android_tun_dns_servers(&candidate, tun_ipv6.is_some())
    } else {
        Vec::new()
    };
    let (bypass_mode, bypass_packages) = if include_tun_app_bypass {
        resolve_android_app_bypass(&app_config.system_proxy.tun)?
    } else {
        ("all".to_string(), Vec::new())
    };
    let config_json = serde_json::to_string(&candidate).map_err(|error| {
        AppError::internal(format!("failed to serialize Android config: {error}"))
    })?;

    let request = VpnStartRequest {
        profile_id: profile.id.clone(),
        config_json,
        tun_mtu,
        tun_ipv4,
        tun_ipv6,
        bypass_mode,
        bypass_packages,
        session_name: "ZNet Sink".to_string(),
        dns_hijack,
        dns_disabled: !has_effective_dns,
        reload_config: false,
        dns_servers,
        http_proxy_port,
    };
    if !request.valid() {
        return Err(AppError::invalid_argument(
            "组合后的 Android VPN 启动参数超出允许范围",
        ));
    }
    Ok(request)
}

/// Derive the authoritative Android `SystemProxyStatus` from the native VPN snapshot.
/// Reports `enabled = true` strictly when Android 10+ system proxy is supported,
/// attached on `ZNetVpnService`, AND the local embedded Zero Core proxy is running.
pub(crate) fn build_android_system_proxy_status(
    native: &VpnNativeSnapshot,
) -> crate::services::system_proxy::SystemProxyStatus {
    if let Some(port) = native.http_proxy_port.filter(|port| {
        native.system_proxy_supported
            && native.system_proxy_attached
            && native.proxy_running
            && *port > 0
            && native.managed_http_proxy_port == Some(*port)
    }) {
        crate::services::system_proxy::SystemProxyStatus {
            enabled: true,
            host: "127.0.0.1".to_string(),
            port,
            socks_enabled: false,
            socks_host: String::new(),
            socks_port: 0,
        }
    } else {
        crate::services::system_proxy::SystemProxyStatus {
            enabled: false,
            host: String::new(),
            port: 0,
            socks_enabled: false,
            socks_host: String::new(),
            socks_port: 0,
        }
    }
}

/// Prepare a validated `VpnStartRequest` for Android 10+ `setHttpProxy` system proxy enablement.
pub(crate) fn prepare_android_system_proxy_start_request(
    state: &AppState,
) -> AppResult<(crate::models::proxy_config::ProxyConfig, VpnStartRequest)> {
    prepare_android_start_request_inner(state, true, true)
}

fn android_local_proxy_endpoint(state: &AppState) -> AppResult<(String, u16)> {
    let (app, active) = state.snapshot_app_and_active()?;
    match active.as_ref().filter(|profile| profile.content.is_some()) {
        Some(profile) => compose::effective_local_proxy(&app, profile),
        None => Ok((
            app.system_proxy.local_proxy.host,
            app.system_proxy.local_proxy.port,
        )),
    }
}

/// Remove desktop `runtime.tun` (external TUN is handed off via `start_tun_with_fd`),
/// returning any explicit `runtime.tun.dns_hijack` boolean before stripping, and
/// guarantee explicit protected DNS servers exist since Zero Core rejects
/// unprotected OS DNS while `SocketProtector` is active.
pub(crate) fn sanitize_android_candidate_config(candidate: &mut Value) -> AppResult<Option<bool>> {
    let root = candidate
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("composed config must be a JSON object"))?;
    if root.get("mode").is_none()
        && crate::services::proxy_mode::detect_route_mode(&Value::Object(root.clone()))
            .is_some_and(|detected| detected.mode == crate::models::gui_core::GuiProxyMode::Direct)
    {
        root.insert("mode".to_string(), json!({ "type": "direct" }));
    }
    let runtime = root
        .entry("runtime")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("runtime config must be a JSON object"))?;
    let extracted_dns_hijack = runtime
        .remove("tun")
        .and_then(|tun| tun.get("dns_hijack").and_then(Value::as_bool));
    let (_, concurrency) = android_probe_limits(Some(runtime))?;
    runtime.insert("latency_test_mode".into(), json!("unified"));
    runtime.insert("diagnostic_max_operations".into(), json!(concurrency));

    let has_dns_servers = runtime
        .get("dns")
        .and_then(|dns| dns.get("servers"))
        .and_then(Value::as_object)
        .is_some_and(|servers| !servers.is_empty());
    if !has_dns_servers {
        let fallback_dns =
            serde_json::to_value(ClientDnsConfig::recommended_default()).map_err(|error| {
                AppError::internal(format!("default DNS serialization failed: {error}"))
            })?;
        runtime.insert("dns".to_string(), fallback_dns);
    } else if let Some(dns_obj) = runtime.get_mut("dns").and_then(Value::as_object_mut) {
        // Zero Core forbids `type: "system"` DNS resolver while Android SocketProtector is active.
        // Replace any `type: "system"` server entry in-place with an explicit protected upstream
        // so `default_server` and dispatch/policy references stay intact without runtime failures.
        let mut first_server_tag: Option<String> = None;
        let mut has_default_server_tag = false;
        let current_default = dns_obj
            .get("default_server")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if let Some(servers) = dns_obj.get_mut("servers").and_then(Value::as_object_mut) {
            for (tag, server) in servers.iter_mut() {
                if first_server_tag.is_none() {
                    first_server_tag = Some(tag.clone());
                }
                if current_default.as_deref() == Some(tag.as_str()) {
                    has_default_server_tag = true;
                }
                let is_system = server
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("system"));
                if is_system {
                    *server = json!({
                        "type": "udp",
                        "host": "1.1.1.1",
                        "port": 53,
                    });
                }
            }
        }
        if !has_default_server_tag {
            if let Some(fallback_tag) = first_server_tag {
                dns_obj.insert("default_server".to_string(), Value::String(fallback_tag));
            }
        }
    }
    Ok(extracted_dns_hijack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use znet_client_core::mobile::KernelState;

    fn test_state(
        app: crate::models::app_config::AppConfig,
        configs: Vec<crate::models::proxy_config::ProxyConfig>,
    ) -> AppState {
        let state = AppState::new(app);
        for mut config in configs {
            state
                .db()
                .upsert_proxy_config(&mut config, None, true)
                .unwrap();
        }
        state.sync_memory_from_db().unwrap();
        state
    }

    #[cfg(feature = "tool-node-probe")]
    #[tokio::test]
    async fn offline_probe_cancel_ack_precedes_snapshot_slot_or_worker_release() {
        use crate::client_core::{ProbeJobKind, ProbeJobState, StartProbeRequest};
        let profile = serde_json::from_value(json!({
            "id":"synthetic-probe", "name":"Synthetic probe", "revision":1,
            "createdAtUnixMs":1, "updatedAtUnixMs":1, "content":{}
        }))
        .unwrap();
        let state = test_state(Default::default(), vec![profile]);
        for stage in ["snapshot", "slot", "worker", "normal"] {
            let id = state
                .start_client_probe(StartProbeRequest {
                    kind: ProbeJobKind::Outbound,
                    target_tags: vec!["a".into()],
                    timeout_ms: Some(45_000),
                })
                .unwrap()
                .job
                .id;
            let cancelled = state.probe_runtime().cancellation(id).unwrap();
            let cancel = || {
                assert_eq!(
                    state.cancel_client_probe(id).unwrap().state,
                    ProbeJobState::Cancelled
                );
            };
            let (release, wait) = tokio::sync::oneshot::channel();
            let mut wait = Some(wait);
            let snapshot = (stage == "snapshot").then(|| wait.take().unwrap());
            let slot = (stage == "slot").then(|| wait.take().unwrap());
            let admission = offline_probe_slot(
                id,
                &cancelled,
                async {
                    if let Some(wait) = snapshot {
                        wait.await.unwrap();
                    }
                    false
                },
                async {
                    if let Some(wait) = slot {
                        wait.await.unwrap();
                    }
                },
            );
            tokio::pin!(admission);
            if matches!(stage, "snapshot" | "slot") {
                tokio::select! {
                    biased;
                    _ = &mut admission => panic!("did not wait for {stage}"),
                    _ = std::future::ready(()) => {}
                }
                cancel();
                release.send(()).unwrap();
            }
            let admitted = admission.await;
            assert_eq!(admitted.is_err(), matches!(stage, "snapshot" | "slot"));
            if stage == "worker" {
                cancel();
            }
            let mut starts = 0;
            let mut releases = 0;
            if let Ok(Some(())) = admitted {
                let started = submit_probe_start(id, &cancelled, || {
                    starts += 1;
                    Ok(ProbeSessionOwners {
                        instance: "test".into(),
                        jobs: [id].into(),
                    })
                });
                if let Ok(mut owners) = started {
                    cancel(); // Already submitted: still release exactly once.
                    releases += usize::from(owners.release_last("test", id));
                    releases += usize::from(owners.release_last("test", id));
                }
            }
            let expected = usize::from(stage == "normal");
            assert_eq!((starts, releases), (expected, expected), "{stage}");
        }
    }

    #[test]
    fn offline_probe_lease_cannot_stop_a_peer_or_a_newer_instance() {
        use crate::client_core::ProbeJobId;
        let mut owners = ProbeSessionOwners {
            instance: "active-instance".into(),
            jobs: [ProbeJobId(8), ProbeJobId(9)].into(),
        };
        assert!(!owners.release_last("old-instance", ProbeJobId(8)));
        assert_eq!(owners.jobs.len(), 2);
        assert!(!owners.release_last("active-instance", ProbeJobId(8)));
        assert!(!owners.release_last("active-instance", ProbeJobId(8)));
        assert!(owners.release_last("active-instance", ProbeJobId(9)));
        assert!(!owners.release_last("active-instance", ProbeJobId(9)));
    }

    #[test]
    fn android_probe_defaults_preserve_smaller_explicit_budgets() {
        let mut candidate = json!({"runtime":{"diagnostic_max_operations":3}});
        sanitize_android_candidate_config(&mut candidate).unwrap();
        let runtime = &candidate["runtime"];
        assert_eq!(runtime["latency_test_mode"], "unified");
        assert!(runtime.get("latency_test_timeout_ms").is_none());
        assert_eq!(runtime["diagnostic_max_operations"], 3);
        assert_eq!(android_probe_limits(None).unwrap(), (5000, 8));
        for runtime in [
            json!({"latency_test_timeout_ms":3200}),
            json!({"diagnostic_max_operations":0}),
            json!({"diagnostic_max_operations":9}),
            json!({"diagnostic_max_operations":24}),
            json!({"diagnostic_max_operations":"1"}),
        ] {
            assert!(sanitize_android_candidate_config(&mut json!({"runtime":runtime})).is_err());
        }
    }

    #[test]
    fn vpn_lan_routing_and_sharing_are_independent_and_keep_profile_exceptions() {
        let original = json!({"type":"domain","values":["intranet.example"]});
        for direct in [false, true] {
            for sharing in [false, true] {
                let mut app = crate::models::app_config::AppConfig::default();
                if !direct {
                    app.system_proxy.bypass_rules.clear();
                }
                let host = if sharing { "0.0.0.0" } else { "127.0.0.1" };
                app.system_proxy.local_proxy.host = host.into();
                app.system_proxy.local_proxy.port = 17890;
                let profile = serde_json::from_value(json!({
                    "id":"lan-profile", "name":"LAN test", "revision":1,
                    "createdAtUnixMs":1, "updatedAtUnixMs":1,
                    "content":{"route":{"bypass":[original],"final":{"type":"direct"}}}
                }))
                .unwrap();
                let state = test_state(app, vec![profile]);
                let (profile, request) =
                    prepare_android_start_request_inner(&state, true, true).unwrap();
                assert_eq!(request.http_proxy_port, Some(17890));
                let config: Value = serde_json::from_str(&request.config_json).unwrap();
                assert_eq!(config["inbounds"][0]["listen"]["address"], host);
                let bypass = config["route"]["bypass"].as_array().unwrap();
                assert_eq!(bypass[0], original);
                assert_eq!(bypass.len(), if direct { 2 } else { 1 });
                if direct {
                    assert_eq!(bypass[1]["no_resolve"], true);
                    assert!(bypass[1]["values"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("192.168.0.0/16")));
                }
                assert_eq!(
                    profile.content.unwrap()["route"]["bypass"],
                    json!([original])
                );
            }
        }
    }

    #[test]
    fn generated_android_diagnostic_requests() {
        // The JNI owner is an isolated workspace. The cross-workspace test
        // passes these exact synthetic request bodies, not re-created configs.
        let mut cases = Vec::new();
        let make_state = |runtime: Option<Value>| {
            let mut content = json!({
                "outbounds": [{"tag":"node-a","protocol":{"type":"direct"}}],
                "route":{"final":{"type":"route","outbound":"node-a"}}
            });
            if let Some(runtime) = runtime {
                content["runtime"] = runtime;
            }
            let profile = serde_json::from_value(json!({
                "id":"synthetic-probe", "name":"Synthetic probe", "revision":1,
                "createdAtUnixMs":1, "updatedAtUnixMs":1, "content":content
            }))
            .unwrap();
            test_state(Default::default(), vec![profile])
        };
        let defaults = [
            (None, 8),
            (Some(json!({"diagnostic_max_operations":null})), 8),
        ];
        let explicit = (1..=8).map(|n| (Some(json!({"diagnostic_max_operations":n})), n));
        for (runtime, expected) in defaults.into_iter().chain(explicit) {
            let state = make_state(runtime.clone());
            let before = state.get_active_proxy_config().unwrap().unwrap().content;
            let stored = before.as_ref().unwrap().get("runtime");
            assert_eq!(stored, runtime.as_ref());
            assert_eq!(
                android_probe_limits(stored.and_then(Value::as_object)).unwrap(),
                (5000, expected)
            );
            let main = prepare_android_start_request(&state).unwrap().1;
            let probe = prepare_android_probe_start_request(&state, &["node-a".into()]).unwrap();
            let fetch = prepare_android_fetch_start_request(&state, 0).unwrap();
            for body in [&main.config_json, &probe.config_json, &fetch.config_json] {
                let config: Value = serde_json::from_str(body).unwrap();
                assert!(config["runtime"].get("latency_test_timeout_ms").is_none());
                assert_eq!(config["runtime"]["diagnostic_max_operations"], expected);
            }
            assert_eq!(
                state.get_active_proxy_config().unwrap().unwrap().content,
                before
            );
            cases.push((
                main.config_json,
                main.dns_hijack,
                probe.config_json,
                fetch.config_json,
            ));
        }
        for runtime in [
            json!({"diagnostic_max_operations":0}),
            json!({"diagnostic_max_operations":-1}),
            json!({"diagnostic_max_operations":9}),
            json!({"diagnostic_max_operations":24}),
            json!({"diagnostic_max_operations":1.5}),
            json!({"diagnostic_max_operations":"1"}),
            json!({"diagnostic_max_operations":true}),
            json!({"latency_test_timeout_ms":5000}),
        ] {
            assert!(android_probe_limits(runtime.as_object()).is_err());
            let state = make_state(Some(runtime));
            let before = state.get_active_proxy_config().unwrap().unwrap().content;
            assert!(prepare_android_start_request(&state).is_err());
            assert!(prepare_android_probe_start_request(&state, &["node-a".into()]).is_err());
            assert!(prepare_android_fetch_start_request(&state, 0).is_err());
            assert_eq!(
                state.get_active_proxy_config().unwrap().unwrap().content,
                before
            );
        }
        if let Some(path) = std::env::var_os("ZNET_TEST_ANDROID_REQUESTS") {
            let file = std::fs::File::create_new(path).unwrap();
            serde_json::to_writer(file, &cases).unwrap();
        }
    }

    #[test]
    fn offline_probe_prunes_only_unreferenced_urltest_groups() {
        let mut candidate = json!({
            "outbounds": [{"tag":"node","dialer_proxy":"dialer"}],
            "runtime":{"dns":{"servers":{"r":{"type":"udp","detour":"dns"}}}},
            "outbound_groups":[
                {"tag":"unused","type":"url_test","outbounds":["also-unused"]},
                {"tag":"also-unused","type":"url_test","outbounds":["node"]},
                {"tag":"selector","type":"select","outbounds":["selector-child"]},
                {"tag":"fallback","type":"fallback","outbounds":["fallback-child"]},
                {"tag":"selector-child","type":"url_test","outbounds":["node"]},
                {"tag":"fallback-child","type":"url_test","outbounds":["node"]},
                {"tag":"chosen","type":"url_test","outbounds":["nested"]},
                {"tag":"nested","type":"url_test","outbounds":["node"]},
                {"tag":"dialer","type":"url_test","outbounds":["node"]},
                {"tag":"dns","type":"url_test","outbounds":["node"]}
            ]
        });
        prune_android_probe_groups(&mut candidate, &["chosen".into()]);
        assert_eq!(
            candidate["outbound_groups"]
                .as_array()
                .unwrap()
                .iter()
                .map(|group| group["tag"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "selector",
                "fallback",
                "selector-child",
                "fallback-child",
                "chosen",
                "nested",
                "dialer",
                "dns"
            ]
        );
    }

    #[test]
    fn reconcile_native_snapshot_maps_taken_over_and_revoked_and_idle_accurately() {
        let mut snap = VpnNativeSnapshot {
            bundled_kernel_available: true,
            core_version: Some("0.0.3-dev.202612070823".into()),
            authorized: true,
            tunnel_established: true,
            system_proxy_supported: true,
            system_proxy_attached: false,
            http_proxy_port: None,
            physical_network_available: true,
            proxy_running: true,
            external_tun_attached: true,
            protected_egress: true,
            dns_hijack: true,
            dns_confirmed: true,
            network_generation: 3,
            phase: "spawned".into(),
            managed_http_proxy_port: Some(7890),
            core_instance_id: Some("inst-1".into()),
            profile_id: Some("prof-1".into()),
            config_revision: Some("12".into()),
            platform_core_instance_id: Some("inst-1".into()),
            platform_profile_id: Some("prof-1".into()),
            platform_config_revision: Some("12".into()),
            last_error: None,
        };
        let live = reconcile_native_snapshot(&snap);
        assert!(live.bundled_kernel_available);
        assert!(live.vpn_supported);
        assert_eq!(live.adaptation_state, "adapted");
        assert!(live.unsupported_capabilities.is_empty());
        assert_eq!(live.kernel_state, KernelState::Ready);
        assert_eq!(live.vpn_state, VpnState::TakenOver);
        assert_eq!(live.observation_state, "live");
        assert_eq!(live.core_instance_id.as_deref(), Some("inst-1"));
        assert_eq!(live.profile_id.as_deref(), Some("prof-1"));
        assert_eq!(live.config_revision.as_deref(), Some("12"));
        let mut receipt: tauri_plugin_znet_native_io::VpnStartReceipt = serde_json::from_value(json!({
            "ok": true, "profileId": "prof-1", "coreInstanceId": "inst-1", "configRevision": "12",
            "externalTunAttached": true, "protectedEgress": true, "dnsHijack": true, "dnsConfirmed": true
        })).unwrap();
        let confirm = |receipt: &tauri_plugin_znet_native_io::VpnStartReceipt| {
            confirmed_profile_apply("prof-1", receipt, &snap, true, false, None, true)
        };
        assert_eq!(confirm(&receipt).as_deref(), Some("inst-1"));
        receipt.protected_egress = false;
        assert!(confirm(&receipt).is_none());
        receipt.protected_egress = true;
        receipt.system_proxy_attached = true;
        receipt.http_proxy_port = Some(7890);
        receipt.managed_http_proxy_port = Some(7890);
        snap.system_proxy_attached = true;
        snap.http_proxy_port = Some(7890);
        let dual = |live: &VpnNativeSnapshot| {
            confirmed_profile_apply("prof-1", &receipt, live, true, true, Some(7890), true)
        };
        assert!(dual(&snap).is_some());
        snap.managed_http_proxy_port = None;
        assert!(dual(&snap).is_none());
        snap.system_proxy_attached = false;
        snap.http_proxy_port = None;
        snap.managed_http_proxy_port = Some(7890);

        // Immediate revocation transitions to NotAuthorized even if runtime is still tearing down.
        snap.authorized = false;
        let revoked = reconcile_native_snapshot(&snap);
        assert_eq!(revoked.vpn_state, VpnState::NotAuthorized);

        // Idle (disconnected but bundled native library loaded): adapted & Off.
        let idle = reconcile_native_snapshot(&VpnNativeSnapshot {
            bundled_kernel_available: true,
            core_version: Some("0.0.3-dev.202612070823".into()),
            authorized: true,
            tunnel_established: false,
            system_proxy_supported: true,
            system_proxy_attached: false,
            http_proxy_port: None,
            physical_network_available: true,
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 0,
            phase: "stopped".into(),
            managed_http_proxy_port: None,
            core_instance_id: None,
            profile_id: None,
            config_revision: None,
            platform_core_instance_id: None,
            platform_profile_id: None,
            platform_config_revision: None,
            last_error: None,
        });
        assert!(idle.bundled_kernel_available);
        assert!(idle.vpn_supported);
        assert_eq!(idle.adaptation_state, "adapted");
        assert_eq!(idle.vpn_state, VpnState::Off);
        assert_eq!(idle.observation_state, "idle");
    }

    #[test]
    fn sanitize_android_candidate_strips_desktop_tun_extracts_dns_hijack_and_ensures_protected_dns()
    {
        let mut config = json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "direct" } },
            "runtime": {
                "tun": { "name": "desktop0", "addr": "10.66.0.1/24", "auto_route": true, "dns_hijack": false }
            }
        });
        let extracted = sanitize_android_candidate_config(&mut config).unwrap();
        assert_eq!(extracted, Some(false));
        assert!(config["runtime"].get("tun").is_none());
        let servers = config["runtime"]["dns"]["servers"].as_object().unwrap();
        assert!(!servers.is_empty());
    }

    #[test]
    fn android_request_keeps_explicit_tun_dns_capture_separate_from_dns_mode() {
        use crate::models::{app_config::AppConfig, proxy_config::ProxyConfig};
        let profile = ProxyConfig {
            id: "p1".into(),
            name: "DNS capture test".into(),

            content: Some(json!({"route": {"final": {"type": "direct"}}})),

            selections: Default::default(),

            position: 0,

            revision: 1,

            subscription: None,

            rule_sets: Vec::new(),

            endpoint_preferences: Default::default(),

            managed_source: None,
            preserve_rules: None,
            dns_preference: Default::default(),
            updated_at_unix_ms: 0,
            created_at_unix_ms: 0,
            capabilities: Default::default(),
        };
        let request = |dns_enabled: bool, capture: bool| {
            let mut cfg = AppConfig::default();
            cfg.dns_disabled = !dns_enabled;
            cfg.system_proxy.tun.dns_hijack = capture;
            let state = test_state(cfg, vec![profile.clone()]);
            prepare_android_start_request(&state).unwrap().1
        };
        let off = request(true, false);
        assert_eq!(off.dns_hijack, Some(false));
        assert!(!off.dns_servers.is_empty());
        let on = request(true, true);
        assert_eq!(on.dns_hijack, Some(true));
        assert!(on.dns_servers.is_empty());
        let disabled = request(false, true);
        assert_eq!(disabled.dns_hijack, Some(false));
        assert_eq!(
            off.config_json, on.config_json,
            "capture must not change the DNS profile"
        );
    }

    #[test]
    fn offline_android_probe_request_keeps_explicit_dns_and_uses_a_direct_default_detour() {
        use crate::models::proxy_config::ProxyConfig;
        let source = json!({
            "outbounds": [{"tag": "target", "protocol": {"type": "direct"}}],
            "route": {"final": {"type": "route", "outbound": "target"}},
            "runtime": {"dns": {
                "servers": {"selected": {"type": "udp", "host": "192.0.2.53", "port": 5353}},
                "default_server": "selected"
            }}
        });
        let mut profile = ProxyConfig {
            id: "probe".to_string(),
            name: "Probe".to_string(),

            content: Some(source.clone()),

            selections: Default::default(),

            position: 0,

            revision: 1,

            subscription: None,

            rule_sets: Vec::new(),

            endpoint_preferences: Default::default(),

            managed_source: None,
            preserve_rules: None,
            dns_preference: crate::models::proxy_config::ProxyDnsPreference::UseProfile,
            updated_at_unix_ms: 0,
            created_at_unix_ms: 0,
            capabilities: Default::default(),
        };
        let prepare = |profile| -> Value {
            let state = test_state(Default::default(), vec![profile]);
            serde_json::from_str(
                &prepare_android_probe_start_request(&state, &[])
                    .unwrap()
                    .config_json,
            )
            .unwrap()
        };
        let explicit = prepare(profile.clone());
        assert_eq!(explicit["runtime"]["dns"], source["runtime"]["dns"]);

        profile.content.as_mut().unwrap()["runtime"]
            .as_object_mut()
            .unwrap()
            .remove("dns");
        let fallback = prepare(profile);
        assert_eq!(fallback["route"]["final"]["type"], "direct");
        let dns = &fallback["runtime"]["dns"];
        assert!(dns["servers"][dns["default_server"].as_str().unwrap()]["detour"].is_null());
        assert!(dns["policy"]["node_server"].is_string());
    }

    #[test]
    fn offline_probe_and_reconnect_keep_saved_selector_without_enabling_dns_capture() {
        let mut profile: crate::models::proxy_config::ProxyConfig = serde_json::from_value(json!({
            "id": "synthetic-selection", "name": "Synthetic selection", "revision": 1,
            "createdAtUnixMs": 1, "updatedAtUnixMs": 1,
            "selections": {"selector": "node-b"},
            "content": {
                "outbounds": [
                    {"tag": "node-a", "protocol": {"type": "direct"}},
                    {"tag": "node-b", "protocol": {"type": "direct"}}
                ],
                "outbound_groups": [{"tag": "selector", "type": "selector", "outbounds": ["node-a", "node-b"]}],
                "route": {"final": {"type": "route", "outbound": "selector"}}
            }
        })).unwrap();
        let mut app = crate::models::app_config::AppConfig::default();
        app.dns_disabled = true;
        app.dns_customized = true;
        app.system_proxy.tun.dns_hijack = true;
        let state = test_state(app, vec![profile.clone()]);
        let probe = prepare_android_probe_start_request(&state, &["node-b".into()]).unwrap();
        let probe_config: Value = serde_json::from_str(&probe.config_json).unwrap();
        assert_eq!(probe_config["outbound_groups"][0]["selected"], "node-b");
        let request = prepare_android_start_request(&state).unwrap().1;
        assert_eq!(request.dns_hijack, Some(false));
        assert!(request.dns_servers.is_empty());
        let online: Value = serde_json::from_str(&request.config_json).unwrap();
        assert_eq!(online["outbound_groups"][0]["selected"], "node-b");
        // Recreate the host from the same persisted owner; no live core is involved.
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let restarted = prepare_android_start_request(&reopened).unwrap().1;
        let config: Value = serde_json::from_str(&restarted.config_json).unwrap();
        assert_eq!(config["outbound_groups"][0]["selected"], "node-b");
        assert_eq!(restarted.dns_hijack, Some(false));
        assert!(restarted.dns_servers.is_empty());
        profile
            .selections
            .insert("selector".into(), "node-a".into());
        let switched =
            prepare_android_start_request_for_profile(&state, &profile, false, false).unwrap();
        let config: Value = serde_json::from_str(&switched.config_json).unwrap();
        assert_eq!(config["outbound_groups"][0]["selected"], "node-a");
    }

    #[test]
    fn validate_stop_receipt_requires_both_ok_and_stopped() {
        let confirmed = VpnStopReceipt {
            ok: true,
            stopped: true,
            was_running: true,
            core_instance_id: Some("inst-1".into()),
            config_revision: Some("3".into()),
            error: None,
        };
        assert!(validate_stop_receipt(&confirmed).is_ok());

        for bad in [
            VpnStopReceipt {
                ok: false,
                stopped: true,
                was_running: true,
                core_instance_id: Some("inst-1".into()),
                config_revision: Some("3".into()),
                error: Some("stop_tun failed".into()),
            },
            VpnStopReceipt {
                ok: true,
                stopped: false,
                was_running: true,
                core_instance_id: None,
                config_revision: None,
                error: None,
            },
            VpnStopReceipt {
                ok: false,
                stopped: false,
                was_running: true,
                core_instance_id: Some("inst-1".into()),
                config_revision: Some("3".into()),
                error: Some("stop_timeout_in_progress".into()),
            },
        ] {
            let err = validate_stop_receipt(&bad).unwrap_err();
            assert_eq!(err.code, "result_unknown");
        }
    }

    #[test]
    fn reconcile_disconnect_stop_results_never_erases_first_failure_with_second_empty_slot() {
        let empty_slot_ok = VpnStopReceipt {
            ok: true,
            stopped: true,
            was_running: false,
            core_instance_id: None,
            config_revision: None,
            error: None,
        };
        let first_teardown_failed = VpnStopReceipt {
            ok: false,
            stopped: true,
            was_running: true,
            core_instance_id: Some("inst-1".into()),
            config_revision: Some("9".into()),
            error: Some("stop_tun failed".into()),
        };
        let err = reconcile_disconnect_stop_results(
            Some(Ok(first_teardown_failed)),
            Ok(empty_slot_ok.clone()),
        )
        .unwrap_err();
        assert_eq!(err.code, "result_unknown");
        assert!(err.message.contains("stop_tun failed"));

        let first_timed_out = VpnStopReceipt {
            ok: false,
            stopped: false,
            was_running: true,
            core_instance_id: Some("inst-1".into()),
            config_revision: Some("9".into()),
            error: Some("stop_timeout_in_progress".into()),
        };
        let err_timeout =
            reconcile_disconnect_stop_results(Some(Ok(first_timed_out)), Ok(empty_slot_ok.clone()))
                .unwrap_err();
        assert_eq!(err_timeout.code, "result_unknown");
        assert!(err_timeout.message.contains("stop_timeout_in_progress"));

        let err_bridge = reconcile_disconnect_stop_results(
            Some(Err(AppError::internal("bridge disconnected"))),
            Ok(empty_slot_ok.clone()),
        )
        .unwrap_err();
        assert_eq!(err_bridge.code, "internal");
        assert!(err_bridge.message.contains("bridge disconnected"));

        // Both confirmed -> Ok
        assert!(reconcile_disconnect_stop_results(
            Some(Ok(empty_slot_ok.clone())),
            Ok(empty_slot_ok),
        )
        .is_ok());
    }

    #[test]
    fn sanitize_android_candidate_replaces_system_dns_and_extracts_only_plaintext_port53_public_ips(
    ) {
        let mut config = json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "direct" } },
            "runtime": {
                "dns": {
                    "servers": {
                        "sys": { "type": "system" },
                        "doh_ip": {
                            "type": "doh",
                            "host": "1.0.0.1",
                            "port": 443,
                            "path": "/dns-query",
                            "bootstrap": ["8.8.8.8", "2001:4860:4860::8888"]
                        },
                        "dot_ip": {
                            "type": "dot",
                            "host": "9.9.9.9",
                            "port": 853
                        },
                        "udp_custom_port": {
                            "type": "udp",
                            "host": "223.5.5.5",
                            "port": 5353
                        },
                        "udp_virtual_peer": {
                            "type": "udp",
                            "host": "172.19.0.2",
                            "port": 53
                        },
                        "tcp_v4": {
                            "type": "tcp",
                            "host": "8.8.4.4",
                            "port": 53
                        },
                        "udp_v6": {
                            "type": "udp",
                            "host": "2001:4860:4860::8844"
                        }
                    },
                    "default_server": "sys"
                }
            }
        });
        sanitize_android_candidate_config(&mut config).unwrap();
        assert_eq!(config["runtime"]["dns"]["servers"]["sys"]["type"], "udp");
        assert_eq!(
            config["runtime"]["dns"]["servers"]["sys"]["host"],
            "1.1.1.1"
        );
        assert_eq!(config["runtime"]["dns"]["default_server"], "sys");

        let extracted_dual = extract_android_tun_dns_servers(&config, true);
        assert!(extracted_dual.contains(&"1.1.1.1".to_string()));
        assert!(extracted_dual.contains(&"8.8.4.4".to_string()));
        assert!(extracted_dual.contains(&"2001:4860:4860::8844".to_string()));
        // Must NEVER extract DoH host, DoH bootstrap, DoT host, non-53 UDP, or virtual peer IPs.
        assert!(!extracted_dual.contains(&"1.0.0.1".to_string()));
        assert!(!extracted_dual.contains(&"8.8.8.8".to_string()));
        assert!(!extracted_dual.contains(&"2001:4860:4860::8888".to_string()));
        assert!(!extracted_dual.contains(&"9.9.9.9".to_string()));
        assert!(!extracted_dual.contains(&"223.5.5.5".to_string()));
        assert!(!extracted_dual.contains(&"172.19.0.2".to_string()));

        // DoH-only config (even with numeric host & bootstrap) falls back to safe public port-53 DNS.
        let doh_only = json!({
            "runtime": {
                "dns": {
                    "servers": {
                        "doh": {
                            "type": "doh",
                            "host": "1.0.0.1",
                            "port": 443,
                            "bootstrap": ["8.8.8.8", "2001:4860:4860::8888"]
                        }
                    },
                    "default_server": "doh"
                }
            }
        });
        assert_eq!(
            extract_android_tun_dns_servers(&doh_only, false),
            vec!["1.1.1.1".to_string()]
        );
        assert_eq!(
            extract_android_tun_dns_servers(&doh_only, true),
            vec!["1.1.1.1".to_string(), "2606:4700:4700::1111".to_string()]
        );
    }

    #[test]
    fn prepare_start_request_and_fallback_tun_status_apply_owned_tun_params() {
        let mut app = crate::models::app_config::AppConfig::default();
        app.system_proxy.tun.mtu = 1400;
        app.system_proxy.tun.dual_stack = false;

        let profile = crate::models::proxy_config::ProxyConfig {
            id: "prof-tun-edits".to_string(),
            name: "TUN Edits Test".to_string(),

            content: Some(json!({
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 7890 },
                    "protocol": { "type": "mixed" }
                }],
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } }
            })),

            selections: std::collections::BTreeMap::new(),

            position: 0,

            revision: 1,

            subscription: None,

            rule_sets: Vec::new(),

            endpoint_preferences: Default::default(),

            managed_source: None,
            preserve_rules: None,
            dns_preference: Default::default(),
            updated_at_unix_ms: 0,
            created_at_unix_ms: 0,
            capabilities: crate::models::proxy_config::ProxyConfigCapabilities::default(),
        };
        let state = test_state(app, vec![profile]);

        let (profile_id, req) = prepare_android_start_request(&state).unwrap();
        assert_eq!(profile_id, "prof-tun-edits");
        assert_eq!(req.tun_mtu, 1400);
        assert_eq!(req.tun_ipv6, None);

        let idle_native = VpnNativeSnapshot {
            bundled_kernel_available: true,
            core_version: Some("0.0.3".into()),
            authorized: true,
            tunnel_established: false,
            system_proxy_supported: true,
            system_proxy_attached: false,
            http_proxy_port: None,
            physical_network_available: true,
            proxy_running: false,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 0,
            phase: "stopped".into(),
            managed_http_proxy_port: None,
            core_instance_id: None,
            profile_id: None,
            config_revision: None,
            platform_core_instance_id: None,
            platform_profile_id: None,
            platform_config_revision: None,
            last_error: None,
        };
        let status = build_fallback_tun_status(&state, &idle_native).unwrap();
        assert_eq!(status.mtu, Some(1400));
        assert!(!status.dual_stack);
        assert_eq!(status.addresses.len(), 1);
    }

    #[test]
    fn extract_android_tun_dns_servers_rejects_all_reserved_non_global_ips_including_240_and_falls_back(
    ) {
        for bad_v4 in [
            "0.0.0.1",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "172.16.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
        ] {
            let ip: std::net::Ipv4Addr = bad_v4.parse().unwrap();
            assert!(
                !is_globally_routable_unicast_v4(ip),
                "expected IPv4 {bad_v4} to be rejected"
            );
        }
        for bad_v6 in [
            "::",
            "::1",
            "fc00::1",
            "fd00::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "2001:2::1",
            "2001:10::1",
            "2001:20::1",
        ] {
            let ip: std::net::Ipv6Addr = bad_v6.parse().unwrap();
            assert!(
                !is_globally_routable_unicast_v6(ip),
                "expected IPv6 {bad_v6} to be rejected"
            );
        }

        // Only 240.0.0.1 as IPv4 candidate -> rejected, falls back to 1.1.1.1
        let only_240 = json!({
            "runtime": {
                "dns": {
                    "servers": {
                        "class_e": { "type": "udp", "host": "240.0.0.1", "port": 53 }
                    },
                    "default_server": "class_e"
                }
            }
        });
        assert_eq!(
            extract_android_tun_dns_servers(&only_240, false),
            vec!["1.1.1.1".to_string()]
        );

        // Mixed non-global IPv4 (240.0.0.1, 192.0.0.1, 100.64.0.1) + non-public IPv6 (fc00::1, 2001:db8::1)
        // -> all stripped, dual-stack falls back to 1.1.1.1 + 2606:4700:4700::1111
        let all_reserved = json!({
            "runtime": {
                "dns": {
                    "servers": {
                        "class_e": { "type": "udp", "host": "240.0.0.1", "port": 53 },
                        "ietf_proto": { "type": "udp", "host": "192.0.0.1", "port": 53 },
                        "cgnat": { "type": "tcp", "host": "100.64.0.1", "port": 53 },
                        "ula_v6": { "type": "udp", "host": "fc00::1", "port": 53 },
                        "doc_v6": { "type": "udp", "host": "2001:db8::1", "port": 53 }
                    },
                    "default_server": "class_e"
                }
            }
        });
        assert_eq!(
            extract_android_tun_dns_servers(&all_reserved, true),
            vec!["1.1.1.1".to_string(), "2606:4700:4700::1111".to_string()]
        );
    }

    #[test]
    fn sanitize_android_candidate_materializes_legacy_empty_rule_direct_mode_only() {
        let mut legacy_direct = json!({
            "route": { "final": { "type": "direct" } }
        });
        sanitize_android_candidate_config(&mut legacy_direct).unwrap();
        assert_eq!(legacy_direct["mode"], json!({ "type": "direct" }));

        let mut ruled_with_direct_final = json!({
            "route": {
                "rules": [{
                    "condition": { "type": "domain", "values": ["example.com"] },
                    "action": { "type": "route", "outbound": "direct" }
                }],
                "final": { "type": "direct" }
            }
        });
        sanitize_android_candidate_config(&mut ruled_with_direct_final).unwrap();
        assert!(ruled_with_direct_final.get("mode").is_none());
    }

    #[test]
    fn android_connection_state_tracks_proxy_runtime_independently_of_tun() {
        // Proxy running without VPN/TUN (and even before VPN authorization is granted):
        // Power MUST be connected while TUN stays off and vpn_state stays not-authorized/off.
        let proxy_only = VpnNativeSnapshot {
            bundled_kernel_available: true,
            core_version: Some("0.0.3".into()),
            authorized: false,
            tunnel_established: false,
            system_proxy_supported: true,
            system_proxy_attached: false,
            http_proxy_port: None,
            physical_network_available: true,
            proxy_running: true,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 1,
            phase: "spawned".into(),
            managed_http_proxy_port: Some(7890),
            core_instance_id: Some("inst-proxy-only".into()),
            profile_id: Some("prof-1".into()),
            config_revision: Some("1".into()),
            platform_core_instance_id: None,
            platform_profile_id: None,
            platform_config_revision: None,
            last_error: None,
        };
        let platform = reconcile_native_snapshot(&proxy_only);
        assert_eq!(platform.kernel_state, KernelState::Ready);
        assert_eq!(platform.vpn_state, VpnState::NotAuthorized);
        assert_eq!(
            derive_android_connection_state(&proxy_only, &platform),
            (true, "connected")
        );

        let state = test_state(crate::models::app_config::AppConfig::default(), vec![]);
        let tun = build_fallback_tun_status(&state, &proxy_only).unwrap();
        assert!(!tun.enabled);
        assert_eq!(tun.state, "stopped");

        // Detached TUN after previously authorized VPN leaves proxy connected & TUN off.
        let mut tun_detached = proxy_only.clone();
        tun_detached.authorized = true;
        let platform_detached = reconcile_native_snapshot(&tun_detached);
        assert_eq!(platform_detached.kernel_state, KernelState::Ready);
        assert_eq!(platform_detached.vpn_state, VpnState::Off);
        assert_eq!(
            derive_android_connection_state(&tun_detached, &platform_detached),
            (true, "connected")
        );

        // Stopped proxy yields disconnected.
        let mut stopped = tun_detached;
        stopped.proxy_running = false;
        stopped.phase = "stopped".into();
        stopped.core_instance_id = None;
        let platform_stopped = reconcile_native_snapshot(&stopped);
        assert_eq!(platform_stopped.kernel_state, KernelState::Unavailable);
        assert_eq!(
            derive_android_connection_state(&stopped, &platform_stopped),
            (false, "disconnected")
        );
    }

    #[test]
    fn prepare_android_start_request_reads_persisted_app_bypass_and_enforces_whitelist() {
        use crate::models::proxy_config::ProxyConfig;

        let make_state = |mode: &str, packages: Vec<&str>| {
            let mut cfg = crate::models::app_config::AppConfig::default();
            cfg.system_proxy.tun.app_bypass_mode = mode.to_string();
            cfg.system_proxy.tun.app_bypass_packages =
                packages.into_iter().map(str::to_string).collect();
            let profile = ProxyConfig {
                id: "prof-bypass".to_string(),
                name: "Test".to_string(),

                content: Some(json!({
                    "route": { "final": { "type": "direct" } }
                })),

                selections: Default::default(),

                position: 0,

                revision: 1,

                subscription: None,

                rule_sets: Vec::new(),

                endpoint_preferences: Default::default(),

                managed_source: None,
                preserve_rules: None,
                dns_preference: Default::default(),
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: Default::default(),
            };
            test_state(cfg, vec![profile])
        };

        // 1. "all" mode clears packages even if stale packages exist in config.
        let state_all = make_state("all", vec!["com.android.chrome"]);
        let (_, req_all) = prepare_android_start_request(&state_all).unwrap();
        assert_eq!(req_all.bypass_mode, "all");
        assert!(req_all.bypass_packages.is_empty());

        // 2. "blacklist" mode forwards deduplicated valid packages.
        let state_bl = make_state(
            "blacklist",
            vec![
                "com.android.chrome",
                "com.android.chrome",
                "invalid pkg",
                "org.mozilla.firefox",
            ],
        );
        let (_, req_bl) = prepare_android_start_request(&state_bl).unwrap();
        assert_eq!(req_bl.bypass_mode, "blacklist");
        assert_eq!(
            req_bl.bypass_packages,
            vec!["com.android.chrome", "org.mozilla.firefox"]
        );

        // 3. "whitelist" mode with valid packages succeeds.
        let state_wl = make_state("whitelist", vec!["com.android.chrome"]);
        let (_, req_wl) = prepare_android_start_request(&state_wl).unwrap();
        assert_eq!(req_wl.bypass_mode, "whitelist");
        assert_eq!(req_wl.bypass_packages, vec!["com.android.chrome"]);

        // 4. "whitelist" mode with empty packages MUST fail for TUN start,
        //    while proxy-only start still succeeds with mode "all".
        let state_empty_wl = make_state("whitelist", vec![]);
        let err = prepare_android_start_request(&state_empty_wl).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        let (_, proxy_req) = prepare_android_proxy_start_request(&state_empty_wl).unwrap();
        assert_eq!(proxy_req.bypass_mode, "all");
        assert!(proxy_req.bypass_packages.is_empty());
    }

    #[test]
    fn online_vpn_and_proxy_default_only_missing_observability_settings() {
        use crate::models::proxy_config::ProxyConfig;

        for (runtime, expected) in [
            (None, (64, 262_144, 0)),
            (
                Some(json!({"event_log_stats_max_bytes": 131_072})),
                (64, 131_072, 0),
            ),
            (
                Some(json!({
                    "event_log_capacity": 128,
                    "event_log_stats_max_bytes": 524_288,
                    "device_load_sample_interval_seconds": 30
                })),
                (128, 524_288, 30),
            ),
        ] {
            let mut content = json!({"route": {"final": {"type": "direct"}}});
            if let Some(runtime) = runtime {
                content["runtime"] = runtime;
            }
            let profile = ProxyConfig {
                id: "prof-observability".into(),
                name: "Observability".into(),

                content: Some(content.clone()),

                selections: Default::default(),

                position: 0,

                revision: 1,

                subscription: None,

                rule_sets: Vec::new(),

                endpoint_preferences: Default::default(),

                managed_source: None,
                preserve_rules: None,
                dns_preference: Default::default(),
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: Default::default(),
            };
            let state = test_state(Default::default(), vec![profile]);

            for request in [
                prepare_android_start_request(&state).unwrap().1,
                prepare_android_proxy_start_request(&state).unwrap().1,
            ] {
                let config: Value = serde_json::from_str(&request.config_json).unwrap();
                let runtime = &config["runtime"];
                assert_eq!(runtime["event_log_capacity"], expected.0);
                assert_eq!(runtime["event_log_stats_max_bytes"], expected.1);
                assert_eq!(runtime["device_load_sample_interval_seconds"], expected.2);
            }

            assert_eq!(state.get_proxy_configs().unwrap()[0].content, Some(content));
        }
    }

    #[test]
    fn android_system_proxy_capability_and_status_reflect_api_level_and_attachment() {
        let base = VpnNativeSnapshot {
            bundled_kernel_available: true,
            core_version: Some("0.0.3".into()),
            authorized: true,
            tunnel_established: false,
            system_proxy_supported: true,
            system_proxy_attached: true,
            http_proxy_port: Some(7890),
            physical_network_available: true,
            proxy_running: true,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 1,
            phase: "spawned".into(),
            managed_http_proxy_port: Some(7890),
            core_instance_id: Some("inst-sysproxy".into()),
            profile_id: Some("prof-1".into()),
            config_revision: Some("1".into()),
            platform_core_instance_id: None,
            platform_profile_id: None,
            platform_config_revision: None,
            last_error: None,
        };

        // Android 10+ (API 29+): HTTP-Proxy-Only VPN mode reports system_proxy_supported=true,
        // system proxy enabled on 127.0.0.1:7890, while TUN stays off (no blackhole!).
        let platform = reconcile_native_snapshot(&base);
        assert!(platform.system_proxy_supported);
        assert!(platform.vpn_supported);
        assert_eq!(platform.vpn_state, VpnState::Off);
        let status = build_android_system_proxy_status(&base);
        assert!(status.enabled);
        assert_eq!(status.host, "127.0.0.1");
        assert_eq!(status.port, 7890);
        let mut mismatch = base.clone();
        mismatch.managed_http_proxy_port = None;
        assert!(!build_android_system_proxy_status(&mismatch).enabled);
        mismatch.managed_http_proxy_port = Some(8080);
        assert!(!build_android_system_proxy_status(&mismatch).enabled);

        // Android < 10 (API < 29): system_proxy_supported=false and status stays disabled.
        let mut legacy_api = base.clone();
        legacy_api.system_proxy_supported = false;
        let legacy_platform = reconcile_native_snapshot(&legacy_api);
        assert!(!legacy_platform.system_proxy_supported);
        assert!(!build_android_system_proxy_status(&legacy_api).enabled);

        // If Zero Core is stopped, system proxy status MUST fail closed as disabled.
        let mut stopped = base.clone();
        stopped.proxy_running = false;
        assert!(!build_android_system_proxy_status(&stopped).enabled);

        // If detached (system_proxy_attached=false), status is disabled even when TUN is on.
        let mut tun_only = base;
        tun_only.system_proxy_attached = false;
        tun_only.tunnel_established = true;
        tun_only.external_tun_attached = true;
        assert!(!build_android_system_proxy_status(&tun_only).enabled);
    }

    #[test]
    fn prepare_android_system_proxy_start_request_populates_valid_http_proxy_port_and_preserves_app_bypass(
    ) {
        let mut app = crate::models::app_config::AppConfig::default();
        app.system_proxy.tun.app_bypass_mode = "blacklist".into();
        app.system_proxy.tun.app_bypass_packages = vec!["com.example.bank".into()];
        let profile = crate::models::proxy_config::ProxyConfig {
            id: "prof-sysproxy".into(),
            name: "SysProxy".into(),

            content: Some(json!({
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "final": { "type": "direct" } }
            })),

            preserve_rules: None,
            dns_preference: Default::default(),
            selections: Default::default(),
            position: 0,
            revision: 1,
            subscription: None,
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            managed_source: None,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let state = test_state(app, vec![profile]);
        let (profile, req) = prepare_android_system_proxy_start_request(&state).unwrap();
        assert_eq!(profile.id, "prof-sysproxy");
        assert_eq!(req.http_proxy_port, Some(7890));
        assert_eq!(req.bypass_mode, "blacklist");
        assert_eq!(req.bypass_packages, vec!["com.example.bank"]);
        assert!(req.valid());

        let mut target = state.get_active_proxy_config().unwrap().unwrap();
        target.content.as_mut().unwrap()["inbounds"] = json!([{
            "tag":"socks", "protocol":{"type":"socks5"},
            "listen":{"address":"127.0.0.1","port":1080}
        }]);
        let prepare = |profile: &crate::models::proxy_config::ProxyConfig, proxy| {
            prepare_android_start_request_for_profile(&state, profile, true, proxy)
        };
        assert!(prepare(&target, true).is_err());
        assert_eq!(prepare(&target, false).unwrap().http_proxy_port, None);
        target.content.as_mut().unwrap()["inbounds"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "tag":"web", "protocol":{"type":"http"},
                "listen":{"address":"127.0.0.1","port":8080}
            }));
        assert_eq!(prepare(&target, true).unwrap().http_proxy_port, Some(8080));

        target.content.as_mut().unwrap()["inbounds"][0]["listen"]["port"] = json!(8080);
        target.content.as_mut().unwrap()["inbounds"][1]["listen"]["address"] = json!("::1");
        // The same candidate must validate for TUN alone, not fail parsing.
        assert_eq!(prepare(&target, false).unwrap().http_proxy_port, None);
        assert!(prepare(&target, true).is_err());

        let inbounds = &mut target.content.as_mut().unwrap()["inbounds"];
        inbounds[0]["listen"]["address"] = json!("::1");
        inbounds[1]["listen"]["address"] = json!("127.0.0.1");
        assert_eq!(prepare(&target, true).unwrap().http_proxy_port, Some(8080));

        target.content.as_mut().unwrap()["inbounds"][1]["listen"]["address"] = json!("localhost");
        let request = prepare(&target, true).unwrap();
        let candidate: Value = serde_json::from_str(&request.config_json).unwrap();
        assert_eq!(candidate["inbounds"][1]["listen"]["address"], "127.0.0.1");
        assert_eq!(request.http_proxy_port, Some(8080));
        assert_eq!(
            prepare(&target, false).unwrap().config_json,
            request.config_json
        );
        assert_eq!(
            target.content.as_ref().unwrap()["inbounds"][1]["listen"]["address"],
            "localhost"
        );

        // Composition moves SOCKS to the client endpoint, freeing 8080 for HTTP.
        target.content.as_mut().unwrap()["inbounds"][0]["listen"]["address"] = json!("127.0.0.1");
        let original = target.content.clone();
        let request = prepare(&target, true).unwrap();
        assert_eq!(request.http_proxy_port, Some(8080));
        let candidate: Value = serde_json::from_str(&request.config_json).unwrap();
        let inbounds = candidate["inbounds"].as_array().unwrap();
        let expected = [("socks", "socks5", 7890), ("web", "http", 8080)];
        assert_eq!(inbounds.len(), expected.len());
        for (inbound, (tag, protocol, port)) in inbounds.iter().zip(expected) {
            assert_eq!(inbound["tag"], tag);
            assert_eq!(inbound["protocol"]["type"], protocol);
            assert_eq!(
                inbound["listen"],
                json!({ "address": "127.0.0.1", "port": port })
            );
        }
        let tun_only = prepare(&target, false).unwrap();
        assert_eq!(tun_only.http_proxy_port, None);
        assert_eq!(tun_only.config_json, request.config_json);
        assert_eq!(target.content, original);

        // A matching mixed listener prevents rebinding. Change only the HTTP port
        // from a valid control to an actual duplicate IPv4 listener.
        target.content.as_mut().unwrap()["inbounds"] = json!([
            {"tag":"local", "protocol":{"type":"mixed"},
             "listen":{"address":"127.0.0.1","port":7890}},
            {"tag":"socks", "protocol":{"type":"socks5"},
             "listen":{"address":"127.0.0.1","port":8080}},
            {"tag":"web", "protocol":{"type":"http"},
             "listen":{"address":"127.0.0.1","port":8081}}
        ]);
        assert_eq!(prepare(&target, true).unwrap().http_proxy_port, Some(7890));
        assert_eq!(prepare(&target, false).unwrap().http_proxy_port, None);
        target.content.as_mut().unwrap()["inbounds"][2]["listen"]["port"] = json!(8080);
        for proxy in [true, false] {
            let Err(err) = prepare(&target, proxy) else {
                panic!("duplicate listener accepted with system_proxy={proxy}");
            };
            assert_eq!(err.code, "invalid_argument");
            assert_eq!(err.details.unwrap()["reason"], "kernel_config_validation");
        }
    }

    #[test]
    fn android_v2_wire_helpers_strip_removed_revisions_and_inject_host_config_revision() {
        let mut query = json!({
            "traffic_stats": {
                "offset": 0,
                "limit": 64,
                "expected_core_instance_id": "core-1",
                "expected_config_revision": 42,
                "expected_registry_revision": 3
            }
        });
        strip_v1_revision_fields_from_query(&mut query);
        assert!(query["traffic_stats"]
            .get("expected_config_revision")
            .is_none());
        assert_eq!(query["traffic_stats"]["expected_registry_revision"], 3);

        let mut params = json!({
            "route_id": "r1",
            "expected_core_instance_id": "core-1",
            "expected_config_revision": 9,
            "expected_intent_revision": 2
        });
        strip_v1_revision_fields_from_command_params(&mut params);
        assert!(params.get("expected_config_revision").is_none());
        assert!(params.get("expected_intent_revision").is_none());
        assert_eq!(params["expected_core_instance_id"], "core-1");

        let mut runtime_result = json!({
            "runtime": {
                "core_instance_id": "core-1"
            }
        });
        inject_host_config_revision_if_missing(&mut runtime_result, 7);
        assert_eq!(runtime_result["runtime"]["config_revision"], 7);
    }

    #[test]
    fn p1a_ensure_fetch_route_final_outbound_picks_group_then_proxy_node_or_fails_explicitly() {
        // 1. Existing valid route.final is preserved untouched.
        let mut with_route = json!({
            "policy_groups": [{"tag": "Auto", "type": "url_test", "outbounds": ["hk-1"]}],
            "outbounds": [{"tag": "hk-1", "protocol": {"type": "vless"}}],
            "route": { "final": { "type": "route", "outbound": "ManualProxy" } }
        });
        assert_eq!(
            ensure_fetch_route_final_outbound(&mut with_route).unwrap(),
            "ManualProxy"
        );
        assert_eq!(with_route["route"]["final"]["outbound"], "ManualProxy");

        // 2. Direct final automatically selects first selector/url_test/fallback group.
        let mut direct_final_with_group = json!({
            "policy_groups": [
                {"tag": "LB", "type": "load_balance", "outbounds": ["hk-1"]},
                {"tag": "ProxySelect", "type": "select", "outbounds": ["hk-1"]}
            ],
            "outbounds": [
                {"tag": "direct", "protocol": {"type": "direct"}},
                {"tag": "hk-1", "protocol": {"type": "trojan"}}
            ],
            "route": { "final": { "type": "direct" } }
        });
        assert_eq!(
            ensure_fetch_route_final_outbound(&mut direct_final_with_group).unwrap(),
            "ProxySelect"
        );
        assert_eq!(
            direct_final_with_group["route"]["final"],
            json!({"type": "route", "outbound": "ProxySelect"})
        );

        // 3. Reject final with no policy groups selects first non-direct/block/dns proxy outbound.
        let mut reject_final_nodes_only = json!({
            "outbounds": [
                {"tag": "direct", "protocol": {"type": "direct"}},
                {"tag": "block", "protocol": {"type": "block"}},
                {"tag": "jp-1", "protocol": {"type": "vless"}}
            ],
            "route": { "final": { "type": "reject" } }
        });
        assert_eq!(
            ensure_fetch_route_final_outbound(&mut reject_final_nodes_only).unwrap(),
            "jp-1"
        );
        assert_eq!(
            reject_final_nodes_only["route"]["final"],
            json!({"type": "route", "outbound": "jp-1"})
        );

        // 4. Config with no proxy group or proxy node fails explicitly with fetch_selected_outbound_required.
        let mut direct_only = json!({
            "outbounds": [
                {"tag": "direct", "protocol": {"type": "direct"}},
                {"tag": "block", "protocol": {"type": "reject"}}
            ],
            "route": { "final": { "type": "direct" } }
        });
        let err = ensure_fetch_route_final_outbound(&mut direct_only).unwrap_err();
        assert_eq!(err.code, "fetch_selected_outbound_required");
    }

    #[test]
    fn p1b_and_p1c_validate_fetch_start_receipt_preserves_sanitized_native_error_and_ttl_bounds() {
        // Native error code preserved in AppError.details.
        let err = validate_fetch_start_receipt(VpnFetchStartReceipt {
            ok: false,
            instance: None,
            http_proxy_url: None,
            port: None,
            error: Some("fetch_selected_outbound_required".to_string()),
        })
        .unwrap_err();
        assert_eq!(err.code, "fetch_session_start_failed");
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("nativeError")),
            Some(&json!("fetch_selected_outbound_required"))
        );

        // URL/credential-like payload in error is scrubbed.
        let scrubbed = validate_fetch_start_receipt(VpnFetchStartReceipt {
            ok: false,
            instance: None,
            http_proxy_url: None,
            port: None,
            error: Some("http://user:secret@127.0.0.1:9999/sub?token=abc".to_string()),
        })
        .unwrap_err();
        let native_err = scrubbed
            .details
            .as_ref()
            .and_then(|d| d.get("nativeError"))
            .and_then(Value::as_str)
            .unwrap();
        assert_eq!(native_err, "fetch_start_failed");
        assert!(!scrubbed.message.contains("secret"));
        assert!(!scrubbed.message.contains("token"));

        // P1-C: VpnFetchStartRequest TTL bounds aligned to 10..=120s.
        let make_req = |ttl_seconds| tauri_plugin_znet_native_io::VpnFetchStartRequest {
            profile_id: "p1".to_string(),
            config_json: "{}".to_string(),
            ttl_seconds,
        };
        assert!(!make_req(0).valid());
        assert!(!make_req(9).valid());
        assert!(make_req(10).valid());
        assert!(make_req(120).valid());
        assert!(!make_req(121).valid());
        assert!(!make_req(300).valid());
    }

    fn start_receipt(
        reason: Option<&str>,
        message: Option<&str>,
        error: Option<&str>,
    ) -> VpnStartReceipt {
        VpnStartReceipt {
            ok: false,
            reason: reason.map(ToOwned::to_owned),
            message: message.map(ToOwned::to_owned),
            error: error.map(ToOwned::to_owned),
            core_instance_id: None,
            config_revision: None,
            profile_id: None,
            core_version: None,
            managed_http_proxy_port: None,
            external_tun_attached: false,
            protected_egress: false,
            dns_hijack: false,
            dns_confirmed: false,
            network_generation: 0,
            failure_stage: None,
            failure_stage_ms: None,
            system_proxy_attached: false,
            http_proxy_port: None,
        }
    }

    #[test]
    fn failure_stage_is_preferred_and_never_leaks_raw_native_text() {
        let sentinel = "private-node.example/secret-token";
        // Positive control: closed-set failureStage from native receipt wins.
        let receipt = start_receipt(
            Some("core-start-failed"),
            Some("runtime_start_failed"),
            None,
        );
        let mut receipt = receipt;
        receipt.failure_stage = Some("wait_ready_timeout".to_owned());
        receipt.failure_stage_ms = Some(12849);
        let error = tag_connect_failure_with_timings(
            map_start_receipt_error(receipt, "启动 Android 代理内核失败"),
            "service",
            Some(ConnectStageDurations {
                admission_ms: Some(48),
                prepare_ms: Some(846),
                start_call_ms: Some(12849),
                total_ms: 13744,
                failure_stage_ms: Some(12849),
                ..Default::default()
            }),
        );
        let details = error.details.as_ref().unwrap();
        assert_eq!(details["connectStage"], json!("runtime"));
        assert_eq!(details["connectReason"], json!("wait_ready_timeout"));
        assert_eq!(details["connectTimings"]["failureStageMs"], json!(12849));
        assert!(!details.to_string().contains(sentinel));

        // Negative control: arbitrary native text is not accepted as a stage.
        let mut receipt = start_receipt(Some("core-start-failed"), Some(sentinel), None);
        receipt.failure_stage = Some(sentinel.to_owned());
        receipt.failure_stage_ms = Some(1);
        let error = tag_connect_failure(
            map_start_receipt_error(receipt, "启动 Android 代理内核失败"),
            "service",
        );
        let details = error.details.as_ref().unwrap();
        assert_ne!(details["connectReason"], json!(sentinel));
        assert!(!details.to_string().contains(sentinel));
    }

    #[test]
    fn connect_failure_classification_is_closed_and_never_leaks_raw_error_text() {
        let sentinel = "private-node.example/secret-token";
        let prepare = tag_connect_failure(
            AppError {
                code: "invalid_argument",
                message: sentinel.to_string(),
                details: Some(json!({ "reason": "kernel_config_validation" })),
            },
            "prepare",
        );
        assert_eq!(prepare.code, "invalid_argument");
        assert_eq!(prepare.message, sentinel);
        assert_eq!(
            prepare.details.as_ref().unwrap()["connectStage"],
            json!("prepare")
        );
        assert_eq!(
            prepare.details.as_ref().unwrap()["connectReason"],
            json!("kernel_config_validation")
        );
        assert_eq!(
            prepare.details.as_ref().unwrap()["reason"],
            json!("kernel_config_validation")
        );

        let runtime = tag_connect_failure(
            AppError {
                code: "internal",
                message: "runtime_config_invalid".to_string(),
                details: Some(json!({ "reason": "core-start-failed", "runtimeReason": null })),
            },
            "service",
        );
        assert_eq!(
            runtime.details.as_ref().unwrap()["connectStage"],
            json!("runtime")
        );
        assert_eq!(
            runtime.details.as_ref().unwrap()["connectReason"],
            json!("runtime_config_invalid")
        );

        let unknown_runtime = tag_connect_failure(
            AppError {
                code: "internal",
                message: sentinel.to_string(),
                details: Some(json!({ "reason": "core-start-failed" })),
            },
            "service",
        );
        assert_eq!(
            unknown_runtime.details.as_ref().unwrap()["connectStage"],
            json!("runtime")
        );
        assert_eq!(
            unknown_runtime.details.as_ref().unwrap()["connectReason"],
            json!("other_native_exception")
        );
        assert!(!unknown_runtime
            .details
            .as_ref()
            .unwrap()
            .to_string()
            .contains(sentinel));

        let service = tag_connect_failure(
            AppError {
                code: "permission_denied",
                message: sentinel.to_string(),
                details: Some(json!({ "reason": "vpn-not-authorized", "runtimeReason": null })),
            },
            "service",
        );
        assert_eq!(
            service.details.as_ref().unwrap()["connectStage"],
            json!("service")
        );
        assert_eq!(
            service.details.as_ref().unwrap()["connectReason"],
            json!("vpn-not-authorized")
        );

        let invoke = tag_connect_failure(
            AppError::internal(format!("Android proxy start failed: {sentinel}")),
            "invoke",
        );
        assert_eq!(
            invoke.details.as_ref().unwrap()["connectStage"],
            json!("invoke")
        );
        assert_eq!(
            invoke.details.as_ref().unwrap()["connectReason"],
            json!("native_invoke_failed")
        );
        assert!(!invoke
            .details
            .as_ref()
            .unwrap()
            .to_string()
            .contains(sentinel));

        let timed = tag_connect_failure_with_timings(
            AppError::internal(sentinel),
            "status",
            Some(ConnectStageDurations {
                admission_ms: Some(1),
                prepare_ms: Some(12),
                start_call_ms: Some(30002),
                status_ms: Some(7),
                total_ms: 30022,
                failure_stage_ms: Some(12849),
            }),
        );
        assert_eq!(
            timed.details.as_ref().unwrap()["connectTimings"],
            json!({
                "admissionMs": 1,
                "prepareMs": 12,
                "startCallMs": 30002,
                "statusMs": 7,
                "totalMs": 30022,
                "failureStageMs": 12849
            })
        );
        assert!(!timed
            .details
            .as_ref()
            .unwrap()
            .to_string()
            .contains(sentinel));
    }

    #[test]
    fn start_receipt_mapping_distinguishes_stages_and_folds_unknown_native_text() {
        let sentinel = "private-node.example/secret-token";

        let prepare = tag_connect_failure(
            AppError {
                code: "invalid_argument",
                message: sentinel.to_string(),
                details: Some(json!({ "reason": "kernel_dns_validation" })),
            },
            "prepare",
        );
        assert_eq!(
            prepare.details.as_ref().unwrap()["connectStage"],
            json!("prepare")
        );
        assert_eq!(
            prepare.details.as_ref().unwrap()["connectReason"],
            json!("kernel_dns_validation")
        );

        let invoke = tag_connect_failure(AppError::internal(sentinel), "invoke");
        assert_eq!(
            invoke.details.as_ref().unwrap()["connectStage"],
            json!("invoke")
        );
        assert_eq!(
            invoke.details.as_ref().unwrap()["connectReason"],
            json!("native_invoke_failed")
        );

        // Real VpnStartReceipt path: Kotlin maps JNI start_timeout_in_progress
        // into reason=core-start-failed + message=start_timeout_in_progress.
        let runtime_timeout = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(
                    Some("core-start-failed"),
                    Some("start_timeout_in_progress"),
                    None,
                ),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(runtime_timeout.code, "internal");
        assert_eq!(runtime_timeout.message, "start_timeout_in_progress");
        assert_eq!(
            runtime_timeout.details.as_ref().unwrap()["reason"],
            json!("core-start-failed")
        );
        assert_eq!(
            runtime_timeout.details.as_ref().unwrap()["connectStage"],
            json!("runtime")
        );
        assert_eq!(
            runtime_timeout.details.as_ref().unwrap()["connectReason"],
            json!("start_timeout_in_progress")
        );

        // The receipt `error` field is also part of the real mapping input.
        let runtime_from_error_field = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(
                    Some("core-start-failed"),
                    None,
                    Some("start_timeout_in_progress"),
                ),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(
            runtime_from_error_field.details.as_ref().unwrap()["connectReason"],
            json!("start_timeout_in_progress")
        );

        // Service future wait timeout (35s in ZNetVpnService.requestStartProxy).
        let service_timeout = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(
                    Some("vpn-start-timeout"),
                    Some("等待代理内核启动超时"),
                    None,
                ),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(
            service_timeout.details.as_ref().unwrap()["connectStage"],
            json!("service")
        );
        assert_eq!(
            service_timeout.details.as_ref().unwrap()["connectReason"],
            json!("vpn-start-timeout")
        );
        assert_eq!(service_timeout.message, "等待代理内核启动超时");

        // Known runtime failure code remains distinct from unknown native text.
        let runtime_failure = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(
                    Some("core-start-failed"),
                    Some("runtime_start_failed"),
                    None,
                ),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(
            runtime_failure.details.as_ref().unwrap()["connectReason"],
            json!("runtime_start_failed")
        );

        // Unknown native text falls back to a fixed category without copying it
        // into the new diagnostic fields.
        let other_native = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(Some("core-start-failed"), Some(sentinel), None),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(
            other_native.details.as_ref().unwrap()["connectStage"],
            json!("runtime")
        );
        assert_eq!(
            other_native.details.as_ref().unwrap()["connectReason"],
            json!("other_native_exception")
        );
        assert!(!other_native
            .details
            .as_ref()
            .unwrap()
            .to_string()
            .contains(sentinel));

        let service_native = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(Some("native-start-exception"), Some(sentinel), None),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(
            service_native.details.as_ref().unwrap()["connectStage"],
            json!("service")
        );
        assert_eq!(
            service_native.details.as_ref().unwrap()["connectReason"],
            json!("native-start-exception")
        );
        assert!(!service_native
            .details
            .as_ref()
            .unwrap()
            .to_string()
            .contains(sentinel));

        // Unknown receipt reason folds to service_error and preserves existing
        // AppError semantics for known permission denial.
        let unknown_service = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(Some("unexpected-reason"), Some(sentinel), None),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(
            unknown_service.details.as_ref().unwrap()["connectStage"],
            json!("service")
        );
        assert_eq!(
            unknown_service.details.as_ref().unwrap()["connectReason"],
            json!("service_error")
        );
        assert!(!unknown_service
            .details
            .as_ref()
            .unwrap()
            .to_string()
            .contains(sentinel));

        let denied = map_start_receipt_error(
            start_receipt(Some("vpn-not-authorized"), None, None),
            "启动 Android 代理内核失败",
        );
        assert_eq!(denied.code, "permission_denied");
        assert_eq!(denied.message, "已取消 VPN 授权，再次开启可重新申请");

        let stop_unconfirmed = tag_connect_failure(
            map_start_receipt_error(
                start_receipt(Some("core-start-failed"), Some("runtime_stop_failed"), None),
                "启动 Android 代理内核失败",
            ),
            "service",
        );
        assert_eq!(
            stop_unconfirmed.details.as_ref().unwrap()["runtimeReason"],
            json!("runtime_stop_failed")
        );
        assert_eq!(
            stop_unconfirmed.details.as_ref().unwrap()["connectReason"],
            json!("runtime_stop_failed")
        );
    }

    #[test]
    fn probe_observability_bounds_cap_event_log_and_disable_device_load_polling() {
        let mut candidate = json!({
            "outbounds": [{ "tag": "n1", "type": "direct" }],
            "runtime": {
                "diagnostic_max_operations": 3,
                "event_log_capacity": 1024,
                "event_log_stats_max_bytes": 8 * 1024 * 1024,
                "device_load_sample_interval_seconds": 30
            }
        });
        apply_android_probe_observability_bounds(&mut candidate);
        assert_eq!(candidate["runtime"]["event_log_capacity"], json!(16));
        assert_eq!(
            candidate["runtime"]["event_log_stats_max_bytes"],
            json!(65_536)
        );
        assert_eq!(
            candidate["runtime"]["device_load_sample_interval_seconds"],
            json!(0)
        );
        assert_eq!(candidate["runtime"]["diagnostic_max_operations"], json!(3));
    }
}
