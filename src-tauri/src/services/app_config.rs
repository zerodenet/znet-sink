//! Singleton `AppConfig` validation, persistence, and runtime-effect detection.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv6Addr};

use crate::configuration::runtime_apply::{self, ApplyOutcome, ApplyStatus, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppConfigPatch};
use crate::services::bypass;
use crate::services::common::normalize_optional;
use crate::state::app_state::AppState;

const LOG_LEVELS: &[&str] = &["trace", "debug", "info", "warn", "error"];
const THEMES: &[&str] = &["light", "dark", "system"];
const UI_MODES: &[&str] = &["lite", "pro"];
const CONFIGURABLE_UI_PAGES: &[&str] = &["overview", "debug"];
const MAX_WIDGETS_PER_PAGE: usize = 32;

pub fn get(state: &AppState) -> AppResult<AppConfig> {
    state.get_app_config()
}

pub fn replace(state: &AppState, next: AppConfig) -> AppResult<()> {
    let mut guard = state
        .app_config()
        .write()
        .map_err(|_| AppError::internal("app_config write lock poisoned"))?;
    state.db().save_app_config(&next)?;
    *guard = next;
    Ok(())
}

/// Persist validated client settings and, ONLY if runtime-relevant settings
/// changed, trigger the single `runtime_apply::apply_active` coordinator.
///
/// Changing UI preferences (theme, Lite/Pro mode, layout, language, logs,
/// update preferences) NEVER touches the kernel or proxy state.
pub async fn update_and_apply(
    state: &AppState,
    patch: AppConfigPatch,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    let _apply_guard = state.runtime_apply_lock().lock().await;
    let old = state.get_app_config()?;
    let next = prepare_update(&old, patch)?;
    if next == old {
        return Ok((next, None));
    }
    commit_and_apply_locked(state, old, next).await
}

/// Shared atomic persistence + runtime-apply boundary for all `AppConfig`
/// mutations (settings update, kernel settings import, local endpoint edits).
///
/// Invariants:
/// 1. Pre-validates TUN CIDR budgets and pure runtime composition BEFORE writing
///    to SQLite so deterministic rejections leave zero persisted garbage.
/// 2. Serializes on `runtime_apply_lock` when runtime-relevant settings change.
/// 3. On deterministic `ApplyStatus::Failed`, rolls back SQLite + `AppState` to
///    `old` so persisted state, runtime state, and UI receipt agree.
/// 4. On `ApplyStatus::Unknown`, never blindly rewrites SQLite.
pub async fn commit_and_apply(
    state: &AppState,
    old: AppConfig,
    next: AppConfig,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    if next == old {
        return Ok((next, None));
    }

    // Validate derived platform plans before any persistence or network side effects.
    let active = state.get_active_proxy_config()?;
    bypass::tun_exclude_cidrs_for_profile(&next, active.as_ref())?;
    let _ = bypass::system_proxy_bypass_for_profile(&next, active.as_ref())?;

    if !requires_runtime_apply(&old, &next) {
        replace(state, next.clone())?;
        return Ok((next, None));
    }

    let _apply_guard = state.runtime_apply_lock().lock().await;
    commit_and_apply_locked(state, old, next).await
}

/// Caller already holds `state.runtime_apply_lock()` (or its alias
/// `state.proxy_config_operation()`).
pub(crate) async fn commit_and_apply_locked(
    state: &AppState,
    old: AppConfig,
    next: AppConfig,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    if next == old {
        return Ok((next, None));
    }

    let active = state.get_active_proxy_config()?;
    bypass::tun_exclude_cidrs_for_profile(&next, active.as_ref())?;
    let next_proxy_bypass = bypass::system_proxy_bypass_for_profile(&next, active.as_ref())?;

    if !requires_runtime_apply(&old, &next) {
        replace(state, next.clone())?;
        return Ok((next, None));
    }

    runtime_apply::admitted_runtime(state)?;
    let dns_changed = old.dns != next.dns
        || old.dns_customized != next.dns_customized
        || old.dns_disabled != next.dns_disabled;
    if old.dns != next.dns || (old.dns_disabled && !next.dns_disabled) {
        let dns = serde_json::to_value(&next.dns)
            .map_err(|_| AppError::internal("failed to serialize client DNS settings"))?;
        crate::configuration::dns::validate_kernel_dns_shape(&dns)?;
    }

    // Pre-check pure runtime composition against the current active profile
    // before mutating SQLite, preventing invalid detours/conflicts from landing on disk.
    if let Some(active) = active {
        if active.content.is_some() {
            let log_path = crate::services::core_config::managed_core_log_path().ok();
            let bundle = crate::configuration::compose::build_runtime_config(
                &next,
                &active,
                state.db().data_dir(),
                log_path.as_deref(),
            )?;
            if dns_changed {
                crate::configuration::compose::validate_kernel_candidate(&bundle)?;
            }
        }
    }

    replace(state, next.clone())?;

    let outcome =
        match runtime_apply::apply_active_locked(state, ApplyTrigger::AppSettingsChanged).await {
            Ok(outcome) => outcome,
            Err(error) => {
                if error.code != "config_apply_uncertain" {
                    let _ = replace(state, old);
                }
                return Err(error);
            }
        };

    reconcile_post_apply(state, old, next, next_proxy_bypass, outcome)
}

fn reconcile_post_apply(
    state: &AppState,
    old: AppConfig,
    next: AppConfig,
    next_proxy_bypass: Vec<String>,
    mut outcome: ApplyOutcome,
) -> AppResult<(AppConfig, Option<ApplyOutcome>)> {
    match outcome.status {
        ApplyStatus::Succeeded => Ok((next, Some(outcome))),
        ApplyStatus::NotSubmitted => {
            // Even when the kernel is not running, keep an already-owned OS system
            // proxy in sync with updated host/port/bypass rules.
            let proxy_changed = old.system_proxy.local_proxy != next.system_proxy.local_proxy
                || old.system_proxy.bypass_rules != next.system_proxy.bypass_rules
                || old.user_endpoints != next.user_endpoints;
            if proxy_changed {
                if let Err(error) = crate::capture::system_proxy::retarget_if_enabled_with_bypass(
                    &next.system_proxy.local_proxy.host,
                    next.system_proxy.local_proxy.port,
                    &next_proxy_bypass,
                ) {
                    if let Err(rollback_err) = replace(state, old) {
                        return Err(AppError {
                            code: "config_apply_uncertain",
                            message: format!(
                                "更新系统代理绕过规则失败（{}），且恢复已保存配置失败（{}）",
                                error.message, rollback_err.message
                            ),
                            details: None,
                        });
                    }
                    return Err(AppError::internal(format!(
                        "更新系统代理绕过规则失败，已恢复原保存配置：{}",
                        error.message
                    )));
                }
            }
            Ok((next, Some(outcome)))
        }
        ApplyStatus::Failed => {
            let reason = outcome
                .message
                .clone()
                .unwrap_or_else(|| "内核或接管层拒绝应用候选配置".to_string());
            match replace(state, old.clone()) {
                Ok(()) => {
                    outcome.message =
                        Some(format!("应用失败，已恢复原保存配置与运行状态：{reason}"));
                    Ok((old, Some(outcome)))
                }
                Err(rollback_err) => Err(AppError {
                    code: "config_apply_uncertain",
                    message: format!(
                        "运行应用失败（{reason}），且恢复已保存配置失败（{}）",
                        rollback_err.message
                    ),
                    details: None,
                }),
            }
        }
        ApplyStatus::Unknown | ApplyStatus::InProgress => {
            // Do not blindly rewrite persisted state when runtime outcome is uncertain.
            Ok((next, Some(outcome)))
        }
    }
}

pub fn requires_runtime_apply(old: &AppConfig, next: &AppConfig) -> bool {
    let tun_params_changed = old.system_proxy.tun.name != next.system_proxy.tun.name
        || old.system_proxy.tun.tag != next.system_proxy.tun.tag
        || old.system_proxy.tun.addr != next.system_proxy.tun.addr
        || old.system_proxy.tun.secondary_addr != next.system_proxy.tun.secondary_addr
        || old.system_proxy.tun.mtu != next.system_proxy.tun.mtu
        || old.system_proxy.tun.include_cidrs != next.system_proxy.tun.include_cidrs
        || old.system_proxy.tun.dual_stack != next.system_proxy.tun.dual_stack
        || old.system_proxy.tun.dns_hijack != next.system_proxy.tun.dns_hijack
        || old.system_proxy.tun.sniff != next.system_proxy.tun.sniff
        || old.system_proxy.tun.sniff_override_destination
            != next.system_proxy.tun.sniff_override_destination;
    // Exclude `tun.enabled` and `cleanup_proxy_on_exit` — neither changes the
    // generated Zero runtime config, TUN parameters, or system proxy bypass.
    old.system_proxy.local_proxy != next.system_proxy.local_proxy
        || old.system_proxy.bypass_rules != next.system_proxy.bypass_rules
        || tun_params_changed
        || old.dns != next.dns
        || old.dns_disabled != next.dns_disabled
        || old.dns_customized != next.dns_customized
        || old.hosts != next.hosts
        || old.user_endpoints != next.user_endpoints
        || old.user_rule_sets != next.user_rule_sets
        || old.user_route_rules != next.user_route_rules
        || old.core.url_test != next.core.url_test
        || old.core.udp_upstream_idle_timeout_seconds != next.core.udp_upstream_idle_timeout_seconds
}

pub fn prepare_update(current: &AppConfig, patch: AppConfigPatch) -> AppResult<AppConfig> {
    let mut config = current.clone();

    if let Some(ui) = patch.ui {
        if let Some(theme) = ui.theme {
            let t = theme.trim().to_ascii_lowercase();
            if !THEMES.contains(&t.as_str()) {
                return Err(AppError::invalid_argument(format!(
                    "unsupported theme '{t}'"
                )));
            }
            config.ui.theme = t;
        }
        if let Some(mode) = ui.ui_mode {
            let m = mode.trim().to_ascii_lowercase();
            if !UI_MODES.contains(&m.as_str()) {
                return Err(AppError::invalid_argument(format!(
                    "unsupported uiMode '{m}'"
                )));
            }
            config.ui.ui_mode = m;
        }
        if let Some(lang) = ui.language {
            let l = lang.trim().to_string();
            if l.is_empty() {
                return Err(AppError::invalid_argument("ui.language must not be empty"));
            }
            config.ui.language = l;
        }
        if let Some(v) = ui.sidebar_collapsed {
            config.ui.sidebar_collapsed = v;
        }
        if let Some(keys) = ui.hidden_menu_keys {
            config.ui.hidden_menu_keys = keys;
        }
        if let Some(v) = ui.endpoints_menu_visible {
            config.ui.endpoints_menu_visible = v;
        }
        if let Some(v) = ui.traffic_ball_enabled {
            config.ui.traffic_ball_enabled = v;
        }
        if let Some(v) = ui.tray_rate_enabled {
            config.ui.tray_rate_enabled = v;
        }
        if let Some(route) = ui.default_route {
            config.ui.default_route = normalize_optional(route);
        }
        if let Some(pages) = ui.pages {
            let mut normalized = std::collections::BTreeMap::new();
            for (page_id, page_cfg) in pages {
                let id = page_id.trim().to_ascii_lowercase();
                if !CONFIGURABLE_UI_PAGES.contains(&id.as_str()) {
                    return Err(AppError::invalid_argument(format!(
                        "unsupported configurable UI page '{id}'"
                    )));
                }
                let mut widgets = Vec::new();
                for widget in page_cfg.widgets {
                    let widget = widget.trim().to_string();
                    if widget.is_empty() || widgets.contains(&widget) {
                        continue;
                    }
                    if widgets.len() >= MAX_WIDGETS_PER_PAGE {
                        return Err(AppError::invalid_argument(format!(
                            "ui.pages.{id}.widgets exceeds maximum ({MAX_WIDGETS_PER_PAGE})"
                        )));
                    }
                    widgets.push(widget);
                }
                normalized.insert(id, crate::models::app_config::AppUiPageConfig { widgets });
            }
            config.ui.pages = normalized;
        }
    }

    if let Some(startup) = patch.startup {
        if let Some(v) = startup.auto_start {
            config.startup.auto_start = v;
        }
        if let Some(v) = startup.auto_connect {
            config.startup.auto_connect = v;
        }
        if let Some(v) = startup.mobile_notifications_enabled {
            config.startup.mobile_notifications_enabled = v;
        }
    }

    if let Some(core) = patch.core {
        if let Some(v) = core.executable_path {
            config.core.executable_path = normalize_optional(v);
        }
        if let Some(v) = core.download_url {
            config.core.download_url = normalize_optional(v);
        }
        if let Some(v) = core.working_dir {
            config.core.working_dir = normalize_optional(v);
        }
        if let Some(v) = core.socket {
            config.core.socket = normalize_optional(v);
        }
        if let Some(urls) = core.network_probe_urls {
            config.core.network_probe_urls = urls
                .into_iter()
                .map(|u| u.trim().to_string())
                .filter(|u| !u.is_empty())
                .collect();
        }
        if let Some(url_test) = core.url_test {
            if let Some(url) = url_test.url {
                let u = url.trim().to_string();
                if !(u.starts_with("http://") || u.starts_with("https://")) {
                    return Err(AppError::invalid_argument(
                        "urlTest.url must start with http:// or https://",
                    ));
                }
                config.core.url_test.url = u;
            }
            if let Some(tol) = url_test.tolerance_ms {
                if tol > 60_000 {
                    return Err(AppError::invalid_argument(
                        "urlTest.toleranceMs must be <= 60000",
                    ));
                }
                config.core.url_test.tolerance_ms = tol;
            }
        }
        if let Some(timeout) = core.udp_upstream_idle_timeout_seconds {
            if !(5..=3600).contains(&timeout) {
                return Err(AppError::invalid_argument(
                    "udpUpstreamIdleTimeoutSeconds must be between 5 and 3600",
                ));
            }
            config.core.udp_upstream_idle_timeout_seconds = timeout;
        }
    }

    if let Some(logs) = patch.logs {
        if let Some(level) = logs.level {
            let l = level.trim().to_ascii_lowercase();
            if !LOG_LEVELS.contains(&l.as_str()) {
                return Err(AppError::invalid_argument(format!(
                    "unsupported log level '{l}'"
                )));
            }
            config.logs.level = l;
        }
        if let Some(max) = logs.max_entries {
            if !(50..=50_000).contains(&max) {
                return Err(AppError::invalid_argument(
                    "logs.maxEntries must be between 50 and 50000",
                ));
            }
            config.logs.max_entries = max;
        }
    }

    if let Some(update) = patch.update {
        config.update = update;
    }

    if let Some(sp) = patch.system_proxy {
        if let Some(lp) = sp.local_proxy {
            if let Some(host) = lp.host {
                config.system_proxy.local_proxy.host = validate_local_proxy_host(&host)?;
            }
            if let Some(port) = lp.port {
                validate_port(port, "localProxy.port")?;
                config.system_proxy.local_proxy.port = port;
            }
        }
        if let Some(cleanup) = sp.cleanup_proxy_on_exit {
            config.system_proxy.cleanup_proxy_on_exit = cleanup;
        }
        if let Some(rules) = sp.bypass_rules {
            config.system_proxy.bypass_rules = bypass::normalize_rules(&rules)?;
        }
        if let Some(tun) = sp.tun {
            if let Some(v) = tun.enabled {
                config.system_proxy.tun.enabled = v;
            }
            if let Some(name) = tun.name {
                config.system_proxy.tun.name = normalize_optional(name);
            }
            if let Some(tag) = tun.tag {
                let t = tag.trim().to_string();
                if t.is_empty() {
                    return Err(AppError::invalid_argument("tun.tag must not be empty"));
                }
                config.system_proxy.tun.tag = t;
            }
            if let Some(addr) = tun.addr {
                validate_cidr(&addr, "tun.addr")?;
                config.system_proxy.tun.addr = addr.trim().to_string();
            }
            if let Some(secondary) = tun.secondary_addr {
                let normalized = normalize_optional(secondary);
                if let Some(ref s) = normalized {
                    validate_cidr(s, "tun.secondaryAddr")?;
                }
                config.system_proxy.tun.secondary_addr = normalized;
            }
            if let Some(mtu) = tun.mtu {
                if !(576..=9000).contains(&mtu) {
                    return Err(AppError::invalid_argument(
                        "tun.mtu must be between 576 and 9000",
                    ));
                }
                config.system_proxy.tun.mtu = mtu;
            }
            if let Some(cidrs) = tun.include_cidrs {
                for cidr in &cidrs {
                    validate_cidr(cidr, "tun.includeCidrs")?;
                }
                config.system_proxy.tun.include_cidrs = cidrs;
            }
            if let Some(v) = tun.dual_stack {
                config.system_proxy.tun.dual_stack = v;
            }
            if let Some(v) = tun.dns_hijack {
                config.system_proxy.tun.dns_hijack = v;
            }
            if let Some(v) = tun.sniff {
                config.system_proxy.tun.sniff = Some(v);
            }
            if let Some(v) = tun.sniff_override_destination {
                config.system_proxy.tun.sniff_override_destination = Some(v);
            }
            if let Some(mode) = tun.app_bypass_mode {
                config.system_proxy.tun.app_bypass_mode = normalize_app_bypass_mode(&mode)?;
            }
            if let Some(packages) = tun.app_bypass_packages {
                config.system_proxy.tun.app_bypass_packages =
                    normalize_app_bypass_packages(packages)?;
            }
        }
    }

    if let Some(dns) = patch.dns {
        dns.validate_client_shape()?;
        config.dns = dns;
        config.dns_customized = patch.dns_customized.unwrap_or(true);
    } else if let Some(dns_customized) = patch.dns_customized {
        config.dns_customized = dns_customized;
    }
    if let Some(disabled) = patch.dns_disabled {
        config.dns_disabled = disabled;
    }

    if let Some(hosts) = patch.hosts {
        config.hosts = crate::models::hosts::validate_client_hosts_config(&hosts)?;
    }

    // Enforce TUN exclude CIDR coalesced budget before any persistence or network side effects.
    bypass::tun_exclude_cidrs(&config)?;
    bypass::system_proxy_bypass(&config)?;

    Ok(config)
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

fn validate_cidr(value: &str, field: &str) -> AppResult<()> {
    let trimmed = value.trim();
    let Some((ip, prefix)) = trimmed.split_once('/') else {
        return Err(AppError::invalid_argument(format!(
            "{field} must be a valid CIDR (e.g. 10.66.0.1/30)"
        )));
    };
    let ip = ip
        .parse::<IpAddr>()
        .map_err(|_| AppError::invalid_argument(format!("{field} contains an invalid IP")))?;
    let prefix = prefix
        .parse::<u8>()
        .map_err(|_| AppError::invalid_argument(format!("{field} contains an invalid prefix")))?;
    let valid = match ip {
        IpAddr::V4(_) => prefix <= 32,
        IpAddr::V6(_) => prefix <= 128,
    };
    if !valid {
        return Err(AppError::invalid_argument(format!(
            "{field} prefix length out of range"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod f1_config_tests {
    use super::*;

    #[test]
    fn dns_flags_require_apply_and_preserve_unpatched_preferences() {
        let base = AppConfig::default();
        let next = prepare_update(
            &base,
            AppConfigPatch {
                dns_disabled: Some(!base.dns_disabled),
                ..Default::default()
            },
        )
        .unwrap();
        assert_ne!(next.dns_disabled, base.dns_disabled);
        assert_eq!(next.dns_customized, base.dns_customized);
        assert!(requires_runtime_apply(&base, &next));
        let preferred = prepare_update(
            &next,
            AppConfigPatch {
                dns_customized: Some(!next.dns_customized),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(preferred.dns_disabled, next.dns_disabled);
        assert!(requires_runtime_apply(&next, &preferred));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::app_config::{AppConfigPatch, AppSystemProxyConfigPatch};
    use crate::models::proxy_config::ProxyConfig;
    use serde_json::json;

    #[test]
    fn android_vpn_plan_validates_packages_and_saves_without_forcing_runtime_apply() {
        let app = AppConfig::default();
        let valid: AppConfigPatch = serde_json::from_value(json!({"systemProxy": {"tun": {
            "appBypassMode": " Whitelist ",
            "appBypassPackages": [" com.example.valid ", "com.example.valid"],
        }}}))
        .unwrap();
        let next = prepare_update(&app, valid).unwrap();
        assert_eq!(next.system_proxy.tun.app_bypass_mode, "whitelist");
        assert_eq!(
            next.system_proxy.tun.app_bypass_packages,
            vec!["com.example.valid"]
        );
        assert!(!requires_runtime_apply(&app, &next));

        let invalid: AppConfigPatch = serde_json::from_value(json!({"systemProxy": {"tun": {
            "appBypassPackages": ["com.example/invalid"],
        }}}))
        .unwrap();
        assert!(prepare_update(&next, invalid).is_err());
        assert_eq!(
            next.system_proxy.tun.app_bypass_packages,
            vec!["com.example.valid"]
        );
    }

    #[test]
    fn toggling_tun_enabled_or_cleanup_on_exit_does_not_trigger_runtime_config_apply() {
        let old = AppConfig::default();
        let mut next = old.clone();
        next.system_proxy.tun.enabled = !old.system_proxy.tun.enabled;
        next.system_proxy.cleanup_proxy_on_exit = !old.system_proxy.cleanup_proxy_on_exit;
        assert!(!requires_runtime_apply(&old, &next));

        let mut next_mtu = old.clone();
        next_mtu.system_proxy.tun.mtu = 1400;
        assert!(requires_runtime_apply(&old, &next_mtu));
    }

    #[tokio::test]
    async fn over_budget_bypass_rules_are_rejected_before_db_write() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let original = state.get_app_config().unwrap();

        let too_many: Vec<String> = (0u32..129)
            .map(|i| format!("10.220.{}.{}/32", (i * 2) / 256, (i * 2) % 256))
            .collect();
        let err = update_and_apply(
            &state,
            AppConfigPatch {
                system_proxy: Some(AppSystemProxyConfigPatch {
                    bypass_rules: Some(too_many),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(err.message.contains("129"));
        assert!(err.message.contains("128"));

        // Neither in-memory state nor SQLite should contain the rejected candidate.
        assert_eq!(state.get_app_config().unwrap(), original);
        assert_eq!(state.db().load_all().unwrap().app_config, original);
    }

    #[tokio::test]
    async fn composition_rejection_prevents_persisting_invalid_dns_detour() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let mut cfg = ProxyConfig {
            preserve_rules: None,
            id: "p1".into(),
            name: "Profile 1".into(),
            position: 0,
            content: Some(json!({
                "outbounds": [{ "tag": "proxy" }],
                "route": { "final": { "type": "route", "outbound": "proxy" } }
            })),
            subscription: None,
            selections: Default::default(),
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut cfg, None, true)
            .unwrap();
        state.sync_memory_from_db().unwrap();
        let app = state.get_app_config().unwrap();

        let mut bad_dns = app.dns.clone();
        bad_dns.servers.insert(
            "broken".into(),
            crate::models::dns_config::ClientDnsServer::Udp {
                host: "192.168.1.180".into(),
                port: 53,
                bootstrap: Vec::new(),
                detour: Some("missing-endpoint".into()),
                extra: Default::default(),
            },
        );
        let err = update_and_apply(
            &state,
            AppConfigPatch {
                dns: Some(bad_dns),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(err.message.contains("missing-endpoint"));
        assert_eq!(state.get_app_config().unwrap(), app);
        assert_eq!(state.db().load_all().unwrap().app_config, app);
    }

    #[test]
    fn deterministic_apply_failure_rolls_back_db_and_memory_while_unknown_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let old = state.get_app_config().unwrap();
        let mut next = old.clone();
        next.system_proxy.bypass_rules = vec!["192.168.0.0/24".into()];
        replace(&state, next.clone()).unwrap();

        // Deterministic Failed -> restores `old` in both memory and SQLite.
        let failed = ApplyOutcome {
            status: ApplyStatus::Failed,
            trigger: ApplyTrigger::AppSettingsChanged,
            profile_id: Some("p1".into()),
            core_instance_id: None,
            config_revision: None,
            message: Some("TUN exclude CIDRs rejected".into()),
        };
        let (returned, out) = reconcile_post_apply(
            &state,
            old.clone(),
            next.clone(),
            vec!["192.168.0.*".into()],
            failed,
        )
        .unwrap();
        assert_eq!(returned, old);
        assert_eq!(state.get_app_config().unwrap(), old);
        assert_eq!(state.db().load_all().unwrap().app_config, old);
        assert!(out
            .unwrap()
            .message
            .unwrap()
            .contains("已恢复原保存配置与运行状态"));

        // Uncertain Unknown -> does not blindly overwrite persisted candidate.
        replace(&state, next.clone()).unwrap();
        let unknown = ApplyOutcome {
            status: ApplyStatus::Unknown,
            trigger: ApplyTrigger::AppSettingsChanged,
            profile_id: Some("p1".into()),
            core_instance_id: None,
            config_revision: None,
            message: Some("IPC timeout".into()),
        };
        let (returned_u, _) = reconcile_post_apply(
            &state,
            old.clone(),
            next.clone(),
            vec!["192.168.0.*".into()],
            unknown,
        )
        .unwrap();
        assert_eq!(returned_u, next);
        assert_eq!(state.db().load_all().unwrap().app_config, next);
    }

    #[test]
    fn ui_pages_overrides_validate_allowed_pages_and_never_trigger_runtime_apply() {
        let base = AppConfig::default();
        let mut pages = std::collections::BTreeMap::new();
        pages.insert(
            "overview".into(),
            crate::models::app_config::AppUiPageConfig {
                widgets: vec![
                    " kpi_strip ".into(),
                    "traffic_trend".into(),
                    "kpi_strip".into(),
                    "".into(),
                ],
            },
        );
        let next = prepare_update(
            &base,
            AppConfigPatch {
                ui: Some(crate::models::app_config::AppUiConfigPatch {
                    pages: Some(pages),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!requires_runtime_apply(&base, &next));
        assert_eq!(
            next.ui.pages.get("overview").unwrap().widgets,
            vec!["kpi_strip".to_string(), "traffic_trend".to_string()]
        );

        let mut invalid = std::collections::BTreeMap::new();
        invalid.insert(
            "profiles".into(),
            crate::models::app_config::AppUiPageConfig {
                widgets: vec!["kpi_strip".into()],
            },
        );
        let err = prepare_update(
            &base,
            AppConfigPatch {
                ui: Some(crate::models::app_config::AppUiConfigPatch {
                    pages: Some(invalid),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.message.contains("unsupported configurable UI page"));
    }

    #[test]
    fn changing_client_hosts_triggers_runtime_apply_and_validates_entries() {
        let base = AppConfig::default();
        let next = prepare_update(
            &base,
            AppConfigPatch {
                hosts: Some(crate::models::hosts::ClientHostsConfig {
                    entries: vec![crate::models::hosts::ClientHostsEntry {
                        id: "h1".into(),
                        pattern: "*.Corp.Internal.".into(),
                        addresses: vec!["10.10.0.5".into()],
                        enabled: true,
                        comment: None,
                    }],
                    mounted_files: Vec::new(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(requires_runtime_apply(&base, &next));
        assert_eq!(next.hosts.entries[0].pattern, "*.corp.internal");
    }

    #[test]
    fn saving_client_dns_marks_customized_and_explicit_reset_restores_p3_fallback() {
        let base = AppConfig::default();
        assert!(!base.dns_customized);

        let saved = prepare_update(
            &base,
            AppConfigPatch {
                dns: Some(base.dns.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(saved.dns_customized);
        assert!(requires_runtime_apply(&base, &saved));

        let reset = prepare_update(
            &saved,
            AppConfigPatch {
                dns: Some(crate::models::dns_config::ClientDnsConfig::recommended_default()),
                dns_customized: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!reset.dns_customized);
        assert!(requires_runtime_apply(&saved, &reset));
    }
}
