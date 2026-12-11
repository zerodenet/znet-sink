//! Read-only built-in rule-set library and client-owned rule-set commands.

use tauri::{AppHandle, Emitter, State};

use crate::errors::AppResult;
use crate::models::rule_set::{BuiltinRuleSet, SaveUserRuleSetInput, UserRuleSetLibrary};
use crate::services::user_rules;
use crate::state::app_state::AppState;

#[tauri::command]
pub fn builtin_rule_set_list(state: State<'_, AppState>) -> AppResult<Vec<BuiltinRuleSet>> {
    state.get_builtin_rule_sets()
}

#[tauri::command]
pub fn gui_user_rule_sets_list(state: State<'_, AppState>) -> AppResult<UserRuleSetLibrary> {
    user_rules::list_rule_sets(state.inner())
}

#[tauri::command]
pub async fn gui_user_rule_set_save(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SaveUserRuleSetInput,
) -> AppResult<UserRuleSetLibrary> {
    let library = user_rules::save_rule_set(state.inner(), input).await?;
    let _ = app.emit("app-config:updated", ());
    let _ = app.emit("rule-sets:updated", ());
    Ok(library)
}

#[tauri::command]
pub async fn gui_user_rule_set_update(
    app: AppHandle,
    state: State<'_, AppState>,
    tag: String,
) -> AppResult<UserRuleSetLibrary> {
    let result = user_rules::update_remote_rule_set(state.inner(), &tag).await;
    let _ = app.emit("app-config:updated", ());
    let _ = app.emit("rule-sets:updated", ());
    result
}

#[tauri::command]
pub async fn gui_user_rule_set_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    tag: String,
    expected_revision: Option<String>,
) -> AppResult<UserRuleSetLibrary> {
    let library =
        user_rules::delete_rule_set(state.inner(), &tag, expected_revision.as_deref()).await?;
    let _ = app.emit("app-config:updated", ());
    let _ = app.emit("rule-sets:updated", ());
    Ok(library)
}
