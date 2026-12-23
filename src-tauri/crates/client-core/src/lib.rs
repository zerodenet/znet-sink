//! Platform-independent client state and workflow boundary.
//!
//! This module deliberately has no dependency on Tauri. The application shell
//! owns composition and transport; client state, identities, and lifecycle
//! semantics live here so they can be tested without a WebView.

mod application;
mod domain;
mod kernel;

pub use application::ClientCore;
pub use domain::{
    classify_probe_failure, ClientCoreError, ClientCoreSnapshot, ClientScope, ConfigRevision,
    CoreInstanceId, NodeGroupSnapshot, NodeId, NodeObservationSource, NodeScreenSnapshot,
    NodeSnapshot, PolicyId, ProbeDecision, ProbeExclusion, ProbeFailureKind, ProbeJobId,
    ProbeJobKind, ProbeJobSnapshot, ProbeJobState, ProbeObservation, ProbeObservationSource,
    ProbeTargetResult, ProfileId, SharedProbeView, SharedProgress, SnapshotRevision, SourceStatus,
    StartProbeOutcome, StartProbeRequest,
};
pub use kernel::{
    ClientKernel, KernelNodeSnapshot, KernelProbeKind, KernelProbeRequest, KernelProbeResult,
};

pub mod publication;

pub mod probe_jobs;

pub mod capability;

pub mod scheduling;

pub mod mobile;
