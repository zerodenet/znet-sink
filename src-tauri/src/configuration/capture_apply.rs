//! A profile change retains capture intent, not the old profile's TUN plan.
//! Callers hold proxy_config_operation and publish profiles only after success.
use crate::errors::{AppError, AppResult};
use crate::kernel::configuration::BoundControl;
use crate::kernel::zero::{queries::KernelRuntimeIdentity, runtime};
use crate::models::{core::CoreIpcOptions, zero_runtime::GuiTunStatus};
use crate::state::app_state::AppState;
use serde_json::{json, Value};
use std::{future::Future, sync::Mutex, time::Duration};

mod parameters;
use parameters::{matches, matches_plan};

pub(crate) struct Snapshot {
    pub identity: KernelRuntimeIdentity,
    pub tun: GuiTunStatus,
}
trait Backend: Sync {
    // Legacy callers retain their existing compensation contract. A fixed
    // workspace plan has not captured authoritative previous runtime material.
    fn can_restore_previous(&self) -> bool {
        true
    }
    fn snapshot(&self) -> impl Future<Output = AppResult<Snapshot>> + Send;
    fn apply(
        &self,
        config: &Value,
    ) -> impl Future<Output = AppResult<KernelRuntimeIdentity>> + Send;
    fn stop(&self) -> impl Future<Output = AppResult<()>> + Send;
    fn start(&self, params: &Value) -> impl Future<Output = AppResult<()>> + Send;
}
struct Live<'a> {
    state: &'a AppState,
    options: CoreIpcOptions,
    pinned: Option<Pinned>,
}
struct Pinned {
    control: BoundControl,
    expected: Mutex<KernelRuntimeIdentity>,
    capture: Value,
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
pub(crate) struct Receipt {
    pub identity: KernelRuntimeIdentity,
    previous_config: Value,
    applied_config: Value,
    previous_params: Value,
    applied_params: Value,
    options: CoreIpcOptions,
}
impl Receipt {
    /// Host-only confirmation evidence. These values remain in memory; the
    /// ordinary recovery journal stores only their fingerprints and identity.
    pub(crate) fn applied_config(&self) -> &Value {
        &self.applied_config
    }
    pub(crate) fn applied_capture_parameters(&self) -> &Value {
        &self.applied_params
    }
    // Publication failures compensate the exact confirmed runtime transaction,
    // even when restoring profile storage has already changed local defaults.
    pub(crate) async fn restore(&self, state: &AppState) -> AppResult<()> {
        let backend = Live {
            state,
            options: self.options.clone(),
            pinned: None,
        };
        restore_receipt(
            &backend,
            &self.identity,
            &self.applied_config,
            &self.previous_config,
            &self.applied_params,
            &self.previous_params,
        )
        .await
    }
}
async fn restore_receipt(
    backend: &impl Backend,
    identity: &KernelRuntimeIdentity,
    applied: &Value,
    previous: &Value,
    applied_params: &Value,
    previous_params: &Value,
) -> AppResult<()> {
    owned_identity(identity, &backend.snapshot().await?.identity)?;
    apply(backend, applied, previous, applied_params, previous_params)
        .await
        .map(|_| ())
}
impl Backend for Live<'_> {
    fn can_restore_previous(&self) -> bool {
        self.pinned.is_none()
    }
    async fn snapshot(&self) -> AppResult<Snapshot> {
        if let Some(pinned) = &self.pinned {
            let identity = pinned.control.identity().await?;
            owned_identity(&pinned.expected()?, &identity)?;
            let tun = pinned.control.tun_status().await?;
            owned_identity(&identity, &pinned.control.identity().await?)?;
            return Ok(Snapshot { identity, tun });
        }
        let identity =
            crate::kernel::zero::queries::runtime_identity(Some(self.options.clone())).await?;
        let tun = runtime::tun_status(Some(self.options.clone())).await?;
        owned_identity(
            &identity,
            &crate::kernel::zero::queries::runtime_identity(Some(self.options.clone())).await?,
        )?;
        Ok(Snapshot { identity, tun })
    }
    async fn apply(&self, config: &Value) -> AppResult<KernelRuntimeIdentity> {
        let _config_apply_guard = self.state.runtime_host().lock_config_apply().await;
        if let Some(pinned) = &self.pinned {
            let expected = pinned.expected()?;
            let suspended = self
                .state
                .runtime_host()
                .suspend_managed_http_proxy_if_changing(
                    Some(pinned.control.endpoint_path()),
                    config,
                );
            let receipt = match super::apply::apply_with_bound_identity(
                self.state.capabilities(),
                config.clone(),
                pinned.control.clone(),
                &expected,
            )
            .await
            {
                Ok(receipt) => receipt,
                Err(error) => {
                    self.state
                        .runtime_host()
                        .restore_suspended_managed_http_proxy(suspended, &error);
                    return Err(error);
                }
            };
            pinned.advance(&receipt)?;
            self.state
                .runtime_host()
                .update_managed_http_proxy_for_endpoint(
                    pinned.control.endpoint_path(),
                    Some(receipt.core_instance_id.as_str()),
                    None,
                    config,
                );
            return Ok(receipt);
        }
        let endpoint = crate::kernel::protocol::endpoint_from_options(Some(&self.options))?;
        let suspended = self
            .state
            .runtime_host()
            .suspend_managed_http_proxy_if_changing(Some(endpoint.path.as_str()), config);
        let receipt = match super::apply::apply_with_identity(
            self.state.capabilities(),
            config.clone(),
            self.options.clone(),
        )
        .await
        {
            Ok(receipt) => receipt,
            Err(error) => {
                self.state
                    .runtime_host()
                    .restore_suspended_managed_http_proxy(suspended, &error);
                return Err(error);
            }
        };
        self.state
            .runtime_host()
            .update_managed_http_proxy_for_endpoint(
                &endpoint.path,
                Some(receipt.core_instance_id.as_str()),
                None,
                config,
            );
        Ok(receipt)
    }
    async fn stop(&self) -> AppResult<()> {
        crate::services::native_operation::execute_async(
            self.state,
            "system.tun",
            "disable",
            Duration::from_secs(60),
            async {
                if let Some(pinned) = &self.pinned {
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
                } else {
                    runtime::disable_tun(Some(self.options.clone()))
                        .await
                        .map(|_| ())
                }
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
                if let Some(pinned) = &self.pinned {
                    pinned.verify().await?;
                    let status = pinned.control.tun_status().await?;
                    if status.enabled || !status.supported {
                        return Ok(());
                    }
                    runtime::prepare_tun_runtime().await?;
                    pinned.verify().await?;
                    pinned.control.command("tun.start", params.clone()).await?;
                    pinned.control.tun_status().await?;
                    pinned.verify().await?;
                    Ok(())
                } else {
                    runtime::enable_tun_params(params.clone(), Some(self.options.clone()))
                        .await
                        .map(|_| ())
                }
            },
        )
        .await
        .map(|_| ())
    }
}
/// Freeze the platform capture plan using the same composition as apply_profile.
/// Callers fingerprint this plan, then compare the actual confirmed Receipt.
pub(crate) fn candidate_capture_parameters(
    state: &AppState,
    source: &Value,
    profile: Option<&str>,
) -> AppResult<Value> {
    let app = crate::services::common::lock(state.app_config(), "app_config")?.clone();
    let (next_app, next_source) = super::local_edits::resolve(&app, profile, source)?;
    super::preferences::tun_params_for(&next_app, &next_source, next_app.tun.clone())
}

pub(crate) async fn apply_profile(
    state: &AppState,
    source: &Value,
    profile: Option<&str>,
    config: Value,
    options: CoreIpcOptions,
) -> AppResult<Receipt> {
    apply_profile_inner(state, source, profile, config, options, None).await
}

/// Keep the original plan identity through capture changes and config apply.
/// The remote reads and commands remain separate wire operations.
pub(crate) async fn apply_profile_expected(
    state: &AppState,
    source: &Value,
    profile: Option<&str>,
    config: Value,
    options: CoreIpcOptions,
    expected: &KernelRuntimeIdentity,
    expected_capture: &Value,
) -> AppResult<Receipt> {
    let control = BoundControl::connect(options.clone()).await?;
    apply_profile_inner(
        state,
        source,
        profile,
        config,
        options,
        Some(Pinned {
            control,
            expected: Mutex::new(expected.clone()),
            capture: expected_capture.clone(),
        }),
    )
    .await
}

async fn apply_profile_inner(
    state: &AppState,
    source: &Value,
    profile: Option<&str>,
    config: Value,
    options: CoreIpcOptions,
    pinned: Option<Pinned>,
) -> AppResult<Receipt> {
    let app = crate::services::common::lock(state.app_config(), "app_config")?.clone();
    let (previous_app, previous_source) = super::preferences::current(state)?;
    let previous_params = super::preferences::tun_params_for(
        &previous_app,
        &previous_source,
        previous_app.tun.clone(),
    )?;
    let (next_app, next_source) = super::local_edits::resolve(&app, profile, source)?;
    let next_params =
        super::preferences::tun_params_for(&next_app, &next_source, next_app.tun.clone())?;
    ensure_capture_plan(pinned.as_ref().map(|p| &p.capture), &next_params)?;
    let previous_active = crate::services::common::lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|p| p.active)
        .cloned();
    let previous_id = previous_active
        .as_ref()
        .filter(|p| p.content.as_ref().is_some_and(Value::is_object))
        .map(|p| p.id.clone());
    let previous_config = if previous_id.is_some() {
        crate::services::rule_overlay::compose_effective_config_for(
            state,
            &previous_source,
            previous_id.as_deref(),
        )?
    } else {
        // Bootstrap empty state has no active profile material; do not compose `{}`
        // (which lacks `route.final` and would deadlock first-time import/sync/activation).
        json!({
            "inbounds": [],
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "direct" } }
        })
    };
    let identity = Box::pin(apply(
        &Live {
            state,
            options: options.clone(),
            pinned,
        },
        &previous_config,
        &config,
        &previous_params,
        &next_params,
    ))
    .await?;
    Ok(Receipt {
        identity,
        previous_config,
        applied_config: config,
        previous_params,
        applied_params: next_params,
        options,
    })
}
fn ensure_capture_plan(expected: Option<&Value>, actual: &Value) -> AppResult<()> {
    if expected.is_some_and(|expected| expected != actual) {
        return Err(AppError {
            code: "capture_preflight_rejected",
            message: "冻结捕获参数已变化；未发送TUN或配置命令，请重新预检".into(),
            details: None,
        });
    }
    Ok(())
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
async fn transition(
    backend: &impl Backend,
    identity: &KernelRuntimeIdentity,
    from: Option<&Value>,
    to: Option<&Value>,
) -> AppResult<()> {
    let current = observe(backend, identity).await?;
    if !from.map_or(!current.tun.enabled, |p| {
        if to.is_none() {
            matches_plan(&current.tun, p)
        } else {
            matches(&current.tun, p)
        }
    }) {
        return Err(conflict());
    }
    let result = match to {
        Some(p) => backend.start(p).await,
        None => backend.stop().await,
    };
    if let Err(error) = result {
        if !error.is_unavailable() {
            return Err(error);
        }
    }
    // A lost acknowledgement does not license a second start/stop command.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        match observe(backend, identity).await {
            Ok(s) if to.map_or(!s.tun.enabled, |p| matches(&s.tun, p)) => return Ok(()),
            Err(e) if e.code == "conflict" => return Err(e),
            _ => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AppError {
                code: "timeout",
                message: "TUN 切换结果无法确认，请检查当前状态".into(),
                details: Some(json!({"tunTransitionUncertain":true})),
            });
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}
async fn apply(
    backend: &impl Backend,
    old: &Value,
    next: &Value,
    previous: &Value,
    candidate: &Value,
) -> AppResult<KernelRuntimeIdentity> {
    let before = backend.snapshot().await?;
    if !before.tun.enabled || before.tun.managed_by_config {
        return backend.apply(next).await;
    }
    // A workspace's local previous configuration is not evidence of the live
    // device. In particular, the route-only fast path must not confirm stored
    // candidate parameters when the actual command-owned TUN has an override.
    if !backend.can_restore_previous() && !matches(&before.tun, previous) {
        return Err(conflict());
    }
    // Rule-only edits can use live reload. Rebuild capture when its plan,
    // DNS bootstrap, execution resources or outbound carriers change.
    let network_changed = [
        "/runtime/dns",
        "/runtime/network",
        "/endpoints",
        "/outbounds",
        "/inbounds",
    ]
    .iter()
    .any(|path| old.pointer(path) != next.pointer(path));
    if !network_changed && previous == candidate {
        let confirmed = backend.apply(next).await?;
        if !backend.can_restore_previous() {
            let current = observe(backend, &confirmed).await?;
            if !matches(&current.tun, candidate) {
                return Err(conflict());
            }
        }
        return Ok(confirmed);
    }
    if !matches(&before.tun, previous) {
        return Err(conflict());
    }
    let mut expected = before.identity;
    let mut applied = false;
    let result = async {
        transition(backend, &expected, Some(previous), None).await?;
        observe(backend, &expected).await?;
        let confirmed = backend.apply(next).await?;
        if confirmed.core_instance_id != expected.core_instance_id {
            return Err(conflict());
        }
        expected = confirmed;
        applied = true;
        observe(backend, &expected).await?;
        transition(backend, &expected, None, Some(candidate)).await?;
        Ok(expected.clone())
    }
    .await;
    let Err(mut error) = result else {
        return result;
    };
    let recovery = if uncertain(&error) || !backend.can_restore_previous() {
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
                transition(
                    backend,
                    &expected,
                    Some(if applied { candidate } else { previous }),
                    None,
                )
                .await?;
            }
            if applied {
                let restored = backend.apply(old).await?;
                if restored.core_instance_id != expected.core_instance_id {
                    return Err(conflict());
                }
                expected = restored;
                observe(backend, &expected).await?;
            }
            transition(backend, &expected, None, Some(previous)).await
        }
        .await
    };
    error.message.push_str(if recovery.is_ok() {
        "；已恢复原配置和 TUN"
    } else {
        "；未能确认恢复原状态，请检查 TUN 和当前配置"
    });
    error.details = Some(
        json!({"cause":error.details,"captureRollback":{"succeeded":recovery.is_ok(),"error":recovery.err().map(|e|e.message)}}),
    );
    Err(error)
}
#[cfg(test)]
#[path = "capture_apply_tests.rs"]
mod tests;
