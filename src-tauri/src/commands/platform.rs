use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;
#[cfg(target_os = "android")]
use tauri_plugin_znet_native_io::NativeIoExt;
use znet_client_core::capability::Permission;

use crate::{
    errors::{AppError, AppResult},
    state::app_state::AppState,
};

const MAX_CLIPBOARD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformClipboardReadResponse {
    pub status: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl PlatformClipboardReadResponse {
    #[cfg(any(not(target_os = "android"), test))]
    fn ok(text: String) -> Self {
        Self {
            status: "ok".into(),
            text,
            reason: None,
        }
    }

    #[cfg(any(not(target_os = "android"), test))]
    fn empty() -> Self {
        Self {
            status: "empty".into(),
            text: String::new(),
            reason: None,
        }
    }

    fn denied(reason: impl Into<String>) -> Self {
        Self {
            status: "denied".into(),
            text: String::new(),
            reason: Some(reason.into()),
        }
    }
}

#[cfg(any(not(target_os = "android"), test))]
fn classify_desktop_clipboard_read(
    result: Result<String, String>,
) -> PlatformClipboardReadResponse {
    match result {
        Ok(text) => {
            if text.trim().is_empty() {
                PlatformClipboardReadResponse::empty()
            } else if text.len() > MAX_CLIPBOARD_BYTES {
                PlatformClipboardReadResponse::denied("clipboard-too-large")
            } else {
                PlatformClipboardReadResponse::ok(text)
            }
        }
        Err(message) => {
            let lower = message.to_ascii_lowercase();
            if lower.contains("empty")
                || lower.contains("not available in the requested format")
                || lower.contains("no content")
            {
                PlatformClipboardReadResponse::empty()
            } else {
                PlatformClipboardReadResponse::denied("clipboard-read-failed")
            }
        }
    }
}

fn execute<T>(
    state: &AppState,
    capability: &str,
    scope: &str,
    bytes: usize,
    work: impl FnOnce() -> AppResult<T>,
) -> AppResult<T> {
    let permission = Permission::new(capability, scope);
    let lease = znet_client_capabilities::host::operation(
        state.capabilities(),
        &format!("builtin.platform:{capability}"),
        permission.clone(),
        1,
        bytes.max(1),
        Duration::from_secs(15),
    )
    .map_err(capability_error)?;
    let mut failure = None;
    lease
        .execute(&permission, || {
            work().map(|value| (value, bytes)).map_err(|error| {
                failure = Some(error);
                znet_client_core::capability::Error::Transport
            })
        })
        .and_then(|resource| resource.take(&lease))
        .map_err(|error| failure.unwrap_or_else(|| capability_error(error)))
}

fn capability_error(error: znet_client_core::capability::Error) -> AppError {
    AppError::internal(format!("平台操作被客户端能力策略拒绝：{error}"))
}

#[tauri::command]
pub fn platform_open_url(app: AppHandle, state: State<'_, AppState>, url: String) -> AppResult<()> {
    if !matches!(
        znet_client_capabilities::network::origin(&url),
        Ok(origin) if origin.starts_with("https://") || origin.starts_with("http://")
    ) {
        return Err(AppError::invalid_argument("只能打开有效的 HTTP(S) 地址"));
    }
    execute(
        state.inner(),
        "platform.open-url",
        "external",
        url.len(),
        || {
            app.opener()
                .open_url(url, None::<String>)
                .map_err(|error| AppError::internal(format!("无法打开浏览器：{error}")))
        },
    )
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub fn platform_open_path(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<()> {
    let path = std::path::PathBuf::from(path);
    if !path.is_absolute() {
        return Err(AppError::invalid_argument("只能打开绝对路径"));
    }
    let scope = path.to_string_lossy().to_string();
    execute(
        state.inner(),
        "platform.open-path",
        &scope,
        scope.len(),
        || {
            app.opener()
                .open_path(path.to_string_lossy().to_string(), None::<String>)
                .map_err(|error| AppError::internal(format!("无法打开路径：{error}")))
        },
    )
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub fn platform_reveal_path(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<()> {
    let path = std::path::PathBuf::from(path);
    if !path.is_absolute() {
        return Err(AppError::invalid_argument("只能定位绝对路径"));
    }
    let scope = path.to_string_lossy().to_string();
    execute(
        state.inner(),
        "platform.reveal-path",
        &scope,
        scope.len(),
        || {
            app.opener()
                .reveal_item_in_dir(path)
                .map_err(|error| AppError::internal(format!("无法在目录中定位文件：{error}")))
        },
    )
}

#[tauri::command]
pub async fn platform_clipboard_read(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<PlatformClipboardReadResponse> {
    execute(state.inner(), "platform.clipboard-read", "text", 1, || {
        Ok(())
    })?;
    #[cfg(target_os = "android")]
    {
        let native =
            tauri::async_runtime::spawn_blocking(move || app.native_io().read_clipboard_text())
                .await
                .map_err(|_| AppError::internal("读取系统剪贴板未完成"))?;
        match native {
            Ok(result) => Ok(PlatformClipboardReadResponse {
                status: match result.status {
                    tauri_plugin_znet_native_io::ClipboardReadStatus::Ok => "ok".into(),
                    tauri_plugin_znet_native_io::ClipboardReadStatus::Empty => "empty".into(),
                    tauri_plugin_znet_native_io::ClipboardReadStatus::Denied => "denied".into(),
                    tauri_plugin_znet_native_io::ClipboardReadStatus::Unsupported => {
                        "unsupported".into()
                    }
                },
                text: result.text,
                reason: result.reason,
            }),
            Err(_) => Ok(PlatformClipboardReadResponse::denied(
                "clipboard-read-failed",
            )),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let raw = app
            .clipboard()
            .read_text()
            .map_err(|error| error.to_string());
        Ok(classify_desktop_clipboard_read(raw))
    }
}

#[tauri::command]
pub async fn platform_clipboard_write(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> AppResult<()> {
    if text.len() > MAX_CLIPBOARD_BYTES {
        return Err(AppError::invalid_argument("剪贴板内容超过 8 MiB 限制"));
    }
    execute(
        state.inner(),
        "platform.clipboard-write",
        "text",
        text.len(),
        || Ok(()),
    )?;
    #[cfg(target_os = "android")]
    {
        let app_clone = app.clone();
        let text_clone = text.clone();
        let native = tauri::async_runtime::spawn_blocking(move || {
            app_clone.native_io().write_clipboard_text(&text_clone)
        })
        .await
        .map_err(|_| AppError::internal("写入系统剪贴板未完成"))?;
        match native {
            Ok(receipt) if receipt.ok => return Ok(()),
            Ok(receipt) => {
                let reason = receipt
                    .reason
                    .unwrap_or_else(|| "clipboard-write-failed".into());
                return Err(AppError::internal(format!(
                    "系统拒绝了剪贴板写入：{reason}"
                )));
            }
            Err(tauri_plugin_znet_native_io::Error::Unavailable) => {}
            Err(_) => {
                return Err(AppError::internal("写入系统剪贴板失败"));
            }
        }
    }
    app.clipboard()
        .write_text(text)
        .map_err(|error| AppError::internal(format!("系统拒绝了剪贴板写入：{error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_clipboard_read_classification_distinguishes_ok_empty_and_denied() {
        assert_eq!(
            classify_desktop_clipboard_read(Ok("https://example.com/sub".into())),
            PlatformClipboardReadResponse::ok("https://example.com/sub".into())
        );
        assert_eq!(
            classify_desktop_clipboard_read(Ok("   \n\t ".into())),
            PlatformClipboardReadResponse::empty()
        );
        assert_eq!(
            classify_desktop_clipboard_read(Err(
                "The clipboard contents were not available in the requested format or the clipboard is empty.".into()
            )),
            PlatformClipboardReadResponse::empty()
        );
        assert_eq!(
            classify_desktop_clipboard_read(Err("access denied by policy".into())),
            PlatformClipboardReadResponse::denied("clipboard-read-failed")
        );
        assert_eq!(
            classify_desktop_clipboard_read(Ok("x".repeat(MAX_CLIPBOARD_BYTES + 1))),
            PlatformClipboardReadResponse::denied("clipboard-too-large")
        );
    }

    #[test]
    fn platform_clipboard_read_response_serializes_cleanly() {
        let json = serde_json::to_value(PlatformClipboardReadResponse::empty()).unwrap();
        assert_eq!(json, serde_json::json!({ "status": "empty", "text": "" }));

        let denied =
            serde_json::to_value(PlatformClipboardReadResponse::denied("window-not-focused"))
                .unwrap();
        assert_eq!(
            denied,
            serde_json::json!({
                "status": "denied",
                "text": "",
                "reason": "window-not-focused"
            })
        );
    }
}
