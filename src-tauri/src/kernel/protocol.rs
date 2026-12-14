//! IPC protocol client for JSON-line frame communication.
//!
//! Provides the four frame types (`ping`, `query`, `command`, `subscribe`)
//! with automatic request-id assignment and response-id validation.
//!
//! This module is kernel-agnostic — it only knows about the JSON-line
//! protocol envelope. Kernel-specific query/command methods live in
//! their respective adapter modules (e.g. `kernel::zero`).

use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::config::{DEFAULT_IPC_TIMEOUT_MS, MAX_IPC_TIMEOUT_MS};
use crate::errors::{AppError, AppResult};
use crate::kernel::{connection, transport};
use crate::models::core::{response_id, CoreCallResult, CoreEndpoint, CoreIpcOptions};
use crate::models::debug::{capture_payload, push_debug_frame, DebugFrame, DebugTelemetry};

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

// ── Public API ──────────────────────────────────────────────────────

/// Resolve the default IPC endpoint from options or platform default.
pub fn endpoint_from_options(options: Option<&CoreIpcOptions>) -> AppResult<CoreEndpoint> {
    #[cfg(target_os = "android")]
    {
        let _ = options;
        return transport::default_endpoint("zero");
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(socket) = options.and_then(|options| options.socket.as_deref()) {
            let socket = socket.trim();
            if !socket.is_empty() {
                return Ok(CoreEndpoint {
                    transport: transport::transport_name(),
                    path: socket.to_string(),
                });
            }
        }

        transport::default_endpoint("zero")
    }
}

/// Resolve timeout from options, falling back to the application default.
pub fn timeout_from_options(options: Option<&CoreIpcOptions>) -> AppResult<Duration> {
    let timeout_ms = options
        .and_then(|options| options.timeout_ms)
        .unwrap_or(DEFAULT_IPC_TIMEOUT_MS);

    if timeout_ms == 0 || timeout_ms > MAX_IPC_TIMEOUT_MS {
        return Err(AppError {
            code: "invalid_argument",
            message: format!("timeoutMs must be between 1 and {MAX_IPC_TIMEOUT_MS}"),
            details: Some(json!({ "timeoutMs": timeout_ms })),
        });
    }

    Ok(Duration::from_millis(timeout_ms))
}

pub(crate) fn response_timeout_from_options(
    options: Option<&CoreIpcOptions>,
    minimum: Option<Duration>,
) -> AppResult<Duration> {
    Ok(timeout_from_options(options)?.max(minimum.unwrap_or_default()))
}

/// Send a bare `ping` frame.
pub async fn ping(options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    request_single_shot(json!({ "type": "ping" }), options).await
}

/// Send a `query` frame with the given request payload.
pub async fn query(
    query_request: Value,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    request(
        json!({ "type": "query", "request": query_request }),
        options,
    )
    .await
}

/// Send a `command` frame with the given method and params.
pub async fn command(
    method: String,
    params: Option<Value>,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    command_with_response_timeout(method, params, options, None).await
}

/// Adapters may give slow mutations more time without extending transport
/// connection/subscribe deadlines or the deadlines of unrelated queries.
pub(crate) async fn command_with_response_timeout(
    method: String,
    params: Option<Value>,
    options: Option<CoreIpcOptions>,
    minimum_response_timeout: Option<Duration>,
) -> AppResult<CoreCallResult> {
    if method.trim().is_empty() {
        return Err(AppError::invalid_argument(
            "command method must not be empty",
        ));
    }

    let params = params.unwrap_or_else(|| Value::Object(Map::new()));
    if !params.is_object() {
        return Err(AppError::invalid_argument(
            "command params must be a JSON object",
        ));
    }

    request_with_response_timeout(
        json!({
            "type": "command",
            "method": method,
            "params": params,
        }),
        options,
        minimum_response_timeout,
    )
    .await
}

/// Send a raw IPC frame and return the response.
pub async fn request(frame: Value, options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    request_with_response_timeout(frame, options, None).await
}

/// Query-only embeddings can refuse subscription while retaining IPC requests.
/// Callers decide whether replay is safe; this function itself never retries.
pub(crate) async fn request_single_shot(
    frame: Value,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    #[cfg(target_os = "android")]
    {
        let _ = options;
        let (frame, _id) = ensure_request_id(frame)?;
        return crate::mobile_host::android_vpn::dispatch_ipc_frame(frame).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let endpoint = endpoint_from_options(options.as_ref())?;
        let timeout = timeout_from_options(options.as_ref())?;
        request_single_shot_bound(frame, endpoint, timeout).await
    }
}

#[cfg(not(target_os = "android"))]
pub(crate) async fn request_single_shot_bound(
    frame: Value,
    endpoint: CoreEndpoint,
    timeout: Duration,
) -> AppResult<CoreCallResult> {
    let (frame, id) = ensure_request_id(frame)?;
    let bytes = transport::serialize_frame(&frame)?;
    let target = endpoint.clone();
    let response = tauri::async_runtime::spawn_blocking(move || {
        transport::send_json_line_request(target, bytes, timeout)
    })
    .await
    .map_err(|error| AppError::internal(format!("IPC request worker failed: {error}")))?;
    let response =
        response.and_then(|value| validate_response_id(&value, id.as_ref()).map(|_| value));
    Ok(CoreCallResult::from_core_result(endpoint, id, response))
}

async fn request_with_response_timeout(
    frame: Value,
    options: Option<CoreIpcOptions>,
    minimum_response_timeout: Option<Duration>,
) -> AppResult<CoreCallResult> {
    #[cfg(target_os = "android")]
    {
        let _ = (options, minimum_response_timeout);
        let (frame, _id) = ensure_request_id(frame)?;
        return crate::mobile_host::android_vpn::dispatch_ipc_frame(frame).await;
    }
    #[cfg(not(target_os = "android"))]
    {
        let endpoint = endpoint_from_options(options.as_ref())?;
        let timeout = timeout_from_options(options.as_ref())?;
        let response_timeout =
            response_timeout_from_options(options.as_ref(), minimum_response_timeout)?;
        request_bound(frame, endpoint, timeout, response_timeout, None).await
    }
}

/// Query the exact connection that supplies an observation subscription.
/// Never silently reconnect between a baseline query and its buffered events.
pub(crate) async fn request_on_connection(
    frame: Value,
    binding: &znet_engine_client::Binding,
    connection: connection::MultiplexedConnection,
) -> AppResult<CoreCallResult> {
    request_bound(
        frame,
        binding.endpoint.clone(),
        binding.timeout,
        binding.timeout,
        Some(connection),
    )
    .await
}

async fn request_bound(
    frame: Value,
    endpoint: CoreEndpoint,
    timeout: Duration,
    response_timeout: Duration,
    bound: Option<connection::MultiplexedConnection>,
) -> AppResult<CoreCallResult> {
    let (frame_value, request_id) = ensure_request_id(frame)?;
    let frame_type = frame_type_for_debug(&frame_value);
    // Capture outgoing frame
    push_debug_frame(DebugFrame {
        id: 0,
        at_ms: crate::services::common::now_unix_ms(),
        direction: "tx".to_string(),
        frame_type: frame_type.clone(),
        payload: capture_payload(&frame_value),
        telemetry: None,
        elapsed_ms: None,
        error: None,
    });

    let frame_bytes = transport::serialize_frame(&frame_value)?;
    let request_id_str = request_id
        .as_ref()
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .ok_or_else(|| AppError::invalid_argument("IPC request frame must carry a string id"))?;

    // Acquire the shared multiplexed connection (blocking connect when cold,
    // cheap lock + clone on the hot path). The connection is kept alive by
    // the kernel because its first frame was `subscribe`.
    let conn = match bound {
        Some(conn) => conn,
        None => {
            let connect_endpoint = endpoint.clone();
            tauri::async_runtime::spawn_blocking(move || {
                connection::get_or_connect(connect_endpoint, timeout)
            })
            .await
            .map_err(|error| AppError::internal(format!("IPC connect worker failed: {error}")))??
        }
    };

    // Send the request and await its response over the multiplexed connection.
    let t0 = std::time::Instant::now();
    let raw_response = conn
        .request(frame_bytes, request_id_str, response_timeout)
        .await;
    let elapsed = t0.elapsed().as_millis() as u64;

    // Verify the echoed request id matches (defends against response
    // mis-pairing). Consumes `raw_response` so there is no borrow conflict.
    let response: Result<Value, AppError> = match raw_response {
        Ok(value) => validate_response_id(&value, request_id.as_ref()).map(|_| value),
        Err(error) => Err(error),
    };

    // Capture response frame
    match &response {
        Ok(value) => {
            push_debug_frame(DebugFrame {
                id: 0,
                at_ms: crate::services::common::now_unix_ms(),
                direction: "rx".to_string(),
                frame_type,
                payload: capture_payload(value),
                telemetry: DebugTelemetry::from_query(&frame_value),
                elapsed_ms: Some(elapsed),
                error: None,
            });
        }
        Err(error) => {
            push_debug_frame(DebugFrame {
                id: 0,
                at_ms: crate::services::common::now_unix_ms(),
                direction: "rx".to_string(),
                frame_type,
                payload: json!({
                    "errorCode": error.code,
                    "requestId": request_id,
                    "endpoint": endpoint.path,
                }),
                telemetry: None,
                elapsed_ms: Some(elapsed),
                error: Some(error.message.clone()),
            });
        }
    }

    Ok(CoreCallResult::from_core_result(
        endpoint, request_id, response,
    ))
}

/// Extract the frame type for debug capture.
fn frame_type_for_debug(frame: &Value) -> String {
    frame
        .as_object()
        .and_then(|obj| obj.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string()
}

// ── Convenience queries ─────────────────────────────────────────────

/// Query kernel capabilities.
pub async fn get_capabilities(options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    query(json!({"capabilities": {}}), options).await
}

/// Query kernel health.
pub async fn get_health(options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    query(json!({"health": {}}), options).await
}

/// Query kernel config snapshot.
pub async fn get_config(options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    query(json!({"config": {}}), options).await
}

/// Query kernel runtime state.
pub async fn get_runtime(options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    query(json!({"runtime": {}}), options).await
}

/// Query kernel traffic stats.
pub async fn get_stats(options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    query(json!({"stats": {}}), options).await
}

/// Query all policy groups.
pub async fn get_policies(options: Option<CoreIpcOptions>) -> AppResult<CoreCallResult> {
    query(json!({"policies": {}}), options).await
}

/// Select a policy target.
pub async fn select_policy(
    policy_tag: String,
    target_tag: String,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    command(
        "policies.select".to_string(),
        Some(json!({
            "policy_tag": policy_tag,
            "target_tag": target_tag,
        })),
        options,
    )
    .await
}

/// Trigger a probe on a url_test policy group.
#[cfg(feature = "tool-node-probe")]
pub async fn probe_policy(
    policy_tag: String,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    command(
        "policies.probe".to_string(),
        Some(json!({ "policy_tag": policy_tag })),
        options,
    )
    .await
}

/// Probe a single target's reachability.
#[cfg(feature = "tool-node-probe")]
pub async fn probe_target(
    target_tag: String,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    command(
        "diagnostics.probe_target".to_string(),
        Some(json!({ "target_tag": target_tag })),
        options,
    )
    .await
}

/// Close an active flow.
pub async fn close_flow(
    flow_id: String,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    command(
        "flows.close".to_string(),
        Some(json!({ "flow_id": flow_id })),
        options,
    )
    .await
}

/// Validate a config without applying it.
pub async fn validate_config(
    config: Value,
    options: Option<CoreIpcOptions>,
) -> AppResult<CoreCallResult> {
    if !config.is_object() {
        return Err(AppError::invalid_argument("config must be a JSON object"));
    }

    command(
        "config.validate".to_string(),
        Some(json!({ "config": config })),
        options,
    )
    .await
}

// ── Internal helpers ────────────────────────────────────────────────

fn ensure_request_id(mut frame: Value) -> AppResult<(Value, Option<Value>)> {
    let object = frame
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("IPC frame must be a JSON object"))?;

    let id = object.get("id").cloned().unwrap_or_else(|| {
        let id = Value::String(next_request_id());
        object.insert("id".to_string(), id.clone());
        id
    });

    Ok((frame, Some(id)))
}

fn next_request_id() -> String {
    let sequence = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    format!("znet-sink-{sequence}")
}

fn validate_response_id(response: &Value, expected_id: Option<&Value>) -> AppResult<()> {
    let Some(expected_id) = expected_id else {
        return Ok(());
    };
    let actual_id = response_id(response).ok_or_else(|| AppError {
        code: "invalid_response",
        message: "core IPC response did not include request id".to_string(),
        details: Some(json!({
            "expectedId": expected_id,
            "response": response,
        })),
    })?;

    if &actual_id != expected_id {
        return Err(AppError {
            code: "invalid_response",
            message: "core IPC response id did not match request id".to_string(),
            details: Some(json!({
                "expectedId": expected_id,
                "actualId": actual_id,
                "response": response,
            })),
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ensure_request_id, validate_response_id};
    use serde_json::json;

    #[test]
    fn request_id_is_added_when_missing() {
        let (frame, request_id) = ensure_request_id(json!({ "type": "ping" })).unwrap();

        assert!(request_id.is_some());
        assert_eq!(frame.get("id"), request_id.as_ref());
    }

    #[test]
    fn caller_request_id_is_preserved() {
        let (frame, request_id) =
            ensure_request_id(json!({ "id": "caller-1", "type": "ping" })).unwrap();

        assert_eq!(request_id, Some(json!("caller-1")));
        assert_eq!(frame["id"], json!("caller-1"));
    }

    #[test]
    fn matching_response_id_is_accepted() {
        validate_response_id(
            &json!({ "id": "caller-1", "ok": true }),
            Some(&json!("caller-1")),
        )
        .unwrap();
    }

    #[test]
    fn missing_response_id_is_rejected() {
        let error =
            validate_response_id(&json!({ "ok": true }), Some(&json!("caller-1"))).unwrap_err();

        assert_eq!(error.code, "invalid_response");
    }

    #[test]
    fn mismatched_response_id_is_rejected() {
        let error = validate_response_id(
            &json!({ "id": "other", "ok": true }),
            Some(&json!("caller-1")),
        )
        .unwrap_err();

        assert_eq!(error.code, "invalid_response");
    }

    #[test]
    fn android_logical_endpoint_is_home_independent() {
        let endpoint = crate::kernel::transport::android_default_endpoint();
        assert_eq!(endpoint.transport, "android-jni");
        assert_eq!(endpoint.path, "android://znet-vpn-service");
    }
}
