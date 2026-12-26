use super::*;

#[test]
fn only_repeated_read_deadlines_with_silence_and_independent_confirmation_escalate() {
    let now = Instant::now();
    for other in [
        Probe::ClientBusy,
        Probe::AccessDenied,
        Probe::EndpointUnavailable,
        Probe::ControlUnconfirmed,
        Probe::Forwarding,
        Probe::Responsive,
    ] {
        let mut history = History::new(now - SILENCE);
        for _ in 0..2 {
            assert!(!history.observe(Probe::ResponseTimeout, now));
        }
        assert!(!history.observe(other, now));
        assert!(!history.observe(Probe::ResponseTimeout, now));
        assert_eq!(history.failures, 1);
        history.observe(Probe::ResponseTimeout, now + super::super::PING_INTERVAL);
        assert!(history.observe(Probe::ResponseTimeout, now + SILENCE));
        assert!(!history.stalled());
        history.confirm(other, now + SILENCE);
        assert!(!history.stalled());
        assert_eq!(history.failures, 0);
    }
    let mut history = History::new(now);
    for _ in 0..MAX_PING_FAILURES {
        assert!(!history.observe(Probe::ResponseTimeout, now));
    }
    assert!(!history.stalled());
    assert!(!history.observe(Probe::ResponseTimeout, now + SILENCE));
    assert_eq!(history.failures, 1);
    assert!(!history.observe(Probe::ResponseTimeout, now + SILENCE));
    assert!(history.observe(Probe::ResponseTimeout, now + SILENCE));
    history.confirm(Probe::ResponseTimeout, now + SILENCE);
    assert!(history.stalled());
}

#[test]
fn queue_connection_and_write_deadlines_never_count_as_response_timeouts() {
    let endpoint = CoreEndpoint {
        transport: "test",
        path: "private".into(),
    };
    for stage in [
        "connect",
        "write request",
        "flush request",
        "read response",
        "failed to read IPC response",
    ] {
        let error = AppError::from_io(stage, &endpoint, std::io::ErrorKind::TimedOut.into());
        assert_eq!(
            classify(&error),
            if stage.contains("response") {
                Probe::ResponseTimeout
            } else {
                Probe::ClientBusy
            }
        );
    }
    assert_eq!(
        classify(&AppError::core_response(
            json!({"error":{"code":"resource_exhausted"}})
        )),
        Probe::ClientBusy
    );
}

#[test]
fn restart_attempts_stop_at_the_cap() {
    use super::super::{next_attempt, MAX_RESTARTS};
    assert_eq!(MAX_RESTARTS, 5);
    for used in 0..MAX_RESTARTS {
        assert_eq!(next_attempt(used), Some(used + 1));
    }
    assert_eq!(next_attempt(MAX_RESTARTS), None);
}

#[cfg(unix)]
#[path = "health_real_tests.rs"]
mod real;

#[cfg(windows)]
#[path = "health_windows_tests.rs"]
mod windows;

#[test]
fn fresh_sample_veto_is_scoped_and_cannot_be_replayed() {
    let state = AppState::default();
    let mut history = History::new(Instant::now() - SILENCE);
    let seed =
        |kernel: &str, time| {
            *state.traffic_sample().lock().unwrap() = Some(
                crate::kernel::traffic::TrafficSample::new(kernel, Default::default(), time),
            );
        };
    let now = crate::services::common::now_unix_ms();
    seed("not-the-active-kernel", now);
    assert!(!history.recent_sample(&state));
    seed(&state.active_kernel_id(), now - 11_000);
    assert!(!history.recent_sample(&state));
    seed(&state.active_kernel_id(), now);
    assert!(history.recent_sample(&state));
    assert!(!history.recent_sample(&state));
}
