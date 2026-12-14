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
    let active = active_proxy_config(state)?;
    #[cfg(target_os = "android")]
    {
        use crate::kernel::adapter::KernelAdapter;
        let platform = crate::mobile_host::snapshot();
        let core_running = platform.kernel_state == znet_client_core::mobile::KernelState::Ready;
        let current_instance_id = platform.core_instance_id.clone();
        let base =
            build_status_from_active(active.as_ref(), false, core_running, false, false, None)
                .await;
        let live_readback = if core_running {
            let adapter = crate::kernel::zero::ZeroAdapter::new();
            let id_before = crate::mobile_host::snapshot().core_instance_id;
            let result = adapter
                .query_config(Default::default())
                .await
                .map(|config| {
                    let id_after = crate::mobile_host::snapshot().core_instance_id;
                    let bound_id = if id_before.is_some() && id_before == id_after {
                        id_after
                    } else {
                        None
                    };
                    AndroidRuntimeModeReadback {
                        core_instance_id: bound_id,
                        config,
                    }
                });
            Some(result)
        } else {
            None
        };
        let unconfirmed = state.unconfirmed_runtime_mode();
        let (reconciled, clear_unconfirmed) = apply_android_runtime_status_reconciliation(
            base,
            core_running,
            current_instance_id.as_deref(),
            live_readback,
            unconfirmed.as_ref(),
        );
        if clear_unconfirmed {
            state.set_unconfirmed_runtime_mode(None);
        }
        return Ok(reconciled);
    }
    #[cfg(not(target_os = "android"))]
    {
        let core_running = core_process::refresh_status(state)?.state == CoreProcessState::Running;
        Ok(
            build_status_from_active(active.as_ref(), false, core_running, false, false, None)
                .await,
        )
    }
}

pub async fn set(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    input: GuiSetProxyModeInput,
) -> AppResult<GuiProxyModeStatus> {
    let _operation = state.runtime_apply_lock().lock().await;
    state.ensure_client_scope(input.expected_scope.as_ref())?;
    #[cfg(target_os = "android")]
    let (core_was_running, expected_core_instance_id) = {
        let platform = crate::mobile_host::snapshot();
        (
            platform.kernel_state == znet_client_core::mobile::KernelState::Ready,
            platform.core_instance_id,
        )
    };
    #[cfg(not(target_os = "android"))]
    let core_was_running =
        core_process::refresh_status(state.inner())?.state == CoreProcessState::Running;
    let previous = active_proxy_config(state.inner())?
        .ok_or_else(|| AppError::invalid_argument("no active proxy config"))?;
    let mut candidate = previous.clone();
    let content = candidate.content.as_mut().ok_or_else(|| {
        AppError::invalid_argument("active proxy config does not contain JSON content")
    })?;
    let normalized_outbound = common::normalize_optional(input.global_outbound);
    apply_route_mode(content, &input.mode, normalized_outbound.as_deref())?;
    #[cfg(not(target_os = "android"))]
    runtime_apply::apply_profile_edit_locked(
        state.inner(),
        &previous,
        candidate.clone(),
        ApplyTrigger::RouteEdited,
    )
    .await?
    .require_committed_edit()?;
    #[cfg(target_os = "android")]
    let saved = save_mode_candidate(state.inner(), &previous, candidate)?;
    #[cfg(target_os = "android")]
    {
        if core_was_running {
            use crate::kernel::adapter::KernelAdapter;
            let mode_str = match input.mode {
                GuiProxyMode::Global => "global",
                GuiProxyMode::Rule => "rule",
                GuiProxyMode::Direct => "direct",
            };
            let target_outbound = if matches!(input.mode, GuiProxyMode::Global) {
                active_proxy_config(state.inner())?
                    .as_ref()
                    .and_then(|profile| profile.content.as_ref())
                    .and_then(route_global_outbound)
                    .or(normalized_outbound)
            } else {
                None
            };
            let previous_mode = previous
                .content
                .as_ref()
                .and_then(detect_route_mode)
                .map(|detected| detected.mode);
            let previous_outbound = previous.content.as_ref().and_then(route_global_outbound);
            let adapter = crate::kernel::zero::ZeroAdapter::new();
            let previous_for_rollback = previous.clone();
            let rollback_state = state.inner();
            let apply_res = apply_android_runtime_mode(
                &input.mode,
                target_outbound.as_deref(),
                previous_mode.as_ref(),
                previous_outbound.as_deref(),
                expected_core_instance_id.as_deref(),
                || async {
                    adapter
                        .set_mode(
                            mode_str.to_string(),
                            target_outbound.clone(),
                            Default::default(),
                        )
                        .await
                },
                || async {
                    let id_before = crate::mobile_host::snapshot().core_instance_id;
                    let config = adapter.query_config(Default::default()).await?;
                    let id_after = crate::mobile_host::snapshot().core_instance_id;
                    let bound_id = if id_before.is_some() && id_before == id_after {
                        id_after
                    } else {
                        None
                    };
                    Ok(AndroidRuntimeModeReadback {
                        core_instance_id: bound_id,
                        config,
                    })
                },
                || async move {
                    save_mode_candidate(rollback_state, &saved, previous_for_rollback).map(|_| ())
                },
            )
            .await;
            match apply_res {
                Ok(()) => {
                    state.set_unconfirmed_runtime_mode(None);
                }
                Err(err) => {
                    if err.code == "result_unknown" {
                        state.set_unconfirmed_runtime_mode(Some(
                            crate::state::app_state::UnconfirmedRuntimeModeState {
                                core_instance_id: expected_core_instance_id,
                                profile_id: Some(previous.id.clone()),
                                reason: err.message.clone(),
                            },
                        ));
                    } else {
                        state.set_unconfirmed_runtime_mode(None);
                    }
                    return Err(err);
                }
            }
        } else {
            state.set_unconfirmed_runtime_mode(None);
        }
        let running_now = crate::mobile_host::snapshot().kernel_state
            == znet_client_core::mobile::KernelState::Ready;
        return Ok(build_status_from_active(
            active_proxy_config(state.inner())?.as_ref(),
            true,
            running_now,
            false,
            false,
            None,
        )
        .await);
    }
    #[cfg(not(target_os = "android"))]
    {
        let restart = core_was_running && input.restart_core.unwrap_or(false);
        if restart {
            let result = crate::commands::core_process::restart_managed(app_handle.clone())
                .await
                .and_then(|result| result.require_restored());
            if let Err(mut error) = result {
                match active_proxy_config(state.inner()).and_then(|current| {
                    let current = current
                        .ok_or_else(|| AppError::invalid_argument("no active proxy config"))?;
                    if current.id != candidate.id || current.content != candidate.content {
                        return Err(AppError::conflict(
                            "proxy_config",
                            &candidate.id,
                            "配置已变化，未回滚模式",
                        ));
                    }
                    save_mode_candidate(state.inner(), &current, previous)
                }) {
                    Err(rollback) => error
                        .message
                        .push_str(&format!("; mode rollback failed: {}", rollback.message)),
                    Ok(_) => {
                        if let Err(rollback) =
                            crate::commands::core_process::restart_managed(app_handle.clone())
                                .await
                                .and_then(|result| result.require_restored())
                        {
                            error.message.push_str(&format!(
                                "; runtime rollback failed: {}",
                                rollback.message
                            ));
                        }
                    }
                }
                return Err(error);
            }
        }
        Ok(build_status_from_active(
            active_proxy_config(state.inner())?.as_ref(),
            true,
            core_process::refresh_status(state.inner())?.state == CoreProcessState::Running,
            restart,
            core_was_running && !restart,
            None,
        )
        .await)
    }
}

fn save_mode_candidate(
    state: &AppState,
    previous: &ProxyConfig,
    mut candidate: ProxyConfig,
) -> AppResult<ProxyConfig> {
    if previous.id != candidate.id {
        return Err(AppError::conflict(
            "proxy_config",
            &previous.id,
            "配置已变化，未保存模式",
        ));
    }
    let app = state.get_app_config()?;
    let bundle = crate::configuration::compose::build_runtime_config(
        &app,
        &candidate,
        state.db().data_dir(),
        None,
    )?;
    crate::configuration::compose::validate_kernel_candidate(&bundle)?;
    candidate.updated_at_unix_ms = common::now_unix_ms();
    state
        .db()
        .upsert_proxy_config(&mut candidate, Some(previous.revision), false)?;
    state.sync_memory_from_db()?;
    Ok(candidate)
}

fn active_proxy_config(state: &AppState) -> AppResult<Option<ProxyConfig>> {
    state.get_active_proxy_config()
}

async fn build_status_from_active(
    active: Option<&ProxyConfig>,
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
    let detected = active.content.as_ref().and_then(detect_route_mode);
    let mode = detected
        .as_ref()
        .map(|detected| detected.mode.clone())
        .unwrap_or(GuiProxyMode::Rule);
    let mode_reason = detected
        .and_then(|detected| detected.reason)
        .or_else(|| reason.clone());

    GuiProxyModeStatus {
        mode: Some(mode),
        active_proxy_config_id: Some(active.id.clone()),
        global_outbound: active.content.as_ref().and_then(route_global_outbound),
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
    if rule_count(content) == 0
        && route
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

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn parse_mode_str(mode: &str) -> AppResult<GuiProxyMode> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "global" => Ok(GuiProxyMode::Global),
        "rule" => Ok(GuiProxyMode::Rule),
        "direct" => Ok(GuiProxyMode::Direct),
        other => Err(AppError::invalid_argument(format!(
            "unsupported proxy mode `{other}`"
        ))),
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn hot_switch_response_from_status(status: &GuiProxyModeStatus) -> Value {
    serde_json::json!({
        "accepted": true,
        "mode": status.mode.as_ref().map(mode_label),
        "globalOutbound": status.global_outbound,
        "requiresReconnect": status.requires_reconnect,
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

#[derive(Clone, Debug)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) struct AndroidRuntimeModeReadback {
    pub(crate) core_instance_id: Option<String>,
    pub(crate) config: Value,
}

fn is_uncertain_error_code(code: &str) -> bool {
    matches!(
        code.trim().to_ascii_lowercase().as_str(),
        "timeout"
            | "timed_out"
            | "io"
            | "io_error"
            | "transport"
            | "result_unknown"
            | "disconnected"
            | "connection_closed"
            | "core_unavailable"
            | "busy"
            | "stopping"
    )
}

fn details_has_uncertain_code(value: &Value, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    let Some(obj) = value.as_object() else {
        return false;
    };
    if obj
        .get("code")
        .and_then(Value::as_str)
        .is_some_and(is_uncertain_error_code)
    {
        return true;
    }
    if let Some(inner_error) = obj.get("error") {
        if details_has_uncertain_code(inner_error, depth + 1) {
            return true;
        }
    }
    if let Some(inner_details) = obj.get("details") {
        if details_has_uncertain_code(inner_details, depth + 1) {
            return true;
        }
    }
    false
}

/// Detect uncertain transport / bridge / JNI errors — including wrapped JNI
/// timeouts where the outer `AppError.code` is `"core_error"` and the inner
/// `details.error.code` (or `details.code`) is `"timeout"`, `"io"`, `"transport"`,
/// `"result_unknown"`, or `"disconnected"`.
pub(crate) fn is_uncertain_runtime_mode_error(error: &AppError) -> bool {
    if is_uncertain_error_code(error.code) {
        return true;
    }
    error
        .details
        .as_ref()
        .is_some_and(|details| details_has_uncertain_code(details, 0))
}

fn is_definite_runtime_mode_rejection(error: &AppError) -> bool {
    if is_uncertain_runtime_mode_error(error) {
        return false;
    }
    matches!(
        error.code,
        "invalid_argument"
            | "forbidden"
            | "not_found"
            | "conflict"
            | "core_error"
            | "api_error"
            | "stale_identity"
            | "unsupported"
            | "not_running"
    )
}

fn runtime_config_matches_mode(
    snapshot: &Value,
    expected_mode: &GuiProxyMode,
    expected_outbound: Option<&str>,
) -> bool {
    let Some(mode_value) = snapshot.get("mode") else {
        return false;
    };
    let Some(detected) = detect_mode_value(mode_value) else {
        return false;
    };
    if detected.reason.is_some() || &detected.mode != expected_mode {
        return false;
    }
    if matches!(expected_mode, GuiProxyMode::Global) {
        if let Some(expected_ob) = expected_outbound.filter(|s| !s.trim().is_empty()) {
            let actual_ob = mode_value
                .get("outbound")
                .and_then(Value::as_str)
                .map(str::trim);
            if actual_ob != Some(expected_ob.trim()) {
                return false;
            }
        }
    }
    true
}

fn readback_matches_instance(
    readback: &AndroidRuntimeModeReadback,
    expected_core_instance_id: Option<&str>,
) -> bool {
    match expected_core_instance_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(expected) => readback.core_instance_id.as_deref() == Some(expected),
        None => true,
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn apply_android_runtime_status_reconciliation(
    mut status: GuiProxyModeStatus,
    core_running: bool,
    current_core_instance_id: Option<&str>,
    live_readback: Option<AppResult<AndroidRuntimeModeReadback>>,
    unconfirmed: Option<&crate::state::app_state::UnconfirmedRuntimeModeState>,
) -> (GuiProxyModeStatus, bool) {
    if !core_running {
        return (status, unconfirmed.is_some());
    }
    let relevant_unconfirmed = unconfirmed.filter(|entry| {
        match (entry.core_instance_id.as_deref(), current_core_instance_id) {
            (Some(recorded), Some(current)) => recorded == current,
            (None, _) => true,
            _ => false,
        }
    });
    if let Some(Ok(readback)) = live_readback {
        if readback_matches_instance(&readback, current_core_instance_id) {
            if let Some(mode_value) = readback.config.get("mode") {
                if let Some(detected) = detect_mode_value(mode_value).filter(|d| d.reason.is_none())
                {
                    let live_outbound = route_global_outbound(&readback.config);
                    let persisted_matches = status.mode.as_ref() == Some(&detected.mode)
                        && (!matches!(detected.mode, GuiProxyMode::Global)
                            || status.global_outbound.as_deref().map(str::trim)
                                == live_outbound.as_deref().map(str::trim));
                    status.mode = Some(detected.mode.clone());
                    if matches!(detected.mode, GuiProxyMode::Global) {
                        status.global_outbound = live_outbound;
                    }
                    if persisted_matches {
                        status.requires_reconnect = false;
                        status.reason = None;
                        return (status, unconfirmed.is_some());
                    }
                    status.requires_reconnect = true;
                    status.reason =
                        Some("运行态代理模式与本地配置不一致，请重新切换或重连 VPN".to_string());
                    return (status, false);
                }
            }
        }
    }
    if let Some(entry) = relevant_unconfirmed {
        status.mode = None;
        status.global_outbound = None;
        status.requires_reconnect = true;
        status.reason = Some(entry.reason.clone());
        return (status, false);
    }
    status.mode = None;
    status.global_outbound = None;
    status.requires_reconnect = true;
    status.reason = Some("无法从运行态确认当前代理模式，请刷新状态核对".to_string());
    (status, false)
}

/// Authoritatively apply and readback-confirm a routing mode switch against the
/// embedded Android Zero Core runtime.
/// - Never swallows `set_mode` errors.
/// - Recognizes uncertain transport/JNI timeout errors even when wrapped inside
///   `core_error` `details.error.code` and reconciles via read-only readback.
/// - Binds readback confirmation to `expected_core_instance_id` and verifies
///   BOTH mode kind AND global outbound tag (`global(A)` != `global(B)`).
/// - Rolls back the persisted profile when runtime definitely rejected the change
///   or readback proves the exact previous `(mode, outbound)` is still active on
///   the same core instance.
/// - If still unconfirmed or core instance changed, returns `result_unknown`
///   without claiming `requires_reconnect = false` and without blind retry.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn apply_android_runtime_mode<
    FSet,
    FutSet,
    FRead,
    FutRead,
    FRollback,
    FutRollback,
>(
    desired_mode: &GuiProxyMode,
    desired_outbound: Option<&str>,
    previous_mode: Option<&GuiProxyMode>,
    previous_outbound: Option<&str>,
    expected_core_instance_id: Option<&str>,
    set_mode: FSet,
    readback_config: FRead,
    rollback_persisted: FRollback,
) -> AppResult<()>
where
    FSet: FnOnce() -> FutSet,
    FutSet: std::future::Future<Output = AppResult<Value>>,
    FRead: FnOnce() -> FutRead,
    FutRead: std::future::Future<Output = AppResult<AndroidRuntimeModeReadback>>,
    FRollback: FnOnce() -> FutRollback,
    FutRollback: std::future::Future<Output = AppResult<()>>,
{
    match set_mode().await {
        Ok(response) => {
            if response.get("accepted").and_then(Value::as_bool) == Some(false) {
                let mut err = AppError {
                    code: "core_error",
                    message: "运行态拒绝了代理模式切换，已回滚本地配置".to_string(),
                    details: Some(serde_json::json!({
                        "accepted": false,
                        "expected_mode": mode_label(desired_mode),
                        "core_instance_id": expected_core_instance_id,
                        "mismatch_reason": "mode_set_not_accepted",
                    })),
                };
                if let Err(rollback) = rollback_persisted().await {
                    err.message
                        .push_str(&format!("; mode rollback failed: {}", rollback.message));
                }
                return Err(err);
            }
            match readback_config().await {
                Ok(readback)
                    if !readback_matches_instance(&readback, expected_core_instance_id) =>
                {
                    Err(AppError {
                        code: "result_unknown",
                        message:
                            "运行态内核实例在模式切换期间发生变化，未能确认当前模式，请刷新状态核对"
                                .to_string(),
                        details: Some(serde_json::json!({
                            "unconfirmed": true,
                            "requiresReconnect": true,
                            "instanceMismatch": true,
                            "expected_mode": mode_label(desired_mode),
                            "core_instance_id": readback.core_instance_id,
                            "mismatch_reason": "core_instance_changed",
                        })),
                    })
                }
                Ok(readback)
                    if runtime_config_matches_mode(
                        &readback.config,
                        desired_mode,
                        desired_outbound,
                    ) =>
                {
                    Ok(())
                }
                Ok(readback) => {
                    let mut err = AppError {
                        code: "core_error",
                        message: "运行态模式读回与目标不一致，已回滚本地配置".to_string(),
                        details: Some(build_mode_mismatch_details(
                            desired_mode,
                            desired_outbound,
                            &readback,
                            false,
                            "readback_mode_mismatch",
                        )),
                    };
                    if let Err(rollback) = rollback_persisted().await {
                        err.message
                            .push_str(&format!("; mode rollback failed: {}", rollback.message));
                    }
                    Err(err)
                }
                Err(readback_err) => Err(AppError {
                    code: "result_unknown",
                    message: format!(
                        "代理模式已提交但未能从运行态读回确认（{}），请刷新状态核对",
                        readback_err.message
                    ),
                    details: Some(serde_json::json!({
                        "unconfirmed": true,
                        "requiresReconnect": true,
                        "expected_mode": mode_label(desired_mode),
                        "core_instance_id": expected_core_instance_id,
                        "mismatch_reason": "readback_failed",
                    })),
                }),
            }
        }
        Err(mut err) if is_definite_runtime_mode_rejection(&err) => {
            if let Err(rollback) = rollback_persisted().await {
                err.message
                    .push_str(&format!("; mode rollback failed: {}", rollback.message));
            }
            Err(err)
        }
        Err(mut err) => {
            // Uncertain transport outcome: perform a read-only config query bound to
            // the original core_instance_id to reconcile without retrying `mode.set`.
            match readback_config().await {
                Ok(readback)
                    if !readback_matches_instance(&readback, expected_core_instance_id) =>
                {
                    Err(AppError {
                        code: "result_unknown",
                        message: format!(
                            "运行态内核实例在切换期间已变化，结果未确认（{}），请刷新状态核对",
                            err.message
                        ),
                        details: Some(serde_json::json!({
                            "unconfirmed": true,
                            "requiresReconnect": true,
                            "instanceMismatch": true,
                            "expected_mode": mode_label(desired_mode),
                            "core_instance_id": readback.core_instance_id,
                            "mismatch_reason": "core_instance_changed",
                        })),
                    })
                }
                Ok(readback)
                    if runtime_config_matches_mode(
                        &readback.config,
                        desired_mode,
                        desired_outbound,
                    ) =>
                {
                    Ok(())
                }
                Ok(readback)
                    if previous_mode.is_some_and(|prev| {
                        runtime_config_matches_mode(&readback.config, prev, previous_outbound)
                    }) =>
                {
                    if let Err(rollback) = rollback_persisted().await {
                        err.message
                            .push_str(&format!("; mode rollback failed: {}", rollback.message));
                    }
                    Err(err)
                }
                Ok(readback) => Err(AppError {
                    code: "result_unknown",
                    message: format!(
                        "运行态代理模式切换结果未确认（{}），请刷新状态核对",
                        err.message
                    ),
                    details: Some(build_mode_mismatch_details(
                        desired_mode,
                        desired_outbound,
                        &readback,
                        true,
                        "uncertain_mode_diverged",
                    )),
                }),
                Err(readback_err) => Err(AppError {
                    code: "result_unknown",
                    message: format!(
                        "运行态代理模式切换结果未确认（{}; readback: {}），请刷新状态核对",
                        err.message, readback_err.message
                    ),
                    details: Some(serde_json::json!({
                        "unconfirmed": true,
                        "requiresReconnect": true,
                        "expected_mode": mode_label(desired_mode),
                        "core_instance_id": expected_core_instance_id,
                        "mismatch_reason": "readback_failed",
                    })),
                }),
            }
        }
    }
}

fn mode_label(mode: &GuiProxyMode) -> &'static str {
    match mode {
        GuiProxyMode::Global => "global",
        GuiProxyMode::Rule => "rule",
        GuiProxyMode::Direct => "direct",
    }
}

fn build_mode_mismatch_details(
    desired_mode: &GuiProxyMode,
    desired_outbound: Option<&str>,
    readback: &AndroidRuntimeModeReadback,
    unconfirmed: bool,
    mismatch_reason: &str,
) -> Value {
    let observed_mode =
        detect_route_mode(&readback.config).map(|detected| mode_label(&detected.mode));
    let observed_outbound = route_global_outbound(&readback.config);
    let outbound_matched = match desired_mode {
        GuiProxyMode::Global => match desired_outbound {
            Some(expected) => observed_outbound.as_deref() == Some(expected),
            None => true,
        },
        _ => true,
    };
    let mut details = serde_json::json!({
        "expected_mode": mode_label(desired_mode),
        "observed_mode": observed_mode,
        "outbound_matched": outbound_matched,
        "core_instance_id": readback.core_instance_id,
        "mismatch_reason": mismatch_reason,
    });
    if unconfirmed {
        details["unconfirmed"] = Value::Bool(true);
        details["requiresReconnect"] = Value::Bool(true);
    }
    details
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
mod android_mode_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn readback(instance_id: &str, config: Value) -> AndroidRuntimeModeReadback {
        AndroidRuntimeModeReadback {
            core_instance_id: Some(instance_id.to_string()),
            config,
        }
    }

    #[tokio::test]
    async fn android_mode_confirmed_via_readback_succeeds_without_rollback() {
        let rollbacks = Arc::new(AtomicUsize::new(0));
        let rb = Arc::clone(&rollbacks);
        let result = apply_android_runtime_mode(
            &GuiProxyMode::Global,
            Some("proxy"),
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async { Ok(serde_json::json!({ "accepted": true })) },
            || async {
                Ok(readback(
                    "inst-1",
                    serde_json::json!({
                        "mode": { "kind": "global", "outbound": "proxy" }
                    }),
                ))
            },
            || async move {
                rb.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(result.is_ok());
        assert_eq!(rollbacks.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn android_mode_definite_rejection_or_readback_mismatch_rolls_back_and_errors() {
        // Case 1: core explicitly rejects set_mode
        let rollbacks = Arc::new(AtomicUsize::new(0));
        let rb = Arc::clone(&rollbacks);
        let err = apply_android_runtime_mode(
            &GuiProxyMode::Direct,
            None,
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async {
                Err(AppError {
                    code: "core_error",
                    message: "mode rejected".into(),
                    details: Some(serde_json::json!({
                        "ok": false,
                        "error": { "code": "invalid_mode", "message": "mode rejected" }
                    })),
                })
            },
            || async { unreachable!("definite rejection skips readback") },
            || async move {
                rb.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "core_error");
        assert_eq!(rollbacks.load(Ordering::SeqCst), 1);

        // Case 2: set_mode returns Ok but readback reveals runtime stayed on Rule
        let rollbacks2 = Arc::new(AtomicUsize::new(0));
        let rb2 = Arc::clone(&rollbacks2);
        let err2 = apply_android_runtime_mode(
            &GuiProxyMode::Direct,
            None,
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async { Ok(serde_json::json!({ "accepted": true })) },
            || async {
                Ok(readback(
                    "inst-1",
                    serde_json::json!({ "mode": { "kind": "rule" } }),
                ))
            },
            || async move {
                rb2.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err2.code, "core_error");
        assert_eq!(rollbacks2.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn android_mode_wrapped_jni_timeout_and_global_outbound_mismatch_reconcile_accurately() {
        // Real JNI timeout wraps `details.error.code == "timeout"` inside outer `code == "core_error"`.
        let wrapped_timeout = AppError::core_response(serde_json::json!({
            "api_id": "zero.api.v1",
            "ok": false,
            "error": { "code": "timeout", "message": "mobile runtime command timed out" }
        }));
        assert_eq!(wrapped_timeout.code, "core_error");
        assert!(is_uncertain_runtime_mode_error(&wrapped_timeout));
        assert!(!is_definite_runtime_mode_rejection(&wrapped_timeout));

        // Case A: wrapped JNI timeout while switching global(A) -> global(B), readback confirms global(B) -> Ok!
        let rb_a = Arc::new(AtomicUsize::new(0));
        let rb_a_c = Arc::clone(&rb_a);
        let res_a = apply_android_runtime_mode(
            &GuiProxyMode::Global,
            Some("node-B"),
            Some(&GuiProxyMode::Global),
            Some("node-A"),
            Some("inst-1"),
            || async { Err(wrapped_timeout.clone()) },
            || async {
                Ok(readback(
                    "inst-1",
                    serde_json::json!({ "mode": { "kind": "global", "outbound": "node-B" } }),
                ))
            },
            || async move {
                rb_a_c.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(res_a.is_ok());
        assert_eq!(rb_a.load(Ordering::SeqCst), 0);

        // Case B: wrapped JNI timeout switching global(A) -> global(B), readback shows global(A)
        // MUST NOT treat global(A) as global(B)! Recognizes exact previous global(A) and rolls back.
        let rb_b = Arc::new(AtomicUsize::new(0));
        let rb_b_c = Arc::clone(&rb_b);
        let err_b = apply_android_runtime_mode(
            &GuiProxyMode::Global,
            Some("node-B"),
            Some(&GuiProxyMode::Global),
            Some("node-A"),
            Some("inst-1"),
            || async { Err(wrapped_timeout.clone()) },
            || async {
                Ok(readback(
                    "inst-1",
                    serde_json::json!({ "mode": { "kind": "global", "outbound": "node-A" } }),
                ))
            },
            || async move {
                rb_b_c.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_b.code, "core_error");
        assert_eq!(rb_b.load(Ordering::SeqCst), 1);

        // Case C: wrapped JNI timeout switching global(A) -> global(B), readback shows global(C)
        // Neither desired nor previous -> result_unknown without blind rollback!
        let rb_c = Arc::new(AtomicUsize::new(0));
        let rb_c_c = Arc::clone(&rb_c);
        let err_c = apply_android_runtime_mode(
            &GuiProxyMode::Global,
            Some("node-B"),
            Some(&GuiProxyMode::Global),
            Some("node-A"),
            Some("inst-1"),
            || async { Err(wrapped_timeout.clone()) },
            || async {
                Ok(readback(
                    "inst-1",
                    serde_json::json!({ "mode": { "kind": "global", "outbound": "node-C" } }),
                ))
            },
            || async move {
                rb_c_c.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_c.code, "result_unknown");
        assert_eq!(rb_c.load(Ordering::SeqCst), 0);

        // Case D: core_instance_id changed during readback -> result_unknown even if mode matches!
        let rb_d = Arc::new(AtomicUsize::new(0));
        let rb_d_c = Arc::clone(&rb_d);
        let err_d = apply_android_runtime_mode(
            &GuiProxyMode::Global,
            Some("node-B"),
            Some(&GuiProxyMode::Global),
            Some("node-A"),
            Some("inst-1"),
            || async { Err(wrapped_timeout) },
            || async {
                Ok(readback(
                    "inst-2",
                    serde_json::json!({ "mode": { "kind": "global", "outbound": "node-B" } }),
                ))
            },
            || async move {
                rb_d_c.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_d.code, "result_unknown");
        assert_eq!(rb_d.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn android_mode_uncertain_transport_reconciles_honestly_without_retrying() {
        // Case 1: transport error but readback confirms new mode took effect -> Ok
        let rollbacks1 = Arc::new(AtomicUsize::new(0));
        let rb1 = Arc::clone(&rollbacks1);
        let ok = apply_android_runtime_mode(
            &GuiProxyMode::Direct,
            None,
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async {
                Err(AppError {
                    code: "timeout",
                    message: "bridge timeout".into(),
                    details: None,
                })
            },
            || async {
                Ok(readback(
                    "inst-1",
                    serde_json::json!({ "mode": { "kind": "direct" } }),
                ))
            },
            || async move {
                rb1.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(ok.is_ok());
        assert_eq!(rollbacks1.load(Ordering::SeqCst), 0);

        // Case 2: transport error and readback confirms previous mode still active -> rollback + Err
        let rollbacks2 = Arc::new(AtomicUsize::new(0));
        let rb2 = Arc::clone(&rollbacks2);
        let err2 = apply_android_runtime_mode(
            &GuiProxyMode::Direct,
            None,
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async {
                Err(AppError {
                    code: "timeout",
                    message: "bridge timeout".into(),
                    details: None,
                })
            },
            || async {
                Ok(readback(
                    "inst-1",
                    serde_json::json!({ "mode": { "kind": "rule" } }),
                ))
            },
            || async move {
                rb2.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err2.code, "timeout");
        assert_eq!(rollbacks2.load(Ordering::SeqCst), 1);

        // Case 3: transport error AND readback also fails -> result_unknown (no blind rollback/success)
        let rollbacks3 = Arc::new(AtomicUsize::new(0));
        let rb3 = Arc::clone(&rollbacks3);
        let err3 = apply_android_runtime_mode(
            &GuiProxyMode::Direct,
            None,
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async {
                Err(AppError {
                    code: "timeout",
                    message: "bridge timeout".into(),
                    details: None,
                })
            },
            || async {
                Err(AppError {
                    code: "connection_closed",
                    message: "channel closed".into(),
                    details: None,
                })
            },
            || async move {
                rb3.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err3.code, "result_unknown");
        assert_eq!(rollbacks3.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn android_status_reconciliation_never_disguises_unconfirmed_persisted_mode_as_active() {
        let base_persisted_global_b = GuiProxyModeStatus {
            mode: Some(GuiProxyMode::Global),
            active_proxy_config_id: Some("prof-1".into()),
            global_outbound: Some("node-B".into()),
            rule_count: 5,
            has_route: true,
            exported: false,
            core_running: true,
            restarted_core: false,
            system_proxy_enabled: false,
            requires_reconnect: false,
            reason: None,
        };
        let unconfirmed = crate::state::app_state::UnconfirmedRuntimeModeState {
            core_instance_id: Some("inst-1".into()),
            profile_id: Some("prof-1".into()),
            reason: "运行态代理模式切换结果未确认".into(),
        };

        // 1. Live readback fails while unconfirmed is set -> must NOT claim global(node-B) is active!
        let (unknown_status, clear1) = apply_android_runtime_status_reconciliation(
            base_persisted_global_b.clone(),
            true,
            Some("inst-1"),
            Some(Err(AppError::internal("timeout"))),
            Some(&unconfirmed),
        );
        assert!(unknown_status.requires_reconnect);
        assert_eq!(unknown_status.mode, None);
        assert_eq!(unknown_status.global_outbound, None);
        assert_eq!(
            unknown_status.reason.as_deref(),
            Some("运行态代理模式切换结果未确认")
        );
        assert!(!clear1);

        // 2. Live readback returns global(node-A) while persisted has global(node-B) -> reports live node-A + requires_reconnect!
        let (diverged, clear2) = apply_android_runtime_status_reconciliation(
            base_persisted_global_b.clone(),
            true,
            Some("inst-1"),
            Some(Ok(readback(
                "inst-1",
                serde_json::json!({ "mode": { "kind": "global", "outbound": "node-A" } }),
            ))),
            Some(&unconfirmed),
        );
        assert!(diverged.requires_reconnect);
        assert_eq!(diverged.mode, Some(GuiProxyMode::Global));
        assert_eq!(diverged.global_outbound.as_deref(), Some("node-A"));
        assert!(!clear2);

        // 3. Live readback confirms global(node-B) on same instance -> clears unconfirmed and reports confirmed!
        let (confirmed, clear3) = apply_android_runtime_status_reconciliation(
            base_persisted_global_b,
            true,
            Some("inst-1"),
            Some(Ok(readback(
                "inst-1",
                serde_json::json!({ "mode": { "kind": "global", "outbound": "node-B" } }),
            ))),
            Some(&unconfirmed),
        );
        assert!(!confirmed.requires_reconnect);
        assert_eq!(confirmed.mode, Some(GuiProxyMode::Global));
        assert_eq!(confirmed.global_outbound.as_deref(), Some("node-B"));
        assert_eq!(confirmed.reason, None);
        assert!(clear3);
    }

    #[tokio::test]
    async fn android_mode_error_details_never_expose_config_snapshot_or_node_credentials() {
        let secret_host = "secret-exit-node.internal.example";
        let secret_password = "ultra-secret-password-9981";
        let sensitive_config = serde_json::json!({
            "mode": { "kind": "global", "outbound": "secret-tag-hk" },
            "outbounds": [{
                "tag": "secret-tag-hk",
                "protocol": {
                    "type": "trojan",
                    "server": secret_host,
                    "port": 4433,
                    "password": secret_password
                }
            }]
        });

        // 1. Readback mismatch error after set_mode Ok
        let err1 = apply_android_runtime_mode(
            &GuiProxyMode::Direct,
            None,
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async { Ok(serde_json::json!({ "accepted": true })) },
            || async { Ok(readback("inst-1", sensitive_config.clone())) },
            || async { Ok(()) },
        )
        .await
        .unwrap_err();
        let details1 = err1
            .details
            .expect("mismatch error must carry redacted details");
        let serialized1 = details1.to_string();
        assert!(details1.get("runtimeConfig").is_none());
        assert!(!serialized1.contains(secret_host));
        assert!(!serialized1.contains(secret_password));
        assert!(!serialized1.contains("secret-tag-hk"));
        assert_eq!(details1["expected_mode"], "direct");
        assert_eq!(details1["observed_mode"], "global");
        assert_eq!(details1["core_instance_id"], "inst-1");
        assert_eq!(details1["mismatch_reason"], "readback_mode_mismatch");

        // 2. Uncertain transport error with diverged readback
        let err2 = apply_android_runtime_mode(
            &GuiProxyMode::Global,
            Some("node-B"),
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-1"),
            || async {
                Err(AppError {
                    code: "timeout",
                    message: "bridge timeout".into(),
                    details: None,
                })
            },
            || async { Ok(readback("inst-1", sensitive_config)) },
            || async { Ok(()) },
        )
        .await
        .unwrap_err();
        let details2 = err2
            .details
            .expect("uncertain error must carry redacted details");
        let serialized2 = details2.to_string();
        assert!(details2.get("runtimeConfig").is_none());
        assert!(!serialized2.contains(secret_host));
        assert!(!serialized2.contains(secret_password));
        assert!(!serialized2.contains("secret-tag-hk"));
        assert_eq!(details2["expected_mode"], "global");
        assert_eq!(details2["observed_mode"], "global");
        assert_eq!(details2["outbound_matched"], false);
        assert_eq!(details2["core_instance_id"], "inst-1");
        assert_eq!(details2["mismatch_reason"], "uncertain_mode_diverged");
        assert_eq!(details2["unconfirmed"], true);
        assert_eq!(details2["requiresReconnect"], true);
    }

    #[test]
    fn parse_mode_str_and_hot_switch_response_validate_modes() {
        assert_eq!(parse_mode_str("direct").unwrap(), GuiProxyMode::Direct);
        assert_eq!(parse_mode_str(" RULE ").unwrap(), GuiProxyMode::Rule);
        assert_eq!(parse_mode_str("Global").unwrap(), GuiProxyMode::Global);
        assert_eq!(
            parse_mode_str("invalid").unwrap_err().code,
            "invalid_argument"
        );

        let status = GuiProxyModeStatus {
            mode: Some(GuiProxyMode::Direct),
            active_proxy_config_id: Some("prof-1".into()),
            global_outbound: Some("direct".into()),
            rule_count: 1,
            has_route: true,
            exported: true,
            core_running: true,
            restarted_core: false,
            system_proxy_enabled: false,
            requires_reconnect: false,
            reason: None,
        };
        let wire = hot_switch_response_from_status(&status);
        assert_eq!(wire["accepted"], true);
        assert_eq!(wire["mode"], "direct");
        assert_eq!(wire["globalOutbound"], "direct");
        assert_eq!(wire["requiresReconnect"], false);
    }

    #[tokio::test]
    async fn android_hot_switch_rule_direct_global_roundtrip_on_final_direct_config_reconciles_cleanly(
    ) {
        // Reproduces Pass 7 config: 1 route rule + final: direct (both route-direct and direct-type shapes).
        let mut persisted = serde_json::json!({
            "outbounds": [
                { "tag": "direct", "protocol": { "type": "direct" } },
                { "tag": "node-a", "protocol": { "type": "socks5", "server": "198.51.100.10", "port": 1080 } }
            ],
            "route": {
                "rules": [{
                    "condition": { "type": "domain", "values": ["example.com"] },
                    "action": { "type": "route", "outbound": "direct" }
                }],
                "final": { "type": "direct" }
            }
        });

        // With 1 rule and no explicit top-level `mode`, config runs in Rule mode (not Direct).
        assert_eq!(
            detect_route_mode(&persisted).unwrap().mode,
            GuiProxyMode::Rule
        );

        // 1. Hot-switch rule -> direct (persisted + live runtime updated in lockstep)
        apply_route_mode(&mut persisted, &GuiProxyMode::Direct, None).unwrap();
        let direct_live = readback(
            "inst-p7",
            serde_json::json!({ "mode": { "kind": "direct" } }),
        );
        apply_android_runtime_mode(
            &GuiProxyMode::Direct,
            None,
            Some(&GuiProxyMode::Rule),
            None,
            Some("inst-p7"),
            || async { Ok(serde_json::json!({ "accepted": true })) },
            || async { Ok(direct_live.clone()) },
            || async { unreachable!("confirmed direct switch must not rollback") },
        )
        .await
        .unwrap();
        let base_direct = GuiProxyModeStatus {
            mode: Some(detect_route_mode(&persisted).unwrap().mode),
            active_proxy_config_id: Some("prof-p7".into()),
            global_outbound: route_global_outbound(&persisted),
            rule_count: rule_count(&persisted),
            has_route: true,
            exported: false,
            core_running: true,
            restarted_core: false,
            system_proxy_enabled: false,
            requires_reconnect: false,
            reason: None,
        };
        let (reconciled_direct, _) = apply_android_runtime_status_reconciliation(
            base_direct,
            true,
            Some("inst-p7"),
            Some(Ok(direct_live)),
            None,
        );
        assert_eq!(reconciled_direct.mode, Some(GuiProxyMode::Direct));
        assert!(!reconciled_direct.requires_reconnect);
        assert_eq!(reconciled_direct.reason, None);

        // 2. Hot-switch direct -> global(node-a)
        apply_route_mode(&mut persisted, &GuiProxyMode::Global, Some("node-a")).unwrap();
        let global_live = readback(
            "inst-p7",
            serde_json::json!({ "mode": { "kind": "global", "outbound": "node-a" } }),
        );
        apply_android_runtime_mode(
            &GuiProxyMode::Global,
            Some("node-a"),
            Some(&GuiProxyMode::Direct),
            None,
            Some("inst-p7"),
            || async { Ok(serde_json::json!({ "accepted": true })) },
            || async { Ok(global_live.clone()) },
            || async { unreachable!("confirmed global switch must not rollback") },
        )
        .await
        .unwrap();
        let base_global = GuiProxyModeStatus {
            mode: Some(detect_route_mode(&persisted).unwrap().mode),
            active_proxy_config_id: Some("prof-p7".into()),
            global_outbound: route_global_outbound(&persisted),
            rule_count: rule_count(&persisted),
            has_route: true,
            exported: false,
            core_running: true,
            restarted_core: false,
            system_proxy_enabled: false,
            requires_reconnect: false,
            reason: None,
        };
        let (reconciled_global, _) = apply_android_runtime_status_reconciliation(
            base_global,
            true,
            Some("inst-p7"),
            Some(Ok(global_live)),
            None,
        );
        assert_eq!(reconciled_global.mode, Some(GuiProxyMode::Global));
        assert_eq!(reconciled_global.global_outbound.as_deref(), Some("node-a"));
        assert!(!reconciled_global.requires_reconnect);
        assert_eq!(reconciled_global.reason, None);

        // 3. Hot-switch global(node-a) -> rule
        apply_route_mode(&mut persisted, &GuiProxyMode::Rule, None).unwrap();
        let rule_live = readback("inst-p7", serde_json::json!({ "mode": { "kind": "rule" } }));
        apply_android_runtime_mode(
            &GuiProxyMode::Rule,
            None,
            Some(&GuiProxyMode::Global),
            Some("node-a"),
            Some("inst-p7"),
            || async { Ok(serde_json::json!({ "accepted": true })) },
            || async { Ok(rule_live.clone()) },
            || async { unreachable!("confirmed rule switch must not rollback") },
        )
        .await
        .unwrap();
        let base_rule = GuiProxyModeStatus {
            mode: Some(detect_route_mode(&persisted).unwrap().mode),
            active_proxy_config_id: Some("prof-p7".into()),
            global_outbound: route_global_outbound(&persisted),
            rule_count: rule_count(&persisted),
            has_route: true,
            exported: false,
            core_running: true,
            restarted_core: false,
            system_proxy_enabled: false,
            requires_reconnect: false,
            reason: None,
        };
        let (reconciled_rule, _) = apply_android_runtime_status_reconciliation(
            base_rule.clone(),
            true,
            Some("inst-p7"),
            Some(Ok(rule_live)),
            None,
        );
        assert_eq!(reconciled_rule.mode, Some(GuiProxyMode::Rule));
        assert!(!reconciled_rule.requires_reconnect);
        assert_eq!(reconciled_rule.reason, None);

        // 4. Safety contract preserved: genuine divergence (persisted=Rule, live=Direct) STILL reports requires_reconnect=true
        let (diverged, _) = apply_android_runtime_status_reconciliation(
            base_rule.clone(),
            true,
            Some("inst-p7"),
            Some(Ok(readback(
                "inst-p7",
                serde_json::json!({ "mode": { "kind": "direct" } }),
            ))),
            None,
        );
        assert!(diverged.requires_reconnect);
        assert_eq!(diverged.mode, Some(GuiProxyMode::Direct));

        // 5. Safety contract preserved: unreadable live runtime STILL fails closed with mode=None, requires_reconnect=true
        let (unreadable, _) = apply_android_runtime_status_reconciliation(
            base_rule,
            true,
            Some("inst-p7"),
            Some(Err(AppError::internal("timeout"))),
            None,
        );
        assert!(unreadable.requires_reconnect);
        assert_eq!(unreadable.mode, None);
    }
}
