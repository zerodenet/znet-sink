use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use tauri::State;

use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppConfigPatch, AppTunConfig};
use crate::models::dns_config::ClientDnsConfig;
use crate::services::app_config_store;
use crate::services::common::{lock, normalize_optional};
use crate::state::app_state::AppState;

const LOG_LEVELS: &[&str] = &["trace", "debug", "info", "warn", "error"];
const THEMES: &[&str] = &["light", "dark", "system"];
const UI_MODES: &[&str] = &["lite", "pro"];

pub fn get(state: State<'_, AppState>) -> AppResult<AppConfig> {
    Ok(lock(state.app_config(), "app_config")?.clone())
}

pub fn update(state: State<'_, AppState>, patch: AppConfigPatch) -> AppResult<AppConfig> {
    let start = std::time::Instant::now();
    let current = lock(state.app_config(), "app_config")?.clone();
    let config = prepare_update(&current, patch)?;
    replace(state.inner(), config.clone())?;
    eprintln!("[ZNet] app_config_update: took {:?}", start.elapsed());
    Ok(config)
}

/// Keep the legacy mask projection consistent with the CIDR address. The UI
/// exposes only `addr`, so its prefix is the authoritative subnet definition.
pub(crate) fn normalize_tun_mask(tun: &mut AppTunConfig) -> bool {
    let Some(mask) = tun_mask_from_cidr(&tun.addr) else {
        return false;
    };
    if tun.mask == mask {
        return false;
    }
    tun.mask = mask;
    true
}

fn tun_mask_from_cidr(value: &str) -> Option<String> {
    let (address, prefix) = value.trim().split_once('/')?;
    let address = address.parse::<IpAddr>().ok()?;
    let prefix = prefix.parse::<u8>().ok()?;
    match address {
        IpAddr::V4(_) if prefix <= 32 => {
            let bits = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            Some(Ipv4Addr::from(bits).to_string())
        }
        IpAddr::V6(_) if prefix <= 128 => {
            let bits = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            Some(Ipv6Addr::from(bits).to_string())
        }
        _ => None,
    }
}

pub(crate) fn prepare_update(current: &AppConfig, patch: AppConfigPatch) -> AppResult<AppConfig> {
    // Validate a detached snapshot so callers can apply runtime changes before
    // publishing it. A rejected field never mutates the current configuration.
    let mut config = current.clone();
    let legacy_bypass_patch = patch.bypass.is_none()
        && (patch
            .local_proxy
            .as_ref()
            .is_some_and(|p| p.bypass.is_some())
            || patch
                .tun
                .as_ref()
                .is_some_and(|p| p.exclude_cidrs.is_some()));
    let explicit_bypass_patch = patch.bypass.is_some();
    if let Some(bypass) = patch.bypass {
        config.bypass = Some(bypass);
    }

    if let Some(overrides) = patch.overrides {
        config.overrides = overrides;
    }
    if let Some(core) = patch.core {
        if let Some(kernel) = core.kernel {
            let kernel = kernel.trim().to_ascii_lowercase();
            if kernel.is_empty() {
                return Err(AppError::invalid_argument("core.kernel must not be empty"));
            }
            let current_kernel = config.core.kernel.trim().to_ascii_lowercase();
            if kernel != current_kernel {
                return Err(AppError::invalid_argument("core.kernel is read-only"));
            }
            config.core.kernel = current_kernel;
        }
        if let Some(auto_connect) = core.auto_connect {
            config.core.auto_connect = auto_connect;
        }
        if let Some(auto_start) = core.auto_start {
            config.core.auto_start = auto_start;
        }
        if let Some(cleanup_proxy_on_exit) = core.cleanup_proxy_on_exit {
            config.core.cleanup_proxy_on_exit = cleanup_proxy_on_exit;
        }
        if let Some(executable_path) = core.executable_path {
            config.core.executable_path = normalize_optional(executable_path);
        }
        if let Some(download_url) = core.download_url {
            config.core.download_url = normalize_optional(download_url);
        }
        if let Some(config_path) = core.config_path {
            config.core.config_path = normalize_optional(config_path);
        }
        if let Some(working_dir) = core.working_dir {
            config.core.working_dir = normalize_optional(working_dir);
        }
        if let Some(socket) = core.socket {
            config.core.socket = normalize_optional(socket);
        }
        if let Some(network_probe_urls) = core.network_probe_urls {
            config.core.network_probe_urls = normalize_network_probe_urls(network_probe_urls)?;
        }
    }

    if let Some(logs) = patch.logs {
        if let Some(level) = logs.level {
            let level = level.trim().to_ascii_lowercase();
            if !LOG_LEVELS.contains(&level.as_str()) {
                return Err(AppError::invalid_argument(
                    "logs.level must be one of trace, debug, info, warn, error",
                ));
            }
            config.logs.level = level;
        }
        if let Some(max_entries) = logs.max_entries {
            if max_entries == 0 {
                return Err(AppError::invalid_argument(
                    "logs.maxEntries must be greater than 0",
                ));
            }
            config.logs.max_entries = max_entries;
        }
    }

    if let Some(ui) = patch.ui {
        if let Some(theme) = ui.theme {
            let theme = theme.trim().to_ascii_lowercase();
            if !THEMES.contains(&theme.as_str()) {
                return Err(AppError::invalid_argument(
                    "ui.theme must be one of light, dark, system",
                ));
            }
            config.ui.theme = theme;
        }
        if let Some(ui_mode) = ui.ui_mode {
            let ui_mode = ui_mode.trim().to_ascii_lowercase();
            if !UI_MODES.contains(&ui_mode.as_str()) {
                return Err(AppError::invalid_argument(
                    "ui.uiMode must be one of lite, pro",
                ));
            }
            config.ui.ui_mode = ui_mode;
        }
        if let Some(sidebar_collapsed) = ui.sidebar_collapsed {
            config.ui.sidebar_collapsed = sidebar_collapsed;
        }
        if let Some(hidden_menu_keys) = ui.hidden_menu_keys {
            config.ui.hidden_menu_keys = normalize_menu_keys(hidden_menu_keys);
        }
        if let Some(visible) = ui.endpoints_menu_visible {
            config.ui.endpoints_menu_visible = Some(visible);
        }
        if let Some(traffic_ball_enabled) = ui.traffic_ball_enabled {
            config.ui.traffic_ball_enabled = traffic_ball_enabled;
        }
        if let Some(tray_rate_enabled) = ui.tray_rate_enabled {
            config.ui.tray_rate_enabled = tray_rate_enabled;
        }
        if let Some(default_route) = ui.default_route {
            config.ui.default_route = normalize_optional(default_route);
        }
    }

    if let Some(local_proxy) = patch.local_proxy {
        if let Some(host) = local_proxy.host {
            config.local_proxy.host = validate_local_proxy_host(&host)?;
        }
        if let Some(port) = local_proxy.port {
            validate_port(port, "localProxy.port")?;
            config.local_proxy.port = port;
        }
        if let Some(source_proxy_config_id) = local_proxy.source_proxy_config_id {
            config.local_proxy.source_proxy_config_id = normalize_optional(source_proxy_config_id);
        }
        if let Some(bypass) = local_proxy.bypass {
            config.local_proxy.bypass = normalize_proxy_bypass(bypass)?;
        }
    }

    if let Some(tun) = patch.tun {
        if let Some(enabled) = tun.enabled {
            config.tun.enabled = Some(enabled);
        }
        if let Some(name) = tun.name {
            config.tun.name = normalize_optional(name);
        }
        if let Some(addr) = tun.addr {
            let addr = addr.trim().to_string();
            if addr.is_empty() {
                return Err(AppError::invalid_argument("tun.addr must not be empty"));
            }
            config.tun.addr = addr;
        }
        if let Some(mask) = tun.mask {
            let mask = mask.trim().to_string();
            if mask.is_empty() {
                return Err(AppError::invalid_argument("tun.mask must not be empty"));
            }
            config.tun.mask = mask;
        }
        if let Some(secondary_addr) = tun.secondary_addr {
            config.tun.secondary_addr = normalize_optional(secondary_addr);
        }
        if let Some(tag) = tun.tag {
            let tag = tag.trim().to_string();
            if tag.is_empty() {
                return Err(AppError::invalid_argument("tun.tag must not be empty"));
            }
            config.tun.tag = tag;
        }
        if let Some(mtu) = tun.mtu {
            if mtu < 576 {
                return Err(AppError::invalid_argument("tun.mtu must be at least 576"));
            }
            config.tun.mtu = mtu;
        }
        if let Some(include_cidrs) = tun.include_cidrs {
            config.tun.include_cidrs = normalize_tun_cidrs(include_cidrs, "tun.includeCidrs")?;
        }
        if let Some(exclude_cidrs) = tun.exclude_cidrs {
            config.tun.exclude_cidrs = normalize_tun_cidrs(exclude_cidrs, "tun.excludeCidrs")?;
        }
        if let Some(dual_stack) = tun.dual_stack {
            config.tun.dual_stack = dual_stack;
        }
        if let Some(dns_hijack) = tun.dns_hijack {
            config.tun.dns_hijack = dns_hijack;
        }
        if let Some(sniff) = tun.sniff {
            config.tun.sniff = sniff;
        }
        if let Some(sniff_override_destination) = tun.sniff_override_destination {
            config.tun.sniff_override_destination = sniff_override_destination;
        }
        if let Some(app_bypass_mode) = tun.app_bypass_mode {
            config.tun.app_bypass_mode = normalize_app_bypass_mode(&app_bypass_mode)?;
        }
        if let Some(app_bypass_packages) = tun.app_bypass_packages {
            config.tun.app_bypass_packages = normalize_app_bypass_packages(app_bypass_packages)?;
        }
    }

    if let Some(dns) = patch.dns {
        if let Some(enabled) = dns.enabled {
            config.dns.enabled = enabled;
        }
        if let Some(dns_config) = dns.config {
            if let Some(ref value) = dns_config {
                value.validate_client_shape()?;
            }
            config.dns.config = dns_config;
        }
        if let Some(dns_hijack) = dns.dns_hijack {
            config.dns.dns_hijack = dns_hijack;
        }
        if config.dns.enabled && config.dns.config.is_none() {
            return Err(AppError::invalid_argument(
                "dns.config is required when dns.enabled is true",
            ));
        }
        if !config.dns.enabled {
            config.dns.dns_hijack = false;
        }
    }

    if let Some(routing) = patch.routing {
        if let Some(inject_common_rules) = routing.inject_common_rules {
            config.routing.inject_common_rules = inject_common_rules;
        }
    }

    if let Some(url_test) = patch.url_test {
        if let Some(url) = url_test.url {
            config.url_test.url = super::url_test::normalize_url(&url)?;
        }
        if let Some(tolerance_ms) = url_test.tolerance_ms {
            config.url_test.tolerance_ms = tolerance_ms;
        }
    }

    if let Some(runtime) = patch.runtime {
        if let Some(timeout) = runtime.udp_upstream_idle_timeout_seconds {
            if timeout == 0 {
                return Err(AppError::invalid_argument(
                    "runtime.udpUpstreamIdleTimeoutSeconds must be greater than 0",
                ));
            }
            config.runtime.udp_upstream_idle_timeout_seconds = timeout;
        }
    }

    if legacy_bypass_patch {
        config.bypass = None;
    }
    config.local_proxy.source_proxy_config_id = None;
    if explicit_bypass_patch || legacy_bypass_patch {
        super::bypass::normalize(&mut config)?;
    } else {
        // Historical corrupt `app.bypass` must not interlock saving unrelated settings.
        let _ = super::bypass::normalize(&mut config);
    }
    normalize_tun_mask(&mut config.tun);
    Ok(config)
}

fn normalize_proxy_bypass(values: Vec<String>) -> AppResult<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::new();
    for value in values {
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        if value.contains([';', '\r', '\n']) {
            return Err(AppError::invalid_argument(
                "localProxy.bypass entries must not contain semicolons or newlines",
            ));
        }
        let value = normalize_proxy_bypass_entry(value)?;
        let key = value.to_ascii_lowercase();
        if seen.insert(key) {
            normalized.push(value);
        }
    }
    Ok(normalized)
}

fn normalize_proxy_bypass_entry(value: &str) -> AppResult<String> {
    let Some((address, prefix)) = value.split_once('/') else {
        return Ok(value.to_string());
    };
    let address = address.parse::<std::net::Ipv4Addr>().map_err(|_| {
        AppError::invalid_argument(
            "localProxy.bypass uses host patterns; IPv6 CIDRs are unsupported here",
        )
    })?;
    let prefix = prefix.parse::<u8>().map_err(|_| {
        AppError::invalid_argument("localProxy.bypass contains an invalid IPv4 CIDR prefix")
    })?;
    if !matches!(prefix, 8 | 16 | 24 | 32) {
        return Err(AppError::invalid_argument(
            "localProxy.bypass only converts IPv4 CIDRs with /8, /16, /24 or /32; use TUN exclude CIDRs for arbitrary networks",
        ));
    }
    let octets = address.octets();
    Ok(match prefix {
        8 => format!("{}.*", octets[0]),
        16 => format!("{}.{}.*", octets[0], octets[1]),
        24 => format!("{}.{}.{}.*", octets[0], octets[1], octets[2]),
        32 => address.to_string(),
        _ => unreachable!(),
    })
}

pub(crate) fn normalize_app_bypass_mode(mode: &str) -> AppResult<String> {
    let normalized = mode.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "all" | "blacklist" | "whitelist" => Ok(normalized),
        _ => Err(AppError::invalid_argument(
            "tun.appBypassMode must be one of all, blacklist, whitelist",
        )),
    }
}

pub(crate) fn normalize_app_bypass_packages(values: Vec<String>) -> AppResult<Vec<String>> {
    let max_packages = tauri_plugin_znet_native_io::MAX_VPN_BYPASS_PACKAGES;
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::new();
    for raw in values {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !tauri_plugin_znet_native_io::is_valid_android_package_name(trimmed) {
            return Err(AppError::invalid_argument(format!(
                "tun.appBypassPackages contains an invalid Android package name: {trimmed}"
            )));
        }
        if seen.insert(trimmed.to_string()) {
            if normalized.len() >= max_packages {
                return Err(AppError::invalid_argument(format!(
                    "tun.appBypassPackages supports at most {max_packages} entries"
                )));
            }
            normalized.push(trimmed.to_string());
        }
    }
    Ok(normalized)
}

pub(crate) fn normalize_tun_cidrs(values: Vec<String>, field: &str) -> AppResult<Vec<String>> {
    if values.len() > 128 {
        return Err(AppError::invalid_argument(format!(
            "{field} supports at most 128 entries"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::new();
    for value in values {
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        validate_ip_cidr(value, field)?;
        if seen.insert(value.to_ascii_lowercase()) {
            normalized.push(value.to_string());
        }
    }
    Ok(normalized)
}

fn validate_ip_cidr(value: &str, field: &str) -> AppResult<()> {
    let (address, prefix) = value.split_once('/').ok_or_else(|| {
        AppError::invalid_argument(format!("{field} entries must use CIDR notation"))
    })?;
    let address = address.parse::<std::net::IpAddr>().map_err(|_| {
        AppError::invalid_argument(format!("{field} contains an invalid IP address"))
    })?;
    let prefix = prefix
        .parse::<u8>()
        .map_err(|_| AppError::invalid_argument(format!("{field} contains an invalid prefix")))?;
    let maximum = if address.is_ipv4() { 32 } else { 128 };
    if prefix > maximum {
        return Err(AppError::invalid_argument(format!(
            "{field} prefix exceeds /{maximum}"
        )));
    }
    Ok(())
}

pub(crate) fn replace(state: &AppState, config: AppConfig) -> AppResult<()> {
    app_config_store::save(&app_config_store::default_config_path()?, &config)?;
    *lock(state.app_config(), "app_config")? = config.clone();

    let mut entries = lock(state.logs(), "logs")?;
    if entries.len() > config.logs.max_entries {
        let remove_count = entries.len() - config.logs.max_entries;
        entries.drain(0..remove_count);
    }
    Ok(())
}

/// Save a confirmed local settings candidate without touching the runtime.
/// The caller owns the configuration-operation lock and validates its scope.
pub(crate) fn compare_and_replace_local(
    state: &AppState,
    expected: &AppConfig,
    candidate: AppConfig,
) -> AppResult<()> {
    compare_and_replace_local_at(
        state,
        expected,
        candidate,
        &app_config_store::default_config_path()?,
    )
}

pub(crate) fn compare_and_replace_local_at(
    state: &AppState,
    expected: &AppConfig,
    candidate: AppConfig,
    path: &std::path::Path,
) -> AppResult<()> {
    compare_and_replace_local_at_checked(state, expected, candidate, path, None)
}

pub(crate) fn compare_and_replace_local_at_authorized(
    state: &AppState,
    expected: &AppConfig,
    candidate: AppConfig,
    path: &std::path::Path,
    authorize: &dyn Fn() -> AppResult<()>,
) -> AppResult<()> {
    compare_and_replace_local_at_checked(state, expected, candidate, path, Some(authorize))
}
fn compare_and_replace_local_at_checked(
    state: &AppState,
    expected: &AppConfig,
    candidate: AppConfig,
    path: &std::path::Path,
    authorize: Option<&dyn Fn() -> AppResult<()>>,
) -> AppResult<()> {
    let mut current = lock(state.app_config(), "app_config")?;
    if &*current != expected {
        return Err(AppError::conflict(
            "settings",
            "",
            "设置已变化，请重新预览导入范围",
        ));
    }
    if let Some(authorize) = authorize {
        authorize()?;
        app_config_store::save_authorized(path, &candidate, authorize)?;
    } else {
        app_config_store::save(path, &candidate)?;
    }
    *current = candidate;
    Ok(())
}

/// Upgrade only the previous client-owned node DNS defaults. Imported or
/// user-edited server definitions and fallback orders remain authoritative.
pub(crate) fn migrate_legacy_recommended_node_dns(config: &mut AppConfig) -> bool {
    config
        .dns
        .config
        .as_mut()
        .is_some_and(ClientDnsConfig::migrate_legacy_recommended_node_resolution)
}

/// Add newly shipped client-owned resolver presets to configurations that
/// still use the recommended resolver scaffold. The presets remain unselected
/// until the user references them from dispatch or fallback policy.
pub(crate) fn migrate_builtin_domestic_resolvers(config: &mut AppConfig) -> bool {
    config
        .dns
        .config
        .as_mut()
        .is_some_and(ClientDnsConfig::migrate_missing_builtin_domestic_resolvers)
}

pub fn normalize_menu_keys(keys: Vec<String>) -> Vec<String> {
    keys.into_iter()
        .filter_map(|key| {
            let key = key.trim().to_ascii_lowercase();
            (!key.is_empty() && key != "settings").then_some(key)
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn is_multicast_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_multicast(),
        IpAddr::V6(v6) => {
            v6.is_multicast() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_multicast())
        }
    }
}

pub fn validate_local_proxy_host(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument("监听地址不能为空"));
    }
    if trimmed.starts_with('[') || trimmed.ends_with(']') {
        let bracketed = trimmed
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
            .ok_or_else(|| {
                AppError::invalid_argument("监听地址必须是有效的 IP 地址或 localhost")
            })?;
        let ipv6 = bracketed
            .parse::<Ipv6Addr>()
            .map_err(|_| AppError::invalid_argument("监听地址必须是有效的 IP 地址或 localhost"))?;
        if is_multicast_ip(IpAddr::V6(ipv6)) {
            return Err(AppError::invalid_argument("监听地址不能是组播地址"));
        }
        return Ok(ipv6.to_string());
    }
    if trimmed.eq_ignore_ascii_case("localhost") {
        return Ok("localhost".to_string());
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        if is_multicast_ip(ip) {
            return Err(AppError::invalid_argument("监听地址不能是组播地址"));
        }
        return Ok(ip.to_string());
    }
    Err(AppError::invalid_argument(
        "监听地址必须是有效的 IP 地址或 localhost",
    ))
}

pub fn validate_port(port: u16, field: &'static str) -> AppResult<()> {
    if port == 0 {
        return Err(AppError::invalid_argument(format!(
            "{field} must be between 1 and 65535"
        )));
    }
    Ok(())
}

pub fn normalize_network_probe_urls(urls: Vec<String>) -> AppResult<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::new();

    for raw in urls {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }

        let parsed = reqwest::Url::parse(trimmed).map_err(|error| {
            AppError::invalid_argument(format!(
                "core.networkProbeUrls contains an invalid URL `{trimmed}`: {error}"
            ))
        })?;

        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(AppError::invalid_argument(format!(
                "core.networkProbeUrls only supports http(s) URLs: {trimmed}"
            )));
        }

        if parsed.host_str().is_none() {
            return Err(AppError::invalid_argument(format!(
                "core.networkProbeUrls is missing a host: {trimmed}"
            )));
        }

        let normalized_url = parsed.to_string();
        if seen.insert(normalized_url.clone()) {
            normalized.push(normalized_url);
        }
    }

    if normalized.is_empty() {
        return Err(AppError::invalid_argument(
            "core.networkProbeUrls must contain at least one http(s) URL",
        ));
    }

    Ok(normalized)
}

#[cfg(test)]
mod tests {
    #[test]
    fn endpoint_menu_updates_preserve_explicit_false_across_unrelated_settings() {
        use crate::models::app_config::{AppConfig, AppConfigPatch};
        use serde_json::json;
        let current = AppConfig::default();
        for visible in [false, true] {
            let patch: AppConfigPatch =
                serde_json::from_value(json!({"ui":{"endpointsMenuVisible":visible}})).unwrap();
            let updated = super::prepare_update(&current, patch).unwrap();
            assert_eq!(updated.ui.endpoints_menu_visible, Some(visible));
            let unrelated: AppConfigPatch =
                serde_json::from_value(json!({"ui":{"theme":"dark"}})).unwrap();
            let updated = super::prepare_update(&updated, unrelated).unwrap();
            assert_eq!(updated.ui.endpoints_menu_visible, Some(visible));
        }
    }

    #[test]
    fn tray_rate_and_traffic_ball_toggles_are_mutually_independent() {
        use crate::models::app_config::{AppConfig, AppConfigPatch};
        use serde_json::json;

        let current = AppConfig::default();
        assert!(current.ui.traffic_ball_enabled);
        assert!(current.ui.tray_rate_enabled);

        let hide_tray: AppConfigPatch =
            serde_json::from_value(json!({"ui":{"trayRateEnabled":false}})).unwrap();
        let tray_hidden = super::prepare_update(&current, hide_tray).unwrap();
        assert!(!tray_hidden.ui.tray_rate_enabled);
        assert!(tray_hidden.ui.traffic_ball_enabled);

        let hide_ball: AppConfigPatch =
            serde_json::from_value(json!({"ui":{"trafficBallEnabled":false}})).unwrap();
        let both_hidden = super::prepare_update(&tray_hidden, hide_ball).unwrap();
        assert!(!both_hidden.ui.tray_rate_enabled);
        assert!(!both_hidden.ui.traffic_ball_enabled);

        let show_tray: AppConfigPatch =
            serde_json::from_value(json!({"ui":{"trayRateEnabled":true}})).unwrap();
        let tray_only = super::prepare_update(&both_hidden, show_tray).unwrap();
        assert!(tray_only.ui.tray_rate_enabled);
        assert!(!tray_only.ui.traffic_ball_enabled);
    }
    use super::{
        migrate_builtin_domestic_resolvers, migrate_legacy_recommended_node_dns,
        normalize_network_probe_urls, normalize_proxy_bypass, normalize_tun_cidrs,
        normalize_tun_mask, prepare_update, validate_local_proxy_host,
    };
    use crate::models::app_config::{default_network_probe_urls, AppConfig, AppConfigPatch};

    #[test]
    fn network_probe_urls_trim_and_deduplicate() {
        let urls = normalize_network_probe_urls(vec![
            " https://ipinfo.io/json ".to_string(),
            "https://ipinfo.io/json".to_string(),
            "https://httpbin.org/ip".to_string(),
        ])
        .unwrap();

        assert_eq!(
            urls,
            vec![
                "https://ipinfo.io/json".to_string(),
                "https://httpbin.org/ip".to_string(),
            ]
        );
    }

    #[test]
    fn legacy_tun_mask_is_derived_from_the_authoritative_cidr() {
        let mut config = AppConfig::default();
        config.tun.addr = "10.0.0.1/24".to_owned();
        config.tun.mask = "255.255.255.252".to_owned();

        assert!(normalize_tun_mask(&mut config.tun));
        assert_eq!(config.tun.mask, "255.255.255.0");
        assert!(!normalize_tun_mask(&mut config.tun));
    }

    #[test]
    fn changing_tun_cidr_updates_its_compatibility_mask() {
        let current = AppConfig::default();
        let patch: AppConfigPatch = serde_json::from_value(serde_json::json!({
            "tun": { "addr": "10.88.0.1/24" }
        }))
        .unwrap();

        let updated = prepare_update(&current, patch).unwrap();

        assert_eq!(updated.tun.addr, "10.88.0.1/24");
        assert_eq!(updated.tun.mask, "255.255.255.0");
    }

    #[test]
    fn network_probe_urls_require_http_scheme_and_non_empty_result() {
        assert!(normalize_network_probe_urls(vec!["socks5://127.0.0.1".to_string()]).is_err());
        assert!(normalize_network_probe_urls(vec!["   ".to_string()]).is_err());
        assert!(!default_network_probe_urls().is_empty());
    }

    #[test]
    fn proxy_bypass_entries_trim_and_deduplicate_case_insensitively() {
        let bypass = normalize_proxy_bypass(vec![
            " localhost ".to_string(),
            "LOCALHOST".to_string(),
            "192.168.*".to_string(),
            "".to_string(),
        ])
        .unwrap();

        assert_eq!(
            bypass,
            vec!["localhost".to_string(), "192.168.*".to_string()]
        );
    }

    #[test]
    fn proxy_bypass_entries_reject_platform_separators() {
        assert!(normalize_proxy_bypass(vec!["localhost;example.com".to_string()]).is_err());
        assert!(normalize_proxy_bypass(vec!["localhost\nexample.com".to_string()]).is_err());
    }

    #[test]
    fn proxy_bypass_converts_octet_aligned_ipv4_cidrs_to_host_patterns() {
        let bypass = normalize_proxy_bypass(vec![
            "16.0.0.0/8".to_string(),
            "192.168.0.0/16".to_string(),
            "10.20.30.0/24".to_string(),
            "10.20.30.40/32".to_string(),
        ])
        .unwrap();

        assert_eq!(
            bypass,
            vec!["16.*", "192.168.*", "10.20.30.*", "10.20.30.40"]
        );
        assert!(normalize_proxy_bypass(vec!["10.0.0.0/9".to_string()]).is_err());
    }

    #[test]
    fn tun_cidrs_trim_deduplicate_and_validate() {
        assert_eq!(
            normalize_tun_cidrs(
                vec![
                    " 16.0.0.0/8 ".to_string(),
                    "16.0.0.0/8".to_string(),
                    "fd00::/8".to_string(),
                ],
                "tun.excludeCidrs",
            )
            .unwrap(),
            vec!["16.0.0.0/8", "fd00::/8"]
        );
        assert!(normalize_tun_cidrs(vec!["16.0.0.0/99".to_string()], "tun.excludeCidrs").is_err());
    }

    #[test]
    fn app_bypass_patch_normalizes_packages_and_rejects_invalid_values() {
        let current = AppConfig::default();
        let patch: AppConfigPatch = serde_json::from_value(serde_json::json!({
            "tun": {
                "appBypassMode": "blacklist",
                "appBypassPackages": [
                    " com.android.chrome ",
                    "com.android.chrome",
                    "",
                    "org.mozilla.firefox"
                ]
            }
        }))
        .unwrap();
        let updated = prepare_update(&current, patch).unwrap();
        assert_eq!(updated.tun.app_bypass_mode, "blacklist");
        assert_eq!(
            updated.tun.app_bypass_packages,
            vec!["com.android.chrome", "org.mozilla.firefox"]
        );

        let bad_mode: AppConfigPatch = serde_json::from_value(serde_json::json!({
            "tun": { "appBypassMode": "direct" }
        }))
        .unwrap();
        assert!(prepare_update(&current, bad_mode).is_err());

        let bad_pkg: AppConfigPatch = serde_json::from_value(serde_json::json!({
            "tun": { "appBypassPackages": ["bad pkg"] }
        }))
        .unwrap();
        assert!(prepare_update(&current, bad_pkg).is_err());
    }

    #[test]
    fn migrates_only_the_previous_client_owned_node_dns_defaults() {
        let mut config = AppConfig::default();
        let dns = config.dns.config.as_mut().unwrap();
        dns.servers.insert(
            "system".into(),
            crate::models::dns_config::ClientDnsServer::System {
                extra: Default::default(),
            },
        );
        for tag in ["cloudflare-bootstrap", "google-bootstrap"] {
            if let Some(crate::models::dns_config::ClientDnsServer::Doh { detour, .. }) =
                dns.servers.get_mut(tag)
            {
                *detour = None;
            }
        }
        dns.policy.as_mut().unwrap().node_server = Some("cloudflare-bootstrap".to_string());
        dns.policy.as_mut().unwrap().node_fallback_servers =
            Some(vec!["google-bootstrap".to_string(), "system".to_string()]);

        assert!(migrate_legacy_recommended_node_dns(&mut config));
        let policy = config.dns.config.unwrap().policy.unwrap();
        assert_eq!(policy.node_server.as_deref(), Some("alidns"));
        assert_eq!(
            policy.node_fallback_servers,
            Some(vec!["114dns".to_string()])
        );
    }

    #[test]
    fn adds_domestic_resolvers_only_to_the_recommended_scaffold() {
        let mut config = AppConfig::default();
        let dns = config.dns.config.as_mut().unwrap();
        dns.servers.remove("alidns");
        dns.servers.remove("114dns");

        assert!(migrate_builtin_domestic_resolvers(&mut config));
        let dns = config.dns.config.as_ref().unwrap();
        assert!(dns.servers.contains_key("alidns"));
        assert!(dns.servers.contains_key("114dns"));
        assert!(!migrate_builtin_domestic_resolvers(&mut config));
    }

    #[test]
    fn local_proxy_host_accepts_valid_ips_and_localhost_and_rejects_invalid_hosts() {
        for (raw, expected) in [
            ("127.0.0.1", "127.0.0.1"),
            (" 127.0.0.1 ", "127.0.0.1"),
            ("0.0.0.0", "0.0.0.0"),
            ("::1", "::1"),
            ("[::1]", "::1"),
            (" [::1] ", "::1"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("::ffff:127.0.0.1", "::ffff:127.0.0.1"),
            ("[::ffff:127.0.0.1]", "::ffff:127.0.0.1"),
            ("::", "::"),
            ("[::]", "::"),
            ("localhost", "localhost"),
            (" LOCALHOST ", "localhost"),
            ("192.168.1.5", "192.168.1.5"),
        ] {
            assert_eq!(validate_local_proxy_host(raw).unwrap(), expected, "{raw}");
            let patch: AppConfigPatch = serde_json::from_value(serde_json::json!({
                "localProxy": { "host": raw }
            }))
            .unwrap();
            let updated = prepare_update(&AppConfig::default(), patch).unwrap();
            assert_eq!(updated.local_proxy.host, expected, "{raw}");
        }

        for empty in ["", "   "] {
            let error = validate_local_proxy_host(empty).unwrap_err();
            assert_eq!(error.code, "invalid_argument");
            assert_eq!(error.message, "监听地址不能为空");
        }

        for invalid in [
            "-1",
            "abc",
            "999.0.0.1",
            "127.0.0.1:7890",
            "127.0.0.1 foo",
            "[::1",
            "::1]",
            "[127.0.0.1]",
            "[localhost]",
            "[LOCALHOST]",
        ] {
            let error = validate_local_proxy_host(invalid).unwrap_err();
            assert_eq!(error.code, "invalid_argument", "{invalid}");
            assert_eq!(
                error.message, "监听地址必须是有效的 IP 地址或 localhost",
                "{invalid}"
            );
            let patch: AppConfigPatch = serde_json::from_value(serde_json::json!({
                "localProxy": { "host": invalid }
            }))
            .unwrap();
            let patch_error = prepare_update(&AppConfig::default(), patch).unwrap_err();
            assert_eq!(patch_error.code, "invalid_argument", "{invalid}");
            assert_eq!(
                patch_error.message, "监听地址必须是有效的 IP 地址或 localhost",
                "{invalid}"
            );
        }

        for multicast in [
            "224.0.0.1",
            "239.255.255.250",
            "ff02::1",
            "[ff02::1]",
            "::ffff:224.0.0.1",
            "[::ffff:224.0.0.1]",
        ] {
            let error = validate_local_proxy_host(multicast).unwrap_err();
            assert_eq!(error.code, "invalid_argument", "{multicast}");
            assert_eq!(error.message, "监听地址不能是组播地址", "{multicast}");
        }
    }
}
