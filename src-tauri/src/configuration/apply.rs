use znet_engine_client::configuration::{self, ApplyFailure, ConfigBackend as Backend};

use crate::configuration::runtime_apply::RuntimeRollbackStatus;
use crate::errors::{AppError, AppResult};
use crate::kernel::{configuration::BoundControl, zero::queries};
use crate::models::{core::CoreIpcOptions, gui_core::GuiCoreHealth};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use znet_client_core::capability::{Budget, Lease, Manager, Permission};

/// Correlated runtime rollback evidence derived from pre/post health snapshots
/// on the same bound kernel instance after a failed `config.apply_runtime`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CorrelatedApplyEvidence {
    pub(crate) stage: Option<String>,
    pub(crate) runtime_rollback_status: RuntimeRollbackStatus,
    pub(crate) retryable: Option<bool>,
}

pub(crate) async fn apply(
    manager: &Manager,
    config: Value,
    options: CoreIpcOptions,
) -> AppResult<()> {
    apply_with_identity(manager, config, options)
        .await
        .map(|_| ())
}

pub(crate) async fn apply_with_identity(
    manager: &Manager,
    config: Value,
    options: CoreIpcOptions,
) -> AppResult<queries::KernelRuntimeIdentity> {
    apply_with_control_source(manager, config, ControlSource::Discover(options)).await
}

/// A workspace plan keeps the original connection and identity. This guard
/// does not add a remote atomic precondition to config.apply_runtime.
pub(crate) async fn apply_with_bound_identity(
    manager: &Manager,
    config: Value,
    control: BoundControl,
    expected: &queries::KernelRuntimeIdentity,
) -> AppResult<queries::KernelRuntimeIdentity> {
    apply_with_control_source(
        manager,
        config,
        ControlSource::Fixed(control, expected.clone()),
    )
    .await
}

enum ControlSource {
    Discover(CoreIpcOptions),
    Fixed(BoundControl, queries::KernelRuntimeIdentity),
}

async fn apply_with_control_source(
    manager: &Manager,
    config: Value,
    source: ControlSource,
) -> AppResult<queries::KernelRuntimeIdentity> {
    let permission = Permission::new("configuration.apply", "active-runtime");
    let grants = BTreeSet::from([permission]);
    let failure = |error| AppError::invalid_argument(format!("配置能力不可用：{error}"));
    let policy = manager
        .admit(
            "builtin.configuration".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .map_err(failure)?;
    policy
        .authorize(grants, Duration::from_secs(60))
        .map_err(failure)?;
    let lease = policy
        .begin(
            Budget {
                calls: 1,
                resource_bytes: 4096,
                timeout: Duration::from_secs(60),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .map_err(failure)?;
    match source {
        ControlSource::Discover(options) => apply_authorized(&lease, config, options).await,
        fixed => {
            apply_authorized_source(
                &lease,
                Permission::new("configuration.apply", "active-runtime"),
                config,
                fixed,
            )
            .await
        }
    }
}

pub(crate) async fn apply_authorized(
    lease: &Lease,
    config: Value,
    options: CoreIpcOptions,
) -> AppResult<queries::KernelRuntimeIdentity> {
    let permission = Permission::new("configuration.apply", "active-runtime");
    apply_authorized_for(lease, permission, config, options).await
}

pub(crate) async fn apply_authorized_for(
    lease: &Lease,
    permission: Permission,
    config: Value,
    options: CoreIpcOptions,
) -> AppResult<queries::KernelRuntimeIdentity> {
    apply_authorized_source(lease, permission, config, ControlSource::Discover(options)).await
}

async fn apply_authorized_source(
    lease: &Lease,
    permission: Permission,
    config: Value,
    source: ControlSource,
) -> AppResult<queries::KernelRuntimeIdentity> {
    lease
        .check(Some(&permission))
        .map_err(|reason| AppError::invalid_argument(format!("配置操作未获授权：{reason}")))?;
    let mut backend_error = None;
    let result = lease
        .execute_async(&permission, async {
            let result = async {
                if !config.is_object() {
                    return Err(AppError::invalid_argument("config must be a JSON object"));
                }
                let (control, expected) = match source {
                    ControlSource::Discover(options) => {
                        (BoundControl::connect(options).await?, None)
                    }
                    ControlSource::Fixed(control, expected) => (control, Some(expected)),
                };
                let target = control.identity().await?;
                ensure_expected_identity(expected.as_ref(), &target)?;
                let _claim = lease
                    .claim_resource(format!("configuration:{}", target.core_instance_id))
                    .map_err(|reason| {
                        AppError::conflict(
                            "configuration",
                            "runtime",
                            format!("已有配置操作正在执行：{reason}"),
                        )
                    })?;
                confirm(&Live {
                    config,
                    control,
                    lease,
                    permission: permission.clone(),
                    expected,
                    bound_instance_id: target.core_instance_id.clone(),
                })
                .await
            }
            .await;
            result.map(|identity| (identity, 256)).map_err(|error| {
                backend_error = Some(error);
                znet_client_core::capability::Error::Transport
            })
        })
        .await
        .and_then(|resource| resource.take(lease));
    result.map_err(|reason| {
        backend_error.unwrap_or_else(|| AppError {
            code: "config_apply_uncertain",
            message: format!("配置操作授权已失效或结果无法交付，请核对实际运行状态：{reason}"),
            details: None,
        })
    })
}

struct Live<'a> {
    lease: &'a Lease,
    config: Value,
    control: BoundControl,
    permission: Permission,
    expected: Option<queries::KernelRuntimeIdentity>,
    bound_instance_id: String,
}

impl Backend for Live<'_> {
    type Error = AppError;
    async fn identity(&self) -> AppResult<queries::KernelRuntimeIdentity> {
        self.control.identity().await
    }
    async fn submit(&self) -> AppResult<queries::KernelRuntimeIdentity> {
        self.lease
            .check(Some(&self.permission))
            .map_err(|error| AppError::invalid_argument(format!("配置提交授权失效：{error}")))?;
        // Do not adopt a new instance/revision as a fresh baseline after the
        // caller's plan. The check and command still are separate wire calls.
        let current_identity = if self.expected.is_some() {
            let id = self.control.identity().await?;
            ensure_expected_identity(self.expected.as_ref(), &id)?;
            id.core_instance_id
        } else {
            self.bound_instance_id.clone()
        };
        let before_health = self.control.health().await.ok();
        match self.control.apply(self.config.clone()).await {
            Ok(identity) => Ok(identity),
            Err(mut error) => {
                // Only inspect post-failure health on explicit kernel rejection;
                // transport/disconnect/timeout failures stay uncertain.
                if !error.is_unavailable()
                    && error.code != "invalid_response"
                    && error.code != "config_apply_uncertain"
                {
                    let after_health = self.control.health().await.ok();
                    let evidence = correlate_post_failure_health(
                        &current_identity,
                        before_health.as_ref(),
                        after_health.as_ref(),
                        &error,
                    );
                    attach_apply_evidence(&mut error, &evidence);
                }
                Err(error)
            }
        }
    }
}

pub(crate) fn attach_apply_evidence(error: &mut AppError, evidence: &CorrelatedApplyEvidence) {
    let payload = json!({
        "stage": evidence.stage,
        "runtimeRollbackStatus": evidence.runtime_rollback_status.as_str(),
        "retryable": evidence.retryable,
    });
    match &mut error.details {
        Some(Value::Object(map)) => {
            map.insert("applyEvidence".to_string(), payload);
        }
        Some(existing) => {
            let cause = existing.take();
            *existing = json!({ "cause": cause, "applyEvidence": payload });
        }
        None => {
            error.details = Some(json!({ "applyEvidence": payload }));
        }
    }
}

/// Correlate a post-failure `query.health` snapshot against the pre-apply
/// baseline on the SAME kernel instance.
///
/// Strict rules:
/// - Instance identity (`core_instance_id`) MUST match `expected_instance_id`.
/// - `config_generation` MUST NOT have advanced (another apply committed).
/// - `last_config_apply` MUST exist, have `succeeded == false`, and must NOT be
///   unchanged from before this apply or overwritten by an unrelated failure.
/// - A `not_needed` rejection NEVER clears a live unrecovered impairment
///   (`config_rollback_failed`, `forwarding_ready == false`, `pending_cleanup`).
/// - Whenever evidence is missing, legacy, overwritten, or cross-instance,
///   return `RuntimeRollbackStatus::Unknown` — never fabricate `Restored`.
pub(crate) fn correlate_post_failure_health(
    expected_instance_id: &str,
    before_health: Option<&GuiCoreHealth>,
    after_health: Option<&GuiCoreHealth>,
    apply_error: &AppError,
) -> CorrelatedApplyEvidence {
    let Some(after) = after_health else {
        return CorrelatedApplyEvidence {
            stage: None,
            runtime_rollback_status: RuntimeRollbackStatus::Unknown,
            retryable: None,
        };
    };

    // Rule A: Instance identity must match our bound instance.
    if after.core_instance_id.as_deref() != Some(expected_instance_id) {
        return CorrelatedApplyEvidence {
            stage: None,
            runtime_rollback_status: RuntimeRollbackStatus::Unknown,
            retryable: None,
        };
    }

    let live_impairment = after.pending_cleanup
        || after.forwarding_ready == Some(false)
        || after.degraded_reasons.iter().any(|reason| {
            reason == "config_rollback_failed" || reason == "config_rollback_unconfirmed"
        });

    // Missing or stale observations cannot prove this operation restored the
    // runtime. A current safety veto still applies, even without correlation.
    let unknown = CorrelatedApplyEvidence {
        stage: None,
        runtime_rollback_status: RuntimeRollbackStatus::Unknown,
        retryable: (live_impairment
            || after
                .last_config_apply
                .as_ref()
                .is_some_and(|a| !a.retryable))
        .then_some(false),
    };
    let (Some(before), Some(generation), Some(after_apply)) = (
        before_health,
        after.config_generation,
        after.last_config_apply.as_ref(),
    ) else {
        return unknown;
    };
    if before.core_instance_id.as_deref() != Some(expected_instance_id)
        || before.config_generation != Some(generation)
        || after_apply.succeeded
        || after_apply.recorded_at_unix_ms == 0
        || before
            .last_config_apply
            .as_ref()
            .is_some_and(|previous| after_apply.recorded_at_unix_ms <= previous.recorded_at_unix_ms)
        || !after_apply
            .error
            .as_deref()
            .is_some_and(|message| errors_plausibly_related(&apply_error.message, message))
    {
        return unknown;
    }

    // Rule D: Map explicit rollback_status; missing field stays Unknown.
    let runtime_rollback_status = after_apply
        .rollback_status
        .as_deref()
        .map(RuntimeRollbackStatus::parse)
        .unwrap_or(RuntimeRollbackStatus::Unknown);

    // Rule E: Compute safe retryability.
    let retryable = if matches!(
        runtime_rollback_status,
        RuntimeRollbackStatus::Failed | RuntimeRollbackStatus::Unconfirmed
    ) || live_impairment
        || !after_apply.retryable
    {
        Some(false)
    } else if runtime_rollback_status == RuntimeRollbackStatus::Unknown {
        None
    } else {
        Some(true)
    };

    CorrelatedApplyEvidence {
        stage: after_apply.stage.clone(),
        runtime_rollback_status,
        retryable,
    }
}

fn errors_plausibly_related(apply_msg: &str, health_msg: &str) -> bool {
    let a = significant_tokens(apply_msg);
    let primary = health_msg
        .split_once(';')
        .filter(|(_, suffix)| suffix.contains("rollback"))
        .map_or(health_msg, |(message, _)| message);
    let b = significant_tokens(primary);
    // An error can be shortened by redaction or extended with a rollback
    // diagnostic. One shared token (e.g. "inbound") is not evidence.
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    b.len() >= 2 && a.starts_with(&b)
}

fn significant_tokens(text: &str) -> Vec<String> {
    const STOPWORDS: &[&str] = &[
        "the",
        "and",
        "for",
        "with",
        "from",
        "into",
        "that",
        "this",
        "failed",
        "error",
        "config",
        "configuration",
        "apply",
        "runtime",
        "redacted",
    ];
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(|tok| tok.to_ascii_lowercase())
        .filter(|tok| tok.len() >= 3 && !STOPWORDS.contains(&tok.as_str()))
        .collect()
}

fn ensure_expected_identity(
    expected: Option<&queries::KernelRuntimeIdentity>,
    actual: &queries::KernelRuntimeIdentity,
) -> AppResult<()> {
    if expected.is_some_and(|expected| expected != actual) {
        return Err(AppError::conflict(
            "config",
            "runtime",
            "原预检运行身份已变化，未改用新实例或版本提交配置",
        ));
    }
    Ok(())
}

// Callers may persist only after this returns. A lost reply is not a rejection
// and must never trigger a second apply or an implicit process restart.
async fn confirm(
    backend: &impl Backend<Error = AppError>,
) -> AppResult<queries::KernelRuntimeIdentity> {
    configuration::confirm(backend)
        .await
        .map(|confirmed| confirmed.identity().clone())
        .map_err(|failure| match failure {
            ApplyFailure::Preflight(error) => error,
            ApplyFailure::Submission(mut error) => {
                // Once sent, a transport failure cannot prove non-application.
                if error.is_unavailable() || error.code == "invalid_response" {
                    error.code = "config_apply_uncertain";
                    error.message =
                        format!("配置提交结果不确定，请刷新运行状态：{}", error.message);
                }
                error
            }
            ApplyFailure::Confirmation(mut error) => {
                error.code = "config_apply_uncertain";
                error.message = format!("配置已提交但无法核对运行状态：{}", error.message);
                error
            }
            ApplyFailure::IdentityChanged => AppError::conflict(
                "config",
                "runtime",
                "配置应用期间内核或配置版本发生变化，未提交本地配置，请刷新后重试",
            ),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configuration::runtime_apply::{ApplyOutcome, ApplyStatus, ApplyTrigger};
    use crate::models::gui_core::GuiConfigApplyHealth;

    fn base_health(instance_id: &str, gen: u64) -> GuiCoreHealth {
        GuiCoreHealth {
            process_alive: Some(true),
            healthy: true,
            health_status: Some("healthy".into()),
            probe_source: Some("health_query".into()),
            core_instance_id: Some(instance_id.into()),
            config_generation: Some(gen),
            forwarding_ready: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn restored_requires_a_matching_baseline_and_correlated_failure() {
        let error = AppError::internal("inbound bind conflict");
        let before = base_health("current", 3);
        let mut after = before.clone();
        after.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("reconcile".into()),
            retryable: true,
            rollback_status: Some("restored".into()),
            error: Some("inbound bind conflict".into()),
            recorded_at_unix_ms: 123,
        });
        let mut legacy = before.clone();
        legacy.config_generation = None;
        let previous = base_health("previous", 3);
        for baseline in [None, Some(&previous), Some(&legacy)] {
            let ev = correlate_post_failure_health("current", baseline, Some(&after), &error);
            assert_eq!(ev.runtime_rollback_status, RuntimeRollbackStatus::Unknown);
            assert_ne!(ev.retryable, Some(true));
        }
        for message in [
            None,
            Some("inbound unrelated policy denied"),
            Some("配置失败"),
        ] {
            after.last_config_apply.as_mut().unwrap().error = message.map(str::to_owned);
            let ev = correlate_post_failure_health("current", Some(&before), Some(&after), &error);
            assert_eq!(ev.runtime_rollback_status, RuntimeRollbackStatus::Unknown);
            assert_ne!(ev.retryable, Some(true));
        }
    }

    #[test]
    fn correlates_restored_not_needed_failed_and_unconfirmed_rollback_statuses() {
        let before = base_health("inst-1", 3);
        let apply_err = AppError::internal("inbound bind conflict on 127.0.0.1:7890");

        // Scenario 1: kernel confirmed restored
        let mut after_restored = base_health("inst-1", 3);
        after_restored.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("reconcile".into()),
            retryable: true,
            rollback_status: Some("restored".into()),
            error: Some("inbound bind conflict on <redacted>".into()),
            recorded_at_unix_ms: 2_000,
        });
        let ev1 = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&after_restored),
            &apply_err,
        );
        assert_eq!(ev1.runtime_rollback_status, RuntimeRollbackStatus::Restored);
        assert_eq!(ev1.retryable, Some(true));
        assert_eq!(ev1.stage.as_deref(), Some("reconcile"));

        // Scenario 2a: clean prepare-stage rejection (not_needed)
        let mut after_prepare = base_health("inst-1", 3);
        after_prepare.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("prepare".into()),
            retryable: true,
            rollback_status: Some("not_needed".into()),
            error: Some("inbound bind conflict".into()),
            recorded_at_unix_ms: 2_001,
        });
        let ev2a = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&after_prepare),
            &apply_err,
        );
        assert_eq!(
            ev2a.runtime_rollback_status,
            RuntimeRollbackStatus::NotNeeded
        );
        assert_eq!(ev2a.retryable, Some(true));

        // Scenario 2b: not_needed MUST NOT lift a live unrecovered rollback impairment
        let mut after_prepare_impaired = after_prepare.clone();
        after_prepare_impaired.healthy = false;
        after_prepare_impaired.forwarding_ready = Some(false);
        after_prepare_impaired.degraded_reasons = vec!["config_rollback_failed".into()];
        let ev2b = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&after_prepare_impaired),
            &apply_err,
        );
        assert_eq!(
            ev2b.runtime_rollback_status,
            RuntimeRollbackStatus::NotNeeded
        );
        assert_eq!(ev2b.retryable, Some(false));

        // Scenario 3: kernel rollback failed (exact joint-acceptance payload)
        let mut after_failed = base_health("inst-1", 3);
        after_failed.healthy = false;
        after_failed.health_status = Some("degraded".into());
        after_failed.forwarding_ready = Some(false);
        after_failed.degraded_reasons = vec!["config_rollback_failed".into()];
        after_failed.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("rollback".into()),
            retryable: false,
            rollback_status: Some("failed".into()),
            error: Some("inbound bind conflict; proxy rollback failed".into()),
            recorded_at_unix_ms: 2_002,
        });
        let ev3 =
            correlate_post_failure_health("inst-1", Some(&before), Some(&after_failed), &apply_err);
        assert_eq!(ev3.runtime_rollback_status, RuntimeRollbackStatus::Failed);
        assert_eq!(ev3.retryable, Some(false));

        // Round-trip through attach_apply_evidence -> ApplyOutcome::from_error
        let mut err_with_ev = apply_err.clone();
        attach_apply_evidence(&mut err_with_ev, &ev3);
        let outcome = ApplyOutcome::from_error(
            ApplyTrigger::SubscriptionUpdated,
            Some("sub-1".into()),
            &err_with_ev,
        );
        assert_eq!(outcome.status, ApplyStatus::Failed);
        assert_eq!(
            outcome.runtime_rollback_status,
            Some(RuntimeRollbackStatus::Failed)
        );
        assert_eq!(outcome.retryable, Some(false));
        assert!(!outcome.runtime_rollback_proven_safe());
        assert!(outcome.blocks_auto_retry());
        assert_eq!(
            outcome.subscription_error_phase(),
            "runtime_apply_rollback_failed"
        );
        assert!(outcome
            .describe_local_restore("bind conflict")
            .contains("内核运行时回滚失败"));

        // Scenario 4: kernel rollback unconfirmed
        let mut after_unconfirmed = base_health("inst-1", 3);
        after_unconfirmed.healthy = false;
        after_unconfirmed.forwarding_ready = Some(false);
        after_unconfirmed.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("rollback".into()),
            retryable: false,
            rollback_status: Some("unconfirmed".into()),
            error: Some("inbound bind conflict; rollback unconfirmed".into()),
            recorded_at_unix_ms: 2_003,
        });
        let ev4 = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&after_unconfirmed),
            &apply_err,
        );
        assert_eq!(
            ev4.runtime_rollback_status,
            RuntimeRollbackStatus::Unconfirmed
        );
        assert_eq!(ev4.retryable, Some(false));
    }

    #[test]
    fn rejects_overwritten_stale_and_cross_instance_health_evidence() {
        let mut before = base_health("inst-1", 4);
        before.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("reconcile".into()),
            retryable: true,
            rollback_status: Some("restored".into()),
            error: Some("previous bind conflict".into()),
            recorded_at_unix_ms: 1_500,
        });
        let apply_err = AppError::internal("inbound bind conflict on 127.0.0.1:7890");

        // Scenario 6a: later unrelated operation succeeded
        let mut after_succeeded = base_health("inst-1", 5);
        after_succeeded.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: true,
            stage: Some("complete".into()),
            retryable: true,
            rollback_status: Some("not_needed".into()),
            error: None,
            recorded_at_unix_ms: 2_000,
        });
        let ev6a = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&after_succeeded),
            &apply_err,
        );
        assert_eq!(ev6a.runtime_rollback_status, RuntimeRollbackStatus::Unknown);

        // Scenario 6b: config_generation advanced concurrently
        let mut after_gen_bumped = base_health("inst-1", 5);
        after_gen_bumped.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("reconcile".into()),
            retryable: true,
            rollback_status: Some("restored".into()),
            error: Some("inbound bind conflict".into()),
            recorded_at_unix_ms: 2_000,
        });
        let ev6b = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&after_gen_bumped),
            &apply_err,
        );
        assert_eq!(ev6b.runtime_rollback_status, RuntimeRollbackStatus::Unknown);

        // Scenario 6c: stale unchanged record from before this apply
        let ev6c =
            correlate_post_failure_health("inst-1", Some(&before), Some(&before), &apply_err);
        assert_eq!(ev6c.runtime_rollback_status, RuntimeRollbackStatus::Unknown);

        // Scenario 6d: overwritten by a DIFFERENT unrelated failure
        let mut after_other_failure = base_health("inst-1", 4);
        after_other_failure.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("prepare".into()),
            retryable: true,
            rollback_status: Some("not_needed".into()),
            error: Some("invalid wireguard peer preshared key".into()),
            recorded_at_unix_ms: 2_500,
        });
        let ev6d = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&after_other_failure),
            &apply_err,
        );
        assert_eq!(ev6d.runtime_rollback_status, RuntimeRollbackStatus::Unknown);

        // Scenario 7: kernel instance changed -> must NOT correlate old/new instance evidence
        let mut other_instance = base_health("inst-2", 4);
        other_instance.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("reconcile".into()),
            retryable: true,
            rollback_status: Some("restored".into()),
            error: Some("inbound bind conflict".into()),
            recorded_at_unix_ms: 2_500,
        });
        let ev7 = correlate_post_failure_health(
            "inst-1",
            Some(&before),
            Some(&other_instance),
            &apply_err,
        );
        assert_eq!(ev7.runtime_rollback_status, RuntimeRollbackStatus::Unknown);
        assert_eq!(ev7.retryable, None);

        // Legacy kernel omitting rollback_status stays Unknown (never guesses Restored)
        let mut legacy = base_health("inst-1", 4);
        legacy.last_config_apply = Some(GuiConfigApplyHealth {
            succeeded: false,
            stage: Some("reconcile".into()),
            retryable: true,
            rollback_status: None,
            error: Some("inbound bind conflict".into()),
            recorded_at_unix_ms: 2_600,
        });
        let ev_legacy =
            correlate_post_failure_health("inst-1", Some(&before), Some(&legacy), &apply_err);
        assert_eq!(
            ev_legacy.runtime_rollback_status,
            RuntimeRollbackStatus::Unknown
        );
        assert_eq!(ev_legacy.retryable, None);
    }
}
