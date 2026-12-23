//! Opt-in integration against a real local Zero binary. No user sockets,
//! listener configuration, DNS or remote test sites.
use super::*;
use crate::{
    kernel::probes::Run,
    models::{app_config::AppConfig, proxy_config::ProxyConfig},
};
use serde_json::json;
use std::{
    process::{Child, Command},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::sleep,
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
#[ignore = "requires ZNET_TEST_ZERO built with shared_probes_v1"]
async fn shared_probe_live_ipc_selection_history_url_and_cancel() {
    let tmp = tempfile::tempdir_in("/tmp").unwrap();
    let socket = tmp.path().join("control.sock");
    let config = tmp.path().join("test.json");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/204", listener.local_addr().unwrap());
    let delay = Arc::new(AtomicU64::new(150));
    let timing = delay.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let ms = timing.load(Ordering::Relaxed);
            tokio::spawn(async move {
                let mut bytes = [0; 1024];
                if stream.read(&mut bytes).await.is_ok() {
                    sleep(Duration::from_millis(ms)).await;
                    let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").await;
                }
            });
        }
    });
    let content = json!({
        "runtime":{"latency_test_url":url},
        "outbounds":(["a","b"]).map(|tag|json!({"tag":tag,"protocol":{"type":"direct"}})),
        "outbound_groups":[
            {"tag":"suite","type":"selector","outbounds":["a","b","auto50"],"selected":"a"},
            {"tag":"auto50","type":"url_test","outbounds":["a","b"],"url":url,"tolerance_ms":50,"interval_seconds":300},
            {"tag":"auto100","type":"url_test","outbounds":["a","b"],"url":url,"tolerance_ms":100,"interval_seconds":300}
        ],"route":{"final":{"type":"direct"}}
    });
    std::fs::write(&config, content.to_string()).unwrap();
    let mut server = Server(
        Command::new(std::env::var("ZNET_TEST_ZERO").unwrap())
            .current_dir(tmp.path())
            .env("ZERO_DNS_STATE_DIR", tmp.path().join("dns"))
            .stdin(std::process::Stdio::piped())
            .arg("run")
            .arg("--parent-lifetime-stdin")
            .arg("--control-socket")
            .arg(&socket)
            .arg(config)
            .spawn()
            .unwrap(),
    );
    for _ in 0..1200 {
        assert!(server.0.try_wait().unwrap().is_none());
        if socket.exists() {
            break;
        }
        sleep(Duration::from_millis(50)).await;
    }
    assert!(
        socket.exists(),
        "isolated Zero did not expose control socket within 60s"
    );
    let profile: ProxyConfig = serde_json::from_value(json!({
        "id":"test","name":"test","createdAtUnixMs":1,"updatedAtUnixMs":1,"content":content
    }))
    .unwrap();
    let mut cfg = AppConfig::default();
    cfg.core.socket = Some(socket.to_string_lossy().into_owned());
    cfg.active_proxy_config_id = Some(profile.id.clone());
    let db = Arc::new(crate::services::app_database::AppDatabase::open_in(tmp.path()).unwrap());
    let state = AppState::with_database(db, cfg, vec![profile], vec![], vec![]);

    let adapter = state.active_kernel().unwrap();
    let options = CoreIpcOptions {
        socket: Some(socket.to_string_lossy().into_owned()),
        timeout_ms: Some(3000),
    };
    assert!(supported(adapter.as_ref(), &options).await.unwrap());
    let run = |id: &str, tags: Vec<&str>| {
        adapter.run_probes(
            Run {
                operation_id: id.into(),
                tags: tags.into_iter().map(String::from).collect(),
                url: url.clone(),
                timeout_ms: 5000,
            },
            options.clone(),
        )
    };
    sleep(Duration::from_millis(900)).await;
    let batch = run("initial", vec!["suite", "a", "b"]).await.unwrap();
    assert_eq!((batch.completed, batch.total), (2, 2));
    delay.store(80, Ordering::Relaxed);
    assert_eq!(run("faster", vec!["b"]).await.unwrap().status, "completed");
    let screen = crate::services::node_screen::snapshot(&state, None)
        .await
        .unwrap();
    let view = screen.shared_probes.unwrap();
    eprintln!("decisions {:?}", view.decisions);
    assert_eq!(view.actual_targets["suite"], "a");
    assert_eq!(view.actual_targets["auto50"], "b");
    assert_eq!(view.actual_targets["auto100"], "a");
    let node = |tag: &str| screen.nodes.iter().find(|n| n.tag == tag).unwrap();
    let b = node("b");
    assert_eq!(
        node("auto50").last_observed_at_unix_ms,
        b.last_observed_at_unix_ms
    );
    assert_eq!(b.history.last().unwrap().latency_ms, b.latency_ms);
    let groups = crate::services::policy_screen::snapshot(&state)
        .await
        .unwrap();
    assert_eq!(
        groups
            .iter()
            .filter(|g| g.outbounds.iter().any(|m| m.tag == "b"))
            .count(),
        3
    );
    for m in groups
        .iter()
        .flat_map(|g| &g.outbounds)
        .filter(|m| m.tag == "b")
    {
        assert_eq!(
            (m.delay_ms, m.last_checked_unix_ms),
            (b.latency_ms, b.last_observed_at_unix_ms)
        );
    }
    let other = adapter
        .probe_snapshot(
            Query {
                tags: vec!["b".into()],
                url: format!("{url}/other"),
                history: true,
                operation_id: None,
            },
            options.clone(),
        )
        .await
        .unwrap();
    assert!(other.targets[0].latest.is_none());
    delay.store(2000, Ordering::Relaxed);
    let (op, cancel) = tokio::join!(run("stop", vec!["b"]), async {
        sleep(Duration::from_millis(150)).await;
        adapter.cancel_probes("stop".into(), options.clone()).await
    });
    assert!(cancel.unwrap());
    assert_eq!(op.unwrap().status, "cancelled");
}
