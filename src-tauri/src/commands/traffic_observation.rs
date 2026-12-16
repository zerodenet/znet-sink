use crate::{
    errors::AppResult,
    models::core::CoreIpcOptions,
    services::{
        core_config, traffic_aggregator,
        traffic_observation::{self, ListInput, ResetInput, Scope},
    },
    state::app_state::AppState,
};
use serde_json::Value;
use tauri::{AppHandle, Manager, State};
fn options(state: &AppState) -> AppResult<CoreIpcOptions> {
    Ok(core_config::ipc_options_from_app_config(
        &state.get_app_config()?.core,
    ))
}
fn require_traffic_observation(state: &AppState) -> AppResult<()> {
    let descriptor = state.active_kernel_descriptor()?;
    if !descriptor.capabilities.raw_ipc {
        return Err(crate::errors::AppError::unsupported(format!(
            "当前内核「{}」不支持原生多维流量观测协议",
            descriptor.display_name
        )));
    }
    Ok(())
}

#[tauri::command]
pub async fn gui_traffic_discover(state: State<'_, AppState>) -> AppResult<Value> {
    require_traffic_observation(state.inner())?;
    traffic_observation::discover(options(state.inner())?).await
}
#[tauri::command]
pub async fn gui_traffic_page(state: State<'_, AppState>, input: ListInput) -> AppResult<Value> {
    require_traffic_observation(state.inner())?;
    traffic_observation::page(input, options(state.inner())?).await
}
#[tauri::command]
pub async fn gui_traffic_get(state: State<'_, AppState>, scope: Scope) -> AppResult<Value> {
    require_traffic_observation(state.inner())?;
    traffic_observation::get(scope, options(state.inner())?).await
}
#[tauri::command]
pub async fn gui_traffic_reset(state: State<'_, AppState>, input: ResetInput) -> AppResult<Value> {
    require_traffic_observation(state.inner())?;
    let _operation = state.proxy_config_operation().lock().await;
    traffic_observation::reset(input, options(state.inner())?).await
}
#[tauri::command]
pub fn gui_traffic_subscribe_view(
    app: AppHandle,
    active: bool,
    watched_keys: Vec<String>,
) -> AppResult<traffic_aggregator::TrafficViewPayload> {
    require_traffic_observation(app.state::<AppState>().inner())?;
    traffic_aggregator::subscribe_view(&app, active, watched_keys)
}
#[tauri::command]
pub fn gui_traffic_refresh_view(
    app: AppHandle,
    rediscover: bool,
) -> AppResult<traffic_aggregator::TrafficViewPayload> {
    require_traffic_observation(app.state::<AppState>().inner())?;
    traffic_aggregator::refresh_view(&app, rediscover)
}
#[tauri::command]
pub async fn gui_traffic_reset_view(
    app: AppHandle,
    state: State<'_, AppState>,
    input: ResetInput,
) -> AppResult<traffic_aggregator::TrafficViewPayload> {
    require_traffic_observation(state.inner())?;
    let _operation = state.proxy_config_operation().lock().await;
    traffic_aggregator::reset_view(&app, input, options(state.inner())?).await
}
