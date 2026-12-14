//! Read-only built-in rule-set library.
//!
//! Installs embedded precompiled `.zrs` assets into the content-addressed
//! `<data_dir>/rule-artifacts/<sha256>.zrs` cache. Built-in rule sets are NEVER
//! implicitly injected globally; users explicitly reference them from a
//! `ProxyConfig`'s routing rules and `rule_sets` list.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use zero_rule::zrs::{verify, VerifyMode};

use crate::errors::{AppError, AppResult};
use crate::models::rule_set::{BuiltinRuleSet, RuleSetProvenance};
use crate::services::app_database::AppDatabase;
use crate::services::rule_artifact;

const MANIFEST_JSON: &str = include_str!("../../resources/builtin-rules/manifest.json");

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema: String,
    version: u32,
    generated_at_unix_ms: u64,
    source_repository: String,
    source_commit: String,
    source_license: String,
    assets: Vec<ManifestAsset>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestAsset {
    id: String,
    name: String,
    zrs_file: String,
    source_url: String,
    source_sha256: String,
    ir_sha256: String,
    zrs_checksum: u32,
    zrs_sha256: String,
    zrs_file_size: u64,
    entry_count: u64,
}

pub(crate) const SUBSCRIPTION_TAG_PRIVATE_IP: &str = "znet-builtin-private-ip";
pub(crate) const SUBSCRIPTION_TAG_CN_IP: &str = "znet-builtin-cn-ip";
pub(crate) const SUBSCRIPTION_TAG_CN_DOMAIN: &str = "znet-builtin-cn-domain";
pub(crate) const SUBSCRIPTION_TAG_GFW_DOMAIN: &str = "znet-builtin-gfw-domain";

pub(crate) fn builtin_id_for_subscription_tag(tag: &str) -> Option<&'static str> {
    match tag {
        SUBSCRIPTION_TAG_PRIVATE_IP => Some("builtin-private-ip"),
        SUBSCRIPTION_TAG_CN_IP => Some("builtin-cn-ip"),
        SUBSCRIPTION_TAG_CN_DOMAIN => Some("builtin-cn-domain"),
        SUBSCRIPTION_TAG_GFW_DOMAIN => Some("builtin-gfw-domain"),
        _ => None,
    }
}

/// Return the expected verified SHA-256 for an embedded built-in rule set ID,
/// allowing pure runtime composition to materialize explicitly referenced
/// built-in rule sets on demand without injecting them globally.
pub fn embedded_artifact_sha256(id: &str) -> Option<String> {
    let manifest: Manifest = serde_json::from_str(MANIFEST_JSON).ok()?;
    manifest
        .assets
        .into_iter()
        .find(|asset| asset.id == id)
        .map(|asset| asset.zrs_sha256)
}

/// Verify and install all embedded built-in ZRS assets into the content-addressed
/// artifact cache, returning the read-only catalog.
pub fn install_embedded_catalog(
    db: &AppDatabase,
    capabilities: &znet_client_core::capability::Manager,
) -> AppResult<Vec<BuiltinRuleSet>> {
    let manifest: Manifest = serde_json::from_str(MANIFEST_JSON)
        .map_err(|error| AppError::internal(format!("invalid built-in rule manifest: {error}")))?;
    if manifest.schema != "znet.builtin-rules/v1" || manifest.version != 2 {
        return Err(AppError::internal("unsupported built-in rule manifest"));
    }

    let mut catalog = Vec::with_capacity(manifest.assets.len());
    for asset in &manifest.assets {
        let zrs_bytes = embedded_file(&asset.zrs_file)?;
        validate_asset(zrs_bytes, asset)?;
        let meta = rule_artifact::store_verified_zrs(db, capabilities, zrs_bytes)?;
        catalog.push(BuiltinRuleSet {
            id: asset.id.clone(),
            name: asset.name.clone(),
            artifact_sha256: meta.sha256,
            entry_count: meta.entry_count,
            provenance: RuleSetProvenance {
                repository: manifest.source_repository.clone(),
                revision: manifest.source_commit.clone(),
                license: manifest.source_license.clone(),
                source_url: asset.source_url.clone(),
                source_sha256: asset.source_sha256.clone(),
                ir_sha256: asset.ir_sha256.clone(),
            },
            updated_at_unix_ms: manifest.generated_at_unix_ms,
        });
    }
    Ok(catalog)
}

fn validate_asset(zrs: &[u8], asset: &ManifestAsset) -> AppResult<()> {
    let sha256 = format!("{:x}", Sha256::digest(zrs));
    if sha256 != asset.zrs_sha256 {
        return Err(AppError::internal(format!(
            "built-in ZRS SHA-256 mismatch: {}",
            asset.id
        )));
    }
    let metadata = verify(zrs, VerifyMode::FullChecksum).map_err(|error| {
        AppError::internal(format!("invalid built-in ZRS '{}': {error}", asset.id))
    })?;
    if metadata.body_checksum != asset.zrs_checksum
        || metadata.file_size != asset.zrs_file_size
        || metadata.entry_count() != asset.entry_count
    {
        return Err(AppError::internal(format!(
            "built-in ZRS metadata mismatch: {}",
            asset.id
        )));
    }
    Ok(())
}

fn embedded_file(name: &str) -> AppResult<&'static [u8]> {
    match name {
        "builtin-private-ip.zrs" => Ok(include_bytes!(
            "../../resources/builtin-rules/builtin-private-ip.zrs"
        )),
        "builtin-cn-domain.zrs" => Ok(include_bytes!(
            "../../resources/builtin-rules/builtin-cn-domain.zrs"
        )),
        "builtin-cn-ip.zrs" => Ok(include_bytes!(
            "../../resources/builtin-rules/builtin-cn-ip.zrs"
        )),
        "builtin-gfw-domain.zrs" => Ok(include_bytes!(
            "../../resources/builtin-rules/builtin-gfw-domain.zrs"
        )),
        _ => Err(AppError::internal(format!(
            "built-in rule resource is not embedded: {name}"
        ))),
    }
}
