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
    app.tun.enabled = Some(tun);
    let state = AppState::with_domain_data(
        app,
        vec![crate::models::proxy_config::ProxyConfigProfile {
            policy_selections: Default::default(),
            id: "watchdog-test".into(),
            name: "watchdog test".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({
                "inbounds": [{"tag":"test", "listen":{"address":"127.0.0.1","port":7890},"protocol":{"type":"mixed"}}],
                "route": {"rules": [], "final": {"type": "direct"}}
            })),
            active: true,
            managed_source: None,
            updated_at_unix_ms: 0,
            capabilities: Default::default(),
        }],
        vec![],
        vec![],
        vec![],
    );
    let host = state.runtime_host();
    let generation = host
        .run("start", true, || Ok(host.advance_generation()))
        .unwrap();
    let (proxy_host, port) = crate::configuration::preferences::endpoint(&state).unwrap();
    let intent = CaptureIntent {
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
        let (configured_host, configured_port) =
            crate::configuration::preferences::endpoint(&state).unwrap();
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
    lock(state.app_config(), "app_config").unwrap().tun.enabled = Some(false);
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
