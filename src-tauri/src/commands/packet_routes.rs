use crate::{
    errors::{AppError, AppResult},
    models::{core::CoreIpcOptions, packet_routes::*},
    services::{core_config, packet_routes},
    state::app_state::AppState,
};
use tauri::{AppHandle, Manager, State, WebviewWindow};
const JS_SAFE: u64 = 9_007_199_254_740_991;
fn valid_generation(value: u64) -> AppResult<()> {
    if value == 0 || value > JS_SAFE {
        return Err(AppError::invalid_argument(
            "Packet 客户端代次须为正安全整数，请更新客户端后重新检查",
        ));
    }
    Ok(())
}
fn ensure_host_session(current: &str, expected: &str) -> AppResult<()> {
    if current.is_empty() || expected.is_empty() || expected != current {
        return Err(AppError::conflict(
            "packet_host_session",
            "",
            "宿主进程已变化，请显式返回第一页重新发现；旧记录不恢复控制权限",
        ));
    }
    Ok(())
}
fn options(state: &AppState) -> AppResult<CoreIpcOptions> {
    Ok(core_config::ipc_options_from_app_config(
        &state.get_app_config()?.core,
    ))
}
fn profile(state: &AppState) -> AppResult<Option<String>> {
    Ok(state.get_app_config()?.active_proxy_config_id)
}
fn target_profile(state: &AppState, target: &PacketTarget) -> AppResult<()> {
    if profile(state)? != target.profile_id {
        return Err(AppError::conflict(
            "packet_route",
            &target.route_id,
            "当前配置已切换，请刷新 Packet 路径",
        ));
    }
    Ok(())
}
fn require_packet_routes_capability(state: &AppState) -> AppResult<()> {
    let descriptor = state.active_kernel_descriptor()?;
    if !descriptor.capabilities.packet_routes || !descriptor.capabilities.raw_ipc {
        return Err(AppError::unsupported(format!(
            "当前内核「{}」不支持 Packet 路径管理",
            descriptor.display_name
        )));
    }
    Ok(())
}

#[tauri::command]
pub async fn gui_packet_routes_snapshot(
    state: State<'_, AppState>,
    query: Option<PacketPageQuery>,
) -> AppResult<PacketSnapshot> {
    require_packet_routes_capability(state.inner())?;
    let _guard = state.proxy_config_operation().lock().await;
    let host_session = state.host_session_id()?;
    let original = state.client_core_snapshot();
    let generation = original.scope_generation.0;
    valid_generation(generation)?;
    let query = query.unwrap_or_default();
    if let Some(expected) = &query.expected {
        ensure_host_session(host_session, &expected.host_session_id)?;
        valid_generation(expected.client_scope_generation)?;
        state.ensure_client_scope_generation(&original.scope, expected.client_scope_generation)?;
    }
    let mut result = packet_routes::snapshot(
        profile(state.inner())?,
        options(state.inner())?,
        query,
        generation,
    )
    .await?;
    state.ensure_client_scope_generation(&original.scope, generation)?;
    result.host_session_id = host_session.to_owned();
    Ok(result)
}
#[tauri::command]
pub async fn gui_packet_route_detail(
    state: State<'_, AppState>,
    target: PacketTarget,
) -> AppResult<PacketRoute> {
    require_packet_routes_capability(state.inner())?;
    let _guard = state.proxy_config_operation().lock().await;
    ensure_host_session(state.host_session_id()?, &target.host_session_id)?;
    valid_generation(target.client_scope_generation)?;
    let original = state.client_core_snapshot();
    state.ensure_client_scope_generation(&original.scope, target.client_scope_generation)?;
    target_profile(state.inner(), &target)?;
    let result = packet_routes::detail(target, options(state.inner())?).await;
    state.ensure_client_scope_generation(&original.scope, original.scope_generation.0)?;
    result
}
#[tauri::command]
pub async fn gui_close_packet_route(
    state: State<'_, AppState>,
    target: PacketTarget,
) -> AppResult<PacketCloseResult> {
    require_packet_routes_capability(state.inner())?;
    let _guard = state.proxy_config_operation().lock().await;
    ensure_host_session(state.host_session_id()?, &target.host_session_id)?;
    valid_generation(target.client_scope_generation)?;
    let original = state.client_core_snapshot();
    state.ensure_client_scope_generation(&original.scope, target.client_scope_generation)?;
    target_profile(state.inner(), &target)?;
    let result = packet_routes::close(target, options(state.inner())?).await;
    match result {
        Ok(result)
            if state
                .ensure_client_scope_generation(&original.scope, original.scope_generation.0)
                .is_err() =>
        {
            Ok(PacketCloseResult {
                operation_id: result.operation_id,
                status: "unconfirmed".into(),
                message: "客户端配置或实例代次已变化，原关闭仅供历史核对，不会重放".into(),
                route: None,
            })
        }
        other => other,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_generation_is_positive_and_never_rounded() {
        for invalid in [0, JS_SAFE + 1, u64::MAX] {
            assert!(valid_generation(invalid).is_err());
        }
        for valid in [1, JS_SAFE] {
            assert!(valid_generation(valid).is_ok());
        }
    }
}

#[cfg(test)]
mod host_recovery_tests {
    use super::*;
    #[test]
    fn a_new_host_with_equal_scope_generation_never_accepts_old_page_or_control_owner() {
        let first = AppState::default();
        let second = AppState::default();
        assert_eq!(
            first.client_core_snapshot().scope_generation,
            second.client_core_snapshot().scope_generation
        );
        assert!(ensure_host_session(
            first.host_session_id().unwrap(),
            first.host_session_id().unwrap()
        )
        .is_ok());
        assert!(ensure_host_session(
            second.host_session_id().unwrap(),
            first.host_session_id().unwrap()
        )
        .is_err());
        assert!(ensure_host_session(second.host_session_id().unwrap(), "").is_err());
    }
}

fn admit_ledger_inspection(label: &str) -> AppResult<()> {
    crate::services::native_documents::require_host(label)
}
fn bind_ledger_inspection_host(
    mut report: PacketLedgerInspection,
    host_session: Option<String>,
) -> PacketLedgerInspection {
    report.host_session_id = host_session;
    if report.host_session_id.is_none() {
        report.new_close_blocked = true;
        if report.state != "blocked" {
            report.state = "blocked";
            report.reason_code = "entropy-unavailable";
            report.summary = "宿主安全身份不可用；只读证据可查看，控制继续拒绝";
        }
    }
    report
}
#[tauri::command]
pub async fn gui_packet_ledger_inspect(
    app: AppHandle,
    window: WebviewWindow,
) -> AppResult<PacketLedgerInspection> {
    admit_ledger_inspection(window.label())?;
    // Random identity loss blocks controls, not pure read-only diagnosis.
    let host_session = app
        .state::<AppState>()
        .host_session_id()
        .ok()
        .map(str::to_owned);
    tauri::async_runtime::spawn_blocking(move || {
        bind_ledger_inspection_host(packet_routes::inspect_ledger(), host_session)
    })
    .await
    .map_err(|_| AppError::internal("Packet 账本只读检查未完成；原文件与屏障保持不变"))
}
#[cfg(test)]
mod inspection_admission_tests {
    use super::*;
    #[test]
    fn only_main_host_can_request_private_metadata_without_material_authority() {
        assert!(admit_ledger_inspection("main").is_ok());
        for guest in ["", "plugin", "plugin-page", "main-child"] {
            assert!(admit_ledger_inspection(guest).is_err());
        }
    }
    #[test]
    fn missing_host_identity_preserves_read_only_evidence_but_never_allows_control() {
        let fixture = PacketLedgerInspection {
            host_session_id: None,
            sampled_at_unix_ms: "1".into(),
            state: "ready",
            reason_code: "ready",
            summary: "fixture",
            read_only: true,
            barriers_retained: true,
            new_close_blocked: false,
            in_memory_barrier_count: Some(0),
            publication_unconfirmed: false,
            evidence: PacketLedgerEvidence {
                journal_bytes: Some("42".into()),
                ..Default::default()
            },
        };
        let report = bind_ledger_inspection_host(fixture, None);
        assert_eq!(report.reason_code, "entropy-unavailable");
        assert!(report.host_session_id.is_none());
        assert!(report.read_only && report.barriers_retained && report.new_close_blocked);
        assert_eq!(report.evidence.journal_bytes.as_deref(), Some("42"));
    }
}
