use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use znet_plugin_sandbox::{
    contract::*,
    policy::Authority,
    runtime::{
        execute, execute_for_host_with_input_and_sdk, execute_scheduled_for_host_with_input,
        Summary,
    },
};
fn request() -> Request {
    Request {
        capability: Capability::RecordsSummaryRead,
        scope: "selection:demo".into(),
    }
}
fn manifest(source: &str) -> Manifest {
    Manifest {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.test".into(),
        component_id: "summary".into(),
        version: "1.0.0".into(),
        requires_host: "=0.0.1".into(),
        api_version: 1,
        runtime: "javascript-v1".into(),
        minimum_isolation: Isolation::Vm,
        targets: Targets::Only(vec![Target::native_desktop().unwrap()]),
        required: vec![request()],
        optional: vec![],
        requires_methods: vec![],
        configuration: None,
        lifecycle: vec![],
        source_sha256: sha256(source.as_bytes()),
        limits: Limits {
            timeout_ms: 100,
            ..Limits::default()
        },
    }
}
fn component(source: &str) -> Component {
    Component::load(&serde_json::to_vec(&manifest(source)).unwrap(), source).unwrap()
}

#[test]
fn required_sdk_methods_are_an_install_time_contract() {
    let source = "1";
    let mut declared = manifest(source);
    declared.required = vec![Request {
        capability: Capability::SubscriptionsManage,
        scope: "self".into(),
    }];
    declared.requires_methods = vec![
        znet_sink_plugin_sdk::Method::SubscriptionMetadataUpdate,
        znet_sink_plugin_sdk::Method::SubscriptionSyncComplete,
    ];
    assert!(Component::load(&serde_json::to_vec(&declared).unwrap(), source).is_ok());

    let mut missing_permission = declared.clone();
    missing_permission.required = vec![request()];
    assert!(matches!(
        Component::load(&serde_json::to_vec(&missing_permission).unwrap(), source),
        Err(Error::InvalidManifest)
    ));

    let mut duplicate = declared;
    duplicate
        .requires_methods
        .push(znet_sink_plugin_sdk::Method::SubscriptionSyncComplete);
    assert!(matches!(
        Component::load(&serde_json::to_vec(&duplicate).unwrap(), source),
        Err(Error::InvalidManifest)
    ));
}
fn authority(component: &Component) -> Authority {
    let grants = BTreeSet::from([request()]);
    let auth = Authority::admit(component, &grants).unwrap();
    auth.authorize(grants, Duration::from_secs(60)).unwrap();
    auth
}
fn run(source: &str) -> Result<serde_json::Value, Error> {
    let c = component(source);
    execute(
        &c,
        &authority(&c),
        Some((
            "demo".into(),
            Summary {
                records: 3,
                upload_bytes: 4,
                download_bytes: 5,
            },
        )),
        Arc::new(AtomicBool::new(false)),
    )
}
#[test]
fn selected_summary_round_trip() {
    assert_eq!(run(r#"JSON.parse(hostCall(JSON.stringify({capability:'records.summary.read',scope:'selection:demo'})))"#).unwrap()["records"], 3);
}
#[test]
fn default_denied_required_and_admission_ceiling() {
    let c = component("1");
    assert!(matches!(
        Authority::admit(&c, &BTreeSet::new()),
        Err(Error::AdmissionDenied)
    ));
    let auth = Authority::admit(&c, &BTreeSet::from([request()])).unwrap();
    assert!(matches!(auth.begin(&c), Err(Error::Disabled)));
    auth.authorize(BTreeSet::new(), Duration::from_secs(1))
        .unwrap();
    assert!(matches!(auth.begin(&c), Err(Error::PermissionDenied)));
}
#[test]
fn permissions_cannot_be_bypassed_or_errors_swallowed() {
    assert_eq!(
        run(
            r#"try { hostCall('{"capability":"records.summary.read","scope":"selection:other"}'); } catch(e) {} 'leak'"#
        ),
        Err(Error::PermissionDenied)
    );
    assert_eq!(
        run(r#"hostCall('{"capability":"filesystem.read","scope":"all"}')"#),
        Err(Error::PermissionDenied)
    );
}
#[test]
fn host_selection_and_grant_must_both_match() {
    let c =
        component(r#"hostCall('{"capability":"records.summary.read","scope":"selection:demo"}')"#);
    assert_eq!(
        execute(
            &c,
            &authority(&c),
            Some((
                "other".into(),
                Summary {
                    records: 1,
                    upload_bytes: 0,
                    download_bytes: 0
                }
            )),
            Arc::new(AtomicBool::new(false))
        ),
        Err(Error::PermissionDenied)
    );
}
#[test]
fn no_ambient_host_apis_or_dynamic_function_constructor() {
    let output = run(r#"[typeof fetch,typeof process,typeof require,typeof window,typeof __TAURI__,typeof eval,typeof Function,typeof (()=>{}).constructor,typeof (function*(){}).constructor,typeof (async()=>{}).constructor,typeof (async function*(){}).constructor]"#).unwrap();
    assert!(output.as_array().unwrap().iter().all(|v| v == "undefined"));
    assert!(run("import('std')").is_err());
}
#[test]
fn infinite_loop_and_serialization_loop_are_interrupted() {
    assert_eq!(run("while(true){}"), Err(Error::Deadline));
    assert_eq!(run("({toJSON(){while(true){}}})"), Err(Error::Deadline));
}
#[test]
fn output_memory_stack_and_call_budgets() {
    assert_eq!(run("'x'.repeat(70000)"), Err(Error::BudgetExceeded));
    assert!(run("'x'.repeat(100000000)").is_err());
    assert!(run("function recurse(){ return 1+recurse(); } recurse()").is_err());
    assert_eq!(
        run(
            r#"for(let i=0;i<33;i++) hostCall('{"capability":"records.summary.read","scope":"selection:demo"}'); 1"#
        ),
        Err(Error::BudgetExceeded)
    );
    assert_eq!(
        run("hostCall('x'.repeat(131073))"),
        Err(Error::BudgetExceeded)
    );
}
#[test]
fn leases_bind_digest_and_serialize_execution() {
    let c = component("1");
    let a = authority(&c);
    let lease = a.begin(&c).unwrap();
    assert!(matches!(a.begin(&c), Err(Error::Busy)));
    assert!(matches!(
        a.begin(&component("2")),
        Err(Error::DigestMismatch)
    ));
    a.revoke();
    assert_eq!(lease.check(None), Err(Error::Revoked));
    drop(lease);
    a.authorize(BTreeSet::from([request()]), Duration::from_secs(1))
        .unwrap();
    assert!(a.begin(&c).is_ok());
}

#[test]
fn native_host_call_budget_is_separate_from_guest_vm_output_limit() {
    let c = component("1");
    let a = authority(&c);
    let lease = a
        .begin_host_call(&c, Duration::from_secs(120), 8 * 1024 * 1024)
        .unwrap();
    assert_eq!(lease.check(Some(&request())), Ok(()));
    drop(lease);
    assert!(matches!(
        a.begin_host_call(&c, Duration::from_secs(121), 8 * 1024 * 1024),
        Err(Error::BudgetExceeded)
    ));
    assert!(matches!(
        a.begin_host_call(&c, Duration::from_secs(1), 8 * 1024 * 1024 + 1),
        Err(Error::BudgetExceeded)
    ));
}

#[test]
fn scheduled_typed_host_calls_pause_guest_cpu_budget_but_keep_vm_limits() {
    let source = "JSON.parse(hostSdkCall('request')).value";
    let c = component(source);
    let request = request();
    let dispatcher = Arc::new(
        move |lease: &znet_plugin_sandbox::policy::Lease, input: &str| {
            assert_eq!(input, "request");
            lease.check(Some(&request))?;
            std::thread::sleep(Duration::from_millis(150));
            Ok(r#"{"version":1,"ok":true,"value":42}"#.to_string())
        },
    );
    assert_eq!(
        execute_scheduled_for_host_with_input(
            &c,
            &authority(&c),
            serde_json::json!({}),
            Arc::new(AtomicBool::new(false)),
            "0.0.1",
            dispatcher,
        )
        .unwrap(),
        42
    );
}

#[test]
fn ordinary_invocation_can_use_permission_checked_typed_host_call() {
    let c = component("JSON.parse(hostSdkCall('request')).value");
    let requested = request();
    let dispatcher = Arc::new(
        move |lease: &znet_plugin_sandbox::policy::Lease, input: &str| {
            assert_eq!(input, "request");
            lease.check(Some(&requested))?;
            Ok(r#"{"version":1,"ok":true,"value":"logged"}"#.to_string())
        },
    );
    assert_eq!(
        execute_for_host_with_input_and_sdk(
            &c,
            &authority(&c),
            serde_json::json!({}),
            Arc::new(AtomicBool::new(false)),
            "0.0.1",
            dispatcher,
        )
        .unwrap(),
        "logged"
    );
}

#[test]
fn scheduled_typed_host_call_carries_the_max_subscription_payload() {
    let source = "JSON.parse(hostSdkCall('request')).value.length";
    let c = component(source);
    let request = request();
    let dispatcher = Arc::new(
        move |lease: &znet_plugin_sandbox::policy::Lease, input: &str| {
            assert_eq!(input, "request");
            lease.check(Some(&request))?;
            serde_json::to_string(&serde_json::json!({
                "version": 1,
                "ok": true,
                "value": "x".repeat(5 * 1024 * 1024),
            }))
            .map_err(|_| Error::InvalidOutput)
        },
    );
    assert_eq!(
        execute_scheduled_for_host_with_input(
            &c,
            &authority(&c),
            serde_json::json!({}),
            Arc::new(AtomicBool::new(false)),
            "0.0.1",
            dispatcher,
        )
        .unwrap(),
        5 * 1024 * 1024
    );
}
#[test]
fn revoked_running_guest_and_pre_cancelled_guest_release_no_result() {
    // Revoke only after the VM has entered guest code. A fixed sleep can
    // outlast the execution budget when the OS coalesces background timers.
    // Keep spinning even if the host call itself observes the revocation.
    let c = component("try { hostSdkCall('started') } catch (_) {} while (true) {}");
    let auth = authority(&c);
    let revoked = auth.clone();
    let (started, running) = std::sync::mpsc::sync_channel(0);
    let thread = std::thread::spawn(move || {
        running.recv().unwrap();
        revoked.revoke();
    });
    let result = execute_for_host_with_input_and_sdk(
        &c,
        &auth,
        serde_json::json!({}),
        Arc::new(AtomicBool::new(false)),
        "0.0.1",
        Arc::new(move |lease, input| {
            assert_eq!(input, "started");
            lease.check(Some(&request()))?;
            started.send(()).unwrap();
            Ok("null".into())
        }),
    );
    thread.join().unwrap();
    assert_eq!(result, Err(Error::Revoked));
    let c = component("42");
    assert_eq!(
        execute(&c, &authority(&c), None, Arc::new(AtomicBool::new(true))),
        Err(Error::Cancelled)
    );
}
#[test]
fn expiration_and_reauthorization_invalidate_previous_lease() {
    let c = component("1");
    let auth = authority(&c);
    auth.authorize(BTreeSet::from([request()]), Duration::from_millis(1))
        .unwrap();
    let lease = auth.begin(&c).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(lease.check(None), Err(Error::Expired));
    auth.authorize(BTreeSet::from([request()]), Duration::from_secs(1))
        .unwrap();
    assert_eq!(lease.check(None), Err(Error::Revoked));
}
#[test]
fn manifest_and_device_admission_fail_closed() {
    let mut m = manifest("1");
    m.minimum_isolation = Isolation::Process;
    let c = Component::load(&serde_json::to_vec(&m).unwrap(), "1").unwrap();
    assert_eq!(
        execute(&c, &authority(&c), None, Arc::new(AtomicBool::new(false))),
        Err(Error::UnsupportedIsolation)
    );
    let mobile = Target {
        os: Os::Android,
        arch: Arch::Aarch64,
        device: DeviceClass::Phone,
    };
    assert_eq!(
        c.compatible(&mobile, "0.0.1", Isolation::Process),
        Err(Error::IncompatibleDevice)
    );
    assert_eq!(
        c.compatible(
            &Target::native_desktop().unwrap(),
            "9.0.0",
            Isolation::Process
        ),
        Err(Error::IncompatibleVersion)
    );
    assert!(matches!(
        Component::load(&serde_json::to_vec(&m).unwrap(), "2"),
        Err(Error::DigestMismatch)
    ));
    m.host = "zboard".into();
    assert!(matches!(
        Component::load(&serde_json::to_vec(&m).unwrap(), "1"),
        Err(Error::WrongHost)
    ));
}
#[test]
fn fresh_runtime_has_no_previous_guest_globals() {
    assert_eq!(run("globalThis.secret=123; 1").unwrap(), 1);
    assert_eq!(run("typeof secret").unwrap(), "undefined");
}

#[test]
fn duplicate_component_admission_cannot_bypass_a_running_vm_lease() {
    let manager = znet_client_core::capability::Manager::default();
    let c = component("1");
    let ceiling = BTreeSet::from([request()]);
    let first = Authority::admit_with_manager(&c, &ceiling, &manager).unwrap();
    first
        .authorize(ceiling.clone(), Duration::from_secs(60))
        .unwrap();
    let lease = first.begin(&c).unwrap();
    let duplicate = Authority::admit_with_manager(&c, &ceiling, &manager).unwrap();
    assert!(matches!(duplicate.begin(&c), Err(Error::Busy)));
    manager.remove_component("org.example.test/summary");
    assert_eq!(lease.check(None), Err(Error::Revoked));
    assert_eq!(
        duplicate.authorize(ceiling, Duration::from_secs(60)),
        Err(Error::Revoked)
    );
}

#[test]
fn host_revocation_interrupts_a_real_vm_and_releases_its_running_slot() {
    let manager = znet_client_core::capability::Manager::default();
    let source = "while (true) {}";
    let mut manifest = manifest(source);
    manifest.limits.timeout_ms = 2000;
    let c = Component::load(&serde_json::to_vec(&manifest).unwrap(), source).unwrap();
    let ceiling = BTreeSet::from([request()]);
    let authority = Authority::admit_with_manager(&c, &ceiling, &manager).unwrap();
    authority
        .authorize(ceiling, Duration::from_secs(60))
        .unwrap();
    let worker =
        std::thread::spawn(move || execute(&c, &authority, None, Arc::new(AtomicBool::new(false))));
    let deadline = std::time::Instant::now() + Duration::from_secs(1);
    while !manager.component_snapshots()[0].running {
        assert!(std::time::Instant::now() < deadline, "VM failed to start");
        std::thread::sleep(Duration::from_millis(1));
    }
    manager.revoke_component("org.example.test/summary");
    assert_eq!(worker.join().unwrap(), Err(Error::Revoked));
    let snapshot = &manager.component_snapshots()[0];
    assert!(!snapshot.running);
    assert!(!snapshot.enabled);
}

#[test]
fn guest_exception_reclaims_vm_state_without_changing_user_grants() {
    let manager = znet_client_core::capability::Manager::default();
    let c = component("throw new Error('guest')");
    let ceiling = BTreeSet::from([request()]);
    let authority = Authority::admit_with_manager(&c, &ceiling, &manager).unwrap();
    authority
        .authorize(ceiling.clone(), Duration::from_secs(60))
        .unwrap();
    for _ in 0..2 {
        let same = Authority::admit_with_manager(&c, &ceiling, &manager).unwrap();
        assert_eq!(
            execute(&c, &same, None, Arc::new(AtomicBool::new(false))),
            Err(Error::GuestException)
        );
        let snapshot = &manager.component_snapshots()[0];
        assert!(!snapshot.running);
        assert!(snapshot.enabled);
    }
}
