use super::tun_restore;
use crate::errors::AppResult;
use crate::kernel::{protocol, zero};
use crate::models::core::CoreIpcOptions;
use crate::services::core_config;
use crate::state::app_state::AppState;
use std::time::Duration;
const TUN_RESTORE_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(8);
const TUN_RESTORE_INTERVAL: Duration = Duration::from_millis(100);

pub(crate) fn restoration_timeout(options: &CoreIpcOptions) -> AppResult<Duration> {
    let query = protocol::timeout_from_options(Some(options))?;
    let command = protocol::response_timeout_from_options(
        Some(options),
        zero::commands::command_response_timeout("tun.start"),
    )?;
    // Connection/subscribe plus the initial status, enable recheck and final
    // status each have their own IPC budget. Keep a separate reconciliation
    // window after a lost command reply, rather than cutting off the command.
    Ok(command
        .saturating_add(query.saturating_mul(5))
        .saturating_add(TUN_RESTORE_CONFIRMATION_TIMEOUT))
}

pub(crate) async fn app_tun_runtime_enabled(state: &AppState) -> AppResult<bool> {
    let adapter = state.active_kernel()?;
    if !adapter.descriptor().capabilities.tun_management {
        return Ok(false);
    }
    let app_config = state.get_app_config()?;
    let options = core_config::ipc_options_from_app_config(&app_config.core);
    adapter
        .tun_runtime_status(options)
        .await
        .map(|status| status.enabled)
}

pub(crate) async fn restore_app_tun_after_core_transition_with_desired(
    state: &AppState,
    desired_enabled: Option<bool>,
) -> AppResult<()> {
    let app_config = state.get_app_config()?;
    let desired = desired_enabled.unwrap_or(app_config.system_proxy.tun.enabled);
    let mut options = core_config::ipc_options_from_app_config(&app_config.core);
    if let Some((_, socket)) = state.runtime_host().owned_endpoint() {
        options.socket = Some(socket);
    }
    restore_app_tun(state, app_config.system_proxy.tun, desired, options).await
}

pub(crate) async fn restore_app_tun(
    state: &AppState,
    tun: crate::models::app_config::AppTunConfig,
    desired: bool,
    options: CoreIpcOptions,
) -> AppResult<()> {
    if !desired {
        return Ok(());
    }
    let descriptor = state.active_kernel_descriptor()?;
    if !descriptor.capabilities.tun_management {
        return Ok(());
    }
    if !descriptor.capabilities.raw_ipc {
        let adapter = state.active_kernel()?;
        adapter.enable_tun(options).await?;
        state.runtime_host().remember_tun_state(true);
        return Ok(());
    }

    let start_generation = state.runtime_host().generation();
    let start_owned = state.runtime_host().owned_endpoint();
    let timeout = restoration_timeout(&options)?;
    let (mut app_for_tun, active) = state.snapshot_app_and_active()?;
    app_for_tun.system_proxy.tun = tun;
    let params =
        crate::configuration::compose::build_tun_params_for_profile(&app_for_tun, active.as_ref())?;
    tun_restore::restore(
        || zero::runtime::tun_status(Some(options.clone())),
        || zero::runtime::enable_tun_params(params.clone(), Some(options.clone())),
        timeout,
        TUN_RESTORE_INTERVAL,
    )
    .await?;
    // Only record runtime TUN state if the managed kernel instance has not
    // rotated to a newer generation while TUN restoration was in flight.
    let same_instance = state.runtime_host().generation() == start_generation
        && (start_owned.is_none() || state.runtime_host().owned_endpoint() == start_owned);
    if same_instance {
        state.runtime_host().remember_tun_state(true);
    }
    Ok(())
}

pub(crate) async fn restore_app_tun_after_core_transition(state: &AppState) -> AppResult<()> {
    restore_app_tun_after_core_transition_with_desired(state, None).await
}
