//! Zero-I/O in-memory cold-start trace ring buffer.
//!
//! Never performs disk I/O or synchronous file logging so startup measurements
//! remain unperturbed. On Android, merges with `NativeLaunchTrace` (`elapsedRealtimeNanos`)
//! under one shared `launch_id` for midpoint clock calibration with WebView `performance.now()`.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde::Serialize;

const RING_CAPACITY: usize = 64;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchTraceMark {
    pub stage: String,
    pub elapsed_ns: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostLaunchTraceSnapshot {
    pub launch_id: String,
    pub process_start_elapsed_ns: u64,
    pub android_now_elapsed_ns: u64,
    pub host_origin_elapsed_ns: u64,
    pub android_marks: Vec<LaunchTraceMark>,
    pub host_marks: Vec<LaunchTraceMark>,
}

struct RingState {
    origin: Instant,
    marks: VecDeque<LaunchTraceMark>,
}

static RING: OnceLock<Mutex<RingState>> = OnceLock::new();

fn ring() -> &'static Mutex<RingState> {
    RING.get_or_init(|| {
        Mutex::new(RingState {
            origin: Instant::now(),
            marks: VecDeque::with_capacity(RING_CAPACITY),
        })
    })
}

/// Record one host-side startup milestone into the bounded in-memory ring buffer.
pub fn mark(stage: impl Into<String>) {
    if let Ok(mut guard) = ring().lock() {
        let elapsed_ns = guard.origin.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        while guard.marks.len() >= RING_CAPACITY {
            guard.marks.pop_front();
        }
        guard.marks.push_back(LaunchTraceMark {
            stage: stage.into(),
            elapsed_ns,
        });
    }
}

/// Return a merged zero-I/O snapshot of Android native marks (when available) and
/// Rust host marks anchored to the same monotonic timeline.
pub fn snapshot() -> HostLaunchTraceSnapshot {
    let (host_marks, host_now_ns) = match ring().lock() {
        Ok(guard) => (
            guard.marks.iter().cloned().collect::<Vec<_>>(),
            guard.origin.elapsed().as_nanos().min(u64::MAX as u128) as u64,
        ),
        Err(_) => (Vec::new(), 0),
    };

    #[cfg(target_os = "android")]
    if let Some(native) = crate::mobile_host::android_vpn::launch_trace_snapshot() {
        let host_origin_elapsed_ns = native.now_elapsed_ns.saturating_sub(host_now_ns);
        let android_marks = native
            .marks
            .into_iter()
            .map(|m| LaunchTraceMark {
                stage: m.stage,
                elapsed_ns: m.elapsed_ns,
            })
            .collect();
        return HostLaunchTraceSnapshot {
            launch_id: native.launch_id,
            process_start_elapsed_ns: native.process_start_elapsed_ns,
            android_now_elapsed_ns: native.now_elapsed_ns,
            host_origin_elapsed_ns,
            android_marks,
            host_marks,
        };
    }

    HostLaunchTraceSnapshot {
        launch_id: format!("host-{}", std::process::id()),
        process_start_elapsed_ns: 0,
        android_now_elapsed_ns: host_now_ns,
        host_origin_elapsed_ns: 0,
        android_marks: Vec::new(),
        host_marks,
    }
}
