use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::time::{timeout_at, Instant};

const LIMIT: usize = 4;
static CAPACITY: Semaphore = Semaphore::const_new(LIMIT);

pub(crate) async fn bounded(
    query: impl FnOnce() -> Option<String> + Send + 'static,
) -> Option<String> {
    let deadline = Instant::now() + Duration::from_millis(100);
    let permit = CAPACITY.try_acquire().ok()?;
    let task = tokio::task::spawn_blocking(move || {
        // Binder calls cannot be cancelled. Count queued and running calls even
        // if the kernel drops its future or the caller's deadline expires.
        let _permit = permit;
        (Instant::now() < deadline).then(query).flatten()
    });
    let result = timeout_at(deadline, task).await.ok()?.ok()?;
    (Instant::now() < deadline).then_some(result).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deadline_does_not_recycle_a_running_slot() {
        let held = CAPACITY.try_acquire_many(LIMIT as u32 - 1).unwrap();
        let (release, wait) = std::sync::mpsc::channel();
        assert!(bounded(move || {
            let _ = wait.recv_timeout(Duration::from_secs(3));
            Some(String::new())
        })
        .await
        .is_none());
        assert_eq!(CAPACITY.available_permits(), 0);
        assert!(bounded(|| Some(String::new())).await.is_none());
        release.send(()).unwrap();
        drop(held);
        assert!(bounded(|| Some(String::new())).await.is_some());
    }
}
