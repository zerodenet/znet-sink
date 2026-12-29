//! A profile change retains capture intent, not the old profile's TUN plan.
//! Callers hold proxy_config_operation and publish profiles only after success.
use crate::errors::{AppError, AppResult};
use crate::kernel::configuration::BoundControl;
use crate::kernel::zero::{queries::KernelRuntimeIdentity, runtime};
use crate::models::zero_runtime::TunLifecycleState;
use crate::models::{
    core::CoreIpcOptions, gui_core::GuiZeroCapabilities, zero_runtime::GuiTunStatus,
};
use crate::state::app_state::AppState;
use serde_json::{json, Value};
use std::{collections::BTreeSet, future::Future, net::IpAddr, sync::Mutex, time::Duration};

mod parameters;
use parameters::{matches, matches_plan};

pub(crate) struct Snapshot {
    pub identity: KernelRuntimeIdentity,
    pub tun: GuiTunStatus,
}
trait Backend: Sync {
    fn snapshot(&self) -> impl Future<Output = AppResult<Snapshot>> + Send;
    fn supports_live_reload_under_tun(&self) -> impl Future<Output = bool> + Send;
    fn apply(
        &self,
        config: &Value,
    ) -> impl Future<Output = AppResult<KernelRuntimeIdentity>> + Send;
    fn stop(&self) -> impl Future<Output = AppResult<()>> + Send;
    fn start(&self, params: &Value) -> impl Future<Output = AppResult<()>> + Send;
}
struct Live<'a> {
    state: &'a AppState,
    pinned: Pinned,
}
struct Pinned {
    control: BoundControl,
    expected: Mutex<KernelRuntimeIdentity>,
}
impl Pinned {
    fn expected(&self) -> AppResult<KernelRuntimeIdentity> {
        Ok(crate::services::common::lock(&self.expected, "capture_identity")?.clone())
    }
    async fn verify(&self) -> AppResult<()> {
        owned_identity(&self.expected()?, &self.control.identity().await?)
    }
    fn advance(&self, receipt: &KernelRuntimeIdentity) -> AppResult<()> {
        let mut expected = crate::services::common::lock(&self.expected, "capture_identity")?;
        if receipt.core_instance_id != expected.core_instance_id {
            return Err(conflict());
        }
        *expected = receipt.clone();
        Ok(())
    }
}
/// Last successful application, scoped to this child. Never persisted.
#[derive(Clone)]
pub(crate) struct ConfirmedBundle {
    pub identity: KernelRuntimeIdentity,
    config: Value,
    params: Value,
}
impl Backend for Live<'_> {
    async fn snapshot(&self) -> AppResult<Snapshot> {
        let pinned = &self.pinned;
        let identity = pinned.control.identity().await?;
        owned_identity(&pinned.expected()?, &identity)?;
        let tun = pinned.control.tun_status().await?;
        owned_identity(&identity, &pinned.control.identity().await?)?;
        Ok(Snapshot { identity, tun })
    }
    async fn supports_live_reload_under_tun(&self) -> bool {
        self.pinned
            .control
            .capabilities()
            .await
            .is_ok_and(|caps| capabilities_support_live_reload_under_tun(&caps))
    }
    async fn apply(&self, config: &Value) -> AppResult<KernelRuntimeIdentity> {
        let pinned = &self.pinned;
        let expected = pinned.expected()?;
        let receipt = super::apply::apply_with_bound_identity(
            self.state.capabilities(),
            config.clone(),
            pinned.control.clone(),
            &expected,
        )
        .await?;
        pinned.advance(&receipt)?;
        Ok(receipt)
    }
    async fn stop(&self) -> AppResult<()> {
        crate::services::native_operation::execute_async(
            self.state,
            "system.tun",
            "disable",
            Duration::from_secs(60),
            async {
                let pinned = &self.pinned;
                pinned.verify().await?;
                // Preserve the existing host resolver release before the
                // original tunnel disappears. No endpoint rediscovery.
                tokio::task::spawn_blocking(crate::capture::dns::release)
                    .await
                    .map_err(|e| AppError::internal(e.to_string()))??;
                pinned.verify().await?;
                pinned.control.command("tun.stop", json!({})).await?;
                pinned.control.tun_status().await?;
                pinned.verify().await?;
                Ok(())
            },
        )
        .await
        .map(|_| ())
    }
    async fn start(&self, params: &Value) -> AppResult<()> {
        crate::services::native_operation::execute_async(
            self.state,
            "system.tun",
            "enable",
            Duration::from_secs(60),
            async {
                let pinned = &self.pinned;
                pinned.verify().await?;
                let status = pinned.control.tun_status().await?;
                // Let the caller observe a concurrent start, never overlap it.
                if status.lifecycle_state() == TunLifecycleState::Starting {
                    return Ok(());
                }
                if !status.lifecycle_settled() {
                    return Err(conflict());
                }
                if status.enabled {
                    return Ok(());
                }
                if !status.supported {
                    return Err(AppError::invalid_argument("当前内核或平台不支持 TUN 接管"));
                }
                runtime::prepare_tun_runtime().await?;
                pinned.verify().await?;
                pinned.control.command("tun.start", params.clone()).await?;
                pinned.control.tun_status().await?;
                pinned.verify().await?;
                Ok(())
            },
        )
        .await
        .map(|_| ())
    }
}
pub(crate) fn invalidate_last_applied(state: &AppState) -> AppResult<()> {
    *crate::services::common::lock(&state.last_applied, "last_applied")? = None;
    Ok(())
}

pub(crate) fn is_uncertain_error(error: &AppError) -> bool {
    uncertain(error)
}

/// Freeze the platform capture plan from `AppConfig`.
pub(crate) fn candidate_capture_parameters(
    state: &AppState,
    _source: &Value,
    _profile: Option<&str>,
) -> AppResult<Value> {
    let (app, active) = state.snapshot_app_and_active()?;
    super::compose::build_tun_params_for_profile(&app, active.as_ref())
}

pub(crate) fn is_proven_pre_side_effect(error: &AppError) -> bool {
    error.code == "capture_preflight_rejected"
        || error
            .details
            .as_ref()
            .is_some_and(|d| d["preSideEffect"] == true)
}

pub(crate) fn is_proven_unapplied(error: &AppError) -> bool {
    is_proven_pre_side_effect(error)
        || error
            .details
            .as_ref()
            .is_some_and(|d| d["captureRollback"]["succeeded"] == true)
}

fn pre_side_effect(mut error: AppError) -> AppError {
    error.details = Some(match error.details.take() {
        Some(Value::Object(mut map)) => {
            map.insert("preSideEffect".into(), json!(true));
            Value::Object(map)
        }
        other => json!({"preSideEffect": true, "cause": other}),
    });
    error
}

/// Unified capture-aware apply used by `configuration::runtime_apply`.
/// Takes the already-composed `kernel_config` and `tun_params` from
/// `compose::build_runtime_config` without re-running composition.
pub(crate) async fn apply_bundle(
    state: &AppState,
    config: &Value,
    tun_params: &Value,
    options: CoreIpcOptions,
) -> AppResult<KernelRuntimeIdentity> {
    let descriptor = state.active_kernel_descriptor()?;
    if !descriptor.capabilities.raw_ipc {
        return Err(AppError::unsupported(format!(
            "当前内核「{}」不支持 Zero BoundControl 事务配置应用",
            descriptor.display_name
        )));
    }
    let control = BoundControl::connect(options).await?;
    let identity = control.identity().await?;
    let previous = crate::services::common::lock(&state.last_applied, "last_applied")?
        .clone()
        .filter(|bundle| bundle.identity == identity);
    let live = Live {
        state,
        pinned: Pinned {
            control,
            expected: Mutex::new(identity),
        },
    };
    let result = apply(
        &live,
        previous.as_ref().map(|b| (&b.config, &b.params)),
        config,
        tun_params,
    )
    .await;
    let mut confirmed = crate::services::common::lock(&state.last_applied, "last_applied")?;
    match &result {
        Ok(identity) => {
            *confirmed = Some(ConfirmedBundle {
                identity: identity.clone(),
                config: config.clone(),
                params: tun_params.clone(),
            })
        }
        Err(error) => {
            let rollback = error
                .details
                .as_ref()
                .and_then(|d| d.get("captureRollback"))
                .and_then(|r| r.get("succeeded"))
                .and_then(Value::as_bool);
            if rollback == Some(true) {
                // The previous confirmed config/TUN was restored. Retain its
                // material so the next TUN rebuild can still prove ownership.
            } else if uncertain(error) || rollback == Some(false) {
                *confirmed = None;
            }
        }
    }
    result
}
fn conflict() -> AppError {
    AppError::conflict(
        "tun",
        "configuration",
        "TUN 或内核运行状态已变化，请刷新后重试",
    )
}
fn owned_identity(
    expected: &KernelRuntimeIdentity,
    actual: &KernelRuntimeIdentity,
) -> AppResult<()> {
    if expected == actual {
        Ok(())
    } else {
        Err(conflict())
    }
}
async fn observe(backend: &impl Backend, identity: &KernelRuntimeIdentity) -> AppResult<Snapshot> {
    let snapshot = backend.snapshot().await?;
    owned_identity(identity, &snapshot.identity)?;
    if snapshot.tun.managed_by_config {
        return Err(conflict());
    }
    Ok(snapshot)
}
fn uncertain(error: &AppError) -> bool {
    error.is_unavailable()
        || matches!(
            error.code,
            "conflict" | "invalid_response" | "config_apply_uncertain"
        )
        || error
            .details
            .as_ref()
            .is_some_and(|d| d["tunTransitionUncertain"] == true)
}

const TRANSITION_CONFIRM_TIMEOUT: Duration = Duration::from_secs(15);
const TRANSITION_POLL_INTERVAL: Duration = Duration::from_millis(250);

fn lost_ack(error: &AppError) -> bool {
    error.is_unavailable() || error.code == "io_error"
}

fn can_attempt_recovery(error: &AppError) -> bool {
    if error
        .details
        .as_ref()
        .is_some_and(|details| details["tunStoppedConfirmed"] == true)
    {
        return true;
    }
    !uncertain(error)
}

/// `running=false` alone cannot distinguish an in-progress stop from a
/// finished one. Prefer Zero's explicit `lifecycle_phase`; legacy kernels
/// without the field are only trusted after a successful stop command.
fn stopped_confirmed(tun: &GuiTunStatus, stop_failed: bool) -> bool {
    if tun.enabled {
        return false;
    }
    match tun.lifecycle_state() {
        TunLifecycleState::Stopped => true,
        TunLifecycleState::Unknown => !stop_failed && tun.lifecycle_phase.is_none(),
        _ => false,
    }
}

fn mark_stop_confirmed(mut error: AppError) -> AppError {
    let mut map = match error.details.take() {
        Some(Value::Object(map)) => map,
        Some(other) => {
            let mut map = serde_json::Map::new();
            map.insert("originalDetails".into(), other);
            map
        }
        None => serde_json::Map::new(),
    };
    map.insert("tunStoppedConfirmed".into(), json!(true));
    error.details = Some(Value::Object(map));
    error
}

fn with_original_stop_error(mut error: AppError, original: AppError) -> AppError {
    let mut map = match error.details.take() {
        Some(Value::Object(map)) => map,
        Some(other) => {
            let mut map = serde_json::Map::new();
            map.insert("originalDetails".into(), other);
            map
        }
        None => serde_json::Map::new(),
    };
    map.insert("restorePending".into(), json!(true));
    map.insert(
        "originalStopError".into(),
        json!({"code": original.code, "message": original.message, "details": original.details}),
    );
    error.message = format!("{}；原始停止错误: {}", error.message, original.message);
    error.details = Some(Value::Object(map));
    error
}

fn stop_unconfirmed_error(original: Option<AppError>, tun: Option<&GuiTunStatus>) -> AppError {
    let phase = tun
        .map(GuiTunStatus::lifecycle_phase_label)
        .unwrap_or_else(|| "unknown".to_string());
    let code = original
        .as_ref()
        .map(|error| error.code)
        .unwrap_or("timeout");
    let message = match &original {
        Some(error) => format!(
            "{}；TUN 停止清理尚未确认（当前阶段: {phase}），已保留恢复旧状态的意图且不会重复发送启动命令，请稍后核对内核运行状态",
            error.message
        ),
        None => format!(
            "等待 TUN 停止确认超时（当前阶段: {phase}），已保留恢复旧状态的意图且不会重复发送启动命令，请稍后核对内核运行状态"
        ),
    };
    let mut details = serde_json::Map::new();
    details.insert("tunTransitionUncertain".into(), json!(true));
    details.insert("restorePending".into(), json!(true));
    details.insert("tunLifecyclePhase".into(), json!(phase));
    if let Some(error) = &original {
        details.insert(
            "originalStopError".into(),
            json!({"code": error.code, "message": error.message, "details": error.details}),
        );
    }
    AppError {
        code,
        message,
        details: Some(Value::Object(details)),
    }
}

fn stop_query_failed_error(
    original: Option<AppError>,
    query: AppError,
    tun: Option<&GuiTunStatus>,
) -> AppError {
    let phase = tun
        .map(GuiTunStatus::lifecycle_phase_label)
        .unwrap_or_else(|| "unknown".to_string());
    let code = original
        .as_ref()
        .map(|error| error.code)
        .unwrap_or(query.code);
    let message = match &original {
        Some(error) => format!(
            "{}；TUN 停止确认查询失败（当前阶段: {phase}）: {}；已保留恢复旧状态的意图且不会重复发送启动命令，请稍后核对内核运行状态",
            error.message, query.message
        ),
        None => format!(
            "TUN 停止确认查询失败（当前阶段: {phase}）: {}；已保留恢复旧状态的意图且不会重复发送启动命令，请稍后核对内核运行状态",
            query.message
        ),
    };
    let mut details = serde_json::Map::new();
    details.insert("tunTransitionUncertain".into(), json!(true));
    details.insert("restorePending".into(), json!(true));
    details.insert("tunLifecyclePhase".into(), json!(phase));
    details.insert(
        "queryError".into(),
        json!({"code": query.code, "message": query.message, "details": query.details}),
    );
    if let Some(error) = &original {
        details.insert(
            "originalStopError".into(),
            json!({"code": error.code, "message": error.message, "details": error.details}),
        );
    }
    AppError {
        code,
        message,
        details: Some(Value::Object(details)),
    }
}

fn start_unconfirmed_error(original: Option<AppError>, tun: Option<&GuiTunStatus>) -> AppError {
    let phase = tun
        .map(GuiTunStatus::lifecycle_phase_label)
        .unwrap_or_else(|| "unknown".to_string());
    let code = original
        .as_ref()
        .map(|error| error.code)
        .unwrap_or("timeout");
    let message = match &original {
        Some(error) => format!(
            "{}；TUN 启动确认尚未完成（当前阶段: {phase}），已保留恢复意图且不会重复发送启动命令，请稍后核对内核运行状态",
            error.message
        ),
        None => format!(
            "等待 TUN 启动确认超时（当前阶段: {phase}），已保留恢复意图且不会重复发送启动命令，请稍后核对内核运行状态"
        ),
    };
    let mut details = serde_json::Map::new();
    details.insert("tunTransitionUncertain".into(), json!(true));
    details.insert("restorePending".into(), json!(true));
    details.insert("tunLifecyclePhase".into(), json!(phase));
    if let Some(error) = &original {
        details.insert(
            "originalStartError".into(),
            json!({"code": error.code, "message": error.message, "details": error.details}),
        );
    }
    AppError {
        code,
        message,
        details: Some(Value::Object(details)),
    }
}

async fn stop_and_confirm(
    backend: &impl Backend,
    identity: &KernelRuntimeIdentity,
    plan: &Value,
) -> AppResult<()> {
    let current = observe(backend, identity).await?;
    if stopped_confirmed(&current.tun, false) {
        return Ok(());
    }
    if !current.tun.enabled {
        if current.tun.lifecycle_phase.is_none()
            && current.tun.lifecycle_state() != TunLifecycleState::Stopping
        {
            // Legacy kernel without lifecycle_phase already reports disabled.
            return Ok(());
        }
    } else if !matches_plan(&current.tun, plan) {
        return Err(conflict());
    }
    let mut stop_error = None;
    if current.tun.enabled {
        match backend.stop().await {
            Ok(()) => {}
            Err(error) if error.code == "conflict" => return Err(error),
            Err(error) => stop_error = Some(error),
        }
    }
    let deadline = tokio::time::Instant::now() + TRANSITION_CONFIRM_TIMEOUT;
    let mut last: Option<GuiTunStatus> = Some(current.tun.clone());
    loop {
        let snapshot = match observe(backend, identity).await {
            Ok(snapshot) => snapshot,
            Err(error) if error.code == "conflict" => {
                return Err(match stop_error.take() {
                    Some(original) => with_original_stop_error(error, original),
                    None => error,
                });
            }
            Err(error) => {
                // Never let a query failure alone decide whether recovery may
                // run, and never drop the original stop error or the pending
                // restore marker while safe stop is still unconfirmed.
                return Err(stop_query_failed_error(stop_error, error, last.as_ref()));
            }
        };
        if stopped_confirmed(&snapshot.tun, stop_error.is_some()) {
            return match stop_error {
                Some(error) => Err(mark_stop_confirmed(error)),
                None => Ok(()),
            };
        }
        last = Some(snapshot.tun);
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(TRANSITION_POLL_INTERVAL).await;
    }
    if last.as_ref().is_some_and(|tun| matches_plan(tun, plan)) {
        if let Some(error) = stop_error.take() {
            // The stop failed without altering the confirmed old TUN.
            return Err(error);
        }
    }
    Err(stop_unconfirmed_error(stop_error, last.as_ref()))
}

async fn start_and_confirm(
    backend: &impl Backend,
    identity: &KernelRuntimeIdentity,
    plan: &Value,
) -> AppResult<()> {
    let deadline = tokio::time::Instant::now() + TRANSITION_CONFIRM_TIMEOUT;
    let mut submitted = false;
    let mut start_error: Option<AppError> = None;
    let mut last: Option<GuiTunStatus>;
    loop {
        let snapshot = observe(backend, identity).await?;
        if matches(&snapshot.tun, plan) {
            return Ok(());
        }
        if snapshot.tun.lifecycle_settled() && snapshot.tun.enabled && snapshot.tun.healthy {
            return Err(conflict());
        }
        if !submitted && !snapshot.tun.enabled && snapshot.tun.lifecycle_settled() {
            submitted = true;
            match backend.start(plan).await {
                Ok(()) => {}
                Err(error) if lost_ack(&error) => start_error = Some(error),
                Err(error) => return Err(error),
            }
        }
        last = Some(snapshot.tun);
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(TRANSITION_POLL_INTERVAL).await;
    }
    Err(start_unconfirmed_error(start_error, last.as_ref()))
}
/// Modern Zero v2 kernels reconcile endpoints, outbounds, inbounds, and
/// detour-bound DNS atomically under a live command-managed TUN without
/// needing a client-orchestrated TUN stop/start cycle. Older kernels fall
/// back conservatively to rebuilding TUN on any network section change.
pub(crate) fn capabilities_support_live_reload_under_tun(caps: &GuiZeroCapabilities) -> bool {
    let v2_control = caps.contracts.as_ref().is_some_and(|contracts| {
        contracts.control_api.minimum_supported <= 2 && contracts.control_api.current >= 2
    });
    if !v2_control {
        return false;
    }
    let has = |code: &str| caps.features.iter().any(|feature| feature == code);
    has("network_endpoint_orchestration_lifecycle_v1") && has("tun_runtime_egress_reconciliation")
}

/// Extract the exact DNS footprint that affects Zero's TUN physical bypass
/// routes (`uses_system_dns` + direct non-detour upstream IP addresses).
/// Only `servers` is inspected so new `dispatch` / `policy` fields never cause
/// false-positive TUN rebuilds, while matching Zero's `tun_route_exclusion_addresses`.
fn direct_dns_route_footprint(config: &Value) -> Option<(bool, BTreeSet<IpAddr>)> {
    let Some(dns_value) = config.pointer("/runtime/dns") else {
        return Some((true, BTreeSet::new()));
    };
    if dns_value.is_null() {
        return Some((true, BTreeSet::new()));
    }
    let servers_value = dns_value.get("servers")?;
    let servers: std::collections::BTreeMap<String, zero_config::DnsServerConfig> =
        serde_json::from_value(servers_value.clone()).ok()?;
    let mut uses_system = false;
    let mut exclusions = BTreeSet::new();
    for server in servers.values() {
        if server.detour().is_some() {
            continue;
        }
        if matches!(server, zero_config::DnsServerConfig::System) {
            uses_system = true;
            continue;
        }
        let addresses = server.endpoint_addresses().ok()?;
        exclusions.extend(addresses);
    }
    Some((uses_system, exclusions))
}

fn requires_tun_rebuild(
    old: &Value,
    next: &Value,
    previous_tun: &Value,
    candidate_tun: &Value,
    live_reload_supported: bool,
) -> bool {
    if previous_tun != candidate_tun {
        return true;
    }
    if !live_reload_supported {
        return [
            "/runtime/dns",
            "/runtime/network",
            "/endpoints",
            "/outbounds",
            "/inbounds",
        ]
        .iter()
        .any(|path| old.pointer(path) != next.pointer(path));
    }
    if old.pointer("/runtime/network") != next.pointer("/runtime/network")
        || old.pointer("/runtime/system_tun_task_limit")
            != next.pointer("/runtime/system_tun_task_limit")
    {
        return true;
    }
    if old.pointer("/runtime/dns") != next.pointer("/runtime/dns") {
        return match (
            direct_dns_route_footprint(old),
            direct_dns_route_footprint(next),
        ) {
            (Some(old_fp), Some(next_fp)) => old_fp != next_fp,
            // Conservative fallback if either side is not a full DnsConfig.
            _ => true,
        };
    }
    false
}

async fn apply(
    backend: &impl Backend,
    confirmed: Option<(&Value, &Value)>,
    next: &Value,
    candidate: &Value,
) -> AppResult<KernelRuntimeIdentity> {
    let before = backend.snapshot().await.map_err(pre_side_effect)?;
    if !before.tun.lifecycle_settled() {
        return Err(pre_side_effect(AppError {
            code: "capture_preflight_rejected",
            message: "TUN 状态尚未稳定，未应用新配置，请稍后重试".into(),
            details: Some(json!({"tunLifecyclePhase": before.tun.lifecycle_phase_label()})),
        }));
    }
    if !before.tun.enabled || before.tun.managed_by_config {
        return backend.apply(next).await;
    }
    // Do not stop a live tunnel without the previous child's confirmed material.
    let (old, previous) = confirmed.ok_or_else(|| pre_side_effect(conflict()))?;
    if !matches_plan(&before.tun, previous) {
        return Err(pre_side_effect(conflict()));
    }
    let live_reload_supported = backend.supports_live_reload_under_tun().await;
    if !requires_tun_rebuild(old, next, previous, candidate, live_reload_supported) {
        return backend.apply(next).await;
    }
    let mut expected = before.identity;
    let mut applied = false;
    let result = async {
        stop_and_confirm(backend, &expected, previous).await?;
        if !stopped_confirmed(&observe(backend, &expected).await?.tun, false) {
            return Err(conflict());
        }
        let confirmed = backend.apply(next).await?;
        if confirmed.core_instance_id != expected.core_instance_id {
            return Err(conflict());
        }
        expected = confirmed;
        applied = true;
        observe(backend, &expected).await?;
        start_and_confirm(backend, &expected, candidate).await?;
        Ok(expected.clone())
    }
    .await;
    let Err(mut error) = result else {
        return result;
    };
    let recovery = if !can_attempt_recovery(&error) {
        Err(AppError::internal(
            "执行结果、归属或原运行材料未确认，未自动重发或回滚",
        ))
    } else {
        async {
            let current = observe(backend, &expected).await?;
            if !applied && matches(&current.tun, previous) {
                return Ok(());
            }
            if current.tun.enabled {
                stop_and_confirm(
                    backend,
                    &expected,
                    if applied { candidate } else { previous },
                )
                .await?;
            }
            if applied {
                if !stopped_confirmed(&observe(backend, &expected).await?.tun, false) {
                    return Err(conflict());
                }
                let restored = backend.apply(old).await?;
                if restored.core_instance_id != expected.core_instance_id {
                    return Err(conflict());
                }
                expected = restored;
                observe(backend, &expected).await?;
            }
            start_and_confirm(backend, &expected, previous).await
        }
        .await
    };
    if recovery.is_err() {
        error.code = "config_apply_uncertain";
    }
    let restore_pending = error
        .details
        .as_ref()
        .is_some_and(|details| details["restorePending"] == true);
    error.message.push_str(if recovery.is_ok() {
        "；已恢复原配置和 TUN"
    } else if restore_pending {
        "；原 TUN 恢复意图仍保留，但尚未确认安全恢复，请检查当前状态"
    } else {
        "；未能确认恢复原状态，请检查 TUN 和当前配置"
    });
    error.details = Some(
        json!({"cause":error.details,"captureRollback":{"succeeded":recovery.is_ok(),"error":recovery.err().map(|e|e.message)}}),
    );
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        enabled: Mutex<bool>,
        writes: Mutex<Vec<Value>>,
        live_reload_supported: bool,
    }

    impl Backend for Fake {
        async fn snapshot(&self) -> AppResult<Snapshot> {
            Ok(Snapshot {
                identity: KernelRuntimeIdentity {
                    core_instance_id: "child".into(),
                },
                tun: GuiTunStatus {
                    enabled: *self.enabled.lock().unwrap(),
                    healthy: true,
                    addr: Some("10.0.0.1/30".into()),
                    mtu: Some(1400),
                    include_cidrs: Some(vec![]),
                    exclude_cidrs: Some(vec![]),
                    ..Default::default()
                },
            })
        }
        async fn supports_live_reload_under_tun(&self) -> bool {
            self.live_reload_supported
        }
        async fn apply(&self, config: &Value) -> AppResult<KernelRuntimeIdentity> {
            self.writes.lock().unwrap().push(config.clone());
            Ok(self.snapshot().await?.identity)
        }
        async fn stop(&self) -> AppResult<()> {
            self.writes.lock().unwrap().push(json!("stop"));
            *self.enabled.lock().unwrap() = false;
            Ok(())
        }
        async fn start(&self, params: &Value) -> AppResult<()> {
            self.writes.lock().unwrap().push(params.clone());
            if params["mtu"] != 1400 {
                return Err(AppError::internal("rejected"));
            }
            *self.enabled.lock().unwrap() = true;
            Ok(())
        }
    }

    #[tokio::test]
    async fn live_tun_requires_confirmed_material_and_restores_exact_previous_bundle() {
        let backend = Fake::default();
        *backend.enabled.lock().unwrap() = true;
        let old = json!({"outbounds":[{"tag":"original"}]});
        let new = json!({"outbounds":[{"tag":"replacement"}]});
        let previous = json!({"addr":"10.0.0.1/30","mtu":1400,"auto_route":false,"strict_route":false,"dual_stack":false,"dns_hijack":false,"include_cidrs":[],"exclude_cidrs":[]});
        let mut candidate = previous.clone();
        candidate["mtu"] = json!(1500);
        let err = apply(&backend, None, &new, &candidate).await.unwrap_err();
        assert!(is_proven_pre_side_effect(&err));
        assert!(backend.writes.lock().unwrap().is_empty());
        let err = apply(&backend, Some((&old, &previous)), &new, &candidate)
            .await
            .unwrap_err();
        assert!(is_proven_unapplied(&err));
        assert_eq!(
            *backend.writes.lock().unwrap(),
            vec![json!("stop"), new, candidate, old, previous]
        );
        assert!(*backend.enabled.lock().unwrap());
    }

    #[tokio::test]
    async fn modern_kernel_hot_reloads_endpoints_and_detour_dns_without_stopping_tun() {
        let backend = Fake {
            enabled: Mutex::new(true),
            writes: Mutex::new(Vec::new()),
            live_reload_supported: true,
        };
        let tun_plan = json!({"addr":"10.0.0.1/30","mtu":1400,"auto_route":false,"strict_route":false,"dual_stack":false,"dns_hijack":false,"include_cidrs":[],"exclude_cidrs":[]});
        let old = json!({
            "endpoints": [{"tag": "Mac-home", "enabled": true}],
            "outbounds": [{"tag": "proxy-a"}],
            "runtime": {
                "dns": {
                    "servers": {
                        "alidns": {"type": "udp", "host": "223.5.5.5", "port": 53}
                    },
                    "default_server": "alidns"
                }
            }
        });
        let next = json!({
            "endpoints": [
                {"tag": "Mac-home", "enabled": false},
                {"tag": "Starters", "enabled": true}
            ],
            "outbounds": [{"tag": "proxy-b"}],
            "runtime": {
                "dns": {
                    "servers": {
                        "alidns": {"type": "udp", "host": "223.5.5.5", "port": 53},
                        "corp": {"type": "udp", "host": "192.168.1.180", "port": 53, "detour": "Starters"}
                    },
                    "default_server": "alidns",
                    "dispatch": [{
                        "condition": {"type": "domain_suffix", "values": ["starmerx.com"]},
                        "server": "corp"
                    }]
                }
            }
        });

        apply(&backend, Some((&old, &tun_plan)), &next, &tun_plan)
            .await
            .expect("modern kernel should live-reload without touching TUN");
        assert_eq!(*backend.writes.lock().unwrap(), vec![next.clone()]);
        assert!(*backend.enabled.lock().unwrap());

        // Changing a direct (non-detour) DNS server IP must still rebuild TUN.
        let mut direct_dns_changed = next.clone();
        direct_dns_changed["runtime"]["dns"]["servers"]["alidns"]["host"] = json!("119.29.29.29");
        backend.writes.lock().unwrap().clear();
        apply(
            &backend,
            Some((&next, &tun_plan)),
            &direct_dns_changed,
            &tun_plan,
        )
        .await
        .expect("direct DNS IP change should rebuild TUN cleanly");
        assert_eq!(
            *backend.writes.lock().unwrap(),
            vec![json!("stop"), direct_dns_changed, tun_plan]
        );
    }

    #[tokio::test]
    async fn legacy_kernel_conservatively_rebuilds_tun_on_endpoint_changes() {
        let backend = Fake {
            enabled: Mutex::new(true),
            writes: Mutex::new(Vec::new()),
            live_reload_supported: false,
        };
        let tun_plan = json!({"addr":"10.0.0.1/30","mtu":1400,"auto_route":false,"strict_route":false,"dual_stack":false,"dns_hijack":false,"include_cidrs":[],"exclude_cidrs":[]});
        let old = json!({"endpoints": [{"tag": "Mac-home", "enabled": true}]});
        let next = json!({"endpoints": [{"tag": "Mac-home", "enabled": false}]});

        apply(&backend, Some((&old, &tun_plan)), &next, &tun_plan)
            .await
            .expect("legacy kernel fallback should stop/apply/start TUN");
        assert_eq!(
            *backend.writes.lock().unwrap(),
            vec![json!("stop"), next, tun_plan]
        );
    }

    fn tun_plan(mtu: u16) -> Value {
        json!({
            "addr": "10.0.0.1/30",
            "mtu": mtu,
            "auto_route": false,
            "strict_route": false,
            "dual_stack": false,
            "dns_hijack": false,
            "include_cidrs": [],
            "exclude_cidrs": []
        })
    }

    #[derive(Clone)]
    struct ScriptedState {
        enabled: bool,
        healthy: bool,
        phase: Option<&'static str>,
        identity: &'static str,
    }

    impl ScriptedState {
        fn running() -> Self {
            Self {
                enabled: true,
                healthy: true,
                phase: Some("running"),
                identity: "child",
            }
        }
        fn stopping() -> Self {
            Self {
                enabled: false,
                healthy: false,
                phase: Some("stopping"),
                identity: "child",
            }
        }
        fn stopped() -> Self {
            Self {
                enabled: false,
                healthy: false,
                phase: Some("stopped"),
                identity: "child",
            }
        }
    }

    enum ScriptedStep {
        State(ScriptedState),
        Error(AppError),
    }

    struct ScriptedFake {
        current: Mutex<ScriptedState>,
        queued: Mutex<std::collections::VecDeque<ScriptedStep>>,
        on_stop: Mutex<std::collections::VecDeque<ScriptedStep>>,
        stop_error: Mutex<Option<AppError>>,
        writes: Mutex<Vec<String>>,
        start_phases: Mutex<Vec<String>>,
    }

    impl ScriptedFake {
        fn new(current: ScriptedState) -> Self {
            Self {
                current: Mutex::new(current),
                queued: Mutex::new(std::collections::VecDeque::new()),
                on_stop: Mutex::new(std::collections::VecDeque::new()),
                stop_error: Mutex::new(None),
                writes: Mutex::new(Vec::new()),
                start_phases: Mutex::new(Vec::new()),
            }
        }
        fn writes(&self) -> Vec<String> {
            self.writes.lock().unwrap().clone()
        }
        fn start_phases(&self) -> Vec<String> {
            self.start_phases.lock().unwrap().clone()
        }
    }

    impl Backend for ScriptedFake {
        async fn snapshot(&self) -> AppResult<Snapshot> {
            let state = match self.queued.lock().unwrap().pop_front() {
                Some(ScriptedStep::State(state)) => {
                    *self.current.lock().unwrap() = state.clone();
                    state
                }
                Some(ScriptedStep::Error(error)) => return Err(error),
                None => self.current.lock().unwrap().clone(),
            };
            Ok(Snapshot {
                identity: KernelRuntimeIdentity {
                    core_instance_id: state.identity.into(),
                },
                tun: GuiTunStatus {
                    enabled: state.enabled,
                    healthy: state.healthy,
                    lifecycle_phase: state.phase.map(str::to_string),
                    supported: true,
                    addr: Some("10.0.0.1/30".into()),
                    mtu: Some(1400),
                    include_cidrs: Some(vec![]),
                    exclude_cidrs: Some(vec![]),
                    ..Default::default()
                },
            })
        }
        async fn supports_live_reload_under_tun(&self) -> bool {
            false
        }
        async fn apply(&self, config: &Value) -> AppResult<KernelRuntimeIdentity> {
            self.writes.lock().unwrap().push(format!(
                "apply:{}",
                config["outbounds"][0]["tag"].as_str().unwrap_or("")
            ));
            Ok(KernelRuntimeIdentity {
                core_instance_id: "child".into(),
            })
        }
        async fn stop(&self) -> AppResult<()> {
            self.writes.lock().unwrap().push("stop".into());
            {
                let steps: Vec<_> = self.on_stop.lock().unwrap().drain(..).collect();
                let mut queued = self.queued.lock().unwrap();
                for step in steps {
                    if let ScriptedStep::State(state) = &step {
                        *self.current.lock().unwrap() = state.clone();
                    }
                    queued.push_back(step);
                }
            }
            if let Some(error) = self.stop_error.lock().unwrap().take() {
                return Err(error);
            }
            let mut current = self.current.lock().unwrap();
            current.enabled = false;
            current.healthy = false;
            current.phase = Some("stopped");
            Ok(())
        }
        async fn start(&self, params: &Value) -> AppResult<()> {
            let phase = self
                .current
                .lock()
                .unwrap()
                .phase
                .unwrap_or("unknown")
                .to_string();
            self.start_phases.lock().unwrap().push(phase.clone());
            let mtu = params["mtu"].as_u64().unwrap_or(0);
            self.writes.lock().unwrap().push(format!("start:{mtu}"));
            if phase == "stopping" || phase == "starting" {
                return Err(AppError {
                    code: "internal",
                    message: "Prepare: Capacity (Component, NotSubmitted)".into(),
                    details: None,
                });
            }
            let mut current = self.current.lock().unwrap();
            current.enabled = true;
            current.healthy = true;
            current.phase = Some("running");
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stop_failure_waits_through_stopping_before_restoring_previous_tun_once() {
        let backend = ScriptedFake::new(ScriptedState::running());
        {
            let mut on_stop = backend.on_stop.lock().unwrap();
            on_stop.extend([
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState::stopped()),
            ]);
        }
        *backend.stop_error.lock().unwrap() = Some(AppError::internal("原始 TUN 资源清理未确认"));
        let old = json!({"outbounds": [{"tag": "original"}]});
        let new = json!({"outbounds": [{"tag": "replacement"}]});
        let previous = tun_plan(1400);
        let candidate = tun_plan(1500);

        let error = apply(&backend, Some((&old, &previous)), &new, &candidate)
            .await
            .unwrap_err();

        assert!(error.message.contains("原始 TUN 资源清理未确认"));
        assert!(error.message.contains("已恢复原配置和 TUN"));
        assert_eq!(backend.start_phases(), vec!["stopped".to_string()]);
        assert_eq!(
            backend.writes(),
            vec!["stop".to_string(), "start:1400".to_string()]
        );
        assert!(!error.message.contains("Capacity"));
        assert!(backend.current.lock().unwrap().enabled);
    }

    #[tokio::test(start_paused = true)]
    async fn unsettled_tun_cannot_take_the_disabled_apply_path() {
        let next = json!({"outbounds": [{"tag": "replacement"}]});
        for phase in ["stopping", "starting", "running", "unknown"] {
            let backend = ScriptedFake::new(ScriptedState {
                phase: Some(phase),
                ..ScriptedState::stopped()
            });
            let error = apply(&backend, None, &next, &tun_plan(1400))
                .await
                .unwrap_err();
            assert!(is_proven_pre_side_effect(&error));
            assert!(backend.writes().is_empty(), "{phase}");
        }
        for phase in [Some("stopped"), None] {
            let backend = ScriptedFake::new(ScriptedState {
                phase,
                ..ScriptedState::stopped()
            });
            apply(&backend, None, &next, &tun_plan(1400)).await.unwrap();
            assert_eq!(backend.writes(), ["apply:replacement"]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn unsettled_recheck_after_stop_blocks_candidate_and_restart() {
        let backend = ScriptedFake::new(ScriptedState::running());
        backend.on_stop.lock().unwrap().extend([
            ScriptedStep::State(ScriptedState::stopped()),
            ScriptedStep::State(ScriptedState::stopping()),
        ]);
        let old = json!({"outbounds": [{"tag": "original"}]});
        let next = json!({"outbounds": [{"tag": "replacement"}]});
        let error = apply(
            &backend,
            Some((&old, &tun_plan(1400))),
            &next,
            &tun_plan(1500),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "config_apply_uncertain");
        assert_eq!(backend.writes(), ["stop"]);
    }

    #[tokio::test(start_paused = true)]
    async fn first_read_already_stopping_never_issues_start_until_stopped() {
        let backend = ScriptedFake::new(ScriptedState::stopped());
        {
            let mut queued = backend.queued.lock().unwrap();
            queued.extend([
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState::stopped()),
            ]);
        }
        let identity = KernelRuntimeIdentity {
            core_instance_id: "child".into(),
        };
        let previous = tun_plan(1400);

        stop_and_confirm(&backend, &identity, &previous)
            .await
            .unwrap();
        assert!(backend.writes().is_empty());

        let backend = ScriptedFake::new(ScriptedState::stopped());
        {
            let mut queued = backend.queued.lock().unwrap();
            queued.extend([
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState::stopped()),
            ]);
        }
        start_and_confirm(&backend, &identity, &previous)
            .await
            .unwrap();
        assert_eq!(backend.start_phases(), vec!["stopped".to_string()]);
        assert_eq!(backend.writes(), vec!["start:1400".to_string()]);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_failure_without_confirmed_stopped_preserves_original_error_and_restore_intent() {
        let backend = ScriptedFake::new(ScriptedState::running());
        backend
            .on_stop
            .lock()
            .unwrap()
            .push_back(ScriptedStep::State(ScriptedState::stopping()));
        *backend.stop_error.lock().unwrap() = Some(AppError::internal("原始 TUN 资源清理未确认"));
        let old = json!({"outbounds": [{"tag": "original"}]});
        let new = json!({"outbounds": [{"tag": "replacement"}]});
        let previous = tun_plan(1400);
        let candidate = tun_plan(1500);

        let error = apply(&backend, Some((&old, &previous)), &new, &candidate)
            .await
            .unwrap_err();

        assert_eq!(error.code, "config_apply_uncertain");
        assert!(error.message.contains("原始 TUN 资源清理未确认"));
        assert!(error.message.contains("恢复意图"));
        assert!(!error.message.contains("Capacity"));
        let details = error.details.unwrap();
        assert_eq!(details["cause"]["restorePending"], true);
        assert_eq!(
            details["cause"]["originalStopError"]["message"],
            "原始 TUN 资源清理未确认"
        );
        assert_eq!(details["captureRollback"]["succeeded"], false);
        assert_eq!(backend.writes(), vec!["stop".to_string()]);
        assert!(backend.start_phases().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn stop_query_failure_preserves_stop_and_query_errors_without_candidate_or_start() {
        let backend = ScriptedFake::new(ScriptedState::running());
        {
            let mut on_stop = backend.on_stop.lock().unwrap();
            on_stop.extend([
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::Error(AppError {
                    code: "timeout",
                    message: "TUN 状态查询超时".into(),
                    details: None,
                }),
                ScriptedStep::State(ScriptedState::stopped()),
            ]);
        }
        *backend.stop_error.lock().unwrap() = Some(AppError::internal(
            "stop socket closed before acknowledgement",
        ));
        let old = json!({"outbounds": [{"tag": "original"}]});
        let new = json!({"outbounds": [{"tag": "replacement"}]});
        let previous = tun_plan(1400);
        let candidate = tun_plan(1500);

        let error = apply(&backend, Some((&old, &previous)), &new, &candidate)
            .await
            .unwrap_err();

        assert_eq!(error.code, "config_apply_uncertain");
        assert!(error
            .message
            .contains("stop socket closed before acknowledgement"));
        assert!(error.message.contains("TUN 停止确认查询失败"));
        assert!(error.message.contains("TUN 状态查询超时"));
        assert!(error.message.contains("恢复意图"));
        let details = error.details.unwrap();
        assert_eq!(details["cause"]["restorePending"], true);
        assert_eq!(details["cause"]["tunTransitionUncertain"], true);
        assert_eq!(details["cause"]["tunLifecyclePhase"], "stopping");
        assert_eq!(details["cause"]["originalStopError"]["code"], "internal");
        assert_eq!(
            details["cause"]["originalStopError"]["message"],
            "stop socket closed before acknowledgement"
        );
        assert_eq!(details["cause"]["queryError"]["code"], "timeout");
        assert_eq!(
            details["cause"]["queryError"]["message"],
            "TUN 状态查询超时"
        );
        assert_eq!(details["captureRollback"]["succeeded"], false);
        assert_eq!(backend.writes(), vec!["stop".to_string()]);
        assert!(backend.start_phases().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn legacy_kernel_without_phase_fails_closed_with_original_stop_error() {
        let backend = ScriptedFake::new(ScriptedState {
            enabled: true,
            healthy: true,
            phase: None,
            identity: "child",
        });
        backend
            .on_stop
            .lock()
            .unwrap()
            .push_back(ScriptedStep::State(ScriptedState {
                enabled: false,
                healthy: false,
                phase: None,
                identity: "child",
            }));
        *backend.stop_error.lock().unwrap() =
            Some(AppError::internal("stop timed out on legacy kernel"));
        let old = json!({"outbounds": [{"tag": "original"}]});
        let new = json!({"outbounds": [{"tag": "replacement"}]});
        let previous = tun_plan(1400);
        let candidate = tun_plan(1500);

        let error = apply(&backend, Some((&old, &previous)), &new, &candidate)
            .await
            .unwrap_err();

        assert_eq!(error.code, "config_apply_uncertain");
        assert!(error.message.contains("stop timed out on legacy kernel"));
        assert!(error.message.contains("停止清理尚未确认"));
        assert_eq!(backend.writes(), vec!["stop".to_string()]);
        assert!(backend.start_phases().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn instance_change_during_stop_wait_aborts_without_start() {
        let backend = ScriptedFake::new(ScriptedState::running());
        {
            let mut on_stop = backend.on_stop.lock().unwrap();
            on_stop.extend([
                ScriptedStep::State(ScriptedState::stopping()),
                ScriptedStep::State(ScriptedState {
                    identity: "other-child",
                    ..ScriptedState::stopping()
                }),
            ]);
        }
        *backend.stop_error.lock().unwrap() = Some(AppError::internal("原始 TUN 资源清理未确认"));
        let old = json!({"outbounds": [{"tag": "original"}]});
        let new = json!({"outbounds": [{"tag": "replacement"}]});
        let previous = tun_plan(1400);
        let candidate = tun_plan(1500);

        let error = apply(&backend, Some((&old, &previous)), &new, &candidate)
            .await
            .unwrap_err();

        assert_eq!(error.code, "config_apply_uncertain");
        assert!(error.message.contains("原始 TUN 资源清理未确认"));
        assert!(error.message.contains("TUN 或内核运行状态已变化"));
        assert_eq!(backend.writes(), vec!["stop".to_string()]);
        assert!(backend.start_phases().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn stop_failure_with_old_tun_intact_does_not_restart_it() {
        let backend = ScriptedFake::new(ScriptedState::running());
        backend
            .on_stop
            .lock()
            .unwrap()
            .push_back(ScriptedStep::State(ScriptedState::running()));
        *backend.stop_error.lock().unwrap() =
            Some(AppError::internal("stop rejected before mutation"));
        let old = json!({"outbounds": [{"tag": "original"}]});
        let new = json!({"outbounds": [{"tag": "replacement"}]});
        let previous = tun_plan(1400);
        let candidate = tun_plan(1500);

        let error = apply(&backend, Some((&old, &previous)), &new, &candidate)
            .await
            .unwrap_err();

        assert!(error.message.contains("stop rejected before mutation"));
        assert!(error.message.contains("已恢复原配置和 TUN"));
        assert_eq!(backend.writes(), vec!["stop".to_string()]);
        assert!(backend.start_phases().is_empty());
    }
}
