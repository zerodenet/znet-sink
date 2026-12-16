//! Ordinary import boundary. File reads and material preparation share one lease.
//! Protected sources must not publish into the serializable ordinary profile model.
use crate::errors::{AppError, AppResult};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use znet_client_capabilities::files;
use znet_client_core::capability::{Budget, Manager, Permission};
const MAX_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn import(
    manager: &Manager,
    content: Option<String>,
    path: Option<String>,
) -> AppResult<Value> {
    import_with_options(manager, content, path, true)
}

pub(crate) fn import_with_options(
    manager: &Manager,
    content: Option<String>,
    path: Option<String>,
    preserve_rules: bool,
) -> AppResult<Value> {
    import_for_platform(
        manager,
        content,
        path,
        preserve_rules,
        cfg!(any(target_os = "android", target_os = "ios")),
    )
}

fn import_for_platform(
    manager: &Manager,
    content: Option<String>,
    path: Option<String>,
    preserve_rules: bool,
    native_mobile: bool,
) -> AppResult<Value> {
    let content = content.filter(|text| !text.trim().is_empty());
    let path = path
        .map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty());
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
            let value =
                parse_config_content_with_options(&content, preserve_rules).map_err(|error| {
                    parse_error = Some(error);
                    znet_client_core::capability::Error::InvalidRequest
                })?;
            let bytes = serde_json::to_vec(&value)
                .map_err(|_| znet_client_core::capability::Error::InvalidRequest)?
                .len();
            Ok((value, bytes))
        })
        .and_then(|resource| resource.take(&lease))
        .map_err(|error| parse_error.unwrap_or_else(|| failure(error)))
}

// Local material preparation and remote subscription publication have separate authority.
pub(crate) fn parse_config_content_with_options(
    content: &str,
    preserve_rules: bool,
) -> AppResult<Value> {
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::invalid_argument(
            "proxy config content must not be empty",
        ));
    }

    match serde_json::from_str::<Value>(content) {
        Ok(value) => {
            if crate::services::subscription_parser::singbox::looks_like_singbox_config(&value) {
                return crate::services::subscription_parser::singbox::convert_singbox_to_zero(
                    &value,
                );
            }
            if looks_like_local_clash_object(&value) {
                return convert_local_clash_value(value, preserve_rules);
            }
            Ok(value)
        }
        Err(error) => {
            if crate::services::subscription_parser::surge::looks_like_surge_config(content) {
                return crate::services::subscription_parser::surge::convert_surge_to_zero(content);
            }
            if !content.starts_with('{') && !content.starts_with('[') {
                if let Some(clash_result) = try_parse_local_clash_yaml(content, preserve_rules) {
                    return clash_result;
                }
                if let Some(third_party_result) =
                    crate::services::subscription_parser::parse_base64_third_party_config_if_applicable(
                        content, |decoded| try_parse_local_clash_yaml(decoded, preserve_rules),
                    )
                {
                    return third_party_result;
                }
                if let Some(uri_result) =
                    crate::services::subscription_parser::parse_uri_list_if_applicable(content)
                {
                    return uri_result;
                }
            }
            Err(AppError {
                code: "invalid_argument",
                message: format!("proxy config must be valid JSON: {error}"),
                details: None,
            })
        }
    }
}

fn looks_like_local_clash_object(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    // Native Zero top-level fields take precedence over a Clash-only key.
    // Do not silently discard a native document that also contains `proxies`.
    const NATIVE_ZERO_MAIN_FIELDS: [&str; 8] = [
        "schema_version",
        "endpoints",
        "inbounds",
        "outbounds",
        "outbound_groups",
        "runtime",
        "route",
        "api",
    ];
    if NATIVE_ZERO_MAIN_FIELDS
        .iter()
        .any(|key| obj.contains_key(*key))
    {
        return false;
    }
    obj.contains_key("proxies")
        || obj
            .get("proxy-providers")
            .and_then(Value::as_object)
            .is_some_and(|items| !items.is_empty())
}

pub(super) fn try_parse_local_clash_yaml(
    content: &str,
    preserve_rules: bool,
) -> Option<AppResult<Value>> {
    let yaml_root = serde_yaml::from_str::<Value>(content).ok()?;
    looks_like_local_clash_object(&yaml_root)
        .then(|| convert_local_clash_value(yaml_root, preserve_rules))
}

fn convert_local_clash_value(mut yaml_root: Value, preserve_rules: bool) -> AppResult<Value> {
    let obj = yaml_root
        .as_object()
        .ok_or_else(|| AppError::invalid_argument("Clash 配置必须是 JSON 对象或 YAML 映射"))?;
    let has_inline_proxies = obj
        .get("proxies")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    let proxy_provider_names: std::collections::BTreeSet<&str> = obj
        .get("proxy-providers")
        .and_then(Value::as_object)
        .map(|items| items.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let has_proxy_providers = !proxy_provider_names.is_empty();
    let references_proxy_providers = has_proxy_providers
        && obj
            .get("proxy-groups")
            .and_then(Value::as_array)
            .is_some_and(|groups| {
                groups.iter().any(|group| {
                    let Some(g) = group.as_object() else {
                        return false;
                    };
                    let includes_providers = g
                        .get("include-all")
                        .or_else(|| g.get("include_all"))
                        .or_else(|| g.get("include-all-providers"))
                        .or_else(|| g.get("include_all_providers"))
                        .and_then(Value::as_bool)
                        == Some(true);
                    let uses_provider =
                        g.get("use").and_then(Value::as_array).is_some_and(|uses| {
                            uses.iter()
                                .filter_map(Value::as_str)
                                .any(|name| proxy_provider_names.contains(name.trim()))
                        });
                    includes_providers || uses_provider
                })
            });
    if has_proxy_providers && (!has_inline_proxies || references_proxy_providers) {
        return Err(AppError::invalid_argument(
            "本地 YAML 包含未解析的远端 proxy-providers 依赖，请改用远程订阅链接导入",
        ));
    }
    let unresolved_rules = obj
        .get("rules")
        .and_then(Value::as_array)
        .is_some_and(|rules| {
            rules.iter().filter_map(Value::as_str).any(|rule| {
                rule.split(',')
                    .next()
                    .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("RULE-SET"))
            })
        });
    if preserve_rules && unresolved_rules {
        return Err(AppError::invalid_argument(
            "本地 YAML 包含远端 rule-providers 依赖，请改用远程订阅链接导入或移除远端规则集引用",
        ));
    }
    if !preserve_rules {
        if let Some(obj) = yaml_root.as_object_mut() {
            obj.remove("rules");
        }
    }
    let (mut content, _) = crate::services::subscription_parser::convert_clash_to_zero(&yaml_root)?;
    if !preserve_rules {
        crate::services::proxy_config::subscription_options::strip_imported_route_rules(
            &mut content,
        );
    }
    Ok(content)
}

#[cfg(test)]
#[path = "material_tests.rs"]
mod tests;
