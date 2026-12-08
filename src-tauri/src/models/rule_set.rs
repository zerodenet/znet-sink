//! Content-addressed ZRS rule artifact and built-in read-only rule-set models.

use serde::{Deserialize, Serialize};

/// Metadata for a verified ZRS binary stored at
/// `<data_dir>/rule-artifacts/<sha256>.zrs`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleArtifactMeta {
    pub sha256: String,
    pub file_size: u64,
    pub crc32: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub entry_count: u64,
    pub created_at_unix_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetProvenance {
    pub repository: String,
    pub revision: String,
    pub license: String,
    pub source_url: String,
    pub source_sha256: String,
    pub ir_sha256: String,
}

/// Read-only built-in rule set available to be explicitly referenced by any
/// `ProxyConfig`. Built-in rule sets are never implicitly injected globally.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinRuleSet {
    pub id: String,
    pub name: String,
    pub artifact_sha256: String,
    pub entry_count: u64,
    pub provenance: RuleSetProvenance,
    pub updated_at_unix_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetUpdateSummary {
    pub total: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub errors: Vec<String>,
}
