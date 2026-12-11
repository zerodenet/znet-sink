//! Fixed, metadata-only plugin uninstall resource inventory over `ProxyConfig`.
//!
//! Because plugin-managed subscriptions are unified into `ProxyConfig` with
//! `managed_source: Some(ManagedSource)` and rule-set `.zrs` artifacts are
//! content-addressed and shared safely across configs, uninstall only needs to
//! inventory exact plugin-owned `ProxyConfig` records and block if any owned
//! config is currently active.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::ProxyConfig;
use crate::services::proxy_config::managed_config_id;

const MAX_RESOURCES: usize = 128;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Blocker {
    pub kind: &'static str,
    pub id: String,
    pub reason_code: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Replacement {
    pub id: String,
    pub name: String,
    pub eligible: bool,
    pub reason_code: Option<&'static str>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResourcePlan {
    pub profile_ids: Vec<String>,
    pub active_profile_id: Option<String>,
    pub replacements: Vec<Replacement>,
    pub blockers: Vec<Blocker>,
}

impl ResourcePlan {
    fn block(&mut self, kind: &'static str, id: &str, reason_code: &'static str) {
        if self.blockers.len() < MAX_RESOURCES
            && !self
                .blockers
                .iter()
                .any(|b| b.kind == kind && b.id == id && b.reason_code == reason_code)
        {
            self.blockers.push(Blocker {
                kind,
                id: id.into(),
                reason_code,
            });
        }
    }
}

fn valid(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}

fn invalid() -> AppError {
    AppError::invalid_argument("插件卸载资源无法完整核对；原材料保留")
}

pub(super) fn collect(
    profiles: &[ProxyConfig],
    app: &AppConfig,
    plugin_id: &str,
    verified_component_ids: &[String],
) -> AppResult<ResourcePlan> {
    if !valid(plugin_id)
        || verified_component_ids.is_empty()
        || verified_component_ids.len() > MAX_RESOURCES
        || verified_component_ids.iter().any(|v| !valid(v))
        || verified_component_ids.iter().collect::<BTreeSet<_>>().len()
            != verified_component_ids.len()
    {
        return Err(invalid());
    }

    let mut plan = ResourcePlan::default();
    let active_id = app.active_proxy_config_id.as_deref();

    for profile in profiles {
        let Some(owner) = profile.managed_source.as_ref() else {
            if active_id != Some(profile.id.as_str()) {
                plan.replacements.push(Replacement {
                    id: profile.id.clone(),
                    name: profile.name.clone(),
                    eligible: profile.content.is_some(),
                    reason_code: profile.content.is_none().then_some("no_content"),
                });
            }
            continue;
        };

        if owner.plugin_id != plugin_id {
            if active_id != Some(profile.id.as_str()) {
                plan.replacements.push(Replacement {
                    id: profile.id.clone(),
                    name: profile.name.clone(),
                    eligible: profile.content.is_some(),
                    reason_code: profile.content.is_none().then_some("no_content"),
                });
            }
            continue;
        }

        // Verify deterministic namespace ownership before admitting removal.
        let expected_id = managed_config_id(
            &owner.plugin_id,
            &owner.provider_id,
            &owner.remote_subscription_id,
        );
        if profile.id != expected_id {
            plan.block("profile", &profile.id, "ownership_invalid");
            continue;
        }

        plan.profile_ids.push(profile.id.clone());
        if active_id == Some(profile.id.as_str()) {
            plan.active_profile_id = Some(profile.id.clone());
            plan.block("profile", &profile.id, "active_profile_requires_switch");
        }
    }

    Ok(plan)
}
