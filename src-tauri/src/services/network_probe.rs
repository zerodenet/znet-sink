use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Emitter};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::default_network_probe_urls;

pub const HOST_NETWORK_CHANGED_EVENT: &str = "host-network:changed";

#[cfg(target_os = "windows")]
static HOST_NETWORK_MONITOR: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);

#[cfg(target_os = "windows")]
static LAST_HOST_NETWORK_EVENT_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub fn stop_host_network_monitor() {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::{
            Foundation::HANDLE, NetworkManagement::IpHelper::CancelMibChangeNotify2,
        };
        if let Ok(mut guard) = HOST_NETWORK_MONITOR.lock() {
            if let Some((handle, context)) = guard.take() {
                unsafe {
                    CancelMibChangeNotify2(handle as HANDLE);
                    drop(Box::from_raw(context as *mut AppHandle));
                }
            }
        }
    }
}

pub fn emit_host_network_changed(app_handle: &AppHandle, reason: &str) {
    let _ = app_handle.emit(
        HOST_NETWORK_CHANGED_EVENT,
        serde_json::json!({
            "reason": reason,
            "occurredAtUnixMs": crate::services::common::now_unix_ms(),
        }),
    );
}

/// Start a process-lifetime watcher for Windows IP-interface changes. Mobile
/// hotspot/ICS activation changes an interface, so the GUI can immediately
/// refresh its sharing diagnostics even when the proxy was enabled first.
pub fn start_host_network_monitor(app_handle: &AppHandle) -> AppResult<()> {
    start_host_network_monitor_platform(app_handle)
}

#[cfg(target_os = "windows")]
fn start_host_network_monitor_platform(app_handle: &AppHandle) -> AppResult<()> {
    use std::ffi::c_void;

    use windows_sys::Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE},
        NetworkManagement::IpHelper::{
            NotifyIpInterfaceChange, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
        },
        Networking::WinSock::AF_UNSPEC,
    };

    let mut guard = HOST_NETWORK_MONITOR
        .lock()
        .map_err(|_| AppError::internal("host network monitor lock poisoned"))?;
    if guard.is_some() {
        return Ok(());
    }

    unsafe extern "system" fn interface_changed(
        context: *const c_void,
        _row: *const MIB_IPINTERFACE_ROW,
        _notification_type: MIB_NOTIFICATION_TYPE,
    ) {
        use std::sync::atomic::Ordering;
        use tauri::Manager;

        if context.is_null() {
            return;
        }
        let app_handle = unsafe { &*(context as *const AppHandle) };
        if app_handle
            .try_state::<crate::state::app_state::AppState>()
            .is_some_and(|s| s.is_shutting_down())
        {
            return;
        }
        let now = crate::services::common::now_unix_ms();
        let previous = LAST_HOST_NETWORK_EVENT_MS.load(Ordering::Relaxed);
        if now.saturating_sub(previous) < 2_500 {
            return;
        }
        LAST_HOST_NETWORK_EVENT_MS.store(now, Ordering::Relaxed);
        emit_host_network_changed(app_handle, "ip_interface.changed");
    }

    let context = Box::into_raw(Box::new(app_handle.clone()));
    let mut notification_handle: HANDLE = std::ptr::null_mut();
    let status = unsafe {
        NotifyIpInterfaceChange(
            AF_UNSPEC,
            Some(interface_changed),
            context.cast(),
            false,
            &mut notification_handle,
        )
    };
    if status != ERROR_SUCCESS {
        unsafe { drop(Box::from_raw(context)) };
        return Err(AppError::internal(format!(
            "failed to watch Windows IP interface changes: error {status}"
        )));
    }

    *guard = Some((notification_handle as usize, context as usize));
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn start_host_network_monitor_platform(_app_handle: &AppHandle) -> AppResult<()> {
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProbeResult {
    pub ip: String,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub org: Option<String>,
    pub isp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_type: Option<String>,
}

// The provider observes the request's address. No IP, profile, subscription
// or device identifier is sent in the request, even when changing nodes.
const EXIT_URL: &str = "https://ident.me/json";

pub(crate) fn probe_managed_exit(
    manager: &znet_client_core::capability::Manager,
    route: super::proxy_config::RouteResolver,
) -> AppResult<NetworkProbeResult> {
    use znet_client_capabilities::network::{self, TargetAddressPolicy, Validators};
    let lease = znet_client_capabilities::host::network(
        manager,
        "builtin.network-probe",
        "network.get",
        1,
        32 * 1024,
        std::time::Duration::from_secs(8),
    )
    .map_err(|_| AppError::internal("出口检测不可用"))?;
    let response = network::get_conditional_in_batch_with_route_resolver_and_policy(
        &lease,
        EXIT_URL,
        "znet-sink-network-probe",
        32 * 1024,
        &[],
        &Validators::default(),
        TargetAddressPolicy::PublicDomainsAllowProxied,
        None,
        |url| {
            if url != EXIT_URL {
                return Err(AppError::internal("出口检测不允许重定向"));
            }
            match route(url)? {
                guarded @ network::HopRoute::GuardedProxy { .. } => Ok(guarded),
                network::HopRoute::Static(_) => Err(AppError::internal("出口检测需要受管代理")),
            }
        },
    )
    .map_err(|_| AppError::internal("出口检测请求失败"))?
    .take(&lease)
    .map_err(|_| AppError::internal("出口检测结果已失效"))?;
    if response.status != 200 {
        return Err(AppError::internal("出口检测服务不可用"));
    }
    parse_managed_exit(&response.body)
}

fn parse_managed_exit(body: &[u8]) -> AppResult<NetworkProbeResult> {
    let invalid = || AppError::internal("出口检测结果无效");
    let data: Value = serde_json::from_slice(body).map_err(|_| invalid())?;
    let ip = data["ip"]
        .as_str()
        .and_then(|s| s.parse::<std::net::IpAddr>().ok())
        .filter(|ip| znet_client_capabilities::network::is_public_ip(*ip))
        .ok_or_else(invalid)?;
    let text = |key: &str| {
        data[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .map(str::to_owned)
    };
    // An ISP registration alone does not prove residential service.
    let network_type = match data["type"].as_str() {
        Some("hosting" | "datacenter") => "hosting",
        Some("residential") => "residential",
        Some("mobile" | "wireless") => "mobile",
        Some("business" | "enterprise") => "business",
        Some("isp") => "isp",
        Some("education") => "education",
        Some("government") => "government",
        _ => "unknown",
    };
    Ok(NetworkProbeResult {
        ip: ip.to_string(),
        country: text("cc").filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic())),
        city: text("city"),
        region: None,
        org: text("aso"),
        isp: text("isp"),
        network_type: Some(network_type.to_owned()),
    })
}

/// Detect the host machine's current public network environment.
///
/// This GUI-side check never injects the managed kernel's local proxy address.
/// The HTTP client follows the host's system proxy and inherited proxy variables.
/// TUN routing may also intercept the request; this is not forced direct access.
pub fn probe_local_network(
    manager: &znet_client_core::capability::Manager,
    probe_urls: &[String],
) -> AppResult<NetworkProbeResult> {
    let probe_urls = if probe_urls.is_empty() {
        default_network_probe_urls()
    } else {
        probe_urls.to_vec()
    };

    try_probe_urls(manager, &probe_urls)
}

fn try_probe_urls(
    manager: &znet_client_core::capability::Manager,
    probe_urls: &[String],
) -> AppResult<NetworkProbeResult> {
    let lease = znet_client_capabilities::host::network(
        manager,
        "builtin.network-probe",
        "network.get",
        probe_urls.len().clamp(1, 32) as u32,
        1024 * 1024,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| AppError::internal(format!("network probe capability failed: {error}")))?;
    let mut failures = Vec::new();
    for (index, url) in probe_urls.iter().enumerate() {
        match fetch_probe_result(&lease, url) {
            Ok(result) => return Ok(result),
            Err(error) => failures.push(format!("探测 {}：{}", index + 1, error.message)),
        }
    }

    Err(AppError::internal(format!(
        "公网 IP 与位置检查失败（不代表网络完全不可用）：{}",
        failures.join("；")
    )))
}

fn fetch_probe_result(
    lease: &znet_client_core::capability::Lease,
    url: &str,
) -> AppResult<NetworkProbeResult> {
    let response = znet_client_capabilities::network::get_with_diagnostics(
        lease,
        url,
        "znet-sink-network-probe",
        256 * 1024,
        &[],
        std::time::Duration::from_secs(8),
    )
    .map_err(|error| AppError::internal(error.to_string()))?
    .take(lease)
    .map_err(|error| AppError::internal(format!("探测结果不可用：{error}")))?;
    if !(200..300).contains(&response.status) {
        return Err(AppError::internal(format!(
            "unexpected HTTP status {}",
            response.status
        )));
    }
    let body = String::from_utf8(response.body)
        .map_err(|_| AppError::internal("probe response is not UTF-8"))?;
    parse_probe_response(&body)
}

fn parse_probe_response(body: &str) -> AppResult<NetworkProbeResult> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| AppError::internal(format!("failed to parse JSON response: {error}")))?;

    let object = value
        .as_object()
        .ok_or_else(|| AppError::internal("probe response must be a JSON object"))?;

    let ip = first_string(object, &["query", "ip", "origin"])
        .map(normalize_ip)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::internal("probe response did not contain an IP field"))?;

    let org = first_string(object, &["org", "organization"]);
    let isp = first_string(object, &["isp"]).or_else(|| org.clone());

    Ok(NetworkProbeResult {
        ip,
        country: first_string(object, &["country", "country_name"]),
        region: first_string(object, &["regionName", "region", "region_name"]),
        city: first_string(object, &["city"]),
        org,
        isp,
        network_type: None,
    })
}

fn first_string(object: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        object.get(*key).and_then(|value| match value {
            Value::String(text) => {
                let trimmed = text.trim();
                (!trimmed.is_empty()).then_some(trimmed.to_string())
            }
            _ => None,
        })
    })
}

#[cfg(test)]
#[path = "network_probe/tests.rs"]
mod probe_tests;

fn normalize_ip(value: String) -> String {
    value
        .split(',')
        .next()
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::{parse_managed_exit, parse_probe_response};

    #[test]
    fn managed_exit_rejects_unconfirmed_routes_before_sending() {
        use std::sync::Arc;
        use znet_client_capabilities::network::{HopRoute, Route};
        let manager = znet_client_core::capability::Manager::default();
        let route = Arc::new(|url: &str| {
            assert_eq!(url, super::EXIT_URL);
            Ok(HopRoute::Static(Route::Direct))
        });
        assert!(super::probe_managed_exit(&manager, route).is_err());
    }

    #[test]
    fn managed_exit_only_reports_declared_attributes_and_valid_public_ips() {
        let sample = parse_managed_exit(
            br#"{"ip":"2606:4700:4700::1111","cc":"US","aso":"Example","type":"hosting"}"#,
        )
        .unwrap();
        assert_eq!(sample.org.as_deref(), Some("Example"));
        assert_eq!(sample.network_type.as_deref(), Some("hosting"));
        for kind in ["isp", "residential", "mobile", "business", "unknown"] {
            let body = serde_json::json!({"ip":"1.1.1.1", "type": kind}).to_string();
            let sample = parse_managed_exit(body.as_bytes()).unwrap();
            assert_eq!(sample.network_type.as_deref(), Some(kind));
        }
        let missing = parse_managed_exit(br#"{"ip":"1.1.1.1"}"#).unwrap();
        assert_eq!(missing.network_type.as_deref(), Some("unknown"));
        for ip in ["127.0.0.1", "198.18.0.1", "::1", "not an IP"] {
            let body = serde_json::json!({"ip": ip}).to_string();
            assert!(parse_managed_exit(body.as_bytes()).is_err());
        }
    }

    #[test]
    fn parse_ip_api_shape() {
        let result = parse_probe_response(
            r#"{
                "query":"1.2.3.4",
                "country":"Japan",
                "regionName":"Tokyo",
                "city":"Tokyo",
                "org":"Example Org",
                "isp":"Example ISP"
            }"#,
        )
        .unwrap();

        assert_eq!(result.ip, "1.2.3.4");
        assert_eq!(result.country.as_deref(), Some("Japan"));
        assert_eq!(result.region.as_deref(), Some("Tokyo"));
        assert_eq!(result.isp.as_deref(), Some("Example ISP"));
    }

    #[test]
    fn parse_ipinfo_shape() {
        let result = parse_probe_response(
            r#"{
                "ip":"5.6.7.8",
                "country":"US",
                "region":"California",
                "city":"San Jose",
                "org":"Example ASN"
            }"#,
        )
        .unwrap();

        assert_eq!(result.ip, "5.6.7.8");
        assert_eq!(result.region.as_deref(), Some("California"));
        assert_eq!(result.org.as_deref(), Some("Example ASN"));
        assert_eq!(result.isp.as_deref(), Some("Example ASN"));
    }

    #[test]
    fn parse_httpbin_shape() {
        let result = parse_probe_response(r#"{"origin":"9.9.9.9, 10.10.10.10"}"#).unwrap();

        assert_eq!(result.ip, "9.9.9.9");
        assert!(result.country.is_none());
    }
}
