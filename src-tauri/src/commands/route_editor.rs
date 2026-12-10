//! Direct route-rule editor & unified target catalog Tauri commands.

use tauri::{AppHandle, Emitter, State};

use crate::configuration::{route_editor, targets};
use crate::errors::AppResult;
use crate::models::route_editor::{
    ConfigTargetCatalog, EndpointImpactReport, RouteEditorSnapshot, SaveRoutesInput,
    SaveRoutesOutcome, SaveUserRoutesInput, SaveUserRoutesOutcome, UserRouteRulesSnapshot,
};
use crate::services::user_rules;
use crate::state::app_state::AppState;

#[tauri::command]
pub fn gui_route_editor_snapshot(
    state: State<'_, AppState>,
    config_id: String,
) -> AppResult<RouteEditorSnapshot> {
    route_editor::snapshot(state.inner(), &config_id)
}

#[tauri::command]
pub async fn gui_route_editor_save(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SaveRoutesInput,
) -> AppResult<SaveRoutesOutcome> {
    let id = input.config_id.clone();
    let outcome = route_editor::save(state.inner(), input).await?;
    let _ = app.emit("proxy-configs:updated", &id);
    Ok(outcome)
}

#[tauri::command]
pub fn gui_user_route_rules_snapshot(
    state: State<'_, AppState>,
) -> AppResult<UserRouteRulesSnapshot> {
    user_rules::user_route_rules_snapshot(state.inner())
}

#[tauri::command]
pub async fn gui_user_route_rules_save(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SaveUserRoutesInput,
) -> AppResult<SaveUserRoutesOutcome> {
    let outcome = user_rules::save_user_route_rules(state.inner(), input).await?;
    let _ = app.emit("app-config:updated", ());
    let _ = app.emit("user-routes:updated", ());
    Ok(outcome)
}

#[tauri::command]
pub fn gui_config_target_catalog(
    state: State<'_, AppState>,
    config_id: Option<String>,
) -> AppResult<ConfigTargetCatalog> {
    targets::catalog_for_state(state.inner(), config_id.as_deref())
}

#[tauri::command]
pub fn gui_inspect_endpoint_impact(
    state: State<'_, AppState>,
    tag: String,
) -> AppResult<EndpointImpactReport> {
    targets::inspect_endpoint_impact(state.inner(), &tag)
}
