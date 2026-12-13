use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;

#[tokio::test]
async fn subscription_http_provider_via_local_proxy() {
    use znet_client_capabilities::network::{HopRoute, Route};
    let state = AppState::default();
    let token = Arc::new(state.sync_registry().try_begin("sample").unwrap());
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let route: RouteResolver = Arc::new(move |_| Ok(HopRoute::Static(Route::Proxy(proxy.clone()))));
    let url = "http://provider.invalid/nodes";
    let sub = serde_json::from_value(serde_json::json!({"url":url})).unwrap();
    let fetch = || {
        fetch_subscription_providers(
            &state,
            Arc::downgrade(&token),
            vec![("sample".into(), url.into())],
            &sub,
            DEFAULT_USER_AGENT,
            route.clone(),
        )
    };
    let server = serve(&listener, "Content-Encoding: gzip\r\n", gzip(YAML));
    let fetched = fetch().await.unwrap();
    server.join().unwrap();
    assert_eq!(fetched[0].1.as_bytes(), YAML);
    let server = serve(&listener, "Content-Encoding: gzip\r\n", YAML.to_vec());
    assert!(fetch().await.unwrap_err().message.contains("损坏"));
    server.join().unwrap();
}

#[test]
fn subscription_body_enforces_remaining_budget_and_original_lease() {
    use znet_client_capabilities::{host, network::Response, subscription};
    let state = AppState::default();
    let token = Arc::new(state.sync_registry().try_begin("sample").unwrap());
    let weak = Arc::downgrade(&token);
    let response = || Response {
        status: 200,
        sent_conditional_headers: false,
        headers: BTreeMap::from([("content-encoding".into(), "gzip".into())]),
        body: gzip(YAML),
    };
    let manager = state.capabilities();
    let lease = subscription::begin(manager).unwrap();
    let decode = |lease, limit| subscription_body::decode(&mut response(), limit, lease, &weak);
    decode(&lease, YAML.len()).unwrap();
    assert!(decode(&lease, YAML.len() - 1)
        .unwrap_err()
        .message
        .contains("上限"));
    let short = host::network(
        manager,
        "test.expired",
        "network.get",
        1,
        1024,
        Duration::from_millis(1),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(5));
    assert!(decode(&short, YAML.len())
        .unwrap_err()
        .message
        .contains("超时"));
    state.sync_registry().cancel("sample");
    assert!(decode(&lease, YAML.len())
        .unwrap_err()
        .message
        .contains("取消"));
}

const YAML: &[u8] =
    b"proxies:\n  - { name: sample, type: socks5, server: 192.0.2.1, port: 1080 }\n";

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn serve(
    listener: &TcpListener,
    headers: &'static str,
    body: Vec<u8>,
) -> std::thread::JoinHandle<()> {
    serve_status(listener, "200 OK", headers, body)
}

fn serve_status(
    listener: &TcpListener,
    status: &'static str,
    headers: &'static str,
    body: Vec<u8>,
) -> std::thread::JoinHandle<()> {
    let listener = listener.try_clone().unwrap();
    std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let start = std::time::Instant::now();
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && start.elapsed() < Duration::from_secs(5) =>
                {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(e) => panic!("no local request: {e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        for line in BufReader::new(&socket).lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            assert!(!line.to_ascii_lowercase().starts_with("accept-encoding:"));
        }
        write!(
            socket,
            "HTTP/1.1 {status}\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n",
            body.len()
        )
        .unwrap();
        let _ = socket.write_all(&body);
    })
}

#[tokio::test]
async fn subscription_http_initial_gzip_uri_and_conditional_refresh() {
    use base64::Engine;
    let state = AppState::default();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name":"sample", "useProxy":false, "activate":false,
        "url":format!("http://{}/", listener.local_addr().unwrap())
    }))
    .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD
        .encode("ss://YWVzLTEyOC1nY206dGVzdA@198.51.100.10:443#HK");
    let server = serve(
        &listener,
        "Content-Encoding: gzip\r\nETag: test\r\n",
        gzip(encoded.as_bytes()),
    );
    let saved = add_subscription(&state, input, None).await.unwrap().config;
    server.join().unwrap();
    assert_eq!(saved.subscription.unwrap().node_count, Some(1));
    let server = serve_status(
        &listener,
        "304 Not Modified",
        "Content-Encoding: gzip\r\n",
        Vec::new(),
    );
    let result = sync_subscription(&state, &saved.id).await.unwrap();
    server.join().unwrap();
    assert!(!result.content_updated);
    assert_eq!(result.config.content, saved.content);
}

#[tokio::test]
async fn subscription_http_retry_and_rollback() {
    use base64::Engine;
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name":"sample", "useProxy":false, "activate":false,
        "url":format!("http://{}/private-marker", listener.local_addr().unwrap())
    }))
    .unwrap();
    let server = serve(
        &listener,
        "",
        b"<!DOCTYPE html><html>private-marker</html>".to_vec(),
    );
    let failed = add_subscription(&state, input, None).await.unwrap().config;
    server.join().unwrap();
    assert!(failed.content.is_none());
    let error = failed.subscription.unwrap().last_error.unwrap();
    assert!(!error.contains("private-marker"));
    let id = failed.id;
    let encoded = base64::engine::general_purpose::STANDARD.encode(YAML);
    let server = serve(
        &listener,
        "Content-Encoding: GZip\r\nContent-Type: text/html\r\nETag: old\r\n",
        gzip(encoded.as_bytes()),
    );
    let saved = sync_subscription(&state, &id).await.unwrap().config;
    server.join().unwrap();
    assert!(error.contains("HTML"), "{error}");
    assert!(saved.content.is_some());
    let sub = saved.subscription.unwrap();
    assert_eq!(sub.node_count, Some(1));
    assert_eq!(
        sub.content_sha256,
        Some(rule_artifact::sha256_hex(encoded.as_bytes()))
    );
    assert_eq!(sub.etag.as_deref(), Some("old"));
    assert!(sub.last_error.is_none());

    let mut bad_crc = gzip(YAML);
    let footer = bad_crc.len() - 8;
    bad_crc[footer] ^= 1;
    let mut truncated = gzip(YAML);
    truncated.pop();
    let mut trailing = gzip(YAML);
    trailing.extend_from_slice(b"not a member");
    let gz = "Content-Encoding: gzip\r\n";
    for (headers, body, hint) in [
        (gz, bad_crc, "损坏"),
        (gz, truncated, "损坏"),
        (gz, trailing, "损坏"),
        (gz, YAML.to_vec(), "损坏"),
        ("", gzip(YAML), "UTF-8"),
        ("Content-Encoding: br\r\n", YAML.to_vec(), "响应编码"),
        (
            "Content-Encoding: identity, gzip\r\n",
            gzip(YAML),
            "响应编码",
        ),
        (
            "Content-Encoding: gzip\r\nContent-Encoding: br\r\n",
            gzip(YAML),
            "响应编码",
        ),
        (
            gz,
            gzip(b"\xef\xbb\xbf  <HtMl lang=en>private-marker"),
            "HTML",
        ),
        (
            "Content-Type: text/html\r\n",
            b"private-marker".to_vec(),
            "格式",
        ),
        (gz, gzip(&vec![b'x'; MAX_SUBSCRIPTION_BYTES + 1]), "上限"),
        (gz, vec![0; MAX_SUBSCRIPTION_BYTES + 1], "上限"),
    ] {
        let server = serve(&listener, headers, body);
        let error = sync_subscription(&state, &id).await.err().unwrap();
        server.join().unwrap();
        assert!(error.message.contains(hint), "{}", error.message);
        assert!(!error.message.contains("private-marker"));
        assert!(!error.message.contains("127.0.0.1"));
        let current = get(&state, &id).unwrap();
        assert_eq!(current.content, saved.content);
        let current = current.subscription.unwrap();
        assert_eq!(current.last_error.as_ref(), Some(&error.message));
        assert_eq!(current.content_sha256, sub.content_sha256);
        assert_eq!(current.etag, sub.etag);
    }
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    assert_eq!(list(&reopened).unwrap().len(), 1);
    assert_eq!(get(&reopened, &id).unwrap().content, saved.content);
    assert!(reopened
        .get_app_config()
        .unwrap()
        .active_proxy_config_id
        .is_none());

    let mut mixed = YAML.to_vec();
    mixed.extend_from_slice(
        b"  - { name: legacy, type: ssr, server: 192.0.2.2, port: 8080, password: example }\n",
    );
    let parsed = subscription_parser::parse_subscription_content(
        std::str::from_utf8(&mixed).unwrap(),
        SubscriptionFormat::Auto,
    )
    .unwrap();
    assert_eq!(parsed.node_count, 2);
    let server = serve(&listener, gz, gzip(&mixed));
    let error = sync_subscription(&state, &id).await.err().unwrap();
    server.join().unwrap();
    assert_eq!(error.details.unwrap()["reason"], "kernel_config_schema");
    assert_eq!(get(&state, &id).unwrap().content, saved.content);

    let mut multi = gzip(&YAML[..8]);
    multi.extend(gzip(&YAML[8..]));
    for (headers, body) in [
        ("Content-Type: text/html\r\n", YAML.to_vec()),
        ("Content-Encoding: identity\r\n", encoded.into_bytes()),
        (gz, multi),
    ] {
        let server = serve(&listener, headers, body);
        let refreshed = sync_subscription(&state, &id).await.unwrap();
        server.join().unwrap();
        assert_eq!(refreshed.config.content, saved.content);
        assert!(refreshed.config.subscription.unwrap().last_error.is_none());
    }
}
