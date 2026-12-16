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

fn default_remote_rule_format() -> String {
    "auto".to_string()
}

/// Source of a client-owned rule set stored in `AppConfig.user_rule_sets`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UserRuleSetSource {
    /// User-authored local matching entries compiled into a verified `.zrs`.
    Local {
        #[serde(rename = "rulesText")]
        rules_text: String,
    },
    /// User-declared remote rule-set URL (read-only matching payload,
    /// content-addressed via SHA-256).
    Remote {
        url: String,
        #[serde(default = "default_remote_rule_format")]
        format: String,
    },
}

/// Client-owned rule set persisted in singleton `AppConfig.user_rule_sets`.
///
/// Preserved across profile switches and subscription refreshes, and usable by
/// client custom route rules, profile route rules, and DNS dispatch rules.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserRuleSet {
    pub tag: String,
    pub name: String,
    pub source: UserRuleSetSource,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub raw_sha256: Option<String>,
    /// Required for remote formats that can pass through Clash conversion.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clash_conversion_verified: bool,
    #[serde(default)]
    pub artifact_sha256: Option<String>,
    #[serde(default)]
    pub entry_count: Option<u64>,
    #[serde(default)]
    pub last_checked_at_unix_ms: Option<u64>,
    #[serde(default)]
    pub last_updated_at_unix_ms: Option<u64>,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserRuleSetLibrary {
    pub revision: String,
    pub rule_sets: Vec<UserRuleSet>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveUserRuleSetInput {
    pub expected_revision: Option<String>,
    /// Original tag when editing an existing client rule set.
    pub original_tag: Option<String>,
    pub tag: String,
    pub name: String,
    pub source: UserRuleSetSource,
}
