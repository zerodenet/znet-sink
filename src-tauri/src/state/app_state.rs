#[cfg(feature = "tool-node-probe")]
use crate::client_core::{
    ClientCoreError, ProbeJobId, ProbeTargetResult, StartProbeOutcome, StartProbeRequest,
};
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, RwLock,
};

use crate::client_core::{
    ClientCore, ClientCoreSnapshot, ClientScope, ProbeJobSnapshot, ProbeObservation, ProfileId,
    SourceStatus,
};
use crate::errors::{AppError, AppResult};
use crate::kernel::zero::adapter::TrafficSample;
use crate::models::{
    app_config::AppConfig, logs::LogEntry, proxy_config::ProxyConfig, rule_set::BuiltinRuleSet,
};
use crate::services::app_database::AppDatabase;

#[cfg(test)]
#[path = "app_state_probe_history_tests.rs"]
mod probe_history_tests;
use crate::state::sync_registry::ConfigSyncRegistry;

/// One process-wide service owner can be shared by the UI and a cold Android
/// JobService. Clones never duplicate grants, task flights or cached domain data.
#[derive(Clone)]
pub struct AppState(Arc<AppStateInner>);

// Process-local proof only. A saved row, selection or IPC discovery cannot issue it.
struct AppliedObservation {
    scope: ClientScope,
    pending_child: bool,
    instance: String,
    native_revision: Option<String>,
    since: u64,
}

impl std::ops::Deref for AppState {
    type Target = AppStateInner;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub struct AppStateInner {
    /// Distinguishes host lifetimes even when local scope counters restart at 1.
    /// Missing secure entropy disables recovery admission; no weak fallback.
    host_session_id: Option<String>,
    #[cfg(not(target_os = "android"))]
    plugins: crate::services::plugins::Host,
    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    tool_runtime: crate::services::tool_jobs::ToolRuntime,
    #[cfg(feature = "tool-node-probe")]
    probe_runtime: crate::services::probe::runtime::ProbeRuntime,
    client_core: Mutex<ClientCore>,
    /// Serializes history snapshots and publication; never hold client_core during I/O.
    probe_history_write: Mutex<()>,
    capabilities: znet_client_core::capability::Manager,
    core_event_generation: Arc<AtomicU64>,
    observations: znet_engine_client::SubscriptionOwner,
    next_record_id: AtomicU64,
    db: Arc<AppDatabase>,
    _temp_dir: Option<tempfile::TempDir>,
    app_config: RwLock<AppConfig>,
    proxy_configs: RwLock<Vec<ProxyConfig>>,
    builtin_rule_sets: RwLock<Vec<BuiltinRuleSet>>,
    sync_registry: ConfigSyncRegistry,
    pub(crate) provider_resumes: crate::services::proxy_config::ProviderResumes,
    endpoint_restoration: crate::services::endpoint_restoration::EndpointRestoration,
    diagnostic_exports: crate::services::diagnostics::DiagnosticExports,
    mobile_release_scheduler: crate::services::mobile_release_scheduler::MobileReleaseScheduler,
    runtime_bridge: znet_engine_client::bridge::RuntimeBridge,
    applied_observation: Mutex<Option<AppliedObservation>>,
    flow_closes: crate::services::flow_close::Owner,
    pub(crate) last_applied: Mutex<Option<crate::configuration::capture_apply::ConfirmedBundle>>,
    runtime_apply_lock: tokio::sync::Mutex<()>,
    logs: Mutex<Vec<LogEntry>>,
    traffic_sample: Mutex<Option<TrafficSample>>,
    runtime_host: crate::runtime_host::Host,
    zero_features_cache: Mutex<Option<ZeroFeaturesCache>>,
    unconfirmed_runtime_mode: Mutex<Option<UnconfirmedRuntimeModeState>>,
    /// Set to `true` the moment shutdown begins. Long-lived background
    /// tasks (core-process watchdog, event streams) poll this to stop
    /// restarting/reconnecting instead of fighting the shutdown sequence.
    shutting_down: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
pub(crate) struct ZeroFeaturesCache {
    pub features: Vec<String>,
    pub cached_at_unix_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnconfirmedRuntimeModeState {
    pub core_instance_id: Option<String>,
    pub profile_id: Option<String>,
    pub reason: String,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(AppConfig::default())
    }
}

impl AppState {
    #[cfg(test)]
    pub(crate) fn with_test_configs(
        app: AppConfig,
        configs: Vec<ProxyConfig>,
        active: Option<&str>,
    ) -> Self {
        let state = Self::new(app);
        for mut config in configs {
            let activate = active == Some(config.id.as_str());
            state
                .db()
                .upsert_proxy_config(&mut config, None, activate)
                .unwrap();
        }
        state.sync_memory_from_db().unwrap();
        state
    }

    #[cfg(all(test, not(target_os = "android")))]
    pub(crate) fn with_plugin_fixture(
        plugins: crate::services::plugins::Host,
        capabilities: znet_client_core::capability::Manager,
    ) -> Self {
        let mut state = Self::default();
        let inner = Arc::get_mut(&mut state.0).expect("fresh fixture state");
        inner.plugins = plugins;
        inner.capabilities = capabilities;
        state
    }
    #[cfg(not(target_os = "android"))]
    pub(crate) fn plugins(&self) -> &crate::services::plugins::Host {
        &self.plugins
    }
    pub(crate) fn capabilities(&self) -> &znet_client_core::capability::Manager {
        &self.capabilities
    }

    pub(crate) fn new(app_config: AppConfig) -> Self {
        let temp_dir = tempfile::tempdir().expect("isolated temporary data dir for AppState::new");
        let db =
            Arc::new(AppDatabase::open_in(temp_dir.path()).expect("open isolated AppDatabase"));
        let _ = db.save_app_config(&app_config);
        Self::build(
            db,
            Some(temp_dir),
            Default::default(),
            app_config,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    pub fn open_in_dir(dir: &std::path::Path) -> AppResult<Self> {
        let db = Arc::new(AppDatabase::open_in(dir)?);
        let loaded = db.load_all()?;
        Ok(Self::with_database(
            db,
            Default::default(),
            loaded.app_config,
            loaded.proxy_configs,
            Vec::new(),
            Vec::new(),
        ))
    }

    pub(crate) fn with_database(
        db: Arc<AppDatabase>,
        capabilities: znet_client_core::capability::Manager,
        app_config: AppConfig,
        proxy_configs: Vec<ProxyConfig>,
        builtin_rule_sets: Vec<BuiltinRuleSet>,
        logs: Vec<LogEntry>,
    ) -> Self {
        Self::build(
            db,
            None,
            capabilities,
            app_config,
            proxy_configs,
            builtin_rule_sets,
            logs,
        )
    }

    fn build(
        db: Arc<AppDatabase>,
        temp_dir: Option<tempfile::TempDir>,
        capabilities: znet_client_core::capability::Manager,
        app_config: AppConfig,
        proxy_configs: Vec<ProxyConfig>,
        builtin_rule_sets: Vec<BuiltinRuleSet>,
        logs: Vec<LogEntry>,
    ) -> Self {
        let next_record_id = logs.iter().map(|entry| entry.id).max().unwrap_or(0);
        let active_profile = app_config
            .active_proxy_config_id
            .as_deref()
            .and_then(|id| proxy_configs.iter().find(|p| p.id == id));
        let active_profile_id = active_profile.map(|profile| ProfileId(profile.id.clone()));
        let config_revision = config_revision(active_profile);

        Self(Arc::new(AppStateInner {
            host_session_id: new_host_session_id(),
            #[cfg(not(target_os = "android"))]
            plugins: crate::services::plugins::Host::default(),
            #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
            tool_runtime: crate::services::tool_jobs::ToolRuntime::default(),
            #[cfg(feature = "tool-node-probe")]
            probe_runtime: crate::services::probe::runtime::ProbeRuntime::default(),
            capabilities,
            client_core: Mutex::new(ClientCore::new(active_profile_id, config_revision)),
            probe_history_write: Mutex::new(()),
            core_event_generation: Arc::new(AtomicU64::default()),
            observations: znet_engine_client::SubscriptionOwner::default(),
            next_record_id: AtomicU64::new(next_record_id),
            db,
            _temp_dir: temp_dir,
            app_config: RwLock::new(app_config),
            proxy_configs: RwLock::new(proxy_configs),
            builtin_rule_sets: RwLock::new(builtin_rule_sets),
            sync_registry: ConfigSyncRegistry::default(),
            provider_resumes: Default::default(),
            endpoint_restoration:
                crate::services::endpoint_restoration::EndpointRestoration::default(),
            diagnostic_exports: crate::services::diagnostics::DiagnosticExports::default(),
            mobile_release_scheduler:
                crate::services::mobile_release_scheduler::MobileReleaseScheduler::default(),
            runtime_bridge: znet_engine_client::bridge::RuntimeBridge::default(),
            applied_observation: Mutex::new(None),
            flow_closes: crate::services::flow_close::Owner::default(),
            last_applied: Mutex::new(None),
            runtime_apply_lock: tokio::sync::Mutex::new(()),
            logs: Mutex::new(logs),
            traffic_sample: Mutex::new(None),
            runtime_host: crate::runtime_host::Host::default(),
            zero_features_cache: Mutex::new(None),
            unconfirmed_runtime_mode: Mutex::new(None),
            shutting_down: Arc::new(AtomicBool::new(false)),
        }))
    }

    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    pub(crate) fn tool_runtime(&self) -> &crate::services::tool_jobs::ToolRuntime {
        &self.tool_runtime
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn probe_runtime(&self) -> &crate::services::probe::runtime::ProbeRuntime {
        &self.probe_runtime
    }

    pub(crate) fn next_core_event_generation(&self) -> u64 {
        self.core_event_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Recovery may inspect records from another session, but must explicitly
    /// bind a new review to this session before publishing any local material.
    pub(crate) fn host_session_id(&self) -> crate::errors::AppResult<&str> {
        self.host_session_id.as_deref().ok_or_else(|| {
            crate::errors::AppError::internal(
                "无法建立安全宿主会话身份；恢复控制暂不可用，请保留原操作记录",
            )
        })
    }

    pub(crate) fn core_event_generation(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.core_event_generation)
    }

    pub(crate) fn observations(&self) -> &znet_engine_client::SubscriptionOwner {
        &self.observations
    }

    pub(crate) fn endpoint_restoration(
        &self,
    ) -> &crate::services::endpoint_restoration::EndpointRestoration {
        &self.endpoint_restoration
    }

    pub(crate) fn unconfirmed_runtime_mode(&self) -> Option<UnconfirmedRuntimeModeState> {
        self.unconfirmed_runtime_mode
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn set_unconfirmed_runtime_mode(&self, state: Option<UnconfirmedRuntimeModeState>) {
        *self
            .unconfirmed_runtime_mode
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = state;
    }

    pub(crate) fn client_core_snapshot(&self) -> ClientCoreSnapshot {
        let core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        #[allow(unused_mut)]
        let mut snapshot = core.snapshot();
        #[cfg(feature = "tool-node-probe")]
        {
            snapshot.active_probe_jobs = self
                .probe_runtime
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .list_probe_jobs(None)
                .into_iter()
                .filter(|j| !j.state.is_terminal())
                .collect();
        }
        snapshot
    }

    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    pub(crate) fn start_client_tool_job(
        &self,
        request: crate::models::tool_job::StartToolJobRequest,
    ) -> crate::errors::AppResult<crate::models::tool_job::ToolJobSnapshot> {
        self.tool_runtime.ensure_restored(self.capabilities())?;
        let core = self
            .client_core
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let snapshot = core.snapshot();
        let scope = snapshot.scope;
        if request
            .expected_scope
            .as_ref()
            .is_some_and(|expected| expected != &scope)
            || request
                .expected_client_revision
                .is_some_and(|expected| expected != snapshot.revision.0)
        {
            return Err(crate::errors::AppError::conflict(
                "tool_job",
                "",
                "任务所属配置或内核实例已变化，请在当前配置重新发起",
            ));
        }
        // Same core -> tool-runtime lock order as invalidation. Admission and
        // insertion are one client coordination boundary, not a remote-core CAS.
        self.tool_runtime
            .start(scope, request, crate::services::common::now_unix_ms())
    }

    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    pub(crate) fn cancel_client_tool_job(
        &self,
        id: crate::models::tool_job::ToolJobId,
        expected: Option<&ClientScope>,
        expected_revision: Option<u64>,
    ) -> crate::errors::AppResult<crate::models::tool_job::ToolJobSnapshot> {
        let core = self
            .client_core
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let snapshot = core.snapshot();
        let scope = snapshot.scope;
        let job = self
            .tool_runtime
            .get(id)
            .ok_or_else(|| crate::errors::AppError::not_found("tool_job", id.0.to_string()))?;
        if expected.is_some_and(|expected| expected != &scope)
            || job.scope != scope
            || expected_revision.is_some_and(|expected| expected != snapshot.revision.0)
        {
            return Err(crate::errors::AppError::conflict(
                "tool_job",
                id.0.to_string(),
                "历史任务不属于当前配置或实例，不能继续控制",
            ));
        }
        self.tool_runtime
            .cancel(id, crate::services::common::now_unix_ms())
            .ok_or_else(|| crate::errors::AppError::not_found("tool_job", id.0.to_string()))
    }

    pub(crate) fn diagnostic_exports(&self) -> &crate::services::diagnostics::DiagnosticExports {
        &self.diagnostic_exports
    }

    pub(crate) fn mobile_release_scheduler(
        &self,
    ) -> &crate::services::mobile_release_scheduler::MobileReleaseScheduler {
        &self.mobile_release_scheduler
    }

    pub(crate) fn runtime_bridge(&self) -> &znet_engine_client::bridge::RuntimeBridge {
        &self.runtime_bridge
    }

    pub(crate) fn flow_closes(&self) -> &crate::services::flow_close::Owner {
        &self.flow_closes
    }

    pub(crate) fn commit_diagnostic_capture(
        &self,
        expected: &ClientScope,
        request: crate::models::debug::CaptureRequest,
    ) -> crate::errors::AppResult<crate::models::debug::CaptureStatus> {
        let core = self
            .client_core
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if &core.snapshot().scope != expected {
            return Err(crate::errors::AppError::conflict(
                "diagnostic_capture",
                "",
                "所属配置或内核实例已变化，请重新核对捕获范围",
            ));
        }
        // Same core -> capture lock order as scope invalidation, so a start
        // cannot escape a concurrent profile/instance transition.
        crate::models::debug::capture_request(request, expected.clone())
    }

    pub(crate) fn ensure_client_scope(
        &self,
        expected: Option<&ClientScope>,
    ) -> crate::errors::AppResult<()> {
        let core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        if expected.is_some_and(|expected| expected != &core.snapshot().scope) {
            return Err(crate::errors::AppError::conflict(
                "client_scope",
                "",
                "所属配置或内核实例已变化，请刷新后重选",
            ));
        }
        Ok(())
    }

    /// Client lifecycle generation also rejects A -> B -> A when a content
    /// digest is reused. This is not a remote kernel transaction precondition.
    pub(crate) fn ensure_client_scope_generation(
        &self,
        expected: &ClientScope,
        generation: u64,
    ) -> crate::errors::AppResult<()> {
        let core = self
            .client_core
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let snapshot = core.snapshot();
        if &snapshot.scope != expected || snapshot.scope_generation.0 != generation {
            return Err(crate::errors::AppError::conflict(
                "client_scope",
                "",
                "配置或实例代次已变化，请重新预览原范围",
            ));
        }
        Ok(())
    }

    /// Fence a bounded synchronous local publication against lifecycle events.
    /// Acquire any profile/subscription/rule guards before this call. The
    /// callback may publish local storage and settings, but must not await,
    /// emit events, or call a method that locks client_core. Notify the client
    /// of a committed configuration only after this fence and data guards drop.
    pub(crate) fn with_client_scope_generation<T>(
        &self,
        expected: &ClientScope,
        generation: u64,
        publish: impl FnOnce() -> crate::errors::AppResult<T>,
    ) -> crate::errors::AppResult<T> {
        let core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = core.snapshot();
        if &snapshot.scope != expected || snapshot.scope_generation.0 != generation {
            return Err(crate::errors::AppError::conflict(
                "client_scope",
                "",
                "配置或实例代次已变化，未发布本地材料；请保留草稿并重新核对",
            ));
        }
        let result = publish();
        drop(core);
        result
    }

    pub(crate) fn bind_runtime_bridge(
        &self,
        expected: &ClientScope,
        binding: znet_engine_client::bridge::RuntimeBinding,
    ) -> crate::errors::AppResult<()> {
        let core = self
            .client_core
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if &core.snapshot().scope != expected {
            return Err(crate::errors::AppError::conflict(
                "runtime_bridge",
                "",
                "所属配置或实例已变化，请重新核对",
            ));
        }
        // Scope transitions acquire the same core -> bridge lock order. A
        // discovery reply cannot rebind an invalidated old client scope.
        self.runtime_bridge
            .bind(binding)
            .map_err(|_| crate::errors::AppError::internal("控制通道身份不完整"))
    }

    pub(crate) fn client_core_configuration_committed(&self, active_profile: Option<&ProxyConfig>) {
        let mut core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        core.configuration_committed(
            active_profile.map(|profile| ProfileId(profile.id.clone())),
            config_revision(active_profile),
            crate::services::common::now_unix_ms(),
        );
        crate::models::debug::invalidate_capture_scope(&core.snapshot().scope);
        self.runtime_bridge.invalidate();
        #[cfg(feature = "tool-node-probe")]
        self.probe_runtime.invalidate(
            crate::client_core::ProbeJobState::InvalidatedByConfigChange,
            crate::services::common::now_unix_ms(),
        );
        #[cfg(feature = "tool-node-probe")]
        self.checkpoint_probe_jobs();
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        self.tool_runtime.invalidate(
            crate::models::tool_job::ToolJobState::InvalidatedByConfigChange,
            crate::services::common::now_unix_ms(),
        );
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        self.checkpoint_tool_jobs();
    }

    pub(crate) fn client_core_instance_started(&self) {
        let mut core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        core.core_instance_started(crate::services::common::now_unix_ms());
        // Desktop startup applies before publishing the new local generation.
        if let Ok(mut guard) = self.applied_observation.lock() {
            if let Some(proof) = guard.as_mut().filter(|proof| proof.pending_child) {
                proof.scope.core_instance_id = core.snapshot().scope.core_instance_id;
                proof.pending_child = false;
            } else {
                *guard = None;
            }
        }
        crate::models::debug::invalidate_capture_scope(&core.snapshot().scope);
        self.runtime_bridge.invalidate();
        #[cfg(feature = "tool-node-probe")]
        self.probe_runtime.invalidate(
            crate::client_core::ProbeJobState::InvalidatedByCoreRestart,
            crate::services::common::now_unix_ms(),
        );
        #[cfg(feature = "tool-node-probe")]
        self.checkpoint_probe_jobs();
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        self.tool_runtime.invalidate(
            crate::models::tool_job::ToolJobState::InvalidatedByCoreRestart,
            crate::services::common::now_unix_ms(),
        );
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        self.checkpoint_tool_jobs();
    }

    pub(crate) fn client_core_instance_lost(&self) {
        let mut core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        self.clear_observation_binding();
        core.core_instance_lost(crate::services::common::now_unix_ms());
        crate::models::debug::invalidate_capture_scope(&core.snapshot().scope);
        self.runtime_bridge.invalidate();
        #[cfg(feature = "tool-node-probe")]
        self.probe_runtime.invalidate(
            crate::client_core::ProbeJobState::InvalidatedByCoreRestart,
            crate::services::common::now_unix_ms(),
        );
        #[cfg(feature = "tool-node-probe")]
        self.checkpoint_probe_jobs();
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        self.tool_runtime.invalidate(
            crate::models::tool_job::ToolJobState::InvalidatedByCoreRestart,
            crate::services::common::now_unix_ms(),
        );
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        self.checkpoint_tool_jobs();
    }

    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    fn checkpoint_tool_jobs(&self) {
        if let Err(error) = self.tool_runtime.checkpoint(&self.capabilities) {
            crate::services::file_logger::line(&format!(
                "tool jobs: failed to persist invalidation: {}",
                error.message
            ));
        }
    }

    pub(crate) fn set_client_core_source_status(&self, status: SourceStatus) {
        self.client_core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .set_source_status(status);
    }

    #[cfg(all(feature = "tool-node-probe", test))]
    pub(crate) fn start_client_probe(
        &self,
        request: StartProbeRequest,
    ) -> Result<StartProbeOutcome, ClientCoreError> {
        self.start_client_probe_scoped(request, None)
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn start_client_probe_scoped(
        &self,
        request: StartProbeRequest,
        expected_scope: Option<&ClientScope>,
    ) -> Result<StartProbeOutcome, ClientCoreError> {
        self.probe_runtime
            .ensure_restored(self)
            .map_err(|error| ClientCoreError {
                code: error.code.into(),
                message: error.message,
            })?;
        let mut core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        let scope = core.snapshot().scope;
        if expected_scope.is_some_and(|expected| expected != &scope) {
            return Err(ClientCoreError {
                code: "stale_probe_scope".into(),
                message: "测速所属配置或内核实例已变化，请在当前配置重新发起".into(),
            });
        }
        let outcome =
            self.probe_runtime
                .start(&scope, request, crate::services::common::now_unix_ms())?;
        if outcome.created {
            core.advance_snapshot();
        }
        Ok(outcome)
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn record_client_probe_result(
        &self,
        id: ProbeJobId,
        scope: &ClientScope,
        result: ProbeTargetResult,
    ) -> Option<ProbeJobSnapshot> {
        self.record_client_probe_result_in_memory(id, scope, result)?;
        self.persist_client_probe_results();
        self.get_client_probe_job(id)
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn record_client_probe_result_in_memory(
        &self,
        id: ProbeJobId,
        scope: &ClientScope,
        result: ProbeTargetResult,
    ) -> Option<crate::client_core::ProbeJobState> {
        {
            let mut core = self
                .client_core
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if &core.snapshot().scope != scope {
                return None;
            }
            let mut jobs = self
                .probe_runtime
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let updated = jobs.record_host_probe_result_state(id, scope, result);
            for observation in jobs.take_observations() {
                core.record_observation(observation);
            }
            if updated.is_some() {
                core.advance_snapshot();
            }
            updated
        }
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn persist_client_probe_results(&self) {
        self.persist_probe_history_report();
        self.checkpoint_probe_jobs();
    }

    fn persist_probe_history_with(
        &self,
        save: impl FnOnce(&[ProbeObservation]) -> AppResult<()>,
    ) -> AppResult<()> {
        let _writer = self
            .probe_history_write
            .lock()
            .map_err(|_| AppError::internal("probe history writer lock poisoned"))?;
        let observations = self
            .client_core
            .lock()
            .map_err(|_| AppError::internal("probe history state lock poisoned"))?
            .observations(None);
        save(&observations)
    }

    fn persist_probe_history_report(&self) {
        if let Err(error) = self.persist_probe_history_with(|observations| {
            crate::services::probe_history::save_to_dir(self.db.data_dir(), observations)
        }) {
            // Report only the error category; history and local paths are private.
            crate::services::file_logger::line(&format!(
                "probe history save failed: {}",
                error.code
            ));
        }
    }

    pub(crate) fn record_client_probe_observation(&self, observation: ProbeObservation) -> bool {
        let recorded = {
            let mut core = self
                .client_core
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            core.record_observation(observation)
        };
        if recorded {
            self.persist_probe_history_report();
        }
        recorded
    }

    pub(crate) fn client_probe_observations_for_config(
        &self,
        scope: &ClientScope,
    ) -> Vec<ProbeObservation> {
        self.client_core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .observations_for_config(scope)
    }

    /// Read scope, revision-filtered history and exclusion counts under one owner lock.
    pub(crate) fn current_client_probe_history(
        &self,
    ) -> (ClientScope, Vec<ProbeObservation>, (usize, usize)) {
        let core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        let scope = core.snapshot().scope;
        let observations = core.observations_for_config(&scope);
        let diagnostics = core.observation_scope_misses(&scope);
        (scope, observations, diagnostics)
    }

    pub(crate) fn restore_client_probe_observations(&self, observations: Vec<ProbeObservation>) {
        self.client_core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .restore_observations(observations);
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn get_client_probe_job(&self, id: ProbeJobId) -> Option<ProbeJobSnapshot> {
        self.probe_runtime
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_probe_job(id)
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn get_client_probe_job_since(
        &self,
        id: ProbeJobId,
        since: usize,
    ) -> Option<ProbeJobSnapshot> {
        self.probe_runtime
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_probe_job_since(id, since)
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn client_probe_job_state(
        &self,
        id: ProbeJobId,
    ) -> Option<crate::client_core::ProbeJobState> {
        self.probe_runtime
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .probe_job_state(id)
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn client_probe_job_deadline_at_unix_ms(&self, id: ProbeJobId) -> Option<u64> {
        self.probe_runtime
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .probe_job_deadline_at_unix_ms(id)
    }

    pub(crate) fn list_client_probe_jobs(
        &self,
        profile_id: Option<String>,
    ) -> Vec<ProbeJobSnapshot> {
        #[cfg(feature = "tool-node-probe")]
        {
            let profile_id = profile_id.map(ProfileId);
            self.probe_runtime
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .list_probe_jobs(profile_id.as_ref())
        }
        #[cfg(not(feature = "tool-node-probe"))]
        {
            let _ = profile_id;
            Vec::new()
        }
    }

    #[cfg(all(feature = "tool-node-probe", any(target_os = "android", test)))]
    pub(crate) fn fail_client_probe_start(&self, id: ProbeJobId) -> Option<ProbeJobSnapshot> {
        let mut core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        let updated = self
            .probe_runtime
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .fail_probe_start(id, crate::services::common::now_unix_ms())?;
        self.probe_runtime.cancel_execution(id);
        core.advance_snapshot();
        Some(updated)
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn cancel_client_probe(&self, id: ProbeJobId) -> Option<ProbeJobSnapshot> {
        let mut core = self.client_core.lock().unwrap_or_else(|e| e.into_inner());
        self.probe_runtime.cancel_execution(id);
        let updated = self
            .probe_runtime
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancel_probe(id, crate::services::common::now_unix_ms());
        if updated.is_some() {
            core.advance_snapshot();
        }
        drop(core);
        if updated.is_some() {
            self.checkpoint_probe_jobs();
        }
        updated
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn timeout_client_probe(&self, id: ProbeJobId) -> Option<ProbeJobSnapshot> {
        let (updated, persist_history) = {
            let mut core = self
                .client_core
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            self.probe_runtime.cancel_execution(id);
            let mut jobs = self
                .probe_runtime
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let updated = jobs.timeout_probe(id, crate::services::common::now_unix_ms());
            for observation in jobs.take_observations() {
                core.record_observation(observation);
            }
            if updated.is_some() {
                core.advance_snapshot();
            }
            let persist_history = updated
                .as_ref()
                .is_some_and(|job| job.state == crate::client_core::ProbeJobState::TimedOut);
            (updated, persist_history)
        };
        if persist_history {
            self.persist_probe_history_report();
        }
        if updated.is_some() {
            self.checkpoint_probe_jobs();
        }
        updated
    }

    #[cfg(feature = "tool-node-probe")]
    pub(crate) fn checkpoint_probe_jobs(&self) {
        if let Err(error) = self.probe_runtime.checkpoint(self) {
            crate::services::file_logger::line(&format!(
                "probe jobs: failed to persist transition: {}",
                error.message
            ));
        }
    }

    pub(crate) fn next_core_process_monitor_generation(&self) -> u64 {
        self.runtime_host.advance_generation()
    }

    pub(crate) fn core_process_monitor_generation(&self) -> u64 {
        self.runtime_host.generation()
    }

    /// Return the confirmed local HTTP proxy listener owned by this platform's
    /// managed runtime (desktop child process or mobile native runtime).
    pub(crate) fn owned_managed_http_proxy(
        &self,
    ) -> Option<crate::runtime_host::OwnedManagedHttpProxy> {
        if crate::mobile_host::snapshot().mobile {
            crate::mobile_host::owned_managed_http_proxy()
        } else {
            self.runtime_host.owned_http_proxy()
        }
    }

    pub(crate) fn begin_managed_proxy_dial(
        &self,
        expected: &crate::runtime_host::OwnedManagedHttpProxy,
    ) -> Option<crate::runtime_host::ManagedProxyDialGuard> {
        if crate::mobile_host::snapshot().mobile {
            crate::mobile_host::begin_managed_proxy_dial(expected)
        } else {
            self.runtime_host.begin_managed_proxy_dial(expected)
        }
    }

    pub(crate) fn is_suspended_or_retired_managed_proxy_url(&self, proxy_url: &str) -> bool {
        if crate::mobile_host::snapshot().mobile {
            false
        } else {
            self.runtime_host
                .is_suspended_or_retired_managed_proxy_url(proxy_url)
        }
    }

    pub(crate) fn next_record_id(&self) -> u64 {
        self.next_record_id.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn db(&self) -> &Arc<AppDatabase> {
        &self.db
    }

    pub(crate) fn sync_registry(&self) -> &ConfigSyncRegistry {
        &self.sync_registry
    }

    pub(crate) fn app_config(&self) -> &RwLock<AppConfig> {
        &self.app_config
    }

    pub(crate) fn proxy_configs(&self) -> &RwLock<Vec<ProxyConfig>> {
        &self.proxy_configs
    }

    pub(crate) fn builtin_rule_sets(&self) -> &RwLock<Vec<BuiltinRuleSet>> {
        &self.builtin_rule_sets
    }

    pub fn get_app_config(&self) -> AppResult<AppConfig> {
        self.app_config
            .read()
            .map(|guard| guard.clone())
            .map_err(|_| AppError::internal("app_config read lock poisoned"))
    }

    pub fn get_proxy_configs(&self) -> AppResult<Vec<ProxyConfig>> {
        self.proxy_configs
            .read()
            .map(|guard| guard.clone())
            .map_err(|_| AppError::internal("proxy_configs read lock poisoned"))
    }

    pub fn get_proxy_config(&self, id: &str) -> AppResult<Option<ProxyConfig>> {
        self.proxy_configs
            .read()
            .map(|guard| guard.iter().find(|p| p.id == id).cloned())
            .map_err(|_| AppError::internal("proxy_configs read lock poisoned"))
    }

    pub fn get_active_proxy_config(&self) -> AppResult<Option<ProxyConfig>> {
        self.snapshot_app_and_active().map(|(_, active)| active)
    }

    pub(crate) fn snapshot_app_and_active(&self) -> AppResult<(AppConfig, Option<ProxyConfig>)> {
        // Keep the same lock order as publication so a reader cannot pair a
        // new selection with the previous collection (or vice versa).
        let app = self
            .app_config
            .read()
            .map_err(|_| AppError::internal("app_config read lock poisoned"))?;
        let active = match app.active_proxy_config_id.as_deref() {
            Some(id) => self.get_proxy_config(id)?,
            None => None,
        };
        Ok((app.clone(), active))
    }

    pub(crate) fn get_builtin_rule_sets(&self) -> AppResult<Vec<BuiltinRuleSet>> {
        self.builtin_rule_sets
            .read()
            .map(|guard| guard.clone())
            .map_err(|_| AppError::internal("builtin_rule_sets read lock poisoned"))
    }

    fn reload_memory_from_db(&self) -> AppResult<Option<ProxyConfig>> {
        // Serialize the read and publication with settings writes.
        let mut app = self
            .app_config
            .write()
            .map_err(|_| AppError::internal("app_config write lock poisoned"))?;
        let loaded = self.db.load_all()?;
        let active_ref = loaded
            .app_config
            .active_proxy_config_id
            .as_deref()
            .and_then(|id| loaded.proxy_configs.iter().find(|p| p.id == id))
            .cloned();
        let mut configs = self
            .proxy_configs
            .write()
            .map_err(|_| AppError::internal("proxy_configs write lock poisoned"))?;
        *configs = loaded.proxy_configs;
        *app = loaded.app_config;
        drop(configs);
        drop(app);
        Ok(active_ref)
    }

    /// Reserve both publication locks before consuming an intent. A poisoned
    /// mirror or unreadable transaction must leave the reservation intact.
    pub(crate) fn commit_profiles<T>(
        &self,
        write: impl FnOnce(&AppDatabase) -> AppResult<crate::services::app_database::ProfileCommit<T>>,
    ) -> AppResult<T> {
        let mut app = self
            .app_config
            .write()
            .map_err(|_| AppError::internal("app_config write lock poisoned"))?;
        let mut configs = self
            .proxy_configs
            .write()
            .map_err(|_| AppError::internal("proxy_configs write lock poisoned"))?;
        let saved = write(&self.db)?;
        *app = saved.app;
        *configs = saved.configs;
        let active = app
            .active_proxy_config_id
            .as_ref()
            .and_then(|id| configs.iter().find(|row| &row.id == id))
            .cloned();
        drop(configs);
        drop(app);
        self.client_core_configuration_committed(active.as_ref());
        Ok(saved.value)
    }

    pub fn sync_memory_from_db(&self) -> AppResult<()> {
        let active_ref = self.reload_memory_from_db()?;
        self.client_core_configuration_committed(active_ref.as_ref());
        Ok(())
    }

    /// Refresh in-memory `AppConfig` / `ProxyConfig` mirrors after recording a
    /// live selector choice. Runtime policy selection does not change the
    /// active configuration document or reload the kernel, so it must not
    /// advance `ClientCore`'s configuration scope or invalidate active probes
    /// and probe history.
    pub fn sync_selection_memory_from_db(&self) -> AppResult<()> {
        let _ = self.reload_memory_from_db()?;
        Ok(())
    }

    fn clear_observation_binding(&self) {
        *self
            .applied_observation
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(crate) fn invalidate_observation(&self) {
        self.clear_observation_binding();
        #[cfg(feature = "tool-node-probe")]
        self.probe_runtime.invalidate(
            crate::client_core::ProbeJobState::InvalidatedByConfigChange,
            crate::services::common::now_unix_ms(),
        );
    }

    pub(crate) fn bind_observation(
        &self,
        candidate: &ProxyConfig,
        instance: &str,
        native_revision: Option<&str>,
        pending_child: bool,
    ) {
        let mut scope = self.client_core_snapshot().scope;
        scope.profile_id = Some(ProfileId(candidate.id.clone()));
        scope.config_revision = config_revision(Some(candidate));
        let proof = AppliedObservation {
            scope,
            pending_child,
            instance: instance.to_owned(),
            native_revision: native_revision.map(str::to_owned),
            since: crate::services::common::now_unix_ms(),
        };
        *self
            .applied_observation
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(proof);
    }

    pub(crate) fn observation_since(
        &self,
        scope: &ClientScope,
        instance: &str,
        native_revision: Option<&str>,
    ) -> Option<u64> {
        let guard = self.applied_observation.lock().ok()?;
        let proof = guard.as_ref()?;
        (!proof.pending_child
            && &proof.scope == scope
            && !instance.trim().is_empty()
            && proof.instance == instance
            && proof.native_revision.as_deref() == native_revision
            && native_revision.is_none_or(|v| !v.trim().is_empty()))
        .then_some(proof.since)
    }

    pub(crate) fn record_applied_scope(&self, profile_id: Option<String>) -> AppResult<()> {
        let active = match profile_id.as_deref() {
            Some(id) => self.get_proxy_config(id)?,
            None => None,
        };
        self.client_core_configuration_committed(active.as_ref());
        Ok(())
    }

    pub(crate) fn runtime_apply_lock(&self) -> &tokio::sync::Mutex<()> {
        &self.runtime_apply_lock
    }

    pub(crate) fn proxy_config_operation(&self) -> &tokio::sync::Mutex<()> {
        &self.runtime_apply_lock
    }

    pub(crate) fn logs(&self) -> &Mutex<Vec<LogEntry>> {
        &self.logs
    }

    pub(crate) fn traffic_sample(&self) -> &Mutex<Option<TrafficSample>> {
        &self.traffic_sample
    }

    pub(crate) fn runtime_host(&self) -> &crate::runtime_host::Host {
        &self.runtime_host
    }

    pub(crate) fn zero_features_cache(&self) -> &Mutex<Option<ZeroFeaturesCache>> {
        &self.zero_features_cache
    }

    /// Returns `true` once shutdown has begun.
    pub(crate) fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// Cloneable handle to the shutdown flag, so shutdown callbacks
    /// registered in `lib.rs` (which can't borrow `AppState`) can flip it.
    pub(crate) fn shutting_down_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.shutting_down)
    }
}

fn new_host_session_id() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn config_revision(profile: Option<&ProxyConfig>) -> crate::client_core::ConfigRevision {
    let Some(profile) = profile else {
        return crate::client_core::ConfigRevision(0);
    };
    let bytes = serde_json::to_vec(&(
        &profile.id,
        &profile.content,
        &profile.rule_sets,
        &profile.endpoint_preferences,
        profile.dns_preference,
        profile.preserve_rules,
    ))
    .unwrap_or_default();
    let digest = Sha256::digest(bytes);
    crate::client_core::ConfigRevision(u64::from_be_bytes(
        digest[..8].try_into().expect("sha256 prefix length"),
    ))
}

#[cfg(test)]
mod tests {
    use super::AppState;
    use crate::models::{
        logs::{LogEntry, LogLevel, LogSource},
        proxy_config::{ProxyConfig, ProxyConfigCapabilities},
    };

    #[test]
    fn host_recreation_with_identical_local_counters_has_a_distinct_session() {
        let first = AppState::default();
        let second = AppState::default();
        assert_eq!(
            first.client_core_snapshot().scope,
            second.client_core_snapshot().scope
        );
        assert_eq!(
            first.client_core_snapshot().scope_generation,
            second.client_core_snapshot().scope_generation
        );
        assert_ne!(
            first.host_session_id().unwrap(),
            second.host_session_id().unwrap()
        );
        assert_eq!(first.host_session_id().unwrap().len(), 32);
    }

    #[test]
    fn missing_secure_host_identity_rejects_recovery_admission() {
        let mut state = AppState::default();
        std::sync::Arc::get_mut(&mut state.0)
            .unwrap()
            .host_session_id = None;
        assert!(state.host_session_id().is_err());
        let _ = state.client_core_snapshot();
    }

    #[test]
    fn concurrent_host_identity_reads_share_the_same_session() {
        let state = std::sync::Arc::new(AppState::default());
        let original = state.host_session_id().unwrap().to_owned();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let state = std::sync::Arc::clone(&state);
                std::thread::spawn(move || state.host_session_id().unwrap().to_owned())
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), original);
        }
    }

    #[test]
    fn host_session_child_process_probe() {
        let Some(output) = std::env::var_os("ZNET_TEST_HOST_SESSION_OUTPUT") else {
            return;
        };
        let state = AppState::default();
        let snapshot = state.client_core_snapshot();
        let metadata = serde_json::json!({
            "session": state.host_session_id().unwrap(),
            "scope": snapshot.scope,
            "generation": snapshot.scope_generation.0,
        });
        std::fs::write(output, serde_json::to_vec(&metadata).unwrap()).unwrap();
    }

    #[test]
    fn actual_host_process_restart_cannot_reuse_scope_counter_as_session_identity() {
        let directory = tempfile::tempdir().unwrap();
        let mut snapshots = Vec::new();
        for index in 0..2 {
            let output = directory.path().join(format!("owner-{index}.json"));
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "state::app_state::tests::host_session_child_process_probe",
                    "--test-threads=1",
                ])
                .env("ZNET_TEST_HOST_SESSION_OUTPUT", &output)
                .output()
                .unwrap();
            assert!(child.status.success(), "host identity child process failed");
            snapshots.push(
                serde_json::from_slice::<serde_json::Value>(&std::fs::read(output).unwrap())
                    .unwrap(),
            );
        }
        assert_eq!(snapshots[0]["scope"], snapshots[1]["scope"]);
        assert_eq!(snapshots[0]["generation"], snapshots[1]["generation"]);
        assert_ne!(snapshots[0]["session"], snapshots[1]["session"]);
    }

    #[test]
    fn next_record_id_continues_after_loaded_logs() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        {
            let mut logs = state.logs().lock().unwrap();
            logs.push(LogEntry {
                diagnostic_event: None,
                id: 2,
                source: LogSource::App,
                level: LogLevel::Info,
                message: "a".to_string(),
                fields: None,
                occurred_at_unix_ms: 1,
            });
            logs.push(LogEntry {
                diagnostic_event: None,
                id: 7,
                source: LogSource::Core,
                level: LogLevel::Error,
                message: "b".to_string(),
                fields: None,
                occurred_at_unix_ms: 2,
            });
        }
        assert!(state.next_record_id() >= 1);
    }

    #[test]
    fn active_proxy_config_is_singleton_in_app_config() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let mut a = proxy_profile("a");
        let mut b = proxy_profile("b");
        state.db().upsert_proxy_config(&mut a, None, false).unwrap();
        state.db().upsert_proxy_config(&mut b, None, true).unwrap();
        state.sync_memory_from_db().unwrap();

        assert_eq!(
            state
                .get_app_config()
                .unwrap()
                .active_proxy_config_id
                .as_deref(),
            Some("b")
        );
        assert_eq!(state.get_active_proxy_config().unwrap().unwrap().id, "b");
    }

    #[test]
    fn loaded_proxy_configs_preserve_explicitly_stopped_selection() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let mut a = proxy_profile("a");
        let mut b = proxy_profile("b");
        state.db().upsert_proxy_config(&mut a, None, false).unwrap();
        state.db().upsert_proxy_config(&mut b, None, false).unwrap();
        state.sync_memory_from_db().unwrap();

        assert!(state.get_active_proxy_config().unwrap().is_none());
        assert!(state.client_core_snapshot().scope.profile_id.is_none());
    }

    #[test]
    fn core_process_monitor_generation_advances_monotonically() {
        let state = AppState::default();

        assert_eq!(state.core_process_monitor_generation(), 0);
        assert_eq!(state.next_core_process_monitor_generation(), 1);
        assert_eq!(state.core_process_monitor_generation(), 1);
        assert_eq!(state.next_core_process_monitor_generation(), 2);
        assert_eq!(state.core_process_monitor_generation(), 2);
    }

    #[test]
    fn old_same_tag_configuration_scope_is_rejected_before_control() {
        let state = AppState::default();
        let old = state.client_core_snapshot().scope;
        assert!(state.ensure_client_scope(Some(&old)).is_ok());
        {
            let mut core = state.client_core.lock().unwrap();
            core.configuration_committed(
                Some(crate::client_core::ProfileId("new".into())),
                crate::client_core::ConfigRevision(7),
                1,
            );
        }
        assert!(state.ensure_client_scope(Some(&old)).is_err());
        let current = state.client_core_snapshot().scope;
        assert!(state.ensure_client_scope(Some(&current)).is_ok());
        state.client_core.lock().unwrap().core_instance_started(2);
        assert!(state.ensure_client_scope(Some(&current)).is_err());
        assert!(state.ensure_client_scope(None).is_ok());
    }

    #[cfg(feature = "tool-node-probe")]
    #[test]
    fn delayed_probe_targets_cannot_start_in_replacement_configuration() {
        let state = AppState::default();
        let old = state.client_core_snapshot().scope;
        state.client_core.lock().unwrap().configuration_committed(
            Some(crate::client_core::ProfileId("new".into())),
            crate::client_core::ConfigRevision(7),
            1,
        );
        let request = crate::client_core::StartProbeRequest {
            kind: crate::client_core::ProbeJobKind::Outbound,
            target_tags: vec!["same-tag".into()],
            timeout_ms: Some(30_000),
        };
        let error = state
            .start_client_probe_scoped(request, Some(&old))
            .unwrap_err();
        assert_eq!(error.code, "stale_probe_scope");
        assert!(state.list_client_probe_jobs(None).is_empty());
    }

    #[test]
    fn diagnostic_start_after_scope_change_is_rejected_before_global_capture() {
        let state = AppState::default();
        let old = state.client_core_snapshot().scope;
        state.client_core.lock().unwrap().core_instance_started(1);
        let request = serde_json::from_value(serde_json::json!({
            "action": "start", "durationSeconds": 1, "capacityMiB": 1
        }))
        .unwrap();
        let error = state.commit_diagnostic_capture(&old, request).unwrap_err();
        assert_eq!(error.code, "conflict");
    }

    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    #[test]
    fn stale_tool_start_is_rejected_before_id_allocation_and_cannot_cancel_old_history() {
        use crate::models::tool_job::{StartToolJobRequest, ToolJobKind, ToolJobState};
        let state = AppState::default();
        let original = state.client_core_snapshot().scope;
        let request = |scope| StartToolJobRequest {
            expected_scope: Some(scope),
            expected_client_revision: None,
            kind: ToolJobKind::DnsCache,
            params: serde_json::json!({"limit": 50}),
            timeout_ms: None,
        };
        let first = state
            .start_client_tool_job(request(original.clone()))
            .unwrap();
        assert_eq!(first.id.0, 1);
        state.client_core.lock().unwrap().configuration_committed(
            Some(crate::client_core::ProfileId("replacement".into())),
            crate::client_core::ConfigRevision(7),
            1,
        );
        assert_eq!(
            state
                .start_client_tool_job(request(original.clone()))
                .unwrap_err()
                .code,
            "conflict"
        );
        assert_eq!(state.tool_runtime.list(None).len(), 1);
        let replacement = state.client_core_snapshot().scope;
        assert_eq!(
            state
                .cancel_client_tool_job(first.id, Some(&replacement), None)
                .unwrap_err()
                .code,
            "conflict"
        );
        assert_eq!(
            state.tool_runtime.get(first.id).unwrap().state,
            ToolJobState::Queued
        );
        let second = state
            .start_client_tool_job(request(replacement.clone()))
            .unwrap();
        assert_eq!(second.id.0, 2);
        assert_eq!(
            state
                .cancel_client_tool_job(second.id, Some(&replacement), None)
                .unwrap()
                .state,
            ToolJobState::Cancelled
        );
        state.client_core.lock().unwrap().core_instance_started(2);
        assert_eq!(
            state
                .start_client_tool_job(request(replacement.clone()))
                .unwrap_err()
                .code,
            "conflict"
        );
        assert_eq!(
            state
                .cancel_client_tool_job(second.id, Some(&replacement), None)
                .unwrap_err()
                .code,
            "conflict"
        );
    }

    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    #[test]
    fn same_profile_tool_revision_change_rejects_old_request_without_rebinding() {
        use crate::models::tool_job::StartToolJobRequest;
        let state = AppState::default();
        let original = state.client_core_snapshot().scope;
        state.client_core.lock().unwrap().configuration_committed(
            original.profile_id.clone(),
            crate::client_core::ConfigRevision(u64::MAX),
            1,
        );
        let request: StartToolJobRequest = serde_json::from_value(serde_json::json!({
            "expectedScope": original, "kind":"dns_lookup", "params":{"hostname":"same.example"}
        }))
        .unwrap();
        assert_eq!(
            state.start_client_tool_job(request).unwrap_err().code,
            "conflict"
        );
        assert!(state.tool_runtime.list(None).is_empty());
        let current = state.client_core_snapshot().scope;
        let request: StartToolJobRequest = serde_json::from_value(serde_json::json!({
            "expectedScope": current, "kind":"dns_lookup", "params":{"hostname":"same.example"}
        }))
        .unwrap();
        assert_eq!(
            state
                .start_client_tool_job(request)
                .unwrap()
                .scope
                .config_revision,
            crate::client_core::ConfigRevision(u64::MAX)
        );
    }

    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    #[test]
    fn tool_snapshot_revision_rejects_aba_before_queue_allocation_and_old_cancel() {
        use crate::models::tool_job::{StartToolJobRequest, ToolJobState};
        let state = AppState::default();
        let before = state.client_core_snapshot();
        {
            let mut core = state.client_core.lock().unwrap();
            core.configuration_committed(
                Some(crate::client_core::ProfileId("B".into())),
                crate::client_core::ConfigRevision(7),
                1,
            );
            core.configuration_committed(
                before.scope.profile_id.clone(),
                before.scope.config_revision,
                2,
            );
        }
        assert_eq!(state.client_core_snapshot().scope, before.scope);
        let stale: StartToolJobRequest = serde_json::from_value(serde_json::json!({
            "kind":"dns_cache", "params":{"limit":50}, "expectedScope":before.scope,
            "expectedClientRevision":before.revision,
        }))
        .unwrap();
        assert_eq!(
            state.start_client_tool_job(stale).unwrap_err().code,
            "conflict"
        );
        assert!(state.tool_runtime.list(None).is_empty());
        let current = state.client_core_snapshot();
        let fresh: StartToolJobRequest = serde_json::from_value(serde_json::json!({
            "kind":"dns_cache", "params":{"limit":50}, "expectedScope":current.scope,
            "expectedClientRevision":current.revision,
        }))
        .unwrap();
        let job = state.start_client_tool_job(fresh).unwrap();
        assert_eq!(job.id.0, 1);
        assert_eq!(
            state
                .cancel_client_tool_job(job.id, Some(&before.scope), Some(before.revision.0))
                .unwrap_err()
                .code,
            "conflict"
        );
        assert_eq!(
            state.tool_runtime.get(job.id).unwrap().state,
            ToolJobState::Queued
        );
    }

    #[test]
    fn local_publication_scope_fence_refuses_aba_before_any_write() {
        let state = AppState::default();
        let before = state.client_core_snapshot();
        state.client_core_configuration_committed(Some(&proxy_profile("other")));
        state.client_core_configuration_committed(None);
        assert_eq!(state.client_core_snapshot().scope, before.scope);
        let writes = std::cell::Cell::new(0);
        let result =
            state.with_client_scope_generation(&before.scope, before.scope_generation.0, || {
                writes.set(writes.get() + 1);
                Ok(())
            });
        assert_eq!(result.unwrap_err().code, "conflict");
        assert_eq!(writes.get(), 0);
    }

    #[test]
    fn local_publication_scope_fence_holds_lifecycle_events_until_publish_finishes() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        };
        let state = AppState::default();
        let before = state.client_core_snapshot();
        let published = AtomicBool::new(false);
        let (attempted, attempted_rx) = mpsc::channel();
        let (completed, completed_rx) = mpsc::channel();
        std::thread::scope(|threads| {
            let mut worker = None;
            state
                .with_client_scope_generation(&before.scope, before.scope_generation.0, || {
                    // A deterministic assertion of the actual lifecycle lock,
                    // followed by a real lifecycle event on another thread.
                    assert!(state.client_core.try_lock().is_err());
                    worker = Some(threads.spawn(|| {
                        attempted.send(()).unwrap();
                        state.client_core_instance_started();
                        assert!(published.load(Ordering::SeqCst));
                        completed.send(()).unwrap();
                    }));
                    attempted_rx
                        .recv_timeout(std::time::Duration::from_secs(5))
                        .unwrap();
                    assert!(matches!(
                        completed_rx.try_recv(),
                        Err(mpsc::TryRecvError::Empty)
                    ));
                    published.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .unwrap();
            worker.unwrap().join().unwrap();
        });
        completed_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_ne!(
            state.client_core_snapshot().scope_generation,
            before.scope_generation
        );
    }

    #[test]
    fn local_publication_scope_fence_preserves_failure_and_releases_lifecycle_lock() {
        let state = AppState::default();
        let before = state.client_core_snapshot();
        let result: crate::errors::AppResult<()> =
            state.with_client_scope_generation(&before.scope, before.scope_generation.0, || {
                Err(crate::errors::AppError::internal("publication failed"))
            });
        assert_eq!(result.unwrap_err().message, "publication failed");
        assert!(state.client_core.try_lock().is_ok());
        state.client_core_instance_started();
        assert_ne!(
            state.client_core_snapshot().scope_generation,
            before.scope_generation
        );
    }

    #[test]
    fn recording_active_selection_preserves_client_scope_and_probe_observations() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let mut profile = proxy_profile("active-profile");
        profile.content = Some(serde_json::json!({
            "outbounds": [
                { "tag": "node-a", "type": "direct" },
                { "tag": "node-b", "type": "direct" }
            ],
            "outbound_groups": [
                { "tag": "proxy", "type": "selector", "outbounds": ["node-a", "node-b"] }
            ]
        }));
        state
            .db()
            .upsert_proxy_config(&mut profile, None, true)
            .unwrap();
        state.sync_memory_from_db().unwrap();

        let before = state.client_core_snapshot();
        let observation = crate::client_core::ProbeObservation {
            scope: before.scope.clone(),
            job_kind: crate::client_core::ProbeJobKind::Outbound,
            target_tag: "node-b".to_string(),
            reachable: true,
            latency_ms: Some(47),
            message: None,
            source: crate::client_core::ProbeObservationSource::ManualOutbound,
            observed_at_unix_ms: 1_000,
            policy_tag: None,
            selected_tag: None,
        };
        assert!(state.record_client_probe_observation(observation));

        crate::services::proxy_config::record_active_selection(&state, "proxy", "node-b").unwrap();

        let after = state.client_core_snapshot();
        assert_eq!(after.scope, before.scope);
        assert_eq!(after.scope_generation, before.scope_generation);
        assert_eq!(
            state
                .get_active_proxy_config()
                .unwrap()
                .unwrap()
                .selections
                .get("proxy")
                .map(String::as_str),
            Some("node-b")
        );
        assert_eq!(
            state
                .client_probe_observations_for_config(&after.scope)
                .len(),
            1
        );

        // Even after a later DB sync or restart, config_revision stays tied to
        // effective profile configuration rather than SQLite CAS row revision.
        state.sync_memory_from_db().unwrap();
        assert_eq!(
            state.client_core_snapshot().scope.config_revision,
            before.scope.config_revision
        );
        assert_eq!(
            state
                .client_probe_observations_for_config(&state.client_core_snapshot().scope)
                .len(),
            1
        );
    }

    fn proxy_profile(id: &str) -> ProxyConfig {
        ProxyConfig {
            preserve_rules: None,
            id: id.to_string(),
            name: id.to_string(),
            position: 0,
            content: None,
            subscription: None,
            selections: Default::default(),
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: ProxyConfigCapabilities::default(),
        }
    }
}
