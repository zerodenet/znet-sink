use super::*;
use crate::client_core::{
    ClientScope, ConfigRevision, CoreInstanceId, ProbeJobKind, ProbeObservation, ProfileId,
};

#[test]
fn direct_group_probe_recovers_without_parent_or_older_samples_overwriting_it() {
    let scope = ClientScope {
        profile_id: Some(ProfileId("test".into())),
        config_revision: ConfigRevision(1),
        core_instance_id: CoreInstanceId(1),
    };
    let member = GuiPolicyMember {
        tag: "auto".into(),
        kind: Some("url_test".into()),
        selected: false,
        alive: None,
        delay_ms: None,
        last_checked_unix_ms: None,
        last_error: None,
        failure_kind: None,
    };
    let mut node = node_from_member(&scope, &member, true);
    let mut observation = ProbeObservation {
        scope,
        job_kind: ProbeJobKind::Outbound,
        target_tag: "auto".into(),
        reachable: false,
        latency_ms: None,
        message: Some("component was stopped".into()),
        source: ProbeObservationSource::ManualOutbound,
        observed_at_unix_ms: 1000,
        policy_tag: None,
        selected_tag: None,
    };
    apply_probe_observation(&mut node, &observation, true);
    assert_eq!(node.alive, Some(false));
    assert_eq!(node.history.len(), 1);
    observation.reachable = true;
    observation.latency_ms = Some(139);
    observation.observed_at_unix_ms = 2000;
    apply_probe_observation(&mut node, &observation, true);
    assert_eq!(node.alive, Some(true));
    assert_eq!(node.latency_ms, Some(139));
    assert_eq!(
        node.last_observation_source,
        Some(NodeObservationSource::ManualOutbound)
    );

    observation.policy_tag = Some("parent".into());
    observation.observed_at_unix_ms = 3000;
    observation.reachable = false;
    apply_probe_observation(&mut node, &observation, true);
    assert_eq!(node.history.len(), 2);
    assert_eq!(node.alive, Some(true));

    observation.policy_tag = Some("auto".into());
    observation.source = ProbeObservationSource::ScheduledPolicy;
    observation.observed_at_unix_ms = 1500;
    apply_probe_observation(&mut node, &observation, true);
    assert_eq!(node.alive, Some(true));
    observation.observed_at_unix_ms = 4000;
    apply_probe_observation(&mut node, &observation, true);
    assert_eq!(node.alive, Some(false));
    assert_eq!(
        node.last_observation_source,
        Some(NodeObservationSource::ScheduledPolicy)
    );
}

#[test]
fn shared_probe_projection_replaces_legacy_history_and_clears_stale_paths() {
    use crate::services::probe::shared;
    use serde_json::json;
    let scope = ClientScope {
        profile_id: Some(ProfileId("test".into())),
        config_revision: ConfigRevision(1),
        core_instance_id: CoreInstanceId(1),
    };
    let member = GuiPolicyMember {
        tag: "b".into(),
        kind: None,
        selected: false,
        alive: Some(false),
        delay_ms: Some(999),
        last_checked_unix_ms: Some(999),
        last_error: None,
        failure_kind: None,
    };
    let mut nodes = [node_from_member(&scope, &member, true)];
    let sample = json!({"version":3,"operation_id":"real","source":"single","outcome":"success","latency_ms":80,"completed_at_unix_ms":100});
    let mut data = json!({"core_instance_id":"zero","config_generation":1,"network_generation":1,"version":4,"operations":[],"decisions":[],
        "targets":[{"target_tag":"b","actual_target":"b","latest":sample,"history":[sample,sample]}]});
    shared::project_nodes(
        serde_json::from_value(data.clone()).unwrap(),
        &scope,
        &mut nodes,
    );
    assert_eq!(
        (
            nodes[0].latency_ms,
            nodes[0].last_observed_at_unix_ms,
            nodes[0].history.len()
        ),
        (Some(80), Some(100), 1)
    );
    data["targets"][0]["latest"]["version"] = json!(4);
    data["targets"][0]["latest"]["outcome"] = json!("inconclusive");
    data["targets"][0]["latest"]["latency_ms"] = json!(null);
    shared::project_nodes(
        serde_json::from_value(data.clone()).unwrap(),
        &scope,
        &mut nodes,
    );
    assert_eq!((nodes[0].alive, nodes[0].history.len()), (None, 1));
    data["network_generation"] = json!(2);
    data["targets"][0]["latest"] = json!(null);
    shared::project_nodes(serde_json::from_value(data).unwrap(), &scope, &mut nodes);
    assert_eq!(
        (
            nodes[0].latency_ms,
            nodes[0].last_observed_at_unix_ms,
            nodes[0].history.len()
        ),
        (None, None, 0)
    );
}
