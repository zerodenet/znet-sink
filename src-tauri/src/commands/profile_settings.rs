use crate::configuration::local_edits::{self, Edits};
use crate::errors::{AppError, AppResult};
use crate::services::common::lock;
use crate::state::app_state::AppState;
use serde_json::Value;
use tauri::{AppHandle, State};

/// Route rule edits require a host-owned fixed preview and local-only save.
/// This legacy settings entry can trigger runtime effects and cannot substitute.
fn require_legacy_settings_fields(changes: &Edits, reset: &[String]) -> AppResult<()> {
    if changes.contains_key("routeRules")
        || changes.contains_key("ruleSetReferences")
        || reset
            .iter()
            .any(|key| matches!(key.as_str(), "routeRules" | "ruleSetReferences"))
    {
        return Err(AppError {
            code: "route_editor_preview_required",
            message: "路由规则覆盖需要专用预览确认；请使用路由规则编辑器，本入口不会提交".into(),
            details: None,
        });
    }
    Ok(())
}

#[tauri::command]
pub fn profile_settings_get(state: State<'_, AppState>) -> AppResult<Value> {
    local_edits::view(state.inner())
}

#[tauri::command]
pub fn client_settings_get(state: State<'_, AppState>) -> AppResult<Value> {
    let saved = lock(state.app_config(), "app_config")?.clone();
    let (id, source) = local_edits::context(state.inner())?;
    let prefer_profile_dns = crate::configuration::composition::resolve_prefer_profile_dns(
        state.inner(),
        id.as_deref(),
        Some(&source),
    )?;
    local_edits::settings_with_options(&saved, id.as_deref(), &source, prefer_profile_dns)
}

fn ensure_profile_context_matches(active_opt: Option<&str>, profile_id: &str) -> AppResult<()> {
    let current_id = active_opt.unwrap_or("");
    if current_id != profile_id {
        return Err(AppError::conflict(
            "configuration",
            "profile",
            "当前配置已切换，请重新读取后再修改",
        ));
    }
    Ok(())
}

fn settings_applied_to_runtime(
    result: &Value,
    state: crate::models::core_process::CoreProcessState,
) -> bool {
    let has_active = result["profileId"]
        .as_str()
        .is_some_and(|id| !id.is_empty());
    has_active && state == crate::models::core_process::CoreProcessState::Running
}

#[tauri::command]
pub async fn profile_settings_apply(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    profile_id: String,
    changes: Edits,
    reset: Vec<String>,
) -> AppResult<Value> {
    require_legacy_settings_fields(&changes, &reset)?;
    let _operation = state.proxy_config_operation().lock().await;
    let (active_opt, base) = local_edits::context(state.inner())?;
    ensure_profile_context_matches(active_opt.as_deref(), &profile_id)?;
    let old = lock(state.app_config(), "app_config")?.clone();
    let touched_tun_or_dns = changes
        .keys()
        .chain(reset.iter())
        .any(|key| key == "dns" || key.starts_with("tun."));
    let next = local_edits::candidate_for_context(&old, active_opt.as_deref(), changes, &reset)?;
    if touched_tun_or_dns {
        local_edits::validate_combined_tun_and_dns(&next, active_opt.as_deref(), &base)?;
    }
    if old != next {
        super::app_config::apply_candidate(app_handle, state.clone(), old, next).await?;
    }
    let mut result = local_edits::view(state.inner())?;
    let process_state = crate::services::core_process::refresh_status(state.inner())?.state;
    result["applied"] = serde_json::json!(settings_applied_to_runtime(&result, process_state));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_rpc_rejects_route_rule_writes_and_resets_before_any_effect() {
        let mut edits = Edits::new();
        edits.insert(
            "routeRules".into(),
            serde_json::json!({"secret":"do-not-echo"}),
        );
        for error in [
            require_legacy_settings_fields(&edits, &[]).unwrap_err(),
            require_legacy_settings_fields(&Edits::new(), &["routeRules".into()]).unwrap_err(),
            require_legacy_settings_fields(
                &Edits::from([(
                    "ruleSetReferences".into(),
                    serde_json::json!({"secret":"do-not-echo"}),
                )]),
                &[],
            )
            .unwrap_err(),
            require_legacy_settings_fields(&Edits::new(), &["ruleSetReferences".into()])
                .unwrap_err(),
        ] {
            assert_eq!(error.code, "route_editor_preview_required");
            assert!(error.details.is_none());
            assert!(!error.message.contains("do-not-echo"));
        }
        assert!(require_legacy_settings_fields(
            &Edits::from([(
                "urlTest.url".into(),
                serde_json::json!("https://example.test")
            )]),
            &["endpoints".into()]
        )
        .is_ok());
    }

    #[test]
    fn profile_context_check_allows_empty_profile_and_rejects_mismatched_profile_switches() {
        assert!(ensure_profile_context_matches(None, "").is_ok());
        assert!(ensure_profile_context_matches(Some("p1"), "p1").is_ok());

        for (active, expected) in [(None, "p1"), (Some("p1"), ""), (Some("p1"), "p2")] {
            let error = ensure_profile_context_matches(active, expected).unwrap_err();
            assert_eq!(error.code, "conflict");
            assert_eq!(error.message, "当前配置已切换，请重新读取后再修改");
        }
    }

    #[test]
    fn applied_flag_requires_both_active_profile_and_running_core() {
        use crate::models::core_process::CoreProcessState;
        assert!(!settings_applied_to_runtime(
            &serde_json::json!({"profileId": ""}),
            CoreProcessState::Running
        ));
        assert!(settings_applied_to_runtime(
            &serde_json::json!({"profileId": "p1"}),
            CoreProcessState::Running
        ));
        assert!(!settings_applied_to_runtime(
            &serde_json::json!({"profileId": "p1"}),
            CoreProcessState::NotStarted
        ));
        assert!(!settings_applied_to_runtime(
            &serde_json::json!({"profileId": "p1"}),
            CoreProcessState::Exited
        ));
    }
}
