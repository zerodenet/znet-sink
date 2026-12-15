//! Unified Tauri IPC commands for `ProxyConfig` (including subscriptions & rule sets).

use tauri::{AppHandle, Emitter, State};

use crate::configuration::runtime_apply::ApplyOutcome;
use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::{
    AddSubscriptionInput, CreateProxyConfigInput, ImportProxyConfigInput, ProxyConfig,
    RemoveProxyConfigInput, RemoveProxyConfigOutcome, SyncAllOutcome, SyncProxyConfigOutcome,
    UpdateProxyConfigInput,
};
use crate::models::proxy_config::{ProfileOperationGuard, SelectionPreview};
use crate::models::proxy_config::{
    ProfileOperationKind as Kind, ProfileOperationReceipt as Receipt,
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

fn safe_outcome(outcome: &mut Option<ApplyOutcome>) {
    if let Some(receipt) = outcome {
        if receipt.message.is_some() {
            receipt.message = Some(
                match receipt.status {
                    crate::configuration::runtime_apply::ApplyStatus::Failed => "配置未生效",
                    crate::configuration::runtime_apply::ApplyStatus::NotSubmitted => {
                        "配置未提交运行"
                    }
                    crate::configuration::runtime_apply::ApplyStatus::Succeeded => "配置已应用",
                    _ => "配置结果尚未确认",
                }
                .into(),
            );
        }
    }
}

pub(super) fn operation_error(mut error: AppError) -> AppError {
    use crate::models::proxy_config::SubscriptionFailureReason;
    error.message = match error.code {
        "config_apply_uncertain" | "subscription_local_recovery_pending" => {
            "配置结果尚未确认，请核对"
        }
        "conflict" => "配置已存在或状态已变化，请核对",
        "invalid_argument" => "请核对配置或订阅设置",
        _ => "配置操作未完成，请核对",
    }
    .into();
    if let Some(details) = error.details.as_mut() {
        if let Some(fields) = details.as_object_mut() {
            fields.retain(|key, value| match (key.as_str(), value.as_str()) {
                (
                    "reason",
                    Some(
                        "config_empty"
                        | "kernel_config_validation"
                        | "switch_preflight"
                        | "subscription_duplicate"
                        | "subscription_finalize_failed",
                    ),
                ) => true,
                ("reason", Some(_)) => {
                    serde_json::from_value::<SubscriptionFailureReason>(value.clone()).is_ok()
                }
                ("savedConfigStage", Some("memory" | "sync" | "activate")) => true,
                ("savedConfigId", Some(id)) => id.strip_prefix("cfg-").is_some_and(|part| {
                    part.len() == 24 && part.bytes().all(|b| b.is_ascii_hexdigit())
                }),
                _ => false,
            });
        } else {
            error.details = None;
        }
    }
    error
}

#[tauri::command]
pub fn proxy_config_list(state: State<'_, AppState>) -> AppResult<Vec<ProxyConfig>> {
    proxy_config::list(state.inner()).map_err(operation_error)
}

#[tauri::command]
pub fn proxy_config_get(state: State<'_, AppState>, id: String) -> AppResult<ProxyConfig> {
    proxy_config::get(state.inner(), &id).map_err(operation_error)
}

fn preview_generation(value: Option<u64>, required: bool) -> AppResult<u64> {
    match value {
        Some(generation) => Ok(generation),
        None if !required => Ok(0), // not used when only saving
        None => Err(AppError::invalid_argument("请重新确认当前选择")),
    }
}

#[tauri::command]
pub async fn proxy_config_create(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SelectionPreview<CreateProxyConfigInput>,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let generation = preview_generation(input.expected_selection_generation, input.input.activate)?;
    let mut result = proxy_config::create_guarded(state.inner(), input.input, generation)
        .await
        .map_err(operation_error)?;
    safe_outcome(&mut result.1);
    let _ = app.emit("proxy-configs:updated", &result.0.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_import(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SelectionPreview<ImportProxyConfigInput>,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let generation = preview_generation(input.expected_selection_generation, input.input.activate)?;
    let mut result = proxy_config::import_guarded(state.inner(), input.input, generation)
        .await
        .map_err(operation_error)?;
    safe_outcome(&mut result.1);
    let _ = app.emit("proxy-configs:updated", &result.0.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_update(
    app: AppHandle,
    state: State<'_, AppState>,
    input: UpdateProxyConfigInput,
) -> AppResult<(ProxyConfig, Option<ApplyOutcome>)> {
    let mut result = proxy_config::update(state.inner(), input)
        .await
        .map_err(operation_error)?;
    safe_outcome(&mut result.1);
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
    let mut result =
        proxy_config::add_subscription(state.inner(), input, request_id.map(|_| &observer as _))
            .await
            .map_err(operation_error)?;
    safe_outcome(&mut result.apply_outcome);
    proxy_config::after_subscription_sync(&app, state.inner(), &result).await;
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
    guard: Option<ProfileOperationGuard>,
    operation_id: String,
) -> AppResult<SyncProxyConfigOutcome> {
    let request_id = check_progress_request_id(request_id.as_deref())?;
    let observer = report_progress(&window, request_id);
    let op = state
        .db()
        .begin_operation(Some(operation_id), Kind::Refresh)
        .map_err(operation_error)?;
    let result = proxy_config::sync_tracked(
        state.inner(),
        &id,
        request_id.map(|_| &observer as _),
        None,
        guard.as_ref(),
        op.as_ref(),
        false,
    )
    .await;
    let mut result = proxy_config::finish_operation(state.inner(), op.as_ref(), result, |r| {
        r.apply_outcome.as_ref()
    })
    .map_err(operation_error)?;
    safe_outcome(&mut result.apply_outcome);
    proxy_config::after_subscription_sync(&app, state.inner(), &result).await;
    let _ = app.emit("proxy-configs:updated", &result.config.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_sync_all_subscriptions(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SyncAllOutcome> {
    let result = proxy_config::sync_all_subscriptions(state.inner(), &app)
        .await
        .map_err(operation_error)?;
    let _ = app.emit("proxy-configs:updated", "all");
    Ok(result)
}

#[tauri::command]
pub fn proxy_config_detach_subscription(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<ProxyConfig> {
    let result = proxy_config::detach_subscription(state.inner(), &id).map_err(operation_error)?;
    let _ = app.emit("proxy-configs:updated", &result.id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_set_active(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
    guard: Option<ProfileOperationGuard>,
    operation_id: String,
) -> AppResult<ApplyOutcome> {
    let op = state
        .db()
        .begin_operation(Some(operation_id), Kind::Switch)
        .map_err(operation_error)?;
    let result =
        proxy_config::set_active_tracked(state.inner(), id.clone(), guard.as_ref(), op.as_ref())
            .await;
    let outcome = proxy_config::finish_operation(state.inner(), op.as_ref(), result, |r| Some(r))
        .map_err(operation_error)?;
    use crate::services::runtime_state::{schedule_refresh, RefreshScope};
    publish_selection(
        &outcome,
        id.as_deref(),
        guard.as_ref().map(|g| g.expected_revision),
        |event, payload| {
            let _ = app.emit(event, payload);
        },
        || schedule_refresh(&app, RefreshScope::Full),
    );
    Ok(outcome)
}

fn publish_selection(
    outcome: &ApplyOutcome,
    target: Option<&str>,
    expected_revision: Option<u64>,
    emit: impl FnOnce(&'static str, &'static str),
    refresh: impl FnOnce(),
) {
    use crate::configuration::runtime_apply::{ApplyStatus, ApplyTrigger};

    // Match the caller's receipt checks before invalidating other windows.
    const MAX_SAFE_REVISION: u64 = (1 << 53) - 1;
    let matches_request = outcome.trigger == ApplyTrigger::SwitchConfig
        && outcome.profile_id.as_deref() == target
        && target.is_none_or(|id| !id.trim().is_empty())
        && expected_revision
            .is_none_or(|r| target.is_some() && (1..=MAX_SAFE_REVISION).contains(&r));
    let confirmed = match outcome.status {
        ApplyStatus::Succeeded => {
            let raw = outcome.config_revision.as_deref().unwrap_or_default();
            let instance = outcome.core_instance_id.as_deref().unwrap_or_default();
            target.is_some()
                && !instance.trim().is_empty()
                && raw.parse::<u64>().is_ok_and(|revision| {
                    (1..=MAX_SAFE_REVISION).contains(&revision)
                        && raw == revision.to_string()
                        && expected_revision.is_none_or(|r| r == revision)
                })
        }
        // set_active_tracked returns this only after saving a stopped selection
        // or completing an explicit clear. Neither has a runtime identity.
        ApplyStatus::NotSubmitted => {
            outcome.core_instance_id.is_none() && outcome.config_revision.is_none()
        }
        ApplyStatus::Failed | ApplyStatus::Unknown | ApplyStatus::InProgress => false,
    };
    if matches_request && confirmed {
        emit("proxy-configs:updated", "active");
    }
    // Recovery still needs a read-only projection even for uncertain receipts.
    refresh();
}

#[cfg(test)]
mod active_event_tests;

#[tauri::command]
pub fn proxy_config_operation_status(
    state: State<'_, AppState>,
    operation_id: String,
) -> AppResult<Option<Receipt>> {
    state
        .db()
        .operation_status(&operation_id)
        .map_err(operation_error)
}

#[tauri::command]
pub async fn proxy_config_abandon_stopped(
    app: AppHandle,
    state: State<'_, AppState>,
    input: crate::models::proxy_config::AbandonStoppedInput,
) -> AppResult<()> {
    crate::configuration::runtime_apply::abandon_stopped(state.inner(), &input)
        .await
        .map_err(operation_error)?;
    let _ = app.emit("proxy-configs:updated", "all");
    Ok(())
}

#[tauri::command]
pub async fn proxy_config_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SelectionPreview<RemoveProxyConfigInput>,
) -> AppResult<RemoveProxyConfigOutcome> {
    let generation = preview_generation(input.expected_selection_generation, true)?;
    let input = input.input;
    if input.expected_revision.is_none()
        || input.expected_active.is_none()
        || input.replacement_id.is_some() != input.expected_replacement_revision.is_some()
        || (input.expected_active == Some(false) && input.replacement_id.is_some())
    {
        return Err(AppError::invalid_argument("请重新确认删除范围"));
    }
    let outcome = proxy_config::remove_guarded(state.inner(), input, generation)
        .await
        .map_err(operation_error)?;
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
    let mut result = proxy_config::update_rule_set(state.inner(), &config_id, &tag)
        .await
        .map_err(operation_error)?;
    safe_outcome(&mut result.1);
    let _ = app.emit("proxy-configs:updated", &config_id);
    Ok(result)
}

#[tauri::command]
pub async fn proxy_config_update_all_rule_sets(
    app: AppHandle,
    state: State<'_, AppState>,
    config_id: String,
) -> AppResult<(RuleSetUpdateSummary, Option<ApplyOutcome>)> {
    let mut result = proxy_config::update_all_rule_sets(state.inner(), &config_id)
        .await
        .map_err(operation_error)?;
    safe_outcome(&mut result.1);
    let _ = app.emit("proxy-configs:updated", &config_id);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxy_config::safe_history;
    use serde_json::json;

    #[test]
    fn tracked_writes_require_string_ids_but_not_guards() {
        // Bind to the command functions, not a second copy of the request DTO.
        let _: fn(
            AppHandle,
            State<'static, AppState>,
            Option<String>,
            Option<ProfileOperationGuard>,
            String,
        ) -> _ = proxy_config_set_active;
        let _: fn(
            AppHandle,
            tauri::Window,
            State<'static, AppState>,
            String,
            Option<String>,
            Option<ProfileOperationGuard>,
            String,
        ) -> _ = proxy_config_sync_subscription;
    }

    #[test]
    fn tracked_write_rejections_preserve_receipts_across_reopen() {
        use crate::models::proxy_config::ProfileOperationStatus as Status;
        use crate::services::app_database::AppDatabase;

        for (kind, other) in [(Kind::Refresh, Kind::Switch), (Kind::Switch, Kind::Refresh)] {
            let dir = tempfile::tempdir().unwrap();
            let db = AppDatabase::open_in(dir.path()).unwrap();
            db.load_all().unwrap();
            let id = "ab".repeat(16);
            let receipt = db.begin_operation(Some(id.clone()), kind).unwrap().unwrap();
            assert_eq!(receipt.status, Status::Pending);
            for invalid in [
                String::new(),
                id[..31].to_owned(),
                format!("{id}0"),
                id.to_uppercase(),
                "g".repeat(32),
                format!("{} ", &id[..31]),
            ] {
                let err = db.begin_operation(Some(invalid), kind).unwrap_err();
                assert_eq!(operation_error(err).code, "conflict");
            }
            for attempt in [kind, other] {
                let err = db.begin_operation(Some(id.clone()), attempt).unwrap_err();
                assert_eq!(operation_error(err).code, "conflict");
            }
            assert!(db.operation_status(&id).unwrap().as_ref() == Some(&receipt));
            db.record_operation(&receipt, Status::Failed).unwrap();
            drop(db);

            let db = AppDatabase::open_in(dir.path()).unwrap();
            for attempt in [kind, other] {
                let err = db.begin_operation(Some(id.clone()), attempt).unwrap_err();
                assert_eq!(operation_error(err).code, "conflict");
            }
            let saved = db.operation_status(&id).unwrap().unwrap();
            assert_eq!(saved.kind, kind);
            assert_eq!(saved.status, Status::Failed);
        }
    }

    #[test]
    fn final_owner_status_query_is_available_to_mobile_adapters() {
        for platform in ["android", "ios"] {
            assert!(
                !znet_client_core::mobile::requires_desktop_host_on_platform(
                    platform,
                    "proxy_config_operation_status"
                )
            );
        }
    }

    #[test]
    fn final_owner_preview_wire_contract() {
        let mut input = json!({"id":"a","expectedRevision":1,"expectedActive":true,
            "expectedSelectionGeneration":2,"replacementId":"b","expectedReplacementRevision":1});
        let parsed: SelectionPreview<RemoveProxyConfigInput> =
            serde_json::from_value(input.clone()).unwrap();
        assert_eq!(parsed.expected_selection_generation, Some(2));
        input["selectionGeneration"] = json!(2);
        assert!(serde_json::from_value::<SelectionPreview<RemoveProxyConfigInput>>(input).is_err());
        assert!(preview_generation(None, true).is_err());
        assert!(preview_generation(Some(0), true).is_ok());
        let local: SelectionPreview<CreateProxyConfigInput> =
            serde_json::from_value(json!({"name":"a", "content":{}, "activate":false})).unwrap();
        assert!(
            preview_generation(local.expected_selection_generation, local.input.activate).is_ok()
        );
    }

    #[test]
    fn operation_guard_requires_explicit_active_identity_and_filters_diagnostics() {
        assert!(
            serde_json::from_value::<ProfileOperationGuard>(json!({"expectedRevision":1})).is_err()
        );
        let guard: ProfileOperationGuard = serde_json::from_value(json!({
            "expectedRevision":1,"expectedActiveId":null,"recoverEmpty":true
        }))
        .unwrap();
        assert!(guard.recover_empty && guard.expected_active_id.is_none());
        let mut error = AppError::internal("敏感 private-marker connect");
        error.details = Some(
            json!({"reason":"provider_http", "originalDetails":"private-marker",
            "savedConfigStage":"sync", "savedConfigId":"cfg-0123456789abcdef01234567"}),
        );
        let safe = operation_error(error);
        assert!(!serde_json::to_string(&safe)
            .unwrap()
            .contains("private-marker"));
        assert_eq!(
            safe.details,
            Some(json!({"reason":"provider_http", "savedConfigStage":"sync",
            "savedConfigId":"cfg-0123456789abcdef01234567"}))
        );
        let mut row = serde_json::from_value(json!({
            "id":"a","name":"a","createdAtUnixMs":1,"updatedAtUnixMs":1,
            "subscription":{"url":"https://example.invalid", "lastError":"敏感 private-marker"}
        }))
        .unwrap();
        safe_history(&mut row);
        assert!(!serde_json::to_string(&row)
            .unwrap()
            .contains("private-marker"));
        assert!(row.subscription.unwrap().last_error_reason.is_none());
    }

    #[test]
    fn unknown_history_and_nested_diagnostics_are_safe_on_the_command_path() {
        let row:ProxyConfig=serde_json::from_value(json!({
            "id":"a","name":"a","createdAtUnixMs":1,"updatedAtUnixMs":1,
            "subscription":{"url":"https://example.invalid", "lastError":"未确认 private-marker"},
            "ruleSets":[{"tag":"r","name":"r","source":{"kind":"local"},"lastError":"敏感 private-marker"}]
        })).unwrap();
        assert!(proxy_config::require_refresh_admitted(&row).is_err());
        let mut result = proxy_config::redact_for_ui(row);
        safe_history(&mut result);
        let wire = serde_json::to_value(result).unwrap();
        assert_eq!(wire["subscription"]["lastErrorReason"], "unknown");
        assert!(!wire.to_string().contains("private-marker"));
        let error = operation_error(AppError {
            code: "config_apply_uncertain",
            message: "private-marker".into(),
            details: Some(
                json!({"reason":"subscription_finalize_failed","inner":{"error":"private-marker"}}),
            ),
        });
        assert_eq!(
            error.details,
            Some(json!({"reason":"subscription_finalize_failed"}))
        );
        assert!(!serde_json::to_string(&error)
            .unwrap()
            .contains("private-marker"));
    }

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
