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
    let binary = std::env::var("ZNET_TEST_ZERO_BINARY").expect("set ZNET_TEST_ZERO_BINARY");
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
    let stderr = dir.path().join("core-stderr.log");
    std::fs::write(
        &config,
        json!({
            "route":{"rules":[],"final":{"type":"direct"}},
            "runtime":{"control_max_queued_event_bytes":event_budget_bytes,"log":{"level":"debug","files":[{"path":log}]}},
            "inbounds":[{"tag":"local","listen":{"address":"127.0.0.1","port":proxy_addr.port()},"protocol":{"type":"mixed"}}]
        }).to_string(),
    ).unwrap();
    let output = std::fs::File::create(&stderr).unwrap();
    let state = AppState::default();
    drop(reservation);
    let child = Command::new(binary)
        .current_dir(dir.path())
        .args(["run", "--parent-lifetime-stdin", "--control-socket"])
        .arg(&socket)
        .arg(&config)
        .env("ZERO_DNS_STATE_DIR", dir.path().join("dns-state"))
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
    while tauri::async_runtime::block_on(ping(&endpoint, ping_timeout)).is_err() {
        assert!(
            Instant::now() < wait,
            "kernel failed to start:\n{}",
            std::fs::read_to_string(&stderr).unwrap()
        );
        std::thread::sleep(Duration::from_millis(25));
    }

    crate::services::local_proxy::wait_until_listening("127.0.0.1", proxy_addr.port()).unwrap();
    IsolatedKernel {
        state,
        endpoint,
        pid,
        proxy_addr,
        log,
        dir,
    }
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

    let mut failures = 0;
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
        assert!(!crate::services::log_store::with_test_path(
            &dir.path().join("app.jsonl"),
            || { check(state, pid, endpoint, ping_timeout, &mut failures) }
        ));
        assert_eq!(failures, 0);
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
    let mut failures = 0;
    for (code, restart) in [
        ("invalid_response", false),
        ("permission_denied", false),
        ("core_error", true),
    ] {
        let result = tauri::async_runtime::block_on(ping(&endpoint, Duration::from_secs(1)));
        assert_eq!(result.as_ref().unwrap_err().code, code);
        assert_eq!(record_result(&mut failures, &result), restart);
    }
    let result = tauri::async_runtime::block_on(ping(&endpoint, Duration::from_secs(1)));
    assert!(result.is_ok());
    assert!(!record_result(&mut failures, &result));
    assert_eq!(failures, 0);
    responder.join().unwrap();
}

#[test]
fn watchdog_third_failed_ping_stops_only_the_managed_child() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = CoreEndpoint {
        transport: "unix-socket",
        path: dir
            .path()
            .join("missing.sock")
            .to_string_lossy()
            .into_owned(),
    };
    let state = AppState::default();
    let start_fixture = || {
        Command::new("sh")
            .args(["-c", "read unused"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let child = start_fixture();
    let pid = child.id();
    {
        let mut process = state.runtime_host().process().lock().unwrap();
        process.child = Some(child);
        process.endpoint = Some(endpoint.clone());
    }
    let mut failures = 0;
    for count in 1..=MAX_PING_FAILURES {
        let unresponsive =
            crate::services::log_store::with_test_path(&dir.path().join("app.jsonl"), || {
                check(
                    &state,
                    pid,
                    &endpoint,
                    Duration::from_millis(100),
                    &mut failures,
                )
            });
        assert_eq!(unresponsive, count == MAX_PING_FAILURES);
        assert_eq!(state.runtime_host().owned_endpoint().unwrap().0, pid);
    }
    let mut unrelated = start_fixture();
    super::super::super::kill_unresponsive_child(&state, unrelated.id());
    assert!(unrelated.try_wait().unwrap().is_none());
    drop(unrelated.stdin.take());
    unrelated.wait().unwrap();

    super::super::super::kill_unresponsive_child(&state, pid);
    let mut process = state.runtime_host().process().lock().unwrap();
    assert!(!process.child.take().unwrap().wait().unwrap().success());
}
