mod mrs;

use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;

#[tokio::test]
async fn connect_stage_main_eof_is_not_body_eof() {
    use std::io::Read;
    for handshake in [false, true] {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let scheme = if handshake { "https" } else { "http" };
        let url = format!("{scheme}://{}/PRIVATE", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            if handshake {
                // Consume the first ClientHello record, then send FIN without a TLS alert.
                let mut header = [0; 5];
                socket.read_exact(&mut header).unwrap();
                assert_eq!(header[0], 22);
                let len = u16::from_be_bytes([header[3], header[4]]);
                socket.read_exact(&mut vec![0; usize::from(len)]).unwrap();
            } else {
                let mut reader = BufReader::new(&socket);
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\n\r\nshort")
                    .unwrap();
            }
            socket.shutdown(std::net::Shutdown::Write).unwrap();
        });
        let state = AppState::default();
        let token = Arc::new(state.sync_registry().try_begin("fixture").unwrap());
        let sub = serde_json::from_value(serde_json::json!({"url":url})).unwrap();
        let failure = negotiation::fetch(
            state.capabilities(),
            &sub,
            subscription_user_agents(&sub, true),
            Arc::downgrade(&token),
            subscription_route(&state, Some(false)).unwrap(),
            None,
            Validators::default(),
            false,
            true,
            state.db().data_dir().into(),
        )
        .await
        .err()
        .expect("expected a truncated exchange");
        server.join().unwrap();
        assert_eq!(failure.reason, Reason::SubscriptionDownload);
        assert_eq!(failure.detail.unwrap().attempts, Some(1));
        let expected = if handshake {
            serde_json::json!({"source":"main","kind":"transport_connect","connect_stage":"unexpected_eof"})
        } else {
            serde_json::json!({"source":"main","kind":"transport_response_body"})
        };
        assert!(
            failure.error.details.as_ref() == Some(&expected),
            "handshake={handshake}"
        );
    }
}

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
            None,
            Default::default(),
        )
    };
    let server = serve(&listener, "Content-Encoding: gzip\r\n", gzip(YAML));
    let (batch, _) = fetch().await.unwrap();
    assert!(batch.warning.is_none());
    let fetched = batch.bodies;
    finish_requests(&listener, server);
    assert_eq!(fetched[0].1.as_bytes(), YAML);
    let body = format!(
        "proxy-providers:
  sample: {{type: http, url: {url}}}
proxy-groups:
  - {{name: first, type: select, use: [sample]}}
rules: ['{BAD_OPTION}', 'MATCH,first']"
    );
    let plan = |source: &str| {
        subscription_parser::parse_provider_source(source, SubscriptionFormat::Auto)
            .ok()
            .flatten()
            .unwrap()
    };
    let valid = body.replace(BAD_OPTION, VALID_RULE);
    let strict = plan(&valid).resolve(fetched.clone(), true).ok().unwrap();
    assert_eq!(strict.node_count, 1);
    assert!(strict.content["outbound_groups"][0]["outbounds"] == serde_json::json!(["sample"]));
    assert_eq!(
        strict.content["route"]["rules"].as_array().unwrap().len(),
        1
    );
    let parsed = plan(&body).resolve(fetched.clone(), false).ok().unwrap();
    assert_eq!(parsed.node_count, 1);
    assert!(parsed.remote_rule_sets.is_empty());
    assert!(parsed.content["outbound_groups"][0]["outbounds"] == serde_json::json!(["sample"]));
    assert!(parsed.content["route"]["final"]["outbound"] == "first");
    let error = plan(&body).resolve(fetched, true).err().unwrap();
    assert_redacted(&serde_json::to_string(&error).unwrap());
    assert!(error.message.contains("rule_option"));
    let malformed = vec![("sample".into(), "proxies: [private-marker".into())];
    let error = plan(&valid).resolve(malformed, true).err().unwrap();
    assert_redacted(&serde_json::to_string(&error).unwrap());
    assert!(error.message.contains("proxy_provider"));
    let server = serve(&listener, "Content-Encoding: gzip\r\n", YAML.to_vec());
    assert!(fetch()
        .await
        .unwrap()
        .0
        .warning
        .unwrap()
        .message
        .contains("损坏"));
    server.join().unwrap();
    let server = serve_status(&listener, "503 Unavailable", "", b"private-marker".to_vec());
    let error = fetch().await.unwrap().0.warning.unwrap();
    finish_requests(&listener, server);
    assert_redacted(&serde_json::to_string(&error).unwrap());
    assert_eq!(error.details.unwrap()["reason"], "provider_http");
}

#[tokio::test]
async fn subscription_http_default_inline_control() {
    let nodes = std::str::from_utf8(YAML).unwrap();
    check_default_import(nodes, "proxies: [sample]", false).await;
}

#[tokio::test]
async fn subscription_http_default_inline_no_resolve() {
    let nodes = std::str::from_utf8(YAML).unwrap();
    check_default_import(nodes, "proxies: [sample]", true).await;
}

#[cfg(not(target_os = "android"))]
#[tokio::test]
async fn subscription_http_default_remote_control() {
    check_remote_import(false).await;
}

#[cfg(not(target_os = "android"))]
#[tokio::test]
async fn subscription_http_default_remote_no_resolve() {
    check_remote_import(true).await;
}

// Desktop defaults use the system route. Isolate proxy discovery from parallel
// tests and keep the production provider address policy intact.
#[cfg(not(target_os = "android"))]
async fn check_remote_import(no_resolve: bool) {
    const CHILD: &str = "ZNET_TEST_PROVIDER_CHILD";
    if std::env::var_os(CHILD).is_some() {
        check_default_import(
            "proxy-providers:\n  pool: {type: http, url: http://provider.invalid/nodes}\n",
            "use: [pool]",
            no_resolve,
        )
        .await;
        return;
    }
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let module = module_path!().split_once("::").unwrap().1;
    let case = if no_resolve { "no_resolve" } else { "control" };
    let test = format!("{module}::subscription_http_default_remote_{case}");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test])
        .env(CHILD, "1")
        .env("HTTP_PROXY", &proxy)
        .env("http_proxy", &proxy)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .spawn()
        .unwrap();
    // Both the initial import and the rejected refresh must fetch the pool.
    for _ in 0..2 {
        let server = serve(&listener, "", YAML.to_vec());
        while !server.is_finished() {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success(), "provider import child failed");
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if server.join().is_err() {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("missing provider request");
        }
    }
    assert!(child.wait().unwrap().success());
    assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
}

async fn check_default_import(source: &str, members: &str, no_resolve: bool) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name": "sample", "url": format!("http://{}/private-marker", listener.local_addr().unwrap())
    }))
    .unwrap();
    let fetch = |rule: &str| {
        let body = format!(
            "{source}proxy-groups:\n  - {{name: first, type: select, {members}}}\n\
             rules: ['{rule}', 'MATCH,DIRECT']\n"
        );
        serve(&listener, VALIDATORS, body.into_bytes())
    };
    let server = fetch(if no_resolve {
        "IP-CIDR,192.0.2.0/24,first,no-resolve"
    } else {
        "IP-CIDR,192.0.2.0/24,first"
    });
    let saved = add_subscription(&state, input, None).await.unwrap().config;
    finish_requests(&listener, server);
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let current = get(&state, &saved.id).unwrap();
    assert!(current.content == saved.content);
    assert!(current.preserve_rules.is_none());
    let sub = current.subscription.as_ref().unwrap();
    if let Some(message) = &sub.last_error {
        assert_redacted(message);
        panic!("default import failed: {message}");
    }
    assert_eq!(sub.format, SubscriptionFormat::Auto);
    assert!(sub.use_proxy.is_none());
    assert_clash_route(&current, dir.path(), "direct", 1);
    let runtime = compose::build_runtime_config(&Default::default(), &current, dir.path(), None)
        .ok()
        .expect("compose default import");
    assert!(zero_config::RuntimeConfig::parse(&runtime.kernel_config.to_string()).is_ok());
    let mut condition = serde_json::json!({"type": "ip", "values": ["192.0.2.0/24"]});
    if no_resolve {
        condition["no_resolve"] = true.into();
    }
    for content in [current.content.as_ref().unwrap(), &runtime.kernel_config] {
        let group = &content["outbound_groups"][0];
        assert!(group["tag"] == "first" && group["outbounds"] == serde_json::json!(["sample"]));
        let rule = &content["route"]["rules"][0];
        assert!(rule["action"]["outbound"] == "first");
        assert!(rule["condition"] == condition);
    }
    let server = fetch(BAD_OPTION);
    let error = sync_subscription(&state, &saved.id).await.err().unwrap();
    finish_requests(&listener, server);
    assert_redacted(&serde_json::to_string(&error).unwrap());
    assert!(error.message.contains("rule_option"));
    drop(state);
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    let retained = get(&reopened, &saved.id).unwrap();
    assert!(retained.content == saved.content);
    let after = retained.subscription.unwrap();
    assert!(after.last_error == Some(error.message));
    assert!(after.content_sha256 == sub.content_sha256 && after.etag == sub.etag);
}

// An empty provider map needs no external provider endpoint.
#[tokio::test]
async fn subscription_http_provider_default_import_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name":"sample", "url":format!("http://{}/private-marker", listener.local_addr().unwrap())
    }))
    .unwrap();
    // Both groups must resolve in a runnable configuration.
    let source = |rule| {
        let nodes = std::str::from_utf8(YAML).unwrap();
        format!(
            "proxy-providers: {{}}\n{nodes}proxy-groups:
  - {{name: first, type: select, proxies: [sample]}}
  - {{name: second, type: select, proxies: [sample, DIRECT]}}\n\
             rules: ['{rule}', 'MATCH,second']\n"
        )
    };
    let body = source(VALID_RULE);
    let provider = subscription_parser::parse_provider_source(&body, SubscriptionFormat::Auto)
        .ok()
        .flatten()
        .unwrap();
    assert_eq!(provider.requests().count(), 0);
    let server = serve(&listener, VALIDATORS, body.into_bytes());
    let saved = add_subscription(&state, input, None)
        .await
        .ok()
        .unwrap()
        .config;
    finish_requests(&listener, server);
    assert!(saved.preserve_rules.is_none());
    assert_eq!(
        saved.subscription.as_ref().unwrap().format,
        SubscriptionFormat::Auto
    );
    assert_clash_route(&saved, dir.path(), "second", 1);
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let current = get(&state, &saved.id).unwrap();
    assert_clash_route(&current, dir.path(), "second", 1);
    assert!(
        current.content.unwrap()["outbound_groups"][0]["outbounds"]
            == serde_json::json!(["sample"])
    );
    let server = serve(&listener, "", source(BAD_OPTION).into_bytes());
    let error = sync_subscription(&state, &saved.id).await.err().unwrap();
    finish_requests(&listener, server);
    assert_redacted(&serde_json::to_string(&error).unwrap());
    assert!(error.message.contains("rule_option"));
    let retained = get(&state, &saved.id).unwrap();
    assert!(retained.content == saved.content);
    assert!(retained.subscription.unwrap().last_error == Some(error.message));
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

#[tokio::test]
async fn subscription_http_empty_member_retries_next_agent() {
    let state = AppState::default();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name":"sample", "useProxy":false, "activate":false,
        "url":format!("http://{}/", listener.local_addr().unwrap())
    }))
    .unwrap();
    let server = std::thread::spawn(move || {
        serve(&listener, "Content-Encoding: gzip\r\n", gzip(b""))
            .join()
            .unwrap();
        serve(&listener, "", YAML.to_vec()).join().unwrap();
    });
    let saved = add_subscription(&state, input, None).await.unwrap().config;
    assert!(saved.content.is_some());
    server.join().unwrap();
}

#[tokio::test]
async fn subscription_http_auto_matrix() {
    use base64::{
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
        Engine,
    };
    let state = AppState::default();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name":"sample", "useProxy":false, "activate":false,
        "url":format!("http://{}/", listener.local_addr().unwrap())
    }))
    .unwrap();
    let server = serve(&listener, "", YAML.to_vec());
    let mut saved = add_subscription(&state, input, None).await.unwrap().config;
    server.join().unwrap();
    let surge = "#!MANAGED-CONFIG\n[Proxy]\nSample = socks5, 192.0.2.1, 1080";
    let sing = r#"{"outbounds":[{"tag":"Sample","type":"socks","server":"192.0.2.1","server_port":1080}]}"#;
    let clash =
        r#"{"proxies":[{"name":"sample","type":"socks5","server":"192.0.2.1","port":1080}]}"#;
    let zero = saved.content.as_ref().unwrap().to_string();
    let uri = "ss://YWVzLTEyOC1nY206dGVzdA@198.51.100.10:443#HK";
    let wrapped = URL_SAFE_NO_PAD.encode(format!("\u{feff}{surge}\n;  🦀"));
    assert!(wrapped.contains(['-', '_']) && wrapped.len() % 4 != 0);
    let mut failures = Vec::new();
    for (category, body, hint) in [
        ("surge", surge.to_owned(), ""),
        ("sing", sing.to_owned(), ""),
        ("surge64", STANDARD.encode(surge), ""),
        ("sing64", STANDARD.encode(sing), ""),
        (
            "wrapped",
            format!(
                "\u{feff}{}",
                wrapped
                    .as_bytes()
                    .chunks(12)
                    .map(|c| std::str::from_utf8(c).unwrap())
                    .collect::<Vec<_>>()
                    .join("\r\n")
            ),
            "",
        ),
        ("clash-json", clash.to_owned(), ""),
        ("clash-json64", STANDARD.encode(clash), ""),
        ("zero64", STANDARD.encode(&zero), ""),
        (
            "sing-bom",
            URL_SAFE_NO_PAD.encode(format!("\u{feff}{sing}")),
            "",
        ),
        (
            "invalid-json",
            STANDARD.encode(r#"{"message":"private-marker"}"#),
            "JSON 响应",
        ),
        (
            "opaque-credential",
            STANDARD.encode("private-marker:private-marker"),
            "格式",
        ),
        (
            "credential-object",
            STANDARD.encode(r#"{"access_token":"private-marker","dns":{}}"#),
            "JSON 响应",
        ),
        ("zero-bom", STANDARD.encode(format!("\u{feff}{zero}")), ""),
        ("uri", uri.into(), ""),
        (
            "uri-extra-padding",
            format!("{}===", STANDARD.encode(uri)),
            "",
        ),
        ("zero", zero, "plaintext Zero"),
        ("html", format!("<!-- note -->\n<HTML>\n{surge}"), "HTML"),
        ("html64", STANDARD.encode("<!-- note --><html>"), "HTML"),
        ("html-comment", "<!-- note -->\n<html>".into(), "HTML"),
        (
            "providers-error",
            r#"{"error":"private-marker","proxy-providers":{}}"#.into(),
            "JSON 响应",
        ),
        (
            "json-array",
            r#"[{"error":"private-marker"}]"#.into(),
            "JSON 响应",
        ),
        (
            "surge-default",
            format!("{surge}\n[Rule]\nFINAL,private-marker"),
            "Surge",
        ),
        (
            "sing-default",
            sing.replacen('{', r#"{"route":{"final":"private-marker"},"#, 1),
            "sing-box",
        ),
        ("error", r#"{"error":"private-marker"}"#.into(), "JSON 响应"),
        (
            "error64",
            STANDARD.encode(r#"{"error":"private-marker"}"#),
            "JSON 响应",
        ),
        (
            "credential",
            STANDARD.encode(r#"{"token":"private-marker"}"#),
            "JSON 响应",
        ),
        (
            "broken-clash",
            "proxies: [private-marker".into(),
            "Clash 配置",
        ),
        (
            "error-with-config",
            sing.replacen('{', r#"{"error":"private-marker","#, 1),
            "JSON 响应",
        ),
        (
            "credential-with-route",
            STANDARD.encode(r#"{"route":{},"token":"private-marker"}"#),
            "JSON 响应",
        ),
        (
            "mixed-sing",
            sing.replace("]}", r#",{"tag":"unsupported","type":"ssr"}]}"#),
            "sing-box",
        ),
        (
            "mixed-surge",
            format!("{surge}\nOther = ssr, 192.0.2.2, 443"),
            "Surge",
        ),
        ("invalid-surge", format!("private-marker\n{surge}"), "格式"),
        ("uri-bom", format!("\u{feff}{}", STANDARD.encode(uri)), ""),
        ("broken-uri", "ss://private-marker".into(), "URI"),
    ] {
        if matches!(category, "surge" | "sing" | "surge64" | "sing64") {
            assert!(
                crate::configuration::material::parse_config_content_with_options(&body, true)
                    .is_ok()
            );
        }
        if matches!(
            category,
            "sing64" | "surge64" | "clash-json64" | "credential" | "error64"
        ) {
            assert!(subscription_parser::parse_remote_content(
                &body,
                SubscriptionFormat::ZeroBase64Json
            )
            .is_err());
        }
        let server = serve(&listener, "", body.into_bytes());
        let result = sync_subscription(&state, &saved.id).await;
        server.join().unwrap();
        let current = get(&state, &saved.id).unwrap();
        let sub = current.subscription.as_ref().unwrap();
        let ok = match result {
            Ok(_) => {
                hint.is_empty()
                    && sub.node_count == Some(1)
                    && sub.last_error.is_none()
                    && current.content.is_some()
                    && sub.format == SubscriptionFormat::Auto
            }
            Err(e) => {
                // The remote inventory parser persists the precise category separately
                // from its redacted, user-facing error message.
                let expected = match hint {
                    "JSON 响应" if category != "json-array" => Some(MainFailure::JsonResponse),
                    "plaintext Zero" => Some(MainFailure::PlainZero),
                    "Surge" => Some(MainFailure::Surge),
                    "sing-box" => Some(MainFailure::SingBox),
                    "URI" => Some(MainFailure::Uri),
                    _ => None,
                };
                let diagnosed = match expected {
                    Some(expected) => matches!(
                        &sub.last_error_detail,
                        Some(SubscriptionDiagnostic::Main { kind, .. }) if *kind == expected
                    ),
                    None => e.message.contains(hint),
                };
                !hint.is_empty()
                    && diagnosed
                    && !e.message.contains("private-marker")
                    && sub.last_error.as_ref() == Some(&e.message)
                    && current.content == saved.content
                    && sub.content_sha256 == saved.subscription.as_ref().unwrap().content_sha256
            }
        };
        if !ok {
            failures.push((category, sub.last_error_detail.clone()));
        }
        saved = current;
    }
    assert!(failures.is_empty(), "matrix: {failures:?}");
}

const YAML: &[u8] =
    b"proxies:\n  - { name: sample, type: socks5, server: 192.0.2.1, port: 1080 }\n";

const GROUPS: &str = "proxy-groups:
  - { name: first, type: select, proxies: [sample] }
  - { name: second, type: select, proxies: [sample, DIRECT] }
";
const DANGLING: &str = "  - { name: private-marker-pruned, type: select, proxies: [absent] }\n";
const BAD_OPTION: &str = "IP-CIDR,192.0.2.0/24,first,unknown-option";
const VALID_RULE: &str = "DOMAIN-SUFFIX,private-marker.invalid,first";
const VALIDATORS: &str =
    "ETag: private-marker-tag\r\nLast-Modified: Wed, 21 Oct 2015 07:28:00 GMT\r\n";

fn clash_body(rule: &str, target: &str) -> String {
    let nodes = std::str::from_utf8(YAML).unwrap();
    let extra = if target == "private-marker-pruned" {
        DANGLING
    } else {
        ""
    };
    format!("{nodes}{GROUPS}{extra}rules: ['{rule}', 'MATCH,{target}']\n")
}

fn clash_input(
    listener: &TcpListener,
    preserve: Option<bool>,
    format: &str,
) -> AddSubscriptionInput {
    let mut input = serde_json::json!({
        "name":"sample", "useProxy":false, "activate":false, "format":format,
        "url":format!("http://{}/private-marker", listener.local_addr().unwrap())
    });
    if let Some(value) = preserve {
        input["preserveRules"] = value.into();
    }
    serde_json::from_value(input).unwrap()
}

fn assert_redacted(value: &str) {
    assert!(!value.contains("private-marker") && !value.contains("127.0.0.1"));
}

fn assert_clash_route(config: &ProxyConfig, dir: &std::path::Path, target: &str, count: usize) {
    let sub = config.subscription.as_ref().unwrap();
    assert_eq!(sub.node_count, Some(1));
    assert!(sub.last_error.is_none());
    assert!(config.rule_sets.is_empty() && !config.capabilities.has_rule_sets);
    assert_eq!(config.capabilities.has_route_rules, count != 0);
    let saved = config.content.as_ref().unwrap();
    let runtime = compose::build_runtime_config(&Default::default(), config, dir, None)
        .ok()
        .expect("compose fixture");
    for content in [saved, &runtime.kernel_config] {
        let route = &content["route"];
        assert!(route["final"]["outbound"] == target);
        assert_eq!(route["rules"].as_array().map_or(0, Vec::len), count);
        assert_eq!(route["rule_sets"].as_array().map_or(0, Vec::len), 0);
    }
}

#[tokio::test]
async fn subscription_http_clash_options_and_redacted_retry() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let body = clash_body(BAD_OPTION, "second");
    for format in ["auto", "clash"] {
        for payload in [body.clone(), STANDARD.encode(&body)] {
            for preserve in [None, Some(true), Some(false)] {
                let dir = tempfile::tempdir().unwrap();
                let state = AppState::open_in_dir(dir.path()).unwrap();
                let input = clash_input(&listener, preserve, format);
                let fetch = || serve(&listener, VALIDATORS, payload.as_bytes().to_vec());
                let observer = |_: &str, stage: SubscriptionSyncStage| {
                    assert_redacted(&serde_json::to_string(&stage).unwrap());
                    assert!(!matches!(stage, SubscriptionSyncStage::ApplyingConfig));
                };
                let server = fetch();
                let outcome = add_subscription(&state, input, Some(&observer))
                    .await
                    .ok()
                    .unwrap();
                finish_requests(&listener, server);
                assert!(outcome.apply_outcome.is_none());
                let saved = outcome.config;
                drop(state);
                let state = AppState::open_in_dir(dir.path()).unwrap();
                let current = get(&state, &saved.id).unwrap();
                assert_eq!(current.preserve_rules, preserve);
                assert!(current.content == saved.content);
                if preserve == Some(false) {
                    assert_clash_route(&current, dir.path(), "second", 0);
                    let groups = &current.content.as_ref().unwrap()["outbound_groups"];
                    assert_eq!(groups.as_array().unwrap().len(), 2);
                    assert!(groups[0]["tag"] == "first" && groups[1]["tag"] == "second");
                    assert!(groups[0]["outbounds"] == serde_json::json!(["sample"]));
                    assert!(groups[1]["outbounds"] == serde_json::json!(["sample", "direct"]));
                } else {
                    assert!(current.content.is_some());
                    assert!(require_routing_ready(&current).is_err());
                    assert!(compose::build_runtime_config(
                        &Default::default(),
                        &current,
                        dir.path(),
                        None
                    )
                    .is_err());
                    let sub = current.subscription.unwrap();
                    assert_eq!(sub.routing_state, Some(RoutingState::Blocked));
                    assert_eq!(sub.node_count, Some(1));
                    let message = sub.last_error.unwrap();
                    assert!(message.contains("rule_option"));
                    assert_redacted(&message);
                    let server = fetch();
                    let retry =
                        sync_subscription_observed(&state, &saved.id, Some(&observer), None, None)
                            .await
                            .unwrap();
                    finish_requests(&listener, server);
                    assert!(retry.apply_outcome.is_none());
                    assert!(require_routing_ready(&retry.config).is_err());
                    let retry_sub = retry.config.subscription.unwrap();
                    assert_eq!(retry_sub.last_error.as_ref(), Some(&message));
                    assert_redacted(&serde_json::to_string(&retry_sub.last_error_detail).unwrap());
                    let server = serve(
                        &listener,
                        VALIDATORS,
                        clash_body(VALID_RULE, "second").into_bytes(),
                    );
                    let result = sync_subscription(&state, &saved.id).await.ok().unwrap();
                    finish_requests(&listener, server);
                    assert_clash_route(&result.config, dir.path(), "second", 1);
                }
                assert_eq!(list(&state).unwrap().len(), 1);
                assert!(state
                    .get_app_config()
                    .unwrap()
                    .active_proxy_config_id
                    .is_none());
            }
        }
    }
}

// The server handles exactly the scripted requests. A retry or an unexpected
// rule-set fetch must not be left queued for the next fixture.
fn finish_requests(listener: &TcpListener, server: std::thread::JoinHandle<()>) {
    server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
}

#[tokio::test]
async fn subscription_inventory_is_durable_before_remote_rules_or_providers() {
    let nodes = std::str::from_utf8(YAML).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    for (source, expected, sets) in [
        (format!("{nodes}{GROUPS}{DANGLING}rules: ['MATCH,second']"), RoutingState::Blocked, 0),
        (format!("{nodes}{GROUPS}proxy-providers:\n  pool: {{type: http, url: https://provider.invalid/list}}\nrules: ['MATCH,second']"), RoutingState::Pending, 0),
        (format!("{nodes}{GROUPS}rule-providers:\n  geo: {{type: http, behavior: classical, url: https://provider.invalid/rules}}\nrules: ['DOMAIN,a.invalid,first', 'RULE-SET,geo,second', 'MATCH,first']"), RoutingState::Pending, 1),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let server = serve(&listener, VALIDATORS, source.into_bytes());
        let mut input = clash_input(&listener, None, "auto");
        input.activate = true;
        let observer = |_: &str, stage| assert!(!matches!(stage,
            SubscriptionSyncStage::LoadingRules { .. } | SubscriptionSyncStage::ApplyingConfig));
        let result = add_subscription(&state, input, Some(&observer)).await.unwrap();
        finish_requests(&listener, server);
        assert!(result.content_updated && result.apply_outcome.is_none());
        assert_eq!(result.rule_sets_updated, 0);
        let id = result.config.id;
        drop(state);
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        let saved = get(&reopened, &id).unwrap();
        let sub = saved.subscription.as_ref().unwrap();
        assert_eq!(sub.node_count, Some(1));
        assert_eq!(sub.last_error.is_some(), expected == RoutingState::Blocked);
        assert_eq!(sub.routing_state, Some(expected));
        assert_eq!(saved.rule_sets.len(), sets);
        assert!(saved.content.as_ref().unwrap().get("_blocked_source").is_none());
        assert!(require_routing_ready(&saved).is_err());
        assert!(set_active(&reopened, Some(id.clone())).await.is_err());
        assert!(detach_subscription(&reopened, &id).is_err());
        assert!(reopened.get_app_config().unwrap().active_proxy_config_id.is_none());
        if sets == 1 {
            let route = &saved.content.as_ref().unwrap()["route"];
            assert_eq!(route["rules"][0]["action"]["outbound"], "first");
            assert_eq!(route["rules"][1]["action"]["outbound"], "second");
            assert_eq!(route["final"]["outbound"], "first");
            assert_eq!(saved.rule_sets[0].tag, "geo");
            assert!(saved.rule_sets[0].artifact_sha256.is_none());
            let mut newer = saved.clone();
            newer.revision += 1;
            assert!(!subscription_snapshot_matches(&newer, &saved));
        }
    }
}

#[tokio::test]
async fn subscription_http_clash_policy_change_requires_new_body() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let fetch = || {
        serve(
            &listener,
            VALIDATORS,
            clash_body(VALID_RULE, "second").into_bytes(),
        )
    };
    let server = fetch();
    let input = clash_input(&listener, Some(true), "auto");
    let saved = add_subscription(&state, input, None)
        .await
        .ok()
        .unwrap()
        .config;
    finish_requests(&listener, server);
    assert_clash_route(&saved, dir.path(), "second", 1);
    let id = saved.id;
    // Emulate a persisted body with validators but no rule provenance. A 304
    // must not upgrade it or destroy the last saved material.
    let mut old = state.get_proxy_config(&id).unwrap().unwrap();
    let sub = old.subscription.as_mut().unwrap();
    assert!(sub.clash_rules_verified);
    let mut legacy = serde_json::to_value(&*sub).unwrap();
    legacy.as_object_mut().unwrap().remove("clashRulesVerified");
    legacy["strictRules"] = serde_json::json!(true);
    *sub = serde_json::from_value(legacy).unwrap();
    assert!(!sub.clash_rules_verified);
    let revision = old.revision;
    state
        .db()
        .upsert_proxy_config(&mut old, Some(revision), false)
        .unwrap();
    state
        .db()
        .record_selection(&id, "second", "direct")
        .unwrap();
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let server = serve_status(&listener, "304 Not Modified", "", vec![]);
    let error = sync_subscription(&state, &id).await.err().unwrap();
    finish_requests(&listener, server);
    assert!(error.message.contains("304"));
    let retained = get(&state, &id).unwrap();
    let sub = retained.subscription.unwrap();
    let previous = old.subscription.unwrap();
    assert!(!sub.clash_rules_verified && retained.content == old.content);
    assert!(sub.etag == previous.etag && sub.last_modified == previous.last_modified);
    assert_eq!(retained.selections["second"], "direct");
    let server = fetch();
    let refreshed = sync_subscription(&state, &id).await.ok().unwrap();
    finish_requests(&listener, server);
    assert!(refreshed.config.subscription.unwrap().clash_rules_verified);
    drop(state);
    for preserve in [false, true] {
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let before = get(&state, &id).unwrap();
        let sub = before.subscription.as_ref().unwrap();
        assert!(sub.etag.is_some() && sub.last_modified.is_some() && sub.content_sha256.is_some());
        let mut patch = serde_json::json!({
            "id":id, "expectedRevision":before.revision, "preserveRules":preserve
        });
        if preserve {
            patch["subscription"] = serde_json::json!({"enabled":false});
        }
        update(&state, serde_json::from_value(patch).unwrap())
            .await
            .ok()
            .unwrap();
        drop(state);
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let edited = get(&state, &id).unwrap();
        assert_eq!(edited.preserve_rules, Some(preserve));
        let sub = edited.subscription.unwrap();
        assert!(!sub.clash_rules_verified);
        assert!(sub.etag.is_none() && sub.last_modified.is_none() && sub.content_sha256.is_none());
        let not_modified = || serve_status(&listener, "304 Not Modified", "", vec![]);
        let server = not_modified();
        let error = sync_subscription(&state, &id).await.err().unwrap();
        finish_requests(&listener, server);
        assert!(error.message.contains("304"));
        assert!(get(&state, &id).unwrap().content == before.content);
        let server = fetch();
        let result = sync_subscription(&state, &id).await.ok().unwrap();
        finish_requests(&listener, server);
        assert_clash_route(&result.config, dir.path(), "second", usize::from(preserve));
        let refreshed = result.config.subscription.as_ref().unwrap();
        assert_eq!(refreshed.clash_rules_verified, preserve);
        let server = not_modified();
        let unchanged = sync_subscription(&state, &id).await.ok().unwrap();
        finish_requests(&listener, server);
        assert!(!unchanged.content_updated && unchanged.config.content == result.config.content);
        let server = serve(
            &listener,
            "",
            clash_body(VALID_RULE, "private-marker-pruned").into_bytes(),
        );
        let error = sync_subscription(&state, &id).await.err().unwrap();
        finish_requests(&listener, server);
        assert!(error.message.contains("rule_target_group_pruned"));
        assert_redacted(&serde_json::to_string(&error).unwrap());
        drop(state);
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let retained = get(&state, &id).unwrap();
        assert!(retained.content == result.config.content);
        assert!(retained
            .selections
            .get("second")
            .is_some_and(|v| v == "direct"));
        let sub = retained.subscription.unwrap();
        assert!(sub.last_error.as_ref() == Some(&error.message));
        let previous = result.config.subscription.unwrap();
        assert!(sub.content_sha256 == previous.content_sha256 && sub.etag == previous.etag);
    }
}

#[tokio::test]
async fn subscription_http_clash_disabled_rules_keep_final_without_rule_fetch() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let nodes = std::str::from_utf8(YAML).unwrap();
    let rules = format!("rule-providers:\n  private-marker: {{type: http, behavior: classical, url: http://{}/rules}}\n", listener.local_addr().unwrap());
    for (body, target) in [
        (
            format!(
                "{rules}{}",
                clash_body("RULE-SET,private-marker,first", "second")
            ),
            "second",
        ),
        (clash_body("RULE-SET,missing,first", "REJECT"), "block"),
        (
            format!("{nodes}rules: ['DOMAIN,private-marker.invalid,missing', 'MATCH,sample']"),
            "sample",
        ),
        (format!("{nodes}{GROUPS}rules: ['{BAD_OPTION}']"), "first"),
    ] {
        let mut input = clash_input(&listener, Some(false), "auto");
        input.url.push_str(&format!("?case={target}"));
        let server = serve(&listener, VALIDATORS, body.into_bytes());
        let result = add_subscription(&state, input, None).await.ok().unwrap();
        finish_requests(&listener, server);
        let saved = get(&state, &result.config.id).unwrap();
        assert_clash_route(&saved, dir.path(), target, 0);
    }
}

#[tokio::test]
async fn subscription_http_clash_forbidden_retry_counts() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let body = clash_body(BAD_OPTION, "first");
    for preserve in [false, true] {
        let mut input = clash_input(&listener, Some(preserve), "auto");
        input.url.push_str(&format!("?preserve={preserve}"));
        let main = listener.try_clone().unwrap();
        let payload = body.as_bytes().to_vec();
        let server = std::thread::spawn(move || {
            serve_status(&main, "403 Forbidden", "", vec![])
                .join()
                .unwrap();
            serve(&main, "", payload).join().unwrap();
        });
        let saved = add_subscription(&state, input, None)
            .await
            .ok()
            .unwrap()
            .config;
        finish_requests(&listener, server);
        if preserve {
            assert!(saved.content.is_some());
            assert!(require_routing_ready(&saved).is_err());
            let sub = saved.subscription.unwrap();
            assert_eq!(sub.node_count, Some(1));
            let message = sub.last_error.unwrap();
            assert_redacted(&message);
            assert!(message.contains("rule_option"));
        } else {
            assert_clash_route(&saved, dir.path(), "first", 0);
            assert!(
                saved.content.unwrap()["outbound_groups"][0]["outbounds"]
                    == serde_json::json!(["sample"])
            );
        }
    }
}

#[tokio::test]
async fn subscription_http_clash_rejected_updates_preserve_last_good_content() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = clash_input(&listener, None, "auto");
    let server = serve(
        &listener,
        VALIDATORS,
        clash_body(VALID_RULE, "second").into_bytes(),
    );
    let saved = add_subscription(&state, input, None)
        .await
        .ok()
        .unwrap()
        .config;
    finish_requests(&listener, server);
    assert_clash_route(&saved, dir.path(), "second", 1);
    for (body, reason) in [
        ("proxies: [private-marker".to_owned(), "yaml_syntax"),
        (
            "proxies: []\nrules: ['MATCH,DIRECT']".to_owned(),
            "no_usable_nodes",
        ),
        (
            clash_body("private-marker,value,first", "second"),
            "rule_kind",
        ),
        (
            clash_body("DOMAIN,private-marker.invalid,absent", "second"),
            "rule_target_missing",
        ),
        (
            clash_body("RULE-SET,private-marker,first", "second"),
            "rule_provider",
        ),
        (clash_body(BAD_OPTION, "second"), "rule_option"),
    ] {
        let server = serve(&listener, "ETag: private-marker-new\r\n", body.into_bytes());
        let error = sync_subscription(&state, &saved.id).await.err().unwrap();
        finish_requests(&listener, server);
        assert_eq!(error.code, "invalid_argument");
        assert_redacted(&serde_json::to_string(&error).unwrap());
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        let current = get(&reopened, &saved.id).unwrap();
        if reason == "rule_provider" {
            assert!(matches!(
                current.subscription.as_ref().unwrap().last_error_detail,
                Some(SubscriptionDiagnostic::Main {
                    kind: MainFailure::RuleProviderMissing,
                    ..
                })
            ));
        } else {
            assert!(error.message.contains(reason), "{reason}");
        }
        assert!(current.content == saved.content);
        let sub = current.subscription.unwrap();
        assert!(sub.last_error.as_ref() == Some(&error.message));
        let before = saved.subscription.as_ref().unwrap();
        assert!(sub.content_sha256 == before.content_sha256 && sub.etag == before.etag);
    }
}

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
async fn subscription_recovery_checks_active_at_failure_and_success_commit() {
    let state = AppState::default();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = || clash_input(&listener, Some(true), "auto");
    let server = serve_status(&listener, "503 Unavailable", "", YAML.to_vec());
    let saved = add_subscription(&state, input(), None)
        .await
        .unwrap()
        .config;
    finish_requests(&listener, server);
    let id = &saved.id;
    assert!(saved.content.is_none());
    assert_eq!(
        saved.subscription.as_ref().unwrap().last_error_reason,
        Some(Reason::SubscriptionHttp)
    );
    let mut duplicate = input();
    duplicate.url = format!(" {} ", duplicate.url);
    let duplicate = add_subscription(&state, duplicate, None).await.unwrap_err();
    assert_eq!(
        duplicate.details.unwrap()["reason"],
        "subscription_duplicate"
    );
    let guard = ProfileOperationGuard {
        expected_url: Some(saved.subscription.as_ref().unwrap().url.clone()),
        expected_revision: saved.revision,
        expected_selection_generation: None,
        expected_active_id: None,
        recover_empty: true,
    };
    let mut other = saved.clone();
    other.id = "other".into();
    other.subscription = None;
    other.content = Some(serde_json::json!({}));
    state
        .db()
        .upsert_proxy_config(&mut other, None, false)
        .unwrap();
    let switch = |_: &str, stage| {
        if matches!(stage, SubscriptionSyncStage::FetchingConfig) {
            assert!(state.runtime_apply_lock().try_lock().is_ok());
            state.db().set_active_proxy_config(Some("other")).unwrap();
        }
    };
    for status in ["200 OK", "503 Unavailable", "304 Not Modified"] {
        let server = serve_status(&listener, status, "", YAML.to_vec());
        let error = sync_subscription_observed(&state, id, Some(&switch), None, Some(&guard))
            .await
            .unwrap_err();
        finish_requests(&listener, server);
        assert_eq!(error.code, "conflict");
        let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let current = get(&reopened, id).unwrap();
        assert_eq!(current.revision, saved.revision);
        assert!(current.content.is_none());
        assert_eq!(current.subscription, saved.subscription);
        assert_eq!(
            reopened
                .get_app_config()
                .unwrap()
                .active_proxy_config_id
                .as_deref(),
            Some("other")
        );
        state.db().set_active_proxy_config(None).unwrap();
    }
    let server = serve(&listener, "", YAML.to_vec());
    let recovered = sync_subscription_observed(&state, id, None, None, Some(&guard))
        .await
        .unwrap();
    finish_requests(&listener, server);
    assert!(recovered.apply_outcome.is_none());
    assert!(recovered.content_updated);
    let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
    assert_eq!(list(&reopened).unwrap().len(), 2);
    assert!(reopened.get_active_proxy_config().unwrap().is_none());
    let current = get(&reopened, id).unwrap();
    assert!(current.content.is_some());
    let sub = current.subscription.unwrap();
    assert!(sub.last_error.is_none() && sub.last_error_reason.is_none());
    assert_eq!(
        reopened.db().guarded_profile(id, &guard).unwrap_err().code,
        "conflict"
    );
    let selection = ProfileOperationGuard {
        expected_url: Some(sub.url.clone()),
        expected_revision: current.revision,
        expected_selection_generation: None,
        expected_active_id: None,
        recover_empty: false,
    };
    let outcome = set_active_guarded(&reopened, Some(id.clone()), Some(&selection))
        .await
        .unwrap();
    assert_eq!(outcome.status, runtime_apply::ApplyStatus::NotSubmitted);
    let selected = AppState::open_in_dir(state.db().data_dir()).unwrap();
    assert_eq!(selected.get_active_proxy_config().unwrap().unwrap().id, *id);
    assert_eq!(
        set_active_guarded(&selected, Some(id.clone()), Some(&selection))
            .await
            .unwrap_err()
            .code,
        "conflict"
    );
    assert_eq!(
        add_subscription(&selected, input(), None)
            .await
            .unwrap_err()
            .code,
        "conflict"
    );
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
    let guard = ProfileOperationGuard {
        expected_url: None,
        expected_revision: result.config.revision,
        expected_selection_generation: None,
        expected_active_id: None,
        recover_empty: false,
    };
    let race = |id: &str, phase| {
        if matches!(phase, SubscriptionSyncStage::SavingConfig) {
            state.db().set_active_proxy_config(Some(id)).unwrap();
        }
    };
    let server = serve_status(&listener, "304 Not Modified", "", Vec::new());
    let err = sync_subscription_observed(&state, &saved.id, Some(&race), None, Some(&guard))
        .await
        .unwrap_err();
    finish_requests(&listener, server);
    assert_eq!(err.code, "conflict");
    let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
    assert_eq!(
        reopened
            .get_active_proxy_config()
            .unwrap()
            .unwrap()
            .revision,
        guard.expected_revision
    );
}

#[tokio::test]
async fn subscription_evidence_survives_rejected_writes_and_reopen() {
    use crate::models::proxy_config::SubscriptionApplyPending;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(json!({
        "name":"sample", "useProxy":false, "activate":false,
        "url":format!("http://{}/", listener.local_addr().unwrap())
    }))
    .unwrap();
    let server = serve(
        &listener,
        "ETag: test\r\nLast-Modified: Tue, 01 Dec 2026 00:00:00 GMT\r\n",
        YAML.to_vec(),
    );
    let saved = add_subscription(&state, input, None).await.unwrap().config;
    server.join().unwrap();
    assert!(saved.content.is_some());
    let id = &saved.id;
    let patch = |revision: u64, subscription: Value| {
        serde_json::from_value(json!({
            "id": id, "expectedRevision":revision, "subscription":subscription
        }))
        .unwrap()
    };
    let pause = patch(saved.revision, json!({"enabled":false}));
    let (paused, outcome) = update(&state, pause).await.unwrap();
    assert!(outcome.is_none());
    let sub = paused.subscription.unwrap();
    assert!(!sub.enabled);
    assert!(sub.clash_rules_verified);
    assert!(sub.etag.is_some() && sub.last_modified.is_some() && sub.content_sha256.is_some());
    let server = serve_status(&listener, "304 Not Modified", "", Vec::new());
    let checked = sync_subscription(&state, id).await.unwrap();
    server.join().unwrap();
    assert!(!checked.content_updated);
    assert_eq!(checked.config.content, saved.content);

    // Only a version-matched change to request identity invalidates validators.
    let change = |rev| patch(rev, json!({"userAgent":"Changed-UA"}));
    assert!(update(&state, change(saved.revision)).await.is_err());
    assert_eq!(get(&state, id).unwrap(), checked.config);
    let (edited, outcome) = update(&state, change(checked.config.revision))
        .await
        .unwrap();
    assert!(outcome.is_none());
    let mut expected = checked.config.subscription.unwrap();
    expected.user_agent = Some("Changed-UA".into());
    expected.last_main_download = None;
    expected.last_parsed_source = None;
    expected.etag = None;
    expected.last_modified = None;
    expected.content_sha256 = None;
    expected.clash_rules_verified = false;
    assert_eq!(edited.subscription.unwrap(), expected);
    assert_eq!(edited.content, saved.content);
    assert!(listener.accept().is_err());
    let server = serve_status(&listener, "304 Not Modified", "", Vec::new());
    let error = sync_subscription(&state, id).await.unwrap_err();
    server.join().unwrap();
    assert!(error.message.contains("未经条件请求验证"));

    // Seed an interrupted apply, not a receipt. Even matching material is not proof.
    let mut row = get(&state, id).unwrap();
    assert_eq!(row.content, saved.content);
    assert!(row.subscription.as_ref().unwrap().last_error.is_some());
    let revision = row.revision;
    let sub = row.subscription.as_mut().unwrap();
    sub.enabled = true;
    sub.update_interval_secs = 60;
    sub.pending_apply = Some(SubscriptionApplyPending {
        candidate_revision: revision,
        started_at_unix_ms: now_unix_ms(),
    });
    state
        .db()
        .upsert_proxy_config(&mut row, Some(revision), false)
        .unwrap();
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    assert_eq!(list(&state).unwrap(), vec![row.clone()]);
    assert!(collect_due_config_ids(&state, now_unix_ms() + 600_000)
        .unwrap()
        .is_empty());
    for error in [
        sync_subscription(&state, id).await.unwrap_err(),
        update(&state, change(row.revision)).await.unwrap_err(),
        detach_subscription(&state, id).unwrap_err(),
    ] {
        assert_eq!(error.code, "subscription_local_recovery_pending");
    }
    assert!(listener.accept().is_err());
    drop(state);
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    assert_eq!(get(&reopened, id).unwrap(), row);
}

#[tokio::test]
async fn subscription_http_retry_and_rollback() {
    use base64::Engine;
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name":"sample", "useProxy":false, "activate":false,
        "websiteUrl":"https://portal.invalid/",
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
    let subscription = failed.subscription.unwrap();
    let error = subscription.last_error.unwrap();
    assert!(subscription.website_url.is_some());
    for (patch, retained) in [
        (serde_json::json!({}), true),
        (serde_json::json!({"websiteUrl":""}), false),
    ] {
        let current = get(&state, &failed.id).unwrap();
        let input = serde_json::from_value(serde_json::json!({
            "id":failed.id, "expectedRevision":current.revision, "subscription":patch
        }))
        .unwrap();
        update(&state, input).await.unwrap();
        let current = get(&state, &failed.id).unwrap();
        assert!(current.content.is_none());
        assert_eq!(
            current.subscription.unwrap().website_url.is_some(),
            retained
        );
    }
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
    let refreshed = sync_subscription(&state, &id).await.unwrap().config;
    server.join().unwrap();
    let partial = refreshed.subscription.unwrap();
    assert_eq!(partial.node_count, Some(1));
    assert!(partial.node_warning.is_some());
    assert!(partial.last_error.is_none());
    assert_eq!(refreshed.content, saved.content);

    // A filtered legacy node is advisory. A malformed kernel field still
    // has to reject the whole update and preserve the last good profile.
    let mut malformed = saved.content.clone().unwrap();
    malformed["outbound_groups"] = serde_json::json!("invalid");
    let body = base64::engine::general_purpose::STANDARD.encode(malformed.to_string());
    let server = serve(&listener, gz, gzip(body.as_bytes()));
    let error = sync_subscription(&state, &id).await.unwrap_err();
    server.join().unwrap();
    assert_eq!(error.details.unwrap()["reason"], "kernel_config_schema");
    let reopened = AppState::open_in_dir(state.db().data_dir()).unwrap();
    assert_eq!(
        get(&reopened, &id)
            .unwrap()
            .subscription
            .unwrap()
            .last_error_reason,
        Some(Reason::KernelConfigSchema)
    );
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
