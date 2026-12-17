//! A native host owns [`RuntimeOwner`]; UI observers own only [`ControlHandle`].
//! Supports embedded Zero Proxy execution with optional platform SocketProtector
//! and (on Linux/Android) external TUN descriptor handoff.
pub mod android_bridge;
#[cfg(target_os = "android")]
pub mod android_jni;
mod control;
mod owner;
#[cfg(any(target_os = "android", test))]
mod package_lookup;
#[cfg(any(target_os = "android", test))]
mod protect_retry;

pub use control::ControlHandle;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub use owner::ExternalTunSpec;
pub use owner::{RuntimeEvidenceSnapshot, RuntimeFailureEvidence, RuntimeOwner, StartOptions};
pub use zero_api::{
    AuthContext, CommandRequest, CommandResponse, Permission, QueryRequest, QueryResponse,
};
pub use zero_config::RuntimeConfig;
pub use zero_proxy::{RawSocketDescriptor, SocketProtector};

/// Authentic Zero Core version extracted at build time from the linked local Zero Core workspace.
pub const ZERO_CORE_VERSION: &str = env!("ZERO_CORE_VERSION");

/// Return the compiled Zero Core version string.
pub fn core_version() -> &'static str {
    ZERO_CORE_VERSION
}

/// Collect the authentic feature flags compiled into this embedded Zero runtime.
/// Never fabricate features that were not enabled at compile time.
pub fn compiled_build_features() -> Vec<String> {
    let mut features = zero_proxy::compiled_protocol_features();
    if cfg!(feature = "dns") {
        features.push("dns".to_owned());
    }
    features.sort_unstable();
    features.dedup();
    features
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Starting,
    /// Proxy::spawn returned (and readiness + external TUN attached when requested).
    Spawned,
    Stopping,
    /// Orchestration stopped; native executor disposal is still in progress.
    Disposing,
    /// RunningProxy::shutdown and actual native executor disposal completed.
    Stopped,
    Failed,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Spawned => "spawned",
            Self::Stopping => "stopping",
            Self::Disposing => "disposing",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub core_instance_id: String,
    pub config_revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    pub identity: Option<Identity>,
    pub issue: Option<Error>,
}

/// Safe client boundary errors deliberately omit config and core error text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    ExecutorUnavailable,
    InvalidConfiguration,
    UncompiledProtocol,
    SystemDnsDisallowed,
    NativeTunAdapterUnavailable,
    CoreFailure,
    Forbidden,
    StaleIdentity,
    Busy,
    NotSubmitted,
    /// A submitted request lost its reply. Do not automatically replay.
    ResultUnknown,
    Api(zero_api::ApiErrorCode),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for Error {}
