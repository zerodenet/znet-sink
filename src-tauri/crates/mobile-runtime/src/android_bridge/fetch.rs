//! A bounded, separately owned Android HTTP proxy for one fetch operation.
use super::{prepare_android_probe_config, runtime_error_code, sanitize_json_error};
use crate::{RuntimeConfig, RuntimeOwner, SocketProtector, StartOptions};
use serde::Serialize;
use serde_json::{json, Value};
use std::{io::Read, sync::Arc, time::Duration};
use tokio::sync::{oneshot, Mutex};

pub(crate) const FETCH_INBOUND_TAG: &str = "znet-android-fetch";

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Contains a credential by design. Never format or log this value as a config.
pub struct PreparedAndroidFetchConfig {
    config: RuntimeConfig,
    userinfo: String,
}

#[cfg(test)]
impl PreparedAndroidFetchConfig {
    pub(super) fn assert_diagnostic_limit(&self, expected: usize) {
        assert_eq!(self.config.runtime.effective_diagnostic_max_operations(), expected);
    }
}

/// Apply the offline probe's isolation policy, then install a single authenticated
/// ephemeral HTTP ingress. The host must pass its chosen leaf or policy group
/// in `route.final.outbound`; an absent route must not silently become Direct.
pub fn prepare_android_fetch_config(input: &str) -> Result<PreparedAndroidFetchConfig, String> {
    let value: Value = serde_json::from_str(input).map_err(|e| sanitize_json_error("parse", &e))?;
    let route = value
        .pointer("/route/final")
        .filter(|route| {
            route.get("type").and_then(Value::as_str) == Some("route")
                && route
                    .get("outbound")
                    .and_then(Value::as_str)
                    .is_some_and(|tag| !tag.trim().is_empty())
        })
        .ok_or("fetch_selected_outbound_required")?;
    let offline = prepare_android_probe_config(input)?;
    let mut config: Value = serde_json::from_str(&offline).map_err(|_| "fetch_config_invalid")?;

    // 47 independent six-bit draws: 144-bit user, 138-bit password. Use the
    // Android kernel CSPRNG and fail closed on entropy errors. URL-safe text
    // needs no escaping and cannot inject any HTTP header or JSON fragment.
    let mut random = [0u8; 47];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(&mut random))
        .map_err(|_| "fetch_entropy_unavailable")?;
    let mut userinfo = String::with_capacity(48);
    for (i, byte) in random.into_iter().enumerate() {
        if i == 24 {
            userinfo.push(':');
        }
        let c = ALPHABET[usize::from(byte & 63)];
        userinfo.push(match c {
            b'+' => '-',
            b'/' => '_',
            c => char::from(c),
        });
    }
    let token = base64_triplets(userinfo.as_bytes());
    config["inbounds"] = json!([{
        "tag": FETCH_INBOUND_TAG,
        "listen": { "address": "127.0.0.1", "port": 0 },
        "protocol": { "type": "http_basic", "basic_token": token },
        "udp": { "enabled": false },
    }]);
    config["route"]["final"] = json!({ "type": "route", "outbound": route["outbound"] });
    let config = RuntimeConfig::parse(&config.to_string()).map_err(|_| "fetch_config_invalid")?;
    Ok(PreparedAndroidFetchConfig { config, userinfo })
}

// The fixed-width username:password is exactly 48 bytes, so no padding or
// incomplete triplets are needed. Share this encoder with no other wire format.
fn base64_triplets(input: &[u8]) -> String {
    debug_assert_eq!(input.len(), 48);
    let mut token = String::with_capacity(64);
    for bytes in input.chunks_exact(3) {
        for index in [
            bytes[0] >> 2,
            (bytes[0] << 4 | bytes[1] >> 4) & 63,
            (bytes[1] << 2 | bytes[2] >> 6) & 63,
            bytes[2] & 63,
        ] {
            token.push(char::from(ALPHABET[usize::from(index)]));
        }
    }
    token
}

// No Debug: this response crosses the host-only JNI boundary and carries a secret.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchStartReceipt {
    pub ok: bool,
    pub instance: Option<String>,
    pub http_proxy_url: Option<String>,
    pub port: Option<u16>,
    pub error: Option<String>,
}
impl FetchStartReceipt {
    pub(crate) fn err(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            instance: None,
            http_proxy_url: None,
            port: None,
            error: Some(error.into()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchStopReceipt {
    pub ok: bool,
    pub stopped: bool,
    pub was_running: bool,
    pub instance: Option<String>,
    pub error: Option<String>,
}
impl FetchStopReceipt {
    pub(crate) fn err(
        instance: Option<String>,
        was_running: bool,
        error: impl Into<String>,
    ) -> Self {
        Self {
            ok: false,
            stopped: false,
            was_running,
            instance,
            error: Some(error.into()),
        }
    }
}

#[derive(Default)]
struct State {
    active: Option<Active>,
    last_stopped: Option<String>,
}

struct Active {
    instance: String,
    owner: RuntimeOwner,
    retired: oneshot::Sender<()>,
}

/// Separate single slot: never starts, stops or borrows the VPN or probe owner.
/// The gate stays held across native start and retirement, even if a JNI caller
/// times out. A failed close retains the same owner and blocks new sessions.
#[derive(Clone, Default)]
pub struct AndroidFetchSessions(Arc<Mutex<State>>);

impl AndroidFetchSessions {
    pub async fn start(
        &self,
        profile_id: String,
        config: String,
        protector: Arc<dyn SocketProtector>,
        ttl_seconds: i32,
    ) -> FetchStartReceipt {
        if profile_id.trim().is_empty() {
            return FetchStartReceipt::err("fetch_profile_required");
        }
        let Ok(mut state) = self.0.clone().try_lock_owned() else {
            return FetchStartReceipt::err("fetch_runtime_busy");
        };
        if state.active.is_some() {
            return FetchStartReceipt::err("fetch_runtime_busy");
        }
        let (reply, response) = oneshot::channel();
        let sessions = self.clone();
        tokio::spawn(async move {
            let prepared = match prepare_android_fetch_config(&config) {
                Ok(prepared) => prepared,
                Err(error) => {
                    let _ = reply.send(FetchStartReceipt::err(error));
                    return;
                }
            };
            let owner = match RuntimeOwner::start_with_options(
                prepared.config,
                StartOptions {
                    protector: Some(protector),
                    wait_ready: true,
                    strip_desktop_tun: true,
                    ..Default::default()
                },
            )
            .await
            {
                Ok(owner) => owner,
                Err(error) => {
                    let _ = reply.send(FetchStartReceipt::err(runtime_error_code(&error)));
                    return;
                }
            };
            let evidence = owner.evidence();
            let instance = evidence
                .identity
                .map(|id| id.core_instance_id)
                .unwrap_or_default();
            let port = owner.fetch_port();
            let (retired, retirement) = oneshot::channel();
            state.active = Some(Active {
                instance: instance.clone(),
                owner,
                retired,
            });
            let Some(port) = port.filter(|_| {
                !instance.is_empty()
                    && evidence.proxy_running
                    && evidence.protected_egress
                    && !evidence.external_tun_attached
            }) else {
                state.stop(None).await;
                let _ = reply.send(FetchStartReceipt::err("fetch_listener_unconfirmed"));
                return;
            };
            if reply
                .send(FetchStartReceipt {
                    ok: true,
                    instance: Some(instance.clone()),
                    port: Some(port),
                    error: None,
                    http_proxy_url: Some(format!("http://{}@127.0.0.1:{port}", prepared.userinfo)),
                })
                .is_err()
            {
                state.stop(Some(&instance)).await;
                return;
            }
            let expires = tokio::time::Instant::now()
                + Duration::from_secs(ttl_seconds.clamp(10, 120) as u64);
            drop(state);
            // An old timer cannot stop a later generation. A successful manual
            // stop wakes this task immediately rather than retaining an idle timer.
            tokio::select! { biased;
                _ = retirement => {},
                _ = tokio::time::sleep_until(expires) => { sessions.stop(instance).await; },
            }
        });
        response
            .await
            .unwrap_or_else(|_| FetchStartReceipt::err("fetch_start_unconfirmed"))
    }

    pub async fn stop(&self, instance: String) -> FetchStopReceipt {
        if instance.trim().is_empty() {
            return FetchStopReceipt::err(None, false, "fetch_instance_required");
        }
        let state = self.0.clone();
        // Keep the actual close continuation alive if a host times out.
        tokio::spawn(async move {
            let mut state = state.lock().await;
            state.stop(Some(&instance)).await
        })
        .await
        .unwrap_or_else(|_| FetchStopReceipt::err(None, true, "fetch_stop_unconfirmed"))
    }
}

impl State {
    async fn stop(&mut self, instance: Option<&str>) -> FetchStopReceipt {
        if let Some(active) = self.active.as_mut() {
            if instance.is_some_and(|id| id != active.instance) {
                return FetchStopReceipt::err(
                    instance.map(str::to_owned),
                    false,
                    "fetch_stale_instance",
                );
            }
            let id = active.instance.clone();
            if let Err(error) = active.owner.shutdown().await {
                return FetchStopReceipt::err(Some(id), true, runtime_error_code(&error));
            }
            let _ = self.active.take().expect("active owner").retired.send(());
            self.last_stopped = Some(id.clone());
            return FetchStopReceipt {
                ok: true,
                stopped: true,
                was_running: true,
                instance: Some(id),
                error: None,
            };
        }
        FetchStopReceipt {
            ok: true,
            stopped: true,
            was_running: false,
            instance: instance
                .map(str::to_owned)
                .or_else(|| self.last_stopped.clone()),
            error: None,
        }
    }
}
