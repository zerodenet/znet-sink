use super::{cleanup, enable_with_backup, marker_path, owns_endpoint, read_marker, OPERATION};
use crate::errors::{AppError, AppResult};
use crate::services::system_proxy::{self, ProxyBackup};

pub(crate) struct SuspendedProxy {
    pub(crate) host: String,
    pub(crate) port: u16,
    bypass: Vec<String>,
    cleared: ProxyBackup,
}

/// Capture exact ownership before normal crash cleanup removes the marker.
pub(crate) fn suspend() -> AppResult<Option<SuspendedProxy>> {
    let _operation = OPERATION.lock().unwrap_or_else(|error| error.into_inner());
    let path = marker_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let marker = read_marker(&path).map_err(AppError::internal)?;
    let current = system_proxy::status_fresh();
    cleanup::clear_owned(None)?;
    let current = current?;
    if !owns_endpoint(
        current.enabled,
        &current.host,
        current.port,
        &marker.host,
        marker.port,
    ) {
        return Ok(None);
    }
    let cleared = system_proxy::capture_backup()?;
    if cleared.enabled || cleared.socks_enabled {
        return Err(ownership_changed());
    }
    Ok(Some(SuspendedProxy {
        host: marker.host,
        port: marker.port,
        bypass: marker.bypass,
        cleared,
    }))
}

impl SuspendedProxy {
    /// Caller has verified the listener and that the user's proxy intent is
    /// still current. Recheck OS ownership under the same guard as the write.
    pub(crate) fn restore(self) -> AppResult<()> {
        let _operation = OPERATION.lock().unwrap_or_else(|error| error.into_inner());
        let path = marker_path()?;
        if path.exists() {
            return Err(ownership_changed());
        }
        self.restore_if_unchanged(
            system_proxy::capture_backup()?,
            |host, port, bypass, backup| {
                enable_with_backup(host, port, bypass, backup, &path)?;
                let current = system_proxy::status_fresh()?;
                if owns_endpoint(current.enabled, &current.host, current.port, host, port)
                    && system_proxy::bypass_matches(bypass)?
                {
                    Ok(())
                } else {
                    Err(AppError::internal("操作系统未确认代理地址和绕过规则已恢复"))
                }
            },
        )
    }

    fn restore_if_unchanged(
        self,
        current: ProxyBackup,
        enable: impl FnOnce(&str, u16, &[String], ProxyBackup) -> AppResult<()>,
    ) -> AppResult<()> {
        if current != self.cleared {
            return Err(ownership_changed());
        }
        enable(&self.host, self.port, &self.bypass, current)
    }
}

fn ownership_changed() -> AppError {
    AppError {
        code: "system_proxy_ownership_changed",
        message: "系统代理设置已由外部更改，已跳过自动恢复".into(),
        details: None,
    }
}

#[cfg(test)]
#[path = "restart_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
impl SuspendedProxy {
    pub(crate) fn fixture(host: String, port: u16) -> Self {
        Self {
            host,
            port,
            bypass: Vec::new(),
            cleared: ProxyBackup::default(),
        }
    }
}
