//! Retry only when the platform confirms its own VPN is being revoked.
use std::{io, time::Duration};
use tokio::time::Instant;

pub(crate) const BUDGET: Duration = Duration::from_millis(120);

pub(crate) fn expired() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "protect_socket deadline expired")
}

pub(crate) fn rejected(status: i32) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("protect_socket rejected the socket (status {status})"),
    )
}

pub(crate) async fn protect(
    deadline: Option<Instant>,
    attempt: impl FnMut() -> io::Result<i32>,
) -> io::Result<()> {
    protect_with_clock(deadline, attempt, Instant::now, tokio::time::sleep_until).await
}

async fn protect_with_clock<F: std::future::Future<Output = ()>>(
    deadline: Option<Instant>,
    mut attempt: impl FnMut() -> io::Result<i32>,
    now: impl Fn() -> Instant,
    mut wait: impl FnMut(Instant) -> F,
) -> io::Result<()> {
    let budget = now() + BUDGET;
    let end = deadline.map_or(budget, |deadline| deadline.min(budget));
    let mut delays = [15, 30, 45].into_iter();
    loop {
        if now() >= end {
            return Err(expired());
        }
        let result = attempt();
        let returned = now();
        if returned >= end {
            return Err(expired());
        }
        match result? {
            0 => return Ok(()),
            1 => {
                let delay = delays.next().ok_or_else(expired)?;
                let next = returned + Duration::from_millis(delay);
                if next >= end {
                    return Err(expired());
                }
                wait(next).await;
            }
            status => return Err(rejected(status)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, future::ready};

    #[tokio::test]
    async fn only_own_vpn_revocation_is_retried() {
        for (statuses, attempts, elapsed, expected) in [
            (&[1, 1, 0][..], 3, 45, None),
            (&[1, 1, 1, 1], 4, 90, Some(io::ErrorKind::TimedOut)),
            (&[1, -1], 2, 15, Some(io::ErrorKind::PermissionDenied)),
            (&[7], 1, 0, Some(io::ErrorKind::PermissionDenied)),
            (&[-1], 1, 0, Some(io::ErrorKind::PermissionDenied)),
        ] {
            let start = Instant::now();
            let clock = Cell::new(start);
            let mut calls = 0;
            let result = protect_with_clock(None, || {
                let status = statuses[calls];
                calls += 1;
                Ok(status)
            }, || clock.get(), |end| { clock.set(end); ready(()) })
            .await;
            assert_eq!(result.err().map(|error| error.kind()), expected);
            assert_eq!(calls, attempts);
            assert_eq!(clock.get() - start, Duration::from_millis(elapsed));
        }
    }

    #[tokio::test]
    async fn caller_deadline_prevents_next_attempt_and_jni_error_is_terminal() {
        let end = Instant::now() + Duration::from_millis(15);
        assert_eq!(protect(Some(end), || Ok(1)).await.unwrap_err().kind(), io::ErrorKind::TimedOut);
        let mut calls = 0;
        let result = protect(None, || {
            calls += 1;
            Err(io::Error::other("mock JNI exception"))
        })
        .await;
        assert_eq!(result.unwrap_err().to_string(), "mock JNI exception");
        assert_eq!(calls, 1);
    }

    #[tokio::test]
    async fn late_success_cannot_authorize_the_socket() {
        let result = protect(Some(Instant::now()), || panic!("expired before JNI")).await;
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        let clock = Cell::new(Instant::now());
        let end = clock.get() + Duration::from_millis(20);
        let mut calls = 0;
        let result = protect_with_clock(Some(end), || {
            calls += 1;
            Ok(if calls == 1 { 1 } else { clock.set(end); 0 })
        }, || clock.get(), |next| { clock.set(next); ready(()) }).await;
        assert_eq!(calls, 2);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);

        clock.set(end - Duration::from_millis(20));
        let result = protect_with_clock(Some(end), || {
            calls += 1;
            Ok(1)
        }, || clock.get(), |_| { clock.set(end); ready(()) }).await;
        assert_eq!(calls, 3, "late timer wake cannot try again");
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancel_drops_the_original_during_backoff() {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        let (original, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(true).unwrap();
        let (entered, entered_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let mut entered = Some(entered);
            protect(None, || {
                let _borrow = &original;
                if let Some(entered) = entered.take() {
                    entered.send(()).unwrap();
                }
                Ok(1)
            })
            .await
        });
        entered_rx.await.unwrap();
        assert_eq!(peer.read(&mut [0]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    }
}
