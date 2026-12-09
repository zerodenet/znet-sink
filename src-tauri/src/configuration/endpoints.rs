//! Client-owned sparse endpoint preferences, stored directly on each `ProxyConfig`
//! (for proxy-config-defined endpoints) or on `AppConfig.user_endpoints` (for
//! client-owned user endpoints).

use crate::errors::{AppError, AppResult};
use crate::models::{
    app_config::AppConfig,
    proxy_config::{EndpointDirections, EndpointPreference, ProxyConfig},
};
use crate::services::network_endpoint::Action;
use crate::state::app_state::AppState;
use serde_json::Value;

pub(crate) enum EndpointUpdate {
    None,
    App(AppConfig),
    Proxy(ProxyConfig),
}

pub(crate) fn owns(source: &Value, endpoint: &Value) -> bool {
    source
        .get("endpoints")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter()
                .filter(|row| {
                    row["tag"] == endpoint["tag"]
                        && row.pointer("/protocol/type") == endpoint.get("protocol")
                        && row["tag"].as_str().is_some_and(|tag| !tag.is_empty())
                })
                .count()
                == 1
        })
}

pub(crate) fn has_override(app: &AppConfig, proxy: &ProxyConfig, endpoint: &Value) -> bool {
    let is_user_endpoint = app.user_endpoints.iter().any(|row| {
        row["tag"] == endpoint["tag"] && row.pointer("/protocol/type") == endpoint.get("protocol")
    });
    if is_user_endpoint {
        return true;
    }
    endpoint["tag"]
        .as_str()
        .and_then(|tag| proxy.endpoint_preferences.get(tag))
        .is_some_and(|pref| Some(pref.protocol.as_str()) == endpoint["protocol"].as_str())
}

pub(crate) fn apply_action_to_target(
    app: &AppConfig,
    proxy: &ProxyConfig,
    source: &Value,
    endpoint: &Value,
    action: &Action,
) -> AppResult<EndpointUpdate> {
    if let Action::SetDirections { directions, .. } = action {
        directions.validate()?;
    }
    if !owns(source, endpoint) {
        return Err(AppError::conflict(
            "endpoint",
            "",
            "端点不属于当前配置的端点声明，请刷新",
        ));
    }
    if matches!(action, Action::Restart {} | Action::ClearOverrides {}) {
        return Ok(EndpointUpdate::None);
    }

    // 1. Client-owned user endpoint lives in AppConfig.user_endpoints
    let mut next_app = app.clone();
    if let Some(row) = next_app.user_endpoints.iter_mut().find(|row| {
        row["tag"] == endpoint["tag"] && row.pointer("/protocol/type") == endpoint.get("protocol")
    }) {
        match action {
            Action::SetState { enabled, .. } => row["enabled"] = Value::Bool(*enabled),
            Action::SetDirections { directions, .. } => {
                row["directions"] = serde_json::to_value(directions)
                    .map_err(|e| AppError::internal(e.to_string()))?;
            }
            _ => return Err(AppError::invalid_argument("不支持的用户端点操作")),
        }
        super::user_endpoints::validate(&next_app.user_endpoints)?;
        return Ok(EndpointUpdate::App(next_app));
    }

    // 2. Proxy-config endpoint preference lives directly on ProxyConfig.endpoint_preferences
    let mut next_proxy = proxy.clone();
    let tag = endpoint["tag"]
        .as_str()
        .ok_or_else(|| AppError::invalid_argument("端点标签缺失"))?;
    let protocol = endpoint["protocol"]
        .as_str()
        .ok_or_else(|| AppError::invalid_argument("端点协议缺失"))?;
    let preference = next_proxy
        .endpoint_preferences
        .entry(tag.to_string())
        .or_default();
    if preference.protocol != protocol {
        *preference = EndpointPreference {
            protocol: protocol.to_string(),
            ..Default::default()
        };
    }
    match action {
        Action::SetState { enabled, .. } => preference.enabled = Some(*enabled),
        Action::SetDirections { directions, .. } => {
            preference.directions = Some(EndpointDirections {
                inbound: Some(directions.inbound),
                outbound: Some(directions.outbound),
            });
        }
        _ => return Err(AppError::invalid_argument("不支持的端点本地覆盖操作")),
    }
    next_proxy.updated_at_unix_ms = crate::services::common::now_unix_ms();
    next_proxy.revision = next_proxy.revision.saturating_add(1);
    Ok(EndpointUpdate::Proxy(next_proxy))
}

/// Remove one protocol-bound preference from `ProxyConfig.endpoint_preferences`.
pub(crate) fn restore_proxy_endpoint(
    proxy: &ProxyConfig,
    source: &Value,
    endpoint: &Value,
) -> AppResult<ProxyConfig> {
    if endpoint
        .pointer("/configuration/origin")
        .and_then(Value::as_str)
        != Some("canonical")
        || !owns(source, endpoint)
    {
        return Err(AppError::conflict(
            "endpoint",
            "",
            "端点来源归属未确认，仅可观测",
        ));
    }
    let tag = endpoint["tag"]
        .as_str()
        .ok_or_else(|| AppError::invalid_argument("端点标签缺失"))?;
    if !proxy
        .endpoint_preferences
        .get(tag)
        .is_some_and(|pref| Some(pref.protocol.as_str()) == endpoint["protocol"].as_str())
    {
        return Err(AppError::conflict(
            "endpoint",
            tag,
            "端点协议或覆盖已变化，请刷新",
        ));
    }
    let mut next_proxy = proxy.clone();
    next_proxy.endpoint_preferences.remove(tag);
    next_proxy.updated_at_unix_ms = crate::services::common::now_unix_ms();
    next_proxy.revision = next_proxy.revision.saturating_add(1);
    Ok(next_proxy)
}

pub(crate) fn store_update(state: &AppState, update: EndpointUpdate) -> AppResult<()> {
    match update {
        EndpointUpdate::None => Ok(()),
        EndpointUpdate::App(app) => crate::services::app_config::replace(state, app),
        EndpointUpdate::Proxy(mut proxy) => {
            state.db().upsert_proxy_config(&mut proxy, None, false)?;
            state.sync_memory_from_db()
        }
    }
}

#[cfg(test)]
#[path = "endpoints_tests.rs"]
mod tests;
