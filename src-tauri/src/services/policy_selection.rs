use std::collections::BTreeMap;

use serde_json::Value;

use crate::errors::{AppError, AppResult};
use crate::services::{common, domain_store};
use crate::state::app_state::AppState;

/// Additive, idempotent upgrade: configuration choices win, then legacy sources
/// in their original order. Keep every source and its original choices intact.
pub(crate) fn inherit_legacy_selections(
    profiles: &mut [crate::models::proxy_config::ProxyConfigProfile],
    subscriptions: &[crate::models::subscription::SubscriptionProfile],
) -> bool {
    let mut changed = false;
    for profile in profiles {
        for source in subscriptions
            .iter()
            .filter(|source| source.target_proxy_config_id.as_deref() == Some(profile.id.as_str()))
        {
            for (group, target) in &source.policy_selections {
                if !profile.policy_selections.contains_key(group) {
                    profile
                        .policy_selections
                        .insert(group.clone(), target.clone());
                    changed = true;
                }
            }
        }
    }
    changed
}

/// Validate whether `(policy_tag, target_tag)` is a valid manual selection in `config`.
pub(crate) fn validate_selection_against_config(
    config: &Value,
    policy_tag: &str,
    target_tag: &str,
) -> AppResult<()> {
    let group = config
        .get("outbound_groups")
        .and_then(Value::as_array)
        .and_then(|groups| {
            groups
                .iter()
                .find(|group| group.get("tag").and_then(Value::as_str) == Some(policy_tag))
        });
    let Some(group) = group else {
        return Err(AppError::invalid_argument(format!(
            "policy target '{target_tag}' is not a member of selector '{policy_tag}'"
        )));
    };
    let kind = group
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !kind.eq_ignore_ascii_case("selector") {
        return Err(AppError::invalid_argument("自动策略组不支持手动切换节点"));
    }
    let is_member = group
        .get("outbounds")
        .and_then(Value::as_array)
        .is_some_and(|members| {
            members
                .iter()
                .any(|member| member.as_str() == Some(target_tag))
        });
    if !is_member {
        return Err(AppError::invalid_argument(format!(
            "policy target '{target_tag}' is not a member of selector '{policy_tag}'"
        )));
    }
    Ok(())
}

/// Return a clone of the active profile's parsed content with persisted
/// `policy_selections` applied so offline/static fallbacks reflect saved choices.
pub(crate) fn active_profile_content_with_selections(state: &AppState) -> AppResult<Option<Value>> {
    let profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    Ok(profiles
        .iter()
        .find(|profile| profile.active)
        .and_then(|profile| {
            profile.content.clone().map(|mut content| {
                apply_selections(&mut content, &profile.policy_selections);
                content
            })
        }))
}

fn persist_selection_for_profile_index(
    profiles: &mut std::sync::MutexGuard<'_, Vec<crate::models::proxy_config::ProxyConfigProfile>>,
    state: &AppState,
    index: usize,
    policy_tag: &str,
    target_tag: &str,
) -> AppResult<()> {
    let mut next_profiles = profiles.clone();
    let profile_id = next_profiles[index].id.clone();
    next_profiles[index]
        .policy_selections
        .insert(policy_tag.to_string(), target_tag.to_string());
    let mut subscriptions = common::lock(state.subscriptions(), "subscription")?;
    let mut next_sources = subscriptions.clone();
    for source in next_sources
        .iter_mut()
        .filter(|source| source.target_proxy_config_id.as_deref() == Some(profile_id.as_str()))
    {
        source
            .policy_selections
            .insert(policy_tag.to_string(), target_tag.to_string());
    }
    domain_store::save_relational_data(&next_profiles, &next_sources)?;
    **profiles = next_profiles;
    *subscriptions = next_sources;
    Ok(())
}

/// Called under the configuration operation lock when the kernel is NOT running.
/// Validates against the active configuration and persists the choice immediately.
pub fn record_offline_active_selection(
    state: &AppState,
    policy_tag: &str,
    target_tag: &str,
) -> AppResult<()> {
    let mut profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    let Some(active_index) = profiles.iter().position(|profile| profile.active) else {
        return Err(AppError::invalid_argument(
            "请先导入或启用配置文件后再切换节点",
        ));
    };
    let Some(content) = profiles[active_index].content.as_ref() else {
        return Err(AppError::invalid_argument(
            "请先导入或启用配置文件后再切换节点",
        ));
    };
    validate_selection_against_config(content, policy_tag, target_tag)?;
    persist_selection_for_profile_index(&mut profiles, state, active_index, policy_tag, target_tag)
}

/// Called under the configuration operation lock after live Zero Core accepts a choice.
/// Prefers the active profile; if an edge race left Zero Core on `preferred_profile_id`
/// (or another matching profile), persists there instead of failing after the live switch.
pub fn record_configuration_selection_with_fallback(
    state: &AppState,
    preferred_profile_id: Option<&str>,
    policy_tag: &str,
    target_tag: &str,
) -> AppResult<bool> {
    let mut profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    if let Some(active_index) = profiles.iter().position(|profile| profile.active) {
        if let Some(content) = profiles[active_index].content.as_ref() {
            if selection_is_valid(content, policy_tag, target_tag) {
                persist_selection_for_profile_index(
                    &mut profiles,
                    state,
                    active_index,
                    policy_tag,
                    target_tag,
                )?;
                return Ok(true);
            }
        }
    }
    if let Some(preferred_id) = preferred_profile_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        if let Some(preferred_index) = profiles
            .iter()
            .position(|profile| profile.id == preferred_id)
        {
            if let Some(content) = profiles[preferred_index].content.as_ref() {
                if selection_is_valid(content, policy_tag, target_tag) {
                    persist_selection_for_profile_index(
                        &mut profiles,
                        state,
                        preferred_index,
                        policy_tag,
                        target_tag,
                    )?;
                    return Ok(true);
                }
            }
        }
    }
    let matching_indices: Vec<usize> = profiles
        .iter()
        .enumerate()
        .filter_map(|(index, profile)| {
            profile
                .content
                .as_ref()
                .filter(|content| selection_is_valid(content, policy_tag, target_tag))
                .map(|_| index)
        })
        .collect();
    if matching_indices.len() == 1 {
        persist_selection_for_profile_index(
            &mut profiles,
            state,
            matching_indices[0],
            policy_tag,
            target_tag,
        )?;
        return Ok(true);
    }
    Ok(false)
}

/// Called under the configuration operation lock after Zero accepts a choice.
/// Persist against the configuration and mirror existing sources for old SDKs.
pub fn record_active_configuration_selection(
    state: &AppState,
    policy_tag: &str,
    target_tag: &str,
) -> AppResult<bool> {
    let mut profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    let Some(active_index) = profiles.iter().position(|profile| profile.active) else {
        return Ok(false);
    };
    let Some(content) = profiles[active_index].content.as_ref() else {
        return Ok(false);
    };
    validate_selection_against_config(content, policy_tag, target_tag)?;
    persist_selection_for_profile_index(
        &mut profiles,
        state,
        active_index,
        policy_tag,
        target_tag,
    )?;
    Ok(true)
}

/// Apply saved choices to a config before it is exported or sent to Zero.
/// Invalid/stale choices are ignored so Zero uses its normal selection policy.
pub(crate) fn saved_selections(
    state: &AppState,
    base: &Value,
) -> AppResult<(Option<String>, BTreeMap<String, String>)> {
    let profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    let profile = profiles
        .iter()
        .find(|profile| profile.active && profile.content.as_ref() == Some(base))
        .or_else(|| {
            profiles
                .iter()
                .find(|profile| profile.content.as_ref() == Some(base))
        });
    Ok(profile
        .map(|profile| (Some(profile.id.clone()), profile.policy_selections.clone()))
        .unwrap_or_else(|| (None, BTreeMap::new())))
}

/// Explicit configuration identity prevents equal JSON sources sharing choices.
pub(crate) fn selections_for_profile(
    state: &AppState,
    id: &str,
) -> AppResult<BTreeMap<String, String>> {
    Ok(common::lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.id == id)
        .map(|profile| profile.policy_selections.clone())
        .unwrap_or_default())
}

pub fn retain_valid_selections(selections: &mut BTreeMap<String, String>, config: &Value) {
    selections.retain(|policy, target| selection_is_valid(config, policy, target));
}

pub fn apply_selections(config: &mut Value, selections: &BTreeMap<String, String>) {
    let Some(groups) = config
        .get_mut("outbound_groups")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for group in groups {
        let Some(object) = group.as_object_mut() else {
            continue;
        };
        let Some(tag) = object.get("tag").and_then(Value::as_str) else {
            continue;
        };
        let Some(target) = selections.get(tag) else {
            continue;
        };
        let valid = object
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind == "selector")
            && object
                .get("outbounds")
                .and_then(Value::as_array)
                .is_some_and(|members| {
                    members.iter().any(|member| member.as_str() == Some(target))
                });
        if valid {
            object.insert("selected".to_string(), Value::String(target.clone()));
        }
    }
}

fn selection_is_valid(config: &Value, policy_tag: &str, target_tag: &str) -> bool {
    config
        .get("outbound_groups")
        .and_then(Value::as_array)
        .and_then(|groups| {
            groups.iter().find(|group| {
                group.get("tag").and_then(Value::as_str) == Some(policy_tag)
                    && group.get("type").and_then(Value::as_str) == Some("selector")
            })
        })
        .and_then(|group| group.get("outbounds"))
        .and_then(Value::as_array)
        .is_some_and(|members| {
            members
                .iter()
                .any(|member| member.as_str() == Some(target_tag))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn saved_selector_is_applied_only_while_group_and_member_exist() {
        let mut selections = BTreeMap::from([("Proxy".to_string(), "node-b".to_string())]);
        let mut config = json!({
            "outbound_groups": [{
                "tag": "Proxy",
                "type": "selector",
                "outbounds": ["node-a", "node-b"]
            }]
        });

        apply_selections(&mut config, &selections);
        assert_eq!(config["outbound_groups"][0]["selected"], "node-b");

        config["outbound_groups"][0]["outbounds"] = json!(["node-a"]);
        config["outbound_groups"][0]
            .as_object_mut()
            .unwrap()
            .remove("selected");
        retain_valid_selections(&mut selections, &config);
        assert!(selections.is_empty());
        apply_selections(&mut config, &selections);
        assert!(config["outbound_groups"][0].get("selected").is_none());
    }

    #[test]
    fn automatic_groups_never_receive_persisted_manual_selection() {
        let selections = BTreeMap::from([("Auto".to_string(), "node-b".to_string())]);
        let mut config = json!({
            "outbound_groups": [{
                "tag": "Auto",
                "type": "url_test",
                "outbounds": ["node-a", "node-b"]
            }]
        });
        apply_selections(&mut config, &selections);
        assert!(config["outbound_groups"][0].get("selected").is_none());
    }

    #[test]
    fn live_selection_fallback_persists_to_runtime_profile_when_active_profile_differs() {
        let dir = tempfile::tempdir().unwrap();
        crate::services::with_test_data_dir(dir.path(), || {
            let profile_a = crate::models::proxy_config::ProxyConfigProfile {
                id: "profile-a".into(),
                name: "Profile A".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: Some(json!({
                    "outbound_groups": [{
                        "tag": "Proxy",
                        "type": "selector",
                        "outbounds": ["alpha-1", "alpha-2"]
                    }]
                })),
                active: false,
                capabilities: Default::default(),
                managed_source: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: BTreeMap::new(),
                updated_at_unix_ms: 1,
                created_at_unix_ms: 1,
            };
            let profile_b = crate::models::proxy_config::ProxyConfigProfile {
                id: "profile-b".into(),
                name: "Profile B".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: Some(json!({
                    "outbound_groups": [{
                        "tag": "Proxy",
                        "type": "selector",
                        "outbounds": ["beta-1", "beta-2"]
                    }]
                })),
                active: true,
                capabilities: Default::default(),
                managed_source: None,
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: BTreeMap::new(),
                updated_at_unix_ms: 2,
                created_at_unix_ms: 2,
            };
            let state = AppState::with_domain_data(
                crate::models::app_config::AppConfig::default(),
                vec![profile_a, profile_b],
                vec![],
                vec![],
                vec![],
            );

            // Runtime is still on profile-a while DB active is profile-b:
            // fallback persists against profile-a instead of failing after live Zero Core accepted.
            let persisted = record_configuration_selection_with_fallback(
                &state,
                Some("profile-a"),
                "Proxy",
                "alpha-2",
            )
            .unwrap();
            assert!(persisted);

            let profiles = state.proxy_configs().lock().unwrap();
            let saved_a = profiles.iter().find(|p| p.id == "profile-a").unwrap();
            let saved_b = profiles.iter().find(|p| p.id == "profile-b").unwrap();
            assert_eq!(
                saved_a.policy_selections.get("Proxy").map(String::as_str),
                Some("alpha-2")
            );
            assert!(saved_b.policy_selections.is_empty());
        });
    }
}
