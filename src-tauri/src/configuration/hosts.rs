//! Deterministic static hosts composition for Zero runtime configurations.
//!
//! Precedence (lowest -> highest):
//! 1. Active `ProxyConfig` `runtime.dns.hosts`
//! 2. Active `ProxyConfig` top-level `hosts` (Zero v2 top-level hosts)
//! 3. Enabled `AppConfig.hosts.mounted_files` (in list order, read-only)
//! 4. Enabled `AppConfig.hosts.entries` (client manual overrides)
//!
//! Wire emission:
//! Writes the merged hosts map into `/runtime/dns/hosts` (which `compose.rs`
//! always populates via `dns::reconcile_dns`) and removes any raw top-level
//! `hosts` key from the emitted runtime JSON. Zero's `RuntimeConfig::effective_hosts()`
//! reads `runtime.dns.hosts` identically to top-level `hosts` (supporting exact
//! domains, `*.wildcard` subdomains, pre-Fake-IP/pre-cache resolution, and hot
//! reload), while older Zero binaries with `#[serde(deny_unknown_fields)]` on
//! `RuntimeConfig` remain 100% compatible.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::hosts::{
    is_wildcard_pattern, normalize_host_pattern, parse_ip_addresses, read_mounted_hosts_file,
    EffectiveHostEntry, EffectiveHostSourceKind, MountedHostsFileStatus,
};

#[derive(Clone, Debug, Default)]
pub struct ResolvedHostsReport {
    pub effective_map: BTreeMap<String, Vec<IpAddr>>,
    pub effective_entries: Vec<EffectiveHostEntry>,
    pub mounted_file_statuses: Vec<MountedHostsFileStatus>,
}

struct TrackedHost {
    addresses: Vec<IpAddr>,
    source_kind: EffectiveHostSourceKind,
    source_label: String,
    overridden_sources: Vec<String>,
}

/// Parse a Zero `hosts` JSON map (`{ "domain": "1.2.3.4" | ["1.2.3.4", "::1"] }`)
/// into normalized `(pattern -> Vec<IpAddr>)`.
pub(crate) fn parse_json_hosts_map(
    value: &Value,
    field_name: &str,
) -> AppResult<BTreeMap<String, Vec<IpAddr>>> {
    let Some(obj) = value.as_object() else {
        return Err(AppError::invalid_argument(format!(
            "`{field_name}` must be a JSON object"
        )));
    };
    let mut result = BTreeMap::new();
    for (raw_pattern, raw_ips) in obj {
        let pattern = normalize_host_pattern(raw_pattern)
            .map_err(|e| AppError::invalid_argument(format!("`{field_name}`: {e}")))?;
        let raw_list: Vec<String> = match raw_ips {
            Value::String(ip) => vec![ip.clone()],
            Value::Array(items) => items
                .iter()
                .map(|item| {
                    item.as_str().map(str::to_string).ok_or_else(|| {
                        AppError::invalid_argument(format!(
                            "`{field_name}.{raw_pattern}` entries must be IP strings"
                        ))
                    })
                })
                .collect::<AppResult<Vec<_>>>()?,
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "`{field_name}.{raw_pattern}` must be an IP string or string array"
                )));
            }
        };
        let ips = parse_ip_addresses(&raw_list)
            .map_err(|e| AppError::invalid_argument(format!("`{field_name}.{pattern}`: {e}")))?;
        if result.insert(pattern.clone(), ips).is_some() {
            return Err(AppError::invalid_argument(format!(
                "`{field_name}` contains duplicate host pattern `{pattern}`"
            )));
        }
    }
    Ok(result)
}

/// Resolve all effective hosts layers without mutating `config`.
pub fn resolve_effective_hosts(
    app: &AppConfig,
    config: Option<&Value>,
    profile_name: Option<&str>,
) -> AppResult<ResolvedHostsReport> {
    resolve_effective_hosts_with_profile_dns_hosts(app, config, profile_name, None)
}

/// Resolve all effective hosts layers while optionally preserving static hosts
/// captured from the active profile's original `/runtime/dns/hosts` before
/// client DNS overrides replaced `/runtime/dns`.
pub(crate) fn resolve_effective_hosts_with_profile_dns_hosts(
    app: &AppConfig,
    config: Option<&Value>,
    profile_name: Option<&str>,
    profile_dns_hosts: Option<&Value>,
) -> AppResult<ResolvedHostsReport> {
    let mut tracked: BTreeMap<String, TrackedHost> = BTreeMap::new();
    let profile_label = profile_name
        .map(|name| format!("当前配置 · {name}"))
        .unwrap_or_else(|| "当前配置".to_string());

    if let Some(cfg) = config {
        let dns_hosts = profile_dns_hosts.or_else(|| cfg.pointer("/runtime/dns/hosts"));
        if let Some(dns_hosts) = dns_hosts {
            if !dns_hosts.is_null() {
                for (pattern, addresses) in parse_json_hosts_map(dns_hosts, "runtime.dns.hosts")? {
                    insert_layer(
                        &mut tracked,
                        pattern,
                        addresses,
                        EffectiveHostSourceKind::Profile,
                        profile_label.clone(),
                    );
                }
            }
        }
        if let Some(top_hosts) = cfg.get("hosts") {
            if !top_hosts.is_null() {
                for (pattern, addresses) in parse_json_hosts_map(top_hosts, "hosts")? {
                    insert_layer(
                        &mut tracked,
                        pattern,
                        addresses,
                        EffectiveHostSourceKind::Profile,
                        profile_label.clone(),
                    );
                }
            }
        }
    }

    let mut mounted_file_statuses = Vec::with_capacity(app.hosts.mounted_files.len());
    for file in &app.hosts.mounted_files {
        let path = Path::new(&file.path);
        match read_mounted_hosts_file(path) {
            Ok((parsed, modified_at_unix_ms)) => {
                let entry_count = parsed.entries.len();
                let warning_count = parsed.total_warning_count;
                let warnings = parsed.warnings;
                if file.enabled {
                    let label = format!("挂载 · {}", file.name);
                    for (pattern, addresses) in parsed.entries {
                        insert_layer(
                            &mut tracked,
                            pattern,
                            addresses,
                            EffectiveHostSourceKind::MountedFile,
                            label.clone(),
                        );
                    }
                }
                mounted_file_statuses.push(MountedHostsFileStatus {
                    id: file.id.clone(),
                    name: file.name.clone(),
                    path: file.path.clone(),
                    enabled: file.enabled,
                    readable: true,
                    entry_count,
                    warning_count,
                    warnings,
                    error: None,
                    modified_at_unix_ms,
                });
            }
            Err(error) => {
                mounted_file_statuses.push(MountedHostsFileStatus {
                    id: file.id.clone(),
                    name: file.name.clone(),
                    path: file.path.clone(),
                    enabled: file.enabled,
                    readable: false,
                    entry_count: 0,
                    warning_count: 0,
                    warnings: Vec::new(),
                    error: Some(error),
                    modified_at_unix_ms: None,
                });
            }
        }
    }

    for entry in &app.hosts.entries {
        if !entry.enabled {
            continue;
        }
        let pattern = normalize_host_pattern(&entry.pattern).map_err(AppError::invalid_argument)?;
        let addresses = parse_ip_addresses(&entry.addresses)
            .map_err(|e| AppError::invalid_argument(format!("Hosts `{pattern}`: {e}")))?;
        insert_layer(
            &mut tracked,
            pattern,
            addresses,
            EffectiveHostSourceKind::Manual,
            "手动覆盖".to_string(),
        );
    }

    let mut effective_map = BTreeMap::new();
    let mut effective_entries = Vec::with_capacity(tracked.len());
    for (pattern, item) in tracked {
        let addr_strings: Vec<String> = item.addresses.iter().map(ToString::to_string).collect();
        effective_map.insert(pattern.clone(), item.addresses);
        effective_entries.push(EffectiveHostEntry {
            wildcard: is_wildcard_pattern(&pattern),
            pattern,
            addresses: addr_strings,
            source_kind: item.source_kind,
            source_label: item.source_label,
            overridden_sources: item.overridden_sources,
        });
    }

    Ok(ResolvedHostsReport {
        effective_map,
        effective_entries,
        mounted_file_statuses,
    })
}

fn insert_layer(
    tracked: &mut BTreeMap<String, TrackedHost>,
    pattern: String,
    addresses: Vec<IpAddr>,
    source_kind: EffectiveHostSourceKind,
    source_label: String,
) {
    if let Some(prev) = tracked.get_mut(&pattern) {
        if prev.source_label != source_label
            && !prev.overridden_sources.contains(&prev.source_label)
        {
            let prev_label = prev.source_label.clone();
            prev.overridden_sources.push(prev_label);
        }
        prev.addresses = addresses;
        prev.source_kind = source_kind;
        prev.source_label = source_label;
    } else {
        tracked.insert(
            pattern,
            TrackedHost {
                addresses,
                source_kind,
                source_label,
                overridden_sources: Vec::new(),
            },
        );
    }
}

/// Apply composed hosts onto the runtime config JSON.
///
/// Always emits into `/runtime/dns/hosts` (and strips any raw top-level `hosts`
/// key after folding it in) so both new Zero (supporting top-level `hosts` and
/// `*.wildcard`) and older Zero binaries accept the payload cleanly.
pub(crate) fn apply_hosts_with_profile_dns_hosts(
    config: &mut Value,
    app: &AppConfig,
    profile_dns_hosts: Option<&Value>,
) -> AppResult<()> {
    let report =
        resolve_effective_hosts_with_profile_dns_hosts(app, Some(config), None, profile_dns_hosts)?;

    if let Some(root) = config.as_object_mut() {
        root.remove("hosts");
    }

    let Some(dns_obj) = config
        .pointer_mut("/runtime/dns")
        .and_then(Value::as_object_mut)
    else {
        return Ok(());
    };

    if report.effective_map.is_empty() {
        dns_obj.remove("hosts");
        return Ok(());
    }

    let mut hosts_json = Map::new();
    for (pattern, ips) in report.effective_map {
        let values: Vec<Value> = ips.into_iter().map(|ip| json!(ip.to_string())).collect();
        hosts_json.insert(pattern, Value::Array(values));
    }
    dns_obj.insert("hosts".to_string(), Value::Object(hosts_json));
    Ok(())
}

#[cfg(test)]
pub(crate) fn apply_hosts(config: &mut Value, app: &AppConfig) -> AppResult<()> {
    apply_hosts_with_profile_dns_hosts(config, app, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::hosts::{ClientHostsConfig, ClientHostsEntry, ClientMountedHostsFile};

    #[test]
    fn composition_layers_precedence_profile_then_mounted_then_manual() {
        let dir = tempfile::tempdir().unwrap();
        let hosts_file = dir.path().join("custom.hosts");
        std::fs::write(
            &hosts_file,
            "10.0.1.1 shared.internal\n10.0.1.2 mounted.internal\n10.0.1.3 *.dev.internal\n",
        )
        .unwrap();

        let mut app = AppConfig::default();
        app.hosts = ClientHostsConfig {
            mounted_files: vec![ClientMountedHostsFile {
                id: "m1".into(),
                name: "Dev Hosts".into(),
                path: hosts_file.to_string_lossy().to_string(),
                enabled: true,
            }],
            entries: vec![
                ClientHostsEntry {
                    id: "e1".into(),
                    pattern: "shared.internal".into(),
                    addresses: vec!["10.9.9.9".into()],
                    enabled: true,
                    comment: None,
                },
                ClientHostsEntry {
                    id: "e2".into(),
                    pattern: "disabled.internal".into(),
                    addresses: vec!["10.8.8.8".into()],
                    enabled: false,
                    comment: None,
                },
            ],
        };

        let mut runtime = json!({
            "hosts": {
                "profile-top.internal": "10.0.0.2",
                "shared.internal": "10.0.0.3"
            },
            "runtime": {
                "dns": {
                    "servers": { "sys": { "type": "system" } },
                    "default_server": "sys",
                    "hosts": {
                        "profile-dns.internal": ["10.0.0.1"],
                        "profile-top.internal": ["10.0.0.99"]
                    }
                }
            }
        });

        let report = resolve_effective_hosts(&app, Some(&runtime), Some("Corp")).unwrap();
        assert_eq!(report.effective_entries.len(), 5);
        assert_eq!(
            report.effective_map["profile-dns.internal"],
            vec!["10.0.0.1".parse::<IpAddr>().unwrap()]
        );
        // Top-level profile hosts overrides profile runtime.dns.hosts
        assert_eq!(
            report.effective_map["profile-top.internal"],
            vec!["10.0.0.2".parse::<IpAddr>().unwrap()]
        );
        // Mounted file provides mounted.internal and wildcard *.dev.internal
        assert_eq!(
            report.effective_map["mounted.internal"],
            vec!["10.0.1.2".parse::<IpAddr>().unwrap()]
        );
        assert_eq!(
            report.effective_map["*.dev.internal"],
            vec!["10.0.1.3".parse::<IpAddr>().unwrap()]
        );
        // Manual override beats both profile and mounted file
        assert_eq!(
            report.effective_map["shared.internal"],
            vec!["10.9.9.9".parse::<IpAddr>().unwrap()]
        );
        assert!(!report.effective_map.contains_key("disabled.internal"));

        // Verify wire emission folds top-level hosts into /runtime/dns/hosts and removes root hosts
        apply_hosts(&mut runtime, &app).unwrap();
        assert!(runtime.get("hosts").is_none());
        let emitted = runtime.pointer("/runtime/dns/hosts").unwrap();
        assert_eq!(emitted["shared.internal"], json!(["10.9.9.9"]));
        assert_eq!(emitted["*.dev.internal"], json!(["10.0.1.3"]));
        assert_eq!(emitted["profile-top.internal"], json!(["10.0.0.2"]));
    }
}
