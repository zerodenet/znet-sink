//! Host-only native document boundary. There are deliberately no WebView plugin commands.
//! Run blocking methods on a worker thread; system controllers outlive page navigation.
mod app_update;
pub use app_update::{AppUpdateRequest, AppUpdateSnapshot};
mod clipboard;
pub use clipboard::{
    ClipboardReadResult, ClipboardReadStatus, ClipboardWriteResult, MAX_CLIPBOARD_BYTES,
};
mod permissions;
pub use permissions::{
    AppSettingsTarget, OpenAppSettingsResult, RuntimePermission, RuntimePermissionResult,
    RuntimePermissionStatus,
};
mod policy;
mod system_integration;
pub use system_integration::{
    is_valid_hex_bar_color, MobileSystemIntegrationStatus, OpenBatterySettingsResult,
    OpenSettingsResult, SetAutoStartResult, SettingsOpenTarget,
};
#[cfg(any(target_os = "ios", test))]
mod vault;
#[cfg(any(test, all(target_os = "ios", debug_assertions)))]
mod vault_diagnostics;
mod vpn;
use policy::{Action, Request};
pub use policy::{
    Error, ExportOwnership, ExportPurpose, ImportPurpose, PreparedExport, Receipt, ReceiptStatus,
    Result, CONFIGURATION_MAX_BYTES, DIAGNOSTIC_MAX_BYTES, PLUGIN_DATA_MAX_BYTES,
    SETTINGS_MAX_BYTES,
};
use std::sync::Mutex;
use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};
#[cfg(any(test, all(target_os = "ios", debug_assertions)))]
pub use vault_diagnostics::VaultSmokeDiagnostics;
pub use vpn::{
    is_valid_android_package_name, InstalledAppInfo, VpnCoreVersionReceipt, VpnFetchStartReceipt,
    VpnFetchStartRequest, VpnFetchStopReceipt, VpnNativeSnapshot, VpnProbeStartRequest,
    VpnStartReceipt, VpnStartRequest, VpnStopReceipt, DEFAULT_ANDROID_FETCH_TTL_SECONDS,
    DEFAULT_ANDROID_TUN_IPV4, DEFAULT_ANDROID_TUN_IPV6, DEFAULT_ANDROID_TUN_MTU,
    MAX_ANDROID_FETCH_TTL_SECONDS, MAX_ANDROID_TUN_MTU, MAX_VPN_BYPASS_PACKAGES,
    MAX_VPN_CONFIG_BYTES, MAX_VPN_CONTROL_JSON_BYTES, MIN_ANDROID_FETCH_TTL_SECONDS,
    MIN_ANDROID_TUN_MTU,
};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_znet_native_io);

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeLicenseResponse {
    pub status: String,
    pub content: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg(any(target_os = "ios", test))]
pub struct HostEnvironment {
    pub platform: String,
    pub device_class: String,
    #[serde(default)]
    pub secure_vault_api: bool,
}
#[cfg(any(target_os = "ios", test))]
impl HostEnvironment {
    fn validated(self) -> Result<Self> {
        if self.platform != "ios" || !matches!(self.device_class.as_str(), "phone" | "tablet") {
            return Err(Error::InvalidReceipt("invalid_host_environment"));
        }
        Ok(self)
    }
}

impl NativeLicenseResponse {
    pub fn validated(self) -> Result<Self> {
        if !matches!(self.status.as_str(), "available" | "missing" | "invalid")
            || self
                .content
                .as_ref()
                .is_some_and(|value| value.len() > 16 * 1024 * 1024)
            || (self.status != "available" && self.content.is_some())
            || (self.status == "available" && self.content.is_none())
            || self.reason.as_ref().is_some_and(|reason| {
                reason.len() > 96
                    || !reason
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
        {
            return Err(Error::InvalidReceipt("invalid_license_asset_response"));
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeLaunchTraceMark {
    pub stage: String,
    pub elapsed_ns: u64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeLaunchTraceSnapshot {
    pub launch_id: String,
    pub process_start_elapsed_ns: u64,
    pub now_elapsed_ns: u64,
    pub marks: Vec<NativeLaunchTraceMark>,
}

pub struct NativeIo<R: Runtime> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    handle: tauri::plugin::PluginHandle<R>,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    runtime: std::marker::PhantomData<fn() -> R>,
    active: Mutex<()>,
}
pub trait NativeIoExt<R: Runtime> {
    fn native_io(&self) -> &NativeIo<R>;
}
impl<R: Runtime, T: Manager<R>> NativeIoExt<R> for T {
    fn native_io(&self) -> &NativeIo<R> {
        self.state::<NativeIo<R>>().inner()
    }
}
impl<R: Runtime> NativeIo<R> {
    pub fn read_clipboard_text(&self) -> Result<ClipboardReadResult> {
        #[cfg(target_os = "android")]
        {
            let response: ClipboardReadResult = self
                .handle
                .run_mobile_plugin(
                    "readClipboardText",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            response.validated()
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn write_clipboard_text(&self, text: &str) -> Result<ClipboardWriteResult> {
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err(Error::InvalidRequest("clipboard_text_exceeds_budget"));
        }
        #[cfg(target_os = "android")]
        {
            let response: ClipboardWriteResult = self
                .handle
                .run_mobile_plugin(
                    "writeClipboardText",
                    &clipboard::ClipboardWriteRequest { text },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            response.validated()
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = text;
            Err(Error::Unavailable)
        }
    }
    pub fn check_runtime_permission(
        &self,
        permission: RuntimePermission,
    ) -> Result<RuntimePermissionResult> {
        #[cfg(target_os = "android")]
        {
            let response: RuntimePermissionResult = self
                .handle
                .run_mobile_plugin(
                    "checkRuntimePermission",
                    &permissions::RuntimePermissionRequest {
                        permission: permission.as_str(),
                    },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            response.validated(permission)
        }
        #[cfg(not(target_os = "android"))]
        Ok(RuntimePermissionResult::unsupported(permission))
    }
    pub fn request_runtime_permission(
        &self,
        permission: RuntimePermission,
    ) -> Result<RuntimePermissionResult> {
        #[cfg(target_os = "android")]
        {
            let response: RuntimePermissionResult = self
                .handle
                .run_mobile_plugin(
                    "requestRuntimePermission",
                    &permissions::RuntimePermissionRequest {
                        permission: permission.as_str(),
                    },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            response.validated(permission)
        }
        #[cfg(not(target_os = "android"))]
        Ok(RuntimePermissionResult::unsupported(permission))
    }
    pub fn open_app_settings(&self, target: AppSettingsTarget) -> Result<OpenAppSettingsResult> {
        #[cfg(target_os = "android")]
        {
            let response: OpenAppSettingsResult = self
                .handle
                .run_mobile_plugin(
                    "openAppSettings",
                    &permissions::OpenAppSettingsRequest {
                        target: target.as_str(),
                    },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            if !response.opened {
                return Err(Error::InvalidReceipt("app_settings_not_opened"));
            }
            Ok(response)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = target;
            Err(Error::Unavailable)
        }
    }
    pub fn list_installed_apps(&self, force_refresh: bool) -> Result<Vec<InstalledAppInfo>> {
        #[cfg(target_os = "android")]
        {
            let response: vpn::InstalledAppsResponse = self
                .handle
                .run_mobile_plugin(
                    "listInstalledApps",
                    &vpn::ListInstalledAppsRequest { force_refresh },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            Ok(response.validated())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = force_refresh;
            Err(Error::Unavailable)
        }
    }
    pub fn mobile_system_integration_status(&self) -> Result<MobileSystemIntegrationStatus> {
        #[cfg(target_os = "android")]
        {
            let status: MobileSystemIntegrationStatus = self
                .handle
                .run_mobile_plugin(
                    "getMobileSystemIntegrationStatus",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            if !status.valid() {
                return Err(Error::InvalidReceipt("invalid_system_integration_status"));
            }
            Ok(status)
        }
        #[cfg(not(target_os = "android"))]
        Ok(MobileSystemIntegrationStatus::unsupported())
    }
    pub fn set_auto_start_enabled(&self, enabled: bool) -> Result<SetAutoStartResult> {
        #[cfg(target_os = "android")]
        {
            let response: SetAutoStartResult = self
                .handle
                .run_mobile_plugin(
                    "setAutoStartEnabled",
                    &system_integration::SetAutoStartRequest { enabled },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            if response.enabled != enabled {
                return Err(Error::InvalidReceipt("auto_start_state_mismatch"));
            }
            Ok(response)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = enabled;
            Err(Error::Unavailable)
        }
    }
    pub fn open_battery_optimization_settings(&self) -> Result<OpenBatterySettingsResult> {
        #[cfg(target_os = "android")]
        {
            let response: OpenBatterySettingsResult = self
                .handle
                .run_mobile_plugin(
                    "openBatteryOptimizationSettings",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            if !response.opened {
                return Err(Error::InvalidReceipt("battery_settings_not_opened"));
            }
            Ok(response)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn open_oem_battery_settings(&self) -> Result<OpenBatterySettingsResult> {
        #[cfg(target_os = "android")]
        {
            let response: OpenBatterySettingsResult = self
                .handle
                .run_mobile_plugin(
                    "openOemBatterySettings",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            if !response.opened {
                return Err(Error::InvalidReceipt("oem_battery_settings_not_opened"));
            }
            Ok(response)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn open_auto_start_settings(&self) -> Result<OpenSettingsResult> {
        #[cfg(target_os = "android")]
        {
            let response: OpenSettingsResult = self
                .handle
                .run_mobile_plugin(
                    "openAutoStartSettings",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            if !response.opened {
                return Err(Error::InvalidReceipt("auto_start_settings_not_opened"));
            }
            Ok(response)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn set_system_bar_style(
        &self,
        dark: bool,
        bar_color: &str,
        nav_bar_color: Option<&str>,
    ) -> Result<()> {
        let effective_nav_bar_color = nav_bar_color.unwrap_or(bar_color);
        if !system_integration::is_valid_hex_bar_color(bar_color)
            || !system_integration::is_valid_hex_bar_color(effective_nav_bar_color)
        {
            return Err(Error::InvalidRequest("invalid_bar_color"));
        }
        #[cfg(target_os = "android")]
        {
            let response: system_integration::SetSystemBarStyleResponse = self
                .handle
                .run_mobile_plugin(
                    "setSystemBarStyle",
                    &system_integration::SetSystemBarStyleRequest {
                        dark,
                        bar_color,
                        nav_bar_color: effective_nav_bar_color,
                    },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            if !response.applied {
                return Err(Error::InvalidReceipt("system_bar_style_not_applied"));
            }
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = dark;
            Ok(())
        }
    }
    pub fn app_update(&self, request: &AppUpdateRequest) -> Result<AppUpdateSnapshot> {
        if !request.valid() {
            return Err(Error::InvalidRequest("invalid_app_update_request"));
        }
        #[cfg(target_os = "android")]
        {
            let snapshot: AppUpdateSnapshot = self
                .handle
                .run_mobile_plugin("appUpdate", request)
                .map_err(|_| Error::BridgeResultUnknown)?;
            if !snapshot.valid() {
                return Err(Error::InvalidReceipt("invalid_app_update_snapshot"));
            }
            Ok(snapshot)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn kernel_manager<T: serde::de::DeserializeOwned>(
        &self,
        request: std::collections::BTreeMap<&str, String>,
    ) -> Result<T> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin("kernelManager", request)
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = request;
            Err(Error::Unavailable)
        }
    }

    pub fn vpn_core_version(&self) -> Result<VpnCoreVersionReceipt> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "vpnCoreVersion",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_snapshot(&self) -> Result<VpnNativeSnapshot> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "vpnSnapshot",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_start_proxy(&self, request: &VpnStartRequest) -> Result<VpnStartReceipt> {
        if !request.valid() {
            return Err(Error::InvalidRequest("invalid_vpn_start_request"));
        }
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin("vpnStartProxy", request)
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_prepare_and_start(&self, request: &VpnStartRequest) -> Result<VpnStartReceipt> {
        if !request.valid() {
            return Err(Error::InvalidRequest("invalid_vpn_start_request"));
        }
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin("vpnPrepareAndStart", request)
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_enable_system_proxy(&self, request: &VpnStartRequest) -> Result<VpnStartReceipt> {
        if !request.valid() {
            return Err(Error::InvalidRequest("invalid_vpn_start_request"));
        }
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin("vpnEnableSystemProxy", request)
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_disable_system_proxy(&self) -> Result<VpnStopReceipt> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "vpnDisableSystemProxy",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_detach_tun(&self) -> Result<VpnStopReceipt> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "vpnDetachTun",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn launch_trace_snapshot(&self) -> Result<NativeLaunchTraceSnapshot> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "launchTraceSnapshot",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }

    pub fn vpn_stop(&self) -> Result<VpnStopReceipt> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "vpnStop",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }

    pub fn vpn_stop_expected(&self, instance: &str, revision: &str) -> Result<VpnStopReceipt> {
        if instance.trim().is_empty() || revision.trim().is_empty() {
            return Err(Error::Unavailable);
        }
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "vpnStop",
                    std::collections::BTreeMap::from([
                        ("expectedCoreInstanceId", instance),
                        ("expectedConfigRevision", revision),
                    ]),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_query(&self, request_json: &str) -> Result<String> {
        if request_json.trim().is_empty() || request_json.len() > MAX_VPN_CONTROL_JSON_BYTES {
            return Err(Error::InvalidRequest("invalid_vpn_query_request"));
        }
        #[cfg(target_os = "android")]
        {
            let response: vpn::VpnControlResponse = self
                .handle
                .run_mobile_plugin("vpnQuery", &vpn::VpnControlRequest { request_json })
                .map_err(|_| Error::BridgeResultUnknown)?;
            Ok(response.response_json)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_command(&self, request_json: &str) -> Result<String> {
        if request_json.trim().is_empty() || request_json.len() > MAX_VPN_CONTROL_JSON_BYTES {
            return Err(Error::InvalidRequest("invalid_vpn_command_request"));
        }
        #[cfg(target_os = "android")]
        {
            let response: vpn::VpnControlResponse = self
                .handle
                .run_mobile_plugin("vpnCommand", &vpn::VpnControlRequest { request_json })
                .map_err(|_| Error::BridgeResultUnknown)?;
            Ok(response.response_json)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_probe_start(&self, request: &VpnProbeStartRequest) -> Result<VpnStartReceipt> {
        if !request.valid() {
            return Err(Error::InvalidRequest("invalid_vpn_probe_start_request"));
        }
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin("vpnProbeStart", request)
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_probe_command(&self, method: &str, params_json: &str) -> Result<String> {
        if method.trim() != "diagnostics.probe_outbound"
            || params_json.trim().is_empty()
            || params_json.len() > MAX_VPN_CONTROL_JSON_BYTES
        {
            return Err(Error::InvalidRequest("invalid_vpn_probe_command_request"));
        }
        #[cfg(target_os = "android")]
        {
            let response: vpn::VpnControlResponse = self
                .handle
                .run_mobile_plugin(
                    "vpnProbeCommand",
                    &vpn::VpnProbeCommandRequest {
                        method,
                        params_json,
                    },
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            Ok(response.response_json)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_probe_stop(&self) -> Result<VpnStopReceipt> {
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin(
                    "vpnProbeStop",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_fetch_start(&self, request: &VpnFetchStartRequest) -> Result<VpnFetchStartReceipt> {
        if !request.valid() {
            return Err(Error::InvalidRequest("invalid_vpn_fetch_start_request"));
        }
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin("vpnFetchStart", request)
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    pub fn vpn_fetch_stop(&self, instance: &str) -> Result<VpnFetchStopReceipt> {
        let instance = instance.trim();
        if instance.is_empty() || instance.len() > 128 {
            return Err(Error::InvalidRequest("invalid_vpn_fetch_stop_request"));
        }
        #[cfg(target_os = "android")]
        {
            self.handle
                .run_mobile_plugin("vpnFetchStop", &vpn::VpnFetchStopRequest { instance })
                .map_err(|_| Error::BridgeResultUnknown)
        }
        #[cfg(not(target_os = "android"))]
        Err(Error::Unavailable)
    }
    #[cfg(all(target_os = "ios", debug_assertions))]
    pub fn plugin_vault_smoke_diagnostics(&self, nonce: &str) -> Result<VaultSmokeDiagnostics> {
        if nonce.len() != 32
            || !nonce
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(Error::InvalidRequest("invalid_smoke_scope"));
        }
        let response: VaultSmokeDiagnostics = self
            .handle
            .run_mobile_plugin(
                "inspectPluginVaultSmoke",
                &vault::Request {
                    create: false,
                    smoke_nonce: Some(nonce.into()),
                },
            )
            .map_err(|_| Error::BridgeResultUnknown)?;
        response.validate()
    }
    #[cfg(all(target_os = "ios", debug_assertions))]
    pub fn plugin_vault_master_smoke(
        &self,
        nonce: &str,
        create: bool,
    ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>> {
        if nonce.len() != 32
            || !nonce
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(Error::InvalidRequest("invalid_smoke_scope"));
        }
        let response: vault::Response = self
            .handle
            .run_mobile_plugin(
                "readPluginVaultMaster",
                &vault::Request {
                    create,
                    smoke_nonce: Some(nonce.into()),
                },
            )
            .map_err(|_| Error::BridgeResultUnknown)?;
        response.take(create)
    }
    #[cfg(all(target_os = "ios", debug_assertions))]
    pub fn plugin_vault_smoke_cleanup(&self, nonce: &str) -> Result<()> {
        if nonce.len() != 32
            || !nonce
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(Error::InvalidRequest("invalid_smoke_scope"));
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Cleared {
            status: String,
            reason: Option<String>,
        }
        let response: Cleared = self
            .handle
            .run_mobile_plugin(
                "clearPluginVaultSmoke",
                &vault::Request {
                    create: false,
                    smoke_nonce: Some(nonce.into()),
                },
            )
            .map_err(|_| Error::BridgeResultUnknown)?;
        if response.status == "cleared" && response.reason.is_none() {
            Ok(())
        } else {
            Err(Error::Unavailable)
        }
    }
    /// Host-only platform vault key; never registered as a WebView command.
    #[cfg(target_os = "ios")]
    pub fn plugin_vault_master(&self, create: bool) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>> {
        let response: vault::Response = self
            .handle
            .run_mobile_plugin(
                "readPluginVaultMaster",
                &vault::Request {
                    create,
                    smoke_nonce: None,
                },
            )
            .map_err(|_| Error::BridgeResultUnknown)?;
        response.take(create)
    }
    /// Read system device facts without a picker or permission prompt.
    #[cfg(target_os = "ios")]
    pub fn host_environment(&self) -> Result<HostEnvironment> {
        let response: HostEnvironment = self
            .handle
            .run_mobile_plugin(
                "readHostEnvironment",
                std::collections::BTreeMap::<String, String>::new(),
            )
            .map_err(|_| Error::BridgeResultUnknown)?;
        response.validated()
    }
    /// Read the fixed packaged license asset. No document picker, path or grant is accepted.
    pub fn license_inventory(&self) -> Result<NativeLicenseResponse> {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            let response: NativeLicenseResponse = self
                .handle
                .run_mobile_plugin(
                    "readLicenseInventory",
                    std::collections::BTreeMap::<String, String>::new(),
                )
                .map_err(|_| Error::BridgeResultUnknown)?;
            response.validated()
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            Err(Error::Unavailable)
        }
    }
    /// This reflects a compiled adapter, not device/platform acceptance.
    pub fn source_available(&self) -> bool {
        cfg!(any(target_os = "android", target_os = "ios"))
    }
    pub fn pick_read(
        &self,
        operation_id: &str,
        purpose: ImportPurpose,
        maximum_bytes: u32,
    ) -> Result<Receipt> {
        self.run(
            Request::read(operation_id, purpose, maximum_bytes)?,
            Action::Read,
        )
    }
    pub fn save(&self, operation_id: &str, export: &PreparedExport) -> Result<Receipt> {
        self.run(Request::export(operation_id, export)?, Action::Save)
    }
    pub fn share(&self, operation_id: &str, export: &PreparedExport) -> Result<Receipt> {
        self.run(Request::export(operation_id, export)?, Action::Share)
    }
    fn run(&self, request: Request<'_>, action: Action) -> Result<Receipt> {
        request.validate_action(action)?;
        let _active = self.active.try_lock().map_err(|_| Error::Busy)?;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            // Once dispatched a lost bridge receipt is ambiguous. Never replay it automatically.
            let receipt = self
                .handle
                .run_mobile_plugin(action.command(), &request)
                .map_err(|_| Error::BridgeResultUnknown)?;
            request.validate(receipt, action)
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let _ = (request, action);
            Err(Error::Unavailable)
        }
    }
}
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("znet-native-io")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            let native_io = NativeIo {
                handle: api
                    .register_android_plugin("org.zerodenet.znetsink.nativeio", "NativeIoPlugin")?,
                active: Mutex::new(()),
            };
            #[cfg(target_os = "ios")]
            let native_io = NativeIo {
                handle: api.register_ios_plugin(init_plugin_znet_native_io)?,
                active: Mutex::new(()),
            };
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let native_io = {
                let _ = api;
                NativeIo {
                    runtime: std::marker::PhantomData::<fn() -> R>,
                    active: Mutex::new(()),
                }
            };
            app.manage(native_io);
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod license_response_tests {
    use super::*;
    #[test]
    fn device_environment_rejects_wrong_os_unknown_shape_and_unexpected_fields() {
        for body in [
            r#"{"platform":"android","deviceClass":"phone"}"#,
            r#"{"platform":"ios","deviceClass":"unknown"}"#,
        ] {
            let value: HostEnvironment = serde_json::from_str(body).unwrap();
            assert!(value.validated().is_err());
        }
        assert!(serde_json::from_str::<HostEnvironment>(
            r#"{"platform":"ios","deviceClass":"phone","override":true}"#
        )
        .is_err());
        for shape in ["phone", "tablet"] {
            assert!(HostEnvironment {
                platform: "ios".into(),
                device_class: shape.into(),
                secure_vault_api: false,
            }
            .validated()
            .is_ok());
        }
    }
    fn response(
        status: &str,
        content: Option<&str>,
        reason: Option<&str>,
    ) -> NativeLicenseResponse {
        NativeLicenseResponse {
            status: status.into(),
            content: content.map(str::to_owned),
            reason: reason.map(str::to_owned),
        }
    }
    #[test]
    fn fixed_asset_receipt_distinguishes_missing_from_available() {
        assert!(response("available", Some("{}"), None).validated().is_ok());
        assert!(
            response("missing", None, Some("license_asset_not_packaged"))
                .validated()
                .is_ok()
        );
        assert!(response("available", None, None).validated().is_err());
        assert!(response("missing", Some("{}"), None).validated().is_err());
    }
    #[test]
    fn fixed_asset_receipt_rejects_raw_path_errors_and_oversized_bodies() {
        assert!(response("unknown", None, None).validated().is_err());
        assert!(response("invalid", None, Some("/private/provider/token"))
            .validated()
            .is_err());
        assert!(
            response("invalid", None, Some("https://provider/?token=secret"))
                .validated()
                .is_err()
        );
        let oversized = "x".repeat(16 * 1024 * 1024 + 1);
        assert!(response("available", Some(&oversized), None)
            .validated()
            .is_err());
    }
}
