//! Resolve client defaults without mutating a source profile or persisted defaults.
use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppTunConfig};
use crate::services::{bypass, common::lock, proxy_config};
use crate::state::app_state::AppState;
use serde_json::{json, Value};

fn bootstrap_empty_source() -> Value {
    // Bootstrap kernel runs with `inbounds: []` and no active proxy profile.
    json!({ "inbounds": [] })
}

pub(crate) fn has_active_content(state: &AppState) -> AppResult<bool> {
    Ok(lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .any(|p| p.active && p.content.as_ref().is_some_and(Value::is_object)))
}

pub(crate) fn source(state: &AppState) -> AppResult<Value> {
    Ok(current(state)?.1)
}

pub(crate) fn current(state: &AppState) -> AppResult<(AppConfig, Value)> {
    let app = lock(state.app_config(), "app_config")?.clone();
    let profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|p| p.active)
        .cloned();
    let active_with_content = profile.filter(|p| p.content.as_ref().is_some_and(Value::is_object));
    let id = active_with_content.as_ref().map(|p| p.id.as_str());
    let base = active_with_content
        .as_ref()
        .and_then(|p| p.content.clone())
        .unwrap_or_else(bootstrap_empty_source);
    super::local_edits::resolve(&app, id, &base)
}

pub(crate) fn current_for_read(state: &AppState) -> AppResult<(AppConfig, Value)> {
    let app = lock(state.app_config(), "app_config")?.clone();
    let profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|p| p.active)
        .cloned();
    let active_with_content = profile.filter(|p| p.content.as_ref().is_some_and(Value::is_object));
    let id = active_with_content.as_ref().map(|p| p.id.as_str());
    let base = active_with_content
        .as_ref()
        .and_then(|p| p.content.clone())
        .unwrap_or_else(bootstrap_empty_source);
    let cleaned = super::local_edits::sanitize_for_read_with_source(&app, id, Some(&base));
    super::local_edits::resolve(&cleaned, id, &base)
}

/// A hot config apply cannot silently retain an old command-owned TUN plan.
/// Check before publishing either the new runtime config or source profile.
pub(crate) async fn require_capture_compatible(
    state: &AppState,
    next: &Value,
    id: Option<&str>,
) -> AppResult<()> {
    let app = lock(state.app_config(), "app_config")?.clone();
    let (current_app, current_source) = current(state)?;
    let previous = tun_params_for(&current_app, &current_source, current_app.tun.clone())?;
    let (next_app, next) = super::local_edits::resolve(&app, id, next)?;
    let candidate = tun_params_for(&next_app, &next, next_app.tun.clone())?;
    if previous == candidate {
        return Ok(());
    }
    let options = crate::services::core_config::ipc_options_from_app_config(&app.core);
    let tun = crate::kernel::zero::runtime::tun_status(Some(options)).await?;
    if tun.enabled {
        return Err(AppError::conflict(
            "tun",
            "configuration",
            "新配置的 TUN 参数与当前不同；请先关闭 TUN，再切换或更新配置，随后重新开启 TUN",
        ));
    }
    Ok(())
}

pub(crate) fn endpoint_for(app: &AppConfig, source: &Value) -> AppResult<(String, u16)> {
    let mut effective = source.clone();
    proxy_config::project_endpoint(&mut effective, &app.local_proxy, app.overrides.listener)?;
    proxy_config::extract_local_proxy(&effective)
        .map(|v| (v.host, v.port))
        .ok_or_else(|| {
            AppError::invalid_argument("当前配置没有可用的本地代理入口；请检查配置中的 inbounds")
        })
}

pub(crate) fn endpoint(state: &AppState) -> AppResult<(String, u16)> {
    let (app, source) = current(state)?;
    endpoint_for(&app, &source)
}

pub(crate) fn endpoint_for_read(state: &AppState) -> AppResult<(String, u16)> {
    let (app, source) = current_for_read(state)?;
    endpoint_for(&app, &source)
}

/// Resolve the HTTP proxy URL for plugin network requests.
/// Prefers the live listener owned by the running managed kernel (avoiding stale
/// or un-reloaded ports when `reload_after_update == false`), and falls back to
/// sanitized read-only preferences only when no managed child is running.
#[cfg(not(target_os = "android"))]
pub(crate) fn plugin_network_proxy_url(state: &AppState) -> Option<String> {
    if let Some((host, port)) = state.runtime_host().running_http_proxy_endpoint() {
        return Some(crate::services::system_proxy::format_http_proxy_url(
            &host, port,
        ));
    }
    if state.runtime_host().owned_endpoint().is_some() {
        return None;
    }
    endpoint_for_read(state)
        .ok()
        .map(|(host, port)| crate::services::system_proxy::format_http_proxy_url(&host, port))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LocalHttpProxyEndpoint {
    Http { host: String, port: u16 },
    Socks5Only,
    Unavailable,
}

pub(crate) fn http_endpoint_from_config(config: &Value) -> LocalHttpProxyEndpoint {
    if let Some(endpoint) = proxy_config::extract_local_http_proxy(config) {
        return LocalHttpProxyEndpoint::Http {
            host: endpoint.host,
            port: endpoint.port,
        };
    }
    if proxy_config::extract_local_proxy(config).is_some() {
        return LocalHttpProxyEndpoint::Socks5Only;
    }
    LocalHttpProxyEndpoint::Unavailable
}

#[cfg(test)]
pub(crate) fn http_endpoint(state: &AppState) -> AppResult<LocalHttpProxyEndpoint> {
    let (app, source) = current(state)?;
    let mut effective = source.clone();
    proxy_config::project_endpoint(&mut effective, &app.local_proxy, app.overrides.listener)?;
    Ok(http_endpoint_from_config(&effective))
}

pub(crate) fn proxy_settings(state: &AppState) -> AppResult<(String, u16, Vec<String>)> {
    let app = lock(state.app_config(), "app_config")?.clone();
    proxy_settings_for(state, &app)
}

pub(crate) fn proxy_settings_for_read(state: &AppState) -> AppResult<(String, u16, Vec<String>)> {
    let (app, source) = current_for_read(state)?;
    let (host, port) = state
        .runtime_host()
        .running_local_proxy_endpoint()
        .map(Ok)
        .unwrap_or_else(|| endpoint_for(&app, &source))?;
    let native = if !app.overrides.bypass && source.pointer("/route/bypass").is_some() {
        vec![]
    } else {
        app.local_proxy.bypass.clone()
    };
    Ok((host, port, native))
}

pub(crate) fn proxy_settings_for(
    state: &AppState,
    app: &AppConfig,
) -> AppResult<(String, u16, Vec<String>)> {
    let profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|p| p.active)
        .cloned();
    let active_with_content = profile.filter(|p| p.content.as_ref().is_some_and(Value::is_object));
    let id = active_with_content.as_ref().map(|p| p.id.as_str());
    let base = active_with_content
        .as_ref()
        .and_then(|p| p.content.clone())
        .unwrap_or_else(bootstrap_empty_source);
    let (app, source) = super::local_edits::resolve(app, id, &base)?;
    let (host, port) = endpoint_for(&app, &source)?;
    // Arbitrary source bypass expressions remain enforced by Zero. Native
    // exceptions must never bypass a source policy using unrelated app defaults.
    let native = if !app.overrides.bypass && source.pointer("/route/bypass").is_some() {
        vec![]
    } else {
        app.local_proxy.bypass.clone()
    };
    Ok((host, port, native))
}

pub(crate) fn tun_params(state: &AppState, defaults: AppTunConfig) -> AppResult<Value> {
    let (app, source) = current(state)?;
    tun_params_for(&app, &source, defaults)
}

/// One MTU precedence shared by the editor, final display and TUN command plan.
pub(crate) fn effective_tun_mtu(app: &AppConfig, source: &Value) -> AppResult<u16> {
    let explicit = app.client_edits.as_ref().and_then(|v| v.get("tun.mtu"));
    if explicit.is_none() && app.overrides.tun {
        return Ok(app.tun.mtu);
    }
    let selected = explicit
        .or_else(|| source.pointer("/runtime/tun/mtu").filter(|v| !v.is_null()))
        .or_else(|| source.pointer("/runtime/network/mtu"));
    let mtu = selected
        .map(|v| v.as_u64().and_then(|n| u16::try_from(n).ok()))
        .unwrap_or(Some(1500))
        .filter(|m| *m >= 576)
        .ok_or_else(|| AppError::invalid_argument("MTU 必须是576到65535之间的整数"))?;
    Ok(mtu)
}

/// Effective sniffing flags shared across TUN parameters and managed local inbounds.
pub(crate) fn effective_tun_sniff(app: &AppConfig, source: &Value) -> (bool, bool) {
    let resolve_flag = |edit_key: &str, source_ptr: &str, default_val: bool| {
        if let Some(explicit) = app
            .client_edits
            .as_ref()
            .and_then(|edits| edits.get(edit_key))
            .and_then(Value::as_bool)
        {
            return explicit;
        }
        if app.overrides.tun {
            return default_val;
        }
        source
            .pointer(source_ptr)
            .and_then(Value::as_bool)
            .unwrap_or(default_val)
    };
    let sniff = resolve_flag("tun.sniff", "/runtime/tun/sniff", app.tun.sniff);
    let sniff_override_destination = resolve_flag(
        "tun.sniffOverrideDestination",
        "/runtime/tun/sniff_override_destination",
        app.tun.sniff_override_destination,
    );
    (sniff, sniff_override_destination)
}

/// Apply effective sniffing flags to every managed local listener (`mixed` / `http` / `socks5`).
pub(crate) fn apply_inbound_sniff(
    config: &mut Value,
    sniff: bool,
    sniff_override_destination: bool,
) -> AppResult<()> {
    let Some(inbounds) = config.get_mut("inbounds").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for inbound in inbounds.iter_mut() {
        let is_local_listener = matches!(
            inbound.pointer("/protocol/type").and_then(Value::as_str),
            Some("mixed" | "http" | "socks5")
        );
        if !is_local_listener {
            continue;
        }
        let obj = inbound
            .as_object_mut()
            .ok_or_else(|| AppError::invalid_argument("inbound must be an object"))?;
        obj.insert("sniff".to_string(), json!(sniff));
        obj.insert(
            "sniff_override_destination".to_string(),
            json!(sniff_override_destination),
        );
    }
    Ok(())
}

/// Resolve Android's DNS capture intent before the desktop TUN section is stripped.
/// The explicit client TUN preference is independent of DNS server and answer edits.
pub(crate) fn resolve_android_dns_hijack(
    composed_flag: Option<bool>,
    source: &Value,
    app: &AppConfig,
) -> Option<bool> {
    app.client_edits
        .as_ref()
        .and_then(|edits| edits.get("tun.dnsHijack"))
        .and_then(Value::as_bool)
        .or(composed_flag)
        .or_else(|| app.dns.enabled.then_some(app.dns.dns_hijack))
        .or_else(|| {
            if app.overrides.tun {
                Some(app.tun.dns_hijack)
            } else {
                source.pointer("/runtime/tun/dns_hijack").and_then(Value::as_bool)
            }
        })
}

pub(crate) fn tun_params_for(
    app: &AppConfig,
    source: &Value,
    defaults: AppTunConfig,
) -> AppResult<Value> {
    let mut params = crate::kernel::zero::runtime::build_tun_start_params(defaults);
    if !app.overrides.tun {
        if let Some(value) = source.pointer("/runtime/tun") {
            let values = value
                .as_object()
                .ok_or_else(|| AppError::invalid_argument("runtime.tun must be an object"))?;
            params.as_object_mut().unwrap().extend(values.clone());
            // The compatibility mask follows the selected CIDR unless explicitly supplied.
            if values.contains_key("addr") && !values.contains_key("mask") {
                let mut compatible = app.tun.clone();
                compatible.addr = params["addr"].as_str().unwrap_or("").to_owned();
                crate::services::app_config::normalize_tun_mask(&mut compatible);
                params["mask"] = json!(compatible.mask);
            }
        }
    }
    params["mtu"] = json!(effective_tun_mtu(app, source)?);
    let (sniff, sniff_override_destination) = effective_tun_sniff(app, source);
    params["sniff"] = json!(sniff);
    params["sniff_override_destination"] = json!(sniff_override_destination);
    let source_exclusions =
        !app.overrides.tun && source.pointer("/runtime/tun/exclude_cidrs").is_some();
    if app.overrides.bypass || !source_exclusions {
        let mut projected = app.clone();
        projected.tun.addr = params["addr"].as_str().unwrap_or("").to_owned();
        projected.tun.dual_stack = params["dual_stack"].as_bool().unwrap_or(true);
        bypass::normalize(&mut projected)?;
        let defaults = if !app.overrides.bypass && source.pointer("/route/bypass").is_some() {
            vec![]
        } else {
            projected.tun.exclude_cidrs
        };
        if app.overrides.bypass && source_exclusions {
            let existing = params["exclude_cidrs"].as_array_mut().ok_or_else(|| {
                AppError::invalid_argument("runtime.tun.exclude_cidrs must be an array")
            })?;
            for rule in defaults {
                let rule = json!(rule);
                if !existing.contains(&rule) {
                    existing.push(rule);
                }
            }
        } else {
            params["exclude_cidrs"] = json!(defaults);
        }
    }
    Ok(params)
}

#[cfg(test)]
#[path = "preferences_tests.rs"]
mod tests;

pub(crate) fn apply_bypass(config: &mut Value, source: &Value, app: &AppConfig) -> AppResult<()> {
    if !app.overrides.bypass && config.pointer("/route/bypass").is_some() {
        return Ok(());
    }
    // Supplying a bypass default must not rewrite an existing DNS or TUN block.
    let dns = source
        .pointer("/runtime/dns")
        .and_then(|_| config.pointer("/runtime/dns"))
        .cloned();
    let tun = config.pointer("/runtime/tun").cloned();
    bypass::apply(config, app)?;
    if !app.overrides.bypass {
        if let Some(dns) = dns {
            config["runtime"]["dns"] = dns;
        }
        if let Some(tun) = tun {
            config["runtime"]["tun"] = tun;
        }
    }
    Ok(())
}
