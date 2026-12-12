use crate::errors::{AppError, AppResult};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemProxyPlatform {
    Macos,
    Linux,
    Windows,
}

impl SystemProxyPlatform {
    pub const fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::Linux
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CidrNet {
    V4 { net: u32, prefix: u8 },
    V6 { net: u128, prefix: u8 },
}

impl CidrNet {
    pub(crate) fn from_ip_prefix(ip: IpAddr, prefix: u8) -> Self {
        match ip {
            IpAddr::V4(v4) => {
                let mask = if prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - prefix)
                };
                Self::V4 {
                    net: u32::from(v4) & mask,
                    prefix,
                }
            }
            IpAddr::V6(v6) => {
                let mask = if prefix == 0 {
                    0
                } else {
                    u128::MAX << (128 - prefix)
                };
                Self::V6 {
                    net: u128::from(v6) & mask,
                    prefix,
                }
            }
        }
    }

    pub(crate) fn format(self) -> String {
        match self {
            Self::V4 { net, prefix } => format!("{}/{prefix}", Ipv4Addr::from(net)),
            Self::V6 { net, prefix } => format!("{}/{prefix}", Ipv6Addr::from(net)),
        }
    }

    pub(crate) fn contains(self, other: Self) -> bool {
        match (self, other) {
            (Self::V4 { net: a, prefix: pa }, Self::V4 { net: b, prefix: pb }) => {
                if pa > pb {
                    return false;
                }
                let mask = if pa == 0 { 0 } else { u32::MAX << (32 - pa) };
                (b & mask) == a
            }
            (Self::V6 { net: a, prefix: pa }, Self::V6 { net: b, prefix: pb }) => {
                if pa > pb {
                    return false;
                }
                let mask = if pa == 0 { 0 } else { u128::MAX << (128 - pa) };
                (b & mask) == a
            }
            _ => false,
        }
    }

    fn merge_sibling(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::V4 { net: a, prefix: pa }, Self::V4 { net: b, prefix: pb })
                if pa == pb && pa > 0 =>
            {
                let bit = 1u32 << (32 - pa);
                if (a & bit) == 0 && (a | bit) == b {
                    Some(Self::V4 {
                        net: a,
                        prefix: pa - 1,
                    })
                } else {
                    None
                }
            }
            (Self::V6 { net: a, prefix: pa }, Self::V6 { net: b, prefix: pb })
                if pa == pb && pa > 0 =>
            {
                let bit = 1u128 << (128 - pa);
                if (a & bit) == 0 && (a | bit) == b {
                    Some(Self::V6 {
                        net: a,
                        prefix: pa - 1,
                    })
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn split(self) -> Option<(Self, Self)> {
        match self {
            Self::V4 { net, prefix } if prefix < 32 => {
                let next = prefix + 1;
                let bit = 1u32 << (32 - next);
                Some((
                    Self::V4 { net, prefix: next },
                    Self::V4 {
                        net: net | bit,
                        prefix: next,
                    },
                ))
            }
            Self::V6 { net, prefix } if prefix < 128 => {
                let next = prefix + 1;
                let bit = 1u128 << (128 - next);
                Some((
                    Self::V6 { net, prefix: next },
                    Self::V6 {
                        net: net | bit,
                        prefix: next,
                    },
                ))
            }
            _ => None,
        }
    }

    fn subtract_one(self, cut: Self) -> Vec<Self> {
        if cut.contains(self) {
            return Vec::new();
        }
        if !self.contains(cut) {
            return vec![self];
        }
        let mut remainder = Vec::new();
        let mut current = self;
        while current != cut {
            let Some((left, right)) = current.split() else {
                break;
            };
            if left.contains(cut) {
                remainder.push(right);
                current = left;
            } else {
                remainder.push(left);
                current = right;
            }
        }
        remainder
    }
}

pub(crate) fn parse_cidr_net(rule: &str) -> AppResult<Option<CidrNet>> {
    let ip_text = rule.trim_matches(['[', ']']);
    if let Ok(ip) = ip_text.parse::<IpAddr>() {
        let prefix = if ip.is_ipv4() { 32 } else { 128 };
        return Ok(Some(CidrNet::from_ip_prefix(ip, prefix)));
    }
    let cidr = if rule.contains('/') {
        rule.to_string()
    } else if rule.ends_with(".*") {
        let parts: Vec<_> = rule.trim_end_matches(".*").split('.').collect();
        if parts.iter().all(|part| part.parse::<u8>().is_ok()) && parts.len() < 4 {
            let mut octets = parts.clone();
            octets.resize(4, "0");
            format!("{}/{}", octets.join("."), parts.len() * 8)
        } else {
            return Ok(None);
        }
    } else {
        return Ok(None);
    };
    let (ip, prefix) = crate::services::kernel_settings::validate_cidr(&cidr, "绕过规则")?;
    Ok(Some(CidrNet::from_ip_prefix(ip, prefix)))
}

pub(super) fn network(rule: &str) -> AppResult<Option<String>> {
    Ok(parse_cidr_net(rule)?.map(CidrNet::format))
}

/// Normalize, deduplicate, drop covered subnets, and merge aligned sibling
/// CIDRs into the minimal canonical IPv4/IPv6 prefix cover.
pub(crate) fn coalesce_cidr_nets(mut nets: Vec<CidrNet>) -> Vec<CidrNet> {
    nets.sort();
    nets.dedup();
    let mut reduced: Vec<CidrNet> = Vec::with_capacity(nets.len());
    for net in nets {
        if reduced.last().is_some_and(|prev| prev.contains(net)) {
            continue;
        }
        reduced.push(net);
        while reduced.len() >= 2 {
            let len = reduced.len();
            if let Some(merged) = reduced[len - 2].merge_sibling(reduced[len - 1]) {
                reduced.truncate(len - 2);
                reduced.push(merged);
            } else {
                break;
            }
        }
    }
    reduced
}

/// Subtract `cuts` from `base` with exact IPv4/IPv6 binary prefix splitting,
/// then coalesce the result into minimal canonical CIDRs.
pub(crate) fn subtract_cidr_nets(base: Vec<CidrNet>, cuts: &[CidrNet]) -> Vec<CidrNet> {
    let mut current = coalesce_cidr_nets(base);
    for &cut in cuts {
        let mut next = Vec::with_capacity(current.len());
        for net in current {
            next.extend(net.subtract_one(cut));
        }
        current = next;
    }
    coalesce_cidr_nets(current)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NativeProjection {
    Patterns(Vec<String>),
    Unsupported(String),
}

/// Per-CIDR wildcard expansion cap for Windows WinINET `ProxyOverride`.
/// WinINET enforces a 2064-character total limit on `ProxyOverride`; expanding
/// `/17` (128 entries, ~1664 chars) or `/18` (64 entries, ~832 chars) would
/// rapidly exhaust or overflow that budget and cause Windows to wipe proxy
/// settings. Cap single-CIDR expansion at 32 entries (`/11`–`/15`, `/19`–`/23`).
const MAX_WINDOWS_WILDCARD_EXPANSION: usize = 32;

pub(super) fn native_patterns_for(rule: &str, platform: SystemProxyPlatform) -> NativeProjection {
    let Ok(Some(cidr)) = parse_cidr_net(rule) else {
        return NativeProjection::Patterns(vec![rule.to_string()]);
    };
    let canonical = cidr.format();
    match cidr {
        CidrNet::V6 { net, prefix } => {
            if prefix == 128 {
                return NativeProjection::Patterns(vec![format!("[{}]", Ipv6Addr::from(net))]);
            }
            match platform {
                // macOS `networksetup -setproxybypassdomains` and Linux GNOME `ignore-hosts`
                // both natively support exact IPv6 CIDR entries.
                SystemProxyPlatform::Macos | SystemProxyPlatform::Linux => {
                    NativeProjection::Patterns(vec![canonical])
                }
                // WinINET ProxyOverride has no IPv6 prefix-length syntax.
                SystemProxyPlatform::Windows => NativeProjection::Unsupported(canonical),
            }
        }
        CidrNet::V4 { net, prefix } => {
            let ip = Ipv4Addr::from(net);
            let octets = ip.octets();
            match prefix {
                8 => NativeProjection::Patterns(vec![format!("{}.*", octets[0])]),
                16 => NativeProjection::Patterns(vec![format!("{}.{}.*", octets[0], octets[1])]),
                24 => NativeProjection::Patterns(vec![format!(
                    "{}.{}.{}.*",
                    octets[0], octets[1], octets[2]
                )]),
                32 => NativeProjection::Patterns(vec![ip.to_string()]),
                12 if ip == Ipv4Addr::new(172, 16, 0, 0) => {
                    NativeProjection::Patterns((16..32).map(|n| format!("172.{n}.*")).collect())
                }
                _ => match platform {
                    // macOS & Linux accept exact IPv4 CIDR notation natively without expansion.
                    SystemProxyPlatform::Macos | SystemProxyPlatform::Linux => {
                        NativeProjection::Patterns(vec![canonical])
                    }
                    SystemProxyPlatform::Windows => expand_windows_ipv4_wildcards(octets, prefix)
                        .map(NativeProjection::Patterns)
                        .unwrap_or(NativeProjection::Unsupported(canonical)),
                },
            }
        }
    }
}

fn expand_windows_ipv4_wildcards(octets: [u8; 4], prefix: u8) -> Option<Vec<String>> {
    match prefix {
        9..=15 => {
            let count = 1usize << (16 - prefix);
            if count > MAX_WINDOWS_WILDCARD_EXPANSION {
                return None;
            }
            let start = usize::from(octets[1]);
            Some(
                (start..start + count)
                    .map(|second| format!("{}.{second}.*", octets[0]))
                    .collect(),
            )
        }
        17..=23 => {
            let count = 1usize << (24 - prefix);
            if count > MAX_WINDOWS_WILDCARD_EXPANSION {
                return None;
            }
            let start = usize::from(octets[2]);
            Some(
                (start..start + count)
                    .map(|third| format!("{}.{}.{third}.*", octets[0], octets[1]))
                    .collect(),
            )
        }
        _ => None,
    }
}

pub(super) fn domain_pattern(rule: &str) -> AppResult<String> {
    if rule == "<local>" {
        return Ok("^[^.]+$".to_string());
    }
    if rule.is_empty()
        || rule.starts_with('-')
        || (rule.contains(['*', '?'])
            && rule
                .chars()
                .all(|c| c.is_ascii_digit() || ".*?".contains(c)))
        || rule == "*"
        || !rule
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_*?".contains(c))
    {
        return Err(AppError::invalid_argument(format!(
            "无效绕过规则 `{rule}`：请填写 IP、CIDR 或域名模式"
        )));
    }
    let mut result = String::from("(?i)^");
    for c in rule.chars() {
        match c {
            '*' => result.push_str(".*"),
            '?' => result.push('.'),
            '.' => result.push_str("\\."),
            _ => result.push(c),
        }
    }
    result.push('$');
    Ok(result)
}
