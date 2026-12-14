//! Content-addressed ZRS rule-set artifact cache & remote fetcher.
//!
//! All compiled rule artifacts are stored by their verified SHA-256 content
//! digest under `<data_dir>/rule-artifacts/<sha256>.zrs`.
//!
//! Guarantees:
//! - Identical remote or built-in rule sets are deduplicated across all
//!   `ProxyConfig` instances without sharing mutable business state.
//! - Deleting a `ProxyConfig` never removes artifacts referenced by other
//!   configurations; garbage collection runs safely against the full set of
//!   live references.
//! - Remote rule sets are strictly read-only; local mutation of remote matching
//!   data is rejected.
//! - Download, parse, compile, or checksum verification failures preserve the
//!   previous valid `artifact_sha256`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zero_rule::protocol::{decode_json, encode_json};
use zero_rule::zrs::{encode, verify, RuleSetMetadata, VerifyMode};
use zero_rule::RuleSetCompiler;
use znet_client_capabilities::network::Validators;
use znet_client_capabilities::{files, host};
use znet_client_core::capability::Manager as CapabilityManager;

use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::{ProxyConfig, ProxyRuleSet, ProxyRuleSetSource};
use crate::models::rule_set::{BuiltinRuleSet, RuleArtifactMeta, UserRuleSet};
use crate::services::app_database::AppDatabase;
use crate::services::common::now_unix_ms;
use crate::services::subscription_parser::RemoteRuleSetRef;

const MAX_RULE_INPUT_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));

pub fn artifacts_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("rule-artifacts")
}

pub fn artifact_path(data_dir: &Path, sha256: &str) -> PathBuf {
    artifacts_dir(data_dir).join(format!("{sha256}.zrs"))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn is_valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Verify an existing content-addressed `.zrs` artifact on disk.
pub fn verify_cached_artifact(data_dir: &Path, sha256: &str) -> AppResult<PathBuf> {
    if !is_valid_sha256(sha256) {
        return Err(AppError::invalid_argument(format!(
            "invalid rule artifact sha256 '{sha256}'"
        )));
    }
    let path = artifact_path(data_dir, sha256);
    let bytes = fs::read(&path).map_err(|error| {
        AppError::internal(format!(
            "rule artifact '{sha256}' is missing or unreadable: {error}"
        ))
    })?;
    if sha256_hex(&bytes) != sha256 {
        return Err(AppError::internal(format!(
            "rule artifact '{sha256}' failed content digest verification"
        )));
    }
    verify(&bytes, VerifyMode::FullChecksum).map_err(|error| {
        AppError::internal(format!(
            "rule artifact '{sha256}' failed ZRS checksum verification: {error}"
        ))
    })?;
    Ok(path)
}

/// Atomically store verified ZRS bytes under `<data_dir>/rule-artifacts/<sha256>.zrs`
/// and record metadata in SQLite. If the exact verified artifact already exists,
/// reuses it immediately without rewriting.
pub fn store_verified_zrs(
    db: &AppDatabase,
    capabilities: &CapabilityManager,
    zrs_bytes: &[u8],
) -> AppResult<RuleArtifactMeta> {
    if zrs_bytes.len() > MAX_RULE_INPUT_BYTES {
        return Err(AppError::invalid_argument(
            "ZRS rule artifact exceeds 64 MiB",
        ));
    }
    let metadata: RuleSetMetadata = verify(zrs_bytes, VerifyMode::FullChecksum).map_err(|e| {
        AppError::invalid_argument(format!("ZRS artifact verification failed: {e}"))
    })?;
    let digest = sha256_hex(zrs_bytes);
    let data_dir = db.data_dir();
    if verify_cached_artifact(data_dir, &digest).is_err() {
        let target = files::Publication::from_host_path(artifact_path(data_dir, &digest));
        let failure = |error| {
            AppError::internal(format!(
                "failed to publish ZRS artifact '{digest}': {error}"
            ))
        };
        let lease = host::operation(
            capabilities,
            "builtin.rules",
            target.permission(),
            1,
            zrs_bytes.len(),
            Duration::from_secs(30),
        )
        .map_err(failure)?;
        match files::publish(&lease, &target, zrs_bytes, MAX_RULE_INPUT_BYTES) {
            Ok(resource) => {
                resource.take(&lease).map_err(failure)?;
                verify_cached_artifact(data_dir, &digest)?;
            }
            // A concurrent writer may have won. Never mask a denied lease.
            Err(error @ znet_client_core::capability::Error::Transport) => {
                lease.check(None).map_err(failure)?;
                verify_cached_artifact(data_dir, &digest).map_err(|_| failure(error))?;
            }
            Err(error) => return Err(failure(error)),
        }
    }

    let meta = RuleArtifactMeta {
        sha256: digest,
        file_size: metadata.file_size,
        crc32: metadata.body_checksum,
        major_version: metadata.major_version,
        minor_version: metadata.minor_version,
        entry_count: metadata.entry_count(),
        created_at_unix_ms: now_unix_ms(),
    };
    db.upsert_rule_artifact(&meta)?;
    Ok(meta)
}

/// Compile raw remote rule text/binary into verified ZRS bytes.
pub fn compile_rule_payload(
    raw_bytes: &[u8],
    format: &str,
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<Vec<u8>> {
    if raw_bytes.len() > MAX_RULE_INPUT_BYTES {
        return Err(AppError::invalid_argument("rule source exceeds 64 MiB"));
    }
    let fmt = format.trim().to_ascii_lowercase();
    if fmt == "zrs" {
        verify(raw_bytes, VerifyMode::FullChecksum).map_err(|e| {
            AppError::invalid_argument(format!("invalid precompiled ZRS rule set: {e}"))
        })?;
        return Ok(raw_bytes.to_vec());
    }
    let text = std::str::from_utf8(raw_bytes).map_err(|e| {
        AppError::invalid_argument(format!("rule source must be valid UTF-8 text: {e}"))
    })?;
    let semantic_ir = convert_rule_text(text, &fmt, display_name, skip_process_rules)?;
    compile_ir_to_zrs(&semantic_ir)
}

pub fn compile_ir_to_zrs(semantic_ir: &Value) -> AppResult<Vec<u8>> {
    let ir_bytes = serde_json::to_vec(semantic_ir)
        .map_err(|e| AppError::internal(format!("failed to serialize Zero Rule IR: {e}")))?;
    let source = decode_json(&ir_bytes)
        .map_err(|e| AppError::invalid_argument(format!("invalid Zero Rule IR: {e}")))?;
    let (compiled, _) = RuleSetCompiler
        .compile(source)
        .map_err(|e| AppError::invalid_argument(format!("rule compilation failed: {e}")))?;
    let bytes =
        encode(&compiled).map_err(|e| AppError::internal(format!("ZRS encoding failed: {e}")))?;
    verify(&bytes, VerifyMode::FullChecksum)
        .map_err(|e| AppError::internal(format!("ZRS verification failed: {e}")))?;
    Ok(bytes)
}

pub fn convert_rule_text(
    content: &str,
    format: &str,
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<Value> {
    match format {
        "zero-rule-ir-v1" | "json" => {
            let value = serde_json::from_str(content).map_err(|e| {
                AppError::invalid_argument(format!("Zero Rule IR JSON is invalid: {e}"))
            })?;
            canonical_ir(value, display_name)
        }
        "clash-classical-yaml" | "clash" | "yaml" => {
            convert_clash_classical(content, display_name, skip_process_rules)
        }
        "" | "auto" => serde_json::from_str(content)
            .ok()
            .and_then(|value| canonical_ir(value, display_name).ok())
            .map(Ok)
            .unwrap_or_else(|| convert_clash_classical(content, display_name, skip_process_rules)),
        other => Err(AppError::invalid_argument(format!(
            "unsupported rule-set format '{other}'"
        ))),
    }
}

fn canonical_ir(mut value: Value, display_name: &str) -> AppResult<Value> {
    value["name"] = json!(display_name);
    let bytes = serde_json::to_vec(&value)
        .map_err(|e| AppError::invalid_argument(format!("invalid semantic rules: {e}")))?;
    let rule_set = decode_json(&bytes)
        .map_err(|e| AppError::invalid_argument(format!("invalid Zero Rule IR: {e}")))?;
    let canonical = encode_json(&rule_set)
        .map_err(|e| AppError::internal(format!("failed to encode Zero Rule IR: {e}")))?;
    serde_json::from_slice(&canonical)
        .map_err(|e| AppError::internal(format!("failed to materialize Zero Rule IR: {e}")))
}

fn convert_clash_classical(
    content: &str,
    display_name: &str,
    skip_process_rules: bool,
) -> AppResult<Value> {
    let yaml: Value = serde_yaml::from_str(content)
        .map_err(|e| AppError::invalid_argument(format!("Clash rule YAML is invalid: {e}")))?;
    let payload = yaml
        .get("payload")
        .and_then(Value::as_array)
        .or_else(|| yaml.as_array())
        .ok_or_else(|| AppError::invalid_argument("Clash rules must contain a payload array"))?;
    let mut rules = Vec::with_capacity(payload.len());
    for entry in payload {
        let raw = entry
            .as_str()
            .ok_or_else(|| AppError::invalid_argument("Clash payload entries must be strings"))?;
        let mut parts = raw.split(',').map(str::trim);
        let source_type = parts.next().unwrap_or("").to_ascii_uppercase();
        let value = parts
            .next()
            .ok_or_else(|| AppError::invalid_argument(format!("Clash rule has no value: {raw}")))?;
        let rule_type = match source_type.as_str() {
            "DOMAIN" => "domain_exact",
            "DOMAIN-SUFFIX" => "domain_suffix",
            "DOMAIN-KEYWORD" => "domain_keyword",
            "IP-CIDR" => "ipv4_cidr",
            "IP-CIDR6" => "ipv6_cidr",
            "PROCESS-NAME" if skip_process_rules => continue,
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "unsupported Clash rule type '{source_type}'; conversion is strict"
                )));
            }
        };
        rules.push(json!({ "type": rule_type, "value": value }));
    }
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
}

/// Fetch and update a single remote `ProxyRuleSet` using ETag / Last-Modified
/// and SHA-256 content addressing.
///
/// On failure, preserves the previous valid `artifact_sha256` and returns `Err`.
/// Returns `Ok(true)` if the artifact changed, `Ok(false)` if unchanged/reused.
pub async fn refresh_remote_rule_set(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    rule_set: &mut ProxyRuleSet,
) -> AppResult<bool> {
    refresh_remote_rule_set_routed(capabilities, db, rule_set, None).await
}

pub(crate) async fn refresh_subscription_rule_set(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    rule_set: &mut ProxyRuleSet,
    route: super::proxy_config::RouteResolver,
) -> AppResult<bool> {
    refresh_remote_rule_set_routed(capabilities, db, rule_set, Some(route)).await
}

async fn refresh_remote_rule_set_routed(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    rule_set: &mut ProxyRuleSet,
    route: Option<super::proxy_config::RouteResolver>,
) -> AppResult<bool> {
    let (url, format, user_agent) = match &rule_set.source {
        ProxyRuleSetSource::Remote {
            url,
            format,
            user_agent,
            ..
        } => (url.clone(), format.clone(), user_agent.clone()),
        ProxyRuleSetSource::Builtin { .. } => {
            return Err(AppError::invalid_argument(
                "built-in rule sets are updated via the built-in catalog",
            ));
        }
        ProxyRuleSetSource::Local => {
            return Err(AppError::invalid_argument(
                "local rule sets do not have a remote URL",
            ));
        }
    };

    let data_dir = db.data_dir().to_path_buf();
    let has_valid_existing = rule_set
        .artifact_sha256
        .as_deref()
        .is_some_and(|sha| verify_cached_artifact(&data_dir, sha).is_ok());

    let validator = if has_valid_existing {
        Validators {
            etag: rule_set.etag.clone(),
            last_modified: rule_set.last_modified.clone(),
        }
    } else {
        Validators::default()
    };

    let ua = user_agent
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(DEFAULT_USER_AGENT)
        .to_string();
    let tag = rule_set.tag.clone();

    let publisher = capabilities.clone();
    let response = tokio::task::spawn_blocking(move || {
        let lease = znet_client_capabilities::subscription::web_read(
            &capabilities,
            "builtin.rules",
            MAX_RULE_INPUT_BYTES,
        )
        .map_err(|e| AppError::internal(format!("rule fetch capability unavailable: {e}")))?;
        use znet_client_capabilities::network;
        let response = if let Some(route) = route {
            network::get_conditional_in_batch_with_route_resolver_headers_and_policy(
                &lease,
                &url,
                &ua,
                MAX_RULE_INPUT_BYTES,
                &["etag", "last-modified"],
                &validator,
                &Default::default(),
                network::TargetAddressPolicy::PublicDomainsAllowProxied,
                None,
                |hop| route(hop),
            )
            .map_err(|_| AppError::internal(format!("failed to download rule set '{tag}'")))?
        } else {
            network::get_conditional(
                &lease,
                &url,
                &ua,
                MAX_RULE_INPUT_BYTES,
                &["etag", "last-modified"],
                &validator,
            )
            .map_err(|_| AppError::internal(format!("failed to download rule set '{tag}'")))?
        };
        let response = response
            .take(&lease)
            .map_err(|_| AppError::internal(format!("failed to read rule set '{tag}'")))?;
        Ok::<_, AppError>(response)
    })
    .await
    .map_err(|e| AppError::internal(format!("rule fetch task panicked: {e}")))??;

    let now = now_unix_ms();
    rule_set.last_checked_at_unix_ms = Some(now);
    rule_set.read_only = true;
    let etag = response.headers.get("etag").cloned();
    let last_modified = response.headers.get("last-modified").cloned();

    if response.status == 304 {
        if !has_valid_existing || !response.sent_conditional_headers {
            return Err(AppError::invalid_argument(
                "rule set returned an unverified 304 response",
            ));
        }
        if etag.is_some() {
            rule_set.etag = etag;
        }
        if last_modified.is_some() {
            rule_set.last_modified = last_modified;
        }
        rule_set.last_error = None;
        return Ok(false);
    }

    let raw_digest = sha256_hex(&response.body);
    if has_valid_existing && rule_set.raw_sha256.as_deref() == Some(raw_digest.as_str()) {
        rule_set.etag = etag.or(rule_set.etag.clone());
        rule_set.last_modified = last_modified.or(rule_set.last_modified.clone());
        rule_set.last_error = None;
        return Ok(false);
    }

    let zrs_bytes = compile_rule_payload(&response.body, &format, &rule_set.name, true)?;
    let meta = store_verified_zrs(&db, &publisher, &zrs_bytes)?;
    let changed = rule_set.artifact_sha256.as_deref() != Some(meta.sha256.as_str());
    rule_set.etag = etag;
    rule_set.last_modified = last_modified;
    rule_set.raw_sha256 = Some(raw_digest);
    rule_set.artifact_sha256 = Some(meta.sha256);
    rule_set.entry_count = Some(meta.entry_count);
    rule_set.last_updated_at_unix_ms = Some(now);
    rule_set.last_error = None;
    Ok(changed)
}

// Validators, raw digests and fallback artifacts all belong to one source.
fn same_remote_source(entry: &ProxyRuleSet, remote: &RemoteRuleSetRef) -> bool {
    entry.tag == remote.tag
        && matches!(&entry.source, ProxyRuleSetSource::Remote { url, format, .. }
            if url == &remote.url && format == &remote.format)
}

/// Synchronize all remote rule sets declared by a parsed subscription against
/// existing `ProxyRuleSet` cache metadata. Preserves previous valid artifact
/// digests on failure; fails closed if a newly referenced rule set has never
/// produced a valid artifact.
pub async fn sync_remote_rule_sets_for_config(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    refs: &[RemoteRuleSetRef],
    existing: &[ProxyRuleSet],
) -> AppResult<(Vec<ProxyRuleSet>, usize)> {
    sync_remote_rule_sets_for_config_observed(capabilities, db, refs, existing, &|_, _| {}, None)
        .await
}

pub(crate) async fn sync_remote_rule_sets_for_config_observed(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    refs: &[RemoteRuleSetRef],
    existing: &[ProxyRuleSet],
    progress: &(dyn Fn(usize, usize) + Sync),
    route: Option<super::proxy_config::RouteResolver>,
) -> AppResult<(Vec<ProxyRuleSet>, usize)> {
    let mut result = Vec::with_capacity(refs.len());
    if !refs.is_empty() {
        progress(0, refs.len());
    }
    let mut updated_count = 0usize;

    for remote in refs {
        let mut entry = existing
            .iter()
            .find(|item| same_remote_source(item, remote))
            .cloned()
            .unwrap_or_else(|| ProxyRuleSet {
                tag: remote.tag.clone(),
                name: remote.tag.clone(),
                source: ProxyRuleSetSource::Remote {
                    url: remote.url.clone(),
                    format: remote.format.clone(),
                    update_interval_secs: remote.update_interval_secs,
                    user_agent: None,
                },
                read_only: true,
                etag: None,
                last_modified: None,
                raw_sha256: None,
                artifact_sha256: None,
                entry_count: None,
                last_checked_at_unix_ms: None,
                last_updated_at_unix_ms: None,
                last_error: None,
            });
        entry.source = ProxyRuleSetSource::Remote {
            url: remote.url.clone(),
            format: remote.format.clone(),
            update_interval_secs: remote.update_interval_secs,
            user_agent: None,
        };
        entry.read_only = true;

        match refresh_remote_rule_set_routed(
            capabilities.clone(),
            db.clone(),
            &mut entry,
            route.clone(),
        )
        .await
        {
            Ok(changed) => {
                if changed {
                    updated_count += 1;
                }
            }
            Err(error) => {
                entry.last_error = Some(error.message.clone());
                let has_fallback = entry
                    .artifact_sha256
                    .as_deref()
                    .is_some_and(|sha| verify_cached_artifact(db.data_dir(), sha).is_ok());
                if !has_fallback {
                    return Err(AppError::internal(format!(
                        "failed to prepare required remote rule set '{}': {}",
                        remote.tag, error.message
                    )));
                }
            }
        }
        result.push(entry);
        progress(result.len(), refs.len());
    }

    Ok((result, updated_count))
}

/// Garbage-collect unreferenced `.zrs` files from `<data_dir>/rule-artifacts/`
/// and SQLite `rule_artifacts` table. Must only be called when no kernel holds
/// stale `.zrs` mappings (e.g., at startup before starting Zero).
pub fn gc_unreferenced_artifacts(
    db: &AppDatabase,
    configs: &[ProxyConfig],
    user_rule_sets: &[UserRuleSet],
    builtins: &[BuiltinRuleSet],
) -> AppResult<usize> {
    let mut keep = HashSet::new();
    for cfg in configs {
        for rs in &cfg.rule_sets {
            if let Some(sha) = &rs.artifact_sha256 {
                keep.insert(sha.clone());
            }
        }
    }
    for rs in user_rule_sets {
        if let Some(sha) = &rs.artifact_sha256 {
            keep.insert(sha.clone());
        }
    }
    for b in builtins {
        keep.insert(b.artifact_sha256.clone());
    }

    let removed_db = db.prune_rule_artifacts(&keep)?;
    let mut removed_files = 0usize;
    let dir = artifacts_dir(db.data_dir());
    if dir.exists() {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("zrs") {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                    if !keep.contains(stem) && fs::remove_file(&path).is_ok() {
                        removed_files += 1;
                    }
                }
            }
        }
    }
    Ok(removed_files.max(removed_db.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_clash_yaml() -> &'static [u8] {
        b"payload:\n  - DOMAIN-SUFFIX,example.com\n  - IP-CIDR,192.0.2.0/24\n"
    }

    #[test]
    fn same_bytes_cannot_reuse_text_validation_for_zrs_or_a_new_url() {
        let raw = sample_clash_yaml();
        let mut remote = RemoteRuleSetRef {
            tag: "ads".into(),
            url: "https://example.invalid/rules".into(),
            format: "clash-classical-yaml".into(),
            update_interval_secs: None,
        };
        let zrs = compile_rule_payload(raw, &remote.format, "ads", true).unwrap();
        let cached = ProxyRuleSet {
            tag: remote.tag.clone(),
            name: remote.tag.clone(),
            source: ProxyRuleSetSource::Remote {
                url: remote.url.clone(),
                format: remote.format.clone(),
                update_interval_secs: None,
                user_agent: None,
            },
            read_only: true,
            etag: Some("old".into()),
            last_modified: None,
            raw_sha256: Some(sha256_hex(raw)),
            artifact_sha256: Some(sha256_hex(&zrs)),
            entry_count: None,
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        };
        remote.update_interval_secs = Some(3600);
        assert!(same_remote_source(&cached, &remote));
        remote.format = "zrs".into();
        assert!(!same_remote_source(&cached, &remote));
        assert!(compile_rule_payload(raw, &remote.format, "ads", true).is_err());
        assert!(compile_rule_payload(&zrs, &remote.format, "ads", true).is_ok());
        remote.format = "clash-classical-yaml".into();
        remote.url.push_str("-new");
        assert!(!same_remote_source(&cached, &remote));
    }

    #[test]
    fn sha256_content_addressing_deduplicates_across_configs() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();

        let zrs_a =
            compile_rule_payload(sample_clash_yaml(), "clash-classical-yaml", "ads", true).unwrap();
        let zrs_b =
            compile_rule_payload(sample_clash_yaml(), "clash-classical-yaml", "ads", true).unwrap();
        let manager = CapabilityManager::default();
        let meta_a = store_verified_zrs(&db, &manager, &zrs_a).unwrap();
        let meta_b = store_verified_zrs(&db, &manager, &zrs_b).unwrap();
        assert_eq!(manager.operations().len(), 1);
        assert_eq!(manager.operations()[0].capability, "file.publish");

        assert_eq!(meta_a.sha256, meta_b.sha256);
        assert!(artifact_path(dir.path(), &meta_a.sha256).exists());
        assert_eq!(db.list_rule_artifacts().unwrap().len(), 1);
    }

    #[test]
    fn cache_rejects_bad_bytes_and_denied_publication_then_repairs_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let manager = CapabilityManager::default();
        let zrs = compile_rule_payload(sample_clash_yaml(), "clash", "ads", true).unwrap();
        let digest = sha256_hex(&zrs);
        let target = artifact_path(dir.path(), &digest);
        let mut damaged = zrs.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert!(store_verified_zrs(&db, &manager, &damaged).is_err());
        assert!(manager.operations().is_empty());
        assert!(db.list_rule_artifacts().unwrap().is_empty());

        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, &damaged).unwrap();
        let closed = CapabilityManager::default();
        closed.shutdown();
        assert!(store_verified_zrs(&db, &closed, &zrs).is_err());
        assert_eq!(fs::read(&target).unwrap(), damaged);
        assert!(db.list_rule_artifacts().unwrap().is_empty());

        store_verified_zrs(&db, &manager, &zrs).unwrap();
        assert_eq!(verify_cached_artifact(dir.path(), &digest).unwrap(), target);
        assert_eq!(fs::read(&target).unwrap(), zrs);
        assert_eq!(db.list_rule_artifacts().unwrap()[0].sha256, digest);
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn failed_publication_cleans_staging_without_recording_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let manager = CapabilityManager::default();
        let zrs = compile_rule_payload(sample_clash_yaml(), "clash", "ads", true).unwrap();
        let target = artifact_path(dir.path(), &sha256_hex(&zrs));
        fs::create_dir_all(&target).unwrap();
        assert!(store_verified_zrs(&db, &manager, &zrs).is_err());
        assert_eq!(manager.operations()[0].capability, "file.publish");
        assert!(target.is_dir());
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
        assert!(db.list_rule_artifacts().unwrap().is_empty());
    }

    #[test]
    fn gc_preserves_artifacts_still_referenced_by_other_configs() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();

        let zrs = compile_rule_payload(sample_clash_yaml(), "clash-classical-yaml", "shared", true)
            .unwrap();
        let meta = store_verified_zrs(&db, &Default::default(), &zrs).unwrap();

        let remaining_config = ProxyConfig {
            preserve_rules: None,
            id: "cfg-b".into(),
            name: "B".into(),
            position: 0,
            content: None,
            subscription: None,
            selections: Default::default(),
            rule_sets: vec![ProxyRuleSet {
                tag: "shared".into(),
                name: "shared".into(),
                source: ProxyRuleSetSource::Remote {
                    url: "https://example.invalid/rules.yaml".into(),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                },
                read_only: true,
                etag: None,
                last_modified: None,
                raw_sha256: None,
                artifact_sha256: Some(meta.sha256.clone()),
                entry_count: Some(meta.entry_count),
                last_checked_at_unix_ms: None,
                last_updated_at_unix_ms: None,
                last_error: None,
            }],
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };

        // GC with cfg-b still referencing the artifact must NOT remove it.
        let removed = gc_unreferenced_artifacts(&db, &[remaining_config], &[], &[]).unwrap();
        assert_eq!(removed, 0);
        assert!(verify_cached_artifact(dir.path(), &meta.sha256).is_ok());

        // GC with a client user_rule_set referencing the artifact must NOT remove it.
        let user_rs = UserRuleSet {
            tag: "corp".into(),
            name: "Corp".into(),
            source: crate::models::rule_set::UserRuleSetSource::Local {
                rules_text: "example.com".into(),
            },
            etag: None,
            last_modified: None,
            raw_sha256: None,
            artifact_sha256: Some(meta.sha256.clone()),
            entry_count: Some(meta.entry_count),
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        };
        let removed = gc_unreferenced_artifacts(&db, &[], &[user_rs], &[]).unwrap();
        assert_eq!(removed, 0);
        assert!(verify_cached_artifact(dir.path(), &meta.sha256).is_ok());

        // GC with no references removes the file and DB record.
        let removed = gc_unreferenced_artifacts(&db, &[], &[], &[]).unwrap();
        assert_eq!(removed, 1);
        assert!(!artifact_path(dir.path(), &meta.sha256).exists());
    }
}
