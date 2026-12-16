//! Kernel identity, control transport, artifact policy, and capability contracts.
//!
//! These descriptors are kernel-agnostic so ZNet Sink can treat Zero as its
//! first-class default kernel while preserving clean extension points for
//! future kernels (Mihomo, sing-box, Xray, or custom adapters) without forcing
//! them into Zero's IPC protocol or release format.

use serde::{Deserialize, Serialize};

/// Canonical default kernel identifier.
pub const DEFAULT_KERNEL_ID: &str = "zero";

/// Normalize a user/config kernel identifier. Empty or whitespace-only values
/// default to [`DEFAULT_KERNEL_ID`] for backward compatibility with existing
/// persisted configurations; non-empty unknown IDs are preserved verbatim so
/// the registry fails closed instead of silently falling back to Zero.
pub fn normalize_kernel_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_KERNEL_ID.to_string()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

/// Control-plane transport mechanism used by a kernel adapter.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KernelControlTransport {
    /// Local OS-authenticated IPC socket or Windows named pipe (Zero default).
    LocalIpc,
    /// Loopback HTTP / REST API (e.g. Clash / Mihomo external-controller style).
    HttpApi,
    /// Loopback gRPC API (e.g. Xray stats/handler API style).
    Grpc,
    /// CLI / process-level control without a persistent control socket.
    ProcessCli,
    /// Embedded / in-process controller (e.g. mobile embedded engine or test host).
    InProcess,
    /// Other kernel-defined transport.
    Custom(String),
}

/// Artifact, release, and lifecycle policy declared by a kernel implementation.
///
/// Captures differences between kernels without forcing third-party kernels
/// onto Zero's release or versioning scheme, while reserving clean metadata
/// hooks for immutable release manifests and signature verification.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KernelArtifactPolicy {
    /// Every versioned kernel binary is an immutable artifact replaced by the client.
    pub immutable_artifacts: bool,
    /// Version comparison scheme (e.g. `"semver_prerelease"`, `"semver"`, `"opaque"`).
    pub version_scheme: String,
    /// Whether this client currently supports downloading/installing releases for this kernel.
    pub supports_managed_download: bool,
    /// Whether this client supports switching to a user-selected local binary.
    pub supports_local_binary_switch: bool,
    /// Reserved hook for consuming signed immutable release manifests.
    pub supports_release_manifest_verification: bool,
}

impl Default for KernelArtifactPolicy {
    fn default() -> Self {
        Self {
            immutable_artifacts: true,
            version_scheme: "semver".to_string(),
            supports_managed_download: false,
            supports_local_binary_switch: true,
            supports_release_manifest_verification: false,
        }
    }
}

/// Static capability profile declared by a kernel adapter implementation.
///
/// Separate from runtime build features (what this specific compiled binary
/// includes) and runtime authorization (what OS privileges or live state permit).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KernelStaticCapabilities {
    pub config_hot_reload: bool,
    pub config_validate: bool,
    pub policy_groups: bool,
    pub policy_selection: bool,
    pub node_probe: bool,
    pub policy_probe: bool,
    pub traffic_stats: bool,
    pub active_connections: bool,
    pub recent_connections: bool,
    pub connection_close: bool,
    pub live_event_stream: bool,
    pub dns_diagnostics: bool,
    pub route_trace: bool,
    pub tun_management: bool,
    pub network_endpoints: bool,
    pub packet_routes: bool,
    pub device_load: bool,
    pub recent_dns_queries: bool,
    pub raw_ipc: bool,
}

/// Public read-only descriptor of a registered kernel adapter.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KernelDescriptor {
    pub id: String,
    pub display_name: String,
    /// True only for officially supported production adapters; false for test/experimental adapters.
    pub official: bool,
    pub control_transport: KernelControlTransport,
    /// Native configuration format identifier (e.g. `"zero-json-v1"`, `"clash-yaml"`).
    pub config_format: String,
    pub capabilities: KernelStaticCapabilities,
    pub artifact_policy: KernelArtifactPolicy,
}

impl KernelDescriptor {
    /// Fail-closed descriptor used when `AppConfig.core.kernel` references an
    /// unregistered or unknown kernel ID so capability surfaces never fall back
    /// to Zero's baseline permissions.
    pub fn unregistered(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            display_name: id.clone(),
            id,
            official: false,
            control_transport: KernelControlTransport::ProcessCli,
            config_format: "unknown".to_string(),
            capabilities: KernelStaticCapabilities::default(),
            artifact_policy: KernelArtifactPolicy {
                immutable_artifacts: true,
                version_scheme: "unknown".to_string(),
                supports_managed_download: false,
                supports_local_binary_switch: false,
                supports_release_manifest_verification: false,
            },
        }
    }
}

/// Explicit 7-state capability availability semantics used across services and UI.
///
/// Prevents conflating an unsupported capability on a non-Zero kernel with a
/// runtime kernel failure or fabricating healthy data when a feature is absent.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KernelCapabilityState {
    /// This kernel adapter does not implement the capability at all.
    Unsupported,
    /// Supported by the kernel, but disabled by configuration or build flags.
    Disabled,
    /// Supported, but denied by OS permissions or host authorization policy.
    Unauthorized,
    /// Supported, but kernel is stopped, restarting, or control channel is offline.
    TemporarilyUnavailable,
    /// Runtime state could not be confirmed (e.g. legacy kernel or incomplete response).
    Unknown,
    /// Execution was attempted and the kernel returned an operational failure.
    Failed,
    /// Ready and operable.
    Available,
}

impl KernelCapabilityState {
    /// Classify a capability from static adapter support, kernel runtime
    /// availability, and runtime feature declaration.
    pub fn evaluate(
        statically_supported: bool,
        runtime_available: bool,
        runtime_declared: Option<bool>,
    ) -> Self {
        if !statically_supported {
            return Self::Unsupported;
        }
        if !runtime_available {
            return Self::TemporarilyUnavailable;
        }
        match runtime_declared {
            Some(true) => Self::Available,
            Some(false) => Self::Disabled,
            None => Self::Unknown,
        }
    }
}
