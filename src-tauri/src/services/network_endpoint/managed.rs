//! Bind kernel transactions to client-owned configuration preferences.
use super::{Action, Catalog, ControlInput, Directions, Persistence};
use crate::configuration::endpoints::{self, EndpointUpdate};
use crate::configuration::runtime_apply::{self, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::models::{app_config::AppConfig, core::CoreIpcOptions, proxy_config::ProxyConfig};
use crate::state::app_state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

mod addresses;

#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum ManagedAction {
    SetState { enabled: bool },
    SetDirections { directions: Directions },
    Restart {},
    ClearOverrides {},
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedInput {
    pub profile_id: String,
    pub endpoint_id: String,
    pub core_instance_id: String,
    pub action: ManagedAction,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedCatalog {
    #[serde(flatten)]
    pub catalog: Catalog,
    pub profile_id: Option<String>,
    pub editable_endpoint_ids: Vec<String>,
    pub local_override_ids: Vec<String>,
    pub configured_addresses: BTreeMap<String, Vec<String>>,
    pub restoration_targets: Vec<crate::models::endpoint_restoration::RestorationTarget>,
    pub restoration_unavailable_reason: Option<String>,
}

fn active(state: &AppState) -> AppResult<Option<(ProxyConfig, Value)>> {
    Ok(state
        .get_active_proxy_config()?
        .and_then(|profile| profile.content.clone().map(|content| (profile, content))))
}

pub async fn catalog(state: &AppState, options: CoreIpcOptions) -> AppResult<ManagedCatalog> {
    let catalog = super::catalog(options.clone()).await?;
    let mut active_pair = active(state)?;
    let (restoration_targets, restoration_unavailable_reason) =
        match crate::services::endpoint_restoration::remember_catalog(
            state,
            active_pair.as_ref().map(|(p, _)| p.id.as_str()),
            &catalog.endpoints,
            options.clone(),
        )
        .await
        {
            Ok(targets) => (targets, None),
            Err(error) => (Vec::new(), Some(error.message)),
        };

    let app = state.get_app_config()?;
    if let Some((_, source)) = active_pair.as_mut() {
        crate::configuration::user_endpoints::merge(source, &app.user_endpoints)?;
    }

    let mut editable_endpoint_ids = Vec::new();
    let mut local_override_ids = Vec::new();
    let mut configured_addresses = active_pair
        .as_ref()
        .map(|(_, source)| addresses::configured(source, &catalog.endpoints))
        .unwrap_or_default();

    // Project live Tailnet self_addresses for running Tailscale endpoints onto
    // the card summary so users don't have to open protocol details just to see
    // their assigned Tailnet IP. Failures are non-fatal and leave addresses empty.
    for row in &catalog.endpoints {
        let Some(endpoint_id) = row["endpoint_id"].as_str() else {
            continue;
        };
        if row["protocol"].as_str() != Some("tailscale")
            || row["state"].as_str() != Some("running")
            || configured_addresses.contains_key(endpoint_id)
        {
            continue;
        }
        let supports_details = row
            .pointer("/supported/operations")
            .and_then(Value::as_array)
            .is_some_and(|ops| ops.iter().any(|op| op.as_str() == Some("details")));
        if !supports_details {
            continue;
        }
        if let Ok(detail) = crate::kernel::zero::queries::query_value(
            serde_json::json!({"endpoint_details": {"endpoint_id": endpoint_id}}),
            "endpoint_details",
            Some(options.clone()),
        )
        .await
        {
            let addrs = addresses::from_tailscale_details(&detail);
            if !addrs.is_empty() {
                configured_addresses.insert(endpoint_id.to_owned(), addrs);
            }
        }
    }

    if let Some((proxy, source)) = &active_pair {
        for row in &catalog.endpoints {
            if endpoints::owns(source, row) {
                let Some(endpoint_id) = row["endpoint_id"].as_str() else {
                    continue;
                };
                if endpoints::has_override(&app, proxy, row) {
                    local_override_ids.push(endpoint_id.to_owned());
                }
                editable_endpoint_ids.push(endpoint_id.to_owned());
            }
        }
    }

    Ok(ManagedCatalog {
        catalog,
        profile_id: active_pair.map(|(p, _)| p.id),
        editable_endpoint_ids,
        local_override_ids,
        configured_addresses,
        restoration_targets,
        restoration_unavailable_reason,
    })
}

fn prepare(
    input: ManagedInput,
    proxy: &ProxyConfig,
    source: &Value,
    current: &Value,
    app: &AppConfig,
) -> AppResult<(ControlInput, EndpointUpdate)> {
    if proxy.id != input.profile_id {
        return Err(AppError::conflict(
            "endpoint",
            input.endpoint_id,
            "当前配置已切换或重载，请刷新端点",
        ));
    }
    super::wire::validate_endpoint(current)?;
    let action = match input.action {
        ManagedAction::SetState { enabled } => Action::SetState {
            enabled,
            persistence: Persistence::RuntimeOnly,
        },
        ManagedAction::SetDirections { directions } => Action::SetDirections {
            directions,
            persistence: Persistence::RuntimeOnly,
        },
        ManagedAction::Restart {} => Action::Restart {},
        ManagedAction::ClearOverrides {} => {
            if endpoints::has_override(app, proxy, current) {
                return Err(AppError::invalid_argument(
                    "端点存在客户端配置覆盖，请在端点页面恢复来源并应用",
                ));
            }
            Action::ClearOverrides {}
        }
    };
    let update = endpoints::apply_action_to_target(app, proxy, source, current, &action)?;
    Ok((
        ControlInput {
            endpoint_id: input.endpoint_id,
            core_instance_id: input.core_instance_id,
            action,
        },
        update,
    ))
}

fn publish_confirmed(
    result: AppResult<Value>,
    publish: impl FnOnce() -> AppResult<()>,
) -> AppResult<Value> {
    let confirmed = result?;
    publish().map_err(|error| AppError {
        code: "endpoint_preferences_unsaved",
        message: format!(
            "内核已生效，但本地覆盖保存失败；重启可能恢复原配置：{}",
            error.message
        ),
        details: Some(serde_json::json!({"endpoint": confirmed, "storageError": error.details})),
    })?;
    Ok(confirmed)
}

pub async fn control(
    state: &AppState,
    input: ManagedInput,
    options: CoreIpcOptions,
) -> AppResult<Value> {
    let (proxy, mut source) =
        active(state)?.ok_or_else(|| AppError::invalid_argument("请先选择一份配置"))?;
    let caps = crate::kernel::zero::queries::zero_capabilities(Some(options.clone())).await?;
    if !super::supports(&caps, "network_endpoint_control_v1") {
        return Err(super::unsupported("当前内核未声明端点控制能力"));
    }
    if matches!(input.action, ManagedAction::ClearOverrides {})
        && !super::supports(&caps, "network_endpoint_control_preconditions_v1")
    {
        return Err(super::unsupported("当前内核缺少安全恢复所需的实例前置条件"));
    }
    let current = super::get(&input.endpoint_id, options.clone()).await?;
    let previous = state.get_app_config()?;
    crate::configuration::user_endpoints::merge(&mut source, &previous.user_endpoints)?;
    let has_user_endpoint_policy = current
        .get("tag")
        .and_then(Value::as_str)
        .is_some_and(|tag| {
            previous.user_endpoints.iter().any(|row| {
                row["tag"].as_str() == Some(tag)
                    && crate::configuration::endpoint_policy::has_policy_or_dns(row)
            })
        });
    let (input, update) = prepare(input, &proxy, &source, &current, &previous)?;
    let changed = !matches!(input.action, Action::Restart {} | Action::ClearOverrides {});
    // Pre-validate candidate route/DNS/bypass/TUN plan before mutating kernel
    // or persistence so overlapping policies or TUN budget limits reject cleanly.
    if changed && has_user_endpoint_policy {
        let (candidate_app, candidate_proxy) = match &update {
            EndpointUpdate::App(next_app) => (next_app, &proxy),
            EndpointUpdate::Proxy(next_proxy) => (&previous, next_proxy),
            EndpointUpdate::None => (&previous, &proxy),
        };
        let log_path = crate::services::core_config::managed_core_log_path().ok();
        crate::configuration::compose::build_runtime_config(
            candidate_app,
            candidate_proxy,
            state.db().data_dir(),
            log_path.as_deref(),
        )?;
    }
    super::control_params(&input, &current, &caps)?;
    if changed && has_user_endpoint_policy {
        let rollback_update = match &update {
            EndpointUpdate::App(_) => Some(EndpointUpdate::App(previous.clone())),
            EndpointUpdate::Proxy(_) => Some(EndpointUpdate::Proxy(proxy.clone())),
            EndpointUpdate::None => None,
        };
        let endpoint_id = input.endpoint_id.clone();
        // Single atomic transaction: persist the updated endpoint state and
        // push one unified runtime config so endpoint state, derived routes,
        // derived DNS, and capture exclusions commit or roll back together
        // without double-applying to the kernel.
        endpoints::store_update(state, update)?;
        match runtime_apply::apply_active_locked(state, ApplyTrigger::AppSettingsChanged).await {
            Ok(outcome) => match outcome.status {
                runtime_apply::ApplyStatus::Succeeded
                | runtime_apply::ApplyStatus::NotSubmitted => {
                    return super::get(&endpoint_id, options).await;
                }
                runtime_apply::ApplyStatus::Failed => {
                    if let Some(prev) = rollback_update {
                        let _ = endpoints::store_update(state, prev);
                    }
                    let reason = outcome
                        .message
                        .unwrap_or_else(|| "联动路由、DNS 或接管策略应用失败".to_string());
                    return Err(AppError::internal(format!(
                        "端点状态及联动路由/DNS/绕过策略应用失败，已恢复原保存状态：{reason}"
                    )));
                }
                runtime_apply::ApplyStatus::Unknown | runtime_apply::ApplyStatus::InProgress => {
                    return Err(AppError {
                        code: "config_apply_uncertain",
                        message: outcome.message.unwrap_or_else(|| {
                            "端点状态及联动策略应用结果未确认，请刷新核对".to_string()
                        }),
                        details: None,
                    });
                }
            },
            Err(error) => {
                if error.code != "config_apply_uncertain" {
                    if let Some(prev) = rollback_update {
                        let _ = endpoints::store_update(state, prev);
                    }
                }
                return Err(error);
            }
        }
    }
    let result = super::direction_transition::apply(input, current, &caps, options).await;
    publish_confirmed(result, || {
        if changed {
            endpoints::store_update(state, update)
        } else {
            Ok(())
        }
    })
}
