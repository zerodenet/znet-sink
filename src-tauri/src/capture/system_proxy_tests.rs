use super::{owns_endpoint, retarget_with_ops, ProxyMarker};
use crate::services::system_proxy::ProxyBackup;
use std::cell::RefCell;

#[test]
fn restoration_requires_current_ownership_not_just_a_historical_marker() {
    assert!(owns_endpoint(true, "127.0.0.1", 1080, "127.0.0.1", 1080));
    assert!(!owns_endpoint(false, "127.0.0.1", 1080, "127.0.0.1", 1080));
    assert!(!owns_endpoint(true, "127.0.0.1", 7890, "127.0.0.1", 1080));
    assert!(!owns_endpoint(true, "192.0.2.1", 1080, "127.0.0.1", 1080));
}

#[test]
fn ownership_host_comparison_normalizes_ipv6_brackets_and_case() {
    assert!(owns_endpoint(true, "::1", 7890, "[::1]", 7890));
    assert!(owns_endpoint(true, "[::1]", 7890, "::1", 7890));
    assert!(owns_endpoint(
        true,
        "[2001:DB8::1]",
        7890,
        "2001:db8:0:0::1",
        7890
    ));
    assert!(owns_endpoint(true, "LOCALHOST", 7890, "localhost", 7890));
    assert!(!owns_endpoint(true, "::1", 7890, "::2", 7890));
}

#[test]
fn retarget_updates_bypass_when_host_and_port_are_unchanged_and_verifies_readback() {
    let marker = ProxyMarker {
        host: "127.0.0.1".into(),
        port: 7890,
        enabled_at_unix_ms: 1,
        previous: ProxyBackup::default(),
        bypass: vec!["192.168.*".into()],
        bypass_version: 1,
    };
    let applied = RefCell::new(Vec::<Vec<String>>::new());
    let written = RefCell::new(Vec::<Vec<String>>::new());
    let os_bypass = RefCell::new(vec!["192.168.*".to_string()]);
    let next_bypass = vec!["192.168.0.*".into(), "192.168.2.0/23".into()];

    retarget_with_ops(
        &marker,
        false,
        "127.0.0.1",
        7890,
        &next_bypass,
        |_, _, _, b| {
            written.borrow_mut().push(b.to_vec());
            Ok(())
        },
        |_, _, b| {
            applied.borrow_mut().push(b.to_vec());
            *os_bypass.borrow_mut() = b.to_vec();
            Ok(())
        },
        |b| Ok(*os_bypass.borrow() == b),
    )
    .unwrap();

    assert_eq!(applied.borrow().as_slice(), &[next_bypass.clone()]);
    assert_eq!(written.borrow().as_slice(), &[next_bypass.clone()]);
    assert_eq!(*os_bypass.borrow(), next_bypass);
}

#[test]
fn retarget_rolls_back_when_bypass_readback_does_not_match() {
    let marker = ProxyMarker {
        host: "127.0.0.1".into(),
        port: 7890,
        enabled_at_unix_ms: 1,
        previous: ProxyBackup::default(),
        bypass: vec!["192.168.*".into()],
        bypass_version: 1,
    };
    let applied = RefCell::new(Vec::<Vec<String>>::new());
    let next_bypass = vec!["192.168.0.*".into()];

    let err = retarget_with_ops(
        &marker,
        false,
        "127.0.0.1",
        7890,
        &next_bypass,
        |_, _, _, _| Ok(()),
        |_, _, b| {
            applied.borrow_mut().push(b.to_vec());
            Ok(())
        },
        // Simulate OS failing to reflect the newly written bypass list.
        |_| Ok(false),
    )
    .unwrap_err();

    assert!(err.message.contains("回读校验不一致"));
    assert_eq!(
        applied.borrow().as_slice(),
        &[next_bypass, vec!["192.168.*".to_string()]]
    );
}

#[test]
fn equivalent_ipv6_endpoint_with_verified_bypass_does_not_rewrite_os_settings() {
    let marker = ProxyMarker {
        host: "[::1]".into(),
        port: 7890,
        enabled_at_unix_ms: 1,
        previous: ProxyBackup::default(),
        bypass: vec!["localhost".into()],
        bypass_version: 1,
    };
    retarget_with_ops(
        &marker,
        false,
        "::1",
        7890,
        &marker.bypass,
        |_, _, _, _| panic!("unchanged marker must not be rewritten"),
        |_, _, _| panic!("unchanged endpoint must not modify system proxy"),
        |bypass| Ok(bypass == marker.bypass),
    )
    .unwrap();
}
