mod ipcidr;

use super::*;
use zero_router::{RouteAction, RouteMode, Rule, RuleCondition, RuleSet, RuleSetMatcher};
use zero_rule::zrs::{MappedRuleSet, VerifyMode};
use znet_client_capabilities::network::{HopRoute, Route};

// Mihomo v1.19.12 DomainTrie.NewDomainSet().WriteBin, then zstd --check.
// one.test, +.zone.test, specific.test, one.test (duplicate).
const GOOD: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0xb5, 0x01, 0x00, 0x34, 0x02, 0x4d, 0x52, 0x53, 0x01, 0x00,
    0x04, 0x00, 0x0a, 0x28, 0x00, 0x6d, 0x55, 0x55, 0x52, 0xaa, 0x13, 0x74, 0x73, 0x65, 0x74, 0x2e,
    0x63, 0x65, 0x69, 0x6e, 0x66, 0x6f, 0x69, 0x7a, 0x63, 0x2e, 0x65, 0x2b, 0x70, 0x73, 0x07, 0x00,
    0x20, 0xeb, 0xcc, 0x09, 0xe0, 0xce, 0xca, 0x80, 0x9a, 0x04, 0x80, 0x8c, 0x33, 0xa0, 0x05, 0x60,
    0xc4, 0x34, 0x58,
];

#[tokio::test]
async fn subscription_mrs_deferred_download_cache_and_route() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    // A non-forwarding loopback fixture, never the host's proxy or DNS.
    let route: RouteResolver = Arc::new(move |url| {
        assert_eq!(url, "http://provider.invalid/rules");
        Ok(HopRoute::Static(Route::Proxy(endpoint.clone())))
    });
    let nodes = std::str::from_utf8(YAML).unwrap();
    let source = format!("{nodes}{GROUPS}rule-providers:
  geo: {{type: http, behavior: domain, format: MRS, url: http://provider.invalid/rules}}
rules: ['DOMAIN,a.invalid,first','DOMAIN,b.invalid,first','DOMAIN,c.invalid,first','RULE-SET,geo,second','MATCH,first']");
    for valid in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let server = serve(&listener, VALIDATORS, source.as_bytes().to_vec());
        let result = add_subscription(&state, clash_input(&listener, None, "auto"), None)
            .await
            .unwrap();
        finish_requests(&listener, server);
        let id = result.config.id;
        let (pending, generation) = state.db().admitted_profile(&id, None).unwrap();
        assert!(inventory::pending(&pending));
        assert!(require_routing_ready(&pending).is_err());
        assert!(pending.rule_sets[0].artifact_sha256.is_none());
        let token = state.sync_registry().try_begin(&id).unwrap();
        let body = if valid { GOOD } else { &GOOD[..GOOD.len() - 1] };
        let server = serve(&listener, VALIDATORS, body.to_vec());
        let outcome = inventory::finish_rules(
            &state,
            &pending,
            generation,
            &token,
            route.clone(),
            None,
            None,
        )
        .await;
        finish_requests(&listener, server);
        drop(token);
        drop(state);
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let saved = state.get_proxy_config(&id).unwrap().unwrap();
        assert_eq!(saved.content, pending.content);
        assert_eq!(saved.subscription.as_ref().unwrap().node_count, Some(1));
        assert_eq!(
            saved.content.as_ref().unwrap()["outbound_groups"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(state
            .get_app_config()
            .unwrap()
            .active_proxy_config_id
            .is_none());
        if !valid {
            assert!(outcome.is_err());
            assert_eq!(
                saved.subscription.as_ref().unwrap().routing_state,
                Some(RoutingState::Blocked)
            );
            assert!(require_routing_ready(&saved).is_err());
            assert!(set_active(&state, Some(id)).await.is_err());
            assert!(saved.rule_sets[0].artifact_sha256.is_none());
            continue;
        }
        outcome.unwrap();
        require_routing_ready(&saved).unwrap();
        let mut entry = saved.rule_sets[0].clone();
        assert_eq!(entry.entry_count, Some(3));
        let empty =
            rule_artifact::compile_ir_to_zrs(&serde_json::json!({"version":1,"rules":[]})).unwrap();
        let meta =
            rule_artifact::store_verified_zrs(state.db(), state.capabilities(), &empty).unwrap();
        let mut forged = entry.clone();
        forged.artifact_sha256 = Some(meta.sha256);
        forged.entry_count = Some(0);
        assert!(rule_artifact::verify_profile_artifact(dir.path(), &forged).is_err());
        let server = serve_status(&listener, "304 Not Modified", "", vec![]);
        assert!(!rule_artifact::refresh_subscription_rule_set(
            state.capabilities().clone(),
            state.db().clone(),
            &mut entry,
            route.clone()
        )
        .await
        .unwrap());
        finish_requests(&listener, server);
        let server = serve(&listener, "ETag: bad\r\n", b"bad".to_vec());
        assert!(rule_artifact::refresh_subscription_rule_set(
            state.capabilities().clone(),
            state.db().clone(),
            &mut entry,
            route.clone()
        )
        .await
        .is_err());
        finish_requests(&listener, server);
        assert_eq!(entry.artifact_sha256, saved.rule_sets[0].artifact_sha256);
        assert_eq!(entry.etag, saved.rule_sets[0].etag);
        let server = serve(&listener, "", vec![0; 8 * 1024 * 1024 + 1]);
        assert!(matches!(
            rule_artifact::refresh_subscription_rule_set(
                state.capabilities().clone(),
                state.db().clone(),
                &mut entry,
                route.clone()
            )
            .await,
            Err(crate::models::proxy_config::RuleFailure::Budget)
        ));
        finish_requests(&listener, server);
        assert_eq!(entry.raw_sha256, saved.rule_sets[0].raw_sha256);
        assert_eq!(entry.artifact_sha256, saved.rule_sets[0].artifact_sha256);
        let bundle =
            compose::build_runtime_config(&Default::default(), &saved, dir.path(), None).unwrap();
        compose::validate_kernel_candidate(&bundle).unwrap();
        let config = &bundle.kernel_config["route"];
        let set = &config["rule_sets"][0];
        assert_eq!(set["format"], "zrs");
        assert_eq!(set["tag"], "geo");
        let rule = &config["rules"][3];
        assert_eq!(rule["condition"]["tag"], set["tag"]);
        let mapped = MappedRuleSet::open(
            std::path::Path::new(set["path"].as_str().unwrap()),
            VerifyMode::FullChecksum,
        )
        .unwrap();
        let router = RuleSet::new(
            vec![Rule {
                condition: RuleCondition::RuleSet(RuleSetMatcher::new("geo", Arc::new(mapped))),
                action: RouteAction::Route(rule["action"]["outbound"].as_str().unwrap().into()),
                mode: RouteMode::Flow,
            }],
            RouteAction::Route(config["final"]["outbound"].as_str().unwrap().into()),
        );
        for (host, hit) in [
            ("one.test", true),
            ("x.one.test", false),
            ("zone.test", true),
            ("x.zone.test", true),
            ("x.y.zone.test", true),
            ("notzone.test", false),
            ("specific.test", true),
        ] {
            let expected = if hit { "second" } else { "first" };
            assert_eq!(
                router.decide(&zero_core::Address::Domain(host.into()), None),
                RouteAction::Route(expected.into()),
                "{host}"
            );
        }
    }
}
