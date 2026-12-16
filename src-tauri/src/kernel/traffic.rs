//! Kernel-agnostic traffic sampling and rate calculation.
//!
//! Rate computation requires comparing two consecutive cumulative snapshots
//! from the same kernel instance; tagging each sample with `kernel_id` ensures
//! switching kernel implementations never calculates deltas across mismatched
//! counter baselines.

use crate::models::gui_core::{GuiTrafficRates, GuiTrafficSnapshot, GuiTrafficStats};

pub const MIN_TRAFFIC_SAMPLE_INTERVAL_MS: u64 = 500;

/// Previous cumulative traffic sample used for rate calculation.
#[derive(Clone, Debug)]
pub struct TrafficSample {
    pub kernel_id: String,
    pub stats: GuiTrafficStats,
    pub sampled_at_unix_ms: u64,
}

impl TrafficSample {
    pub fn new(
        kernel_id: impl Into<String>,
        stats: GuiTrafficStats,
        sampled_at_unix_ms: u64,
    ) -> Self {
        Self {
            kernel_id: kernel_id.into(),
            stats,
            sampled_at_unix_ms,
        }
    }
}

/// Build a traffic snapshot with rate calculation using the default `"zero-stats"`
/// source label (retained for backward compatibility with existing callers/tests).
pub fn build_traffic_snapshot(
    totals: GuiTrafficStats,
    previous: Option<&TrafficSample>,
    sampled_at_unix_ms: u64,
) -> GuiTrafficSnapshot {
    build_traffic_snapshot_for_source(totals, previous, sampled_at_unix_ms, "zero-stats")
}

/// Build a traffic snapshot with rate calculation for any kernel source.
pub fn build_traffic_snapshot_for_source(
    totals: GuiTrafficStats,
    previous: Option<&TrafficSample>,
    sampled_at_unix_ms: u64,
    source: &str,
) -> GuiTrafficSnapshot {
    let mut interval_ms = previous
        .map(|prev| sampled_at_unix_ms.saturating_sub(prev.sampled_at_unix_ms))
        .filter(|interval| *interval > 0);
    let mut stable = true;
    let mut reason = None;
    let mut rates = GuiTrafficRates::default();

    match previous {
        Some(prev) if interval_ms.unwrap_or(0) >= MIN_TRAFFIC_SAMPLE_INTERVAL_MS => {
            let interval = interval_ms.expect("interval is checked above");
            rates = calculate_rates(&prev.stats, &totals, interval);
        }
        Some(_) => {
            stable = false;
            reason = Some("sample interval is too short for a stable rate".to_string());
        }
        None => {
            stable = false;
            interval_ms = None;
            reason = Some("first sample has no previous traffic baseline".to_string());
        }
    }

    GuiTrafficSnapshot {
        totals,
        rates,
        sampled_at_unix_ms,
        interval_ms,
        source: source.to_string(),
        stable,
        reason,
    }
}

pub fn calculate_rates(
    previous: &GuiTrafficStats,
    current: &GuiTrafficStats,
    interval_ms: u64,
) -> GuiTrafficRates {
    if interval_ms == 0 {
        return GuiTrafficRates::default();
    }

    GuiTrafficRates {
        upload_bps: bytes_delta_per_second(previous.bytes_up, current.bytes_up, interval_ms),
        download_bps: bytes_delta_per_second(previous.bytes_down, current.bytes_down, interval_ms),
    }
}

pub fn bytes_delta_per_second(previous: u64, current: u64, interval_ms: u64) -> u64 {
    if current < previous || interval_ms == 0 {
        return 0;
    }

    let delta = u128::from(current - previous);
    let rate = delta.saturating_mul(1000) / u128::from(interval_ms);
    rate.min(u128::from(u64::MAX)) as u64
}
