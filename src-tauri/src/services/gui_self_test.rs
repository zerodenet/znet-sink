use serde_json::json;
use tauri::State;

use crate::errors::AppResult;
use crate::models::{
    core_process::CoreProcessState,
    gui_core::{
        GuiConnectionStatus, GuiSelfTestCheck, GuiSelfTestCheckStatus, GuiSelfTestSnapshot,
    },
};
use crate::services::{core_config, gui_connection, internet_sharing, proxy_mode, system_proxy};
use crate::state::app_state::AppState;

pub async fn snapshot(state: State<'_, AppState>) -> AppResult<GuiSelfTestSnapshot> {
    let active = state.get_active_proxy_config()?;
    let core_config = core_config::snapshot(state.clone())?;
    let proxy_mode = proxy_mode::status(state.inner()).await?;
    let connection = gui_connection::status(state.inner()).await?;

    let mut checks = Vec::new();
    checks.push(check_active_proxy_config(active.as_ref()));
    if active.is_some() {
        checks.push(check_active_proxy_content(active.as_ref()));
    }
    checks.push(check_core_config(&core_config));
    checks.push(check_local_proxy(&connection));
    let tun = if connection.core_available {
        let adapter = state.active_kernel().ok();
        if let Some(adapter) =
            adapter.filter(|kernel| kernel.descriptor().capabilities.tun_management)
        {
            let options = core_config::ipc_options_from_app_config(&state.get_app_config()?.core);
            Some(adapter.tun_runtime_status(options).await)
        } else {
            None
        }
    } else {
        None
    };
    checks.push(check_system_proxy(&connection));
    if let Some(check) = check_capture(&connection, tun.as_ref()) {
        checks.push(check);
    }
    if let Some(Ok(tun)) = tun.as_ref() {
        if let Some(dns) = tun.host_dns.as_ref().filter(|dns| dns.state == "error") {
            checks.push(warn(
                "hostDns",
                dns.error
                    .clone()
                    .unwrap_or_else(|| "系统 DNS 尚未接管到 TUN".into()),
                Some(json!(dns)),
            ));
        }
    }
    let connection_for_ics = connection.clone();
    if let Ok(Some(check)) =
        tokio::task::spawn_blocking(move || check_internet_sharing(&connection_for_ics)).await
    {
        checks.push(check);
    }
    checks.push(check_core_health(state.inner(), &connection).await);

    let blocking_issues: Vec<String> = checks
        .iter()
        .filter(|check| check.status == GuiSelfTestCheckStatus::Fail)
        .map(|check| check.message.clone())
        .collect();
    let warning_count = checks
        .iter()
        .filter(|check| check.status == GuiSelfTestCheckStatus::Warn)
        .count();

    Ok(GuiSelfTestSnapshot {
        ready: blocking_issues.is_empty(),
        blocking_issues,
        warning_count,
        active_proxy_config_id: active.as_ref().map(|profile| profile.id.clone()),
        active_proxy_config_name: active.as_ref().map(|profile| profile.name.clone()),
        core_config,
        proxy_mode,
        connection,
        checks,
        suggested_flow: vec![
            "proxy_config_import or subscription_sync".to_string(),
            "proxy_config_set_active".to_string(),
            "gui_proxy_mode_status".to_string(),
            "gui_set_proxy_mode".to_string(),
            "gui_connect".to_string(),
            "gui_connection_status".to_string(),
            "gui_disconnect".to_string(),
        ],
    })
}

fn check_active_proxy_config(
    active: Option<&crate::models::proxy_config::ProxyConfig>,
) -> GuiSelfTestCheck {
    match active {
        Some(profile) => pass(
            "activeProxyConfig",
            "active proxy config is selected",
            Some(json!({
                "id": profile.id,
                "name": profile.name,
                "isSubscription": profile.subscription.is_some(),
            })),
        ),
        None => fail(
            "activeProxyConfig",
            "未找到当前配置，请先导入或同步配置并设为当前配置",
            None,
        ),
    }
}

fn check_active_proxy_content(
    active: Option<&crate::models::proxy_config::ProxyConfig>,
) -> GuiSelfTestCheck {
    let Some(profile) = active else {
        return fail(
            "activeProxyContent",
            "未找到当前配置，请先导入或同步配置并设为当前配置",
            None,
        );
    };
    let Some(content) = profile.content.as_ref() else {
        return fail(
            "activeProxyContent",
            "当前配置没有可用内容，请重新同步或导入配置",
            Some(json!({ "id": profile.id })),
        );
    };
    if !content.is_object() {
        return fail(
            "activeProxyContent",
            "当前配置格式无效，请重新同步或导入配置",
            Some(json!({ "id": profile.id })),
        );
    }

    let route_mode = content
        .get("route")
        .and_then(|route| route.get("mode"))
        .cloned();
    pass(
        "activeProxyContent",
        "active proxy config content is usable",
        Some(json!({
            "id": profile.id,
            "hasProxyNodes": profile.capabilities.has_proxy_nodes,
            "hasProxyGroups": profile.capabilities.has_proxy_groups,
            "hasRouteRules": profile.capabilities.has_route_rules,
            "routeMode": route_mode,
        })),
    )
}

fn check_core_config(
    snapshot: &crate::models::core_config::CoreConfigSnapshot,
) -> GuiSelfTestCheck {
    match snapshot.validate_launchable() {
        Ok(()) => pass(
            "coreLaunchConfig",
            "core launch config is ready",
            Some(json!({
                "kernel": snapshot.kernel,
                "executablePath": snapshot.executable_path,
                "configPath": snapshot.config_path,
                "workingDir": snapshot.working_dir,
                "endpoint": snapshot.endpoint,
            })),
        ),
        Err(message) => fail(
            "coreLaunchConfig",
            message,
            Some(json!({
                "warnings": snapshot.warnings,
                "executablePath": snapshot.executable_path,
                "configPath": snapshot.config_path,
                "workingDir": snapshot.working_dir,
            })),
        ),
    }
}

fn check_local_proxy(connection: &GuiConnectionStatus) -> GuiSelfTestCheck {
    if connection.local_proxy_port == 0 {
        return fail(
            "localProxy",
            "local proxy port must not be zero",
            Some(json!({
                "host": connection.local_proxy_host,
                "port": connection.local_proxy_port,
            })),
        );
    }

    pass(
        "localProxy",
        "local proxy endpoint is configured",
        Some(json!({
            "host": connection.local_proxy_host,
            "port": connection.local_proxy_port,
        })),
    )
}

fn check_system_proxy(connection: &GuiConnectionStatus) -> GuiSelfTestCheck {
    let Some(status) = connection.system_proxy.as_ref() else {
        return warn(
            "systemProxy",
            "system proxy status is unavailable on this platform or environment",
            None,
        );
    };

    if connection.connected {
        if matches!(system_proxy::local_bypass_configured(), Some(false)) {
            return warn(
                "systemProxy",
                "system proxy is active without loopback/LAN bypass protection",
                Some(json!(status)),
            );
        }
        return pass(
            "systemProxy",
            "system proxy points to the GUI local proxy",
            Some(json!(status)),
        );
    }
    if connection.core_available && connection.system_proxy_owned && status.enabled {
        let forwarding = connection
            .health
            .as_ref()
            .and_then(|h| h.effective_forwarding_ready());
        if forwarding == Some(false) {
            return warn(
                "systemProxy",
                "系统代理已开启，但内核当前处于转发降级状态",
                Some(json!(status)),
            );
        }
        return warn(
            "systemProxy",
            "系统代理已开启，但内核健康与转发状态待确认",
            Some(json!(status)),
        );
    }
    if status.enabled {
        return warn(
            "systemProxy",
            "system proxy is enabled but does not match current connection state",
            Some(json!(status)),
        );
    }

    pass(
        "systemProxy",
        "系统代理未开启，可通过 TUN 或应用内代理使用内核",
        Some(json!(status)),
    )
}

fn check_capture(
    connection: &GuiConnectionStatus,
    tun: Option<&AppResult<crate::models::zero_runtime::GuiTunStatus>>,
) -> Option<GuiSelfTestCheck> {
    let tun = tun?;
    let proxy_confirmed = connection.connected;
    let proxy_active = crate::capture::connection::capture_operable_for_connect(connection);
    let health_unknown = connection
        .health
        .as_ref()
        .is_some_and(|h| h.is_health_unknown() || h.effective_forwarding_ready().is_none());
    Some(match tun {
        Ok(status) if status.enabled && status.healthy && status.auto_route => {
            if health_unknown {
                warn(
                    "trafficCapture",
                    "TUN 已开启并安装自动路由，但内核健康状态待确认",
                    Some(json!(status)),
                )
            } else {
                pass(
                    "trafficCapture",
                    "TUN 已开启并安装自动路由，系统代理可保持关闭",
                    Some(json!(status)),
                )
            }
        }
        Ok(status) if status.enabled => warn(
            "trafficCapture",
            status.last_error.clone().unwrap_or_else(|| {
                if status.healthy {
                    "TUN 使用手动路由，请确认需要接管的流量已配置路由"
                } else {
                    "TUN 已开启但运行不健康，请检查路由和权限"
                }
                .into()
            }),
            Some(json!(status)),
        ),
        Ok(status) if proxy_confirmed => pass(
            "trafficCapture",
            "系统代理已接管请求，TUN 未开启",
            Some(json!(status)),
        ),
        Ok(status) if proxy_active => warn(
            "trafficCapture",
            "系统代理已开启，但内核健康状态待确认，TUN 未开启",
            Some(json!(status)),
        ),
        Ok(status) => pass(
            "trafficCapture",
            "内核监听中，系统代理与 TUN 均未开启，可使用应用内代理",
            Some(json!(status)),
        ),
        Err(error) => warn(
            "trafficCapture",
            format!("TUN 接管状态无法确认：{}", error.message),
            None,
        ),
    })
}

fn check_internet_sharing(connection: &GuiConnectionStatus) -> Option<GuiSelfTestCheck> {
    let proxy_active = connection.connected
        || crate::capture::connection::capture_operable_for_connect(connection);
    match internet_sharing::is_active() {
        Ok(None) => None,
        Ok(Some(true)) if proxy_active => Some(warn(
            "internetSharing",
            "Windows Internet Connection Sharing or mobile hotspot is active; hotspot clients do not inherit the host system proxy",
            Some(json!({
                "active": true,
                "systemProxyConnected": proxy_active,
                "localProxyHost": connection.local_proxy_host,
                "localProxyPort": connection.local_proxy_port,
            })),
        )),
        Ok(Some(active)) => Some(pass(
            "internetSharing",
            if active {
                "Windows Internet Connection Sharing is active while the system proxy is disabled"
            } else {
                "Windows Internet Connection Sharing is inactive"
            },
            Some(json!({
                "active": active,
                "systemProxyConnected": proxy_active,
            })),
        )),
        Err(error) => Some(warn(
            "internetSharing",
            format!("failed to inspect Windows Internet Connection Sharing: {}", error.message),
            None,
        )),
    }
}

async fn check_core_health(state: &AppState, connection: &GuiConnectionStatus) -> GuiSelfTestCheck {
    // Honor a reachable external or managed kernel before warning that no
    // managed child is running.
    if let Some(health) = connection.health.as_ref() {
        if health.is_health_unknown() {
            return warn(
                "coreHealth",
                "控制接口可通信，但当前内核未上报完整运行健康状态",
                Some(json!(health)),
            );
        }
        if health.healthy && health.forwarding_ready != Some(false) {
            if let Some(apply) = health.last_config_apply.as_ref().filter(|a| !a.succeeded) {
                let rollback_note = match apply.rollback_status.as_deref() {
                    Some("restored") => "，已恢复原运行配置",
                    Some("not_needed") => "，原运行配置未受影响",
                    _ => "",
                };
                return warn(
                    "coreHealth",
                    format!("内核运行正常，但最近一次配置应用未成功{rollback_note}"),
                    Some(json!(health)),
                );
            }
            let message = if connection.process.state == CoreProcessState::Running {
                "core health check is healthy"
            } else {
                "external core health check is healthy"
            };
            return pass("coreHealth", message, Some(json!(health)));
        }
        let message = if health.effective_forwarding_ready() == Some(true) {
            "内核局部组件运行降级，但主要转发能力仍就绪"
        } else {
            "内核控制接口可通信，但运行健康或转发能力处于降级状态"
        };
        return warn("coreHealth", message, Some(json!(health)));
    }

    if connection.process.state != CoreProcessState::Running {
        return warn(
            "coreHealth",
            "core is not running yet; call gui_connect during self-test",
            Some(json!({ "process": connection.process })),
        );
    }

    if let Some(probe_error) = connection.health_probe_error.as_deref() {
        let code = connection.health_probe_error_code.as_deref().unwrap_or("");
        let prefix = match code {
            "timeout" => "内核进程存活，但控制接口响应超时",
            "connection_closed" => "内核进程存活，但控制接口连接已断开",
            "permission_denied" => "内核进程存活，但控制接口访问权限不足",
            "invalid_response" => "内核控制接口返回数据解析失败",
            _ => "内核进程存活，但控制接口暂不可用",
        };
        return warn(
            "coreHealth",
            format!("{prefix}：{probe_error}"),
            Some(json!({
                "code": code,
                "message": probe_error,
            })),
        );
    }

    let opts = core_config::ipc_options_from_app_config(
        &state.get_app_config().map(|c| c.core).unwrap_or_default(),
    );
    let adapter = match state.active_kernel() {
        Ok(adapter) => adapter,
        Err(error) => {
            return fail(
                "coreHealth",
                format!("active kernel is unavailable: {}", error.message),
                Some(json!({ "code": error.code, "details": error.details })),
            );
        }
    };

    match adapter.health(opts).await {
        Ok(health) if health.healthy => pass(
            "coreHealth",
            "core health check is healthy",
            Some(json!(health)),
        ),
        Ok(health) => warn(
            "coreHealth",
            "core responded but health is not healthy",
            Some(json!(health)),
        ),
        Err(error) if error.is_unavailable() => warn(
            "coreHealth",
            format!("core IPC is unavailable: {}", error.message),
            None,
        ),
        Err(error) => fail(
            "coreHealth",
            format!("core health check failed: {}", error.message),
            Some(json!({ "code": error.code, "details": error.details })),
        ),
    }
}

fn pass(
    key: &str,
    message: impl Into<String>,
    details: Option<serde_json::Value>,
) -> GuiSelfTestCheck {
    check(key, GuiSelfTestCheckStatus::Pass, message, details)
}

fn warn(
    key: &str,
    message: impl Into<String>,
    details: Option<serde_json::Value>,
) -> GuiSelfTestCheck {
    check(key, GuiSelfTestCheckStatus::Warn, message, details)
}

fn fail(
    key: &str,
    message: impl Into<String>,
    details: Option<serde_json::Value>,
) -> GuiSelfTestCheck {
    check(key, GuiSelfTestCheckStatus::Fail, message, details)
}

fn check(
    key: &str,
    status: GuiSelfTestCheckStatus,
    message: impl Into<String>,
    details: Option<serde_json::Value>,
) -> GuiSelfTestCheck {
    GuiSelfTestCheck {
        key: key.to_string(),
        status,
        message: message.into(),
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::{check_active_proxy_config, check_active_proxy_content};
    use crate::models::core_process::{CoreProcessState, CoreProcessStatus};
    use crate::models::gui_core::{GuiConnectionStatus, GuiSelfTestCheckStatus};

    fn test_process_status() -> CoreProcessStatus {
        CoreProcessStatus {
            state: CoreProcessState::Running,
            pid: Some(42),
            kernel: "zero".into(),
            executable_path: None,
            working_dir: None,
            config_path: None,
            endpoint_path: String::new(),
            started_at_unix_ms: None,
            exited_at_unix_ms: None,
            exit_code: None,
            exit_reason: None,
            last_error: None,
        }
    }

    #[test]
    fn healthy_tun_does_not_require_system_proxy_but_failures_remain_visible() {
        use crate::models::zero_runtime::GuiTunStatus;
        let conn = GuiConnectionStatus {
            connected: false,
            stage: "status".into(),
            core_available: true,
            process: test_process_status(),
            system_proxy: None,
            system_proxy_owned: false,
            health: Some(crate::models::gui_core::GuiCoreHealth {
                healthy: true,
                health_status: Some("healthy".into()),
                forwarding_ready: Some(true),
                ..Default::default()
            }),
            health_probe_error: None,
            health_probe_error_code: None,
            stats: Default::default(),
            active_proxy_config_id: None,
            local_proxy_host: "127.0.0.1".into(),
            local_proxy_port: 7890,
            last_error: None,
        };
        let healthy = Ok(GuiTunStatus {
            enabled: true,
            healthy: true,
            auto_route: true,
            ..Default::default()
        });
        assert_eq!(
            super::check_capture(&conn, Some(&healthy)).unwrap().status,
            GuiSelfTestCheckStatus::Pass
        );
        let broken = Ok(GuiTunStatus {
            enabled: true,
            healthy: false,
            last_error: Some("route failed".into()),
            ..Default::default()
        });
        let check = super::check_capture(&conn, Some(&broken)).unwrap();
        assert_eq!(check.status, GuiSelfTestCheckStatus::Warn);
        assert_eq!(check.message, "route failed");
        let unknown = Err(crate::errors::AppError::internal("IPC timeout"));
        assert_eq!(
            super::check_capture(&conn, Some(&unknown)).unwrap().status,
            GuiSelfTestCheckStatus::Warn
        );
        let manual = Ok(GuiTunStatus {
            enabled: true,
            healthy: true,
            auto_route: false,
            ..Default::default()
        });
        assert_eq!(
            super::check_capture(&conn, Some(&manual)).unwrap().status,
            GuiSelfTestCheckStatus::Warn
        );
        assert!(super::check_capture(&conn, None).is_none());
    }

    #[test]
    fn missing_active_proxy_config_blocks_startup() {
        let check = check_active_proxy_config(None);

        assert_eq!(check.key, "activeProxyConfig");
        assert_eq!(check.status, GuiSelfTestCheckStatus::Fail);
        assert!(check.message.contains("当前配置"));
    }

    #[test]
    fn missing_active_proxy_content_blocks_startup() {
        let check = check_active_proxy_content(None);

        assert_eq!(check.key, "activeProxyContent");
        assert_eq!(check.status, GuiSelfTestCheckStatus::Fail);
        assert!(check.message.contains("当前配置"));
    }

    #[test]
    fn unknown_kernel_health_warns_instead_of_passing_system_proxy_and_capture_checks() {
        use crate::models::zero_runtime::GuiTunStatus;
        use crate::services::system_proxy::SystemProxyStatus;

        let conn = GuiConnectionStatus {
            connected: false,
            stage: "status".into(),
            core_available: true,
            process: test_process_status(),
            system_proxy: Some(SystemProxyStatus {
                enabled: true,
                host: "127.0.0.1".into(),
                port: 7890,
                socks_enabled: false,
                socks_host: String::new(),
                socks_port: 0,
            }),
            system_proxy_owned: true,
            health: Some(crate::kernel::zero::queries::health_from_legacy_ping(Some(
                "0.0.2".into(),
            ))),
            health_probe_error: None,
            health_probe_error_code: None,
            stats: Default::default(),
            active_proxy_config_id: Some("p1".into()),
            local_proxy_host: "127.0.0.1".into(),
            local_proxy_port: 7890,
            last_error: None,
        };

        let proxy_check = super::check_system_proxy(&conn);
        assert_eq!(proxy_check.status, GuiSelfTestCheckStatus::Warn);
        assert!(proxy_check.message.contains("待确认"));

        let tun_off = Ok(GuiTunStatus {
            enabled: false,
            healthy: true,
            auto_route: true,
            ..Default::default()
        });
        let capture_proxy_only = super::check_capture(&conn, Some(&tun_off)).unwrap();
        assert_eq!(capture_proxy_only.status, GuiSelfTestCheckStatus::Warn);
        assert!(capture_proxy_only.message.contains("待确认"));

        let tun_on = Ok(GuiTunStatus {
            enabled: true,
            healthy: true,
            auto_route: true,
            ..Default::default()
        });
        let capture_tun = super::check_capture(&conn, Some(&tun_on)).unwrap();
        assert_eq!(capture_tun.status, GuiSelfTestCheckStatus::Warn);
        assert!(capture_tun.message.contains("待确认"));
    }
}
