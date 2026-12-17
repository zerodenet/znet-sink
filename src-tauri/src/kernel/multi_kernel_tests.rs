//! Multi-kernel contract, dispatch, isolation, and second-implementation proof tests.
//!
//! Uses a genuine second kernel implementation (`LoopbackHttpKernelAdapter`) that
//! communicates over a real loopback HTTP/1.1 server (`127.0.0.1:0`) with a
//! deliberately narrower capability matrix than Zero (no Zero IPC, no TUN
//! management, no route tracing, no DNS diagnostics, no network endpoints, no
//! packet routes, no recent connections).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};

use serde_json::{json, Value};

use crate::configuration::runtime_apply::{self, ApplyStatus, ApplyTrigger};
use crate::errors::{AppError, AppResult};
use crate::kernel::adapter::{core_overview_for, KernelAdapter, KernelApplyReceipt, KernelFuture};
use crate::kernel::descriptor::{
    KernelArtifactPolicy, KernelCapabilityState, KernelControlTransport, KernelDescriptor,
    KernelStaticCapabilities, DEFAULT_KERNEL_ID,
};
use crate::kernel::traffic::TrafficSample;
use crate::kernel::KernelRegistry;
use crate::models::app_config::AppConfig;
use crate::models::core::CoreIpcOptions;
use crate::models::gui_core::{
    ConfigProxyNode, GuiConnection, GuiConnectionList, GuiConnectionListOptions, GuiCoreHealth,
    GuiPolicyGroup, GuiPolicyMember, GuiPolicySelectionResult, GuiTrafficStats,
    GuiZeroCapabilities,
};
use crate::models::proxy_config::ProxyConfig;
use crate::state::app_state::{AppState, KernelFeaturesCache};

struct HttpKernelState {
    selected: HashMap<String, String>,
    mode: String,
    active_config: Option<Value>,
    bytes_up: u64,
    bytes_down: u64,
    requests: AtomicUsize,
}

struct LoopbackHttpServer {
    base_url: String,
    state: Arc<Mutex<HttpKernelState>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LoopbackHttpServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback http port");
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();

        let mut selected = HashMap::new();
        selected.insert("Proxy".to_string(), "HK-01".to_string());
        let state = Arc::new(Mutex::new(HttpKernelState {
            selected,
            mode: "rule".to_string(),
            active_config: None,
            bytes_up: 120_000,
            bytes_down: 480_000,
            requests: AtomicUsize::new(0),
        }));
        let shutdown = Arc::new(AtomicBool::new(false));
        let server_state = Arc::clone(&state);
        let server_shutdown = Arc::clone(&shutdown);

        let handle = std::thread::spawn(move || {
            while !server_shutdown.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                        let _ = handle_http_connection(&mut stream, &server_state);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            state,
            shutdown,
            handle: Some(handle),
        }
    }

    fn request_count(&self) -> usize {
        self.state.lock().unwrap().requests.load(Ordering::SeqCst)
    }

    fn active_config(&self) -> Option<Value> {
        self.state.lock().unwrap().active_config.clone()
    }
}

impl Drop for LoopbackHttpServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn handle_http_connection(
    stream: &mut std::net::TcpStream,
    state: &Arc<Mutex<HttpKernelState>>,
) -> std::io::Result<()> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let header_text = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let first_line = header_text.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let path = parts.next().unwrap_or("/");
    let content_length: usize = header_text
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse().ok())
                .flatten()
        })
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let body_bytes = &raw[header_end..raw.len().min(header_end + content_length)];
    let body_json: Value = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);

    let (status, response_json) = {
        let mut st = state.lock().unwrap();
        st.requests.fetch_add(1, Ordering::SeqCst);
        match (method, path) {
            ("GET", "/health") => (
                "200 OK",
                json!({
                    "healthy": true,
                    "version": "1.19.0-http-lite",
                    "engine": "http-lite",
                    "uptime_seconds": 42
                }),
            ),
            ("GET", "/capabilities") => (
                "200 OK",
                json!({
                    "available": true,
                    "version": "1.19.0-http-lite",
                    "features": ["runtime_snapshot", "policy_snapshot", "flow_snapshot"]
                }),
            ),
            ("GET", "/traffic") => (
                "200 OK",
                json!({
                    "bytes_up": st.bytes_up,
                    "bytes_down": st.bytes_down,
                    "active_sessions": 2
                }),
            ),
            ("GET", "/proxies") => {
                let selected = st
                    .selected
                    .get("Proxy")
                    .cloned()
                    .unwrap_or_else(|| "HK-01".to_string());
                (
                    "200 OK",
                    json!({
                        "groups": [{
                            "name": "Proxy",
                            "kind": "selector",
                            "selected": selected,
                            "outbounds": ["HK-01", "JP-02"]
                        }]
                    }),
                )
            }
            ("PUT", "/proxies/select") => {
                let group = body_json["group"].as_str().unwrap_or("").to_string();
                let target = body_json["target"].as_str().unwrap_or("").to_string();
                if target != "HK-01" && target != "JP-02" {
                    (
                        "400 Bad Request",
                        json!({"error": "unknown target in http-lite"}),
                    )
                } else {
                    st.selected.insert(group.clone(), target.clone());
                    (
                        "200 OK",
                        json!({
                            "accepted": true,
                            "policy_tag": group,
                            "selected": target
                        }),
                    )
                }
            }
            ("GET", "/connections") => (
                "200 OK",
                json!({
                    "connections": [{
                        "flow_id": "http-flow-1",
                        "target": "example.com:443",
                        "outbound": st.selected.get("Proxy").cloned().unwrap_or_else(|| "HK-01".into()),
                        "bytes_up": 1024,
                        "bytes_down": 2048
                    }]
                }),
            ),
            ("POST", "/configs/validate") => {
                if body_json.get("reject_me") == Some(&json!(true))
                    || body_json.pointer("/route/reject_me") == Some(&json!(true))
                {
                    (
                        "422 Unprocessable Entity",
                        json!({"valid": false, "error": "http-lite rejected incompatible config"}),
                    )
                } else {
                    ("200 OK", json!({"valid": true, "errors": []}))
                }
            }
            ("PUT", "/configs") => {
                if body_json.get("reject_me") == Some(&json!(true)) {
                    (
                        "422 Unprocessable Entity",
                        json!({"error": "http-lite rejected runtime config"}),
                    )
                } else {
                    st.active_config = Some(body_json);
                    (
                        "200 OK",
                        json!({"core_instance_id": "http-lite-inst-1", "persistence": "runtime_only"}),
                    )
                }
            }
            ("PATCH", "/mode") => {
                if let Some(mode) = body_json["mode"].as_str() {
                    st.mode = mode.to_string();
                }
                ("200 OK", json!({"accepted": true, "mode": st.mode}))
            }
            _ => ("404 Not Found", json!({"error": "not found"})),
        }
    };

    let payload = serde_json::to_vec(&response_json).unwrap();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.write_all(&payload)?;
    stream.flush()
}

/// Genuine second kernel adapter communicating over loopback HTTP/1.1 REST API
/// (NOT Zero IPC, NOT delegating to ZeroAdapter) with a deliberately partial
/// capability matrix.
struct LoopbackHttpKernelAdapter {
    base_url: String,
    hot_reload: bool,
    id: String,
    display_name: String,
}

impl LoopbackHttpKernelAdapter {
    fn new(base_url: String) -> Self {
        Self {
            base_url,
            hot_reload: true,
            id: "http-lite".to_string(),
            display_name: "HTTP-Lite Test Kernel".to_string(),
        }
    }

    fn without_hot_reload(base_url: String) -> Self {
        Self {
            base_url,
            hot_reload: false,
            id: "cli-only".to_string(),
            display_name: "CLI-Only Test Kernel".to_string(),
        }
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> AppResult<(u16, Value)> {
        let addr = self
            .base_url
            .strip_prefix("http://")
            .ok_or_else(|| AppError::invalid_argument("invalid http base url"))?;
        let mut stream = std::net::TcpStream::connect(addr)
            .map_err(|err| AppError::internal(format!("http kernel connect failed: {err}")))?;
        let payload = body
            .map(|v| serde_json::to_vec(v).unwrap())
            .unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        stream
            .write_all(req.as_bytes())
            .and_then(|_| stream.write_all(&payload))
            .map_err(|err| AppError::internal(format!("http kernel write failed: {err}")))?;
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|err| AppError::internal(format!("http kernel read failed: {err}")))?;
        let header_end = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| AppError::internal("malformed http response"))?;
        let status_line = String::from_utf8_lossy(&raw[..header_end])
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(500);
        let parsed: Value = serde_json::from_slice(&raw[header_end + 4..]).unwrap_or(Value::Null);
        Ok((status_code, parsed))
    }
}

impl KernelAdapter for LoopbackHttpKernelAdapter {
    fn descriptor(&self) -> KernelDescriptor {
        KernelDescriptor {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            official: false,
            control_transport: KernelControlTransport::HttpApi,
            config_format: "http-lite-json-v1".to_string(),
            capabilities: KernelStaticCapabilities {
                config_hot_reload: self.hot_reload,
                config_validate: true,
                policy_groups: true,
                policy_selection: true,
                node_probe: false,
                policy_probe: false,
                traffic_stats: true,
                active_connections: true,
                recent_connections: false,
                connection_close: false,
                live_event_stream: false,
                dns_diagnostics: false,
                route_trace: false,
                tun_management: false,
                network_endpoints: false,
                packet_routes: false,
                device_load: false,
                recent_dns_queries: false,
                raw_ipc: false,
            },
            artifact_policy: KernelArtifactPolicy {
                immutable_artifacts: true,
                version_scheme: "semver".to_string(),
                supports_managed_download: false,
                supports_local_binary_switch: true,
                supports_release_manifest_verification: false,
            },
        }
    }

    fn bootstrap_config_path(&self, data_dir: &Path) -> Option<std::path::PathBuf> {
        Some(data_dir.join("http-lite-config.yaml"))
    }

    fn build_launch_args(&self, config_path: Option<&Path>, _socket: Option<&Path>) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(config_path) = config_path {
            args.push("-f".to_string());
            args.push(config_path.to_string_lossy().to_string());
        }
        args
    }

    fn health<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiCoreHealth> {
        Box::pin(async move {
            let (_code, body) = self.request("GET", "/health", None)?;
            Ok(GuiCoreHealth {
                healthy: body["healthy"].as_bool().unwrap_or(false),
                engine_version: body["version"].as_str().map(str::to_owned),
                started_at_unix_ms: body["uptime_seconds"].as_u64(),
                ..Default::default()
            })
        })
    }

    fn capabilities<'a>(
        &'a self,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiZeroCapabilities> {
        Box::pin(async move {
            let (_code, body) = self.request("GET", "/capabilities", None)?;
            Ok(GuiZeroCapabilities {
                available: body["available"].as_bool().unwrap_or(false),
                api_version: body["version"].as_str().map(str::to_owned),
                features: body["features"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                ..GuiZeroCapabilities::default()
            })
        })
    }

    fn traffic_stats<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiTrafficStats> {
        Box::pin(async move {
            let (_code, body) = self.request("GET", "/traffic", None)?;
            Ok(GuiTrafficStats {
                bytes_up: body["bytes_up"].as_u64().unwrap_or(0),
                bytes_down: body["bytes_down"].as_u64().unwrap_or(0),
                active_sessions: body["active_sessions"].as_u64().unwrap_or(0),
                ..GuiTrafficStats::default()
            })
        })
    }

    fn policy_groups<'a>(
        &'a self,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Vec<GuiPolicyGroup>> {
        Box::pin(async move {
            let (_code, body) = self.request("GET", "/proxies", None)?;
            let groups = body["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|g| {
                    let selected = g["selected"].as_str().map(str::to_owned);
                    GuiPolicyGroup {
                        name: g["name"].as_str().unwrap_or_default().to_string(),
                        kind: g["kind"].as_str().unwrap_or("selector").to_string(),
                        outbounds: g["outbounds"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(|tag| GuiPolicyMember {
                                tag: tag.to_string(),
                                kind: Some("http-lite-node".to_string()),
                                selected: selected.as_deref() == Some(tag),
                                alive: Some(true),
                                delay_ms: None,
                                last_checked_unix_ms: None,
                                last_error: None,
                                failure_kind: None,
                            })
                            .collect(),
                        selected,
                        available: true,
                        reason: None,
                    }
                })
                .collect();
            Ok(groups)
        })
    }

    fn select_policy<'a>(
        &'a self,
        policy_tag: String,
        target_tag: String,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiPolicySelectionResult> {
        Box::pin(async move {
            let payload = json!({ "group": policy_tag, "target": target_tag });
            let (code, body) = self.request("PUT", "/proxies/select", Some(&payload))?;
            if code >= 400 {
                return Err(AppError::invalid_argument(
                    body["error"].as_str().unwrap_or("select failed"),
                ));
            }
            Ok(GuiPolicySelectionResult {
                accepted: body["accepted"].as_bool().unwrap_or(false),
                policy_tag: body["policy_tag"].as_str().unwrap_or_default().to_string(),
                target_tag,
                selected: body["selected"].as_str().map(str::to_owned),
                message: None,
            })
        })
    }

    fn connections<'a>(
        &'a self,
        _options: Option<GuiConnectionListOptions>,
        _ipc_options: CoreIpcOptions,
    ) -> KernelFuture<'a, GuiConnectionList> {
        Box::pin(async move {
            let (_code, body) = self.request("GET", "/connections", None)?;
            let items: Vec<GuiConnection> = body["connections"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| GuiConnection {
                    flow_id: row["flow_id"].as_str().unwrap_or_default().to_string(),
                    revision: None,
                    state: Some("active".to_string()),
                    network: "tcp".to_string(),
                    source: None,
                    source_ip: None,
                    source_port: None,
                    source_mac: None,
                    process_id: None,
                    process_uid: None,
                    process_name: None,
                    process_path: None,
                    destination: row["target"].as_str().unwrap_or_default().to_string(),
                    target_host: None,
                    target_ip: None,
                    target_port: None,
                    original_ip: None,
                    host_source: None,
                    fake_ip_reverse_status: None,
                    sniffed_host: None,
                    inbound_tag: None,
                    inbound_protocol: None,
                    outbound_tag: row["outbound"].as_str().map(str::to_owned),
                    outbound_protocol: None,
                    remote_destination: None,
                    network_context: None,
                    policy_tag: None,
                    route_mode: None,
                    route_action: None,
                    matched_rule_index: None,
                    matched_rule: None,
                    selection_chain: Vec::new(),
                    relay_chain: Vec::new(),
                    outcome: None,
                    close_reason: None,
                    failure_stage: None,
                    failure_code: None,
                    failure_message: None,
                    bytes_up: row["bytes_up"].as_u64().unwrap_or(0),
                    bytes_down: row["bytes_down"].as_u64().unwrap_or(0),
                    inbound_rx_bytes: None,
                    inbound_tx_bytes: None,
                    outbound_rx_bytes: None,
                    outbound_tx_bytes: None,
                    throughput_up_bps: None,
                    throughput_down_bps: None,
                    started_at_unix_ms: None,
                    last_activity_at_unix_ms: None,
                    ended_at_unix_ms: None,
                    updated_at_unix_ms: None,
                    duration_ms: None,
                })
                .collect();
            Ok(GuiConnectionList {
                total: Some(items.len() as u64),
                limit: 100,
                items,
            })
        })
    }

    fn validate_config<'a>(
        &'a self,
        config: Value,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move {
            let (code, body) = self.request("POST", "/configs/validate", Some(&config))?;
            if code >= 400 {
                return Err(AppError::invalid_argument(
                    body["error"].as_str().unwrap_or("invalid config"),
                ));
            }
            Ok(body)
        })
    }

    fn apply_runtime_config<'a>(
        &'a self,
        config: Value,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, KernelApplyReceipt> {
        Box::pin(async move {
            let (code, body) = self.request("PUT", "/configs", Some(&config))?;
            if code >= 400 {
                return Err(AppError::invalid_argument(
                    body["error"].as_str().unwrap_or("apply failed"),
                ));
            }
            Ok(KernelApplyReceipt {
                core_instance_id: body["core_instance_id"]
                    .as_str()
                    .unwrap_or("http-lite")
                    .to_string(),
                persistence: body["persistence"]
                    .as_str()
                    .unwrap_or("runtime_only")
                    .to_string(),
            })
        })
    }

    fn set_mode<'a>(
        &'a self,
        mode: String,
        _outbound: Option<String>,
        _options: CoreIpcOptions,
    ) -> KernelFuture<'a, Value> {
        Box::pin(async move {
            let (_code, body) = self.request("PATCH", "/mode", Some(&json!({ "mode": mode })))?;
            Ok(body)
        })
    }

    fn proxy_nodes_from_config(&self, config_content: &Value) -> AppResult<Vec<ConfigProxyNode>> {
        let nodes = config_content["outbounds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let tag = row["tag"].as_str()?;
                if tag == "direct" {
                    return None;
                }
                Some(ConfigProxyNode {
                    tag: tag.to_string(),
                    protocol: row
                        .pointer("/protocol/type")
                        .and_then(Value::as_str)
                        .unwrap_or("http-lite")
                        .to_string(),
                    is_selector: false,
                    server: None,
                    port: None,
                    local_addresses: Vec::new(),
                    udp: Some(false),
                    network: None,
                    tls: None,
                    sni: None,
                    cipher: None,
                })
            })
            .collect();
        Ok(nodes)
    }

    fn policy_groups_from_config(&self, config_content: &Value) -> AppResult<Vec<GuiPolicyGroup>> {
        let groups = config_content["outbound_groups"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|group| GuiPolicyGroup {
                name: group["tag"].as_str().unwrap_or_default().to_string(),
                kind: group["type"].as_str().unwrap_or("selector").to_string(),
                selected: None,
                outbounds: group["outbounds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|tag| GuiPolicyMember {
                        tag: tag.to_string(),
                        kind: None,
                        selected: false,
                        alive: None,
                        delay_ms: None,
                        last_checked_unix_ms: None,
                        last_error: None,
                        failure_kind: None,
                    })
                    .collect(),
                available: true,
                reason: None,
            })
            .collect();
        Ok(groups)
    }

    fn outbound_kind_map(&self, config_content: &Value) -> HashMap<String, String> {
        config_content["outbounds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                Some((
                    row["tag"].as_str()?.to_string(),
                    row.pointer("/protocol/type")
                        .and_then(Value::as_str)
                        .unwrap_or("http-lite")
                        .to_string(),
                ))
            })
            .collect()
    }
}

fn sample_profile(id: &str, content: Value) -> ProxyConfig {
    ProxyConfig {
        id: id.to_string(),
        name: format!("Profile {id}"),
        position: 0,
        content: Some(content),
        subscription: None,
        selections: std::collections::BTreeMap::new(),
        rule_sets: Vec::new(),
        endpoint_preferences: std::collections::BTreeMap::new(),
        dns_preference: Default::default(),
        proxy_mode: None,
        content_redacted: None,
        managed_source: None,
        revision: 1,
        created_at_unix_ms: 1,
        updated_at_unix_ms: 1,
        capabilities: Default::default(),
    }
}

fn minimal_valid_profile_content() -> Value {
    json!({
        "inbounds": [{
            "tag": "mixed-in",
            "listen": { "address": "127.0.0.1", "port": 18080 },
            "protocol": { "type": "mixed" }
        }],
        "outbounds": [
            { "tag": "direct", "protocol": { "type": "direct" } },
            { "tag": "HK-01", "protocol": { "type": "http", "server": "127.0.0.1", "port": 18081 } },
            { "tag": "JP-02", "protocol": { "type": "http", "server": "127.0.0.1", "port": 18082 } }
        ],
        "outbound_groups": [{
            "tag": "Proxy",
            "type": "selector",
            "outbounds": ["HK-01", "JP-02"]
        }],
        "route": {
            "final": { "type": "route", "outbound": "Proxy" }
        }
    })
}

#[tokio::test]
async fn second_http_kernel_dispatches_business_services_and_rejects_unsupported_without_zero_fallback(
) {
    let server = LoopbackHttpServer::start();
    let mut app = AppConfig::default();
    app.core.kernel = "http-lite".to_string();
    app.active_proxy_config_id = Some("p1".to_string());

    let state = AppState::new(app.clone());
    state.register_kernel(Arc::new(LoopbackHttpKernelAdapter::new(
        server.base_url.clone(),
    )));
    let mut profile = sample_profile("p1", minimal_valid_profile_content());
    state
        .db()
        .upsert_proxy_config(&mut profile, None, true)
        .unwrap();
    state.db().save_app_config(&app).unwrap();
    state.sync_memory_from_db().unwrap();

    // 1. Descriptor, launch args, and core_overview route to http-lite over real HTTP.
    let descriptor = state.active_kernel_descriptor().unwrap();
    assert_eq!(descriptor.id, "http-lite");
    assert_eq!(
        descriptor.control_transport,
        KernelControlTransport::HttpApi
    );
    assert!(!descriptor.official);
    assert!(!descriptor.capabilities.raw_ipc);
    assert!(!descriptor.capabilities.tun_management);

    let cfg_snap = crate::services::core_config::snapshot_for_state(&state).unwrap();
    assert_eq!(cfg_snap.kernel, "http-lite");
    assert!(cfg_snap.launch_args.iter().any(|arg| arg == "-f"));
    assert!(!cfg_snap
        .launch_args
        .iter()
        .any(|arg| arg == "--parent-lifetime-stdin"));

    let adapter = state.active_kernel().unwrap();
    let overview = core_overview_for(adapter.as_ref(), true, CoreIpcOptions::default()).await;
    assert!(overview.available);
    assert_eq!(
        overview
            .health
            .as_ref()
            .and_then(|h| h.engine_version.as_deref()),
        Some("1.19.0-http-lite")
    );

    // 2. Policy selection, policy_screen, and node_screen all work against http-lite without Zero IPC!
    let sel = adapter
        .select_policy("Proxy".into(), "JP-02".into(), CoreIpcOptions::default())
        .await
        .unwrap();
    assert!(sel.accepted);
    assert_eq!(sel.selected.as_deref(), Some("JP-02"));

    let policy_groups = crate::services::policy_screen::snapshot(&state)
        .await
        .unwrap();
    assert_eq!(policy_groups.len(), 1);
    assert_eq!(policy_groups[0].selected.as_deref(), Some("JP-02"));

    let node_screen = crate::services::node_screen::snapshot(&state, Some("multi-kernel-test"))
        .await
        .unwrap();
    assert_eq!(node_screen.groups.len(), 1);
    assert_eq!(node_screen.groups[0].selected.as_deref(), Some("JP-02"));
    assert_eq!(node_screen.nodes.len(), 2);

    let conns = adapter
        .connections(None, CoreIpcOptions::default())
        .await
        .unwrap();
    assert_eq!(conns.total, Some(1));
    assert_eq!(conns.items[0].outbound_tag.as_deref(), Some("JP-02"));

    // 3. Unsupported capabilities explicitly return code == "unsupported" and NEVER hit Zero.
    let before_unsupported = server.request_count();
    assert!(before_unsupported >= 4);

    let err_tun = adapter
        .tun_runtime_status(CoreIpcOptions::default())
        .await
        .unwrap_err();
    assert_eq!(err_tun.code, "unsupported");

    let err_recent = adapter
        .recent_connections(None, CoreIpcOptions::default())
        .await
        .unwrap_err();
    assert_eq!(err_recent.code, "unsupported");

    let err_close = adapter
        .close_connection("http-flow-1".into(), CoreIpcOptions::default())
        .await
        .unwrap_err();
    assert_eq!(err_close.code, "unsupported");

    #[cfg(feature = "tool-route")]
    {
        let err_trace = adapter
            .trace_route(
                "example.com".into(),
                443,
                None,
                None,
                None,
                CoreIpcOptions::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(err_trace.code, "unsupported");
    }

    #[cfg(feature = "tool-dns")]
    {
        let err_dns = adapter
            .dns_lookup("example.com".into(), CoreIpcOptions::default())
            .await
            .unwrap_err();
        assert_eq!(err_dns.code, "unsupported");
        let err_fakeip = adapter
            .clear_fake_ip(None, None, CoreIpcOptions::default())
            .await
            .unwrap_err();
        assert_eq!(err_fakeip.code, "unsupported");
    }

    // Optional telemetry without kernel support returns Ok(None) cleanly.
    assert!(adapter
        .device_load(CoreIpcOptions::default())
        .await
        .unwrap()
        .is_none());
    // Unsupported calls never issued stray HTTP or Zero requests.
    assert_eq!(server.request_count(), before_unsupported);
}

#[tokio::test]
async fn non_zero_runtime_apply_preserves_working_state_on_rejection_and_respects_no_hot_reload() {
    let server = LoopbackHttpServer::start();
    let mut app = AppConfig::default();
    app.core.kernel = "http-lite".to_string();
    app.active_proxy_config_id = Some("p1".to_string());

    let state = AppState::new(app.clone());
    state.register_kernel(Arc::new(LoopbackHttpKernelAdapter::new(
        server.base_url.clone(),
    )));
    state.register_kernel(Arc::new(LoopbackHttpKernelAdapter::without_hot_reload(
        server.base_url.clone(),
    )));
    let mut profile = sample_profile("p1", minimal_valid_profile_content());
    state
        .db()
        .upsert_proxy_config(&mut profile, None, true)
        .unwrap();
    state.db().save_app_config(&app).unwrap();
    state.sync_memory_from_db().unwrap();

    // Valid non-Zero native config format applies over http-lite REST PUT /configs
    // without being forced through Zero's JSON composer or BoundControl IPC.
    let mut native_profile = sample_profile(
        "p-native",
        json!({
            "mode": "rule",
            "proxies": [{ "name": "HK-01", "type": "ss" }],
            "proxy-groups": [{ "name": "Proxy", "type": "select", "proxies": ["HK-01"] }],
            "rules": ["MATCH,Proxy"]
        }),
    );
    state
        .db()
        .upsert_proxy_config(&mut native_profile, None, true)
        .unwrap();
    state.sync_memory_from_db().unwrap();
    let native_outcome = runtime_apply::submit_active_for_test(&state, ApplyTrigger::ConfigEdited)
        .await
        .unwrap();
    assert_eq!(native_outcome.status, ApplyStatus::Succeeded);
    assert_eq!(
        server.active_config().unwrap()["proxy-groups"][0]["name"],
        "Proxy"
    );

    // Switch back to p1 and confirm regular profile also applies over HTTP.
    state
        .db()
        .commit_selection(Some("p-native"), "p1", 1, None)
        .unwrap();
    state.sync_memory_from_db().unwrap();
    let ok_outcome = runtime_apply::submit_active_for_test(&state, ApplyTrigger::ConfigEdited)
        .await
        .unwrap();
    assert_eq!(ok_outcome.status, ApplyStatus::Succeeded);
    assert_eq!(
        ok_outcome.core_instance_id.as_deref(),
        Some("http-lite-inst-1")
    );
    let saved_on_server = server
        .active_config()
        .expect("server accepted valid config");

    // Incompatible candidate rejected by http-lite validation must NOT overwrite running state.
    let mut rejected_content = minimal_valid_profile_content();
    rejected_content["reject_me"] = json!(true);
    let mut bad_profile = sample_profile("p-bad", rejected_content);
    bad_profile.revision = 2;
    state
        .db()
        .upsert_proxy_config(&mut bad_profile, None, true)
        .unwrap();
    state.sync_memory_from_db().unwrap();

    let rejected_outcome =
        runtime_apply::submit_active_for_test(&state, ApplyTrigger::SwitchConfig)
            .await
            .unwrap();
    assert_eq!(rejected_outcome.status, ApplyStatus::Failed);
    assert!(rejected_outcome
        .message
        .as_deref()
        .unwrap_or("")
        .contains("http-lite rejected"));
    assert_eq!(server.active_config(), Some(saved_on_server));

    // Kernel without config_hot_reload refuses apply cleanly with unsupported.
    state
        .db()
        .commit_selection(Some("p-bad"), "p1", 1, None)
        .unwrap();
    state.sync_memory_from_db().unwrap();
    let mut cli_app = state.get_app_config().unwrap();
    cli_app.core.kernel = "cli-only".to_string();
    state.db().save_app_config(&cli_app).unwrap();
    state.sync_memory_from_db().unwrap();

    let unsupported_outcome =
        runtime_apply::submit_active_for_test(&state, ApplyTrigger::ConfigEdited)
            .await
            .unwrap();
    assert_eq!(unsupported_outcome.status, ApplyStatus::Failed);
    assert!(unsupported_outcome
        .message
        .as_deref()
        .unwrap_or("")
        .contains("热重载"));
}

#[test]
fn registry_fails_closed_for_unknown_kernel_and_kernel_switch_clears_stale_caches() {
    let registry = KernelRegistry::with_builtin_defaults();
    assert!(registry.resolve("").is_ok());
    assert!(registry.resolve(DEFAULT_KERNEL_ID).is_ok());
    assert!(registry.resolve("ZERO").is_ok());

    let err = match registry.resolve("unregistered-mihomo") {
        Ok(_) => panic!("unknown kernel ID must fail closed instead of falling back to Zero"),
        Err(error) => error,
    };
    assert_eq!(err.code, "unsupported");
    assert!(err.message.contains("unregistered-mihomo"));

    // Switching kernels clears feature cache, traffic baseline, and last_applied snapshot.
    let state = AppState::default();
    *state.kernel_features_cache().lock().unwrap() = Some(KernelFeaturesCache {
        kernel_id: "zero".to_string(),
        features: vec!["tun".to_string(), "flow_snapshot".to_string()],
        cached_at_unix_ms: 999_999,
    });
    *state.traffic_sample().lock().unwrap() = Some(TrafficSample::new(
        "zero",
        GuiTrafficStats {
            bytes_up: 9999,
            bytes_down: 8888,
            ..GuiTrafficStats::default()
        },
        1000,
    ));

    let mut next_app = state.get_app_config().unwrap();
    next_app.core.kernel = "http-lite".to_string();
    state.db().save_app_config(&next_app).unwrap();
    state.sync_memory_from_db().unwrap();

    assert!(state.kernel_features_cache().lock().unwrap().is_none());
    assert!(state.traffic_sample().lock().unwrap().is_none());
    assert!(state.last_applied.lock().unwrap().is_none());

    // Capability state classifier strictly distinguishes unsupported vs disabled vs unavailable.
    assert_eq!(
        KernelCapabilityState::evaluate(false, true, Some(true)),
        KernelCapabilityState::Unsupported
    );
    assert_eq!(
        KernelCapabilityState::evaluate(true, false, Some(true)),
        KernelCapabilityState::TemporarilyUnavailable
    );
    assert_eq!(
        KernelCapabilityState::evaluate(true, true, Some(false)),
        KernelCapabilityState::Disabled
    );
    assert_eq!(
        KernelCapabilityState::evaluate(true, true, None),
        KernelCapabilityState::Unknown
    );
    assert_eq!(
        KernelCapabilityState::evaluate(true, true, Some(true)),
        KernelCapabilityState::Available
    );
}

#[test]
fn capability_surface_and_actions_reflect_second_kernel_descriptor() {
    let adapter = LoopbackHttpKernelAdapter::new("http://127.0.0.1:1".to_string());
    let descriptor = adapter.descriptor();
    let features = vec![
        "query".to_string(),
        "policy_select".to_string(),
        "active_flows".to_string(),
    ];

    let actions =
        crate::services::capability::action_items_for_kernel(true, &features, Some(&descriptor));
    let by_action = |key: &str| {
        actions
            .iter()
            .find(|a| a.key == key)
            .unwrap_or_else(|| panic!("missing action item {key}"))
    };

    assert!(by_action("policies.select").operable);
    assert!(by_action("core.stats").operable);
    assert!(by_action("core.connections.list").operable);
    assert!(!by_action("core.policy.probe").operable);
    assert!(!by_action("tun.status").operable);
    assert!(!by_action("core.ipc.query").operable);
    assert!(!by_action("core.flow.close").operable);
    assert!(by_action("tun.status")
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("http-lite"));

    let surfaces = crate::services::capability::feature_surface_items_for_kernel(
        true,
        &features,
        Some(&descriptor),
    );
    let by_key = |key: &str| {
        surfaces
            .iter()
            .find(|s| s.key == key)
            .unwrap_or_else(|| panic!("missing surface item {key}"))
    };

    assert!(by_key("traffic").operable);
    assert!(by_key("policySelection").operable);
    assert!(by_key("connections").operable);
    assert!(!by_key("tun").operable);
    assert!(!by_key("dns").operable);
    assert!(!by_key("rawIpc").operable);
    assert!(!by_key("diagnostics").operable);
}

#[tokio::test]
async fn second_http_kernel_lifecycle_readiness_watchdog_and_no_zero_discovery() {
    let server = LoopbackHttpServer::start();
    let mut app = AppConfig::default();
    app.core.kernel = "http-lite".to_string();
    app.core.executable_path = None;

    let state = AppState::new(app.clone());
    state.register_kernel(Arc::new(LoopbackHttpKernelAdapter::new(
        server.base_url.clone(),
    )));
    state.db().save_app_config(&app).unwrap();
    state.sync_memory_from_db().unwrap();

    let adapter = state.active_kernel().unwrap();
    assert!(!adapter.requires_stdin_lifetime_pipe());
    assert!(adapter.default_executable_names().is_empty());

    // Readiness and watchdog probes run over real loopback HTTP instead of Zero IPC.
    adapter
        .probe_managed_readiness(4242, CoreIpcOptions::default())
        .await
        .expect("http-lite readiness probe should pass over HTTP");
    adapter
        .probe_watchdog_liveness(CoreIpcOptions::default())
        .await
        .expect("http-lite watchdog liveness should pass over HTTP");
    assert!(server.request_count() >= 2);

    // Non-Zero kernel must NOT silently discover zero.exe or materialize zero-temp-stub.json.
    let resolved_exec =
        crate::services::core_config::resolve_executable_path_for_state(&state).unwrap();
    assert!(
        resolved_exec.is_none(),
        "non-Zero kernel without explicit executable_path must not silently discover Zero"
    );
    let bootstrap = crate::services::core_config::prepare_bootstrap(&state).unwrap();
    assert!(bootstrap.is_none());

    // Native TUN check degrades cleanly without touching Zero IPC.
    let tun_enabled = crate::capture::tun::app_tun_runtime_enabled(&state)
        .await
        .unwrap();
    assert!(!tun_enabled);
}

#[test]
fn kernel_manager_guards_managed_download_and_scopes_interrupted_upgrade_by_kernel() {
    let mut app = AppConfig::default();
    app.core.kernel = "http-lite".to_string();
    let state = AppState::new(app.clone());
    state.register_kernel(Arc::new(LoopbackHttpKernelAdapter::new(
        "http://127.0.0.1:1".to_string(),
    )));
    state.db().save_app_config(&app).unwrap();
    state.sync_memory_from_db().unwrap();

    // Managed Zero GitHub download/list must fail closed with unsupported for http-lite.
    let expected_name = state.active_kernel_descriptor().unwrap().display_name;
    let err =
        crate::commands::kernel_version::require_managed_download_support(&state).unwrap_err();
    assert_eq!(err.code, "unsupported");
    assert!(err.message.contains(&expected_name));

    // Local binary switch remains allowed for http-lite without Zero's --parent-lifetime-stdin.
    let desc = crate::commands::kernel_version::require_local_switch_support(&state).unwrap();
    assert_eq!(desc.id, "http-lite");

    let dir = tempfile::tempdir().unwrap();
    let dummy_bin = dir.path().join("http-lite-bin");
    std::fs::write(&dummy_bin, b"dummy").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dummy_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (resolved, version) = crate::services::kernel_manager::validate_generic_local_executable(
        dummy_bin.to_str().unwrap(),
    )
    .unwrap();
    assert!(resolved.ends_with("http-lite-bin"));
    assert!(!version.is_empty());

    // A pending Zero rollback receipt blocks Zero startup but does not block http-lite.
    let rollback_root = dir.path().join("kernel-rollback");
    let pending_dir = rollback_root.join("upgrade-test-zero");
    std::fs::create_dir_all(&pending_dir).unwrap();
    std::fs::write(
        pending_dir.join("receipt.json"),
        serde_json::to_vec(&json!({
            "kernel_id": "zero",
            "target": dir.path(),
            "state": "pending",
            "owner_pid": 999999,
            "entries": []
        }))
        .unwrap(),
    )
    .unwrap();

    let zero_block =
        crate::services::kernel_manager::transaction::ensure_no_interrupted_upgrade_for(
            &rollback_root,
            Some("zero"),
        )
        .unwrap_err();
    assert_eq!(zero_block.code, "kernel_upgrade_recovery_required");
    crate::services::kernel_manager::transaction::ensure_no_interrupted_upgrade_for(
        &rollback_root,
        Some("http-lite"),
    )
    .expect("pending Zero upgrade must not block unrelated kernel");
}

#[test]
fn unknown_kernel_fails_closed_across_capability_surface_and_app_config_replace_clears_caches() {
    let mut app = AppConfig::default();
    app.core.kernel = "unregistered-singbox".to_string();
    let state = AppState::new(app.clone());
    state.db().save_app_config(&app).unwrap();
    state.sync_memory_from_db().unwrap();

    // Snapshot warns about unknown kernel and never falls back to Zero launch args or binary.
    let snap = crate::services::core_config::snapshot_for_state(&state).unwrap();
    assert!(snap.launch_args.is_empty());
    assert!(snap.executable_path.is_none());
    assert!(snap
        .warnings
        .iter()
        .any(|w| w.contains("unregistered-singbox")));

    // Unregistered descriptor fails closed for all kernel-backed capabilities.
    let unregistered = crate::kernel::KernelDescriptor::unregistered("unregistered-singbox");
    let actions = crate::services::capability::action_items_for_kernel(
        true,
        &["query".to_string(), "flow_snapshot".to_string()],
        Some(&unregistered),
    );
    assert!(
        !actions
            .iter()
            .find(|a| a.key == "policies.select")
            .unwrap()
            .operable
    );
    assert!(
        !actions
            .iter()
            .find(|a| a.key == "core.ipc.query")
            .unwrap()
            .operable
    );
    assert!(
        !actions
            .iter()
            .find(|a| a.key == "tun.status")
            .unwrap()
            .operable
    );

    let surfaces = crate::services::capability::feature_surface_items_for_kernel(
        true,
        &["query".to_string(), "flow_snapshot".to_string()],
        Some(&unregistered),
    );
    assert!(
        !surfaces
            .iter()
            .find(|s| s.key == "traffic")
            .unwrap()
            .operable
    );
    assert!(!surfaces.iter().find(|s| s.key == "tun").unwrap().operable);
    assert!(
        !surfaces
            .iter()
            .find(|s| s.key == "rawIpc")
            .unwrap()
            .operable
    );

    // Switching kernels via `app_config::replace` must also clear caches and rotate scope.
    *state.kernel_features_cache().lock().unwrap() = Some(KernelFeaturesCache {
        kernel_id: "unregistered-singbox".to_string(),
        features: vec!["stale".to_string()],
        cached_at_unix_ms: 123_456,
    });
    let before_generation = state.client_core_snapshot().scope_generation.0;
    let mut next_app = state.get_app_config().unwrap();
    next_app.core.kernel = "zero".to_string();
    crate::services::app_config::replace(&state, next_app).unwrap();

    assert!(state.kernel_features_cache().lock().unwrap().is_none());
    assert!(state.traffic_sample().lock().unwrap().is_none());
    assert!(state.last_applied.lock().unwrap().is_none());
    assert!(state.client_core_snapshot().scope_generation.0 > before_generation);
}

#[tokio::test]
async fn degraded_kernel_keeps_overview_available_and_watchdog_alive() {
    struct DegradedTestAdapter;

    impl KernelAdapter for DegradedTestAdapter {
        fn descriptor(&self) -> KernelDescriptor {
            KernelDescriptor {
                id: "degraded-test".to_string(),
                display_name: "Degraded Test".to_string(),
                official: false,
                control_transport: KernelControlTransport::HttpApi,
                config_format: "json".to_string(),
                capabilities: KernelStaticCapabilities::default(),
                artifact_policy: KernelArtifactPolicy::default(),
            }
        }

        fn health<'a>(&'a self, _options: CoreIpcOptions) -> KernelFuture<'a, GuiCoreHealth> {
            Box::pin(async {
                Ok(GuiCoreHealth {
                    process_alive: Some(true),
                    healthy: false,
                    health_status: Some("degraded".to_string()),
                    forwarding_ready: Some(false),
                    isolated_components: 1,
                    isolated_inbounds: 2,
                    pending_cleanup: true,
                    ..Default::default()
                })
            })
        }

        fn capabilities<'a>(
            &'a self,
            _options: CoreIpcOptions,
        ) -> KernelFuture<'a, GuiZeroCapabilities> {
            Box::pin(async {
                Ok(GuiZeroCapabilities {
                    available: true,
                    ..GuiZeroCapabilities::default()
                })
            })
        }
    }

    let adapter = DegradedTestAdapter;
    let overview = core_overview_for(&adapter, true, CoreIpcOptions::default()).await;
    assert!(
        overview.available,
        "reachable degraded kernel must report available=true"
    );
    let health = overview.health.expect("health preserved");
    assert!(!health.healthy);
    assert_eq!(health.isolated_components, 1);
    assert_eq!(health.isolated_inbounds, 2);
    assert!(health.pending_cleanup);

    // Default watchdog liveness must not kill a responsive degraded kernel.
    adapter
        .probe_watchdog_liveness(CoreIpcOptions::default())
        .await
        .expect("degraded-but-responsive kernel passes watchdog liveness");
}
