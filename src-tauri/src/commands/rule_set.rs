//! Read-only built-in rule-set library commands.

use tauri::State;

use crate::errors::AppResult;
use crate::models::rule_set::BuiltinRuleSet;
use crate::state::app_state::AppState;

#[tauri::command]
pub fn builtin_rule_set_list(state: State<'_, AppState>) -> AppResult<Vec<BuiltinRuleSet>> {
    state.get_builtin_rule_sets()
}
