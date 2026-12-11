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
