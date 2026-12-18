//! Unified `ProxyConfig` domain model.
//!
//! Each `ProxyConfig` is a complete, independent configuration unit.
//! Subscriptions are an optional attribute (`subscription: Option<SubscriptionOptions>`)
//! on a `ProxyConfig` rather than a separate business entity.
//! Plugin-managed subscriptions are likewise `ProxyConfig` instances carrying
//! `managed_source: Option<ManagedSource>`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Minimum independent proxy configuration unit.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub position: u32,
    /// Full Zero kernel configuration JSON (inbounds, outbounds, outbound_groups,
    /// route{rules, rule_sets, final}, runtime{dns}, endpoints).
    /// May be `None` when a newly added subscription failed its initial download.
    #[serde(default)]
    pub content: Option<Value>,
    /// Optional subscription attribute: present for subscription-backed configs,
    /// `None` for ordinary/manual configs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<SubscriptionOptions>,
    /// Authoritative selector choices (`group_tag -> member_tag`).
    #[serde(default)]
    pub selections: BTreeMap<String, String>,
    /// Rule sets declared/referenced by this proxy configuration.
    #[serde(default)]
    pub rule_sets: Vec<ProxyRuleSet>,
    /// Optional per-configuration endpoint enablement/direction preferences.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub endpoint_preferences: BTreeMap<String, EndpointPreference>,
    /// Persisted per-configuration DNS source preference (`auto` | `use-client`
    /// | `use-profile`). Stored outside `content` so subscription refreshes and
    /// plugin-managed syncs preserve user intent.
    #[serde(default)]
    pub dns_preference: ProxyDnsPreference,
    /// Persisted per-configuration proxy mode preference (`rule` | `direct` |
    /// `global` + optional `globalOutbound`). Stored outside `content` so
    /// subscription refreshes, plugin syncs, and sealed managed profiles
    /// preserve user-selected routing mode without mutating source content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_mode: Option<ProxyModePreference>,
    /// UI-only projection flag set by `redact_for_ui` when `content` is
    /// withheld for a sealed managed profile. Never persisted to SQLite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_redacted: Option<bool>,
    /// Optional plugin source provenance & read-only/sealed protection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_source: Option<ManagedSource>,
    /// Monotonic revision used for optimistic concurrency control (CAS).
    #[serde(default = "default_revision")]
    pub revision: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    #[serde(default)]
    pub capabilities: ProxyConfigCapabilities,
}

impl ProxyConfig {
    pub fn is_managed(&self) -> bool {
        self.managed_source.is_some()
    }

    pub fn is_sealed(&self) -> bool {
        self.managed_source.as_ref().is_some_and(|m| m.sealed)
    }

    pub fn is_subscription(&self) -> bool {
        self.subscription.is_some()
    }

    pub fn has_content(&self) -> bool {
        self.content.is_some() || self.content_redacted == Some(true)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyModePreference {
    pub mode: crate::models::gui_core::GuiProxyMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_outbound: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyDnsPreference {
    /// Follow global precedence: explicit client DNS (P1) > profile DNS (P2) > client default (P3).
    #[default]
    Auto,
    /// Explicitly force using client local DNS (`AppConfig.dns`).
    UseClient,
    /// Explicitly prefer this configuration's own `runtime.dns` when declared.
    UseProfile,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SubscriptionFormat {
    #[default]
    Auto,
    ZeroBase64Json,
    ClashYaml,
}

impl SubscriptionFormat {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "zero" | "zero-base64-json" | "base64-json" => Self::ZeroBase64Json,
            "clash" | "clash-yaml" | "yaml" | "clash-base64-yaml" => Self::ClashYaml,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionOptions {
    pub url: String,
    /// Whether scheduled automatic refresh is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Refresh interval in seconds. `0` means manual refresh only; otherwise `>= 60`.
    #[serde(default)]
    pub update_interval_secs: u64,
    #[serde(default)]
    pub format: SubscriptionFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Failure phase for `last_error`: `"download"` | `"parse"` | `"validation"`
    /// | `"rule_set"` | `"runtime_apply_rejected"` | `"runtime_apply_rollback_failed"`
    /// | `"runtime_apply_rollback_unconfirmed"` | `"runtime_apply_non_retryable"`
    /// | `"runtime_apply_unknown"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_phase: Option<String>,
    /// Whether BOTH local storage and kernel runtime were confirmed restored
    /// (or runtime was untouched) after an apply rejection. Never `true` when
    /// kernel runtime rollback failed, is unconfirmed, or could not be proven.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_rolled_back: Option<bool>,
    /// Whether the client reverted its locally persisted `ProxyConfig` record
    /// after an apply failure (independent of kernel runtime rollback).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_local_rolled_back: Option<bool>,
    /// Correlated kernel runtime rollback status (`"not_needed"` | `"restored"`
    /// | `"failed"` | `"unconfirmed"` | `"unknown"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_runtime_rollback_status: Option<String>,
    /// Whether the kernel confirmed that resubmitting a valid config is safe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_retryable: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire_at_unix_ms: Option<u64>,
}

impl SubscriptionOptions {
    pub fn clear_error_state(&mut self) {
        self.last_error = None;
        self.last_error_phase = None;
        self.last_error_rolled_back = None;
        self.last_error_local_rolled_back = None;
        self.last_error_runtime_rollback_status = None;
        self.last_error_retryable = None;
    }
}

/// Plugin ownership metadata attached to a `ProxyConfig`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedSource {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    /// When true, client UI must not display or decrypt raw configuration material.
    #[serde(default)]
    pub sealed: bool,
}

impl ManagedSource {
    pub fn same_namespace(&self, other: &Self) -> bool {
        self.plugin_id == other.plugin_id
            && self.provider_id == other.provider_id
            && self.remote_subscription_id == other.remote_subscription_id
    }
}

/// Rule set entry owned by a specific `ProxyConfig`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyRuleSet {
    pub tag: String,
    pub name: String,
    pub source: ProxyRuleSetSource,
    /// Enforced `true` for remote and built-in rule sets; local modification of
    /// remote rule-set matching payloads is forbidden.
    #[serde(default = "default_true")]
    pub read_only: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_sha256: Option<String>,
    /// Content-addressed ZRS artifact digest (`rule-artifacts/<sha256>.zrs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ProxyRuleSetSource {
    Remote {
        url: String,
        #[serde(default = "default_rule_format")]
        format: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        update_interval_secs: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_agent: Option<String>,
    },
    Builtin {
        id: String,
    },
    Local,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointDirections {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointPreference {
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directions: Option<EndpointDirections>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigCapabilities {
    pub has_proxy_nodes: bool,
    pub has_proxy_groups: bool,
    pub has_route_rules: bool,
    pub has_rule_sets: bool,
    pub has_selector: bool,
    pub has_url_test: bool,
    pub feature_keys: Vec<String>,
}

// ── Operation Request / Response DTOs ──

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProxyConfigInput {
    pub name: String,
    pub content: Value,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProxyConfigInput {
    pub id: String,
    pub name: Option<String>,
    pub content: Option<Value>,
    pub subscription: Option<SubscriptionOptionsPatch>,
    pub expected_revision: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProxyConfigInput {
    pub name: String,
    pub content: Option<String>,
    pub path: Option<String>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddSubscriptionInput {
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub update_interval_secs: u64,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionOptionsPatch {
    pub url: Option<String>,
    pub enabled: Option<bool>,
    pub update_interval_secs: Option<u64>,
    pub format: Option<String>,
    pub user_agent: Option<Option<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveProxyConfigInput {
    pub id: String,
    /// When removing the active config, optionally specify which remaining
    /// config to switch to. If `None`, runtime is stopped and
    /// `active_proxy_config_id` becomes `None`.
    #[serde(default)]
    pub replacement_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveProxyConfigOutcome {
    pub removed_id: String,
    pub was_active: bool,
    pub next_active_id: Option<String>,
    pub stopped_runtime: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProxyConfigOutcome {
    pub config: ProxyConfig,
    pub content_updated: bool,
    pub rule_sets_updated: usize,
    pub apply_outcome: Option<crate::configuration::runtime_apply::ApplyOutcome>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAllOutcome {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub errors: Vec<SyncFailureItem>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFailureItem {
    pub id: String,
    pub name: String,
    pub message: String,
}

/// Plugin SDK managed-config apply payload.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedConfigApplyInput {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub name: String,
    pub url: String,
    pub format: String,
    pub content: String,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub source_name: Option<String>,
    #[serde(default)]
    pub sealed: bool,
    #[serde(default)]
    pub used_bytes: Option<u64>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub expire_at_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedConfigMetadataUpdate {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub used_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_at_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedConfigSyncComplete {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub revision: Option<String>,
}

fn default_revision() -> u64 {
    1
}

fn default_true() -> bool {
    true
}

fn default_rule_format() -> String {
    "auto".to_string()
}
