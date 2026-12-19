use super::GuiDnsSettingsInput;
use crate::configuration::runtime_apply::ApplyStatus;
use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfigPatch, AppSystemProxyConfigPatch, AppTunConfigPatch};
use crate::state::app_state::AppState;
use serde_json::Value;

fn snapshot(state: &AppState) -> AppResult<Value> {
    let (app, active) = state.snapshot_app_and_active()?;
    let profile_dns = active
        .as_ref()
        .and_then(|p| p.content.as_ref())
        .and_then(|v| v.pointer("/runtime/dns"))
        .filter(|dns| !dns.is_null());
    let preference = active
        .as_ref()
        .map(|p| p.dns_preference)
        .unwrap_or_default();
    let preferred = crate::configuration::compose::profile_dns_wins(&app, active.as_ref());
    let config = if preferred {
        profile_dns
            .cloned()
            .ok_or_else(|| AppError::internal("missing profile DNS"))?
    } else {
        serde_json::to_value(&app.dns).map_err(|_| AppError::internal("failed serializing DNS"))?
    };
    let enabled = preferred || !app.dns_disabled;
    let hijack = enabled && app.system_proxy.tun.dns_hijack;
    let binding = serde_json::json!({
        "definition": config, "enabled": enabled, "hijack": hijack,
        "active": active.as_ref().map(|p| (&p.id, p.revision)),
        "client": app.dns, "clientDisabled": app.dns_disabled,
        "dnsCustomized": app.dns_customized, "dnsPreference": preference,
    });
    let digest = crate::services::rule_artifact::sha256_hex(binding.to_string().as_bytes());
    Ok(
        serde_json::json!({"config": config, "disabled": !enabled, "dnsHijack": hijack, "digest": digest}),
    )
}

pub(super) async fn edit_snapshot(state: &AppState) -> AppResult<Value> {
    let _operation = state.runtime_apply_lock().lock().await;
    snapshot(state)
}

pub(super) async fn apply(state: &AppState, input: GuiDnsSettingsInput) -> AppResult<Value> {
    let _operation = state.runtime_apply_lock().lock().await;
    if let Some(expected) = input.expected_digest.as_deref() {
        if snapshot(state)?["digest"].as_str() != Some(expected) {
            return Err(AppError::conflict(
                "dns",
                "edit_snapshot",
                "DNS 配置已变化，请重新读取后保存",
            ));
        }
    }
    let old = state.get_app_config()?;
    let system_proxy = input.dns_hijack.map(|hijack| AppSystemProxyConfigPatch {
        tun: Some(AppTunConfigPatch {
            dns_hijack: Some(hijack),
            ..Default::default()
        }),
        ..Default::default()
    });
    let patch = AppConfigPatch {
        dns: if input.disabled == Some(true) {
            None
        } else {
            Some(input.config)
        },
        dns_disabled: input.disabled,
        dns_customized: input.dns_customized.or(Some(true)),
        system_proxy,
        ..Default::default()
    };
    let next = crate::services::app_config::prepare_update(&old, patch)?;
    let (_, outcome) =
        crate::services::app_config::commit_and_apply_locked(state, old, next).await?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn offline_disable_saves_preference_but_profile_can_keep_dns_enabled() {
        use crate::models::proxy_config::ProxyDnsPreference::{Auto, UseClient, UseProfile};

        for (preference, disabled) in [(Auto, true), (UseClient, true), (UseProfile, false)] {
            let app = crate::models::app_config::AppConfig::default();
            let profile = serde_json::from_value(json!({
                "id": "dns-test", "name": "DNS",
                "dnsPreference": preference,
                "createdAtUnixMs": 1, "updatedAtUnixMs": 1,
                "content": {
                    "runtime": {"dns": app.dns},
                    "route": {"final": {"type": "route", "outbound": "direct"}},
                    "outbounds": [{"tag": "direct", "protocol": {"type": "direct"}}]
                }
            }))
            .unwrap();
            let state = AppState::with_test_configs(app, vec![profile], Some("dns-test"));
            let before = edit_snapshot(&state).await.unwrap();
            let input = serde_json::from_value(json!({
                "config": before["config"], "disabled": true, "dnsHijack": false,
                "expectedDigest": before["digest"]
            }))
            .unwrap();
            assert_eq!(apply(&state, input).await.unwrap()["applied"], false);
            let saved = state.get_app_config().unwrap();
            assert!(saved.dns_disabled);
            assert!(saved.dns_customized);
            let after = edit_snapshot(&state).await.unwrap();
            assert_ne!(before["digest"], after["digest"]);
            assert_eq!(after["disabled"], disabled, "{preference:?}");
        }
    }

    #[tokio::test]
    async fn offline_save_does_not_claim_runtime_apply_and_stale_snapshot_does_not_write() {
        let state = AppState::default();
        let snapshot = edit_snapshot(&state).await.unwrap();
        let input = || {
            serde_json::from_value::<GuiDnsSettingsInput>(json!({
                "config": snapshot["config"], "disabled": true, "dnsHijack": false,
                "expectedDigest": snapshot["digest"],
            }))
            .unwrap()
        };
        let receipt = apply(&state, input()).await.unwrap();
        assert_eq!(receipt["applied"], false);
        assert_eq!(snapshot["disabled"], false);
        assert!(state.get_app_config().unwrap().dns_disabled);
        let error = apply(&state, input()).await.unwrap_err();
        assert_eq!(error.code, "conflict");
        assert!(state.get_app_config().unwrap().dns_disabled);
    }
}
