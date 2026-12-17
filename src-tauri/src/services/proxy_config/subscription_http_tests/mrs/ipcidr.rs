use super::*;
use crate::models::proxy_config::ProxyRuleSetSource;
use crate::services::subscription_parser::RemoteRuleSetRef;
use zero_core::Address;
use zero_router::RouteContext;

// Independent Python struct.pack('>4sBqqBq', b'MRS\x01',1,8,0,1,3), then
// ipaddress packed mapped IPv4 .1-.6, ::1, 2001:db8::ff-::102; zstd --check.
const IP: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0xad, 0x01, 0x00, 0xc8, 0x4d, 0x52, 0x53, 0x01, 0x01, 0x00,
    0x08, 0x00, 0x03, 0x00, 0x00, 0xff, 0xff, 0xc0, 0x00, 0x02, 0x06, 0x01, 0x20, 0x01, 0x0d, 0xb8,
    0xff, 0x01, 0x02, 0x0c, 0x00, 0x33, 0xa5, 0xb0, 0x19, 0x15, 0x88, 0x18, 0xca, 0x00, 0x5c, 0x00,
    0xfb, 0x66, 0x92, 0xb0, 0x93, 0x18, 0x20, 0x47, 0x93, 0x04, 0x90, 0xf1, 0x00, 0x8a, 0xfb, 0x0e,
    0x4a, 0x01,
];
const URL: &str = "http://provider.invalid/ip";

#[tokio::test]
async fn subscription_mrs_ipcidr_cache_composition_and_routing() {
    let bind = || TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (main, domains, ips) = (bind(), bind(), bind());
    let (d, i) = (domains.local_addr().unwrap(), ips.local_addr().unwrap());
    // Non-forwarding loopback responders, with no host proxy or DNS discovery.
    let route: RouteResolver = Arc::new(move |url| {
        let addr = match url {
            URL => i,
            "http://provider.invalid/domains" => d,
            _ => panic!("unexpected fixture request"),
        };
        Ok(HopRoute::Static(Route::Proxy(format!("http://{addr}"))))
    });
    let nodes = std::str::from_utf8(YAML).unwrap();
    let source = format!("{nodes}{GROUPS}rule-providers:
  names: {{type: http, behavior: domain, format: mrs, url: http://provider.invalid/domains}}
  ips: {{type: http, behavior: ipcidr, format: MRS, url: {URL}}}
rules: ['DOMAIN,a.invalid,first','DOMAIN,b.invalid,first','DOMAIN,c.invalid,first','RULE-SET,names,first','RULE-SET,ips,second,no-resolve','MATCH,first']");
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let server = serve(&main, VALIDATORS, source.into_bytes());
    let id = add_subscription(&state, clash_input(&main, None, "auto"), None)
        .await
        .unwrap()
        .config
        .id;
    finish_requests(&main, server);
    let (pending, generation) = state.db().admitted_profile(&id, None).unwrap();
    assert!(inventory::pending(&pending));
    assert!(require_routing_ready(&pending).is_err());
    let token = state.sync_registry().try_begin(&id).unwrap();
    let ds = serve(&domains, VALIDATORS, GOOD.to_vec());
    let is = serve(&ips, VALIDATORS, IP.to_vec());
    inventory::finish_rules(
        &state,
        &pending,
        generation,
        &token,
        route.clone(),
        None,
        None,
    )
    .await
    .unwrap();
    finish_requests(&domains, ds);
    finish_requests(&ips, is);
    drop(token);
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let saved = state.get_proxy_config(&id).unwrap().unwrap();
    require_routing_ready(&saved).unwrap();
    let entry = &saved.rule_sets[1];
    assert_eq!(entry.entry_count, Some(3));
    let mut remote = RemoteRuleSetRef {
        tag: "ips".into(),
        url: URL.into(),
        format: "clash-ipcidr-mrs".into(),
        update_interval_secs: None,
    };
    let sync = |source: RemoteRuleSetRef| {
        let state = &state;
        let route = route.clone();
        async move {
            rule_artifact::sync_remote_rule_sets_for_config_observed(
                state.capabilities().clone(),
                state.db().clone(),
                &[source],
                std::slice::from_ref(entry),
                &|_, _| {},
                Some(route),
            )
            .await
        }
    };
    // Conditional reuse, then wrong behavior and truncated IP data in fresh HTTP 200s.
    for replacement in [None, Some(GOOD), Some(&IP[..IP.len() - 1])] {
        let server = match replacement {
            None => serve_status(&ips, "304 Not Modified", "", vec![]),
            Some(bytes) => serve(&ips, "ETag: bad\r\n", bytes.to_vec()),
        };
        let (next, changed) = sync(remote.clone()).await.unwrap();
        finish_requests(&ips, server);
        assert_eq!(changed, 0);
        assert_eq!(next[0].last_error.is_some(), replacement.is_some());
        assert_eq!(next[0].raw_sha256, entry.raw_sha256);
        assert_eq!(next[0].artifact_sha256, entry.artifact_sha256);
        assert_eq!(next[0].etag, entry.etag);
    }
    remote.format = "clash-domain-mrs".into();
    let server = serve_status(&ips, "304 Not Modified", "", vec![]);
    assert!(sync(remote).await.is_err());
    finish_requests(&ips, server);
    let mut wrong = entry.clone();
    wrong.artifact_sha256 = saved.rule_sets[0].artifact_sha256.clone();
    assert!(
        matches!(wrong.source, ProxyRuleSetSource::Remote { ref format, .. } if format == "clash-ipcidr-mrs")
    );
    assert!(rule_artifact::verify_profile_artifact(dir.path(), &wrong).is_err());
    let bundle =
        compose::build_runtime_config(&Default::default(), &saved, dir.path(), None).unwrap();
    compose::validate_kernel_candidate(&bundle).unwrap();
    let config = &bundle.kernel_config["route"];
    let set = &config["rule_sets"][1];
    let rule = &config["rules"][4];
    assert_eq!(config["rules"][3]["condition"]["tag"], "names");
    assert_eq!(set["tag"], "ips");
    assert_eq!(set["format"], "zrs");
    assert_eq!(rule["condition"]["tag"], "ips");
    assert_eq!(rule["condition"]["no_resolve"], true);
    let mapped = MappedRuleSet::open(
        std::path::Path::new(set["path"].as_str().unwrap()),
        VerifyMode::FullChecksum,
    )
    .unwrap();
    let mapped = Arc::new(mapped);
    let make_router = |condition| {
        RuleSet::new(
            vec![Rule {
                condition,
                action: RouteAction::Route(rule["action"]["outbound"].as_str().unwrap().into()),
                mode: RouteMode::Flow,
            }],
            RouteAction::Route(config["final"]["outbound"].as_str().unwrap().into()),
        )
    };
    let router = make_router(RuleCondition::KnownRuleSet(RuleSetMatcher::new(
        "ips",
        mapped.clone(),
    )));
    assert!(!router.requires_resolved_ip());
    for (ip, hit) in [
        ("192.0.2.0", false),
        ("192.0.2.1", true),
        ("192.0.2.4", true),
        ("192.0.2.6", true),
        ("192.0.2.7", false),
        ("::ffff:192.0.2.1", false),
        ("::1", true),
        ("0.0.0.1", false),
        ("2001:db8::fe", false),
        ("2001:db8::ff", true),
        ("2001:db8::100", true),
        ("2001:db8::102", true),
        ("2001:db8::103", false),
    ] {
        let expected = if hit { "second" } else { "first" };
        assert_eq!(
            router.decide(&Address::from_ip(ip.parse().unwrap()), None),
            RouteAction::Route(expected.into()),
            "{ip}"
        );
    }
    let name = Address::Domain("a.test".into());
    let mut context = RouteContext::new(&name);
    let resolving = make_router(RuleCondition::RuleSet(RuleSetMatcher::new("ips", mapped)));
    assert!(resolving.requires_resolved_ip());
    let answers = ["192.0.2.3".parse().unwrap()];
    let mut visible = false;
    assert_eq!(
        router
            .decide_trace_with_visibility(context, &answers, &mut visible)
            .action,
        RouteAction::Route("first".into())
    );
    assert!(!visible);
    assert_eq!(
        resolving
            .decide_trace_with_visibility(context, &answers, &mut visible)
            .action,
        RouteAction::Route("second".into())
    );
    assert!(visible);
    assert_eq!(
        router.decide_with_context(context),
        RouteAction::Route("first".into())
    );
    context.retained_ip = Some("192.0.2.3".parse().unwrap());
    assert_eq!(
        router.decide_with_context(context),
        RouteAction::Route("second".into())
    );
}
