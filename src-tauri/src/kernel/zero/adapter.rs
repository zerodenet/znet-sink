//! Zero kernel adapter — [`KernelAdapter`] implementation.
//!
//! Orchestrates Zero queries, commands, static config projections, and launch
//! arguments behind the object-safe [`KernelAdapter`] boundary.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Value};

use crate::errors::{AppError, AppResult};
use crate::kernel::adapter::{core_overview_for, CoreOverviewResult, KernelAdapter, KernelFuture};
use crate::kernel::connection::{MultiplexedConnection, ScopedConnection};
use crate::kernel::descriptor::{
    KernelArtifactPolicy, KernelControlTransport, KernelDescriptor, KernelStaticCapabilities,
    DEFAULT_KERNEL_ID,
};
use crate::kernel::probes;
use crate::kernel::{protocol, transport};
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

use super::{commands, config, queries, runtime};

// Re-export kernel-agnostic traffic snapshot helpers so existing imports
// (`crate::kernel::zero::build_traffic_snapshot`, tests, etc.) stay unbroken.
pub use crate::kernel::traffic::{
    build_traffic_snapshot, bytes_delta_per_second, calculate_rates, TrafficSample,
    MIN_TRAFFIC_SAMPLE_INTERVAL_MS,
};

/// Stateless adapter for the Zero network kernel (default official kernel).
pub struct ZeroAdapter;

impl Default for ZeroAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl ZeroAdapter {
    pub const fn new() -> Self {
        Self
    }

    pub async fn core_overview(
        &self,
        process_running: bool,
        options: CoreIpcOptions,
    ) -> CoreOverviewResult {
        core_overview_for(self, process_running, options).await
    }

    /// Query the kernel's current config snapshot (Zero-specific inspection helper).
    pub async fn query_config(&self, options: CoreIpcOptions) -> AppResult<Value> {
        queries::query_config(Some(options)).await
    }
}

pub fn zero_descriptor() -> KernelDescriptor {
    KernelDescriptor {
        id: DEFAULT_KERNEL_ID.to_string(),
        display_name: "Zero".to_string(),
        official: true,
        control_transport: KernelControlTransport::LocalIpc,
        config_format: "zero-json-v1".to_string(),
        capabilities: KernelStaticCapabilities {
            config_hot_reload: true,
            config_validate: true,
            policy_groups: true,
            policy_selection: true,
            node_probe: true,
            policy_probe: true,
            traffic_stats: true,
            active_connections: true,
            recent_connections: true,
            connection_close: true,
            live_event_stream: true,
            dns_diagnostics: true,
            route_trace: true,
            tun_management: true,
            network_endpoints: true,
            packet_routes: true,
            device_load: true,
            recent_dns_queries: true,
            raw_ipc: true,
        },
        artifact_policy: KernelArtifactPolicy {
            immutable_artifacts: true,
            version_scheme: "semver_prerelease".to_string(),
            supports_managed_download: true,
            supports_local_binary_switch: true,
            supports_release_manifest_verification: true,
        },
    }
}

impl KernelAdapter for ZeroAdapter {
    fn descriptor(&self) -> KernelDescriptor {
        zero_descriptor()
    }

    fn build_launch_args(&self, config_path: Option<&Path>, socket: Option<&Path>) -> Vec<String> {
        let mut args = vec!["run".to_string(), "--parent-lifetime-stdin".to_string()];
        if let Some(socket) = socket {
            args.push("--control-socket".to_string());
            args.push(socket.to_string_lossy().to_string());
        }
        if let Some(config_path) = config_path {
            args.push(config_path.to_string_lossy().to_string());
        }
        args
    }

    fn default_executable_names(&self) -> &'static [&'static str] {
        if cfg!(windows) {
            &["zero.exe"]
        } else {
            &["zero"]
        }
    }

    fn discover_executable(&self, data_dir: &Path) -> Option<PathBuf> {
        let executable_name = if cfg!(windows) { "zero.exe" } else { "zero" };
        let mut candidates = vec![data_dir.join("core").join(executable_name)];

        if let Ok(gui_executable) = std::env::current_exe() {
            if let Some(dir) = gui_executable.parent() {
                candidates.push(dir.join(executable_name));
            }
        }

        #[cfg(debug_assertions)]
        {
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            if let Some(rust_dir) = manifest_dir.parent().and_then(Path::parent) {
                let zero_target = rust_dir.join("zero").join("target");
                candidates.push(zero_target.join("debug").join(executable_name));
                candidates.push(zero_target.join("release").join(executable_name));
            }
        }

        candidates.into_iter().find(|path| path.is_file())
    }

    fn requires_stdin_lifetime_pipe(&self) -> bool {
        true
    }

    fn bootstrap_config_path(&self, data_dir: &Path) -> Option<PathBuf> {
        Some(data_dir.join(crate::services::core_config::ZERO_BOOTSTRAP_FILE))
    }

    fn prepare_bootstrap_config(
        &self,
        data_dir: &Path,
        log_path: Option<&Path>,
    ) -> AppResult<Option<PathBuf>> {
        crate::services::core_config::write_zero_bootstrap_config(data_dir, log_path).map(Some)
    }

    fn render_runtime_config(
        &self,
        app: &AppConfig,
        active: &ProxyConfig,
        data_dir: &Path,
        log_path: Option<&Path>,
    ) -> AppResult<Value> {
        let bundle =
            crate::configuration::compose::build_runtime_config(app, active, data_dir, log_path)?;
        Ok(bundle.kernel_config)
    }

    fn probe_managed_readiness<'a>(
        &'a self,
        pid: u32,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, ()> {
        Box::pin(async move {
            let endpoint = protocol::endpoint_from_options(Some(&options))?;
            let timeout = protocol::timeout_from_options(Some(&options))?;
            let deadline = Instant::now() + timeout;
            let scoped =
                tokio::task::spawn_blocking(move || ScopedConnection::connect(endpoint, timeout))
                    .await
                    .map_err(|error| {
                        AppError::internal(format!("readiness probe join error: {error}"))
                    })??;
            let connection = scoped.connection();
            let health = zero_readiness_query(connection, "health", deadline).await?;
            if health.get("healthy").and_then(Value::as_bool) != Some(true) {
                return Err(AppError::internal("core IPC has not reported healthy"));
            }
            let runtime = zero_readiness_query(connection, "runtime", deadline).await?;
            if runtime.get("pid").and_then(Value::as_u64) != Some(u64::from(pid)) {
                return Err(AppError::internal(
                    "core IPC belongs to a different process",
                ));
            }
            Ok(())
        })
    }

    fn probe_watchdog_liveness<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, ()> {
        Box::pin(async move {
            let call = protocol::ping(Some(options)).await?;
            if let Some(error) = call.error {
                return Err(error);
            }
            let response = call
                .response
                .ok_or_else(|| AppError::internal("kernel IPC ping returned no response"))?;
            if response.get("ok").and_then(Value::as_bool) != Some(true) {
                return Err(AppError::core_response(response));
            }
            Ok(())
        })
    }

    fn probe_watchdog_identity<'a>(
        &'a self,
        pid: u32,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, ()> {
        Box::pin(async move {
            let runtime = queries::query_value_once("runtime", options).await?;
            if runtime["pid"].as_u64() != Some(u64::from(pid)) {
                return Err(AppError::internal("watchdog identity mismatch"));
            }
            Ok(())
        })
    }

    fn watchdog_transfer<'a>(
        &'a self,
        pid: u32,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, bool> {
        Box::pin(async move {
            let binding = znet_engine_client::Binding {
                endpoint: protocol::endpoint_from_options(Some(&options))?,
                timeout: protocol::timeout_from_options(Some(&options))?,
            };
            let (runtime, stats) = crate::kernel::observation::traffic_once(&binding).await?;
            Ok(runtime["pid"].as_u64() == Some(u64::from(pid))
                && stats.total_started > 0
                && stats.bytes_up > 0
                && stats.bytes_down > 0)
        })
    }

    fn health<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiCoreHealth> {
        Box::pin(async move { queries::core_health(Some(options)).await })
    }

    fn readiness_health<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiCoreHealth> {
        Box::pin(async move { queries::core_readiness_health(Some(options)).await })
    }

    fn probe_snapshot<'a>(
        &'a self,
        request: probes::Query,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, probes::Snapshot> {
        Box::pin(async move {
            let params = json!({
                "target_tags": request.tags,
                "url": request.url,
                "history": request.history,
                "operation_id": request.operation_id,
            });
            let reply = commands::run_command("probes.snapshot", params, Some(options)).await?;
            commands::shared_result(reply)
        })
    }
    #[cfg(feature = "tool-node-probe")]
    fn run_probes<'a>(
        &'a self,
        request: probes::Run,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, probes::Operation> {
        Box::pin(async move {
            let params = json!({
                "target_tags": request.tags,
                "url": request.url,
                "timeout_ms": request.timeout_ms,
                "operation_id": request.operation_id,
            });
            let reply = commands::run_command("probes.run", params, Some(options)).await?;
            commands::shared_result(reply)
        })
    }
    #[cfg(feature = "tool-node-probe")]
    fn cancel_probes<'a>(
        &'a self,
        request: String,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, bool> {
        Box::pin(async move {
            let reply = commands::run_command(
                "probes.cancel",
                json!({"operation_id":request}),
                Some(options),
            )
            .await?;
            Ok(reply["accepted"].as_bool() == Some(true))
        })
    }
    fn capabilities<'a>(
        &'a self,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiZeroCapabilities> {
        Box::pin(async move { queries::zero_capabilities(Some(options)).await })
    }

    fn capability_feature_keys<'a>(
        &'a self,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Vec<String>> {
        Box::pin(async move {
            match queries::capability_feature_keys(Some(options)).await {
                Err(error) if queries::is_health_query_unsupported(&error) => Ok(Vec::new()),
                other => other,
            }
        })
    }

    fn traffic_stats<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiTrafficStats> {
        Box::pin(async move { queries::traffic_stats(Some(options)).await })
    }

    fn device_load<'a>(
        &'a self,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Option<GuiDeviceLoadSnapshot>> {
        Box::pin(async move { queries::device_load(Some(options)).await })
    }

    fn recent_dns_queries<'a>(
        &'a self,
        filter: Option<GuiDnsQueryFilter>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Vec<GuiDnsQueryRecord>> {
        Box::pin(async move { queries::recent_dns_queries(filter, Some(options)).await })
    }

    fn policy_groups<'a>(
        &'a self,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Vec<GuiPolicyGroup>> {
        Box::pin(async move { queries::policy_groups(Some(options)).await })
    }

    fn select_policy<'a>(
        &'a self,
        policy_tag: String,
        target_tag: String,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiPolicySelectionResult> {
        Box::pin(
            async move { commands::select_policy(policy_tag, target_tag, Some(options)).await },
        )
    }

    #[cfg(feature = "tool-node-probe")]
    fn probe_target<'a>(
        &'a self,
        target_tag: String,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiTargetProbeResult> {
        Box::pin(async move { commands::probe_target(target_tag, Some(options)).await })
    }

    #[cfg(feature = "tool-node-probe")]
    fn probe_outbound<'a>(
        &'a self,
        target_tag: String,
        url: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiTargetProbeResult> {
        Box::pin(async move { commands::probe_outbound(target_tag, url, Some(options)).await })
    }

    #[cfg(feature = "tool-node-probe")]
    fn probe_policy<'a>(
        &'a self,
        policy_tag: String,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move { commands::probe_policy(policy_tag, Some(options)).await })
    }

    #[cfg(feature = "tool-node-probe")]
    fn probe_policy_with_operation_id<'a>(
        &'a self,
        policy_tag: String,
        operation_id: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move {
            commands::probe_policy_with_operation_id(policy_tag, operation_id, Some(options)).await
        })
    }

    fn connections<'a>(
        &'a self,
        list_options: Option<GuiConnectionListOptions>,
        ipc_options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnectionList> {
        Box::pin(async move { queries::connections(list_options, Some(ipc_options)).await })
    }

    fn connection_detail<'a>(
        &'a self,
        flow_id: String,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnection> {
        Box::pin(async move { queries::connection_detail(flow_id, Some(options)).await })
    }

    fn close_connection<'a>(
        &'a self,
        flow_id: String,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnectionCloseResult> {
        Box::pin(async move { commands::close_connection(flow_id, Some(options)).await })
    }

    fn recent_connections<'a>(
        &'a self,
        list_options: Option<GuiConnectionListOptions>,
        ipc_options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnectionList> {
        Box::pin(async move { queries::recent_connections(list_options, Some(ipc_options)).await })
    }

    fn validate_config<'a>(
        &'a self,
        config: Value,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move { commands::validate_config(config, Some(options)).await })
    }

    fn set_mode<'a>(
        &'a self,
        mode: String,
        outbound: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move { commands::set_mode(mode, outbound, Some(options)).await })
    }

    #[cfg(feature = "tool-dns")]
    fn dns_lookup<'a>(
        &'a self,
        hostname: String,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move { commands::dns_lookup(hostname, Some(options)).await })
    }

    #[cfg(feature = "tool-dns")]
    fn dns_lookup_with_record_type<'a>(
        &'a self,
        hostname: String,
        record_type: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move {
            commands::dns_lookup_with_record_type(hostname, record_type, Some(options)).await
        })
    }

    #[cfg(feature = "tool-dns")]
    fn dns_cache<'a>(
        &'a self,
        domain: Option<String>,
        limit: Option<usize>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move { commands::dns_cache(domain, limit, Some(options)).await })
    }

    #[cfg(feature = "tool-dns")]
    fn fakeip_lookup<'a>(
        &'a self,
        domain: Option<String>,
        ip: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move { commands::fakeip_lookup(domain, ip, Some(options)).await })
    }

    #[cfg(feature = "tool-dns")]
    fn clear_fake_ip<'a>(
        &'a self,
        domain: Option<String>,
        ip: Option<String>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiFakeIpClearResult> {
        Box::pin(async move { commands::clear_fake_ip(domain, ip, Some(options)).await })
    }

    #[cfg(feature = "tool-route")]
    fn trace_route<'a>(
        &'a self,
        target: String,
        port: u16,
        protocol: Option<String>,
        inbound_tag: Option<String>,
        context: Option<crate::models::gui_core::TraceRouteContext>,
        options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move {
            commands::trace_route(target, port, protocol, inbound_tag, context, Some(options)).await
        })
    }

    fn sinks<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, Value> {
        Box::pin(async move { queries::sinks(Some(options)).await })
    }

    fn diagnostics<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, Value> {
        Box::pin(async move { queries::diagnostics(Some(options)).await })
    }

    fn dns_status<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        Box::pin(async move { queries::dns_status(Some(options)).await })
    }

    fn tun_status<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        Box::pin(async move { queries::tun_status(Some(options)).await })
    }

    fn tun_runtime_status<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiTunStatus> {
        Box::pin(async move { runtime::tun_status(Some(options)).await })
    }

    fn enable_tun<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        Box::pin(async move {
            commands::enable_tun(
                None,
                "10.66.0.1/30".to_string(),
                "tun-in".to_string(),
                1500,
                Some(options),
            )
            .await
        })
    }

    fn disable_tun<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        Box::pin(async move { commands::disable_tun(Some(options)).await })
    }

    fn stack_status<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        Box::pin(async move { queries::stack_status(Some(options)).await })
    }

    fn rule_status<'a>(&'a self, options: CoreIpcOptions) -> KernelFuture<'a, GuiFeatureStatus> {
        Box::pin(async move { queries::rule_status(Some(options)).await })
    }

    fn proxy_nodes_from_config(&self, config_content: &Value) -> AppResult<Vec<ConfigProxyNode>> {
        Ok(config::proxy_nodes_from_config(config_content))
    }

    fn policy_groups_from_config(&self, config_content: &Value) -> AppResult<Vec<GuiPolicyGroup>> {
        Ok(config::policy_groups_from_config(config_content))
    }

    fn outbound_kind_map(&self, config_content: &Value) -> HashMap<String, String> {
        config::outbound_kind_map(config_content)
    }
}

async fn zero_readiness_query(
    connection: &MultiplexedConnection,
    variant: &str,
    deadline: Instant,
) -> AppResult<Value> {
    let timeout = deadline.saturating_duration_since(Instant::now());
    if timeout.is_zero() {
        return Err(AppError::internal("core readiness probe timed out"));
    }
    let id = format!("znet-readiness-{variant}");
    let frame = transport::serialize_frame(
        &json!({"type": "query", "id": id, "request": {(variant): {}}}),
    )?;
    let response = connection.request(frame, id, timeout).await?;
    if response.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(AppError::core_response(response));
    }
    response
        .get("result")
        .and_then(|result| result.get(variant))
        .cloned()
        .ok_or_else(|| AppError::internal(format!("core readiness response omitted {variant}")))
}
