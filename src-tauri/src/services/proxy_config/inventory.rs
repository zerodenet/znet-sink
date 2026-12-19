//! Save selectable inventory independently of permission to run its route.
use super::*;
use crate::models::proxy_config::ProxyRuleSetSource;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Batch {
    pub bodies: Vec<(String, String)>,
    pub warning: Option<AppError>,
    pub remaining: usize,
    pub decoded_remaining: usize,
    pub offset: usize,
}

impl Default for Batch {
    fn default() -> Self {
        Self {
            bodies: Vec::new(),
            warning: None,
            remaining: MAX_SUBSCRIPTION_BYTES,
            decoded_remaining: MAX_SUBSCRIPTION_BYTES,
            offset: 0,
        }
    }
}

pub(super) struct Resume {
    pub response: znet_client_capabilities::network::Response,
    pub batch: Batch,
    pub via_proxy: bool,
    pub revision: u64,
    pub generation: u64,
}

// At most two decoded main/provider batches per host. Never persist response
// bytes or retain a network lease. On eviction/restart revalidate the source hash.
#[derive(Default)]
pub(crate) struct ProviderResumes(std::sync::Mutex<BTreeMap<String, Resume>>);

impl ProviderResumes {
    pub(super) fn remove(&self, id: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }
    pub(super) fn put(&self, id: &str, value: Resume) {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() >= 2 {
            entries.pop_first();
        }
        entries.insert(id.to_owned(), value);
    }
    pub(super) fn take(&self, cfg: &ProxyConfig, generation: u64) -> Option<Resume> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&cfg.id)
            .filter(|r| pending(cfg) && cfg.revision == r.revision && generation == r.generation)
    }
}

#[test]
fn provider_uri_resume_is_one_shot_and_cannot_bypass_route_validation() {
    let mut cfg: ProxyConfig = serde_json::from_value(serde_json::json!({
        "id":"fixture", "name":"fixture", "revision":1, "createdAtUnixMs":1, "updatedAtUnixMs":1,
        "subscription":{"url":"https://example.invalid/fixture", "routingState":"pending"}
    }))
    .unwrap();
    let cache = ProviderResumes::default();
    let put = || {
        cache.put("fixture", Resume {
        response: znet_client_capabilities::network::Response {
            status: 200,
            headers: Default::default(),
            sent_conditional_headers: false,
            body: b"proxy-providers: {p: {type: http, url: 'https://example.invalid/p'}}\nproxy-groups: [{name: G, use: [p]}]\nrules: ['MATCH,G']".to_vec(),
        },
        batch: Batch {
            bodies: vec![("p".into(), "http://dTpw@proxy.invalid:80#A\n# comment\nhttps://example.invalid/path".into())],
            offset: 1,
            ..Default::default()
        },
        via_proxy: false, revision: 1, generation: 2,
    })
    };
    put();
    assert!(cache.take(&cfg, 3).is_none());
    put();
    cfg.revision = 2;
    assert!(cache.take(&cfg, 2).is_none());
    cfg.revision = 1;
    put();
    let resume = cache.take(&cfg, 2).unwrap();
    assert!(cache.take(&cfg, 2).is_none());
    let (parsed, warning) = subscription_parser::parse_remote_inventory(
        std::str::from_utf8(&resume.response.body).unwrap(),
        SubscriptionFormat::Auto,
        true,
        resume.batch.bodies,
    )
    .unwrap();
    assert_eq!(parsed.node_count, 1);
    assert!(parsed.content.get("_blocked_source").is_some());
    cfg.content = Some(parsed.content);
    record_warning(
        cfg.subscription.as_mut().unwrap(),
        warning.unwrap(),
        Reason::SubscriptionParse,
    );
    put();
    assert!(cache.take(&cfg, 2).is_none());
    assert!(require_routing_ready(&cfg).is_err());
    let dir = tempfile::tempdir().unwrap();
    assert!(compose::build_runtime_config(&Default::default(), &cfg, dir.path(), None).is_err());
}

pub(super) fn record_warning(sub: &mut SubscriptionOptions, error: AppError, reason: Reason) {
    sub.routing_state = Some(RoutingState::Blocked);
    sub.last_error = Some(safe_sync_diagnostic(reason, &error.message).into());
    sub.last_error_reason = Some(reason);
    sub.last_error_detail = error.details.and_then(|mut value| {
        if reason == Reason::ProviderHttp {
            value = value.get_mut("diagnostic")?.take();
        }
        serde_json::from_value(value).ok()
    });
    sub.restrict_diagnostic_context();
}

pub(super) fn retains_nodes(snapshot: &ProxyConfig, next: &Value) -> bool {
    let tags: std::collections::BTreeSet<_> = subscription_options::proxy_node_tags(next)
        .into_iter()
        .collect();
    snapshot.content.as_ref().is_some_and(|old| {
        subscription_options::proxy_node_tags(old)
            .iter()
            .all(|tag| tags.contains(tag))
    })
}

pub(super) fn validate(
    state: &AppState,
    candidate: &ProxyConfig,
) -> AppResult<Option<(AppError, Reason)>> {
    let app = state.get_app_config()?;
    let bundle = compose::build_runtime_config(&app, candidate, state.db().data_dir(), None);
    let record = |stage, success: bool| {
        crate::services::file_logger::emit(
            "info",
            "subscription",
            stage,
            Some(serde_json::json!({"success": success, "rule_sets": candidate.rule_sets.len()})),
        )
    };
    record("subscription.compose", bundle.is_ok());
    let bundle = match bundle {
        Ok(bundle) => bundle,
        Err(_) => {
            return Ok(Some((
                main_failure(
                    AppError::invalid_argument("订阅配置组合失败"),
                    MainFailure::Compose,
                ),
                Reason::SubscriptionCandidate,
            )))
        }
    };
    let validation = compose::validate_kernel_candidate(&bundle);
    record("subscription.candidate", validation.is_ok());
    Ok(validation.err().map(|error| {
        let reason = match error.details.as_ref().and_then(|d| d["reason"].as_str()) {
            Some("kernel_config_schema") => Reason::KernelConfigSchema,
            Some("kernel_dns_validation") => Reason::KernelDnsValidation,
            _ => Reason::SubscriptionCandidate,
        };
        (main_failure(error, MainFailure::Validate), reason)
    }))
}

// Resume directly from the persisted declarations, not a second main request.
// No artifact reference becomes executable until the entire candidate validates.
pub(super) async fn finish_rules(
    state: &AppState,
    snapshot: &ProxyConfig,
    generation: u64,
    token: &crate::state::sync_registry::SyncToken,
    route: RouteResolver,
    guard: Option<&ProfileOperationGuard>,
    operation: Option<&Receipt>,
) -> AppResult<SyncProxyConfigOutcome> {
    let mut candidate = snapshot.clone();
    let total = candidate.rule_sets.len();
    let fail = |error, reason| {
        sync_failure(
            state,
            token,
            snapshot,
            error,
            false,
            guard,
            generation,
            reason,
            snapshot
                .subscription
                .as_ref()
                .and_then(|s| s.last_main_download),
        )
    };
    for (index, entry) in candidate.rule_sets.iter_mut().enumerate() {
        if state.is_shutting_down()
            || !token.is_valid()
            || state.get_app_config()?.selection_generation != generation
        {
            return Err(AppError::conflict(
                "proxy_config",
                &snapshot.id,
                "配置已变化，请核对",
            ));
        }
        if !matches!(entry.source, ProxyRuleSetSource::Remote { .. }) {
            return fail(
                AppError::invalid_argument("规则集来源无效"),
                Reason::SubscriptionRules,
            );
        }
        if let Err(failure) = rule_artifact::refresh_subscription_rule_set(
            state.capabilities().clone(),
            state.db().clone(),
            entry,
            route.clone(),
        )
        .await
        {
            return fail(failure.blocked(index + 1, total), failure.reason());
        }
    }
    if let Some(sub) = &mut candidate.subscription {
        sub.routing_state = None;
    }
    if let Some((error, reason)) = validate(state, &candidate)? {
        return fail(error, reason);
    }
    let (saved, apply_outcome) = runtime_apply::apply_refresh_tracked(
        state,
        snapshot,
        generation,
        guard,
        None,
        operation,
        |cfg| {
            if !token.is_valid()
                || cfg.revision != snapshot.revision
                || !subscription_snapshot_matches(cfg, snapshot)
            {
                return Ok(false);
            }
            cfg.rule_sets = candidate.rule_sets;
            cfg.updated_at_unix_ms = now_unix_ms();
            if let Some(sub) = &mut cfg.subscription {
                sub.routing_state = None;
                sub.clash_rules_verified = true;
                sub.last_checked_at_unix_ms = Some(cfg.updated_at_unix_ms);
            }
            Ok(true)
        },
        || {},
    )
    .await?;
    Ok(SyncProxyConfigOutcome {
        config: redact_for_ui(saved),
        content_updated: false,
        rule_sets_updated: total,
        apply_outcome,
    })
}

pub(super) fn pending(config: &ProxyConfig) -> bool {
    config
        .subscription
        .as_ref()
        .is_some_and(|s| s.routing_state == Some(RoutingState::Pending))
}

// One runner plus a coalesced wakeup. The DB is the queue, including after restart.
static QUEUED: AtomicBool = AtomicBool::new(false);
static RUNNER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) fn wake(app: &AppHandle) {
    if QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _runner = RUNNER.lock().await;
        QUEUED.store(false, Ordering::Release);
        let state = app.state::<AppState>();
        let targets = match state.proxy_configs().read() {
            Ok(configs) => configs
                .iter()
                .filter(|c| pending(c) && !c.is_managed())
                .map(|c| (c.id.clone(), c.revision))
                .collect::<Vec<_>>(),
            Err(_) => {
                crate::services::file_logger::emit(
                    "warn",
                    "subscription",
                    "subscription.routing.unavailable",
                    None,
                );
                return;
            }
        };
        for (id, revision) in targets {
            if state.is_shutting_down() {
                break;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            if !super::foreground_sync::is_foreground() {
                break;
            }
            if !state.get_active_proxy_config().is_ok_and(|active| {
                active
                    .as_ref()
                    .is_none_or(|cfg| require_refresh_admitted(cfg).is_ok())
            }) {
                break;
            }
            let Ok(current) = state.get_app_config() else {
                break;
            };
            let Ok(Some(config)) = state.get_proxy_config(&id) else {
                continue;
            };
            if config.revision != revision
                || !pending(&config)
                || current.active_proxy_config_id.as_ref() == Some(&id)
            {
                continue;
            }
            let guard = ProfileOperationGuard {
                expected_url: config.subscription.as_ref().map(|s| s.url.clone()),
                expected_revision: config.revision,
                expected_selection_generation: Some(current.selection_generation),
                expected_active_id: current.active_proxy_config_id,
                recover_empty: false,
            };
            if let Err(error) =
                sync_tracked(&state, &config.id, None, None, Some(&guard), None, false).await
            {
                if error.code != "conflict" {
                    crate::services::file_logger::emit(
                        "warn",
                        "subscription",
                        "subscription.routing.incomplete",
                        None,
                    );
                }
            }
            let _ = app.emit("proxy-configs:updated", &config.id);
        }
    });
}
