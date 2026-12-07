use super::owns_endpoint;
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
