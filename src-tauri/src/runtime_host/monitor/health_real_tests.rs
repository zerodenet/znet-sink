//! Real Zero, an isolated data directory, and loopback TCP flows only.
use super::*;
use crate::kernel::connection;
use crate::kernel::observation::traffic_once;
use crate::kernel::zero::{queries, runtime::observe_tun_once};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
#[cfg(target_os = "macos")]
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::process::{Command, Stdio};
use std::time::Instant;

struct IsolatedKernel {
    state: AppState,
    endpoint: CoreEndpoint,
    pid: u32,
    proxy_addr: std::net::SocketAddr,
    log: std::path::PathBuf,
    dir: tempfile::TempDir,
}

fn start_isolated_kernel(event_budget_bytes: usize) -> IsolatedKernel {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("ipc.sock");
    let path = socket.to_string_lossy().into_owned();
    let endpoint = CoreEndpoint {
        transport: "unix-socket",
        path: path.clone(),
    };
    let reservation = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_addr = reservation.local_addr().unwrap();

    let config = dir.path().join("config.json");
    let log = dir.path().join("core.log");
    std::fs::write(
        &config,
        json!({
            "route":{"rules":[],"final":{"type":"direct"}},
            "runtime":{"control_max_queued_event_bytes":event_budget_bytes,"log":{"level":"debug","files":[{"path":log}]}},
            "inbounds":[{"tag":"local","listen":{"address":"127.0.0.1","port":proxy_addr.port()},"protocol":{"type":"mixed"}}]
        }).to_string(),
    ).unwrap();
    let mut app = crate::models::app_config::AppConfig::default();
    app.system_proxy.local_proxy.port = proxy_addr.port();
    let state = AppState::new(app);
    desired(&state);
    drop(reservation);
    let pid = launch(&state, &endpoint, proxy_addr, dir.path());
    IsolatedKernel {
        state,
        endpoint,
        pid,
        proxy_addr,
        log,
        dir,
    }
}

fn launch(
    state: &AppState,
    endpoint: &CoreEndpoint,
    proxy_addr: std::net::SocketAddr,
    root: &std::path::Path,
) -> u32 {
    let binary = std::env::var("ZNET_TEST_ZERO_BINARY").expect("set ZNET_TEST_ZERO_BINARY");
    let stderr = root.join("core-stderr.log");
    let output = std::fs::File::create(&stderr).unwrap();
    let child = Command::new(binary)
        .current_dir(root)
        .args(["run", "--parent-lifetime-stdin", "--control-socket"])
        .arg(&endpoint.path)
        .arg(root.join("config.json"))
        .env("ZERO_DNS_STATE_DIR", root.join("dns-state"))
        .stdin(Stdio::piped())
        .stdout(output.try_clone().unwrap())
        .stderr(output)
        .spawn()
        .unwrap();
    let pid = child.id();
    {
        let mut managed = state.runtime_host().process().lock().unwrap();
        managed.child = Some(child);
        managed.endpoint = Some(endpoint.clone());
    }
    let wait = Instant::now() + Duration::from_secs(5);
    let ping_timeout = super::super::super::PING_TIMEOUT;
    while tauri::async_runtime::block_on(ping(endpoint, ping_timeout)).is_err() {
        assert!(
            Instant::now() < wait,
            "kernel failed to start:\n{}",
            std::fs::read_to_string(&stderr).unwrap()
        );
        std::thread::sleep(Duration::from_millis(25));
    }

    crate::services::local_proxy::wait_until_listening("127.0.0.1", proxy_addr.port()).unwrap();
    pid
}

#[test]
#[ignore = "requires ZNET_TEST_ZERO_BINARY and three 10-second watchdog intervals"]
fn real_kernel_watchdog_health_survives_initial_snapshot_budget_rejection() {
    let fixture = start_isolated_kernel(1024);
    let IsolatedKernel {
        state,
        endpoint,
        pid,
        proxy_addr,
        log,
        dir,
    } = &fixture;
    let pid = *pid;
    let path = endpoint.path.clone();
    let ping_timeout = super::super::super::PING_TIMEOUT;
    let baseline = read_observations(endpoint, pid, ping_timeout, 0);
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let target_addr = target.local_addr().unwrap();
    let mut flows = Vec::new();
    for _ in 0..8 {
        let mut client = TcpStream::connect_timeout(proxy_addr, ping_timeout).unwrap();
        client.set_read_timeout(Some(ping_timeout)).unwrap();
        write!(
            client,
            "CONNECT {target_addr} HTTP/1.1\r\nHost: {target_addr}\r\n\r\n"
        )
        .unwrap();
        let mut response = [0; 12];
        client.read_exact(&mut response).unwrap();
        assert!(response.ends_with(b"200"), "{response:?}");
        let (peer, _) = target.accept().unwrap();
        flows.push((client, peer));
    }

    let mut history = History::new(Instant::now());
    let mut max_query_times = (Duration::ZERO, Duration::ZERO);
    for _ in 0..MAX_PING_FAILURES {
        let until = Instant::now() + super::super::super::PING_INTERVAL;
        while Instant::now() < until {
            let error = connection::get_or_connect(endpoint.clone(), ping_timeout)
                .err()
                .expect("pressured initial snapshot must be rejected");
            assert_eq!(
                error.details.unwrap()["error"]["code"],
                "resource_exhausted"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        crate::services::log_store::with_test_path(&dir.path().join("app.jsonl"), || {
            check(state, pid, endpoint, ping_timeout, &mut history)
        });
        assert!(history.responsive());
        assert_eq!(
            state.runtime_host().owned_endpoint(),
            Some((pid, path.clone()))
        );
        let (traffic, tun) = read_observations(endpoint, pid, ping_timeout, 8);
        max_query_times.0 = max_query_times.0.max(traffic);
        max_query_times.1 = max_query_times.1.max(tun);
    }

    drop(flows);
    let wait = Instant::now() + Duration::from_secs(5);
    loop {
        match connection::get_or_connect(endpoint.clone(), ping_timeout) {
            Ok(_) => break,
            Err(error) => {
                assert!(
                    Instant::now() < wait,
                    "subscription did not recover: {error:?}"
                );
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    assert_eq!(state.runtime_host().owned_endpoint(), Some((pid, path)));
    read_observations(endpoint, pid, ping_timeout, 0);
    connection::reset_endpoint(endpoint);
    let evidence = std::fs::read_to_string(log).unwrap();
    assert!(
        evidence
            .lines()
            .any(|line| { line.contains("initial_snapshot") && line.contains("QueuedEventBytes") }),
        "{evidence}"
    );
    println!("PID {pid} stayed alive for three watchdog intervals and subscription recovered");
    println!(
        "Baseline traffic/TUN DNS status: {:.2?}/{:.2?}; maximum under event budget pressure: {:.2?}/{:.2?}",
        baseline.0, baseline.1, max_query_times.0, max_query_times.1,
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires ZNET_TEST_ZERO_BINARY and a real macOS Unix socket receive queue"]
fn real_kernel_observations_survive_unread_event_backlog() {
    let fixture = start_isolated_kernel(16 * 1024);
    let endpoint = &fixture.endpoint;
    let timeout = super::super::super::PING_TIMEOUT;
    let baseline = read_observations(endpoint, fixture.pid, timeout, 0);
    let mut subscriber = UnixStream::connect(&endpoint.path).unwrap();
    subscriber.set_read_timeout(Some(timeout)).unwrap();
    writeln!(
        subscriber,
        "{}",
        json!({"type":"subscribe", "id":"held-events", "events":["stats.sampled"]})
    )
    .unwrap();
    let mut ack = String::new();
    BufReader::new(&subscriber).read_line(&mut ack).unwrap();
    let ack: Value = serde_json::from_str(&ack).unwrap();
    assert_eq!(ack["ok"], true);
    assert_eq!(ack["id"], "held-events");

    // Leave the legitimate sample stream unread. Measure the actual receive
    // queue so a quiet or prematurely disconnected subscription cannot pass.
    let fd = subscriber.as_raw_fd();
    let mut capacity = 0 as libc::c_int;
    let mut length = std::mem::size_of_val(&capacity) as libc::socklen_t;
    assert_eq!(
        unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&mut capacity as *mut libc::c_int).cast(),
                &mut length,
            )
        },
        0,
    );
    assert!(capacity > 0);
    let queued_bytes = || {
        let mut bytes = 0 as libc::c_int;
        assert_eq!(unsafe { libc::ioctl(fd, libc::FIONREAD, &mut bytes) }, 0);
        bytes
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while queued_bytes() < capacity * 9 / 10 {
        assert!(Instant::now() < deadline, "event queue never filled");
        std::thread::sleep(Duration::from_millis(100));
    }
    for _ in 0..3 {
        let (traffic, tun) = read_observations(endpoint, fixture.pid, timeout, 0);
        let queued = queued_bytes();
        assert!(queued >= capacity * 9 / 10);
        assert_eq!(
            fixture.state.runtime_host().owned_endpoint(),
            Some((fixture.pid, endpoint.path.clone()))
        );
        println!(
            "PID {}, unread event queue {queued}/{capacity} B, traffic {:.2?}, TUN DNS status {:.2?}",
            fixture.pid, traffic, tun,
        );
        std::thread::sleep(Duration::from_secs(1));
    }
    println!(
        "Baseline traffic/TUN DNS status: {:.2?}/{:.2?}",
        baseline.0, baseline.1
    );
}

fn read_observations(
    endpoint: &CoreEndpoint,
    pid: u32,
    timeout: Duration,
    expected_sessions: u64,
) -> (Duration, Duration) {
    tauri::async_runtime::block_on(async {
        let binding = znet_engine_client::Binding {
            endpoint: endpoint.clone(),
            timeout,
        };
        let started = Instant::now();
        let (runtime, stats) = traffic_once(&binding).await.unwrap();
        let traffic_elapsed = started.elapsed();
        assert_eq!(runtime["pid"], pid);
        assert_eq!(stats.active_sessions, expected_sessions);

        let options = options(endpoint, timeout);
        let started = Instant::now();
        let tun = observe_tun_once(options.clone()).await.unwrap();
        let tun_elapsed = started.elapsed();
        assert!(tun.supported);
        assert!(!tun.enabled);
        assert!(!tun.dns_hijack);
        assert_eq!(tun.dns_hijacked_queries, 0);
        let current = queries::query_value_once("runtime", options).await.unwrap();
        assert_eq!(current["pid"], pid);
        assert_eq!(
            queries::parse_runtime_identity(&runtime).unwrap(),
            queries::parse_runtime_identity(&current).unwrap()
        );
        (traffic_elapsed, tun_elapsed)
    })
}

#[test]
fn watchdog_ping_rejects_wrong_id_and_unsuccessful_reply() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("ipc.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let responder = std::thread::spawn(move || {
        for mode in ["wrong_id", "rejected", "missing_ok", "ok"] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(request["type"], "ping");
            let response = match mode {
                "wrong_id" => json!({"id": "other", "ok": true}),
                "rejected" => {
                    json!({"id": request["id"], "ok": false, "error": {"code": "permission_denied"}})
                }
                "missing_ok" => json!({"id": request["id"], "result": "pong"}),
                _ => json!({"id": request["id"], "ok": true}),
            };
            writeln!(stream, "{response}").unwrap();
        }
    });
    let endpoint = CoreEndpoint {
        transport: "unix-socket",
        path: socket.to_string_lossy().into_owned(),
    };
    for (code, expected) in [
        ("invalid_response", Probe::ControlUnconfirmed),
        ("permission_denied", Probe::AccessDenied),
        ("core_error", Probe::ControlUnconfirmed),
    ] {
        let result = tauri::async_runtime::block_on(ping(&endpoint, Duration::from_secs(1)));
        assert_eq!(result.as_ref().unwrap_err().code, code);
        assert_eq!(classify(result.as_ref().unwrap_err()), expected);
    }
    let result = tauri::async_runtime::block_on(ping(&endpoint, Duration::from_secs(1)));
    assert!(result.is_ok());
    responder.join().unwrap();
}

use super::super::super::{exit_evidence, kill_unresponsive_child, recovery};
use crate::services::log_store::with_test_path;

fn desired(state: &AppState) -> u64 {
    let host = state.runtime_host();
    host.run("start", true, || Ok(host.advance_generation()))
        .unwrap()
}

fn three_timeouts(
    state: &AppState,
    endpoint: &CoreEndpoint,
    pid: u32,
    log: &std::path::Path,
) -> History {
    // Advance the monotonic window, not the process clock. The listener
    // deliberately leaves all three pings and the identity query unread.
    let mut history = History::new(Instant::now() - SILENCE);
    for attempt in 1..=3 {
        with_test_path(log, || {
            check(
                state,
                pid,
                endpoint,
                Duration::from_millis(80),
                &mut history,
            )
        });
        if attempt < 3 {
            assert_eq!(history.last, Probe::ResponseTimeout);
            assert!(!history.stalled());
        }
    }
    history
}

#[test]
fn missing_endpoint_and_stale_or_unlogged_decisions_cannot_stop_a_child() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("receipt.jsonl");
    let endpoint = CoreEndpoint {
        transport: "unix-socket",
        path: dir.path().join("private.sock").display().to_string(),
    };
    let mut app = crate::models::app_config::AppConfig::default();
    app.system_proxy.local_proxy.port = 0;
    let state = AppState::new(app);
    let generation = desired(&state);
    let child = Command::new("sh")
        .args(["-c", "read unused"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    {
        let mut process = state.runtime_host().process().lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(endpoint.clone());
    }
    let mut history = History::new(Instant::now() - SILENCE);
    for _ in 0..4 {
        with_test_path(&log, || {
            check(
                &state,
                pid,
                &endpoint,
                Duration::from_millis(80),
                &mut history,
            )
        });
        assert_eq!(history.last, Probe::EndpointUnavailable);
        assert!(!kill_unresponsive_child(
            &state, generation, pid, &endpoint, &history
        ));
    }
    let _listener = UnixListener::bind(&endpoint.path).unwrap();
    let history = three_timeouts(&state, &endpoint, pid, &log);
    assert!(history.stalled());
    assert_eq!(history.confirmation, Some(Probe::ResponseTimeout));
    let attempt =
        |generation, pid| kill_unresponsive_child(&state, generation, pid, &endpoint, &history);
    assert!(!attempt(generation + 1, pid));
    assert!(!attempt(generation, pid + 1));
    // A directory cannot accept an append. A memory-only log is insufficient.
    assert!(!with_test_path(dir.path(), || attempt(generation, pid)));
    state
        .shutting_down_handle()
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(!attempt(generation, pid));
    state
        .shutting_down_handle()
        .store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(state.runtime_host().owned_endpoint().unwrap().0, pid);
    assert!(with_test_path(&log, || attempt(generation, pid)));
    let lines = std::fs::read_to_string(log).unwrap();
    assert!(!lines.contains("private.sock"));
    let row: Value = serde_json::from_str(lines.lines().last().unwrap()).unwrap();
    assert!(row["occurredAtUnixMs"].as_u64().unwrap() > 0);
    assert_eq!(row["fields"]["trigger"], "watchdog");
    assert_eq!(row["fields"]["pid"], pid);
    assert_eq!(row["fields"]["generation"], generation);
    assert_eq!(row["fields"]["progress"]["consecutiveTimeouts"], 3);
    assert_eq!(
        row["fields"]["progress"]["confirmation"],
        "response_timeout"
    );
    let mut child = state
        .runtime_host()
        .process()
        .lock()
        .unwrap()
        .child
        .take()
        .unwrap();
    let receipt = exit_evidence(generation, pid, child.wait().unwrap(), true, &history);
    assert_eq!(receipt["exit"]["signal"], libc::SIGKILL);
    assert_eq!(receipt["exit"]["reaped"], true);
}

#[test]
fn self_exit_is_not_a_watchdog_kill_even_after_a_stale_timeout() {
    let mut child = Command::new("sh").args(["-c", "exit 23"]).spawn().unwrap();
    let history = History::new(Instant::now());
    let receipt = exit_evidence(7, child.id(), child.wait().unwrap(), false, &history);
    assert_eq!(receipt["exit"]["exitCode"], 23);
    assert_eq!(receipt["exit"]["signal"], Value::Null);
    assert_eq!(receipt["trigger"], "self_exit");
}

fn open_flow(addr: std::net::SocketAddr) -> (TcpStream, TcpStream) {
    let limit = Duration::from_secs(2);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let target = listener.local_addr().unwrap();
    let mut client = TcpStream::connect_timeout(&addr, limit).unwrap();
    client.set_read_timeout(Some(limit)).unwrap();
    write!(
        client,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    let mut reader = BufReader::new(&client);
    reader.read_line(&mut response).unwrap();
    assert!(response.contains("200"), "{response}");
    loop {
        response.clear();
        assert!(reader.read_line(&mut response).unwrap() > 0);
        if response.trim().is_empty() {
            break;
        }
    }
    listener.set_nonblocking(true).unwrap();
    let (peer, _) = listener.accept().unwrap();
    // macOS accepts the listener’s nonblocking mode on the new socket.
    peer.set_nonblocking(false).unwrap();
    peer.set_read_timeout(Some(limit)).unwrap();
    (client, peer)
}

fn transfer((client, peer): &mut (TcpStream, TcpStream)) {
    let mut buf = [0; 4];
    client.write_all(b"ping").unwrap();
    peer.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"ping");
    peer.write_all(b"pong").unwrap();
    client.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"pong");
}

#[test]
#[ignore = "requires ZNET_TEST_ZERO_BINARY, disposable Unix sockets and loopback"]
fn real_kernel_forwarding_vetoes_silent_control_then_frozen_child_is_reaped() {
    let fixture = start_isolated_kernel(16 * 1024);
    let IsolatedKernel {
        state,
        endpoint,
        pid,
        proxy_addr,
        dir,
        ..
    } = &fixture;
    let pid = *pid;
    let generation = state.core_process_monitor_generation();
    let log = dir.path().join("receipt.jsonl");
    let mut flow = open_flow(*proxy_addr);
    transfer(&mut flow);
    // Stall an event consumer, and blackhole independent control reads by
    // temporarily interposing a listener on this isolated child's path.
    let mut held = std::os::unix::net::UnixStream::connect(&endpoint.path).unwrap();
    writeln!(
        held,
        "{}",
        json!({"type":"subscribe","id":"held","events":["stats.sampled"]})
    )
    .unwrap();
    held.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut ack = String::new();
    BufReader::new(&held).read_line(&mut ack).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&ack).unwrap()["ok"], true);
    let saved = dir.path().join("owned.sock");
    std::fs::rename(&endpoint.path, &saved).unwrap();
    let listener = UnixListener::bind(&endpoint.path).unwrap();
    let history = three_timeouts(state, endpoint, pid, &log);
    assert_eq!(history.last, Probe::Forwarding);
    assert!(!kill_unresponsive_child(
        state, generation, pid, endpoint, &history
    ));
    transfer(&mut flow);
    assert_eq!(
        state.runtime_host().owned_endpoint(),
        Some((pid, endpoint.path.clone()))
    );
    assert_eq!(state.core_process_monitor_generation(), generation);
    drop(listener);
    std::fs::rename(saved, &endpoint.path).unwrap();
    tauri::async_runtime::block_on(ping(endpoint, Duration::from_secs(1))).unwrap();
    println!("PID {pid}: same CONNECT flow exchanged bytes across three timeouts and independent recheck");
    // Only the exact disposable child launched by this fixture.
    assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGSTOP) }, 0);
    let history = three_timeouts(state, endpoint, pid, &log);
    assert!(history.stalled());
    assert!(with_test_path(&log, || kill_unresponsive_child(
        state, generation, pid, endpoint, &history
    )));
    let mut child = state
        .runtime_host()
        .process()
        .lock()
        .unwrap()
        .child
        .take()
        .unwrap();
    let receipt = exit_evidence(generation, pid, child.wait().unwrap(), true, &history);
    assert_eq!(receipt["exit"]["signal"], libc::SIGKILL);
    println!("frozen child: {receipt}");
    let plan = json!({"trigger":"watchdog","previous":receipt,"attempt":1});
    let _guard = state.runtime_host().monitor_operation(generation).unwrap();
    let next_generation =
        with_test_path(&log, || recovery::begin_attempt(state, generation, &plan)).unwrap();
    assert_eq!(next_generation, generation + 1);
    let next_pid = launch(state, endpoint, *proxy_addr, dir.path());
    assert_ne!(pid, next_pid);
    assert!(!kill_unresponsive_child(
        state, generation, next_pid, endpoint, &history
    ));
    assert!(!recovery::transferred(state, next_pid, endpoint));
    let mut fresh = open_flow(*proxy_addr);
    transfer(&mut fresh);
    drop(fresh);
    let until = Instant::now() + Duration::from_secs(4);
    while !recovery::transferred(state, next_pid, endpoint) {
        assert!(Instant::now() < until, "replacement traffic not confirmed");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!recovery::transferred(state, pid, endpoint));
    read_observations(endpoint, next_pid, Duration::from_secs(2), 0);
    println!("replacement PID {next_pid}, generation {next_generation}: new bidirectional CONNECT + PID-bound transfer and TUN off confirmed");
}

#[test]
#[ignore = "requires ZNET_TEST_ZERO_BINARY and disposable loopback flows"]
fn real_kernel_gui_event_consumer_matches_burst_sequences() {
    let fixture = start_isolated_kernel(1024 * 1024);
    let addr = fixture.proxy_addr;
    crate::services::gui_events::ipc_tests::verify_burst(
        &fixture.state,
        &fixture.endpoint,
        fixture.pid,
        move || {
            let mut flows: Vec<_> = (0..32).map(|_| open_flow(addr)).collect();
            for flow in &mut flows {
                transfer(flow);
            }
        },
    );
}
