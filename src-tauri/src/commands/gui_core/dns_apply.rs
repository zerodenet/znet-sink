use super::GuiDnsSettingsInput;
use crate::configuration::runtime_apply::ApplyStatus;
use crate::errors::{AppError, AppResult};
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
        dns_customized: input.dns_customized.or(Some(true)),
        system_proxy,
        ..Default::default()
    };
    let (_, outcome) = crate::services::app_config::update_and_apply(state, patch).await?;
    if let Some(outcome) = &outcome {
        match outcome.status {
            ApplyStatus::Failed => {
                return Err(AppError::internal(outcome.message.clone().unwrap_or_else(
                    || "应用 DNS 配置失败，已恢复原保存配置".to_string(),
                )));
            }
            ApplyStatus::Unknown | ApplyStatus::InProgress => {
                return Err(AppError {
                    code: "config_apply_uncertain",
                    message: outcome
                        .message
                        .clone()
                        .unwrap_or_else(|| "DNS 配置应用结果未确认，请刷新核对".to_string()),
                    details: serde_json::to_value(outcome).ok(),
                });
            }
            ApplyStatus::Succeeded | ApplyStatus::NotSubmitted => {}
        }
    }
    let applied = outcome
        .as_ref()
        .is_some_and(|o| o.status == ApplyStatus::Succeeded);
    Ok(serde_json::json!({
        "ok": true,
        "applied": applied,
        "applyOutcome": outcome,
    }))
}
