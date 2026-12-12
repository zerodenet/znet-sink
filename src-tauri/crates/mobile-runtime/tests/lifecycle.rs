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

#[cfg(all(unix, feature = "http"))]
#[derive(Default)]
struct IsolatedBinder {
    unavailable: AtomicBool,
    calls: std::sync::atomic::AtomicUsize,
}

#[cfg(all(unix, feature = "http"))]
impl znet_mobile_runtime::SocketProtector for IsolatedBinder {
    fn protect_fd(&self, fd: znet_mobile_runtime::RawSocketDescriptor) -> std::io::Result<()> {
        assert!(fd >= 0);
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.unavailable.load(Ordering::SeqCst) {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "test binder failure detail must not be exposed",
            ))
        } else {
            Ok(())
        }
    }

    fn requires_loopback_tcp_protection(&self) -> bool {
        false
    }
}

#[cfg(all(unix, feature = "http"))]
mod fetch {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use znet_mobile_runtime::{
        android_bridge::{AndroidFetchSessions, FetchStartReceipt},
        RawSocketDescriptor, SocketProtector, StartOptions,
    };

    struct ProtectedFixture;
    impl SocketProtector for ProtectedFixture {
        fn protect_fd(&self, fd: RawSocketDescriptor) -> std::io::Result<()> {
            assert!(fd >= 0);
            Ok(())
        }
    }

    fn fetch_config() -> String {
        serde_json::json!({
            "inbounds": [{ "tag": "must-not-bind", "listen": {"address": "127.0.0.1", "port": 0}, "protocol": {"type": "http"} }],
            "outbounds": [{"tag": "selected", "protocol": {"type": "direct"}}],
            "outbound_groups": [{"tag":"policy", "type":"selector", "outbounds":["selected"]}],
            "route":{"rules":[{"condition":{"type":"domain","domain":"example.org"}, "action":{"type":"reject"}}], "final":{"type":"route", "outbound":"policy"}}
        }).to_string()
    }

    async fn launch(sessions: &AndroidFetchSessions, ttl: i32) -> FetchStartReceipt {
        sessions
            .start(
                "fixture-profile".into(),
                fetch_config(),
                Arc::new(ProtectedFixture),
                ttl,
            )
            .await
    }

    // Independent bit-stream encoder; derive Basic auth from the URL as the
    // real HTTP client would, not from the listener's internal credential.
    fn basic(userinfo: &str) -> String {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut value = String::new();
        let (mut buffer, mut bits) = (0u32, 0u8);
        for b in userinfo.bytes() {
            buffer = (buffer << 8) | u32::from(b);
            bits += 8;
            while bits >= 6 {
                bits -= 6;
                value.push(char::from(alphabet[((buffer >> bits) & 63) as usize]));
            }
        }
        assert_eq!(bits, 0);
        value
    }

    async fn get(proxy_port: u16, origin: u16, credentials: Option<&str>) -> String {
        get_at(
            proxy_port,
            (std::net::Ipv4Addr::LOCALHOST, origin).into(),
            credentials,
        )
        .await
    }

    async fn get_at(
        proxy_port: u16,
        origin: std::net::SocketAddr,
        credentials: Option<&str>,
    ) -> String {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", proxy_port))
            .await
            .unwrap();
        let auth = credentials
            .map(|value| format!("Proxy-Authorization: Basic {value}\r\n"))
            .unwrap_or_default();
        stream.write_all(format!("GET http://{origin}/fixture HTTP/1.1\r\nHost: {origin}\r\nConnection: close\r\n{auth}\r\n").as_bytes()).await.unwrap();
        let mut bytes = Vec::new();
        tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        String::from_utf8(bytes).unwrap()
    }

    async fn connect_tunnel(
        proxy_port: u16,
        origin: u16,
        credentials: Option<&str>,
    ) -> (String, BufReader<tokio::net::TcpStream>) {
        let mut stream = BufReader::new(
            tokio::net::TcpStream::connect(("127.0.0.1", proxy_port))
                .await
                .unwrap(),
        );
        let target = format!("127.0.0.1:{origin}");
        let auth = credentials
            .map(|value| format!("Proxy-Authorization: Basic {value}\r\n"))
            .unwrap_or_default();
        stream
            .write_all(
                format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{auth}\r\n").as_bytes(),
            )
            .await
            .unwrap();
        let status = tokio::time::timeout(Duration::from_secs(3), async {
            let mut status = String::new();
            assert_ne!(stream.read_line(&mut status).await.unwrap(), 0);
            let mut line = String::new();
            loop {
                assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                line.clear();
            }
            status
        })
        .await
        .unwrap();
        (status, stream)
    }

    async fn verify_online_proxy(proxy_port: u16, echo_port: u16, phase: &str) {
        let (status, mut stream) = connect_tunnel(proxy_port, echo_port, None).await;
        assert!(status.starts_with("HTTP/1.1 200 "), "{phase}: {status}");
        // The CONNECT response is not proof of forwarding.
        let payload = b"online proxy is live";
        stream.write_all(payload).await.unwrap();
        let mut reply = vec![0; payload.len()];
        tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut reply))
            .await
            .unwrap_or_else(|_| panic!("online tunnel timed out {phase}"))
            .unwrap_or_else(|error| panic!("online tunnel read failed {phase}: {error}"));
        assert_eq!(reply, payload);
    }

    fn assert_released(port: u16) {
        assert!(
            TcpStream::connect(("127.0.0.1", port)).is_err(),
            "old listener still accepts"
        );
        let _reservation =
            TcpListener::bind(("127.0.0.1", port)).expect("original listener port is still owned");
    }

    #[tokio::test]
    async fn authenticated_get_uses_selected_group_and_stop_confirms_original_close() {
        let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_port = origin.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = origin.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.starts_with("GET /fixture HTTP/1.1\r\n"));
            assert!(
                !head.to_ascii_lowercase().contains("proxy-authorization"),
                "credential leaked to origin"
            );
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nfixture",
                )
                .await
                .unwrap();
        });

        let sessions = AndroidFetchSessions::default();
        let binder = Arc::new(IsolatedBinder::default());
        let receipt = sessions
            .start(
                "fixture-profile".into(),
                fetch_config(),
                binder.clone(),
                120,
            )
            .await;
        binder.unavailable.store(true, Ordering::SeqCst);
        assert!(receipt.ok, "start error: {:?}", receipt.error);
        let port = receipt.port.unwrap();
        let json = serde_json::to_value(&receipt).unwrap();
        assert!(json.get("httpProxyUrl").is_some() && json["error"].is_null());
        let url = receipt.http_proxy_url.unwrap();
        let (userinfo, address) = url
            .strip_prefix("http://")
            .unwrap()
            .split_once('@')
            .unwrap();
        assert_eq!(address, format!("127.0.0.1:{port}"));
        let response = get(port, origin_port, Some(&basic(userinfo))).await;
        assert!(response.starts_with("HTTP/1.1 200 ") && response.ends_with("fixture"));
        server.await.unwrap();
        let echo = Echo::start();
        let (status, mut tunnel) = connect_tunnel(port, echo.port, Some(&basic(userinfo))).await;
        assert!(status.starts_with("HTTP/1.1 200 "), "{status}");
        tunnel.write_all(b"tunnel").await.unwrap();
        let mut payload = [0; 6];
        tokio::time::timeout(Duration::from_secs(3), tunnel.read_exact(&mut payload))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&payload, b"tunnel");
        assert_eq!(binder.calls.load(Ordering::SeqCst), 0);
        drop(tunnel);
        let id = receipt.instance.unwrap();
        let stopped = sessions.stop(id.clone()).await;
        assert!(stopped.ok && stopped.stopped && stopped.was_running);
        assert_eq!(stopped.instance.as_deref(), Some(id.as_str()));
        assert_released(port);
        let again = sessions.stop(id).await;
        assert!(again.ok && again.stopped && !again.was_running);
    }

    #[tokio::test]
    #[ignore = "requires ZERO_TEST_HOST_IPV4 selecting an available non-loopback interface"]
    async fn fetch_non_loopback_requires_live_protection_and_recovers_same_session() {
        let ip: std::net::Ipv4Addr = std::env::var("ZERO_TEST_HOST_IPV4")
            .unwrap()
            .parse()
            .unwrap();
        assert!(!ip.is_loopback() && !ip.is_unspecified());
        let origin = tokio::net::TcpListener::bind((ip, 0)).await.unwrap();
        let destination = origin.local_addr().unwrap();

        let sessions = AndroidFetchSessions::default();
        let binder = Arc::new(IsolatedBinder::default());
        let receipt = sessions
            .start(
                "fixture-profile".into(),
                fetch_config(),
                binder.clone(),
                120,
            )
            .await;
        assert!(receipt.ok, "start error: {:?}", receipt.error);
        let port = receipt.port.unwrap();
        let url = receipt.http_proxy_url.unwrap();
        let creds = basic(
            url.strip_prefix("http://")
                .unwrap()
                .split_once('@')
                .unwrap()
                .0,
        );

        binder.unavailable.store(true, Ordering::SeqCst);
        let response = get_at(port, destination, Some(&creds)).await;
        assert!(!response.starts_with("HTTP/1.1 200 "));
        assert!(binder.calls.load(Ordering::SeqCst) > 0);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), origin.accept())
                .await
                .is_err()
        );

        binder.unavailable.store(false, Ordering::SeqCst);
        let previous_calls = binder.calls.load(Ordering::SeqCst);
        let server = tokio::spawn(async move {
            let (mut stream, _) = origin.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            assert!(head.starts_with(b"GET /fixture HTTP/1.1\r\n"));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nlan")
                .await
                .unwrap();
        });
        let response = get_at(port, destination, Some(&creds)).await;
        assert!(response.starts_with("HTTP/1.1 200 ") && response.ends_with("lan"));
        assert!(binder.calls.load(Ordering::SeqCst) > previous_calls);
        server.await.unwrap();
        assert!(sessions.stop(receipt.instance.unwrap()).await.stopped);
        assert_released(port);
    }

    #[tokio::test]
    async fn fetch_rejects_missing_and_incorrect_basic_before_opening_upstream() {
        let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sessions = AndroidFetchSessions::default();
        let receipt = launch(&sessions, 120).await;
        let port = receipt.port.expect("fetch listener");
        for auth in [None, Some("d3Jvbmc6d3Jvbmc=")] {
            let response = get(port, origin.local_addr().unwrap().port(), auth).await;
            assert!(response.starts_with("HTTP/1.1 407 "));
            let (status, _) = connect_tunnel(port, origin.local_addr().unwrap().port(), auth).await;
            assert!(status.starts_with("HTTP/1.1 407 "));
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(50), origin.accept())
                .await
                .is_err()
        );
        assert!(sessions.stop(receipt.instance.unwrap()).await.stopped);
    }

    #[tokio::test]
    async fn fetch_concurrent_start_and_stale_stop_never_replace_a_live_session() {
        let sessions = AndroidFetchSessions::default();
        let no_selection = sessions
            .start(
                "fixture-profile".into(),
                r#"{"route":{"rules":[],"final":{"type":"direct"}}}"#.into(),
                Arc::new(ProtectedFixture),
                120,
            )
            .await;
        assert_eq!(
            no_selection.error.as_deref(),
            Some("fetch_selected_outbound_required")
        );
        let (a, b) = tokio::join!(launch(&sessions, 120), launch(&sessions, 120));
        let (winner, loser) = if a.ok { (a, b) } else { (b, a) };
        assert!(winner.ok && !loser.ok);
        assert_eq!(loser.error.as_deref(), Some("fetch_runtime_busy"));
        let stale = sessions.stop("old-instance".into()).await;
        assert_eq!(stale.error.as_deref(), Some("fetch_stale_instance"));
        let missing = sessions.stop(String::new()).await;
        assert_eq!(missing.error.as_deref(), Some("fetch_instance_required"));
        assert!(TcpStream::connect(("127.0.0.1", winner.port.unwrap())).is_ok());
        assert!(sessions.stop(winner.instance.unwrap()).await.stopped);
    }

    #[tokio::test]
    async fn fetch_start_stop_preserves_the_active_runtime_and_external_tun_where_supported() {
        let echo = Echo::start();
        let online_port = port();
        let online_config = serde_json::json!({
            "inbounds": [{"tag": "online", "listen": {"address": "127.0.0.1", "port": online_port},
                "protocol": {"type": "http"}}],
            "route": {"rules": [], "final": {"type": "direct"}}
        });
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let (tun, _peer) = std::os::unix::net::UnixDatagram::pair().unwrap();
        let mut online = RuntimeOwner::start_with_options(
            RuntimeConfig::parse(&online_config.to_string()).unwrap(),
            StartOptions {
                protector: Some(Arc::new(ProtectedFixture)),
                wait_ready: true,
                #[cfg(any(target_os = "linux", target_os = "android"))]
                external_tun: Some(znet_mobile_runtime::ExternalTunSpec {
                    fd: tun.into(),
                    addr: "198.18.0.1".into(),
                    mask: "255.255.255.0".into(),
                    secondary_addr: None,
                    mtu: 1500,
                    tag: "fixture-tun".into(),
                    dual_stack: false,
                    dns_hijack: false,
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let before = online.evidence();
        assert!(before.proxy_running && before.protected_egress);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        assert!(before.external_tun_attached);
        verify_online_proxy(online_port, echo.port, "before fetch").await;
        let sessions = AndroidFetchSessions::default();
        let fetch = launch(&sessions, 120).await;
        assert!(fetch.ok, "start error: {:?}", fetch.error);
        assert_eq!(online.evidence(), before);
        verify_online_proxy(online_port, echo.port, "while fetch is live").await;
        assert!(sessions.stop(fetch.instance.unwrap()).await.stopped);
        assert_eq!(online.evidence(), before);
        verify_online_proxy(online_port, echo.port, "after fetch retires").await;
        online.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn fetch_ttl_clamps_to_ten_seconds_and_retires_without_a_manual_stop() {
        let sessions = AndroidFetchSessions::default();
        let now = Instant::now();
        let fetch = launch(&sessions, 0).await;
        let port = fetch.port.expect("fetch listener");
        assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
        tokio::time::timeout(Duration::from_secs(15), async {
            while tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap();
        assert!(now.elapsed() >= Duration::from_secs(10));
        // Wait for the *positive owner receipt*, not just the TCP symptom.
        let expired = sessions.stop(fetch.instance.unwrap()).await;
        assert!(expired.ok && expired.stopped && !expired.was_running);
        assert_released(port);
    }
}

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
                            // Some Unix kernels inherit O_NONBLOCK on accept.
                            // This worker uses blocking Read with a deadline;
                            // otherwise it can close before the client writes.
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
    let address = reserved.local_addr().unwrap();
    let mut failures = zero_proxy::Proxy::startup_bind_failures_for_test();
    let mut owner = RuntimeOwner::start(config(address.port(), echo.port))
        .await
        .unwrap();
    let spawned = owner.status();
    assert_eq!(spawned.phase, Phase::Spawned);
    let identity = spawned.identity.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (instance, tag, listen, kind) = failures.recv().await.unwrap();
            if instance != identity.core_instance_id {
                continue;
            }
            assert_eq!(tag, "loopback-in");
            assert_eq!(listen, address);
            assert_eq!(kind, std::io::ErrorKind::AddrInUse);
            break;
        }
        assert_eq!(owner.shutdown().await.unwrap_err(), Error::CoreFailure);
    })
    .await
    .expect("expected this listener's bind failure and shutdown within 10 s");
    let failed = owner.status();
    assert_eq!(failed.phase, Phase::Failed);
    assert_eq!(failed.issue, Some(Error::CoreFailure));
    assert_eq!(failed.identity, Some(identity));
    assert_eq!(
        owner.evidence().last_error.as_deref(),
        Some("runtime_stop_failed")
    );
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

#[test]
fn android_offline_probe_config_only_copies_allowed_telemetry_fields() {
    use znet_mobile_runtime::{android_bridge::prepare_android_probe_config, RuntimeConfig};
    let default_json = prepare_android_probe_config("{}").unwrap();
    let defaults = RuntimeConfig::parse(&default_json).unwrap().runtime;
    assert_eq!(defaults.event_log_capacity, zero_config::DEFAULT_EVENT_LOG_CAPACITY);
    assert_eq!(defaults.event_log_stats_max_bytes, None);
    assert_eq!(defaults.effective_device_load_sample_interval_seconds(), 30);

    let minimal = prepare_android_probe_config(r#"{
        "inbounds":[{"type":"tun"}],
        "runtime":{"event_log_capacity":64,"event_log_stats_max_bytes":65536,
            "device_load_sample_interval_seconds":0,"unknown_option":{"value":true}}
    }"#).unwrap();
    let value: serde_json::Value = serde_json::from_str(&minimal).unwrap();
    assert_eq!(value["inbounds"], serde_json::json!([]));
    assert_eq!(value["runtime"], serde_json::json!({"event_log_capacity":64,
        "event_log_stats_max_bytes":65536,"device_load_sample_interval_seconds":0}));
    for (key, invalid) in [
        ("event_log_capacity", 0),
        ("event_log_stats_max_bytes", 0),
        ("device_load_sample_interval_seconds", 3601),
    ] {
        let input = format!(r#"{{"runtime":{{"{key}":{invalid}}}}}"#);
        assert!(prepare_android_probe_config(&input).is_err(), "{key} must be validated by Core");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_protect_futures_do_not_serialize_the_mobile_owner_mailbox() {
    use std::{future::Future, io, os::fd::BorrowedFd, pin::Pin};
    use tokio::{sync::Semaphore, task::JoinSet};
    use znet_mobile_runtime::{RawSocketDescriptor, SocketProtector, StartOptions};

    struct Gate {
        wait: bool,
        entered: Semaphore,
        release: Semaphore,
    }
    impl SocketProtector for Gate {
        fn protect_fd(&self, _: RawSocketDescriptor) -> io::Result<()> {
            Err(io::Error::other("unexpected synchronous probe protection"))
        }

        fn protect_fd_async<'a>(
            &'a self,
            fd: BorrowedFd<'a>,
            _: Option<tokio::time::Instant>,
        ) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'a>> {
            Box::pin(async move {
                self.entered.add_permits(1);
                if self.wait {
                    self.release.acquire().await.unwrap().forget();
                }
                use std::os::fd::AsRawFd;
                assert!(fd.as_raw_fd() >= 0);
                // This fixture never authorizes I/O to the reserved test address.
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "fixture rejected"))
            })
        }
    }

    const PROBES: usize = 24;
    const CORE_SLOTS: usize = 8;
    let config = serde_json::json!({
        "outbounds":[{"tag":"direct-probe","protocol":{"type":"direct"}}],
        "route":{"final":{"type":"direct"}},
        "runtime":{"diagnostic_max_operations":CORE_SLOTS}
    });
    for wait in [false, true] {
        let gate = Arc::new(Gate { wait, entered: Semaphore::new(0), release: Semaphore::new(0) });
        let mut owner = RuntimeOwner::start_with_options(
            RuntimeConfig::parse(&config.to_string()).unwrap(),
            StartOptions {
                protector: Some(gate.clone()),
                wait_ready: true,
                ..StartOptions::default()
            },
        )
        .await
        .unwrap();
        let control = owner.control();
        let identity = owner.status().identity.unwrap();
        let admin = auth(vec![Permission::Admin]);
        let mut probes = JoinSet::new();
        for n in 0..PROBES {
            let (control, identity, admin) = (control.clone(), identity.clone(), admin.clone());
            probes.spawn(async move {
                control.command(&identity, &admin, command(serde_json::json!({
                    "method":"diagnostics.probe_outbound",
                    "params":{"target_tag":"direct-probe", "url":format!("http://203.0.113.42/generate_204?probe={n}"), "operation_id":format!("protect-gate-{n}")}
                }))).await
            });
        }
        if wait {
            // Saturate actual Core work, not the larger owner command pool.
            tokio::time::timeout(
                Duration::from_secs(2),
                gate.entered.acquire_many(CORE_SLOTS as u32),
            )
            .await
            .expect("eight probes must concurrently reach the async protect hook")
            .unwrap()
            .forget();
            assert_eq!(probes.len(), PROBES);
            assert!(tokio::time::timeout(Duration::from_millis(50), gate.entered.acquire())
                .await
                .is_err(), "ninth protect call before release");
            println!("protect workload: {PROBES} submitted, {CORE_SLOTS} waiting at the hook");
        }
        let validate = command(serde_json::json!({"method":"config.validate","params":{"config":config}}));
        let mut latency = Vec::new();
        for _ in 0..PROBES {
            let sent = Instant::now();
            tokio::time::timeout(Duration::from_secs(1), control.command(&identity, &admin, validate.clone()))
                .await.expect("the owner must respond while protection is pending").unwrap();
            latency.push(sent.elapsed());
        }
        if wait {
            assert_eq!(gate.entered.available_permits(), 0);
        }
        gate.release.add_permits(PROBES);
        let mut completed = 0;
        while let Some(probe) = probes.join_next().await {
            let result = probe.unwrap().unwrap().result.unwrap();
            assert_eq!(result["failure_stage"], "protect", "{result}");
            assert_eq!(result["dial_io_kind"], "permission_denied", "{result}");
            completed += 1;
        }
        assert_eq!(completed, PROBES);
        assert_eq!(
            gate.entered.available_permits(),
            if wait { PROBES - CORE_SLOTS } else { PROBES }
        );
        latency.sort_unstable();
        let p95 = latency[(PROBES * 95).div_ceil(100) - 1];
        println!("mobile owner command p95, protect futures pending={wait}: {p95:?}");
        assert!(p95 <= Duration::from_millis(50), "owner command p95: {p95:?}");
        owner.shutdown().await.unwrap();
    }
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
