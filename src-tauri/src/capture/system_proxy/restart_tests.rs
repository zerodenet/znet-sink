use super::*;

fn suspended(host: &str, port: u16) -> SuspendedProxy {
    SuspendedProxy {
        host: host.into(),
        port,
        bypass: vec!["localhost".into(), "*.internal.example".into()],
        cleared: ProxyBackup::default(),
    }
}

#[test]
fn watchdog_proxy_restore_replays_owned_endpoint_and_bypass() {
    suspended("127.0.0.1", 7890)
        .restore_if_unchanged(ProxyBackup::default(), |host, port, bypass, _| {
            assert_eq!((host, port), ("127.0.0.1", 7890));
            assert_eq!(bypass, ["localhost", "*.internal.example"]);
            Ok(())
        })
        .unwrap();
}

#[test]
fn watchdog_proxy_restore_preserves_external_takeover() {
    for current in [
        ProxyBackup {
            enabled: true,
            host: "127.0.0.1".into(),
            port: 9000,
            ..Default::default()
        },
        ProxyBackup {
            auto_config_url: Some("https://example.invalid/proxy.pac".into()),
            ..Default::default()
        },
    ] {
        let error = suspended("127.0.0.1", 7890)
            .restore_if_unchanged(current, |_, _, _, _| {
                panic!("must preserve external settings")
            })
            .unwrap_err();
        assert_eq!(error.code, "system_proxy_ownership_changed");
    }
}
