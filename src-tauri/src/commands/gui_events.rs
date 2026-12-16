use tauri::{AppHandle, State};

use crate::errors::AppResult;
use crate::models::{core::CoreIpcOptions, gui_core::GuiEventSubscription};
use crate::services::{core_config, gui_events};
use crate::state::app_state::AppState;

#[tauri::command]
pub fn gui_events_start(
    app: AppHandle,
    state: State<'_, AppState>,
    events: Option<Vec<String>>,
    options: Option<CoreIpcOptions>,
) -> AppResult<GuiEventSubscription> {
    let descriptor = state.active_kernel_descriptor()?;
    if !descriptor.capabilities.live_event_stream || !descriptor.capabilities.raw_ipc {
        return Err(crate::errors::AppError::unsupported(format!(
            "当前内核「{}」不支持实时事件流订阅",
            descriptor.display_name
        )));
    }
    crate::kernel::connection::event_filter::EventFilter::new(events.clone())?;
    let options = resolve_options(&state, options)?;
    let binding = znet_engine_client::Binding {
        endpoint: crate::kernel::protocol::endpoint_from_options(options.as_ref())?,
        timeout: crate::kernel::protocol::timeout_from_options(options.as_ref())?,
    };
    let subscription = state.observations().begin(binding);
    gui_events::start(app, subscription, events)
}

#[tauri::command]
pub fn gui_events_stop(state: State<'_, AppState>) -> u64 {
    // Stop this UI listener only. Runtime ownership and the shared transport
    // belong to the host, including pending control and other subscriptions.
    gui_events::stop(state.inner())
}

fn resolve_options(
    state: &State<'_, AppState>,
    options: Option<CoreIpcOptions>,
) -> AppResult<Option<CoreIpcOptions>> {
    if options
        .as_ref()
        .and_then(|options| options.socket.as_deref())
        .is_some_and(|socket| !socket.trim().is_empty())
    {
        return Ok(options);
    }

    let mut resolved = default_options(state)?;
    if let Some(timeout_ms) = options.and_then(|options| options.timeout_ms) {
        resolved.timeout_ms = Some(timeout_ms);
    }
    Ok(Some(resolved))
}

fn default_options(state: &State<'_, AppState>) -> AppResult<CoreIpcOptions> {
    let config = state.get_app_config()?.core;
    Ok(core_config::ipc_options_from_app_config(&config))
}
