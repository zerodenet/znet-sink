//! Singleton client application configuration (`AppConfig`).
//!
//! Owns ONLY client-wide settings, platform capture settings (system proxy,
//! local proxy listener, TUN, bypass rules), client-maintained DNS, standalone
//! user endpoints, client-maintained rule sets and custom route rules, and the
//! pointer `active_proxy_config_id` to the active `ProxyConfig`.
//!
//! Proxy-profile business data (nodes, groups, profile route rules, profile
//! rule sets, subscriptions, selections, endpoint preferences) belongs strictly
//! to `ProxyConfig` and is never stored here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::dns_config::ClientDnsConfig;
use super::hosts::ClientHostsConfig;
use super::mobile_release::ReleasePreferences;
use super::route_editor::RouteRuleRow;
use super::rule_set::UserRuleSet;

pub const APP_CONFIG_SCHEMA_VERSION: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub active_proxy_config_id: Option<String>,
    #[serde(default)]
    pub selection_generation: u64,
    /// Durable in-flight runtime selection. The active reference remains the
    /// last confirmed selection until a bound apply receipt commits this intent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_proxy_config_activation: Option<PendingProxyConfigActivation>,
    #[serde(default)]
    pub ui: AppUiConfig,
    #[serde(default)]
    pub startup: AppStartupConfig,
    #[serde(default)]
    pub core: AppCoreConfig,
    #[serde(default)]
    pub logs: AppLogConfig,
    #[serde(default)]
    pub update: ReleasePreferences,
    #[serde(default)]
    pub system_proxy: AppSystemProxyConfig,
    #[serde(default = "ClientDnsConfig::recommended_default")]
    pub dns: ClientDnsConfig,
    /// Retain the last resolver settings while explicitly turning the client policy off.
    #[serde(default)]
    pub dns_disabled: bool,
    /// Distinguishes an explicitly user-saved client DNS configuration (P1,
    /// overrides profile DNS when the profile is in `auto` mode) from the
    /// client-generated recommended default (P3 fallback).
    #[serde(default)]
    pub dns_customized: bool,
    /// Client-maintained static hosts overrides and read-only mounted hosts files
    /// composed into `/runtime/dns/hosts` for every profile without mutating `ProxyConfig`.
    #[serde(default)]
    pub hosts: ClientHostsConfig,
    /// Client-maintained standalone endpoints (e.g., WireGuard/Tailscale)
    /// merged into the effective runtime config alongside the active proxy
    /// configuration's own endpoints.
    #[serde(default)]
    pub user_endpoints: Vec<serde_json::Value>,
    /// Client-maintained rule sets (local editable or custom remote URLs)
    /// preserved across profile switches and subscription refreshes.
    #[serde(default)]
    pub user_rule_sets: Vec<UserRuleSet>,
    /// Client-maintained custom route rules prepended ahead of the active proxy
    /// configuration's own rules during runtime composition without mutating
    /// any persisted `ProxyConfig`.
    #[serde(default)]
    pub user_route_rules: Vec<RouteRuleRow>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: APP_CONFIG_SCHEMA_VERSION,
            active_proxy_config_id: None,
            selection_generation: 0,
            pending_proxy_config_activation: None,
            ui: AppUiConfig::default(),
            startup: AppStartupConfig::default(),
            core: AppCoreConfig::default(),
            logs: AppLogConfig::default(),
            update: ReleasePreferences::default(),
            system_proxy: AppSystemProxyConfig::default(),
            dns: ClientDnsConfig::recommended_default(),
            dns_disabled: false,
            dns_customized: false,
            hosts: ClientHostsConfig::default(),
            user_endpoints: Vec::new(),
            user_rule_sets: Vec::new(),
            user_route_rules: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PendingProxyConfigActivation {
    pub target_id: String,
    pub target_revision: u64,
    pub started_at_unix_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppUiPageConfig {
    /// User-ordered list of visible registered widget IDs for this page.
    #[serde(default)]
    pub widgets: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppUiConfig {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_ui_mode")]
    pub ui_mode: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default = "default_hidden_menu_keys")]
    pub hidden_menu_keys: Vec<String>,
    #[serde(default)]
    pub endpoints_menu_visible: Option<bool>,
    #[serde(default = "default_true")]
    pub traffic_ball_enabled: bool,
    #[serde(default = "default_true")]
    pub tray_rate_enabled: bool,
    #[serde(default)]
    pub default_route: Option<String>,
    /// Per-page widget layout overrides (only `overview` and `debug` are editable).
    /// Omitting a page key selects the built-in default layout for the active mode.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pages: BTreeMap<String, AppUiPageConfig>,
}

impl Default for AppUiConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            ui_mode: default_ui_mode(),
            language: default_language(),
            sidebar_collapsed: false,
            hidden_menu_keys: default_hidden_menu_keys(),
            endpoints_menu_visible: None,
            traffic_ball_enabled: true,
            tray_rate_enabled: true,
            default_route: None,
            pages: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppStartupConfig {
    #[serde(default = "default_true")]
    pub auto_start: bool,
    #[serde(default = "default_true")]
    pub auto_connect: bool,
    #[serde(default)]
    pub mobile_notifications_enabled: bool,
}

impl Default for AppStartupConfig {
    fn default() -> Self {
        Self {
            auto_start: true,
            auto_connect: true,
            mobile_notifications_enabled: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppCoreConfig {
    #[serde(default = "default_kernel")]
    pub kernel: String,
    #[serde(default)]
    pub executable_path: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub working_dir: Option<String>,
    #[serde(default)]
    pub socket: Option<String>,
    #[serde(default = "default_network_probe_urls")]
    pub network_probe_urls: Vec<String>,
    #[serde(default)]
    pub url_test: AppUrlTestConfig,
    #[serde(default = "default_udp_upstream_idle_timeout_seconds")]
    pub udp_upstream_idle_timeout_seconds: u64,
}

impl Default for AppCoreConfig {
    fn default() -> Self {
        Self {
            kernel: default_kernel(),
            executable_path: None,
            download_url: None,
            working_dir: None,
            socket: None,
            network_probe_urls: default_network_probe_urls(),
            url_test: AppUrlTestConfig::default(),
            udp_upstream_idle_timeout_seconds: default_udp_upstream_idle_timeout_seconds(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppUrlTestConfig {
    #[serde(default = "default_url_test_url")]
    pub url: String,
    #[serde(default = "default_url_test_tolerance_ms")]
    pub tolerance_ms: u64,
}

impl Default for AppUrlTestConfig {
    fn default() -> Self {
        Self {
            url: default_url_test_url(),
            tolerance_ms: default_url_test_tolerance_ms(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppLogConfig {
    #[serde(default = "default_log_level")]
    pub level: String,
    #[serde(default = "default_log_max_entries")]
    pub max_entries: usize,
}

impl Default for AppLogConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            max_entries: default_log_max_entries(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppSystemProxyConfig {
    #[serde(default)]
    pub local_proxy: AppLocalProxyConfig,
    #[serde(default = "default_true")]
    pub cleanup_proxy_on_exit: bool,
    /// Single authoritative bypass rule list used to derive both OS system-proxy
    /// exceptions and TUN excluded CIDRs.
    #[serde(default = "default_bypass_rules")]
    pub bypass_rules: Vec<String>,
    #[serde(default)]
    pub tun: AppTunConfig,
}

impl Default for AppSystemProxyConfig {
    fn default() -> Self {
        Self {
            local_proxy: AppLocalProxyConfig::default(),
            cleanup_proxy_on_exit: true,
            bypass_rules: default_bypass_rules(),
            tun: AppTunConfig::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppLocalProxyConfig {
    #[serde(default = "default_local_proxy_host")]
    pub host: String,
    #[serde(default = "default_local_proxy_port")]
    pub port: u16,
}

impl Default for AppLocalProxyConfig {
    fn default() -> Self {
        Self {
            host: default_local_proxy_host(),
            port: default_local_proxy_port(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppTunConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default = "default_tun_tag")]
    pub tag: String,
    #[serde(default = "default_tun_addr")]
    pub addr: String,
    #[serde(default)]
    pub secondary_addr: Option<String>,
    #[serde(default = "default_tun_mtu")]
    pub mtu: u16,
    /// Positive automatic-route capture set. Empty means full capture.
    #[serde(default)]
    pub include_cidrs: Vec<String>,
    #[serde(default = "default_true")]
    pub dual_stack: bool,
    #[serde(default = "default_true")]
    pub dns_hijack: bool,
    /// An unset setting allows the profile value before the Zero default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sniff: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sniff_override_destination: Option<bool>,
    /// Android per-app VPN routing mode: `"all"` (proxy all apps), `"blacklist"`
    /// (bypass selected apps), or `"whitelist"` (proxy only selected apps).
    #[serde(default = "default_tun_app_bypass_mode")]
    pub app_bypass_mode: String,
    /// Android package names associated with `app_bypass_mode`.
    #[serde(default)]
    pub app_bypass_packages: Vec<String>,
}

impl Default for AppTunConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            name: None,
            tag: default_tun_tag(),
            addr: default_tun_addr(),
            secondary_addr: None,
            mtu: default_tun_mtu(),
            include_cidrs: Vec::new(),
            dual_stack: true,
            dns_hijack: true,
            sniff: None,
            sniff_override_destination: None,
            app_bypass_mode: default_tun_app_bypass_mode(),
            app_bypass_packages: Vec::new(),
        }
    }
}

// ── Patch DTOs ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppConfigPatch {
    pub ui: Option<AppUiConfigPatch>,
    pub startup: Option<AppStartupConfigPatch>,
    pub core: Option<AppCoreConfigPatch>,
    pub logs: Option<AppLogConfigPatch>,
    pub update: Option<ReleasePreferences>,
    pub system_proxy: Option<AppSystemProxyConfigPatch>,
    pub dns: Option<ClientDnsConfig>,
    pub dns_disabled: Option<bool>,
    pub dns_customized: Option<bool>,
    pub hosts: Option<ClientHostsConfig>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUiConfigPatch {
    pub theme: Option<String>,
    pub ui_mode: Option<String>,
    pub language: Option<String>,
    pub sidebar_collapsed: Option<bool>,
    pub hidden_menu_keys: Option<Vec<String>>,
    pub endpoints_menu_visible: Option<Option<bool>>,
    pub traffic_ball_enabled: Option<bool>,
    pub tray_rate_enabled: Option<bool>,
    pub default_route: Option<Option<String>>,
    pub pages: Option<BTreeMap<String, AppUiPageConfig>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppStartupConfigPatch {
    pub auto_start: Option<bool>,
    pub auto_connect: Option<bool>,
    pub mobile_notifications_enabled: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppCoreConfigPatch {
    pub executable_path: Option<Option<String>>,
    pub download_url: Option<Option<String>>,
    pub working_dir: Option<Option<String>>,
    pub socket: Option<Option<String>>,
    pub network_probe_urls: Option<Vec<String>>,
    pub url_test: Option<AppUrlTestConfigPatch>,
    pub udp_upstream_idle_timeout_seconds: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUrlTestConfigPatch {
    pub url: Option<String>,
    pub tolerance_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLogConfigPatch {
    pub level: Option<String>,
    pub max_entries: Option<usize>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppSystemProxyConfigPatch {
    pub local_proxy: Option<AppLocalProxyConfigPatch>,
    pub cleanup_proxy_on_exit: Option<bool>,
    pub bypass_rules: Option<Vec<String>>,
    pub tun: Option<AppTunConfigPatch>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLocalProxyConfigPatch {
    pub host: Option<String>,
    pub port: Option<u16>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppTunConfigPatch {
    pub enabled: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_nullable_string")]
    pub name: Option<Option<String>>,
    pub tag: Option<String>,
    pub addr: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable_string")]
    pub secondary_addr: Option<Option<String>>,
    pub mtu: Option<u16>,
    pub include_cidrs: Option<Vec<String>>,
    pub dual_stack: Option<bool>,
    pub dns_hijack: Option<bool>,
    pub sniff: Option<bool>,
    pub sniff_override_destination: Option<bool>,
    pub app_bypass_mode: Option<String>,
    pub app_bypass_packages: Option<Vec<String>>,
}

fn deserialize_nullable_string<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

// ── Portable Settings Export Bundle ──

pub const CLIENT_SETTINGS_EXPORT_SCHEMA: &str = "znet.client-settings.v2";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClientSettingsBundle {
    pub schema_version: String,
    pub exported_at_unix_ms: u64,
    pub ui: AppUiConfig,
    pub startup: AppStartupConfig,
    pub logs: AppLogConfig,
    pub url_test: AppUrlTestConfig,
    pub udp_upstream_idle_timeout_seconds: u64,
    pub network_probe_urls: Vec<String>,
    pub system_proxy: AppSystemProxyConfig,
    pub dns: ClientDnsConfig,
    pub dns_customized: bool,
    pub dns_disabled: bool,
    #[serde(default)]
    pub hosts: ClientHostsConfig,
}

// ── Defaults ──

fn default_schema_version() -> u32 {
    APP_CONFIG_SCHEMA_VERSION
}

fn default_kernel() -> String {
    "zero".to_string()
}

fn default_true() -> bool {
    true
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_ui_mode() -> String {
    "lite".to_string()
}

fn default_language() -> String {
    "zh-CN".to_string()
}

fn default_hidden_menu_keys() -> Vec<String> {
    vec!["debug".to_string()]
}

fn default_log_level() -> String {
    "info".to_string()
}

fn default_log_max_entries() -> usize {
    500
}

pub fn default_local_proxy_host() -> String {
    "127.0.0.1".to_string()
}

pub fn default_local_proxy_port() -> u16 {
    7890
}

pub fn default_tun_addr() -> String {
    "10.66.0.1/30".to_string()
}

pub fn default_tun_tag() -> String {
    "znet-sink-tun".to_string()
}

pub fn default_tun_mtu() -> u16 {
    1500
}

pub fn default_tun_app_bypass_mode() -> String {
    "all".to_string()
}

pub fn default_url_test_url() -> String {
    "http://www.gstatic.com/generate_204".to_string()
}

pub fn default_url_test_tolerance_ms() -> u64 {
    50
}

pub fn default_udp_upstream_idle_timeout_seconds() -> u64 {
    30
}

pub fn default_proxy_bypass() -> Vec<String> {
    default_bypass_rules()
}

pub fn default_bypass_rules() -> Vec<String> {
    serde_json::from_str(include_str!(
        "../../../src/lib/constants/bypass-defaults.json"
    ))
    .unwrap_or_else(|_| {
        vec![
            "localhost".to_string(),
            "127.0.0.0/8".to_string(),
            "::1/128".to_string(),
            "10.0.0.0/8".to_string(),
            "172.16.0.0/12".to_string(),
            "192.168.0.0/16".to_string(),
        ]
    })
}

pub fn default_network_probe_urls() -> Vec<String> {
    vec![
        "http://ip-api.com/json/?fields=status,message,country,regionName,city,isp,query"
            .to_string(),
        "https://ipinfo.io/json".to_string(),
        "https://httpbin.org/ip".to_string(),
    ]
}

#[cfg(test)]
mod android_tun_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn v2_tun_defaults_and_explicit_android_settings_round_trip() {
        let default = AppConfig::default().system_proxy.tun;
        assert_eq!(default.app_bypass_mode, "all");
        assert!(default.app_bypass_packages.is_empty());
        assert_eq!(default.sniff, None);
        assert_eq!(default.sniff_override_destination, None);

        let app: AppConfig = serde_json::from_value(json!({"systemProxy": {"tun": {
            "appBypassMode": "whitelist",
            "appBypassPackages": ["com.android.chrome"],
            "sniff": false,
            "sniffOverrideDestination": false,
        }}}))
        .unwrap();
        let tun = &app.system_proxy.tun;
        assert_eq!(tun.app_bypass_mode, "whitelist");
        assert_eq!(tun.app_bypass_packages, vec!["com.android.chrome"]);
        assert_eq!(tun.sniff, Some(false));
        assert_eq!(tun.sniff_override_destination, Some(false));
        let reloaded: AppConfig =
            serde_json::from_value(serde_json::to_value(&app).unwrap()).unwrap();
        assert_eq!(app, reloaded);
    }
}
