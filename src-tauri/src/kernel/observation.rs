//! Platform bridge for the transport-independent observation client.
use serde_json::{json, Value};
#[cfg(not(target_os = "android"))]
use std::time::Duration;
use znet_engine_client::{
    Binding, FlowFilter, ObservationClient, ObservationError, QueryTransport,
};

use super::{
    connection::{self, MultiplexedConnection},
    protocol,
    zero::parsing,
};
use crate::errors::{AppError, AppResult};
use crate::models::gui_core::{
    GuiConnection, GuiConnectionList, GuiConnectionListOptions, GuiTrafficStats,
};

pub struct PinnedTransport {
    binding: Binding,
    connection: Option<MultiplexedConnection>,
}

impl QueryTransport for PinnedTransport {
    type Error = AppError;
    async fn query(&self, request: Value) -> AppResult<Value> {
        #[cfg(target_os = "android")]
        if self.connection.is_none() {
            let call = crate::mobile_host::android_vpn::dispatch_ipc_frame(
                json!({"type": "query", "request": request}),
            )
            .await?;
            return parsing::unwrap_call_result(call.response, call.error);
        }
        let connection = self
            .connection
            .clone()
            .ok_or_else(|| AppError::internal("missing pinned IPC connection"))?;
        let call = protocol::request_on_connection(
            json!({"type": "query", "request": request}),
            &self.binding,
            connection,
        )
        .await?;
        parsing::unwrap_call_result(call.response, call.error)
    }
}

struct ShortQueryTransport(#[cfg(not(target_os = "android"))] Binding);

impl QueryTransport for ShortQueryTransport {
    type Error = AppError;
    async fn query(&self, request: Value) -> AppResult<Value> {
        let frame = json!({"type": "query", "request": request});
        #[cfg(target_os = "android")]
        let call = protocol::request_single_shot(frame, None).await?;
        #[cfg(not(target_os = "android"))]
        let call = protocol::request_single_shot_bound(
            frame,
            self.0.endpoint.clone(),
            self.0.timeout,
        )
        .await?;
        parsing::unwrap_call_result(call.response, call.error)
    }
}

pub struct FlowObservation {
    client: ObservationClient<PinnedTransport>,
}

impl FlowObservation {
    pub async fn connect(binding: Binding) -> AppResult<Self> {
        #[cfg(target_os = "android")]
        {
            return Ok(Self {
                client: ObservationClient::new(PinnedTransport {
                    binding,
                    connection: None,
                }),
            });
        }
        #[cfg(not(target_os = "android"))]
        {
            let target = binding.clone();
            let connection = tauri::async_runtime::spawn_blocking(move || {
                connection::get_or_connect(target.endpoint, target.timeout)
            })
            .await
            .map_err(|e| AppError::internal(format!("observation connect failed: {e}")))??;
            Ok(Self::from_connection(binding, connection))
        }
    }

    pub fn from_connection(binding: Binding, connection: MultiplexedConnection) -> Self {
        Self {
            client: ObservationClient::new(PinnedTransport {
                binding,
                connection: Some(connection),
            }),
        }
    }

    pub async fn active(
        &self,
        options: Option<GuiConnectionListOptions>,
    ) -> AppResult<GuiConnectionList> {
        let filter = filter(options);
        let value = self.client.active(&filter).await.map_err(map_error)?;
        Ok(parsing::parse_connection_list(&value, filter.limit()))
    }

    pub async fn recent(
        &self,
        options: Option<GuiConnectionListOptions>,
    ) -> AppResult<GuiConnectionList> {
        let filter = filter(options);
        let value = self.client.recent(&filter).await.map_err(map_error)?;
        Ok(parsing::parse_connection_list(&value, filter.limit()))
    }

    pub async fn detail(&self, flow_id: &str) -> AppResult<GuiConnection> {
        let value = self.client.detail(flow_id).await.map_err(map_error)?;
        parsing::parse_connection(&value)
            .ok_or_else(|| AppError::invalid_argument("core returned invalid flow"))
    }

    pub async fn snapshot(&self) -> AppResult<Value> {
        let snapshot = self.client.snapshot().await.map_err(map_error)?;
        Ok(json!({
            "runtime": snapshot.runtime,
            "stats": snapshot.stats,
            "policies": snapshot.policies,
            "connections": parsing::parse_connection_list(&snapshot.connections, 500),
        }))
    }

    pub async fn traffic(&self) -> AppResult<(Value, GuiTrafficStats)> {
        let (runtime, stats) = self.client.traffic().await.map_err(map_error)?;
        Ok((runtime, validate_and_parse_traffic_stats(&stats)?))
    }
}

fn validate_and_parse_traffic_stats(stats: &Value) -> AppResult<GuiTrafficStats> {
    let target = stats.get("stats").unwrap_or(stats);
    for (snake, camel) in [
        ("bytes_up", "bytesUp"),
        ("bytes_down", "bytesDown"),
        ("active_sessions", "activeSessions"),
    ] {
        let present = target
            .get(snake)
            .or_else(|| target.get(camel))
            .and_then(Value::as_u64)
            .is_some();
        if !present {
            return Err(AppError::internal(
                "traffic query returned incomplete counters",
            ));
        }
    }
    Ok(parsing::parse_stats(target))
}

pub(crate) async fn traffic_once(binding: &Binding) -> AppResult<(Value, GuiTrafficStats)> {
    #[cfg(target_os = "android")]
    let transport = {
        let _ = binding;
        ShortQueryTransport()
    };
    #[cfg(not(target_os = "android"))]
    let transport = {
        let mut binding = binding.clone();
        binding.timeout = binding.timeout.min(Duration::from_millis(1_500));
        ShortQueryTransport(binding)
    };
    let client = ObservationClient::new(transport);
    let (runtime, stats) = client.traffic().await.map_err(map_error)?;
    Ok((runtime, validate_and_parse_traffic_stats(&stats)?))
}

fn filter(options: Option<GuiConnectionListOptions>) -> FlowFilter {
    options
        .map(|o| FlowFilter {
            limit: o.limit,
            inbound_tag: o.inbound_tag,
            principal_key: o.principal_key,
        })
        .unwrap_or_default()
}

fn map_error(error: ObservationError<AppError>) -> AppError {
    match error {
        ObservationError::Transport(error) => error,
        ObservationError::InvalidInput(message) => AppError::invalid_argument(message),
        ObservationError::InvalidResponse(message) => AppError::internal(message),
        ObservationError::RuntimeChanged => AppError::conflict(
            "observation",
            "runtime",
            "runtime changed while reading observation baseline",
        ),
    }
}
