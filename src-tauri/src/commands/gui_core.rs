#[cfg(feature = "tool-dns")]
use crate::models::gui_core::GuiFakeIpClearInput;
#[cfg(feature = "tool-dns")]
use crate::models::gui_core::GuiFakeIpClearResult;
#[cfg(feature = "tool-node-probe")]
use crate::services::probe;
use serde::Deserialize;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::client_core::{ClientCoreSnapshot, ClientScope, NodeScreenSnapshot};
#[cfg(feature = "tool-node-probe")]
use crate::client_core::{ProbeJobId, ProbeJobKind, ProbeJobSnapshot, StartProbeRequest};
use crate::configuration::runtime_apply::{self, ApplyOutcome, ApplyStatus};
use crate::errors::{AppError, AppResult};
use crate::kernel::adapter::KernelAdapter;
use crate::kernel::zero::{self, build_traffic_snapshot, TrafficSample, ZeroAdapter};
use crate::models::core_process::CoreProcessState;
use crate::models::dns_config::ClientDnsConfig;
use crate::models::gui_core::{
    ConfigProxyNode, GuiConnection, GuiConnectionCloseResult, GuiConnectionList,
    GuiConnectionListOptions, GuiCoreHealth, GuiCoreOverview, GuiDeviceLoadSnapshot,
    GuiDnsQueryFilter, GuiDnsQueryRecord, GuiFeatureStatus, GuiPolicyGroup,
    GuiPolicySelectionResult, GuiTrafficSnapshot, GuiTrafficStats, GuiZeroCapabilities,
};
use crate::models::proxy_config::ProxyConfig;
use crate::models::zero_runtime::GuiTunStatus;
use crate::services::common;
use crate::services::{core_config, core_process, diagnostic_storage};
use crate::state::app_state::AppState;

mod diagnostic_export;
mod dns_apply;

const CORE_READY_WAIT_TIMEOUT: Duration = Duration::from_secs(8);
const CORE_READY_WAIT_INTERVAL: Duration = Duration::from_millis(100);

/// Return the revisioned authoritative client scope. This is the recovery
/// point for future ordered node/probe updates and is intentionally a thin
/// Tauri adapter over the Rust Client Core.
#[tauri::command]
pub fn gui_client_core_snapshot(state: State<'_, AppState>) -> ClientCoreSnapshot {
    state.client_core_snapshot()
}

#[tauri::command]
pub async fn gui_node_screen_snapshot(
    state: State<'_, AppState>,
    reason: Option<String>,
) -> AppResult<NodeScreenSnapshot> {
    crate::services::node_screen::snapshot(state.inner(), reason.as_deref()).await
}

#[tauri::command]
pub async fn mobile_bootstrap_snapshot(
    state: State<'_, AppState>,
    reason: Option<String>,
) -> AppResult<crate::services::node_screen::MobileBootstrapSnapshot> {
    crate::services::node_screen::mobile_bootstrap_snapshot(state.inner(), reason.as_deref()).await
}

#[cfg(feature = "tool-node-probe")]
#[tauri::command]
pub(crate) fn gui_probe_runtime_snapshot(
    state: State<'_, AppState>,
) -> probe::runtime::ProbeRuntimeSnapshot {
    state.probe_runtime().snapshot()
}

#[cfg(feature = "tool-node-probe")]
#[tauri::command]
pub fn gui_probe_job_get(
    state: State<'_, AppState>,
    job_id: ProbeJobId,
    since: Option<usize>,
) -> AppResult<ProbeJobSnapshot> {
    let job = match since {
        Some(cursor) => state.get_client_probe_job_since(job_id, cursor),
        None => state.get_client_probe_job(job_id),
    };
    job.ok_or_else(|| AppError::not_found("probe_job", job_id.0.to_string()))
}

#[tauri::command]
pub fn gui_probe_history(
    state: State<'_, AppState>,
) -> crate::services::probe_history::ProbeHistorySnapshot {
    crate::services::probe_history::snapshot(state.inner())
}

#[cfg(feature = "tool-node-probe")]
#[tauri::command]
pub fn gui_probe_job_list(
    state: State<'_, AppState>,
    profile_id: Option<String>,
) -> Vec<ProbeJobSnapshot> {
    state.list_client_probe_jobs(profile_id)
}

#[cfg(feature = "tool-node-probe")]
#[tauri::command]
pub fn gui_probe_job_cancel(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    job_id: ProbeJobId,
) -> AppResult<ProbeJobSnapshot> {
    let job = state
        .cancel_client_probe(job_id)
        .ok_or_else(|| AppError::not_found("probe_job", job_id.0.to_string()))?;
    let _ = app_handle.emit(probe::PROBE_JOB_UPDATED_EVENT, job.clone());
    Ok(job)
}

#[cfg(feature = "tool-node-probe")]
#[tauri::command]
pub async fn gui_probe_job_start(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    request: StartProbeRequest,
    expected_scope: Option<ClientScope>,
) -> AppResult<ProbeJobSnapshot> {
    let _operation = state.proxy_config_operation().lock().await;
    let scope = state.client_core_snapshot().scope;
    state.ensure_client_scope(expected_scope.as_ref())?;
    if request.kind == ProbeJobKind::ScheduledPolicyObservation {
        return Err(AppError::invalid_argument(
            "scheduled policy observations are recorded from kernel events and cannot be started manually",
        ));
    }
    let temporary_runtime = probe_requires_offline_session(&state, &scope, request.kind).await?;
    #[cfg(target_os = "android")]
    if temporary_runtime {
        let _ = crate::mobile_host::android_vpn::prepare_android_probe_start_request(
            state.inner(),
            &request.target_tags,
        )?;
    }
    let (request, budget) =
        probe::normalize_start_request(state.inner(), request, temporary_runtime)?;
    let outcome = state
        .start_client_probe_scoped(request, Some(&scope))
        .map_err(AppError::client_core)?;
    if outcome.created {
        if let Err(error) = state.probe_runtime().checkpoint(state.inner()) {
            let _ = state.cancel_client_probe(outcome.job.id);
            return Err(error);
        }
        probe::spawn_probe_timeout(app_handle.clone(), &outcome.job);
        tauri::async_runtime::spawn(probe::run_probe_job(
            app_handle,
            outcome.job.clone(),
            budget,
            temporary_runtime,
        ));
    }
    Ok(outcome.job)
}

#[cfg(feature = "tool-node-probe")]
async fn probe_requires_offline_session(
    state: &AppState,
    scope: &ClientScope,
    _kind: ProbeJobKind,
) -> AppResult<bool> {
    let unbound = || AppError::conflict("probe_job", "", "运行配置未确认，请先应用配置再测速");
    #[cfg(target_os = "android")]
    {
        let native = crate::services::policy_screen::native_snapshot().await?;
        if _kind == ProbeJobKind::Outbound
            && crate::mobile_host::android_vpn::confirmed_idle(&native)
        {
            return Ok(true);
        }
        crate::services::policy_screen::native_observation_since(state, scope, &native)
            .ok_or_else(unbound)?;
    }
    #[cfg(not(target_os = "android"))]
    crate::services::policy_screen::observation_since(state, scope, default_opts(state))
        .await
        .ok_or_else(unbound)?;
    Ok(false)
}

fn default_opts(state: &AppState) -> crate::models::core::CoreIpcOptions {
    core_config::ipc_options_from_app_config(
        &state.get_app_config().map(|c| c.core).unwrap_or_default(),
    )
}

#[tauri::command]
pub async fn gui_core_overview(state: State<'_, AppState>) -> AppResult<GuiCoreOverview> {
    #[cfg(target_os = "android")]
    {
        return crate::mobile_host::android_vpn::core_overview(state.inner()).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let process = core_process::refresh_status(state.inner())?;
        let adapter = ZeroAdapter::new();
        let opts = default_opts(state.inner());
        let result = adapter
            .core_overview(process.state == CoreProcessState::Running, opts)
            .await;

        let health = result.health;
        let config = result.config;
        let capabilities = result.capabilities;
        let stats = result.stats;
        let policy_groups = result.policy_groups;
        let available = result.available;
        let last_error = result.last_error;

        Ok(GuiCoreOverview {
            process,
            available,
            health,
            config,
            stats,
            policy_groups,
            capabilities,
            last_error,
        })
    }
}

#[tauri::command]
pub async fn gui_core_health(state: State<'_, AppState>) -> AppResult<GuiCoreHealth> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().health(opts).await
}

#[tauri::command]
pub async fn gui_zero_capabilities(state: State<'_, AppState>) -> AppResult<GuiZeroCapabilities> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().capabilities(opts).await
}

#[tauri::command]
pub async fn gui_traffic_stats(state: State<'_, AppState>) -> AppResult<GuiTrafficStats> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().traffic_stats(opts).await
}

#[tauri::command]
pub async fn gui_device_load(
    state: State<'_, AppState>,
) -> AppResult<Option<GuiDeviceLoadSnapshot>> {
    let opts = default_opts(state.inner());
    zero::queries::device_load(Some(opts)).await
}

#[tauri::command]
pub async fn gui_recent_dns_queries(
    app: AppHandle,
    state: State<'_, AppState>,
    filter: Option<GuiDnsQueryFilter>,
) -> AppResult<Vec<GuiDnsQueryRecord>> {
    let opts = default_opts(state.inner());
    let records = zero::queries::recent_dns_queries(filter, Some(opts)).await?;
    crate::services::overview_aggregator::seed_dns_queries(0, &records);
    crate::services::overview_aggregator::flush_if_due(&app, 0, std::time::Instant::now(), true);
    Ok(records)
}

#[tauri::command]
pub fn gui_overview_digest() -> crate::services::overview_aggregator::OverviewObservabilityDigest {
    crate::services::overview_aggregator::current_digest()
}

#[tauri::command]
pub async fn gui_runtime_state(
    app: AppHandle,
    state: State<'_, AppState>,
    force: Option<bool>,
) -> AppResult<crate::services::runtime_state::GuiRuntimeStateSnapshot> {
    crate::services::runtime_state::get_or_refresh(&app, state.inner(), force.unwrap_or(false))
        .await
}

#[tauri::command]
pub fn gui_set_detail_streams(app: AppHandle, connections: Option<bool>, dns: Option<bool>) {
    crate::services::overview_aggregator::set_detail_streams(&app, connections, dns);
}

#[tauri::command]
pub async fn gui_traffic_snapshot(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<GuiTrafficSnapshot> {
    // Reuse the active event stream's latest stable rate snapshot when fresh
    // (<= 2.5s old) so foreground resume readbacks avoid redundant IPC and
    // cannot collide with a <500ms sub-interval against the 1Hz push baseline.
    if let Some(cached) = crate::services::traffic_sampler::latest_stable_snapshot(&app, 2_500) {
        return Ok(cached);
    }

    let adapter = ZeroAdapter::new();
    let opts = default_opts(state.inner());
    let totals = adapter.traffic_stats(opts).await?;
    let sampled_at_unix_ms = common::now_unix_ms();

    let previous = state
        .traffic_sample()
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let snapshot = build_traffic_snapshot(totals.clone(), previous.as_ref(), sampled_at_unix_ms);
    if let Ok(mut sample) = state.traffic_sample().lock() {
        *sample = Some(TrafficSample {
            stats: totals,
            sampled_at_unix_ms,
        });
    }

    Ok(snapshot)
}

#[tauri::command]
pub async fn gui_app_build_info(
    state: State<'_, AppState>,
) -> AppResult<crate::services::build_info::AppBuildInfo> {
    Ok(crate::services::build_info::app_build_info(state.inner()))
}

#[tauri::command]
pub async fn gui_policy_groups(state: State<'_, AppState>) -> AppResult<Vec<GuiPolicyGroup>> {
    crate::services::policy_screen::snapshot(state.inner()).await
}

#[tauri::command]
pub async fn gui_select_policy(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    policy_tag: String,
    target_tag: String,
    expected_scope: ClientScope,
) -> AppResult<GuiPolicySelectionResult> {
    let result = select_policy_inner(
        state.inner(),
        policy_tag,
        target_tag,
        Some(expected_scope),
        select_running_policy,
    )
    .await?;
    if result.accepted {
        crate::services::runtime_state::schedule_refresh(
            &app_handle,
            crate::services::runtime_state::RefreshScope::Full,
        );
    }
    Ok(result)
}

fn policy_selection_unknown() -> AppError {
    AppError {
        code: "policy_selection_unknown",
        message: "切换结果未确认，请核对运行状态和配置".into(),
        details: None,
    }
}

struct PolicySource<'a> {
    app: &'a crate::models::app_config::AppConfig,
    active: &'a ProxyConfig,
    scope: &'a ClientScope,
    generation: u64,
}

async fn select_policy_inner(
    state: &AppState,
    policy_tag: String,
    target_tag: String,
    expected_scope: Option<ClientScope>,
    select_running: impl AsyncFnOnce(
        &AppState,
        PolicySource<'_>,
        String,
        String,
    ) -> AppResult<Option<GuiPolicySelectionResult>>,
) -> AppResult<GuiPolicySelectionResult> {
    // Same lock order as runtime_apply::abandon_stopped, including offline writes.
    #[cfg(target_os = "android")]
    let _lifecycle = crate::mobile_host::android_vpn::lock_vpn_lifecycle().await;
    let _operation = state.runtime_apply_lock().lock().await;
    let expected =
        expected_scope.ok_or_else(|| AppError::invalid_argument("请刷新策略组后重选"))?;
    let generation = state.client_core_snapshot().scope_generation.0;
    state.ensure_client_scope_generation(&expected, generation)?;
    let policy_tag = policy_tag.trim().to_string();
    let target_tag = target_tag.trim().to_string();
    if policy_tag.is_empty() || target_tag.is_empty() {
        return Err(AppError::invalid_argument(
            "policyTag and targetTag are required",
        ));
    }
    // A matching scope does not exclude a pending refresh of this same profile.
    let (app, active) = runtime_apply::admitted_runtime(state)?;
    let active = active.ok_or_else(|| AppError::invalid_argument("无活动配置"))?;
    if expected.profile_id.as_ref().map(|id| &id.0) != Some(&active.id) {
        return Err(AppError::invalid_argument("活动配置已变化，请刷新后重选"));
    }
    crate::services::policy_screen::require_saved_member(&active, &policy_tag, &target_tag)?;
    let source = PolicySource {
        app: &app,
        active: &active,
        scope: &expected,
        generation,
    };
    let result = if let Some(result) =
        select_running(state, source, policy_tag.clone(), target_tag.clone()).await?
    {
        if result.policy_tag != policy_tag || result.target_tag != target_tag {
            return Err(policy_selection_unknown());
        }
        if !result.accepted {
            return Ok(GuiPolicySelectionResult {
                selected: None,
                message: None,
                ..result
            });
        }
        if result.selected.as_deref() != Some(&target_tag) {
            return Err(policy_selection_unknown());
        }
        GuiPolicySelectionResult {
            message: None,
            ..result
        }
    } else {
        GuiPolicySelectionResult {
            policy_tag: policy_tag.clone(),
            target_tag: target_tag.clone(),
            selected: Some(target_tag.clone()),
            accepted: true,
            message: None,
        }
    };
    crate::services::policy_screen::remember_selection(
        state,
        &expected,
        generation,
        &active,
        app.selection_generation,
        &result,
    )
    .map_err(|_| policy_selection_unknown())?;
    Ok(result)
}

async fn select_running_policy(
    state: &AppState,
    source: PolicySource<'_>,
    policy_tag: String,
    target_tag: String,
) -> AppResult<Option<GuiPolicySelectionResult>> {
    #[cfg(target_os = "android")]
    let running = {
        let observed = crate::mobile_host::android_vpn::owned_profile_for_policy_select()
            .await
            .map_err(|_| policy_selection_unknown())?;
        if observed.as_ref().is_some_and(|id| id != &source.active.id) {
            return Err(policy_selection_unknown());
        }
        observed.is_some()
    };
    #[cfg(not(target_os = "android"))]
    // None authorizes a local write, so require lifecycle admission, not UI status.
    let running = match state.runtime_host().configuration_state()? {
        CoreProcessState::Running => true,
        CoreProcessState::NotStarted | CoreProcessState::Exited => false,
        CoreProcessState::Starting | CoreProcessState::Failed => {
            return Err(policy_selection_unknown());
        }
    };
    if !running {
        return Ok(None);
    }
    select_live_policy(state, source, policy_tag, target_tag).await
}

async fn select_live_policy(
    state: &AppState,
    source: PolicySource<'_>,
    policy_tag: String,
    target_tag: String,
) -> AppResult<Option<GuiPolicySelectionResult>> {
    let options = core_config::ipc_options_from_app_config(&source.app.core);
    let adapter = ZeroAdapter::new();
    let groups =
        crate::services::policy_screen::read_groups(None, source.scope, options.clone()).await?;
    crate::services::policy_screen::require_matching_groups(
        source.active.content.as_ref(),
        &groups,
    )?;
    // Save-only refreshes can commit without holding the runtime apply lock.
    state
        .db()
        .check_runtime_snapshot(source.app, Some(source.active))?;
    state.ensure_client_scope_generation(source.scope, source.generation)?;
    adapter
        .select_policy(policy_tag, target_tag, options)
        .await
        .map(Some)
        .map_err(|_| policy_selection_unknown())
}

#[tauri::command]
pub async fn gui_observation_snapshot(state: State<'_, AppState>) -> AppResult<serde_json::Value> {
    crate::services::flow_observation::connect(state.inner())
        .await?
        .snapshot()
        .await
}

#[tauri::command]
pub async fn gui_connections(
    state: State<'_, AppState>,
    options: Option<GuiConnectionListOptions>,
) -> AppResult<GuiConnectionList> {
    crate::services::flow_observation::connect(state.inner())
        .await?
        .active(options)
        .await
}

#[tauri::command]
pub async fn gui_connection_detail(
    state: State<'_, AppState>,
    flow_id: String,
) -> AppResult<GuiConnection> {
    crate::services::flow_observation::connect(state.inner())
        .await?
        .detail(&flow_id)
        .await
}

#[tauri::command]
pub async fn gui_close_connection(
    state: State<'_, AppState>,
    flow_id: String,
) -> AppResult<GuiConnectionCloseResult> {
    let _ = (state, flow_id);
    Err(AppError {
        code: "unsupported",
        message: "旧连接关闭入口不具备原实例与目标绑定；请重新核对并选择连接关闭".into(),
        details: None,
    })
}

#[tauri::command]
pub async fn gui_dns_status(state: State<'_, AppState>) -> AppResult<GuiFeatureStatus> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().dns_status(opts).await
}

#[tauri::command]
pub async fn gui_tun_status(state: State<'_, AppState>) -> AppResult<GuiTunStatus> {
    #[cfg(target_os = "android")]
    {
        return crate::mobile_host::android_vpn::tun_status(state.inner()).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let opts = default_opts(state.inner());
        zero::runtime::tun_status(Some(opts)).await
    }
}

#[tauri::command]
pub async fn gui_tun_enable(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<GuiTunStatus> {
    #[cfg(target_os = "android")]
    {
        let outcome = crate::mobile_host::android_vpn::tun_enable(app_handle.clone(), state).await;
        crate::services::runtime_state::schedule_refresh(
            &app_handle,
            crate::services::runtime_state::RefreshScope::Full,
        );
        outcome
    }
    #[cfg(not(target_os = "android"))]
    {
        let _operation = state.proxy_config_operation().lock().await;
        let status = crate::services::native_operation::execute_async(
            state.inner(),
            "system.tun",
            "enable",
            Duration::from_secs(90),
            async {
                ensure_core_ready(app_handle.clone(), state.clone()).await?;
                let (app, active) = state.snapshot_app_and_active()?;
                let opts = default_opts(state.inner());
                zero::runtime::enable_tun_params(
                    crate::configuration::compose::build_tun_params_for_profile(
                        &app,
                        active.as_ref(),
                    )?,
                    Some(opts),
                )
                .await
            },
        )
        .await?;
        state
            .runtime_host()
            .remember_tun_state(status.enabled && !status.managed_by_config);
        crate::capture::dns::wake();
        crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(&app_handle);
        crate::services::runtime_state::schedule_refresh(
            &app_handle,
            crate::services::runtime_state::RefreshScope::Full,
        );
        Ok(status)
    }
}

#[tauri::command]
pub async fn gui_tun_recover(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<GuiTunStatus> {
    let _operation = state.proxy_config_operation().lock().await;
    let result = crate::services::native_operation::execute_async(
        state.inner(),
        "system.tun",
        "recover",
        Duration::from_secs(90),
        zero::runtime::recover_tun(Some(default_opts(state.inner()))),
    )
    .await;
    if result.is_ok() {
        crate::capture::dns::wake();
        crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(&app_handle);
    }
    crate::services::runtime_state::schedule_refresh(
        &app_handle,
        crate::services::runtime_state::RefreshScope::Full,
    );
    result
}

#[tauri::command]
pub async fn gui_tun_disable(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<GuiTunStatus> {
    #[cfg(target_os = "android")]
    {
        let outcome = crate::mobile_host::android_vpn::tun_disable(app_handle.clone(), state).await;
        crate::services::runtime_state::schedule_refresh(
            &app_handle,
            crate::services::runtime_state::RefreshScope::Full,
        );
        outcome
    }
    #[cfg(not(target_os = "android"))]
    {
        let _operation = state.proxy_config_operation().lock().await;
        state.runtime_host().cancel_tun_restore();
        let opts = default_opts(state.inner());
        let result = crate::services::native_operation::execute_async(
            state.inner(),
            "system.tun",
            "disable",
            Duration::from_secs(90),
            zero::runtime::disable_tun(Some(opts)),
        )
        .await;
        if result.is_ok() {
            crate::capture::dns::wake();
            crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(&app_handle);
        }
        crate::services::runtime_state::schedule_refresh(
            &app_handle,
            crate::services::runtime_state::RefreshScope::Full,
        );
        result
    }
}

#[tauri::command]
pub async fn gui_stack_status(state: State<'_, AppState>) -> AppResult<GuiFeatureStatus> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().stack_status(opts).await
}

#[tauri::command]
pub async fn gui_rule_status(state: State<'_, AppState>) -> AppResult<GuiFeatureStatus> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().rule_status(opts).await
}

/// Return the node list directly from the active proxy config file.
/// Does NOT require the core to be running — this is static config data.
#[tauri::command]
pub fn gui_proxy_nodes(state: State<'_, AppState>) -> AppResult<Vec<ConfigProxyNode>> {
    let Some(content) = crate::configuration::user_endpoints::active_source(state.inner())? else {
        return Ok(Vec::new());
    };

    let adapter = ZeroAdapter::new();
    adapter.proxy_nodes_from_config(&content)
}

/// Return policy groups directly from the active proxy config file.
/// Does NOT require the core to be running — this is static config data.
/// The frontend uses this as the skeleton for the node page sidebar,
/// with kernel runtime state (selected, latency, alive) layered on top.
#[tauri::command]
pub fn gui_config_policy_groups(state: State<'_, AppState>) -> AppResult<Vec<GuiPolicyGroup>> {
    let Some(content) = crate::configuration::user_endpoints::active_source(state.inner())? else {
        return Ok(Vec::new());
    };

    let adapter = ZeroAdapter::new();
    adapter.policy_groups_from_config(&content)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GuiDnsSettingsInput {
    pub config: ClientDnsConfig,
    /// Explicitly disable the client policy or re-enable it. Omission keeps the setting.
    pub disabled: Option<bool>,
    /// Optional edit snapshot token; when given, check in the host apply transaction.
    pub expected_digest: Option<String>,
    #[serde(default)]
    pub dns_hijack: Option<bool>,
    #[serde(default)]
    pub config_id: Option<String>,
    /// `"proxy"` to preview editing the target ProxyConfig's `runtime.dns`;
    /// `"client"` (default) to preview editing `AppConfig.dns`.
    #[serde(default)]
    pub scope: Option<String>,
    /// When `true` in `"proxy"` scope, preview switching this profile to client DNS.
    #[serde(default)]
    pub restore_inherit: Option<bool>,
    /// Optional explicit override of `AppConfig.dns_customized` for validation/preview.
    #[serde(default)]
    pub dns_customized: Option<bool>,
    /// Optional explicit override of `ProxyConfig.dns_preference` for validation/preview.
    #[serde(default)]
    pub dns_preference: Option<crate::models::proxy_config::ProxyDnsPreference>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveProxyDnsInput {
    pub config_id: String,
    pub expected_revision: u64,
    /// `Some(dns)` writes `ProxyConfig.content.runtime.dns`; `None` removes it and switches preference to `use-client`.
    #[serde(default)]
    pub dns: Option<ClientDnsConfig>,
    /// Optional persisted DNS precedence preference for this profile.
    #[serde(default)]
    pub dns_preference: Option<crate::models::proxy_config::ProxyDnsPreference>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetProxyDnsPreferenceInput {
    pub config_id: String,
    pub expected_revision: u64,
    pub preference: crate::models::proxy_config::ProxyDnsPreference,
}

fn validate_dns_settings(input: &GuiDnsSettingsInput) -> AppResult<()> {
    input.config.validate_client_shape()?;
    Ok(())
}

type DnsWriteReply = (ProxyConfig, Option<ApplyOutcome>);

fn rollback_proxy_config(
    state: &AppState,
    mut previous: ProxyConfig,
    saved_revision: u64,
) -> AppResult<ProxyConfig> {
    state
        .db()
        .upsert_proxy_config(&mut previous, Some(saved_revision), false)
        .and_then(|_| state.sync_memory_from_db())
        .map_err(|_| AppError {
            code: "config_apply_uncertain",
            message: "DNS 配置恢复结果尚未确认".into(),
            details: None,
        })?;
    Ok(previous)
}

async fn write_proxy_dns(
    state: &AppState,
    id: String,
    expected_revision: u64,
    edit: impl FnOnce(&mut ProxyConfig) -> AppResult<()>,
) -> AppResult<DnsWriteReply> {
    let _apply_guard = state.runtime_apply_lock().lock().await;
    let previous = state
        .get_proxy_config(&id)?
        .ok_or_else(|| AppError::not_found("proxy_config", id))?;
    let mut config = previous.clone();
    edit(&mut config)?;
    config.updated_at_unix_ms = crate::services::common::now_unix_ms();

    let app = state.get_app_config()?;
    if config.content.is_some() {
        let log_path = crate::services::core_config::managed_core_log_path().ok();
        crate::configuration::compose::build_runtime_config(
            &app,
            &config,
            state.db().data_dir(),
            log_path.as_deref(),
        )?;
    }

    state
        .db()
        .upsert_proxy_config(&mut config, Some(expected_revision), false)?;
    state.sync_memory_from_db()?;

    let is_active = app.active_proxy_config_id.as_deref() == Some(config.id.as_str());
    let outcome = if is_active {
        Some(
            runtime_apply::apply_active_locked(state, runtime_apply::ApplyTrigger::ConfigEdited)
                .await,
        )
    } else {
        None
    };
    finish_dns_write(state, previous, config, outcome.transpose())
}

fn finish_dns_write(
    state: &AppState,
    previous: ProxyConfig,
    mut saved: ProxyConfig,
    outcome: AppResult<Option<ApplyOutcome>>,
) -> AppResult<DnsWriteReply> {
    let mut outcome = match outcome {
        Ok(outcome) => outcome,
        Err(error) => {
            if !matches!(
                error.code,
                "config_apply_uncertain" | "subscription_local_recovery_pending"
            ) {
                rollback_proxy_config(state, previous, saved.revision)?;
            }
            return Err(error);
        }
    };
    if let Some(receipt) = &mut outcome {
        receipt.message = match receipt.status {
            ApplyStatus::Failed => {
                saved = rollback_proxy_config(state, previous, saved.revision)?;
                Some("应用失败，已恢复原保存配置".into())
            }
            ApplyStatus::Unknown | ApplyStatus::InProgress => {
                Some("配置结果尚未确认，请核对".into())
            }
            ApplyStatus::NotSubmitted | ApplyStatus::Succeeded => None,
        };
    }
    Ok((crate::services::proxy_config::redact_for_ui(saved), outcome))
}

pub(crate) async fn set_proxy_dns_preference_inner(
    state: &AppState,
    input: SetProxyDnsPreferenceInput,
) -> AppResult<DnsWriteReply> {
    write_proxy_dns(state, input.config_id, input.expected_revision, |config| {
        config.dns_preference = input.preference;
        Ok(())
    })
    .await
    .map_err(super::proxy_config::operation_error)
}

/// Update persisted per-configuration DNS precedence (`auto` / `use-client` /
/// `use-profile`) without mutating `ProxyConfig.content`. Works identically for
/// ordinary, subscription-backed, and plugin-managed/sealed configurations.
#[tauri::command]
pub async fn gui_set_proxy_dns_preference(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    input: SetProxyDnsPreferenceInput,
) -> AppResult<(
    crate::models::proxy_config::ProxyConfig,
    Option<crate::configuration::runtime_apply::ApplyOutcome>,
)> {
    let id = input.config_id.clone();
    let result = set_proxy_dns_preference_inner(state.inner(), input).await?;
    let _ = app_handle.emit("proxy-configs:updated", &id);
    Ok(result)
}

pub(crate) async fn save_proxy_dns_inner(
    state: &AppState,
    input: SaveProxyDnsInput,
) -> AppResult<DnsWriteReply> {
    write_proxy_dns(state, input.config_id, input.expected_revision, |config| {
        if config.is_managed() {
            return Err(AppError::invalid_argument(
                "插件托管配置为只读，无法直接修改其 DNS 内容；请通过 DNS 来源策略切换客户端/配置 DNS",
            ));
        }

        let content = config.content.as_mut().ok_or_else(|| {
            AppError::invalid_argument("当前代理配置尚未获取有效内容，请先更新或编辑配置")
        })?;
        let root = content
            .as_object_mut()
            .ok_or_else(|| AppError::invalid_argument("代理配置内容必须是 JSON 对象"))?;

        match input.dns {
            Some(dns_cfg) => {
                dns_cfg.validate_client_shape()?;
                let dns_value = serde_json::to_value(&dns_cfg)
                    .map_err(|_| AppError::internal("序列化代理配置 DNS 失败"))?;
                let runtime = root
                    .entry("runtime".to_string())
                    .or_insert_with(|| serde_json::json!({}))
                    .as_object_mut()
                    .ok_or_else(|| {
                        AppError::invalid_argument("代理配置的 runtime 必须是 JSON 对象")
                    })?;
                runtime.insert("dns".to_string(), dns_value);
                config.dns_preference = input
                    .dns_preference
                    .unwrap_or(crate::models::proxy_config::ProxyDnsPreference::UseProfile);
            }
            None => {
                if let Some(runtime) = root
                    .get_mut("runtime")
                    .and_then(serde_json::Value::as_object_mut)
                {
                    runtime.remove("dns");
                }
                config.dns_preference = input
                    .dns_preference
                    .unwrap_or(crate::models::proxy_config::ProxyDnsPreference::UseClient);
            }
        }

        let app = state.get_app_config()?;
        let candidate = crate::configuration::compose::build_runtime_config(
            &app,
            config,
            state.db().data_dir(),
            None,
        )?;
        crate::configuration::compose::validate_kernel_candidate(&candidate)?;
        config.capabilities =
            crate::services::subscription_parser::inspect_capabilities(config.content.as_ref());

        Ok(())
    })
    .await
    .map_err(super::proxy_config::operation_error)
}

/// Save or clear (`dns: null` to restore inheritance) `runtime.dns` directly on
/// a specific `ProxyConfig` with optimistic revision check. Never modifies
/// `AppConfig.dns` or global TUN `dns_hijack`.
#[tauri::command]
pub async fn gui_save_proxy_dns(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    input: SaveProxyDnsInput,
) -> AppResult<(
    crate::models::proxy_config::ProxyConfig,
    Option<crate::configuration::runtime_apply::ApplyOutcome>,
)> {
    let id = input.config_id.clone();
    let result = save_proxy_dns_inner(state.inner(), input).await?;
    let _ = app_handle.emit("proxy-configs:updated", &id);
    Ok(result)
}

#[tauri::command]
pub async fn gui_apply_dns_config(
    _app_handle: AppHandle,
    state: State<'_, AppState>,
    input: GuiDnsSettingsInput,
) -> AppResult<serde_json::Value> {
    validate_dns_settings(&input)?;
    dns_apply::apply(state.inner(), input).await
}

/// Read unmodified editable DNS, including a previously persisted invalid value.
#[tauri::command]
pub async fn gui_dns_edit_snapshot(state: State<'_, AppState>) -> AppResult<serde_json::Value> {
    dns_apply::edit_snapshot(state.inner()).await
}

/// Validate a config without applying it.
#[tauri::command]
pub async fn gui_validate_config(
    state: State<'_, AppState>,
    config: serde_json::Value,
) -> AppResult<serde_json::Value> {
    let opts = default_opts(state.inner());
    let app = state.get_app_config()?;
    let data_dir = crate::services::data_dir()?;
    let mut temp_proxy = state.get_active_proxy_config()?.unwrap_or_else(|| {
        crate::models::proxy_config::ProxyConfig {
            preserve_rules: None,
            id: "validate".into(),
            name: "validate".into(),
            position: 0,
            content: None,
            subscription: None,
            selections: Default::default(),
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
            capabilities: Default::default(),
        }
    });
    temp_proxy.content = Some(config);
    let effective =
        crate::configuration::compose::build_runtime_config(&app, &temp_proxy, &data_dir, None)?
            .kernel_config;
    ZeroAdapter::new().validate_config(effective, opts).await
}

#[tauri::command]
pub async fn gui_validate_dns_config(
    state: State<'_, AppState>,
    input: GuiDnsSettingsInput,
) -> AppResult<serde_json::Value> {
    if !input.restore_inherit.unwrap_or(false) {
        validate_dns_settings(&input)?;
    }
    let profile_opt = match input.config_id.as_deref() {
        Some(id) => state.get_proxy_config(id)?,
        None => state.get_active_proxy_config()?,
    };
    let Some(mut active) = profile_opt.filter(|p| p.content.is_some()) else {
        return Ok(serde_json::json!({ "valid": true, "errors": [] }));
    };
    let mut app = state.get_app_config()?;
    let scope = input.scope.as_deref().unwrap_or("client");
    if scope == "proxy" {
        if input.restore_inherit.unwrap_or(false) {
            active.dns_preference = input
                .dns_preference
                .unwrap_or(crate::models::proxy_config::ProxyDnsPreference::UseClient);
        } else {
            let dns_val = serde_json::to_value(&input.config)
                .map_err(|e| AppError::internal(format!("序列化校验 DNS 失败：{e}")))?;
            if let Some(root) = active
                .content
                .as_mut()
                .and_then(serde_json::Value::as_object_mut)
            {
                let rt = root
                    .entry("runtime".to_string())
                    .or_insert_with(|| serde_json::json!({}))
                    .as_object_mut()
                    .ok_or_else(|| AppError::invalid_argument("runtime 必须是 JSON 对象"))?;
                rt.insert("dns".to_string(), dns_val);
            }
            active.dns_preference = input
                .dns_preference
                .unwrap_or(crate::models::proxy_config::ProxyDnsPreference::UseProfile);
        }
    } else {
        app.dns = input.config;
        app.dns_customized = input.dns_customized.unwrap_or(true);
        if let Some(hijack) = input.dns_hijack {
            app.system_proxy.tun.dns_hijack = hijack;
        }
        // Validate the client DNS candidate itself against the target profile
        // even if the profile is currently pinned to `use-profile`.
        active.dns_preference = input
            .dns_preference
            .unwrap_or(crate::models::proxy_config::ProxyDnsPreference::UseClient);
    }
    let data_dir = crate::services::data_dir()?;
    let effective =
        crate::configuration::compose::build_runtime_config(&app, &active, &data_dir, None)?
            .kernel_config;
    ZeroAdapter::new()
        .validate_config(effective, default_opts(state.inner()))
        .await
}

fn inspect_dns_effective_inner(
    state: &AppState,
    input: GuiDnsSettingsInput,
    data_dir: &std::path::Path,
) -> AppResult<serde_json::Value> {
    if !input.restore_inherit.unwrap_or(false) {
        validate_dns_settings(&input)?;
    }
    let profile_opt = match input.config_id.as_deref() {
        Some(id) => state.get_proxy_config(id)?,
        None => state.get_active_proxy_config()?,
    };
    let Some(mut profile) = profile_opt.filter(|p| p.content.is_some()) else {
        return Ok(serde_json::json!({
            "activeProfileName": null,
            "baseConfig": null,
            "effectiveConfig": null,
            "sources": [],
            "endpointInjections": [],
            "reason": "no_active_proxy_profile"
        }));
    };
    let base_config = profile.content.clone();
    let mut app = state.get_app_config()?;
    let scope = input.scope.as_deref().unwrap_or("client");
    if scope == "proxy" {
        if let Some(pref) = input.dns_preference {
            profile.dns_preference = pref;
        }
        if input.restore_inherit.unwrap_or(false) {
            profile.dns_preference = input
                .dns_preference
                .unwrap_or(crate::models::proxy_config::ProxyDnsPreference::UseClient);
        } else if !profile.is_managed() {
            if let Some(root) = profile
                .content
                .as_mut()
                .and_then(serde_json::Value::as_object_mut)
            {
                let dns_val = serde_json::to_value(&input.config)
                    .map_err(|e| AppError::internal(format!("序列化预览 DNS 失败：{e}")))?;
                let rt = root
                    .entry("runtime".to_string())
                    .or_insert_with(|| serde_json::json!({}))
                    .as_object_mut()
                    .ok_or_else(|| AppError::invalid_argument("runtime 必须是 JSON 对象"))?;
                rt.insert("dns".to_string(), dns_val);
            }
        }
    } else {
        app.dns = input.config;
        if let Some(customized) = input.dns_customized {
            app.dns_customized = customized;
        }
        if let Some(pref) = input.dns_preference {
            profile.dns_preference = pref;
        }
        if let Some(hijack) = input.dns_hijack {
            app.system_proxy.tun.dns_hijack = hijack;
        }
    }

    let has_profile_dns = profile
        .content
        .as_ref()
        .and_then(|c| c.pointer("/runtime/dns"))
        .is_some_and(|v| !v.is_null());
    let effective_source = crate::configuration::dns::select_base_dns_source(
        profile.dns_preference,
        app.dns_customized,
        has_profile_dns,
    );
    let original_default = if effective_source.uses_profile() {
        profile
            .content
            .as_ref()
            .and_then(|c| c.pointer("/runtime/dns/default_server"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    } else {
        Some(app.dns.default_server.clone())
    };
    let effective =
        crate::configuration::compose::build_runtime_config(&app, &profile, data_dir, None)?
            .kernel_config;
    let effective_dns = effective.pointer("/runtime/dns");
    let effective_default = effective_dns
        .and_then(|d| d.get("default_server"))
        .and_then(serde_json::Value::as_str);
    let effective_node = effective_dns
        .and_then(|d| d.pointer("/policy/node_server"))
        .and_then(serde_json::Value::as_str);
    let effective_fallbacks: Vec<String> = effective_dns
        .and_then(|d| d.pointer("/policy/fallback_servers"))
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut endpoint_injections = Vec::new();
    for row in &app.user_endpoints {
        let Some(tag) = row.get("tag").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(dns_obj) = row.get("dns").and_then(serde_json::Value::as_object) else {
            continue;
        };
        let enabled = row
            .get("enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        let outbound = row
            .pointer("/directions/outbound")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(row.get("directions").is_none());
        let use_as_default = dns_obj
            .get("use_as_default")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let servers: Vec<String> = dns_obj
            .get("servers")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let search_domains: Vec<String> = dns_obj
            .get("search_domains")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        endpoint_injections.push(serde_json::json!({
            "endpointTag": tag,
            "active": enabled && outbound,
            "servers": servers,
            "searchDomains": search_domains,
            "useAsDefault": use_as_default,
            "overridesDefault": enabled && outbound && use_as_default,
            "previousDefault": original_default,
            "effectiveDefault": effective_default,
        }));
    }

    let effective_hosts_count = effective_dns
        .and_then(|d| d.get("hosts"))
        .and_then(serde_json::Value::as_object)
        .map(|obj| obj.len())
        .unwrap_or(0);
    let sources = vec![
        serde_json::json!({
            "id": "client_dns",
            "label": effective_source.label(),
            "paths": ["runtime.dns"],
            "enabled": true
        }),
        serde_json::json!({
            "id": "client_hosts",
            "label": "静态 Hosts 映射（客户端覆盖 / 挂载文件 / 配置）",
            "paths": ["runtime.dns.hosts"],
            "enabled": effective_hosts_count > 0,
            "count": effective_hosts_count
        }),
        serde_json::json!({
            "id": "endpoint_dns",
            "label": "本地端点 DNS 注入",
            "paths": ["runtime.dns.servers", "runtime.dns.policy"],
            "enabled": endpoint_injections.iter().any(|e| e["active"] == true),
            "count": endpoint_injections.iter().filter(|e| e["active"] == true).count()
        }),
        serde_json::json!({
            "id": "tun_dns_hijack",
            "label": "TUN DNS 劫持启动参数（全局）",
            "paths": ["client.tun.dns_hijack"],
            "enabled": app.system_proxy.tun.dns_hijack
        }),
    ];
    Ok(serde_json::json!({
        "activeProfileName": profile.name,
        "baseConfig": base_config,
        "effectiveConfig": effective,
        "sources": sources,
        "baseDnsOwner": effective_source.base_owner(),
        "effectiveDnsSource": effective_source,
        "effectiveDnsSourceLabel": effective_source.label(),
        "clientDnsCustomized": app.dns_customized,
        "profileDnsPreference": profile.dns_preference,
        "profileHasOwnDns": has_profile_dns,
        "effectiveDefaultServer": effective_default,
        "effectiveNodeServer": effective_node,
        "effectiveFallbackServers": effective_fallbacks,
        "endpointInjections": endpoint_injections,
        "reason": null
    }))
}

/// Inspect the exact base and client-composed configuration without applying it.
/// This is intentionally local: it explains what ZNet-Sink will send to Zero
/// and never mutates the active profile or runtime.
#[tauri::command]
pub fn gui_inspect_dns_effective_config(
    state: State<'_, AppState>,
    input: GuiDnsSettingsInput,
) -> AppResult<serde_json::Value> {
    let data_dir = crate::services::data_dir()?;
    inspect_dns_effective_inner(state.inner(), input, &data_dir)
}

/// Dry-run config apply — returns impact analysis without applying changes.
///
/// Sends `config.plan_apply` to the kernel, which returns a structured
/// breakdown of which sections can be hot-reloaded and which require
/// a kernel restart.
/// Set the global routing mode at runtime (hot-switch, no kernel restart).
#[tauri::command]
pub async fn gui_set_mode(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    mode: String,
    outbound: Option<String>,
) -> AppResult<serde_json::Value> {
    #[cfg(target_os = "android")]
    {
        // Route Android hot-switches through the authoritative `proxy_mode::set`
        // service so persisted active profile state and embedded Zero Core runtime
        // stay strictly synchronized, with readback confirmation and rollback.
        let parsed_mode = crate::services::proxy_mode::parse_mode_str(&mode)?;
        let input = crate::models::gui_core::GuiSetProxyModeInput {
            mode: parsed_mode,
            global_outbound: outbound,
            restart_core: Some(false),
            expected_scope: None,
        };
        let status = Box::pin(crate::services::native_operation::execute_async(
            state.inner(),
            "runtime.mode",
            &mode,
            Duration::from_secs(30),
            Box::pin(crate::services::proxy_mode::set(
                app_handle.clone(),
                state.clone(),
                input,
            )),
        ))
        .await?;
        crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(&app_handle);
        return Ok(crate::services::proxy_mode::hot_switch_response_from_status(&status));
    }
    #[cfg(not(target_os = "android"))]
    {
        let opts = default_opts(state.inner());
        let result = crate::services::native_operation::execute_async(
            state.inner(),
            "runtime.mode",
            &mode,
            Duration::from_secs(30),
            ZeroAdapter::new().set_mode(mode.clone(), outbound, opts),
        )
        .await;
        if result.is_ok() {
            crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(&app_handle);
        }
        result
    }
}

/// DNS lookup diagnostic.
#[cfg(feature = "tool-dns")]
#[tauri::command]
pub async fn gui_dns_lookup(
    state: State<'_, AppState>,
    hostname: String,
    record_type: Option<String>,
) -> AppResult<serde_json::Value> {
    let opts = default_opts(state.inner());
    zero::commands::dns_lookup_with_record_type(hostname, record_type, Some(opts)).await
}

#[cfg(feature = "tool-dns")]
#[tauri::command]
pub async fn gui_dns_cache(
    state: State<'_, AppState>,
    domain: Option<String>,
    limit: Option<usize>,
) -> AppResult<serde_json::Value> {
    ZeroAdapter::new()
        .dns_cache(domain, limit, default_opts(state.inner()))
        .await
}

#[cfg(feature = "tool-dns")]
#[tauri::command]
pub async fn gui_fakeip_lookup(
    state: State<'_, AppState>,
    domain: Option<String>,
    ip: Option<String>,
) -> AppResult<serde_json::Value> {
    ZeroAdapter::new()
        .fakeip_lookup(domain, ip, default_opts(state.inner()))
        .await
}

/// Clear all Fake-IP mappings or one mapping selected by domain/address.
#[cfg(feature = "tool-dns")]
#[tauri::command]
pub async fn gui_clear_fake_ip(
    state: State<'_, AppState>,
    input: Option<GuiFakeIpClearInput>,
) -> AppResult<GuiFakeIpClearResult> {
    let input = input.unwrap_or_default();
    let opts = default_opts(state.inner());
    ZeroAdapter::new()
        .clear_fake_ip(input.domain, input.ip, opts)
        .await
}

/// Route trace diagnostic.
#[cfg(feature = "tool-route")]
#[tauri::command]
pub async fn gui_trace_route(
    state: State<'_, AppState>,
    target: String,
    port: Option<u16>,
    protocol: Option<String>,
    inbound_tag: Option<String>,
    context: Option<crate::models::gui_core::TraceRouteContext>,
) -> AppResult<serde_json::Value> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new()
        .trace_route(
            target,
            port.unwrap_or(80),
            protocol,
            inbound_tag,
            context,
            opts,
        )
        .await
}

/// Query recently completed connections.
#[tauri::command]
pub async fn gui_recent_connections(
    state: State<'_, AppState>,
    options: Option<GuiConnectionListOptions>,
) -> AppResult<GuiConnectionList> {
    crate::services::flow_observation::connect(state.inner())
        .await?
        .recent(options)
        .await
}

/// Query event sink delivery status.
#[tauri::command]
pub async fn gui_sinks(state: State<'_, AppState>) -> AppResult<serde_json::Value> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().sinks(opts).await
}

/// Query diagnostics overview.
#[tauri::command]
pub async fn gui_diagnostics(state: State<'_, AppState>) -> AppResult<serde_json::Value> {
    let opts = default_opts(state.inner());
    ZeroAdapter::new().diagnostics(opts).await
}

async fn ensure_core_ready(app_handle: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let adapter = ZeroAdapter::new();
    let opts = default_opts(state.inner());
    if matches!(adapter.readiness_health(opts).await, Ok(health) if health.healthy) {
        return Ok(());
    }

    let app_handle_start = app_handle.clone();
    let status = tauri::async_runtime::spawn_blocking(move || {
        let state = app_handle_start.state::<AppState>();
        core_process::start(app_handle_start.clone(), state)
    })
    .await
    .map_err(|error| AppError::internal(format!("core start thread panicked: {error}")))??;

    if status.state != CoreProcessState::Running {
        return Err(AppError::internal(
            "core process did not enter running state",
        ));
    }

    wait_for_core_ready(app_handle.state::<AppState>().inner()).await
}

async fn wait_for_core_ready(state: &AppState) -> AppResult<()> {
    let started = Instant::now();
    let mut last_error = None;
    let adapter = ZeroAdapter::new();

    while started.elapsed() < CORE_READY_WAIT_TIMEOUT {
        let opts = default_opts(state);
        match adapter.readiness_health(opts).await {
            Ok(health) if health.healthy => return Ok(()),
            Ok(_) => {
                return Err(AppError::internal(
                    "core readiness check reported unhealthy",
                ))
            }
            Err(error) => {
                last_error = Some(error);
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(CORE_READY_WAIT_INTERVAL);
                })
                .await;
            }
        }
    }

    Err(last_error.unwrap_or_else(|| AppError::internal("core readiness check timed out")))
}

/// Existing diagnostics sample the system network. The home indicator must
/// instead use the running managed listener and never retry on the host route.
#[tauri::command]
pub async fn gui_network_probe(
    state: State<'_, AppState>,
    managed_exit: Option<bool>,
) -> AppResult<crate::services::network_probe::NetworkProbeResult> {
    let capabilities = state.capabilities().clone();
    if managed_exit == Some(true) {
        let route = crate::services::proxy_config::managed_http_route(state.inner())?;
        return tauri::async_runtime::spawn_blocking(move || {
            crate::services::network_probe::probe_managed_exit(&capabilities, route)
        })
        .await
        .map_err(|e| AppError::internal(format!("exit probe task failed: {e}")))?;
    }
    let probe_urls = state.get_app_config()?.core.network_probe_urls;

    tauri::async_runtime::spawn_blocking(move || {
        crate::services::network_probe::probe_local_network(&capabilities, &probe_urls)
    })
    .await
    .map_err(|e| AppError::internal(format!("network probe task failed: {}", e)))?
}

/// Get the GUI / core log file paths and data directory.
#[tauri::command]
pub fn gui_log_paths() -> AppResult<GuiLogPaths> {
    let data_dir = crate::services::data_dir()?;
    let logs_dir = data_dir.join("logs");
    let log_file = logs_dir.join("gui.log.jsonl");
    let core_log_file = crate::services::core_config::managed_core_log_path()?;

    Ok(GuiLogPaths {
        data_dir: data_dir.to_string_lossy().to_string(),
        logs_dir: logs_dir.to_string_lossy().to_string(),
        log_file: log_file.to_string_lossy().to_string(),
        core_log_file: core_log_file.to_string_lossy().to_string(),
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiLogPaths {
    pub data_dir: String,
    pub logs_dir: String,
    pub log_file: String,
    pub core_log_file: String,
}

#[tauri::command]
pub async fn gui_debug_storage_summary() -> AppResult<diagnostic_storage::DebugStorageSummary> {
    tauri::async_runtime::spawn_blocking(diagnostic_storage::summary)
        .await
        .map_err(|error| AppError::internal(format!("debug storage worker failed: {error}")))?
}

#[tauri::command]
pub async fn gui_clear_debug_storage(
    app_handle: AppHandle,
) -> AppResult<diagnostic_storage::DebugStorageCleanupResult> {
    let state = app_handle.state::<AppState>();
    let cleanup_app = app_handle.clone();
    crate::services::native_operation::execute_async(
        state.inner(),
        "diagnostic.clear",
        "managed-storage",
        Duration::from_secs(60),
        async move {
            tauri::async_runtime::spawn_blocking(move || {
                let state = cleanup_app.state::<AppState>();
                diagnostic_storage::clear(state.inner())
            })
            .await
            .map_err(|error| AppError::internal(format!("debug cleanup worker failed: {error}")))?
        },
    )
    .await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiDiagnosticExport {
    pub directory: String,
    pub files: Vec<String>,
    pub created_at_unix_ms: u64,
}

/// Deliver only the immutable public projection that the user previewed.
/// Arbitrary stored messages, fields, payloads and files are never copied.
#[tauri::command]
pub async fn gui_export_diagnostics(
    app_handle: AppHandle,
    window: tauri::Window,
    state: State<'_, AppState>,
    plan_id: String,
) -> AppResult<GuiDiagnosticExport> {
    diagnostic_export::admit(window.label(), crate::mobile_host::snapshot().mobile)?;
    crate::services::native_operation::execute_async(
        state.inner(),
        "diagnostic.export",
        "sanitized-bundle",
        Duration::from_secs(60),
        async move {
            tauri::async_runtime::spawn_blocking(move || {
                let state = app_handle.state::<AppState>();
                diagnostic_export::export(state.inner(), &plan_id)
            })
            .await
            .map_err(|_| AppError::internal("诊断导出结果未确认，请检查原目标；原计划不会重放"))?
        },
    )
    .await
}

/// Release only an unsubmitted diagnostic preview; never undo a delivery.
#[tauri::command]
pub fn gui_discard_diagnostics(
    window: tauri::Window,
    state: State<'_, AppState>,
    plan_id: String,
) -> AppResult<()> {
    diagnostic_export::admit(window.label(), crate::mobile_host::snapshot().mobile)?;
    crate::services::diagnostics::discard(state.inner(), &plan_id)
}

#[cfg(test)]
mod dns_scope_tests {
    use super::*;
    use crate::models::app_config::AppConfig;
    use crate::models::dns_config::{
        ClientDnsConfig, ClientDnsDispatch, ClientDnsPolicy, ClientDnsServer,
    };
    use crate::models::proxy_config::ManagedSource;
    use crate::services::app_database::AppDatabase;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn starters_endpoint(use_as_default: bool) -> serde_json::Value {
        json!({
            "tag": "Starters",
            "enabled": true,
            "directions": { "inbound": false, "outbound": true },
            "protocol": {
                "type": "wireguard",
                "private_key": STANDARD.encode([7u8; 32]),
                "addresses": ["10.9.0.2/32"],
                "peers": [{
                    "public_key": STANDARD.encode([8u8; 32]),
                    "endpoint": "198.51.100.10:51820",
                    "allowed_ips": ["192.168.1.0/24"]
                }]
            },
            "dns": {
                "servers": ["192.168.1.180"],
                "search_domains": ["corp.internal"],
                "use_as_default": use_as_default
            }
        })
    }

    fn dog_sub_config(id: &str, managed: bool) -> ProxyConfig {
        ProxyConfig {
            preserve_rules: None,
            id: id.to_string(),
            name: id.to_string(),
            position: 0,
            content: Some(json!({
                "outbounds": [
                    { "tag": "direct", "protocol": { "type": "direct" } },
                    { "tag": "hk-1", "protocol": { "type": "socks5", "server": "1.2.3.4", "port": 1080 } }
                ],
                "outbound_groups": [
                    { "tag": "Proxy", "type": "selector", "outbounds": ["hk-1"] }
                ],
                "route": {
                    "rule_sets": [],
                    "rules": [],
                    "final": { "type": "route", "outbound": "Proxy" }
                },
                "runtime": {
                    "dns": {
                        "servers": {
                            "alidns": { "type": "udp", "host": "223.5.5.5", "port": 53 }
                        },
                        "default_server": "alidns",
                        "dispatch": [],
                        "answer": { "type": "real" }
                    }
                }
            })),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: managed.then(|| ManagedSource {
                plugin_id: "org.example.plugin".to_string(),
                provider_id: "provider-1".to_string(),
                remote_subscription_id: "m-1".to_string(),
                revision: None,
                source_name: Some("Plugin".to_string()),
                sealed: true,
            }),
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    #[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
    async fn check_policy_after_stop(wait_failed: bool) {
        use crate::runtime_host::{stop_managed_child_headless, Host};
        use crate::services::with_test_data_dir;

        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = dog_sub_config("a", false);
        row.content.as_mut().unwrap()["outbound_groups"][0]["type"] = json!("select");
        db.upsert_proxy_config(&mut row, None, true).unwrap();
        let socket = dir.path().join("policy.sock");
        let mut app = db.load_all().unwrap().app_config;
        app.core.socket = Some(socket.display().to_string());
        db.save_app_config(&app).unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let host = state.runtime_host();
        let before = state.get_active_proxy_config().unwrap().unwrap();
        let select = |scope| {
            select_policy_inner(
                &state,
                "Proxy".into(),
                "hk-1".into(),
                Some(scope),
                select_running_policy,
            )
        };
        let stop = || with_test_data_dir(dir.path(), || stop_managed_child_headless(&state, true));
        host.install_test_managed_http_proxy(socket.to_str().unwrap(), "test", "127.0.0.1", 0);
        let child = host.owned_endpoint().unwrap();
        let scope = state.client_core_snapshot().scope;
        if wait_failed {
            with_test_data_dir(dir.path(), || Host::fail_test_stop_wait(&state));
            assert_eq!(host.owned_endpoint().unwrap(), child);
            assert_eq!(
                host.process_status().unwrap().state,
                CoreProcessState::Failed
            );
        } else {
            let marker = dir.path().join("system-proxy-guard.json");
            std::fs::write(&marker, b"{").unwrap();
            assert!(stop().is_err());
            std::fs::remove_file(marker).unwrap();
            assert!(host.owned_endpoint().is_none());
            assert_eq!(
                host.process_status().unwrap().state,
                CoreProcessState::Exited
            );
        }
        assert_eq!(scope, state.client_core_snapshot().scope);
        let result = select(scope).await;
        let memory = state.get_active_proxy_config().unwrap().unwrap();
        let reopen = || {
            AppState::open_in_dir(dir.path())
                .unwrap()
                .get_active_proxy_config()
                .unwrap()
                .unwrap()
        };
        let saved = reopen();
        if wait_failed {
            assert_eq!(host.owned_endpoint().unwrap(), child);
        }
        assert_eq!(stop().unwrap().state, CoreProcessState::Exited);
        assert!(host.owned_endpoint().is_none());
        assert_eq!(
            (
                result.map(|r| r.accepted).map_err(|e| e.code),
                memory.revision,
                saved.revision,
                saved.selections.len()
            ),
            (Err("conflict"), before.revision, before.revision, 0)
        );
        assert!(memory == before && saved == before);
        let accepted = select(state.client_core_snapshot().scope).await.unwrap();
        assert!(accepted.accepted);
        assert_eq!(accepted.selected.as_deref(), Some("hk-1"));
        let saved = reopen();
        assert_eq!(saved.revision, before.revision + 1);
        assert_eq!(saved.selections["Proxy"], "hk-1");
        assert!(state.get_active_proxy_config().unwrap().unwrap() == saved);
    }

    #[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
    #[tokio::test]
    async fn policy_stop_wait_failed_with_live_child() {
        check_policy_after_stop(true).await;
    }

    #[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
    #[tokio::test]
    async fn policy_stop_cleanup_failed_after_reap() {
        check_policy_after_stop(false).await;
    }

    #[tokio::test]
    async fn policy_saved_without_reload_rejects_removed_member() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = dog_sub_config("current", false);
        row.content.as_mut().unwrap()["outbound_groups"][0]["type"] = json!("select");
        db.upsert_proxy_config(&mut row, None, true).unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let old = state.client_core_snapshot().scope;
        db.update_proxy_config_tx(&row.id, |config| {
            config.content.as_mut().unwrap()["outbound_groups"][0]["outbounds"] = json!(["direct"]);
            Ok(true)
        })
        .unwrap();
        state.sync_memory_from_db().unwrap();
        let saved = state.get_active_proxy_config().unwrap().unwrap();
        let scope = state.client_core_snapshot().scope;
        assert_eq!(old.profile_id, scope.profile_id);
        assert_ne!(old.config_revision, scope.config_revision);
        let mut writes = 0;
        let result = select_policy_inner(
            &state,
            "Proxy".into(),
            "hk-1".into(),
            Some(scope),
            async |_, _, policy_tag, target_tag| {
                writes += 1;
                Ok(Some(GuiPolicySelectionResult {
                    policy_tag,
                    selected: Some(target_tag.clone()),
                    target_tag,
                    accepted: true,
                    message: None,
                }))
            },
        )
        .await;
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        let after = reopened.get_active_proxy_config().unwrap().unwrap();
        assert_eq!(
            (
                writes,
                result.is_ok(),
                after.revision,
                after.selections.len()
            ),
            (0, false, saved.revision, 0)
        );
    }

    #[tokio::test]
    #[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
    async fn policy_live_readback_fences_saved_refresh_and_old_instance() {
        use crate::kernel::{connection, protocol};
        use crate::services::policy_screen;
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::sync::{Arc, Mutex};

        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let socket = dir.path().join("policy.sock");
        let mut app = db.load_all().unwrap().app_config;
        app.core.socket = Some(socket.to_string_lossy().into_owned());
        db.save_app_config(&app).unwrap();
        let mut row = dog_sub_config("current", false);
        row.subscription = Some(
            serde_json::from_value(json!({
                "url":"https://example.invalid/sub"
            }))
            .unwrap(),
        );
        row.content.as_mut().unwrap()["outbound_groups"][0]["outbounds"] =
            json!(["hk-1", "direct"]);
        db.upsert_proxy_config(&mut row, None, true).unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let endpoint = protocol::endpoint_from_options(Some(&default_opts(&state))).unwrap();
        let listener = UnixListener::bind(socket).unwrap();
        let live = Arc::new(Mutex::new((json!(["hk-1", "direct"]), 0)));
        let peer = live.clone();
        let worker =
            std::thread::spawn(move || {
                let (mut writer, _) = listener.accept().unwrap();
                writer
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                for line in BufReader::new(writer.try_clone().unwrap()).lines() {
                    let Ok(line) = line else { break };
                    let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                    let mut runtime = peer.lock().unwrap();
                    let result = match request["type"].as_str().unwrap() {
                        "subscribe" => json!("subscribed"),
                        "query" if request["request"].get("runtime").is_some() => json!({
                            "runtime":{"core_instance_id":"fixture"}
                        }),
                        "query" if request["request"].get("policies").is_some() => json!({
                            "policies":[{"tag":"Proxy", "kind":"selector", "outbounds":runtime.0,
                                "url_test_members":[{"tag":"hk-1","alive":false,"latency_ms":73,
                                    "last_checked_unix_ms":crate::services::common::now_unix_ms(),
                                    "last_error":"timeout"}]}]
                        }),
                        "command" if request["method"] == "policies.select" => {
                            runtime.1 += 1;
                            json!({"accepted":true,"selected":request["params"]["target_tag"]})
                        }
                        _ => panic!("unexpected policy operation"),
                    };
                    writeln!(writer, "{}", json!({
                    "api_id":zero_api::API_ID, "id":request["id"], "ok":true, "result":result
                })).unwrap();
                }
            });
        let reopen = || {
            AppState::open_in_dir(dir.path())
                .unwrap()
                .get_active_proxy_config()
                .unwrap()
                .unwrap()
        };
        let select = |scope, target: &str| {
            select_policy_inner(
                &state,
                "Proxy".into(),
                target.to_owned(),
                Some(scope),
                select_live_policy,
            )
        };
        let native = serde_json::from_value(json!({
            "proxyRunning":true,"profileId":row.id,"coreInstanceId":"fixture","configRevision":"9"
        }))
        .unwrap();
        let scope = state.client_core_snapshot().scope;
        let bound = || policy_screen::native_observation_since(&state, &scope, &native).is_some();
        assert!(!bound());
        state.bind_observation(&row, "fixture", Some("8"), false);
        assert!(!bound());
        state.bind_observation(&row, "fixture", Some("9"), false);
        assert!(bound());
        state.bind_observation(&row, "fixture", None, true);
        assert!(state.observation_since(&scope, "fixture", None).is_none());
        state.client_core_instance_started();
        tokio::time::sleep(Duration::from_millis(2)).await;
        let initial = policy_screen::snapshot(&state).await.unwrap();
        assert_eq!(initial[0].outbounds[0].delay_ms, Some(73));
        let original = initial[0].scope.clone().unwrap();
        let generation = state.get_app_config().unwrap().selection_generation;
        // The peer still runs A. Neither a port nor a protocol edit changes membership.
        // With the reload toggle removed, a save-only refresh passes no apply trigger.
        for protocol in ["socks5", "http"] {
            let (saved, outcome) = runtime_apply::apply_subscription_refresh(
                &state,
                &reopen(),
                generation,
                None,
                None,
                |row| {
                    let params = &mut row.content.as_mut().unwrap()["outbounds"][1]["protocol"];
                    params["port"] = json!(1081);
                    params["type"] = json!(protocol);
                    Ok(true)
                },
                || panic!("save-only refresh must not apply"),
            )
            .await
            .unwrap();
            assert!(outcome.is_none() && reopen() == saved);
            let groups = policy_screen::snapshot(&state).await.unwrap();
            let scope = groups[0].scope.clone().unwrap();
            assert_ne!(scope.config_revision, original.config_revision);
            let member = &groups[0].outbounds[0];
            let at = crate::services::common::now_unix_ms();
            let mut event = crate::models::gui_core::GuiPolicyProbeCompletedEvent {
                policy_tag: groups[0].name.clone(),
                members: initial[0].outbounds.clone(),
                selected: None,
                trigger: Some("scheduled".into()),
                operation_id: None,
                url: None,
                started_at_unix_ms: Some(at),
                completed_at_unix_ms: Some(at),
                duration_ms: Some(1),
            };
            use crate::services::probe::record_policy_history;
            assert!(record_policy_history(&state, Some("fixture"), &event).is_none());
            #[cfg(feature = "tool-node-probe")]
            for kind in [ProbeJobKind::Outbound, ProbeJobKind::ManualPolicy] {
                assert_eq!(
                    probe_requires_offline_session(&state, &scope, kind)
                        .await
                        .unwrap_err()
                        .code,
                    "conflict"
                );
            }
            let restored = AppState::open_in_dir(dir.path()).unwrap();
            restored.restore_client_probe_observations(
                crate::services::probe_history::load_from_dir(dir.path()).unwrap(),
            );
            assert_eq!(
                restored.client_probe_observations_for_config(&scope).len(),
                0
            );
            assert!(
                member.alive.is_none()
                    && member.delay_ms.is_none()
                    && member.last_error.is_none()
                    && member.last_checked_unix_ms.is_none()
                    && member.failure_kind.is_none()
            );
            assert!(select(scope.clone(), "hk-1").await.unwrap().accepted);
            let selected = reopen();
            assert!(selected.content == saved.content);
            assert_eq!(selected.revision, saved.revision + 1);
            assert_eq!(selected.selections["Proxy"], "hk-1");
            assert_eq!(state.client_core_snapshot().scope, scope);
            let mut composed = selected.content.clone().unwrap();
            crate::configuration::compose::apply_selections(&mut composed, &selected.selections)
                .unwrap();
            assert!(composed["outbound_groups"][0]["selected"] == "hk-1");
            if protocol == "http" {
                // Confirm the new candidate on the same instance. Late A is still rejected.
                state.bind_observation(&selected, "fixture", None, false);
                assert!(record_policy_history(&state, Some("fixture"), &event).is_none());
                #[cfg(feature = "tool-node-probe")]
                assert!(
                    !probe_requires_offline_session(&state, &scope, ProbeJobKind::Outbound)
                        .await
                        .unwrap()
                );
                tokio::time::sleep(Duration::from_millis(2)).await;
                let fresh = crate::services::common::now_unix_ms();
                event.started_at_unix_ms = Some(fresh);
                event.completed_at_unix_ms = Some(fresh);
                event.members = policy_screen::snapshot(&state).await.unwrap()[0]
                    .outbounds
                    .clone();
                assert_eq!(event.members[0].alive, Some(false));
                assert!(record_policy_history(&state, None, &event).is_none());
                assert!(record_policy_history(&state, Some("old"), &event).is_none());
                assert!(record_policy_history(&state, Some("fixture"), &event).is_some());
                assert_eq!(state.client_probe_observations_for_config(&scope).len(), 2);
            }
        }
        assert_eq!(live.lock().unwrap().1, 2);
        live.lock().unwrap().1 = 0;
        for (kind, members, target) in [
            ("url_test", json!(["hk-1", "direct"]), "hk-1"),
            ("selector", json!(["direct"]), "hk-1"),
            ("selector", json!(["direct", "hk-1"]), "direct"),
        ] {
            // Save-only changes pass no apply trigger; the peer still reports A.
            let (saved, outcome) = runtime_apply::apply_subscription_refresh(
                &state,
                &reopen(),
                generation,
                None,
                None,
                |row| {
                    let group = &mut row.content.as_mut().unwrap()["outbound_groups"][0];
                    group["type"] = json!(kind);
                    group["outbounds"] = members;
                    Ok(true)
                },
                || panic!("save-only refresh must not apply"),
            )
            .await
            .unwrap();
            assert!(outcome.is_none());
            let scope = state.client_core_snapshot().scope;
            assert_ne!(scope.config_revision, original.config_revision);
            assert_eq!(
                policy_screen::snapshot(&state).await.unwrap_err().code,
                "conflict"
            );
            assert!(select(scope, target).await.is_err());
            assert_eq!(live.lock().unwrap().1, 0);
            assert!(state.get_active_proxy_config().unwrap().unwrap() == saved);
            assert!(reopen() == saved);
        }
        // The peer now reports the applied replacement, without restarting.
        live.lock().unwrap().0 = json!(["direct", "hk-1"]);
        let before = reopen();
        let scope = policy_screen::snapshot(&state).await.unwrap()[0]
            .scope
            .clone()
            .unwrap();
        assert_eq!(scope.core_instance_id, original.core_instance_id);
        for (writes, target) in [(1, "direct"), (2, "hk-1")] {
            let fresh = policy_screen::snapshot(&state).await.unwrap();
            assert_eq!(fresh[0].scope.as_ref(), Some(&scope));
            assert!(select(scope.clone(), target).await.unwrap().accepted);
            assert_eq!(live.lock().unwrap().1, writes);
            let saved = reopen();
            assert_eq!(saved.revision, before.revision + writes);
            assert_eq!(saved.selections["Proxy"], target);
            assert_eq!(state.client_core_snapshot().scope, scope);
        }
        let selected = reopen();
        state.client_core_instance_started();
        assert!(select(scope, "direct").await.is_err());
        assert_eq!(live.lock().unwrap().1, 2);
        assert!(reopen() == selected);
        connection::reset_endpoint(&endpoint);
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn policy_scope_required_before_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = dog_sub_config("a", false);
        db.upsert_proxy_config(&mut row, None, true).unwrap();
        let original = AppState::open_in_dir(dir.path())
            .unwrap()
            .client_core_snapshot()
            .scope;
        let mut next = dog_sub_config("b", false);
        db.upsert_proxy_config(&mut next, None, true).unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let mut calls = 0;
        for expected in [Some(original), None] {
            let result = select_policy_inner(
                &state,
                "Proxy".into(),
                "hk-1".into(),
                expected,
                async |_, _, policy_tag, target_tag| {
                    calls += 1;
                    Ok(Some(GuiPolicySelectionResult {
                        policy_tag,
                        target_tag,
                        accepted: true,
                        selected: Some("hk-1".into()),
                        message: None,
                    }))
                },
            )
            .await;
            assert!(result.is_err());
        }
        assert_eq!(calls, 0);
        assert!(state
            .get_active_proxy_config()
            .unwrap()
            .unwrap()
            .selections
            .is_empty());
    }

    #[tokio::test]
    async fn policy_receipt_requires_exact_target_and_redacts_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = dog_sub_config("a", false);
        db.upsert_proxy_config(&mut row, None, true).unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        for (accepted, selected) in [(false, None), (true, None), (true, Some("other"))] {
            let result = select_policy_inner(
                &state,
                "Proxy".into(),
                "hk-1".into(),
                Some(state.client_core_snapshot().scope),
                async |_, _, policy_tag, target_tag| {
                    Ok(Some(GuiPolicySelectionResult {
                        policy_tag,
                        target_tag,
                        accepted,
                        selected: selected.map(String::from),
                        message: Some("synthetic-marker".into()),
                    }))
                },
            )
            .await;
            assert!(!serde_json::to_string(&result)
                .unwrap()
                .contains("synthetic-marker"));
            if accepted {
                assert!(result.is_err());
            } else {
                assert!(!result.unwrap().accepted);
            }
            assert!(state
                .get_active_proxy_config()
                .unwrap()
                .unwrap()
                .selections
                .is_empty());
        }
    }

    #[tokio::test]
    async fn policy_dispatch_racing_reservation_or_switch_is_unconfirmed() {
        for reserve in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let db = AppDatabase::open_in(dir.path()).unwrap();
            let mut row = dog_sub_config("a", false);
            db.upsert_proxy_config(&mut row, None, true).unwrap();
            let mut next = dog_sub_config("b", false);
            db.upsert_proxy_config(&mut next, None, false).unwrap();
            let state = AppState::open_in_dir(dir.path()).unwrap();
            let mut dispatched = 0;
            let result = select_policy_inner(
                &state,
                "Proxy".into(),
                "hk-1".into(),
                Some(state.client_core_snapshot().scope),
                async |_, _, policy_tag, target_tag| {
                    dispatched += 1;
                    if reserve {
                        db.compare_exchange_pending_activation(
                            None,
                            Some(crate::models::app_config::PendingProxyConfigActivation {
                                target_id: next.id.clone(),
                                target_revision: next.revision,
                                started_at_unix_ms: 1,
                            }),
                        )
                        .unwrap();
                    } else {
                        db.set_active_proxy_config(Some(&next.id)).unwrap();
                    }
                    Ok(Some(GuiPolicySelectionResult {
                        policy_tag,
                        target_tag,
                        accepted: true,
                        selected: Some("hk-1".into()),
                        message: None,
                    }))
                },
            )
            .await;
            assert_eq!(dispatched, 1);
            assert!(result.is_err());
            let reopened = AppDatabase::open_in(dir.path())
                .unwrap()
                .load_all()
                .unwrap();
            assert!(reopened
                .proxy_configs
                .iter()
                .all(|p| p.selections.is_empty()));
            assert_eq!(
                reopened
                    .app_config
                    .pending_proxy_config_activation
                    .is_some(),
                reserve
            );
            assert_eq!(result.unwrap_err().code, "policy_selection_unknown");
        }
    }

    #[tokio::test]
    async fn policy_dispatch_requires_admission_even_with_matching_scope() {
        for (refresh, switch, stale_mirror) in [
            (false, false, false),
            (true, false, true),
            (true, false, false),
            (false, true, true),
        ] {
            let pending = refresh || switch;
            let dir = tempfile::tempdir().unwrap();
            let db = AppDatabase::open_in(dir.path()).unwrap();
            let mut row = dog_sub_config("current", false);
            row.subscription = Some(
                serde_json::from_value(json!({
                    "url": "https://example.invalid/sub"
                }))
                .unwrap(),
            );
            db.upsert_proxy_config(&mut row, None, true).unwrap();
            let state = AppState::open_in_dir(dir.path()).unwrap();
            let generation = state.get_app_config().unwrap().selection_generation;
            if switch {
                db.compare_exchange_pending_activation(
                    None,
                    Some(crate::models::app_config::PendingProxyConfigActivation {
                        target_id: row.id.clone(),
                        target_revision: row.revision,
                        started_at_unix_ms: 1,
                    }),
                )
                .unwrap();
            }
            if refresh {
                db.update_proxy_config_tx(&row.id, |config| {
                    config.subscription.as_mut().unwrap().pending_apply =
                        Some(crate::models::proxy_config::SubscriptionApplyPending {
                            candidate_revision: config.revision + 2,
                            started_at_unix_ms: 1,
                        });
                    Ok(true)
                })
                .unwrap();
                if !stale_mirror {
                    state.sync_memory_from_db().unwrap();
                }
            }
            let scope = state.client_core_snapshot().scope;
            let mut writes = 0;
            let result = select_policy_inner(
                &state,
                "Proxy".into(),
                "hk-1".into(),
                Some(scope.clone()),
                async |_, _, policy_tag, target_tag| {
                    writes += 1;
                    Ok(Some(GuiPolicySelectionResult {
                        policy_tag,
                        target_tag,
                        accepted: true,
                        selected: Some("hk-1".into()),
                        message: None,
                    }))
                },
            )
            .await;
            assert_eq!(writes, usize::from(!pending));
            assert_eq!(result.is_ok(), !pending);
            assert_eq!(state.client_core_snapshot().scope, scope);
            let reopened = AppState::open_in_dir(dir.path()).unwrap();
            assert_eq!(
                reopened.get_app_config().unwrap().selection_generation,
                generation
            );
            let saved = reopened.get_active_proxy_config().unwrap().unwrap();
            assert_eq!(saved.selections.contains_key("Proxy"), !pending);
            assert_eq!(saved.subscription.unwrap().pending_apply.is_some(), refresh);
            assert_eq!(
                reopened
                    .get_app_config()
                    .unwrap()
                    .pending_proxy_config_activation
                    .is_some(),
                switch
            );
        }
    }

    #[tokio::test]
    async fn dns_write_replies_do_not_export_rule_history_or_error_details() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut row = dog_sub_config("current", false);
        use crate::services::rule_artifact;
        let marker = "TEST_ONLY_HISTORY";
        let zrs = rule_artifact::compile_rule_payload(
            b"payload:\n  - DOMAIN-SUFFIX,example.invalid\n",
            "clash-classical-yaml",
            "unused",
        )
        .unwrap();
        let meta = rule_artifact::store_verified_zrs(&db, &Default::default(), &zrs).unwrap();
        row.rule_sets.push(
            serde_json::from_value(json!({
                "name":"unused", "tag":"unused", "source":{"kind":"local"}, "lastError":marker,
                "artifactSha256": meta.sha256
            }))
            .unwrap(),
        );
        row.subscription = Some(
            serde_json::from_value(json!({
                "url":"https://example.invalid/sub", "lastError":marker,
                "lastErrorReason":"subscription_download"
            }))
            .unwrap(),
        );
        db.upsert_proxy_config(&mut row, None, false).unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let first = set_proxy_dns_preference_inner(
            &state,
            SetProxyDnsPreferenceInput {
                config_id: row.id.clone(),
                expected_revision: row.revision,
                preference: crate::models::proxy_config::ProxyDnsPreference::UseClient,
            },
        )
        .await
        .unwrap();
        let second = save_proxy_dns_inner(
            &state,
            SaveProxyDnsInput {
                config_id: row.id.clone(),
                expected_revision: first.0.revision,
                dns: None,
                dns_preference: None,
            },
        )
        .await
        .unwrap();
        let error = save_proxy_dns_inner(
            &state,
            SaveProxyDnsInput {
                config_id: marker.into(),
                expected_revision: 1,
                dns: None,
                dns_preference: None,
            },
        )
        .await
        .unwrap_err();
        let persisted = state.get_proxy_config(&row.id).unwrap().unwrap();
        assert!(persisted.rule_sets[0].last_error.as_deref() == Some(marker));
        let sub = persisted.subscription.unwrap();
        assert!(sub.last_error.as_deref() == Some(marker));
        for reply in [&first, &second] {
            let projected = reply.0.subscription.as_ref().unwrap();
            assert_eq!(projected.last_error_reason, sub.last_error_reason);
            assert_eq!(projected.url, sub.url);
            assert!(projected.last_error.is_some());
            assert!(reply.0.rule_sets[0].last_error.is_some());
        }
        let leaks = [
            serde_json::to_string(&first).unwrap(),
            serde_json::to_string(&second).unwrap(),
            serde_json::to_string(&error).unwrap(),
        ]
        .iter()
        .filter(|reply| reply.contains(marker))
        .count();
        assert_eq!(leaks, 0);
    }

    #[test]
    fn dns_rollback_requires_definite_failure_and_the_saved_revision() {
        use crate::models::proxy_config::ProxyDnsPreference;
        for (status, conflict) in [
            (ApplyStatus::Failed, false),
            (ApplyStatus::Failed, true),
            (ApplyStatus::Unknown, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let db = AppDatabase::open_in(dir.path()).unwrap();
            let mut previous = dog_sub_config("current", false);
            db.upsert_proxy_config(&mut previous, None, true).unwrap();
            let mut saved = previous.clone();
            saved.dns_preference = ProxyDnsPreference::UseClient;
            db.upsert_proxy_config(&mut saved, Some(previous.revision), false)
                .unwrap();
            let state = AppState::open_in_dir(dir.path()).unwrap();
            if conflict {
                let mut newer = saved.clone();
                newer.dns_preference = ProxyDnsPreference::UseProfile;
                db.upsert_proxy_config(&mut newer, Some(saved.revision), false)
                    .unwrap();
            }
            let receipt = ApplyOutcome {
                status,
                trigger: runtime_apply::ApplyTrigger::ConfigEdited,
                profile_id: Some(saved.id.clone()),
                core_instance_id: None,
                config_revision: None,
                message: Some("TEST_ONLY_REASON".into()),
            };
            let reply =
                finish_dns_write(&state, previous.clone(), saved.clone(), Ok(Some(receipt)));
            let reopened = AppState::open_in_dir(dir.path()).unwrap();
            let current = reopened.get_active_proxy_config().unwrap().unwrap();
            if conflict {
                assert_eq!(reply.unwrap_err().code, "config_apply_uncertain");
                assert_eq!(current.dns_preference, ProxyDnsPreference::UseProfile);
                continue;
            }
            let (row, outcome) = reply.unwrap();
            let outcome = outcome.unwrap();
            assert_eq!(outcome.status, status);
            assert!(!outcome.message.unwrap().contains("TEST_ONLY_REASON"));
            let rollback = status == ApplyStatus::Failed;
            assert_eq!(current.revision, saved.revision + u64::from(rollback));
            assert_eq!(row.revision, current.revision);
            assert_eq!(
                current.dns_preference,
                if rollback {
                    previous.dns_preference
                } else {
                    saved.dns_preference
                }
            );
        }
    }

    #[tokio::test]
    async fn save_proxy_dns_writes_only_target_config_enforces_revision_preserves_tun_hijack_and_restores_inherit(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut dog = dog_sub_config("dog-sub", false);
        let mut managed = dog_sub_config("sealed-sub", true);
        db.upsert_proxy_config(&mut dog, None, false).unwrap();
        db.upsert_proxy_config(&mut managed, None, false).unwrap();

        let mut app = AppConfig::default();
        app.active_proxy_config_id = Some("dog-sub".to_string());
        app.system_proxy.tun.dns_hijack = true;
        app.user_endpoints = vec![starters_endpoint(false)];
        db.save_app_config(&app).unwrap();
        drop(db);

        let state = AppState::open_in_dir(dir.path()).unwrap();

        // Managed read-only config must be rejected
        let managed_err = save_proxy_dns_inner(
            &state,
            SaveProxyDnsInput {
                config_id: "sealed-sub".to_string(),
                expected_revision: 1,
                dns: None,
                dns_preference: None,
            },
        )
        .await;
        assert!(managed_err.is_err());

        // Stale revision must be rejected
        let stale_err = save_proxy_dns_inner(
            &state,
            SaveProxyDnsInput {
                config_id: "dog-sub".to_string(),
                expected_revision: 99,
                dns: None,
                dns_preference: None,
            },
        )
        .await;
        assert!(stale_err.is_err());

        // Save internal split DNS directly onto dog-sub: corp.internal -> Starters -> 192.168.1.180:53, external -> alidns
        let mut servers = BTreeMap::new();
        servers.insert(
            "alidns".to_string(),
            ClientDnsServer::Udp {
                host: "223.5.5.5".to_string(),
                port: 53,
                bootstrap: Vec::new(),
                detour: None,
                extra: BTreeMap::new(),
            },
        );
        servers.insert(
            "office".to_string(),
            ClientDnsServer::Udp {
                host: "192.168.1.180".to_string(),
                port: 53,
                bootstrap: Vec::new(),
                detour: Some("Starters".to_string()),
                extra: BTreeMap::new(),
            },
        );
        let custom_dns = ClientDnsConfig {
            servers,
            default_server: "alidns".to_string(),
            dispatch: vec![ClientDnsDispatch {
                condition: json!({ "type": "domain", "values": ["corp.internal"] }),
                server: "office".to_string(),
                extra: BTreeMap::new(),
            }],
            cache: None,
            reverse_mapping: None,
            answer: Default::default(),
            policy: Some(ClientDnsPolicy {
                timeout_ms: None,
                server_timeout_ms: None,
                fallback_servers: None,
                node_server: Some("alidns".to_string()),
                node_fallback_servers: None,
                direct_server: None,
                direct_fallback_servers: None,
                reject_address_cidrs: None,
                address_family: None,
                extra: BTreeMap::new(),
            }),
            extra: BTreeMap::new(),
        };

        let (updated, _) = save_proxy_dns_inner(
            &state,
            SaveProxyDnsInput {
                config_id: "dog-sub".to_string(),
                expected_revision: 1,
                dns: Some(custom_dns.clone()),
                dns_preference: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(updated.revision, 2);
        // Global TUN hijack & AppConfig.dns untouched
        let after_app = state.get_app_config().unwrap();
        assert!(after_app.system_proxy.tun.dns_hijack);
        assert_ne!(after_app.dns.default_server, "alidns");

        // Inspect effective preview in proxy scope
        let preview = inspect_dns_effective_inner(
            &state,
            GuiDnsSettingsInput {
                disabled: None,
                expected_digest: None,
                config: custom_dns,
                dns_hijack: None,
                config_id: Some("dog-sub".to_string()),
                scope: Some("proxy".to_string()),
                restore_inherit: Some(false),
                dns_customized: None,
                dns_preference: None,
            },
            dir.path(),
        )
        .unwrap();
        assert_eq!(preview["baseDnsOwner"], "proxy_config");
        assert_eq!(preview["effectiveDefaultServer"], "alidns");
        assert_eq!(preview["effectiveNodeServer"], "alidns");
        assert_eq!(
            preview["effectiveConfig"]["runtime"]["dns"]["dispatch"][0]["server"],
            "office"
        );
        assert_eq!(
            preview["effectiveConfig"]["runtime"]["dns"]["servers"]["office"]["detour"],
            "Starters"
        );

        // Restore inheritance removes runtime.dns from dog-sub and inherits AppConfig.dns
        let (restored, _) = save_proxy_dns_inner(
            &state,
            SaveProxyDnsInput {
                config_id: "dog-sub".to_string(),
                expected_revision: 2,
                dns: None,
                dns_preference: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(restored.revision, 3);
        assert!(restored
            .content
            .as_ref()
            .unwrap()
            .pointer("/runtime/dns")
            .is_none());
        assert_eq!(
            restored.dns_preference,
            crate::models::proxy_config::ProxyDnsPreference::UseClient
        );
    }

    #[tokio::test]
    async fn dns_preference_persists_across_restart_managed_refresh_and_profile_switches() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let mut sub_a = dog_sub_config("sub-a", false);
        let mut sub_b = dog_sub_config("sub-b", false);
        let mut sealed = dog_sub_config("sealed-sub", true);
        db.upsert_proxy_config(&mut sub_a, None, false).unwrap();
        db.upsert_proxy_config(&mut sub_b, None, false).unwrap();
        db.upsert_proxy_config(&mut sealed, None, false).unwrap();

        let mut app = AppConfig::default();
        app.active_proxy_config_id = Some("sub-a".to_string());
        app.dns_customized = true;
        db.save_app_config(&app).unwrap();
        drop(db);

        let state = AppState::open_in_dir(dir.path()).unwrap();

        // 1. P1 client customized DNS overrides sub-a's AliDNS in `auto` mode.
        let preview_a = inspect_dns_effective_inner(
            &state,
            GuiDnsSettingsInput {
                disabled: None,
                expected_digest: None,
                config: app.dns.clone(),
                dns_hijack: None,
                config_id: Some("sub-a".to_string()),
                scope: Some("client".to_string()),
                restore_inherit: Some(false),
                dns_customized: Some(true),
                dns_preference: None,
            },
            dir.path(),
        )
        .unwrap();
        assert_eq!(preview_a["effectiveDnsSource"], "client_override");
        assert_eq!(preview_a["effectiveDefaultServer"], "cloudflare");

        // 2. Explicitly choose `use-profile` on sub-a -> AliDNS takes effect on sub-a,
        //    while sub-b (still `auto`) continues using P1 client DNS.
        let (updated_a, _) = set_proxy_dns_preference_inner(
            &state,
            SetProxyDnsPreferenceInput {
                config_id: "sub-a".to_string(),
                expected_revision: 1,
                preference: crate::models::proxy_config::ProxyDnsPreference::UseProfile,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            updated_a.dns_preference,
            crate::models::proxy_config::ProxyDnsPreference::UseProfile
        );

        let preview_a_profile = inspect_dns_effective_inner(
            &state,
            GuiDnsSettingsInput {
                disabled: None,
                expected_digest: None,
                config: app.dns.clone(),
                dns_hijack: None,
                config_id: Some("sub-a".to_string()),
                scope: Some("client".to_string()),
                restore_inherit: Some(false),
                dns_customized: Some(true),
                dns_preference: None,
            },
            dir.path(),
        )
        .unwrap();
        assert_eq!(preview_a_profile["effectiveDnsSource"], "profile_forced");
        assert_eq!(preview_a_profile["effectiveDefaultServer"], "alidns");

        let preview_b = inspect_dns_effective_inner(
            &state,
            GuiDnsSettingsInput {
                disabled: None,
                expected_digest: None,
                config: app.dns.clone(),
                dns_hijack: None,
                config_id: Some("sub-b".to_string()),
                scope: Some("client".to_string()),
                restore_inherit: Some(false),
                dns_customized: Some(true),
                dns_preference: None,
            },
            dir.path(),
        )
        .unwrap();
        assert_eq!(preview_b["effectiveDnsSource"], "client_override");
        assert_eq!(preview_b["effectiveDefaultServer"], "cloudflare");

        // 3. Sealed/plugin-managed config can also persist `use-client` without mutating content.
        let (updated_sealed, _) = set_proxy_dns_preference_inner(
            &state,
            SetProxyDnsPreferenceInput {
                config_id: "sealed-sub".to_string(),
                expected_revision: 1,
                preference: crate::models::proxy_config::ProxyDnsPreference::UseClient,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            updated_sealed.dns_preference,
            crate::models::proxy_config::ProxyDnsPreference::UseClient
        );
        assert!(updated_sealed.content.is_none()); // Redacted for UI

        // 4. Simulate subscription content replacement (like sync_subscription) and app restart:
        //    `dns_preference` survives content replacement and restart.
        state
            .db()
            .update_proxy_config_tx("sealed-sub", |cfg| {
                cfg.content = Some(json!({
                    "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                    "route": { "rule_sets": [], "rules": [], "final": { "type": "direct" } },
                    "runtime": {
                        "dns": {
                            "servers": { "alidns": { "type": "udp", "host": "223.5.5.5", "port": 53 } },
                            "default_server": "alidns",
                            "dispatch": [],
                            "answer": { "type": "real" }
                        }
                    }
                }));
                Ok(true)
            })
            .unwrap();
        drop(state);

        let restarted = AppState::open_in_dir(dir.path()).unwrap();
        let reloaded_sealed = restarted.get_proxy_config("sealed-sub").unwrap().unwrap();
        assert_eq!(
            reloaded_sealed.dns_preference,
            crate::models::proxy_config::ProxyDnsPreference::UseClient
        );
        let mut default_app = AppConfig::default();
        assert!(!default_app.dns_customized);
        let bundle = crate::configuration::compose::build_runtime_config(
            &default_app,
            &reloaded_sealed,
            dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(
            bundle
                .kernel_config
                .pointer("/runtime/dns/default_server")
                .and_then(serde_json::Value::as_str),
            Some("cloudflare")
        );
        default_app.dns_customized = true;
        let reloaded_a = restarted.get_proxy_config("sub-a").unwrap().unwrap();
        assert_eq!(
            reloaded_a.dns_preference,
            crate::models::proxy_config::ProxyDnsPreference::UseProfile
        );
    }
}
