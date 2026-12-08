//! Android native VPN runtime coordination and reconciliation.
//!
//! Pure reconciliation and config preparation helpers compile on every target so
//! desktop `cargo test` verifies them directly; actual Android `NativeIo` calls
//! are gated behind `#[cfg(target_os = "android")]`.

use serde_json::{json, Value};
use tauri_plugin_znet_native_io::{
    VpnNativeSnapshot, VpnStartRequest, VpnStopReceipt, DEFAULT_ANDROID_TUN_IPV4,
    DEFAULT_ANDROID_TUN_IPV6, DEFAULT_ANDROID_TUN_MTU, MAX_ANDROID_TUN_MTU, MIN_ANDROID_TUN_MTU,
};
use znet_client_core::mobile::{
    reconcile, PlatformEvidence, RuntimeEvidence, RuntimeIdentity, VpnState,
};

use crate::errors::{AppError, AppResult};
use crate::models::dns_config::ClientDnsConfig;
use crate::models::zero_runtime::{GuiTunFamilyEgress, GuiTunStatus};
use crate::services::{common::lock, core_config, rule_overlay};
use crate::state::app_state::AppState;

use super::{unsupported_capabilities, MobilePlatformSnapshot, MOBILE_RUNTIME_REASON};

#[cfg(target_os = "android")]
mod platform {
    use std::sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    };

    use serde_json::{json, Value};
    use tauri::{AppHandle, Manager, State};
    use tauri_plugin_znet_native_io::{NativeIoExt, VpnCoreVersionReceipt, VpnNativeSnapshot};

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
    use crate::services::{common::lock, network_probe};
    use crate::state::app_state::AppState;

    use super::{prepare_android_start_request, reconcile_native_snapshot};

    struct OwnedProxySlot {
        core_instance_id: String,
        port: u16,
        owned: OwnedManagedHttpProxy,
    }

    static ANDROID_APP: OnceLock<AppHandle> = OnceLock::new();
    static OWNED_PROXY: OnceLock<Mutex<Option<OwnedProxySlot>>> = OnceLock::new();
    static VPN_LIFECYCLE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    static PROXY_GENERATION: AtomicU64 = AtomicU64::new(1);

    fn vpn_lifecycle_lock() -> &'static tokio::sync::Mutex<()> {
        VPN_LIFECYCLE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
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
        if let Some(previous) = guard.take() {
            previous.owned.proxy_alive.store(false, Ordering::Release);
            previous.owned.dial_gate.close_and_drain();
        }
    }

    fn sync_owned_proxy_slot(snapshot: &VpnNativeSnapshot) -> Option<OwnedManagedHttpProxy> {
        let mut guard = owned_proxy_mutex()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let desired = if snapshot.proxy_running {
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
        let endpoint = crate::configuration::preferences::LocalHttpProxyEndpoint::Http {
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

    pub(crate) fn native_snapshot() -> AppResult<VpnNativeSnapshot> {
        let app = app_handle()?;
        app.native_io().vpn_snapshot().map_err(|error| {
            AppError::internal(format!("failed to read Android VPN snapshot: {error}"))
        })
    }

    pub(crate) fn snapshot() -> super::MobilePlatformSnapshot {
        match native_snapshot() {
            Ok(native) => {
                let _ = sync_owned_proxy_slot(&native);
                reconcile_native_snapshot(&native)
            }
            Err(_) => super::super::snapshot_for("android"),
        }
    }

    pub(crate) fn owned_managed_http_proxy() -> Option<OwnedManagedHttpProxy> {
        let native = native_snapshot().ok()?;
        sync_owned_proxy_slot(&native)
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

    pub(crate) fn core_version() -> VpnCoreVersionReceipt {
        match app_handle().and_then(|app| {
            app.native_io()
                .vpn_core_version()
                .map_err(|error| AppError::internal(error.to_string()))
        }) {
            Ok(receipt) => receipt,
            Err(_) => VpnCoreVersionReceipt {
                available: false,
                version: None,
            },
        }
    }

    pub(crate) fn detect_kernel_version() -> KernelVersionDetect {
        let receipt = core_version();
        KernelVersionDetect {
            version: receipt.version,
            source: "bundled-android-jni".to_string(),
            executable_path: Some("libznet_mobile_runtime.so".to_string()),
            executable_exists: receipt.available,
        }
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
                            "api_id": "zero.api.v1",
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
                let query_request = frame
                    .get("request")
                    .cloned()
                    .ok_or_else(|| AppError::invalid_argument("missing query request payload"))?;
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
                let params = frame
                    .get("params")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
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
                    json!({
                        "api_id": "zero.api.v1",
                        "id": request_id,
                        "ok": true,
                        "result": envelope.get("result").cloned().unwrap_or(Value::Null),
                    })
                } else {
                    let error = envelope.get("error").cloned().unwrap_or_else(|| {
                        json!({
                            "code": "internal",
                            "message": "Android VPN control request failed",
                        })
                    });
                    json!({
                        "api_id": "zero.api.v1",
                        "id": request_id,
                        "ok": false,
                        "error": error,
                    })
                }
            });
        CoreCallResult::from_core_result(endpoint, Some(request_id), parsed)
    }

    fn map_start_receipt_error(
        receipt: tauri_plugin_znet_native_io::VpnStartReceipt,
        fallback_prefix: &str,
    ) -> AppError {
        let reason = receipt.reason.as_deref().unwrap_or("vpn-start-failed");
        let message = receipt
            .message
            .or(receipt.error)
            .unwrap_or_else(|| match reason {
                "vpn-not-authorized" => "未授予系统 VPN 权限，无法建立隧道".to_string(),
                "vpn-prepare-timeout" => "等待系统 VPN 授权超时，请重新点击开启".to_string(),
                "vpn-prepare-dialog-still-active" => {
                    "系统 VPN 授权对话框仍在等待处理，请先完成或关闭系统弹窗后再重试".to_string()
                }
                "bundled-kernel-unavailable" => "内置 Zero Core 动态库不可用".to_string(),
                _ => format!("{fallback_prefix}（{reason}）"),
            });
        let code = if reason == "vpn-not-authorized" {
            "permission_denied"
        } else {
            "internal"
        };
        AppError {
            code,
            message,
            details: Some(json!({ "reason": reason })),
        }
    }

    pub(crate) async fn connect(
        app_handle: AppHandle,
        state: State<'_, AppState>,
    ) -> AppResult<GuiConnectionStatus> {
        // Power ON starts ONLY the embedded Zero Core proxy runtime (local mixed port,
        // routing, policy groups, stats). Android VPN/TUN takeover stays independent and
        // is controlled strictly via `tun_enable` / `tun_disable`.
        let _vpn_lifecycle = vpn_lifecycle_lock().lock().await;
        let (_profile_id, start_request) = {
            let _operation = state.proxy_config_operation().lock().await;
            prepare_android_start_request(state.inner())?
        };
        let app_clone = app_handle.clone();
        let receipt = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .native_io()
                .vpn_start_proxy(&start_request)
                .map_err(|error| AppError::internal(format!("Android proxy start failed: {error}")))
        })
        .await
        .map_err(|error| {
            AppError::internal(format!("Android proxy start task panicked: {error}"))
        })??;

        if !receipt.ok {
            return Err(map_start_receipt_error(receipt, "启动 Android 代理内核失败"));
        }

        state.set_unconfirmed_runtime_mode(None);
        let status = connection_status(state.inner()).await?;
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

        state.set_unconfirmed_runtime_mode(None);
        let status = connection_status(state.inner()).await?;
        network_probe::emit_host_network_changed(&app_handle, "android_vpn.disconnected");
        Ok(status)
    }

    pub(crate) async fn connection_status(state: &AppState) -> AppResult<GuiConnectionStatus> {
        let native = tauri::async_runtime::spawn_blocking(native_snapshot)
            .await
            .map_err(|error| AppError::internal(format!("vpn snapshot task failed: {error}")))??;
        let _ = sync_owned_proxy_slot(&native);
        let platform = reconcile_native_snapshot(&native);
        let (connected, stage) = super::derive_android_connection_state(&native, &platform);

        let active_proxy_config_id = lock(state.proxy_configs(), "proxy_config")?
            .iter()
            .find(|profile| profile.active)
            .map(|profile| profile.id.clone());
        let (configured_host, configured_port) =
            crate::configuration::preferences::current_for_read(state)
                .ok()
                .and_then(|(app, source)| {
                    crate::configuration::preferences::endpoint_for(&app, &source).ok()
                })
                .unwrap_or_else(|| ("127.0.0.1".to_string(), 7890));
        let local_proxy_port = native.managed_http_proxy_port.unwrap_or(configured_port);

        let adapter = ZeroAdapter::new();
        let (health, stats) = if native.proxy_running {
            let health = adapter.health(Default::default()).await.ok().or_else(|| {
                Some(GuiCoreHealth {
                    healthy: true,
                    engine_version: native.core_version.clone(),
                    started_at_unix_ms: None,
                    outbound_devices: Vec::new(),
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

        Ok(GuiConnectionStatus {
            connected,
            stage: stage.to_string(),
            core_available: native.bundled_kernel_available,
            process,
            system_proxy: None,
            system_proxy_owned: false,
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
        let active_content = lock(state.proxy_configs(), "proxy_config")?
            .iter()
            .find(|p| p.active)
            .and_then(|p| p.content.clone());
        let policy_groups = active_content
            .as_ref()
            .and_then(|content| ZeroAdapter::new().policy_groups_from_config(content).ok())
            .unwrap_or_default();

        Ok(GuiCoreOverview {
            process,
            available: native.bundled_kernel_available,
            health: native.core_version.map(|version| GuiCoreHealth {
                healthy: false,
                engine_version: Some(version),
                started_at_unix_ms: None,
                outbound_devices: Vec::new(),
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
        let (_profile_id, start_request) = {
            let _operation = state.proxy_config_operation().lock().await;
            prepare_android_start_request(state.inner())?
        };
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
            return Err(map_start_receipt_error(receipt, "开启 Android TUN 失败"));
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
        .map_err(|error| {
            AppError::internal(format!("Android TUN disable task panicked: {error}"))
        })
        .and_then(|res| res);

        super::reconcile_disconnect_stop_results(initial_stop, second_stop)?;

        let status = tun_status(state.inner()).await?;
        network_probe::emit_host_network_changed(&app_handle, "android_tun.disabled");
        Ok(status)
    }
}

#[cfg(target_os = "android")]
pub(crate) use platform::{
    begin_managed_proxy_dial, connect, connection_status, core_overview, detect_kernel_version,
    disconnect, dispatch_ipc_frame, owned_managed_http_proxy, register_app_handle, snapshot,
    tun_disable, tun_enable, tun_status,
};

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

/// Resolve effective Android TUN parameters via the authoritative
/// `crate::configuration::preferences::tun_params` pipeline so `client_edits`
/// (e.g. `tun.mtu`, `tun.dualStack`, `tun.addr`, `tun.secondaryAddr`) are
/// merged consistently with desktop and profile settings.
pub(crate) fn resolve_effective_android_tun_params(
    state: &AppState,
) -> AppResult<ResolvedAndroidTunParams> {
    let tun_defaults = lock(state.app_config(), "app_config")?.tun.clone();
    let params = crate::configuration::preferences::tun_params(state, tun_defaults.clone())?;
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
    Ok(ResolvedAndroidTunParams {
        mtu,
        ipv4,
        dual_stack,
        ipv6,
    })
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

/// Compose the active proxy configuration + client settings into a Zero Core JSON
/// configuration ready for Android external-TUN execution.
pub(crate) fn prepare_android_start_request(
    state: &AppState,
) -> AppResult<(String, VpnStartRequest)> {
    let active = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.active)
        .cloned()
        .ok_or_else(|| {
            AppError::invalid_argument("当前没有可用的活动配置；请先导入或激活配置后再连接")
        })?;
    let content = active
        .content
        .as_ref()
        .ok_or_else(|| AppError::invalid_argument("活动配置缺少内容，请重新导入或同步配置"))?;
    if !content.is_object() {
        return Err(AppError::invalid_argument("活动配置必须是 JSON 对象"));
    }

    let effective = rule_overlay::compose_effective_config(state, content)?;
    let mut candidate = core_config::strip_gui_only_fields(&effective);
    let candidate_dns_hijack = sanitize_android_candidate_config(&mut candidate)?;

    let app_config = lock(state.app_config(), "app_config")?.clone();
    let dns_hijack = resolve_android_dns_hijack(candidate_dns_hijack, content, &app_config);
    let resolved_tun = resolve_effective_android_tun_params(state)?;
    let tun_mtu = resolved_tun.mtu;
    let tun_ipv4 = resolved_tun.ipv4;
    let tun_ipv6 = resolved_tun.ipv6;
    let dns_servers = if dns_hijack == Some(false) {
        extract_android_tun_dns_servers(&candidate, tun_ipv6.is_some())
    } else {
        Vec::new()
    };
    let config_json = serde_json::to_string(&candidate).map_err(|error| {
        AppError::internal(format!("failed to serialize Android config: {error}"))
    })?;

    let request = VpnStartRequest {
        profile_id: active.id.clone(),
        config_json,
        tun_mtu,
        tun_ipv4,
        tun_ipv6,
        bypass_mode: "blacklist".to_string(),
        bypass_packages: Vec::new(),
        session_name: "ZNet Sink".to_string(),
        dns_hijack,
        dns_servers,
    };
    if !request.valid() {
        return Err(AppError::invalid_argument(
            "组合后的 Android VPN 启动参数超出允许范围",
        ));
    }
    Ok((active.id, request))
}

pub(crate) fn resolve_android_dns_hijack(
    candidate_tun_dns_hijack: Option<bool>,
    source_content: &Value,
    app_config: &crate::models::app_config::AppConfig,
) -> Option<bool> {
    if let Some(explicit) = candidate_tun_dns_hijack {
        return Some(explicit);
    }
    if app_config.dns.enabled {
        return Some(app_config.dns.dns_hijack);
    }
    if !app_config.overrides.tun {
        if let Some(source_flag) = source_content
            .pointer("/runtime/tun/dns_hijack")
            .and_then(Value::as_bool)
        {
            return Some(source_flag);
        }
    } else {
        return Some(app_config.tun.dns_hijack);
    }
    None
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

    #[test]
    fn reconcile_native_snapshot_maps_taken_over_and_revoked_and_idle_accurately() {
        let mut snap = VpnNativeSnapshot {
            bundled_kernel_available: true,
            core_version: Some("0.0.3-dev.202612070823".into()),
            authorized: true,
            tunnel_established: true,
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

        let mut app_cfg = crate::models::app_config::AppConfig::default();
        assert_eq!(
            resolve_android_dns_hijack(extracted, &json!({}), &app_cfg),
            Some(false)
        );
        app_cfg.dns.enabled = true;
        app_cfg.dns.dns_hijack = false;
        assert_eq!(
            resolve_android_dns_hijack(None, &json!({}), &app_cfg),
            Some(false)
        );
        app_cfg.dns.dns_hijack = true;
        assert_eq!(
            resolve_android_dns_hijack(None, &json!({}), &app_cfg),
            Some(true)
        );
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
    fn prepare_start_request_and_fallback_tun_status_apply_client_edits_tun_params() {
        let mut app = crate::models::app_config::AppConfig::default();
        app.tun.mtu = 1500;
        app.tun.dual_stack = true;
        let mut edits = std::collections::BTreeMap::new();
        edits.insert("tun.mtu".to_string(), json!(1400));
        edits.insert("tun.dualStack".to_string(), json!(false));
        app.client_edits = Some(edits);

        let profile = crate::models::proxy_config::ProxyConfigProfile {
            id: "prof-tun-edits".to_string(),
            name: "TUN Edits Test".to_string(),
            kernel: "zero".to_string(),
            format: "json".to_string(),
            path: None,
            content: Some(json!({
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 7890 },
                    "protocol": { "type": "mixed" }
                }],
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } }
            })),
            active: true,
            policy_selections: std::collections::BTreeMap::new(),
            managed_source: None,
            preserve_rules: None,
            prefer_profile_dns: None,
            updated_at_unix_ms: 0,
            capabilities: crate::models::proxy_config::ProxyConfigCapabilities::default(),
        };
        let state = AppState::with_domain_data(app, vec![profile], vec![], vec![], vec![]);

        let (profile_id, req) = prepare_android_start_request(&state).unwrap();
        assert_eq!(profile_id, "prof-tun-edits");
        assert_eq!(req.tun_mtu, 1400);
        assert_eq!(req.tun_ipv6, None);

        let idle_native = VpnNativeSnapshot {
            bundled_kernel_available: true,
            core_version: Some("0.0.3".into()),
            authorized: true,
            tunnel_established: false,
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
    fn extract_android_tun_dns_servers_rejects_all_reserved_non_global_ips_including_240_and_falls_back()
    {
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

        let state = AppState::with_domain_data(
            crate::models::app_config::AppConfig::default(),
            vec![],
            vec![],
            vec![],
            vec![],
        );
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
}
