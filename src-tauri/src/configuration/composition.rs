//! Explicit composition inputs. No AppState, filesystem reads, IPC, or persistence.
use super::{dns, preferences, CompositionReport};
use crate::errors::AppResult;
use crate::models::app_config::AppConfig;
use crate::services::{policy_selection, proxy_config, url_test};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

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

pub(crate) fn finalize(base: &Value, config: Value, inputs: &Inputs) -> AppResult<Candidate> {
    finalize_with_assets(base, config, inputs, |_| Ok(()))
}

/// Resolve verified client assets after all DNS projections and before the
/// final reference check. Every caller still receives a validated candidate.
pub(crate) fn finalize_with_assets(
    base: &Value,
    config: Value,
    inputs: &Inputs,
    materialize: impl FnOnce(&mut Candidate) -> AppResult<()>,
) -> AppResult<Candidate> {
    finalize_with_assets_and_rule_sets(base, config, inputs, &BTreeSet::new(), materialize)
}

pub(crate) fn finalize_with_assets_and_rule_sets(
    base: &Value,
    mut config: Value,
    inputs: &Inputs,
    authorized_paths: &BTreeSet<String>,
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
        let mut source = base.clone();
        super::user_endpoints::merge(&mut source, &inputs.app.user_endpoints)?;
        let projected = super::route_rules::apply_with_authorized_rule_sets(
            base,
            &source,
            metadata,
            authorized_paths,
        )?;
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
    report.apply("local_listener", &["/inbounds"], &mut config, |config| {
        proxy_config::project_endpoint(
            config,
            &inputs.app.local_proxy,
            inputs.app.overrides.listener,
        )
    })?;
    report.apply("client_tun", &["/runtime/tun"], &mut config, |config| {
        if let Some(runtime) = config.get_mut("runtime").and_then(Value::as_object_mut) {
            runtime.remove("tun");
        }
        Ok(())
    })?;
    report.apply("global_dns", &["/runtime/dns"], &mut config, |config| {
        if inputs.app.overrides.dns || config.pointer("/runtime/dns").is_none() {
            dns::apply_global_dns(config, &inputs.app.dns)?;
        }
        Ok(())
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
    report.apply("endpoint_dns", &["/runtime/dns"], &mut config, |config| {
        super::endpoint_dns::apply(config, &inputs.app.user_endpoints)
    })?;
    let mut candidate = Candidate { config, report };
    materialize(&mut candidate)?;
    super::route_integrity::validate(&candidate.config)?;
    Ok(candidate)
}
