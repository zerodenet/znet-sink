//! Host-only Android VpnService + embedded Zero Core native runtime bridge.
use serde::{Deserialize, Serialize};

pub const DEFAULT_ANDROID_TUN_MTU: u16 = 1500;
pub const MIN_ANDROID_TUN_MTU: u16 = 1280;
pub const MAX_ANDROID_TUN_MTU: u16 = 9000;
pub const DEFAULT_ANDROID_TUN_IPV4: &str = "172.19.0.1/30";
pub const DEFAULT_ANDROID_TUN_IPV6: &str = "fdfe:dcba:9876::1/126";
pub const MAX_VPN_CONFIG_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_VPN_CONTROL_JSON_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_VPN_BYPASS_PACKAGES: usize = 512;
#[cfg(any(target_os = "android", test))]
pub const MAX_INSTALLED_APPS: usize = 512;
#[cfg(any(target_os = "android", test))]
pub const MAX_INSTALLED_APP_LABEL_LEN: usize = 128;
#[cfg(any(target_os = "android", test))]
pub const MAX_INSTALLED_APP_ICON_BYTES: usize = 32 * 1024;

pub fn is_valid_android_package_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.len() < 3 || trimmed.len() > 192 {
        return false;
    }
    let mut segments = 0usize;
    for segment in trimmed.split('.') {
        segments += 1;
        let mut chars = segment.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !first.is_ascii_alphabetic() {
            return false;
        }
        if !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
            return false;
        }
    }
    segments >= 2
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnStartRequest {
    pub profile_id: String,
    pub config_json: String,
    pub tun_mtu: u16,
    pub tun_ipv4: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tun_ipv6: Option<String>,
    pub bypass_mode: String,
    pub bypass_packages: Vec<String>,
    pub session_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_hijack: Option<bool>,
    #[serde(default)]
    pub dns_disabled: bool,
    #[serde(default)]
    pub reload_config: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dns_servers: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_proxy_port: Option<u16>,
}

impl VpnStartRequest {
    pub fn valid(&self) -> bool {
        let profile = self.profile_id.trim();
        let bypass_valid = match self.bypass_mode.as_str() {
            "all" => self.bypass_packages.is_empty(),
            "blacklist" => {
                self.bypass_packages.len() <= MAX_VPN_BYPASS_PACKAGES
                    && self
                        .bypass_packages
                        .iter()
                        .all(|pkg| is_valid_android_package_name(pkg))
            }
            "whitelist" => {
                !self.bypass_packages.is_empty()
                    && self.bypass_packages.len() <= MAX_VPN_BYPASS_PACKAGES
                    && self
                        .bypass_packages
                        .iter()
                        .all(|pkg| is_valid_android_package_name(pkg))
            }
            _ => false,
        };
        !profile.is_empty()
            && profile.len() <= 128
            && self.config_json.len() >= 2
            && self.config_json.len() <= MAX_VPN_CONFIG_BYTES
            && (MIN_ANDROID_TUN_MTU..=MAX_ANDROID_TUN_MTU).contains(&self.tun_mtu)
            && !self.tun_ipv4.trim().is_empty()
            && bypass_valid
            && self.dns_servers.len() <= 16
            && self
                .dns_servers
                .iter()
                .all(|server| server.trim().parse::<std::net::IpAddr>().is_ok())
            && self.http_proxy_port.is_none_or(|port| port > 0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAppInfo {
    pub package_name: String,
    pub label: String,
    #[serde(default)]
    pub is_system: bool,
    #[serde(default)]
    pub icon_data_url: Option<String>,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListInstalledAppsRequest {
    pub force_refresh: bool,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InstalledAppsResponse {
    #[serde(default)]
    pub apps: Vec<InstalledAppInfo>,
}

#[cfg(any(target_os = "android", test))]
impl InstalledAppsResponse {
    pub(crate) fn validated(self) -> Vec<InstalledAppInfo> {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::with_capacity(self.apps.len().min(MAX_INSTALLED_APPS));
        for item in self.apps {
            let pkg = item.package_name.trim().to_string();
            if !is_valid_android_package_name(&pkg) || !seen.insert(pkg.clone()) {
                continue;
            }
            let raw_label = item.label.trim();
            let label = if raw_label.is_empty() {
                pkg.clone()
            } else {
                raw_label
                    .chars()
                    .take(MAX_INSTALLED_APP_LABEL_LEN)
                    .collect()
            };
            let icon_data_url = item
                .icon_data_url
                .as_deref()
                .map(str::trim)
                .filter(|url| {
                    url.starts_with("data:image/") && url.len() <= MAX_INSTALLED_APP_ICON_BYTES
                })
                .map(str::to_owned);
            out.push(InstalledAppInfo {
                package_name: pkg,
                label,
                is_system: item.is_system,
                icon_data_url,
            });
            if out.len() >= MAX_INSTALLED_APPS {
                break;
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnStartReceipt {
    pub ok: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub core_instance_id: Option<String>,
    #[serde(default)]
    pub config_revision: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub core_version: Option<String>,
    #[serde(default)]
    pub managed_http_proxy_port: Option<u16>,
    #[serde(default)]
    pub external_tun_attached: bool,
    #[serde(default)]
    pub protected_egress: bool,
    #[serde(default)]
    pub dns_hijack: bool,
    #[serde(default)]
    pub dns_confirmed: bool,
    #[serde(default)]
    pub network_generation: u64,
    /// Closed-set native startup failure stage; never carries raw error text.
    #[serde(default)]
    pub failure_stage: Option<String>,
    #[serde(default)]
    pub failure_stage_ms: Option<u64>,
    #[serde(default)]
    pub system_proxy_attached: bool,
    #[serde(default)]
    pub http_proxy_port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnStopReceipt {
    pub ok: bool,
    #[serde(default)]
    pub stopped: bool,
    #[serde(default)]
    pub was_running: bool,
    #[serde(default)]
    pub core_instance_id: Option<String>,
    #[serde(default)]
    pub config_revision: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnNativeSnapshot {
    #[serde(default)]
    pub bundled_kernel_available: bool,
    #[serde(default)]
    pub core_version: Option<String>,
    #[serde(default)]
    pub authorized: bool,
    #[serde(default)]
    pub tunnel_established: bool,
    #[serde(default)]
    pub system_proxy_supported: bool,
    #[serde(default)]
    pub system_proxy_attached: bool,
    #[serde(default)]
    pub http_proxy_port: Option<u16>,
    #[serde(default)]
    pub physical_network_available: bool,
    #[serde(default)]
    pub proxy_running: bool,
    #[serde(default)]
    pub external_tun_attached: bool,
    #[serde(default)]
    pub protected_egress: bool,
    #[serde(default)]
    pub dns_hijack: bool,
    #[serde(default)]
    pub dns_confirmed: bool,
    #[serde(default)]
    pub network_generation: u64,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub managed_http_proxy_port: Option<u16>,
    #[serde(default)]
    pub core_instance_id: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub config_revision: Option<String>,
    #[serde(default)]
    pub platform_core_instance_id: Option<String>,
    #[serde(default)]
    pub platform_profile_id: Option<String>,
    #[serde(default)]
    pub platform_config_revision: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnCoreVersionReceipt {
    pub source: Option<String>,
    pub path: Option<String>,
    // A missing load result is a bridge error, never a negative library probe.
    pub available: bool,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnProbeStartRequest {
    pub profile_id: String,
    pub config_json: String,
}

impl VpnProbeStartRequest {
    pub fn valid(&self) -> bool {
        let profile = self.profile_id.trim();
        !profile.is_empty()
            && profile.len() <= 128
            && self.config_json.len() >= 2
            && self.config_json.len() <= MAX_VPN_CONFIG_BYTES
    }
}

pub const MIN_ANDROID_FETCH_TTL_SECONDS: u32 = 10;
pub const DEFAULT_ANDROID_FETCH_TTL_SECONDS: u32 = 120;
pub const MAX_ANDROID_FETCH_TTL_SECONDS: u32 = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnFetchStartRequest {
    pub profile_id: String,
    pub config_json: String,
    pub ttl_seconds: u32,
}

impl VpnFetchStartRequest {
    pub fn valid(&self) -> bool {
        let profile = self.profile_id.trim();
        !profile.is_empty()
            && profile.len() <= 128
            && self.config_json.len() >= 2
            && self.config_json.len() <= MAX_VPN_CONFIG_BYTES
            && (MIN_ANDROID_FETCH_TTL_SECONDS..=MAX_ANDROID_FETCH_TTL_SECONDS)
                .contains(&self.ttl_seconds)
    }
}

/// Receipt from `NativeVpnRuntime.nativeFetchStart`. Custom `Debug` always
/// redacts `http_proxy_url` so ephemeral loopback credentials never enter logs.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VpnFetchStartReceipt {
    pub ok: bool,
    #[serde(default)]
    pub instance: Option<String>,
    #[serde(default)]
    pub http_proxy_url: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub error: Option<String>,
}

impl std::fmt::Debug for VpnFetchStartReceipt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VpnFetchStartReceipt")
            .field("ok", &self.ok)
            .field("instance", &self.instance)
            .field(
                "http_proxy_url",
                &self.http_proxy_url.as_ref().map(|_| "<redacted>"),
            )
            .field("port", &self.port)
            .field("error", &self.error)
            .finish()
    }
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VpnFetchStopRequest<'a> {
    pub instance: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VpnFetchStopReceipt {
    pub ok: bool,
    pub stopped: bool,
    pub was_running: bool,
    #[serde(default)]
    pub instance: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VpnProbeCommandRequest<'a> {
    pub method: &'a str,
    pub params_json: &'a str,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VpnControlRequest<'a> {
    pub request_json: &'a str,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct VpnControlResponse {
    pub response_json: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpn_start_request_validates_bounds_and_serializes_camel_case() {
        let req = VpnStartRequest {
            profile_id: "profile-1".into(),
            config_json: r#"{"route":{"final":{"type":"direct"}}}"#.into(),
            tun_mtu: 1500,
            tun_ipv4: DEFAULT_ANDROID_TUN_IPV4.into(),
            tun_ipv6: Some(DEFAULT_ANDROID_TUN_IPV6.into()),
            bypass_mode: "blacklist".into(),
            bypass_packages: vec!["com.example.app".into()],
            session_name: "ZNet Sink".into(),
            dns_hijack: Some(false),
            dns_disabled: false,
            reload_config: false,
            dns_servers: vec!["1.1.1.1".into()],
            http_proxy_port: Some(7890),
        };
        assert!(req.valid());
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""profileId":"profile-1""#));
        assert!(json.contains(r#""tunMtu":1500"#));
        assert!(json.contains(r#""tunIpv4":"172.19.0.1/30""#));
        assert!(json.contains(r#""bypassMode":"blacklist""#));
        assert!(json.contains(r#""dnsHijack":false"#));
        assert!(json.contains(r#""dnsServers":["1.1.1.1"]"#));
        assert!(json.contains(r#""httpProxyPort":7890"#));

        let mut all_mode = req.clone();
        all_mode.bypass_mode = "all".into();
        all_mode.bypass_packages = Vec::new();
        assert!(all_mode.valid());
        all_mode.bypass_packages = vec!["com.example.app".into()];
        assert!(!all_mode.valid());

        let mut whitelist_mode = req.clone();
        whitelist_mode.bypass_mode = "whitelist".into();
        whitelist_mode.bypass_packages = vec!["com.example.browser".into()];
        assert!(whitelist_mode.valid());
        whitelist_mode.bypass_packages = Vec::new();
        assert!(!whitelist_mode.valid());

        let mut bad_pkg = req.clone();
        bad_pkg.bypass_packages = vec!["invalid pkg".into()];
        assert!(!bad_pkg.valid());

        let mut bad = req.clone();
        bad.tun_mtu = 500;
        assert!(!bad.valid());
        let mut bad_mode = req.clone();
        bad_mode.bypass_mode = "invalid".into();
        assert!(!bad_mode.valid());
        let mut bad_dns = req.clone();
        bad_dns.dns_servers = vec!["not-an-ip".into()];
        assert!(!bad_dns.valid());
        let mut bad_port = req.clone();
        bad_port.http_proxy_port = Some(0);
        assert!(!bad_port.valid());
    }

    #[test]
    fn installed_apps_response_validates_deduplicates_and_sanitizes_icons() {
        let raw = r#"{
            "apps": [
                {"packageName": "com.android.chrome", "label": "Chrome", "isSystem": false, "iconDataUrl": "data:image/webp;base64,AAA"},
                {"packageName": "com.android.chrome", "label": "Duplicate", "isSystem": true, "iconDataUrl": null},
                {"packageName": "bad pkg", "label": "Bad", "isSystem": false, "iconDataUrl": null},
                {"packageName": "com.example.unsafe", "label": "  ", "isSystem": true, "iconDataUrl": "javascript:alert(1)"}
            ]
        }"#;
        let parsed: InstalledAppsResponse = serde_json::from_str(raw).unwrap();
        let validated = parsed.validated();
        assert_eq!(validated.len(), 2);
        assert_eq!(validated[0].package_name, "com.android.chrome");
        assert_eq!(validated[0].label, "Chrome");
        assert_eq!(
            validated[0].icon_data_url.as_deref(),
            Some("data:image/webp;base64,AAA")
        );
        assert_eq!(validated[1].package_name, "com.example.unsafe");
        assert_eq!(validated[1].label, "com.example.unsafe");
        assert!(validated[1].is_system);
        assert!(validated[1].icon_data_url.is_none());
    }

    #[test]
    fn kernel_probe_distinguishes_load_failure_from_unknown_bridge_result() {
        let parse = serde_json::from_str::<VpnCoreVersionReceipt>;
        assert!(parse(r#"{}"#).is_err());
        assert!(parse(r#"{"version":"0.0.3"}"#).is_err());
        assert!(!parse(r#"{"available":false}"#).unwrap().available);
        let unreadable = parse(r#"{"available":true}"#).unwrap();
        assert!(unreadable.available && unreadable.version.is_none());
        let loaded = parse(r#"{"available":true,"version":"0.0.3"}"#).unwrap();
        assert!(loaded.available);
        assert_eq!(loaded.version.as_deref(), Some("0.0.3"));
    }

    #[test]
    fn vpn_receipts_deserialize_camel_case_payloads() {
        let start: VpnStartReceipt = serde_json::from_str(
            r#"{"ok":true,"coreInstanceId":"inst-1","configRevision":"7","profileId":"p1","coreVersion":"0.0.3-dev.202612070823","managedHttpProxyPort":7890,"externalTunAttached":true,"protectedEgress":true,"dnsConfirmed":true,"networkGeneration":2}"#,
        )
        .unwrap();
        assert!(start.ok);
        assert_eq!(start.managed_http_proxy_port, Some(7890));
        assert!(start.external_tun_attached);

        let snap: VpnNativeSnapshot = serde_json::from_str(
            r#"{"bundledKernelAvailable":true,"coreVersion":"0.0.3-dev.202612070823","authorized":true,"tunnelEstablished":true,"systemProxySupported":true,"systemProxyAttached":true,"httpProxyPort":7890,"physicalNetworkAvailable":true,"proxyRunning":true,"externalTunAttached":true,"protectedEgress":true,"dnsConfirmed":true,"networkGeneration":3,"phase":"spawned","managedHttpProxyPort":7890,"coreInstanceId":"inst-1","profileId":"p1","configRevision":"7","platformCoreInstanceId":"inst-1","platformProfileId":"p1","platformConfigRevision":"7"}"#,
        )
        .unwrap();
        assert!(snap.bundled_kernel_available);
        assert!(snap.proxy_running);
        assert!(snap.tunnel_established);
        assert!(snap.system_proxy_supported);
        assert!(snap.system_proxy_attached);
        assert_eq!(snap.http_proxy_port, Some(7890));
        assert_eq!(snap.platform_core_instance_id.as_deref(), Some("inst-1"));

        let control: VpnControlResponse =
            serde_json::from_str(r#"{"responseJson":"{\"ok\":true}"}"#).unwrap();
        assert_eq!(control.response_json, r#"{"ok":true}"#);
    }

    #[test]
    fn vpn_probe_start_request_validates_bounds_and_serializes_camel_case() {
        let req = VpnProbeStartRequest {
            profile_id: "profile-probe".into(),
            config_json: r#"{"outbounds":[]}"#.into(),
        };
        assert!(req.valid());
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""profileId":"profile-probe""#));
        assert!(json.contains(r#""configJson":"#));

        let empty_profile = VpnProbeStartRequest {
            profile_id: "   ".into(),
            config_json: "{}".into(),
        };
        assert!(!empty_profile.valid());

        let cmd = VpnProbeCommandRequest {
            method: "diagnostics.probe_outbound",
            params_json: r#"{"target_tag":"hk"}"#,
        };
        let cmd_json = serde_json::to_string(&cmd).unwrap();
        assert!(cmd_json.contains(r#""method":"diagnostics.probe_outbound""#));
        assert!(cmd_json.contains(r#""paramsJson":"#));
    }
}
