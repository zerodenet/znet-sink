//! Direct route-editor DTOs backed by `ProxyConfig.content.route`.
//!
//! No `AppConfig.profile_edits` overlay, no `sourceDigest` re-binding:
//! every route edit reads from and writes directly into the target `ProxyConfig`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::configuration::targets::{
    ConfigTargetCatalog, EndpointImpactReport, TargetConflict, TargetDirections,
    UnifiedTargetEntry as RouteTargetOption,
};
use crate::models::proxy_config::ProxyRuleSet;
use crate::models::rule_set::BuiltinRuleSet;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RouteRuleRow {
    pub id: String,
    pub enabled: bool,
    pub rule: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteEditorSnapshot {
    pub config_id: String,
    pub config_name: String,
    pub revision: u64,
    pub read_only_reason: Option<String>,
    pub rules: Vec<RouteRuleRow>,
    pub final_action: Value,
    pub targets: Vec<RouteTargetOption>,
    #[serde(default)]
    pub target_conflicts: Vec<TargetConflict>,
    pub rule_sets: Vec<ProxyRuleSet>,
    pub builtin_rule_sets: Vec<BuiltinRuleSet>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveRoutesInput {
    pub config_id: String,
    pub expected_revision: u64,
    pub rules: Vec<RouteRuleRow>,
    pub final_action: Value,
    /// Optional built-in rule-set IDs newly referenced by the edited rules.
    #[serde(default)]
    pub attach_builtin_rule_set_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveRoutesOutcome {
    pub config_id: String,
    pub revision: u64,
    pub applied: bool,
    pub apply_outcome: Option<crate::configuration::runtime_apply::ApplyOutcome>,
}
