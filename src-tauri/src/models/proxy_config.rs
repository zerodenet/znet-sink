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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    /// Persisted per-configuration DNS source preference (`auto` | `use-client`
    /// | `use-profile`). Stored outside `content` so subscription refreshes and
    /// plugin-managed syncs preserve user intent.
    #[serde(default)]
    pub dns_preference: ProxyDnsPreference,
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
        self.content.is_some()
    }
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
    Uri,
}

impl SubscriptionFormat {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "zero" | "zero-base64-json" | "base64-json" => Self::ZeroBase64Json,
            "clash" | "clash-yaml" | "yaml" | "clash-base64-yaml" => Self::ClashYaml,
            "uri" => Self::Uri,
            _ => Self::Auto,
        }
    }
}

/// Decryption input is stored with the private configuration row; never debug-log it.
/// IPC callers get a redacted copy, not this value.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct SubscriptionSecret(pub String);

impl std::fmt::Debug for SubscriptionSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionOptions {
    pub url: String,
    /// Whether scheduled automatic refresh is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Apply refreshed material only when this configuration is still active.
    #[serde(default = "default_true")]
    pub reload_after_update: bool,
    /// The host persisted intent before attempting an active refresh. This is
    /// not a runtime receipt and cannot be cleared by reading current identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_apply: Option<SubscriptionApplyPending>,
    /// Refresh interval in seconds. `0` means manual refresh only; otherwise `>= 60`.
    #[serde(default)]
    pub update_interval_secs: u64,
    #[serde(default)]
    pub format: SubscriptionFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_filter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_after_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_device_id: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_icon_data_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_resolved_user_agent: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "decryptPassword"
    )]
    pub decrypt_secret: Option<SubscriptionSecret>,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        rename = "hasDecryptPassword"
    )]
    pub has_decrypt_secret: bool,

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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubscriptionApplyPending {
    pub candidate_revision: u64,
    pub started_at_unix_ms: u64,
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateProxyConfigInput {
    pub name: String,
    pub content: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateProxyConfigInput {
    pub id: String,
    pub name: Option<String>,
    pub content: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    pub subscription: Option<SubscriptionOptionsPatch>,
    pub expected_revision: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportProxyConfigInput {
    pub name: String,
    pub content: Option<String>,
    pub path: Option<String>,
    #[serde(default = "default_true")]
    pub preserve_rules: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddSubscriptionInput {
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub reload_after_update: bool,
    #[serde(default)]
    pub update_interval_secs: u64,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_filter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_after_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_device_id: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
    #[serde(rename = "decryptPassword")]
    pub decrypt_secret: Option<SubscriptionSecret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubscriptionOptionsPatch {
    pub url: Option<String>,
    pub enabled: Option<bool>,
    pub reload_after_update: Option<bool>,
    pub update_interval_secs: Option<u64>,
    pub format: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable_user_agent")]
    pub user_agent: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_filter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_after_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_device_id: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
    #[serde(rename = "decryptPassword")]
    pub decrypt_secret: Option<SubscriptionSecret>,
    #[serde(rename = "clearDecryptPassword")]
    pub clear_decrypt_secret: Option<bool>,
}

fn deserialize_nullable_user_agent<'de, D>(value: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(value).map(Some)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveProxyConfigInput {
    pub id: String,
    pub expected_revision: Option<u64>,
    pub expected_active: Option<bool>,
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

#[cfg(test)]
mod subscription_option_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn v2_subscription_reload_distinguishes_omitted_and_explicit_off() {
        let default: AddSubscriptionInput = serde_json::from_value(json!({
            "name": "Example", "url": "https://example.invalid/sub"
        }))
        .unwrap();
        assert!(default.reload_after_update);
        let input: AddSubscriptionInput = serde_json::from_value(json!({
            "name": "Example", "url": "https://example.invalid/sub", "reloadAfterUpdate": false
        }))
        .unwrap();
        assert!(!input.reload_after_update);
        let absent: SubscriptionOptionsPatch = serde_json::from_value(json!({})).unwrap();
        assert_eq!(absent.reload_after_update, None);
        let off: SubscriptionOptionsPatch =
            serde_json::from_value(json!({"reloadAfterUpdate": false})).unwrap();
        assert_eq!(off.reload_after_update, Some(false));
        let opts: SubscriptionOptions = serde_json::from_value(json!({"url": input.url})).unwrap();
        assert!(opts.reload_after_update);
    }

    #[test]
    fn v2_options_distinguish_clearing_ua_and_reject_old_target_binding() {
        let absent: SubscriptionOptionsPatch = serde_json::from_value(json!({})).unwrap();
        assert_eq!(absent.user_agent, None);
        let cleared: SubscriptionOptionsPatch =
            serde_json::from_value(json!({"userAgent": null})).unwrap();
        assert_eq!(cleared.user_agent, Some(None));
        assert!(serde_json::from_value::<AddSubscriptionInput>(json!({
            "url": "https://example.invalid/source", "name": "X", "targetProxyConfigId": "legacy"
        }))
        .is_err());
    }
}
