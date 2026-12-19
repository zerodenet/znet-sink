//! Android application installation is separate from kernel/plugin installation.
use crate::{
    errors::{AppError, AppResult},
    models::mobile_release::*,
    state::app_state::AppState,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_znet_native_io::{AppUpdateRequest, AppUpdateSnapshot, NativeIoExt};

pub(crate) fn read(
    app: &AppHandle,
    action: &str,
    operation_id: Option<String>,
) -> AppResult<AppUpdateSnapshot> {
    run(app, AppUpdateRequest::action(action, operation_id))
}

pub(crate) fn download(
    app: &AppHandle,
    channel: MobileReleaseChannel,
    tag: &str,
    asset_id: &str,
    expected_sha256: &str,
    operation_id: String,
) -> AppResult<AppUpdateSnapshot> {
    if !cfg!(target_os = "android") {
        return Err(AppError::invalid_argument("当前平台没有 Android 安装器"));
    }
    let state = app.state::<AppState>();
    // Re-read authoritative catalog; never trust a URL, checksum, version or path supplied by a page.
    let catalog =
        super::mobile_release::catalog(state.inner(), MobileReleaseSource::Client, channel)?;
    let release = catalog
        .releases
        .iter()
        .find(|r| r.tag_name == tag)
        .ok_or_else(|| AppError::invalid_argument("发行版本已变化，请重新读取目录"))?;
    let asset = release
        .android_assets
        .iter()
        .find(|a| a.asset_id == asset_id && a.sha256 == expected_sha256)
        .ok_or_else(|| AppError::invalid_argument("APK 资产或摘要已变化，请重新审阅"))?;
    let mut request = AppUpdateRequest::action("download", Some(operation_id));
    request.asset_url = Some(asset.url.clone());
    request.asset_name = Some(asset.name.clone());
    request.sha256 = Some(asset.sha256.clone());
    request.size_bytes = Some(asset.size_bytes.clone());
    request.version = Some(release.version.clone());
    run(app, request)
}
fn run(app: &AppHandle, request: AppUpdateRequest) -> AppResult<AppUpdateSnapshot> {
    if !request.valid() {
        return Err(AppError::invalid_argument("安装操作身份或参数无效"));
    }
    app.native_io()
        .app_update(&request)
        .map_err(|_| AppError::internal("Android 更新回执未确认；请核对原操作，不要自动重放"))
}

pub(crate) fn kernel(
    app: &AppHandle,
    action: &str,
    value: Option<String>,
    channel: Option<MobileReleaseChannel>,
    expected_sha256: Option<String>,
) -> AppResult<serde_json::Value> {
    let invalid = || AppError::invalid_argument("内核操作或安装包无效，请重新检查");
    let mut request = std::collections::BTreeMap::from([("action", action.to_owned())]);
    match (action, value.as_deref()) {
        ("status" | "capture", None) => {}
        ("configure", Some(mode @ ("auto" | "tun" | "http"))) => {
            request.insert("value", mode.to_owned());
        }
        (
            "select",
            Some(
                source @ ("bundled"
                | "plugin:org.zerodenet.znetsink.kernel"
                | "plugin:org.zerodenet.znetsink.kernel.debug"),
            ),
        ) => {
            request.insert("value", source.to_owned());
        }
        ("install", Some(id)) => {
            let state = app.state::<AppState>();
            let catalog = super::mobile_release::catalog(
                state.inner(),
                MobileReleaseSource::Kernel,
                channel.ok_or_else(invalid)?,
            )?;
            let (version, asset) = catalog
                .releases
                .iter()
                .find_map(|release| {
                    release
                        .android_assets
                        .iter()
                        .find(|asset| {
                            asset.asset_id == id
                                && Some(asset.sha256.as_str()) == expected_sha256.as_deref()
                        })
                        .map(|asset| (&release.version, asset))
                })
                .ok_or_else(invalid)?;
            request.insert("version", version.clone());
            request.insert("url", asset.url.clone());
            request.insert("sha256", asset.sha256.clone());
            request.insert("size", asset.size_bytes.clone());
        }
        _ => return Err(invalid()),
    }
    app.native_io()
        .kernel_manager(request)
        .map_err(|_| AppError::internal("内核操作未确认，请检查签名、安装权限和当前状态"))
}
