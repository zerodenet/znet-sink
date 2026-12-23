//! Kernel-owned probe records. A snapshot is bound to exactly one URL.
use crate::client_core::ProbeDecision;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Snapshot {
    pub core_instance_id: String,
    pub config_generation: u64,
    pub network_generation: u64,
    pub version: u64,
    pub targets: Vec<Target>,
    pub decisions: Vec<ProbeDecision>,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Deserialize)]
pub struct Target {
    pub target_tag: String,
    pub actual_target: String,
    pub latest: Option<Sample>,
    pub history: Option<Vec<Sample>>,
}

#[derive(Debug, Deserialize)]
pub struct Sample {
    pub version: u64,
    pub operation_id: String,
    pub completed_at_unix_ms: u64,
    pub latency_ms: Option<u64>,
    pub outcome: String,
    pub source: String,
}

#[derive(Debug, Deserialize)]
pub struct Operation {
    pub operation_id: String,
    pub status: String,
    pub completed: usize,
    pub total: usize,
}

pub struct Query {
    pub tags: Vec<String>,
    pub url: String,
    pub history: bool,
    pub operation_id: Option<String>,
}

#[cfg(feature = "tool-node-probe")]
pub struct Run {
    pub tags: Vec<String>,
    pub url: String,
    pub operation_id: String,
    pub timeout_ms: u64,
}
