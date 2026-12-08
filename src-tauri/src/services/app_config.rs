//! Singleton `AppConfig` validation, persistence, and runtime-effect detection.

use std::net::IpAddr;

use crate::configuration::runtime_apply::{self, ApplyOutcome, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppConfigPatch};
use crate::services::bypass;
use crate::services::common::normalize_optional;
use crate::state::app_state::AppState;

const LOG_LEVELS: &[&str] = &["trace", "debug", "info", "warn", "error"];
const THEMES: &[&str] = &["light", "dark", "system"];
const UI_MODES: &[&str] = &["lite", "pro"];

pub fn get(state: &AppState) -> AppResult<AppConfig> {
    state.get_app_config()
}

pub fn replace(state: &AppState, next: AppConfig) -> AppResult<()> {
    state.db().save_app_config(&next)?;
    let mut guard = state
        .app_config()
        .write()
        .map_err(|_| AppError::internal("app_config write lock poisoned"))?;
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
    let old = state.get_app_config()?;
    let next = prepare_update(&old, patch)?;
    if next == old {
        return Ok((next, None));
    }

    replace(state, next.clone())?;

    let apply_outcome = if requires_runtime_apply(&old, &next) {
        Some(runtime_apply::apply_active(state, ApplyTrigger::AppSettingsChanged).await?)
    } else {
        None
    };

    Ok((next, apply_outcome))
}

pub fn requires_runtime_apply(old: &AppConfig, next: &AppConfig) -> bool {
    old.system_proxy != next.system_proxy
        || old.dns != next.dns
        || old.user_endpoints != next.user_endpoints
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
                let h = host.trim().to_string();
                if h.is_empty() {
                    return Err(AppError::invalid_argument(
                        "localProxy.host must not be empty",
                    ));
                }
                config.system_proxy.local_proxy.host = h;
            }
            if let Some(port) = lp.port {
                if port == 0 {
                    return Err(AppError::invalid_argument(
                        "localProxy.port must be between 1 and 65535",
                    ));
                }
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
        }
    }

    if let Some(dns) = patch.dns {
        dns.validate_client_shape()?;
        config.dns = dns;
    }

    Ok(config)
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
