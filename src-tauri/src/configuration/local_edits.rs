//! Sparse global client settings and profile-owned endpoint/rule preferences.
use crate::errors::{AppError, AppResult};
use crate::models::app_config::{AppConfig, AppConfigPatch};
use crate::services::{app_config, common::lock, proxy_config};
use crate::state::app_state::AppState;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Edits = BTreeMap<String, Value>;
mod migration;
mod patch;
pub(crate) use migration::migrate_legacy;
pub(crate) use patch::prepare_patch;

fn profile_scoped(key: &str) -> bool {
    matches!(key, "endpoints" | "routeRules" | "ruleSetReferences")
}

pub(crate) fn active(state: &AppState) -> AppResult<(String, Value)> {
    lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|p| p.active)
        .and_then(|p| p.content.clone().map(|v| (p.id.clone(), v)))
        .ok_or_else(|| AppError::invalid_argument("请先选择一份配置，再修改网络设置"))
}

pub(crate) fn context(state: &AppState) -> AppResult<(Option<String>, Value)> {
    let profile = lock(state.proxy_configs(), "proxy_config")?
        .iter()
        .find(|profile| profile.active)
        .cloned();
    Ok(profile
        .filter(|profile| profile.content.is_some())
        .map(|profile| (Some(profile.id), profile.content.unwrap()))
        .unwrap_or_else(|| (None, json!({}))))
}

#[cfg(test)]
pub(crate) fn resolve(
    app: &AppConfig,
    id: Option<&str>,
    base: &Value,
) -> AppResult<(AppConfig, Value)> {
    resolve_with_rule_sets(app, id, base, &BTreeSet::new())
}

pub(crate) fn resolve_for_state(
    state: &AppState,
    app: &AppConfig,
    id: Option<&str>,
    base: &Value,
) -> AppResult<(AppConfig, Value)> {
    let authorized =
        super::native_validation::authorized_rule_set_paths(&*lock(state.rule_sets(), "rule_set")?);
    resolve_with_rule_sets(app, id, base, &authorized)
}

pub(crate) fn resolve_with_rule_sets(
    app: &AppConfig,
    id: Option<&str>,
    base: &Value,
    authorized_paths: &BTreeSet<String>,
) -> AppResult<(AppConfig, Value)> {
    let mut app = app.clone();
    migrate_legacy(&mut app, id);
    // Legacy choices are migrated at load/import; defaults cannot override profiles.
    app.overrides = Default::default();
    let mut source = base.clone();
    super::user_endpoints::merge(&mut source, &app.user_endpoints)?;
    let mut edits = app.client_edits.clone().unwrap_or_default();
    if edits.contains_key("routeRules") || edits.contains_key("ruleSetReferences") {
        return Err(AppError::invalid_argument(
            "路由规则覆盖属于原配置，不能作为全局客户端设置使用",
        ));
    }
    for key in ["endpoints", "routeRules", "ruleSetReferences"] {
        if let Some(value) = id
            .and_then(|id| app.profile_edits.get(id))
            .and_then(|edits| edits.get(key))
        {
            edits.insert(key.into(), value.clone());
        }
    }
    if let Some(metadata) = edits.remove("routeRules") {
        // The digest is of the complete original source, before global edits.
        source = super::route_rules::apply_with_authorized_rule_sets(
            base,
            &source,
            &metadata,
            authorized_paths,
        )?;
    }
    if let Some(metadata) = edits.remove("ruleSetReferences") {
        source = super::rule_references::apply(base, &source, &metadata)?;
    }
    for (key, value) in &edits {
        match key.as_str() {
            "endpoints" => {
                // Global definitions own their state across profile switches.
                let mut prefs = value.clone();
                if let Some(prefs) = prefs.as_object_mut() {
                    for row in &app.user_endpoints {
                        if let Some(tag) = row["tag"].as_str() {
                            prefs.remove(tag);
                        }
                    }
                }
                super::endpoints::apply(&mut source, &prefs)?;
            }
            "localProxy.host" | "localProxy.port" => {
                proxy_config::project_endpoint(&mut source, &app.local_proxy, false)?;
                let inbounds = source["inbounds"]
                    .as_array_mut()
                    .ok_or_else(|| AppError::invalid_argument("配置没有本地代理入口"))?;
                let entry = inbounds
                    .iter_mut()
                    .find(|v| {
                        matches!(
                            v.pointer("/protocol/type").and_then(Value::as_str),
                            Some("mixed" | "http" | "socks5")
                        )
                    })
                    .ok_or_else(|| {
                        AppError::invalid_argument(
                            "配置没有本地代理入口；本地修改不会自动添加监听器",
                        )
                    })?;
                let field = if key.ends_with("host") {
                    "address"
                } else {
                    "port"
                };
                entry["listen"][field] = value.clone();
            }
            "urlTest.url" => {
                object(&mut source, "runtime")?.insert("latency_test_url".into(), value.clone());
            }
            "urlTest.toleranceMs" => {
                if let Some(groups) = source
                    .get_mut("outbound_groups")
                    .and_then(Value::as_array_mut)
                {
                    for group in groups
                        .iter_mut()
                        .filter(|v| matches!(v["type"].as_str(), Some("url_test" | "urltest")))
                    {
                        group["tolerance_ms"] = value.clone();
                    }
                }
                app.url_test.tolerance_ms = value
                    .as_u64()
                    .ok_or_else(|| AppError::invalid_argument("invalid tolerance"))?;
            }
            "runtime.udpUpstreamIdleTimeoutSeconds" => {
                let timeout = value.as_u64().filter(|value| *value > 0).ok_or_else(|| {
                    AppError::invalid_argument("UDP 上游空闲时间必须是大于 0 的整数秒")
                })?;
                object(&mut source, "runtime")?
                    .insert("udp_upstream_idle_timeout_seconds".into(), json!(timeout));
                app.runtime.udp_upstream_idle_timeout_seconds = timeout;
            }
            "dns" => {
                app.dns = serde_json::from_value(value.clone()).map_err(invalid)?;
                app.overrides.dns = true;
                app.tun.dns_hijack = app.dns.dns_hijack;
                // Command-owned TUN uses the client preference without adding
                // an incomplete native TUN block to the source projection.
                if let Some(tun) = source
                    .pointer_mut("/runtime/tun")
                    .filter(|tun| !tun.is_null())
                {
                    let tun = tun.as_object_mut().ok_or_else(|| {
                        AppError::invalid_argument("runtime.tun must be an object")
                    })?;
                    tun.insert("dns_hijack".into(), json!(app.dns.dns_hijack));
                }
            }
            "bypass" => {
                app.bypass = Some(serde_json::from_value(value.clone()).map_err(invalid)?);
                crate::services::bypass::normalize(&mut app)?;
                app.overrides.bypass = true;
            }
            "routing.injectCommonRules" => {
                app.routing.inject_common_rules = value
                    .as_bool()
                    .ok_or_else(|| AppError::invalid_argument("invalid rule setting"))?;
                app.overrides.rules = true;
            }
            key if key.starts_with("tun.") => {
                let runtime = object(&mut source, "runtime")?;
                let tun = runtime
                    .entry("tun")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or_else(|| AppError::invalid_argument("runtime.tun must be an object"))?;
                tun.insert(snake(&key[4..]), value.clone());
            }
            _ => {
                return Err(AppError::invalid_argument(format!(
                    "不支持的本地修改字段：{key}"
                )))
            }
        }
    }
    Ok((app, source))
}

fn object<'a>(
    value: &'a mut Value,
    key: &str,
) -> AppResult<&'a mut serde_json::Map<String, Value>> {
    value
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("配置必须为对象"))?
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument(format!("{key} must be an object")))
}
fn invalid(e: serde_json::Error) -> AppError {
    AppError::invalid_argument(e.to_string())
}
pub(crate) fn snake(key: &str) -> String {
    let mut result = String::new();
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            result.push('_');
            result.push(c.to_ascii_lowercase());
        } else {
            result.push(c);
        }
    }
    result
}

pub(crate) fn candidate(
    previous: &AppConfig,
    id: &str,
    changes: Edits,
    reset: &[String],
) -> AppResult<AppConfig> {
    let mut next = previous.clone();
    migrate_legacy(&mut next, Some(id));
    for key in reset {
        if profile_scoped(key) {
            if let Some(edits) = next.profile_edits.get_mut(id) {
                edits.remove(key);
            }
        } else {
            next.client_edits.as_mut().unwrap().remove(key);
        }
    }
    for (key, value) in changes {
        validate_field(previous, &key, &value)?;
        if profile_scoped(&key) {
            next.profile_edits
                .entry(id.to_owned())
                .or_default()
                .insert(key, value);
        } else {
            next.client_edits.as_mut().unwrap().insert(key, value);
        }
    }
    if next.profile_edits.get(id).is_some_and(BTreeMap::is_empty) {
        next.profile_edits.remove(id);
    }
    Ok(next)
}

fn validate_field(app: &AppConfig, key: &str, value: &Value) -> AppResult<()> {
    if key == "endpoints" {
        return super::endpoints::validate(value);
    }
    if key == "routeRules" {
        return super::route_rules::validate(value);
    }
    if key == "ruleSetReferences" {
        return super::rule_references::validate_metadata(value);
    }
    let (section, field) = key.split_once('.').unwrap_or((key, ""));
    let allowed = match section {
        "localProxy" => matches!(field, "host" | "port"),
        "urlTest" => matches!(field, "url" | "toleranceMs"),
        "runtime" => field == "udpUpstreamIdleTimeoutSeconds",
        "tun" => matches!(
            field,
            "name"
                | "tag"
                | "addr"
                | "secondaryAddr"
                | "mtu"
                | "includeCidrs"
                | "excludeCidrs"
                | "dualStack"
                | "dnsHijack"
                | "autoRoute"
                | "strictRoute"
        ),
        "routing" => field == "injectCommonRules",
        "dns" | "bypass" => field.is_empty(),
        _ => false,
    };
    if !allowed {
        return Err(AppError::invalid_argument(format!(
            "不支持的本地修改字段：{key}"
        )));
    }
    let mut patch = json!({});
    patch[section] = if field.is_empty() {
        value.clone()
    } else {
        json!({field:value})
    };
    let patch: AppConfigPatch = serde_json::from_value(patch).map_err(invalid)?;
    app_config::prepare_update(app, patch)?;
    Ok(())
}

pub(crate) fn validate_client_edits(app: &AppConfig, edits: &Edits) -> AppResult<()> {
    for (key, value) in edits {
        if profile_scoped(key) {
            return Err(AppError::invalid_argument(
                "端点与路由规则偏好不能作为全局客户端设置导入",
            ));
        }
        validate_field(app, key, value)?;
    }
    Ok(())
}

pub(crate) fn settings(
    state: &AppState,
    saved: &AppConfig,
    id: Option<&str>,
    base: &Value,
) -> AppResult<Value> {
    let (app, source) = resolve_for_state(state, saved, id, base)?;
    project_settings(&app, &source)
}

fn project_settings(app: &AppConfig, source: &Value) -> AppResult<Value> {
    let mut settings = serde_json::to_value(app).map_err(invalid)?;
    let mut listener_view = source.clone();
    proxy_config::project_endpoint(&mut listener_view, &app.local_proxy, false)?;
    let listen = listener_view
        .get("inbounds")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|entry| {
            matches!(
                entry.pointer("/protocol/type").and_then(Value::as_str),
                Some("mixed" | "http" | "socks5")
            )
        })
        .and_then(|entry| entry.get("listen"));
    settings["localProxy"]["host"] = listen
        .and_then(|v| v.get("address"))
        .cloned()
        .unwrap_or_else(|| json!(""));
    settings["localProxy"]["port"] = listen
        .and_then(|v| v.get("port"))
        .cloned()
        .unwrap_or_else(|| json!(0));
    settings["urlTest"]["url"] = source
        .pointer("/runtime/latency_test_url")
        .cloned()
        .unwrap_or_else(|| json!(app.url_test.url));
    settings["runtime"]["udpUpstreamIdleTimeoutSeconds"] = source
        .pointer("/runtime/udp_upstream_idle_timeout_seconds")
        .cloned()
        .unwrap_or_else(|| json!(app.runtime.udp_upstream_idle_timeout_seconds));
    let tolerances: Vec<Value> = source
        .get("outbound_groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|group| matches!(group["type"].as_str(), Some("url_test" | "urltest")))
        .map(|group| {
            group
                .get("tolerance_ms")
                .cloned()
                .unwrap_or_else(|| json!(app.url_test.tolerance_ms))
        })
        .collect();
    if let Some(first) = tolerances
        .first()
        .filter(|first| tolerances.iter().all(|v| v == *first))
    {
        settings["urlTest"]["toleranceMs"] = first.clone();
    }
    let params = super::preferences::tun_params_for(app, source, app.tun.clone())?;
    if let Some(tun) = settings["tun"].as_object_mut() {
        for (key, value) in tun {
            if let Some(selected) = params.get(snake(key)) {
                *value = selected.clone();
            }
        }
    }
    if !app.overrides.dns {
        if let Some(dns) = source.pointer("/runtime/dns") {
            settings["dns"] = json!({"enabled":true,"config":dns,"dnsHijack":params["dns_hijack"]});
        }
    }
    Ok(settings)
}

pub(crate) fn view(state: &AppState) -> AppResult<Value> {
    let (id, base) = active(state)?;
    let saved = lock(state.app_config(), "app_config")?.clone();
    let (app, source) = resolve_for_state(state, &saved, Some(&id), &base)?;
    let settings = project_settings(&app, &source)?;
    let tolerances: Vec<Value> = source
        .get("outbound_groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|group| matches!(group["type"].as_str(), Some("url_test" | "urltest")))
        .map(|group| {
            group
                .get("tolerance_ms")
                .cloned()
                .unwrap_or_else(|| json!(app.url_test.tolerance_ms))
        })
        .collect();
    let edited = app.client_edits.clone().unwrap_or_default();
    Ok(
        json!({"profileId":id,"settings":settings,"editedFields":edited.keys().collect::<Vec<_>>(),
        "sourceEndpoint":super::preferences::endpoint_for(&saved,&base).ok(),"sourceBypass":base.pointer("/route/bypass"),"groupTolerances":tolerances}),
    )
}

#[cfg(test)]
#[path = "local_edits_tests.rs"]
mod tests;
