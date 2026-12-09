use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionProfile {
    pub id: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub kernel: String,
    pub format: String,
    pub target_proxy_config_id: Option<String>,
    /// Stable ownership tuple for content projected by a signed plugin. This
    /// namespace is disjoint from manually-created URL subscriptions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_source: Option<ManagedSubscriptionSource>,
    /// Legacy mirror of selector preferences. v0.0.3 owns the authoritative
    /// choices on ProxyConfigProfile; this field remains SDK-compatible.
    #[serde(default)]
    pub policy_selections: BTreeMap<String, String>,
    /// Auto-sync interval in seconds. When `Some` and `enabled`, the
    /// background scheduler will re-sync this subscription once the
    /// interval elapses since `last_sync_at_unix_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_interval_secs: Option<u64>,
    /// Custom User-Agent header sent when fetching this subscription.
    /// When `None`, a sensible default is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Safe User-Agent recorded from the last successful subscription sync.
    /// In auto mode this is the matched preset from `ALL_KNOWN_AUTO_USER_AGENTS`;
    /// in manual mode this is the configured User-Agent. Cleared when `user_agent`
    /// is edited until the next sync completes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_resolved_user_agent: Option<String>,
    /// Whether to fetch this subscription through the local/system proxy.
    /// `None` keeps legacy system-proxy behavior; `Some(false)` forces direct;
    /// `Some(true)` requires an active local or system proxy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    /// Optional bounded node-filter expression applied after parsing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_filter: Option<String>,
    /// Optional provider website URL (`http://` or `https://`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_url: Option<String>,
    /// Persisted decryption password for encrypted subscription payloads.
    /// Never returned across IPC/UI/export boundaries; always call `redacted_for_ui()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decrypt_password: Option<String>,
    /// UI-safe indicator that a decryption password is stored.
    #[serde(default)]
    pub has_decrypt_password: bool,
    /// Whether to reload the running kernel after an update (defaults to `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload_after_update: Option<bool>,
    /// Whether to probe node latency after a successful update (defaults to `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_after_update: Option<bool>,
    /// Whether to send anonymous device headers (`x-hwid`, etc.) when fetching (defaults to `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_device_id: Option<bool>,
    /// Whether to preserve routing rules bundled in the subscription (defaults to `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    /// Whether to prefer the subscription's DNS config over global client DNS (defaults to `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefer_profile_dns: Option<bool>,
    /// Whether to fetch the provider website's favicon as a safe raster data URL during sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
    /// Verified raster favicon data URL (`data:image/<mime>;base64,...`) fetched from the provider origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_icon_data_url: Option<String>,
    /// Number of usable proxy nodes detected during the last sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_count: Option<u32>,
    /// Bytes uploaded through the subscription, parsed from the
    /// `subscription-userinfo` response header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_bytes: Option<u64>,
    /// Aggregate provider-reported usage for managed subscriptions. This is
    /// not an upload/download measurement and must not be presented as one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    /// Subscription expiry, as a Unix timestamp in milliseconds
    /// (converted from the header's seconds value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire_at_unix_ms: Option<u64>,
    pub updated_at_unix_ms: u64,
    pub last_sync_at_unix_ms: Option<u64>,
    pub last_error: Option<String>,
}

impl SubscriptionProfile {
    /// Return a UI/IPC/export-safe copy: strips plaintext `decrypt_password`
    /// while setting `has_decrypt_password`. Idempotent across nested layers.
    pub fn redacted_for_ui(&self) -> Self {
        let mut redacted = self.clone();
        redacted.has_decrypt_password = redacted.has_decrypt_password
            || redacted
                .decrypt_password
                .as_deref()
                .is_some_and(|value| !value.is_empty());
        redacted.decrypt_password = None;
        redacted
    }
}

impl std::fmt::Debug for SubscriptionProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubscriptionProfile")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("url", &self.url)
            .field("enabled", &self.enabled)
            .field("kernel", &self.kernel)
            .field("format", &self.format)
            .field("target_proxy_config_id", &self.target_proxy_config_id)
            .field("managed_source", &self.managed_source)
            .field("policy_selections", &self.policy_selections)
            .field("update_interval_secs", &self.update_interval_secs)
            .field("user_agent", &self.user_agent)
            .field("last_resolved_user_agent", &self.last_resolved_user_agent)
            .field("use_proxy", &self.use_proxy)
            .field("node_filter", &self.node_filter)
            .field("website_url", &self.website_url)
            .field(
                "decrypt_password",
                &self.decrypt_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field("has_decrypt_password", &self.has_decrypt_password)
            .field("reload_after_update", &self.reload_after_update)
            .field("probe_after_update", &self.probe_after_update)
            .field("send_device_id", &self.send_device_id)
            .field("preserve_rules", &self.preserve_rules)
            .field("prefer_profile_dns", &self.prefer_profile_dns)
            .field("fetch_site_icon", &self.fetch_site_icon)
            .field(
                "site_icon_data_url",
                &self
                    .site_icon_data_url
                    .as_ref()
                    .map(|value| format!("<data_url len={}>", value.len())),
            )
            .field("node_count", &self.node_count)
            .field("upload_bytes", &self.upload_bytes)
            .field("download_bytes", &self.download_bytes)
            .field("used_bytes", &self.used_bytes)
            .field("total_bytes", &self.total_bytes)
            .field("expire_at_unix_ms", &self.expire_at_unix_ms)
            .field("updated_at_unix_ms", &self.updated_at_unix_ms)
            .field("last_sync_at_unix_ms", &self.last_sync_at_unix_ms)
            .field("last_error", &self.last_error)
            .finish()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedSubscriptionSource {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Human-readable provider label for display only. It is deliberately
    /// excluded from the ownership namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
}

impl ManagedSubscriptionSource {
    pub fn same_namespace(&self, other: &Self) -> bool {
        self.plugin_id == other.plugin_id
            && self.provider_id == other.provider_id
            && self.remote_subscription_id == other.remote_subscription_id
    }
}

#[derive(Clone, Debug)]
pub struct ManagedSubscriptionApply {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub source_name: String,
    pub subscription_name: String,
    pub content: String,
    pub format: String,
    pub revision: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedSubscriptionUsage {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub expire_at_unix_ms: u64,
}

#[derive(Clone, Debug)]
pub struct ManagedSubscriptionMetadataUpdate {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub usage: ManagedSubscriptionUsage,
}

#[derive(Clone, Debug)]
pub struct ManagedSubscriptionSyncComplete {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub revision: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionUpsert {
    pub id: Option<String>,
    pub name: String,
    pub url: String,
    pub enabled: Option<bool>,
    pub kernel: Option<String>,
    pub format: Option<String>,
    pub target_proxy_config_id: Option<String>,
    pub update_interval_secs: Option<u64>,
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    #[serde(default)]
    pub node_filter: Option<String>,
    #[serde(default)]
    pub website_url: Option<String>,
    #[serde(default)]
    pub decrypt_password: Option<String>,
    #[serde(default)]
    pub clear_decrypt_password: Option<bool>,
    #[serde(default)]
    pub reload_after_update: Option<bool>,
    #[serde(default)]
    pub probe_after_update: Option<bool>,
    #[serde(default)]
    pub send_device_id: Option<bool>,
    #[serde(default)]
    pub preserve_rules: Option<bool>,
    #[serde(default)]
    pub prefer_profile_dns: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
}

impl std::fmt::Debug for SubscriptionUpsert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubscriptionUpsert")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("url", &self.url)
            .field("enabled", &self.enabled)
            .field("kernel", &self.kernel)
            .field("format", &self.format)
            .field("target_proxy_config_id", &self.target_proxy_config_id)
            .field("update_interval_secs", &self.update_interval_secs)
            .field("user_agent", &self.user_agent)
            .field("use_proxy", &self.use_proxy)
            .field("node_filter", &self.node_filter)
            .field("website_url", &self.website_url)
            .field(
                "decrypt_password",
                &self.decrypt_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field("clear_decrypt_password", &self.clear_decrypt_password)
            .field("reload_after_update", &self.reload_after_update)
            .field("probe_after_update", &self.probe_after_update)
            .field("send_device_id", &self.send_device_id)
            .field("preserve_rules", &self.preserve_rules)
            .field("prefer_profile_dns", &self.prefer_profile_dns)
            .field("fetch_site_icon", &self.fetch_site_icon)
            .finish()
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionRemovalPreview {
    pub subscription_id: String,
    pub target_proxy_config: Option<SubscriptionRemovalTarget>,
    pub managed_rule_set_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionRemovalTarget {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub shared_by_subscription_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionRemovalOutcome {
    pub removed_proxy_config: bool,
    pub removed_managed_rule_set_count: usize,
}

/// Fields that a sync operation may refresh on the stored profile.
/// Kept as a separate struct so the command/service layers stay
/// decoupled from the full `SubscriptionProfile` shape.
#[derive(Clone, Debug, Default)]
pub struct SyncMetadata {
    pub node_count: Option<u32>,
    pub upload_bytes: Option<u64>,
    pub download_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_at_unix_ms: Option<u64>,
    pub site_icon_data_url: Option<String>,
    pub last_resolved_user_agent: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal legacy payload as persisted before the failed-node pruning
    /// option was removed. The extra camelCase key must be ignored.
    fn legacy_profile_json() -> serde_json::Value {
        serde_json::json!({
            "id": "sub-legacy",
            "name": "Legacy",
            "url": "https://example.com/sub",
            "enabled": true,
            "kernel": "zero",
            "format": "auto",
            "targetProxyConfigId": null,
            "updatedAtUnixMs": 1,
            "lastSyncAtUnixMs": null,
            "lastError": null,
            "probeAfterUpdate": true,
            "removeFailedNodesAfterProbe": true
        })
    }

    #[test]
    fn legacy_profile_with_removed_probe_option_deserializes() {
        let profile: SubscriptionProfile =
            serde_json::from_value(legacy_profile_json()).expect("legacy payload must deserialize");
        assert_eq!(profile.id, "sub-legacy");
        assert_eq!(profile.probe_after_update, Some(true));
    }

    #[test]
    fn legacy_upsert_with_removed_probe_option_deserializes() {
        let upsert: SubscriptionUpsert = serde_json::from_value(serde_json::json!({
            "id": null,
            "name": "Legacy",
            "url": "https://example.com/sub",
            "probeAfterUpdate": true,
            "removeFailedNodesAfterProbe": true
        }))
        .expect("legacy upsert payload must deserialize");
        assert_eq!(upsert.name, "Legacy");
        assert_eq!(upsert.probe_after_update, Some(true));
    }

    #[test]
    fn reserialized_profile_drops_removed_probe_option() {
        let profile: SubscriptionProfile =
            serde_json::from_value(legacy_profile_json()).expect("legacy payload must deserialize");
        let json = serde_json::to_value(&profile).expect("profile must serialize");
        assert!(json.get("removeFailedNodesAfterProbe").is_none());
        assert!(json.get("probeAfterUpdate").is_some());
    }
}
