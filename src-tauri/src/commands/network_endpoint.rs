use crate::errors::AppResult;
use crate::models::core::CoreIpcOptions;
use crate::services::{
    core_config,
    network_endpoint::{
        self,
        managed::{self, ManagedCatalog, ManagedInput},
    },
};
use crate::state::app_state::AppState;
use serde_json::Value;
use tauri::State;

fn options(state: &AppState) -> AppResult<CoreIpcOptions> {
    Ok(core_config::ipc_options_from_app_config(
        &state.get_app_config()?.core,
    ))
}

#[tauri::command]
pub async fn gui_endpoint_catalog(state: State<'_, AppState>) -> AppResult<ManagedCatalog> {
    let _operation = state.proxy_config_operation().lock().await;
    managed::catalog(state.inner(), options(state.inner())?).await
}

#[tauri::command]
pub async fn gui_endpoint_details(
    state: State<'_, AppState>,
    endpoint_id: String,
    core_instance_id: String,
) -> AppResult<Value> {
    network_endpoint::details(endpoint_id, core_instance_id, options(state.inner())?).await
}

#[tauri::command]
pub async fn gui_endpoint_control(
    state: State<'_, AppState>,
    input: ManagedInput,
) -> AppResult<Value> {
    let _operation = state.proxy_config_operation().lock().await;
    managed::control(state.inner(), input, options(state.inner())?).await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserEndpointLibrary {
    pub protocols: Vec<Value>,
    pub revision: String,
    pub endpoints: Vec<Value>,
}

fn user_endpoint_library(
    rows: Vec<Value>,
    data_dir: &std::path::Path,
) -> AppResult<UserEndpointLibrary> {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(&rows)
        .map_err(|_| crate::errors::AppError::internal("端点版本计算失败"))?;
    Ok(UserEndpointLibrary {
        protocols: crate::configuration::user_endpoints::protocols(),
        revision: format!("{:x}", Sha256::digest(bytes)),
        endpoints: crate::configuration::endpoint_state::materialize(&rows, data_dir)?,
    })
}

#[cfg(test)]
#[path = "network_endpoint_tests.rs"]
mod tests;

#[tauri::command]
pub async fn gui_user_endpoints(state: State<'_, AppState>) -> AppResult<UserEndpointLibrary> {
    let _operation = state.proxy_config_operation().lock().await;
    user_endpoint_library(
        state.get_app_config()?.user_endpoints,
        state.db().data_dir(),
    )
}

#[tauri::command]
pub async fn gui_user_endpoints_save(
    state: State<'_, AppState>,
    expected_revision: String,
    endpoints: Vec<Value>,
) -> AppResult<UserEndpointLibrary> {
    use crate::configuration::runtime_apply::ApplyStatus;
    use crate::errors::AppError;
    let _operation = state.proxy_config_operation().lock().await;
    let previous = state.get_app_config()?;
    if user_endpoint_library(previous.user_endpoints.clone(), state.db().data_dir())?.revision
        != expected_revision
    {
        return Err(AppError::conflict(
            "user_endpoints",
            "global",
            "本地端点列表已变化，请刷新后重新编辑",
        ));
    }
    crate::configuration::user_endpoints::validate(&endpoints)?;
    let mut next = previous.clone();
    next.user_endpoints =
        crate::configuration::endpoint_state::materialize(&endpoints, state.db().data_dir())?;
    crate::configuration::endpoint_state::ensure_parent_dirs(
        &next.user_endpoints,
        state.db().data_dir(),
    )?;
    let (saved, outcome) =
        crate::services::app_config::commit_and_apply_locked(state.inner(), previous, next).await?;
    if let Some(outcome) = outcome {
        if outcome.status == ApplyStatus::Failed {
            return Err(AppError::internal(
                outcome
                    .message
                    .unwrap_or_else(|| "应用本地端点失败，已恢复原保存配置".into()),
            ));
        }
    }
    user_endpoint_library(saved.user_endpoints, state.db().data_dir())
}

#[tauri::command]
pub async fn gui_reset_tailscale_identity(
    state: State<'_, AppState>,
    tag: String,
) -> AppResult<serde_json::Value> {
    let _operation = state.proxy_config_operation().lock().await;
    let app = state.get_app_config()?;
    let materialized = crate::configuration::endpoint_state::materialize(
        &app.user_endpoints,
        state.db().data_dir(),
    )?;
    let Some(entry) = materialized.iter().find(|row| {
        row["tag"].as_str() == Some(tag.trim()) && row["protocol"]["type"] == "tailscale"
    }) else {
        return Err(crate::errors::AppError::not_found(
            "tailscale_endpoint",
            tag,
        ));
    };
    let Some(state_path) = entry["protocol"].get("state_path").and_then(Value::as_str) else {
        return Ok(serde_json::json!({ "deleted": false }));
    };
    let deleted = crate::configuration::endpoint_state::reset_managed_state_file(
        state_path,
        state.db().data_dir(),
    )?;
    Ok(serde_json::json!({ "deleted": deleted, "statePath": state_path }))
}

#[tauri::command]
pub async fn gui_inspect_endpoint_policies(
    state: State<'_, AppState>,
    profile_id: Option<String>,
) -> AppResult<crate::configuration::endpoint_policy::EndpointPoliciesInspection> {
    let (app, active) = state.snapshot_app_and_active()?;
    let target = match profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => state.get_proxy_config(id)?,
        None => active,
    };
    crate::configuration::endpoint_policy::inspect(&app, target.as_ref())
}
