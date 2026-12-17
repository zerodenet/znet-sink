use super::{exchange_diagnosed, Options, Request, Response, Route, TargetAddressPolicy};
use std::{fmt, io, time::Duration};
use znet_client_core::capability::{Error, Lease, Resource};

/// Safe classifications only: never expose URLs, credentials or response bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportFailure {
    Timeout,
    Connect,
    ConnectAt(ConnectStage),
    ResponseBody,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectStage {
    Refused,
    Unreachable,
    Tls,
    UnexpectedEof,
}

// Only refine an already classified connector failure. Resolver and connector
// messages are opaque; in particular, a generic I/O error is not DNS evidence.
pub(super) fn refine_connect(
    failure: TransportFailure,
    mut cause: &(dyn std::error::Error + 'static),
) -> TransportFailure {
    if failure != TransportFailure::Connect {
        return failure;
    }
    // An EOF can wrap a more specific cause. Only use it at a verified end
    // of the chain, never when traversal stops at the depth limit.
    let mut fallback = failure;
    for _ in 0..16 {
        if cause.is::<rustls::Error>() {
            return TransportFailure::ConnectAt(ConnectStage::Tls);
        }
        if let Some(error) = cause.downcast_ref::<io::Error>() {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                fallback = TransportFailure::ConnectAt(ConnectStage::UnexpectedEof);
            }
            // tokio-rustls wraps its typed error inside io::Error. source()
            // alone can skip this payload. Never infer TLS from InvalidData.
            if let Some(inner) = error.get_ref() {
                cause = inner;
                continue;
            }
            return match error.kind() {
                io::ErrorKind::ConnectionRefused => {
                    TransportFailure::ConnectAt(ConnectStage::Refused)
                }
                io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable => {
                    TransportFailure::ConnectAt(ConnectStage::Unreachable)
                }
                _ => fallback,
            };
        }
        let Some(next) = cause.source() else {
            return fallback;
        };
        cause = next;
    }
    failure
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestFailure {
    pub error: Error,
    pub transport: Option<TransportFailure>,
}

impl fmt::Display for RequestFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.transport {
            Some(TransportFailure::Timeout) => f.write_str("请求超时"),
            Some(TransportFailure::Connect | TransportFailure::ConnectAt(_)) => {
                f.write_str("建立连接失败（DNS、TCP 或 TLS 阶段）")
            }
            Some(TransportFailure::ResponseBody) => f.write_str("响应读取失败"),
            Some(TransportFailure::Other) => f.write_str("网络传输失败"),
            None => self.error.fmt(f),
        }
    }
}
impl std::error::Error for RequestFailure {}

pub(super) fn sending(error: &reqwest::Error) -> TransportFailure {
    if error.is_timeout() {
        TransportFailure::Timeout
    } else if error.is_connect() {
        TransportFailure::Connect
    } else if error.is_body() || error.is_decode() {
        TransportFailure::ResponseBody
    } else {
        TransportFailure::Other
    }
}

pub(super) fn reading(error: &io::Error) -> TransportFailure {
    if matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) || error
        .get_ref()
        .and_then(|source| source.downcast_ref::<reqwest::Error>())
        .is_some_and(reqwest::Error::is_timeout)
    {
        TransportFailure::Timeout
    } else {
        TransportFailure::ResponseBody
    }
}

/// Same admission, redirects and resource checks as `get`, with a per-attempt
/// timeout inside the lease deadline and an optional safe transport category.
pub fn get_with_diagnostics(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    timeout: Duration,
) -> Result<Resource<Response>, RequestFailure> {
    let mut transport = None;
    exchange_diagnosed(
        lease,
        &Request {
            method: "GET".into(),
            url: url.into(),
            headers: Default::default(),
            body: Vec::new(),
        },
        Options {
            batch: None,
            capability: "network.get",
            permission_scope: None,
            user_agent,
            max_bytes,
            response_headers,
            follow: true,
            route: Route::System,
            target_policy: TargetAddressPolicy::Any,
        },
        Some(timeout),
        &mut transport,
    )
    .map_err(|error| RequestFailure {
        error,
        // The lease's final delivery check can override a failed request with
        // revocation, cancellation or expiry. Keep that authoritative outcome.
        transport: if error == Error::Transport {
            transport
        } else {
            None
        },
    })
}

#[cfg(test)]
mod connect_stage_tests {
    use super::*;
    use io::ErrorKind;
    use TransportFailure::{Connect, ConnectAt};

    #[test]
    fn connect_stage_requires_typed_evidence() {
        for (kind, stage) in [
            (ErrorKind::ConnectionRefused, ConnectStage::Refused),
            (ErrorKind::NetworkUnreachable, ConnectStage::Unreachable),
            (ErrorKind::HostUnreachable, ConnectStage::Unreachable),
        ] {
            let cause = io::Error::other(io::Error::from(kind));
            assert_eq!(refine_connect(Connect, &cause), ConnectAt(stage));
        }
        let tls = rustls::Error::InvalidCertificate(rustls::CertificateError::Expired);
        let cause = io::Error::new(ErrorKind::InvalidData, tls);
        assert_eq!(
            refine_connect(Connect, &cause),
            ConnectAt(ConnectStage::Tls)
        );
        for prior in [
            TransportFailure::Timeout,
            TransportFailure::ResponseBody,
            TransportFailure::Other,
        ] {
            assert_eq!(refine_connect(prior, &cause), prior);
        }
    }

    #[test]
    fn connect_stage_eof_is_a_bounded_fallback_only() {
        let eof = |cause| io::Error::new(ErrorKind::UnexpectedEof, cause);
        let closed = io::Error::new(ErrorKind::UnexpectedEof, "PRIVATE");
        assert_eq!(
            refine_connect(Connect, &closed),
            ConnectAt(ConnectStage::UnexpectedEof)
        );
        assert_eq!(reading(&closed), TransportFailure::ResponseBody);
        for prior in [
            TransportFailure::Timeout,
            TransportFailure::ResponseBody,
            TransportFailure::Other,
        ] {
            assert_eq!(refine_connect(prior, &closed), prior);
        }
        for (kind, stage) in [
            (ErrorKind::ConnectionRefused, ConnectStage::Refused),
            (ErrorKind::HostUnreachable, ConnectStage::Unreachable),
        ] {
            assert_eq!(
                refine_connect(Connect, &eof(io::Error::from(kind))),
                ConnectAt(stage)
            );
        }
        let tls = rustls::Error::General("PRIVATE".into());
        assert_eq!(
            refine_connect(Connect, &eof(io::Error::other(tls))),
            ConnectAt(ConnectStage::Tls)
        );
        let mut chain = io::Error::from(ErrorKind::UnexpectedEof);
        for _ in 0..15 {
            chain = io::Error::other(chain);
        }
        assert_eq!(
            refine_connect(Connect, &chain),
            ConnectAt(ConnectStage::UnexpectedEof)
        );
        assert_eq!(refine_connect(Connect, &eof(chain)), Connect);
    }

    #[test]
    fn connect_stage_never_parses_messages_or_reports_private_causes() {
        for kind in [
            ErrorKind::Other,
            ErrorKind::NotConnected,
            ErrorKind::InvalidData,
            ErrorKind::ConnectionReset,
            ErrorKind::NotFound,
        ] {
            let cause = io::Error::new(kind, "unexpected eof dns tls refused unreachable PRIVATE");
            assert_eq!(refine_connect(Connect, &cause), Connect);
        }
        let tls = io::Error::other(rustls::Error::General("PRIVATE".into()));
        let failure = RequestFailure {
            error: Error::Transport,
            transport: Some(refine_connect(Connect, &tls)),
        };
        assert_eq!(
            failure.to_string(),
            RequestFailure {
                transport: Some(Connect),
                ..failure
            }
            .to_string()
        );
        assert!(!format!("{failure:?}").contains("PRIVATE"));
    }
}
