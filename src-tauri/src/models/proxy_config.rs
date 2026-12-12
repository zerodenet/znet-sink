use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// Read-only mobile list item. This is not the persisted or editable profile.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigListItem {
    id: String,
    name: String,
    kernel: String,
    format: String,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preserve_rules: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prefer_profile_dns: Option<bool>,
    created_at_unix_ms: u64,
    updated_at_unix_ms: u64,
    capabilities: ProxyConfigCapabilities,
    node_count: usize,
    group_count: usize,
}

impl ProxyConfigListItem {
    /// Lightweight metadata summary without cloning the full raw JSON profile content
    /// (used by `mobile_bootstrap_snapshot` to keep cold-start IPC payloads small).
    pub fn summary_from(profile: &ProxyConfigProfile) -> Self {
        let (node_count, group_count) = profile.content.as_ref().map_or((0, 0), config_counts);
        Self {
            id: profile.id.clone(),
            name: profile.name.clone(),
            kernel: profile.kernel.clone(),
            format: profile.format.clone(),
            active: profile.active,
            content: None,
            preserve_rules: profile.preserve_rules,
            prefer_profile_dns: profile.prefer_profile_dns,
            created_at_unix_ms: profile.created_at_unix_ms,
            updated_at_unix_ms: profile.updated_at_unix_ms,
            capabilities: profile.capabilities.clone(),
            node_count,
            group_count,
        }
    }
}

impl From<&ProxyConfigProfile> for ProxyConfigListItem {
    fn from(profile: &ProxyConfigProfile) -> Self {
        let (node_count, group_count) = profile.content.as_ref().map_or((0, 0), config_counts);
        Self {
            id: profile.id.clone(),
            name: profile.name.clone(),
            kernel: profile.kernel.clone(),
            format: profile.format.clone(),
            active: profile.active,
            content: if profile.active {
                profile.content.clone()
            } else {
                None
            },
            preserve_rules: profile.preserve_rules,
            prefer_profile_dns: profile.prefer_profile_dns,
            created_at_unix_ms: profile.created_at_unix_ms,
            updated_at_unix_ms: profile.updated_at_unix_ms,
            capabilities: profile.capabilities.clone(),
            node_count,
            group_count,
        }
    }
}

fn config_counts(config: &Value) -> (usize, usize) {
    const GROUP_KINDS: &[&str] = &[
        "selector",
        "select",
        "urltest",
        "url_test",
        "url-test",
        "fallback",
        "loadbalance",
        "load_balance",
        "load-balance",
        "relay",
    ];
    const SPECIAL: &[&str] = &["direct", "block", "reject", "dns"];
    let equals_kind = |value: &str, kinds: &[&str]| {
        let value = value.trim();
        kinds.iter().any(|kind| value.eq_ignore_ascii_case(kind))
    };
    // Zero uses outbound_groups; older JSON and imported formats have these aliases.
    let array = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| config.get(key).and_then(Value::as_array))
    };
    let mut groups = array(&[
        "outbound_groups",
        "proxy-groups",
        "proxy_groups",
        "policy_groups",
        "policies",
    ])
    .map_or(0, |items| {
        items.iter().filter(|item| item.is_object()).count()
    });
    let mut nodes = 0;
    for outbound in array(&["outbounds", "proxies"])
        .into_iter()
        .flatten()
        .filter(|item| item.is_object())
    {
        let tag = outbound
            .get("tag")
            .or_else(|| outbound.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let protocol = outbound.get("protocol");
        let kind = protocol
            .and_then(|p| p.get("type"))
            .and_then(Value::as_str)
            .or_else(|| outbound.get("type").and_then(Value::as_str))
            .or_else(|| protocol.and_then(Value::as_str))
            .unwrap_or_default();
        if equals_kind(kind, GROUP_KINDS) {
            groups += 1;
        } else if !equals_kind(tag, SPECIAL) && !equals_kind(kind, SPECIAL) {
            nodes += 1;
        }
    }
    (nodes, groups)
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
