use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::subscription::ManagedSubscriptionSource;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigProfile {
    pub id: String,
    pub name: String,
    pub kernel: String,
    pub format: String,
    pub path: Option<String>,
    pub content: Option<Value>,
    pub active: bool,
    /// Client selector preferences belong to the configuration, independent of its source.
    #[serde(default)]
    pub policy_selections: std::collections::BTreeMap<String, String>,
    /// Stable plugin ownership for a configuration projected from a managed
    /// subscription. Manual configurations never populate this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_source: Option<ManagedSubscriptionSource>,
    /// Whether routing rules bundled in this configuration should be preserved (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    /// Whether this configuration's bundled DNS should take precedence over global DNS (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefer_profile_dns: Option<bool>,
    pub updated_at_unix_ms: u64,
    /// Creation (or import) time of this configuration. It is written once when
    /// the record is created and never changes afterwards, so renames and
    /// content updates keep the original import time. Legacy records without
    /// the field deserialize to 0 until the storage migration backfills them.
    #[serde(default)]
    pub created_at_unix_ms: u64,
    pub capabilities: ProxyConfigCapabilities,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigUpsert {
    pub id: Option<String>,
    pub name: String,
    pub kernel: Option<String>,
    pub format: Option<String>,
    pub path: Option<String>,
    pub content: Option<Value>,
    pub active: Option<bool>,
    #[serde(default)]
    pub preserve_rules: Option<bool>,
    #[serde(default)]
    pub prefer_profile_dns: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigImport {
    pub id: Option<String>,
    pub name: String,
    pub kernel: Option<String>,
    pub format: Option<String>,
    pub path: Option<String>,
    pub content: Option<String>,
    pub active: Option<bool>,
    #[serde(default)]
    pub preserve_rules: Option<bool>,
    #[serde(default)]
    pub prefer_profile_dns: Option<bool>,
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
