//! Main-thread AppKit acceptance harness for the macOS stacked tray rate UI.
//!
//! Run locally on a macOS desktop session with:
//! `cargo test --manifest-path src-tauri/Cargo.toml --locked --features acceptance-test-utils --test macos_tray_rate`

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use gui_lib::macos_tray_acceptance::{
        apply_stacked_rate, apply_stacked_rate_with_bps, clear_stacked_rate, is_tray_target_view,
        render_badged_rgba, set_stacked_rate_style, take_render_counts, RenderCounts,
        TrayCaptureMode, TrayIconBase, TrayRateStyle, TrayRoutingMode,
    };
    use objc2::{define_class, msg_send, rc::Retained, AnyThread, MainThreadOnly};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameVibrantDark,
        NSAppearanceNameVibrantLight, NSApplication, NSApplicationActivationPolicy,
        NSBitmapImageFileType, NSBitmapImageRep, NSCellImagePosition, NSImage, NSStatusBar,
        NSStatusBarButton, NSTextField, NSVariableStatusItemLength, NSView,
    };
    use objc2_core_foundation::{CGPoint, CGRect};
    use objc2_foundation::{
        MainThreadMarker, NSData, NSDate, NSDictionary, NSRunLoop, NSSize, NSString,
    };
    use std::path::Path;

    define_class!(
        #[unsafe(super(NSView))]
        #[thread_kind = MainThreadOnly]
        #[name = "ZNetMockTrayTarget"]
        #[ivars = ()]
        struct MockTrayTarget;
    );

    impl MockTrayTarget {
        fn new(frame: CGRect, mtm: MainThreadMarker) -> Retained<Self> {
            unsafe { msg_send![super(Self::alloc(mtm).set_ivars(())), initWithFrame: frame] }
        }
    }

    fn load_icon(path: &Path) -> Retained<NSImage> {
        let bytes = std::fs::read(path).expect("icon asset should exist");
        let data = NSData::with_bytes(&bytes);
        let image = NSImage::initWithData(NSImage::alloc(), &data).expect("valid PNG icon");
        image.setSize(NSSize::new(18.0, 18.0));
        image
    }

    fn capture_button_png(
        button: &NSStatusBarButton,
        mtm: MainThreadMarker,
        style: Option<TrayRateStyle>,
        dark: bool,
        out_path: &Path,
    ) {
        let appearance_name = unsafe {
            if dark {
                NSAppearanceNameVibrantDark
            } else {
                NSAppearanceNameVibrantLight
            }
        };
        let appearance = NSAppearance::appearanceNamed(appearance_name);
        button.setAppearance(appearance.as_deref());
        if let Some(style) = style {
            set_stacked_rate_style(button, mtm, style);
        }
        let rep = render_button(button);
        let empty = NSDictionary::new();
        let png =
            unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &empty) }
                .expect("PNG encoding");
        std::fs::write(out_path, png.to_vec()).expect("write captured PNG");
    }

    fn render_button(button: &NSStatusBarButton) -> Retained<NSBitmapImageRep> {
        button.layoutSubtreeIfNeeded();
        let bounds = button.bounds();
        let rep = button
            .bitmapImageRepForCachingDisplayInRect(bounds)
            .expect("bitmap rep for status bar button");
        button.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        rep
    }

    fn assert_rendered_icon_to_rate_gap(button: &NSStatusBarButton) {
        let with_rates = render_button(button);
        let labels: Vec<_> = button
            .subviews()
            .iter()
            .filter_map(|view| view.downcast::<NSTextField>().ok())
            .filter(|label| !label.isHidden())
            .collect();
        assert_eq!(labels.len(), 4);
        for label in &labels {
            label.setHidden(true);
        }
        // Keep the icon and badge in the same position while isolating the rate glyphs.
        let icon_and_badge = render_button(button);
        for label in &labels {
            label.setHidden(false);
        }

        let mut columns = 0..with_rates.pixelsWide();
        let rows = 0..with_rates.pixelsHigh();
        let icon_right = columns
            .clone()
            .rev()
            .find(|&x| {
                rows.clone()
                    .any(|y| icon_and_badge.colorAtX_y(x, y).unwrap().alphaComponent() >= 0.1)
            })
            .expect("rendered logo and badge");
        let rates_left = columns
            .find(|&x| {
                rows.clone()
                    .any(|y| with_rates.colorAtX_y(x, y) != icon_and_badge.colorAtX_y(x, y))
            })
            .expect("rendered rate glyphs");
        let pixels_per_point = with_rates.pixelsWide() as f64 / button.bounds().size.width;
        let gap = (rates_left - icon_right - 1) as f64 / pixels_per_point;
        assert!(gap >= 8.0, "rendered logo-to-rate gap is {gap:.1}pt");
        println!("rendered logo-to-rate gap: {gap:.1}pt");
    }

    fn spin_runloop(seconds: f64) {
        let until = NSDate::dateWithTimeIntervalSinceNow(seconds);
        NSRunLoop::mainRunLoop().runUntilDate(&until);
    }

    fn visible_rate_labels(button: &NSStatusBarButton) -> usize {
        let bounds = button.bounds();
        let image = button.cell().unwrap().imageRectForBounds(bounds);
        let icon_right = image.origin.x + image.size.width;
        button
            .subviews()
            .iter()
            .filter_map(|view| view.downcast::<NSTextField>().ok())
            .filter(|label| !label.isHidden())
            .inspect(|label| {
                let frame = label.frame();
                assert!(
                    frame.origin.x >= icon_right + 1.0,
                    "label overlaps logo: {frame:?}, image: {image:?}"
                );
                assert!(
                    frame.origin.x + frame.size.width <= bounds.size.width,
                    "label exceeds button: {frame:?}, bounds: {bounds:?}"
                );
            })
            .count()
    }

    let mtm = MainThreadMarker::new().expect("harness=false runs on macOS main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dark_icon = load_icon(&manifest_dir.join("../static/app-icon.png"));
    let light_theme_icon = load_icon(&manifest_dir.join("../static/app-icon-bg.png"));

    let status_bar = NSStatusBar::systemStatusBar();
    let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
    let button = status_item.button(mtm).expect("NSStatusBarButton");
    button.setImage(Some(&dark_icon));
    button.setImagePosition(NSCellImagePosition::ImageLeft);

    let target = MockTrayTarget::new(button.frame(), mtm);
    button.addSubview(&target);
    spin_runloop(0.25);

    let shot_dir = std::env::var("ZNET_CAPTURE_TRAY_SHOTS")
        .ok()
        .map(std::path::PathBuf::from);
    if let Some(dir) = &shot_dir {
        std::fs::create_dir_all(dir).expect("create shot directory");
    }

    // Baseline: previous single-line title (`↓ 13K/s  ↑ 3.7K/s`).
    button.setTitle(&NSString::from_str("↓ 13K/s  ↑ 3.7K/s"));
    button.layoutSubtreeIfNeeded();
    let old_width = button.bounds().size.width;
    if let Some(dir) = &shot_dir {
        capture_button_png(&button, mtm, None, true, &dir.join("raw_before_dark.png"));
        capture_button_png(&button, mtm, None, false, &dir.join("raw_before_light.png"));
    }
    button.setTitle(&NSString::from_str(""));
    button.layoutSubtreeIfNeeded();
    let icon_only_width = button.bounds().size.width;

    // 1. Rule mode + System Proxy at low B/s (`143 B/s` / `125 B/s` — live regression check).
    let rule_proxy = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::SystemProxy,
    };
    set_stacked_rate_style(&button, mtm, rule_proxy);
    apply_stacked_rate(&status_item, mtm, "143 B/s", "125 B/s");
    spin_runloop(0.15);
    // Count actual AppKit work, not just the diff returned by the presenter.
    take_render_counts();
    for _ in 0..100 {
        apply_stacked_rate(&status_item, mtm, "143 B/s", "125 B/s");
    }
    assert_eq!(take_render_counts(), RenderCounts::default());
    for i in 0..100 {
        let up = if i % 2 == 0 { "144 B/s" } else { "143 B/s" };
        apply_stacked_rate(&status_item, mtm, up, "125 B/s");
    }
    assert_eq!(
        take_render_counts(),
        RenderCounts {
            styled_texts: 100,
            ..Default::default()
        }
    );
    apply_stacked_rate(&status_item, mtm, "143 B/s", "126 B/s");
    assert_eq!(take_render_counts().styled_texts, 1);
    apply_stacked_rate(&status_item, mtm, "143 B/s", "125 B/s");
    let stacked_bounds = button.bounds();
    assert_eq!(status_item.length(), stacked_bounds.size.width);
    assert!(
        stacked_bounds.size.width < old_width,
        "stacked rate width ({}) should save horizontal menu bar space over single-line ({})",
        stacked_bounds.size.width,
        old_width
    );
    assert!(stacked_bounds.size.width > icon_only_width + 48.0);
    assert_eq!(visible_rate_labels(&button), 4);

    // TaoTrayTarget must remain topmost and cover the entire expanded button.
    let subviews = button.subviews();
    let last_view = subviews.lastObject().expect("subview present");
    assert!(is_tray_target_view(&last_view));
    assert_eq!(target.frame().size.width, stacked_bounds.size.width);
    assert_eq!(target.frame().size.height, stacked_bounds.size.height);

    // Hit-test both the icon region (left) and speed text region (right).
    let icon_hit = button.hitTest(CGPoint::new(14.0, stacked_bounds.size.height / 2.0));
    let speed_hit = button.hitTest(CGPoint::new(
        stacked_bounds.size.width - 20.0,
        stacked_bounds.size.height / 2.0,
    ));
    assert!(icon_hit.as_deref().is_some_and(is_tray_target_view));
    assert!(speed_hit.as_deref().is_some_and(is_tray_target_view));

    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            Some(rule_proxy),
            true,
            &dir.join("raw_rule_proxy_dark.png"),
        );
        capture_button_png(
            &button,
            mtm,
            Some(rule_proxy),
            false,
            &dir.join("raw_rule_proxy_light.png"),
        );
    }

    // 2. Rule mode + TUN at medium KB/s (`3.7 KB/s` / `13 KB/s`).
    let rule_tun = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::Tun,
    };
    set_stacked_rate_style(&button, mtm, rule_tun);
    apply_stacked_rate(&status_item, mtm, "3.7 KB/s", "13 KB/s");
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    assert_eq!(visible_rate_labels(&button), 4);
    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            Some(rule_tun),
            true,
            &dir.join("raw_rule_tun_dark.png"),
        );
        capture_button_png(
            &button,
            mtm,
            Some(rule_tun),
            false,
            &dir.join("raw_rule_tun_light.png"),
        );
    }

    // 3. Rule mode + Combined (System Proxy + TUN) — Bold.
    let rule_combined = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::Combined,
    };
    set_stacked_rate_style(&button, mtm, rule_combined);
    apply_stacked_rate(&status_item, mtm, "12.6 MB/s", "18.9 MB/s");
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            Some(rule_combined),
            true,
            &dir.join("raw_rule_combined_dark.png"),
        );
        capture_button_png(
            &button,
            mtm,
            Some(rule_combined),
            false,
            &dir.join("raw_rule_combined_light.png"),
        );
    }

    // 4. Global mode + Combined — Violet Bold.
    let global_combined = TrayRateStyle {
        routing: Some(TrayRoutingMode::Global),
        capture: TrayCaptureMode::Combined,
    };
    set_stacked_rate_style(&button, mtm, global_combined);
    apply_stacked_rate(&status_item, mtm, "2.3 MB/s", "5.7 MB/s");
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            Some(global_combined),
            true,
            &dir.join("raw_global_combined_dark.png"),
        );
        capture_button_png(
            &button,
            mtm,
            Some(global_combined),
            false,
            &dir.join("raw_global_combined_light.png"),
        );
    }

    // 5. Direct mode + System Proxy — Emerald Medium.
    let direct_proxy = TrayRateStyle {
        routing: Some(TrayRoutingMode::Direct),
        capture: TrayCaptureMode::SystemProxy,
    };
    set_stacked_rate_style(&button, mtm, direct_proxy);
    apply_stacked_rate(&status_item, mtm, "512 B/s", "740 B/s");
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            Some(direct_proxy),
            true,
            &dir.join("raw_direct_proxy_dark.png"),
        );
        capture_button_png(
            &button,
            mtm,
            Some(direct_proxy),
            false,
            &dir.join("raw_direct_proxy_light.png"),
        );
    }

    // 6. Standby — Regular muted neutral.
    let standby = TrayRateStyle {
        routing: Some(TrayRoutingMode::Rule),
        capture: TrayCaptureMode::Standby,
    };
    set_stacked_rate_style(&button, mtm, standby);
    apply_stacked_rate(&status_item, mtm, "0 B/s", "0 B/s");
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            Some(standby),
            true,
            &dir.join("raw_standby_dark.png"),
        );
        capture_button_png(
            &button,
            mtm,
            Some(standby),
            false,
            &dir.join("raw_standby_light.png"),
        );
    }

    // 7. Peak speed in Combined (Bold) + active directional arrow pulse must fit
    // with zero jitter, zero clipping, and TaoTrayTarget still topmost.
    set_stacked_rate_style(&button, mtm, rule_combined);
    take_render_counts();
    apply_stacked_rate_with_bps(
        &status_item,
        mtm,
        "99.9 MB/s",
        "12.5 GB/s",
        99_900_000,
        12_500_000_000,
    );
    let first = take_render_counts();
    assert_eq!(first.styled_texts, 2);
    // Respect Reduce Motion; if enabled neither arrow should start.
    let reduced =
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    assert_eq!(first.pulses, if reduced { 0 } else { 2 });
    apply_stacked_rate_with_bps(
        &status_item,
        mtm,
        "99.9 MB/s",
        "12.5 GB/s",
        99_900_000,
        12_500_000_000,
    );
    assert_eq!(take_render_counts(), RenderCounts::default());
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    assert!(button
        .subviews()
        .lastObject()
        .as_deref()
        .is_some_and(is_tray_target_view));
    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            Some(rule_combined),
            true,
            &dir.join("raw_peak_dark.png"),
        );
        capture_button_png(
            &button,
            mtm,
            Some(rule_combined),
            false,
            &dir.join("raw_peak_light.png"),
        );
    }

    // 8. Simulate theme.svelte.ts swapping the tray icon while speed is visible.
    button.setImage(Some(&light_theme_icon));
    button.setImagePosition(NSCellImagePosition::ImageLeft);
    target.setFrame(button.frame());
    apply_stacked_rate(&status_item, mtm, "3.68 KB/s", "13.00 KB/s");
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    assert_eq!(visible_rate_labels(&button), 4);

    for (dark, icon, appearance_name) in [
        (false, &light_theme_icon, unsafe {
            NSAppearanceNameVibrantLight
        }),
        (true, &dark_icon, unsafe { NSAppearanceNameVibrantDark }),
    ] {
        button.setImage(Some(icon));
        let appearance = NSAppearance::appearanceNamed(appearance_name);
        button.setAppearance(appearance.as_deref());
        set_stacked_rate_style(&button, mtm, rule_proxy);
        apply_stacked_rate(&status_item, mtm, "23 B/s", "182 KB/s");
        spin_runloop(0.25);
        if let Some(dir) = &shot_dir {
            let name = if dark {
                "raw_logo_gap_dark.png"
            } else {
                "raw_logo_gap_light.png"
            };
            capture_button_png(&button, mtm, None, dark, &dir.join(name));
        }
        assert_rendered_icon_to_rate_gap(&button);
    }
    button.setImage(Some(&light_theme_icon));

    // A rate update restores the reserved slot even if its length was changed.
    status_item.setLength(icon_only_width + 20.0);
    spin_runloop(0.15);
    take_render_counts();
    apply_stacked_rate(&status_item, mtm, "0 B/s", "1.1 KB/s");
    assert_eq!(take_render_counts().layout_measures, 1);
    assert_eq!(status_item.length(), stacked_bounds.size.width);
    assert_eq!(button.bounds().size.width, stacked_bounds.size.width);
    assert_eq!(visible_rate_labels(&button), 4);
    if let Some(dir) = &shot_dir {
        capture_button_png(
            &button,
            mtm,
            None,
            false,
            &dir.join("raw_zero_upload_light.png"),
        );
    }

    // 9. Clear rates -> must collapse cleanly back to icon-only width.
    button.setImage(Some(&dark_icon));
    button.setImagePosition(NSCellImagePosition::ImageLeft);
    clear_stacked_rate(&status_item, mtm);
    spin_runloop(0.15);
    let cleared_bounds = button.bounds();
    assert_eq!(status_item.length(), NSVariableStatusItemLength);
    assert_eq!(cleared_bounds.size.width, icon_only_width);
    assert_eq!(target.frame().size.width, icon_only_width);
    if let Some(dir) = &shot_dir {
        capture_button_png(&button, mtm, None, true, &dir.join("raw_cleared_dark.png"));
        capture_button_png(
            &button,
            mtm,
            None,
            false,
            &dir.join("raw_cleared_light.png"),
        );

        // Also export the real Rust-composited 64x64 Windows/Linux badged tray icons
        // so cross-platform previews show exact native RGBA output.
        for (variant, icon_path) in [
            ("dark", manifest_dir.join("../static/app-icon.png")),
            ("light", manifest_dir.join("../static/app-icon-bg.png")),
        ] {
            let png_bytes = std::fs::read(&icon_path).expect("base icon PNG");
            let decoded = tauri::image::Image::from_bytes(&png_bytes).expect("decode base PNG");
            let base =
                TrayIconBase::from_rgba(decoded.rgba().to_vec(), decoded.width(), decoded.height())
                    .expect("valid base icon");
            let global_single = TrayRateStyle {
                routing: Some(TrayRoutingMode::Global),
                capture: TrayCaptureMode::SystemProxy,
            };
            for (tag, style) in [
                ("rule_single", rule_proxy),
                ("rule_combined", rule_combined),
                ("global_single", global_single),
                ("global_combined", global_combined),
                ("direct_single", direct_proxy),
                ("standby", standby),
            ] {
                let (rgba, w, h) = render_badged_rgba(&base, style);
                let out_path = dir.join(format!("badge_rgba_{variant}_{tag}.rgba"));
                std::fs::write(&out_path, &rgba).expect("write raw RGBA badge icon");
                assert_eq!((w, h), (64, 64));
            }
        }
    }

    status_bar.removeStatusItem(&status_item);
    println!(
        "macos_tray_rate acceptance passed: old_width={:.1}pt -> stacked_width={:.1}pt (icon_only={:.1}pt)",
        old_width, stacked_bounds.size.width, icon_only_width
    );
}
