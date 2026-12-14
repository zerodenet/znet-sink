//! Host-only Android runtime permission check, request, and system settings bridge.
use crate::policy::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimePermission {
    Camera,
    Notifications,
}

impl RuntimePermission {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Notifications => "notifications",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "camera" => Ok(Self::Camera),
            "notifications" => Ok(Self::Notifications),
            _ => Err(Error::InvalidRequest("unsupported_runtime_permission")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimePermissionStatus {
    Granted,
    Prompt,
    Denied,
    PermanentlyDenied,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimePermissionResult {
    pub permission: String,
    pub status: RuntimePermissionStatus,
    pub can_ask_again: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl RuntimePermissionResult {
    pub fn unsupported(permission: RuntimePermission) -> Self {
        Self {
            permission: permission.as_str().to_string(),
            status: RuntimePermissionStatus::Unsupported,
            can_ask_again: false,
            reason: None,
        }
    }

    pub fn validated(self, expected: RuntimePermission) -> Result<Self> {
        if self.permission != expected.as_str() {
            return Err(Error::InvalidReceipt("mismatched_runtime_permission"));
        }
        if let Some(reason) = &self.reason {
            if reason.is_empty()
                || reason.len() > 96
                || !reason
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                return Err(Error::InvalidReceipt("invalid_permission_reason"));
            }
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppSettingsTarget {
    AppDetails,
    Notifications,
    UnknownSources,
}

impl AppSettingsTarget {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppDetails => "app_details",
            Self::Notifications => "notifications",
            Self::UnknownSources => "unknown_sources",
        }
    }

    pub fn parse_optional(raw: Option<&str>) -> Result<Self> {
        match raw.map(str::trim) {
            None | Some("") | Some("app_details") => Ok(Self::AppDetails),
            Some("notifications") => Ok(Self::Notifications),
            Some("unknown_sources") => Ok(Self::UnknownSources),
            Some(_) => Err(Error::InvalidRequest("invalid_app_settings_target")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenAppSettingsResult {
    pub opened: bool,
    pub target: AppSettingsTarget,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RuntimePermissionRequest<'a> {
    pub permission: &'a str,
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenAppSettingsRequest<'a> {
    pub target: &'a str,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_permission_parsing_is_strict() {
        assert_eq!(
            RuntimePermission::parse("camera").unwrap(),
            RuntimePermission::Camera
        );
        assert_eq!(
            RuntimePermission::parse("NOTIFICATIONS").unwrap(),
            RuntimePermission::Notifications
        );
        assert!(RuntimePermission::parse("storage").is_err());
        assert!(RuntimePermission::parse("").is_err());

        assert_eq!(
            AppSettingsTarget::parse_optional(None).unwrap(),
            AppSettingsTarget::AppDetails
        );
        assert_eq!(
            AppSettingsTarget::parse_optional(Some("notifications")).unwrap(),
            AppSettingsTarget::Notifications
        );
        assert_eq!(
            AppSettingsTarget::parse_optional(Some("unknown_sources")).unwrap(),
            AppSettingsTarget::UnknownSources
        );
        assert!(AppSettingsTarget::parse_optional(Some("wifi")).is_err());
    }

    #[test]
    fn permission_results_validate_and_reject_unknown_fields() {
        for (raw, expected_status, expected_ask) in [
            (
                r#"{"permission":"camera","status":"granted","canAskAgain":false}"#,
                RuntimePermissionStatus::Granted,
                false,
            ),
            (
                r#"{"permission":"camera","status":"prompt","canAskAgain":true}"#,
                RuntimePermissionStatus::Prompt,
                true,
            ),
            (
                r#"{"permission":"camera","status":"denied","canAskAgain":true}"#,
                RuntimePermissionStatus::Denied,
                true,
            ),
            (
                r#"{"permission":"camera","status":"permanently_denied","canAskAgain":false}"#,
                RuntimePermissionStatus::PermanentlyDenied,
                false,
            ),
        ] {
            let parsed: RuntimePermissionResult = serde_json::from_str(raw).unwrap();
            let validated = parsed.validated(RuntimePermission::Camera).unwrap();
            assert_eq!(validated.status, expected_status);
            assert_eq!(validated.can_ask_again, expected_ask);
        }

        let mismatched: RuntimePermissionResult = serde_json::from_str(
            r#"{"permission":"notifications","status":"granted","canAskAgain":false}"#,
        )
        .unwrap();
        assert!(mismatched.validated(RuntimePermission::Camera).is_err());

        assert!(serde_json::from_str::<RuntimePermissionResult>(
            r#"{"permission":"camera","status":"granted","canAskAgain":false,"extra":1}"#
        )
        .is_err());

        let opened: OpenAppSettingsResult =
            serde_json::from_str(r#"{"opened":true,"target":"app_details"}"#).unwrap();
        assert!(opened.opened);
        assert_eq!(opened.target, AppSettingsTarget::AppDetails);

        let req = serde_json::to_string(&RuntimePermissionRequest {
            permission: RuntimePermission::Camera.as_str(),
        })
        .unwrap();
        assert_eq!(req, r#"{"permission":"camera"}"#);

        let settings_req = serde_json::to_string(&OpenAppSettingsRequest {
            target: AppSettingsTarget::Notifications.as_str(),
        })
        .unwrap();
        assert_eq!(settings_req, r#"{"target":"notifications"}"#);
    }
}
