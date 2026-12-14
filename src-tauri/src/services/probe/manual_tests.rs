use super::{
    normalize_outbound_probe_failure, normalize_start_request, outbound_probe_timeout_ms,
    policy_completion_is_fresh, policy_completion_matches_job, policy_probe_summary,
    policy_probe_timeout_ms,
};
use crate::client_core::{
    ClientScope, ConfigRevision, CoreInstanceId, ProbeJobId, ProbeJobKind, ProbeJobSnapshot,
    ProbeJobState, ProfileId, StartProbeRequest,
};
use crate::models::gui_core::{GuiPolicyMember, GuiPolicyProbeCompletedEvent};
use crate::state::app_state::AppState;

fn job(started_at: u64) -> ProbeJobSnapshot {
    ProbeJobSnapshot {
        id: ProbeJobId(1),
        scope: ClientScope {
            profile_id: Some(ProfileId("profile-a".to_string())),
            config_revision: ConfigRevision(10),
            core_instance_id: CoreInstanceId(2),
        },
        kind: ProbeJobKind::ManualPolicy,
        state: ProbeJobState::Running,
        target_tags: vec!["auto".to_string()],
        results: Vec::new(),
        completed: 0,
        succeeded: 0,
        failed: 0,
        started_at_unix_ms: started_at,
        updated_at_unix_ms: started_at,
        deadline_at_unix_ms: started_at + 30_000,
    }
}

fn event(
    started: Option<u64>,
    completed: Option<u64>,
    checked: Option<u64>,
) -> GuiPolicyProbeCompletedEvent {
    GuiPolicyProbeCompletedEvent {
        operation_id: None,
        policy_tag: "auto".to_string(),
        trigger: Some("manual".to_string()),
        url: None,
        started_at_unix_ms: started,
        completed_at_unix_ms: completed,
        duration_ms: None,
        selected: Some("node-a".to_string()),
        members: vec![GuiPolicyMember {
            tag: "node-a".to_string(),
            kind: None,
            selected: true,
            alive: Some(true),
            delay_ms: Some(20),
            last_checked_unix_ms: checked,
            last_error: None,
            failure_kind: None,
        }],
    }
}

#[test]
fn manual_policy_completion_requires_the_acknowledged_operation() {
    let state = AppState::default();
    let job = job(1_000);
    let mut completion = event(Some(1_000), Some(1_100), Some(1_050));
    state
        .probe_runtime()
        .remember(job.id, "auto", "manual-op".to_owned());

    completion.operation_id = Some("scheduled-op".to_owned());
    assert!(!policy_completion_matches_job(&state, &completion, &job));
    completion.operation_id = Some("manual-op".to_owned());
    assert!(policy_completion_matches_job(&state, &completion, &job));

    state.probe_runtime().forget(job.id, "auto");
}

#[test]
fn delayed_completion_from_before_job_start_is_rejected() {
    let job = job(1_000);
    assert!(!policy_completion_is_fresh(
        &event(Some(800), Some(900), Some(900)),
        &job
    ));
    assert!(!policy_completion_is_fresh(
        &event(None, None, Some(900)),
        &job
    ));
    assert!(policy_completion_is_fresh(
        &event(Some(1_000), Some(1_100), Some(1_050)),
        &job
    ));
    assert!(policy_completion_is_fresh(
        &event(Some(800), Some(1_100), Some(800)),
        &job
    ));
}

#[test]
fn outbound_timeout_hides_urltest_implementation_detail() {
    let failure = normalize_outbound_probe_failure(Some("urltest probe timed out"), None);
    assert_eq!(failure.client_error_code, "probe_timeout");
    assert_eq!(failure.client_message, "节点延迟测速超时");
}

#[test]
fn unknown_outbound_failure_keeps_its_diagnostic_detail() {
    let failure = normalize_outbound_probe_failure(Some("tls handshake failed"), None);
    assert_eq!(failure.client_error_code, "probe_failed");
    assert_eq!(failure.client_message, "tls handshake failed");
}

#[test]
fn policy_timeout_scales_for_large_groups_and_keeps_a_ten_minute_cap() {
    assert_eq!(policy_probe_timeout_ms(1), 60_000);
    assert_eq!(policy_probe_timeout_ms(50), 515_000);
    assert_eq!(policy_probe_timeout_ms(100), 600_000);
}

#[test]
fn android_single_probe_delivery_is_bounded_by_operation_and_remaining_job_time() {
    use std::time::Duration;
    let (timeout, slots) = crate::mobile_host::android_vpn::android_probe_limits(None).unwrap();
    let ready = outbound_probe_timeout_ms(1, slots, timeout);
    assert_eq!(ready, 15_000);
    for (remaining, expected) in [(ready, 10_000), (3_000, 3_000), (0, 0)] {
        assert_eq!(
            super::outbound_operation_timeout(Duration::from_millis(remaining), timeout),
            Duration::from_millis(expected)
        );
    }
    for (count, limit) in [(1024, 8), (128, 1)] {
        assert_eq!(outbound_probe_timeout_ms(count, limit, timeout), 1_285_000);
    }
}

#[test]
fn android_probe_waves_use_the_instance_limit_not_owner_command_slots() {
    use crate::mobile_host::android_vpn::android_probe_limits;
    for (runtime, expected) in [
        (serde_json::json!({}), 35_000),
        (serde_json::json!({"diagnostic_max_operations":8}), 35_000),
        (serde_json::json!({"diagnostic_max_operations":1}), 245_000),
    ] {
        let (timeout, slots) = android_probe_limits(runtime.as_object()).unwrap();
        assert_eq!(outbound_probe_timeout_ms(24, slots, timeout), expected);
    }
}

#[test]
fn outbound_timeout_scales_by_waves_with_separate_startup_budget() {
    assert_eq!(outbound_probe_timeout_ms(1, 24, 5000), 15_000);
    assert_eq!(outbound_probe_timeout_ms(24, 24, 5000), 15_000);
    assert_eq!(outbound_probe_timeout_ms(25, 24, 5000), 25_000);
    assert_eq!(outbound_probe_timeout_ms(115, 24, 5000), 55_000);
    assert_eq!(outbound_probe_timeout_ms(115, 12, 3000), 85_000);

    let state = AppState::default();
    let tags: Vec<String> = (1..=32).map(|i| format!("node-{i}")).collect();
    let (normalized, budget) = normalize_start_request(
        &state,
        StartProbeRequest {
            kind: ProbeJobKind::Outbound,
            target_tags: tags,
            timeout_ms: None,
        },
        true,
    )
    .unwrap();
    let ready = if cfg!(target_os = "android") {
        45_000
    } else {
        25_000
    };
    assert_eq!(normalized.timeout_ms, Some(ready + 30_000));
    assert_eq!(budget.unwrap().ready_timeout_ms, ready);

    // Duplicate tags do not inflate wave count, and explicit longer timeouts are preserved.
    let (deduped, _) = normalize_start_request(
        &state,
        StartProbeRequest {
            kind: ProbeJobKind::Outbound,
            target_tags: vec!["node-1".into(), "node-1".into(), "  ".into()],
            timeout_ms: Some(90_000),
        },
        false,
    )
    .unwrap();
    assert_eq!(deduped.timeout_ms, Some(90_000));
}

#[test]
fn timestamp_free_legacy_completion_has_deterministic_compatibility_fallback() {
    assert!(policy_completion_is_fresh(
        &event(None, None, None),
        &job(1_000)
    ));
}

#[test]
fn partial_failure_keeps_healthy_selected_member_latency() {
    let mut completion = event(Some(1_000), Some(1_100), Some(1_050));
    completion.members[0].delay_ms = Some(80);
    completion.members.push(GuiPolicyMember {
        tag: "node-b".to_string(),
        kind: None,
        selected: false,
        alive: Some(false),
        delay_ms: None,
        last_checked_unix_ms: Some(1_050),
        last_error: Some("timeout".to_string()),
        failure_kind: None,
    });

    let (reachable, latency_ms, failed) = policy_probe_summary(&completion);
    assert!(reachable);
    assert_eq!(latency_ms, Some(80));
    assert_eq!(failed, 1);
}

#[test]
fn failed_selected_member_does_not_borrow_healthy_candidates_latency() {
    let mut completion = event(Some(1_000), Some(1_100), Some(1_050));
    completion.members[0].alive = Some(false);
    completion.members[0].delay_ms = None;
    completion.members[0].last_error = Some("timeout".to_string());
    completion.members.push(GuiPolicyMember {
        tag: "node-b".to_string(),
        kind: None,
        selected: false,
        alive: Some(true),
        delay_ms: Some(40),
        last_checked_unix_ms: Some(1_050),
        last_error: None,
        failure_kind: None,
    });

    let (reachable, latency_ms, failed) = policy_probe_summary(&completion);
    assert!(!reachable);
    assert_eq!(latency_ms, None);
    assert_eq!(failed, 1);
}

#[test]
fn legacy_completion_without_selected_uses_best_healthy_latency() {
    let mut completion = event(Some(1_000), Some(1_100), Some(1_050));
    completion.selected = None;
    completion.members[0].delay_ms = Some(80);
    completion.members.push(GuiPolicyMember {
        tag: "node-b".to_string(),
        kind: None,
        selected: false,
        alive: Some(true),
        delay_ms: Some(40),
        last_checked_unix_ms: Some(1_050),
        last_error: None,
        failure_kind: None,
    });

    let (reachable, latency_ms, failed) = policy_probe_summary(&completion);
    assert!(reachable);
    assert_eq!(latency_ms, Some(40));
    assert_eq!(failed, 0);
}
#[tokio::test]
async fn cancelling_after_one_probe_completes_only_drains_remaining_tasks() {
    let (cancel, mut cancelled) = tokio::sync::watch::channel(false);
    let (release, waiting) = tokio::sync::oneshot::channel();
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(async {});
    tasks.spawn(async { waiting.await.unwrap() });
    assert!(matches!(
        super::next_probe_completion(&mut tasks, &mut cancelled).await,
        super::ProbeCompletion::Joined(Some(Ok(())))
    ));
    cancel.send(true).unwrap();
    assert!(matches!(
        super::next_probe_completion(&mut tasks, &mut cancelled).await,
        super::ProbeCompletion::Cancelled
    ));
    assert_eq!(tasks.len(), 1);
    release.send(()).unwrap();
    assert!(tasks.join_next().await.unwrap().is_ok());
    assert!(tasks.join_next().await.is_none());
}

#[tokio::test]
async fn last_lease_closes_channel_without_discarding_its_probe_result() {
    let (sender, mut cancelled) = tokio::sync::watch::channel(false);
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(async move {
        drop(sender);
        43
    });
    assert!(matches!(
        super::next_probe_completion(&mut tasks, &mut cancelled).await,
        super::ProbeCompletion::Joined(Some(Ok(43)))
    ));
}
