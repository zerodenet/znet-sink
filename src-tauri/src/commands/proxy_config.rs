//! Unified Tauri IPC commands for `ProxyConfig` (including subscriptions & rule sets).

use tauri::{AppHandle, Emitter, State};

use crate::configuration::runtime_apply::ApplyOutcome;
use crate::errors::AppResult;
use crate::models::proxy_config::{
    AddSubscriptionInput, CreateProxyConfigInput, ImportProxyConfigInput, ProxyConfig,
    RemoveProxyConfigInput, RemoveProxyConfigOutcome, SyncAllOutcome, SyncProxyConfigOutcome,
    UpdateProxyConfigInput,
};
use crate::models::rule_set::RuleSetUpdateSummary;
use crate::services::proxy_config;
use crate::state::app_state::AppState;

#[tauri::command]
pub fn proxy_config_list(state: State<'_, AppState>) -> AppResult<Vec<ProxyConfig>> {
    proxy_config::list(state.inner())
}

#[tauri::command]
pub fn proxy_config_get(state: State<'_, AppState>, id: String) -> AppResult<ProxyConfig> {
    proxy_config::get(state.inner(), &id)
}

#[tauri::command]
pub async fn proxy_config_create(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CreateProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let result = proxy_config::create(state.inner(), input).await?;
    let _ = app.emit("proxy-configs:updated", &result.0.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_import(
    app: AppHandle,
    state: State<'_, AppState>,
    input: ImportProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let result = proxy_config::import(state.inner(), input).await?;
    let _ = app.emit("proxy-configs:updated", &result.0.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_update(
    app: AppHandle,
    state: State<'_, AppState>,
    input: UpdateProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let result = proxy_config::update(state.inner(), input).await?;
    let _ = app.emit("proxy-configs:updated", &result.0.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_add_subscription(
    app: AppHandle,
    state: State<'_, AppState>,
    input: AddSubscriptionInput,
) -> AppResult<SyncProxyConfigOutcome> {
    let result = proxy_config::add_subscription(state.inner(), input).await?;
    let _ = app.emit("proxy-configs:updated", &result.config.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_sync_subscription(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<SyncProxyConfigOutcome> {
    let result = proxy_config::sync_subscription(state.inner(), &id).await?;
    let _ = app.emit("proxy-configs:updated", &result.config.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_sync_all_subscriptions(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SyncAllOutcome> {
    let result = proxy_config::sync_all_subscriptions(state.inner()).await?;
    let _ = app.emit("proxy-configs:updated", "all");
    Ok(result)
}

#[tauri::command]
pub fn proxy_config_detach_subscription(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<ProxyConfig> {
    let result = proxy_config::detach_subscription(state.inner(), &id)?;
    let _ = app.emit("proxy-configs:updated", &result.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_set_active(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
) -> AppResult<ApplyOutcome> {
    let outcome = proxy_config::set_active(state.inner(), id).await?;
    let _ = app.emit("proxy-configs:updated", "active");
    crate::services::runtime_state::schedule_refresh(
        &app,
        crate::services::runtime_state::RefreshScope::Full,
    );
    Ok(outcome)
}

#[tauri::command]
pub async fn proxy_config_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    input: RemoveProxyConfigInput,
) -> AppResult<RemoveProxyConfigOutcome> {
    let outcome = proxy_config::remove(state.inner(), input).await?;
    let _ = app.emit("proxy-configs:updated", &outcome.removed_id);
    Ok(outcome)
}

#[tauri::command]
pub async fn proxy_config_update_rule_set(
    app: AppHandle,
    state: State<'_, AppState>,
    config_id: String,
    tag: String,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let result = proxy_config::update_rule_set(state.inner(), &config_id, &tag).await?;
    let _ = app.emit("proxy-configs:updated", &config_id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_update_all_rule_sets(
    app: AppHandle,
    state: State<'_, AppState>,
    config_id: String,
) -> AppResult<(RuleSetUpdateSummary, Option<ApplyOutcome>)> {
    let result = proxy_config::update_all_rule_sets(state.inner(), &config_id).await?;
    let _ = app.emit("proxy-configs:updated", &config_id);
    Ok(result)
}
