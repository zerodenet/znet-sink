//! Explicit composition inputs. No AppState, filesystem reads, IPC, or persistence.
use super::{dns, preferences, CompositionReport};
use crate::errors::AppResult;
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::ProxyConfigProfile;
use crate::models::subscription::SubscriptionProfile;
use crate::services::{common, policy_selection, proxy_config, url_test};
use crate::state::app_state::AppState;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CompositionOptions {
    /// When `true` and the profile carries its own `/runtime/dns` object,
    /// preserve the profile DNS instead of applying global client DNS overrides.
    pub prefer_profile_dns: bool,
}

/// Pure, repository-wide resolver for `prefer_profile_dns`.
/// Checks the target/active `ProxyConfigProfile` first, then falls back to its
/// linked `SubscriptionProfile` when the profile field is unset.
pub(crate) fn resolve_prefer_profile_dns_from(
    profiles: &[ProxyConfigProfile],
    subscriptions: &[SubscriptionProfile],
    profile_id: Option<&str>,
    base: Option<&Value>,
) -> bool {
    let profile = match profile_id {
        Some(id) => profiles.iter().find(|profile| profile.id == id),
        None => base
            .and_then(|base| {
                profiles
                    .iter()
                    .find(|profile| profile.active && profile.content.as_ref() == Some(base))
                    .or_else(|| {
                        profiles
                            .iter()
                            .find(|profile| profile.content.as_ref() == Some(base))
                    })
            })
            .or_else(|| profiles.iter().find(|profile| profile.active)),
    };
    if let Some(flag) = profile.and_then(|profile| profile.prefer_profile_dns) {
        return flag;
    }
    let resolved_id = profile_id.or_else(|| profile.map(|profile| profile.id.as_str()));
    let Some(resolved_id) = resolved_id else {
        return false;
    };
    subscriptions
        .iter()
        .find(|source| source.target_proxy_config_id.as_deref() == Some(resolved_id))
        .and_then(|source| source.prefer_profile_dns)
        .unwrap_or(false)
}

pub(crate) fn resolve_prefer_profile_dns(
    state: &AppState,
    profile_id: Option<&str>,
    base: Option<&Value>,
) -> AppResult<bool> {
    let profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    let subscriptions = common::lock(state.subscriptions(), "subscription")?;
    Ok(resolve_prefer_profile_dns_from(
        &profiles,
        &subscriptions,
        profile_id,
        base,
    ))
}

/// Pure, repository-wide resolver for `preserve_rules` (defaults to `true`).
pub(crate) fn resolve_preserve_rules_from(
    profiles: &[ProxyConfigProfile],
    subscriptions: &[SubscriptionProfile],
    profile_id: Option<&str>,
    base: Option<&Value>,
) -> bool {
    let profile = match profile_id {
        Some(id) => profiles.iter().find(|profile| profile.id == id),
        None => base
            .and_then(|base| {
                profiles
                    .iter()
                    .find(|profile| profile.active && profile.content.as_ref() == Some(base))
                    .or_else(|| {
                        profiles
                            .iter()
                            .find(|profile| profile.content.as_ref() == Some(base))
                    })
            })
            .or_else(|| profiles.iter().find(|profile| profile.active)),
    };
    if let Some(flag) = profile.and_then(|profile| profile.preserve_rules) {
        return flag;
    }
    let resolved_id = profile_id.or_else(|| profile.map(|profile| profile.id.as_str()));
    let Some(resolved_id) = resolved_id else {
        return true;
    };
    subscriptions
        .iter()
        .find(|source| source.target_proxy_config_id.as_deref() == Some(resolved_id))
        .and_then(|source| source.preserve_rules)
        .unwrap_or(true)
}

pub(crate) fn resolve_preserve_rules(
    state: &AppState,
    profile_id: Option<&str>,
    base: Option<&Value>,
) -> AppResult<bool> {
    let profiles = common::lock(state.proxy_configs(), "proxy_config")?;
    let subscriptions = common::lock(state.subscriptions(), "subscription")?;
    Ok(resolve_preserve_rules_from(
        &profiles,
        &subscriptions,
        profile_id,
        base,
    ))
}

pub(crate) struct Inputs {
    pub source_profile_id: Option<String>,
    pub app: AppConfig,
    pub supports_tolerance: bool,
    pub selections: BTreeMap<String, String>,
}
pub(crate) struct Candidate {
    pub config: Value,
    pub report: CompositionReport,
}

#[allow(dead_code)]
pub(crate) fn finalize(base: &Value, config: Value, inputs: &Inputs) -> AppResult<Candidate> {
    finalize_with_assets_and_options(base, config, inputs, CompositionOptions::default(), |_| Ok(()))
}

#[allow(dead_code)]
pub(crate) fn finalize_with_options(
    base: &Value,
    config: Value,
    inputs: &Inputs,
    options: CompositionOptions,
) -> AppResult<Candidate> {
    finalize_with_assets_and_options(base, config, inputs, options, |_| Ok(()))
}

/// Resolve verified client assets after all DNS projections and before the
/// final reference check. Every caller still receives a validated candidate.
#[allow(dead_code)]
pub(crate) fn finalize_with_assets(
    base: &Value,
    config: Value,
    inputs: &Inputs,
    materialize: impl FnOnce(&mut Candidate) -> AppResult<()>,
) -> AppResult<Candidate> {
    finalize_with_assets_and_options(
        base,
        config,
        inputs,
        CompositionOptions::default(),
        materialize,
    )
}

/// Apply client global DNS unless `prefer_profile_dns` is enabled and the
/// profile defines a non-null `/runtime/dns` configuration.
pub(crate) fn apply_profile_dns_preference(
    config: &mut Value,
    base: &Value,
    app: &AppConfig,
    prefer_profile_dns: bool,
) -> AppResult<()> {
    let profile_dns = config
        .pointer("/runtime/dns")
        .filter(|value| value.is_object())
        .cloned()
        .or_else(|| {
            base.pointer("/runtime/dns")
                .filter(|value| value.is_object())
                .cloned()
        });
    if prefer_profile_dns {
        if let Some(dns_obj) = profile_dns {
            if config.pointer("/runtime/dns").is_none() {
                if let Some(root) = config.as_object_mut() {
                    let runtime = root
                        .entry("runtime".to_string())
                        .or_insert_with(|| Value::Object(serde_json::Map::new()));
                    if let Some(runtime_obj) = runtime.as_object_mut() {
                        runtime_obj.insert("dns".to_string(), dns_obj);
                    }
                }
            }
            return Ok(());
        }
    }
    if app.overrides.dns || config.pointer("/runtime/dns").is_none() {
        dns::apply_global_dns(config, &app.dns)?;
    }
    Ok(())
}

pub(crate) fn finalize_with_assets_and_options(
    base: &Value,
    mut config: Value,
    inputs: &Inputs,
    options: CompositionOptions,
    materialize: impl FnOnce(&mut Candidate) -> AppResult<()>,
) -> AppResult<Candidate> {
    let mut report = CompositionReport {
        source_profile_id: inputs.source_profile_id.clone(),
        ..Default::default()
    };
    let mut profile_rules = if let Some(metadata) = inputs
        .source_profile_id
        .as_deref()
        .and_then(|id| inputs.app.profile_edits.get(id))
        .and_then(|edits| edits.get("routeRules"))
    {
        let projected = super::route_rules::apply(base, metadata)?;
        report.compare("profile_route_rules", &["/route/rules"], base, &projected);
        Some(projected)
    } else {
        None
    };
    if let Some(metadata) = inputs
        .source_profile_id
        .as_deref()
        .and_then(|id| inputs.app.profile_edits.get(id))
        .and_then(|edits| edits.get("ruleSetReferences"))
    {
        let before = profile_rules.as_ref().unwrap_or(base);
        let after = super::rule_references::apply(base, before, metadata)?;
        report.compare(
            "profile_rule_references",
            &["/route/rules", "/route/bypass", "/runtime/dns/dispatch"],
            before,
            &after,
        );
        profile_rules = Some(after);
    }
    report.compare(
        "common_rules",
        &["/route/rule_sets", "/route/rules"],
        profile_rules.as_ref().unwrap_or(base),
        &config,
    );
    let (effective_sniff, effective_sniff_override) =
        preferences::effective_tun_sniff(&inputs.app, &config);
    report.apply("local_listener", &["/inbounds"], &mut config, |config| {
        proxy_config::project_endpoint(
            config,
            &inputs.app.local_proxy,
            inputs.app.overrides.listener,
        )?;
        preferences::apply_inbound_sniff(config, effective_sniff, effective_sniff_override)
    })?;
    report.apply("client_tun", &["/runtime/tun"], &mut config, |config| {
        if let Some(runtime) = config.get_mut("runtime").and_then(Value::as_object_mut) {
            runtime.remove("tun");
        }
        Ok(())
    })?;
    report.apply("global_dns", &["/runtime/dns"], &mut config, |config| {
        apply_profile_dns_preference(config, base, &inputs.app, options.prefer_profile_dns)
    })?;
    report.apply(
        "urltest_override",
        &["/runtime/latency_test_url", "/outbound_groups"],
        &mut config,
        |config| {
            url_test::apply_url_with_preference(
                config,
                &inputs.app.url_test.url,
                inputs.app.overrides.url_test,
            )?;
            if inputs.supports_tolerance {
                url_test::apply_tolerance(
                    config,
                    inputs.app.url_test.tolerance_ms,
                    inputs.app.overrides.url_test,
                )?;
            }
            Ok(())
        },
    )?;
    report.apply(
        "saved_selections",
        &["/outbound_groups"],
        &mut config,
        |config| {
            policy_selection::apply_selections(config, &inputs.selections);
            Ok(())
        },
    )?;
    report.apply(
        "bypass",
        &[
            "/route/bypass",
            "/runtime/tun/exclude_cidrs",
            "/runtime/dns",
        ],
        &mut config,
        |config| preferences::apply_bypass(config, base, &inputs.app),
    )?;
    let mut candidate = Candidate { config, report };
    materialize(&mut candidate)?;
    super::route_integrity::validate(&candidate.config)?;
    Ok(candidate)
}

#[cfg(test)]
mod prefer_profile_dns_tests {
    use super::*;
    use crate::models::dns_config::ClientDnsConfig;
    use serde_json::json;

    fn app_with_global_dns() -> AppConfig {
        let mut app = AppConfig::default();
        app.overrides.dns = true;
        app.dns.enabled = true;
        app.dns.config = Some(
            serde_json::from_value::<ClientDnsConfig>(json!({
                "servers": {
                    "global": { "type": "udp", "host": "1.1.1.1", "port": 53 }
                },
                "default_server": "global"
            }))
            .unwrap(),
        );
        app
    }

    #[test]
    fn prefer_profile_dns_preserves_profile_dns_over_global_override() {
        let base = json!({
            "inbounds": [],
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "direct" } },
            "runtime": {
                "dns": {
                    "servers": {
                        "profile-dns": { "address": "https://223.5.5.5/dns-query" }
                    }
                }
            }
        });
        let inputs = Inputs {
            source_profile_id: None,
            app: app_with_global_dns(),
            supports_tolerance: true,
            selections: BTreeMap::new(),
        };

        let default_candidate = finalize(&base, base.clone(), &inputs).unwrap();
        assert!(
            default_candidate
                .config
                .pointer("/runtime/dns/servers/global")
                .is_some(),
            "without prefer_profile_dns, global DNS override applies"
        );

        let preferred_candidate = finalize_with_options(
            &base,
            base.clone(),
            &inputs,
            CompositionOptions {
                prefer_profile_dns: true,
            },
        )
        .unwrap();
        assert!(
            preferred_candidate
                .config
                .pointer("/runtime/dns/servers/profile-dns")
                .is_some(),
            "with prefer_profile_dns=true, profile DNS must be preserved"
        );
        assert!(
            preferred_candidate
                .config
                .pointer("/runtime/dns/servers/global")
                .is_none()
        );
    }

    #[test]
    fn prefer_profile_dns_falls_back_to_global_dns_when_profile_has_no_dns() {
        let base = json!({
            "inbounds": [],
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "direct" } }
        });
        let inputs = Inputs {
            source_profile_id: None,
            app: app_with_global_dns(),
            supports_tolerance: true,
            selections: BTreeMap::new(),
        };

        let candidate = finalize_with_options(
            &base,
            base.clone(),
            &inputs,
            CompositionOptions {
                prefer_profile_dns: true,
            },
        )
        .unwrap();
        assert!(
            candidate
                .config
                .pointer("/runtime/dns/servers/global")
                .is_some(),
            "when profile omits /runtime/dns, global DNS still applies as fallback"
        );
    }

    #[test]
    fn tun_sniff_and_override_propagate_to_managed_inbounds_and_tun_params_and_parse_in_zero_core() {
        let base = json!({
            "inbounds": [{
                "tag": "mixed-in",
                "listen": { "address": "127.0.0.1", "port": 7890 },
                "protocol": { "type": "mixed" }
            }],
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "final": { "type": "direct" } }
        });

        for (sniff, override_dest) in [(true, true), (true, false), (false, false), (false, true)] {
            let mut app = AppConfig::default();
            let mut edits = BTreeMap::new();
            edits.insert("tun.sniff".to_string(), json!(sniff));
            edits.insert(
                "tun.sniffOverrideDestination".to_string(),
                json!(override_dest),
            );
            app.client_edits = Some(edits);

            let (resolved_app, resolved_source) =
                crate::configuration::local_edits::resolve(&app, Some("prof-1"), &base).unwrap();
            let tun_params = preferences::tun_params_for(
                &resolved_app,
                &resolved_source,
                resolved_app.tun.clone(),
            )
            .unwrap();
            assert_eq!(tun_params["sniff"], json!(sniff));
            assert_eq!(
                tun_params["sniff_override_destination"],
                json!(override_dest)
            );

            let inputs = Inputs {
                source_profile_id: Some("prof-1".into()),
                app: resolved_app,
                supports_tolerance: true,
                selections: BTreeMap::new(),
            };
            let candidate = finalize(&base, resolved_source, &inputs).unwrap();
            assert_eq!(candidate.config["inbounds"][0]["sniff"], json!(sniff));
            assert_eq!(
                candidate.config["inbounds"][0]["sniff_override_destination"],
                json!(override_dest)
            );

            // Validate composed inbounds + declarative runtime.tun directly against Zero Core's RuntimeConfig parser.
            let mut with_tun = candidate.config.clone();
            with_tun["runtime"]["tun"] = tun_params;
            let parsed = zero_config::RuntimeConfig::parse(&with_tun.to_string())
                .expect("composed config with sniff flags must satisfy Zero Core RuntimeConfig");
            assert_eq!(parsed.inbounds[0].sniff, sniff);
            assert_eq!(parsed.inbounds[0].sniff_override_destination, override_dest);
            let parsed_tun = parsed.runtime.tun.expect("runtime.tun parsed");
            assert_eq!(parsed_tun.sniff, sniff);
            assert_eq!(parsed_tun.sniff_override_destination, override_dest);
        }
    }
}
