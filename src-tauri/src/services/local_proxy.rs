use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::errors::{AppError, AppResult};

const LOCAL_PROXY_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const LOCAL_PROXY_WAIT_INTERVAL: Duration = Duration::from_millis(100);
const LOCAL_PROXY_CONNECT_TIMEOUT: Duration = Duration::from_millis(250);

/// Best-effort check that the local proxy port is free *before* the kernel
/// is spawned.
///
/// Tries to bind the port; if that fails, something is already listening
/// (another proxy, a stale process from a previous session, etc.) and the
/// kernel would fail to bind too. Surfacing the conflict here — instead of
/// letting the kernel spawn and die silently — avoids the cascade where a
/// crashed kernel triggers a destructive system-proxy wipe.
///
/// The listener is dropped immediately, so this only holds the port for an
/// instant; the kernel rebinds it right after.
pub(crate) fn check_port_available(host: &str, port: u16) -> AppResult<()> {
    let host = crate::services::system_proxy::strip_ipv6_brackets(host);
    match TcpListener::bind((host, port)) {
        Ok(_) => Ok(()),
        Err(error) => Err(AppError::invalid_argument(format!(
            "local proxy port {} is already in use; free it or change the local proxy port in settings (another proxy or a stale process may occupy it): {error}",
            crate::services::system_proxy::format_host_port(host, port)
        ))),
    }
}

pub(crate) fn wait_until_listening(host: &str, port: u16) -> AppResult<()> {
    let started = Instant::now();
    let mut last_error = None;

    while started.elapsed() < LOCAL_PROXY_WAIT_TIMEOUT {
        match probe(host, port) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                std::thread::sleep(LOCAL_PROXY_WAIT_INTERVAL);
            }
        }
    }

    Err(last_error.unwrap_or_else(|| {
        AppError::internal(format!(
            "local proxy is not listening on {}",
            crate::services::system_proxy::format_host_port(host, port)
        ))
    }))
}

fn probe(host: &str, port: u16) -> AppResult<()> {
    let host = crate::services::system_proxy::strip_ipv6_brackets(host);
    let mut addrs = (host, port)
        .to_socket_addrs()
        .map_err(|error| AppError::internal(format!("invalid local proxy endpoint: {error}")))?;
    let addr = addrs.next().ok_or_else(|| {
        AppError::internal(format!(
            "cannot resolve local proxy endpoint: {}",
            crate::services::system_proxy::format_host_port(host, port)
        ))
    })?;

    TcpStream::connect_timeout(&addr, LOCAL_PROXY_CONNECT_TIMEOUT)
        .map(|_| ())
        .map_err(|error| {
            AppError::internal(format!(
                "local proxy is not listening on {}: {error}",
                crate::services::system_proxy::format_host_port(host, port)
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracketed_ipv6_host_works_for_port_availability_and_probe() {
        let Ok(listener) = TcpListener::bind(("::1", 0)) else {
            return;
        };
        let port = listener.local_addr().unwrap().port();

        // Probing a listening IPv6 loopback endpoint succeeds even with brackets.
        probe("[::1]", port).unwrap();

        // Binding an occupied bracketed IPv6 endpoint reports conflict without double brackets.
        let err = check_port_available("[::1]", port).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(err.message.contains(&format!("[::1]:{port}")));
        assert!(!err.message.contains("[[::1]]"));

        // Ephemeral bind succeeds with bracketed IPv6 host.
        check_port_available("[::1]", 0).unwrap();
        drop(listener);
    }
}
