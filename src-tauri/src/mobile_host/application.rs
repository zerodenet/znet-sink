//! Mobile UI composition. No UI-owned child, TUN, scheduler or exit teardown.
//! Native forwarding must be owned by VpnService/PacketTunnelProvider when
//! the complete runtime bridge is available.
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Manager;

fn initialize_mobile_app(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    crate::services::launch_trace::mark("mobile_init_start");
    // Android/iOS private app container is resolved by the native
    // host. Never inherit HOME, desktop paths or a working directory.
    crate::services::install_mobile_data_dir(app.path().app_data_dir()?)
        .map_err(|error| std::io::Error::other(error.message))?;
    #[cfg(target_os = "android")]
    super::android_vpn::register_app_handle(app.handle().clone());

    // Single strict fail-closed load (S2): reads app-config.json and SQLite/rule-sets
    // exactly once and hands the validated snapshot directly to AppState.
    // Non-first-screen maintenance (file logger init, ZRS re-verification, log/debug
    // rotation, job store recovery) runs asynchronously after RunEvent::Ready.
    let dir = crate::services::data_dir().map_err(|error| std::io::Error::other(error.message))?;
    let state = crate::state::app_state::AppState::open_in_dir(&dir)
        .map_err(|error| std::io::Error::other(error.message))?;
    crate::services::launch_trace::mark("strict_load_done");

    crate::application::restore_persisted_probe_observations_only(&state);
    crate::services::launch_trace::mark("probe_history_restored");
    app.manage(state);
    crate::services::launch_trace::mark("state_managed");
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
    let deferred_maintenance_started = AtomicBool::new(false);
    app.run(move |app, event| {
        if matches!(&event, tauri::RunEvent::Ready)
            && !deferred_maintenance_started.swap(true, Ordering::AcqRel)
        {
            let maintenance_app = app.clone();
            tauri::async_runtime::spawn(async move {
                // Yield past the initial WebView bootstrap IPC so first-frame paint
                // and 24/24 latency backfill never contend with background maintenance.
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                if tauri::async_runtime::spawn_blocking(move || {
                    let state = maintenance_app.state::<crate::state::app_state::AppState>();
                    if let Err(error) = maintain_mobile_state(state.inner()) {
                        crate::services::file_logger::line(&format!(
                            "mobile maintenance failed: {}",
                            error.code
                        ));
                    }
                })
                .await
                .is_err()
                {
                    crate::services::file_logger::line("mobile maintenance task failed");
                }
            });
        }
        #[cfg(target_os = "ios")]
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
        // Only trusted main-window lifecycle events authorize release checks.
        // This owns metadata GETs, never VPN forwarding or installation.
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
        match event {
            tauri::RunEvent::Ready => crate::services::proxy_config::resume_foreground_sync(app),
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Resumed,
                ..
            } if label == "main" => {
                crate::services::proxy_config::resume_foreground_sync(app);
            }
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Suspended,
                ..
            } if label == "main" => crate::services::proxy_config::suspend_foreground_sync(app),
            tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. } => {
                crate::services::proxy_config::suspend_foreground_sync(app);
            }
            _ => {}
        }
    });
}

/// Non-first-screen work runs after state is managed and the WebView can paint.
fn maintain_mobile_state(
    state: &crate::state::app_state::AppState,
) -> crate::errors::AppResult<()> {
    crate::services::file_logger::init();
    crate::models::debug::initialize_capture_recovery(
        &state.db().data_dir().join("capture-recovery.json"),
    )?;
    crate::application::restore_deferred_runtime_jobs(state)?;
    let catalog = crate::services::builtin_rules::install_embedded_catalog(state.db())?;
    *state
        .builtin_rule_sets()
        .write()
        .map_err(|_| crate::errors::AppError::internal("builtin rule catalog lock poisoned"))? =
        catalog;
    let app = state.get_app_config()?;
    crate::services::log_store::rotate(app.logs.max_entries)?;
    crate::services::debug_store::rotate()?;
    Ok(())
}
