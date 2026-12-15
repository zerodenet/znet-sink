//! Ordinary import boundary. File reads and material preparation share one lease.
//! Protected sources must not publish into the serializable ordinary profile model.
use crate::{
    errors::{AppError, AppResult},
    models::proxy_config::SubscriptionFormat,
    services::subscription_parser::{self, RemoteRuleSetRef},
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use znet_client_capabilities::files;
use znet_client_core::capability::{Budget, Manager, Permission};
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct PreparedImport {
    pub content: Value,
    pub remote_rule_sets: Vec<RemoteRuleSetRef>,
    pub raw_json_text: Option<String>,
}

pub(crate) fn import(
    manager: &Manager,
    content: Option<String>,
    path: Option<String>,
) -> AppResult<Value> {
    import_for_platform(
        manager,
        content,
        path,
        cfg!(any(target_os = "android", target_os = "ios")),
    )
}

pub(crate) fn prepare_import(
    manager: &Manager,
    content: Option<String>,
    path: Option<String>,
) -> AppResult<PreparedImport> {
    prepare_import_for_platform(
        manager,
        content,
        path,
        cfg!(any(target_os = "android", target_os = "ios")),
    )
}

fn import_for_platform(
    manager: &Manager,
    content: Option<String>,
    path: Option<String>,
    native_mobile: bool,
) -> AppResult<Value> {
    prepare_import_for_platform(manager, content, path, native_mobile)
        .map(|prepared| prepared.content)
}

fn prepare_import_for_platform(
    manager: &Manager,
    content: Option<String>,
    path: Option<String>,
    native_mobile: bool,
) -> AppResult<PreparedImport> {
    let content = content.filter(|text| !text.trim().is_empty());
    let path = path
        .map(|raw| raw.trim().to_string())
        .filter(|raw| !raw.is_empty());
    if native_mobile && content.is_none() && path.is_some() {
        return Err(AppError {
            code: "mobile_file_import_not_adapted",
            message: "移动端系统文件授权与内容 URI 读取尚未适配，请粘贴配置内容导入；不会读取桌面文件路径。".into(),
            details: Some(serde_json::json!({ "alternative": "paste-content" })),
        });
    }
    let selected = if content.is_none() {
        path.map(|path| files::Selection::from_user_path(path.into()))
    } else {
        None
    };
    let prepare = Permission::new("configuration.prepare", "import");
    let mut grants = BTreeSet::from([prepare.clone()]);
    if let Some(selected) = &selected {
        grants.insert(selected.permission());
    }
    let failure = |error| AppError::invalid_argument(format!("配置材料读取或准备失败：{error}"));
    let policy = manager
        .admit(
            "builtin.config-import".into(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .map_err(failure)?;
    policy
        .authorize(grants, Duration::from_secs(30))
        .map_err(failure)?;
    let lease = policy
        .begin(
            Budget {
                calls: 2,
                resource_bytes: MAX_BYTES,
                timeout: Duration::from_secs(30),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .map_err(failure)?;
    let content = match (content, selected) {
        (Some(text), _) => text,
        (_, Some(selected)) => {
            let bytes = files::read(&lease, &selected, MAX_BYTES)
                .and_then(|resource| resource.take(&lease))
                .map_err(failure)?;
            String::from_utf8(bytes)
                .map_err(|_| AppError::invalid_argument("配置文件必须使用 UTF-8 编码"))?
        }
        _ => {
            return Err(AppError::invalid_argument(
                "content or path is required to import proxy config",
            ))
        }
    };
    // Preserve detailed parser errors without putting source text in operation metadata.
    let mut parse_error = None;
    lease
        .execute(&prepare, || {
            if content.len() > MAX_BYTES {
                return Err(znet_client_core::capability::Error::BudgetExceeded);
            }
            let prepared = parse_prepared_import(&content).map_err(|error| {
                parse_error = Some(error);
                znet_client_core::capability::Error::InvalidRequest
            })?;
            let bytes = serde_json::to_vec(&prepared.content)
                .map_err(|_| znet_client_core::capability::Error::InvalidRequest)?
                .len();
            Ok((prepared, bytes))
        })
        .and_then(|resource| resource.take(&lease))
        .map_err(|error| parse_error.unwrap_or_else(|| failure(error)))
}

fn parse_prepared_import(raw: &str) -> AppResult<PreparedImport> {
    let without_bom = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let trimmed = without_bom.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "imported configuration content must not be empty",
        ));
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if value.is_object() {
            let remote_rule_sets = subscription_parser::extract_zero_url_rule_sets(&value)?;
            return Ok(PreparedImport {
                content: value,
                remote_rule_sets,
                raw_json_text: Some(without_bom.to_string()),
            });
        }
    }
    let parsed =
        subscription_parser::parse_subscription_content(trimmed, SubscriptionFormat::Auto)?;
    Ok(PreparedImport {
        content: parsed.content,
        remote_rule_sets: parsed.remote_rule_sets,
        raw_json_text: None,
    })
}

#[cfg(test)]
#[path = "material_tests.rs"]
mod tests;
