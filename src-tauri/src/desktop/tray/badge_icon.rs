//! Shared Scheme B v2 tray status badge specification and pure-Rust RGBA
//! icon compositor for Windows and Linux.
//!
//! Keeps all three desktop platforms aligned on one visual grammar:
//! - `规则` (single): Apple Vivid Blue `#007AFF`
//! - `全局` (single): Vivid Purple `#A855F7`
//! - `直连` (single): Vivid Green `#22C55E`
//! - `联合模式 系统代理+TUN`: bullseye double-ring with inner white core
//!   (`规则` Cyan `#06B6D4`, `全局` Purple `#A855F7`, `直连` Green `#22C55E`)
//! - `待机` / stopped: clean icon with no badge dot
//!
//! macOS renders this specification natively via `ZNetStatusBadgeView` on top
//! of `NSStatusBarButton`; Windows and Linux composite the exact same
//! scaled proportions into the tray RGBA icon with 4×4 super-sampled
//! anti-aliasing so theme icon updates and routing-mode changes stay in sync.

#[cfg(not(target_os = "macos"))]
use tauri::{image::Image, AppHandle, Manager};

use super::rate::{TrayCaptureMode, TrayRateStyle, TrayRoutingMode};
#[cfg(not(target_os = "macos"))]
use super::TrayMenuItems;

/// Normalized against the 18×18pt macOS status-bar icon envelope so Windows
/// (16–64px) and Linux (22–64px) badges match macOS proportions 1:1.
#[cfg(any(not(target_os = "macos"), test, feature = "acceptance-test-utils"))]
pub(super) const BADGE_REFERENCE_ICON_PT: f64 = 18.0;
pub(super) const BADGE_SINGLE_DOT_RADIUS: f64 = 2.45;
pub(super) const BADGE_COMBINED_DOT_RADIUS: f64 = 2.85;
pub(super) const BADGE_HALO_BORDER: f64 = 0.85;
pub(super) const BADGE_COMBINED_CORE_RADIUS: f64 = 1.05;
pub(super) const BADGE_CENTER_INSET_X: f64 = 3.3;
pub(super) const BADGE_CENTER_INSET_Y: f64 = 3.1;

/// Cap cached base tray bitmaps to 64×64px so theme updates
/// using full-resolution 1254×1254 PNG assets stay crisp at 200%+ DPI without
/// sending multi-megabyte bitmaps to the native tray.
const MAX_BADGED_TRAY_ICON_DIM: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct BadgeVisual {
    pub(super) visible: bool,
    pub(super) color_hex: u32,
    pub(super) combined: bool,
}

/// Resolve the cross-platform Scheme B v2 badge appearance for a runtime style.
pub(super) fn resolve_badge_visual(style: TrayRateStyle) -> BadgeVisual {
    if style.capture == TrayCaptureMode::Standby {
        return BadgeVisual::default();
    }
    let combined = style.capture == TrayCaptureMode::Combined;
    let routing = style.routing.unwrap_or(TrayRoutingMode::Rule);
    let color_hex = match (routing, combined) {
        (TrayRoutingMode::Rule, false) => 0x00_7A_FF,
        (TrayRoutingMode::Rule, true) => 0x06_B6_D4,
        (TrayRoutingMode::Global, _) => 0xA8_55_F7,
        (TrayRoutingMode::Direct, _) => 0x22_C5_5E,
    };
    BadgeVisual {
        visible: true,
        color_hex,
        combined,
    }
}

#[derive(Debug, Clone)]
pub struct TrayIconBase {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[cfg(any(not(target_os = "macos"), test, feature = "acceptance-test-utils"))]
impl TrayIconBase {
    pub fn from_rgba(rgba: Vec<u8>, width: u32, height: u32) -> Option<Self> {
        let expected_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != expected_len {
            return None;
        }
        if width <= MAX_BADGED_TRAY_ICON_DIM && height <= MAX_BADGED_TRAY_ICON_DIM {
            return Some(Self {
                rgba,
                width,
                height,
            });
        }
        Some(downsample_box(
            &rgba,
            width,
            height,
            MAX_BADGED_TRAY_ICON_DIM,
        ))
    }
}

/// Tracks the latest theme base icon and active routing/capture style so
/// Windows and Linux tray icons stay synchronized across both theme toggles
/// and routing-mode transitions with zero redundant OS icon updates.
#[cfg(any(not(target_os = "macos"), test))]
#[derive(Default)]
pub(super) struct TrayBadgeIconState {
    base: Option<TrayIconBase>,
    style: TrayRateStyle,
    last_applied_style: Option<TrayRateStyle>,
}

#[cfg(any(not(target_os = "macos"), test))]
impl TrayBadgeIconState {
    pub(super) fn new(base: Option<TrayIconBase>) -> Self {
        Self {
            base,
            style: TrayRateStyle::default(),
            last_applied_style: None,
        }
    }

    pub(super) fn set_base(&mut self, base: TrayIconBase) -> Option<(Vec<u8>, u32, u32)> {
        self.base = Some(base);
        self.last_applied_style = Some(self.style);
        self.base
            .as_ref()
            .map(|icon| render_badged_rgba(icon, self.style))
    }

    pub(super) fn set_style(&mut self, style: TrayRateStyle) -> Option<(Vec<u8>, u32, u32)> {
        self.style = style;
        if self.last_applied_style == Some(style) {
            return None;
        }
        let icon = self.base.as_ref()?;
        self.last_applied_style = Some(style);
        Some(render_badged_rgba(icon, style))
    }
    #[cfg(not(target_os = "macos"))]
    pub(super) fn invalidate_applied_style(&mut self) {
        self.last_applied_style = None;
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn apply_style(app: &AppHandle, style: TrayRateStyle) -> bool {
    let Some(menu) = app.try_state::<TrayMenuItems>() else {
        return false;
    };
    let rendered = menu
        .icon_badge
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .set_style(style);
    let Some((rgba, width, height)) = rendered else {
        return true;
    };
    let Some(tray) = app.tray_by_id("main-tray") else {
        menu.icon_badge
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .invalidate_applied_style();
        return false;
    };
    if tray
        .set_icon(Some(Image::new_owned(rgba, width, height)))
        .is_ok()
    {
        true
    } else {
        menu.icon_badge
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .invalidate_applied_style();
        false
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn apply_theme_icon(app: &AppHandle, icon_bytes: &[u8]) -> Result<(), String> {
    let decoded = Image::from_bytes(icon_bytes).map_err(|error| error.to_string())?;
    let Some(base) =
        TrayIconBase::from_rgba(decoded.rgba().to_vec(), decoded.width(), decoded.height())
    else {
        return Err("invalid tray icon dimensions".to_string());
    };
    let rendered = if let Some(menu) = app.try_state::<TrayMenuItems>() {
        menu.icon_badge
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .set_base(base)
    } else {
        Some((base.rgba, base.width, base.height))
    };
    if let Some((rgba, width, height)) = rendered {
        if let Some(tray) = app.tray_by_id("main-tray") {
            let _ = tray.set_icon(Some(Image::new_owned(rgba, width, height)));
        }
    }
    Ok(())
}

/// Composite the Scheme B v2 white-halo dot (or bullseye double-ring in
/// Combined mode) onto a copy of `base` using 4×4 stratified supersampling.
#[cfg(any(not(target_os = "macos"), test, feature = "acceptance-test-utils"))]
pub fn render_badged_rgba(base: &TrayIconBase, style: TrayRateStyle) -> (Vec<u8>, u32, u32) {
    let visual = resolve_badge_visual(style);
    let mut out = base.rgba.clone();
    if !visual.visible {
        return (out, base.width, base.height);
    }

    let w = f64::from(base.width);
    let h = f64::from(base.height);
    let scale = w.min(h) / BADGE_REFERENCE_ICON_PT;

    let dot_r = if visual.combined {
        BADGE_COMBINED_DOT_RADIUS * scale
    } else {
        BADGE_SINGLE_DOT_RADIUS * scale
    };
    let halo_r = dot_r + BADGE_HALO_BORDER * scale;
    let core_r = BADGE_COMBINED_CORE_RADIUS * scale;

    // Match the macOS bottom-right anchor while clamping inside the square
    // icon bounds so the outer white halo is never clipped on Windows/Linux.
    let cx = (w - BADGE_CENTER_INSET_X * scale)
        .min(w - halo_r - 0.5)
        .max(halo_r + 0.5);
    let cy = (h - BADGE_CENTER_INSET_Y * scale)
        .min(h - halo_r - 0.5)
        .max(halo_r + 0.5);

    let dot_r2 = dot_r * dot_r;
    let halo_r2 = halo_r * halo_r;
    let core_r2 = core_r * core_r;

    let fill_r = f64::from((visual.color_hex >> 16) & 0xFF) / 255.0;
    let fill_g = f64::from((visual.color_hex >> 8) & 0xFF) / 255.0;
    let fill_b = f64::from(visual.color_hex & 0xFF) / 255.0;
    let halo_alpha = 0.96_f64;

    let min_x = (cx - halo_r - 1.0).floor().max(0.0) as u32;
    let max_x = (cx + halo_r + 1.0).ceil().min(w - 1.0) as u32;
    let min_y = (cy - halo_r - 1.0).floor().max(0.0) as u32;
    let max_y = (cy + halo_r + 1.0).ceil().min(h - 1.0) as u32;

    const SAMPLES: usize = 4;
    const INV_TOTAL: f64 = 1.0 / (SAMPLES * SAMPLES) as f64;

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let mut sum_pr = 0.0_f64;
            let mut sum_pg = 0.0_f64;
            let mut sum_pb = 0.0_f64;
            let mut sum_a = 0.0_f64;

            for sy in 0..SAMPLES {
                let y = f64::from(py) + (sy as f64 + 0.5) / SAMPLES as f64;
                let dy = y - cy;
                let dy2 = dy * dy;
                for sx in 0..SAMPLES {
                    let x = f64::from(px) + (sx as f64 + 0.5) / SAMPLES as f64;
                    let dx = x - cx;
                    let d2 = dx * dx + dy2;
                    if d2 > halo_r2 {
                        continue;
                    }
                    if visual.combined && d2 <= core_r2 {
                        sum_pr += halo_alpha;
                        sum_pg += halo_alpha;
                        sum_pb += halo_alpha;
                        sum_a += halo_alpha;
                    } else if d2 <= dot_r2 {
                        sum_pr += fill_r;
                        sum_pg += fill_g;
                        sum_pb += fill_b;
                        sum_a += 1.0;
                    } else {
                        sum_pr += halo_alpha;
                        sum_pg += halo_alpha;
                        sum_pb += halo_alpha;
                        sum_a += halo_alpha;
                    }
                }
            }

            if sum_a <= 0.0 {
                continue;
            }

            let src_pr = sum_pr * INV_TOTAL;
            let src_pg = sum_pg * INV_TOTAL;
            let src_pb = sum_pb * INV_TOTAL;
            let src_a = (sum_a * INV_TOTAL).clamp(0.0, 1.0);

            let idx = ((py as usize) * (base.width as usize) + (px as usize)) * 4;
            let dst_a = f64::from(out[idx + 3]) / 255.0;
            let dst_pr = (f64::from(out[idx]) / 255.0) * dst_a;
            let dst_pg = (f64::from(out[idx + 1]) / 255.0) * dst_a;
            let dst_pb = (f64::from(out[idx + 2]) / 255.0) * dst_a;

            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a <= 1e-6 {
                out[idx..idx + 4].fill(0);
            } else {
                let out_pr = src_pr + dst_pr * (1.0 - src_a);
                let out_pg = src_pg + dst_pg * (1.0 - src_a);
                let out_pb = src_pb + dst_pb * (1.0 - src_a);
                out[idx] = ((out_pr / out_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                out[idx + 1] = ((out_pg / out_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                out[idx + 2] = ((out_pb / out_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                out[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }

    (out, base.width, base.height)
}

#[cfg(target_os = "macos")]
pub(super) fn bounded_tray_image(icon: &tauri::image::Image<'_>) -> tauri::image::Image<'static> {
    let (w, h) = (icon.width(), icon.height());
    if w.max(h) <= MAX_BADGED_TRAY_ICON_DIM {
        return tauri::image::Image::new_owned(icon.rgba().to_vec(), w, h);
    }
    let small = downsample_box(icon.rgba(), w, h, MAX_BADGED_TRAY_ICON_DIM);
    tauri::image::Image::new_owned(small.rgba, small.width, small.height)
}

fn downsample_box(src: &[u8], src_w: u32, src_h: u32, max_dim: u32) -> TrayIconBase {
    let (dst_w, dst_h) = if src_w >= src_h {
        let h = ((u64::from(src_h) * u64::from(max_dim) + u64::from(src_w) / 2) / u64::from(src_w))
            .max(1) as u32;
        (max_dim, h)
    } else {
        let w = ((u64::from(src_w) * u64::from(max_dim) + u64::from(src_h) / 2) / u64::from(src_h))
            .max(1) as u32;
        (w, max_dim)
    };

    let mut dst = vec![0_u8; (dst_w as usize) * (dst_h as usize) * 4];
    for dy in 0..dst_h {
        let y0 = (u64::from(dy) * u64::from(src_h) / u64::from(dst_h)) as u32;
        let y1 = ((u64::from(dy + 1) * u64::from(src_h) + u64::from(dst_h) - 1) / u64::from(dst_h))
            .min(u64::from(src_h))
            .max(u64::from(y0 + 1)) as u32;
        for dx in 0..dst_w {
            let x0 = (u64::from(dx) * u64::from(src_w) / u64::from(dst_w)) as u32;
            let x1 = ((u64::from(dx + 1) * u64::from(src_w) + u64::from(dst_w) - 1)
                / u64::from(dst_w))
            .min(u64::from(src_w))
            .max(u64::from(x0 + 1)) as u32;

            let mut sum_pr = 0.0_f64;
            let mut sum_pg = 0.0_f64;
            let mut sum_pb = 0.0_f64;
            let mut sum_a = 0.0_f64;
            let mut count = 0_u32;

            for sy in y0..y1 {
                for sx in x0..x1 {
                    let idx = ((sy as usize) * (src_w as usize) + (sx as usize)) * 4;
                    let a = f64::from(src[idx + 3]) / 255.0;
                    sum_pr += (f64::from(src[idx]) / 255.0) * a;
                    sum_pg += (f64::from(src[idx + 1]) / 255.0) * a;
                    sum_pb += (f64::from(src[idx + 2]) / 255.0) * a;
                    sum_a += a;
                    count += 1;
                }
            }

            let out_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
            let avg_a = sum_a / f64::from(count);
            if avg_a <= 1e-6 {
                dst[out_idx..out_idx + 4].fill(0);
            } else {
                let avg_pr = sum_pr / f64::from(count);
                let avg_pg = sum_pg / f64::from(count);
                let avg_pb = sum_pb / f64::from(count);
                dst[out_idx] = ((avg_pr / avg_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                dst[out_idx + 1] = ((avg_pg / avg_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                dst[out_idx + 2] = ((avg_pb / avg_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                dst[out_idx + 3] = (avg_a.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }

    TrayIconBase {
        rgba: dst,
        width: dst_w,
        height: dst_h,
    }
}
