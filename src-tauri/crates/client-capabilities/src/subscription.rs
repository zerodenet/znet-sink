//! Native subscription caller policy. The executor remains generic HTTP.
use crate::network::MAX_BODY_BYTES;
use std::time::Duration;
use znet_client_core::capability::{Error, Lease, Manager};
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// One deadline and one call allowance across all negotiated identities and
/// at most one existing transport fallback. No grant for provider requests.
pub fn negotiation(
    manager: &Manager,
    attempts: usize,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<Lease, Error> {
    if !(1..=9).contains(&attempts) {
        return Err(Error::BudgetExceeded);
    }
    crate::host::cancellable_operation(
        manager,
        "builtin.subscription",
        znet_client_core::capability::Permission::new("network.get", "*"),
        attempts as u32,
        MAX_BODY_BYTES,
        READ_TIMEOUT,
        cancelled,
    )
}

/// Existing subscription user intent permits HTTP(S) redirects. This broad grant is
/// established by native subscription code, never accepted from guest JSON.
pub fn begin(manager: &Manager) -> Result<Lease, Error> {
    web_read(manager, "builtin.subscription", MAX_BODY_BYTES)
}

pub fn web_read(manager: &Manager, identity: &str, bytes: usize) -> Result<Lease, Error> {
    crate::host::network(manager, identity, "network.get", 1, bytes, READ_TIMEOUT)
}
