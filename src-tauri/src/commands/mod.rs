pub mod app_config;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod app_update;
pub mod capability;
pub mod config_workspace;
pub mod core;
pub mod core_config;
pub mod core_process;
pub mod debug;
pub mod dns_migration;
pub mod flow_close;
pub mod gui_connection;
pub mod gui_core;
pub mod gui_events;
pub mod gui_self_test;
pub mod kernel_version;
pub mod log_export;
pub mod logs;
pub mod mobile_location;
pub mod platform;
pub mod profile_editor;
pub mod proxy_config;
pub mod proxy_mode;
pub mod recovery_storage;
pub mod route_editor;
pub mod rule_migration;
pub mod rule_set;
pub mod runtime_network;
pub mod runtime_performance;
pub mod subscription;
pub mod system_proxy;
#[cfg(any(feature = "tool-dns", feature = "tool-route"))]
pub mod tool_jobs;

pub mod profile_settings;

pub mod plugins;

pub mod network_endpoint;

pub mod traffic_observation;

pub mod connection_export;
pub mod endpoint_restoration;
pub mod license_inventory;
pub mod mobile_app_bypass;
pub mod mobile_dns;
pub mod mobile_notifications;
pub mod mobile_release;
pub mod mobile_system;
pub mod native_documents;
pub mod packet_routes;
pub mod profile_removal;
pub mod runtime_bridge;
pub mod settings_transfer;

pub mod android_app_update;

pub mod android_plugin_jobs;
