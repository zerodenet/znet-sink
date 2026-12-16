//! Application composition and service lifecycle, separate from platform UI.

pub(crate) mod commands;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod shutdown;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::lifecycle::{self, phases};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::services::{core_process, network_probe, system_proxy_guard};
use crate::state::app_state::AppState;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::Manager;

#[cfg(all(
    test,
    feature = "tool-node-probe",
    any(feature = "tool-dns", feature = "tool-route")
))]
mod runtime_persistence_tests;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn admitted_auto_start(
    state: &AppState,
) -> crate::errors::AppResult<Option<crate::models::app_config::AppStartupConfig>> {
    if !state.get_app_config()?.startup.auto_start {
        return Ok(None);
    }
    // Check the durable reservation too, before setting desired_running or
    // preparing bootstrap. Spawn still checks admission for races/restarts.
    let (app, _) = crate::configuration::runtime_apply::admitted_runtime(state)?;
    Ok(app.startup.auto_start.then_some(app.startup))
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn run() {
    // File logger + panic hook — first thing, so every later phase (and any
    // crash) lands in <data_dir>/logs/gui.log.jsonl.
    crate::services::file_logger::init();

    // ── Phase 1–2: Guard + Config (runs before Tauri builder) ──
    let (mut lifecycle, startup_data) = phases::build_builtin();
    lifecycle.startup().expect("lifecycle startup failed");

    let data = startup_data
        .lock()
        .expect("startup data lock")
        .take()
        .expect("startup data should be populated by Config phase");

    // ── Phase 3: State — construct AppState from loaded data ──
    crate::services::file_logger::line("lifecycle: entering phase state");
    let app_state = AppState::with_database(
        data.db,
        data.capabilities,
        data.app_config,
        data.proxy_configs,
        data.builtin_rule_sets,
        data.logs,
    );
    restore_persisted_runtime_state(&app_state);
    crate::services::file_logger::line("lifecycle:   → app_state");

    // 0 = running, 1 = graceful cleanup in progress, 2 = cleanup complete.
    // The lifecycle fallback reads the same state after the event loop exits.
    let shutdown_stage = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));

    // Mark shutdown before lifecycle teardown so background watchdogs cannot
    // restart the managed child. Normal cleanup runs in the Tauri exit event;
    // on an abrupt GUI death the inherited lifetime pipe closes in the OS.
    let shutdown_coord = lifecycle.shutdown_coordinator_mut();
    let shutdown_flag = app_state.shutting_down_handle();
    let capabilities = app_state.capabilities().clone();
    let plugin_executor = app_state.plugins().executor_shutdown_handle();
    shutdown_coord.register(
        lifecycle::Phase::Runtime,
        "mark_shutting_down",
        Box::new(move || {
            #[cfg(target_os = "macos")]
            crate::services::macos_privilege::begin_shutdown();
            shutdown_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            let remaining = plugin_executor.close(std::time::Duration::ZERO);
            if !remaining.drained {
                eprintln!(
                    "[ZNet] plugin execution draining: {} active",
                    remaining.running
                );
            }
            capabilities.shutdown();
            eprintln!("[ZNet] shutdown: marking shutdown (watchdog will stop restarting)");
        }),
    );
    shutdown_coord.register(
        lifecycle::Phase::Guard,
        "system_proxy_cleanup",
        Box::new({
            let stage = shutdown_stage.clone();
            let cleanup = app_state
                .get_app_config()
                .map(|config| config.system_proxy.cleanup_proxy_on_exit)
                .unwrap_or(true);
            move || {
                if cleanup && stage.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                    // Normal quit already used the latest preference and made
                    // one cleanup attempt. Never replay a failed attempt
                    // (and its authorization prompt) after event-loop teardown.
                    if let Err(error) = system_proxy_guard::disable_with_guard() {
                        crate::services::file_logger::line(&format!(
                            "shutdown: system proxy cleanup failed: {}",
                            error.message
                        ));
                    }
                }
            }
        }),
    );

    crate::services::file_logger::line("runtime: entering register/runtime phase");
    // ── Phase 4–5: Register + Runtime (inside Tauri builder) ──
    let builder = tauri::Builder::default()
        // A second GUI lifetime owns a different private control socket but
        // shares the system-proxy guard. Reject it before setup so its status
        // polling cannot restore (disable) capture owned by the first GUI.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .manage(app_state)
        .plugin(tauri_plugin_znet_native_io::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build());
    // ── Phase 4: Register commands ──
    let app = commands::register(builder)
        // ── Phase 5: Runtime — tray, kernel lifecycle, window ──
        .setup(|app| {
            // Single-instance admission is complete; a concurrent second launch
            // must never clear the first client's active proxy marker.
            system_proxy_guard::cleanup_on_startup();
            crate::services::file_logger::line("runtime: setup begin");
            if let Err(error) = crate::services::data_dir().and_then(|dir| {
                crate::models::debug::initialize_capture_recovery(
                    &dir.join("capture-recovery.json"),
                )
            }) {
                crate::services::file_logger::line(&error.message);
            }
            #[cfg(target_os = "macos")]
            crate::services::plugins::notification::install_foreground_delegate();
            let ipc_observer =
                std::sync::Arc::new(crate::services::ipc_observability::IpcLogObserver::default());
            let observer_app = app.handle().clone();
            let installed = crate::models::debug::install_debug_frame_observer(
                std::sync::Arc::new(move |frame| {
                    let state = observer_app.state::<AppState>();
                    ipc_observer.observe(state.inner(), frame);
                }),
            );
            if !installed {
                crate::services::file_logger::line(
                    "runtime: IPC debug frame observer was already installed",
                );
            }
            if let Err(error) = network_probe::start_host_network_monitor(app.handle()) {
                crate::services::file_logger::line(&format!(
                    "runtime: host network monitor unavailable: {}",
                    error.message
                ));
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let plugin_app = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let state = plugin_app.state::<AppState>();
                    state
                        .plugins()
                        .start_enabled_with_app(state.capabilities(), Some(plugin_app.clone()));
                });
            }
            // A GUI lifetime owns exactly one kernel child. Never probe or
            // adopt a process from an earlier GUI lifetime; the private IPC
            // endpoint and inherited stdin pipe form the ownership contract.
            {
                let app_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let state = app_handle.state::<AppState>();
                    let _operation = state.proxy_config_operation().lock().await;
                    let startup_app = app_handle.clone();
                    let admission = tauri::async_runtime::spawn_blocking(move || {
                        crate::capture::dns::cleanup_orphans_on_startup();
                        admitted_auto_start(&startup_app.state::<AppState>())
                    })
                    .await;
                    let startup_config = match admission {
                        Ok(Ok(Some(config))) => config,
                        Ok(Ok(None)) => {
                            crate::services::file_logger::line(
                                "auto_start disabled, not starting kernel",
                            );
                            return;
                        }
                        Ok(Err(_)) | Err(_) => {
                            crate::services::file_logger::line(
                                "auto-start skipped: runtime admission not confirmed",
                            );
                            return;
                        }
                    };

                    let app_handle_start = app_handle.clone();
                    let start_result = tauri::async_runtime::spawn_blocking(move || {
                        let state = app_handle_start.state::<AppState>();
                        core_process::start(app_handle_start.clone(), state)
                    })
                    .await;
                    // `connect` serializes on the same operation mutex, so
                    // release the startup transaction before entering it.
                    drop(_operation);

                    match start_result {
                        Ok(Ok(_)) if startup_config.auto_connect => {
                            let connect_state = app_handle.state::<AppState>();
                            if let Err(error) = crate::services::gui_connection::connect(
                                app_handle.clone(),
                                connect_state,
                            )
                            .await
                            {
                                crate::services::file_logger::line(&format!(
                                    "failed to auto-connect to managed kernel: {}",
                                    error.message
                                ));
                            }
                        }
                        Ok(Ok(_)) => {}
                        Ok(Err(error)) => crate::services::file_logger::line(&format!(
                            "failed to auto-start managed kernel: {}",
                            error.message
                        )),
                        Err(error) => crate::services::file_logger::line(&format!(
                            "managed kernel start task failed: {error}"
                        )),
                    }
                });
            }

            crate::desktop::tray::install(app)?;

            // Spawn the unified per-config auto-sync scheduler.
            crate::services::proxy_config::spawn_auto_sync_scheduler(app.handle().clone());
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            crate::services::plugins::spawn_scheduler(app.handle().clone());

            // Spawn the traffic sampler and single-owner runtime state hub.
            crate::services::traffic_sampler::spawn(app.handle().clone());
            crate::services::runtime_state::spawn(app.handle().clone());
            crate::capture::dns::spawn(app.handle().clone());

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    let exit_shutdown_stage = shutdown_stage.clone();
    app.run(move |app_handle, event| {
        shutdown::complete_final_exit(
            &event,
            &exit_shutdown_stage,
            || {
                core_process::persist_exit_tun_intent(app_handle);
            },
            || {
                crate::services::file_logger::line(
                    "shutdown: native Exit without ExitRequested; cleaning managed runtime",
                );
                let plugin_executor = shutdown::prepare(app_handle);
                tauri::async_runtime::block_on(async {
                    shutdown::drain_plugins(plugin_executor).await;
                    core_process::shutdown_managed_runtime(app_handle.clone()).await;
                });
            },
        );
        if let tauri::RunEvent::ExitRequested { code, api, .. } = event {
            use std::sync::atomic::Ordering;

            match exit_shutdown_stage.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => {
                    api.prevent_exit();
                    let plugin_executor = shutdown::prepare(app_handle);
                    let cleanup_app = app_handle.clone();
                    let cleanup_stage = exit_shutdown_stage.clone();
                    tauri::async_runtime::spawn(async move {
                        shutdown::drain_plugins(plugin_executor).await;
                        core_process::shutdown_managed_runtime(cleanup_app.clone()).await;
                        cleanup_stage.store(2, Ordering::SeqCst);
                        cleanup_app.exit(code.unwrap_or(0));
                    });
                }
                Err(1) => {
                    // Ignore repeated quit requests until TUN and the managed
                    // child have both finished their first cleanup attempt.
                    api.prevent_exit();
                }
                Err(_) => {
                    // Stage 2 was set immediately before our own final exit.
                }
            }
        }
    });

    // ── Shutdown: runs after Tauri event loop exits ──
    lifecycle.shutdown();
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn run() {
    crate::mobile_host::application::run();
}

pub(crate) fn restore_persisted_probe_observations_only(app_state: &AppState) {
    match crate::services::probe_history::load_from_dir(app_state.db().data_dir()) {
        Ok(observations) => app_state.restore_client_probe_observations(observations),
        Err(error) => crate::services::file_logger::line(&format!(
            "probe history restore failed: {}",
            error.code
        )),
    }
}

pub(crate) fn restore_deferred_runtime_jobs(app_state: &AppState) {
    #[cfg(feature = "tool-node-probe")]
    if let Err(error) = app_state.probe_runtime().ensure_restored(app_state) {
        crate::services::file_logger::line(&format!("probe jobs restore failed: {}", error.code));
    }
    #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
    if let Err(error) = app_state
        .tool_runtime()
        .ensure_restored(app_state.capabilities())
    {
        crate::services::file_logger::line(&format!("tool jobs restore failed: {}", error.code));
    }
}

#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) fn restore_mobile_jobs_and_catalog(state: &AppState) -> crate::errors::AppResult<()> {
    restore_deferred_runtime_jobs(state);
    let catalog =
        crate::services::builtin_rules::install_embedded_catalog(state.db(), state.capabilities())?;
    *state
        .builtin_rule_sets()
        .write()
        .map_err(|_| crate::errors::AppError::internal("builtin rule catalog lock poisoned"))? =
        catalog;
    Ok(())
}

pub(crate) fn restore_persisted_runtime_state(app_state: &AppState) {
    restore_persisted_probe_observations_only(app_state);
    restore_deferred_runtime_jobs(app_state);
}
