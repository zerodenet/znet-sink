//! A public directory/navigation identity, never execution authority or a
//! runtime-success fact. Reads only in-memory AppState metadata.
use crate::{
    errors::{AppError, AppResult},
    models::mobile_location::{Binding, Profile, Snapshot},
    state::app_state::AppState,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Serialize)]
struct DirectoryProfile<'a> {
    id: &'a str,
    name: &'a str,
    active: bool,
    updated_at_unix_ms: u64,
    is_subscription: bool,
    managed: bool,
    has_ordinary_material: bool,
}

fn unavailable(reason: &str) -> Snapshot {
    Snapshot {
        binding: None,
        profile: None,
        reason: Some(reason.into()),
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
}

pub(crate) fn snapshot(state: &AppState) -> AppResult<Snapshot> {
    let active_id = state.get_app_config()?.active_proxy_config_id;
    let profiles = state.get_proxy_configs()?;
    let mut ids = BTreeSet::new();
    let mut active = None;
    let mut directory = Vec::with_capacity(profiles.len());

    for profile in profiles.iter() {
        if !valid_id(&profile.id) || !ids.insert(profile.id.as_str()) {
            return Ok(unavailable(
                "配置目录身份不一致；请刷新最新配置列表后重新定位",
            ));
        }
        let is_active = active_id.as_deref() == Some(profile.id.as_str());
        if is_active {
            active = Some(profile);
        }
        directory.push(DirectoryProfile {
            id: &profile.id,
            name: &profile.name,
            active: is_active,
            updated_at_unix_ms: profile.updated_at_unix_ms,
            is_subscription: profile.subscription.is_some(),
            managed: profile.managed_source.is_some(),
            has_ordinary_material: profile.content.is_some(),
        });
    }

    let current = state.client_core_snapshot();
    if current.scope_generation.0 == 0
        || current.scope.profile_id.as_ref().map(|id| id.0.as_str())
            != active.map(|profile| profile.id.as_str())
    {
        return Ok(unavailable(
            "当前配置与客户端作用域尚未一致；请刷新后重新定位",
        ));
    }
    let Some(active) = active else {
        return Ok(unavailable(
            "尚未选择当前配置；可进入最新配置列表添加或选择配置",
        ));
    };

    state.with_client_scope_generation(&current.scope, current.scope_generation.0, || {
        let bytes = serde_json::to_vec(&(
            "mobile-location-v2",
            state.host_session_id()?,
            &current.scope,
            current.scope_generation.0,
            &directory,
        ))
        .map_err(|_| AppError::internal("定位身份编码失败，请刷新后重试"))?;
        Ok(Snapshot {
            binding: Some(Binding {
                binding: format!("{:x}", Sha256::digest(bytes)),
                profile_id: active.id.clone(),
                config_revision: current.scope.config_revision.0.to_string(),
                core_instance_id: current.scope.core_instance_id.0.to_string(),
                scope_generation: current.scope_generation.0.to_string(),
            }),
            profile: Some(Profile {
                id: active.id.clone(),
                name: active.name.clone(),
            }),
            reason: None,
        })
    })
}
