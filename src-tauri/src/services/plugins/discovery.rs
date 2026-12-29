use super::*;
use znet_plugin_sandbox::distribution::{directory::Registration, remote::Release};

impl Host {
    pub fn catalog(&self, manager: &Manager) -> AppResult<Vec<Registration>> {
        let _operation = self.operation_guard()?;
        Ok(io::directory(manager)?.plugins)
    }
    pub fn releases(&self, manager: &Manager, id: &str) -> AppResult<Vec<Release>> {
        let _operation = self.operation_guard()?;
        let remote = io::remote(manager)?;
        let mut directory = io::directory(manager)?;
        remote
            .resolve(&mut directory, id, None)
            .map_err(io::marketplace_failure)?;
        let registration = directory.find(id).map_err(io::failure)?;
        remote
            .releases(registration)
            .map_err(io::marketplace_failure)
    }
    pub fn install_release(
        &self,
        manager: &Manager,
        id: &str,
        tag: &str,
        approval_digest: Option<&str>,
        host_generation: Option<&str>,
        progress: impl Fn(crate::services::download::Progress),
    ) -> AppResult<Snapshot> {
        self.platform.require_installation()?;
        let _operation = self.operation_guard()?;
        self.platform.check_review_generation(host_generation)?;
        if host_generation.is_some() && approval_digest.is_none() {
            return Err(AppError::invalid_argument("移动安装必须确认已审阅的包摘要"));
        }
        let mut directory = io::directory(manager)?;
        let remote = io::remote(manager)?.with_package_fetch(|url, limit, sha256| {
            io::download_package(manager, url, limit, sha256, &progress)
                .map_err(|error| std::io::Error::other(error.message).into())
        });
        remote
            .resolve(&mut directory, id, Some(tag))
            .map_err(io::marketplace_failure)?;
        self.restore_cached(manager);
        if let Some(previous) = self.state.lock().unwrap().directory.as_ref() {
            directory.retain_package_boundaries(previous);
        }
        let registration = directory.find(id).map_err(io::failure)?;
        let release = remote
            .release(registration, tag)
            .map_err(io::marketplace_failure)?;
        let version = release
            .tag_name
            .strip_prefix('v')
            .ok_or_else(|| AppError::invalid_argument("插件发行版本格式无效"))?;
        ensure_newer(&self.store()?, registration, version)?;
        let bytes = remote
            .download(registration, &release)
            .map_err(io::package_failure)?;
        self.platform.check_review_generation(host_generation)?;
        self.install_bytes(manager, &bytes, directory, id, approval_digest)
    }
    pub fn preview_release(
        &self,
        manager: &Manager,
        id: &str,
        tag: &str,
        progress: impl Fn(crate::services::download::Progress),
    ) -> AppResult<InstallReview> {
        let _operation = self.operation_guard()?;
        let mut directory = io::directory(manager)?;
        let remote = io::remote(manager)?.with_package_fetch(|url, limit, sha256| {
            io::download_package(manager, url, limit, sha256, &progress)
                .map_err(|error| std::io::Error::other(error.message).into())
        });
        remote
            .resolve(&mut directory, id, Some(tag))
            .map_err(io::marketplace_failure)?;
        self.restore_cached(manager);
        if let Some(previous) = self.state.lock().unwrap().directory.as_ref() {
            directory.retain_package_boundaries(previous);
        }
        let registration = directory.find(id).map_err(io::failure)?;
        let release = remote
            .release(registration, tag)
            .map_err(io::marketplace_failure)?;
        let bytes = remote
            .download(registration, &release)
            .map_err(io::package_failure)?;
        self.preview_bytes(&bytes, &directory, id)
    }
}
