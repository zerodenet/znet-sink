#[cfg(test)]
use crate::models::rule_set::CommonRuleAction;
use std::fs;

#[cfg(test)]
use serde_json::json;
use serde_json::Value;
use tauri::{AppHandle, Manager};
use zero_rule::zrs::{verify, VerifyMode};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppDnsConfig};
use crate::models::core_process::CoreProcessState;
#[cfg(test)]
use crate::models::dns_config::CLIENT_DNS_DETOUR_ROUTE_FINAL;
use crate::models::gui_core::GuiProxyMode;
use crate::models::rule_set::{
    CommonRuleBindingInput, CommonRuleInjectionStatus, EffectiveRuleSetOption, RuleSetProfile,
};
use crate::services::{
    common, core_config, core_process, domain_store, policy_selection, proxy_mode, rule_set,
    url_test,
};
use crate::state::app_state::AppState;

/// A profile-scoped override never authorizes editing a later managed material
/// with the same ID. Runtime composition rechecks ownership independently of UI.
fn require_route_rules_source(
    state: &AppState,
    app: &AppConfig,
    id: Option<&str>,
) -> AppResult<()> {
    let Some(id) = id.filter(|id| {
        app.profile_edits
            .get(*id)
            .is_some_and(|v| v.contains_key("routeRules") || v.contains_key("ruleSetReferences"))
    }) else {
        return Ok(());
    };
    let profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    let allowed = profiles.iter().find(|p| p.id == id).is_some_and(|profile| {
        profile.kernel == "zero"
            && profile.content.is_some()
    });
    if !allowed {
        return Err(AppError {
            code: "route_editor_read_only",
            message: "当前来源归属不允许使用普通路由覆盖；请到来源管理核对".into(),
            details: None,
        });
    }
    Ok(())
}

pub fn compose_effective_config(state: &AppState, base: &Value) -> AppResult<Value> {
    let (id, _) = policy_selection::saved_selections(state, base)?;
    compose_effective_config_for(state, base, id.as_deref())
}

fn resolve_prefer_profile_dns(state: &AppState, id: Option<&str>, base: &Value) -> AppResult<bool> {
    crate::configuration::composition::resolve_prefer_profile_dns(state, id, Some(base))
}

fn effective_base_for_preserve_rules(
    state: &AppState,
    id: Option<&str>,
    base: &Value,
) -> AppResult<Value> {
    if crate::configuration::composition::resolve_preserve_rules(state, id, Some(base))? {
        Ok(base.clone())
    } else {
        let mut stripped = base.clone();
        crate::services::subscription::advanced::strip_imported_route_rules(&mut stripped);
        Ok(stripped)
    }
}

pub(crate) fn compose_effective_config_for(
    state: &AppState,
    base: &Value,
    id: Option<&str>,
) -> AppResult<Value> {
    let candidate = compose_effective_candidate_for(state, base, id)?;
    state.configuration().record(candidate.report.clone());
    Ok(candidate.config)
}

pub(crate) fn compose_effective_config_for_with_options(
    state: &AppState,
    base: &Value,
    id: Option<&str>,
    options: crate::configuration::composition::CompositionOptions,
) -> AppResult<Value> {
    let app = common::lock(state.app_config(), "app_config")?.clone();
    let candidate =
        compose_effective_candidate_with_app_and_options(state, base, id, &app, options)?;
    state.configuration().record(candidate.report.clone());
    Ok(candidate.config)
}

pub(crate) fn compose_effective_candidate_for(
    state: &AppState,
    base: &Value,
    id: Option<&str>,
) -> AppResult<crate::configuration::composition::Candidate> {
    let app = common::lock(state.app_config(), "app_config")?.clone();
    compose_effective_candidate_with_app(state, base, id, &app)
}

pub(crate) fn compose_effective_candidate_with_app(
    state: &AppState,
    base: &Value,
    id: Option<&str>,
    app: &AppConfig,
) -> AppResult<crate::configuration::composition::Candidate> {
    let prefer_profile_dns = resolve_prefer_profile_dns(state, id, base)?;
    compose_effective_candidate_with_app_and_options(
        state,
        base,
        id,
        app,
        crate::configuration::composition::CompositionOptions { prefer_profile_dns },
    )
}

pub(crate) fn compose_effective_candidate_with_app_and_options(
    state: &AppState,
    base: &Value,
    id: Option<&str>,
    app: &AppConfig,
    options: crate::configuration::composition::CompositionOptions,
) -> AppResult<crate::configuration::composition::Candidate> {
    require_route_rules_source(state, app, id)?;
    let profiles = common::lock(state.rule_sets(), "rule_set")?.clone();
    let effective_base = effective_base_for_preserve_rules(state, id, base)?;
    let (app, edited) = crate::configuration::local_edits::resolve(app, id, &effective_base)?;
    let config = compose_rules_for(
        &edited,
        app.routing.inject_common_rules,
        &profiles,
        app.overrides.rules,
    )?;
    let selections = match id {
        Some(id) => policy_selection::selections_for_profile(state, id)?,
        None => policy_selection::saved_selections(state, base)?.1,
    };
    let inputs = crate::configuration::composition::Inputs {
        source_profile_id: id.map(str::to_owned),
        app,
        supports_tolerance: url_test::supports_tolerance(state),
        selections,
    };
    let mut candidate = crate::configuration::composition::finalize_with_assets_and_options(
        &effective_base,
        config,
        &inputs,
        options,
        |candidate| materialize_dns_rule_sets(candidate, &profiles),
    )?;
    if !inputs
        .app
        .client_edits
        .as_ref()
        .is_none_or(|edits| edits.is_empty())
    {
        candidate.report.compare(
            "client_settings",
            &["/inbounds", "/runtime", "/outbound_groups"],
            &effective_base,
            &edited,
        );
    }
    if id
        .and_then(|id| inputs.app.profile_edits.get(id))
        .is_some_and(|edits| edits.contains_key("endpoints"))
    {
        candidate.report.compare(
            "profile_local_edits",
            &["/endpoints"],
            &effective_base,
            &edited,
        );
    }
    Ok(candidate)
}

pub(crate) fn compose_effective_config_with_dns(
    state: &AppState,
    base: &Value,
    dns: &AppDnsConfig,
) -> AppResult<Value> {
    let enabled = common::lock(state.app_config(), "app_config")?
        .routing
        .inject_common_rules;
    let profiles = common::lock(state.rule_sets(), "rule_set")?.clone();
    compose_effective_with(state, base, enabled, &profiles, Some(dns), None)
}

pub(crate) fn validate_app_config_candidate(
    state: &AppState,
    app_config: &AppConfig,
) -> AppResult<()> {
    if let Some(edits) = app_config.client_edits.as_ref() {
        crate::configuration::local_edits::validate_client_edits(app_config, edits)?;
    }
    let Some(base) = active_content_or_none(state)? else {
        let empty = serde_json::json!({});
        crate::configuration::local_edits::settings_strict(app_config, None, &empty)?;
        crate::configuration::local_edits::validate_combined_tun_and_dns(app_config, None, &empty)?;
        return Ok(());
    };
    let profiles = common::lock(state.rule_sets(), "rule_set")?.clone();
    let (id, _) = policy_selection::saved_selections(state, &base)?;
    require_route_rules_source(state, app_config, id.as_deref())?;
    let effective_base = effective_base_for_preserve_rules(state, id.as_deref(), &base)?;
    crate::configuration::local_edits::validate_combined_tun_and_dns(
        app_config,
        id.as_deref(),
        &effective_base,
    )?;
    let (scoped, edited) =
        crate::configuration::local_edits::resolve(app_config, id.as_deref(), &effective_base)?;
    let enabled = scoped.routing.inject_common_rules
        && (scoped.overrides.rules || edited.pointer("/route/rules").is_none());
    let config = compose_rules_for(&edited, enabled, &profiles, scoped.overrides.rules)?;
    finalize_effective_config(
        state,
        &effective_base,
        config,
        None,
        None,
        Some(app_config),
        &profiles,
    )?;
    Ok(())
}

fn compose_effective_with(
    state: &AppState,
    base: &Value,
    enabled: bool,
    profiles: &[RuleSetProfile],
    dns_override: Option<&AppDnsConfig>,
    tolerance_override: Option<u64>,
) -> AppResult<Value> {
    let app = common::lock(state.app_config(), "app_config")?.clone();
    let (id, _) = policy_selection::saved_selections(state, base)?;
    require_route_rules_source(state, &app, id.as_deref())?;
    let (scoped, edited) = crate::configuration::local_edits::resolve(&app, id.as_deref(), base)?;
    let enabled = if scoped.overrides.rules {
        scoped.routing.inject_common_rules
    } else {
        enabled
    };
    let config = compose_rules_for(&edited, enabled, profiles, scoped.overrides.rules)?;
    finalize_effective_config(
        state,
        base,
        config,
        dns_override,
        tolerance_override,
        None,
        profiles,
    )
}

fn finalize_effective_config(
    state: &AppState,
    base: &Value,
    config: Value,
    dns_override: Option<&AppDnsConfig>,
    tolerance_override: Option<u64>,
    app_override: Option<&AppConfig>,
    profiles: &[RuleSetProfile],
) -> AppResult<Value> {
    let mut app = match app_override {
        Some(app) => app.clone(),
        None => common::lock(state.app_config(), "app_config")?.clone(),
    };
    if let Some(dns) = dns_override {
        // Preview/validation must use the requested DNS, even when a saved global
        // DNS override already exists or the current source declares its own DNS.
        let mut edits = app.client_edits.take().unwrap_or_default();
        edits.insert(
            "dns".into(),
            serde_json::to_value(dns).map_err(|e| AppError::internal(e.to_string()))?,
        );
        app.client_edits = Some(edits);
    }
    if let Some(tolerance) = tolerance_override {
        app.url_test.tolerance_ms = tolerance;
    }
    let (source_profile_id, selections) = policy_selection::saved_selections(state, base)?;
    require_route_rules_source(state, &app, source_profile_id.as_deref())?;
    // Both callers have already projected routeRules before public rules. Do
    // not replace that composed rule list a second time or fingerprint it as
    // an original source. Retain the metadata for truthful composition reports.
    let route_rules = source_profile_id
        .as_ref()
        .and_then(|id| app.profile_edits.get_mut(id))
        .and_then(|edits| edits.remove("routeRules"));
    let rule_references = source_profile_id
        .as_ref()
        .and_then(|id| app.profile_edits.get_mut(id))
        .and_then(|edits| edits.remove("ruleSetReferences"));
    let (mut app, config) =
        crate::configuration::local_edits::resolve(&app, source_profile_id.as_deref(), &config)?;
    if let (Some(id), Some(metadata)) = (&source_profile_id, route_rules) {
        app.profile_edits
            .entry(id.clone())
            .or_default()
            .insert("routeRules".into(), metadata);
    }
    if let (Some(id), Some(metadata)) = (&source_profile_id, rule_references) {
        app.profile_edits
            .entry(id.clone())
            .or_default()
            .insert("ruleSetReferences".into(), metadata);
    }
    let prefer_profile_dns = if dns_override.is_some() {
        false
    } else {
        resolve_prefer_profile_dns(state, source_profile_id.as_deref(), base)?
    };
    let inputs = crate::configuration::composition::Inputs {
        source_profile_id,
        app,
        supports_tolerance: url_test::supports_tolerance(state),
        selections,
    };
    let candidate = crate::configuration::composition::finalize_with_assets_and_options(
        base,
        config,
        &inputs,
        crate::configuration::composition::CompositionOptions { prefer_profile_dns },
        |candidate| materialize_dns_rule_sets(candidate, profiles),
    )?;
    state.configuration().record(candidate.report.clone());
    Ok(candidate.config)
}

fn materialize_dns_rule_sets(
    candidate: &mut crate::configuration::composition::Candidate,
    profiles: &[RuleSetProfile],
) -> AppResult<()> {
    candidate.report.apply(
        "dns_rule_assets",
        &["/route/rule_sets"],
        &mut candidate.config,
        |config| {
            crate::configuration::dns_rule_sets::materialize(config, profiles, verify_artifact)
        },
    )
}

#[cfg(test)]
use crate::configuration::dns::resolve_dns_detours;

use crate::configuration::rules::{common_tag, eligible_profiles};

pub fn status(state: &AppState) -> AppResult<CommonRuleInjectionStatus> {
    let (scoped, _) = crate::configuration::preferences::current_for_read(state)?;
    let enabled = scoped.routing.inject_common_rules;
    let eligible_count = {
        let profiles = common::lock(state.rule_sets(), "rule_set")?;
        eligible_profiles(&profiles).count()
    };
    let mode = {
        let profiles = common::lock(state.proxy_configs(), "proxy_config")?;
        profiles
            .iter()
            .find(|profile| profile.active)
            .and_then(|profile| profile.content.as_ref())
            .and_then(proxy_mode::detect_route_mode)
            .map(|detected| match detected.mode {
                GuiProxyMode::Global => "global".to_string(),
                GuiProxyMode::Rule => "rule".to_string(),
                GuiProxyMode::Direct => "direct".to_string(),
            })
    };
    let Some(mode) = mode else {
        return Ok(CommonRuleInjectionStatus {
            enabled,
            effective: false,
            mode: None,
            eligible_count,
            injected_count: 0,
            reason: Some("当前没有活动配置".to_string()),
        });
    };
    let inherited = active_content_or_none(state)?
        .is_some_and(|base| base.pointer("/route/rules").is_some())
        && !scoped.overrides.rules;
    let effective = enabled && !inherited && mode == "rule" && eligible_count > 0;
    let reason = if inherited {
        Some("使用配置中的规则；未开启客户端规则追加".to_string())
    } else if !enabled {
        Some("公共规则注入已关闭".to_string())
    } else if mode != "rule" {
        Some("等待活动配置切换到规则模式".to_string())
    } else if eligible_count == 0 {
        Some("尚未启用公共规则".to_string())
    } else {
        None
    };
    Ok(CommonRuleInjectionStatus {
        enabled,
        effective,
        mode: Some(mode),
        eligible_count,
        injected_count: if effective { eligible_count } else { 0 },
        reason,
    })
}

pub fn effective_rule_set_options(state: &AppState) -> AppResult<Vec<EffectiveRuleSetOption>> {
    // An invalid saved DNS reference must not prevent selecting its replacement.
    // Include ready client assets even when common route injection is off.
    let config = common::lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.active)
        .and_then(|profile| profile.content.clone())
        .unwrap_or_else(|| serde_json::json!({}));
    let profiles = common::lock(state.rule_sets(), "rule_set")?;
    let mut definitions = config
        .pointer("/route/rule_sets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for profile in profiles
        .iter()
        .filter(|profile| crate::configuration::dns_rule_sets::available(profile))
    {
        let artifact = profile.artifact.as_ref().expect("available asset");
        if !std::path::Path::new(&artifact.path).is_file() {
            continue;
        }
        let tag = common_tag(&profile.id);
        if !definitions.iter().any(|item| item["tag"] == tag) {
            definitions.push(serde_json::json!({"tag":tag,"path":artifact.path}));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut options = definitions
        .into_iter()
        .filter_map(|definition| {
            let tag = definition.get("tag")?.as_str()?.trim();
            if tag.is_empty() || !seen.insert(tag.to_string()) {
                return None;
            }
            let path = definition.get("path").and_then(Value::as_str);
            let profile = profiles.iter().find(|profile| {
                common_tag(&profile.id) == tag
                    || path.is_some_and(|path| {
                        profile
                            .artifact
                            .as_ref()
                            .is_some_and(|artifact| artifact.path == path)
                    })
            });
            let (name, source) = profile.map_or_else(
                || (tag.to_string(), "profile".to_string()),
                |profile| {
                    let source = if profile.managed_by_subscription_id.is_some() {
                        "subscription"
                    } else if profile.built_in {
                        "builtin"
                    } else if profile.source.is_some() {
                        "remote"
                    } else {
                        "local"
                    };
                    (profile.name.clone(), source.to_string())
                },
            );
            Some(EffectiveRuleSetOption {
                tag: tag.to_string(),
                name,
                source,
            })
        })
        .collect::<Vec<_>>();
    options.sort_by(|left, right| left.name.cmp(&right.name).then(left.tag.cmp(&right.tag)));
    Ok(options)
}

pub async fn set_enabled(
    app_handle: AppHandle,
    enabled: bool,
) -> AppResult<CommonRuleInjectionStatus> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    let previous = common::lock(state.app_config(), "app_config")?.clone();
    let (id, _) = crate::configuration::local_edits::context(state.inner())?;
    let changes = std::collections::BTreeMap::from([(
        "routing.injectCommonRules".to_owned(),
        serde_json::json!(enabled),
    )]);
    let next = crate::configuration::local_edits::candidate_for_context(
        &previous,
        id.as_deref(),
        changes,
        &[],
    )?;
    crate::commands::app_config::apply_candidate(app_handle.clone(), state.clone(), previous, next)
        .await?;
    status(state.inner())
}

pub async fn set_binding(
    app_handle: AppHandle,
    input: CommonRuleBindingInput,
) -> AppResult<RuleSetProfile> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    let id = common::normalize_required(input.rule_set_id, "ruleSetId")?;
    let previous = common::lock(state.rule_sets(), "rule_set")?.clone();
    let mut next = previous.clone();
    let profile = next
        .iter_mut()
        .find(|profile| profile.id == id)
        .ok_or_else(|| AppError::not_found("rule_set", id.clone()))?;
    if profile.managed_by_subscription_id.is_some()
        || rule_set::is_managed_subscription_rule_set_id(&profile.id)
    {
        return Err(AppError::invalid_argument(
            "subscription-managed rules cannot be bound as common rules",
        ));
    }
    if input.enabled && profile.artifact.is_none() {
        return Err(AppError::invalid_argument(
            "the common rule has no verified ZRS artifact",
        ));
    }
    profile.common_binding = Some(crate::models::rule_set::CommonRuleBinding {
        enabled: input.enabled,
        action: input.action,
        order: input.order,
    });
    let updated = profile.clone();

    let base = active_content_or_none(state.inner())?;
    let inject_enabled = common::lock(state.app_config(), "app_config")?
        .routing
        .inject_common_rules;
    let old_effective = base
        .as_ref()
        .map(|base| {
            compose_effective_with(state.inner(), base, inject_enabled, &previous, None, None)
        })
        .transpose()?;
    let next_effective = base
        .as_ref()
        .map(|base| compose_effective_with(state.inner(), base, inject_enabled, &next, None, None))
        .transpose()?;
    apply_if_running(state.inner(), next_effective).await?;
    if let Err(error) = domain_store::save_rule_sets(&next) {
        let _ = apply_if_running(state.inner(), old_effective.clone()).await;
        return Err(error);
    }
    *common::lock(state.rule_sets(), "rule_set")? = next;
    Ok(updated)
}

/// Recompose after a rule asset generation changes. The base profile remains
/// untouched; failure leaves the kernel on its last accepted configuration.
pub async fn reconcile_after_rule_change(app_handle: AppHandle) -> AppResult<()> {
    let state = app_handle.state::<AppState>();
    let _operation = state.proxy_config_operation().lock().await;
    reconcile_current_config_locked(app_handle.clone()).await
}

/// Recompose and publish the current effective configuration while the caller
/// holds `proxy_config_operation`.
///
/// Startup uses this after adopting an already-running kernel. That kernel may
/// still have the configuration from the previous GUI process, including an
/// older set of built-in/common rules.
pub(crate) async fn reconcile_current_config_locked(app_handle: AppHandle) -> AppResult<()> {
    let state = app_handle.state::<AppState>();
    let effective = current_effective_config(state.inner())?;
    apply_if_running(state.inner(), effective).await?;
    Ok(())
}

fn current_effective_config(state: &AppState) -> AppResult<Option<Value>> {
    active_content(state)?
        .as_ref()
        .map(|base| compose_effective_config(state, base))
        .transpose()
}

fn compose_rules_for(
    base: &Value,
    enabled: bool,
    profiles: &[RuleSetProfile],
    force: bool,
) -> AppResult<Value> {
    if !force && base.pointer("/route/rules").is_some() {
        let mut config = base.clone();
        crate::configuration::rules::materialize_builtin_route_rule_sets(
            &mut config,
            profiles,
            verify_artifact,
        )?;
        crate::configuration::route_integrity::validate(&config)?;
        return Ok(config);
    }
    Ok(compose_with(base, enabled, profiles)?.config)
}

fn compose_with(
    base: &Value,
    enabled: bool,
    profiles: &[RuleSetProfile],
) -> AppResult<crate::configuration::rules::ComposeResult> {
    crate::configuration::rules::compose_with(base, enabled, profiles, verify_artifact)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VerifiedZrsFileStamp {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    modified_unix_nanos: u128,
}

fn zrs_file_stamp(path: &std::path::Path) -> Option<VerifiedZrsFileStamp> {
    let meta = fs::metadata(path).ok()?;
    let modified_unix_nanos = meta
        .modified()
        .ok()
        .and_then(|ts| ts.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(VerifiedZrsFileStamp {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            modified_unix_nanos,
        })
    }
    #[cfg(not(unix))]
    {
        Some(VerifiedZrsFileStamp {
            len: meta.len(),
            modified_unix_nanos,
        })
    }
}

fn verified_zrs_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<(std::path::PathBuf, u32), VerifiedZrsFileStamp>>
{
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<(std::path::PathBuf, u32), VerifiedZrsFileStamp>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Verify an immutable ZRS artifact with full-checksum validation on first access or
/// whenever its on-disk `(dev, ino, size, mtime)` stamp changes. Avoids re-reading and
/// re-hashing multi-MB immutable ZRS files synchronously on every config composition.
pub(crate) fn verify_zrs_artifact_file(
    path: &std::path::Path,
    expected_checksum: u32,
    display_name: &str,
) -> AppResult<()> {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let key = (canonical, expected_checksum);
    let current_stamp = zrs_file_stamp(path);
    if let Some(stamp) = current_stamp {
        if let Ok(cache) = verified_zrs_cache().lock() {
            if cache.get(&key) == Some(&stamp) {
                return Ok(());
            }
        }
    }
    let bytes = fs::read(path).map_err(|error| {
        if let Ok(mut cache) = verified_zrs_cache().lock() {
            cache.remove(&key);
        }
        AppError::invalid_argument(format!(
            "规则集 '{}' 的 ZRS 文件不可读: {error}",
            display_name
        ))
    })?;
    let metadata = verify(&bytes, VerifyMode::FullChecksum).map_err(|error| {
        if let Ok(mut cache) = verified_zrs_cache().lock() {
            cache.remove(&key);
        }
        AppError::invalid_argument(format!(
            "规则集 '{}' 的 ZRS 校验失败: {error}",
            display_name
        ))
    })?;
    if metadata.body_checksum != expected_checksum {
        if let Ok(mut cache) = verified_zrs_cache().lock() {
            cache.remove(&key);
        }
        return Err(AppError::invalid_argument(format!(
            "规则集 '{}' 的 ZRS 校验值不匹配",
            display_name
        )));
    }
    if let Some(stamp) = current_stamp.or_else(|| zrs_file_stamp(path)) {
        if let Ok(mut cache) = verified_zrs_cache().lock() {
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(key, stamp);
        }
    }
    Ok(())
}

fn verify_artifact(
    profile: &RuleSetProfile,
    artifact: &crate::models::rule_set::ZrsArtifact,
) -> AppResult<()> {
    verify_zrs_artifact_file(
        std::path::Path::new(&artifact.path),
        artifact.checksum,
        &profile.name,
    )
}

fn active_content(state: &AppState) -> AppResult<Option<Value>> {
    let active = common::lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.active)
        .cloned();
    match active {
        None => Ok(None),
        Some(profile) => profile
            .content
            .filter(Value::is_object)
            .map(Some)
            .ok_or_else(|| {
                AppError::invalid_argument(format!(
                    "active proxy config '{}' has no material",
                    profile.id
                ))
            }),
    }
}

fn active_content_or_none(state: &AppState) -> AppResult<Option<Value>> {
    let active = common::lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.active)
        .cloned();
    Ok(active
        .and_then(|profile| profile.content)
        .filter(Value::is_object))
}

async fn apply_if_running(state: &AppState, config: Option<Value>) -> AppResult<()> {
    if core_process::refresh_status(state)?.state != CoreProcessState::Running {
        return Ok(());
    }
    let Some(config) = config else {
        return Ok(());
    };
    let core = common::lock(state.app_config(), "app_config")?.core.clone();
    let options = core_config::ipc_options_from_app_config(&core);
    let endpoint = crate::kernel::protocol::endpoint_from_options(Some(&options))?;
    let endpoint_path = endpoint.path.clone();
    apply_live_config(state, &endpoint_path, config, |config| {
        crate::services::config_apply::apply_with_identity(state.capabilities(), config, options)
    })
    .await
}

async fn apply_live_config<F, Fut>(
    state: &AppState,
    endpoint_path: &str,
    config: Value,
    apply: F,
) -> AppResult<()>
where
    F: FnOnce(Value) -> Fut,
    Fut: std::future::Future<
        Output = AppResult<crate::kernel::zero::queries::KernelRuntimeIdentity>,
    >,
{
    let _config_apply_guard = state.runtime_host().lock_config_apply().await;
    let suspended = state
        .runtime_host()
        .suspend_managed_http_proxy_if_changing(Some(endpoint_path), &config);
    let identity = match apply(config.clone()).await {
        Ok(identity) => identity,
        Err(error) => {
            state
                .runtime_host()
                .restore_suspended_managed_http_proxy(suspended, &error);
            return Err(error);
        }
    };
    state.runtime_host().update_managed_http_proxy_for_endpoint(
        endpoint_path,
        Some(identity.core_instance_id.as_str()),
        None,
        &config,
    );
    Ok(())
}

#[cfg(test)]
#[path = "rule_overlay_dns_tests.rs"]
mod dns_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::app_config::AppConfig;
    use crate::models::proxy_config::{ProxyConfigCapabilities, ProxyConfigProfile};
    use crate::models::rule_set::{CommonRuleBinding, ZrsArtifact};
    use crate::state::app_state::AppState;
    use zero_rule::protocol::decode_json;
    use zero_rule::zrs::encode;
    use zero_rule::RuleSetCompiler;

    fn profile(id: &str, order: u32, action: CommonRuleAction) -> RuleSetProfile {
        RuleSetProfile {
            id: id.into(),
            name: id.into(),
            enabled: true,
            built_in: false,
            provenance: None,
            managed_by_subscription_id: None,
            common_binding: Some(CommonRuleBinding {
                enabled: true,
                action,
                order,
            }),
            semantic_ir: json!({"version":1,"rules":[]}),
            source: None,
            source_state: Default::default(),
            artifact: Some(ZrsArtifact {
                path: "missing.zrs".into(),
                major_version: 1,
                minor_version: 0,
                checksum: 0,
                file_size: 0,
                entry_count: 0,
                built_at_unix_ms: 0,
            }),
            updated_at_unix_ms: 0,
            last_sync_at_unix_ms: None,
            last_error: None,
        }
    }

    #[test]
    fn disabled_or_non_rule_mode_never_injects() {
        let profiles = vec![profile("one", 0, CommonRuleAction::Direct)];
        let base = json!({"mode":{"type":"global","outbound":"proxy"},"route":{"rules":[]}});
        assert_eq!(
            compose_with(&base, true, &profiles).unwrap().injected_count,
            0
        );
        let base = json!({"mode":{"type":"rule"},"route":{"rules":[]}});
        assert_eq!(
            compose_with(&base, false, &profiles)
                .unwrap()
                .injected_count,
            0
        );
    }

    #[test]
    fn explicit_dns_override_replaces_profile_dns() {
        let mut app_config = AppConfig::default();
        app_config.dns.enabled = true;
        app_config.dns.config = Some(
            serde_json::from_value(json!({
                "servers": { "system": { "type": "system" } },
                "default_server": "system",
                "answer": { "type": "fake_ip", "cidr": "198.18.0.0/15", "ttl_seconds": 60 }
            }))
            .unwrap(),
        );
        app_config.client_edits = Some(std::collections::BTreeMap::from([(
            "dns".into(),
            json!(app_config.dns),
        )]));
        let state =
            AppState::with_domain_data(app_config, Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let base = json!({
            "mode": {"type": "global", "outbound": "proxy"},
            "runtime": {
                "dns": {"servers": {"stale": {"type": "system"}}, "default_server": "stale"},
                "tun": {"dns_hijack": true}
            }
        });

        let effective = compose_effective_config_for(&state, &base, Some("dns-test")).unwrap();
        assert_eq!(effective["runtime"]["dns"]["default_server"], "system");
        assert_eq!(effective["runtime"]["dns"]["answer"]["type"], "fake_ip");
        assert!(effective.pointer("/runtime/tun").is_none());
        assert!(effective["runtime"]["dns"]["servers"]
            .get("stale")
            .is_none());
    }

    #[test]
    fn dns_preview_uses_the_draft_instead_of_saved_global_or_source_dns() {
        let mut app = AppConfig::default();
        app.client_edits = Some(std::collections::BTreeMap::from([(
            "dns".into(),
            json!({"enabled": true, "config": {
                "servers":{"saved":{"type":"system"}},"default_server":"saved"
            }, "dnsHijack":false}),
        )]));
        let state = AppState::with_domain_data(app, vec![], vec![], vec![], vec![]);
        let base = json!({"runtime":{"dns":{
            "servers":{"source":{"type":"system"}},"default_server":"source"
        }}});
        let draft = serde_json::from_value(json!({"enabled":true, "config":{
            "servers":{"draft":{"type":"system"}},"default_server":"draft"
        },"dnsHijack":false}))
        .unwrap();
        let preview = compose_effective_config_with_dns(&state, &base, &draft).unwrap();
        assert_eq!(preview["runtime"]["dns"]["default_server"], "draft");
        let saved = compose_effective_config_for(&state, &base, Some("other")).unwrap();
        assert_eq!(saved["runtime"]["dns"]["default_server"], "saved");
    }

    fn dns_with_detour(detour: &str) -> Value {
        json!({
            "servers": {
                "cloudflare": {
                    "type": "doh",
                    "host": "cloudflare-dns.com",
                    "port": 443,
                    "path": "/dns-query",
                    "bootstrap": ["1.1.1.1"],
                    "detour": detour
                }
            },
            "default_server": "cloudflare"
        })
    }

    #[test]
    fn dns_detour_follows_each_target_profiles_route_final() {
        for outbound in ["节点选择", "Others"] {
            let config = json!({
                "outbound_groups": [{ "tag": outbound, "type": "selector", "outbounds": [] }],
                "route": { "final": { "type": "route", "outbound": outbound } }
            });
            let mut dns = dns_with_detour(CLIENT_DNS_DETOUR_ROUTE_FINAL);

            resolve_dns_detours(&config, &mut dns).unwrap();

            assert_eq!(dns["servers"]["cloudflare"]["detour"], outbound);
            assert_ne!(
                dns["servers"]["cloudflare"]["detour"],
                CLIENT_DNS_DETOUR_ROUTE_FINAL
            );
        }
    }

    #[test]
    fn dns_detour_following_direct_route_final_is_omitted() {
        let config = json!({ "route": { "final": { "type": "direct" } } });
        let mut dns = dns_with_detour(CLIENT_DNS_DETOUR_ROUTE_FINAL);

        resolve_dns_detours(&config, &mut dns).unwrap();

        assert!(dns["servers"]["cloudflare"].get("detour").is_none());
    }

    #[test]
    fn fixed_dns_detour_must_exist_in_target_profile() {
        let config = json!({
            "outbounds": [{ "tag": "Proxy", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "route", "outbound": "Proxy" } }
        });
        let mut valid = dns_with_detour("Proxy");
        resolve_dns_detours(&config, &mut valid).unwrap();
        assert_eq!(valid["servers"]["cloudflare"]["detour"], "Proxy");

        let mut stale = dns_with_detour("节点选择");
        let error = resolve_dns_detours(&config, &mut stale).unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert!(error.message.contains("undefined detour `节点选择`"));
    }

    #[test]
    fn dns_detour_cannot_follow_rejecting_or_missing_route_final() {
        for config in [
            json!({ "route": { "final": { "type": "reject" } } }),
            json!({ "route": { "rules": [] } }),
        ] {
            let mut dns = dns_with_detour(CLIENT_DNS_DETOUR_ROUTE_FINAL);
            let error = resolve_dns_detours(&config, &mut dns).unwrap_err();
            assert_eq!(error.code, "invalid_argument");
            assert!(error.message.contains("route.final"));
        }
    }

    #[test]
    fn imported_app_config_is_composed_against_the_active_profile_before_persisting() {
        let base = json!({
            "outbounds": [{ "tag": "Proxy", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "route", "outbound": "Proxy" } }
        });
        let state = AppState::with_domain_data(
            AppConfig::default(),
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: Default::default(),
                id: "active".into(),
                name: "Active".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: Some(base),
                active: true,
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let mut candidate = AppConfig::default();
        candidate.dns.config = Some(
            serde_json::from_value(dns_with_detour("Missing")).expect("valid client DNS shape"),
        );

        let error = validate_app_config_candidate(&state, &candidate).unwrap_err();

        assert_eq!(error.code, "invalid_argument");
        assert!(error.message.contains("undefined detour `Missing`"));
    }

    #[test]
    fn built_in_dns_detours_do_not_require_profile_outbounds() {
        let config = json!({ "route": { "final": { "type": "direct" } } });

        for target in ["direct", "block"] {
            let mut dns = dns_with_detour(target);
            resolve_dns_detours(&config, &mut dns).unwrap();
            assert_eq!(dns["servers"]["cloudflare"]["detour"], target);
        }
    }
    pub(super) fn verified_profile(
        id: &str,
        order: u32,
        action: CommonRuleAction,
    ) -> (RuleSetProfile, std::path::PathBuf) {
        let source = decode_json(
            serde_json::to_string(&json!({
                "version": 1,
                "name": id,
                "rules": [{"type":"domain_exact","value":format!("{id}.example.com")}]
            }))
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
        let (compiled, _) = RuleSetCompiler.compile(source).unwrap();
        let bytes = encode(&compiled).unwrap();
        let metadata = verify(&bytes, VerifyMode::FullChecksum).unwrap();
        let path = std::env::temp_dir().join(format!(
            "znet-common-rule-{id}-{}-{}.zrs",
            std::process::id(),
            common::now_unix_ms()
        ));
        fs::write(&path, &bytes).unwrap();
        let mut profile = profile(id, order, action);
        profile.artifact = Some(ZrsArtifact {
            path: path.to_string_lossy().into_owned(),
            major_version: metadata.major_version,
            minor_version: metadata.minor_version,
            checksum: metadata.body_checksum,
            file_size: metadata.file_size,
            entry_count: metadata.entry_count(),
            built_at_unix_ms: 0,
        });
        (profile, path)
    }

    #[test]
    fn common_rules_follow_subscription_rules_in_binding_order_and_composition_is_idempotent() {
        let (later, later_path) = verified_profile("later", 20, CommonRuleAction::Reject);
        let (first, first_path) = verified_profile("first", 10, CommonRuleAction::Direct);
        let base = json!({
            "mode":{"type":"rule"},
            "route":{
                "rule_sets":[{"tag":"airport","type":"file","path":"airport.zrs","format":"zrs"}],
                "rules":[{"condition":{"type":"rule_set","tag":"airport"},"action":{"type":"route","outbound":"proxy"}}],
                "final":{"type":"route","outbound":"proxy"}
            }
        });
        let composed = compose_with(&base, true, &[later, first]).unwrap();
        assert_eq!(composed.injected_count, 2);
        let rules = composed.config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules[0]["condition"]["tag"], "airport");
        assert_eq!(rules[1]["action"]["type"], "direct");
        assert_eq!(rules[2]["action"]["type"], "reject");
        let recomposed = compose_with(&composed.config, true, &[]).unwrap();
        assert_eq!(
            recomposed.config["route"]["rules"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            recomposed.config["route"]["rule_sets"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let _ = fs::remove_file(later_path);
        let _ = fs::remove_file(first_path);
    }

    #[test]
    fn startup_reconcile_uses_newly_loaded_common_rules() {
        let (profile, path) = verified_profile("new-default", 10, CommonRuleAction::Direct);
        let base = json!({
            "mode":{"type":"rule"},
            "route":{"rule_sets":[],"rules":[],"final":{"type":"direct"}}
        });
        let mut app = AppConfig::default();
        app.overrides.rules = true;
        crate::configuration::local_edits::migrate_legacy(&mut app, Some("active"));
        let state = AppState::with_domain_data(
            app,
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: Default::default(),
                id: "active".into(),
                name: "Active".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: Some(base),
                active: true,
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            Vec::new(),
            vec![profile],
            Vec::new(),
        );

        let effective = current_effective_config(&state).unwrap().unwrap();
        let expected_tag = common_tag("new-default");

        assert_eq!(effective["route"]["rule_sets"][0]["tag"], expected_tag);
        assert_eq!(
            effective["route"]["rules"][0]["condition"]["tag"],
            common_tag("new-default")
        );
        let options = effective_rule_set_options(&state).unwrap();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].tag, expected_tag);
        assert_eq!(options[0].name, "new-default");
        assert_eq!(options[0].source, "local");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn effective_options_keep_subscription_assets_read_only_but_selectable_by_real_tag() {
        let (mut profile, path) = verified_profile("managed", 0, CommonRuleAction::Direct);
        profile.name = "Airport / AI-Suite".into();
        profile.managed_by_subscription_id = Some("subscription-1".into());
        profile.common_binding = None;
        let base = json!({
            "mode":{"type":"rule"},
            "route":{
                "rule_sets":[{"tag":"AI-Suite","type":"file","path":path,"format":"zrs"}],
                "rules":[],
                "final":{"type":"direct"}
            }
        });
        let state = AppState::with_domain_data(
            AppConfig::default(),
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: Default::default(),
                id: "active".into(),
                name: "Active".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: Some(base),
                active: true,
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            Vec::new(),
            vec![profile],
            Vec::new(),
        );

        let options = effective_rule_set_options(&state).unwrap();

        assert_eq!(options.len(), 1);
        assert_eq!(options[0].tag, "AI-Suite");
        assert_eq!(options[0].name, "Airport / AI-Suite");
        assert_eq!(options[0].source, "subscription");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn proxy_binding_routes_to_the_resolved_proxy_group() {
        let (profile, path) = verified_profile("gfw", 40, CommonRuleAction::Proxy);
        let base = json!({
            "mode":{"type":"rule"},
            "outbound_groups":[{"tag":"Auto","type":"url_test","outbounds":["node"]}],
            "route":{"rule_sets":[],"rules":[],"final":{"type":"direct"}}
        });

        let composed = compose_with(&base, true, &[profile]).unwrap();

        assert_eq!(
            composed.config["route"]["rules"][0]["action"]["type"],
            "route"
        );
        assert_eq!(
            composed.config["route"]["rules"][0]["action"]["outbound"],
            "Auto"
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn subscription_managed_assets_are_never_eligible() {
        let (mut managed, path) = verified_profile("managed", 0, CommonRuleAction::Direct);
        managed.managed_by_subscription_id = Some("subscription-1".into());
        assert_eq!(eligible_profiles(&[managed]).count(), 0);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn undefined_rule_set_references_reject_the_candidate_without_changing_policy() {
        let base = json!({
            "mode":{"type":"rule"},
            "route":{
                "rule_sets":[{"tag":"available","type":"file","path":"available.zrs","format":"zrs"}],
                "rules":[
                    {"condition":{"type":"rule_set","tag":"missing"},"action":{"type":"reject"}},
                    {"condition":{"type":"rule_set","tag":"available"},"action":{"type":"direct"}},
                    {"condition":{"type":"domain","values":["example.com"]},"action":{"type":"direct"}}
                ]
            }
        });
        assert!(compose_with(&base, false, &[]).is_err());
        assert_eq!(base["route"]["rules"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn active_content_and_effective_config_distinguish_no_profile_from_missing_material() {
        let empty_state = AppState::with_domain_data(
            AppConfig::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        assert!(active_content(&empty_state).unwrap().is_none());
        assert!(current_effective_config(&empty_state).unwrap().is_none());

        let missing_material_state = AppState::with_domain_data(
            AppConfig::default(),
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: Default::default(),
                id: "broken".into(),
                name: "Broken".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: None,
                active: true,
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let err = current_effective_config(&missing_material_state).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(err.message.contains("no material"));
    }

    #[tokio::test]
    async fn apply_if_running_succeeds_with_none_config_for_bootstrap_mode() {
        let state = AppState::with_domain_data(
            AppConfig::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        apply_if_running(&state, None).await.unwrap();
    }

    #[test]
    fn validate_app_config_candidate_rejects_invalid_client_edits_without_active_profile() {
        let state = AppState::with_domain_data(
            AppConfig::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let valid = crate::configuration::local_edits::candidate_for_context(
            &AppConfig::default(),
            None,
            std::collections::BTreeMap::from([
                ("localProxy.host".into(), json!("::1")),
                ("localProxy.port".into(), json!(8899)),
                ("routing.injectCommonRules".into(), json!(false)),
            ]),
            &[],
        )
        .unwrap();
        validate_app_config_candidate(&state, &valid).unwrap();

        for (key, value) in [
            ("localProxy.host", json!(null)),
            ("localProxy.host", json!("[127.0.0.1]")),
            ("localProxy.host", json!("224.0.0.1")),
            ("localProxy.port", json!(null)),
            ("urlTest.toleranceMs", json!(null)),
            ("tun.mtu", json!(null)),
            ("dns", json!(null)),
            ("routing.injectCommonRules", json!(null)),
        ] {
            let mut candidate = AppConfig::default();
            candidate.client_edits = Some(std::collections::BTreeMap::from([(
                key.into(),
                value.clone(),
            )]));
            assert!(
                validate_app_config_candidate(&state, &candidate).is_err(),
                "expected rejection without active profile for {key}={value}"
            );
        }
    }

    #[test]
    fn common_rule_status_tolerates_unrelated_corrupt_local_proxy_host() {
        let mut app_config = AppConfig::default();
        app_config.client_edits = Some(std::collections::BTreeMap::from([
            ("localProxy.host".into(), json!("224.0.0.1")),
            ("routing.injectCommonRules".into(), json!(true)),
        ]));
        let active = ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            id: "active".into(),
            name: "Active".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({
                "mode": { "type": "rule" },
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 7890 },
                    "protocol": { "type": "mixed" }
                }],
                "route": { "final": { "type": "direct" } }
            })),
            active: true,
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: ProxyConfigCapabilities::default(),
        };
        let state = AppState::with_domain_data(app_config, vec![active], vec![], vec![], vec![]);

        let current = status(&state).unwrap();
        assert!(current.enabled);
        assert_eq!(current.mode.as_deref(), Some("rule"));
    }

    #[test]
    fn kernel_settings_candidate_uses_imported_scope_instead_of_saved_values() {
        let active = ProxyConfigProfile {
            id: "settings-candidate".into(),
            name: "Settings candidate".into(),
            kernel: "zero".into(),
            format: "json".into(),
            path: None,
            content: Some(json!({
                "mode": { "type": "rule" },
                "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
                "route": { "rules": [], "final": { "type": "direct" } }
            })),
            active: true,
            preserve_rules: None,
            prefer_profile_dns: None,
            policy_selections: Default::default(),
            updated_at_unix_ms: 1,
            created_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        let saved = AppConfig::default();
        let state = AppState::with_domain_data(saved.clone(), vec![active], vec![], vec![], vec![]);
        let mut imported = saved.clone();
        imported.client_edits = Some(std::collections::BTreeMap::from([
            ("routing.injectCommonRules".into(), json!(false)),
            ("urlTest.toleranceMs".into(), json!(65)),
        ]));
        imported.url_test.url = "http://example.com/generate_204".into();
        validate_app_config_candidate(&state, &imported).unwrap();

        imported.url_test.url = "ftp://example.com/generate_204".into();
        assert!(
            validate_app_config_candidate(&state, &imported).is_err(),
            "using the valid saved URL would incorrectly accept this candidate"
        );
        imported.url_test.url = "http://example.com/generate_204".into();
        imported
            .client_edits
            .as_mut()
            .unwrap()
            .insert("dns".into(), json!(null));
        assert!(validate_app_config_candidate(&state, &imported).is_err());
        assert_eq!(*state.app_config().lock().unwrap(), saved);
    }

    #[cfg(unix)]
    #[test]
    fn apply_live_config_synchronizes_managed_http_proxy_and_dial_gate() {
        use crate::configuration::preferences::LocalHttpProxyEndpoint;
        use crate::kernel::zero::queries::KernelRuntimeIdentity;
        use std::process::{Command, Stdio};

        let state = AppState::default();
        let child = Command::new("sh")
            .args(["-c", "read line"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let endpoint_path = "/tmp/znet-rule-overlay-live-test.sock";
        state.runtime_host().install_test_managed_proxy(
            child,
            endpoint_path,
            "inst-rule-overlay",
            LocalHttpProxyEndpoint::Http {
                host: "127.0.0.1".into(),
                port: 7890,
            },
        );

        let updated_config = json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.1", "port": 18890 },
                "protocol": { "type": "mixed" }
            }]
        });

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            apply_live_config(&state, endpoint_path, updated_config.clone(), |_| async {
                assert!(state.runtime_host().owned_http_proxy().is_none());
                assert!(state
                    .runtime_host()
                    .is_suspended_or_retired_managed_proxy_url("http://127.0.0.1:7890"));
                Ok(KernelRuntimeIdentity {
                    core_instance_id: "inst-rule-overlay".into(),
                    config_revision: 2,
                })
            })
            .await
            .unwrap();

            let owned = state.runtime_host().owned_http_proxy().unwrap();
            assert_eq!(
                owned.endpoint,
                LocalHttpProxyEndpoint::Http {
                    host: "127.0.0.1".into(),
                    port: 18890,
                }
            );
            assert!(owned.dial_gate.try_acquire_read().is_some());

            let failing_config = json!({
                "inbounds": [{
                    "tag": "mixed-in",
                    "listen": { "address": "127.0.0.1", "port": 19999 },
                    "protocol": { "type": "mixed" }
                }]
            });
            let err = apply_live_config(&state, endpoint_path, failing_config.clone(), |_| async {
                assert!(state.runtime_host().owned_http_proxy().is_none());
                Err(AppError::internal("simulated apply failure"))
            })
            .await
            .unwrap_err();
            assert_eq!(err.message, "simulated apply failure");
            assert!(state.runtime_host().owned_http_proxy().is_none());

            // Restore an owned proxy, then verify a definite pre-apply rejection rolls back the
            // suspended managed proxy and reopens the dial gate instead of stranding fail-closed.
            assert!(state.runtime_host().update_managed_http_proxy_for_endpoint(
                endpoint_path,
                Some("inst-rule-overlay"),
                Some(pid),
                &updated_config,
            ));
            let err_pre = apply_live_config(&state, endpoint_path, failing_config, |_| async {
                assert!(state.runtime_host().owned_http_proxy().is_none());
                Err(AppError::invalid_argument("pre-flight schema rejected"))
            })
            .await
            .unwrap_err();
            assert_eq!(err_pre.code, "invalid_argument");
            let rolled_back = state.runtime_host().owned_http_proxy().unwrap();
            assert_eq!(
                rolled_back.endpoint,
                LocalHttpProxyEndpoint::Http {
                    host: "127.0.0.1".into(),
                    port: 18890,
                }
            );
            assert!(rolled_back.dial_gate.try_acquire_read().is_some());
        });
    }

    #[test]
    fn validate_app_config_uses_client_edits_dns_handles_missing_material_and_draft_overrides_prefer_profile_dns(
    ) {
        let base = json!({
            "outbounds": [{ "tag": "Proxy", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "route", "outbound": "Proxy" } },
            "runtime": {
                "dns": {
                    "servers": { "profile_dns": { "type": "system" } },
                    "default_server": "profile_dns"
                }
            }
        });
        let profile = ProxyConfigProfile {
            preserve_rules: None,
            prefer_profile_dns: Some(true),
            policy_selections: Default::default(),
            id: "active".into(),
            name: "Active".into(),
            kernel: "zero".into(),
            format: "zero-json".into(),
            path: None,
            content: Some(base.clone()),
            active: true,
            updated_at_unix_ms: 0,
            created_at_unix_ms: 0,
            capabilities: ProxyConfigCapabilities::default(),
        };
        let state = AppState::with_domain_data(
            AppConfig::default(),
            vec![profile],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );

        // Even when prefer_profile_dns == true, explicit DNS draft preview MUST NOT be swallowed.
        let draft: AppDnsConfig = serde_json::from_value(json!({
            "enabled": true,
            "config": {
                "servers": { "draft_dns": { "type": "system" } },
                "default_server": "draft_dns"
            },
            "dnsHijack": false
        }))
        .unwrap();
        let preview = compose_effective_config_with_dns(&state, &base, &draft).unwrap();
        assert_eq!(preview["runtime"]["dns"]["default_server"], "draft_dns");

        // validate_app_config_candidate validates client_edits["dns"], not stale top-level app_config.dns.
        let state_client_dns = AppState::with_domain_data(
            AppConfig::default(),
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: Some(false),
                policy_selections: Default::default(),
                id: "active".into(),
                name: "Active".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: Some(base.clone()),
                active: true,
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let mut dns_with_missing_detour = dns_with_detour("MissingInEdits");
        dns_with_missing_detour["servers"]["local"] = json!({ "type": "system" });
        dns_with_missing_detour["policy"] = json!({ "node_server": "local" });
        let mut candidate = AppConfig::default();
        // Top-level dns is valid/default, while client_edits["dns"] has an undefined detour.
        candidate.client_edits = Some(std::collections::BTreeMap::from([(
            "dns".into(),
            json!({
                "enabled": true,
                "config": dns_with_missing_detour,
                "dnsHijack": false
            }),
        )]));
        let err = validate_app_config_candidate(&state_client_dns, &candidate).unwrap_err();
        assert_eq!(err.code, "invalid_argument");
        assert!(
            err.message.contains("MissingInEdits"),
            "unexpected err: {}",
            err.message
        );

        // Active profile with content: None does not lock out validate_app_config_candidate.
        let no_material_state = AppState::with_domain_data(
            AppConfig::default(),
            vec![ProxyConfigProfile {
                preserve_rules: None,
                prefer_profile_dns: None,
                policy_selections: Default::default(),
                id: "empty-mat".into(),
                name: "EmptyMat".into(),
                kernel: "zero".into(),
                format: "zero-json".into(),
                path: None,
                content: None,
                active: true,
                updated_at_unix_ms: 0,
                created_at_unix_ms: 0,
                capabilities: ProxyConfigCapabilities::default(),
            }],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        validate_app_config_candidate(&no_material_state, &AppConfig::default()).unwrap();
    }
}

#[cfg(test)]
#[path = "rule_overlay_route_editor_tests.rs"]
mod route_editor_tests;
