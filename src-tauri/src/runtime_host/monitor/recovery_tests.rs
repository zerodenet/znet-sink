use super::*;
use std::cell::Cell;
use std::process::{Command, Stdio};

use crate::models::core::CoreEndpoint;

fn launch_instance(state: &AppState) -> CoreProcessStatus {
    let child = Command::new("sh")
        .args(["-c", "read unused"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut process = state.runtime_host().process().lock().unwrap();
    if let Some(mut previous) = process.child.take() {
        drop(previous.stdin.take());
        previous.wait().unwrap();
    }
    let path = format!("managed-{}.sock", child.id());
    process.status.pid = Some(child.id());
    process.status.endpoint_path.clone_from(&path);
    process.child = Some(child);
    process.endpoint = Some(CoreEndpoint {
        transport: "unix-socket",
        path,
    });
    process.status.clone()
}

fn fixture(tun: bool, proxy: bool) -> (AppState, u64, CaptureIntent) {
    let mut app = crate::models::app_config::AppConfig::default();
    app.system_proxy.tun.enabled = tun;
    let state = AppState::new(app);
    tauri::async_runtime::block_on(crate::services::proxy_config::create(
        &state,
        crate::models::proxy_config::CreateProxyConfigInput {
            name: "watchdog test".into(),
            content: serde_json::json!({"route":{"rules":[],"final":{"type":"direct"}}}),
            activate: true,
        },
    ))
    .unwrap();
    let host = state.runtime_host();
    let generation = host
        .run("start", true, || Ok(host.advance_generation()))
        .unwrap();
    let (proxy_host, port) = {
        let proxy = state.get_app_config().unwrap().system_proxy.local_proxy;
        (proxy.host, proxy.port)
    };
    let intent = CaptureIntent {
        dns_cleanup_failed: false,
        tun_enabled: Ok(tun),
        proxy: Ok(proxy.then(|| restart::SuspendedProxy::fixture(proxy_host, port))),
        proxy_revision: host.proxy_intent_revision(),
        tun_disable_revision: host.tun_disable_revision(),
    };
    (state, generation, intent)
}

#[test]
fn watchdog_capture_replays_each_enabled_combination_on_replacement_pid() {
    for (tun, proxy) in [(true, true), (true, false), (false, true), (false, false)] {
        let (state, generation, intent) = fixture(tun, proxy);
        let previous = launch_instance(&state);
        let instance = launch_instance(&state);
        assert_ne!(previous.pid, instance.pid);
        let tun_applied = Cell::new(false);
        let proxy_applied = Cell::new(false);
        intent
            .restore_tun(&state, generation, &instance, |_, opts| {
                assert_eq!(
                    opts.socket.as_deref(),
                    Some(instance.endpoint_path.as_str())
                );
                tun_applied.set(true);
                Ok(())
            })
            .unwrap();
        let (configured_host, configured_port) = {
            let proxy = state.get_app_config().unwrap().system_proxy.local_proxy;
            (proxy.host, proxy.port)
        };
        intent
            .restore_proxy(
                &state,
                generation,
                &instance,
                |host, port| {
                    assert_eq!((host, port), (configured_host.as_str(), configured_port));
                    Ok(())
                },
                |_| {
                    proxy_applied.set(true);
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!((tun_applied.get(), proxy_applied.get()), (tun, proxy));
    }
}

#[test]
fn watchdog_capture_honors_tun_off_and_proxy_disconnect_during_listener_wait() {
    let (state, generation, intent) = fixture(true, true);
    let instance = launch_instance(&state);
    state.app_config().write().unwrap().system_proxy.tun.enabled = false;
    state.runtime_host().cancel_tun_restore();
    intent
        .restore_tun(&state, generation, &instance, |_, _| {
            panic!("TUN was turned off")
        })
        .unwrap();
    intent
        .restore_proxy(
            &state,
            generation,
            &instance,
            |_, _| {
                let _configuration = state.proxy_config_operation().try_lock().unwrap();
                state.runtime_host().revise_proxy_intent();
                Ok(())
            },
            |_| panic!("proxy was disconnected"),
        )
        .unwrap();
}

#[test]
fn watchdog_capture_does_not_restore_to_a_stopped_or_superseded_instance() {
    let (state, generation, intent) = fixture(true, true);
    let stale = launch_instance(&state);
    let instance = launch_instance(&state);
    intent
        .restore_tun(&state, generation, &stale, |_, _| panic!("PID changed"))
        .unwrap();
    intent
        .restore_proxy(
            &state,
            generation,
            &instance,
            |_, _| {
                let host = state.runtime_host();
                host.run("stop", false, || Ok(host.advance_generation()))
                    .unwrap();
                Ok(())
            },
            |_| panic!("user stopped the core"),
        )
        .unwrap();
}

#[test]
fn watchdog_capture_leaves_system_proxy_off_if_listener_unavailable() {
    let (state, generation, intent) = fixture(true, true);
    let instance = launch_instance(&state);
    let tun_applied = Cell::new(false);
    intent
        .restore_tun(&state, generation, &instance, |_, _| {
            tun_applied.set(true);
            Ok(())
        })
        .unwrap();
    let error = intent
        .restore_proxy(
            &state,
            generation,
            &instance,
            |_, _| Err(AppError::internal("listener unavailable")),
            |_| panic!("listener failed"),
        )
        .unwrap_err();
    assert!(tun_applied.get());
    assert_eq!(error.message, "listener unavailable");
}

#[test]
fn watchdog_capture_skips_unowned_proxy_and_honors_direct_tun_disable() {
    let (state, generation, intent) = fixture(true, false);
    let instance = launch_instance(&state);
    state.runtime_host().cancel_tun_restore();
    intent
        .restore_tun(&state, generation, &instance, |_, _| {
            panic!("TUN was disabled")
        })
        .unwrap();
    intent
        .restore_proxy(
            &state,
            generation,
            &instance,
            |_, _| panic!("proxy was not owned"),
            |_| panic!("proxy was not owned"),
        )
        .unwrap();
}

#[test]
fn real_crash_loop_consumes_only_authorized_generations_and_stops_at_five() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("decisions.jsonl");
    let (state, mut generation, _) = fixture(false, false);
    let host = state.runtime_host();
    let mut used = 0;
    crate::services::log_store::with_test_path(&log, || {
        loop {
            let mut child = Command::new("sh").args(["-c", "exit 23"]).spawn().unwrap();
            let pid = child.id();
            let exit = child.wait().unwrap();
            assert_eq!(exit.code(), Some(23));
            let Some(attempt) = super::super::next_attempt(used) else {
                break;
            };
            let _guard = host.monitor_operation(generation).unwrap();
            let previous = generation;
            let plan = json!({"pid":pid,"exit":super::super::audit::exit(exit),"attempt":attempt});
            generation = begin_attempt(&state, generation, &plan).unwrap();
            assert_eq!(generation, previous + 1);
            assert!(begin_attempt(&state, previous, &plan).is_none());
            used = attempt;
        }
        assert_eq!(used, 5);
        let instance = launch_instance(&state);
        assert!(begin_attempt(&state, generation, &json!({})).is_none());
        assert!(is_current(&state, &instance));
    });
    let rows = std::fs::read_to_string(log).unwrap();
    assert_eq!(rows.lines().count(), 5);
    for (index, row) in rows.lines().enumerate() {
        let entry: serde_json::Value = serde_json::from_str(row).unwrap();
        assert_eq!(entry["fields"]["plan"]["attempt"], index + 1);
        assert_eq!(entry["fields"]["plan"]["exit"]["exitCode"], 23);
    }
}

#[test]
fn capture_failure_never_confirms_recovery() {
    let mut receipt = CaptureRecovery::default();
    assert!(receipt.confirmed());
    receipt.dns_cleanup_failed = true;
    assert!(!receipt.confirmed());
    receipt.dns_cleanup_failed = false;
    receipt.tun_restore_error = Some(AppError::internal("unconfirmed"));
    assert!(!receipt.confirmed());
    receipt.tun_restore_error = None;
    receipt.system_proxy_restore_error = Some(AppError::internal("unconfirmed"));
    assert!(!receipt.confirmed());
}
