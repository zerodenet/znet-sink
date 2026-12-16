use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};

use super::data_dir;
use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppCoreConfig;
use crate::models::kernel_version::{
    KernelDownloadProgress, KernelInstallResult, KernelRelease, KernelVersionDetect,
    KernelVersionList, ReleaseChannel,
};
use crate::models::logs::{LogLevel, LogSource};
use crate::services::{common, core_config};

const GITHUB_RELEASES_URL: &str =
    "https://api.github.com/repos/zerodenet/core/releases?per_page=30";
const PROGRESS_EVENT: &str = "kernel:download-progress";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600); // 10 min for large archives
const RUNTIME_MANIFEST_FILE: &str = ".znet-sink-zero-runtime.json";

mod install;
pub(crate) mod manifest;
mod preflight;
pub(crate) mod transaction;
pub use install::PreparedKernelInstall;

pub fn report_install_stage(
    app: &AppHandle,
    version: &str,
    stage: crate::models::kernel_version::KernelInstallStage,
) {
    let _ = app.emit(
        "kernel:install-progress",
        crate::models::kernel_version::KernelInstallProgress { version, stage },
    );
}

struct KernelInstallWorkspace {
    root: PathBuf,
}

impl KernelInstallWorkspace {
    fn create() -> AppResult<Self> {
        let parent = data_dir()?.join("kernel-install");
        fs::create_dir_all(&parent).map_err(|e| {
            AppError::internal(format!("failed to create kernel install workspace: {e}"))
        })?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| {
                AppError::internal(format!("failed to create kernel install workspace id: {e}"))
            })?
            .as_nanos();
        let root = parent.join(format!("{}-{nonce}", std::process::id()));
        fs::create_dir(&root).map_err(|e| {
            AppError::internal(format!("failed to create kernel install workspace: {e}"))
        })?;
        Ok(Self { root })
    }
}

impl Drop for KernelInstallWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn list_available_versions(
    manager: &znet_client_core::capability::Manager,
) -> AppResult<KernelVersionList> {
    let lease = znet_client_capabilities::host::network(
        manager,
        "builtin.kernel.catalog",
        "network.get",
        1,
        4 * 1024 * 1024,
        Duration::from_secs(30),
    )
    .map_err(network_error)?;
    let response = znet_client_capabilities::network::get(
        &lease,
        GITHUB_RELEASES_URL,
        "znet-sink",
        4 * 1024 * 1024,
        &[],
    )
    .and_then(|resource| resource.take(&lease))
    .map_err(network_error)?;

    if !(200..300).contains(&response.status) {
        return Err(AppError::internal(format!(
            "failed to fetch releases: HTTP {}",
            response.status
        )));
    }
    let releases_json: Vec<serde_json::Value> = serde_json::from_slice(&response.body)
        .map_err(|e| AppError::internal(format!("failed to parse releases: {e}")))?;

    let platform_asset = platform_asset_name();
    let mut versions: Vec<KernelRelease> = releases_json
        .into_iter()
        .filter_map(|release| parse_release(&release, platform_asset))
        .collect();

    versions.sort_by(|a, b| {
        b.published_at_unix_ms
            .unwrap_or(0)
            .cmp(&a.published_at_unix_ms.unwrap_or(0))
    });

    Ok(KernelVersionList { versions })
}

pub fn prepare_version(
    manager: &znet_client_core::capability::Manager,
    version: String,
    download_url: String,
    expected_sha256: Option<String>,
    install_dir: Option<String>,
    app: AppHandle,
) -> AppResult<PreparedKernelInstall> {
    crate::mobile_host::require_desktop_runtime("kernel_install_version")?;
    let dir = resolve_install_dir(install_dir)?;
    fs::create_dir_all(&dir)
        .map_err(|e| AppError::internal(format!("failed to create install dir: {e}")))?;
    let workspace = KernelInstallWorkspace::create()?;

    // Log install attempt so user can trace in LogPanel
    {
        let state = app.state::<crate::state::app_state::AppState>();
        let _ = crate::services::logs::append_entry(
            &state,
            LogSource::App,
            LogLevel::Info,
            format!("kernel install: v{version} → {}", dir.display()),
            None,
        );
    }

    let ext = if download_url.contains(".tar.gz") {
        "tar.gz"
    } else {
        "zip"
    };
    let temp_file = workspace.root.join(format!("zero-download.{ext}"));

    // Resolve verification metadata: prefer Zero's official `release-manifest.json`
    // (archive sha256 + extracted binary_name + binary_sha256) and fall back to
    // legacy `.sha256` / `checksums.txt` when installing older releases.
    let asset_name_hint = download_url
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| platform_asset_name());
    let explicit_sha256 = expected_sha256
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    let verification = fetch_release_verification(
        manager,
        &version,
        &download_url,
        asset_name_hint,
        explicit_sha256.as_deref(),
    )?;
    let expected_sha256 = verification.archive_sha256;
    let expected_binary_sha256 = verification.binary_sha256;
    let manifest_binary_name = verification.binary_name;

    let identity = format!(
        "kernel:{version}:{asset_name_hint}:{}",
        expected_sha256.as_deref().unwrap_or("unverified")
    );
    let download = super::download::fetch(
        manager,
        &download_url,
        &identity,
        &super::download::NetworkOptions {
            timeout: DOWNLOAD_TIMEOUT,
            allowed_https_hosts: vec!["github.com".into(), ".githubusercontent.com".into()],
            ..Default::default()
        },
        |progress| {
            let _ = app.emit(
                PROGRESS_EVENT,
                KernelDownloadProgress {
                    version: version.clone(),
                    bytes_downloaded: progress.bytes_downloaded,
                    bytes_total: progress.bytes_total,
                    percent: progress
                        .bytes_total
                        .filter(|total| *total > 0)
                        .map(|total| progress.bytes_downloaded as f64 / total as f64 * 100.0),
                    state: progress.state,
                    attempt: progress.attempt,
                },
            );
        },
    )?;
    report_install_stage(
        &app,
        &version,
        crate::models::kernel_version::KernelInstallStage::Validating,
    );
    let mut file = fs::File::open(&download.path).map_err(|e| AppError::internal(e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut chunk = [0; 64 * 1024];
    loop {
        let count = file
            .read(&mut chunk)
            .map_err(|e| AppError::internal(e.to_string()))?;
        if count == 0 {
            break;
        }
        hasher.update(&chunk[..count]);
    }
    drop(file);
    let hash_hex = format!("{:x}", hasher.finalize());
    let checksum_verified = if let Some(expected) = &expected_sha256 {
        if !hash_hex.eq_ignore_ascii_case(expected) {
            download.discard()?;
            return Err(AppError::internal(
                "内核包校验失败，已清除损坏缓存，请重新下载",
            ));
        }
        true
    } else {
        false
    };
    fs::copy(&download.path, &temp_file)
        .map_err(|e| AppError::internal(format!("failed to stage download: {e}")))?;
    // Verified cache survives an interrupted installation. Its identity includes
    // version/platform/checksum and it is validated again before every install.
    drop(download);

    let staging = workspace.root.join("staging");
    fs::create_dir(&staging)
        .map_err(|e| AppError::internal(format!("failed to create staging dir: {e}")))?;
    extract_archive(&temp_file, &staging)?;

    let default_executable_name = if cfg!(windows) { "zero.exe" } else { "zero" };
    let executable_name = manifest_binary_name
        .as_deref()
        .unwrap_or(default_executable_name);

    // The archive may contain the binary directly or nested inside a
    // subdirectory (e.g. zero-windows-x86_64/zero.exe).  Search for it.
    let staged_binary = find_file_recursive(&staging, executable_name).ok_or_else(|| {
        AppError::internal(format!(
            "extracted but could not find '{}' in staging directory",
            executable_name
        ))
    })?;
    if let Some(expected_bin_sha) = expected_binary_sha256.as_deref() {
        manifest::verify_file_sha256(&staged_binary, expected_bin_sha, "解压后的内核二进制")?;
    }
    let staged_bundle_dir = staged_binary
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| staging.clone());

    // Target path in the install directory.
    let executable_path = dir.join(executable_name);
    let state = app.state::<crate::state::app_state::AppState>();
    let current_executable_path = core_config::resolve_executable_path_for_state(&state)?;
    let preflight_config_path = prepare_preflight_config_file(&state, &workspace.root)?;
    let default_install_dir = data_dir()?.join("core");
    let managed_default_dir = same_path(&dir, &default_install_dir);
    let target_is_current_core = current_executable_path
        .as_deref()
        .is_some_and(|path| same_path(path, &executable_path));
    let previous_managed_files = read_runtime_manifest(&dir)?;
    let bundle_files = collect_runtime_bundle_files(&staged_bundle_dir, executable_name)?;

    // Validate every same-name target before the currently working core is
    // stopped. A dedicated ZNet-Sink target can replace its legacy binary and
    // known Wintun companion; all other existing files must either be tracked
    // by our manifest or byte-identical to the official bundle entry.
    validate_runtime_bundle_targets(
        &staged_bundle_dir,
        &dir,
        executable_name,
        &bundle_files,
        &previous_managed_files,
        managed_default_dir,
        target_is_current_core,
    )?;

    preflight::validate(&staged_binary, &version, preflight_config_path.as_deref())?;

    Ok(PreparedKernelInstall {
        result: KernelInstallResult {
            success: true,
            executable_path: path_to_string(&executable_path),
            version: version.clone(),
            channel: classify_channel(&version, false),
            checksum_verified,
            message: format!("zero {} installed to {}", version, path_to_string(&dir)),
        },
        dir,
        staged_bundle_dir,
        executable_name: executable_name.to_owned(),
        bundle_files,
        previous_managed_files,
        _workspace: workspace,
    })
}

pub fn detect_installed_version(config: &AppCoreConfig) -> AppResult<KernelVersionDetect> {
    let registry = crate::kernel::KernelRegistry::with_builtin_defaults();
    detect_installed_version_with_registry(config, &registry)
}

pub(crate) fn detect_installed_version_with_registry(
    config: &AppCoreConfig,
    registry: &crate::kernel::KernelRegistry,
) -> AppResult<KernelVersionDetect> {
    crate::mobile_host::require_desktop_runtime("kernel_detect_version")?;
    let _files = install::lock_installed_files()?;
    let executable_path = core_config::resolve_executable_path_with_registry(config, registry);

    match executable_path {
        Some(path) if path.is_file() => {
            let path_string = path_to_string(&path);
            let version = detect_cli_version(&path);
            Ok(KernelVersionDetect {
                source: if version.is_some() { "cli" } else { "file" }.to_string(),
                version,
                executable_path: Some(path_string),
                executable_exists: true,
            })
        }
        Some(path) => Ok(KernelVersionDetect {
            version: None,
            source: "missing".to_string(),
            executable_path: Some(path_to_string(&path)),
            executable_exists: false,
        }),
        None => Ok(KernelVersionDetect {
            version: None,
            source: "none".to_string(),
            executable_path: None,
            executable_exists: false,
        }),
    }
}

/// Validate a non-Zero local kernel binary (existence, regular file, and
/// executable permissions) without enforcing Zero's `--parent-lifetime-stdin`
/// CLI contract.
pub(crate) fn validate_generic_local_executable(raw_path: &str) -> AppResult<(String, String)> {
    crate::mobile_host::require_desktop_runtime("kernel_switch_executable")?;
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument("内核可执行文件路径不能为空"));
    }

    let candidate_path = {
        let path = PathBuf::from(trimmed);
        if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .map(|dir| dir.join(&path))
                .unwrap_or(path)
        }
    };

    let metadata = fs::metadata(&candidate_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::invalid_argument(format!(
                "所选内核文件不存在：{}，当前内核保持不变",
                candidate_path.display()
            ))
        } else {
            AppError::invalid_argument(format!("无法读取所选内核文件（{error}），当前内核保持不变"))
        }
    })?;

    if !metadata.is_file() {
        return Err(AppError::invalid_argument(format!(
            "所选路径不是可执行文件：{}，当前内核保持不变",
            candidate_path.display()
        )));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(AppError::invalid_argument(
                "所选文件缺少可执行权限，请先赋予可执行权限（chmod +x）后再切换；当前内核保持不变",
            ));
        }
    }

    let detected_version = detect_cli_version(&candidate_path).unwrap_or_else(|| "custom".into());
    Ok((path_to_string(&candidate_path), detected_version))
}

pub(crate) fn validate_local_executable(raw_path: &str) -> AppResult<(String, String)> {
    crate::mobile_host::require_desktop_runtime("kernel_switch_executable")?;
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument("内核可执行文件路径不能为空"));
    }

    let candidate_path = {
        let path = PathBuf::from(trimmed);
        if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .map(|dir| dir.join(&path))
                .unwrap_or(path)
        }
    };

    let metadata = fs::metadata(&candidate_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::invalid_argument(format!(
                "所选内核文件不存在：{}，当前内核保持不变",
                candidate_path.display()
            ))
        } else {
            AppError::invalid_argument(format!("无法读取所选内核文件（{error}），当前内核保持不变"))
        }
    })?;

    if !metadata.is_file() {
        return Err(AppError::invalid_argument(format!(
            "所选路径不是可执行文件：{}，当前内核保持不变",
            candidate_path.display()
        )));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(AppError::invalid_argument(
                "所选文件缺少可执行权限，请先赋予可执行权限（chmod +x）后再切换；当前内核保持不变",
            ));
        }
    }

    let mut last_probe_error = None;
    let mut detected_version = None;
    for args in [["--version"].as_slice(), ["version"].as_slice()] {
        match preflight::run(&candidate_path, args, Duration::from_secs(10)) {
            Ok(output) => {
                if let Some(version) = extract_semver(&output) {
                    detected_version = Some(version);
                    break;
                }
            }
            Err(error) => {
                last_probe_error = Some(error);
            }
        }
    }

    let version = match detected_version {
        Some(version) => version,
        None => {
            if let Some(error) = last_probe_error {
                return Err(AppError::invalid_argument(error.message));
            }
            return Err(AppError::invalid_argument(
                "所选文件未返回有效的 Zero 版本信息，请确认选择的是 Zero 内核可执行文件；当前内核保持不变",
            ));
        }
    };

    let help = preflight::run(&candidate_path, &["help"], Duration::from_secs(10))
        .map_err(|error| AppError::invalid_argument(error.message))?;
    if !help.contains("--parent-lifetime-stdin") {
        return Err(AppError::invalid_argument(
            "所选可执行文件不是受支持的 Zero 内核（缺少托管生命周期参数），当前内核保持不变",
        ));
    }

    Ok((path_to_string(&candidate_path), version))
}

fn detect_cli_version(path: &Path) -> Option<String> {
    let program = path.to_str()?;
    for args in [["--version"].as_slice(), ["version"].as_slice()] {
        if let Ok(output) = preflight::run(Path::new(program), args, Duration::from_secs(5)) {
            if let Some(version) = extract_semver(&output) {
                return Some(version);
            }
        }
    }

    None
}

/// Extract a semver version from arbitrary `--version` output.
///
/// Handles formats like:
///   `v0.0.5`
///   `zero v0.0.5 (abcdef12 2026-06-02)`
///   `zero 0.0.5\nBuild: abc1234\nTarget: x86_64`
///
/// Returns the version **without** a leading `v`.
fn extract_semver(raw: &str) -> Option<String> {
    for token in raw.split_whitespace() {
        let candidate = token.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '"' | '\''
            )
        });
        let version_part = candidate.strip_prefix('v').unwrap_or(candidate);
        // A real semver parser preserves pre-release/build metadata (for
        // example `0.0.15-bate.1`) and naturally rejects IPv4 addresses.
        if let Ok(version) = semver::Version::parse(version_part) {
            return Some(version.to_string());
        }
    }
    None
}

fn parse_release(
    release: &serde_json::Value,
    platform_asset: &'static str,
) -> Option<KernelRelease> {
    let tag = release["tag_name"].as_str()?;
    let version = tag.strip_prefix('v').unwrap_or(tag).to_string();
    let prerelease = release["prerelease"].as_bool().unwrap_or(false);
    let channel = classify_channel(tag, prerelease);

    let published_at_unix_ms = release["published_at"]
        .as_str()
        .and_then(parse_iso8601_to_unix_ms);

    let assets = release["assets"].as_array()?;

    let platform = assets.iter().find(|a| {
        a["name"]
            .as_str()
            .map(|n| n == platform_asset)
            .unwrap_or(false)
    })?;

    let asset_download_url = platform["browser_download_url"]
        .as_str()
        .map(|s| s.to_string());

    let asset_size_bytes = platform["size"].as_u64();

    let release_notes_url = release["html_url"].as_str().map(|s| s.to_string());

    Some(KernelRelease {
        version,
        channel,
        prerelease,
        published_at_unix_ms,
        asset_size_bytes,
        asset_download_url,
        release_notes_url,
        // Keep the wire shape compatible, but do not fetch checksums while
        // listing releases. prepare_version resolves this lazily instead.
        checksum_sha256: None,
    })
}

/// Classify a release tag into a channel.
///
/// The kernel's own versioning strategy (docs.zerodenet.org) is:
/// - `x-beta` → internal test (Beta)
/// - `x-rc`   → pre-release candidate (Beta)
/// - no suffix → stable release (Stable)
///
/// We also respect GitHub's `prerelease` flag and explicit nightly/dev/canary
/// keywords so that mislabeled releases are still routed correctly.
pub(crate) fn classify_channel(tag: &str, prerelease: bool) -> ReleaseChannel {
    let tag_lower = tag.to_ascii_lowercase();
    if tag_lower.contains("nightly") || tag_lower.contains("dev") || tag_lower.contains("canary") {
        ReleaseChannel::Nightly
    } else if tag_lower.contains("-beta") || tag_lower.contains("-rc") || prerelease {
        ReleaseChannel::Beta
    } else {
        ReleaseChannel::Stable
    }
}

fn prepare_preflight_config_file(
    state: &crate::state::app_state::AppState,
    workspace_root: &Path,
) -> AppResult<Option<PathBuf>> {
    let app_config = state.get_app_config()?;
    let Some(active_profile) = state.get_active_proxy_config()? else {
        return Ok(None);
    };
    if !active_profile.has_content() {
        return Ok(None);
    }
    let dir = state.db().data_dir();
    let log_path = core_config::managed_core_log_path().ok();
    let bundle = crate::configuration::compose::build_runtime_config(
        &app_config,
        &active_profile,
        dir,
        log_path.as_deref(),
    )
    .map_err(|error| {
        AppError::internal(format!(
            "候选内核升级预检配置合成失败，已中止升级：{}",
            error.message
        ))
    })?;
    let path = workspace_root.join("preflight-active-config.json");
    core_config::write_core_config(&path, &bundle.kernel_config).map_err(|error| {
        AppError::internal(format!(
            "候选内核升级预检配置写入失败，已中止升级：{}",
            error.message
        ))
    })?;
    Ok(Some(path))
}

pub fn inspect_interrupted_upgrade(
) -> AppResult<crate::models::kernel_version::KernelUpgradeRecoveryStatus> {
    crate::mobile_host::require_desktop_runtime("kernel_upgrade_recovery_status")?;
    let root = data_dir()?.join("kernel-rollback");
    match transaction::inspect_interrupted_upgrade(&root)? {
        Some(report) => Ok(crate::models::kernel_version::KernelUpgradeRecoveryStatus {
            blocked: true,
            backup_path: Some(path_to_string(&report.backup_path)),
            state: Some(report.state),
            can_restore_backup: report.can_restore_backup,
            message: Some(report.message),
        }),
        None => Ok(crate::models::kernel_version::KernelUpgradeRecoveryStatus {
            blocked: false,
            backup_path: None,
            state: None,
            can_restore_backup: false,
            message: None,
        }),
    }
}

pub fn recover_interrupted_upgrade_with<F>(
    restore_config: F,
) -> AppResult<Option<transaction::RecoveredInterruptedUpgrade>>
where
    F: FnOnce(crate::models::app_config::AppConfig) -> AppResult<()>,
{
    crate::mobile_host::require_desktop_runtime("kernel_recover_interrupted_upgrade")?;
    let root = data_dir()?.join("kernel-rollback");
    transaction::recover_interrupted_upgrade_with(&root, restore_config)
}

fn platform_asset_name() -> &'static str {
    if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
        "zero-darwin-aarch64.tar.gz"
    } else if cfg!(target_os = "macos") {
        "zero-darwin-x86_64.tar.gz"
    } else if cfg!(target_os = "linux") && cfg!(target_arch = "aarch64") {
        "zero-linux-aarch64.tar.gz"
    } else if cfg!(target_os = "linux") {
        "zero-linux-x86_64.tar.gz"
    } else if cfg!(target_os = "windows") && cfg!(target_arch = "aarch64") {
        "zero-windows-aarch64.zip"
    } else if cfg!(target_os = "windows") {
        "zero-windows-x86_64.zip"
    } else {
        "unknown"
    }
}

fn is_allowed_github_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    host == "github.com" || host.ends_with(".githubusercontent.com")
}

fn fetch_release_verification(
    manager: &znet_client_core::capability::Manager,
    requested_version: &str,
    download_url: &str,
    asset_name: &str,
    explicit_sha256: Option<&str>,
) -> AppResult<manifest::ResolvedArtifactVerification> {
    if !is_allowed_github_https_url(download_url) {
        return Err(AppError::invalid_argument(
            "内核下载地址不在允许的 GitHub 域名范围内",
        ));
    }

    if let Some((release_root, _)) = download_url.rsplit_once('/') {
        let manifest_url = format!("{release_root}/{}", manifest::RELEASE_MANIFEST_FILE);
        if let Ok(lease) = znet_client_capabilities::host::network(
            manager,
            "builtin.kernel.manifest",
            "network.get",
            1,
            2 * 1024 * 1024,
            Duration::from_secs(30),
        ) {
            if let Ok(response) = znet_client_capabilities::network::get(
                &lease,
                &manifest_url,
                "znet-sink",
                1024 * 1024,
                &[],
            )
            .and_then(|resource| resource.take(&lease))
            {
                if (200..300).contains(&response.status) {
                    let parsed = manifest::parse_zero_release_manifest(&response.body)?;
                    let normalized_requested = requested_version.trim().trim_start_matches('v');
                    if !normalized_requested.is_empty() && parsed.version != normalized_requested {
                        return Err(AppError::internal(format!(
                            "release-manifest.json 版本不匹配：预期 {normalized_requested}，实际 {}",
                            parsed.version
                        )));
                    }
                    let (target_os, target_arch) = manifest::current_manifest_target();
                    let artifact = manifest::select_artifact(
                        &parsed,
                        target_os,
                        target_arch,
                        Some(asset_name),
                        None,
                    )
                    .ok_or_else(|| {
                        AppError::internal(format!(
                            "release-manifest.json 中未找到目标产物 {asset_name} ({target_os}/{target_arch})"
                        ))
                    })?;
                    if let Some(caller_sha) = explicit_sha256 {
                        if !caller_sha.eq_ignore_ascii_case(&artifact.sha256) {
                            return Err(AppError::internal(
                                "调用方提供的压缩包 SHA256 与 release-manifest.json 不一致",
                            ));
                        }
                    }
                    return Ok(manifest::ResolvedArtifactVerification {
                        archive_sha256: Some(artifact.sha256.clone()),
                        binary_name: Some(artifact.binary_name.clone()),
                        binary_sha256: Some(artifact.binary_sha256.clone()),
                        from_release_manifest: true,
                    });
                }
            }
        }
    }

    // Legacy fallback: `.sha256` sidecar or `checksums.txt` when release-manifest.json
    // is not published for an older Zero release.
    let archive_sha256 = match explicit_sha256 {
        Some(value) => Some(value.to_string()),
        None => fetch_checksum_for_download(manager, download_url, asset_name)?,
    };
    Ok(manifest::ResolvedArtifactVerification {
        archive_sha256,
        binary_name: None,
        binary_sha256: None,
        from_release_manifest: false,
    })
}

fn fetch_checksum_for_download(
    manager: &znet_client_core::capability::Manager,
    download_url: &str,
    platform_asset: &str,
) -> AppResult<Option<String>> {
    if !is_allowed_github_https_url(download_url) {
        return Err(AppError::invalid_argument(
            "内核下载地址不在允许的 GitHub 域名范围内",
        ));
    }
    let Some((release_root, _)) = download_url.rsplit_once('/') else {
        return Ok(None);
    };
    // Current releases publish one checksum sidecar per asset. Keep the
    // aggregate manifest as a fallback for older releases.
    let checksum_urls = [
        format!("{download_url}.sha256"),
        format!("{release_root}/checksums.txt"),
    ];
    let lease = znet_client_capabilities::host::network(
        manager,
        "builtin.kernel.checksum",
        "network.get",
        2,
        2 * 1024 * 1024,
        Duration::from_secs(30),
    )
    .map_err(network_error)?;
    for checksum_url in checksum_urls {
        let Ok(response) = znet_client_capabilities::network::get(
            &lease,
            &checksum_url,
            "znet-sink",
            1024 * 1024,
            &[],
        )
        .and_then(|resource| resource.take(&lease)) else {
            continue;
        };
        if !(200..300).contains(&response.status) {
            continue;
        }
        let Ok(body) = std::str::from_utf8(&response.body) else {
            continue;
        };
        if let Some(hash) = parse_checksum(body, platform_asset) {
            return Ok(Some(hash));
        }
    }
    Ok(None)
}

fn network_error(error: znet_client_core::capability::Error) -> AppError {
    AppError::internal(match error {
        znet_client_core::capability::Error::Deadline
        | znet_client_core::capability::Error::Expired => "内核下载请求超时",
        znet_client_core::capability::Error::PermissionDenied
        | znet_client_core::capability::Error::InvalidRequest => "内核下载地址被访问策略拒绝",
        znet_client_core::capability::Error::BudgetExceeded => "内核下载响应超过允许的大小限制",
        _ => "内核下载网络请求失败",
    })
}

fn parse_checksum(body: &str, platform_asset: &str) -> Option<String> {
    for line in body.lines() {
        let mut fields = line.split_whitespace();
        let Some(hash) = fields.next() else {
            continue;
        };
        let file_name = fields
            .next()
            .map(|value| value.trim_start_matches('*'))
            .unwrap_or("");
        let valid_hash = hash.len() == 64 && hash.chars().all(|ch| ch.is_ascii_hexdigit());
        if valid_hash && (file_name.is_empty() || file_name == platform_asset) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn resolve_install_dir(install_dir: Option<String>) -> AppResult<PathBuf> {
    match install_dir {
        Some(d) if !d.trim().is_empty() => Ok(PathBuf::from(d.trim())),
        _ => data_dir().map(|dir| dir.join("core")),
    }
}

fn extract_archive(archive: &Path, dest: &Path) -> AppResult<()> {
    let archive_str = path_to_string(archive);
    let dest_str = path_to_string(dest);

    let status = if archive_str.ends_with(".tar.gz") {
        common::background_command("tar")
            .args(["-xzf", &archive_str, "-C", &dest_str])
            .status()
    } else {
        let archive_lit = archive_str.replace('\'', "''");
        let dest_lit = dest_str.replace('\'', "''");
        common::background_command("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                    archive_lit, dest_lit
                ),
            ])
            .status()
    }
    .map_err(|e| AppError::internal(format!("failed to extract: {e}")))?;

    if !status.success() {
        return Err(AppError::internal("failed to extract archive"));
    }
    Ok(())
}

/// Recursively search for a file named `name` inside `dir`.
fn find_file_recursive(dir: &Path, name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file_recursive(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
    }
    None
}

fn collect_runtime_bundle_files(
    bundle_dir: &Path,
    executable_name: &str,
) -> AppResult<Vec<String>> {
    let entries = fs::read_dir(bundle_dir)
        .map_err(|e| AppError::internal(format!("failed to read kernel runtime bundle: {e}")))?;
    let mut files = BTreeSet::new();

    for entry in entries {
        let entry = entry.map_err(|e| {
            AppError::internal(format!("failed to inspect kernel runtime bundle: {e}"))
        })?;
        let file_type = entry.file_type().map_err(|e| {
            AppError::internal(format!("failed to inspect kernel runtime file: {e}"))
        })?;
        if !file_type.is_file() {
            continue;
        }

        let file_name = entry
            .file_name()
            .to_str()
            .map(str::to_string)
            .ok_or_else(|| {
                AppError::internal("kernel runtime bundle contains a non-UTF-8 file name")
            })?;
        if file_name == RUNTIME_MANIFEST_FILE {
            return Err(AppError::internal(format!(
                "kernel runtime bundle uses reserved file name '{}'",
                RUNTIME_MANIFEST_FILE
            )));
        }
        files.insert(file_name);
    }

    if !files.contains(executable_name) {
        return Err(AppError::internal(format!(
            "kernel runtime bundle directory does not contain '{}'",
            executable_name
        )));
    }

    Ok(files.into_iter().collect())
}

fn read_runtime_manifest(install_dir: &Path) -> AppResult<BTreeSet<String>> {
    let path = install_dir.join(RUNTIME_MANIFEST_FILE);
    if !path.exists() {
        return Ok(BTreeSet::new());
    }
    let metadata = fs::symlink_metadata(&path).map_err(|e| {
        AppError::internal(format!("failed to inspect kernel runtime manifest: {e}"))
    })?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(AppError::internal(format!(
            "kernel runtime manifest path is not a regular file: {}",
            path.display()
        )));
    }

    let raw = fs::read_to_string(&path)
        .map_err(|e| AppError::internal(format!("failed to read kernel runtime manifest: {e}")))?;
    let files: Vec<String> = serde_json::from_str(&raw)
        .map_err(|e| AppError::internal(format!("invalid kernel runtime manifest: {e}")))?;
    let mut result = BTreeSet::new();
    for file in files {
        if !safe_runtime_file_name(&file) || file == RUNTIME_MANIFEST_FILE {
            return Err(AppError::internal(format!(
                "invalid file name in kernel runtime manifest: {file}"
            )));
        }
        result.insert(file);
    }
    Ok(result)
}

fn write_runtime_manifest(install_dir: &Path, files: &BTreeSet<String>) -> AppResult<()> {
    let path = install_dir.join(RUNTIME_MANIFEST_FILE);
    let payload = serde_json::to_vec_pretty(&files.iter().collect::<Vec<_>>()).map_err(|e| {
        AppError::internal(format!("failed to serialize kernel runtime manifest: {e}"))
    })?;
    super::atomic_file::write(&path, &payload)
        .map_err(|e| AppError::internal(format!("failed to write kernel runtime manifest: {e}")))?;
    Ok(())
}

fn validate_runtime_bundle_targets(
    bundle_dir: &Path,
    install_dir: &Path,
    executable_name: &str,
    bundle_files: &[String],
    previous_managed_files: &BTreeSet<String>,
    managed_default_dir: bool,
    target_is_current_core: bool,
) -> AppResult<()> {
    for file_name in bundle_files {
        let target = install_dir.join(file_name);
        if !target.exists() {
            continue;
        }
        let metadata = fs::symlink_metadata(&target).map_err(|e| {
            AppError::internal(format!("failed to inspect '{}': {e}", target.display()))
        })?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(runtime_file_conflict(&target));
        }

        let source = bundle_dir.join(file_name);
        if files_are_identical(&source, &target)? {
            continue;
        }

        let tracked = previous_managed_files.contains(file_name);
        let legacy_binary =
            file_name == executable_name && (managed_default_dir || target_is_current_core);
        let legacy_companion = known_legacy_runtime_companion(file_name)
            && (managed_default_dir || target_is_current_core);
        if tracked || legacy_binary || legacy_companion {
            continue;
        }

        return Err(runtime_file_conflict(&target));
    }
    Ok(())
}

fn runtime_file_conflict(target: &Path) -> AppError {
    AppError::invalid_argument(format!(
        "kernel install conflict: '{}' already exists and is not managed by ZNet-Sink; choose a dedicated install directory or rename/remove the conflicting file",
        target.display()
    ))
}

fn known_legacy_runtime_companion(file_name: &str) -> bool {
    cfg!(windows) && file_name.eq_ignore_ascii_case("wintun.dll")
}

fn safe_runtime_file_name(file_name: &str) -> bool {
    if file_name.is_empty() || file_name == "." || file_name == ".." {
        return false;
    }
    !file_name.contains('/') && !file_name.contains('\\')
}

fn same_path(left: &Path, right: &Path) -> bool {
    let left = fs::canonicalize(left).unwrap_or_else(|_| left.to_path_buf());
    let right = fs::canonicalize(right).unwrap_or_else(|_| right.to_path_buf());

    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

fn files_are_identical(left: &Path, right: &Path) -> AppResult<bool> {
    let left_meta = fs::metadata(left)
        .map_err(|e| AppError::internal(format!("failed to inspect '{}': {e}", left.display())))?;
    let right_meta = fs::metadata(right)
        .map_err(|e| AppError::internal(format!("failed to inspect '{}': {e}", right.display())))?;
    if left_meta.len() != right_meta.len() {
        return Ok(false);
    }

    let left_bytes = fs::read(left)
        .map_err(|e| AppError::internal(format!("failed to read '{}': {e}", left.display())))?;
    let right_bytes = fs::read(right)
        .map_err(|e| AppError::internal(format!("failed to read '{}': {e}", right.display())))?;
    Ok(left_bytes == right_bytes)
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

fn parse_iso8601_to_unix_ms(s: &str) -> Option<u64> {
    // GitHub returns ISO 8601 like "2026-05-20T10:30:00Z"
    let s = s.trim_end_matches('Z');
    let parts: Vec<&str> = s.split('T').collect();
    if parts.len() != 2 {
        return None;
    }

    let date_parts: Vec<i64> = parts[0].split('-').filter_map(|p| p.parse().ok()).collect();
    if date_parts.len() != 3 {
        return None;
    }

    let time_parts: Vec<i64> = parts[1].split(':').filter_map(|p| p.parse().ok()).collect();
    if time_parts.len() < 2 {
        return None;
    }

    let year = date_parts[0];
    let month = date_parts[1];
    let day = date_parts[2];
    let hour = time_parts.first().copied().unwrap_or(0);
    let minute = time_parts.get(1).copied().unwrap_or(0);
    let second = time_parts.get(2).copied().unwrap_or(0);

    // days_from_civil handles leap years/centuries correctly.  The old
    // month-day approximation counted the current month as elapsed days,
    // inflating the result by ~30 days and making every release appear
    // one month in the future.
    let days = days_from_civil(year, month, day);
    let secs = days * 86400 + hour * 3600 + minute * 60 + second;
    if secs < 0 {
        return None;
    }
    Some(secs as u64 * 1000)
}

/// Days since 1970-01-01 for a proleptic-Gregorian (year, month, day).
/// Howard Hinnant's algorithm — valid for any date, handles all leap-year
/// rules without depending on chrono.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y / 400 } else { (y - 399) / 400 };
    let yoe = y - era * 400; // [0, 399]
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146097 + doe - 719468
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_runtime_dirs(label: &str) -> (PathBuf, PathBuf, PathBuf) {
        let unique = format!(
            "znet-kernel-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let bundle = root.join("bundle");
        let install = root.join("install");
        fs::create_dir_all(&bundle).unwrap();
        fs::create_dir_all(&install).unwrap();
        (root, bundle, install)
    }

    #[test]
    fn extracts_stable_and_prefixed_semver() {
        assert_eq!(extract_semver("zero v0.0.15"), Some("0.0.15".to_string()));
        assert_eq!(extract_semver("build_id: 1.2.3"), Some("1.2.3".to_string()));
    }

    #[test]
    fn preserves_prerelease_and_build_metadata() {
        assert_eq!(
            extract_semver("build_id: 0.0.15-bate.1\ngit: v0.0.15-bate.1"),
            Some("0.0.15-bate.1".to_string())
        );
        assert_eq!(
            extract_semver("zero v1.2.3-rc.2+windows.x86-64"),
            Some("1.2.3-rc.2+windows.x86-64".to_string())
        );
    }

    #[test]
    fn rejects_network_addresses_as_versions() {
        assert_eq!(extract_semver("listening on 127.0.0.1:8080"), None);
        assert_eq!(extract_semver("control 0.0.0.0"), None);
    }

    #[test]
    fn parses_checksum_for_exact_platform_asset() {
        let hash = "a".repeat(64);
        let other_hash = "b".repeat(64);
        let body =
            format!("{other_hash}  zero-linux-x86_64.tar.gz\n{hash} *zero-darwin-aarch64.tar.gz\n");
        assert_eq!(
            parse_checksum(&body, "zero-darwin-aarch64.tar.gz"),
            Some(hash)
        );
    }

    #[test]
    fn parses_checksum_sidecar_with_asset_name() {
        let hash = "c".repeat(64);
        let body = format!("{hash}  zero-darwin-x86_64.tar.gz\n");
        assert_eq!(
            parse_checksum(&body, "zero-darwin-x86_64.tar.gz"),
            Some(hash)
        );
    }

    #[test]
    fn preserves_runtime_companions_from_the_binary_directory() {
        let (root, bundle, install) = temp_runtime_dirs("bundle");
        fs::write(bundle.join("zero.exe"), b"exe").unwrap();
        fs::write(bundle.join("wintun.dll"), b"dll").unwrap();
        fs::write(bundle.join("NOTICE.txt"), b"notice").unwrap();

        let bundle_files = collect_runtime_bundle_files(&bundle, "zero.exe").unwrap();
        let prepared = PreparedKernelInstall {
            result: KernelInstallResult {
                success: true,
                executable_path: path_to_string(&install.join("zero.exe")),
                version: "1.2.3".into(),
                channel: ReleaseChannel::Stable,
                checksum_verified: true,
                message: String::new(),
            },
            dir: install.clone(),
            staged_bundle_dir: bundle.clone(),
            executable_name: "zero.exe".into(),
            bundle_files,
            previous_managed_files: BTreeSet::new(),
            _workspace: KernelInstallWorkspace {
                root: bundle.clone(),
            },
        };
        prepared.install().unwrap();
        assert_eq!(fs::read(install.join("zero.exe")).unwrap(), b"exe");
        assert_eq!(fs::read(install.join("wintun.dll")).unwrap(), b"dll");
        assert_eq!(fs::read(install.join("NOTICE.txt")).unwrap(), b"notice");
        assert!(install.join(RUNTIME_MANIFEST_FILE).is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let binary = install.join("zero.exe");
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o600)).unwrap();
            prepared.install().unwrap();
            assert_eq!(
                fs::metadata(binary).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_unmanaged_same_name_runtime_conflicts_before_install() {
        let (root, bundle, install) = temp_runtime_dirs("conflict");
        fs::write(bundle.join("zero.exe"), b"new-exe").unwrap();
        fs::write(bundle.join("NOTICE.txt"), b"official").unwrap();
        fs::write(install.join("NOTICE.txt"), b"user-file").unwrap();

        let bundle_files = collect_runtime_bundle_files(&bundle, "zero.exe").unwrap();
        let error = validate_runtime_bundle_targets(
            &bundle,
            &install,
            "zero.exe",
            &bundle_files,
            &BTreeSet::new(),
            false,
            false,
        )
        .unwrap_err();

        assert!(error.message.contains("kernel install conflict"));
        assert_eq!(fs::read(install.join("NOTICE.txt")).unwrap(), b"user-file");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn tracked_runtime_companion_can_be_replaced() {
        let (root, bundle, install) = temp_runtime_dirs("tracked");
        fs::write(bundle.join("zero.exe"), b"new-exe").unwrap();
        fs::write(bundle.join("runtime.dat"), b"new-runtime").unwrap();
        fs::write(install.join("runtime.dat"), b"old-runtime").unwrap();
        let mut tracked = BTreeSet::new();
        tracked.insert("runtime.dat".to_string());

        let bundle_files = collect_runtime_bundle_files(&bundle, "zero.exe").unwrap();
        validate_runtime_bundle_targets(
            &bundle,
            &install,
            "zero.exe",
            &bundle_files,
            &tracked,
            false,
            false,
        )
        .unwrap();

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn identical_unmanaged_runtime_file_is_safe_to_adopt() {
        let (root, bundle, install) = temp_runtime_dirs("identical");
        fs::write(bundle.join("zero.exe"), b"new-exe").unwrap();
        fs::write(bundle.join("NOTICE.txt"), b"same").unwrap();
        fs::write(install.join("NOTICE.txt"), b"same").unwrap();

        let bundle_files = collect_runtime_bundle_files(&bundle, "zero.exe").unwrap();
        validate_runtime_bundle_targets(
            &bundle,
            &install,
            "zero.exe",
            &bundle_files,
            &BTreeSet::new(),
            false,
            false,
        )
        .unwrap();

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn runtime_manifest_round_trips_managed_names() {
        let (root, _bundle, install) = temp_runtime_dirs("manifest");
        let files = BTreeSet::from([
            "zero.exe".to_string(),
            "wintun.dll".to_string(),
            "NOTICE.txt".to_string(),
        ]);
        write_runtime_manifest(&install, &files).unwrap();
        assert_eq!(read_runtime_manifest(&install).unwrap(), files);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn days_from_civil_epoch() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(1970, 1, 2), 1);
        // 1970 is not a leap year
        assert_eq!(days_from_civil(1971, 1, 1), 365);
    }

    #[test]
    fn days_from_civil_leap_year_rules() {
        // 1972 is a leap year: Mar 1 = 365 + 365 + 31(Jan) + 29(Feb)
        assert_eq!(days_from_civil(1972, 3, 1), 790);
        // 2000 is a leap year (divisible by 400)
        assert_eq!(days_from_civil(2000, 3, 1), 11017);
        // 2100 is NOT a leap year (divisible by 100 but not 400)
        assert_eq!(days_from_civil(2100, 3, 1), 47541);
    }

    #[test]
    fn parse_iso8601_known_timestamp() {
        // 2026-05-20T10:30:00Z = 1779273000 seconds
        let ms = parse_iso8601_to_unix_ms("2026-05-20T10:30:00Z").unwrap();
        assert_eq!(ms, 1_779_273_000_000);
    }

    #[test]
    fn parse_iso8601_rejects_malformed() {
        assert_eq!(parse_iso8601_to_unix_ms("not-a-date"), None);
        assert_eq!(parse_iso8601_to_unix_ms("2026-05-20"), None); // missing T-time
    }

    #[test]
    fn validate_local_executable_rejects_empty_missing_and_directory() {
        let empty = validate_local_executable("   ").unwrap_err();
        assert_eq!(empty.code, "invalid_argument");

        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        let missing_err = validate_local_executable(&path_to_string(&missing)).unwrap_err();
        assert!(missing_err.message.contains("不存在"));

        let dir_err = validate_local_executable(&path_to_string(dir.path())).unwrap_err();
        assert!(dir_err.message.contains("不是可执行文件"));
    }

    #[cfg(unix)]
    #[test]
    fn validate_local_executable_requires_exec_bit_semver_and_managed_flag() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let non_exec = dir.path().join("zero-no-exec");
        fs::write(&non_exec, "#!/bin/sh\necho 'zero 1.2.3'\n").unwrap();
        let err = validate_local_executable(&path_to_string(&non_exec)).unwrap_err();
        assert!(err.message.contains("可执行权限"));

        let bad_cli = dir.path().join("not-zero");
        fs::write(
            &bad_cli,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'tool 2.0.0'; else echo 'usage: tool'; fi\n",
        )
        .unwrap();
        fs::set_permissions(&bad_cli, fs::Permissions::from_mode(0o755)).unwrap();
        let err = validate_local_executable(&path_to_string(&bad_cli)).unwrap_err();
        assert!(err.message.contains("托管生命周期"));

        let good = dir.path().join("zero-ok");
        fs::write(
            &good,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'zero 0.0.4-dev.1'; else echo '--parent-lifetime-stdin'; fi\n",
        )
        .unwrap();
        fs::set_permissions(&good, fs::Permissions::from_mode(0o755)).unwrap();
        let (resolved, version) = validate_local_executable(&path_to_string(&good)).unwrap();
        assert_eq!(resolved, path_to_string(&good));
        assert_eq!(version, "0.0.4-dev.1");
    }

    #[test]
    fn preflight_config_distinguishes_no_active_config_from_composition_or_write_failure() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let state = crate::state::app_state::AppState::open_in_dir(dir.path()).unwrap();

        // 1. Genuinely no active config -> Ok(None).
        assert!(prepare_preflight_config_file(&state, workspace.path())
            .unwrap()
            .is_none());

        // 2. Active config with uncomposable content -> Err (never swallowed as None).
        let mut broken = crate::models::proxy_config::ProxyConfig {
            id: "cfg-broken-preflight".into(),
            name: "Broken".into(),
            position: 0,
            content: Some(serde_json::json!({
                "outbounds": [{ "tag": "bad", "protocol": { "type": "shadowsocks", "plugin": "sh" } }],
                "route": { "rules": [], "final": { "type": "direct" } }
            })),
            subscription: None,
            selections: Default::default(),
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        state
            .db()
            .upsert_proxy_config(&mut broken, None, false)
            .unwrap();
        state
            .db()
            .set_active_proxy_config(Some(&broken.id))
            .unwrap();
        state.sync_memory_from_db().unwrap();

        let err = prepare_preflight_config_file(&state, workspace.path()).unwrap_err();
        assert!(err.message.contains("升级预检配置合成失败"));

        // 3. Valid active config with unwritable workspace path -> Err (not swallowed as None).
        let mut valid = broken;
        valid.content = Some(serde_json::json!({
            "outbounds": [{ "tag": "direct", "protocol": { "type": "direct" } }],
            "route": { "rules": [], "final": { "type": "direct" } }
        }));
        state
            .db()
            .upsert_proxy_config(&mut valid, None, false)
            .unwrap();
        state.sync_memory_from_db().unwrap();

        let ok_path = prepare_preflight_config_file(&state, workspace.path())
            .unwrap()
            .expect("valid active config must materialize preflight JSON");
        assert!(ok_path.is_file());

        // Passing a file path instead of a directory makes write fail loudly.
        let file_as_dir = workspace.path().join("not-a-dir");
        fs::write(&file_as_dir, b"file").unwrap();
        let write_err = prepare_preflight_config_file(&state, &file_as_dir).unwrap_err();
        assert!(write_err.message.contains("升级预检配置写入失败"));
    }
}
