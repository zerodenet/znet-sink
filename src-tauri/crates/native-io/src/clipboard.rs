//! Host-only Android native clipboard boundary backed by `ClipboardManager`.
use crate::policy::{Error, Result};
use serde::{Deserialize, Serialize};

pub const MAX_CLIPBOARD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardReadStatus {
    Ok,
    Empty,
    Denied,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipboardReadResult {
    pub status: ClipboardReadStatus,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl ClipboardReadResult {
    pub fn validated(self) -> Result<Self> {
        if self.text.len() > MAX_CLIPBOARD_BYTES {
            return Err(Error::InvalidReceipt("clipboard_text_exceeds_budget"));
        }
        if let Some(reason) = &self.reason {
            if !is_valid_reason_token(reason) {
                return Err(Error::InvalidReceipt("invalid_clipboard_reason"));
            }
        }
        match self.status {
            ClipboardReadStatus::Ok => {
                if self.text.trim().is_empty() {
                    return Err(Error::InvalidReceipt("clipboard_ok_without_text"));
                }
            }
            ClipboardReadStatus::Empty
            | ClipboardReadStatus::Denied
            | ClipboardReadStatus::Unsupported => {
                if !self.text.is_empty() {
                    return Err(Error::InvalidReceipt("clipboard_non_ok_with_text"));
                }
            }
        }
        Ok(self)
    }
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClipboardWriteRequest<'a> {
    pub text: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipboardWriteResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl ClipboardWriteResult {
    pub fn validated(self) -> Result<Self> {
        if let Some(reason) = &self.reason {
            if !is_valid_reason_token(reason) {
                return Err(Error::InvalidReceipt("invalid_clipboard_write_reason"));
            }
        }
        Ok(self)
    }
}

fn is_valid_reason_token(reason: &str) -> bool {
    !reason.is_empty()
        && reason.len() <= 96
        && reason
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_read_result_validates_statuses_and_rejects_unknown_fields() {
        let ok: ClipboardReadResult =
            serde_json::from_str(r#"{"status":"ok","text":"https://example.com/sub"}"#).unwrap();
        assert_eq!(ok.clone().validated().unwrap(), ok);

        let empty: ClipboardReadResult =
            serde_json::from_str(r#"{"status":"empty","text":""}"#).unwrap();
        assert!(empty.validated().is_ok());

        let denied: ClipboardReadResult =
            serde_json::from_str(r#"{"status":"denied","text":"","reason":"window-not-focused"}"#)
                .unwrap();
        assert!(denied.validated().is_ok());

        let bad_ok: ClipboardReadResult =
            serde_json::from_str(r#"{"status":"ok","text":"   "}"#).unwrap();
        assert!(bad_ok.validated().is_err());

        let bad_empty: ClipboardReadResult =
            serde_json::from_str(r#"{"status":"empty","text":"leak"}"#).unwrap();
        assert!(bad_empty.validated().is_err());

        let bad_reason: ClipboardReadResult = serde_json::from_str(
            r#"{"status":"denied","text":"","reason":"https://secret/?token=1"}"#,
        )
        .unwrap();
        assert!(bad_reason.validated().is_err());

        assert!(serde_json::from_str::<ClipboardReadResult>(
            r#"{"status":"empty","text":"","extra":true}"#
        )
        .is_err());
    }

    #[test]
    fn clipboard_write_payloads_serialize_strictly() {
        let req = serde_json::to_string(&ClipboardWriteRequest { text: "hello" }).unwrap();
        assert_eq!(req, r#"{"text":"hello"}"#);

        let ok: ClipboardWriteResult = serde_json::from_str(r#"{"ok":true}"#).unwrap();
        assert!(ok.validated().unwrap().ok);

        let denied: ClipboardWriteResult =
            serde_json::from_str(r#"{"ok":false,"reason":"clipboard-write-denied"}"#).unwrap();
        assert!(!denied.validated().unwrap().ok);

        assert!(serde_json::from_str::<ClipboardWriteResult>(r#"{"ok":true,"extra":1}"#).is_err());
    }
}
