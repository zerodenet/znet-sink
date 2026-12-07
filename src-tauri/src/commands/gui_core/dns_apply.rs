use super::GuiDnsSettingsInput;
use crate::errors::AppResult;
use crate::models::{
    app_config::{AppConfigPatch, AppDnsConfigPatch},
    core_process::CoreProcessState,
};
use crate::services::{common, core_process};
use crate::state::app_state::AppState;
use serde_json::Value;
use tauri::{AppHandle, State};

#[cfg(test)]
mod transaction;

fn dns_applied_to_runtime(has_active: bool, process_state: CoreProcessState) -> bool {
    has_active && process_state == CoreProcessState::Running
}

pub(super) async fn apply(
    handle: AppHandle,
    state: State<'_, AppState>,
    input: GuiDnsSettingsInput,
) -> AppResult<Value> {
    let previous = common::lock(state.app_config(), "app_config")?.clone();
    let (id, source) = crate::configuration::local_edits::context(state.inner())?;
    let candidate = crate::configuration::local_edits::prepare_patch(
        &previous,
        id.as_deref(),
        &source,
        AppConfigPatch {
            dns: Some(AppDnsConfigPatch {
                enabled: Some(input.enabled),
                config: Some(input.config),
                dns_hijack: Some(input.enabled && input.dns_hijack),
            }),
            ..Default::default()
        },
    )?;
    crate::commands::app_config::apply_candidate(handle, state.clone(), previous, candidate)
        .await?;
    let has_active = crate::configuration::local_edits::context(state.inner())?
        .0
        .is_some();
    let applied = dns_applied_to_runtime(
        has_active,
        core_process::refresh_status(state.inner())?.state,
    );
    Ok(serde_json::json!({"ok": true, "applied": applied}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        app_config::AppConfig,
        proxy_config::{ProxyConfigCapabilities, ProxyConfigProfile},
    };
    use serde_json::json;

    #[test]
    fn applied_receipt_requires_both_active_profile_and_running_core() {
        assert!(!dns_applied_to_runtime(false, CoreProcessState::Running));
        assert!(dns_applied_to_runtime(true, CoreProcessState::Running));
        assert!(!dns_applied_to_runtime(true, CoreProcessState::NotStarted));
        assert!(!dns_applied_to_runtime(true, CoreProcessState::Exited));
        assert!(!dns_applied_to_runtime(true, CoreProcessState::Failed));

        let no_active = AppState::with_domain_data(
            AppConfig::default(),
            vec![],
            vec![],
            vec![],
            vec![],
        );
        assert!(!crate::configuration::local_edits::context(&no_active)
            .unwrap()
            .0
            .is_some());

        let with_active = AppState::with_domain_data(
            AppConfig::default(),
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: Default::default(),
                id: "active".into(),
                name: "Active".into(),
                kernel: "zero".into(),
                format: "json".into(),
                path: None,
                content: Some(json!({ "outbounds": [] })),
                active: true,
                managed_source: None,
                updated_at_unix_ms: 1,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            vec![],
            vec![],
            vec![],
        );
        assert!(crate::configuration::local_edits::context(&with_active)
            .unwrap()
            .0
            .is_some());
    }
}
