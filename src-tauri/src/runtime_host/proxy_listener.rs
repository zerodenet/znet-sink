//! Parse listeners from a runtime candidate without applying it. The host must
//! still confirm the owned child and apply receipt before publishing a listener.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LocalHttpProxyEndpoint {
    Http { host: String, port: u16 },
    Socks5Only,
    Unavailable,
}

fn listeners(config: &Value) -> impl Iterator<Item = (bool, String, u16)> + '_ {
    config["inbounds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|inbound| {
            let protocol = inbound.pointer("/protocol/type")?.as_str()?.trim();
            let http =
                protocol.eq_ignore_ascii_case("http") || protocol.eq_ignore_ascii_case("mixed");
            if !http && !protocol.eq_ignore_ascii_case("socks5") {
                return None;
            }
            let port = u16::try_from(inbound.pointer("/listen/port")?.as_u64()?).ok()?;
            if port == 0 {
                return None;
            }
            let host = crate::services::system_proxy::strip_ipv6_brackets(
                inbound
                    .pointer("/listen/address")
                    .and_then(Value::as_str)
                    .unwrap_or("127.0.0.1"),
            );
            let host = match host {
                "" => return None,
                "0.0.0.0" | "::" => "127.0.0.1",
                other => other,
            };
            Some((http, host.to_owned(), port))
        })
}

pub(super) fn local_endpoint(config: &Value) -> Option<(String, u16)> {
    listeners(config).next().map(|(_, host, port)| (host, port))
}

pub(super) fn http_endpoint(config: &Value) -> LocalHttpProxyEndpoint {
    let mut has_socks = false;
    for (http, host, port) in listeners(config) {
        if http {
            return LocalHttpProxyEndpoint::Http { host, port };
        }
        has_socks = true;
    }
    if has_socks {
        LocalHttpProxyEndpoint::Socks5Only
    } else {
        LocalHttpProxyEndpoint::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uses_distinct_local_and_http_listeners_without_dialing_socks_as_http() {
        let candidate = json!({"inbounds": [
            {"protocol":{"type":"socks5"},"listen":{"address":"[::1]","port":1080}},
            {"protocol":{"type":"http"},"listen":{"address":"0.0.0.0","port":8080}}
        ]});
        assert_eq!(local_endpoint(&candidate), Some(("::1".into(), 1080)));
        assert_eq!(
            http_endpoint(&candidate),
            LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".into(),
                port: 8080,
            }
        );
        let socks = json!({"inbounds": [candidate["inbounds"][0].clone()]});
        assert_eq!(http_endpoint(&socks), LocalHttpProxyEndpoint::Socks5Only);
    }

    #[test]
    fn missing_or_unusable_ports_do_not_advertise_a_managed_listener() {
        let candidate = json!({"inbounds": [
            {"protocol":{"type":"mixed"},"listen":{"port":0}},
            {"protocol":{"type":"http"},"listen":{"port":65536}},
            {"protocol":{"type":"direct"},"listen":{"port":8080}}
        ]});
        assert_eq!(local_endpoint(&candidate), None);
        assert_eq!(
            http_endpoint(&candidate),
            LocalHttpProxyEndpoint::Unavailable
        );
    }
}
