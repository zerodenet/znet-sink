//! Native macOS `NSStatusBarButton` two-line stacked rate presentation.
//!
//! Layout & visual grammar (Scheme B + directional arrow motion):
//! - Keep `button.image` owned by `tray-icon` (`ImageLeft`) so theme-driven
//!   `tray.setIcon(...)` updates continue working without synchronization.
//! - Reserve a fixed `NSStatusItem` length while rates are visible. An invisible
//!   title spacer anchors the native icon beside the rate fields.
//! - Render upload (`↑` + `<up>`, top) and download (`↓` + `<down>`, bottom) as
//!   tightly paired left-aligned `NSTextField` rows beside the logo with crisp
//!   monochrome legibility (Pure Near-Black on light/colorful bars, Pure White
//!   on dark bars, Pure White with subtle contrast shadow on Standby), optically
//!   balanced arrow weights, and a 3-step capture weight hierarchy (`Regular` /
//!   `Medium` / `Bold`).
//! - Overlay a crisp white-halo vivid routing-mode status badge dot (`ZNetStatusBadgeView`)
//!   on the bottom-right corner of the circular logo (`规则` 亮蓝 / `全局` 亮紫 /
//!   `直连` 鲜绿; `联合模式 系统代理+TUN` 青/紫/绿双环内白芯; `待机` 无点),
//!   placed *below* `TaoTrayTarget` so all clicks still hit `TaoTrayTarget`.
//! - Pulse `↑` upward and `↓` downward via Core Animation (`CAKeyframeAnimation`)
//!   strictly on active traffic (`bps > 0`), with values rock-steady, 60ms
//!   bidirectional stagger, and full respect for macOS Reduce Motion.

use std::cell::{Cell, RefCell};

use objc2::{
    define_class, msg_send, rc::Retained, runtime::AnyObject, AnyThread, DefinedClass,
    MainThreadOnly,
};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAttributedStringNSStringDrawing, NSAutoresizingMaskOptions,
    NSBezierPath, NSCellImagePosition, NSColor, NSFont, NSFontAttributeName, NSFontWeightBold,
    NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName,
    NSLineBreakMode, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSShadow,
    NSShadowAttributeName, NSStatusBarButton, NSStatusItem, NSTextAlignment, NSTextField,
    NSTextTab, NSVariableStatusItemLength, NSView, NSWindowOrderingMode, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedString, NSDictionary, NSNumber, NSString,
};
use objc2_quartz_core::{
    CAAnimation, CAAnimationGroup, CACurrentMediaTime, CAKeyframeAnimation, CAMediaTiming,
    CAMediaTimingFunction,
};
use tauri::AppHandle;

use super::super::badge_icon::{
    resolve_badge_visual, BadgeVisual, BADGE_CENTER_INSET_X, BADGE_CENTER_INSET_Y,
    BADGE_COMBINED_CORE_RADIUS, BADGE_COMBINED_DOT_RADIUS, BADGE_HALO_BORDER,
    BADGE_SINGLE_DOT_RADIUS,
};
use super::{
    compute_stacked_layout, StackedRateLayout, TrayCaptureMode, TrayRateStyle,
    RATE_ARROW_TO_VALUE_GAP, RATE_CELL_HORIZONTAL_INSET, RATE_FALLBACK_MARGIN_X,
    RATE_ICON_TO_ARROW_GAP, RATE_ICON_WIDTH, RATE_MIN_ARROW_WIDTH, RATE_MIN_VALUE_WIDTH,
};

const TRAY_ID: &str = "main-tray";
const RATE_FONT_SIZE: f64 = 8.5;
// Margin outside AppKit's measured icon and title content.
const STATUS_ITEM_HORIZONTAL_PADDING: f64 = 16.0;
const ARROW_STANDBY_FONT_SIZE: f64 = 8.5;
const ARROW_SINGLE_FONT_SIZE: f64 = 8.6;
const ARROW_COMBINED_FONT_SIZE: f64 = 8.8;
const UP_ARROW: &str = "↑";
const DOWN_ARROW: &str = "↓";
const VALUE_SLOT_SAMPLE: &str = "88.8 MB/s";
const TRAY_TARGET_CLASS_NAME: &str = "TaoTrayTarget";
const ARROW_BOUNCE_ANIM_KEY: &str = "znet.tray.arrowBounce";
const BIDIRECTIONAL_STAGGER_SECS: f64 = 0.06;
const BADGE_VIEW_SIZE: f64 = 9.0;
const BADGE_POP_ANIM_KEY: &str = "znet.tray.badgePop";

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ZNetStatusBadgeView"]
    #[ivars = Cell<BadgeVisual>]
    struct StatusBadgeView;

    impl StatusBadgeView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: CGRect) {
            let visual = self.ivars().get();
            if !visual.visible {
                return;
            }
            let bounds = self.bounds();
            let cx = bounds.size.width * 0.5;
            let cy = bounds.size.height * 0.5;
            let dot_r = if visual.combined {
                BADGE_COMBINED_DOT_RADIUS
            } else {
                BADGE_SINGLE_DOT_RADIUS
            };
            let halo_r = dot_r + BADGE_HALO_BORDER;

            // Crisp white halo so the status dot pops cleanly over both the dark
            // circular logo rim and any light/dark/colorful desktop wallpaper.
            rgba(0xFF_FF_FF, 0.96).setFill();
            NSBezierPath::bezierPathWithOvalInRect(centered_rect(cx, cy, halo_r)).fill();

            rgb(visual.color_hex).setFill();
            NSBezierPath::bezierPathWithOvalInRect(centered_rect(cx, cy, dot_r)).fill();

            if visual.combined {
                // Inner bright white core forms a bullseye double-ring cue for
                // dual-channel capture (System Proxy + TUN).
                rgba(0xFF_FF_FF, 0.96).setFill();
                NSBezierPath::bezierPathWithOvalInRect(centered_rect(
                    cx,
                    cy,
                    BADGE_COMBINED_CORE_RADIUS,
                ))
                .fill();
            }
        }
    }
);

impl StatusBadgeView {
    fn new(frame: CGRect, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Cell::new(BadgeVisual::default()));
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setMasksToBounds(false);
        }
        view
    }

    fn set_visual(&self, next: BadgeVisual, animate: bool) {
        let prev = self.ivars().get();
        if prev != next {
            self.ivars().set(next);
            self.setHidden(!next.visible);
            self.setNeedsDisplay(true);
            if animate && next.visible && !should_reduce_motion() {
                pop_badge(self);
            } else if !next.visible {
                remove_badge_animation(self);
            }
        }
    }
}

fn centered_rect(cx: f64, cy: f64, radius: f64) -> CGRect {
    CGRect::new(
        CGPoint::new(cx - radius, cy - radius),
        CGSize::new(radius * 2.0, radius * 2.0),
    )
}

struct SpeedOverlay {
    button_ptr: usize,
    badge_view: Retained<StatusBadgeView>,
    up_arrow: Retained<NSTextField>,
    down_arrow: Retained<NSTextField>,
    up_value: Retained<NSTextField>,
    down_value: Retained<NSTextField>,
    value_regular_font: Retained<NSFont>,
    value_medium_font: Retained<NSFont>,
    value_bold_font: Retained<NSFont>,
    arrow_regular_font: Retained<NSFont>,
    arrow_medium_font: Retained<NSFont>,
    arrow_bold_font: Retained<NSFont>,
    spacer_title: Retained<NSAttributedString>,
    arrow_glyph_width: f64,
    value_glyph_width: f64,
    visible: bool,
    arrows_active: (bool, bool),
    last_layout: Option<StackedRateLayout>,
    last_badge_frame: Option<CGRect>,
    last_status_length: Option<f64>,
    last_button_bounds: Option<CGRect>,
    last_button_flipped: Option<bool>,
    last_up: String,
    last_down: String,
    last_style: Option<TrayRateStyle>,
    last_is_dark: Option<bool>,
}

#[cfg(feature = "acceptance-test-utils")]
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RenderCounts {
    pub styled_texts: usize,
    pub pulses: usize,
    pub removals: usize,
    pub layout_measures: usize,
}

#[cfg(feature = "acceptance-test-utils")]
pub fn take_render_counts() -> RenderCounts {
    RENDER_COUNTS.with(|counts| counts.take())
}

thread_local! {
    #[cfg(feature = "acceptance-test-utils")]
    static RENDER_COUNTS: RefCell<RenderCounts> = RefCell::default();
    static SPEED_OVERLAY: RefCell<Option<SpeedOverlay>> = const { RefCell::new(None) };
    static CURRENT_STYLE: Cell<TrayRateStyle> = const { Cell::new(TrayRateStyle {
        routing: None,
        capture: TrayCaptureMode::Standby,
    }) };
}

pub(super) fn update_rate(
    app: &AppHandle,
    up_text: String,
    down_text: String,
    upload_bps: u64,
    download_bps: u64,
) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    let _ = tray.with_inner_tray_icon(move |inner| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(status_item) = inner.ns_status_item() else {
            return;
        };
        apply_stacked_rate_with_bps(
            &status_item,
            mtm,
            &up_text,
            &down_text,
            upload_bps,
            download_bps,
        );
    });
}

pub(super) fn update_style(app: &AppHandle, style: TrayRateStyle) -> bool {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return false;
    };

    tray.with_inner_tray_icon(move |inner| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(status_item) = inner.ns_status_item() else {
            return;
        };
        let Some(button) = status_item.button(mtm) else {
            return;
        };
        set_stacked_rate_style(&button, mtm, style);
    })
    .is_ok()
}

pub(super) fn clear_rate(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

    let _ = tray.with_inner_tray_icon(|inner| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(status_item) = inner.ns_status_item() else {
            return;
        };
        clear_stacked_rate(&status_item, mtm);
    });
}

pub fn set_stacked_rate_style(
    button: &NSStatusBarButton,
    _mtm: MainThreadMarker,
    style: TrayRateStyle,
) {
    CURRENT_STYLE.with(|cell| cell.set(style));
    let button_ptr = std::ptr::from_ref(button) as usize;
    let is_dark = is_dark_appearance(button);
    SPEED_OVERLAY.with(|slot| {
        if let Some(overlay) = slot.borrow_mut().as_mut() {
            if overlay.button_ptr == button_ptr && overlay.visible {
                render_overlay_rows(overlay, style, is_dark, None, false);
            }
        }
    });
}

#[cfg(feature = "acceptance-test-utils")]
pub fn apply_stacked_rate(
    status_item: &NSStatusItem,
    mtm: MainThreadMarker,
    up_text: &str,
    down_text: &str,
) {
    apply_stacked_rate_with_bps(status_item, mtm, up_text, down_text, 0, 0);
}

pub fn apply_stacked_rate_with_bps(
    status_item: &NSStatusItem,
    mtm: MainThreadMarker,
    up_text: &str,
    down_text: &str,
    upload_bps: u64,
    download_bps: u64,
) {
    let Some(button) = status_item.button(mtm) else {
        return;
    };
    let button = &*button;
    let button_ptr = std::ptr::from_ref(button) as usize;
    let style = CURRENT_STYLE.with(Cell::get);
    let is_dark = is_dark_appearance(button);

    SPEED_OVERLAY.with(|slot| {
        let mut slot = slot.borrow_mut();
        let needs_init = slot
            .as_ref()
            .is_none_or(|overlay| overlay.button_ptr != button_ptr);
        if needs_init {
            if let Some(old) = slot.take() {
                remove_arrow_animation(&old.up_arrow);
                remove_arrow_animation(&old.down_arrow);
                old.badge_view.removeFromSuperview();
                old.up_arrow.removeFromSuperview();
                old.down_arrow.removeFromSuperview();
                old.up_value.removeFromSuperview();
                old.down_value.removeFromSuperview();
            }
            *slot = Some(create_overlay(button, button_ptr, mtm));
        }

        let Some(overlay) = slot.as_mut() else {
            return;
        };

        let spacer_missing = button.attributedTitle().length() == 0;
        let becoming_visible = !overlay.visible || spacer_missing;
        if becoming_visible {
            button.setImagePosition(NSCellImagePosition::ImageLeft);
            button.setAttributedTitle(&overlay.spacer_title);
            overlay.up_arrow.setHidden(false);
            overlay.down_arrow.setHidden(false);
            overlay.up_value.setHidden(false);
            overlay.down_value.setHidden(false);
            overlay.visible = true;
            overlay.last_layout = None;
            overlay.last_badge_frame = None;
            overlay.last_status_length = None;
            overlay.last_button_bounds = None;
            overlay.last_button_flipped = None;
        }

        let current_length = status_item.length();
        let current_bounds = button.bounds();
        let flipped = button.isFlipped();
        let needs_layout = becoming_visible
            || overlay.last_layout.is_none()
            || overlay.last_badge_frame.is_none()
            || overlay.last_status_length != Some(current_length)
            || overlay.last_button_bounds != Some(current_bounds)
            || overlay.last_button_flipped != Some(flipped);

        if needs_layout {
            #[cfg(feature = "acceptance-test-utils")]
            RENDER_COUNTS.with_borrow_mut(|counts| counts.layout_measures += 1);

            let content_width = button.cell().map_or_else(
                || {
                    let image_rect = query_image_rect(button, current_bounds);
                    let layout = resolve_layout_from_image(
                        current_bounds.size.height,
                        image_rect,
                        overlay.arrow_glyph_width,
                        overlay.value_glyph_width,
                        flipped,
                    );
                    layout.value_x + layout.value_width
                },
                |cell| cell.cellSize().width,
            );
            let width = (content_width + STATUS_ITEM_HORIZONTAL_PADDING).ceil();
            if status_item.length() != width {
                status_item.setLength(width);
                button.layoutSubtreeIfNeeded();
                sync_tray_target_frame(button);
            }

            let settled_bounds = button.bounds();
            let image_rect = query_image_rect(button, settled_bounds);
            let layout = resolve_layout_from_image(
                settled_bounds.size.height,
                image_rect,
                overlay.arrow_glyph_width,
                overlay.value_glyph_width,
                flipped,
            );
            if overlay.last_layout != Some(layout) {
                overlay.up_arrow.setFrame(CGRect::new(
                    CGPoint::new(layout.arrow_x, layout.up_y),
                    CGSize::new(layout.arrow_width, layout.field_height),
                ));
                overlay.down_arrow.setFrame(CGRect::new(
                    CGPoint::new(layout.arrow_x, layout.down_y),
                    CGSize::new(layout.arrow_width, layout.field_height),
                ));
                overlay.up_value.setFrame(CGRect::new(
                    CGPoint::new(layout.value_x, layout.up_y),
                    CGSize::new(layout.value_width, layout.field_height),
                ));
                overlay.down_value.setFrame(CGRect::new(
                    CGPoint::new(layout.value_x, layout.down_y),
                    CGSize::new(layout.value_width, layout.field_height),
                ));
                overlay.last_layout = Some(layout);
                sync_tray_target_frame(button);
            }

            let badge_frame = resolve_badge_frame_from_image(settled_bounds, image_rect, flipped);
            if overlay.last_badge_frame != Some(badge_frame) {
                overlay.badge_view.setFrame(badge_frame);
                overlay.last_badge_frame = Some(badge_frame);
            }

            overlay.last_status_length = Some(status_item.length());
            overlay.last_button_bounds = Some(button.bounds());
            overlay.last_button_flipped = Some(flipped);
        }

        render_overlay_rows(
            overlay,
            style,
            is_dark,
            Some((up_text, down_text)),
            becoming_visible,
        );

        update_arrow_motion(overlay, flipped, upload_bps, download_bps);
    });
}

pub fn clear_stacked_rate(status_item: &NSStatusItem, mtm: MainThreadMarker) {
    let Some(button) = status_item.button(mtm) else {
        return;
    };
    let button = &*button;
    let button_ptr = std::ptr::from_ref(button) as usize;
    let mut cleared_overlay = false;
    SPEED_OVERLAY.with(|slot| {
        if let Some(overlay) = slot.borrow_mut().as_mut() {
            if overlay.button_ptr == button_ptr && overlay.visible {
                remove_arrow_animation(&overlay.up_arrow);
                remove_arrow_animation(&overlay.down_arrow);
                overlay.badge_view.set_visual(BadgeVisual::default(), false);
                overlay.badge_view.setHidden(true);
                overlay.up_arrow.setHidden(true);
                overlay.down_arrow.setHidden(true);
                overlay.up_value.setHidden(true);
                overlay.down_value.setHidden(true);
                overlay.visible = false;
                overlay.arrows_active = (false, false);
                overlay.last_layout = None;
                overlay.last_badge_frame = None;
                overlay.last_status_length = None;
                overlay.last_button_bounds = None;
                overlay.last_button_flipped = None;
                overlay.last_up.clear();
                overlay.last_down.clear();
                overlay.last_style = None;
                overlay.last_is_dark = None;
                cleared_overlay = true;
            }
        }
    });

    if cleared_overlay || button.attributedTitle().length() > 0 || !button.title().is_empty() {
        let empty = NSAttributedString::new();
        button.setAttributedTitle(&empty);
        button.setTitle(&NSString::from_str(""));
        status_item.setLength(NSVariableStatusItemLength);
        button.layoutSubtreeIfNeeded();
        sync_tray_target_frame(button);
    }
}

fn render_overlay_rows(
    overlay: &mut SpeedOverlay,
    style: TrayRateStyle,
    is_dark: bool,
    rates: Option<(&str, &str)>,
    becoming_visible: bool,
) {
    let restyle = becoming_visible
        || overlay.last_style != Some(style)
        || overlay.last_is_dark != Some(is_dark);
    let (mut up, mut down) = (restyle, restyle);
    if let Some((up_text, down_text)) = rates {
        if overlay.last_up != up_text {
            up_text.clone_into(&mut overlay.last_up);
            up = true;
        }
        if overlay.last_down != down_text {
            down_text.clone_into(&mut overlay.last_down);
            down = true;
        }
    }
    if !up && !down {
        return;
    }

    let (arrow_font, value_font) = match style.capture {
        TrayCaptureMode::Standby => (&overlay.arrow_regular_font, &overlay.value_regular_font),
        TrayCaptureMode::SystemProxy | TrayCaptureMode::Tun => {
            (&overlay.arrow_medium_font, &overlay.value_medium_font)
        }
        TrayCaptureMode::Combined => (&overlay.arrow_bold_font, &overlay.value_bold_font),
    };
    let text_color = resolve_text_color(style, is_dark);
    let standby_shadow =
        (style.capture == TrayCaptureMode::Standby && !is_dark).then(make_standby_white_shadow);

    let update = |label: &NSTextField, text: &str, font: &NSFont| {
        let attr = make_styled_text(text, font, &text_color, standby_shadow.as_deref());
        label.setAttributedStringValue(&attr);
    };
    if restyle {
        let should_pop_badge = overlay.last_style.is_some() && overlay.last_style != Some(style);
        overlay
            .badge_view
            .set_visual(resolve_badge_visual(style), should_pop_badge);
        update(&overlay.up_arrow, UP_ARROW, arrow_font);
        update(&overlay.down_arrow, DOWN_ARROW, arrow_font);
    }
    if up {
        update(&overlay.up_value, &overlay.last_up, value_font);
    }
    if down {
        update(&overlay.down_value, &overlay.last_down, value_font);
    }

    overlay.last_style = Some(style);
    overlay.last_is_dark = Some(is_dark);
}

fn create_overlay(
    button: &NSStatusBarButton,
    button_ptr: usize,
    mtm: MainThreadMarker,
) -> SpeedOverlay {
    let value_regular_font = unsafe {
        NSFont::monospacedDigitSystemFontOfSize_weight(RATE_FONT_SIZE, NSFontWeightRegular)
    };
    let value_medium_font = unsafe {
        NSFont::monospacedDigitSystemFontOfSize_weight(RATE_FONT_SIZE, NSFontWeightMedium)
    };
    let value_bold_font =
        unsafe { NSFont::monospacedDigitSystemFontOfSize_weight(RATE_FONT_SIZE, NSFontWeightBold) };

    // Balance arrow stroke weight optically against tabular digits at 8.5pt.
    let arrow_regular_font =
        unsafe { NSFont::systemFontOfSize_weight(ARROW_STANDBY_FONT_SIZE, NSFontWeightMedium) };
    let arrow_medium_font =
        unsafe { NSFont::systemFontOfSize_weight(ARROW_SINGLE_FONT_SIZE, NSFontWeightSemibold) };
    let arrow_bold_font =
        unsafe { NSFont::systemFontOfSize_weight(ARROW_COMBINED_FONT_SIZE, NSFontWeightBold) };

    // Measure using Bold (heaviest active weight) so switching into combined
    // mode never clips or changes button width.
    let arrow_glyph_width = measure_string_width(UP_ARROW, &arrow_bold_font, RATE_MIN_ARROW_WIDTH);
    let value_glyph_width =
        measure_string_width(VALUE_SLOT_SAMPLE, &value_bold_font, RATE_MIN_VALUE_WIDTH);
    let total_visual_width =
        arrow_glyph_width.ceil() + RATE_ARROW_TO_VALUE_GAP + value_glyph_width.ceil();
    // Reserve the full row independently of AppKit's image-to-title padding.
    let spacer_width =
        (RATE_ICON_TO_ARROW_GAP + total_visual_width + RATE_CELL_HORIZONTAL_INSET * 2.0).ceil();
    let spacer_title = build_spacer_title(spacer_width);

    let badge_view = StatusBadgeView::new(resolve_badge_frame(button), mtm);
    badge_view.setHidden(true);

    let up_arrow = make_arrow_label(&arrow_medium_font, mtm);
    let down_arrow = make_arrow_label(&arrow_medium_font, mtm);
    let up_value = make_value_label(&value_medium_font, mtm);
    let down_value = make_value_label(&value_medium_font, mtm);
    up_arrow.setHidden(true);
    down_arrow.setHidden(true);
    up_value.setHidden(true);
    down_value.setHidden(true);

    if let Some(tray_target) = find_tray_target(button) {
        for subview in [
            &*badge_view as &NSView,
            &*up_arrow as &NSView,
            &*down_arrow as &NSView,
            &*up_value as &NSView,
            &*down_value as &NSView,
        ] {
            button.addSubview_positioned_relativeTo(
                subview,
                NSWindowOrderingMode::Below,
                Some(&tray_target),
            );
        }
        tray_target.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
    } else {
        button.addSubview(&badge_view);
        button.addSubview(&up_arrow);
        button.addSubview(&down_arrow);
        button.addSubview(&up_value);
        button.addSubview(&down_value);
    }

    SpeedOverlay {
        button_ptr,
        badge_view,
        up_arrow,
        down_arrow,
        up_value,
        down_value,
        value_regular_font,
        value_medium_font,
        value_bold_font,
        arrow_regular_font,
        arrow_medium_font,
        arrow_bold_font,
        spacer_title,
        arrow_glyph_width,
        value_glyph_width,
        visible: false,
        arrows_active: (false, false),
        last_layout: None,
        last_badge_frame: None,
        last_status_length: None,
        last_button_bounds: None,
        last_button_flipped: None,
        last_up: String::new(),
        last_down: String::new(),
        last_style: None,
        last_is_dark: None,
    }
}

fn make_value_label(font: &NSFont, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    label.setFont(Some(font));
    label.setAlignment(NSTextAlignment::Left);
    label.setTextColor(Some(&NSColor::labelColor()));
    label.setLineBreakMode(NSLineBreakMode::ByClipping);
    label.setSelectable(false);
    label.setEditable(false);
    label
}

fn make_arrow_label(font: &NSFont, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = make_value_label(font, mtm);
    label.setWantsLayer(true);
    if let Some(layer) = label.layer() {
        layer.setMasksToBounds(false);
    }
    label
}

fn update_arrow_motion(
    overlay: &mut SpeedOverlay,
    flipped: bool,
    upload_bps: u64,
    download_bps: u64,
) {
    if upload_bps == 0 && download_bps == 0 && !overlay.arrows_active.0 && !overlay.arrows_active.1
    {
        return;
    }
    let animate = (upload_bps > 0 || download_bps > 0) && !should_reduce_motion();
    let up = animate && upload_bps > 0;
    let down = animate && download_bps > 0;
    let up_sign = if flipped { -1.0 } else { 1.0 };
    if up {
        let (amplitude, duration) = arrow_pulse_params(upload_bps);
        pulse_arrow(&overlay.up_arrow, up_sign * amplitude, duration, 0.0);
    } else if overlay.arrows_active.0 {
        remove_arrow_animation(&overlay.up_arrow);
    }
    if down {
        let (amplitude, duration) = arrow_pulse_params(download_bps);
        let delay = if up { BIDIRECTIONAL_STAGGER_SECS } else { 0.0 };
        pulse_arrow(&overlay.down_arrow, -up_sign * amplitude, duration, delay);
    } else if overlay.arrows_active.1 {
        remove_arrow_animation(&overlay.down_arrow);
    }
    overlay.arrows_active = (up, down);
}

fn arrow_pulse_params(bytes_per_second: u64) -> (f64, f64) {
    // Logarithmic intensity mapping across 1 B/s .. 100 MB/s:
    // amplitude stays restrained at 1.4..2.0pt, duration 0.30..0.38s.
    let norm = ((bytes_per_second.max(1) as f64).log10() / 8.0).clamp(0.0, 1.0);
    let amplitude = 1.4 + 0.6 * norm;
    let duration = 0.38 - 0.08 * norm;
    (amplitude, duration)
}

fn should_reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

fn pulse_arrow(label: &NSTextField, signed_offset: f64, duration: f64, delay: f64) {
    let Some(layer) = label.layer() else {
        return;
    };
    let key = NSString::from_str(ARROW_BOUNCE_ANIM_KEY);
    // Pulses self-remove within 440ms. A burst must not interrupt one,
    // but a fresh 1Hz sample still pulses even at a constant nonzero rate.
    // SAFETY: only query our own layer key on the AppKit main thread.
    if unsafe { layer.animationForKey(&key) }.is_some() {
        return;
    }
    layer.setMasksToBounds(false);

    let key_path = NSString::from_str("transform.translation.y");
    let anim = CAKeyframeAnimation::animationWithKeyPath(Some(&key_path));

    let v0 = NSNumber::new_f64(0.0);
    let v1 = NSNumber::new_f64(signed_offset);
    let v2 = NSNumber::new_f64(0.0);
    let values: Retained<NSArray<AnyObject>> = unsafe {
        NSArray::from_slice(&[
            &*(&*v0 as *const NSNumber as *const AnyObject),
            &*(&*v1 as *const NSNumber as *const AnyObject),
            &*(&*v2 as *const NSNumber as *const AnyObject),
        ])
    };
    unsafe { anim.setValues(Some(&values)) };

    let t0 = NSNumber::new_f64(0.0);
    let t1 = NSNumber::new_f64(0.35);
    let t2 = NSNumber::new_f64(1.0);
    let key_times = NSArray::from_retained_slice(&[t0, t1, t2]);
    anim.setKeyTimes(Some(&key_times));

    let ease_out = CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);
    let ease_settle = CAMediaTimingFunction::functionWithControlPoints(0.4, 0.0, 0.2, 1.0);
    let timings = NSArray::from_retained_slice(&[ease_out, ease_settle]);
    anim.setTimingFunctions(Some(&timings));

    anim.setDuration(duration);
    if delay > 0.0 {
        anim.setBeginTime(CACurrentMediaTime() + delay);
    }
    anim.setRemovedOnCompletion(true);

    #[cfg(feature = "acceptance-test-utils")]
    RENDER_COUNTS.with_borrow_mut(|counts| counts.pulses += 1);
    layer.addAnimation_forKey(&anim, Some(&key));
}

fn remove_arrow_animation(label: &NSTextField) {
    #[cfg(feature = "acceptance-test-utils")]
    RENDER_COUNTS.with_borrow_mut(|counts| counts.removals += 1);
    if let Some(layer) = label.layer() {
        layer.removeAnimationForKey(&NSString::from_str(ARROW_BOUNCE_ANIM_KEY));
    }
}

fn pop_badge(view: &StatusBadgeView) {
    let Some(layer) = view.layer() else {
        return;
    };
    layer.setMasksToBounds(false);

    let key = NSString::from_str(BADGE_POP_ANIM_KEY);
    layer.removeAnimationForKey(&key);

    let half = BADGE_VIEW_SIZE * 0.5;
    let scales = [0.72_f64, 1.08_f64, 1.0_f64];
    let offsets = [
        half * (1.0 - scales[0]),
        half * (1.0 - scales[1]),
        half * (1.0 - scales[2]),
    ];

    let make_keyframe = |key_path: &str, vals: [f64; 3]| -> Retained<CAKeyframeAnimation> {
        let kp = NSString::from_str(key_path);
        let anim = CAKeyframeAnimation::animationWithKeyPath(Some(&kp));
        let v0 = NSNumber::new_f64(vals[0]);
        let v1 = NSNumber::new_f64(vals[1]);
        let v2 = NSNumber::new_f64(vals[2]);
        let values: Retained<NSArray<AnyObject>> = unsafe {
            NSArray::from_slice(&[
                &*(&*v0 as *const NSNumber as *const AnyObject),
                &*(&*v1 as *const NSNumber as *const AnyObject),
                &*(&*v2 as *const NSNumber as *const AnyObject),
            ])
        };
        unsafe { anim.setValues(Some(&values)) };

        let t0 = NSNumber::new_f64(0.0);
        let t1 = NSNumber::new_f64(0.55);
        let t2 = NSNumber::new_f64(1.0);
        let key_times = NSArray::from_retained_slice(&[t0, t1, t2]);
        anim.setKeyTimes(Some(&key_times));

        let ease_out = CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);
        let ease_settle = CAMediaTimingFunction::functionWithControlPoints(0.4, 0.0, 0.2, 1.0);
        let timings = NSArray::from_retained_slice(&[ease_out, ease_settle]);
        anim.setTimingFunctions(Some(&timings));
        anim.setDuration(0.22);
        anim
    };

    let scale_anim = make_keyframe("transform.scale", scales);
    let tx_anim = make_keyframe("transform.translation.x", offsets);
    let ty_anim = make_keyframe("transform.translation.y", offsets);

    let group = CAAnimationGroup::animation();
    let anims: Retained<NSArray<CAAnimation>> =
        NSArray::from_slice(&[scale_anim.as_ref(), tx_anim.as_ref(), ty_anim.as_ref()]);
    group.setAnimations(Some(&anims));
    group.setDuration(0.22);
    group.setRemovedOnCompletion(true);
    layer.addAnimation_forKey(&group, Some(&key));
}

fn remove_badge_animation(view: &StatusBadgeView) {
    if let Some(layer) = view.layer() {
        layer.removeAnimationForKey(&NSString::from_str(BADGE_POP_ANIM_KEY));
    }
}

fn make_standby_white_shadow() -> Retained<NSShadow> {
    let shadow = NSShadow::new();
    shadow.setShadowColor(Some(&rgba(0x00_00_00, 0.28)));
    shadow.setShadowOffset(CGSize::new(0.0, -0.5));
    shadow.setShadowBlurRadius(1.0);
    shadow
}

fn make_styled_text(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    shadow: Option<&NSShadow>,
) -> Retained<NSAttributedString> {
    #[cfg(feature = "acceptance-test-utils")]
    RENDER_COUNTS.with_borrow_mut(|counts| counts.styled_texts += 1);
    let string = NSString::from_str(text);
    let attrs = unsafe {
        let font_obj: &AnyObject = &*(font as *const NSFont as *const AnyObject);
        let color_obj: &AnyObject = &*(color as *const NSColor as *const AnyObject);
        if let Some(shadow) = shadow {
            let shadow_obj: &AnyObject = &*(shadow as *const NSShadow as *const AnyObject);
            NSDictionary::from_slices(
                &[
                    NSFontAttributeName,
                    NSForegroundColorAttributeName,
                    NSShadowAttributeName,
                ],
                &[font_obj, color_obj, shadow_obj],
            )
        } else {
            NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font_obj, color_obj],
            )
        }
    };
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &string,
            Some(&attrs),
        )
    }
}

fn rgb(hex: u32) -> Retained<NSColor> {
    rgba(hex, 1.0)
}

fn rgba(hex: u32, alpha: f64) -> Retained<NSColor> {
    let r = f64::from((hex >> 16) & 0xFF) / 255.0;
    let g = f64::from((hex >> 8) & 0xFF) / 255.0;
    let b = f64::from(hex & 0xFF) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, alpha)
}

fn is_dark_appearance(button: &NSStatusBarButton) -> bool {
    button
        .effectiveAppearance()
        .name()
        .to_string()
        .contains("Dark")
}

/// Scheme B monochrome text: crisp Pure Near-Black on light/colorful bars and
/// Pure White on dark bars; Standby uses Pure White cleanly without badge.
fn resolve_text_color(style: TrayRateStyle, is_dark: bool) -> Retained<NSColor> {
    if style.capture == TrayCaptureMode::Standby || is_dark {
        NSColor::whiteColor()
    } else {
        rgb(0x0B_0F_17)
    }
}

fn measure_string_width(sample: &str, font: &NSFont, min_width: f64) -> f64 {
    let text = NSString::from_str(sample);
    let attrs = unsafe {
        let font_obj: &AnyObject = &*(font as *const NSFont as *const AnyObject);
        NSDictionary::from_slices(&[NSFontAttributeName], &[font_obj])
    };
    let attributed = unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &text,
            Some(&attrs),
        )
    };
    attributed.size().width.max(min_width)
}

fn build_spacer_title(slot_width: f64) -> Retained<NSAttributedString> {
    let paragraph = NSMutableParagraphStyle::new();
    let empty_options = NSDictionary::new();
    let tab = unsafe {
        NSTextTab::initWithTextAlignment_location_options(
            NSTextTab::alloc(),
            NSTextAlignment::Right,
            slot_width,
            &empty_options,
        )
    };
    let tab_stops = NSArray::from_retained_slice(&[tab]);
    paragraph.setTabStops(Some(&tab_stops));

    let tiny_font = NSFont::systemFontOfSize(1.0);
    let clear = NSColor::clearColor();
    let attrs = unsafe {
        let para_obj: &AnyObject =
            &*(&*paragraph as *const NSMutableParagraphStyle as *const AnyObject);
        let color_obj: &AnyObject = &*(&*clear as *const NSColor as *const AnyObject);
        let font_obj: &AnyObject = &*(&*tiny_font as *const NSFont as *const AnyObject);
        NSDictionary::from_slices(
            &[
                NSParagraphStyleAttributeName,
                NSForegroundColorAttributeName,
                NSFontAttributeName,
            ],
            &[para_obj, color_obj, font_obj],
        )
    };
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str("\t "),
            Some(&attrs),
        )
    }
}

fn query_image_rect(button: &NSStatusBarButton, bounds: CGRect) -> Option<CGRect> {
    button
        .image()
        .and_then(|_| button.cell())
        .map(|cell| cell.imageRectForBounds(bounds))
        .filter(|rect| rect.size.width > 0.0)
}

fn fallback_image_rect(bounds: CGRect) -> CGRect {
    CGRect::new(
        CGPoint::new(
            RATE_FALLBACK_MARGIN_X,
            ((bounds.size.height - RATE_ICON_WIDTH) * 0.5).max(0.0),
        ),
        CGSize::new(RATE_ICON_WIDTH, RATE_ICON_WIDTH),
    )
}

fn resolve_badge_frame(button: &NSStatusBarButton) -> CGRect {
    let bounds = button.bounds();
    let image_rect = query_image_rect(button, bounds);
    resolve_badge_frame_from_image(bounds, image_rect, button.isFlipped())
}

fn resolve_badge_frame_from_image(
    bounds: CGRect,
    image_rect: Option<CGRect>,
    flipped: bool,
) -> CGRect {
    let img = image_rect
        .filter(|rect| rect.size.height > 0.0)
        .unwrap_or_else(|| fallback_image_rect(bounds));
    let cx = img.origin.x + img.size.width - BADGE_CENTER_INSET_X;
    let cy = if flipped {
        img.origin.y + img.size.height - BADGE_CENTER_INSET_Y
    } else {
        img.origin.y + BADGE_CENTER_INSET_Y
    };
    let half = BADGE_VIEW_SIZE * 0.5;
    CGRect::new(
        CGPoint::new(cx - half, cy - half),
        CGSize::new(BADGE_VIEW_SIZE, BADGE_VIEW_SIZE),
    )
}

fn resolve_layout_from_image(
    bounds_height: f64,
    image_rect: Option<CGRect>,
    arrow_glyph_width: f64,
    value_glyph_width: f64,
    flipped: bool,
) -> StackedRateLayout {
    let image_right = image_rect
        // AppKit draws the image inside the padded button while the rate
        // views start at the button's outer edge.
        .map(|rect| rect.origin.x + rect.size.width + STATUS_ITEM_HORIZONTAL_PADDING * 0.5);

    compute_stacked_layout(
        bounds_height,
        image_right,
        arrow_glyph_width,
        value_glyph_width,
        flipped,
    )
}

pub fn is_tray_target_view(view: &NSView) -> bool {
    match view.class().name().to_str() {
        Ok(TRAY_TARGET_CLASS_NAME) => true,
        #[cfg(any(test, feature = "acceptance-test-utils"))]
        Ok("ZNetMockTrayTarget") => true,
        _ => false,
    }
}

fn find_tray_target(button: &NSStatusBarButton) -> Option<Retained<NSView>> {
    let subviews = button.subviews();
    for view in subviews {
        if is_tray_target_view(&view) {
            return Some(view);
        }
    }
    None
}

fn sync_tray_target_frame(button: &NSStatusBarButton) {
    if let Some(tray_target) = find_tray_target(button) {
        tray_target.setFrame(button.bounds());
    }
}
