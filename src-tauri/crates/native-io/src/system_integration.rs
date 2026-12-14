//! Host-only Android system integration boundary (boot auto-start, battery optimization, OEM helpers, and system bars).
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MobileSystemIntegrationStatus {
    pub auto_start_supported: bool,
    pub auto_start_enabled: bool,
    #[serde(default)]
    pub auto_start_background_launch_restricted: bool,
    pub battery_optimization_supported: bool,
    pub ignoring_battery_optimizations: bool,
    #[serde(default)]
    pub oem_auto_start_settings_supported: bool,
    #[serde(default)]
    pub oem_battery_settings_supported: bool,
    #[serde(default)]
    pub oem_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_dark_mode: Option<bool>,
}

impl MobileSystemIntegrationStatus {
    pub const fn unsupported() -> Self {
        Self {
            auto_start_supported: false,
            auto_start_enabled: false,
            auto_start_background_launch_restricted: false,
            battery_optimization_supported: false,
            ignoring_battery_optimizations: false,
            oem_auto_start_settings_supported: false,
            oem_battery_settings_supported: false,
            oem_label: None,
            system_dark_mode: None,
        }
    }

    pub fn valid(&self) -> bool {
        self.oem_label.as_ref().is_none_or(|label| {
            !label.is_empty()
                && label.len() <= 32
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" _-".contains(&b))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsOpenTarget {
    Oem,
    SystemBattery,
    AppDetails,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetAutoStartRequest {
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetAutoStartResult {
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenBatterySettingsResult {
    pub opened: bool,
    pub ignoring: bool,
    pub target: SettingsOpenTarget,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenSettingsResult {
    pub opened: bool,
    pub target: SettingsOpenTarget,
}

pub fn is_valid_hex_bar_color(color: &str) -> bool {
    let bytes = color.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSystemBarStyleRequest<'a> {
    pub dark: bool,
    pub bar_color: &'a str,
    pub nav_bar_color: &'a str,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SetSystemBarStyleResponse {
    pub applied: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_status_reports_all_false() {
        let status = MobileSystemIntegrationStatus::unsupported();
        assert!(status.valid());
        assert_eq!(
            status,
            MobileSystemIntegrationStatus {
                auto_start_supported: false,
                auto_start_enabled: false,
                auto_start_background_launch_restricted: false,
                battery_optimization_supported: false,
                ignoring_battery_optimizations: false,
                oem_auto_start_settings_supported: false,
                oem_battery_settings_supported: false,
                oem_label: None,
                system_dark_mode: None,
            }
        );
    }

    #[test]
    fn system_integration_payloads_use_camel_case_and_reject_unknown_fields() {
        let status: MobileSystemIntegrationStatus = serde_json::from_str(
            r#"{"autoStartSupported":true,"autoStartEnabled":true,"autoStartBackgroundLaunchRestricted":true,"batteryOptimizationSupported":true,"ignoringBatteryOptimizations":false,"oemAutoStartSettingsSupported":true,"oemBatterySettingsSupported":true,"oemLabel":"MIUI","systemDarkMode":true}"#,
        )
        .unwrap();
        assert!(status.valid());
        assert!(status.auto_start_supported);
        assert!(status.auto_start_enabled);
        assert!(status.auto_start_background_launch_restricted);
        assert!(status.battery_optimization_supported);
        assert!(!status.ignoring_battery_optimizations);
        assert!(status.oem_auto_start_settings_supported);
        assert!(status.oem_battery_settings_supported);
        assert_eq!(status.oem_label.as_deref(), Some("MIUI"));
        assert_eq!(status.system_dark_mode, Some(true));
        let serialized_status = serde_json::to_string(&status).unwrap();
        assert!(serialized_status.contains(r#""systemDarkMode":true"#));
        let serialized_unsupported =
            serde_json::to_string(&MobileSystemIntegrationStatus::unsupported()).unwrap();
        assert!(!serialized_unsupported.contains("systemDarkMode"));
        assert!(serde_json::from_str::<MobileSystemIntegrationStatus>(
            r#"{"autoStartSupported":true,"autoStartEnabled":false,"batteryOptimizationSupported":true,"ignoringBatteryOptimizations":false,"extra":1}"#,
        )
        .is_err());

        let mut bad_label = status.clone();
        bad_label.oem_label = Some("https://evil/?token=1".into());
        assert!(!bad_label.valid());

        let req = serde_json::to_string(&SetAutoStartRequest { enabled: true }).unwrap();
        assert_eq!(req, r#"{"enabled":true}"#);

        let auto_start: SetAutoStartResult = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(auto_start.enabled);
        assert!(
            serde_json::from_str::<SetAutoStartResult>(r#"{"enabled":true,"extra":1}"#).is_err()
        );

        let battery: OpenBatterySettingsResult =
            serde_json::from_str(r#"{"opened":true,"ignoring":false,"target":"system_battery"}"#)
                .unwrap();
        assert!(battery.opened);
        assert!(!battery.ignoring);
        assert_eq!(battery.target, SettingsOpenTarget::SystemBattery);
        assert!(serde_json::from_str::<OpenBatterySettingsResult>(
            r#"{"opened":true,"ignoring":false,"target":"unknown"}"#,
        )
        .is_err());
        assert!(serde_json::from_str::<OpenBatterySettingsResult>(
            r#"{"opened":true,"ignoring":false}"#,
        )
        .is_err());
        assert!(serde_json::from_str::<OpenBatterySettingsResult>(
            r#"{"opened":true,"ignoring":false,"target":"oem","extra":1}"#,
        )
        .is_err());

        let oem_open: OpenSettingsResult =
            serde_json::from_str(r#"{"opened":true,"target":"app_details"}"#).unwrap();
        assert!(oem_open.opened);
        assert_eq!(oem_open.target, SettingsOpenTarget::AppDetails);
        assert!(serde_json::from_str::<OpenSettingsResult>(r#"{"opened":true}"#).is_err());
        assert!(serde_json::from_str::<OpenSettingsResult>(
            r#"{"opened":true,"target":"oem","extra":1}"#
        )
        .is_err());
    }

    #[test]
    fn bar_color_validation_and_system_bar_payloads_are_strict() {
        for valid in ["#000000", "#FFFFFF", "#F2F2F7", "#1a2b3c", "#AbCdEf"] {
            assert!(is_valid_hex_bar_color(valid), "expected valid: {valid}");
        }
        for invalid in [
            "",
            "#FFF",
            "#12345",
            "#1234567",
            "#12345678",
            "F2F2F7",
            "#GGGGGG",
            "#12345G",
            "#123456\n",
            "rgb(0,0,0)",
        ] {
            assert!(
                !is_valid_hex_bar_color(invalid),
                "expected invalid: {invalid}"
            );
        }

        let req = serde_json::to_string(&SetSystemBarStyleRequest {
            dark: true,
            bar_color: "#0A0A0C",
            nav_bar_color: "#151518",
        })
        .unwrap();
        assert_eq!(
            req,
            r##"{"dark":true,"barColor":"#0A0A0C","navBarColor":"#151518"}"##
        );

        let resp: SetSystemBarStyleResponse = serde_json::from_str(r#"{"applied":true}"#).unwrap();
        assert!(resp.applied);
        assert!(
            serde_json::from_str::<SetSystemBarStyleResponse>(r#"{"applied":true,"extra":1}"#)
                .is_err()
        );
    }
}
