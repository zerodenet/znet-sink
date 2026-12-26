//! Object-safe kernel adapter trait.
//!
//! Defines the runtime-dispatched interface consumed by ZNet Sink services and
//! commands. Concrete kernels (Zero by default, plus future Mihomo / sing-box /
//! Xray or test adapters) register an `Arc<dyn KernelAdapter>` in
//! [`KernelRegistry`](super::registry::KernelRegistry).
//!
//! ## Capability-first design
//! Only the core identity, health, and capability methods are required. Every
//! optional capability (DNS diagnostics, route tracing, TUN management, policy
//! probing, recent connections, runtime hot-reload, etc.) provides a safe
//! default returning `AppError::unsupported(...)` so partial or third-party
//! kernels never need to emulate Zero-only features and never silently fall
//! back to Zero IPC.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use serde_json::Value;

use crate::errors::{AppError, AppResult};
use crate::kernel::probes;
use crate::models::app_config::AppConfig;
use crate::models::core::CoreIpcOptions;
#[cfg(feature = "tool-dns")]
use crate::models::gui_core::GuiFakeIpClearResult;
#[cfg(feature = "tool-node-probe")]
use crate::models::gui_core::GuiTargetProbeResult;
use crate::models::gui_core::{
    ConfigProxyNode, GuiConnection, GuiConnectionCloseResult, GuiConnectionList,
    GuiConnectionListOptions, GuiCoreHealth, GuiDeviceLoadSnapshot, GuiDnsQueryFilter,
    GuiDnsQueryRecord, GuiFeatureStatus, GuiPolicyGroup, GuiPolicySelectionResult, GuiTrafficStats,
    GuiZeroCapabilities,
};
use crate::models::proxy_config::ProxyConfig;
use crate::models::zero_runtime::GuiTunStatus;

use super::descriptor::KernelDescriptor;

/// Object-safe boxed future returned by async [`KernelAdapter`] operations.
pub type KernelFuture<'a, T> = Pin<Box<dyn Future<Output = AppResult<T>> + Send + 'a>>;

/// Result of the lightweight composite overview check used by the dashboard.
#[derive(Debug)]
pub struct CoreOverviewResult {
    pub process_running: bool,
    pub available: bool,
    pub health: Option<GuiCoreHealth>,
    pub config: Option<Value>,
    pub stats: GuiTrafficStats,
    pub policy_groups: Vec<GuiPolicyGroup>,
    pub capabilities: GuiZeroCapabilities,
    pub last_error: Option<String>,
}

/// Receipt returned when a non-Zero kernel adapter applies a runtime configuration
/// through its own control channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelApplyReceipt {
    pub core_instance_id: String,
    pub persistence: String,
}

fn unsupported_future<'a, T: Send + 'a>(
    kernel_name: String,
    capability: &'static str,
) -> KernelFuture<'a, T> {
    Box::pin(async move {
        Err(AppError::unsupported(format!(
            "当前内核「{kernel_name}」不支持{capability}"
        )))
    })
}

/// Object-safe kernel adapter trait consumed by GUI commands and services.
pub trait KernelAdapter: Send + Sync {
    // ── Identity & static capability profile (required) ─────────

    /// Read-only descriptor of this kernel implementation's identity, transport,
    /// static capability profile, and artifact/lifecycle policy.
    fn descriptor(&self) -> KernelDescriptor;

    /// Build command-line launch arguments for a managed child process.
    /// Kernels with non-CLI or custom launch conventions override this.
    fn build_launch_args(
        &self,
        _config_path: Option<&Path>,
        _socket: Option<&Path>,
    ) -> Vec<String> {
        Vec::new()
    }

    /// Default executable file names for this kernel on the current OS.
    fn default_executable_names(&self) -> &'static [&'static str] {
        &[]
    }

    /// Discover an installed binary for this kernel when the user has not
    /// configured an explicit `executable_path`. Non-Zero adapters default to
    /// `None` so they never silently discover and launch Zero.
    fn discover_executable(&self, _data_dir: &Path) -> Option<PathBuf> {
        None
    }

    /// Whether this kernel expects the host to keep `stdin` open as a
    /// parent-lifetime watchdog pipe (Zero's `--parent-lifetime-stdin`).
    fn requires_stdin_lifetime_pipe(&self) -> bool {
        false
    }

    /// Expected path of the management bootstrap config file if this kernel
    /// starts from a bootstrap stub before receiving runtime configuration.
    fn bootstrap_config_path(&self, _data_dir: &Path) -> Option<PathBuf> {
        None
    }

    /// Materialize any bootstrap file required before spawning a managed child.
    /// Kernels that do not require a bootstrap stub return `Ok(None)`.
    fn prepare_bootstrap_config(
        &self,
        _data_dir: &Path,
        _log_path: Option<&Path>,
    ) -> AppResult<Option<PathBuf>> {
        Ok(None)
    }

    /// Render the runtime configuration payload consumed by this kernel from
    /// the client's `AppConfig` and active `ProxyConfig`.
    ///
    /// Zero overrides this to run `configuration::compose::build_runtime_config`.
    /// Non-Zero adapters can override this to produce native formats (or keep
    /// native profile content untouched without forcing Zero JSON schema).
    fn render_runtime_config(
        &self,
        _app: &AppConfig,
        active: &ProxyConfig,
        _data_dir: &Path,
        _log_path: Option<&Path>,
    ) -> AppResult<Value> {
        active
            .content
            .clone()
            .ok_or_else(|| AppError::invalid_argument("选中的代理配置暂无内容"))
    }

    // ── Health, readiness & lifecycle probes (required + defaults) ──

    /// Detailed health info (version, uptime, build metadata).
    fn health<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiCoreHealth>;

    /// Fast liveness check — defaults to [`Self::health`].
    fn readiness_health<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiCoreHealth> {
        self.health(options)
    }

    /// Probe whether a newly spawned managed child (`pid`) is ready to accept
    /// control operations. Zero overrides this to verify PID ownership over
    /// its bound local IPC handshake; other kernels default to `readiness_health`.
    fn probe_managed_readiness<'a>(
        &'a self,
        _pid: u32,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, ()> {
        Box::pin(async move {
            let health = self.readiness_health(options).await?;
            if health.healthy {
                Ok(())
            } else {
                Err(AppError::internal("kernel has not reported healthy"))
            }
        })
    }

    /// Periodic watchdog liveness check for a managed child process.
    /// Zero overrides this to send a lightweight IPC `ping`; other kernels
    /// default to confirming that `readiness_health` responds over the control
    /// channel (a degraded-but-responsive kernel is still controllable and must
    /// not be killed as hung).
    fn probe_watchdog_liveness<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, ()> {
        Box::pin(async move { self.readiness_health(options).await.map(|_| ()) })
    }

    /// Read-only second opinion on a fresh connection. Unsupported adapters
    /// never inherit another kernel's policy for terminating a silent child.
    fn probe_watchdog_identity<'a>(
        &'a self,
        _pid: u32,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, ()> {
        Box::pin(async { Err(AppError::unsupported("independent identity probe")) })
    }

    /// Confirm traffic on the replacement, not merely a listening socket.
    fn watchdog_transfer<'a>(
        &'a self,
        _pid: u32,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }

    /// Optional control-plane graceful stop hook invoked before closing the
    /// lifetime pipe or sending OS termination signals. Returns `Ok(true)` if
    /// the kernel accepted a graceful shutdown request.
    fn request_graceful_stop<'a>(
        &'a self,
        _pid: u32,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, bool> {
        Box::pin(async move { Ok(false) })
    }

    /// Read kernel-owned observations without starting a measurement.
    fn probe_snapshot<'a>(
        &'a self,
        _request: probes::Query,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, probes::Snapshot> {
        unsupported_future(self.descriptor().display_name, "共享测速")
    }
    #[cfg(feature = "tool-node-probe")]
    fn run_probes<'a>(
        &'a self,
        _request: probes::Run,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, probes::Operation> {
        unsupported_future(self.descriptor().display_name, "共享测速")
    }
    #[cfg(feature = "tool-node-probe")]
    fn cancel_probes<'a>(
        &'a self,
        _request: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, bool> {
        unsupported_future(self.descriptor().display_name, "共享测速")
    }
    /// Kernel capability surface (features, adapters, contracts, protocols).
    fn capabilities<'a>(&'a self, options: CoreIpcOptions)
        -> KernelFuture<'a, GuiZeroCapabilities>;

    /// Runtime feature keys declared by this kernel (used by capability surface).
    /// Defaults to reading `capabilities().features`.
    fn capability_feature_keys<'a>(
        &'a self,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Vec<String>> {
        Box::pin(async move {
            let caps = self.capabilities(options).await?;
            Ok(caps.features)
        })
    }

    // ── Traffic & telemetry (optional) ──────────────────────────

    /// Current cumulative traffic counters.
    fn traffic_stats<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiTrafficStats> {
        unsupported_future(self.descriptor().display_name, "实时流量统计")
    }

    /// Optional host/device load snapshot; returns `Ok(None)` when not supported.
    fn device_load<'a>(
        &'a self,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Option<GuiDeviceLoadSnapshot>> {
        Box::pin(async { Ok(None) })
    }

    /// Recent DNS query observations.
    fn recent_dns_queries<'a>(
        &'a self,
        _filter: Option<GuiDnsQueryFilter>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Vec<GuiDnsQueryRecord>> {
        unsupported_future(self.descriptor().display_name, "DNS 查询记录")
    }

    // ── Policies & probing (optional) ───────────────────────────

    /// All policy groups with their members and current selection.
    fn policy_groups<'a>(
        &'a self,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Vec<GuiPolicyGroup>> {
        unsupported_future(self.descriptor().display_name, "策略组状态查询")
    }

    /// Switch the selected outbound in a policy group.
    fn select_policy<'a>(
        &'a self,
        _policy_tag: String,
        _target_tag: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiPolicySelectionResult> {
        unsupported_future(self.descriptor().display_name, "策略组切换")
    }

    /// Probe a url_test policy group (trigger latency measurement).
    #[cfg(feature = "tool-node-probe")]
    fn probe_policy<'a>(
        &'a self,
        _policy_tag: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "策略组测速")
    }

    /// Probe a policy group with an explicit client correlation operation ID.
    #[cfg(feature = "tool-node-probe")]
    fn probe_policy_with_operation_id<'a>(
        &'a self,
        policy_tag: String,
        _operation_id: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        self.probe_policy(policy_tag, options)
    }

    /// Probe a single target for reachability and latency.
    #[cfg(feature = "tool-node-probe")]
    fn probe_target<'a>(
        &'a self,
        _target_tag: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiTargetProbeResult> {
        unsupported_future(self.descriptor().display_name, "目标连通性测速")
    }

    /// Probe a single outbound through the proxy stack.
    #[cfg(feature = "tool-node-probe")]
    fn probe_outbound<'a>(
        &'a self,
        _target_tag: String,
        _url: Option<String>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiTargetProbeResult> {
        unsupported_future(self.descriptor().display_name, "节点出站延迟测速")
    }

    // ── Connections (optional) ──────────────────────────────────

    /// Active connections / flows.
    fn connections<'a>(
        &'a self,
        _options: Option<GuiConnectionListOptions>,
        _ipc_options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnectionList> {
        unsupported_future(self.descriptor().display_name, "活跃连接列表")
    }

    /// Recently completed connections / flows.
    fn recent_connections<'a>(
        &'a self,
        _options: Option<GuiConnectionListOptions>,
        _ipc_options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnectionList> {
        unsupported_future(self.descriptor().display_name, "历史连接记录")
    }

    /// Single connection detail.
    fn connection_detail<'a>(
        &'a self,
        _flow_id: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnection> {
        unsupported_future(self.descriptor().display_name, "连接详情查询")
    }

    /// Close a connection.
    fn close_connection<'a>(
        &'a self,
        _flow_id: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnectionCloseResult> {
        unsupported_future(self.descriptor().display_name, "关闭指定连接")
    }

    // ── Config & mode (optional) ────────────────────────────────

    /// Validate a candidate runtime configuration without applying it.
    fn validate_config<'a>(
        &'a self,
        _config: Value,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "运行配置校验")
    }

    /// Apply a candidate runtime configuration via this kernel's control channel.
    /// Zero's desktop path continues to use its transactional TUN/capture apply
    /// coordinator; other kernels override this to implement hot-reload/apply.
    fn apply_runtime_config<'a>(
        &'a self,
        _config: Value,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, KernelApplyReceipt> {
        unsupported_future(self.descriptor().display_name, "运行时配置热重载")
    }

    /// Set the global routing mode at runtime (hot-switch).
    fn set_mode<'a>(
        &'a self,
        _mode: String,
        _outbound: Option<String>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "代理模式切换")
    }

    // ── Diagnostics (optional) ──────────────────────────────────

    /// DNS lookup diagnostic.
    #[cfg(feature = "tool-dns")]
    fn dns_lookup<'a>(
        &'a self,
        _hostname: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "DNS 解析诊断")
    }

    /// DNS lookup diagnostic with optional record type (e.g. `"A"`, `"AAAA"`).
    #[cfg(feature = "tool-dns")]
    fn dns_lookup_with_record_type<'a>(
        &'a self,
        hostname: String,
        _record_type: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        self.dns_lookup(hostname, options)
    }

    /// Inspect the runtime DNS cache without mutating it.
    #[cfg(feature = "tool-dns")]
    fn dns_cache<'a>(
        &'a self,
        _domain: Option<String>,
        _limit: Option<usize>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "DNS 缓存查询")
    }

    /// Inspect a Fake-IP mapping and allocator counters without allocating.
    #[cfg(feature = "tool-dns")]
    fn fakeip_lookup<'a>(
        &'a self,
        _domain: Option<String>,
        _ip: Option<String>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "Fake-IP 映射查询")
    }

    /// Clear all Fake-IP mappings or one mapping selected by domain/address.
    #[cfg(feature = "tool-dns")]
    fn clear_fake_ip<'a>(
        &'a self,
        _domain: Option<String>,
        _ip: Option<String>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiFakeIpClearResult> {
        unsupported_future(self.descriptor().display_name, "清理 Fake-IP 缓存")
    }

    /// Route trace diagnostic.
    #[cfg(feature = "tool-route")]
    fn trace_route<'a>(
        &'a self,
        _target: String,
        _port: u16,
        _protocol: Option<String>,
        _inbound_tag: Option<String>,
        _context: Option<crate::models::gui_core::TraceRouteContext>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "路由追踪诊断")
    }

    /// Event sink delivery status.
    fn sinks<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "事件输出通道状态")
    }

    /// Diagnostics overview.
    fn diagnostics<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, Value> {
        unsupported_future(self.descriptor().display_name, "内核诊断概览")
    }

    // ── Feature status & TUN (optional) ─────────────────────────

    /// DNS subsystem status.
    fn dns_status<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        unsupported_future(self.descriptor().display_name, "DNS 运行状态查询")
    }

    /// TUN virtual network interface feature status.
    fn tun_status<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        unsupported_future(self.descriptor().display_name, "TUN 状态查询")
    }

    /// Detailed runtime TUN snapshot (interface name, routes, host DNS).
    fn tun_runtime_status<'a>(
        &'a self,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiTunStatus> {
        unsupported_future(self.descriptor().display_name, "原生 TUN 管理")
    }

    /// Enable TUN.
    fn enable_tun<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        unsupported_future(self.descriptor().display_name, "原生 TUN 启用")
    }

    /// Disable TUN.
    fn disable_tun<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        unsupported_future(self.descriptor().display_name, "原生 TUN 停用")
    }

    /// Network stack status.
    fn stack_status<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        unsupported_future(self.descriptor().display_name, "网络栈状态查询")
    }

    /// Rule engine status.
    fn rule_status<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        unsupported_future(self.descriptor().display_name, "规则引擎状态查询")
    }

    // ── Static config projection (no running kernel required) ───

    /// Extract proxy nodes from the active configuration content.
    fn proxy_nodes_from_config(&self, _config_content: &Value) -> AppResult<Vec<ConfigProxyNode>> {
        Ok(Vec::new())
    }

    /// Extract policy groups from the active configuration content.
    fn policy_groups_from_config(&self, _config_content: &Value) -> AppResult<Vec<GuiPolicyGroup>> {
        Ok(Vec::new())
    }

    /// Map outbound tag -> protocol/kind from static configuration content.
    fn outbound_kind_map(&self, _config_content: &Value) -> HashMap<String, String> {
        HashMap::new()
    }
}

/// Build the lightweight dashboard overview using any registered [`KernelAdapter`].
pub async fn core_overview_for(
    adapter: &dyn KernelAdapter,
    process_running: bool,
    options: CoreIpcOptions,
) -> CoreOverviewResult {
    match adapter.readiness_health(options).await {
        Ok(health) => {
            // Control-plane reachability is distinct from runtime health:
            // receiving a health snapshot (even degraded) proves IPC works.
            CoreOverviewResult {
                process_running,
                available: true,
                health: Some(health),
                config: None,
                stats: GuiTrafficStats::default(),
                policy_groups: Vec::new(),
                capabilities: GuiZeroCapabilities {
                    available: true,
                    ..GuiZeroCapabilities::default()
                },
                last_error: None,
            }
        }
        Err(error) => CoreOverviewResult {
            process_running,
            available: false,
            health: None,
            config: None,
            stats: GuiTrafficStats::default(),
            policy_groups: Vec::new(),
            capabilities: GuiZeroCapabilities {
                available: false,
                error: Some(error.message.clone()),
                ..GuiZeroCapabilities::default()
            },
            last_error: Some(error.message),
        },
    }
}
