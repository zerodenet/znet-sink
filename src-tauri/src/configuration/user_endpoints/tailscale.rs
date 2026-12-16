//! Tailscale authoring validation; mirrors Zero's `protocols/tailscale/src/validation.rs`.
use super::invalid;
use crate::errors::AppResult;
use serde_json::Value;
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

pub(crate) const DEFAULT_CONTROL_URL: &str = "https://controlplane.tailscale.com";
const MIN_MTU: u64 = 1280;
const MAX_MTU: u64 = 65488;

fn parse_cidr(raw: &str) -> Option<(IpAddr, u8)> {
    let (addr_str, len_str) = raw.split_once('/')?;
    if len_str.is_empty() || len_str.contains('/') || !len_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let addr: IpAddr = addr_str.parse().ok()?;
    let prefix: u8 = len_str.parse().ok()?;
    let max_bits = match addr {
        IpAddr::V4(_) => 32,
        IpAddr::V6(_) => 128,
    };
    if prefix > max_bits {
        return None;
    }
    Some((addr, prefix))
}

fn canonical_cidr(raw: &str) -> Option<(IpAddr, u8)> {
    let (addr, prefix) = parse_cidr(raw)?;
    let net = match addr {
        IpAddr::V4(v4) => {
            let mask = if prefix == 0 {
                0
            } else {
                !0u32 << (32 - prefix)
            };
            IpAddr::V4(Ipv4Addr::from(u32::from(v4) & mask))
        }
        IpAddr::V6(v6) => {
            let mask = if prefix == 0 {
                0
            } else {
                !0u128 << (128 - prefix)
            };
            IpAddr::V6(Ipv6Addr::from(u128::from(v6) & mask))
        }
    };
    Some((net, prefix))
}

fn cidr_contains(network: IpAddr, prefix: u8, target: IpAddr) -> bool {
    match (network, target) {
        (IpAddr::V4(net), IpAddr::V4(ip)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0
            } else {
                !0u32 << (32 - prefix)
            };
            (u32::from(net) & mask) == (u32::from(ip) & mask)
        }
        (IpAddr::V6(net), IpAddr::V6(ip)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0
            } else {
                !0u128 << (128 - prefix)
            };
            (u128::from(net) & mask) == (u128::from(ip) & mask)
        }
        _ => false,
    }
}

fn is_valid_dns_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

fn contains_whitespace_or_control(text: &str) -> bool {
    text.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn validate_control_url(url: &str) -> AppResult<()> {
    if url.is_empty() || contains_whitespace_or_control(url) {
        return Err(invalid(
            "Tailscale 控制面地址（control_url）格式无效，请填写有效的 http(s):// 地址",
        ));
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| {
            invalid("Tailscale 控制面地址（control_url）必须以 https:// 或 http:// 开头")
        })?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid(
            "Tailscale 控制面地址（control_url）必须包含有效主机名且不能携带用户信息",
        ));
    }
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let (ipv6, tail) = after_bracket
            .split_once(']')
            .ok_or_else(|| invalid("Tailscale 控制面 IPv6 地址缺少闭合括号"))?;
        ipv6.parse::<Ipv6Addr>()
            .map_err(|_| invalid("Tailscale 控制面 IPv6 地址格式无效"))?;
        let port = if tail.is_empty() {
            None
        } else {
            Some(
                tail.strip_prefix(':')
                    .ok_or_else(|| invalid("Tailscale 控制面地址端口格式无效"))?,
            )
        };
        (ipv6, port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h, Some(p))
    } else {
        (authority, None)
    };
    if host.is_empty() {
        return Err(invalid("Tailscale 控制面地址主机名不能为空"));
    }
    if let Some(p) = port {
        if !p.parse::<u16>().is_ok_and(|v| v > 0) {
            return Err(invalid("Tailscale 控制面地址端口必须为 1～65535"));
        }
    }
    Ok(())
}

pub(super) fn dns_uses_endpoint(row: &Value, address: IpAddr) -> bool {
    // Tailscale CGNAT (100.64.0.0/10) and Tailscale IPv6 ULA (fd7a:115c:a1e0::/48)
    let ts_v4 = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 0));
    let ts_v6 = IpAddr::V6(Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 0));
    if cidr_contains(ts_v4, 10, address) || cidr_contains(ts_v6, 48, address) {
        return true;
    }
    let protocol = &row["protocol"];
    if protocol["exit_node"]
        .as_str()
        .is_some_and(|node| !node.trim().is_empty())
    {
        return true;
    }
    protocol["advertise_routes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(parse_cidr)
        .any(|(net, prefix)| cidr_contains(net, prefix, address))
}

pub(super) fn validate(row: &Value) -> AppResult<()> {
    let protocol = &row["protocol"];

    let control_url = match protocol.get("control_url") {
        None | Some(Value::Null) => DEFAULT_CONTROL_URL,
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return Err(invalid("Tailscale control_url 必须为字符串")),
    };
    validate_control_url(control_url)?;

    let auth_key = match protocol.get("auth_key") {
        None | Some(Value::Null) => None,
        Some(Value::String(key)) => {
            if key.is_empty() || contains_whitespace_or_control(key) {
                return Err(invalid("Tailscale Auth Key 不能为空或包含空白字符"));
            }
            if key.contains("--TL") {
                return Err(invalid(
                    "暂不支持 Tailnet Lock 签名型 Auth Key（包含 --TL）",
                ));
            }
            Some(key.as_str())
        }
        Some(_) => return Err(invalid("Tailscale auth_key 必须为字符串")),
    };

    let state_path = match protocol.get("state_path") {
        None | Some(Value::Null) => None,
        Some(Value::String(path)) => {
            if path.is_empty() || path.contains('\0') {
                return Err(invalid(
                    "Tailscale 状态文件路径（state_path）不能为空或含非法字符",
                ));
            }
            Some(path.as_str())
        }
        Some(_) => return Err(invalid("Tailscale state_path 必须为字符串")),
    };

    if auth_key.is_none() && state_path.is_none() {
        return Err(invalid(
            "Tailscale 端点至少需要填写 Auth Key 或状态文件路径（state_path）",
        ));
    }

    if let Some(hostname) = protocol.get("hostname").filter(|v| !v.is_null()) {
        let Some(name) = hostname.as_str() else {
            return Err(invalid("Tailscale 主机名（hostname）必须为字符串"));
        };
        if !is_valid_dns_label(name) {
            return Err(invalid(
                "Tailscale 主机名须为 1～63 位字母、数字或连字符，且不能以连字符开头或结尾",
            ));
        }
    }

    if let Some(mtu) = protocol.get("mtu").filter(|v| !v.is_null()) {
        if !mtu
            .as_u64()
            .is_some_and(|v| (MIN_MTU..=MAX_MTU).contains(&v))
        {
            return Err(invalid("Tailscale MTU 必须在 1280～65488 之间"));
        }
    }

    if let Some(port) = protocol.get("udp_port").filter(|v| !v.is_null()) {
        if !port.as_u64().is_some_and(|v| v <= 65535) {
            return Err(invalid("Tailscale UDP 端口须为 0～65535（0 表示自动分配）"));
        }
    }

    for field in [
        "ephemeral",
        "exit_node_allow_lan_access",
        "accept_routes",
        "advertise_exit_node",
        "accept_dns",
        "enable_portmap",
    ] {
        if protocol
            .get(field)
            .is_some_and(|v| !v.is_null() && !v.is_boolean())
        {
            return Err(invalid(&format!("Tailscale 字段 {field} 必须为布尔值")));
        }
    }

    if let Some(routes) = protocol.get("advertise_routes").filter(|v| !v.is_null()) {
        let Some(items) = routes.as_array() else {
            return Err(invalid("Tailscale advertise_routes 必须为 CIDR 数组"));
        };
        let mut seen = HashSet::new();
        for item in items {
            let Some(raw) = item.as_str() else {
                return Err(invalid("Tailscale 宣告网段必须为 CIDR 字符串"));
            };
            let canonical = canonical_cidr(raw).ok_or_else(|| {
                invalid("Tailscale 宣告网段格式无效，请使用 CIDR（如 192.168.1.0/24）")
            })?;
            if !seen.insert(canonical) {
                return Err(invalid("Tailscale 宣告网段不能重复"));
            }
        }
    }

    let advertise_exit_node = protocol
        .get("advertise_exit_node")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Some(exit_node) = protocol.get("exit_node").filter(|v| !v.is_null()) {
        let Some(node) = exit_node.as_str() else {
            return Err(invalid("Tailscale exit_node 必须为字符串"));
        };
        if node.is_empty() || contains_whitespace_or_control(node) {
            return Err(invalid(
                "Tailscale 出口节点（exit_node）不能为空或包含空白字符",
            ));
        }
        if advertise_exit_node {
            return Err(invalid(
                "Tailscale 不能同时设置出口节点（exit_node）和宣告本机为出口节点（advertise_exit_node）",
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "tag": "ts-office",
            "enabled": true,
            "directions": { "inbound": true, "outbound": true },
            "protocol": {
                "type": "tailscale",
                "control_url": "https://controlplane.tailscale.com",
                "auth_key": "tskey-auth-example-1234",
                "hostname": "zero-node",
                "ephemeral": true,
                "accept_routes": true,
                "accept_dns": true,
                "mtu": 1280,
                "udp_port": 0
            }
        })
    }

    #[test]
    fn accepts_valid_tailscale_endpoint_with_auth_key_or_state_path() {
        assert!(super::super::validate(&[sample()]).is_ok());

        let mut with_state = sample();
        with_state["protocol"]
            .as_object_mut()
            .unwrap()
            .remove("auth_key");
        with_state["protocol"]["state_path"] = json!("tailscale/office.json");
        assert!(super::super::validate(&[with_state]).is_ok());
    }

    #[test]
    fn rejects_missing_auth_and_state_or_secret_leaks() {
        let mut missing = sample();
        missing["protocol"]
            .as_object_mut()
            .unwrap()
            .remove("auth_key");
        assert!(super::super::validate(&[missing]).is_err());

        let mut tl_key = sample();
        tl_key["protocol"]["auth_key"] = json!("tskey-auth-secret--TL-xyz");
        let err = super::super::validate(&[tl_key]).unwrap_err();
        assert!(!err.message.contains("tskey-auth-secret"));
    }

    #[test]
    fn rejects_invalid_fields_and_exit_node_conflict() {
        let mut bad_url = sample();
        bad_url["protocol"]["control_url"] = json!("ftp://headscale.test");
        assert!(super::super::validate(&[bad_url]).is_err());

        let mut bad_mtu = sample();
        bad_mtu["protocol"]["mtu"] = json!(576);
        assert!(super::super::validate(&[bad_mtu]).is_err());

        let mut conflict = sample();
        conflict["protocol"]["exit_node"] = json!("100.64.0.9");
        conflict["protocol"]["advertise_exit_node"] = json!(true);
        assert!(super::super::validate(&[conflict]).is_err());

        let mut dup_routes = sample();
        dup_routes["protocol"]["advertise_routes"] = json!(["192.168.1.5/24", "192.168.1.0/24"]);
        assert!(super::super::validate(&[dup_routes]).is_err());

        let mut portmap_off = sample();
        portmap_off["protocol"]["enable_portmap"] = json!(false);
        assert!(super::super::validate(&[portmap_off]).is_ok());

        let mut bad_portmap = sample();
        bad_portmap["protocol"]["enable_portmap"] = json!("yes");
        assert!(super::super::validate(&[bad_portmap]).is_err());
    }

    #[test]
    fn dns_uses_endpoint_matches_tailnet_and_routes() {
        let row = sample();
        assert!(dns_uses_endpoint(
            &row,
            IpAddr::V4(Ipv4Addr::new(100, 100, 100, 100))
        ));
        assert!(dns_uses_endpoint(
            &row,
            "fd7a:115c:a1e0::53".parse().unwrap()
        ));
        assert!(!dns_uses_endpoint(
            &row,
            IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))
        ));
    }
}
