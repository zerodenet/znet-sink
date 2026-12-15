use super::*;
use crate::client_core::{
    ConfigRevision, CoreInstanceId, ProbeJobKind, ProbeObservationSource, ProfileId,
};
use crate::models::gui_core::GuiPolicyMember;

#[test]
fn policy_native_read_requires_one_running_profile_instance_and_revision() {
    let (scope, _, _) = fixture();
    let before = serde_json::from_value(serde_json::json!({
        "proxyRunning":true,"profileId":"profile","coreInstanceId":"one",
        "configRevision":"9007199254740992"
    }))
    .unwrap();
    require_same_runtime(&scope, &before, &before).unwrap();
    let mut after = before.clone();
    after.config_revision = Some("9007199254740993".into());
    assert!(require_same_runtime(&scope, &before, &after).is_err());
    after.config_revision = None;
    assert!(require_same_runtime(&scope, &after, &after).is_err());
    after = before.clone();
    after.core_instance_id = Some("two".into());
    assert!(require_same_runtime(&scope, &before, &after).is_err());
    after.profile_id = Some("other".into());
    assert!(require_same_runtime(&scope, &after, &after).is_err());
    after = before.clone();
    after.proxy_running = false;
    assert!(require_same_runtime(&scope, &before, &after).is_err());
}

#[test]
fn policy_topology_preserves_dynamic_choices_but_not_ambiguous_or_changed_groups() {
    use serde_json::json;
    let content = json!({"outbound_groups":[
        {"tag":"Proxy","type":"selector","outbounds":["Auto","a"],"selected":"a"},
        {"tag":"Auto","type":"url_test","outbounds":["a","b"]},
        {"tag":"Chain","type":"relay","proxies":["a","b"]}
    ]});
    let mut groups = crate::kernel::zero::parsing::parse_policy_groups(&json!([
        {"tag":"Auto","kind":"url_test","outbounds":["a","b"],"selected":"b",
            "url_test_members":[{"tag":"b","latency_ms":3,"alive":true}]},
        {"tag":"Chain","kind":"relay","outbounds":["a","b"]},
        {"tag":"Proxy","kind":"selector","outbounds":["Auto","a"],"selected":"Auto"}
    ]));
    let check = |batch: &[GuiPolicyGroup]| require_matching_groups(Some(&content), batch);
    check(&groups).unwrap();
    assert_eq!(groups[0].outbounds[1].delay_ms, Some(3));
    assert_eq!(groups[2].selected.as_deref(), Some("Auto"));
    groups[0].selected = Some("a".into());
    check(&groups).unwrap();
    assert!(check(&groups[..2]).is_err());
    groups[2].kind = "fallback".into();
    assert!(check(&groups).is_err());
    groups[2].kind = "selector".into();
    groups[2].name = "Auto".into();
    assert!(check(&groups).is_err());
}

fn fixture() -> (ClientScope, Vec<GuiPolicyGroup>, ProbeObservation) {
    let scope = ClientScope {
        profile_id: Some(ProfileId("profile".into())),
        config_revision: ConfigRevision(1),
        core_instance_id: CoreInstanceId(2),
    };
    let groups = ["AI", "auto"]
        .into_iter()
        .map(|name| GuiPolicyGroup {
            scope: None,
            name: name.into(),
            kind: "selector".into(),
            selected: Some("leaf".into()),
            available: true,
            reason: None,
            outbounds: vec![GuiPolicyMember {
                tag: "leaf".into(),
                kind: Some("shadowsocks".into()),
                selected: true,
                alive: Some(false),
                delay_ms: None,
                last_checked_unix_ms: Some(1000),
                last_error: Some("old failure".into()),
                failure_kind: None,
            }],
        })
        .collect();
    let observation = ProbeObservation {
        scope: scope.clone(),
        job_kind: ProbeJobKind::Outbound,
        target_tag: "leaf".into(),
        reachable: true,
        latency_ms: Some(638),
        message: None,
        source: ProbeObservationSource::ManualOutbound,
        observed_at_unix_ms: 2000,
        policy_tag: None,
        selected_tag: None,
    };
    (scope, groups, observation)
}

#[test]
fn newer_manual_recovery_updates_all_references_without_changing_selection() {
    let (scope, mut groups, observation) = fixture();
    overlay_observations(&mut groups, &scope, 0, &[observation]);
    for group in groups {
        assert_eq!(group.selected.as_deref(), Some("leaf"));
        let member = &group.outbounds[0];
        assert_eq!(member.alive, Some(true));
        assert_eq!(member.delay_ms, Some(638));
        assert_eq!(member.last_checked_unix_ms, Some(2000));
        assert_eq!(member.last_error, None);
    }
}

#[test]
fn old_or_foreign_observations_never_clear_current_failure() {
    let (scope, groups, observation) = fixture();
    for variant in 0..5 {
        let mut groups = groups.clone();
        let mut observation = observation.clone();
        match variant {
            0 => observation.observed_at_unix_ms = 999,
            1 => observation.observed_at_unix_ms = 1000,
            2 => observation.scope.core_instance_id = CoreInstanceId(1),
            3 => observation.scope.config_revision = ConfigRevision(2),
            _ => observation.scope.profile_id = Some(ProfileId("other".into())),
        }
        overlay_observations(&mut groups, &scope, 0, &[observation]);
        assert_eq!(groups[0].outbounds[0].alive, Some(false));
        assert_eq!(groups[0].outbounds[0].last_checked_unix_ms, Some(1000));
    }
}

#[test]
fn newer_failure_replaces_recovery_and_removes_old_latency() {
    let (scope, mut groups, mut observation) = fixture();
    overlay_observations(&mut groups, &scope, 0, &[observation.clone()]);
    observation.reachable = false;
    observation.observed_at_unix_ms = 3000;
    observation.message = Some("new failure".into());
    overlay_observations(&mut groups, &scope, 0, &[observation]);
    assert_eq!(groups[0].outbounds[0].alive, Some(false));
    assert_eq!(groups[0].outbounds[0].delay_ms, None);
    assert_eq!(
        groups[0].outbounds[0].last_error.as_deref(),
        Some("new failure")
    );
}

#[test]
fn group_probe_cannot_certify_a_leaf_after_selection_changes() {
    let (scope, mut groups, mut observation) = fixture();
    observation.target_tag = "auto".into();
    groups[0].outbounds[0].tag = "auto".into();
    overlay_observations(&mut groups, &scope, 0, &[observation]);
    assert_eq!(groups[0].outbounds[0].alive, Some(false));
    assert_eq!(groups[1].outbounds[0].alive, Some(false));
}

#[tokio::test]
async fn unavailable_runtime_is_an_error_not_a_successful_static_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = crate::models::app_config::AppConfig::default();
    config.core.socket = Some(
        dir.path()
            .join("absent.sock")
            .to_string_lossy()
            .into_owned(),
    );
    let state = AppState::new(config);
    assert!(snapshot(&state).await.is_err());
}

#[test]
fn restored_history_with_a_reused_instance_number_cannot_clear_a_live_failure() {
    let (scope, mut groups, observation) = fixture();
    overlay_observations(&mut groups, &scope, 2500, &[observation]);
    assert_eq!(groups[0].outbounds[0].alive, Some(false));
}
