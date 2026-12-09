use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::TcpListener,
    sync::{atomic::AtomicBool, mpsc, Arc},
    time::Duration,
};
use znet_client_capabilities::network;
use znet_client_core::capability::*;

#[path = "../../../tests/support/loopback.rs"]
mod loopback;

fn lease(url: &str, bytes: usize) -> Lease {
    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new("network.download", "*")]);
    let policy = manager
        .admit(
            "native-test".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    let _ = url;
    policy
        .begin(
            Budget {
                calls: 1,
                resource_bytes: bytes + 8192,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap()
}
#[test]
fn revocation_while_http_is_in_flight_discards_late_response() {
    if !loopback::isolated_loopback_probe(
        "revocation_while_http_is_in_flight_discards_late_response",
    ) {
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buffer = [0; 4096];
        assert!(stream.read(&mut buffer).unwrap() > 0);
        entered_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret");
    });
    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new("network.get", &url)]);
    let policy = manager
        .admit("plugin".into(), grants.clone(), grants.clone(), &grants)
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    let lease = policy
        .begin(
            Budget {
                calls: 1,
                resource_bytes: 1024,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
    let worker =
        std::thread::spawn(move || network::get(&lease, &url, "test", 1024, &[]).map(|_| ()));
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    policy.revoke();
    release_tx.send(()).unwrap();
    assert_eq!(worker.join().unwrap(), Err(Error::Revoked));
    server.join().unwrap();
    assert_eq!(
        manager.operations()[0].state,
        OperationState::DeliveryDenied(Error::Revoked)
    );
}
#[test]
fn non_web_urls_and_implicit_credentials_are_not_network_targets() {
    for url in [
        "file:///etc/passwd",
        "ftp://example.com",
        "http://user:secret@example.com",
        "http://example.com/".repeat(1000).as_str(),
    ] {
        assert_eq!(network::origin(url), Err(Error::InvalidRequest));
    }
}

#[test]
fn streamed_download_writes_through_bounded_capability_executor() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0; 4096];
        assert!(stream.read(&mut buffer).unwrap() > 0);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nETag: \"v1\"\r\nConnection: close\r\n\r\npackage")
            .unwrap();
    });
    let temporary = tempfile::NamedTempFile::new().unwrap();
    let path = temporary.path().to_owned();
    let output = temporary.reopen().unwrap();
    let lease = lease(&url, 7);
    let response = network::stream_get(
        &lease,
        &network::StreamRequest {
            url,
            user_agent: "test".into(),
            headers: Default::default(),
            max_bytes: 7,
            max_redirects: 0,
            connect_timeout: Duration::from_secs(2),
            proxy: None,
            no_proxy: true,
            allowed_https_hosts: Vec::new(),
        },
        |_| Ok(Some(Box::new(output.try_clone().unwrap()))),
        |_| {},
    )
    .unwrap();
    assert_eq!(response.take(&lease).unwrap().bytes_written, 7);
    server.join().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"package");
}

#[test]
fn streamed_download_rejects_hosts_outside_native_allowlist_before_connecting() {
    let url = "https://example.com/plugin.zbplugin";
    let result = network::stream_get(
        &lease(url, 16),
        &network::StreamRequest {
            url: url.into(),
            user_agent: "test".into(),
            headers: Default::default(),
            max_bytes: 16,
            max_redirects: 0,
            connect_timeout: Duration::from_secs(2),
            proxy: None,
            no_proxy: true,
            allowed_https_hosts: vec!["github.com".into()],
        },
        |_| Ok(None),
        |_| {},
    );
    assert_eq!(result.err(), Some(Error::PermissionDenied));
}

fn get_lease(url: &str, calls: u32) -> Lease {
    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new(
        "network.get",
        network::origin(url).unwrap(),
    )]);
    let policy = manager
        .admit(
            "batch-route-test".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    policy
        .begin(
            Budget {
                calls,
                resource_bytes: 16 * 1024,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap()
}

#[test]
fn conditional_get_batch_isolates_direct_and_proxy_routes_with_same_user_agent() {
    if !loopback::isolated_loopback_probe(
        "conditional_get_batch_isolates_direct_and_proxy_routes_with_same_user_agent",
    ) {
        return;
    }

    let origin_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_url = format!("http://{}", origin_listener.local_addr().unwrap());
    let origin_server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = origin_listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = [0; 4096];
            assert!(stream.read(&mut buffer).unwrap() > 0);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\ndirect-body",
                )
                .unwrap();
        }
    });

    let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_url = format!("http://{}", proxy_listener.local_addr().unwrap());
    let proxy_server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = proxy_listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = [0; 4096];
            let n = stream.read(&mut buffer).unwrap();
            assert!(n > 0);
            let request_text = String::from_utf8_lossy(&buffer[..n]);
            assert!(
                request_text.starts_with("GET http://"),
                "proxy must receive absolute-URI proxy request, got: {request_text}"
            );
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\nproxied-body",
                )
                .unwrap();
        }
    });

    // Case 1: Direct caches first, then Proxy with same UA must NOT reuse Direct client.
    let batch_direct_first = network::ConditionalGetBatch::default();
    let lease_1 = get_lease(&origin_url, 2);
    let direct_res = network::get_conditional_in_batch_with_route(
        &lease_1,
        &origin_url,
        "Shared-UA/1.0",
        1024,
        &[],
        &network::Validators::default(),
        network::Route::Direct,
        Some(&batch_direct_first),
    )
    .unwrap()
    .take(&lease_1)
    .unwrap();
    assert_eq!(direct_res.body, b"direct-body");

    let proxy_res = network::get_conditional_in_batch_with_route(
        &lease_1,
        &origin_url,
        "Shared-UA/1.0",
        1024,
        &[],
        &network::Validators::default(),
        network::Route::Proxy(proxy_url.clone()),
        Some(&batch_direct_first),
    )
    .unwrap()
    .take(&lease_1)
    .unwrap();
    assert_eq!(proxy_res.body, b"proxied-body");

    // Case 2: Proxy caches first, then Direct with same UA must NOT reuse Proxy client.
    let batch_proxy_first = network::ConditionalGetBatch::default();
    let lease_2 = get_lease(&origin_url, 2);
    let proxy_res_2 = network::get_conditional_in_batch_with_route(
        &lease_2,
        &origin_url,
        "Shared-UA/1.0",
        1024,
        &[],
        &network::Validators::default(),
        network::Route::Proxy(proxy_url),
        Some(&batch_proxy_first),
    )
    .unwrap()
    .take(&lease_2)
    .unwrap();
    assert_eq!(proxy_res_2.body, b"proxied-body");

    let direct_res_2 = network::get_conditional_in_batch_with_route(
        &lease_2,
        &origin_url,
        "Shared-UA/1.0",
        1024,
        &[],
        &network::Validators::default(),
        network::Route::Direct,
        Some(&batch_proxy_first),
    )
    .unwrap()
    .take(&lease_2)
    .unwrap();
    assert_eq!(direct_res_2.body, b"direct-body");

    origin_server.join().unwrap();
    proxy_server.join().unwrap();
}

#[test]
fn per_hop_route_resolver_re_evaluates_redirect_targets_and_aborts_before_sending() {
    if !loopback::isolated_loopback_probe(
        "per_hop_route_resolver_re_evaluates_redirect_targets_and_aborts_before_sending",
    ) {
        return;
    }

    let excluded_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    excluded_listener.set_nonblocking(true).unwrap();
    let excluded_url = format!("http://{}/b", excluded_listener.local_addr().unwrap());
    let redirect_location = excluded_url.clone();

    let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_url = format!("http://{}", proxy_listener.local_addr().unwrap());
    let proxy_listener_for_assert = proxy_listener.try_clone().unwrap();
    let proxy_server = std::thread::spawn(move || {
        let (mut stream, _) = proxy_listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buffer = [0; 4096];
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0);
        let response = format!(
            "HTTP/1.1 302 Found\r\nLocation: {redirect_location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(response.as_bytes()).unwrap();
    });

    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new("network.get", "*")]);
    let policy = manager
        .admit(
            "per-hop-test".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    let lease = policy
        .begin(
            Budget {
                calls: 1,
                resource_bytes: 16 * 1024,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

    let mut seen_hops = Vec::new();
    let err = match network::get_conditional_in_batch_with_route_resolver(
        &lease,
        "http://sub.example/a",
        "PerHop-UA/1.0",
        1024,
        &[],
        &network::Validators::default(),
        None,
        |hop_url| {
            seen_hops.push(hop_url.to_owned());
            if hop_url == "http://sub.example/a" {
                Ok(network::HopRoute::Static(network::Route::Proxy(
                    proxy_url.clone(),
                )))
            } else {
                Err("excluded_by_policy")
            }
        },
    ) {
        Ok(_) => panic!("hop 2 must be rejected by per-hop route resolver"),
        Err(err) => err,
    };

    match err {
        network::RouteResolveError::Route(code) => assert_eq!(code, "excluded_by_policy"),
        other => panic!("expected RouteResolveError::Route, got {other:?}"),
    }
    assert_eq!(seen_hops, vec!["http://sub.example/a", &excluded_url]);
    proxy_server.join().unwrap();
    proxy_listener_for_assert.set_nonblocking(true).unwrap();
    assert!(
        matches!(proxy_listener_for_assert.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "proxy must receive 0 connections for rejected hop 2"
    );
    assert!(
        matches!(excluded_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "excluded target must receive 0 connections for rejected hop 2"
    );
}

#[test]
fn guarded_proxy_dial_bridge_aborts_with_zero_tcp_connections_on_lease_rejection() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    if !loopback::isolated_loopback_probe(
        "guarded_proxy_dial_bridge_aborts_with_zero_tcp_connections_on_lease_rejection",
    ) {
        return;
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy_port = listener.local_addr().unwrap().port();

    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new("network.get", "*")]);
    let policy = manager
        .admit(
            "guarded-dial-test".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    let lease = policy
        .begin(
            Budget {
                calls: 1,
                resource_bytes: 16 * 1024,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

    // Simulate the exact TOCTOU window: resolve_hop SUCCEEDS while proxy is alive,
    // then proxy_alive flips to false AFTER resolve_hop returns and BEFORE dial bridge connects.
    let proxy_alive = Arc::new(AtomicBool::new(true));
    let dial_checks = Arc::new(AtomicUsize::new(0));
    let err = match network::get_conditional_in_batch_with_route_resolver(
        &lease,
        "http://sub.example/feed",
        "GuardedDial-UA/1.0",
        1024,
        &[],
        &network::Validators::default(),
        None,
        |_hop_url| {
            assert!(proxy_alive.load(Ordering::SeqCst));
            proxy_alive.store(false, Ordering::SeqCst);
            let alive_dial = proxy_alive.clone();
            let alive_after = proxy_alive.clone();
            let checks = dial_checks.clone();
            Ok(network::HopRoute::GuardedProxy {
                host: "127.0.0.1".to_string(),
                port: proxy_port,
                acquire_dial_lease: Arc::new(move || {
                    checks.fetch_add(1, Ordering::SeqCst);
                    if !alive_dial.load(Ordering::SeqCst) {
                        return Err("managed_proxy_lost");
                    }
                    Ok(Box::new(()) as network::DialLease)
                }),
                verify_after_transfer: Arc::new(move || {
                    if !alive_after.load(Ordering::SeqCst) {
                        return Err("managed_proxy_lost");
                    }
                    Ok(())
                }),
            })
        },
    ) {
        Ok(_) => panic!("guarded proxy dial must abort when proxy_alive is false"),
        Err(err) => err,
    };

    assert_eq!(
        dial_checks.load(Ordering::SeqCst),
        1,
        "dial bridge must invoke acquire_dial_lease before opening an upstream socket"
    );
    match err {
        network::RouteResolveError::Route(code) => assert_eq!(code, "managed_proxy_lost"),
        other => panic!("expected RouteResolveError::Route(\"managed_proxy_lost\"), got {other:?}"),
    }
    assert!(
        matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "old proxy TcpListener must receive 0 TCP connections when invalidated after resolve_hop"
    );
}

#[test]
fn guarded_proxy_dial_bridge_releases_dial_lease_immediately_after_connect_before_response() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    if !loopback::isolated_loopback_probe(
        "guarded_proxy_dial_bridge_releases_dial_lease_immediately_after_connect_before_response",
    ) {
        return;
    }

    struct TrackedLease {
        active: Arc<AtomicUsize>,
        dropped_tx: Option<mpsc::Sender<()>>,
    }
    impl Drop for TrackedLease {
        fn drop(&mut self) {
            self.active.fetch_sub(1, Ordering::SeqCst);
            if let Some(tx) = self.dropped_tx.take() {
                let _ = tx.send(());
            }
        }
    }

    let active_leases = Arc::new(AtomicUsize::new(0));
    let (dropped_tx, dropped_rx) = mpsc::channel();
    let dropped_tx_slot = Arc::new(std::sync::Mutex::new(Some(dropped_tx)));
    let after_checks = Arc::new(AtomicUsize::new(0));

    let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = proxy_listener.local_addr().unwrap().port();
    let active_in_server = active_leases.clone();
    let proxy_server = std::thread::spawn(move || {
        let (mut stream, _) = proxy_listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap();
        let req = String::from_utf8_lossy(&buf[..n]);
        assert!(
            req.starts_with("GET http://sub.example/feed "),
            "bridge must forward HTTP proxy request, got: {req}"
        );
        // Dial lease MUST already be dropped before response streaming so stop() never stalls.
        dropped_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("dial lease must drop immediately after TcpStream::connect_timeout");
        assert_eq!(active_in_server.load(Ordering::SeqCst), 0);
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nbridged-ok",
            )
            .unwrap();
    });

    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new("network.get", "*")]);
    let policy = manager
        .admit(
            "guarded-lease-test".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    let lease = policy
        .begin(
            Budget {
                calls: 1,
                resource_bytes: 16 * 1024,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

    let active_for_dial = active_leases.clone();
    let tx_slot = dropped_tx_slot.clone();
    let after = after_checks.clone();
    let response = network::get_conditional_in_batch_with_route_resolver::<&'static str, _>(
        &lease,
        "http://sub.example/feed",
        "GuardedLease-UA/1.0",
        1024,
        &[],
        &network::Validators::default(),
        None,
        move |_hop_url| {
            let active = active_for_dial.clone();
            let tx_slot = tx_slot.clone();
            let after = after.clone();
            Ok(network::HopRoute::GuardedProxy {
                host: "127.0.0.1".to_string(),
                port: proxy_port,
                acquire_dial_lease: Arc::new(move || {
                    active.fetch_add(1, Ordering::SeqCst);
                    let tx = tx_slot.lock().unwrap().take();
                    Ok(Box::new(TrackedLease {
                        active: active.clone(),
                        dropped_tx: tx,
                    }) as network::DialLease)
                }),
                verify_after_transfer: Arc::new(move || {
                    after.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                }),
            })
        },
    )
    .unwrap()
    .take(&lease)
    .unwrap();

    assert_eq!(response.body, b"bridged-ok");
    assert_eq!(active_leases.load(Ordering::SeqCst), 0);
    assert!(after_checks.load(Ordering::SeqCst) >= 1);
    proxy_server.join().unwrap();
}

#[test]
fn public_only_rejects_loopback_and_redirect_to_private_target_with_zero_connections() {
    if !loopback::isolated_loopback_probe(
        "public_only_rejects_loopback_and_redirect_to_private_target_with_zero_connections",
    ) {
        return;
    }

    let secret_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    secret_listener.set_nonblocking(true).unwrap();
    let secret_url = format!("http://{}/secret", secret_listener.local_addr().unwrap());

    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new("network.get", "*")]);
    let policy = manager
        .admit(
            "ssrf-public-only-test".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    let lease = policy
        .begin(
            Budget {
                calls: 8,
                resource_bytes: 16 * 1024,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

    // 1. Direct loopback under PublicOnly is rejected with 0 connections.
    let direct_err = network::get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
        &lease,
        &secret_url,
        "ZNet-Sink/1",
        1024,
        &[],
        &network::Validators::default(),
        network::TargetAddressPolicy::PublicOnly,
        None,
        |_| Ok(network::HopRoute::Static(network::Route::Direct)),
    )
    .err()
    .expect("direct loopback must be rejected under PublicOnly");
    assert!(matches!(
        direct_err,
        network::RouteResolveError::Capability(Error::PermissionDenied)
    ));

    // 2. Proxy-routed literal private/loopback/reserved targets AND domain targets are rejected before hitting proxy.
    let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = proxy_listener.local_addr().unwrap().port();
    let proxy_url = format!("http://127.0.0.1:{proxy_port}");

    for blocked_proxied in [
        secret_url.as_str(),
        "http://169.254.169.254/latest/meta-data/",
        "http://metadata.internal/secret",
        "http://public-cdn.example.com/start",
    ] {
        let proxy_for_blocked = proxy_url.clone();
        let blocked_err =
            network::get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
                &lease,
                blocked_proxied,
                "ZNet-Sink/1",
                1024,
                &[],
                &network::Validators::default(),
                network::TargetAddressPolicy::PublicOnly,
                None,
                move |_| {
                    Ok(network::HopRoute::Static(network::Route::Proxy(
                        proxy_for_blocked.clone(),
                    )))
                },
            )
            .err()
            .expect("non-public or domain proxied target must be rejected under PublicOnly");
        assert!(matches!(
            blocked_err,
            network::RouteResolveError::Capability(Error::PermissionDenied)
        ));
    }

    // GuardedProxy also rejects domain targets under PublicOnly before dialing.
    let guarded_domain_err =
        network::get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            "http://public-cdn.example.com/start",
            "ZNet-Sink/1",
            1024,
            &[],
            &network::Validators::default(),
            network::TargetAddressPolicy::PublicOnly,
            None,
            move |_| {
                Ok(network::HopRoute::GuardedProxy {
                    host: "127.0.0.1".to_string(),
                    port: proxy_port,
                    acquire_dial_lease: Arc::new(|| Ok(Box::new(()) as network::DialLease)),
                    verify_after_transfer: Arc::new(|| Ok(())),
                })
            },
        )
        .err()
        .expect("GuardedProxy domain target must be rejected under PublicOnly");
    assert!(matches!(
        guarded_domain_err,
        network::RouteResolveError::Capability(Error::PermissionDenied)
    ));

    // 3. Proxy-routed hop 0 on a literal public IP redirecting to 127.0.0.1 or a domain is rejected on hop 1.
    let redirect_target = secret_url.clone();
    let proxy_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let proxy_hits_for_server = proxy_hits.clone();
    let proxy_server = std::thread::spawn(move || {
        for loc in [
            redirect_target,
            "http://rebind.example.com/next".to_string(),
        ] {
            let (mut stream, _) = proxy_listener.accept().unwrap();
            proxy_hits_for_server.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    for _ in 0..2 {
        let proxy_url_for_hop = proxy_url.clone();
        let redirect_err =
            network::get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
                &lease,
                "http://1.1.1.1/start",
                "ZNet-Sink/1",
                1024,
                &[],
                &network::Validators::default(),
                network::TargetAddressPolicy::PublicOnly,
                None,
                move |_| {
                    Ok(network::HopRoute::Static(network::Route::Proxy(
                        proxy_url_for_hop.clone(),
                    )))
                },
            )
            .err()
            .expect("redirect to 127.0.0.1 or unpinned domain must be rejected under PublicOnly");
        assert!(matches!(
            redirect_err,
            network::RouteResolveError::Capability(Error::PermissionDenied)
        ));
    }
    proxy_server.join().unwrap();
    assert_eq!(proxy_hits.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert!(
        matches!(secret_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "secret loopback listener must receive 0 connections"
    );
}

#[test]
fn cross_origin_redirect_marks_sent_conditional_headers_false_while_same_origin_preserves_true() {
    if !loopback::isolated_loopback_probe(
        "cross_origin_redirect_marks_sent_conditional_headers_false_while_same_origin_preserves_true",
    ) {
        return;
    }

    let target_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let target_url = format!("http://{}/final", target_listener.local_addr().unwrap());
    let target_server = std::thread::spawn(move || {
        let (mut stream, _) = target_listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap();
        let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
        assert!(
            !req.contains("if-none-match"),
            "cross-origin redirect must strip If-None-Match"
        );
        let _ = stream.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n");
    });

    let origin_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin_addr = origin_listener.local_addr().unwrap();
    let same_origin_url = format!("http://{origin_addr}/same");
    let redirect_url = format!("http://{origin_addr}/redirect");
    let loc = target_url.clone();
    let origin_server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = origin_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.starts_with("GET /same ") {
                let _ = stream.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n");
            } else {
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        }
    });

    let manager = Manager::default();
    let grants = BTreeSet::from([Permission::new("network.get", "*")]);
    let policy = manager
        .admit(
            "conditional-304-flag-test".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .unwrap();
    policy.authorize(grants, Duration::from_secs(60)).unwrap();
    let lease = policy
        .begin(
            Budget {
                calls: 8,
                resource_bytes: 16 * 1024,
                timeout: Duration::from_secs(5),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
    let validators = network::Validators {
        etag: Some("\"v1\"".to_string()),
        last_modified: None,
    };

    let same_res = network::get_conditional_in_batch_with_route(
        &lease,
        &same_origin_url,
        "ZNet-Sink/1",
        1024,
        &[],
        &validators,
        network::Route::Direct,
        None,
    )
    .unwrap()
    .take(&lease)
    .unwrap();
    assert_eq!(same_res.status, 304);
    assert!(same_res.sent_conditional_headers);

    let cross_res = network::get_conditional_in_batch_with_route(
        &lease,
        &redirect_url,
        "ZNet-Sink/1",
        1024,
        &[],
        &validators,
        network::Route::Direct,
        None,
    )
    .unwrap()
    .take(&lease)
    .unwrap();
    assert_eq!(cross_res.status, 304);
    assert!(!cross_res.sent_conditional_headers);

    origin_server.join().unwrap();
    target_server.join().unwrap();
}
