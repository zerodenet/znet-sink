use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use znet_mobile_runtime::{
    AuthContext, CommandRequest, Error, Identity, Permission, Phase, QueryRequest, QueryResponse,
    RuntimeConfig, RuntimeOwner,
};

struct Echo {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Echo {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let background = stop.clone();
        let thread = thread::spawn(move || {
            while !background.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        thread::spawn(move || {
                            // Darwin can inherit the listener's nonblocking mode. A read
                            // timeout alone does not stop a pre-payload read from failing.
                            socket.set_nonblocking(false).unwrap();
                            socket
                                .set_read_timeout(Some(Duration::from_secs(2)))
                                .unwrap();
                            let mut bytes = [0; 8192];
                            while let Ok(count) = socket.read(&mut bytes) {
                                if count == 0 || socket.write_all(&bytes[..count]).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Echo {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.thread.take().unwrap().join().unwrap();
    }
}
fn port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
fn config(port: u16, target: u16) -> RuntimeConfig {
    RuntimeConfig::parse(&serde_json::json!({"inbounds":[{"tag":"loopback-in","listen":{"address":"127.0.0.1","port":port},"udp":{"enabled":false},"protocol":{"type":"direct","target":"127.0.0.1","port":target}}],"route":{"rules":[],"final":{"type":"direct"}}}).to_string()).unwrap()
}
fn connect(port: u16) -> TcpStream {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(socket) = TcpStream::connect(("127.0.0.1", port)) {
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            return socket;
        }
        assert!(Instant::now() < until, "real proxy listener did not bind");
        thread::sleep(Duration::from_millis(5));
    }
}
fn auth(permissions: Vec<Permission>) -> AuthContext {
    AuthContext {
        subject: Some("native-host-test".into()),
        permissions,
    }
}
fn query(value: serde_json::Value) -> QueryRequest {
    serde_json::from_value(value).unwrap()
}
fn command(value: serde_json::Value) -> CommandRequest {
    serde_json::from_value(value).unwrap()
}

#[test]
fn real_forwarding_survives_ui_executor_and_handle_drop_then_shutdown_releases_listener() {
    let echo = Echo::start();
    let proxy_port = port();
    let ui = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut owner = ui
        .block_on(RuntimeOwner::start(config(proxy_port, echo.port)))
        .unwrap();
    let ui_handle = owner.control();
    let identity = owner.status().identity.unwrap();
    assert_eq!(owner.status().phase, Phase::Spawned);
    drop(ui_handle);
    drop(ui); // The actual Proxy executor is independently owned.
    let mut socket = connect(proxy_port);
    let bytes = vec![0x52; 32 * 1024];
    socket.write_all(&bytes).unwrap();
    let mut received = vec![0; bytes.len()];
    socket.read_exact(&mut received).unwrap();
    assert_eq!(received, bytes);
    drop(socket);
    let ui = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let control = owner.control();
    ui.block_on(async {
        let read = auth(vec![Permission::Read]);
        let snapshot = control
            .query(&identity, &read, query(serde_json::json!({"stats":{}})))
            .await
            .unwrap();
        let QueryResponse::Stats(stats) = snapshot else {
            panic!("wrong stats reply")
        };
        assert!(stats.total_started > 0);
        assert!(stats.bytes_up > 0);
        let stopped = tokio::time::timeout(Duration::from_secs(10), owner.shutdown())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stopped.phase, Phase::Stopped);
        assert_eq!(
            control
                .query(&identity, &read, query(serde_json::json!({"runtime":{}})))
                .await
                .unwrap_err(),
            Error::NotSubmitted
        );
    });
    let rebound = TcpListener::bind(("127.0.0.1", proxy_port)).unwrap();
    drop(rebound);
}

#[tokio::test]
async fn actual_query_and_acknowledged_command_enforce_permissions_and_exact_identity() {
    let mut owner = RuntimeOwner::start(
        RuntimeConfig::parse(r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#).unwrap(),
    )
    .await
    .unwrap();
    let handle = owner.control();
    let identity = owner.status().identity.unwrap();
    let read = auth(vec![Permission::Read]);
    let mode = command(serde_json::json!({"method":"mode.set","params":{"mode":"direct"}}));
    assert_eq!(
        handle
            .command(&identity, &read, mode.clone())
            .await
            .unwrap_err(),
        Error::Forbidden
    );
    let wrong = Identity {
        core_instance_id: "replaced-instance".into(),
        ..identity.clone()
    };
    assert_eq!(
        handle
            .query(&wrong, &read, query(serde_json::json!({"runtime":{}})))
            .await
            .unwrap_err(),
        Error::StaleIdentity
    );
    let receipt = handle
        .command(&identity, &auth(vec![Permission::Admin]), mode)
        .await
        .unwrap();
    assert!(receipt.accepted);
    let current = handle.status().identity.unwrap();
    let QueryResponse::Runtime(snapshot) = handle
        .query(&current, &read, query(serde_json::json!({"runtime":{}})))
        .await
        .unwrap()
    else {
        panic!("wrong runtime reply")
    };
    let QueryResponse::Config(config) = handle
        .query(
            &current,
            &auth(vec![Permission::Admin]),
            query(serde_json::json!({"config":{}})),
        )
        .await
        .unwrap()
    else {
        panic!("wrong config reply")
    };
    assert_eq!(config.mode.kind, "direct");
    assert_eq!(snapshot.core_instance_id, current.core_instance_id);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn every_native_tun_dispatch_is_denied_without_starting_desktop_tun() {
    let tun_config = serde_json::json!({"route":{"rules":[],"final":{"type":"direct"}},"runtime":{"tun":{"name":"should-not-exist","addr":"10.66.0.1/24","tag":"tun-in","auto_route":true,"dns_hijack":false}}});
    assert!(matches!(
        RuntimeOwner::start(RuntimeConfig::parse(&tun_config.to_string()).unwrap()).await,
        Err(Error::NativeTunAdapterUnavailable)
    ));
    let mut owner = RuntimeOwner::start(
        RuntimeConfig::parse(r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#).unwrap(),
    )
    .await
    .unwrap();
    let handle = owner.control();
    let identity = owner.status().identity.unwrap();
    let admin = auth(vec![Permission::Admin]);
    for request in [
        serde_json::json!({"method":"tun.start","params":{}}),
        serde_json::json!({"method":"tun.stop","params":{}}),
        serde_json::json!({"method":"tun.recover","params":{}}),
        serde_json::json!({"method":"config.apply","params":{"config":tun_config}}),
        serde_json::json!({"method":"config.apply_runtime","params":{"config":tun_config}}),
    ] {
        assert_eq!(
            handle
                .command(&identity, &admin, command(request))
                .await
                .unwrap_err(),
            Error::NativeTunAdapterUnavailable
        );
    }
    let QueryResponse::TunStatus(snapshot) = handle
        .query(
            &identity,
            &admin,
            query(serde_json::json!({"tun_status":{}})),
        )
        .await
        .unwrap()
    else {
        panic!("wrong TUN reply")
    };
    assert!(!snapshot.running);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn asynchronous_listener_start_failure_cannot_be_reported_as_confirmed_shutdown() {
    let echo = Echo::start();
    let reserved = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let reserved_port = reserved.local_addr().unwrap().port();
    let mut owner = RuntimeOwner::start(config(reserved_port, echo.port))
        .await
        .unwrap();
    assert_eq!(owner.status().phase, Phase::Spawned); // spawn is explicitly not ready.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(10), owner.shutdown())
            .await
            .unwrap()
            .unwrap_err(),
        Error::CoreFailure
    );
    assert_eq!(owner.status().phase, Phase::Failed);
}

#[test]
fn prepare_android_probe_config_rejects_unprotected_system_dns() {
    let request = serde_json::json!({
        "runtime": {"dns": {"servers": {"local": {"type": "system"}}, "default_server": "local"}}
    });
    assert_eq!(
        znet_mobile_runtime::android_bridge::prepare_android_probe_config(&request.to_string())
            .unwrap_err(),
        "runtime_system_dns_disallowed"
    );
}

#[tokio::test]
async fn canceled_start_or_dropped_native_owner_still_requests_real_cleanup() {
    let echo = Echo::start();
    let proxy_port = port();
    let mut start = Box::pin(RuntimeOwner::start(config(proxy_port, echo.port)));
    std::future::poll_fn(|context| {
        use std::future::Future;
        if let std::task::Poll::Ready(result) = start.as_mut().poll(context) {
            drop(result.unwrap());
        }
        std::task::Poll::Ready(())
    })
    .await;
    drop(start);
    // Request cancellation never turns into a permanent detached listener.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let reserved = TcpListener::bind(("127.0.0.1", proxy_port)).unwrap();
    drop(reserved);
    let owner = RuntimeOwner::start(config(proxy_port, echo.port))
        .await
        .unwrap();
    let handle = owner.control();
    let _ = connect(proxy_port);
    drop(owner);
    tokio::time::timeout(Duration::from_secs(10), async {
        while handle.status().phase != Phase::Stopped {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(TcpListener::bind(("127.0.0.1", proxy_port)).is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acknowledged_round_trips_publish_identity_and_keep_exact_dispatch_preconditions() {
    let mut owner = RuntimeOwner::start(
        RuntimeConfig::parse(r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#).unwrap(),
    )
    .await
    .unwrap();
    let handle = owner.control();
    let admin = auth(vec![Permission::Admin]);
    let read = auth(vec![Permission::Read]);
    for mode in ["direct", "rule"].into_iter().cycle().take(32) {
        let original = handle.status().identity.unwrap();
        let receipt = handle
            .command(
                &original,
                &admin,
                command(serde_json::json!({"method":"mode.set","params":{"mode":mode}})),
            )
            .await
            .unwrap();
        assert!(receipt.accepted);
        let current = handle.status().identity.unwrap();
        assert_eq!(current.core_instance_id, original.core_instance_id);
        assert!(current.config_revision > original.config_revision);
        let QueryResponse::Runtime(runtime) = handle
            .query(&current, &read, query(serde_json::json!({"runtime":{}})))
            .await
            .unwrap()
        else {
            panic!("wrong runtime reply")
        };
        assert_eq!(runtime.core_instance_id, current.core_instance_id);
        assert_eq!(
            handle
                .query(&original, &read, query(serde_json::json!({"runtime":{}})))
                .await
                .unwrap_err(),
            Error::StaleIdentity
        );
        assert!(matches!(
            handle
                .command(
                    &current,
                    &admin,
                    command(serde_json::json!({"method":"mode.set","params":{"mode":"invalid"}})),
                )
                .await,
            Err(Error::Api(_))
        ));
        assert_eq!(handle.status().identity.as_ref(), Some(&current));
        let QueryResponse::Config(config) = handle
            .query(&current, &admin, query(serde_json::json!({"config":{}})))
            .await
            .unwrap()
        else {
            panic!("wrong config reply")
        };
        assert_eq!(config.mode.kind, mode);
    }
    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proxy_only_start_keeps_external_tun_detached_and_detach_leaves_proxy_alive() {
    let echo = Echo::start();
    let proxy_port = port();
    let mut owner = RuntimeOwner::start_with_options(
        config(proxy_port, echo.port),
        znet_mobile_runtime::StartOptions {
            protector: None,
            #[cfg(any(target_os = "linux", target_os = "android"))]
            external_tun: None,
            strip_desktop_tun: true,
            wait_ready: true,
        },
    )
    .await
    .unwrap();

    let evidence = owner.evidence();
    assert!(evidence.proxy_running);
    assert!(!evidence.external_tun_attached);
    assert!(!evidence.protected_egress);

    // Detaching TUN when none is attached succeeds cleanly and keeps proxy running.
    let detached = owner.detach_external_tun().await.unwrap();
    assert!(detached.proxy_running);
    assert!(!detached.external_tun_attached);
    assert!(!detached.protected_egress);

    // Proxy forwarding still works after detach_external_tun.
    let mut socket = connect(proxy_port);
    let payload = b"independent-proxy-only";
    socket.write_all(payload).unwrap();
    let mut received = vec![0u8; payload.len()];
    socket.read_exact(&mut received).unwrap();
    assert_eq!(&received, payload);
    drop(socket);

    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prepare_android_probe_config_starts_port_free_probes_outbound_and_shuts_down_cleanly() {
    // Minimal loopback HTTP 204 endpoint to exercise real Zero Core outbound probing.
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let http_port = listener.local_addr().unwrap().port();
    let stop_http = Arc::new(AtomicBool::new(false));
    let stop_http_bg = stop_http.clone();
    listener.set_nonblocking(true).unwrap();
    let http_thread = thread::spawn(move || {
        while !stop_http_bg.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buf = [0u8; 1024];
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.read(&mut buf);
                    let _ = stream.write_all(
                        b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });

    #[cfg(feature = "dns")]
    let (dns_port, dns_task) = {
        let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = socket.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut query = [0_u8; 512];
            let (size, peer) = socket.recv_from(&mut query).await.unwrap();
            let end = 12 + query[12..size].iter().position(|&byte| byte == 0).unwrap() + 5;
            let mut response = query[..2].to_vec();
            response.extend_from_slice(&[0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]);
            response.extend_from_slice(&query[12..end]);
            response.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 30, 0, 4, 127, 0, 0, 1]);
            socket.send_to(&response, peer).await.unwrap();
        });
        (port, task)
    };
    #[cfg(not(feature = "dns"))]
    let dns_port = 53;

    // Source config intentionally contains listening inbounds, desktop TUN, and missing ZRS rule_set.
    let raw_config = serde_json::json!({
        "inbounds": [
            {
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.1", "port": 17890 },
                "protocol": { "type": "http" }
            }
        ],
        "outbounds": [
            { "tag": "direct-probe", "protocol": { "type": "direct" } }
        ],
        "route": {
            "rule_sets": [
                { "tag": "missing-rs", "type": "file", "path": "/nonexistent/missing.zrs", "format": "zrs" }
            ],
            "rules": [
                { "condition": { "type": "rule_set", "tag": "missing-rs" }, "action": { "type": "direct" } }
            ],
            "final": { "type": "direct" }
        },
        "runtime": {
            "tun": { "enabled": true, "dns_hijack": true },
            "dns": {
                "servers": { "remote": { "type": "udp", "host": "127.0.0.1", "port": dns_port } },
                "default_server": "remote",
                "policy": { "address_family": "ipv4_only" },
                "dispatch": [{ "condition": { "type": "rule_set", "tag": "missing-rs" }, "server": "remote" }]
            }
        }
    })
    .to_string();

    let probe_json = znet_mobile_runtime::android_bridge::prepare_android_probe_config(&raw_config)
        .expect("prepare_android_probe_config must strip inbounds/tun/rule_sets cleanly");
    let probe_val: serde_json::Value = serde_json::from_str(&probe_json).unwrap();
    assert_eq!(probe_val["inbounds"], serde_json::json!([]));
    assert!(probe_val["route"].get("rule_sets").is_none());
    assert!(probe_val["runtime"].get("tun").is_none());

    assert_eq!(
        probe_val["runtime"]["dns"]["servers"]["remote"]["port"],
        dns_port
    );
    assert!(probe_val["runtime"]["dns"].get("dispatch").is_none());

    let runtime_cfg = RuntimeConfig::parse(&probe_json).unwrap();
    let mut owner = RuntimeOwner::start_with_options(
        runtime_cfg,
        znet_mobile_runtime::StartOptions {
            protector: None,
            #[cfg(any(target_os = "linux", target_os = "android"))]
            external_tun: None,
            strip_desktop_tun: true,
            wait_ready: true,
        },
    )
    .await
    .unwrap();

    let evidence = owner.evidence();
    assert!(evidence.proxy_running);
    assert!(!evidence.external_tun_attached);
    assert!(!evidence.protected_egress);

    let identity = owner.status().identity.unwrap();
    let control = owner.control();
    let admin = auth(vec![Permission::Admin]);
    #[cfg(feature = "dns")]
    let hosts = ["127.0.0.1", "android-probe.example"];
    #[cfg(not(feature = "dns"))]
    let hosts = ["127.0.0.1"];
    for host in hosts {
        let resp = control
            .command(
                &identity,
                &admin,
                command(serde_json::json!({
                    "method": "diagnostics.probe_outbound",
                    "params": {
                        "target_tag": "direct-probe",
                        "url": format!("http://{host}:{http_port}/generate_204"),
                    }
                })),
            )
            .await
            .expect("real diagnostics.probe_outbound should succeed on temporary probe core");
        let result = resp.result.unwrap();
        assert_eq!(result["reachable"], true, "{host}: {}", result["error"]);
        assert!(result["latency_ms"].as_u64().is_some());
    }
    #[cfg(feature = "dns")]
    tokio::time::timeout(Duration::from_secs(1), dns_task)
        .await
        .expect("configured resolver must receive the probe query")
        .unwrap();

    let shutdown_started = Instant::now();
    owner.shutdown().await.unwrap();
    assert!(
        shutdown_started.elapsed() < Duration::from_secs(2),
        "probe core shutdown took too long: {:?}",
        shutdown_started.elapsed()
    );

    stop_http.store(true, Ordering::Release);
    http_thread.join().unwrap();
}
