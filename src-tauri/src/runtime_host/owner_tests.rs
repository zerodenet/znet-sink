use super::*;
use std::sync::{atomic::AtomicUsize, Arc, Barrier};

#[test]
fn liveness_check_preserves_the_retired_dial_gate_for_exit_cleanup() {
    let mut process = ManagedCoreProcess::default();
    process.dial_gate = DialGate::new_open();
    let current = process.dial_gate.clone();
    let reader = current.try_acquire_read().unwrap();

    process.invalidate_managed_http_proxy();
    assert!(current.try_acquire_read().is_none());
    let retired = process.invalidate_and_take_dial_gate();
    assert!(Arc::ptr_eq(&current, &retired));
    assert!(process.dial_gate.try_acquire_read().is_none());

    drop(reader);
    retired.close_and_drain();
}

#[test]
fn stopped_during_backoff_cancels_monitor_even_without_a_child() {
    let host = Host::default();
    let generation = host
        .run("start", true, || Ok(host.advance_generation()))
        .unwrap();
    assert!(host.monitor_operation(generation).is_some());
    host.run("stop", false, || {
        host.advance_generation();
        Ok(())
    })
    .unwrap();
    assert!(host.monitor_operation(generation).is_none());
    assert!(!host.snapshot().desired_running);
    let next = host
        .run("start", true, || Ok(host.advance_generation()))
        .unwrap();
    assert!(host.monitor_operation(generation).is_none());
    assert!(host.monitor_operation(next).is_some());
}

#[test]
fn operations_serialize_and_monitor_cannot_mutate_during_start() {
    let host = Arc::new(Host::default());
    let barrier = Arc::new(Barrier::new(3));
    let active = Arc::new(AtomicUsize::new(0));
    let mut threads = Vec::new();
    for _ in 0..2 {
        let (host, barrier, active) = (host.clone(), barrier.clone(), active.clone());
        threads.push(std::thread::spawn(move || {
            barrier.wait();
            host.run("start", true, || {
                assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0);
                assert!(host.monitor_operation(host.generation()).is_none());
                assert_eq!(host.snapshot().operation.as_deref(), Some("start"));
                std::thread::sleep(std::time::Duration::from_millis(10));
                active.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            })
            .unwrap();
        }));
    }
    barrier.wait();
    for thread in threads {
        thread.join().unwrap();
    }
    assert!(host.snapshot().operation.is_none());
}

#[test]
fn failed_and_panicking_operations_leave_diagnostics_and_release_ownership() {
    let host = Host::default();
    host.run::<()>("start", true, || Err(AppError::internal("bind failed")))
        .unwrap_err();
    assert_eq!(host.snapshot().last_error.as_deref(), Some("bind failed"));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        host.run::<()>("stop", false, || panic!("injected"))
    }));
    assert!(host.snapshot().operation.is_none());
    assert_eq!(
        host.snapshot().last_error.as_deref(),
        Some("runtime operation panicked")
    );
    host.run("stop", false, || Ok(())).unwrap();
}

#[cfg(unix)]
#[test]
fn child_cleanup_only_stops_owned_child_and_waits_for_reap() {
    use std::process::{Command, Stdio};
    let mut external = Command::new("sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut owned = Command::new("sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    super::super::stop::stop_owned_child(&mut owned, std::time::Duration::from_secs(1)).unwrap();
    assert!(owned.try_wait().unwrap().is_some());
    assert!(external.try_wait().unwrap().is_none());
    external.stdin.take();
    external.wait().unwrap();
}

#[cfg(unix)]
#[test]
fn owned_http_proxy_tracks_live_child_and_invalidates_immediately_on_exit() {
    use crate::models::core::CoreEndpoint;
    use crate::runtime_host::LocalHttpProxyEndpoint;
    use serde_json::json;
    use std::process::{Command, Stdio};

    let host = Host::default();
    let generation = host.advance_generation();
    let child = Command::new("sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();

    {
        let mut process = host.process().lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(CoreEndpoint {
            transport: "unix-socket".into(),
            path: "/tmp/znet-owner-test.sock".into(),
        });
        process.core_instance_id = Some("inst-owned".into());
        process.managed_http_proxy = Some(LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 7890,
        });
        process.proxy_alive = Arc::new(AtomicBool::new(true));
        process.dial_gate = DialGate::new_open();
    }

    let owned = host.owned_http_proxy().unwrap();
    assert_eq!(owned.pid, pid);
    assert_eq!(owned.generation, generation);
    assert!(owned.proxy_alive.load(Ordering::SeqCst));
    assert_eq!(
        owned.endpoint,
        LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 7890,
        }
    );

    let external_config = json!({
        "inbounds": [{
            "tag": "mixed-in",
            "listen": { "address": "127.0.0.1", "port": 29999 },
            "protocol": { "type": "mixed" }
        }]
    });

    // Non-owned explicit IPC endpoint path MUST leave managed_http_proxy unchanged
    assert!(!host.update_managed_http_proxy_for_endpoint(
        "/tmp/znet-external-other.sock",
        Some("inst-owned"),
        Some(pid),
        &external_config,
    ));
    // Mismatched core_instance_id MUST leave managed_http_proxy unchanged
    assert!(!host.update_managed_http_proxy_for_endpoint(
        "/tmp/znet-owner-test.sock",
        Some("inst-other"),
        Some(pid),
        &external_config,
    ));
    // Missing core_instance_id when owned instance is known MUST leave managed_http_proxy unchanged
    assert!(!host.update_managed_http_proxy_for_endpoint(
        "/tmp/znet-owner-test.sock",
        None,
        Some(pid),
        &external_config,
    ));
    // Mismatched PID MUST leave managed_http_proxy unchanged
    assert!(!host.update_managed_http_proxy_for_endpoint(
        "/tmp/znet-owner-test.sock",
        Some("inst-owned"),
        Some(pid.wrapping_add(1)),
        &external_config,
    ));
    assert!(owned.proxy_alive.load(Ordering::SeqCst));
    assert_eq!(
        host.owned_http_proxy().unwrap().endpoint,
        LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 7890,
        }
    );

    // Verified live config update binding the SAME owned instance updates the recorded endpoint
    // AND invalidates the previous endpoint's proxy_alive token.
    assert!(host.update_managed_http_proxy_for_endpoint(
        "/tmp/znet-owner-test.sock",
        Some("inst-owned"),
        Some(pid),
        &json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.1", "port": 17890 },
                "protocol": { "type": "mixed" }
            }]
        }),
    ));
    assert!(!owned.proxy_alive.load(Ordering::SeqCst));
    let updated = host.owned_http_proxy().unwrap();
    assert!(updated.proxy_alive.load(Ordering::SeqCst));
    assert_eq!(
        updated.endpoint,
        LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 17890,
        }
    );

    // Stop child -> owned_http_proxy() immediately clears and flips proxy_alive=false
    {
        let mut process = host.process().lock().unwrap();
        let child = process.child.as_mut().unwrap();
        child.stdin.take();
        let _ = child.wait();
    }
    assert_eq!(host.owned_http_proxy(), None);
    assert!(!updated.proxy_alive.load(Ordering::SeqCst));
    assert_eq!(host.process().lock().unwrap().managed_http_proxy, None);
    assert_eq!(host.process().lock().unwrap().core_instance_id, None);
}

#[cfg(unix)]
#[test]
fn dial_gate_blocks_invalidation_drain_until_active_dial_drops_then_rejects_new_dials() {
    use crate::models::core::CoreEndpoint;
    use crate::runtime_host::LocalHttpProxyEndpoint;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    let host = Arc::new(Host::default());
    let _generation = host.advance_generation();
    let child = Command::new("sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let mut process = host.process().lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(CoreEndpoint {
            transport: "unix-socket".into(),
            path: "/tmp/znet-dial-gate-test.sock".into(),
        });
        process.core_instance_id = Some("inst-dial-gate".into());
        process.managed_http_proxy = Some(LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 7890,
        });
        process.proxy_alive = Arc::new(AtomicBool::new(true));
        process.dial_gate = DialGate::new_open();
    }

    let owned = host.owned_http_proxy().unwrap();
    let active_dial_guard = host
        .begin_managed_proxy_dial(&owned)
        .expect("live owned proxy must grant a synchronized dial guard");

    let (draining_started_tx, draining_started_rx) = mpsc::channel();
    let (drain_finished_tx, drain_finished_rx) = mpsc::channel();
    let host_for_stop = host.clone();
    let stopper = std::thread::spawn(move || {
        let old_gate = {
            let mut process = host_for_stop.process().lock().unwrap();
            process.invalidate_and_take_dial_gate()
        };
        draining_started_tx.send(()).unwrap();
        // Must block until active_dial_guard drops, with Host::process NOT held.
        old_gate.close_and_drain();
        drain_finished_tx.send(()).unwrap();
    });

    draining_started_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap();

    // No new dial may enter once invalidation has started.
    assert!(host.begin_managed_proxy_dial(&owned).is_none());
    assert!(!owned.proxy_alive.load(Ordering::SeqCst));

    // Invalidation drain MUST still be waiting while active_dial_guard is held.
    assert!(matches!(
        drain_finished_rx.recv_timeout(Duration::from_millis(60)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));

    // Dropping the active dial guard immediately unblocks close_and_drain().
    drop(active_dial_guard);
    drain_finished_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("close_and_drain must unblock immediately after active dial drops");
    stopper.join().unwrap();

    // Still rejected after drain finishes.
    assert!(host.begin_managed_proxy_dial(&owned).is_none());

    // Clean up child
    {
        let mut process = host.process().lock().unwrap();
        if let Some(child) = process.child.as_mut() {
            child.stdin.take();
            let _ = child.wait();
        }
    }
}

#[cfg(unix)]
#[test]
fn pre_invalidate_suspends_and_drains_old_gate_before_apply_and_reopens_only_after_confirm() {
    use crate::models::core::CoreEndpoint;
    use crate::runtime_host::LocalHttpProxyEndpoint;
    use serde_json::json;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    let host = Arc::new(Host::default());
    let _generation = host.advance_generation();
    let child = Command::new("sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();

    {
        let mut process = host.process().lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(CoreEndpoint {
            transport: "unix-socket".into(),
            path: "/tmp/znet-pre-invalidate.sock".into(),
        });
        process.core_instance_id = Some("inst-live-apply".into());
        process.managed_http_proxy = Some(LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 7890,
        });
        process.proxy_alive = Arc::new(AtomicBool::new(true));
        process.dial_gate = DialGate::new_open();
    }

    let same_port_cfg = json!({
        "inbounds": [{
            "tag": "mixed-in",
            "listen": { "address": "127.0.0.1", "port": 7890 },
            "protocol": { "type": "mixed" }
        }]
    });
    let new_port_cfg = json!({
        "inbounds": [{
            "tag": "mixed-in",
            "listen": { "address": "127.0.0.1", "port": 17891 },
            "protocol": { "type": "mixed" }
        }]
    });

    let owned_before = host.owned_http_proxy().unwrap();

    // 1. Same listener endpoint -> MUST NOT disrupt the open gate.
    assert!(!host.pre_invalidate_managed_http_proxy_if_changing(
        Some("/tmp/znet-pre-invalidate.sock"),
        &same_port_cfg,
    ));
    assert!(host.begin_managed_proxy_dial(&owned_before).is_some());

    // 2. Non-owned external IPC endpoint -> MUST NOT disrupt the owned child's gate.
    assert!(!host.pre_invalidate_managed_http_proxy_if_changing(
        Some("/tmp/znet-external-other.sock"),
        &new_port_cfg,
    ));
    assert!(host.begin_managed_proxy_dial(&owned_before).is_some());

    // 3. Changing listener port on the owned child -> MUST suspend and drain the old gate
    //    BEFORE config.apply is sent (blocking on an active dial guard), and keep dials
    //    rejected throughout the in-flight apply window.
    let active_dial_guard = host
        .begin_managed_proxy_dial(&owned_before)
        .expect("live owned proxy must grant dial guard before apply");
    let (pre_started_tx, pre_started_rx) = mpsc::channel();
    let (pre_finished_tx, pre_finished_rx) = mpsc::channel();
    let host_for_apply = host.clone();
    let cfg_for_apply = new_port_cfg.clone();
    let applier = std::thread::spawn(move || {
        pre_started_tx.send(()).unwrap();
        let suspended = host_for_apply.pre_invalidate_managed_http_proxy_if_changing(
            Some("/tmp/znet-pre-invalidate.sock"),
            &cfg_for_apply,
        );
        assert!(suspended);
        pre_finished_tx.send(()).unwrap();
    });

    pre_started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    // Wait until suspend_managed_http_proxy_for_apply has flipped proxy_alive=false.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while owned_before.proxy_alive.load(Ordering::SeqCst) {
        assert!(
            std::time::Instant::now() < deadline,
            "pre_invalidate must flip old proxy_alive=false while draining"
        );
        std::thread::sleep(Duration::from_millis(2));
    }

    // During drain, no new dial may enter AND pre_invalidate must stay blocked on active_dial_guard.
    assert!(host.begin_managed_proxy_dial(&owned_before).is_none());
    assert!(host.owned_http_proxy().is_none());
    assert!(matches!(
        pre_finished_rx.recv_timeout(Duration::from_millis(60)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));

    // Releasing active_dial_guard unblocks pre_invalidate; dials stay closed during in-flight apply,
    // AND the suspended 7890 listener is recorded as blocked for system/env proxy fallback.
    drop(active_dial_guard);
    pre_finished_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("pre_invalidate must finish draining once active dial drops");
    applier.join().unwrap();
    assert!(host.owned_http_proxy().is_none());
    assert!(host.begin_managed_proxy_dial(&owned_before).is_none());
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:7890"));
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://localhost:7890"));
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://[::1]:7890"));
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://0.0.0.0:7890"));
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://[::]:7890"));
    assert!(!host.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:8888"));

    // 4. Only AFTER config.apply succeeds with matching (endpoint, core_instance_id) does a fresh
    //    open DialGate + proxy_alive=true appear for the new listener port!
    assert!(!host.update_managed_http_proxy_for_endpoint(
        "/tmp/znet-pre-invalidate.sock",
        Some("inst-wrong"),
        Some(pid),
        &new_port_cfg,
    ));
    assert!(host.owned_http_proxy().is_none());

    assert!(host.update_managed_http_proxy_for_endpoint(
        "/tmp/znet-pre-invalidate.sock",
        Some("inst-live-apply"),
        Some(pid),
        &new_port_cfg,
    ));
    let owned_after = host
        .owned_http_proxy()
        .expect("confirmed apply must reopen managed proxy on the new port");
    assert_eq!(
        owned_after.endpoint,
        LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 17891,
        }
    );
    assert!(owned_after.proxy_alive.load(Ordering::SeqCst));
    assert!(!Arc::ptr_eq(
        &owned_before.dial_gate,
        &owned_after.dial_gate
    ));
    assert!(host.begin_managed_proxy_dial(&owned_after).is_some());
    assert!(host.begin_managed_proxy_dial(&owned_before).is_none());
    // Old port 7890 remains blocked while the newly confirmed port 17891 is active (not blocked).
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:7890"));
    assert!(!host.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:17891"));

    // Clean up child
    {
        let mut process = host.process().lock().unwrap();
        if let Some(child) = process.child.as_mut() {
            child.stdin.take();
            let _ = child.wait();
        }
    }
}

#[cfg(unix)]
#[test]
fn lock_config_apply_serializes_concurrent_applies_across_pre_invalidate_and_reopen() {
    use crate::models::core::CoreEndpoint;
    use crate::runtime_host::LocalHttpProxyEndpoint;
    use serde_json::json;
    use std::process::{Command, Stdio};

    let host = Arc::new(Host::default());
    let _generation = host.advance_generation();
    let child = Command::new("sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();

    {
        let mut process = host.process().lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(CoreEndpoint {
            transport: "unix-socket".into(),
            path: "/tmp/znet-serial-apply.sock".into(),
        });
        process.core_instance_id = Some("inst-serial".into());
        process.record_active_managed_http_proxy(LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 7890,
        });
        process.proxy_alive = Arc::new(AtomicBool::new(true));
        process.dial_gate = DialGate::new_open();
    }

    let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let (a_in_flight_tx, a_in_flight_rx) = tokio::sync::oneshot::channel::<()>();
        let (release_a_tx, release_a_rx) = tokio::sync::oneshot::channel::<()>();

        let host_a = host.clone();
        let events_a = events.clone();
        let task_a = tokio::spawn(async move {
            let cfg_a = json!({
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 7891 },
                    "protocol": { "type": "mixed" }
                }]
            });
            let _guard = host_a.lock_config_apply().await;
            assert!(host_a.pre_invalidate_managed_http_proxy_if_changing(
                Some("/tmp/znet-serial-apply.sock"),
                &cfg_a,
            ));
            events_a.lock().unwrap().push("A:pre");
            let _ = a_in_flight_tx.send(());
            // Yield while Apply B attempts to start; Apply B MUST block on lock_config_apply().
            let _ = release_a_rx.await;
            assert!(host_a.update_managed_http_proxy_for_endpoint(
                "/tmp/znet-serial-apply.sock",
                Some("inst-serial"),
                Some(pid),
                &cfg_a,
            ));
            events_a.lock().unwrap().push("A:reopen");
        });

        a_in_flight_rx.await.unwrap();

        let host_b = host.clone();
        let events_b = events.clone();
        let task_b = tokio::spawn(async move {
            let cfg_b = json!({
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 7892 },
                    "protocol": { "type": "mixed" }
                }]
            });
            let _guard = host_b.lock_config_apply().await;
            assert!(host_b.pre_invalidate_managed_http_proxy_if_changing(
                Some("/tmp/znet-serial-apply.sock"),
                &cfg_b,
            ));
            events_b.lock().unwrap().push("B:pre");
            tokio::task::yield_now().await;
            assert!(host_b.update_managed_http_proxy_for_endpoint(
                "/tmp/znet-serial-apply.sock",
                Some("inst-serial"),
                Some(pid),
                &cfg_b,
            ));
            events_b.lock().unwrap().push("B:reopen");
        });

        // Give Task B a chance to attempt lock_config_apply() while Task A is mid-apply.
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert_eq!(*events.lock().unwrap(), vec!["A:pre"]);

        // Release Task A -> A reopens first, THEN B pre-invalidates A's port and reopens 7892.
        let _ = release_a_tx.send(());
        task_a.await.unwrap();
        task_b.await.unwrap();
    });

    assert_eq!(
        *events.lock().unwrap(),
        vec!["A:pre", "A:reopen", "B:pre", "B:reopen"]
    );
    let final_owned = host.owned_http_proxy().unwrap();
    assert_eq!(
        final_owned.endpoint,
        LocalHttpProxyEndpoint::Http {
            host: "127.0.0.1".into(),
            port: 7892,
        }
    );
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:7890"));
    assert!(host.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:7891"));
    assert!(!host.is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:7892"));

    // Clean up child
    {
        let mut process = host.process().lock().unwrap();
        if let Some(child) = process.child.as_mut() {
            child.stdin.take();
            let _ = child.wait();
        }
    }
}
