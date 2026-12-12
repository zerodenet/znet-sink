//! Pure bypass-rule normalization, CIDR coalescing, budget validation, and
//! platform-accurate derivation.
//!
//! `AppConfig.system_proxy.bypass_rules` is the single authoritative list for
//! OS system-proxy exceptions and TUN excluded CIDRs. Derived projections are
//! computed on demand and never persisted as duplicate fields.

use crate::configuration::endpoint_policy;
use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::ProxyConfig;

mod rules;
pub use rules::SystemProxyPlatform;
pub(crate) use rules::{coalesce_cidr_nets, parse_cidr_net, subtract_cidr_nets, CidrNet};
use rules::{domain_pattern, native_patterns_for, network, NativeProjection};

/// Current Zero kernel upper bound for `tun.start` `exclude_cidrs`.
/// Pre-checked after CIDR normalization/coalescing before any persistence or
/// network side effects.
pub const MAX_TUN_EXCLUDE_CIDRS: usize = 128;

/// Hard WinINET character limit for `HKCU\...\Internet Settings\ProxyOverride`.
/// Writing a longer value succeeds in the registry but causes Windows/WinINET
/// to silently reject or clear proxy settings on refresh.
pub const MAX_WINDOWS_PROXY_OVERRIDE_LEN: usize = 2064;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemProxyBypassProjection {
    pub patterns: Vec<String>,
    pub unsupported: Vec<String>,
}

/// Normalize and deduplicate a list of bypass rules (CIDRs, IPs, or domain
/// patterns). Rejects syntactically invalid entries.
pub fn normalize_rules(raw_rules: &[String]) -> AppResult<Vec<String>> {
    let mut normalized_rules = Vec::new();
    for raw in raw_rules {
        let rule = raw.trim().to_ascii_lowercase();
        if rule.is_empty() {
            continue;
        }
        let canonical = if let Some(cidr) = network(&rule)? {
            cidr
        } else {
            domain_pattern(&rule)?;
            rule
        };
        if !normalized_rules.contains(&canonical) {
            normalized_rules.push(canonical);
        }
    }
    Ok(normalized_rules)
}

/// Exact CIDR subtraction helper (`base \ excluded`), returning minimal
/// canonical IPv4/IPv6 CIDRs.
pub fn subtract_cidrs(base: &[String], excluded: &[String]) -> AppResult<Vec<String>> {
    let mut base_nets = Vec::new();
    for item in base {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let net = parse_cidr_net(trimmed)?.ok_or_else(|| {
            AppError::invalid_argument(format!("无效基础网段 `{trimmed}`：需要 IP 或 CIDR"))
        })?;
        base_nets.push(net);
    }
    let mut cut_nets = Vec::new();
    for item in excluded {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let net = parse_cidr_net(trimmed)?.ok_or_else(|| {
            AppError::invalid_argument(format!("无效扣除网段 `{trimmed}`：需要 IP 或 CIDR"))
        })?;
        cut_nets.push(net);
    }
    Ok(subtract_cidr_nets(base_nets, &cut_nets)
        .into_iter()
        .map(CidrNet::format)
        .collect())
}

fn active_endpoint_cut_cidrs(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> AppResult<Vec<String>> {
    let effective = endpoint_policy::effective_user_endpoints(app, proxy_config);
    let captures = endpoint_policy::active_capture_cidrs(&effective)?;
    Ok(captures
        .into_iter()
        .flat_map(|item| item.cidrs.into_iter())
        .collect())
}

/// Project `AppConfig.system_proxy.bypass_rules` after subtracting explicit
/// CIDR cuts (e.g., active endpoint capture CIDRs) for a specific OS platform,
/// reporting any entries that the platform's native proxy syntax cannot express
/// without widening or dropping them silently.
pub fn project_system_proxy_bypass_with_cuts(
    app: &AppConfig,
    cut_cidrs: &[String],
    platform: SystemProxyPlatform,
) -> AppResult<SystemProxyBypassProjection> {
    let normalized = normalize_rules(&app.system_proxy.bypass_rules)?;
    let mut base_cidrs = Vec::new();
    let mut non_cidr_rules = Vec::new();
    for rule in &normalized {
        if let Some(net) = parse_cidr_net(rule)? {
            base_cidrs.push(net);
        } else {
            non_cidr_rules.push(rule.clone());
        }
    }
    let effective_rules: Vec<String> = if cut_cidrs.is_empty() {
        normalized
    } else {
        let mut cuts = Vec::with_capacity(cut_cidrs.len());
        for raw in cut_cidrs {
            if let Some(net) = parse_cidr_net(raw.trim())? {
                cuts.push(net);
            }
        }
        let remaining_cidrs = subtract_cidr_nets(base_cidrs, &cuts);
        let mut combined: Vec<String> = remaining_cidrs.into_iter().map(CidrNet::format).collect();
        combined.extend(non_cidr_rules);
        combined
    };

    let mut patterns = Vec::new();
    let mut unsupported = Vec::new();
    let mut projected_len = 0usize;
    for rule in &effective_rules {
        match native_patterns_for(rule, platform) {
            NativeProjection::Patterns(items) => {
                let new_items: Vec<String> = items
                    .into_iter()
                    .filter(|item| !patterns.contains(item))
                    .collect();
                if new_items.is_empty() {
                    continue;
                }
                if platform == SystemProxyPlatform::Windows {
                    let added_len: usize = new_items.iter().map(String::len).sum::<usize>()
                        + new_items.len().saturating_sub(1)
                        + usize::from(!patterns.is_empty());
                    if projected_len + added_len > MAX_WINDOWS_PROXY_OVERRIDE_LEN {
                        if let Ok(Some(cidr)) = parse_cidr_net(rule) {
                            let canonical = cidr.format();
                            if !unsupported.contains(&canonical) {
                                unsupported.push(canonical);
                            }
                            continue;
                        }
                    }
                    projected_len += added_len;
                }
                patterns.extend(new_items);
            }
            NativeProjection::Unsupported(cidr) => {
                if !unsupported.contains(&cidr) {
                    unsupported.push(cidr);
                }
            }
        }
    }
    Ok(SystemProxyBypassProjection {
        patterns,
        unsupported,
    })
}

pub fn project_system_proxy_bypass_for_profile(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
    platform: SystemProxyPlatform,
) -> AppResult<SystemProxyBypassProjection> {
    let cuts = active_endpoint_cut_cidrs(app, proxy_config)?;
    project_system_proxy_bypass_with_cuts(app, &cuts, platform)
}

/// Project `AppConfig.system_proxy.bypass_rules` for a specific OS platform,
/// subtracting active user-endpoint capture CIDRs and reporting unsupported entries.
pub fn project_system_proxy_bypass(
    app: &AppConfig,
    platform: SystemProxyPlatform,
) -> AppResult<SystemProxyBypassProjection> {
    project_system_proxy_bypass_for_profile(app, None, platform)
}

/// Derive OS system-proxy bypass patterns for a specific active profile.
pub fn system_proxy_bypass_for_profile(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> AppResult<Vec<String>> {
    Ok(
        project_system_proxy_bypass_for_profile(app, proxy_config, SystemProxyPlatform::current())?
            .patterns,
    )
}

/// Derive OS system-proxy bypass patterns from `AppConfig.system_proxy.bypass_rules`.
pub fn system_proxy_bypass(app: &AppConfig) -> AppResult<Vec<String>> {
    system_proxy_bypass_for_profile(app, None)
}

/// Derive TUN `exclude_cidrs` from `AppConfig.system_proxy.bypass_rules` after
/// subtracting explicit CIDR cuts (e.g., active endpoint capture CIDRs).
pub fn tun_exclude_cidrs_with_cuts(
    app: &AppConfig,
    cut_cidrs: &[String],
) -> AppResult<Vec<String>> {
    let normalized = normalize_rules(&app.system_proxy.bypass_rules)?;
    let mut nets: Vec<CidrNet> = Vec::new();
    for rule in &normalized {
        if let Some(net) = parse_cidr_net(rule)? {
            nets.push(net);
        }
    }
    let mut cuts: Vec<CidrNet> = Vec::with_capacity(cut_cidrs.len());
    for raw in cut_cidrs {
        if let Some(net) = parse_cidr_net(raw.trim())? {
            cuts.push(net);
        }
    }
    let mut coalesced = if cuts.is_empty() {
        coalesce_cidr_nets(nets)
    } else {
        subtract_cidr_nets(nets, &cuts)
    };
    if !app.system_proxy.tun.dual_stack {
        let want_v6 = app.system_proxy.tun.addr.contains(':');
        coalesced.retain(|net| matches!(net, CidrNet::V6 { .. }) == want_v6);
    }
    if coalesced.len() > MAX_TUN_EXCLUDE_CIDRS {
        return Err(AppError::invalid_argument(format!(
            "TUN 排除网段在去重合并与端点扣除后仍有 {} 条，超过当前内核上限（最多 {} 条）。请将连续或零散网段合并为更紧凑的 CIDR 前缀后再保存。",
            coalesced.len(),
            MAX_TUN_EXCLUDE_CIDRS
        )));
    }
    Ok(coalesced.into_iter().map(CidrNet::format).collect())
}

pub fn tun_exclude_cidrs_for_profile(
    app: &AppConfig,
    proxy_config: Option<&ProxyConfig>,
) -> AppResult<Vec<String>> {
    let cuts = active_endpoint_cut_cidrs(app, proxy_config)?;
    tun_exclude_cidrs_with_cuts(app, &cuts)
}

/// Derive TUN `exclude_cidrs` from `AppConfig.system_proxy.bypass_rules`,
/// automatically subtracting active user-endpoint capture CIDRs.
pub fn tun_exclude_cidrs(app: &AppConfig) -> AppResult<Vec<String>> {
    tun_exclude_cidrs_for_profile(app, None)
}

pub(crate) fn network_rules_changed(old: &AppConfig, next: &AppConfig) -> bool {
    let extract = |rules: &[String]| -> Vec<String> {
        normalize_rules(rules)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|rule| network(&rule).ok().flatten())
            .collect()
    };
    extract(&old.system_proxy.bypass_rules) != extract(&next.system_proxy.bypass_rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_255_slash24_subnets_into_8_minimal_cidrs() {
        let mut app = AppConfig::default();
        app.system_proxy.bypass_rules = (0u8..=255)
            .filter(|&third| third != 1)
            .map(|third| format!("192.168.{third}.0/24"))
            .collect();
        let cidrs = tun_exclude_cidrs(&app).unwrap();
        assert_eq!(
            cidrs,
            vec![
                "192.168.0.0/24",
                "192.168.2.0/23",
                "192.168.4.0/22",
                "192.168.8.0/21",
                "192.168.16.0/20",
                "192.168.32.0/19",
                "192.168.64.0/18",
                "192.168.128.0/17",
            ]
        );
    }

    #[test]
    fn subtract_cidrs_removes_target_without_widening_or_dropping_siblings() {
        let remaining = subtract_cidrs(
            &["192.168.0.0/16".into(), "fe80::/10".into()],
            &["192.168.1.0/24".into()],
        )
        .unwrap();
        assert_eq!(
            remaining,
            vec![
                "192.168.0.0/24",
                "192.168.2.0/23",
                "192.168.4.0/22",
                "192.168.8.0/21",
                "192.168.16.0/20",
                "192.168.32.0/19",
                "192.168.64.0/18",
                "192.168.128.0/17",
                "fe80::/10",
            ]
        );
    }

    #[test]
    fn enforces_128_entry_tun_exclude_budget_on_disjoint_cidrs() {
        let mut app = AppConfig::default();
        // 128 disjoint /32 addresses (step by 2 so they cannot coalesce) pass.
        app.system_proxy.bypass_rules = (0u32..128)
            .map(|i| format!("10.200.{}.{}/32", (i * 2) / 256, (i * 2) % 256))
            .collect();
        assert_eq!(tun_exclude_cidrs(&app).unwrap().len(), 128);

        // 129 disjoint /32 addresses fail pre-check before any TUN side effect.
        app.system_proxy.bypass_rules.push("10.201.0.1/32".into());
        let err = tun_exclude_cidrs(&app).unwrap_err();
        assert!(err.message.contains("129"));
        assert!(err.message.contains("128"));
    }

    #[test]
    fn platform_projection_preserves_non_octet_cidrs_and_reports_windows_limits() {
        let mut app = AppConfig::default();
        app.system_proxy.bypass_rules = vec![
            "192.168.0.0/24".into(),
            "192.168.2.0/23".into(),
            "192.168.128.0/17".into(),
            "10.0.0.0/28".into(),
            "fe80::/10".into(),
            "localhost".into(),
        ];

        let mac = project_system_proxy_bypass(&app, SystemProxyPlatform::Macos).unwrap();
        assert!(mac.unsupported.is_empty());
        assert!(mac.patterns.contains(&"192.168.0.*".to_string()));
        assert!(mac.patterns.contains(&"192.168.2.0/23".to_string()));
        assert!(mac.patterns.contains(&"192.168.128.0/17".to_string()));
        assert!(mac.patterns.contains(&"10.0.0.0/28".to_string()));
        assert!(mac.patterns.contains(&"fe80::/10".to_string()));

        let win = project_system_proxy_bypass(&app, SystemProxyPlatform::Windows).unwrap();
        assert!(win.patterns.contains(&"192.168.0.*".to_string()));
        assert!(win.patterns.contains(&"192.168.2.*".to_string()));
        assert!(win.patterns.contains(&"192.168.3.*".to_string()));
        assert!(!win.patterns.contains(&"192.168.1.*".to_string()));
        assert!(win.patterns.join(";").len() <= MAX_WINDOWS_PROXY_OVERRIDE_LEN);
        // Oversized /17 expansion (128 entries), unrepresentable /28, and IPv6
        // prefix are explicitly reported so WinINET's 2064-char limit is never breached.
        assert_eq!(
            win.unsupported,
            vec!["192.168.128.0/17", "10.0.0.0/28", "fe80::/10"]
        );
    }

    #[test]
    fn windows_projection_never_exceeds_wininet_2064_char_budget_for_cidrs() {
        let mut app = AppConfig::default();
        // Full 192.168.0.0/16 \ 192.168.1.0/24 split + defaults must stay <= 2064 chars.
        let mut rules = vec![
            "127.0.0.0/8".into(),
            "::1/128".into(),
            "10.0.0.0/8".into(),
            "172.16.0.0/12".into(),
            "169.254.0.0/16".into(),
            "localhost".into(),
            "<local>".into(),
        ];
        rules.extend(
            subtract_cidrs(&["192.168.0.0/16".into()], &["192.168.1.0/24".into()]).unwrap(),
        );
        app.system_proxy.bypass_rules = rules;

        let win = project_system_proxy_bypass(&app, SystemProxyPlatform::Windows).unwrap();
        assert!(win.patterns.join(";").len() <= MAX_WINDOWS_PROXY_OVERRIDE_LEN);
        assert!(win.patterns.contains(&"192.168.0.*".to_string()));
        assert!(win.patterns.contains(&"192.168.2.*".to_string()));
        assert!(win.patterns.contains(&"192.168.32.*".to_string()));
        assert!(!win.patterns.contains(&"192.168.1.*".to_string()));
        assert!(win.unsupported.contains(&"192.168.64.0/18".to_string()));
        assert!(win.unsupported.contains(&"192.168.128.0/17".to_string()));
    }
}
