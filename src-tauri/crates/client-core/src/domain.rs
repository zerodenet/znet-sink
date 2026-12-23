use serde::{Deserialize, Serialize};

macro_rules! numeric_id {
    ($name:ident) => {
        #[derive(
            Clone,
            Copy,
            Debug,
            Default,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            Serialize,
            Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub u64);
    };
}

numeric_id!(SnapshotRevision);
/// Config identities include a full u64 content digest. Preserve them through
/// JavaScript bridges; legacy numeric persistence remains readable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConfigRevision(pub u64);
impl Serialize for ConfigRevision {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}
impl<'de> Deserialize<'de> for ConfigRevision {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Decimal(String),
            Legacy(u64),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Legacy(value) => Ok(Self(value)),
            Wire::Decimal(value) => {
                let parsed = value.parse::<u64>().map_err(serde::de::Error::custom)?;
                if parsed.to_string() != value {
                    return Err(serde::de::Error::custom(
                        "configuration revision must be a canonical decimal u64",
                    ));
                }
                Ok(Self(parsed))
            }
        }
    }
}
numeric_id!(CoreInstanceId);
numeric_id!(ProbeJobId);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProfileId(pub String);

/// The complete scope needed to reject results from an older profile,
/// configuration, or kernel process.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientScope {
    pub profile_id: Option<ProfileId>,
    pub config_revision: ConfigRevision,
    pub core_instance_id: CoreInstanceId,
}

/// A node identity is intentionally wider than its kernel tag. Two profiles
/// may use the same tag without sharing observations or history.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeId {
    pub profile_id: ProfileId,
    pub config_revision: ConfigRevision,
    pub tag: String,
}

/// A policy identity is scoped in the same way as a node identity.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyId {
    pub profile_id: ProfileId,
    pub config_revision: ConfigRevision,
    pub tag: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceStatus {
    #[default]
    Initializing,
    Ready,
    Degraded,
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeJobKind {
    Outbound,
    ManualPolicy,
    ScheduledPolicyObservation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeObservationSource {
    ManualOutbound,
    ManualPolicy,
    ScheduledPolicy,
}

impl ProbeJobKind {
    pub fn observation_source(self) -> ProbeObservationSource {
        match self {
            Self::Outbound => ProbeObservationSource::ManualOutbound,
            Self::ManualPolicy => ProbeObservationSource::ManualPolicy,
            Self::ScheduledPolicyObservation => ProbeObservationSource::ScheduledPolicy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeJobState {
    Running,
    Completed,
    PartiallyFailed,
    Failed,
    TimedOut,
    Cancelled,
    InvalidatedByConfigChange,
    InvalidatedByCoreRestart,
}

impl ProbeJobState {
    pub fn is_terminal(self) -> bool {
        self != Self::Running
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeTargetResult {
    pub target_tag: String,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub message: Option<String>,
    pub source: ProbeObservationSource,
    pub observed_at_unix_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeObservation {
    pub scope: ClientScope,
    pub job_kind: ProbeJobKind,
    pub target_tag: String,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub message: Option<String>,
    pub source: ProbeObservationSource,
    pub observed_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_tag: Option<String>,
    pub selected_tag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeJobSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_progress: Option<SharedProgress>,
    pub id: ProbeJobId,
    pub scope: ClientScope,
    pub kind: ProbeJobKind,
    pub state: ProbeJobState,
    pub target_tags: Vec<String>,
    pub results: Vec<ProbeTargetResult>,
    pub completed: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub started_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    pub deadline_at_unix_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartProbeRequest {
    pub kind: ProbeJobKind,
    pub target_tags: Vec<String>,
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartProbeOutcome {
    pub job: ProbeJobSnapshot,
    pub created: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCoreError {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeFailureKind {
    RemoteUnreachable,
    LocalRecovering,
    Cancelled,
    NotSubmitted,
    Unknown,
}

impl ProbeFailureKind {
    /// Whether this failure class is evidence that the remote node/path itself
    /// is unreachable (and may be hidden as timed-out or surfaced as a remote
    /// exit failure), as opposed to a local recovery/cancellation/unsubmitted
    /// condition that must NOT be blamed on the remote node.
    pub fn implies_remote_failure(self) -> bool {
        matches!(self, Self::RemoteUnreachable | Self::Unknown)
    }
}

/// Unified client-side classification of probe failures across manual outbound
/// diagnostics, policy URLTests, and live runtime events.
pub fn classify_probe_failure(code: Option<&str>, message: Option<&str>) -> ProbeFailureKind {
    let code_norm = code.unwrap_or_default().trim().to_ascii_lowercase();
    let msg_norm = message.unwrap_or_default().trim().to_ascii_lowercase();

    if matches!(
        code_norm.as_str(),
        "probe_cancelled" | "cancelled" | "canceled" | "stale_probe_scope"
    ) || msg_norm.contains("cancelled")
        || msg_norm.contains("canceled")
        || msg_norm.contains("已取消")
        || msg_norm.contains("stale_probe_scope")
        || msg_norm.contains("invalidated")
    {
        return ProbeFailureKind::Cancelled;
    }

    if matches!(
        code_norm.as_str(),
        "probe_not_submitted"
            | "not_submitted"
            | "probe_queue_full"
            | "invalid_argument"
            | "unsupported"
            | "feature_disabled"
    ) || msg_norm.contains("notsubmitted")
        || msg_norm.contains("not_submitted")
        || msg_norm.contains("not submitted")
        || msg_norm.contains("未提交")
        || msg_norm.contains("ipc config error")
    {
        return ProbeFailureKind::NotSubmitted;
    }

    if matches!(
        code_norm.as_str(),
        "probe_local_recovering" | "core_unavailable" | "component_stopped"
    ) || msg_norm.contains("component was stopped")
        || msg_norm.contains("engine stopped")
        || msg_norm.contains("shutting down")
        || msg_norm.contains("reloading")
        || msg_norm.contains("no physical egress")
        || msg_norm.contains("egress unavailable")
        || msg_norm.contains("native dns owner")
        || msg_norm.contains("本地组件恢复中")
        || msg_norm.contains("本地恢复中")
    {
        return ProbeFailureKind::LocalRecovering;
    }

    if matches!(
        code_norm.as_str(),
        "probe_timeout" | "timeout" | "timed_out" | "deadline_exceeded"
    ) || msg_norm.contains("timed out")
        || msg_norm.contains("timeout")
        || msg_norm.contains("超时")
        || msg_norm.contains("connection refused")
        || msg_norm.contains("connection reset")
        || msg_norm.contains("broken pipe")
        || msg_norm.contains("unexpected eof")
        || msg_norm.contains("handshake")
        || msg_norm.contains("tls")
        || msg_norm.contains("dial")
        || msg_norm.contains("unreachable")
        || msg_norm.contains("http status")
        || msg_norm.contains("socks")
    {
        return ProbeFailureKind::RemoteUnreachable;
    }

    ProbeFailureKind::Unknown
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeObservationSource {
    RuntimeSnapshot,
    ManualOutbound,
    ManualPolicy,
    ScheduledPolicy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSnapshot {
    pub id: NodeId,
    pub tag: String,
    pub protocol: String,
    pub server: Option<String>,
    pub port: Option<u64>,
    /// Configured local tunnel addresses; absent in older snapshots.
    #[serde(default)]
    pub local_addresses: Vec<String>,
    pub udp: Option<bool>,
    pub network: Option<String>,
    pub tls: Option<bool>,
    pub sni: Option<String>,
    pub cipher: Option<String>,
    pub group_tags: Vec<String>,
    pub selected_in: Vec<String>,
    pub runtime_available: bool,
    pub alive: Option<bool>,
    pub latency_ms: Option<u64>,
    pub last_observed_at_unix_ms: Option<u64>,
    pub last_observation_source: Option<NodeObservationSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_failure_kind: Option<ProbeFailureKind>,
    pub active_probe_job_ids: Vec<ProbeJobId>,
    pub history: Vec<ProbeObservation>,
    pub action_valid: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeGroupSnapshot {
    pub id: PolicyId,
    pub tag: String,
    pub kind: String,
    pub selected: Option<String>,
    pub member_tags: Vec<String>,
    pub runtime_available: bool,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeScreenSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_probes: Option<SharedProbeView>,
    #[serde(default)]
    pub probe_mode: Option<String>,
    pub revision: SnapshotRevision,
    pub scope: ClientScope,
    pub source_status: SourceStatus,
    pub groups: Vec<NodeGroupSnapshot>,
    pub nodes: Vec<NodeSnapshot>,
    pub active_probe_jobs: Vec<ProbeJobSnapshot>,
}

/// Smallest authoritative snapshot introduced by phase one. Later node and
/// probe projections extend this contract instead of creating new page-owned
/// sources of truth.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCoreSnapshot {
    pub revision: SnapshotRevision,
    /// Lifecycle/configuration generation, independent of observation updates.
    #[serde(default)]
    pub scope_generation: SnapshotRevision,
    pub scope: ClientScope,
    pub source_status: SourceStatus,
    pub active_probe_jobs: Vec<ProbeJobSnapshot>,
}

impl ClientScope {
    pub fn node_id(&self, tag: impl Into<String>) -> Option<NodeId> {
        self.profile_id.clone().map(|profile_id| NodeId {
            profile_id,
            config_revision: self.config_revision,
            tag: tag.into(),
        })
    }

    pub fn policy_id(&self, tag: impl Into<String>) -> Option<PolicyId> {
        self.profile_id.clone().map(|profile_id| PolicyId {
            profile_id,
            config_revision: self.config_revision,
            tag: tag.into(),
        })
    }
}

#[cfg(test)]
mod failure_classification_tests {
    use super::{classify_probe_failure, ProbeFailureKind};

    #[test]
    fn classifies_local_recovery_unsubmitted_cancelled_and_remote_failures() {
        assert_eq!(
            classify_probe_failure(None, Some("component was stopped")),
            ProbeFailureKind::LocalRecovering
        );
        assert_eq!(
            classify_probe_failure(
                None,
                Some("TUN capture route is active but no physical egress interface is available")
            ),
            ProbeFailureKind::LocalRecovering
        );
        assert_eq!(
            classify_probe_failure(None, Some("Prepare: Io (Component, NotSubmitted)")),
            ProbeFailureKind::NotSubmitted
        );
        assert_eq!(
            classify_probe_failure(Some("stale_probe_scope"), Some("scope changed")),
            ProbeFailureKind::Cancelled
        );
        assert_eq!(
            classify_probe_failure(Some("timeout"), Some("request timed out")),
            ProbeFailureKind::RemoteUnreachable
        );
        assert!(!ProbeFailureKind::LocalRecovering.implies_remote_failure());
        assert!(!ProbeFailureKind::NotSubmitted.implies_remote_failure());
        assert!(!ProbeFailureKind::Cancelled.implies_remote_failure());
        assert!(ProbeFailureKind::RemoteUnreachable.implies_remote_failure());
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedProgress {
    pub operation_id: String,
    pub completed: usize,
    pub total: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedProbeView {
    pub core_instance_id: String,
    pub config_generation: String,
    pub network_generation: String,
    pub version: String,
    pub actual_targets: std::collections::BTreeMap<String, String>,
    pub decisions: Vec<ProbeDecision>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct ProbeDecision {
    pub policy_tag: String,
    pub selected: String,
    pub previous_selected: String,
    pub best_candidate: Option<String>,
    pub current_latency_ms: Option<u64>,
    pub best_latency_ms: Option<u64>,
    pub tolerance_ms: u64,
    pub reason: String,
    pub evaluated_at_unix_ms: u64,
    pub excluded: Vec<ProbeExclusion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeExclusion {
    pub member: String,
    pub reason: String,
}
