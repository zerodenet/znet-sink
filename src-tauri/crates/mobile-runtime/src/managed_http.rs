use serde_json::Value;

/// Detect the local loopback HTTP/mixed inbound port owned by this embedded proxy.
pub fn detect_managed_http_proxy_port(config: &Value) -> Option<u16> {
    let inbounds = config.get("inbounds")?.as_array()?;
    let mut fallback_http = None;
    for inbound in inbounds {
        let protocol_type = inbound
            .get("protocol")
            .and_then(|p| p.get("type"))
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)?;
        if protocol_type != "mixed" && protocol_type != "http" {
            continue;
        }
        let listen = inbound.get("listen")?;
        let address = listen
            .get("address")
            .and_then(Value::as_str)
            .unwrap_or("127.0.0.1")
            .trim();
        let is_local = matches!(
            address,
            "127.0.0.1" | "localhost" | "::1" | "0.0.0.0" | "::"
        );
        if !is_local {
            continue;
        }
        let port = listen
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|port| *port > 0)?;
        if protocol_type == "mixed" {
            return Some(port);
        }
        if fallback_http.is_none() {
            fallback_http = Some(port);
        }
    }
    fallback_http
}
