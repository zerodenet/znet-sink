use crate::models::zero_runtime::{GuiTunStatus, TunLifecycleState};
use serde_json::Value;

pub(super) fn matches(tun: &GuiTunStatus, params: &Value) -> bool {
    tun.healthy && matches_plan(tun, params)
}

pub(super) fn matches_plan(tun: &GuiTunStatus, params: &Value) -> bool {
    let cidr = |a: &str, b: &str| {
        crate::services::kernel_settings::validate_cidr(a, "TUN")
            .ok()
            .zip(crate::services::kernel_settings::validate_cidr(b, "TUN").ok())
            .is_some_and(|(a, b)| a == b)
    };
    let normalize_cidr = |value: &str| {
        let (addr, prefix) = crate::services::kernel_settings::validate_cidr(value, "TUN").ok()?;
        let masked = match addr {
            std::net::IpAddr::V4(v4) => {
                let mask = if prefix == 0 {
                    0
                } else {
                    !0u32 << (32 - prefix)
                };
                std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from(v4) & mask))
            }
            std::net::IpAddr::V6(v6) => {
                let mask = if prefix == 0 {
                    0
                } else {
                    !0u128 << (128 - prefix)
                };
                std::net::IpAddr::V6(std::net::Ipv6Addr::from(u128::from(v6) & mask))
            }
        };
        Some((masked, prefix))
    };
    let routes = |actual: Option<&[String]>, key: &str| {
        actual.zip(params[key].as_array()).is_some_and(|(a, b)| {
            let mut actual_set = std::collections::BTreeSet::new();
            for item in a {
                let Some(norm) = normalize_cidr(item) else {
                    return false;
                };
                actual_set.insert(norm);
            }
            let mut expected_set = std::collections::BTreeSet::new();
            for item in b {
                let Some(norm) = item.as_str().and_then(normalize_cidr) else {
                    return false;
                };
                expected_set.insert(norm);
            }
            actual_set == expected_set
        })
    };
    let lifecycle_transitioning = matches!(
        tun.lifecycle_state(),
        TunLifecycleState::Stopping | TunLifecycleState::Starting
    );
    tun.enabled
        && !lifecycle_transitioning
        && !tun.managed_by_config
        && tun
            .addr
            .as_deref()
            .zip(params["addr"].as_str())
            .is_some_and(|(a, b)| cidr(a, b))
        && tun.mtu.map(u64::from) == params["mtu"].as_u64()
        && tun.tag.as_deref() == params["tag"].as_str()
        && params["name"]
            .as_str()
            .is_none_or(|v| tun.name.as_deref() == Some(v))
        && Some(tun.auto_route) == params["auto_route"].as_bool()
        && Some(tun.strict_route) == params["strict_route"].as_bool()
        && Some(tun.dual_stack) == params["dual_stack"].as_bool()
        && Some(tun.dns_hijack) == params["dns_hijack"].as_bool()
        && routes(tun.include_cidrs.as_deref(), "include_cidrs")
        && routes(tun.exclude_cidrs.as_deref(), "exclude_cidrs")
        && params["secondary_addr"]
            .as_str()
            .is_none_or(|v| tun.addresses.iter().any(|a| cidr(a, v)))
}
