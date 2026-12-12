use super::*;

#[test]
fn watchdog_health_threshold_counts_only_consecutive_failures() {
    let failed = Err(AppError::internal("test ping failure"));
    let mut failures = 0;
    assert!(!record_result(&mut failures, &failed));
    assert!(!record_result(&mut failures, &failed));
    assert!(!record_result(&mut failures, &Ok(())));
    assert_eq!(failures, 0);
    for count in 1..=MAX_PING_FAILURES {
        assert_eq!(
            record_result(&mut failures, &failed),
            count == MAX_PING_FAILURES
        );
    }
}

#[cfg(unix)]
#[path = "health_real_tests.rs"]
mod real;

#[cfg(windows)]
#[path = "health_windows_tests.rs"]
mod windows;
