//! Zero official release manifest (`release-manifest.json`, schema v1) parser
//! and artifact integrity verifier.
//!
//! Contract:
//! - `schema_version`: `1`
//! - `product`: `"zero"`
//! - `version`: canonical version string without leading `v` (preserving full dev suffix)
//! - `git_commit`: optional full Git commit SHA
//! - `artifacts`: array of `{ name, os, arch, abi?, features?, sha256, binary_name, binary_sha256 }`
//! - SHA256 values use 64-character lowercase hexadecimal encoding.
//! - Forward-compatible: unknown fields are ignored.
//! - No binary digital signature (Minisign/GPG) verification is required or performed.

use std::fs;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::errors::{AppError, AppResult};

pub const RELEASE_MANIFEST_FILE: &str = "release-manifest.json";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ZeroReleaseManifest {
    pub schema_version: u32,
    pub product: String,
    pub version: String,
    #[serde(default)]
    pub git_commit: Option<String>,
    #[serde(default)]
    pub artifacts: Vec<ZeroReleaseArtifact>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ZeroReleaseArtifact {
    pub name: String,
    pub os: String,
    pub arch: String,
    #[serde(default)]
    pub abi: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
    pub sha256: String,
    pub binary_name: String,
    pub binary_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedArtifactVerification {
    pub archive_sha256: Option<String>,
    pub binary_name: Option<String>,
    pub binary_sha256: Option<String>,
    pub from_release_manifest: bool,
}

pub fn is_lowercase_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_safe_single_filename(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed == name
        && !trimmed.contains('/')
        && !trimmed.contains('\\')
        && trimmed != "."
        && trimmed != ".."
}

/// Parse and validate a Zero `release-manifest.json` payload.
pub fn parse_zero_release_manifest(bytes: &[u8]) -> AppResult<ZeroReleaseManifest> {
    let manifest: ZeroReleaseManifest = serde_json::from_slice(bytes).map_err(|error| {
        AppError::internal(format!("Zero release-manifest.json 解析失败: {error}"))
    })?;

    if manifest.schema_version != 1 {
        return Err(AppError::internal(format!(
            "不支持的 Zero release-manifest.json schema_version: {}",
            manifest.schema_version
        )));
    }
    if manifest.product.trim() != "zero" {
        return Err(AppError::internal(format!(
            "release-manifest.json product 不匹配，预期 zero，实际为 {}",
            manifest.product
        )));
    }
    let version = manifest.version.trim();
    if version.is_empty() || version.starts_with('v') || version.starts_with('V') {
        return Err(AppError::internal(format!(
            "release-manifest.json version 格式无效（不应包含 v 前缀）: {}",
            manifest.version
        )));
    }
    if manifest.artifacts.is_empty() {
        return Err(AppError::internal(
            "release-manifest.json 未包含任何 artifacts 条目",
        ));
    }

    for artifact in &manifest.artifacts {
        if !is_safe_single_filename(&artifact.name) {
            return Err(AppError::internal(format!(
                "release-manifest.json 包含非法产物文件名: {}",
                artifact.name
            )));
        }
        if !is_safe_single_filename(&artifact.binary_name) {
            return Err(AppError::internal(format!(
                "release-manifest.json 包含非法可执行文件名: {}",
                artifact.binary_name
            )));
        }
        if !is_lowercase_sha256_hex(&artifact.sha256) {
            return Err(AppError::internal(format!(
                "release-manifest.json 产物 {} 的 sha256 必须为 64 位小写十六进制",
                artifact.name
            )));
        }
        if !is_lowercase_sha256_hex(&artifact.binary_sha256) {
            return Err(AppError::internal(format!(
                "release-manifest.json 产物 {} 的 binary_sha256 必须为 64 位小写十六进制",
                artifact.name
            )));
        }
    }

    Ok(manifest)
}

/// Normalize Rust's `std::env::consts::{OS, ARCH}` to Zero manifest's `os`/`arch`.
pub fn current_manifest_target() -> (&'static str, &'static str) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "windows",
        "linux" => "linux",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    (os, arch)
}

/// Match the artifact entry in `manifest` for the given target `(os, arch)` and
/// optional downloaded asset filename / preferred ABI.
pub fn select_artifact<'a>(
    manifest: &'a ZeroReleaseManifest,
    os: &str,
    arch: &str,
    asset_name_hint: Option<&str>,
    preferred_abi: Option<&str>,
) -> Option<&'a ZeroReleaseArtifact> {
    if let Some(name) = asset_name_hint.map(str::trim).filter(|n| !n.is_empty()) {
        if let Some(exact) = manifest.artifacts.iter().find(|item| item.name == name) {
            return Some(exact);
        }
    }

    let matching: Vec<&ZeroReleaseArtifact> = manifest
        .artifacts
        .iter()
        .filter(|item| item.os.eq_ignore_ascii_case(os) && item.arch.eq_ignore_ascii_case(arch))
        .collect();
    if matching.is_empty() {
        return None;
    }

    if let Some(abi) = preferred_abi {
        if let Some(by_abi) = matching.iter().copied().find(|item| {
            item.abi
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(abi))
        }) {
            return Some(by_abi);
        }
    }

    matching.into_iter().next()
}

/// Compute lowercase hex SHA-256 of a file on disk.
pub fn compute_file_sha256(path: &Path) -> AppResult<String> {
    let mut file = fs::File::open(path).map_err(|error| {
        AppError::internal(format!("无法读取待校验文件 {}: {error}", path.display()))
    })?;
    let mut hasher = Sha256::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut chunk).map_err(|error| {
            AppError::internal(format!("读取待校验文件失败 {}: {error}", path.display()))
        })?;
        if count == 0 {
            break;
        }
        hasher.update(&chunk[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Verify that `path`'s SHA-256 matches `expected_hex` (case-insensitive, normalized).
pub fn verify_file_sha256(path: &Path, expected_hex: &str, label: &str) -> AppResult<String> {
    let actual = compute_file_sha256(path)?;
    if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        return Err(AppError::internal(format!(
            "{label} SHA256 校验失败：预期 {}，实际 {}",
            expected_hex.trim().to_ascii_lowercase(),
            actual
        )));
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ARCHIVE_SHA: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const SAMPLE_BINARY_SHA: &str =
        "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    #[test]
    fn parses_valid_v1_manifest_with_forward_compatible_fields_and_dev_version() {
        let payload = serde_json::json!({
            "schema_version": 1,
            "product": "zero",
            "version": "0.0.3-dev.202612121159",
            "git_commit": "1577821abcdef0123456789abcdef0123456789a",
            "future_metadata": { "channel": "nightly" },
            "artifacts": [
                {
                    "name": "zero-linux-x86_64-musl.tar.gz",
                    "os": "linux",
                    "arch": "amd64",
                    "abi": "musl",
                    "features": ["vless", "trojan"],
                    "sha256": SAMPLE_ARCHIVE_SHA,
                    "binary_name": "zero",
                    "binary_sha256": SAMPLE_BINARY_SHA,
                    "extra_field": true
                },
                {
                    "name": "zero-windows-x86_64.zip",
                    "os": "windows",
                    "arch": "amd64",
                    "features": ["vless", "wireguard"],
                    "sha256": SAMPLE_ARCHIVE_SHA,
                    "binary_name": "zero.exe",
                    "binary_sha256": SAMPLE_BINARY_SHA
                }
            ]
        });

        let parsed = parse_zero_release_manifest(&serde_json::to_vec(&payload).unwrap()).unwrap();
        assert_eq!(parsed.schema_version, 1);
        assert_eq!(parsed.product, "zero");
        assert_eq!(parsed.version, "0.0.3-dev.202612121159");
        assert_eq!(parsed.artifacts.len(), 2);

        let linux = select_artifact(&parsed, "linux", "amd64", None, Some("musl")).unwrap();
        assert_eq!(linux.name, "zero-linux-x86_64-musl.tar.gz");
        assert_eq!(linux.binary_name, "zero");
        assert_eq!(linux.binary_sha256, SAMPLE_BINARY_SHA);

        let win = select_artifact(
            &parsed,
            "windows",
            "amd64",
            Some("zero-windows-x86_64.zip"),
            None,
        )
        .unwrap();
        assert_eq!(win.binary_name, "zero.exe");
    }

    #[test]
    fn rejects_invalid_schema_v_prefix_uppercase_sha_or_path_traversal() {
        let with_v_prefix = serde_json::json!({
            "schema_version": 1,
            "product": "zero",
            "version": "v0.0.3",
            "artifacts": [{
                "name": "zero-linux-x86_64.tar.gz",
                "os": "linux",
                "arch": "amd64",
                "sha256": SAMPLE_ARCHIVE_SHA,
                "binary_name": "zero",
                "binary_sha256": SAMPLE_BINARY_SHA
            }]
        });
        assert!(parse_zero_release_manifest(&serde_json::to_vec(&with_v_prefix).unwrap()).is_err());

        let uppercase_sha = serde_json::json!({
            "schema_version": 1,
            "product": "zero",
            "version": "0.0.3",
            "artifacts": [{
                "name": "zero-linux-x86_64.tar.gz",
                "os": "linux",
                "arch": "amd64",
                "sha256": SAMPLE_ARCHIVE_SHA.to_ascii_uppercase(),
                "binary_name": "zero",
                "binary_sha256": SAMPLE_BINARY_SHA
            }]
        });
        assert!(parse_zero_release_manifest(&serde_json::to_vec(&uppercase_sha).unwrap()).is_err());

        let traversal_bin = serde_json::json!({
            "schema_version": 1,
            "product": "zero",
            "version": "0.0.3",
            "artifacts": [{
                "name": "zero-linux-x86_64.tar.gz",
                "os": "linux",
                "arch": "amd64",
                "sha256": SAMPLE_ARCHIVE_SHA,
                "binary_name": "../evil",
                "binary_sha256": SAMPLE_BINARY_SHA
            }]
        });
        assert!(parse_zero_release_manifest(&serde_json::to_vec(&traversal_bin).unwrap()).is_err());

        let wrong_schema = serde_json::json!({
            "schema_version": 2,
            "product": "zero",
            "version": "0.0.3",
            "artifacts": []
        });
        assert!(parse_zero_release_manifest(&serde_json::to_vec(&wrong_schema).unwrap()).is_err());
    }

    #[test]
    fn verify_file_sha256_accepts_match_and_rejects_tampered_binary() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("zero.exe");
        fs::write(&file, b"zero-kernel-binary-bytes").unwrap();
        let expected = compute_file_sha256(&file).unwrap();
        assert!(is_lowercase_sha256_hex(&expected));
        assert_eq!(
            verify_file_sha256(&file, &expected, "内核文件").unwrap(),
            expected
        );

        fs::write(&file, b"tampered-binary-bytes").unwrap();
        let err = verify_file_sha256(&file, &expected, "内核文件").unwrap_err();
        assert!(err.message.contains("SHA256 校验失败"));
    }
}
