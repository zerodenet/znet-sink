//! One registration point for the existing desktop command surface.

use crate::commands::app_config as app_config_commands;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::commands::app_update as app_update_commands;
use crate::commands::capability as capability_commands;
#[cfg(not(target_os = "android"))]
use crate::commands::config_workspace as config_workspace_commands;
#[cfg(not(target_os = "android"))]
use crate::commands::core as core_commands;
use crate::commands::core_config as core_config_commands;
#[cfg(not(target_os = "android"))]
use crate::commands::core_process as core_process_commands;
use crate::commands::debug as debug_commands;
use crate::commands::gui_connection as gui_connection_commands;
use crate::commands::gui_core as gui_core_commands;
#[cfg(not(target_os = "android"))]
use crate::commands::gui_events as gui_events_commands;
use crate::commands::gui_self_test as gui_self_test_commands;
use crate::commands::kernel_version as kernel_version_commands;
use crate::commands::logs as logs_commands;
#[cfg(not(target_os = "android"))]
use crate::commands::network_endpoint as endpoint_commands;
use crate::commands::platform as platform_commands;
#[cfg(not(target_os = "android"))]
use crate::commands::plugins as plugin_commands;
use crate::commands::proxy_config as proxy_config_commands;
use crate::commands::proxy_mode as proxy_mode_commands;
use crate::commands::rule_set as rule_set_commands;
use crate::commands::subscription as subscription_commands;
use crate::commands::system_proxy as system_proxy_commands;
#[cfg(any(feature = "tool-dns", feature = "tool-route"))]
use crate::commands::tool_jobs as tool_job_commands;
use crate::commands::traffic_observation as traffic_commands;

pub(crate) fn register(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::mobile_host::gui_mobile_platform_snapshot,
        crate::mobile_host::gui_mobile_subscription_schedule_snapshot,
        crate::commands::connection_export::native_active_connection_export_preview,
        crate::commands::runtime_bridge::gui_runtime_bridge_inspect,
        crate::commands::flow_close::gui_flow_close_inventory,
        crate::commands::flow_close::gui_flow_close_preview,
        crate::commands::flow_close::gui_flow_close_submit,
        crate::commands::flow_close::gui_flow_close_status,
        crate::commands::flow_close::gui_flow_close_discard,
        #[cfg(not(target_os = "android"))]
        crate::commands::route_editor::gui_route_editor_snapshot,
        #[cfg(not(target_os = "android"))]
        crate::commands::route_editor::gui_route_editor_preview,
        #[cfg(not(target_os = "android"))]
        crate::commands::route_editor::gui_route_editor_save,
        #[cfg(not(target_os = "android"))]
        crate::commands::route_editor::gui_route_editor_status,
        #[cfg(not(target_os = "android"))]
        crate::commands::route_editor::gui_route_editor_discard,
        #[cfg(not(target_os = "android"))]
        crate::commands::dns_migration::gui_dns_migration_snapshot,
        #[cfg(not(target_os = "android"))]
        crate::commands::dns_migration::gui_dns_migration_preview,
        #[cfg(not(target_os = "android"))]
        crate::commands::dns_migration::gui_dns_migration_save,
        #[cfg(not(target_os = "android"))]
        crate::commands::dns_migration::gui_dns_migration_status,
        #[cfg(not(target_os = "android"))]
        crate::commands::dns_migration::gui_dns_migration_discard,
        #[cfg(not(target_os = "android"))]
        crate::commands::rule_migration::gui_rule_migration_snapshot,
        #[cfg(not(target_os = "android"))]
        crate::commands::rule_migration::gui_rule_migration_preview,
        #[cfg(not(target_os = "android"))]
        crate::commands::rule_migration::gui_rule_migration_save,
        #[cfg(not(target_os = "android"))]
        crate::commands::rule_migration::gui_rule_migration_status,
        #[cfg(not(target_os = "android"))]
        crate::commands::rule_migration::gui_rule_migration_discard,
        crate::commands::mobile_location::gui_mobile_location_snapshot,
        #[cfg(not(target_os = "android"))]
        crate::commands::runtime_network::gui_runtime_network_snapshot,
        #[cfg(not(target_os = "android"))]
        crate::commands::runtime_network::gui_runtime_network_preview,
        #[cfg(not(target_os = "android"))]
        crate::commands::runtime_network::gui_runtime_network_save,
        #[cfg(not(target_os = "android"))]
        crate::commands::runtime_network::gui_runtime_network_status,
        #[cfg(not(target_os = "android"))]
        crate::commands::runtime_network::gui_runtime_network_discard,
        crate::commands::profile_editor::proxy_config_editor_snapshot,
        crate::commands::profile_editor::proxy_config_editor_validate,
        crate::commands::profile_editor::proxy_config_editor_save,
        crate::commands::profile_editor::proxy_config_editor_read_file,
        crate::commands::profile_removal::profile_removal_preview,
        crate::commands::profile_removal::profile_removal_commit,
        crate::commands::profile_removal::profile_removal_reconcile,
        #[cfg(not(target_os = "android"))]
        crate::commands::endpoint_restoration::gui_endpoint_restoration_preview,
        #[cfg(not(target_os = "android"))]
        crate::commands::endpoint_restoration::gui_endpoint_restoration_apply,
        #[cfg(not(target_os = "android"))]
        crate::commands::endpoint_restoration::gui_endpoint_restoration_reconcile,
        #[cfg(not(target_os = "android"))]
        crate::commands::endpoint_restoration::gui_endpoint_restoration_receipts,
        crate::commands::native_documents::native_document_capabilities,
        crate::commands::native_documents::native_document_pick,
        crate::commands::native_documents::native_document_export_profile,
        crate::commands::native_documents::native_document_export_settings,
        crate::commands::native_documents::native_document_export_diagnostics,
        crate::commands::native_documents::native_document_preview_diagnostics,
        crate::commands::log_export::log_export_preview,
        crate::commands::log_export::log_export_deliver,
        crate::commands::log_export::log_export_discard,
        crate::commands::native_documents::native_diagnostic_capture,
        crate::commands::android_app_update::mobile_app_update_status,
        crate::commands::android_app_update::mobile_app_update_download,
        crate::commands::android_app_update::mobile_app_update_action,
        crate::commands::mobile_release::mobile_release_catalog,
        crate::commands::mobile_release::mobile_release_preferences,
        crate::commands::mobile_release::mobile_release_preferences_save,
        crate::commands::mobile_release::mobile_release_schedule,
        crate::commands::mobile_release::mobile_release_preferences_operation,
        crate::commands::mobile_release::mobile_release_preferences_confirm,
        crate::commands::mobile_notifications::mobile_notification_status,
        crate::commands::mobile_notifications::mobile_notification_request,
        crate::commands::mobile_notifications::mobile_notification_preference,
        crate::commands::mobile_system::get_mobile_system_integration_status,
        crate::commands::mobile_system::set_auto_start_enabled,
        crate::commands::mobile_system::open_battery_optimization_settings,
        crate::commands::mobile_system::open_oem_battery_settings,
        crate::commands::mobile_system::open_auto_start_settings,
        crate::commands::mobile_system::set_mobile_system_bar_style,
        crate::commands::mobile_system::mobile_check_runtime_permission,
        crate::commands::mobile_system::mobile_request_runtime_permission,
        crate::commands::mobile_system::mobile_open_app_settings,
        crate::commands::mobile_app_bypass::mobile_list_installed_apps,
        crate::commands::mobile_app_bypass::mobile_get_app_bypass_config,
        crate::commands::mobile_app_bypass::mobile_save_app_bypass_config,
        crate::commands::mobile_app_bypass::mobile_apply_app_bypass_rules,
        crate::commands::mobile_dns::mobile_get_effective_dns_snapshot,
        crate::commands::mobile_dns::mobile_save_effective_dns_cas,
        crate::commands::license_inventory::app_license_inventory,
        crate::commands::connection_export::native_connection_export_preview,
        crate::commands::connection_export::native_connection_export_deliver,
        crate::commands::settings_transfer::settings_transfer_export,
        crate::commands::settings_transfer::settings_transfer_preview,
        crate::commands::settings_transfer::settings_transfer_commit,
        crate::commands::settings_transfer::settings_transfer_status,
        #[cfg(not(target_os = "android"))]
        crate::commands::packet_routes::gui_packet_routes_snapshot,
        #[cfg(not(target_os = "android"))]
        crate::commands::packet_routes::gui_packet_ledger_inspect,
        #[cfg(not(target_os = "android"))]
        crate::commands::recovery_storage::gui_workspace_storage_inspect,
        #[cfg(not(target_os = "android"))]
        crate::commands::packet_routes::gui_packet_route_detail,
        #[cfg(not(target_os = "android"))]
        crate::commands::packet_routes::gui_close_packet_route,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_supported,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_snapshot,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_host_recheck,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_native_package_inspect,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_native_vm_smoke,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_document,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_close,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_check,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_configure,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_invoke,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_sdk_call,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_protected_load,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_page_file_preflight,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_refresh,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_authorize,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_configure,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_stop,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_revoke_permissions,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_storage_get,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_storage_put,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_storage_delete,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_run,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_invoke,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_sdk_call,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_protected_load,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_preview_install,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_native_package_pick,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_native_package_confirm,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_native_package_cancel,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_install,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_uninstall,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_uninstall_preview,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_uninstall_execute,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_uninstall_status,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_uninstall_discard,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_uninstall_recent,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_catalog,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_releases,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_preview_release,
        #[cfg(not(target_os = "android"))]
        plugin_commands::plugins_install_release,
        #[cfg(not(target_os = "android"))]
        core_commands::core_ipc_default_endpoint,
        #[cfg(not(target_os = "android"))]
        core_commands::core_status,
        #[cfg(not(target_os = "android"))]
        core_commands::core_ipc_ping,
        #[cfg(not(target_os = "android"))]
        core_commands::core_ipc_query,
        #[cfg(not(target_os = "android"))]
        core_commands::core_ipc_command,
        #[cfg(not(target_os = "android"))]
        core_commands::core_ipc_request,
        #[cfg(not(target_os = "android"))]
        core_commands::core_get_capabilities,
        #[cfg(not(target_os = "android"))]
        core_commands::core_get_health,
        #[cfg(not(target_os = "android"))]
        core_commands::core_get_config,
        #[cfg(not(target_os = "android"))]
        core_commands::core_get_runtime,
        #[cfg(not(target_os = "android"))]
        core_commands::core_get_stats,
        #[cfg(not(target_os = "android"))]
        core_commands::core_get_policies,
        #[cfg(not(target_os = "android"))]
        core_commands::core_select_policy,
        #[cfg(all(feature = "tool-node-probe", not(target_os = "android")))]
        core_commands::core_probe_policy,
        #[cfg(not(target_os = "android"))]
        core_commands::core_close_flow,
        #[cfg(not(target_os = "android"))]
        core_commands::core_validate_config,
        #[cfg(not(target_os = "android"))]
        core_commands::core_events_start,
        #[cfg(not(target_os = "android"))]
        core_commands::core_events_stop,
        core_config_commands::core_config_get,
        #[cfg(not(target_os = "android"))]
        core_process_commands::core_process_status,
        #[cfg(not(target_os = "android"))]
        core_process_commands::core_process_start,
        #[cfg(not(target_os = "android"))]
        core_process_commands::core_process_stop,
        #[cfg(not(target_os = "android"))]
        core_process_commands::core_process_restart,
        core_config_commands::core_config_export_active,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_snapshot,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_plan,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_apply,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_save_local,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_format,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_validate,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_operation,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_recovery_review,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_complete_local,
        #[cfg(not(target_os = "android"))]
        config_workspace_commands::gui_config_workspace_discard,
        #[cfg(not(target_os = "android"))]
        core_config_commands::core_download_latest,
        gui_core_commands::gui_core_overview,
        gui_core_commands::gui_client_core_snapshot,
        gui_core_commands::gui_probe_history,
        gui_core_commands::gui_node_screen_snapshot,
        gui_core_commands::mobile_bootstrap_snapshot,
        traffic_commands::gui_traffic_discover,
        traffic_commands::gui_traffic_page,
        traffic_commands::gui_traffic_get,
        traffic_commands::gui_traffic_reset,
        #[cfg(not(target_os = "android"))]
        endpoint_commands::gui_endpoint_catalog,
        #[cfg(not(target_os = "android"))]
        endpoint_commands::gui_endpoint_details,
        #[cfg(not(target_os = "android"))]
        endpoint_commands::gui_endpoint_control,
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        tool_job_commands::gui_tool_job_start,
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        tool_job_commands::gui_tool_job_get,
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        tool_job_commands::gui_tool_job_list,
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        tool_job_commands::gui_tool_job_cancel,
        #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
        tool_job_commands::gui_tool_runtime_snapshot,
        #[cfg(feature = "tool-node-probe")]
        gui_core_commands::gui_probe_job_start,
        #[cfg(feature = "tool-node-probe")]
        gui_core_commands::gui_probe_runtime_snapshot,
        #[cfg(feature = "tool-node-probe")]
        gui_core_commands::gui_probe_job_get,
        #[cfg(feature = "tool-node-probe")]
        gui_core_commands::gui_probe_job_list,
        #[cfg(feature = "tool-node-probe")]
        gui_core_commands::gui_probe_job_cancel,
        gui_core_commands::gui_core_health,
        gui_core_commands::gui_zero_capabilities,
        gui_core_commands::gui_traffic_stats,
        gui_core_commands::gui_traffic_snapshot,
        gui_core_commands::gui_policy_groups,
        gui_core_commands::gui_config_policy_groups,
        gui_core_commands::gui_proxy_nodes,
        gui_core_commands::gui_select_policy,
        gui_core_commands::gui_observation_snapshot,
        gui_core_commands::gui_connections,
        gui_core_commands::gui_connection_detail,
        #[cfg(not(target_os = "android"))]
        gui_core_commands::gui_close_connection,
        gui_core_commands::gui_dns_status,
        gui_core_commands::gui_tun_status,
        gui_core_commands::gui_tun_enable,
        gui_core_commands::gui_tun_disable,
        #[cfg(not(target_os = "android"))]
        gui_core_commands::gui_tun_recover,
        gui_core_commands::gui_stack_status,
        gui_core_commands::gui_rule_status,
        // DNS/Fake-IP is a client-global override applied to the effective Zero config.
        gui_core_commands::gui_apply_dns_config,
        gui_core_commands::gui_validate_config,
        gui_core_commands::gui_validate_dns_config,
        gui_core_commands::gui_inspect_dns_effective_config,
        gui_core_commands::gui_set_mode,
        #[cfg(feature = "tool-dns")]
        gui_core_commands::gui_dns_lookup,
        #[cfg(feature = "tool-dns")]
        gui_core_commands::gui_dns_cache,
        #[cfg(feature = "tool-dns")]
        gui_core_commands::gui_fakeip_lookup,
        #[cfg(feature = "tool-dns")]
        gui_core_commands::gui_clear_fake_ip,
        #[cfg(feature = "tool-route")]
        gui_core_commands::gui_trace_route,
        gui_core_commands::gui_recent_connections,
        gui_core_commands::gui_sinks,
        gui_core_commands::gui_diagnostics,
        gui_connection_commands::gui_connection_status,
        gui_connection_commands::gui_connect,
        gui_connection_commands::gui_disconnect,
        #[cfg(not(target_os = "android"))]
        gui_events_commands::gui_events_start,
        #[cfg(not(target_os = "android"))]
        gui_events_commands::gui_events_stop,
        debug_commands::gui_debug_frames,
        debug_commands::gui_local_data_summary,
        debug_commands::gui_debug_capture,
        debug_commands::gui_connection_history_export,
        debug_commands::gui_debug_clear,
        gui_self_test_commands::gui_self_test_snapshot,
        proxy_mode_commands::gui_proxy_mode_status,
        proxy_mode_commands::gui_set_proxy_mode,
        crate::commands::profile_settings::profile_settings_get,
        crate::commands::profile_settings::client_settings_get,
        crate::commands::profile_settings::profile_settings_apply,
        app_config_commands::app_config_get,
        app_config_commands::app_config_update,
        app_config_commands::app_config_apply_tun,
        app_config_commands::app_config_export_kernel_settings,
        app_config_commands::app_config_import_kernel_settings,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        app_update_commands::app_check_release,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        app_update_commands::download::app_download_update,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        app_update_commands::download::app_install_update,
        proxy_config_commands::configuration_list,
        proxy_config_commands::proxy_config_list,
        proxy_config_commands::proxy_config_composition_report,
        proxy_config_commands::proxy_config_get,
        proxy_config_commands::proxy_config_upsert,
        proxy_config_commands::proxy_config_import,
        proxy_config_commands::proxy_config_set_active,
        proxy_config_commands::proxy_config_remove,
        subscription_commands::subscription_list,
        subscription_commands::subscription_get,
        subscription_commands::subscription_upsert,
        subscription_commands::subscription_sync,
        subscription_commands::subscription_sync_all,
        subscription_commands::subscription_reset_conditional_cache,
        subscription_commands::subscription_reconcile_unknown,
        subscription_commands::subscription_recover_confirmed_local,
        subscription_commands::subscription_remove_preview,
        subscription_commands::subscription_remove,
        rule_set_commands::rule_set_list,
        rule_set_commands::rule_set_get,
        rule_set_commands::rule_set_upsert,
        rule_set_commands::rule_set_remove,
        rule_set_commands::rule_set_update,
        rule_set_commands::rule_set_update_all,
        rule_set_commands::rule_set_update_builtins,
        rule_set_commands::rule_set_kernel_payloads,
        rule_set_commands::rule_set_effective_options,
        rule_set_commands::rule_set_common_status,
        rule_set_commands::rule_set_set_common_enabled,
        rule_set_commands::rule_set_set_common_binding,
        logs_commands::logs_list,
        logs_commands::logs_append,
        logs_commands::logs_clear,
        capability_commands::gui_capabilities_snapshot,
        capability_commands::gui_interaction_surface_snapshot,
        platform_commands::platform_open_url,
        #[cfg(not(target_os = "android"))]
        platform_commands::platform_open_path,
        #[cfg(not(target_os = "android"))]
        platform_commands::platform_reveal_path,
        platform_commands::platform_clipboard_read,
        platform_commands::platform_clipboard_write,
        system_proxy_commands::system_proxy_enable,
        system_proxy_commands::system_proxy_disable,
        #[cfg(not(target_os = "android"))]
        system_proxy_commands::system_proxy_reset,
        system_proxy_commands::system_proxy_status,
        kernel_version_commands::kernel_list_versions,
        #[cfg(not(target_os = "android"))]
        kernel_version_commands::kernel_install_version,
        kernel_version_commands::kernel_detect_version,
        gui_core_commands::gui_network_probe,
        gui_core_commands::gui_log_paths,
        gui_core_commands::gui_debug_storage_summary,
        gui_core_commands::gui_clear_debug_storage,
        gui_core_commands::gui_export_diagnostics,
        gui_core_commands::gui_discard_diagnostics,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        crate::desktop::tray::tray_update_status,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        crate::desktop::tray::tray_set_theme_icon,
    ];
    builder.invoke_handler(move |invoke: tauri::ipc::Invoke<tauri::Wry>| {
        let blocked = if cfg!(target_os = "android") {
            znet_client_core::mobile::requires_desktop_host_on_platform(
                "android",
                invoke.message.command(),
            )
        } else if cfg!(target_os = "ios") {
            znet_client_core::mobile::requires_desktop_host_on_platform(
                "ios",
                invoke.message.command(),
            )
        } else {
            false
        };
        if blocked {
            let error = crate::mobile_host::unavailable(invoke.message.command());
            invoke.resolver.reject(error);
            return true;
        }
        handler(invoke)
    })
}
