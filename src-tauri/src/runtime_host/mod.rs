//! Desktop managed-runtime owner. Platform child execution stays outside shared domains.
mod cleanup;
mod logging;
mod monitor;
mod owner;
mod proxy_listener;
mod readiness;
mod shutdown;
mod spawn;
mod start;
mod status;
mod stop;
pub use owner::HostSnapshot;
use owner::ManagedCoreProcess;
pub(crate) use owner::{DialGate, Host, ManagedProxyDialGuard, OwnedManagedHttpProxy};
pub(crate) use proxy_listener::LocalHttpProxyEndpoint;
pub(crate) use shutdown::persist_exit_tun_intent;
pub use shutdown::shutdown_managed_runtime;
pub use start::{restart, start};
pub(crate) use status::refresh_status;
pub use stop::stop;
pub(crate) use stop::{stop_managed_child_headless, stop_preserving_system_proxy};
pub fn status(
    state: tauri::State<'_, crate::state::app_state::AppState>,
) -> crate::errors::AppResult<crate::models::core_process::CoreProcessStatus> {
    refresh_status(state.inner())
}

#[cfg(all(test, unix, not(any(target_os = "android", target_os = "ios"))))]
mod activation_behavior;
#[cfg(all(test, unix))]
mod startup_tests;
