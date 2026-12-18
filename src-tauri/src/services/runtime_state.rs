//! Single-owner Rust host projection of live runtime/control-plane state.
//!
//! Instead of letting the WebView run multiple independent polling timers and
//! fan-out `statusTick` cascades across 6–9 separate Tauri commands, the Rust
//! host owns one coalesced collector that merges:
//! - managed Zero process state + a single `readiness_health` probe
//! - OS system proxy status and ownership guard
//! - active profile static skeleton (`config_nodes`, `config_policy_groups`, `proxy_mode`)
//! - Zero TUN status, policy groups (with client probe overlays), and cached capabilities
//!
//! Every update increments a monotonic host-local `seq`, directly syncs the
//! desktop system tray in Rust, and broadcasts a single `runtime:state` event
//! to the UI. No kernel protocol changes are required.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Listener, Manager};
use tokio::sync::Notify;

use crate::errors::{AppError, AppResult};
use crate::models::core_process::CoreProcessState;
use crate::models::gui_core::{
    ConfigProxyNode, GuiConnectionStatus, GuiCoreOverview, GuiPolicyGroup, GuiProxyModeStatus,
    GuiTrafficStats, GuiZeroCapabilities,
};
use crate::models::zero_runtime::GuiTunStatus;
use crate::services::{common, core_config, gui_connection, policy_screen, proxy_mode};
use crate::state::app_state::AppState;

pub const RUNTIME_STATE_EVENT: &str = "runtime:state";

const SUBSCRIBED_PROXY_RECONCILE_INTERVAL: Duration = Duration::from_secs(10);
const SUBSCRIBED_FULL_RECONCILE_INTERVAL: Duration = Duration::from_secs(30);
const DEGRADED_RECONCILE_INTERVAL: Duration = Duration::from_secs(5);
const BURST_COALESCE_WINDOW: Duration = Duration::from_millis(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RefreshScope {
    ConnectionOnly,
    Full,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiRuntimeStateSnapshot {
    pub seq: u64,
    pub sampled_at_unix_ms: u64,
    pub event_stream_status: String,
    pub connection: Option<GuiConnectionStatus>,
    pub connection_error: Option<String>,
    pub core_overview: Option<GuiCoreOverview>,
    pub tun: Option<GuiTunStatus>,
    pub tun_error: Option<String>,
    pub saved_tun_enabled: Option<bool>,
    pub proxy_mode: Option<GuiProxyModeStatus>,
    pub proxy_mode_error: Option<String>,
    pub capabilities: Option<GuiZeroCapabilities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy_groups: Option<Vec<GuiPolicyGroup>>,
    pub policy_groups_updated_at_unix_ms: u64,
    pub policy_groups_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_nodes: Option<Vec<ConfigProxyNode>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_policy_groups: Option<Vec<GuiPolicyGroup>>,
}

#[derive(Default)]
struct HubInner {
    next_seq: u64,
    event_stream_status: String,
    latest: Option<GuiRuntimeStateSnapshot>,
    latest_kernel_id: Option<String>,
    capabilities_cache: Option<(String, Option<u64>, Option<String>, GuiZeroCapabilities)>,
    pending_scope: Option<RefreshScope>,
    last_policies_digest: Option<u64>,
    last_config_digest: Option<u64>,
}

impl HubInner {
    fn new() -> Self {
        Self {
            next_seq: 0,
            event_stream_status: "idle".to_string(),
            latest: None,
            latest_kernel_id: None,
            capabilities_cache: None,
            pending_scope: None,
            last_policies_digest: None,
            last_config_digest: None,
        }
    }

    fn merge_pending(&mut self, scope: RefreshScope) {
        self.pending_scope = match (self.pending_scope, scope) {
            (Some(RefreshScope::Full), _) | (_, RefreshScope::Full) => Some(RefreshScope::Full),
            _ => Some(RefreshScope::ConnectionOnly),
        };
    }

    fn take_pending(&mut self) -> Option<RefreshScope> {
        self.pending_scope.take()
    }

    fn next_sequence(&mut self) -> u64 {
        self.next_seq = self.next_seq.saturating_add(1);
        self.next_seq
    }
}

struct RuntimeStateHub {
    inner: Mutex<HubInner>,
    refresh_lock: tokio::sync::Mutex<()>,
    notify: Notify,
}

impl RuntimeStateHub {
    fn new() -> Self {
        Self {
            inner: Mutex::new(HubInner::new()),
            refresh_lock: tokio::sync::Mutex::new(()),
            notify: Notify::new(),
        }
    }
}

static HUB: OnceLock<RuntimeStateHub> = OnceLock::new();

fn hub() -> &'static RuntimeStateHub {
    HUB.get_or_init(RuntimeStateHub::new)
}

/// Read the latest cached runtime snapshot without issuing any kernel IPC.
pub(crate) fn latest_cached() -> Option<GuiRuntimeStateSnapshot> {
    hub()
        .inner
        .lock()
        .ok()
        .and_then(|inner| inner.latest.clone())
}

/// Derive `GuiCoreOverview` directly from the already-fetched connection status
/// so we never issue a second redundant `readiness_health` IPC to Zero.
///
/// `available` reflects control-plane reachability (`core_available` / health
/// probe response), NOT whether `health.healthy` is true, so degraded kernels
/// keep all diagnostic fields visible and remain manageable.
fn derive_core_overview(
    connection: &GuiConnectionStatus,
    capabilities: Option<&GuiZeroCapabilities>,
) -> GuiCoreOverview {
    let available = connection.core_available || connection.health.is_some();
    let caps = capabilities.cloned().unwrap_or(GuiZeroCapabilities {
        available,
        ..GuiZeroCapabilities::default()
    });
    GuiCoreOverview {
        process: connection.process.clone(),
        available,
        health: connection.health.clone(),
        config: None,
        stats: GuiTrafficStats::default(),
        policy_groups: Vec::new(),
        capabilities: caps,
        last_error: connection
            .last_error
            .clone()
            .or_else(|| connection.health_probe_error.clone()),
    }
}

fn read_static_config_skeleton(
    state: &AppState,
) -> (Vec<ConfigProxyNode>, Vec<GuiPolicyGroup>, Option<bool>) {
    let saved_tun_enabled = state
        .get_app_config()
        .ok()
        .map(|cfg| cfg.system_proxy.tun.enabled);
    let content = crate::configuration::user_endpoints::active_source(state)
        .ok()
        .flatten();
    let Some(content) = content else {
        return (Vec::new(), Vec::new(), saved_tun_enabled);
    };
    let Ok(adapter) = state.active_kernel() else {
        return (Vec::new(), Vec::new(), saved_tun_enabled);
    };
    let nodes = adapter
        .proxy_nodes_from_config(&content)
        .unwrap_or_default();
    let groups = adapter
        .policy_groups_from_config(&content)
        .unwrap_or_default();
    (nodes, groups, saved_tun_enabled)
}

fn cached_capabilities_for(
    inner: &HubInner,
    kernel_id: &str,
    started_at: Option<u64>,
    core_instance_id: Option<&str>,
) -> Option<GuiZeroCapabilities> {
    inner
        .capabilities_cache
        .as_ref()
        .filter(
            |(cached_kernel_id, cached_started_at, cached_instance_id, caps)| {
                caps.available
                    && cached_kernel_id == kernel_id
                    && *cached_started_at == started_at
                    && cached_instance_id.as_deref() == core_instance_id
            },
        )
        .map(|(_, _, _, caps)| caps.clone())
}

/// Record the latest GUI event stream status (`subscribed`, `reconnecting`,
/// `offline`, etc.) and trigger a coalesced projection refresh when needed.
pub(crate) fn note_stream_status(app: &AppHandle, status: &str) {
    let changed = {
        let mut guard = hub()
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let prev = std::mem::replace(&mut guard.event_stream_status, status.to_string());
        if status != "subscribed" {
            guard.capabilities_cache = None;
        }
        prev != status
    };
    if changed {
        schedule_refresh(app, RefreshScope::Full);
    }
}

/// Request a coalesced background projection refresh on the Rust host.
pub(crate) fn schedule_refresh(app: &AppHandle, scope: RefreshScope) {
    if let Some(state) = app.try_state::<AppState>() {
        if state.is_shutting_down() {
            return;
        }
    }
    {
        let mut guard = hub()
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        guard.merge_pending(scope);
    }
    hub().notify.notify_one();
}

/// Clear cached hub snapshots and capability cache when switching kernels so
/// stale state from the previous kernel can never leak into a new kernel.
pub(crate) fn invalidate_for_kernel_switch() {
    let mut guard = hub()
        .inner
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    guard.latest = None;
    guard.latest_kernel_id = None;
    guard.capabilities_cache = None;
    guard.last_policies_digest = None;
    guard.last_config_digest = None;
}

/// Return the cached projection if available and not forced, or perform a
/// serialized coalesced refresh and broadcast the resulting snapshot.
pub async fn get_or_refresh(
    app: &AppHandle,
    state: &AppState,
    force: bool,
) -> AppResult<GuiRuntimeStateSnapshot> {
    let active_kernel_id = state.active_kernel_id();
    if !force {
        let guard = hub()
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if guard.latest_kernel_id.as_deref() == Some(active_kernel_id.as_str()) {
            if let Some(snapshot) = guard.latest.clone() {
                return Ok(snapshot);
            }
        }
    }
    refresh_and_emit_inner(app, state, RefreshScope::Full, force).await
}

/// Collect a coherent runtime projection in a single serialized flight,
/// update the desktop system tray directly, and emit `runtime:state`.
pub(crate) async fn refresh_and_emit(
    app: &AppHandle,
    state: &AppState,
    requested: RefreshScope,
) -> AppResult<GuiRuntimeStateSnapshot> {
    refresh_and_emit_inner(app, state, requested, false).await
}

async fn refresh_and_emit_inner(
    app: &AppHandle,
    state: &AppState,
    requested: RefreshScope,
    force_include_collections: bool,
) -> AppResult<GuiRuntimeStateSnapshot> {
    if state.is_shutting_down() {
        return Err(AppError::internal("application is shutting down"));
    }

    let _guard = hub().refresh_lock.lock().await;
    // Consume any pending scope that coalesced while we waited for the lock.
    let scope = {
        let mut guard = hub()
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match (guard.take_pending(), requested) {
            (Some(RefreshScope::Full), _) | (_, RefreshScope::Full) => RefreshScope::Full,
            _ => RefreshScope::ConnectionOnly,
        }
    };

    let active_kernel_id = state.active_kernel_id();
    let (previous, stream_status) = {
        let guard = hub()
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let same_kernel = guard.latest_kernel_id.as_deref() == Some(active_kernel_id.as_str());
        (
            if same_kernel {
                guard.latest.clone()
            } else {
                None
            },
            guard.event_stream_status.clone(),
        )
    };

    let now_ms = common::now_unix_ms();
    let (connection, connection_error) = match gui_connection::status(state).await {
        Ok(status) => (Some(status), None),
        Err(error) => (
            previous.as_ref().and_then(|prev| prev.connection.clone()),
            Some(error.message),
        ),
    };

    let prev_core_available = previous
        .as_ref()
        .and_then(|prev| prev.connection.as_ref())
        .is_some_and(|c| c.core_available);
    let core_available = connection
        .as_ref()
        .is_some_and(|c| c.core_available && connection_error.is_none());
    let prev_started_at = previous
        .as_ref()
        .and_then(|prev| prev.connection.as_ref())
        .and_then(|c| c.process.started_at_unix_ms);
    let current_started_at = connection
        .as_ref()
        .and_then(|c| c.process.started_at_unix_ms);
    let prev_instance_id = previous
        .as_ref()
        .and_then(|prev| prev.connection.as_ref())
        .and_then(|c| c.health.as_ref())
        .and_then(|h| h.core_instance_id.clone());
    let current_instance_id = connection
        .as_ref()
        .and_then(|c| c.health.as_ref())
        .and_then(|h| h.core_instance_id.clone());
    let prev_config_gen = previous
        .as_ref()
        .and_then(|prev| prev.connection.as_ref())
        .and_then(|c| c.health.as_ref())
        .and_then(|h| h.config_generation);
    let current_config_gen = connection
        .as_ref()
        .and_then(|c| c.health.as_ref())
        .and_then(|h| h.config_generation);

    // Upgrade a lightweight connection poll to a full refresh whenever kernel
    // availability, process instance, or active config generation changes.
    let effective_scope = if scope == RefreshScope::Full
        || previous.is_none()
        || prev_core_available != core_available
        || prev_started_at != current_started_at
        || prev_instance_id != current_instance_id
        || prev_config_gen != current_config_gen
    {
        RefreshScope::Full
    } else {
        RefreshScope::ConnectionOnly
    };

    let (config_nodes, config_policy_groups, saved_tun_enabled) =
        if effective_scope == RefreshScope::Full {
            read_static_config_skeleton(state)
        } else {
            (
                previous
                    .as_ref()
                    .and_then(|p| p.config_nodes.clone())
                    .unwrap_or_default(),
                previous
                    .as_ref()
                    .and_then(|p| p.config_policy_groups.clone())
                    .unwrap_or_default(),
                state
                    .get_app_config()
                    .ok()
                    .map(|cfg| cfg.system_proxy.tun.enabled)
                    .or_else(|| previous.as_ref().and_then(|p| p.saved_tun_enabled)),
            )
        };

    let (proxy_mode, proxy_mode_error) = if effective_scope == RefreshScope::Full {
        match proxy_mode::status(state).await {
            Ok(mode) => (Some(mode), None),
            Err(error) => (None, Some(error.message)),
        }
    } else {
        (
            previous.as_ref().and_then(|p| p.proxy_mode.clone()),
            previous.as_ref().and_then(|p| p.proxy_mode_error.clone()),
        )
    };

    let (
        tun,
        tun_error,
        capabilities,
        policy_groups,
        policy_groups_updated_at_unix_ms,
        policy_groups_error,
    ) = if effective_scope == RefreshScope::ConnectionOnly {
        let prev = previous.as_ref();
        (
            prev.and_then(|p| p.tun.clone()),
            prev.and_then(|p| p.tun_error.clone()),
            prev.and_then(|p| p.capabilities.clone()),
            prev.and_then(|p| p.policy_groups.clone())
                .unwrap_or_default(),
            prev.map(|p| p.policy_groups_updated_at_unix_ms)
                .unwrap_or(0),
            prev.and_then(|p| p.policy_groups_error.clone()),
        )
    } else if !core_available {
        {
            let mut guard = hub()
                .inner
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            guard.capabilities_cache = None;
        }
        (
            None,
            None,
            Some(GuiZeroCapabilities {
                available: false,
                ..GuiZeroCapabilities::default()
            }),
            Vec::new(),
            0,
            None,
        )
    } else {
        let adapter = state.active_kernel();
        let kernel_id = state.active_kernel_id();
        let opts = state
            .get_app_config()
            .map(|cfg| core_config::ipc_options_from_app_config(&cfg.core))
            .unwrap_or_default();
        let cached_caps = {
            let guard = hub()
                .inner
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            cached_capabilities_for(
                &guard,
                &kernel_id,
                current_started_at,
                current_instance_id.as_deref(),
            )
        };

        let tun_supported = adapter
            .as_ref()
            .is_ok_and(|kernel| kernel.descriptor().capabilities.tun_management);
        let tun_fut = async {
            if !tun_supported {
                return Ok(None);
            }
            match &adapter {
                Ok(kernel) => kernel.tun_runtime_status(opts.clone()).await.map(Some),
                Err(error) => Err(error.clone()),
            }
        };
        let policies_fut = policy_screen::snapshot(state);
        let caps_fut = async {
            if let Some(cached) = cached_caps {
                Ok(cached)
            } else {
                match &adapter {
                    Ok(kernel) => kernel.capabilities(opts.clone()).await,
                    Err(error) => Err(error.clone()),
                }
            }
        };

        let (tun_res, policies_res, caps_res) = tokio::join!(tun_fut, policies_fut, caps_fut);

        let (tun, tun_error) = match tun_res {
            Ok(status) => (status, None),
            Err(error) => (
                previous.as_ref().and_then(|p| p.tun.clone()),
                Some(error.message),
            ),
        };

        let (policy_groups, policy_groups_updated_at_unix_ms, policy_groups_error) =
            match policies_res {
                Ok(groups) => (groups, common::now_unix_ms(), None),
                Err(error) => (
                    previous
                        .as_ref()
                        .and_then(|p| p.policy_groups.clone())
                        .unwrap_or_default(),
                    previous
                        .as_ref()
                        .map(|p| p.policy_groups_updated_at_unix_ms)
                        .unwrap_or(0),
                    Some(error.message),
                ),
            };

        let capabilities = match caps_res {
            Ok(caps) => {
                if caps.available {
                    let mut guard = hub()
                        .inner
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    guard.capabilities_cache = Some((
                        kernel_id,
                        current_started_at,
                        current_instance_id.clone(),
                        caps.clone(),
                    ));
                }
                Some(caps)
            }
            Err(_) => previous.as_ref().and_then(|p| p.capabilities.clone()),
        };

        (
            tun,
            tun_error,
            capabilities,
            policy_groups,
            policy_groups_updated_at_unix_ms,
            policy_groups_error,
        )
    };

    let core_overview = connection
        .as_ref()
        .map(|conn| derive_core_overview(conn, capabilities.as_ref()));

    let policies_digest = json_digest(&policy_groups);
    let config_digest = json_digest(&(&config_nodes, &config_policy_groups));

    let (snapshot, push_snapshot) = {
        let mut guard = hub()
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let seq = guard.next_sequence();
        let include_policies = force_include_collections
            || guard.latest.is_none()
            || (effective_scope == RefreshScope::Full
                && guard.last_policies_digest != Some(policies_digest));
        let include_config = force_include_collections
            || guard.latest.is_none()
            || (effective_scope == RefreshScope::Full
                && guard.last_config_digest != Some(config_digest));
        if effective_scope == RefreshScope::Full || guard.latest.is_none() {
            guard.last_policies_digest = Some(policies_digest);
            guard.last_config_digest = Some(config_digest);
        }
        let full_snapshot = GuiRuntimeStateSnapshot {
            seq,
            sampled_at_unix_ms: now_ms,
            event_stream_status: stream_status,
            connection,
            connection_error,
            core_overview,
            tun,
            tun_error,
            saved_tun_enabled,
            proxy_mode,
            proxy_mode_error,
            capabilities,
            policy_groups: Some(policy_groups),
            policy_groups_updated_at_unix_ms,
            policy_groups_error,
            config_nodes: Some(config_nodes),
            config_policy_groups: Some(config_policy_groups),
        };
        let mut push_snapshot = full_snapshot.clone();
        if !include_policies {
            push_snapshot.policy_groups = None;
        }
        if !include_config {
            push_snapshot.config_nodes = None;
            push_snapshot.config_policy_groups = None;
        }
        guard.latest = Some(full_snapshot.clone());
        guard.latest_kernel_id = Some(active_kernel_id);
        (full_snapshot, push_snapshot)
    };

    sync_desktop_tray(app, state, &snapshot);
    let _ = app.emit(RUNTIME_STATE_EVENT, &push_snapshot);
    Ok(snapshot)
}

fn json_digest<T: Serialize>(value: &T) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if let Ok(bytes) = serde_json::to_vec(value) {
        bytes.hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn sync_desktop_tray(app: &AppHandle, state: &AppState, snapshot: &GuiRuntimeStateSnapshot) {
    let managed_running = snapshot
        .connection
        .as_ref()
        .is_some_and(|c| c.process.state == CoreProcessState::Running);
    let core_available = snapshot
        .connection
        .as_ref()
        .is_some_and(|c| c.core_available && snapshot.connection_error.is_none());
    let running = managed_running || core_available;
    let system_proxy_owned = snapshot
        .connection
        .as_ref()
        .is_some_and(|c| c.system_proxy_owned);
    let system_proxy_actual = snapshot
        .connection
        .as_ref()
        .and_then(|c| c.system_proxy.as_ref())
        .map(|s| s.enabled);
    let system_proxy_enabled = system_proxy_actual.unwrap_or(system_proxy_owned);
    let tun_confirmed = snapshot.tun.is_some() && snapshot.tun_error.is_none();
    let tun_enabled = snapshot.tun.as_ref().is_some_and(|t| t.enabled);
    let tun_healthy = snapshot.tun.as_ref().is_some_and(|t| {
        t.healthy
            && t.last_error.is_none()
            && !t
                .host_dns
                .as_ref()
                .is_some_and(|dns| dns.state.eq_ignore_ascii_case("error"))
    });
    let tun_context = crate::desktop::tray::TrayTunContext {
        enabled: tun_enabled,
        desired: snapshot
            .saved_tun_enabled
            .unwrap_or_else(|| snapshot.tun.as_ref().is_some_and(|t| t.enabled)),
        healthy: tun_healthy,
        confirmed: tun_confirmed,
    };
    let proxy_status_known = snapshot.connection.is_some() && snapshot.connection_error.is_none();
    let proxy_mode = snapshot
        .proxy_mode
        .as_ref()
        .and_then(|m| m.mode.as_ref())
        .map(|mode| match mode {
            crate::models::gui_core::GuiProxyMode::Global => "global".to_string(),
            crate::models::gui_core::GuiProxyMode::Rule => "rule".to_string(),
            crate::models::gui_core::GuiProxyMode::Direct => "direct".to_string(),
        });

    let kernel_health = if !core_available {
        crate::desktop::tray::TrayKernelHealth::Unknown
    } else {
        match snapshot.connection.as_ref().and_then(|c| c.health.as_ref()) {
            Some(health) if health.effective_forwarding_ready() == Some(false) => {
                crate::desktop::tray::TrayKernelHealth::ForwardingBlocked
            }
            Some(health)
                if health.is_health_unknown() || health.effective_forwarding_ready().is_none() =>
            {
                crate::desktop::tray::TrayKernelHealth::Unknown
            }
            Some(health) if health.is_degraded() => {
                crate::desktop::tray::TrayKernelHealth::Degraded
            }
            Some(_) => crate::desktop::tray::TrayKernelHealth::Healthy,
            None => crate::desktop::tray::TrayKernelHealth::Unknown,
        }
    };

    crate::desktop::tray::sync_from_host(
        app,
        state,
        running,
        managed_running,
        system_proxy_enabled,
        tun_context,
        system_proxy_owned,
        proxy_status_known,
        proxy_mode,
        kernel_health,
    );
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn sync_desktop_tray(_app: &AppHandle, _state: &AppState, _snapshot: &GuiRuntimeStateSnapshot) {}

/// Spawn the single host-owned runtime reconciliation loop.
///
/// While the kernel event stream is `subscribed`, this loop performs a
/// lightweight OS system-proxy & health check every 10s and a full safety
/// reconcile every 30s, waking up immediately (with 45ms burst coalescing)
/// whenever kernel events or host write commands call `schedule_refresh`.
pub fn spawn(app: AppHandle) {
    let exited_app = app.clone();
    app.listen("core:process-exited", move |_| {
        schedule_refresh(&exited_app, RefreshScope::Full);
    });
    let restarted_app = app.clone();
    app.listen("core:process-restarted", move |_| {
        schedule_refresh(&restarted_app, RefreshScope::Full);
    });

    tauri::async_runtime::spawn(async move {
        let mut last_full = Instant::now();
        loop {
            let Some(state) = app.try_state::<AppState>() else {
                break;
            };
            if state.is_shutting_down() {
                break;
            }

            let subscribed = {
                let guard = hub()
                    .inner
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                guard.event_stream_status == "subscribed"
            };
            let wait = if subscribed {
                SUBSCRIBED_PROXY_RECONCILE_INTERVAL
            } else {
                DEGRADED_RECONCILE_INTERVAL
            };

            let woken = tokio::select! {
                _ = hub().notify.notified() => true,
                _ = tokio::time::sleep(wait) => false,
            };

            let Some(state) = app.try_state::<AppState>() else {
                break;
            };
            if state.is_shutting_down() {
                break;
            }

            if woken {
                // Coalesce burst events (e.g. configChanged + tunChanged + policySelected)
                // into one coordinated refresh pass.
                tokio::time::sleep(BURST_COALESCE_WINDOW).await;
                if state.is_shutting_down() {
                    break;
                }
            }

            let pending = {
                let guard = hub()
                    .inner
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                guard.pending_scope
            };

            let scope = match pending {
                Some(scope) => scope,
                None if !subscribed
                    || last_full.elapsed() >= SUBSCRIBED_FULL_RECONCILE_INTERVAL =>
                {
                    RefreshScope::Full
                }
                None => RefreshScope::ConnectionOnly,
            };

            if refresh_and_emit(&app, state.inner(), scope).await.is_ok()
                && scope == RefreshScope::Full
            {
                last_full = Instant::now();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::core_process::CoreProcessStatus;
    use crate::models::gui_core::GuiCoreHealth;

    #[test]
    fn pending_scope_coalescing_never_downgrades_full_to_connection_only() {
        let mut inner = HubInner::new();
        inner.merge_pending(RefreshScope::ConnectionOnly);
        assert_eq!(inner.pending_scope, Some(RefreshScope::ConnectionOnly));
        inner.merge_pending(RefreshScope::Full);
        assert_eq!(inner.pending_scope, Some(RefreshScope::Full));
        inner.merge_pending(RefreshScope::ConnectionOnly);
        assert_eq!(inner.pending_scope, Some(RefreshScope::Full));
        assert_eq!(inner.take_pending(), Some(RefreshScope::Full));
        assert_eq!(inner.take_pending(), None);
    }

    #[test]
    fn sequence_numbers_increase_strictly_monotonically() {
        let mut inner = HubInner::new();
        assert_eq!(inner.next_sequence(), 1);
        assert_eq!(inner.next_sequence(), 2);
        assert_eq!(inner.next_sequence(), 3);
    }

    #[test]
    fn capabilities_cache_invalidates_when_kernel_start_timestamp_changes() {
        let mut inner = HubInner::new();
        let caps = GuiZeroCapabilities {
            available: true,
            features: vec!["query".to_string(), "device_load_v1".to_string()],
            ..GuiZeroCapabilities::default()
        };
        inner.capabilities_cache = Some((
            "zero".to_string(),
            Some(1000),
            Some("inst-1".to_string()),
            caps.clone(),
        ));
        assert_eq!(
            cached_capabilities_for(&inner, "zero", Some(1000), Some("inst-1")).map(|c| c.features),
            Some(caps.features)
        );
        assert!(cached_capabilities_for(&inner, "http-lite", Some(1000), Some("inst-1")).is_none());
        assert!(cached_capabilities_for(&inner, "zero", Some(2000), Some("inst-1")).is_none());
        assert!(cached_capabilities_for(&inner, "zero", Some(1000), Some("inst-2")).is_none());
        assert!(cached_capabilities_for(&inner, "zero", None, Some("inst-1")).is_none());
    }

    #[test]
    fn core_overview_is_derived_directly_from_connection_health_without_extra_ipc() {
        let connection = GuiConnectionStatus {
            connected: true,
            stage: "status".to_string(),
            core_available: true,
            process: CoreProcessStatus {
                state: CoreProcessState::Running,
                pid: Some(4242),
                kernel: "zero".to_string(),
                executable_path: None,
                working_dir: None,
                config_path: None,
                endpoint_path: "zero-control.sock".to_string(),
                started_at_unix_ms: Some(123_456),
                exited_at_unix_ms: None,
                exit_code: None,
                exit_reason: None,
                last_error: None,
            },
            system_proxy: None,
            system_proxy_owned: true,
            health: Some(GuiCoreHealth {
                healthy: true,
                engine_version: Some("0.0.16".to_string()),
                started_at_unix_ms: Some(123_456),
                ..Default::default()
            }),
            health_probe_error: None,
            health_probe_error_code: None,
            stats: GuiTrafficStats::default(),
            active_proxy_config_id: Some("main".to_string()),
            local_proxy_host: "127.0.0.1".to_string(),
            local_proxy_port: 7890,
            last_error: None,
        };
        let overview = derive_core_overview(&connection, None);
        assert!(overview.available);
        assert_eq!(overview.process.pid, Some(4242));
        assert_eq!(
            overview
                .health
                .as_ref()
                .and_then(|h| h.engine_version.as_deref()),
            Some("0.0.16")
        );
    }

    #[test]
    fn degraded_reachable_core_keeps_overview_available_and_preserves_diagnostics() {
        let connection = GuiConnectionStatus {
            connected: false,
            stage: "status".to_string(),
            core_available: true,
            process: CoreProcessStatus {
                state: CoreProcessState::Running,
                pid: Some(9001),
                kernel: "zero".to_string(),
                executable_path: None,
                working_dir: None,
                config_path: None,
                endpoint_path: "zero-control.sock".to_string(),
                started_at_unix_ms: Some(200_000),
                exited_at_unix_ms: None,
                exit_code: None,
                exit_reason: None,
                last_error: None,
            },
            system_proxy: None,
            system_proxy_owned: true,
            health: Some(GuiCoreHealth {
                process_alive: Some(true),
                healthy: false,
                health_status: Some("degraded".to_string()),
                forwarding_ready: Some(false),
                degraded_reasons: vec!["last_config_apply_failed:prepare".to_string()],
                isolated_components: 1,
                isolated_inbounds: 2,
                pending_cleanup: true,
                last_config_apply: Some(crate::models::gui_core::GuiConfigApplyHealth {
                    succeeded: false,
                    stage: Some("prepare".to_string()),
                    retryable: true,
                    rollback_status: Some("not_needed".to_string()),
                    error: Some("port conflict".to_string()),
                    recorded_at_unix_ms: 200_100,
                }),
                ..Default::default()
            }),
            health_probe_error: None,
            health_probe_error_code: None,
            stats: GuiTrafficStats::default(),
            active_proxy_config_id: Some("main".to_string()),
            local_proxy_host: "127.0.0.1".to_string(),
            local_proxy_port: 7890,
            last_error: None,
        };
        let overview = derive_core_overview(&connection, None);
        assert!(
            overview.available,
            "degraded kernel with reachable IPC must remain available"
        );
        let health = overview.health.expect("health snapshot preserved");
        assert!(!health.healthy);
        assert_eq!(health.forwarding_ready, Some(false));
        assert_eq!(health.isolated_components, 1);
        assert_eq!(health.isolated_inbounds, 2);
        assert!(health.pending_cleanup);
        assert_eq!(
            health
                .last_config_apply
                .as_ref()
                .and_then(|a| a.rollback_status.as_deref()),
            Some("not_needed")
        );
    }
}
