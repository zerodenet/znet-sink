use znet_client_core::{
    probe_jobs::ProbeJobs, ClientScope, ConfigRevision, CoreInstanceId, ProbeJobId, ProbeJobKind,
    ProbeJobState, ProbeObservationSource, ProfileId, StartProbeRequest,
};

#[test]
fn deadline_lookup_preserves_job_identity_after_timeout() {
    let scope = ClientScope {
        profile_id: Some(ProfileId("profile".into())),
        config_revision: ConfigRevision(7),
        core_instance_id: CoreInstanceId(3),
    };
    let mut jobs = ProbeJobs::default();
    assert_eq!(jobs.probe_job_deadline_at_unix_ms(ProbeJobId(1)), None);

    let job = jobs
        .start_probe(
            &scope,
            StartProbeRequest {
                kind: ProbeJobKind::Outbound,
                target_tags: vec!["node".into()],
                timeout_ms: Some(1), // Clamped to the minimum when the job is created.
            },
            5_000,
        )
        .unwrap()
        .job;
    assert_eq!(jobs.probe_job_deadline_at_unix_ms(job.id), Some(6_000));

    let terminal = jobs.timeout_probe(job.id, 6_000).unwrap();
    assert_eq!(terminal.state, ProbeJobState::TimedOut);
    let observations = jobs.take_observations();
    assert_eq!(observations.len(), 1);
    assert_eq!(observations[0].scope, scope);
    assert_eq!(observations[0].target_tag, "node");
    assert!(!observations[0].reachable);
    assert_eq!(
        observations[0].source,
        ProbeObservationSource::ManualOutbound
    );
    assert_eq!(jobs.probe_job_deadline_at_unix_ms(job.id), Some(6_000));
    assert_eq!(jobs.get_probe_job(job.id), Some(terminal));
    assert_eq!(jobs.probe_job_deadline_at_unix_ms(ProbeJobId(2)), None);
}
