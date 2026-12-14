//! Portable v2 `AppConfig` settings export/import (`znet.client-settings.v2`).
//!
//! No legacy v1–v4 schema migration or `client_edits` translation.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::errors::{AppError, AppResult};

pub(crate) fn validate_cidr(value: &str, field: &str) -> AppResult<(IpAddr, u8)> {
    let trimmed = value.trim();
    let Some((ip_str, prefix_str)) = trimmed.split_once('/') else {
        return Err(AppError::invalid_argument(format!(
            "{field} must be a valid CIDR (e.g. 10.66.0.1/30)"
        )));
    };
    let ip = ip_str
        .parse::<IpAddr>()
        .map_err(|_| AppError::invalid_argument(format!("{field} contains an invalid IP")))?;
    let prefix = prefix_str
        .parse::<u8>()
        .map_err(|_| AppError::invalid_argument(format!("{field} contains an invalid prefix")))?;
    let max_prefix = match ip {
        IpAddr::V4(_) => 32,
        IpAddr::V6(_) => 128,
    };
    if prefix > max_prefix {
        return Err(AppError::invalid_argument(format!(
            "{field} prefix length out of range"
        )));
    }
    Ok((ip, prefix))
}

pub(crate) fn cidr_to_mask(value: &str) -> String {
    match validate_cidr(value, "tun.addr") {
        Ok((IpAddr::V4(_), prefix)) => {
            let bits = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            Ipv4Addr::from(bits).to_string()
        }
        Ok((IpAddr::V6(_), prefix)) => {
            let bits = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            Ipv6Addr::from(bits).to_string()
        }
        Err(_) => "255.255.255.252".to_string(),
    }
}
use crate::models::app_config::{
    AppConfig, AppConfigPatch, AppCoreConfigPatch, AppLocalProxyConfigPatch, AppLogConfigPatch,
    AppStartupConfigPatch, AppSystemProxyConfigPatch, AppTunConfigPatch, AppUiConfigPatch,
    AppUrlTestConfigPatch, ClientSettingsBundle, CLIENT_SETTINGS_EXPORT_SCHEMA,
};

const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelSettingsExportResult {
    pub path: String,
    pub schema_version: String,
}

pub fn build_bundle(config: &AppConfig) -> ClientSettingsBundle {
    ClientSettingsBundle {
        schema_version: CLIENT_SETTINGS_EXPORT_SCHEMA.to_string(),
        exported_at_unix_ms: crate::services::common::now_unix_ms(),
        ui: config.ui.clone(),
        startup: config.startup.clone(),
        logs: config.logs.clone(),
        url_test: config.core.url_test.clone(),
        udp_upstream_idle_timeout_seconds: config.core.udp_upstream_idle_timeout_seconds,
        network_probe_urls: config.core.network_probe_urls.clone(),
        system_proxy: config.system_proxy.clone(),
        dns: config.dns.clone(),
        dns_customized: config.dns_customized,
        dns_disabled: config.dns_disabled,
        hosts: config.hosts.clone(),
    }
}

pub fn export_to_path(
    manager: &znet_client_core::capability::Manager,
    config: &AppConfig,
    path: impl AsRef<Path>,
) -> AppResult<KernelSettingsExportResult> {
    let path = normalized_path(path)?;
    let bundle = build_bundle(config);
    let content = serde_json::to_string_pretty(&bundle)
        .map_err(|e| AppError::internal(format!("failed to serialize client settings: {e}")))?;
    let bytes = format!("{content}\n").into_bytes();
    let target = znet_client_capabilities::files::Publication::from_host_path(path.clone());
    let lease = znet_client_capabilities::host::operation(
        manager,
        "builtin.kernel-settings-export",
        target.permission(),
        1,
        bytes.len(),
        Duration::from_secs(30),
    )
    .map_err(file_capability_error)?;
    znet_client_capabilities::files::publish(&lease, &target, &bytes, MAX_IMPORT_BYTES)
        .and_then(|resource| resource.take(&lease))
        .map_err(file_capability_error)?;
    Ok(KernelSettingsExportResult {
        path: path.display().to_string(),
        schema_version: CLIENT_SETTINGS_EXPORT_SCHEMA.to_string(),
    })
}

pub fn import_from_path(
    manager: &znet_client_core::capability::Manager,
    current: &AppConfig,
    path: impl AsRef<Path>,
) -> AppResult<AppConfig> {
    let path = normalized_path(path)?;
    let selection = znet_client_capabilities::files::Selection::from_user_path(path);
    let lease = znet_client_capabilities::host::operation(
        manager,
        "builtin.kernel-settings-import",
        selection.permission(),
        1,
        MAX_IMPORT_BYTES,
        Duration::from_secs(30),
    )
    .map_err(file_capability_error)?;
    let bytes = znet_client_capabilities::files::read(&lease, &selection, MAX_IMPORT_BYTES)
        .and_then(|resource| resource.take(&lease))
        .map_err(file_capability_error)?;
    let content = String::from_utf8(bytes)
        .map_err(|_| AppError::invalid_argument("client settings file must use UTF-8"))?;
    import_from_str(current, &content)
}

pub fn import_from_str(current: &AppConfig, content: &str) -> AppResult<AppConfig> {
    let bundle: ClientSettingsBundle = serde_json::from_str(content)
        .map_err(|e| AppError::invalid_argument(format!("invalid client settings bundle: {e}")))?;
    if bundle.schema_version != CLIENT_SETTINGS_EXPORT_SCHEMA {
        return Err(AppError::invalid_argument(format!(
            "unsupported client settings schema '{}' (expected '{}')",
            bundle.schema_version, CLIENT_SETTINGS_EXPORT_SCHEMA
        )));
    }
    let patch = AppConfigPatch {
        ui: Some(AppUiConfigPatch {
            theme: Some(bundle.ui.theme),
            ui_mode: Some(bundle.ui.ui_mode),
            language: Some(bundle.ui.language),
            sidebar_collapsed: Some(bundle.ui.sidebar_collapsed),
            hidden_menu_keys: Some(bundle.ui.hidden_menu_keys),
            endpoints_menu_visible: Some(bundle.ui.endpoints_menu_visible),
            traffic_ball_enabled: Some(bundle.ui.traffic_ball_enabled),
            tray_rate_enabled: Some(bundle.ui.tray_rate_enabled),
            default_route: Some(bundle.ui.default_route),
            pages: Some(bundle.ui.pages),
        }),
        startup: Some(AppStartupConfigPatch {
            auto_start: Some(bundle.startup.auto_start),
            auto_connect: Some(bundle.startup.auto_connect),
            mobile_notifications_enabled: Some(bundle.startup.mobile_notifications_enabled),
        }),
        core: Some(AppCoreConfigPatch {
            network_probe_urls: Some(bundle.network_probe_urls),
            url_test: Some(AppUrlTestConfigPatch {
                url: Some(bundle.url_test.url),
                tolerance_ms: Some(bundle.url_test.tolerance_ms),
            }),
            udp_upstream_idle_timeout_seconds: Some(bundle.udp_upstream_idle_timeout_seconds),
            ..Default::default()
        }),
        logs: Some(AppLogConfigPatch {
            level: Some(bundle.logs.level),
            max_entries: Some(bundle.logs.max_entries),
        }),
        update: None,
        system_proxy: Some(AppSystemProxyConfigPatch {
            local_proxy: Some(AppLocalProxyConfigPatch {
                host: Some(bundle.system_proxy.local_proxy.host),
                port: Some(bundle.system_proxy.local_proxy.port),
            }),
            cleanup_proxy_on_exit: Some(bundle.system_proxy.cleanup_proxy_on_exit),
            bypass_rules: Some(bundle.system_proxy.bypass_rules),
            tun: Some(AppTunConfigPatch {
                // Importing settings must never silently enable OS TUN capture.
                enabled: Some(false),
                name: Some(bundle.system_proxy.tun.name),
                tag: Some(bundle.system_proxy.tun.tag),
                addr: Some(bundle.system_proxy.tun.addr),
                secondary_addr: Some(bundle.system_proxy.tun.secondary_addr),
                mtu: Some(bundle.system_proxy.tun.mtu),
                include_cidrs: Some(bundle.system_proxy.tun.include_cidrs),
                dual_stack: Some(bundle.system_proxy.tun.dual_stack),
                dns_hijack: Some(bundle.system_proxy.tun.dns_hijack),
                // Portable settings never import packages installed on another phone.
                ..Default::default()
            }),
        }),
        dns_customized: Some(bundle.dns_customized),
        dns_disabled: Some(bundle.dns_disabled),
        dns: Some(bundle.dns),
        hosts: Some(bundle.hosts),
        ..Default::default()
    };
    crate::services::app_config::prepare_update(current, patch)
}

fn normalized_path(path: impl AsRef<Path>) -> AppResult<PathBuf> {
    let raw = path.as_ref().to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument("file path must not be empty"));
    }
    Ok(PathBuf::from(trimmed))
}

fn file_capability_error(error: znet_client_core::capability::Error) -> AppError {
    AppError::internal(format!("客户端设置文件操作失败：{error}"))
}
