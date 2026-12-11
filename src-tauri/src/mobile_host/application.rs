//! Mobile UI composition. No UI-owned child, TUN, scheduler or exit teardown.
//! Native forwarding must be owned by VpnService/PacketTunnelProvider when
//! the complete runtime bridge is available.
#[cfg(target_os = "ios")]
use std::sync::{Arc, Mutex};
use tauri::Manager;

#[cfg(target_os = "ios")]
use crate::lifecycle::OnPhase;

fn initialize_mobile_app(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    // Android/iOS private app container is resolved by the native
    // host. Never inherit HOME, desktop paths or a working directory.
    crate::services::install_mobile_data_dir(app.path().app_data_dir()?)
        .map_err(|error| std::io::Error::other(error.message))?;
    crate::services::file_logger::init();
    if let Err(error) = crate::services::data_dir().and_then(|dir| {
        crate::models::debug::initialize_capture_recovery(&dir.join("capture-recovery.json"))
    }) {
        crate::services::file_logger::line(&error.message);
    }
    #[cfg(target_os = "android")]
    {
        super::android_vpn::register_app_handle(app.handle().clone());
        app.manage(
            super::android_jobs::shared_state()
                .map_err(|error| std::io::Error::other(error.message))?,
        );
    }
    #[cfg(target_os = "ios")]
    {
        let data = Arc::new(Mutex::new(None));
        crate::lifecycle::phases::ConfigPhase { data: data.clone() }
            .run()
            .map_err(|error| std::io::Error::other(error.message))?;
        let startup = data
            .lock()
            .expect("mobile startup lock")
            .take()
            .expect("mobile config phase should provide startup data");
        let state = crate::state::app_state::AppState::with_database(
            startup.db,
            startup.app_config,
            startup.proxy_configs,
            startup.builtin_rule_sets,
            startup.logs,
        );
        crate::application::restore_persisted_runtime_state(&state);
        app.manage(state);
    }
    Ok(())
}

pub(crate) fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_znet_native_io::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init());
    let app = crate::application::commands::register(builder)
        .build(tauri::generate_context!())
        .expect("error while building mobile UI application");
    // Tauri v2 constructs configured WebView windows inside `App::run` BEFORE
    // invoking `.setup(|app| ...)`. On Android the WebView can load the bundled
    // frontend and invoke `app_config_get` on its bridge thread before `.setup`
    // finishes `app.manage(AppState)`. Core plugins (including `PathPlugin` and
    // `tauri_plugin_znet_native_io`) are already initialized by `.build()`, so
    // registering `AppState` and the native host handle here guarantees they
    // exist strictly before any WebView is created, without blocking the UI
    // thread or risking deadlock.
    // UI disappearance does not own service shutdown. Do not launch
    // desktop subscription/probe timers and call them mobile jobs.
    initialize_mobile_app(&app).expect("error while initializing mobile UI application");
    app.run(|app, event| {
        // Only trusted main-window lifecycle events authorize release checks.
        // This owns metadata GETs, never VPN forwarding or installation.
        match &event {
            tauri::RunEvent::Ready => crate::services::plugins::resume_native(app),
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Resumed,
                ..
            } if label == "main" => crate::services::plugins::resume_native(app),
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Suspended,
                ..
            } if label == "main" => crate::services::plugins::suspend_native(app),
            tauri::RunEvent::Exit => crate::services::plugins::shutdown_native(app),
            tauri::RunEvent::ExitRequested { .. } => crate::services::plugins::suspend_native(app),
            _ => {}
        }
        match &event {
            tauri::RunEvent::Ready => crate::services::mobile_release_scheduler::resume(app),
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Resumed,
                ..
            } if label == "main" => crate::services::mobile_release_scheduler::resume(app),
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Suspended,
                ..
            } if label == "main" => crate::services::mobile_release_scheduler::suspend(app),
            tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. } => {
                crate::services::mobile_release_scheduler::suspend(app)
            }
            _ => {}
        }
        match &event {
            tauri::RunEvent::Ready => crate::services::proxy_config::resume_foreground_sync(app),
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Resumed,
                ..
            } if label == "main" => crate::services::proxy_config::resume_foreground_sync(app),
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Suspended,
                ..
            } if label == "main" => crate::services::proxy_config::suspend_foreground_sync(app),
            tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. } => {
                crate::services::proxy_config::suspend_foreground_sync(app)
            }
            _ => {}
        }
    });
}
