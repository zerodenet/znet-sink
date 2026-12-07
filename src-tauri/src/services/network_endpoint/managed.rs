//! Bind kernel transactions to client-owned configuration preferences.
use super::{Action, Catalog, ControlInput, Directions, Persistence};
use crate::configuration::endpoints;
use crate::errors::{AppError, AppResult};
use crate::models::{app_config::AppConfig, core::CoreIpcOptions};
use crate::services::common::lock;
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
    pub config_revision: u64,
    pub endpoint_id: String,
    pub core_instance_id: String,
    pub expected_intent_revision: u64,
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
fn active(state: &AppState) -> AppResult<Option<(String, Value)>> {
    Ok(lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.active)
        .and_then(|profile| {
            profile
                .content
                .clone()
                .map(|content| (profile.id.clone(), content))
        }))
}
pub async fn catalog(state: &AppState, options: CoreIpcOptions) -> AppResult<ManagedCatalog> {
    let catalog = super::catalog(options.clone()).await?;
    let mut source = active(state)?;
    let (restoration_targets, restoration_unavailable_reason) =
        match crate::services::endpoint_restoration::remember_catalog(
            state,
            source.as_ref().map(|(id, _)| id.as_str()),
            &catalog.endpoints,
            options,
        )
        .await
        {
            Ok(targets) => (targets, None),
            Err(_) => (
                Vec::new(),
                Some("来源恢复的配置回执或绑定尚未确认，请先核对工作区并刷新端点".into()),
            ),
        };
    let app = lock(state.app_config(), "app_config")?;
    if let Some((_, source)) = source.as_mut() {
        crate::configuration::user_endpoints::merge(source, &app.user_endpoints)?;
    }
    let mut editable_endpoint_ids = Vec::new();
    let mut local_override_ids = Vec::new();
    let configured_addresses = source
        .as_ref()
        .map(|(_, source)| addresses::configured(source, &catalog.endpoints))
        .unwrap_or_default();
    if let Some((id, source)) = &source {
        for row in &catalog.endpoints {
            if endpoints::owns(source, row) {
                let endpoint_id = row["endpoint_id"].as_str().unwrap().to_owned();
                if endpoints::has_override(&app, id, row) {
                    local_override_ids.push(endpoint_id.clone());
                }
                editable_endpoint_ids.push(endpoint_id);
            }
        }
    }
    Ok(ManagedCatalog {
        catalog,
        profile_id: source.map(|(id, _)| id),
        editable_endpoint_ids,
        local_override_ids,
        configured_addresses,
        restoration_targets,
        restoration_unavailable_reason,
    })
}
fn prepare(
    input: ManagedInput,
    profile: &str,
    source: &Value,
    current: &Value,
    app: &AppConfig,
) -> AppResult<(ControlInput, AppConfig, u64)> {
    if profile != input.profile_id
        || current["config_revision"].as_u64() != Some(input.config_revision)
    {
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
            if endpoints::has_override(app, profile, current) {
                return Err(AppError::invalid_argument(
                    "端点存在客户端配置覆盖，请在配置工作区恢复来源并应用",
                ));
            }
            Action::ClearOverrides {}
        }
    };
    let next = endpoints::candidate(app, profile, source, current, &action)?;
    Ok((
        ControlInput {
            endpoint_id: input.endpoint_id,
            core_instance_id: input.core_instance_id,
            expected_intent_revision: input.expected_intent_revision,
            action,
        },
        next,
        input.config_revision,
    ))
}
fn publish_confirmed(
    result: AppResult<Value>,
    publish: impl FnOnce() -> AppResult<()>,
) -> AppResult<Value> {
    // A timeout or failed reconciliation must never create a saved intent.
    let confirmed = result?;
    publish().map_err(|error| AppError {
        code: "endpoint_preferences_unsaved",
        message: format!(
            "内核已生效，但本地覆盖保存失败；重启可能恢复原配置：{}",
            error.message
        ),
        details: Some(serde_json::json!({"endpoint":confirmed,"storageError":error.details})),
    })?;
    Ok(confirmed)
}
pub async fn control(
    state: &AppState,
    input: ManagedInput,
    options: CoreIpcOptions,
) -> AppResult<Value> {
    let (profile, mut source) =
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
    let previous = lock(state.app_config(), "app_config")?.clone();
    crate::configuration::user_endpoints::merge(&mut source, &previous.user_endpoints)?;
    let has_user_endpoint_dns = current
        .get("tag")
        .and_then(Value::as_str)
        .is_some_and(|tag| {
            previous
                .user_endpoints
                .iter()
                .any(|row| row["tag"].as_str() == Some(tag) && row.get("dns").is_some())
        });
    let (input, next, revision) = prepare(input, &profile, &source, &current, &previous)?;
    let changed = !matches!(input.action, Action::Restart {} | Action::ClearOverrides {});
    super::control_params(&input, &current, &caps)?;
    let result =
        super::direction_transition::apply(input, current, &caps, options.clone(), revision).await;
    let confirmed = publish_confirmed(result, || {
        if changed {
            endpoints::store(state, next)
        } else {
            Ok(())
        }
    })?;
    // When a user-imported endpoint carries a `dns` block, toggling its enabled
    // state or outbound direction changes the projected `runtime.dns` servers
    // and default_server. Re-apply runtime config immediately so DNS does not
    // blackhole on a stopped endpoint until the next kernel restart.
    if changed && has_user_endpoint_dns {
        if let Err(error) = crate::services::core_config::apply_active_runtime(state, options).await
        {
            crate::services::file_logger::line(&format!(
                "endpoint control: endpoint DNS sync warning after toggle: {}",
                error.message
            ));
        }
    }
    Ok(confirmed)
}

#[cfg(test)]
#[path = "managed_tests.rs"]
mod tests;
