//! A profile change retains capture intent, not the old profile's TUN plan.
//! Callers hold proxy_config_operation and publish profiles only after success.
use crate::errors::{AppError, AppResult};
use crate::kernel::configuration::BoundControl;
use crate::kernel::zero::{queries::KernelRuntimeIdentity, runtime};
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
        let _config_apply_guard = self.state.runtime_host().lock_config_apply().await;
        let pinned = &self.pinned;
        let expected = pinned.expected()?;
        let endpoint = pinned.control.endpoint_path();
        let suspended = self
            .state
            .runtime_host()
            .suspend_managed_http_proxy_if_changing(Some(endpoint), config);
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
                endpoint,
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

pub(super) fn pre_side_effect(mut error: AppError) -> AppError {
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
    expected_core_instance_id: Option<&str>,
) -> AppResult<KernelRuntimeIdentity> {
    let control = BoundControl::connect(options).await?;
    let identity = control.identity().await?;
    if expected_core_instance_id.is_some_and(|expected| expected != identity.core_instance_id) {
        return Err(pre_side_effect(conflict()));
    }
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
        Err(error)
            if uncertain(error)
                || error
                    .details
                    .as_ref()
                    .is_some_and(|d| d["captureRollback"]["succeeded"] == false) =>
        {
            *confirmed = None
        }
        _ => {}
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
    let recovery = if uncertain(&error) {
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
    if recovery.is_err() {
        error.code = "config_apply_uncertain";
    }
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
                        "condition": {"type": "domain", "values": ["starmerx.com"]},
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
}
