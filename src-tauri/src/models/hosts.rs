//! Client-maintained static hosts overrides and read-only mounted hosts files.
//!
//! Mirrors Zero's `zero_config::model::hosts` pattern and IP normalization rules
//! so client validation matches the kernel contract 1:1 while preserving
//! compatibility with both older and newer Zero binaries.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::errors::{AppError, AppResult};

/// Maximum size of a single mounted hosts file (4 MiB).
pub const MAX_HOSTS_FILE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum number of manual entries in `AppConfig.hosts`.
pub const MAX_MANUAL_HOSTS_ENTRIES: usize = 4096;
/// Maximum number of mounted hosts files in `AppConfig.hosts`.
pub const MAX_MOUNTED_HOSTS_FILES: usize = 32;
/// Maximum number of warnings returned per parsed hosts file.
const MAX_PARSE_WARNINGS: usize = 25;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClientHostsConfig {
    /// Explicit client-owned static host overrides (highest priority).
    #[serde(default)]
    pub entries: Vec<ClientHostsEntry>,
    /// Read-only mounted hosts files (e.g. system `/etc/hosts` or project hosts).
    #[serde(default)]
    pub mounted_files: Vec<ClientMountedHostsFile>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClientHostsEntry {
    pub id: String,
    /// Exact domain (`app.internal`) or leading wildcard subdomain (`*.corp.internal`).
    pub pattern: String,
    /// One or more IPv4 / IPv6 addresses.
    pub addresses: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClientMountedHostsFile {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostsParseWarning {
    pub line_number: usize,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedHostsFile {
    pub entries: BTreeMap<String, Vec<IpAddr>>,
    pub warnings: Vec<HostsParseWarning>,
    pub total_warning_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MountedHostsFileStatus {
    pub id: String,
    pub name: String,
    pub path: String,
    pub enabled: bool,
    pub readable: bool,
    pub entry_count: usize,
    pub warning_count: usize,
    pub warnings: Vec<HostsParseWarning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_at_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EffectiveHostSourceKind {
    Manual,
    MountedFile,
    Profile,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveHostEntry {
    pub pattern: String,
    pub addresses: Vec<String>,
    pub source_kind: EffectiveHostSourceKind,
    pub source_label: String,
    pub wildcard: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overridden_sources: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostsSnapshot {
    pub config: ClientHostsConfig,
    pub system_hosts_path: String,
    pub system_hosts_readable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_profile_name: Option<String>,
    pub mounted_file_statuses: Vec<MountedHostsFileStatus>,
    pub effective_entries: Vec<EffectiveHostEntry>,
    pub has_wildcard_entries: bool,
}

fn default_true() -> bool {
    true
}

/// Platform default OS hosts file path.
pub fn system_hosts_path() -> String {
    #[cfg(target_os = "windows")]
    {
        if let Ok(system_root) = std::env::var("SystemRoot") {
            let trimmed = system_root.trim();
            if !trimmed.is_empty() {
                return format!(
                    "{}\\System32\\drivers\\etc\\hosts",
                    trimmed.trim_end_matches(['\\', '/'])
                );
            }
        }
        "C:\\Windows\\System32\\drivers\\etc\\hosts".to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        "/etc/hosts".to_string()
    }
}

pub fn is_wildcard_pattern(pattern: &str) -> bool {
    pattern.starts_with("*.")
}

/// Normalize and validate a static host pattern using the exact rules enforced
/// by Zero (`crates/config/src/model/hosts.rs`).
pub fn normalize_host_pattern(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("域名不能为空".to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(format!("域名 `{trimmed}` 不能包含空白字符"));
    }
    let normalized = trimmed.trim_end_matches('.').to_ascii_lowercase();
    if normalized.is_empty() {
        return Err(format!("域名 `{trimmed}` 无效"));
    }
    if normalized.len() > 253 {
        return Err(format!("域名 `{trimmed}` 长度超过 253 字节"));
    }
    let domain_part = if let Some(suffix) = normalized.strip_prefix("*.") {
        if suffix.is_empty() || suffix.starts_with('.') || suffix.contains('*') {
            return Err(format!(
                "通配符 `{trimmed}` 无效，仅支持 `*.example.com` 形式"
            ));
        }
        suffix
    } else {
        if normalized.contains('*') {
            return Err(format!(
                "通配符 `{trimmed}` 无效，仅支持前导 `*.example.com` 形式"
            ));
        }
        normalized.as_str()
    };

    for label in domain_part.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("域名 `{trimmed}` 包含空标签或超过 63 字节的标签"));
        }
    }

    Ok(normalized)
}

/// Parse, validate, and deduplicate a list of IPv4/IPv6 addresses.
pub fn parse_ip_addresses(raw: &[String]) -> Result<Vec<IpAddr>, String> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ip = trimmed
            .parse::<IpAddr>()
            .map_err(|_| format!("无效 IP 地址 `{trimmed}`"))?;
        if seen.insert(ip) {
            result.push(ip);
        }
    }
    if result.is_empty() {
        return Err("至少需要填写一个有效的 IPv4 或 IPv6 地址".to_string());
    }
    Ok(result)
}

/// Normalize and validate a `ClientHostsConfig` before persistence.
pub fn validate_client_hosts_config(config: &ClientHostsConfig) -> AppResult<ClientHostsConfig> {
    if config.entries.len() > MAX_MANUAL_HOSTS_ENTRIES {
        return Err(AppError::invalid_argument(format!(
            "自定义 Hosts 条目超过上限（最多 {MAX_MANUAL_HOSTS_ENTRIES} 条）"
        )));
    }
    if config.mounted_files.len() > MAX_MOUNTED_HOSTS_FILES {
        return Err(AppError::invalid_argument(format!(
            "挂载 Hosts 文件超过上限（最多 {MAX_MOUNTED_HOSTS_FILES} 个）"
        )));
    }

    let mut normalized_entries = Vec::with_capacity(config.entries.len());
    let mut entry_ids = BTreeSet::new();
    let mut enabled_patterns = BTreeSet::new();

    for entry in &config.entries {
        let id = entry.id.trim().to_string();
        if id.is_empty() {
            return Err(AppError::invalid_argument("Hosts 条目缺少有效 ID"));
        }
        if !entry_ids.insert(id.clone()) {
            return Err(AppError::invalid_argument(format!(
                "Hosts 条目 ID `{id}` 重复"
            )));
        }
        let pattern = normalize_host_pattern(&entry.pattern).map_err(AppError::invalid_argument)?;
        let ips = parse_ip_addresses(&entry.addresses)
            .map_err(|msg| AppError::invalid_argument(format!("Hosts `{pattern}`: {msg}")))?;
        if entry.enabled && !enabled_patterns.insert(pattern.clone()) {
            return Err(AppError::invalid_argument(format!(
                "启用的自定义 Hosts 存在重复域名 `{pattern}`"
            )));
        }
        let comment = entry
            .comment
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        normalized_entries.push(ClientHostsEntry {
            id,
            pattern,
            addresses: ips.into_iter().map(|ip| ip.to_string()).collect(),
            enabled: entry.enabled,
            comment,
        });
    }

    let mut normalized_files = Vec::with_capacity(config.mounted_files.len());
    let mut file_ids = BTreeSet::new();
    let mut file_path_keys = BTreeSet::new();

    for file in &config.mounted_files {
        let id = file.id.trim().to_string();
        if id.is_empty() {
            return Err(AppError::invalid_argument("挂载 Hosts 文件缺少有效 ID"));
        }
        if !file_ids.insert(id.clone()) {
            return Err(AppError::invalid_argument(format!(
                "挂载 Hosts 文件 ID `{id}` 重复"
            )));
        }
        let path = file.path.trim().to_string();
        if path.is_empty() {
            return Err(AppError::invalid_argument("挂载 Hosts 文件路径不能为空"));
        }
        let path_key = normalize_mount_path_key(&path);
        if !file_path_keys.insert(path_key) {
            return Err(AppError::invalid_argument(format!(
                "挂载 Hosts 文件路径重复：`{path}`"
            )));
        }
        let name = file.name.trim();
        let name = if name.is_empty() {
            Path::new(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("hosts")
                .to_string()
        } else {
            name.to_string()
        };
        normalized_files.push(ClientMountedHostsFile {
            id,
            name,
            path,
            enabled: file.enabled,
        });
    }

    Ok(ClientHostsConfig {
        entries: normalized_entries,
        mounted_files: normalized_files,
    })
}

fn normalize_mount_path_key(path: &str) -> String {
    #[cfg(windows)]
    {
        path.trim().replace('\\', "/").to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        path.trim().to_string()
    }
}

/// Parse a standard OS `/etc/hosts` or custom hosts file text.
///
/// Supports:
/// - `#` comments and inline comments
/// - IPv4 and IPv6 addresses
/// - Multiple hostnames per line (both exact domains and `*.wildcard` patterns)
/// - Merging multiple lines for the same normalized pattern (deduplicating IPs)
/// - Graceful skipping of zone-scoped IPv6 link-local lines (e.g. `fe80::1%lo0` on macOS)
pub fn parse_hosts_file_text(text: &str) -> ParsedHostsFile {
    let mut parsed = ParsedHostsFile::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    for (idx, raw_line) in text.lines().enumerate() {
        let line_number = idx + 1;
        let without_comment = raw_line.split('#').next().unwrap_or_default().trim();
        if without_comment.is_empty() {
            continue;
        }
        let mut tokens = without_comment.split_whitespace();
        let Some(ip_token) = tokens.next() else {
            continue;
        };

        // Ignore OS link-local scoped IPv6 entries like `fe80::1%lo0 localhost`
        // present in stock macOS `/etc/hosts`, which Zero cannot represent as a
        // plain `IpAddr`.
        if let Some((addr_part, _zone)) = ip_token.split_once('%') {
            if addr_part.parse::<std::net::Ipv6Addr>().is_ok() {
                continue;
            }
        }

        let ip = match ip_token.parse::<IpAddr>() {
            Ok(ip) => ip,
            Err(_) => {
                push_warning(
                    &mut parsed,
                    line_number,
                    format!("跳过无效 IP `{ip_token}`"),
                );
                continue;
            }
        };

        let mut host_count = 0usize;
        for host_token in tokens {
            host_count += 1;
            match normalize_host_pattern(host_token) {
                Ok(pattern) => {
                    let list = parsed.entries.entry(pattern).or_default();
                    if !list.contains(&ip) {
                        list.push(ip);
                    }
                }
                Err(reason) => {
                    push_warning(&mut parsed, line_number, reason);
                }
            }
        }
        if host_count == 0 {
            push_warning(
                &mut parsed,
                line_number,
                format!("行内仅有 IP `{ip}`，缺少域名"),
            );
        }
    }

    parsed
}

fn push_warning(parsed: &mut ParsedHostsFile, line_number: usize, message: String) {
    parsed.total_warning_count += 1;
    if parsed.warnings.len() < MAX_PARSE_WARNINGS {
        parsed.warnings.push(HostsParseWarning {
            line_number,
            message,
        });
    }
}

/// Read and parse a mounted hosts file from disk with a strict size cap.
pub fn read_mounted_hosts_file(path: &Path) -> Result<(ParsedHostsFile, Option<u64>), String> {
    let metadata = std::fs::metadata(path).map_err(|error| format!("无法访问文件：{error}"))?;
    if !metadata.is_file() {
        return Err("目标路径不是普通文件".to_string());
    }
    if metadata.len() as usize > MAX_HOSTS_FILE_BYTES {
        return Err(format!(
            "文件体积超过上限（最大 {} MiB）",
            MAX_HOSTS_FILE_BYTES / (1024 * 1024)
        ));
    }
    let modified_at_unix_ms = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    let bytes = std::fs::read(path).map_err(|error| format!("读取文件失败：{error}"))?;
    if bytes.len() > MAX_HOSTS_FILE_BYTES {
        return Err(format!(
            "文件体积超过上限（最大 {} MiB）",
            MAX_HOSTS_FILE_BYTES / (1024 * 1024)
        ));
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok((parse_hosts_file_text(&text), modified_at_unix_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_host_pattern_matches_zero_contract() {
        assert_eq!(
            normalize_host_pattern(" Example.COM. ").unwrap(),
            "example.com"
        );
        assert_eq!(
            normalize_host_pattern("*.Corp.Internal.").unwrap(),
            "*.corp.internal"
        );
        assert_eq!(normalize_host_pattern("localhost").unwrap(), "localhost");

        for invalid in [
            "",
            "   ",
            ".",
            "*",
            "*.",
            "**.example.com",
            "*foo.example.com",
            "a.*.example.com",
            "bad..example.com",
            "bad host.com",
        ] {
            assert!(
                normalize_host_pattern(invalid).is_err(),
                "expected `{invalid}` to be rejected"
            );
        }
    }

    #[test]
    fn parse_hosts_file_handles_ipv4_ipv6_wildcards_comments_and_macos_link_local() {
        let content = "\u{feff}
# system hosts
127.0.0.1 localhost dev.local # inline comment
::1 localhost
fe80::1%lo0 localhost
10.0.0.5 *.corp.internal api.corp.internal
2001:db8::5 *.corp.internal
not-an-ip broken.example
192.168.1.99
192.168.1.100 bad.*.host good.host
";
        let parsed = parse_hosts_file_text(content);
        assert_eq!(
            parsed.entries.get("localhost").unwrap(),
            &vec![
                "127.0.0.1".parse::<IpAddr>().unwrap(),
                "::1".parse::<IpAddr>().unwrap()
            ]
        );
        assert_eq!(
            parsed.entries.get("*.corp.internal").unwrap(),
            &vec![
                "10.0.0.5".parse::<IpAddr>().unwrap(),
                "2001:db8::5".parse::<IpAddr>().unwrap()
            ]
        );
        assert_eq!(
            parsed.entries.get("good.host").unwrap(),
            &vec!["192.168.1.100".parse::<IpAddr>().unwrap()]
        );
        assert_eq!(parsed.total_warning_count, 3);
    }

    #[test]
    fn validate_client_hosts_rejects_duplicate_enabled_patterns_and_allows_disabled() {
        let cfg = ClientHostsConfig {
            entries: vec![
                ClientHostsEntry {
                    id: "1".into(),
                    pattern: "App.Internal.".into(),
                    addresses: vec!["10.0.0.1".into()],
                    enabled: true,
                    comment: None,
                },
                ClientHostsEntry {
                    id: "2".into(),
                    pattern: "app.internal".into(),
                    addresses: vec!["10.0.0.2".into()],
                    enabled: false,
                    comment: None,
                },
            ],
            mounted_files: Vec::new(),
        };
        let normalized = validate_client_hosts_config(&cfg).unwrap();
        assert_eq!(normalized.entries[0].pattern, "app.internal");

        let mut dup = cfg;
        dup.entries[1].enabled = true;
        assert!(validate_client_hosts_config(&dup).is_err());
    }
}
