use super::Target;
#[cfg(not(target_os = "macos"))]
use crate::errors::AppError;
use crate::errors::AppResult;

pub(super) struct Guard {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    child: Option<std::process::Child>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    target: Target,
}
impl Guard {
    pub fn install(target: &Target) -> AppResult<Self> {
        #[cfg(target_os = "macos")]
        {
            crate::services::macos_privilege::set_tun_dns(
                Some(&target.interface),
                Some(&target.server),
                target.pid,
            )?;
            Ok(Self {})
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            use std::io::{BufRead, BufReader};
            use std::process::Stdio;
            use std::sync::mpsc;
            use std::time::Duration;
            let executable =
                std::env::current_exe().map_err(|e| AppError::internal(e.to_string()))?;
            let mut child = crate::services::common::background_command(
                executable
                    .to_str()
                    .ok_or_else(|| AppError::internal("GUI executable path is not UTF-8"))?,
            )
            .args([
                "__tun-dns-helper",
                &target.interface,
                &target.server,
                &target.pid.to_string(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AppError::internal(format!("start DNS guardian: {e}")))?;
            let stdout = child.stdout.take().unwrap();
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let mut response = String::new();
                let res = BufReader::new(stdout)
                    .read_line(&mut response)
                    .map(|_| response);
                let _ = tx.send(res);
            });
            let result = match rx.recv_timeout(Duration::from_secs(15)) {
                Ok(Ok(response)) => serde_json::from_str::<Result<(), String>>(&response)
                    .map_err(|e| e.to_string())
                    .and_then(|r| r),
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = super::helper::cleanup_target(&target.interface, &target.server);
                    return Err(AppError::internal("安装系统 DNS 接管超时（15 秒）"));
                }
            };
            if let Err(error) = result {
                child.stdin.take();
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::internal(error));
            }
            Ok(Self {
                child: Some(child),
                target: target.clone(),
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            let _ = target;
            Err(AppError::internal("当前平台不支持宿主 DNS 接管"))
        }
    }
    pub fn refresh(&mut self, target: &Target) -> AppResult<()> {
        #[cfg(target_os = "macos")]
        {
            crate::services::macos_privilege::refresh_tun_dns(
                &target.interface,
                &target.server,
                target.pid,
            )
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            let _ = target;
            let Some(child) = self.child.as_mut() else {
                return Err(AppError::internal(
                    "TUN DNS guardian exited; retry TUN recovery",
                ));
            };
            if child
                .try_wait()
                .map_err(|e| AppError::internal(e.to_string()))?
                .is_some()
            {
                Err(AppError::internal(
                    "TUN DNS guardian exited; retry TUN recovery",
                ))
            } else {
                Ok(())
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            let _ = target;
            Err(AppError::internal("当前平台不支持宿主 DNS 接管"))
        }
    }
    pub fn stop(&mut self) -> AppResult<()> {
        #[cfg(target_os = "macos")]
        {
            crate::services::macos_privilege::set_tun_dns(None, None, 0)
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            use std::time::{Duration, Instant};
            if let Some(mut child) = self.child.take() {
                child.stdin.take();
                let deadline = Instant::now() + Duration::from_secs(8);
                let mut exit_status = None;
                while Instant::now() < deadline {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            exit_status = Some(status);
                            break;
                        }
                        Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                        Err(_) => break,
                    }
                }
                if exit_status.is_none() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                if exit_status.is_some_and(|s| s.success()) {
                    return Ok(());
                }
            }
            super::helper::cleanup_target(&self.target.interface, &self.target.server)
                .map_err(|e| AppError::internal(format!("TUN DNS cleanup was not confirmed: {e}")))
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            Err(AppError::internal("当前平台不支持宿主 DNS 接管"))
        }
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl super::CaptureGuard for Guard {
    fn refresh(&mut self, target: &Target) -> AppResult<()> {
        Self::refresh(self, target)
    }
    fn stop(&mut self) -> AppResult<()> {
        Self::stop(self)
    }
}
