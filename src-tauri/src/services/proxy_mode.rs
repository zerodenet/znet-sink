use serde_json::{Map, Value};
use tauri::{AppHandle, State};

use crate::configuration::runtime_apply::{self, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::models::{
    core_process::CoreProcessState,
    gui_core::{GuiProxyMode, GuiProxyModeStatus, GuiSetProxyModeInput},
    proxy_config::ProxyConfig,
};
use crate::services::{common, core_process, system_proxy};
use crate::state::app_state::AppState;

mod target;

const GROUP_KEYS: &[&str] = &[
    "outbound_groups",
    "policy_groups",
    "policies",
    "proxy-groups",
    "proxy_groups",
];
const OUTBOUND_KEYS: &[&str] = &["outbounds", "proxies"];

pub async fn status(state: &AppState) -> AppResult<GuiProxyModeStatus> {
    let (app, active) = state.snapshot_app_and_active()?;
    let core_running = core_process::refresh_status(state)?.state == CoreProcessState::Running;
    Ok(build_status_from_active(
        active.as_ref(),
        &app.user_endpoints,
        false,
        core_running,
        false,
        false,
        None,
    )
    .await)
}

pub async fn set(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    input: GuiSetProxyModeInput,
) -> AppResult<GuiProxyModeStatus> {
    let _operation = state.runtime_apply_lock().lock().await;
    state.ensure_client_scope(input.expected_scope.as_ref())?;
    let core_was_running =
        core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    let (app, active) = state.snapshot_app_and_active()?;
    let previous = active.ok_or_else(|| AppError::invalid_argument("no active proxy config"))?;
    let content = previous.content.as_ref().ok_or_else(|| {
        AppError::invalid_argument("active proxy config does not contain JSON content")
    })?;
    let normalized_outbound = common::normalize_optional(input.global_outbound);
    let mut validated_preview = content.clone();
    let _ =
        crate::configuration::user_endpoints::merge(&mut validated_preview, &app.user_endpoints);
    apply_route_mode(
        &mut validated_preview,
        &input.mode,
        normalized_outbound.as_deref(),
    )?;
    let effective_global_outbound = match input.mode {
        GuiProxyMode::Global => route_global_outbound(&validated_preview),
        GuiProxyMode::Rule | GuiProxyMode::Direct => normalized_outbound,
    };
    let next_pref = crate::models::proxy_config::ProxyModePreference {
        mode: input.mode.clone(),
        global_outbound: effective_global_outbound,
    };
    let previous_pref = previous.proxy_mode.clone();

    state.db().update_proxy_config_tx(&previous.id, |cfg| {
        cfg.proxy_mode = Some(next_pref.clone());
        cfg.updated_at_unix_ms = common::now_unix_ms();
        Ok(true)
    })?;
    state.sync_memory_from_db()?;

    let adapter = state.active_kernel()?;
    let descriptor = adapter.descriptor();
    let mode_apply_result = if core_was_running && !descriptor.capabilities.config_hot_reload {
        let mode_str = match input.mode {
            GuiProxyMode::Rule => "rule",
            GuiProxyMode::Direct => "direct",
            GuiProxyMode::Global => "global",
        };
        let options = crate::services::core_config::ipc_options_from_app_config(&app.core);
        match adapter
            .set_mode(
                mode_str.to_string(),
                next_pref.global_outbound.clone(),
                options,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(err) => Err((err, true)),
        }
    } else {
        let outcome =
            runtime_apply::apply_active_locked(state.inner(), ApplyTrigger::RouteEdited).await?;
        if core_was_running {
            match outcome.require_success() {
                Ok(()) => Ok(()),
                Err(err) => Err((
                    err,
                    outcome.status == crate::configuration::runtime_apply::ApplyStatus::Failed,
                )),
            }
        } else {
            Ok(())
        }
    };
    if let Err((err, rollback)) = mode_apply_result {
        if rollback {
            let _ = state.db().update_proxy_config_tx(&previous.id, |cfg| {
                cfg.proxy_mode = previous_pref.clone();
                cfg.updated_at_unix_ms = common::now_unix_ms();
                Ok(true)
            });
            let _ = state.sync_memory_from_db();
        }
        return Err(err);
    }
    let restart = core_was_running && input.restart_core.unwrap_or(false);
    if restart {
        crate::commands::core_process::restart_managed(app_handle.clone())
            .await
            .and_then(|result| result.require_restored())?;
    }
    let (latest_app, latest_active) = state.snapshot_app_and_active()?;
    Ok(build_status_from_active(
        latest_active.as_ref(),
        &latest_app.user_endpoints,
        true,
        core_process::refresh_status(state.inner())?.state == CoreProcessState::Running,
        restart,
        core_was_running && !restart,
        None,
    )
    .await)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EffectiveProxyMode {
    pub mode: GuiProxyMode,
    pub global_outbound: Option<String>,
    pub reason: Option<String>,
}

/// Single authoritative effective proxy-mode resolver shared by runtime
/// composition (`compose.rs`), status queries (`proxy_mode::status`),
/// `runtime_state`, and the desktop tray.
pub(crate) fn resolve_effective_mode(
    content: &Value,
    preference: Option<&crate::models::proxy_config::ProxyModePreference>,
) -> EffectiveProxyMode {
    if let Some(pref) = preference {
        return match pref.mode {
            GuiProxyMode::Global => {
                if let Some(target) = pref
                    .global_outbound
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if target::validate(content, target).is_ok() {
                        EffectiveProxyMode {
                            mode: GuiProxyMode::Global,
                            global_outbound: Some(target.to_string()),
                            reason: None,
                        }
                    } else {
                        EffectiveProxyMode {
                            mode: GuiProxyMode::Rule,
                            global_outbound: None,
                            reason: Some(format!(
                                "原全局出口「{target}」已不存在，已自动回退到规则模式"
                            )),
                        }
                    }
                } else {
                    let resolved = resolve_global_outbound(content, None);
                    if target::validate(content, &resolved).is_ok() {
                        EffectiveProxyMode {
                            mode: GuiProxyMode::Global,
                            global_outbound: Some(resolved),
                            reason: None,
                        }
                    } else {
                        EffectiveProxyMode {
                            mode: GuiProxyMode::Rule,
                            global_outbound: None,
                            reason: Some("当前配置无可用全局出口，已自动回退到规则模式".into()),
                        }
                    }
                }
            }
            GuiProxyMode::Rule => EffectiveProxyMode {
                mode: GuiProxyMode::Rule,
                global_outbound: None,
                reason: None,
            },
            GuiProxyMode::Direct => EffectiveProxyMode {
                mode: GuiProxyMode::Direct,
                global_outbound: None,
                reason: None,
            },
        };
    }

    let detected = detect_route_mode(content).unwrap_or(DetectedRouteMode {
        mode: GuiProxyMode::Rule,
        reason: None,
    });
    match detected.mode {
        GuiProxyMode::Global => {
            let outbound = route_global_outbound(content);
            if let Some(target) = outbound.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if target::validate(content, target).is_ok() {
                    return EffectiveProxyMode {
                        mode: GuiProxyMode::Global,
                        global_outbound: Some(target.to_string()),
                        reason: detected.reason,
                    };
                }
                return EffectiveProxyMode {
                    mode: GuiProxyMode::Rule,
                    global_outbound: None,
                    reason: Some(format!(
                        "原全局出口「{target}」已不存在，已自动回退到规则模式"
                    )),
                };
            }
            EffectiveProxyMode {
                mode: GuiProxyMode::Global,
                global_outbound: outbound,
                reason: detected.reason,
            }
        }
        mode => EffectiveProxyMode {
            mode,
            global_outbound: route_global_outbound(content),
            reason: detected.reason,
        },
    }
}

async fn build_status_from_active(
    active: Option<&ProxyConfig>,
    user_endpoints: &[Value],
    exported: bool,
    core_running: bool,
    restarted_core: bool,
    requires_reconnect: bool,
    reason: Option<String>,
) -> GuiProxyModeStatus {
    let system_proxy_enabled = system_proxy::status_async()
        .await
        .map(|status| status.enabled)
        .unwrap_or(false);

    let Some(active) = active else {
        return GuiProxyModeStatus {
            mode: None,
            active_proxy_config_id: None,
            global_outbound: None,
            rule_count: 0,
            has_route: false,
            exported,
            core_running,
            restarted_core,
            system_proxy_enabled,
            requires_reconnect,
            reason: reason.or_else(|| Some("no active proxy config".to_string())),
        };
    };

    let route = active
        .content
        .as_ref()
        .and_then(|content| content.get("route"));
    let resolved = active.content.as_ref().map(|raw| {
        let mut merged = raw.clone();
        let _ = crate::configuration::user_endpoints::merge(&mut merged, user_endpoints);
        resolve_effective_mode(&merged, active.proxy_mode.as_ref())
    });
    let (mode, global_outbound, mode_reason) = match resolved {
        Some(eff) => (eff.mode, eff.global_outbound, eff.reason.or(reason)),
        None => (
            active
                .proxy_mode
                .as_ref()
                .map(|pref| pref.mode.clone())
                .unwrap_or(GuiProxyMode::Rule),
            active
                .proxy_mode
                .as_ref()
                .and_then(|pref| pref.global_outbound.clone()),
            reason,
        ),
    };

    GuiProxyModeStatus {
        mode: Some(mode),
        active_proxy_config_id: Some(active.id.clone()),
        global_outbound,
        rule_count: active.content.as_ref().map(rule_count).unwrap_or(0),
        has_route: route.is_some(),
        exported,
        core_running,
        restarted_core,
        system_proxy_enabled,
        requires_reconnect,
        reason: mode_reason,
    }
}

pub(crate) fn apply_route_mode(
    content: &mut Value,
    mode: &GuiProxyMode,
    global_outbound: Option<&str>,
) -> AppResult<()> {
    if matches!(mode, GuiProxyMode::Global) {
        if let Some(target) = global_outbound.filter(|tag| !tag.trim().is_empty()) {
            target::validate(content, target.trim())?;
        }
    }
    let outbound = match mode {
        GuiProxyMode::Global | GuiProxyMode::Rule => {
            Some(resolve_global_outbound(content, global_outbound))
        }
        GuiProxyMode::Direct => None,
    };

    let root = content.as_object_mut().ok_or_else(|| {
        AppError::invalid_argument("active proxy config content must be a JSON object")
    })?;
    remove_legacy_route_mode(root);

    match mode {
        GuiProxyMode::Global => {
            let outbound = outbound.clone().unwrap_or_else(|| "proxy".to_string());
            set_top_level_mode(
                root,
                serde_json::json!({ "type": "global", "outbound": outbound }),
            );
            ensure_route_final(root, serde_json::json!({ "type": "direct" }));
        }
        GuiProxyMode::Rule => {
            set_top_level_mode(root, serde_json::json!({ "type": "rule" }));
            let outbound = outbound.clone().unwrap_or_else(|| "proxy".to_string());
            ensure_route_final(
                root,
                serde_json::json!({ "type": "route", "outbound": outbound }),
            );
        }
        GuiProxyMode::Direct => {
            set_top_level_mode(root, serde_json::json!({ "type": "direct" }));
            ensure_route_final(root, serde_json::json!({ "type": "direct" }));
        }
    };

    Ok(())
}

fn ensure_object_field<'a>(
    root: &'a mut Map<String, Value>,
    key: &str,
) -> &'a mut Map<String, Value> {
    let needs_replace = !root.get(key).is_some_and(Value::is_object);
    if needs_replace {
        root.insert(key.to_string(), Value::Object(Map::new()));
    }

    root.get_mut(key)
        .and_then(Value::as_object_mut)
        .expect("route object is inserted before access")
}

fn set_top_level_mode(root: &mut Map<String, Value>, mode: Value) {
    root.insert("mode".to_string(), mode);
}

fn remove_legacy_route_mode(root: &mut Map<String, Value>) {
    if let Some(route) = root.get_mut("route").and_then(Value::as_object_mut) {
        route.remove("mode");
    }
}

fn ensure_route_final(root: &mut Map<String, Value>, default_final: Value) {
    let route = ensure_object_field(root, "route");
    route
        .entry("final".to_string())
        .or_insert_with(|| default_final);
}

#[derive(Clone, Debug)]
pub(crate) struct DetectedRouteMode {
    pub(crate) mode: GuiProxyMode,
    pub(crate) reason: Option<String>,
}

pub(crate) fn detect_route_mode(content: &Value) -> Option<DetectedRouteMode> {
    if let Some(mode_value) = content.get("mode") {
        if let Some(detected) = detect_mode_value(mode_value) {
            return Some(detected);
        }
    }
    if let Some(mode_value) = content.get("route").and_then(|route| route.get("mode")) {
        if let Some(detected) = detect_mode_value(mode_value) {
            return Some(detected);
        }
    }

    let route = content.get("route")?;
    if route
        .get("final")
        .and_then(|final_route| final_route.get("type"))
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.eq_ignore_ascii_case("direct"))
    {
        return Some(DetectedRouteMode {
            mode: GuiProxyMode::Direct,
            reason: None,
        });
    }

    Some(DetectedRouteMode {
        mode: GuiProxyMode::Rule,
        reason: None,
    })
}

pub(crate) fn route_global_outbound(content: &Value) -> Option<String> {
    content
        .get("mode")
        .and_then(|mode| mode.get("outbound"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            content
                .get("route")
                .and_then(|route| route.get("mode"))
                .and_then(|mode| mode.get("outbound"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToString::to_string)
        })
        .or_else(|| {
            content
                .get("route")
                .and_then(|route| route.get("final"))
                .and_then(|final_route| final_route.get("outbound"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToString::to_string)
        })
}

fn rule_count(content: &Value) -> usize {
    content
        .get("route")
        .and_then(|route| route.get("rules"))
        .and_then(Value::as_array)
        .or_else(|| content.get("rules").and_then(Value::as_array))
        .map(Vec::len)
        .unwrap_or(0)
}

pub(crate) fn resolve_global_outbound(content: &Value, provided: Option<&str>) -> String {
    provided
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
        .or_else(|| route_global_outbound(content))
        .or_else(|| find_tag(content, GROUP_KEYS, "proxy"))
        .or_else(|| find_tag(content, OUTBOUND_KEYS, "proxy"))
        .or_else(|| find_first_non_direct_tag(content, GROUP_KEYS))
        .or_else(|| find_first_non_direct_tag(content, OUTBOUND_KEYS))
        .or_else(|| find_first_tag(content, GROUP_KEYS))
        .or_else(|| find_first_tag(content, OUTBOUND_KEYS))
        .unwrap_or_else(|| "proxy".to_string())
}

fn find_tag(content: &Value, array_keys: &[&str], expected: &str) -> Option<String> {
    array_keys.iter().find_map(|key| {
        content
            .get(*key)
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find_map(|item| {
                    item_tag(item).filter(|tag| tag.eq_ignore_ascii_case(expected))
                })
            })
    })
}

fn find_first_non_direct_tag(content: &Value, array_keys: &[&str]) -> Option<String> {
    array_keys.iter().find_map(|key| {
        content
            .get(*key)
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find_map(|item| {
                    item_tag(item).filter(|tag| !tag.eq_ignore_ascii_case("direct"))
                })
            })
    })
}

fn find_first_tag(content: &Value, array_keys: &[&str]) -> Option<String> {
    array_keys.iter().find_map(|key| {
        content
            .get(*key)
            .and_then(Value::as_array)
            .and_then(|items| items.iter().find_map(item_tag))
    })
}

fn item_tag(item: &Value) -> Option<String> {
    item.get("tag")
        .or_else(|| item.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(ToString::to_string)
}

fn detect_mode_value(mode_value: &Value) -> Option<DetectedRouteMode> {
    let raw_mode = mode_value
        .as_str()
        .or_else(|| mode_value.get("type").and_then(Value::as_str))
        .or_else(|| mode_value.get("kind").and_then(Value::as_str))?
        .trim()
        .to_ascii_lowercase();

    Some(match raw_mode.as_str() {
        "global" => DetectedRouteMode {
            mode: GuiProxyMode::Global,
            reason: None,
        },
        "rule" => DetectedRouteMode {
            mode: GuiProxyMode::Rule,
            reason: None,
        },
        "direct" => DetectedRouteMode {
            mode: GuiProxyMode::Direct,
            reason: None,
        },
        _ => DetectedRouteMode {
            mode: GuiProxyMode::Rule,
            reason: Some(format!("unknown route mode `{raw_mode}`, treated as rule")),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::proxy_config::ProxyModePreference;
    use serde_json::json;

    #[tokio::test]
    async fn missing_global_outbound_falls_back_consistently_in_status_and_compose() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let mut cfg = ProxyConfig {
            id: "cfg-mode-fallback".into(),
            name: "Sub".into(),
            position: 0,
            content: Some(json!({
                "outbounds": [
                    { "tag": "direct", "protocol": { "type": "direct" } },
                    { "tag": "hk-1", "protocol": { "type": "socks5", "server": "127.0.0.1", "port": 1080 } }
                ],
                "route": { "rules": [], "final": { "type": "route", "outbound": "hk-1" } }
            })),
            subscription: None,
            selections: Default::default(),
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            proxy_mode: Some(ProxyModePreference {
                mode: GuiProxyMode::Global,
                global_outbound: Some("removed-jp-node".into()),
            }),
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut cfg, None, false)
            .unwrap();
        state.db().set_active_proxy_config(Some(&cfg.id)).unwrap();
        state.sync_memory_from_db().unwrap();

        let status = status(&state).await.unwrap();
        assert_eq!(status.mode, Some(GuiProxyMode::Rule));
        assert_eq!(status.global_outbound, None);
        assert!(status
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("removed-jp-node")));

        let app = state.get_app_config().unwrap();
        let composed =
            crate::configuration::compose::build_runtime_config(&app, &cfg, dir.path(), None)
                .unwrap()
                .kernel_config;
        assert_eq!(composed["mode"]["type"], "rule");
    }
}
