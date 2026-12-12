use std::time::Duration;
use tauri::{AppHandle, State};

use crate::errors::AppResult;
use crate::models::gui_core::{GuiProxyModeStatus, GuiSetProxyModeInput};
use crate::services::proxy_mode;
use crate::state::app_state::AppState;

#[tauri::command]
pub async fn gui_proxy_mode_status(state: State<'_, AppState>) -> AppResult<GuiProxyModeStatus> {
    proxy_mode::status(state.inner()).await
}

#[tauri::command]
pub async fn gui_set_proxy_mode(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    input: GuiSetProxyModeInput,
) -> AppResult<GuiProxyModeStatus> {
    let scope = format!("{:?}", input.mode);
    // Tauri moves command futures through the shared invoke handler in release
    // builds. Keep the capture transaction out of that handler's stack frame.
    let result = Box::pin(crate::services::native_operation::execute_async(
        state.inner(),
        "runtime.proxy-mode",
        &scope,
        Duration::from_secs(120),
        Box::pin(proxy_mode::set(app_handle.clone(), state.clone(), input)),
    ))
    .await;
    if result.is_ok() {
        crate::services::traffic_sampler::notify_traffic_ball_runtime_changed(&app_handle);
        crate::services::runtime_state::schedule_refresh(
            &app_handle,
            crate::services::runtime_state::RefreshScope::Full,
        );
    }
    result
}
