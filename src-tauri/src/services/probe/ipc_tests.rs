use super::*;
use crate::models::app_config::AppConfig;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

#[tokio::test]
async fn manual_probe_sends_the_client_url_on_the_real_ipc_boundary() {
    let directory = tempfile::tempdir_in("/tmp").unwrap();
    let path = directory.path().join("probe.sock");
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let worker = std::thread::spawn(move || {
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        let stream = loop {
            if let Ok((stream, _)) = listener.accept() {
                break stream;
            }
            assert!(Instant::now() < deadline, "client never reached probe peer");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut writer = stream.try_clone().unwrap();
        for line in BufReader::new(stream).lines() {
            let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
            let command = request["type"] == "command";
            let result = if command {
                assert_eq!(request["method"], "diagnostics.probe_outbound");
                assert_eq!(request["params"]["url"], "http://client.example/204");
                assert_eq!(request["params"]["target_tag"], "node-a");
                json!({"reachable":true,"latency_ms":12,"latency_kind":"unified","cold_latency_ms":81,"transport_setup_ms":64,"admission_wait_ms":5})
            } else {
                assert_eq!(request["type"], "subscribe");
                json!("subscribed")
            };
            writeln!(
                writer,
                "{}",
                json!({"api_id":zero_api::API_ID,"id":request["id"],"ok":true,"result":result})
            )
            .unwrap();
            if command {
                break;
            }
        }
    });
    let mut config = AppConfig::default();
    config.core.socket = Some(path.to_string_lossy().into_owned());
    config.core.url_test.url = " http://client.example/204 ".into();
    let state = AppState::new(config);
    let mut scope = state.client_core_snapshot().scope;
    scope.profile_id = Some(crate::client_core::ProfileId("ipc-test".into()));
    let job = state
        .probe_runtime()
        .start(
            &scope,
            StartProbeRequest {
                kind: ProbeJobKind::Outbound,
                target_tags: vec!["node-a".into(), "queued".into()],
                timeout_ms: Some(15_000),
            },
            common::now_unix_ms(),
        )
        .unwrap()
        .job;
    let result = probe_single_with_transport(
        &state,
        job.id,
        "node-a",
        None,
        5_000,
        Some(tokio::time::Instant::now() + Duration::from_secs(15)),
        None,
    )
    .await;
    worker.join().unwrap();
    assert!(result.reachable, "{:?}", result.message);
    let timing = result.timing.unwrap();
    assert_eq!(timing.latency_kind.as_deref(), Some("unified"));
    assert_eq!(timing.cold_latency_ms, Some(81));
    assert_eq!(timing.transport_setup_ms, Some(64));
    assert_eq!(timing.admission_wait_ms, Some(5));

    // The response is available to the worker but has not yet been joined.
    // Timeout wins this ordering; only the actual IPC target has a dispatch.
    let mut jobs = state.probe_runtime().jobs.lock().unwrap();
    jobs.timeout_probe(job.id, job.deadline_at_unix_ms).unwrap();
    let history = jobs.take_observations();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].target_tag, "node-a");
    assert!(!history[0].reachable);
}
