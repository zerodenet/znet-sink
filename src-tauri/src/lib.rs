pub use znet_client_core as client_core;
pub mod commands;
pub mod config;
pub mod configuration;
pub mod errors;
pub mod events;
pub mod kernel;
pub(crate) mod license_inventory;
pub mod lifecycle;
pub mod models;
pub mod services;
pub mod state;

mod application;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop;
pub mod mobile_host;

#[cfg(all(target_os = "macos", feature = "acceptance-test-utils"))]
#[doc(hidden)]
pub mod macos_tray_acceptance {
    pub use crate::desktop::tray::badge_icon::{render_badged_rgba, TrayIconBase};
    pub use crate::desktop::tray::rate::macos_acceptance::{
        apply_stacked_rate, apply_stacked_rate_with_bps, clear_stacked_rate, is_tray_target_view,
        set_stacked_rate_style, take_render_counts, RenderCounts, TrayCaptureMode, TrayRateStyle,
        TrayRoutingMode,
    };
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    application::run();
}

pub mod runtime_host;

pub mod capture;
