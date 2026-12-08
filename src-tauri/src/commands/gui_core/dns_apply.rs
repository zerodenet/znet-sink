use super::GuiDnsSettingsInput;
use crate::configuration::runtime_apply::ApplyStatus;
use crate::errors::AppResult;
use crate::models::app_config::{AppConfigPatch, AppSystemProxyConfigPatch, AppTunConfigPatch};
use crate::state::app_state::AppState;
use serde_json::Value;

pub(super) async fn apply(state: &AppState, input: GuiDnsSettingsInput) -> AppResult<Value> {
    let system_proxy = input.dns_hijack.map(|hijack| AppSystemProxyConfigPatch {
        tun: Some(AppTunConfigPatch {
            dns_hijack: Some(hijack),
            ..Default::default()
        }),
        ..Default::default()
    });
    let patch = AppConfigPatch {
        dns: Some(input.config),
        system_proxy,
        ..Default::default()
    };
    let (_, outcome) = crate::services::app_config::update_and_apply(state, patch).await?;
    let applied = outcome
        .as_ref()
        .is_some_and(|o| o.status == ApplyStatus::Succeeded);
    Ok(serde_json::json!({
        "ok": true,
        "applied": applied,
        "applyOutcome": outcome,
    }))
}
