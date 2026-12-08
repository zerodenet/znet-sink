//! Pure bypass-rule normalization and platform derivation.
//!
//! `AppConfig.system_proxy.bypass_rules` is the single authoritative list for
//! OS system-proxy exceptions and TUN excluded CIDRs. Derived projections are
//! computed on demand and never persisted as duplicate fields.

use crate::errors::AppResult;
use crate::models::app_config::AppConfig;

mod rules;
use rules::{domain_pattern, native_patterns, network};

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

/// Derive OS system-proxy bypass patterns from `AppConfig.system_proxy.bypass_rules`.
pub fn system_proxy_bypass(app: &AppConfig) -> AppResult<Vec<String>> {
    let normalized = normalize_rules(&app.system_proxy.bypass_rules)?;
    Ok(normalized
        .iter()
        .flat_map(|rule| native_patterns(rule))
        .collect())
}

/// Derive TUN `exclude_cidrs` from `AppConfig.system_proxy.bypass_rules`,
/// filtered by `tun.dual_stack` and `tun.addr` address family.
pub fn tun_exclude_cidrs(app: &AppConfig) -> AppResult<Vec<String>> {
    let normalized = normalize_rules(&app.system_proxy.bypass_rules)?;
    let mut cidrs: Vec<String> = normalized
        .iter()
        .filter_map(|rule| network(rule).transpose())
        .collect::<AppResult<_>>()?;
    if !app.system_proxy.tun.dual_stack {
        let ipv6 = app.system_proxy.tun.addr.contains(':');
        cidrs.retain(|cidr| cidr.contains(':') == ipv6);
    }
    Ok(cidrs)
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
