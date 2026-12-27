//! Runtime traffic bridge and traffic-ball lifecycle hooks.
//!
//! Zero already emits `stats.sampled` once per second over the shared
//! multiplexed IPC event stream. `gui_events` normalizes that event once and
//! passes the typed `GuiTrafficStats` into this module, so there is no second
//! kernel poll and no second JSON parse on the high-volume event path.
//!
//! The same sample drives the system tray rate presentation across macOS
//! (stacked menu-bar readout), Linux (AppIndicator label), and Windows
//! (multiline hover tooltip, plus the shared tray menu item) when enabled, and
//! is independently forwarded to the overview and any active traffic-ball
//! window. Missing pushes trigger bounded recovery reads owned by the existing
//! GUI event stream.
//!
//! The traffic-ball WebView is created lazily from the static Tauri window
//! config, then hidden and reused. Reusing the surface avoids racing a later
//! show request against asynchronous WebView destruction.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex, OnceLock,
};

use serde_json::json;
use tauri::{AppHandle, Emitter, Listener, Manager};

use crate::kernel::traffic::{build_traffic_snapshot_for_source, TrafficSample};
use crate::models::gui_core::GuiTrafficStats;
use crate::state::app_state::AppState;

mod recovery;
pub(crate) use recovery::Recovery;

const CORE_PROCESS_EXITED_EVENT: &str = "core:process-exited";
const TRAFFIC_RATE_SAMPLE_EVENT: &str = "traffic:rate-sampled";

const TRAFFIC_BALL_LABEL: &str = "traffic-ball";
const TRAFFIC_BALL_CREATE_REQUEST_EVENT: &str = "traffic-ball:create-request";
const TRAFFIC_BALL_READY_EVENT: &str = "traffic-ball:ready";
pub const TRAFFIC_BALL_RUNTIME_CHANGED_EVENT: &str = "traffic-ball:runtime-changed";

static TRAY_BASELINE: OnceLock<Mutex<RateBaseline>> = OnceLock::new();
// The main-thread queue is not a sample history. Preserve only the newest
// pending ball presentation, even if UI dispatch stalls for many seconds.
static BALL_DISPATCH: Mutex<BallDispatch> = Mutex::new(BallDispatch {
    scheduled: false,
    rate: None,
    runtime_changed: false,
});

#[derive(Default)]
struct BallDispatch {
    scheduled: bool,
    rate: Option<(u64, serde_json::Value)>,
    runtime_changed: bool,
}

impl BallDispatch {
    fn enqueue(&mut self, rate: Option<(u64, serde_json::Value)>) -> bool {
        if let Some(sample) = rate {
            self.rate = Some(sample);
        } else {
            self.runtime_changed = true;
        }
        !std::mem::replace(&mut self.scheduled, true)
    }
}

static TRAFFIC_BALL_CREATING: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct RateBaseline {
    generation: u64,
    kernel_id: String,
    sample: Option<TrafficSample>,
    latest_snapshot: Option<crate::models::gui_core::GuiTrafficSnapshot>,
}

impl RateBaseline {
    fn next_for_kernel(
        &mut self,
        kernel_id: &str,
        generation: u64,
        totals: &GuiTrafficStats,
        sampled_at: u64,
    ) -> Option<crate::models::gui_core::GuiTrafficSnapshot> {
        if self.generation != generation || self.kernel_id != kernel_id {
            self.generation = generation;
            self.kernel_id = kernel_id.to_string();
            self.sample = None;
            self.latest_snapshot = None;
        }
        let snapshot = rate_sample_for_kernel(kernel_id, &mut self.sample, totals, sampled_at)?;
        self.latest_snapshot = Some(snapshot.clone());
        Some(snapshot)
    }

    #[cfg(test)]
    fn next(
        &mut self,
        generation: u64,
        totals: &GuiTrafficStats,
        sampled_at: u64,
    ) -> Option<crate::models::gui_core::GuiTrafficSnapshot> {
        self.next_for_kernel(
            crate::kernel::DEFAULT_KERNEL_ID,
            generation,
            totals,
            sampled_at,
        )
    }

    fn fresh_stable(
        &self,
        now_unix_ms: u64,
        max_age_ms: u64,
    ) -> Option<crate::models::gui_core::GuiTrafficSnapshot> {
        let snapshot = self.latest_snapshot.as_ref()?;
        if !snapshot.stable {
            return None;
        }
        if now_unix_ms.saturating_sub(snapshot.sampled_at_unix_ms) > max_age_ms {
            return None;
        }
        Some(snapshot.clone())
    }
}

/// Reset the process-global tray traffic baseline (used when switching kernels).
pub(crate) fn reset_baseline() {
    BALL_DISPATCH.lock().unwrap_or_else(|e| e.into_inner()).rate = None;
    *tray_baseline()
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = RateBaseline::default();
}

/// Return the latest stable traffic snapshot calculated by the active event
/// stream when it is still fresh (preserving the real observation timestamp).
pub(crate) fn latest_stable_snapshot(
    app: &AppHandle,
    max_age_ms: u64,
) -> Option<crate::models::gui_core::GuiTrafficSnapshot> {
    let state = app.state::<AppState>();
    let active_kernel = state.active_kernel_id();
    let baseline = tray_baseline()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if baseline.generation == 0
        || baseline.kernel_id != active_kernel
        || !state.observations().is_current(baseline.generation)
    {
        return None;
    }
    baseline.fresh_stable(crate::services::common::now_unix_ms(), max_age_ms)
}

fn tray_baseline() -> &'static Mutex<RateBaseline> {
    TRAY_BASELINE.get_or_init(|| Mutex::new(RateBaseline::default()))
}

pub(crate) fn handle_stats_sample(
    app: &AppHandle,
    totals: &GuiTrafficStats,
    sampled_at_unix_ms: u64,
    generation: u64,
) {
    let state = app.state::<AppState>();
    let kernel_id = state.active_kernel_id();
    let current = TrafficSample::new(kernel_id.clone(), totals.clone(), sampled_at_unix_ms);

    // Tray rate uses a private baseline so one-off GUI snapshot queries cannot
    // disturb the menu-bar delta calculation.
    let rate_snapshot = {
        let mut baseline = tray_baseline()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !app
            .state::<AppState>()
            .observations()
            .is_current(generation)
        {
            return;
        }
        let Some(snapshot) =
            baseline.next_for_kernel(&kernel_id, generation, totals, sampled_at_unix_ms)
        else {
            return;
        };
        snapshot
    };

    if rate_snapshot.stable {
        crate::desktop::tray::update_rate(
            app,
            rate_snapshot.rates.upload_bps,
            rate_snapshot.rates.download_bps,
        );
    } else {
        crate::desktop::tray::clear_rate(app);
    }

    // Keep the existing one-off `gui_traffic_snapshot` seed path warm without
    // adding another kernel query loop. A newly-created ball can therefore get
    // a useful first-frame rate immediately.
    if let Ok(mut sample) = state.traffic_sample().lock() {
        *sample = Some(current);
    }

    // The overview and traffic ball must display the exact same rate sample.
    // Compute it once in Rust and send the flattened result to the two UI
    // surfaces instead of letting each WebView maintain its own delta clock.
    let payload = json!({
        "generation": generation,
        "uploadBytesPerSec": rate_snapshot.rates.upload_bps,
        "downloadBytesPerSec": rate_snapshot.rates.download_bps,
        "totalUploadBytes": rate_snapshot.totals.bytes_up,
        "totalDownloadBytes": rate_snapshot.totals.bytes_down,
        "connectionCount": rate_snapshot.totals.active_sessions,
        "sampledAtUnixMs": rate_snapshot.sampled_at_unix_ms,
        "stable": rate_snapshot.stable,
    });
    let _ = app.emit_to("main", TRAFFIC_RATE_SAMPLE_EVENT, &payload);
    dispatch_ball(app, Some((generation, payload)));
}

fn dispatch_ball(app: &AppHandle, rate: Option<(u64, serde_json::Value)>) {
    let Some(ball) = app.get_webview_window(TRAFFIC_BALL_LABEL) else {
        return;
    };
    if !BALL_DISPATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .enqueue(rate)
    {
        return;
    }
    if app
        .run_on_main_thread(move || {
            let pending =
                std::mem::take(&mut *BALL_DISPATCH.lock().unwrap_or_else(|e| e.into_inner()));
            if !ball.is_visible().unwrap_or(true) {
                return;
            }
            let app = ball.app_handle();
            if let Some((generation, payload)) = pending.rate {
                if app
                    .state::<AppState>()
                    .observations()
                    .is_current(generation)
                {
                    let _ = app.emit_to(TRAFFIC_BALL_LABEL, TRAFFIC_RATE_SAMPLE_EVENT, payload);
                }
            }
            if pending.runtime_changed {
                let _ = app.emit_to(TRAFFIC_BALL_LABEL, TRAFFIC_BALL_RUNTIME_CHANGED_EVENT, ());
            }
        })
        .is_err()
    {
        *BALL_DISPATCH.lock().unwrap_or_else(|e| e.into_inner()) = BallDispatch::default();
    }
}

/// Notify the floating traffic ball when proxy mode, TUN, or runtime config
/// changes, without subscribing that lightweight WebView to high-frequency
/// global connection/flow events.
pub fn notify_traffic_ball_runtime_changed(app: &AppHandle) {
    dispatch_ball(app, None);
}

#[cfg(test)]
fn rate_sample(
    baseline: &mut Option<TrafficSample>,
    totals: &GuiTrafficStats,
    sampled_at_unix_ms: u64,
) -> Option<crate::models::gui_core::GuiTrafficSnapshot> {
    rate_sample_for_kernel(
        crate::kernel::DEFAULT_KERNEL_ID,
        baseline,
        totals,
        sampled_at_unix_ms,
    )
}

fn rate_sample_for_kernel(
    kernel_id: &str,
    baseline: &mut Option<TrafficSample>,
    totals: &GuiTrafficStats,
    sampled_at_unix_ms: u64,
) -> Option<crate::models::gui_core::GuiTrafficSnapshot> {
    if baseline
        .as_ref()
        .is_some_and(|prev| prev.kernel_id != kernel_id)
    {
        *baseline = None;
    }
    // If the host wall-clock steps backward noticeably (e.g. NTP sync after
    // wake), re-establish the baseline immediately instead of dropping every
    // sample until the clock catches up. Smaller <=2s delayed duplicates are
    // still discarded below.
    if baseline
        .as_ref()
        .is_some_and(|prev| prev.sampled_at_unix_ms.saturating_sub(sampled_at_unix_ms) > 2_000)
    {
        *baseline = None;
    }
    if baseline.as_ref().is_some_and(|prev| {
        sampled_at_unix_ms <= prev.sampled_at_unix_ms
            || sampled_at_unix_ms - prev.sampled_at_unix_ms < 500
    }) {
        return None;
    }
    // A long gap is not a current speed. Re-establish the baseline, then
    // the next real sample restores the rate instead of averaging a pause.
    if baseline
        .as_ref()
        .is_some_and(|prev| sampled_at_unix_ms.saturating_sub(prev.sampled_at_unix_ms) > 10_000)
    {
        *baseline = None;
    }
    let source = if kernel_id == crate::kernel::DEFAULT_KERNEL_ID {
        "zero-stats".to_string()
    } else {
        format!("{kernel_id}-stats")
    };
    let snapshot = build_traffic_snapshot_for_source(
        totals.clone(),
        baseline.as_ref(),
        sampled_at_unix_ms,
        &source,
    );
    *baseline = Some(TrafficSample::new(
        kernel_id,
        totals.clone(),
        sampled_at_unix_ms,
    ));
    Some(snapshot)
}

pub(crate) fn clear_runtime_traffic_state(app: &AppHandle) {
    reset_baseline();

    let state = app.state::<AppState>();
    if let Ok(mut sample) = state.traffic_sample().lock() {
        *sample = None;
    }
    crate::desktop::tray::clear_rate(app);
}

fn create_traffic_ball_window(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window(TRAFFIC_BALL_LABEL).is_some() {
        return Ok(());
    }

    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == TRAFFIC_BALL_LABEL)
        .ok_or_else(|| "traffic-ball window config is unavailable".to_string())?;

    tauri::WebviewWindowBuilder::from_config(app, config)
        .map_err(|error| format!("failed to prepare traffic-ball window: {error}"))?
        .build()
        .map_err(|error| format!("failed to create traffic-ball window: {error}"))?;

    Ok(())
}

fn emit_traffic_ball_ready(app: &AppHandle, result: Result<(), String>) {
    let payload = match result {
        Ok(()) => json!({ "ok": true }),
        Err(error) => json!({ "ok": false, "error": error }),
    };
    let _ = app.emit_to("main", TRAFFIC_BALL_READY_EVENT, payload);
}

fn install_traffic_ball_lifecycle(app_handle: &AppHandle) {
    let create_app = app_handle.clone();
    app_handle.listen(TRAFFIC_BALL_CREATE_REQUEST_EVENT, move |_| {
        if create_app.get_webview_window(TRAFFIC_BALL_LABEL).is_some() {
            emit_traffic_ball_ready(&create_app, Ok(()));
            return;
        }

        // Multiple callers can wait on the same ready event. Only one native
        // creation attempt is allowed at a time.
        if TRAFFIC_BALL_CREATING.swap(true, Ordering::AcqRel) {
            return;
        }

        // Tauri documents a WebView2 deadlock risk when creating a webview
        // window directly inside a synchronous event handler on Windows. Keep
        // creation on a dedicated thread and signal the main WebView when the
        // configured window has been built.
        let app = create_app.clone();
        let spawn_result = std::thread::Builder::new()
            .name("traffic-ball-create".to_string())
            .spawn(move || {
                let result = create_traffic_ball_window(&app);
                TRAFFIC_BALL_CREATING.store(false, Ordering::Release);
                emit_traffic_ball_ready(&app, result);
            });

        if let Err(error) = spawn_result {
            TRAFFIC_BALL_CREATING.store(false, Ordering::Release);
            emit_traffic_ball_ready(
                &create_app,
                Err(format!("failed to spawn traffic-ball creator: {error}")),
            );
        }
    });
}

/// Install event-driven traffic-ball lifecycle hooks.
///
/// Kept as `spawn` for the existing setup call, but this function does not
/// spawn a sampling loop.
pub fn spawn(app_handle: AppHandle) {
    install_traffic_ball_lifecycle(&app_handle);

    let exit_app = app_handle.clone();
    app_handle.listen(CORE_PROCESS_EXITED_EVENT, move |_| {
        clear_runtime_traffic_state(&exit_app);
    });
}

#[cfg(test)]
mod tests {
    use super::{rate_sample, RateBaseline};

    #[test]
    fn stalled_ball_dispatch_is_single_flight_latest_only_without_losing_runtime_changes() {
        let mut pending = super::BallDispatch::default();
        assert!(pending.enqueue(None));
        for seq in 1..=1000 {
            assert!(!pending.enqueue(Some((4, serde_json::json!(seq)))));
        }
        assert!(!pending.enqueue(None));
        let delivered = std::mem::take(&mut pending);
        assert!(delivered.runtime_changed);
        assert_eq!(delivered.rate.unwrap(), (4, serde_json::json!(1000)));
        assert!(pending.enqueue(Some((5, serde_json::json!(1)))));
    }

    #[test]
    fn new_subscription_rebuilds_rates_from_its_own_counters() {
        use crate::models::gui_core::GuiTrafficStats;
        let stats = |bytes| GuiTrafficStats {
            bytes_down: bytes,
            ..Default::default()
        };
        let mut baseline = RateBaseline::default();
        assert!(!baseline.next(1, &stats(1000), 1000).unwrap().stable);
        assert!(baseline.next(1, &stats(2000), 2000).unwrap().stable);
        // A new peer can start within 500 ms and have lower counters. It must
        // not be dropped or measured against the previous peer's baseline.
        assert!(!baseline.next(2, &stats(10), 2100).unwrap().stable);
        let restored = baseline.next(2, &stats(5010), 3100).unwrap();
        assert!(restored.stable);
        assert_eq!(restored.rates.download_bps, 5000);
    }

    #[test]
    fn delayed_or_duplicate_samples_never_replace_current_rates() {
        use crate::models::gui_core::GuiTrafficStats;
        let stats = |bytes| GuiTrafficStats {
            bytes_down: bytes,
            ..Default::default()
        };
        let mut baseline = None;
        assert!(
            !rate_sample(&mut baseline, &stats(100), 1000)
                .unwrap()
                .stable
        );
        assert_eq!(
            rate_sample(&mut baseline, &stats(1100), 2000)
                .unwrap()
                .rates
                .download_bps,
            1000
        );
        assert!(rate_sample(&mut baseline, &stats(500), 1500).is_none());
        assert!(rate_sample(&mut baseline, &stats(1100), 2000).is_none());
        assert!(rate_sample(&mut baseline, &stats(1200), 2100).is_none());
        assert_eq!(
            rate_sample(&mut baseline, &stats(2100), 3000)
                .unwrap()
                .rates
                .download_bps,
            1000
        );
        assert!(
            !rate_sample(&mut baseline, &stats(9999), 20000)
                .unwrap()
                .stable
        );
        assert_eq!(
            rate_sample(&mut baseline, &stats(10999), 21000)
                .unwrap()
                .rates
                .download_bps,
            1000
        );
    }

    #[test]
    fn backward_clock_step_rebuilds_baseline_instead_of_stalling() {
        use crate::models::gui_core::GuiTrafficStats;
        let stats = |bytes| GuiTrafficStats {
            bytes_down: bytes,
            ..Default::default()
        };
        let mut baseline = None;
        assert!(
            !rate_sample(&mut baseline, &stats(100), 10_000)
                .unwrap()
                .stable
        );
        assert_eq!(
            rate_sample(&mut baseline, &stats(1_100), 11_000)
                .unwrap()
                .rates
                .download_bps,
            1000
        );
        // A >2s backward clock jump (e.g. NTP sync) re-establishes baseline and
        // resumes rate delivery on the following sample instead of dropping all
        // updates until wall-clock catches up.
        assert!(
            !rate_sample(&mut baseline, &stats(2_100), 5_000)
                .unwrap()
                .stable
        );
        let recovered = rate_sample(&mut baseline, &stats(4_100), 6_000).unwrap();
        assert!(recovered.stable);
        assert_eq!(recovered.rates.download_bps, 2000);
    }

    #[test]
    fn latest_stable_snapshot_preserves_real_timestamp_and_expires_honestly() {
        use crate::models::gui_core::GuiTrafficStats;
        let stats = |bytes| GuiTrafficStats {
            bytes_down: bytes,
            active_sessions: 12,
            ..Default::default()
        };
        let mut baseline = RateBaseline::default();
        // First sample is not yet stable and must not be served as a fresh rate.
        assert!(!baseline.next(1, &stats(1_000), 10_000).unwrap().stable);
        assert!(baseline.fresh_stable(10_200, 2_500).is_none());

        // Second sample produces a real stable rate with its actual sampled_at timestamp.
        assert!(baseline.next(1, &stats(5_000), 11_000).unwrap().stable);
        let fresh = baseline.fresh_stable(12_500, 2_500).unwrap();
        assert_eq!(fresh.sampled_at_unix_ms, 11_000);
        assert_eq!(fresh.rates.download_bps, 4_000);
        assert_eq!(fresh.totals.active_sessions, 12);

        // Once older than max_age_ms it expires without fabricating a newer timestamp.
        assert!(baseline.fresh_stable(14_000, 2_500).is_none());

        // Rotating generation clears the cached snapshot immediately.
        assert!(!baseline.next(2, &stats(10), 14_100).unwrap().stable);
        assert!(baseline.fresh_stable(14_200, 2_500).is_none());
    }
}
