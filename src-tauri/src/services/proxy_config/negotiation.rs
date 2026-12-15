//! Android automatic main subscription. One blocking worker owns the entire
//! ordered pass; no later identity starts before the current response is parsed.
use super::*;
use crate::models::proxy_config::ParsedSource;
use crate::state::sync_registry::SyncToken;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Weak,
};
use znet_client_capabilities::network::{self, ConditionalGetBatch, Response, RouteResolveError};
use znet_client_core::capability::{Error as Capability, Lease};

pub(super) fn enabled(sub: &SubscriptionOptions, android: bool) -> bool {
    android
        && sub.format == SubscriptionFormat::Auto
        && sub
            .user_agent
            .as_deref()
            .is_none_or(|ua| ua.trim().is_empty())
}

fn format_hint(sub: &SubscriptionOptions, agent: &str, digest: &str) -> Option<ParsedSource> {
    sub.last_parsed_source.filter(|_| {
        sub.last_resolved_user_agent.as_deref() == Some(agent)
            && sub.content_sha256.as_deref() == Some(digest)
    })
}

type Inventory = (
    subscription_parser::ParsedSubscriptionConfig,
    Option<AppError>,
);

pub(super) struct Prepared {
    inline: Option<(serde_json::Value, bool)>,
    pub digest: Option<String>,
    pub text: String,
    pub dependencies: Vec<(String, String)>,
    pub inventory: Option<Inventory>,
}

pub(super) fn prepare_text(body: Vec<u8>, sub: &SubscriptionOptions) -> AppResult<Prepared> {
    let text = subscription_body::text(body)?;
    let text = match sub.decrypt_secret.as_ref() {
        Some(secret) => subscription_options::decrypt_subscription_payload(&text, &secret.0)
            .map_err(|e| main_failure(e, MainFailure::Decrypt))?,
        None => text,
    };
    let mut inline = None;
    let dependencies =
        subscription_parser::remote_provider_requests(&text, sub.format, &mut inline)
            .map_err(|e| subscription_parser::parse_failure(e, MainFailure::ProviderSource))?;
    Ok(Prepared {
        inline,
        text,
        dependencies,
        inventory: None,
        digest: None,
    })
}

pub(super) struct Selected {
    pub response: Response,
    pub agent: String,
    pub route: RouteResolver,
    pub prepared: Option<Prepared>,
}

pub(super) struct Rejected {
    pub error: AppError,
    pub reason: Reason,
    pub detail: Option<MainDownload>,
    retry: bool,
}

impl Rejected {
    fn download(error: AppError) -> Self {
        Self {
            error,
            reason: Reason::SubscriptionDownload,
            detail: None,
            retry: false,
        }
    }

    fn capability(error: Capability) -> Self {
        Self::download(main_failure(
            AppError::internal("订阅下载失败，未应用新配置"),
            capability_failure(error, None),
        ))
    }

    fn worker() -> Self {
        Self::download(main_failure(
            AppError::internal("订阅下载未完成"),
            MainFailure::Worker,
        ))
    }
}

struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct Pass {
    sub: SubscriptionOptions,
    token: Weak<SyncToken>,
    validators: Validators,
    reusable: bool,
    preserve_rules: bool,
    headers: BTreeMap<String, String>,
    route: RouteResolver,
    fallback: Option<RouteResolver>,
    lease: Lease,
    batch: ConditionalGetBatch,
    decoded: usize,
}

impl Pass {
    fn check(&self) -> Result<(), Rejected> {
        if !self.token.upgrade().is_some_and(|t| t.is_valid()) {
            return Err(Rejected::capability(Capability::Cancelled));
        }
        self.lease.check(None).map_err(Rejected::capability)
    }

    fn read(
        &mut self,
        agent: &str,
        detail: &mut MainDownload,
    ) -> Result<(Response, RouteResolver, Option<Prepared>), Rejected> {
        self.check()?;
        let mut route = self.route.clone();
        let empty = Validators::default();
        let bound = validators_for_agent(
            self.sub.last_resolved_user_agent.as_deref(),
            agent,
            &self.validators,
            &empty,
        );
        let request = |route: &RouteResolver, transport: &mut Option<network::TransportFailure>| {
            network::get_conditional_diagnosed(
                &self.lease,
                &self.sub.url,
                agent,
                MAX_SUBSCRIPTION_BYTES,
                MAIN_HEADERS,
                bound,
                &self.headers,
                network::TargetAddressPolicy::Any,
                Some(&self.batch),
                transport,
                |hop| route(hop),
            )?
            .take(&self.lease)
            .map_err(RouteResolveError::Capability)
        };
        let mut transport = None;
        let mut result = request(&route, &mut transport);
        if matches!(
            result,
            Err(RouteResolveError::Capability(Capability::Transport))
        ) && !self.batch.rate_limited()
        {
            if let Some(next) = self.fallback.take() {
                self.check()?;
                route = next;
                self.route = route.clone();
                result = request(&route, &mut transport);
            }
        }
        let mut response =
            result.map_err(|error| Rejected::download(request_failure(error, transport)))?;
        if response.status == 304 && response.sent_conditional_headers && self.reusable {
            return Ok((response, route, None));
        }
        if response.status != 200 {
            let status = response.status;
            let kind = if status == 304 {
                MainFailure::Invalid304
            } else {
                MainFailure::Http { status }
            };
            return Err(Rejected {
                error: main_failure(AppError::invalid_argument("订阅下载失败"), kind),
                reason: Reason::SubscriptionHttp,
                detail: None,
                retry: compatible_status(status),
            });
        }
        subscription_body::decode_counted(
            &mut response,
            &mut self.decoded,
            &self.lease,
            &self.token,
        )
        .map_err(Rejected::download)?;
        self.check()?;
        let parse = |error: AppError| Rejected {
            error: subscription_parser::parse_failure(error, MainFailure::Parse),
            reason: Reason::SubscriptionParse,
            detail: None,
            retry: false,
        };
        if response.body.is_empty() {
            let mut error = parse(main_failure(
                AppError::invalid_argument("订阅响应为空"),
                MainFailure::EmptyBody,
            ));
            error.retry = true;
            return Err(error);
        }
        let digest = rule_artifact::sha256_hex(&response.body);
        if self.sub.routing_state == Some(RoutingState::Pending)
            && self.sub.content_sha256.as_deref() != Some(&digest)
        {
            return Err(Rejected {
                error: AppError::invalid_argument("订阅已变化，请重新同步"),
                reason: Reason::SubscriptionParse,
                detail: None,
                retry: false,
            });
        }
        let mut prepared = prepare_text(response.body.clone(), &self.sub).map_err(parse)?;
        self.check()?;
        let hint =
            format_hint(&self.sub, agent, &digest).filter(|_| prepared.dependencies.is_empty());
        prepared.digest = Some(digest);
        let parsed = subscription_parser::parse_negotiated_inventory(
            &prepared.text,
            prepared.inline.take(),
            self.preserve_rules,
            hint,
            &mut detail.source,
        );
        match parsed {
            Ok((parsed, issue)) if parsed.node_count > 0 => {
                prepared.inventory = Some((parsed, issue));
            }
            // Provider-only sources still need their original resolver. Never
            // download the providers speculatively for multiple UA candidates.
            _ if !prepared.dependencies.is_empty() => {}
            other => {
                let error = other.err().unwrap_or_else(|| {
                    main_failure(
                        AppError::invalid_argument("no_usable_nodes"),
                        MainFailure::NoUsableNodes,
                    )
                });
                let mut failure = parse(error);
                failure.retry = matches!(
                    failure
                        .error
                        .details
                        .as_ref()
                        .and_then(
                            |v| serde_json::from_value::<SubscriptionDiagnostic>(v.clone()).ok()
                        ),
                    Some(SubscriptionDiagnostic::Main {
                        kind: MainFailure::NoUsableNodes
                            | MainFailure::Nodes { .. }
                            | MainFailure::UnknownFormat,
                        ..
                    })
                );
                return Err(failure);
            }
        };
        Ok((response, route, Some(prepared)))
    }
}

pub(super) fn compatible_status(status: u16) -> bool {
    matches!(status, 204 | 406 | 415)
}

// The experimental identity consumes a slot, not an additional grant. Keep
// the managed-route retry separate; never spend it on another identity.
pub(super) fn identity_budget(candidates: &[String]) -> usize {
    candidates.iter().filter(|s| *s != COMBO_USER_AGENT).count()
}

fn first_usable<T>(
    candidates: Vec<String>,
    mut attempt: impl FnMut(&str, &mut MainDownload) -> Result<T, Rejected>,
) -> Result<(T, String, MainDownload), Rejected> {
    let count = identity_budget(&candidates);
    for (index, agent) in candidates.into_iter().take(count).enumerate() {
        let mut detail = MainDownload {
            builtin_agent: builtin_agent(&agent),
            attempts: Some(index + 1),
            source: None,
        };
        match attempt(&agent, &mut detail) {
            Ok(value) => return Ok((value, agent, detail)),
            Err(failure) if failure.retry && index + 1 < count => continue,
            Err(mut failure) => {
                failure.detail = Some(detail);
                return Err(failure);
            }
        }
    }
    Err(Rejected::download(AppError::internal("订阅未返回可用响应")))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn fetch(
    manager: &znet_client_core::capability::Manager,
    sub: &SubscriptionOptions,
    candidates: Vec<String>,
    token: Weak<SyncToken>,
    route: RouteResolver,
    fallback: Option<RouteResolver>,
    validators: Validators,
    reusable: bool,
    preserve_rules: bool,
    data_dir: std::path::PathBuf,
) -> Result<(Selected, MainDownload), Rejected> {
    let headers = if sub.send_device_id == Some(true) {
        tokio::task::spawn_blocking(move || {
            subscription_options::anonymous_device_headers_in_dir(&data_dir)
        })
        .await
        .map_err(|_| Rejected::worker())?
        .map_err(Rejected::download)?
    } else {
        BTreeMap::new()
    };
    let cancel = Cancel(Arc::new(AtomicBool::new(false)));
    let lease = znet_client_capabilities::subscription::negotiation(
        manager,
        identity_budget(&candidates) + usize::from(fallback.is_some()),
        cancel.0.clone(),
    )
    .map_err(Rejected::capability)?;
    let remaining = lease.remaining().map_err(Rejected::capability)?;
    let mut pass = Pass {
        sub: sub.clone(),
        token,
        validators,
        reusable,
        preserve_rules,
        headers,
        route,
        fallback,
        lease,
        batch: ConditionalGetBatch::bounded(MAX_SUBSCRIPTION_BYTES),
        decoded: MAX_SUBSCRIPTION_BYTES,
    };
    let worker = tokio::task::spawn_blocking(move || {
        let ((response, route, prepared), agent, detail) =
            first_usable(candidates, |agent, detail| {
                let value = pass.read(agent, detail)?;
                pass.check()?;
                Ok(value)
            })?;
        Ok((
            Selected {
                response,
                agent,
                route,
                prepared,
            },
            detail,
        ))
    });
    let result = tokio::time::timeout(remaining, worker)
        .await
        .map_err(|_| Rejected::capability(Capability::Deadline))?
        .map_err(|_| Rejected::worker())?;
    drop(cancel);
    result
}

#[cfg(test)]
mod main_policy_serial {
    use super::*;
    use crate::models::proxy_config::ParsedFormat;

    #[test]
    fn stop_on_first_usable_or_terminal_response() {
        for (success, stop) in [(Some(1), 1), (Some(2), 2), (Some(4), 4), (None, 4)] {
            let candidates = [
                DEFAULT_USER_AGENT,
                COMBO_USER_AGENT,
                "Clash.Meta",
                "mihomo/1.19.28",
                "sing-box/1.11.0",
            ];
            let mut seen = Vec::new();
            let result = first_usable(candidates.map(str::to_owned).to_vec(), |agent, detail| {
                seen.push(agent.to_owned());
                assert_eq!(detail.attempts, Some(seen.len()));
                if detail.attempts == success {
                    if success == Some(2) {
                        assert_eq!(detail.builtin_agent, Some(BuiltinAgent::ZeroCombo));
                    }
                    // The actual format may differ from the request identity.
                    detail.source = Some(ParsedSource {
                        parsed_format: ParsedFormat::ClashYaml,
                        base64_wrapped: false,
                    });
                    return Ok(());
                }
                let mut failure = Rejected::download(AppError::invalid_argument("empty"));
                failure.retry = true;
                Err(failure)
            });
            assert_eq!(seen, candidates[..stop]);
            assert_eq!(result.is_ok(), success.is_some());
            if let Ok(((), agent, detail)) = result {
                assert_eq!(agent, candidates[stop - 1]);
                assert_eq!(
                    detail.source.unwrap().parsed_format,
                    ParsedFormat::ClashYaml
                );
            }
        }
        let mut calls = 0;
        let rejected = first_usable::<()>(vec!["a".into(), "b".into()], |_, _| {
            calls += 1;
            Err(Rejected::capability(Capability::Cancelled))
        });
        assert!(rejected.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn cached_format_requires_both_identity_and_digest() {
        let mut sub: SubscriptionOptions =
            serde_json::from_value(serde_json::json!({"url":""})).unwrap();
        sub.last_resolved_user_agent = Some(DEFAULT_USER_AGENT.into());
        sub.content_sha256 = Some("a".into());
        sub.last_parsed_source = Some(ParsedSource {
            parsed_format: ParsedFormat::SingBox,
            base64_wrapped: false,
        });
        assert_eq!(
            format_hint(&sub, DEFAULT_USER_AGENT, "a"),
            sub.last_parsed_source
        );
        assert_eq!(format_hint(&sub, "Clash.Meta", "a"), None);
        assert_eq!(format_hint(&sub, DEFAULT_USER_AGENT, "b"), None);
    }

    #[test]
    fn shared_lease_cancel_and_call_budget() {
        use znet_client_core::capability::{Manager, Permission};
        let manager = Manager::default();
        let stop = Cancel(Arc::new(AtomicBool::new(false)));
        let lease =
            znet_client_capabilities::subscription::negotiation(&manager, 2, stop.0.clone())
                .unwrap();
        let permission = Permission::new("network.get", "*");
        for _ in 0..2 {
            lease.execute(&permission, || Ok(((), 0))).unwrap();
        }
        assert!(matches!(
            lease.execute(&permission, || Ok(((), 0))),
            Err(Capability::BudgetExceeded)
        ));
        drop(stop);
        assert_eq!(lease.check(None), Err(Capability::Cancelled));
    }
}
