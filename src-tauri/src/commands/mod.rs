pub mod app_config;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod app_update;
pub mod capability;
#[cfg(not(target_os = "android"))]
pub mod config_workspace;
#[cfg(not(target_os = "android"))]
pub mod core;
pub mod core_config;
#[cfg(not(target_os = "android"))]
pub mod core_process;
pub mod debug;
#[cfg(not(target_os = "android"))]
pub mod dns_migration;
pub mod flow_close;
pub mod gui_connection;
pub mod gui_core;
#[cfg(not(target_os = "android"))]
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
#[cfg(not(target_os = "android"))]
pub mod recovery_storage;
#[cfg(not(target_os = "android"))]
pub mod route_editor;
#[cfg(not(target_os = "android"))]
pub mod rule_migration;
pub mod rule_set;
#[cfg(not(target_os = "android"))]
pub mod runtime_network;
pub mod runtime_performance;
pub mod subscription;
pub mod system_proxy;
#[cfg(any(feature = "tool-dns", feature = "tool-route"))]
pub mod tool_jobs;

pub mod profile_settings;

#[cfg(not(target_os = "android"))]
pub mod plugins;

#[cfg(not(target_os = "android"))]
pub mod network_endpoint;

pub mod traffic_observation;

pub mod connection_export;
#[cfg(not(target_os = "android"))]
pub mod endpoint_restoration;
pub mod license_inventory;
pub mod mobile_app_bypass;
pub mod mobile_dns;
pub mod mobile_notifications;
pub mod mobile_release;
pub mod mobile_system;
pub mod native_documents;
#[cfg(not(target_os = "android"))]
pub mod packet_routes;
pub mod profile_removal;
pub mod runtime_bridge;
pub mod settings_transfer;

pub mod android_app_update;
