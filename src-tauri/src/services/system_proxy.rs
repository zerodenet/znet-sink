mod cache;
mod owned_cleanup;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod unsupported;
pub(crate) use owned_cleanup::clear_matching;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use unsupported::{
    capture_backup_platform, http_proxy_for_url_platform, local_bypass_configured_platform,
    restore_platform, set_proxy_platform, status_platform,
};
static STATUS_CACHE: cache::StatusCache<SystemProxyStatus> = cache::StatusCache::new();

#[cfg(any(target_os = "macos", test))]
#[path = "system_proxy_macos_bypass.rs"]
mod macos_bypass;

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
use crate::services::common;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::errors::{AppError, AppResult};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyStatus {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub socks_enabled: bool,
    #[serde(default)]
    pub socks_host: String,
    #[serde(default)]
    pub socks_port: u16,
}

/// Snapshot taken before an enable transaction, retained for failure rollback.
/// Normal disable, quit and crash recovery clear the client's endpoint instead
/// of reinstating this historical state.
///
/// Windows keeps the original `ProxyServer` string verbatim because it may
/// contain a protocol map with different endpoints. The other optional
/// Windows fields use `None` to mean the registry value was absent before the
/// GUI touched the system and therefore must be absent again after restore.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyBackup {
    /// Whether the OS proxy was enabled before the GUI touched it.
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub socks_enabled: bool,
    #[serde(default)]
    pub socks_host: String,
    #[serde(default)]
    pub socks_port: u16,
    /// Windows `ProxyServer`, preserved verbatim for lossless restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_server: Option<String>,
    /// Windows `ProxyOverride` (bypass list), e.g. `<local>;192.168.*`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_bypass: Option<String>,
    /// Windows `AutoConfigURL` (PAC script), if configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_config_url: Option<String>,
    /// Original bypass entries per macOS network service, including empty lists.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub macos_bypass: std::collections::BTreeMap<String, Vec<String>>,
    /// Raw GSettings values from before enabling the Linux desktop proxy.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub linux_settings: std::collections::BTreeMap<String, String>,
}

pub fn enable(host: &str, port: u16) -> AppResult<SystemProxyStatus> {
    enable_with_bypass(
        host,
        port,
        &crate::models::app_config::default_proxy_bypass(),
    )
}

pub fn enable_with_bypass(
    host: &str,
    port: u16,
    bypass: &[String],
) -> AppResult<SystemProxyStatus> {
    let host = strip_ipv6_brackets(host);
    if host.is_empty() {
        return Err(AppError::invalid_argument("proxy host must not be empty"));
    }
    if port == 0 {
        return Err(AppError::invalid_argument("proxy port must not be zero"));
    }

    let socks_enabled = supports_socks5(host, port);
    mutate_proxy(|| set_proxy_platform(host, port, true, socks_enabled, bypass))?;

    Ok(SystemProxyStatus {
        enabled: true,
        host: host.to_string(),
        port,
        socks_enabled,
        socks_host: if socks_enabled {
            host.to_string()
        } else {
            String::new()
        },
        socks_port: if socks_enabled { port } else { 0 },
    })
}

/// Clear the system proxy. Call through the ownership guard so another
/// application's externally changed proxy is not cleared.
pub fn disable() -> AppResult<SystemProxyStatus> {
    mutate_proxy(|| set_proxy_platform("", 0, false, false, &[]))?;

    Ok(SystemProxyStatus {
        enabled: false,
        host: String::new(),
        port: 0,
        socks_enabled: false,
        socks_host: String::new(),
        socks_port: 0,
    })
}

pub fn status() -> AppResult<SystemProxyStatus> {
    STATUS_CACHE.get(false, status_platform)
}

/// Guard/mutation decisions always inspect the OS, including external changes.
pub fn status_fresh() -> AppResult<SystemProxyStatus> {
    STATUS_CACHE.get(true, status_platform)
}

pub async fn status_async() -> AppResult<SystemProxyStatus> {
    tauri::async_runtime::spawn_blocking(status)
        .await
        .map_err(|error| AppError::internal(format!("system proxy query worker: {error}")))?
}

fn mutate_proxy<T>(operation: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    STATUS_CACHE.invalidate();
    let result = operation();
    // Even failed OS commands may have partially changed settings.
    STATUS_CACHE.invalidate();
    result
}

/// Whether the current platform exposes and has the managed local-network
/// bypass protection. `None` means the platform backend cannot inspect it.
pub fn local_bypass_configured() -> Option<bool> {
    local_bypass_configured_platform()
}

/// Read the current OS proxy settings into a [`ProxyBackup`] so they can be
/// restored later. Must be called *before* overwriting anything.
pub fn capture_backup() -> AppResult<ProxyBackup> {
    capture_backup_platform()
}

/// Restore the OS proxy settings from a [`ProxyBackup`] — the inverse of
/// [`capture_backup`]. Used only to roll back a failed proxy mutation.
pub fn restore(backup: &ProxyBackup) -> AppResult<()> {
    mutate_proxy(|| restore_platform(backup))
}

/// Resolve an explicit HTTP(S) system proxy URL matching `target_url`'s scheme
/// (`http` or `https`) while respecting both `NO_PROXY`/`no_proxy` and OS-level
/// bypass rules. Never returns a SOCKS-only proxy or falls back from `https` to
/// an `http`-only endpoint.
pub(crate) fn http_proxy_for_url(target_url: &str) -> Option<String> {
    http_proxy_for_url_with_env(target_url, |key| std::env::var(key).ok())
}

fn http_proxy_for_url_with_env(
    target_url: &str,
    env_lookup: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let target = parse_http_target_url(target_url)?;
    if url_matches_no_proxy_env(&target, &env_lookup) {
        return None;
    }
    http_proxy_for_url_platform(&target)
}

pub(crate) fn parse_http_target_url(target_url: &str) -> Option<reqwest::Url> {
    let parsed = reqwest::Url::parse(target_url).ok()?;
    if !matches!(
        parsed.scheme().to_ascii_lowercase().as_str(),
        "http" | "https"
    ) || parsed.host_str().is_none()
    {
        return None;
    }
    Some(parsed)
}

pub(crate) fn strip_ipv6_brackets(host: &str) -> &str {
    let trimmed = host.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if inner.parse::<std::net::Ipv6Addr>().is_ok() {
            return inner;
        }
    }
    trimmed
}

pub(crate) fn format_host_port(host: &str, port: u16) -> String {
    let trimmed = strip_ipv6_brackets(host);
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

pub(crate) fn format_proxy_url(scheme: &str, host: &str, port: u16) -> String {
    format!("{scheme}://{}", format_host_port(host, port))
}

pub(crate) fn format_http_proxy_url(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        if let Ok(mut parsed) = reqwest::Url::parse(trimmed) {
            if parsed.port().is_none() {
                let _ = parsed.set_port(Some(port));
            }
            return parsed.to_string().trim_end_matches('/').to_string();
        }
    }
    format_proxy_url("http", trimmed, port)
}

pub(crate) fn plugin_network_proxy_url(
    state: &crate::state::app_state::AppState,
) -> Option<String> {
    // An absent HTTP listener (including a SOCKS-only profile) is not
    // permission to route plugin requests through a configured or stale port.
    #[cfg(not(target_os = "android"))]
    let endpoint = state.runtime_host().running_http_proxy_endpoint();
    #[cfg(target_os = "android")]
    let endpoint = crate::mobile_host::android_vpn::owned_managed_http_proxy().and_then(|proxy| {
        match proxy.endpoint {
            crate::runtime_host::LocalHttpProxyEndpoint::Http { host, port } => Some((host, port)),
            _ => None,
        }
    });
    endpoint.and_then(|(host, port)| {
        normalize_concrete_http_proxy_url(&format_http_proxy_url(&host, port))
    })
}

pub(crate) fn normalize_concrete_http_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let parsed = reqwest::Url::parse(&candidate).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || parsed.port() == Some(0)
    {
        return None;
    }
    Some(parsed.to_string().trim_end_matches('/').to_string())
}

fn ip_in_cidr(ip: std::net::IpAddr, cidr: &str) -> bool {
    let Some((net_str, prefix_str)) = cidr.split_once('/') else {
        return false;
    };
    let Ok(net_ip) = net_str.trim().parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix_str.trim().parse::<u32>() else {
        return false;
    };
    match (ip, net_ip) {
        (std::net::IpAddr::V4(addr), std::net::IpAddr::V4(net)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(addr) & mask) == (u32::from(net) & mask)
        }
        (std::net::IpAddr::V6(addr), std::net::IpAddr::V6(net)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(addr) & mask) == (u128::from(net) & mask)
        }
        _ => false,
    }
}

fn ipv4_wildcard_to_cidr(pattern: &str) -> Option<String> {
    let prefix = pattern.strip_suffix(".*")?;
    let parts: Vec<&str> = prefix.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut octets = [0u8; 4];
    for (index, part) in parts.iter().enumerate() {
        octets[index] = part.parse::<u8>().ok()?;
    }
    Some(format!(
        "{}/{}",
        std::net::Ipv4Addr::from(octets),
        parts.len() * 8
    ))
}

fn split_bypass_host_port(entry: &str) -> (&str, Option<u16>) {
    if let Some(rest) = entry.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|value| value.parse::<u16>().ok());
            return (host, port);
        }
    }
    if let Some((host, port_str)) = entry.rsplit_once(':') {
        if !host.contains(':') {
            if let Ok(port) = port_str.parse::<u16>() {
                return (host, Some(port));
            }
        }
    }
    (entry, None)
}

pub(crate) fn url_matches_bypass_entry(target: &reqwest::Url, raw_entry: &str) -> bool {
    let entry = raw_entry.trim();
    if entry.is_empty() {
        return false;
    }
    if entry == "*" {
        return true;
    }
    let Some(raw_host) = target.host_str() else {
        return false;
    };
    let target_host = raw_host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    let target_port = target.port_or_known_default();
    let target_ip = target_host.parse::<std::net::IpAddr>().ok();

    if entry.eq_ignore_ascii_case("<local>") {
        if target_host == "localhost" {
            return true;
        }
        if let Some(ip) = target_ip {
            return ip.is_loopback();
        }
        return !target_host.contains('.');
    }
    if entry.contains('/') {
        return target_ip.is_some_and(|ip| ip_in_cidr(ip, entry));
    }
    if let Some(cidr) = ipv4_wildcard_to_cidr(entry) {
        return target_ip.is_some_and(|ip| ip_in_cidr(ip, &cidr));
    }
    let (entry_host_raw, entry_port) = split_bypass_host_port(entry);
    if let Some(expected_port) = entry_port {
        if target_port != Some(expected_port) {
            return false;
        }
    }
    let entry_host = entry_host_raw
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if entry_host.is_empty() {
        return false;
    }
    if let Some(suffix) = entry_host.strip_prefix("*.") {
        return !suffix.is_empty() && target_host.ends_with(&format!(".{suffix}"));
    }
    if let Some(suffix) = entry_host.strip_prefix('.') {
        return !suffix.is_empty() && (target_host == suffix || target_host.ends_with(&entry_host));
    }
    if let (Some(t_ip), Ok(e_ip)) = (target_ip, entry_host.parse::<std::net::IpAddr>()) {
        return t_ip == e_ip;
    }
    target_host == entry_host || target_host.ends_with(&format!(".{entry_host}"))
}

pub(crate) fn url_matches_no_proxy_env(
    target: &reqwest::Url,
    env_lookup: &(impl Fn(&str) -> Option<String> + ?Sized),
) -> bool {
    for key in ["NO_PROXY", "no_proxy"] {
        let Some(raw_list) = env_lookup(key) else {
            continue;
        };
        if raw_list
            .split(',')
            .any(|entry| url_matches_bypass_entry(target, entry))
        {
            return true;
        }
    }
    false
}

fn supports_socks5(host: &str, port: u16) -> bool {
    let host = strip_ipv6_brackets(host);
    let timeout = Duration::from_millis(250);
    let Ok(addresses) = (host, port).to_socket_addrs() else {
        return false;
    };
    for address in addresses {
        let Ok(mut stream) = TcpStream::connect_timeout(&address, timeout) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        if stream.write_all(&[0x05, 0x01, 0x00]).is_err() {
            continue;
        }
        let mut response = [0u8; 2];
        if stream.read_exact(&mut response).is_ok() && response == [0x05, 0x00] {
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "windows", test))]
fn windows_proxy_server(host: &str, port: u16) -> String {
    format_host_port(host, port)
}

#[cfg(any(target_os = "windows", test))]
fn windows_restore_server(backup: &ProxyBackup) -> Option<String> {
    if let Some(server) = backup
        .raw_server
        .as_deref()
        .map(str::trim)
        .filter(|server| !server.is_empty())
    {
        return Some(server.to_string());
    }
    if backup.host.is_empty() {
        return None;
    }
    if backup.socks_enabled {
        let http = format_host_port(&backup.host, backup.port);
        let socks = format_host_port(&backup.socks_host, backup.socks_port);
        Some(format!("http={http};https={http};socks={socks}"))
    } else {
        Some(windows_proxy_server(&backup.host, backup.port))
    }
}

#[cfg(any(target_os = "windows", test))]
fn windows_proxy_override_value(bypass: &[String]) -> AppResult<String> {
    let value = bypass.join(";");
    let max_len = crate::services::bypass::MAX_WINDOWS_PROXY_OVERRIDE_LEN;
    if value.len() > max_len {
        return Err(AppError::invalid_argument(format!(
            "Windows 系统代理绕过列表展开后共 {} 字符，超过 WinINET 上限（{} 字符），已取消写入以避免系统代理配置被清空",
            value.len(),
            max_len
        )));
    }
    Ok(value)
}

#[cfg(any(target_os = "windows", test))]
fn windows_bypass_equal(actual: Option<&str>, expected: &[String]) -> bool {
    let entries = |value: &str| -> std::collections::BTreeSet<String> {
        value
            .split(';')
            .map(|item| item.trim().to_ascii_lowercase())
            .filter(|item| !item.is_empty())
            .collect()
    };
    entries(actual.unwrap_or_default()) == entries(&expected.join(";"))
}

#[cfg(any(target_os = "linux", test))]
fn linux_bypass_values(bypass: &[String]) -> AppResult<Vec<String>> {
    let mut values = Vec::new();
    for entry in bypass {
        let value = entry.trim();
        if value.eq_ignore_ascii_case("<local>") {
            // GNOME has no Windows-style "all unqualified names" token.
            // The default list also includes localhost explicitly.
            continue;
        }
        let value = value
            .strip_prefix('[')
            .and_then(|inner| inner.strip_suffix(']'))
            .unwrap_or(value);
        let converted = if let Some(prefix) = value.strip_suffix(".*") {
            let parts: Vec<_> = prefix.split('.').collect();
            if parts.is_empty() || parts.len() > 3 {
                return Err(AppError::invalid_argument(format!(
                    "Linux proxy cannot represent bypass pattern: {value}"
                )));
            }
            let octets: Vec<u8> = parts
                .iter()
                .map(|part| part.parse::<u8>())
                .collect::<Result<_, _>>()
                .map_err(|_| {
                    AppError::invalid_argument(format!(
                        "Linux proxy cannot represent bypass pattern: {value}"
                    ))
                })?;
            let mut address = [0u8; 4];
            address[..octets.len()].copy_from_slice(&octets);
            format!("{}/{}", std::net::Ipv4Addr::from(address), octets.len() * 8)
        } else if value.contains('*') && !value.starts_with("*.") {
            return Err(AppError::invalid_argument(format!(
                "Linux proxy cannot represent bypass pattern: {value}"
            )));
        } else {
            value.to_string()
        };
        if !values
            .iter()
            .any(|item: &String| item.eq_ignore_ascii_case(&converted))
        {
            values.push(converted);
        }
    }
    Ok(values)
}

#[cfg(any(target_os = "linux", test))]
fn linux_bypass_literal(values: &[String]) -> String {
    // GVariant accepts JSON-style double-quoted strings when the schema
    // supplies the array-of-strings type, including the empty array.
    serde_json::to_string(values).expect("string list serialization cannot fail")
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_bypass_literal(raw: &str) -> AppResult<Vec<String>> {
    let raw = raw.trim().strip_prefix("@as ").unwrap_or(raw.trim());
    let body = raw
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .ok_or_else(|| AppError::internal("invalid GNOME proxy ignore-hosts value"))?;
    let mut chars = body.chars().peekable();
    let mut values = Vec::new();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let Some(quote @ ('\'' | '"')) = chars.next() else {
            if values.is_empty() && body.trim().is_empty() {
                return Ok(values);
            }
            return Err(AppError::internal("invalid GNOME proxy ignore-hosts value"));
        };
        let mut value = String::new();
        loop {
            match chars.next() {
                Some(c) if c == quote => break,
                Some('\\') => match chars.next() {
                    Some('n') => value.push('\n'),
                    Some('r') => value.push('\r'),
                    Some('t') => value.push('\t'),
                    Some(c) => value.push(c),
                    None => {
                        return Err(AppError::internal(
                            "invalid GNOME proxy ignore-hosts escape",
                        ))
                    }
                },
                Some(c) => value.push(c),
                None => {
                    return Err(AppError::internal(
                        "unterminated GNOME proxy ignore-hosts value",
                    ))
                }
            }
        }
        values.push(value);
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        match chars.next() {
            None => return Ok(values),
            Some(',') => {
                if chars.peek().is_none() {
                    return Err(AppError::internal("invalid GNOME proxy ignore-hosts value"));
                }
            }
            _ => return Err(AppError::internal("invalid GNOME proxy ignore-hosts value")),
        }
    }
}

// ── macOS ──

#[cfg(target_os = "macos")]
fn set_proxy_platform(
    host: &str,
    port: u16,
    enable: bool,
    socks_enabled: bool,
    bypass: &[String],
) -> AppResult<()> {
    let services = active_network_services()?;
    if services.is_empty() {
        return Err(AppError::internal(
            "no active network service found; cannot configure system proxy",
        ));
    }

    let web_proxy = enable.then_some((host, port));
    let socks_proxy = (enable && socks_enabled).then_some((host, port));
    let mut commands = macos_proxy_commands(&services, web_proxy, socks_proxy);
    if enable {
        let bypass: Vec<_> = bypass
            .iter()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("<local>"))
            .map(|value| value.trim_matches(['[', ']']).to_string())
            .filter(|value| !value.is_empty())
            .collect();
        for service in &services {
            commands.push(macos_bypass::command(service, &bypass));
        }
    }
    run_networksetup_commands(&commands)
}

#[cfg(target_os = "macos")]
fn status_platform() -> AppResult<SystemProxyStatus> {
    for service in active_network_services()? {
        let web = run_networksetup_output(&["-getwebproxy", &service])?;
        let primary = if web.contains("Enabled: Yes") {
            web
        } else {
            run_networksetup_output(&["-getsecurewebproxy", &service])?
        };
        let socks = run_networksetup_output(&["-getsocksfirewallproxy", &service])?;
        let socks_enabled = socks.contains("Enabled: Yes");
        let output = if primary.contains("Enabled: Yes") {
            Some(primary.as_str())
        } else if socks_enabled {
            Some(socks.as_str())
        } else {
            None
        };
        if let Some(output) = output {
            return Ok(SystemProxyStatus {
                enabled: true,
                host: extract_prop(output, "Server:").unwrap_or("").to_string(),
                port: extract_prop(output, "Port:")
                    .and_then(|p| p.parse().ok())
                    .unwrap_or(0),
                socks_enabled,
                socks_host: extract_prop(&socks, "Server:").unwrap_or("").to_string(),
                socks_port: extract_prop(&socks, "Port:")
                    .and_then(|p| p.parse().ok())
                    .unwrap_or(0),
            });
        }
    }
    Ok(SystemProxyStatus {
        enabled: false,
        host: String::new(),
        port: 0,
        socks_enabled: false,
        socks_host: String::new(),
        socks_port: 0,
    })
}

#[cfg(target_os = "macos")]
fn capture_backup_platform() -> AppResult<ProxyBackup> {
    let status = status_platform()?;
    let mut backup = ProxyBackup {
        enabled: status.enabled,
        host: status.host.clone(),
        port: status.port,
        socks_enabled: status.socks_enabled,
        socks_host: status.socks_host,
        socks_port: status.socks_port,
        raw_server: None,
        override_bypass: None,
        auto_config_url: None,
        macos_bypass: Default::default(),
        linux_settings: Default::default(),
    };
    macos_bypass::capture_missing(&mut backup)?;
    Ok(backup)
}

#[cfg(target_os = "macos")]
fn restore_platform(backup: &ProxyBackup) -> AppResult<()> {
    let services = active_network_services()?;
    let web = (backup.enabled && !backup.host.is_empty() && backup.port > 0)
        .then_some((backup.host.as_str(), backup.port));
    let socks = (backup.enabled
        && backup.socks_enabled
        && !backup.socks_host.is_empty()
        && backup.socks_port > 0)
        .then_some((backup.socks_host.as_str(), backup.socks_port));
    let mut commands = macos_proxy_commands(&services, web, socks);
    for service in &services {
        if let Some(bypass) = backup.macos_bypass.get(service) {
            commands.push(macos_bypass::command(service, bypass));
        }
    }
    run_networksetup_commands(&commands)
}

#[cfg(target_os = "macos")]
fn local_bypass_configured_platform() -> Option<bool> {
    None
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_http_proxy_output(output: &str) -> Option<String> {
    if extract_prop(output, "Enabled:") != Some("Yes") {
        return None;
    }
    let server = extract_prop(output, "Server:")?.trim();
    if server.is_empty() {
        return None;
    }
    let port = extract_prop(output, "Port:")?.parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    normalize_concrete_http_proxy_url(&format_http_proxy_url(server, port))
}

#[cfg(any(target_os = "macos", test))]
fn resolve_macos_service_http_proxy(
    target: &reqwest::Url,
    bypass_output: &str,
    web_proxy_output: Option<&str>,
    secure_web_proxy_output: Option<&str>,
) -> Option<String> {
    let bypass_domains = macos_bypass::parse(bypass_output);
    if bypass_domains
        .iter()
        .any(|entry| url_matches_bypass_entry(target, entry))
    {
        return None;
    }
    match target.scheme().to_ascii_lowercase().as_str() {
        "http" => web_proxy_output.and_then(parse_macos_http_proxy_output),
        "https" => secure_web_proxy_output.and_then(parse_macos_http_proxy_output),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn http_proxy_for_url_platform(target: &reqwest::Url) -> Option<String> {
    let scheme = target.scheme().to_ascii_lowercase();
    for service in active_network_services().ok()? {
        let bypass =
            run_networksetup_output(&["-getproxybypassdomains", &service]).unwrap_or_default();
        let (web, secure) = match scheme.as_str() {
            "http" => (
                run_networksetup_output(&["-getwebproxy", &service]).ok(),
                None,
            ),
            "https" => (
                None,
                run_networksetup_output(&["-getsecurewebproxy", &service]).ok(),
            ),
            _ => return None,
        };
        if let Some(proxy) =
            resolve_macos_service_http_proxy(target, &bypass, web.as_deref(), secure.as_deref())
        {
            return Some(proxy);
        }
    }
    None
}

#[cfg(any(target_os = "macos", test))]
fn parse_network_services(output: &str) -> Vec<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with("An asterisk (*) denotes")
                && !line.starts_with('*')
        })
        .map(str::to_string)
        .collect()
}

#[cfg(target_os = "macos")]
fn active_network_services() -> AppResult<Vec<String>> {
    // Proxy commands accept network-service names, not hardware-port names.
    // Those usually match (for example "Wi-Fi") but users can rename a
    // service, so deriving them from `-listallhardwareports` is incorrect.
    let output = common::background_command("networksetup")
        .args(["-listallnetworkservices"])
        .output()
        .map_err(|e| AppError::internal(format!("failed to run networksetup: {e}")))?;

    if !output.status.success() {
        return Err(networksetup_failure(&output));
    }

    Ok(parse_network_services(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

#[cfg(any(target_os = "macos", test))]
fn macos_proxy_commands(
    services: &[String],
    web_proxy: Option<(&str, u16)>,
    socks_proxy: Option<(&str, u16)>,
) -> Vec<Vec<String>> {
    let mut commands = Vec::with_capacity(services.len() * 3);
    for service in services {
        if let Some((host, port)) = web_proxy {
            let port = port.to_string();
            commands.push(vec![
                "-setwebproxy".to_string(),
                service.clone(),
                host.to_string(),
                port.clone(),
            ]);
            commands.push(vec![
                "-setsecurewebproxy".to_string(),
                service.clone(),
                host.to_string(),
                port,
            ]);
        } else {
            commands.push(vec![
                "-setwebproxystate".to_string(),
                service.clone(),
                "off".to_string(),
            ]);
            commands.push(vec![
                "-setsecurewebproxystate".to_string(),
                service.clone(),
                "off".to_string(),
            ]);
        }

        if let Some((host, port)) = socks_proxy {
            commands.push(vec![
                "-setsocksfirewallproxy".to_string(),
                service.clone(),
                host.to_string(),
                port.to_string(),
            ]);
        } else {
            commands.push(vec![
                "-setsocksfirewallproxystate".to_string(),
                service.clone(),
                "off".to_string(),
            ]);
        }
    }
    commands
}

#[cfg(target_os = "macos")]
fn networksetup_failure(output: &std::process::Output) -> AppError {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else if !stdout.trim().is_empty() {
        stdout.trim()
    } else {
        "no diagnostic output"
    };
    AppError::internal(format!(
        "networksetup failed (status {}): {detail}",
        output.status
    ))
}

#[cfg(any(target_os = "macos", test))]
fn networksetup_requires_admin(stdout: &[u8], stderr: &[u8]) -> bool {
    let diagnostics = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    )
    .to_ascii_lowercase();
    diagnostics.contains("requires admin privileges")
        || diagnostics.contains("administrator privileges")
        || diagnostics.contains("not authorized")
}

#[cfg(target_os = "macos")]
fn run_networksetup_elevated(commands: &[Vec<String>]) -> AppResult<()> {
    super::macos_privilege::run_networksetup_commands(commands)
}

#[cfg(target_os = "macos")]
fn run_networksetup_commands(commands: &[Vec<String>]) -> AppResult<()> {
    // After the first authorization, avoid knowingly issuing a command that
    // must fail as the desktop user. Send the complete transaction through
    // the already-authorized, process-lifetime helper instead.
    if super::macos_privilege::has_authorized_helper() {
        return run_networksetup_elevated(commands);
    }

    for (index, arguments) in commands.iter().enumerate() {
        let output = common::background_command("networksetup")
            .args(arguments)
            .output()
            .map_err(|e| AppError::internal(format!("failed to run networksetup: {e}")))?;

        if output.status.success() {
            continue;
        }
        if networksetup_requires_admin(&output.stdout, &output.stderr) {
            return run_networksetup_elevated(&commands[index..]);
        }
        return Err(networksetup_failure(&output));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn run_networksetup_output(args: &[&str]) -> AppResult<String> {
    let output = common::background_command("networksetup")
        .args(args)
        .output()
        .map_err(|e| AppError::internal(format!("failed to run networksetup: {e}")))?;

    if !output.status.success() {
        return Err(networksetup_failure(&output));
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[cfg(any(target_os = "macos", test))]
fn extract_prop<'a>(output: &'a str, key: &str) -> Option<&'a str> {
    output
        .lines()
        .find(|line| line.trim().starts_with(key))
        .and_then(|line| line.trim().strip_prefix(key))
        .map(|v| v.trim())
}

// ── Windows ──

#[cfg(target_os = "windows")]
const INTERNET_SETTINGS_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";

#[cfg(target_os = "windows")]
fn set_proxy_platform(
    host: &str,
    port: u16,
    enable: bool,
    _socks_enabled: bool,
    bypass: &[String],
) -> AppResult<()> {
    if enable {
        let override_value = if bypass.is_empty() {
            None
        } else {
            Some(windows_proxy_override_value(bypass)?)
        };

        // Windows Settings exposes one manual proxy endpoint. A protocol map
        // such as `http=...;https=...;socks=...` is only partially supported
        // by consumers and is not round-trippable through the Settings UI.
        write_internet_setting_sz("ProxyServer", &windows_proxy_server(host, port))?;

        // Never send loopback or LAN traffic back into the local mixed
        // listener. This also protects adapters that appear after Wi-Fi is
        // enabled while the application proxy is already active.
        if let Some(override_value) = override_value {
            write_internet_setting_sz("ProxyOverride", &override_value)?;
        } else {
            delete_internet_setting("ProxyOverride");
        }

        // A PAC script can take precedence over the manual proxy for some
        // clients. The guard has already backed it up, so remove it while our
        // proxy is active. The backup is used only for a failed enable rollback.
        delete_internet_setting("AutoConfigURL");

        // Enable last so Windows never observes the old server with the new
        // enabled state during the registry update.
        write_internet_setting_dword("ProxyEnable", 1)?;
    } else {
        write_internet_setting_dword("ProxyEnable", 0)?;
    }

    notify_settings_changed();
    if enable {
        let actual = status_platform()?;
        if !actual.enabled
            || actual.host != host
            || actual.port != port
            || !bypass_matches(bypass)?
            || query_internet_setting("AutoConfigURL").is_some()
        {
            return Err(AppError::internal(
                "Windows proxy settings did not match after setting them",
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn status_platform() -> AppResult<SystemProxyStatus> {
    let enabled = query_internet_setting("ProxyEnable")
        .map(|v| v.trim() == "0x1")
        .unwrap_or(false);

    if enabled {
        let server = query_internet_setting("ProxyServer").unwrap_or_default();
        let (host, port) = parse_server(&server);
        let (socks_host, socks_port) = parse_named_server(&server, "socks");
        Ok(SystemProxyStatus {
            enabled: true,
            host,
            port,
            socks_enabled: server.to_ascii_lowercase().contains("socks="),
            socks_host,
            socks_port,
        })
    } else {
        Ok(SystemProxyStatus {
            enabled: false,
            host: String::new(),
            port: 0,
            socks_enabled: false,
            socks_host: String::new(),
            socks_port: 0,
        })
    }
}

#[cfg(target_os = "windows")]
fn capture_backup_platform() -> AppResult<ProxyBackup> {
    let enabled = query_internet_setting("ProxyEnable")
        .map(|v| v.trim() == "0x1")
        .unwrap_or(false);
    let server = query_internet_setting("ProxyServer").unwrap_or_default();
    let (host, port) = parse_server(&server);
    let (socks_host, socks_port) = parse_named_server(&server, "socks");
    Ok(ProxyBackup {
        enabled,
        host,
        port,
        socks_enabled: !socks_host.is_empty(),
        socks_host,
        socks_port,
        raw_server: (!server.trim().is_empty()).then_some(server),
        override_bypass: query_internet_setting("ProxyOverride"),
        auto_config_url: query_internet_setting("AutoConfigURL"),
        macos_bypass: Default::default(),
        linux_settings: Default::default(),
    })
}

#[cfg(target_os = "windows")]
fn restore_platform(backup: &ProxyBackup) -> AppResult<()> {
    // Restore values before ProxyEnable so clients cannot briefly use a stale
    // server while the original state is being reconstructed.
    if let Some(server) = windows_restore_server(backup) {
        write_internet_setting_sz("ProxyServer", &server)?;
    } else {
        delete_internet_setting("ProxyServer");
    }

    if let Some(bypass) = &backup.override_bypass {
        write_internet_setting_sz("ProxyOverride", bypass)?;
    } else {
        delete_internet_setting("ProxyOverride");
    }

    if let Some(url) = &backup.auto_config_url {
        write_internet_setting_sz("AutoConfigURL", url)?;
    } else {
        delete_internet_setting("AutoConfigURL");
    }

    write_internet_setting_dword("ProxyEnable", if backup.enabled { 1 } else { 0 })?;
    notify_settings_changed();
    if status_platform()?.enabled != backup.enabled
        || query_internet_setting("ProxyServer") != windows_restore_server(backup)
        || query_internet_setting("ProxyOverride") != backup.override_bypass
        || query_internet_setting("AutoConfigURL") != backup.auto_config_url
    {
        return Err(AppError::internal(
            "Windows proxy settings did not match after restoring them",
        ));
    }
    Ok(())
}

/// Query a single value from the Internet Settings registry key.
/// Returns `None` if the value is absent or unreadable.
#[cfg(target_os = "windows")]
fn query_internet_setting(value_name: &str) -> Option<String> {
    let output = common::background_command("reg")
        .args(["query", INTERNET_SETTINGS_KEY, "/v", value_name])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    // A matching line looks like:
    //   "    ProxyServer    REG_SZ    127.0.0.1:1080"
    //   "    ProxyEnable    REG_DWORD    0x1"
    for line in stdout.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix(value_name) else {
            continue;
        };
        let rest = rest.trim_start();
        // rest = "REG_SZ    <value>" or "REG_SZ" when empty — skip the type token.
        let Some(kind_end) = rest.find(char::is_whitespace) else {
            return Some(String::new());
        };
        return Some(rest[kind_end..].trim().to_string());
    }
    None
}

#[cfg(target_os = "windows")]
fn local_bypass_configured_platform() -> Option<bool> {
    let bypass = query_internet_setting("ProxyOverride")?.to_ascii_lowercase();
    Some(bypass.contains("<local>") && bypass.contains("localhost") && bypass.contains("127.*"))
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_http_proxy_entry(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        return normalize_concrete_http_proxy_url(trimmed);
    }
    if let Some(url) = normalize_concrete_http_proxy_url(trimmed) {
        return Some(url);
    }
    let (host, port) = split_windows_host_port(trimmed);
    if host.is_empty() || port == 0 {
        return None;
    }
    normalize_concrete_http_proxy_url(&format_http_proxy_url(&host, port))
}

#[cfg(any(target_os = "windows", test))]
fn resolve_windows_http_proxy(
    target: &reqwest::Url,
    proxy_enable: bool,
    proxy_server: Option<&str>,
    proxy_override: Option<&str>,
) -> Option<String> {
    if !proxy_enable {
        return None;
    }
    let server = proxy_server?.trim();
    if server.is_empty() {
        return None;
    }
    if let Some(overrides) = proxy_override {
        if overrides
            .split(';')
            .any(|entry| url_matches_bypass_entry(target, entry))
        {
            return None;
        }
    }
    let target_scheme = target.scheme().to_ascii_lowercase();
    if !matches!(target_scheme.as_str(), "http" | "https") {
        return None;
    }
    if server.contains('=') {
        for item in server.split(';') {
            let Some((key, value)) = item.split_once('=') else {
                continue;
            };
            if key.trim().eq_ignore_ascii_case(&target_scheme) {
                return normalize_windows_http_proxy_entry(value.trim());
            }
        }
        return None;
    }
    normalize_windows_http_proxy_entry(server)
}

#[cfg(target_os = "windows")]
fn http_proxy_for_url_platform(target: &reqwest::Url) -> Option<String> {
    let enabled = query_internet_setting("ProxyEnable")
        .map(|v| v.trim() == "0x1")
        .unwrap_or(false);
    let server = query_internet_setting("ProxyServer");
    let overrides = query_internet_setting("ProxyOverride");
    resolve_windows_http_proxy(target, enabled, server.as_deref(), overrides.as_deref())
}

#[cfg(target_os = "windows")]
fn write_internet_setting_dword(value_name: &str, value: u32) -> AppResult<()> {
    let output = common::background_command("reg")
        .args([
            "add",
            INTERNET_SETTINGS_KEY,
            "/v",
            value_name,
            "/t",
            "REG_DWORD",
            "/d",
            &value.to_string(),
            "/f",
        ])
        .output()
        .map_err(|e| AppError::internal(format!("failed to run reg.exe: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::internal(format!(
            "failed to set Windows {}: {}",
            value_name,
            stderr.trim()
        )));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn write_internet_setting_sz(value_name: &str, value: &str) -> AppResult<()> {
    let output = common::background_command("reg")
        .args([
            "add",
            INTERNET_SETTINGS_KEY,
            "/v",
            value_name,
            "/t",
            "REG_SZ",
            "/d",
            value,
            "/f",
        ])
        .output()
        .map_err(|e| AppError::internal(format!("failed to run reg.exe: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::internal(format!(
            "failed to set Windows {}: {}",
            value_name,
            stderr.trim()
        )));
    }
    Ok(())
}

/// Best-effort deletion of a single value. Silently ignored if the value
/// is absent (which is the common case we want to tolerate on restore).
#[cfg(target_os = "windows")]
fn delete_internet_setting(value_name: &str) {
    let _ = common::background_command("reg")
        .args(["delete", INTERNET_SETTINGS_KEY, "/v", value_name, "/f"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(target_os = "windows")]
fn notify_settings_changed() {
    use std::ptr;
    use windows_sys::Win32::Networking::WinInet::{
        InternetSetOptionW, INTERNET_OPTION_PROXY_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH,
    };

    unsafe {
        InternetSetOptionW(
            ptr::null(),
            INTERNET_OPTION_PROXY_SETTINGS_CHANGED,
            ptr::null(),
            0,
        );
        InternetSetOptionW(ptr::null(), INTERNET_OPTION_REFRESH, ptr::null(), 0);
    }
}

#[cfg(any(target_os = "windows", test))]
fn split_windows_host_port(value: &str) -> (String, u16) {
    let value = value.trim();
    let value = value
        .split_once("://")
        .map_or(value, |(_, authority)| authority);
    let value = value.split('/').next().unwrap_or_default();
    if value.is_empty() {
        return (String::new(), 0);
    }
    if let Some(rest) = value.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(0);
            return (host.to_string(), port);
        }
    }
    if let Some((host, port_str)) = value.rsplit_once(':') {
        if host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err() {
            return (value.to_string(), 0);
        }
        return (host.to_string(), port_str.parse::<u16>().unwrap_or(0));
    }
    (String::new(), 0)
}

#[cfg(any(target_os = "windows", test))]
fn parse_server(server: &str) -> (String, u16) {
    if let Some((_, value)) = server.split(';').find_map(|item| item.split_once('=')) {
        return split_windows_host_port(value);
    }
    split_windows_host_port(server)
}

#[cfg(any(target_os = "windows", test))]
fn parse_named_server(server: &str, name: &str) -> (String, u16) {
    server
        .split(';')
        .filter_map(|item| item.split_once('='))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| split_windows_host_port(value))
        .unwrap_or_default()
}

// ── Linux ──

#[cfg(target_os = "linux")]
const LINUX_PROXY_SETTINGS: &[(&str, &str)] = &[
    ("org.gnome.system.proxy", "mode"),
    ("org.gnome.system.proxy", "ignore-hosts"),
    ("org.gnome.system.proxy.http", "host"),
    ("org.gnome.system.proxy.http", "port"),
    ("org.gnome.system.proxy.https", "host"),
    ("org.gnome.system.proxy.https", "port"),
    ("org.gnome.system.proxy.socks", "host"),
    ("org.gnome.system.proxy.socks", "port"),
];

#[cfg(target_os = "linux")]
fn linux_setting_key(schema: &str, key: &str) -> String {
    format!("{schema}/{key}")
}

#[cfg(target_os = "linux")]
fn gsettings_output(
    operation: &str,
    schema: &str,
    key: &str,
    value: Option<&str>,
) -> AppResult<String> {
    let mut command = common::background_command("gsettings");
    command.args([operation, schema, key]);
    if let Some(value) = value {
        command.arg(value);
    }
    let output = command.output().map_err(|error| {
        AppError::internal(format!(
            "failed to run gsettings {operation} {schema} {key}: {error}"
        ))
    })?;
    checked_gsettings_output(operation, schema, key, output)
}

#[cfg(any(target_os = "linux", test))]
fn checked_gsettings_output(
    operation: &str,
    schema: &str,
    key: &str,
    output: std::process::Output,
) -> AppResult<String> {
    if !output.status.success() {
        return Err(AppError::internal(format!(
            "gsettings {operation} {schema} {key} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(target_os = "linux")]
fn gsettings_get(schema: &str, key: &str) -> AppResult<String> {
    gsettings_output("get", schema, key, None)
}

#[cfg(target_os = "linux")]
fn gsettings_set(schema: &str, key: &str, value: &str) -> AppResult<()> {
    gsettings_output("set", schema, key, Some(value)).map(|_| ())
}

#[cfg(target_os = "linux")]
fn set_linux_proxy_fields(
    host: &str,
    port: u16,
    socks_enabled: bool,
    bypass: Option<&[String]>,
) -> AppResult<()> {
    for schema in [
        "org.gnome.system.proxy.http",
        "org.gnome.system.proxy.https",
    ] {
        gsettings_set(schema, "host", host)?;
        gsettings_set(schema, "port", &port.to_string())?;
    }
    let socks = "org.gnome.system.proxy.socks";
    gsettings_set(socks, "host", if socks_enabled { host } else { "" })?;
    gsettings_set(
        socks,
        "port",
        &if socks_enabled { port } else { 0 }.to_string(),
    )?;
    if let Some(bypass) = bypass {
        let values = linux_bypass_values(bypass)?;
        gsettings_set(
            "org.gnome.system.proxy",
            "ignore-hosts",
            &linux_bypass_literal(&values),
        )?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn set_proxy_platform(
    host: &str,
    port: u16,
    enable: bool,
    socks_enabled: bool,
    bypass: &[String],
) -> AppResult<()> {
    if enable {
        // Apply all fields before switching GNOME into manual mode.
        set_linux_proxy_fields(host, port, socks_enabled, Some(bypass))?;
    }
    let desired_mode = if enable { "manual" } else { "none" };
    gsettings_set("org.gnome.system.proxy", "mode", desired_mode)?;
    let actual_mode = gsettings_get("org.gnome.system.proxy", "mode")?;
    if actual_mode.trim_matches('\'') != desired_mode {
        return Err(AppError::internal(
            "Linux proxy mode did not match after setting it",
        ));
    }
    if enable {
        let actual = status_platform()?;
        if actual.host != host
            || actual.port != port
            || actual.socks_enabled != socks_enabled
            || (socks_enabled && (actual.socks_host != host || actual.socks_port != port))
            || !bypass_matches(bypass)?
        {
            return Err(AppError::internal(
                "Linux proxy settings did not match after setting them",
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn status_platform() -> AppResult<SystemProxyStatus> {
    let mode = gsettings_get("org.gnome.system.proxy", "mode")?;
    let enabled = mode.trim_matches('\'') == "manual";

    if enabled {
        let host = gsettings_get("org.gnome.system.proxy.http", "host")?
            .trim_matches('\'')
            .to_string();
        let port = gsettings_get("org.gnome.system.proxy.http", "port")?
            .parse::<u16>()
            .map_err(|error| {
                AppError::internal(format!("invalid Linux HTTP proxy port: {error}"))
            })?;
        let socks_host = gsettings_get("org.gnome.system.proxy.socks", "host")?
            .trim_matches('\'')
            .to_string();
        let socks_port = gsettings_get("org.gnome.system.proxy.socks", "port")?
            .parse::<u16>()
            .map_err(|error| {
                AppError::internal(format!("invalid Linux SOCKS proxy port: {error}"))
            })?;

        Ok(SystemProxyStatus {
            enabled: true,
            host,
            port,
            socks_enabled: !socks_host.is_empty() && socks_port != 0,
            socks_host,
            socks_port,
        })
    } else {
        Ok(SystemProxyStatus {
            enabled: false,
            host: String::new(),
            port: 0,
            socks_enabled: false,
            socks_host: String::new(),
            socks_port: 0,
        })
    }
}

#[cfg(target_os = "linux")]
fn capture_backup_platform() -> AppResult<ProxyBackup> {
    let status = status_platform()?;
    let mut linux_settings = std::collections::BTreeMap::new();
    for (schema, key) in LINUX_PROXY_SETTINGS {
        linux_settings.insert(linux_setting_key(schema, key), gsettings_get(schema, key)?);
    }
    Ok(ProxyBackup {
        enabled: status.enabled,
        host: status.host.clone(),
        port: status.port,
        socks_enabled: status.socks_enabled,
        socks_host: status.socks_host,
        socks_port: status.socks_port,
        raw_server: None,
        override_bypass: None,
        auto_config_url: None,
        macos_bypass: Default::default(),
        linux_settings,
    })
}

#[cfg(target_os = "linux")]
fn restore_platform(backup: &ProxyBackup) -> AppResult<()> {
    if !backup.linux_settings.is_empty() {
        for (schema, key) in LINUX_PROXY_SETTINGS {
            if *key == "mode" {
                continue;
            }
            if let Some(value) = backup.linux_settings.get(&linux_setting_key(schema, key)) {
                gsettings_set(schema, key, value)?;
            }
        }
        let mode = backup
            .linux_settings
            .get(&linux_setting_key("org.gnome.system.proxy", "mode"))
            .ok_or_else(|| AppError::internal("Linux proxy backup is missing its original mode"))?;
        gsettings_set("org.gnome.system.proxy", "mode", mode)?;
        for (schema, key) in LINUX_PROXY_SETTINGS {
            if let Some(expected) = backup.linux_settings.get(&linux_setting_key(schema, key)) {
                if gsettings_get(schema, key)? != *expected {
                    return Err(AppError::internal(format!(
                        "Linux proxy setting {schema}/{key} did not restore"
                    )));
                }
            }
        }
        Ok(())
    } else {
        // Legacy markers did not capture ignore-hosts. Leave that key alone.
        if backup.enabled {
            set_linux_proxy_fields(&backup.host, backup.port, backup.socks_enabled, None)?;
        }
        gsettings_set(
            "org.gnome.system.proxy",
            "mode",
            if backup.enabled { "manual" } else { "none" },
        )
    }
}

#[cfg(target_os = "linux")]
fn local_bypass_configured_platform() -> Option<bool> {
    let actual = gsettings_get("org.gnome.system.proxy", "ignore-hosts").ok()?;
    let actual = parse_linux_bypass_literal(&actual).ok()?;
    Some(["localhost", "127.0.0.0/8", "::1"].iter().all(|required| {
        actual
            .iter()
            .any(|value| value.eq_ignore_ascii_case(required))
    }))
}

#[cfg(any(target_os = "linux", test))]
fn resolve_linux_http_proxy(
    target: &reqwest::Url,
    mode: &str,
    ignore_hosts_literal: Option<&str>,
    http_host: Option<&str>,
    http_port: Option<u16>,
    https_host: Option<&str>,
    https_port: Option<u16>,
) -> Option<String> {
    if mode.trim_matches('\'') != "manual" {
        return None;
    }
    if let Some(literal) = ignore_hosts_literal {
        if let Ok(entries) = parse_linux_bypass_literal(literal) {
            if entries
                .iter()
                .any(|entry| url_matches_bypass_entry(target, entry))
            {
                return None;
            }
        }
    }
    let (host, port) = match target.scheme().to_ascii_lowercase().as_str() {
        "http" => (http_host?, http_port?),
        "https" => (https_host?, https_port?),
        _ => return None,
    };
    let host = host.trim_matches('\'').trim();
    if host.is_empty() || port == 0 {
        return None;
    }
    normalize_concrete_http_proxy_url(&format_http_proxy_url(host, port))
}

#[cfg(target_os = "linux")]
fn http_proxy_for_url_platform(target: &reqwest::Url) -> Option<String> {
    let mode = gsettings_get("org.gnome.system.proxy", "mode").ok()?;
    let ignore_hosts = gsettings_get("org.gnome.system.proxy", "ignore-hosts").ok();
    let (http_host, http_port, https_host, https_port) =
        match target.scheme().to_ascii_lowercase().as_str() {
            "http" => (
                gsettings_get("org.gnome.system.proxy.http", "host").ok(),
                gsettings_get("org.gnome.system.proxy.http", "port")
                    .ok()
                    .and_then(|v| v.parse::<u16>().ok()),
                None,
                None,
            ),
            "https" => (
                None,
                None,
                gsettings_get("org.gnome.system.proxy.https", "host").ok(),
                gsettings_get("org.gnome.system.proxy.https", "port")
                    .ok()
                    .and_then(|v| v.parse::<u16>().ok()),
            ),
            _ => return None,
        };
    resolve_linux_http_proxy(
        target,
        &mode,
        ignore_hosts.as_deref(),
        http_host.as_deref(),
        http_port,
        https_host.as_deref(),
        https_port,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        checked_gsettings_output, format_host_port, format_http_proxy_url, format_proxy_url,
        linux_bypass_literal, linux_bypass_values, macos_proxy_commands,
        networksetup_requires_admin, parse_linux_bypass_literal, parse_named_server,
        parse_network_services, parse_server, windows_bypass_equal, windows_proxy_override_value,
        windows_proxy_server, windows_restore_server, ProxyBackup,
    };

    #[test]
    fn macos_network_services_use_service_names_and_skip_disabled_entries() {
        let output = "An asterisk (*) denotes that a network service is disabled.\nHome Wi-Fi\n*USB LAN\nOffice Ethernet\n";

        assert_eq!(
            parse_network_services(output),
            vec!["Home Wi-Fi".to_string(), "Office Ethernet".to_string()]
        );
    }

    #[test]
    fn macos_admin_diagnostic_triggers_native_authorization_retry() {
        assert!(networksetup_requires_admin(
            b"",
            b"Error: Command requires admin privileges."
        ));
    }

    #[test]
    fn macos_proxy_changes_stay_as_structured_arguments() {
        let commands = macos_proxy_commands(
            &["Home Wi-Fi's && touch /tmp/not-created".to_string()],
            Some(("127.0.0.1", 7890)),
            Some(("127.0.0.1", 7890)),
        );

        assert_eq!(commands.len(), 3);
        assert_eq!(commands[0][1], "Home Wi-Fi's && touch /tmp/not-created");
        assert_eq!(commands[0][2], "127.0.0.1");
        assert_eq!(commands[0][3], "7890");
    }

    #[test]
    fn windows_manual_proxy_uses_settings_compatible_endpoint() {
        assert_eq!(windows_proxy_server("127.0.0.1", 7890), "127.0.0.1:7890");
        assert_eq!(windows_proxy_server("::1", 7890), "[::1]:7890");
        assert_eq!(windows_proxy_server("[::1]", 7890), "[::1]:7890");
        assert_eq!(format_host_port("2001:db8::1", 8080), "[2001:db8::1]:8080");
        assert_eq!(
            format_proxy_url("socks5h", "::1", 7890),
            "socks5h://[::1]:7890"
        );
        assert_eq!(format_http_proxy_url("::1", 7890), "http://[::1]:7890");
        assert_eq!(parse_server("[::1]:7890"), ("::1".to_string(), 7890));
        assert_eq!(
            parse_server("127.0.0.1:7890"),
            ("127.0.0.1".to_string(), 7890)
        );
    }

    #[test]
    fn windows_restore_brackets_bare_ipv6_hosts_and_round_trips_parser() {
        let backup = ProxyBackup {
            enabled: true,
            host: "::1".to_string(),
            port: 7890,
            socks_enabled: true,
            socks_host: "2001:db8::1".to_string(),
            socks_port: 1080,
            ..ProxyBackup::default()
        };

        let restored = windows_restore_server(&backup).unwrap();
        assert_eq!(
            restored,
            "http=[::1]:7890;https=[::1]:7890;socks=[2001:db8::1]:1080"
        );
        assert_eq!(parse_server(&restored), ("::1".to_string(), 7890));
        assert_eq!(
            parse_named_server(&restored, "socks"),
            ("2001:db8::1".to_string(), 1080)
        );
    }

    #[test]
    fn windows_restore_preserves_protocol_map_verbatim() {
        let backup = ProxyBackup {
            raw_server: Some(
                "http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080".to_string(),
            ),
            ..ProxyBackup::default()
        };

        assert_eq!(
            windows_restore_server(&backup).as_deref(),
            Some("http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080")
        );
    }

    #[test]
    fn windows_restore_supports_legacy_markers() {
        let backup = ProxyBackup {
            enabled: true,
            host: "127.0.0.1".to_string(),
            port: 1080,
            ..ProxyBackup::default()
        };

        assert_eq!(
            windows_restore_server(&backup).as_deref(),
            Some("127.0.0.1:1080")
        );
    }

    #[test]
    fn windows_bypass_readback_compares_values_instead_of_assuming_success() {
        let expected = vec!["<local>".into(), "127.*".into(), "*.example.org".into()];
        assert!(windows_bypass_equal(
            Some(" 127.* ; *.EXAMPLE.ORG ; <LOCAL> "),
            &expected
        ));
        assert!(!windows_bypass_equal(Some("<local>;127.*"), &expected));
        assert!(!windows_bypass_equal(None, &expected));
        assert!(windows_bypass_equal(None, &[]));
    }

    #[test]
    fn windows_proxy_override_rejects_strings_exceeding_wininet_2064_char_limit() {
        let ok_entries = vec!["localhost".into(), "127.*".into(), "<local>".into()];
        assert_eq!(
            windows_proxy_override_value(&ok_entries).unwrap(),
            "localhost;127.*;<local>"
        );
        let oversized: Vec<String> = (0..220)
            .map(|i| format!("host-{i:03}.internal.example"))
            .collect();
        let err = windows_proxy_override_value(&oversized).unwrap_err();
        assert!(err.message.contains("2064"));
    }

    #[test]
    fn linux_bypass_uses_gnome_network_ranges_and_round_trips_literals() {
        let bypass = vec![
            "<local>".into(),
            "localhost".into(),
            "127.*".into(),
            "[::1]".into(),
            "192.168.*".into(),
            "172.31.*".into(),
            "*.example.org".into(),
        ];
        let values = linux_bypass_values(&bypass).unwrap();
        assert_eq!(
            values,
            [
                "localhost",
                "127.0.0.0/8",
                "::1",
                "192.168.0.0/16",
                "172.31.0.0/16",
                "*.example.org"
            ]
        );
        assert_eq!(
            parse_linux_bypass_literal(&linux_bypass_literal(&values)).unwrap(),
            values
        );
        assert_eq!(
            parse_linux_bypass_literal("@as []").unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            parse_linux_bypass_literal("['localhost', '127.0.0.0/8']").unwrap(),
            ["localhost", "127.0.0.0/8"]
        );
        assert!(linux_bypass_values(&["example.*".into()]).is_err());
    }

    #[test]
    fn linux_backup_preserves_raw_gsettings_and_old_markers_remain_readable() {
        let mut backup = ProxyBackup::default();
        backup.linux_settings.insert(
            "org.gnome.system.proxy/ignore-hosts".into(),
            "['custom.example', '::1']".into(),
        );
        backup
            .linux_settings
            .insert("org.gnome.system.proxy/mode".into(), "'auto'".into());
        let encoded = serde_json::to_string(&backup).unwrap();
        let restored: ProxyBackup = serde_json::from_str(&encoded).unwrap();
        assert_eq!(restored.linux_settings, backup.linux_settings);
        let old: ProxyBackup =
            serde_json::from_str(r#"{"enabled":false,"host":"","port":0}"#).unwrap();
        assert!(old.linux_settings.is_empty());
    }

    #[test]
    fn linux_gsettings_nonzero_exit_is_an_error() {
        let output = std::process::Command::new("rustc")
            .arg("--invalid-proxy-test-option")
            .output()
            .unwrap();
        assert!(checked_gsettings_output("set", "org.gnome.system.proxy", "mode", output).is_err());
    }

    #[test]
    fn macos_http_proxy_resolver_is_scheme_bypass_and_socks_aware() {
        use super::{
            parse_http_target_url, resolve_macos_service_http_proxy, url_matches_no_proxy_env,
        };

        let web_on =
            "Enabled: Yes\nServer: 127.0.0.1\nPort: 8080\nAuthenticated Proxy Enabled: 0\n";
        let secure_on =
            "Enabled: Yes\nServer: 127.0.0.1\nPort: 8443\nAuthenticated Proxy Enabled: 0\n";
        let disabled = "Enabled: No\nServer: \nPort: 0\nAuthenticated Proxy Enabled: 0\n";
        let no_bypass = "There aren't any bypass domains set on Wi-Fi.\n";

        let http_target = parse_http_target_url("http://sub.provider.net/feed").unwrap();
        let https_target = parse_http_target_url("https://sub.provider.net/feed").unwrap();

        // Distinct HTTP (8080) vs HTTPS (8443) endpoints
        assert_eq!(
            resolve_macos_service_http_proxy(
                &http_target,
                no_bypass,
                Some(web_on),
                Some(secure_on)
            )
            .as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            resolve_macos_service_http_proxy(
                &https_target,
                no_bypass,
                Some(web_on),
                Some(secure_on)
            )
            .as_deref(),
            Some("http://127.0.0.1:8443")
        );

        // HTTP-only configured: HTTPS must NOT fall back to HTTP proxy
        assert_eq!(
            resolve_macos_service_http_proxy(
                &https_target,
                no_bypass,
                Some(web_on),
                Some(disabled)
            ),
            None
        );

        // SOCKS-only (both web and secureweb disabled): neither HTTP nor HTTPS matches
        assert_eq!(
            resolve_macos_service_http_proxy(
                &http_target,
                no_bypass,
                Some(disabled),
                Some(disabled)
            ),
            None
        );
        assert_eq!(
            resolve_macos_service_http_proxy(
                &https_target,
                no_bypass,
                Some(disabled),
                Some(disabled)
            ),
            None
        );

        // Bypass domains (*.example.com, 127.0.0.1, 192.168.*, CIDR) exclude matching targets
        let bypass = "*.example.com\n127.0.0.1\n192.168.*\n10.0.0.0/8\n";
        for bypassed_url in [
            "https://sub.example.com/feed",
            "http://127.0.0.1:9000/feed",
            "https://192.168.1.50/feed",
            "https://10.20.30.40/feed",
        ] {
            let target = parse_http_target_url(bypassed_url).unwrap();
            assert_eq!(
                resolve_macos_service_http_proxy(&target, bypass, Some(web_on), Some(secure_on)),
                None,
                "expected {bypassed_url} to be bypassed"
            );
        }
        // Non-bypassed host still resolves
        assert_eq!(
            resolve_macos_service_http_proxy(&https_target, bypass, Some(web_on), Some(secure_on))
                .as_deref(),
            Some("http://127.0.0.1:8443")
        );

        // NO_PROXY env exclusion
        let env_lookup = |key: &str| match key {
            "NO_PROXY" => Some("provider.net,127.0.0.0/8".to_string()),
            _ => None,
        };
        assert!(url_matches_no_proxy_env(&https_target, &env_lookup));
    }

    #[test]
    fn windows_http_proxy_resolver_handles_protocol_maps_socks_only_and_overrides() {
        use super::{parse_http_target_url, resolve_windows_http_proxy};

        let http_target = parse_http_target_url("http://sub.example.org/feed").unwrap();
        let https_target = parse_http_target_url("https://sub.example.org/feed").unwrap();
        let map = "http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080";

        assert_eq!(
            resolve_windows_http_proxy(&http_target, true, Some(map), None).as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some(map), None).as_deref(),
            Some("http://127.0.0.1:8443")
        );

        // Protocol map with only http=... must NOT satisfy https://
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some("http=127.0.0.1:8080"), None),
            None
        );

        // SOCKS-only map or socks5:// global server must NEVER be wrapped as http://
        assert_eq!(
            resolve_windows_http_proxy(&http_target, true, Some("socks=127.0.0.1:1080"), None),
            None
        );
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some("socks=127.0.0.1:1080"), None),
            None
        );
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some("socks5://127.0.0.1:1080"), None),
            None
        );

        // Plain host:port applies to both http and https
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some("127.0.0.1:7890"), None)
                .as_deref(),
            Some("http://127.0.0.1:7890")
        );

        // ProxyOverride (<local>;*.corp.test) excludes local and matching domains
        let overrides = Some("<local>;*.corp.test");
        let local_target = parse_http_target_url("http://intranet/sub").unwrap();
        let corp_target = parse_http_target_url("https://api.corp.test/sub").unwrap();
        assert_eq!(
            resolve_windows_http_proxy(&local_target, true, Some(map), overrides),
            None
        );
        assert_eq!(
            resolve_windows_http_proxy(&corp_target, true, Some(map), overrides),
            None
        );
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some(map), overrides).as_deref(),
            Some("http://127.0.0.1:8443")
        );
        // ProxyEnable=0 returns None
        assert_eq!(
            resolve_windows_http_proxy(&https_target, false, Some(map), None),
            None
        );
    }

    #[test]
    fn strip_ipv6_brackets_normalizes_valid_ipv6_and_supports_socks5_probe() {
        use super::{strip_ipv6_brackets, supports_socks5};
        use std::io::{Read, Write};

        assert_eq!(strip_ipv6_brackets("[::1]"), "::1");
        assert_eq!(strip_ipv6_brackets(" [::1] "), "::1");
        assert_eq!(strip_ipv6_brackets("[::]"), "::");
        assert_eq!(strip_ipv6_brackets("[2001:db8::1]"), "2001:db8::1");
        assert_eq!(strip_ipv6_brackets("::1"), "::1");
        assert_eq!(strip_ipv6_brackets("127.0.0.1"), "127.0.0.1");
        assert_eq!(strip_ipv6_brackets("[127.0.0.1]"), "[127.0.0.1]");
        assert_eq!(strip_ipv6_brackets("[localhost]"), "[localhost]");
        assert_eq!(strip_ipv6_brackets("[]"), "[]");
        assert_eq!(strip_ipv6_brackets("[[::1]]"), "[[::1]]");
        assert_eq!(format_host_port("[::1]", 7890), "[::1]:7890");
        assert_eq!(format_host_port("::1", 7890), "[::1]:7890");

        if let Ok(listener) = std::net::TcpListener::bind(("::1", 0)) {
            let port = listener.local_addr().unwrap().port();
            let server = std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 3];
                    let _ = stream.read_exact(&mut buf);
                    let _ = stream.write_all(&[0x05, 0x00]);
                }
            });
            assert!(supports_socks5("[::1]", port));
            server.join().unwrap();
        }
    }

    #[test]
    fn windows_http_proxy_resolver_supports_legacy_bare_ipv6_entries() {
        use super::{parse_http_target_url, resolve_windows_http_proxy};

        let http_target = parse_http_target_url("http://sub.example.org/feed").unwrap();
        let https_target = parse_http_target_url("https://sub.example.org/feed").unwrap();

        // Single bare IPv6 host:port values (legacy Windows format)
        assert_eq!(
            resolve_windows_http_proxy(&http_target, true, Some("::1:7890"), None).as_deref(),
            Some("http://[::1]:7890")
        );
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some("::1:7890"), None).as_deref(),
            Some("http://[::1]:7890")
        );
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some("2001:db8::1:8443"), None)
                .as_deref(),
            Some("http://[2001:db8::1]:8443")
        );

        // Protocol map with bare IPv6 host:port values
        let bare_map = "http=::1:8080;https=2001:db8::1:8443;socks=::1:1080";
        assert_eq!(
            resolve_windows_http_proxy(&http_target, true, Some(bare_map), None).as_deref(),
            Some("http://[::1]:8080")
        );
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some(bare_map), None).as_deref(),
            Some("http://[2001:db8::1]:8443")
        );

        // Bracketed IPv6 single value and protocol map remain supported
        assert_eq!(
            resolve_windows_http_proxy(&https_target, true, Some("[::1]:7890"), None).as_deref(),
            Some("http://[::1]:7890")
        );
        assert_eq!(
            resolve_windows_http_proxy(
                &https_target,
                true,
                Some("http=[::1]:8080;https=[::1]:8443"),
                None
            )
            .as_deref(),
            Some("http://[::1]:8443")
        );

        // Portless bare IPv6, zero port, and SOCKS-only entries are rejected
        for rejected in [
            "::1",
            "2001:db8::1",
            "::1:0",
            "socks=::1:1080",
            "socks5://[::1]:1080",
        ] {
            assert_eq!(
                resolve_windows_http_proxy(&https_target, true, Some(rejected), None),
                None,
                "expected rejection for {rejected}"
            );
        }

        // Direct unit check on split_windows_host_port: bare portless IPv6 must never split a bogus port.
        assert_eq!(
            super::split_windows_host_port("::1"),
            ("::1".to_string(), 0)
        );
        assert_eq!(
            super::split_windows_host_port("2001:db8::1"),
            ("2001:db8::1".to_string(), 0)
        );
        assert_eq!(
            super::split_windows_host_port("::1:7890"),
            ("::1".to_string(), 7890)
        );
        assert_eq!(
            super::split_windows_host_port("[::1]:7890"),
            ("::1".to_string(), 7890)
        );
    }

    #[test]
    fn linux_http_proxy_resolver_is_scheme_and_ignore_hosts_aware() {
        use super::{parse_http_target_url, resolve_linux_http_proxy};

        let http_target = parse_http_target_url("http://sub.example.org/feed").unwrap();
        let https_target = parse_http_target_url("https://sub.example.org/feed").unwrap();
        let ignore = Some("['localhost', '127.0.0.0/8', '*.internal.test']");

        assert_eq!(
            resolve_linux_http_proxy(
                &http_target,
                "'manual'",
                ignore,
                Some("'127.0.0.1'"),
                Some(8080),
                Some("'127.0.0.1'"),
                Some(8443),
            )
            .as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            resolve_linux_http_proxy(
                &https_target,
                "'manual'",
                ignore,
                Some("'127.0.0.1'"),
                Some(8080),
                Some("'127.0.0.1'"),
                Some(8443),
            )
            .as_deref(),
            Some("http://127.0.0.1:8443")
        );
        assert_eq!(
            resolve_linux_http_proxy(
                &parse_http_target_url("https://svc.internal.test/sub").unwrap(),
                "'manual'",
                ignore,
                Some("'127.0.0.1'"),
                Some(8080),
                Some("'127.0.0.1'"),
                Some(8443),
            ),
            None
        );
        assert_eq!(
            resolve_linux_http_proxy(
                &https_target,
                "'none'",
                ignore,
                Some("'127.0.0.1'"),
                Some(8080),
                Some("'127.0.0.1'"),
                Some(8443),
            ),
            None
        );
    }
}

/// Capture only previously untouched service lists before extending ownership.
pub fn complete_bypass_backup(backup: &mut ProxyBackup) -> AppResult<bool> {
    #[cfg(target_os = "macos")]
    {
        macos_bypass::capture_missing(backup)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = backup;
        Ok(false)
    }
}

/// Read native exceptions before taking the idempotent-enable fast path.
pub fn bypass_matches(bypass: &[String]) -> AppResult<bool> {
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = bypass;
        Err(unsupported::unavailable())
    }
    #[cfg(target_os = "macos")]
    {
        let expected: std::collections::BTreeSet<_> = bypass
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("<local>"))
            .map(|v| v.trim_matches(['[', ']']).to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .collect();
        for service in active_network_services()? {
            let output = run_networksetup_output(&["-getproxybypassdomains", &service])?;
            let actual: std::collections::BTreeSet<_> = macos_bypass::parse(&output)
                .into_iter()
                .map(|v| v.to_ascii_lowercase())
                .collect();
            if actual != expected {
                return Ok(false);
            }
        }
        Ok(true)
    }
    #[cfg(target_os = "windows")]
    {
        Ok(windows_bypass_equal(
            query_internet_setting("ProxyOverride").as_deref(),
            bypass,
        ))
    }
    #[cfg(target_os = "linux")]
    {
        let expected = linux_bypass_values(bypass)?;
        let actual = gsettings_get("org.gnome.system.proxy", "ignore-hosts")?;
        let actual = parse_linux_bypass_literal(&actual)?;
        let canonical = |entries: Vec<String>| -> std::collections::BTreeSet<String> {
            entries
                .into_iter()
                .map(|entry| entry.to_ascii_lowercase())
                .collect()
        };
        Ok(canonical(actual) == canonical(expected))
    }
}
