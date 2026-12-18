use super::*;

#[test]
fn status_poll_does_not_restore_proxy_during_a_configuration_operation() {
    let state = AppState::default();
    let _operation = state.proxy_config_operation().try_lock().unwrap();
    assert!(
        !restore_idle_proxy(&state, &CoreProcessState::Exited, || panic!(
            "must not restore during upgrade"
        ))
        .unwrap()
    );
}

#[test]
fn status_poll_does_not_restore_proxy_during_startup() {
    let state = AppState::default();
    assert!(
        !restore_idle_proxy(&state, &CoreProcessState::Starting, || panic!(
            "must not restore during startup"
        ))
        .unwrap()
    );
}

#[test]
fn idle_proxy_recovery_propagates_failure_instead_of_claiming_off() {
    let state = AppState::default();
    let error = restore_idle_proxy(&state, &CoreProcessState::Exited, || {
        Err(AppError::internal("permission denied"))
    })
    .unwrap_err();
    assert_eq!(error.message, "permission denied");
    assert!(restore_idle_proxy(&state, &CoreProcessState::Exited, || Ok(())).unwrap());
}

fn dummy_status(
    core_available: bool,
    health: Option<GuiCoreHealth>,
    system_proxy_owned: bool,
) -> GuiConnectionStatus {
    GuiConnectionStatus {
        connected: compute_connected(core_available, health.as_ref(), system_proxy_owned),
        stage: "status".into(),
        core_available,
        process: crate::models::core_process::CoreProcessStatus {
            state: CoreProcessState::Running,
            pid: Some(42),
            kernel: "zero".into(),
            executable_path: None,
            working_dir: None,
            config_path: None,
            endpoint_path: String::new(),
            started_at_unix_ms: None,
            exited_at_unix_ms: None,
            exit_code: None,
            exit_reason: None,
            last_error: None,
        },
        system_proxy: None,
        system_proxy_owned,
        health,
        health_probe_error: None,
        health_probe_error_code: None,
        stats: Default::default(),
        active_proxy_config_id: None,
        local_proxy_host: "127.0.0.1".into(),
        local_proxy_port: 7890,
        last_error: None,
    }
}

#[test]
fn unknown_or_ping_only_health_never_reports_confirmed_connected_but_remains_operable() {
    // Scenario 10: legacy kernel supporting ping only (`health_status="unknown"`, `probe_source="ping_fallback"`).
    let ping_health = crate::kernel::zero::queries::health_from_legacy_ping(Some("0.0.2".into()));
    let ping_status = dummy_status(true, Some(ping_health), true);
    assert!(ping_status.core_available);
    assert!(
        !ping_status.connected,
        "ping fallback must NOT report confirmed connected=true"
    );
    assert!(
        capture_operable_for_connect(&ping_status),
        "legacy ping-only kernel must remain operable for system proxy connect"
    );

    // Scenario 11: health query omitted `healthy` and `forwarding_ready`.
    let missing_fields = crate::kernel::zero::parsing::parse_health(&serde_json::json!({
        "engine_version": "0.0.2",
        "core_instance_id": "legacy-1"
    }));
    assert_eq!(missing_fields.health_status.as_deref(), Some("unknown"));
    assert_eq!(missing_fields.effective_forwarding_ready(), None);
    let missing_status = dummy_status(true, Some(missing_fields), true);
    assert!(!missing_status.connected);
    assert!(capture_operable_for_connect(&missing_status));

    // Scenario 12: IPC reachable, forwarding explicitly blocked (`forwarding_ready=false`).
    let blocked = GuiCoreHealth {
        process_alive: Some(true),
        healthy: false,
        health_status: Some("degraded".into()),
        forwarding_ready: Some(false),
        degraded_reasons: vec!["config_rollback_failed".into()],
        ..Default::default()
    };
    let blocked_status = dummy_status(true, Some(blocked), true);
    assert!(blocked_status.core_available);
    assert!(!blocked_status.connected);
    assert!(!capture_operable_for_connect(&blocked_status));

    // Scenario 13: localized component degraded, forwarding ready (`healthy=false, forwarding_ready=true`).
    let local_degraded = GuiCoreHealth {
        process_alive: Some(true),
        healthy: false,
        health_status: Some("degraded".into()),
        forwarding_ready: Some(true),
        isolated_components: 1,
        degraded_reasons: vec!["isolated_components:1".into()],
        ..Default::default()
    };
    let degraded_ok_status = dummy_status(true, Some(local_degraded), true);
    assert!(degraded_ok_status.core_available);
    assert!(degraded_ok_status.connected);
    assert!(capture_operable_for_connect(&degraded_ok_status));

    // Scenario 14: IPC disconnected -> not connected & not operable; recovers once healthy health returns.
    let disconnected = dummy_status(false, None, true);
    assert!(!disconnected.connected);
    assert!(!capture_operable_for_connect(&disconnected));
    let recovered = dummy_status(
        true,
        Some(GuiCoreHealth {
            process_alive: Some(true),
            healthy: true,
            health_status: Some("healthy".into()),
            forwarding_ready: Some(true),
            ..Default::default()
        }),
        true,
    );
    assert!(recovered.connected);
    assert!(capture_operable_for_connect(&recovered));
}
