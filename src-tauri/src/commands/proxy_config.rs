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

const SUBSCRIPTION_PROGRESS_EVENT: &str = "proxy-configs:sync-progress";

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionProgressFrame<'a> {
    request_id: &'a str,
    config_id: &'a str,
    #[serde(flatten)]
    progress: proxy_config::SubscriptionSyncStage,
}

fn check_progress_request_id(request_id: Option<&str>) -> AppResult<Option<&str>> {
    match request_id {
        None => Ok(None),
        Some(id) if id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            Ok(Some(id))
        }
        Some(_) => Err(crate::errors::AppError::invalid_argument(
            "invalid progress request ID",
        )),
    }
}

fn report_progress<'a>(
    window: &'a tauri::Window,
    request_id: Option<&'a str>,
) -> impl Fn(&str, proxy_config::SubscriptionSyncStage) + Sync + 'a {
    move |config_id, progress| {
        if let Some(request_id) = request_id {
            let frame = SubscriptionProgressFrame {
                request_id,
                config_id,
                progress,
            };
            // Report phases only to the requesting window. Emit failure does not alter
            // the update or provide evidence about the kernel outcome.
            let _ = window.emit_to(window.label(), SUBSCRIPTION_PROGRESS_EVENT, frame);
        }
    }
}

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
    window: tauri::Window,
    state: State<'_, AppState>,
    input: AddSubscriptionInput,
    request_id: Option<String>,
) -> AppResult<SyncProxyConfigOutcome> {
    let request_id = check_progress_request_id(request_id.as_deref())?;
    let observer = report_progress(&window, request_id);
    let result =
        proxy_config::add_subscription(state.inner(), input, request_id.map(|_| &observer as _))
            .await?;
    proxy_config::maybe_probe_after_sync(&app, state.inner(), &result).await;
    let _ = app.emit("proxy-configs:updated", &result.config.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_sync_subscription(
    app: AppHandle,
    window: tauri::Window,
    state: State<'_, AppState>,
    id: String,
    request_id: Option<String>,
) -> AppResult<SyncProxyConfigOutcome> {
    let request_id = check_progress_request_id(request_id.as_deref())?;
    let observer = report_progress(&window, request_id);
    let result = proxy_config::sync_subscription_observed(
        state.inner(),
        &id,
        request_id.map(|_| &observer as _),
    )
    .await?;
    proxy_config::maybe_probe_after_sync(&app, state.inner(), &result).await;
    let _ = app.emit("proxy-configs:updated", &result.config.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_sync_all_subscriptions(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SyncAllOutcome> {
    let result = proxy_config::sync_all_subscriptions(state.inner(), &app).await?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_scoped_progress_contains_only_stage_and_counts() {
        let request = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            check_progress_request_id(Some(request)).unwrap(),
            Some(request)
        );
        assert!(check_progress_request_id(Some("https://example.invalid/sub")).is_err());
        assert_eq!(check_progress_request_id(None).unwrap(), None);
        let event = SubscriptionProgressFrame {
            request_id: request,
            config_id: "example-config",
            progress: proxy_config::SubscriptionSyncStage::LoadingRules {
                completed: 1,
                total: 3,
            },
        };
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            json!({
                "requestId": request, "configId": "example-config", "stage": "loading_rules",
                "completed": 1, "total": 3,
            })
        );
    }
}
