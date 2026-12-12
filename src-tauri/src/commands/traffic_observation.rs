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
use tauri::{AppHandle, State};
fn options(state: &AppState) -> AppResult<CoreIpcOptions> {
    Ok(core_config::ipc_options_from_app_config(
        &state.get_app_config()?.core,
    ))
}
#[tauri::command]
pub async fn gui_traffic_discover(state: State<'_, AppState>) -> AppResult<Value> {
    traffic_observation::discover(options(state.inner())?).await
}
#[tauri::command]
pub async fn gui_traffic_page(state: State<'_, AppState>, input: ListInput) -> AppResult<Value> {
    traffic_observation::page(input, options(state.inner())?).await
}
#[tauri::command]
pub async fn gui_traffic_get(state: State<'_, AppState>, scope: Scope) -> AppResult<Value> {
    traffic_observation::get(scope, options(state.inner())?).await
}
#[tauri::command]
pub async fn gui_traffic_reset(state: State<'_, AppState>, input: ResetInput) -> AppResult<Value> {
    let _operation = state.proxy_config_operation().lock().await;
    traffic_observation::reset(input, options(state.inner())?).await
}
#[tauri::command]
pub fn gui_traffic_subscribe_view(
    app: AppHandle,
    active: bool,
    watched_keys: Vec<String>,
) -> AppResult<traffic_aggregator::TrafficViewPayload> {
    traffic_aggregator::subscribe_view(&app, active, watched_keys)
}
#[tauri::command]
pub fn gui_traffic_refresh_view(
    app: AppHandle,
    rediscover: bool,
) -> AppResult<traffic_aggregator::TrafficViewPayload> {
    traffic_aggregator::refresh_view(&app, rediscover)
}
#[tauri::command]
pub async fn gui_traffic_reset_view(
    app: AppHandle,
    state: State<'_, AppState>,
    input: ResetInput,
) -> AppResult<traffic_aggregator::TrafficViewPayload> {
    let _operation = state.proxy_config_operation().lock().await;
    traffic_aggregator::reset_view(&app, input, options(state.inner())?).await
}
