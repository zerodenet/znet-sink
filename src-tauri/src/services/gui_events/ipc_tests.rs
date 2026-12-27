//! Opt-in wall-clock acceptance. Run each case alone to compare process CPU.
//! Same Unix frames, reader, query, normalization and null UI on both paths;
//! the reference models the previous 50 ms try_recv + synchronous wait.
use super::reads::{Kind, Reply};
use super::*;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::thread;
use znet_engine_client::{Binding, Endpoint, SubscriptionOwner};

const SAMPLES: u64 = 24;

fn run_fixture(serial: bool, lane: Kind) {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let socket = dir.path().join("ipc.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let peer = thread::spawn(move || {
        let expected = match lane {
            Kind::Device => "device_load",
            Kind::Traffic => "stats",
            Kind::Flows => "active_flows",
            Kind::Baseline => unreachable!(),
        };
        let (mut writer, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(writer.try_clone().unwrap()).lines();
        let subscribe: Value = serde_json::from_str(&reader.next().unwrap().unwrap()).unwrap();
        assert_eq!(subscribe["type"], "subscribe");
        writeln!(
            writer,
            "{}",
            json!({"api_id":zero_api::API_ID,"ok":true,"id":subscribe["id"],"result":"subscribed"})
        )
        .unwrap();
        if lane == Kind::Traffic {
            // Refuse only the short single-shot probe, then stall the real
            // pinned fallback for longer than the silence threshold.
            let (mut probe, _) = listener.accept().unwrap();
            let line = BufReader::new(&probe).lines().next().unwrap().unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            assert!(request["request"]["runtime"].is_object());
            writeln!(
                probe,
                "{}",
                json!({"api_id": zero_api::API_ID, "id": request["id"], "ok": false})
            )
            .unwrap();
        }
        let mut next =
            || -> Value { serde_json::from_str(&reader.next().unwrap().unwrap()).unwrap() };
        let runtime = |socket: &mut std::os::unix::net::UnixStream, req: Value| {
            assert!(req["request"]["runtime"].is_object());
            writeln!(socket,"{}",json!({"api_id":zero_api::API_ID,"ok":true,"id":req["id"],"result":{"core_instance_id":"fixture"}})).unwrap();
        };
        if lane != Kind::Device {
            runtime(&mut writer, next());
        }
        let read = next();
        assert!(read["request"][expected].is_object());
        let start = Instant::now();
        for seq in 1..=SAMPLES {
            thread::sleep(
                (start + Duration::from_secs(seq)).saturating_duration_since(Instant::now()),
            );
            let name = if lane == Kind::Traffic && seq < 22 {
                "engine.warning"
            } else {
                "stats.sampled"
            };
            writeln!(writer, "{}",json!({"event_type":name,"core_instance_id":"fixture","sequence":seq,"payload":{"active_sessions":0,"bytes_up":seq,"bytes_down":seq}})).unwrap();
            if seq == 22 {
                let result = match lane {
                    Kind::Device => Value::Null,
                    Kind::Traffic => json!({"active_sessions":0,"bytes_up":1,"bytes_down":1}),
                    Kind::Flows => json!({"items":[]}),
                    Kind::Baseline => unreachable!(),
                };
                writeln!(
                    writer,
                    "{}",
                    json!({"api_id":zero_api::API_ID,"ok":true,"id":read["id"],"result":result})
                )
                .unwrap();
                if lane != Kind::Device {
                    runtime(&mut writer, next());
                }
            }
        }
        assert!(reader.next().is_none(), "unexpected duplicate query");
    });
    let owner = SubscriptionOwner::default();
    let sub = owner.begin(Binding {
        endpoint: Endpoint {
            transport: "unix-socket",
            path: socket.to_string_lossy().into_owned(),
        },
        timeout: Duration::from_secs(30),
    });
    let conn =
        connection::get_or_connect(sub.binding.endpoint.clone(), sub.binding.timeout).unwrap();
    let mut rx = conn.subscribe_events();
    let adapter = AppState::default().active_kernel();
    let query = |kind| {
        let read = reads::read(kind, sub.binding.clone(), conn.clone(), adapter.clone());
        async move {
            match kind {
                Kind::Baseline => Ok(Reply::Baseline(
                    json!({"runtime":{"core_instance_id":"fixture"},"stats":{"active_sessions":2}}),
                )),
                target if target == lane => read.await,
                Kind::Device => Ok(Reply::Device(None)),
                _ => panic!("unexpected read: {kind:?}"),
            }
        }
    };
    let mut latency = vec![];
    let mut peak = 0;
    let mut record = |frame: connection::ReceivedEvent, event: GuiEvent| {
        assert_eq!(event.sequence, Some(latency.len() as u64 + 1));
        assert!(frame.enqueued >= frame.received);
        latency.push(frame.received.elapsed().as_micros());
        peak = peak.max(conn.event_backlog() + 1);
        if event.sequence == Some(SAMPLES) {
            owner.stop();
        }
    };
    let started = Instant::now();
    if serial {
        tauri::async_runtime::block_on(query(Kind::Device)).unwrap();
        while sub.is_current() && started.elapsed() < Duration::from_secs(30) {
            match rx.try_recv() {
                Ok(frame) => {
                    let event = events::normalize_event(&frame);
                    record(frame, event);
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                    thread::sleep(Duration::from_millis(50))
                }
                Err(e) => panic!("{e}"),
            }
        }
    } else {
        let end = tauri::async_runtime::block_on(pump::drive(
            &sub,
            conn.connection_id(),
            rx,
            || Health {
                alive: conn.is_alive(),
                visible: lane != Kind::Flows || started.elapsed() >= Duration::from_millis(300),
                last_push: conn.last_push(),
                pending: conn.has_pending_requests(),
                control_deadline: None,
                received_recently: true,
            },
            query,
            |update| {
                match update {
                    Update::Event(frame, event) => record(frame, event),
                    Update::Gap(reason) => panic!("false gap: {reason}"),
                    _ => {}
                }
                Duration::ZERO
            },
        ));
        assert_eq!(end, End::Stopped);
    }
    assert!(conn.is_alive());
    assert!(!conn.has_pending_requests());
    connection::reset_endpoint(&sub.binding.endpoint);
    peer.join().unwrap();
    latency.sort_unstable();
    assert_eq!(latency.len(), SAMPLES as usize);
    let p99 = latency[(99 * latency.len()).div_ceil(100) - 1];
    println!("serial={serial} n={SAMPLES} p99_us={p99} peak={peak} lane={lane:?} slow_queries=1 rebinds=0");
    if serial {
        assert!(p99 >= 20_000_000 && peak >= 20);
    } else {
        assert!(p99 < 1_000_000 && peak <= 2);
    }
}

#[test]
#[ignore = "24 s Unix IPC serial reference; run alone for CPU comparison"]
fn serial_ipc_reference() {
    run_fixture(true, Kind::Device);
}

#[test]
#[ignore = "24 s Unix IPC acceptance; run alone for CPU comparison"]
fn concurrent_ipc_acceptance() {
    run_fixture(false, Kind::Device);
}

#[test]
#[ignore = "Unix IPC traffic recovery blocked for 22 seconds"]
fn concurrent_ipc_traffic() {
    run_fixture(false, Kind::Traffic);
}

#[test]
#[ignore = "Unix IPC active-flow reconcile blocked for 22 seconds"]
fn concurrent_ipc_flows() {
    run_fixture(false, Kind::Flows);
}

// Run against a disposable kernel only. A second receiver witnesses the raw
// stream independently of the UI consumer; compare exact kernel sequences.
pub(crate) fn verify_burst(
    state: &AppState,
    endpoint: &Endpoint,
    pid: u32,
    burst: impl FnOnce() + Send,
) {
    let owner = SubscriptionOwner::default();
    let sub = owner.begin(Binding {
        endpoint: endpoint.clone(),
        timeout: Duration::from_secs(3),
    });
    let conn = connection::get_or_connect(endpoint.clone(), sub.binding.timeout).unwrap();
    let adapter = state.active_kernel();
    let (ready, start) = std::sync::mpsc::sync_channel(1);
    let mut observed = Vec::new();
    let mut latency = Vec::new();
    let mut peak = 0;
    let mut baselines = 0;
    let mut gaps = Vec::new();
    let mut raw = conn.subscribe_events();
    let mut seen = Vec::new();
    let run_start = Instant::now();
    thread::scope(|scope| {
        let stop = &owner;
        let worker = scope.spawn(move || {
            start.recv_timeout(Duration::from_secs(10)).unwrap();
            burst();
            thread::sleep(Duration::from_secs(2));
            stop.stop();
        });
        let receiver = scope.spawn(|| {
            while sub.is_current() {
                match raw.try_recv() {
                    Ok(frame) => {
                        if frame["event_type"] == "flow.started" {
                            seen.push(frame["sequence"].as_u64().unwrap());
                        }
                    }
                    Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                        thread::sleep(Duration::from_millis(1))
                    }
                    Err(error) => panic!("witness stream: {error}"),
                }
            }
        });
        let end = tauri::async_runtime::block_on(pump::drive(
            &sub,
            conn.connection_id(),
            conn.subscribe_events(),
            || Health {
                alive: conn.is_alive() && run_start.elapsed() < Duration::from_secs(20),
                visible: true,
                last_push: conn.last_push(),
                pending: conn.has_pending_requests(),
                control_deadline: conn.pending_control_deadline(),
                received_recently: true,
            },
            |kind| reads::read(kind, sub.binding.clone(), conn.clone(), adapter.clone()),
            |update| {
                match update {
                    Update::Baseline(snapshot) => {
                        assert_eq!(snapshot["runtime"]["pid"], pid);
                        baselines += 1;
                        if baselines == 1 {
                            ready.send(()).unwrap();
                        }
                    }
                    Update::Event(frame, event) if event.source_event_type == "flow.started" => {
                        let seq = event.sequence.unwrap();
                        let consumed = Instant::now();
                        let lag = consumed.duration_since(frame.received).as_micros();
                        if observed.is_empty() {
                            println!("pid={pid} seq={seq} kernel_unix_ms={:?} host_unix_ms={} rx_us={} queued_us={} consumed_us={}",
                                event.occurred_at_unix_ms, crate::services::common::now_unix_ms(),
                                frame.received.duration_since(run_start).as_micros(),
                                frame.enqueued.duration_since(run_start).as_micros(),
                                consumed.duration_since(run_start).as_micros());
                        }
                        latency.push(lag);
                        peak = peak.max(conn.event_backlog() + 1);
                        observed.push(seq);
                    }
                    Update::Gap(reason) => gaps.push(reason),
                    _ => {}
                }
                Duration::ZERO
            },
        ));
        owner.stop();
        worker.join().unwrap();
        receiver.join().unwrap();
        assert_eq!(end, End::Stopped);
    });
    assert!(conn.is_alive());
    connection::reset_endpoint(endpoint);
    latency.sort_unstable();
    println!("witness={} delivered={} p99_us={:?} channel_peak={peak} baselines={baselines} gaps={gaps:?}",
        seen.len(), observed.len(),latency.last());
    assert_eq!(seen.len(), 32);
    assert_eq!(seen, observed);
    assert!(gaps.is_empty());
    assert_eq!(baselines, 1);
}
