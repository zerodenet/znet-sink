//! System tray real-time upload/download speed presentation across all three
//! desktop clients (macOS, Windows, Linux).
//!
//! - **macOS**: renders upload (`↑`, top) and download (`↓`, bottom) tightly
//!   beside the tray icon with crisp monochrome typography (Pure Black on
//!   light/colorful bars, Pure White on dark bars, Pure White on Standby),
//!   a vivid white-halo routing-mode status badge on the bottom-right corner
//!   of the icon (double-ring for Combined Proxy + TUN), directional Core
//!   Animation arrow bounce on active traffic (honoring Reduce Motion), and a
//!   compact fixed width slot with zero horizontal jitter.
//! - **Linux**: composites the same Scheme B v2 routing-mode status badge onto
//!   the tray RGBA icon, drives the AppIndicator panel label with deduplicated
//!   compact single-line rates (`↑ …  ↓ …`), and mirrors them in the tray menu
//!   for desktop environments that hide panel labels.
//! - **Windows**: composites the same Scheme B v2 routing-mode status badge
//!   onto the taskbar tray icon, updates the native hover tooltip (multiline
//!   `ZNet Sink · <状态>\n↑ …\n↓ …`) and tray menu readout, synchronized with
//!   status/mode changes and deduplicated to avoid redundant
//!   `Shell_NotifyIconW` calls.

#[cfg(target_os = "macos")]
#[path = "rate_macos.rs"]
mod macos;

#[cfg(all(target_os = "macos", feature = "acceptance-test-utils"))]
pub(crate) mod macos_acceptance {
    pub use super::macos::{
        apply_stacked_rate, apply_stacked_rate_with_bps, clear_stacked_rate, is_tray_target_view,
        set_stacked_rate_style,
    };
    pub use super::{TrayCaptureMode, TrayRateStyle, TrayRoutingMode};
}

use super::TrayMenuItems;
use tauri::{AppHandle, Manager};

#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_FIELD_HEIGHT: f64 = 10.0;
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_LINE_STEP: f64 = 9.0;
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_CELL_HORIZONTAL_INSET: f64 = 2.0;
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_FALLBACK_MARGIN_X: f64 = 10.0;
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_ICON_WIDTH: f64 = 18.0;
/// Breathing room between the 18pt icon bounds and the `↑`/`↓` arrows so the
/// bottom-right white-halo status dot never crowds the arrows while keeping
/// the readout tightly paired with the icon.
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_ICON_TO_ARROW_GAP: f64 = 4.0;
/// Tight optical spacing between the `↑`/`↓` arrow glyph and the first digit
/// so each row reads as one cohesive unit rather than two disconnected columns.
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_ARROW_TO_VALUE_GAP: f64 = 0.5;
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_MIN_ARROW_WIDTH: f64 = 5.0;
#[cfg(any(target_os = "macos", test))]
pub(super) const RATE_MIN_VALUE_WIDTH: f64 = 42.0;

pub(super) const IDLE_RATE_MENU_TEXT: &str = "速率：—";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayRoutingMode {
    Rule,
    Global,
    Direct,
}

impl TrayRoutingMode {
    pub fn parse(raw: Option<&str>) -> Option<Self> {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("rule") => Some(Self::Rule),
            Some("global") => Some(Self::Global),
            Some("direct") => Some(Self::Direct),
            _ => None,
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Rule => "规则模式",
            Self::Global => "全局模式",
            Self::Direct => "直连模式",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayCaptureMode {
    #[default]
    Standby,
    SystemProxy,
    Tun,
    Combined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrayRateStyle {
    pub routing: Option<TrayRoutingMode>,
    pub capture: TrayCaptureMode,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct StackedRateLayout {
    pub(super) arrow_x: f64,
    pub(super) arrow_width: f64,
    pub(super) value_x: f64,
    pub(super) value_width: f64,
    pub(super) up_y: f64,
    pub(super) down_y: f64,
    pub(super) field_height: f64,
}

/// Compute vertically centered, tightly icon-anchored coordinates for the
/// four stacked speed fields (`↑`/`↓` arrow fields + left-aligned value fields)
/// inside a status bar button of size `(bounds_width, bounds_height)`.
#[cfg(any(target_os = "macos", test))]
pub(super) fn compute_stacked_layout(
    bounds_width: f64,
    bounds_height: f64,
    image_right: Option<f64>,
    arrow_glyph_width: f64,
    value_glyph_width: f64,
    flipped: bool,
) -> StackedRateLayout {
    let icon_right = image_right
        .filter(|edge| edge.is_finite() && *edge > 0.0)
        .unwrap_or(RATE_FALLBACK_MARGIN_X + RATE_ICON_WIDTH);
    let arrow_glyph = arrow_glyph_width.ceil().max(RATE_MIN_ARROW_WIDTH);
    let value_glyph = value_glyph_width.ceil().max(RATE_MIN_VALUE_WIDTH);

    let arrow_width = arrow_glyph + RATE_CELL_HORIZONTAL_INSET * 2.0;
    let value_width = value_glyph + RATE_CELL_HORIZONTAL_INSET * 2.0;

    // Position the arrow's visual left edge at `icon_right + RATE_ICON_TO_ARROW_GAP`,
    // and the value's visual left edge `RATE_ARROW_TO_VALUE_GAP` after the arrow's
    // visual right edge (overlapping the invisible 2pt NSTextField cell insets).
    let total_visual_width = arrow_glyph + RATE_ARROW_TO_VALUE_GAP + value_glyph;
    let total_frame_width = total_visual_width + RATE_CELL_HORIZONTAL_INSET * 2.0;
    let desired_arrow_x = icon_right + RATE_ICON_TO_ARROW_GAP - RATE_CELL_HORIZONTAL_INSET;
    let max_arrow_x = (bounds_width - total_frame_width).max(0.0);
    let arrow_x = desired_arrow_x.min(max_arrow_x).max(0.0);
    let value_x = arrow_x + arrow_glyph + RATE_ARROW_TO_VALUE_GAP;

    let total_block_height = RATE_LINE_STEP + RATE_FIELD_HEIGHT;
    // Shift up by 0.5pt to compensate for NSTextField's internal top leading so
    // the glyph block stays cleanly inside the 18pt icon's vertical envelope.
    let top_inset = (((bounds_height - total_block_height) / 2.0) - 0.5)
        .round()
        .max(0.0);
    let (up_y, down_y) = if flipped {
        (top_inset, top_inset + RATE_LINE_STEP)
    } else {
        let up = (bounds_height - top_inset - RATE_FIELD_HEIGHT).max(0.0);
        let down = (bounds_height - top_inset - total_block_height).max(0.0);
        (up, down)
    };

    StackedRateLayout {
        arrow_x,
        arrow_width,
        value_x,
        value_width,
        up_y,
        down_y,
        field_height: RATE_FIELD_HEIGHT,
    }
}

/// Format a byte-per-second rate using compact decimal units with unified
/// precision and no trailing `.0` (`0 B/s`, `143 B/s`, `3.7 KB/s`, `13 KB/s`,
/// `12.6 MB/s`, `999 MB/s`, `12.5 GB/s`).
pub(super) fn format_tray_rate(bytes_per_second: u64) -> String {
    fn scaled(value: u64, unit: u64, unit_label: &str) -> String {
        let value = u128::from(value);
        let unit = u128::from(unit);
        let tenths = (value * 10 + unit / 2) / unit;
        if tenths < 1_000 {
            let whole = tenths / 10;
            let frac = tenths % 10;
            if frac == 0 {
                format!("{whole} {unit_label}")
            } else {
                format!("{whole}.{frac} {unit_label}")
            }
        } else {
            let whole = (value + unit / 2) / unit;
            format!("{whole} {unit_label}")
        }
    }

    match bytes_per_second {
        0..=999 => format!("{bytes_per_second} B/s"),
        // Step up to MB/s before 999.5 KB/s rounds into "1000 KB/s".
        1_000..=999_499 => scaled(bytes_per_second, 1_000, "KB/s"),
        // Step up to GB/s before 999.5 MB/s rounds into "1000 MB/s".
        999_500..=999_499_999 => scaled(bytes_per_second, 1_000_000, "MB/s"),
        value => scaled(value, 1_000_000_000, "GB/s"),
    }
}

/// Single-line label used on Linux AppIndicator panels and inside the tray menu.
pub(super) fn format_single_line_rate_title(upload_bps: u64, download_bps: u64) -> String {
    format!(
        "↑ {}  ↓ {}",
        format_tray_rate(upload_bps),
        format_tray_rate(download_bps)
    )
}

/// Menu item text shown inside the tray context menu across all platforms.
pub(super) fn format_tray_menu_rate(rates: Option<(u64, u64)>) -> String {
    match rates {
        Some((upload_bps, download_bps)) => {
            format!(
                "速率：{}",
                format_single_line_rate_title(upload_bps, download_bps)
            )
        }
        None => IDLE_RATE_MENU_TEXT.to_string(),
    }
}

/// Multiline tray tooltip shared by Windows and macOS so status changes and
/// live speed updates never overwrite each other.
pub(super) fn format_tray_tooltip(status_label: &str, rates: Option<(u64, u64)>) -> String {
    match rates {
        Some((upload_bps, download_bps)) => format!(
            "ZNet Sink · {status_label}\n↑ {}\n↓ {}",
            format_tray_rate(upload_bps),
            format_tray_rate(download_bps)
        ),
        None => format!("ZNet Sink · {status_label}"),
    }
}

/// Deduplicated outputs computed by [`TrayLiveState`] while holding its lock
/// briefly, then applied to native tray handles after releasing the lock.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct TrayLiveDiff {
    pub(super) tooltip: Option<String>,
    pub(super) menu_rate_text: Option<String>,
    pub(super) panel_title: Option<String>,
}

/// Synchronizes status text, user visibility preference (`rate_display_enabled`),
/// and live upload/download speeds across the tray tooltip, tray menu, and
/// Linux/macOS status bar readouts without redundant OS updates.
pub(super) struct TrayLiveState {
    status_label: String,
    rate_display_enabled: bool,
    rates: Option<(u64, u64)>,
    last_tooltip: Option<String>,
    last_menu_rate_text: Option<String>,
    last_panel_title: Option<String>,
}

impl TrayLiveState {
    #[cfg(test)]
    pub(super) fn new(initial_status: &str) -> Self {
        Self::with_rate_display(initial_status, true)
    }

    pub(super) fn with_rate_display(initial_status: &str, rate_display_enabled: bool) -> Self {
        let initial_tooltip = format_tray_tooltip(initial_status, None);
        Self {
            status_label: initial_status.to_string(),
            rate_display_enabled,
            rates: None,
            last_tooltip: Some(initial_tooltip),
            last_menu_rate_text: Some(IDLE_RATE_MENU_TEXT.to_string()),
            last_panel_title: Some(String::new()),
        }
    }

    pub(super) fn rate_display_enabled(&self) -> bool {
        self.rate_display_enabled
    }

    fn effective_rates(&self) -> Option<(u64, u64)> {
        if self.rate_display_enabled {
            self.rates
        } else {
            None
        }
    }

    pub(super) fn set_status(&mut self, status_label: &str) -> TrayLiveDiff {
        if self.status_label != status_label {
            self.status_label.clear();
            self.status_label.push_str(status_label);
        }
        let next_tooltip = format_tray_tooltip(&self.status_label, self.effective_rates());
        let tooltip = if self.last_tooltip.as_deref() != Some(next_tooltip.as_str()) {
            self.last_tooltip = Some(next_tooltip.clone());
            Some(next_tooltip)
        } else {
            None
        };
        TrayLiveDiff {
            tooltip,
            menu_rate_text: None,
            panel_title: None,
        }
    }

    pub(super) fn set_rate_display_enabled(
        &mut self,
        enabled: bool,
    ) -> (TrayLiveDiff, Option<(u64, u64)>) {
        self.rate_display_enabled = enabled;
        let diff = self.recompute_rate_diff();
        (diff, self.effective_rates())
    }

    pub(super) fn set_rates(&mut self, upload_bps: u64, download_bps: u64) -> TrayLiveDiff {
        self.rates = Some((upload_bps, download_bps));
        self.recompute_rate_diff()
    }

    pub(super) fn clear_rates(&mut self) -> TrayLiveDiff {
        self.rates = None;
        self.recompute_rate_diff()
    }

    fn recompute_rate_diff(&mut self) -> TrayLiveDiff {
        let displayed = self.effective_rates();
        let next_panel_title = match displayed {
            Some((upload_bps, download_bps)) => {
                format_single_line_rate_title(upload_bps, download_bps)
            }
            None => String::new(),
        };

        let next_tooltip = format_tray_tooltip(&self.status_label, displayed);
        let tooltip = if self.last_tooltip.as_deref() != Some(next_tooltip.as_str()) {
            self.last_tooltip = Some(next_tooltip.clone());
            Some(next_tooltip)
        } else {
            None
        };

        let next_menu_text = format_tray_menu_rate(displayed);
        let menu_rate_text = if self.last_menu_rate_text.as_deref() != Some(next_menu_text.as_str())
        {
            self.last_menu_rate_text = Some(next_menu_text.clone());
            Some(next_menu_text)
        } else {
            None
        };

        let panel_title = if self.last_panel_title.as_deref() != Some(next_panel_title.as_str()) {
            self.last_panel_title = Some(next_panel_title.clone());
            Some(next_panel_title)
        } else {
            None
        };

        TrayLiveDiff {
            tooltip,
            menu_rate_text,
            panel_title,
        }
    }
}

pub(super) fn apply_live_diff(app: &AppHandle, menu: &TrayMenuItems, diff: TrayLiveDiff) {
    if let Some(menu_rate_text) = diff.menu_rate_text {
        let _ = menu.rate.set_text(menu_rate_text);
    }

    #[cfg(not(target_os = "linux"))]
    if let Some(tooltip) = diff.tooltip {
        if let Some(tray) = app.tray_by_id("main-tray") {
            let _ = tray.set_tooltip(Some(tooltip));
        }
    }

    #[cfg(target_os = "linux")]
    if let Some(panel_title) = diff.panel_title {
        if let Some(tray) = app.tray_by_id("main-tray") {
            let _ = tray.set_title(Some(panel_title));
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = diff.panel_title;
    #[cfg(target_os = "linux")]
    let _ = diff.tooltip;
}

pub(super) fn update_style(app: &AppHandle, style: TrayRateStyle) {
    #[cfg(target_os = "macos")]
    macos::update_style(app, style);

    #[cfg(not(target_os = "macos"))]
    super::badge_icon::apply_style(app, style);
}

pub(crate) fn set_rate_display_enabled(app: &AppHandle, enabled: bool) {
    if let Some(menu) = app.try_state::<TrayMenuItems>() {
        let (diff, effective_rates) = menu
            .live
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .set_rate_display_enabled(enabled);
        apply_live_diff(app, &menu, diff);

        #[cfg(target_os = "macos")]
        match effective_rates {
            Some((upload_bps, download_bps)) => {
                let up_text = format_tray_rate(upload_bps);
                let down_text = format_tray_rate(download_bps);
                macos::update_rate(app, up_text, down_text, upload_bps, download_bps);
            }
            None => macos::clear_rate(app),
        }

        #[cfg(not(target_os = "macos"))]
        let _ = effective_rates;
    } else if !enabled {
        #[cfg(target_os = "macos")]
        macos::clear_rate(app);
    }
}

pub(crate) fn update_rate(app: &AppHandle, upload_bps: u64, download_bps: u64) {
    if let Some(menu) = app.try_state::<TrayMenuItems>() {
        let (enabled, diff) = {
            let mut live = menu.live.lock().unwrap_or_else(|error| error.into_inner());
            let enabled = live.rate_display_enabled();
            let diff = live.set_rates(upload_bps, download_bps);
            (enabled, diff)
        };
        apply_live_diff(app, &menu, diff);

        #[cfg(target_os = "macos")]
        if enabled {
            let up_text = format_tray_rate(upload_bps);
            let down_text = format_tray_rate(download_bps);
            macos::update_rate(app, up_text, down_text, upload_bps, download_bps);
        }

        #[cfg(not(target_os = "macos"))]
        let _ = enabled;
    } else {
        #[cfg(target_os = "macos")]
        {
            let up_text = format_tray_rate(upload_bps);
            let down_text = format_tray_rate(download_bps);
            macos::update_rate(app, up_text, down_text, upload_bps, download_bps);
        }
        #[cfg(target_os = "linux")]
        if let Some(tray) = app.tray_by_id("main-tray") {
            let _ = tray.set_title(Some(format_single_line_rate_title(
                upload_bps,
                download_bps,
            )));
        }
    }
}

pub(crate) fn clear_rate(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    macos::clear_rate(app);

    if let Some(menu) = app.try_state::<TrayMenuItems>() {
        let diff = menu
            .live
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear_rates();
        apply_live_diff(app, &menu, diff);
    } else {
        #[cfg(target_os = "linux")]
        if let Some(tray) = app.tray_by_id("main-tray") {
            let _ = tray.set_title(Some(""));
        }
    }
}
