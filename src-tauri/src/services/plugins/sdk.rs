//! Business-neutral plugin SDK execution for signed management pages.

use super::*;
use crate::services::common::now_unix_ms;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hpke::{
    aead::ChaCha20Poly1305, kdf::HkdfSha256, kem::X25519HkdfSha256, setup_receiver, setup_sender,
    Deserializable, Kem as KemTrait, OpModeR, OpModeS, Serializable,
};
use ring::{aead, hmac};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use znet_plugin_sandbox::{
    contract::{Capability, Error, Request},
    sdk::{Call, ErrorCode, Failure, Method},
};

fn public_detail_string(details: Option<&Value>, keys: &[&str]) -> Option<String> {
    let details = details?.as_object()?;
    keys.iter()
        .find_map(|key| details.get(*key).and_then(Value::as_str))
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-[]".contains(&byte))
        })
        .map(ToOwned::to_owned)
}

/// Convert an internal application error into the deliberately small public
/// plugin failure envelope. Arbitrary details, paths, database messages and
/// causes are never copied into the guest boundary.
pub(crate) fn public_failure(error: AppError) -> Failure {
    if let Some((code, message)) = invocation_public_fields(error.code) {
        return Failure {
            code,
            message: message.into(),
            field_path: None,
            diagnostics: Vec::new(),
            retry_after_ms: None,
        };
    }
    let code = match error.code {
        "invalid_argument" => ErrorCode::InvalidRequest,
        "not_found" => ErrorCode::NotFound,
        "conflict" => ErrorCode::Busy,
        "unavailable"
        | "plugin_secret_transport"
        | "plugin_system_notification_unavailable"
        | "plugin_secure_store_unavailable"
        | "plugin_callback_unavailable" => ErrorCode::Transport,
        "plugin_system_notification_denied" => ErrorCode::PermissionDenied,
        "plugin_vm_file_unsupported" => ErrorCode::Unsupported,
        "plugin_platform_unavailable" => ErrorCode::Unsupported,
        "plugin_host_suspended" => ErrorCode::Cancelled,
        "plugin_notification_rate_limited"
        | "plugin_log_rate_limited"
        | "plugin_callback_budget" => ErrorCode::BudgetExceeded,
        "plugin_sdk_deadline" => ErrorCode::Deadline,
        "plugin_sdk_result_budget" => ErrorCode::BudgetExceeded,
        "config_apply_uncertain" | "plugin_storage_migration_uncertain" => ErrorCode::Uncertain,
        _ => ErrorCode::PermissionDenied,
    };
    let field_path = public_detail_string(error.details.as_ref(), &["fieldPath", "field_path"]);
    let diagnostics = error
        .details
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|details| {
            details
                .get("publicDiagnostics")
                .or_else(|| details.get("diagnostics"))
        })
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|value| !value.is_empty())
        .take(8)
        .map(|value| value.chars().take(240).collect())
        .collect();
    let retry_after_ms = error
        .details
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|details| {
            details
                .get("retryAfterMs")
                .or_else(|| details.get("retry_after_ms"))
                .and_then(Value::as_u64)
        });
    let message = match error.code {
        "plugin_vm_file_unsupported" => {
            "插件 VM 文件读写尚未接入可信系统文件选择；不能使用脚本提供的路径".into()
        }
        "plugin_platform_unavailable" | "plugin_host_suspended" => error.message,
        "invalid_argument"
        | "not_found"
        | "conflict"
        | "authorization_cancelled"
        | "plugin_notification_rate_limited"
        | "plugin_system_notification_denied"
        | "plugin_log_rate_limited"
        | "plugin_sdk_deadline"
        | "plugin_sdk_result_budget" => error.message,
        "plugin_system_notification_unavailable" => {
            "系统通知暂不可用，请检查系统通知设置或稍后重试".into()
        }
        "plugin_secure_store_unavailable" => super::vault::unavailable().message,
        "plugin_callback_unavailable" => "浏览器回调接收通道暂不可用".into(),
        "plugin_callback_budget" => "浏览器回调会话达到容量限制，请取消旧会话或等待到期".into(),
        "plugin_storage_migration_uncertain" => namespace::MIGRATION_UNCERTAIN.into(),
        _ => "插件宿主拒绝了本次操作".into(),
    };
    Failure {
        code,
        message,
        field_path,
        diagnostics,
        retry_after_ms,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationArgs {
    #[serde(default = "default_notification_kind")]
    kind: String,
    message: String,
    #[serde(default)]
    duration_ms: Option<u64>,
    #[serde(default)]
    action: Option<NotificationActionArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginLogArgs {
    level: crate::models::logs::LogLevel,
    message: String,
    #[serde(default)]
    fields: Option<Value>,
}

impl PluginLogArgs {
    fn validate(&self) -> AppResult<()> {
        if self.message.trim().is_empty() || self.message.len() > 2_048 {
            return Err(AppError::invalid_argument("插件日志消息为空或超过 2 KiB"));
        }
        if self.fields.as_ref().is_some_and(|fields| {
            serde_json::to_vec(fields).map_or(true, |bytes| bytes.len() > 4_096)
        }) {
            return Err(AppError::invalid_argument("插件日志字段超过 4 KiB"));
        }
        Ok(())
    }

    fn trusted_fields(&self, plugin_id: &str, component_id: &str) -> Value {
        json!({"pluginId": plugin_id, "componentId": component_id, "data": self.fields})
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NotificationActionArgs {
    page_id: String,
    route: String,
    #[serde(default)]
    reference: Option<String>,
}

fn default_notification_kind() -> String {
    "info".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StorageAreaArgs {
    area: namespace::Area,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StorageGetArgs {
    area: namespace::Area,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateCompareArgs {
    key: String,
    expected: Option<String>,
    updates: std::collections::BTreeMap<String, Option<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoragePutArgs {
    area: namespace::Area,
    key: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StorageMigrationArgs {
    area: namespace::Area,
    from: u32,
    to: u32,
    values: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SchedulePutArgs {
    task_id: String,
    action: String,
    interval_seconds: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScheduleDeleteArgs {
    task_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserOpenArgs {
    url: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CallbackArgs {
    session_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileReadArgs {
    selected_path: String,
    #[serde(default)]
    max_bytes: Option<usize>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileWriteArgs {
    selected_path: String,
    data_base64: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MaterialArgs {
    data_base64: String,
    #[serde(default = "default_material_purpose")]
    purpose: String,
    #[serde(default)]
    lifetime_ms: Option<u64>,
}
fn default_material_purpose() -> String {
    "material".into()
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HandleArgs {
    handle: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SecretReceiveArgs {
    url: String,
    #[serde(default = "default_post")]
    method: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body_base64: Option<String>,
    #[serde(default)]
    lifetime_ms: Option<u64>,
}
fn default_post() -> String {
    "POST".into()
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CryptoArgs {
    operation: String,
    key_handle: String,
    #[serde(default)]
    data_base64: Option<String>,
    #[serde(default)]
    input_handle: Option<String>,
    #[serde(default)]
    nonce_base64: Option<String>,
    #[serde(default)]
    aad_base64: Option<String>,
    #[serde(default)]
    lifetime_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConfiguredRequestArgs {
    url: String,
    #[serde(default = "default_post")]
    method: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body_base64: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default = "default_network_route")]
    route: String,
}

fn default_network_route() -> String {
    "direct".into()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PersistentSecretArgs {
    key: String,
    #[serde(default)]
    value_base64: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CompareSecretArgs {
    key: String,
    expected_base64: String,
    value_base64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CryptoKeyArgs {
    #[serde(default)]
    existing_only: bool,
    key_name: String,
    #[serde(default)]
    data_base64: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CryptoVerifyArgs {
    public_key_base64: String,
    data_base64: String,
    signature_base64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CryptoDigestArgs {
    data_base64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HpkeSealArgs {
    recipient_public_key_base64: String,
    info_base64: String,
    aad_base64: String,
    plaintext_base64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HpkeOpenArgs {
    #[serde(default)]
    release_on_success: bool,
    private_key_handle: String,
    sender_public_key_base64: String,
    info_base64: String,
    aad_base64: String,
    encapsulation_base64: String,
    ciphertext_base64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SubscriptionApplyArgs {
    provider_id: String,
    remote_subscription_id: String,
    source_name: String,
    subscription_name: String,
    content: String,
    format: String,
    #[serde(default)]
    revision: Option<String>,
    #[serde(default)]
    sealed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ManagedUsageArgs {
    #[serde(default)]
    used_bytes: Option<u64>,
    #[serde(default)]
    total_bytes: Option<u64>,
    #[serde(default)]
    expire_at_unix_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SubscriptionMetadataUpdateArgs {
    provider_id: String,
    remote_subscription_id: String,
    usage: ManagedUsageArgs,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SubscriptionSyncCompleteArgs {
    provider_id: String,
    remote_subscription_id: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SubscriptionRemoveArgs {
    subscription_id: String,
    #[serde(default)]
    #[allow(dead_code)]
    remove_associated_config: bool,
}

pub(crate) struct PreparedManagedSubscription {
    input: crate::models::proxy_config::ManagedConfigApplyInput,
    authorization: ManagedSubscriptionAuthorization,
}

pub(crate) struct PreparedManagedSubscriptionMetadataUpdate {
    pub(crate) input: crate::models::proxy_config::ManagedConfigMetadataUpdate,
    pub(crate) authorization: ManagedSubscriptionAuthorization,
}

pub(crate) struct PreparedManagedSubscriptionSyncComplete {
    pub(crate) input: crate::models::proxy_config::ManagedConfigSyncComplete,
    pub(crate) authorization: ManagedSubscriptionAuthorization,
}

impl PreparedManagedSubscription {
    pub(crate) fn into_parts(
        self,
    ) -> (
        crate::models::proxy_config::ManagedConfigApplyInput,
        ManagedSubscriptionAuthorization,
    ) {
        (self.input, self.authorization)
    }
}

pub(crate) struct ManagedSubscriptionAuthorization {
    _activity: super::uninstall::storage::Activity,
    lease: znet_plugin_sandbox::policy::Lease,
    request: Request,
}

pub(crate) struct PreparedManagedSubscriptionRemoval {
    pub(crate) subscription_id: String,
    pub(crate) remove_associated_config: bool,
    pub(crate) authorization: ManagedSubscriptionAuthorization,
}

impl ManagedSubscriptionAuthorization {
    pub(crate) fn check(&self) -> AppResult<()> {
        self.lease
            .check(Some(&self.request))
            .map_err(invocation_failure)
    }
}

type HpkeKem = X25519HkdfSha256;
type HpkeAead = ChaCha20Poly1305;
type HpkeKdf = HkdfSha256;

impl Host {
    fn write_plugin_log(
        &self,
        state: &crate::state::app_state::AppState,
        plugin_id: &str,
        component_id: &str,
        arguments: Value,
    ) -> AppResult<()> {
        use crate::models::logs::LogSource;
        let args: PluginLogArgs = decode(arguments)?;
        args.validate()?;
        let now = now_unix_ms();
        let owner = format!("{plugin_id}/{component_id}");
        {
            let mut limits = self.log_times.lock().unwrap();
            let times = limits.entry(owner).or_default();
            while times
                .front()
                .is_some_and(|time| now.saturating_sub(*time) >= 60_000)
            {
                times.pop_front();
            }
            if times.len() >= 120 {
                return Err(AppError {
                    code: "plugin_log_rate_limited",
                    message: "插件日志写入过于频繁，请稍后重试".into(),
                    details: Some(json!({"retryAfterMs": 60_000})),
                });
            }
            times.push_back(now);
        }
        // Identity is host-derived; plugin-provided fields remain nested and cannot
        // impersonate another component or a client/kernel log source.
        let fields = args.trusted_fields(plugin_id, component_id);
        crate::services::logs::append_entry(
            state,
            LogSource::Plugin,
            args.level,
            args.message.trim().to_owned(),
            Some(fields),
        )?;
        Ok(())
    }

    pub(crate) fn managed_subscription_input_with_lease(
        &self,
        plugin_id: &str,
        lease: &znet_plugin_sandbox::policy::Lease,
        call: Call,
    ) -> AppResult<(
        crate::models::proxy_config::ManagedConfigApplyInput,
        Request,
    )> {
        if !call.validate()
            || call.method != Method::SubscriptionApply
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅请求无效"));
        }
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let request = call.request;
        let args: SubscriptionApplyArgs = decode(call.arguments)?;
        Ok((
            crate::models::proxy_config::ManagedConfigApplyInput {
                plugin_id: plugin_id.to_owned(),
                url: args.provider_id.clone(),
                provider_id: args.provider_id,
                remote_subscription_id: args.remote_subscription_id,
                name: args.subscription_name,
                source_name: Some(args.source_name),
                content: args.content,
                format: args.format,
                revision: args.revision,
                sealed: args.sealed,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
            },
            request,
        ))
    }

    pub(crate) fn managed_subscription_removal_with_lease(
        &self,
        lease: &znet_plugin_sandbox::policy::Lease,
        call: Call,
    ) -> AppResult<(String, bool, Request)> {
        if !call.validate()
            || call.method != Method::SubscriptionRemove
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅移除请求无效"));
        }
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let request = call.request;
        let args: SubscriptionRemoveArgs = decode(call.arguments)?;
        Ok((args.subscription_id, args.remove_associated_config, request))
    }

    pub(crate) fn managed_subscription_metadata_with_lease(
        &self,
        plugin_id: &str,
        lease: &znet_plugin_sandbox::policy::Lease,
        call: Call,
    ) -> AppResult<(
        crate::models::proxy_config::ManagedConfigMetadataUpdate,
        Request,
    )> {
        if !call.validate()
            || call.method != Method::SubscriptionMetadataUpdate
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅用量请求无效"));
        }
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let request = call.request;
        let args: SubscriptionMetadataUpdateArgs = decode(call.arguments)?;
        Ok((
            crate::models::proxy_config::ManagedConfigMetadataUpdate {
                plugin_id: plugin_id.to_owned(),
                provider_id: args.provider_id,
                remote_subscription_id: args.remote_subscription_id,
                used_bytes: args.usage.used_bytes,
                total_bytes: args.usage.total_bytes,
                expire_at_unix_ms: args.usage.expire_at_unix_ms,
            },
            request,
        ))
    }

    pub(crate) fn managed_subscription_sync_complete_with_lease(
        &self,
        plugin_id: &str,
        lease: &znet_plugin_sandbox::policy::Lease,
        call: Call,
    ) -> AppResult<(
        crate::models::proxy_config::ManagedConfigSyncComplete,
        Request,
    )> {
        if !call.validate()
            || call.method != Method::SubscriptionSyncComplete
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅同步完成请求无效"));
        }
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let request = call.request;
        let args: SubscriptionSyncCompleteArgs = decode(call.arguments)?;
        Ok((
            crate::models::proxy_config::ManagedConfigSyncComplete {
                plugin_id: plugin_id.to_owned(),
                provider_id: args.provider_id,
                remote_subscription_id: args.remote_subscription_id,
                revision: Some(args.revision),
            },
            request,
        ))
    }

    pub(crate) fn prepare_managed_subscription(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        call: Call,
    ) -> AppResult<PreparedManagedSubscription> {
        if !call.validate()
            || call.method != Method::SubscriptionApply
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅请求无效"));
        }
        let (component, authority) =
            self.sdk_context(manager, plugin_id, component_id, &call.request)?;
        let lease = authority
            .begin_host_call(
                &component,
                Duration::from_millis(call.budget.timeout_ms),
                call.budget.max_result_bytes,
            )
            .map_err(io::failure)?;
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let args: SubscriptionApplyArgs = decode(call.arguments)?;
        Ok(PreparedManagedSubscription {
            input: crate::models::proxy_config::ManagedConfigApplyInput {
                plugin_id: plugin_id.to_owned(),
                url: args.provider_id.clone(),
                provider_id: args.provider_id,
                remote_subscription_id: args.remote_subscription_id,
                name: args.subscription_name,
                source_name: Some(args.source_name),
                content: args.content,
                format: args.format,
                revision: args.revision,
                sealed: args.sealed,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
            },
            authorization: ManagedSubscriptionAuthorization {
                _activity: self.activity_checked(manager, plugin_id)?,
                lease,
                request: call.request,
            },
        })
    }

    pub(crate) fn prepare_managed_subscription_removal(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        call: Call,
    ) -> AppResult<PreparedManagedSubscriptionRemoval> {
        if !call.validate()
            || call.method != Method::SubscriptionRemove
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅移除请求无效"));
        }
        let (component, authority) =
            self.sdk_context(manager, plugin_id, component_id, &call.request)?;
        let lease = authority
            .begin_host_call(
                &component,
                Duration::from_millis(call.budget.timeout_ms),
                call.budget.max_result_bytes,
            )
            .map_err(io::failure)?;
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let args: SubscriptionRemoveArgs = decode(call.arguments)?;
        Ok(PreparedManagedSubscriptionRemoval {
            subscription_id: args.subscription_id,
            remove_associated_config: args.remove_associated_config,
            authorization: ManagedSubscriptionAuthorization {
                _activity: self.activity_checked(manager, plugin_id)?,
                lease,
                request: call.request,
            },
        })
    }

    pub(crate) fn prepare_managed_subscription_metadata_update(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        call: Call,
    ) -> AppResult<PreparedManagedSubscriptionMetadataUpdate> {
        if !call.validate()
            || call.method != Method::SubscriptionMetadataUpdate
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅用量请求无效"));
        }
        let (component, authority) =
            self.sdk_context(manager, plugin_id, component_id, &call.request)?;
        let lease = authority
            .begin_host_call(
                &component,
                Duration::from_millis(call.budget.timeout_ms),
                call.budget.max_result_bytes,
            )
            .map_err(io::failure)?;
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let args: SubscriptionMetadataUpdateArgs = decode(call.arguments)?;
        Ok(PreparedManagedSubscriptionMetadataUpdate {
            input: crate::models::proxy_config::ManagedConfigMetadataUpdate {
                plugin_id: plugin_id.to_owned(),
                provider_id: args.provider_id,
                remote_subscription_id: args.remote_subscription_id,
                used_bytes: args.usage.used_bytes,
                total_bytes: args.usage.total_bytes,
                expire_at_unix_ms: args.usage.expire_at_unix_ms,
            },
            authorization: ManagedSubscriptionAuthorization {
                _activity: self.activity_checked(manager, plugin_id)?,
                lease,
                request: call.request,
            },
        })
    }

    pub(crate) fn prepare_managed_subscription_sync_complete(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        call: Call,
    ) -> AppResult<PreparedManagedSubscriptionSyncComplete> {
        if !call.validate()
            || call.method != Method::SubscriptionSyncComplete
            || call.request.capability != Capability::SubscriptionsManage
        {
            return Err(AppError::invalid_argument("插件托管订阅同步完成请求无效"));
        }
        let (component, authority) =
            self.sdk_context(manager, plugin_id, component_id, &call.request)?;
        let lease = authority
            .begin_host_call(
                &component,
                Duration::from_millis(call.budget.timeout_ms),
                call.budget.max_result_bytes,
            )
            .map_err(io::failure)?;
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let args: SubscriptionSyncCompleteArgs = decode(call.arguments)?;
        Ok(PreparedManagedSubscriptionSyncComplete {
            input: crate::models::proxy_config::ManagedConfigSyncComplete {
                plugin_id: plugin_id.to_owned(),
                provider_id: args.provider_id,
                remote_subscription_id: args.remote_subscription_id,
                revision: Some(args.revision),
            },
            authorization: ManagedSubscriptionAuthorization {
                _activity: self.activity_checked(manager, plugin_id)?,
                lease,
                request: call.request,
            },
        })
    }

    pub(super) fn configured_origin(
        &self,
        plugin_id: &str,
        component_id: &str,
        field: &str,
        request_url: &str,
    ) -> AppResult<String> {
        let key = format!("{plugin_id}/{component_id}");
        let state = self.state.lock().unwrap();
        let loaded = state.loaded.get(&key).ok_or_else(stale)?;
        let schema = loaded
            .component
            .manifest()
            .configuration
            .as_ref()
            .ok_or_else(|| AppError::invalid_argument("插件没有声明配置模式"))?;
        let mut values = schema.defaults();
        values.extend(loaded.configuration.clone());
        schema
            .validate_values(&values)
            .map_err(|_| AppError::invalid_argument("插件来源配置尚未完成"))?;
        let value = values
            .get(field)
            .ok_or_else(|| AppError::invalid_argument("声明的来源配置字段不存在"))?;
        let configuration_field = schema
            .fields
            .iter()
            .find(|candidate| candidate.id == field)
            .ok_or_else(|| AppError::invalid_argument("声明的来源配置字段不存在"))?;
        let requested_origin =
            znet_client_capabilities::network::origin(request_url).map_err(io::failure)?;
        let allowed = configuration_field
            .https_origins(value)
            .ok_or_else(|| AppError::invalid_argument("已配置来源必须是精确的 HTTPS origin"))?;
        allowed
            .into_iter()
            .find(|origin| origin == &requested_origin)
            .ok_or_else(|| AppError::invalid_argument("请求地址不在插件已配置的 HTTPS 来源中"))
    }

    pub(super) fn sdk_context(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        request: &Request,
    ) -> AppResult<(
        Arc<znet_plugin_sandbox::contract::Component>,
        znet_plugin_sandbox::policy::Authority,
    )> {
        let _root_reservation = super::uninstall::storage::RootGuard::acquire(&self.root()?)?;
        self.checked_rescan(manager)?;
        let key = format!("{plugin_id}/{component_id}");
        let state = self.state.lock().unwrap();
        let loaded = state
            .loaded
            .get(&key)
            .ok_or_else(|| invocation_failure(Error::Revoked))?;
        let manifest = loaded.component.manifest();
        if manifest.plugin_id != plugin_id || manifest.component_id != component_id {
            return Err(invocation_failure(Error::Revoked));
        }
        if !loaded.consent.enabled {
            return Err(invocation_failure(Error::Disabled));
        }
        if loaded.blocked.is_some()
            || !loaded.consent.grants.contains(request)
            || !manifest
                .required
                .iter()
                .chain(&manifest.optional)
                .any(|declared| declared == request)
        {
            return Err(invocation_failure(Error::PermissionDenied));
        }
        Ok((
            Arc::clone(&loaded.component),
            loaded
                .authority
                .clone()
                .ok_or_else(|| invocation_failure(Error::Revoked))?,
        ))
    }

    pub fn sdk_call(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        call: Call,
    ) -> AppResult<Value> {
        self.sdk_call_with_network_proxy(manager, plugin_id, component_id, call, None, None)
    }

    pub(crate) fn sdk_call_with_network_proxy(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        call: Call,
        network_proxy: Option<String>,
        log_state: Option<&crate::state::app_state::AppState>,
    ) -> AppResult<Value> {
        if !call.validate() || !method_matches(call.method, call.request.capability) {
            return Err(AppError::invalid_argument("插件 SDK 请求格式或能力不匹配"));
        }
        let budget = call.budget;
        let (component, authority) =
            self.sdk_context(manager, plugin_id, component_id, &call.request)?;
        let lease = authority
            .begin_host_call(
                &component,
                Duration::from_millis(budget.timeout_ms),
                budget.max_result_bytes,
            )
            .map_err(io::failure)?;
        self.sdk_call_with_lease(
            manager,
            plugin_id,
            component_id,
            &lease,
            call,
            network_proxy,
            log_state,
        )
    }

    pub(crate) fn sdk_call_with_lease(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        lease: &znet_plugin_sandbox::policy::Lease,
        call: Call,
        network_proxy: Option<String>,
        log_state: Option<&crate::state::app_state::AppState>,
    ) -> AppResult<Value> {
        let _activity = self.activity_checked(manager, plugin_id)?;

        if let Some(reason) = self.platform.unsupported_reason(&call.request) {
            return Err(super::platform::unavailable(reason));
        }

        validate_page_call(&call)?;
        // BrowserOpen only prepares a checked URL here. The actual OS action
        // consumes this original invocation in open_browser_with_lease.
        if call.method == Method::BrowserOpen {
            return self.sdk_call_in_original_invocation(
                manager,
                plugin_id,
                component_id,
                lease,
                call,
                network_proxy,
                log_state,
            );
        }
        let request = call.request.clone();
        execute_original(lease, &request, || {
            self.sdk_call_in_original_invocation(
                manager,
                plugin_id,
                component_id,
                lease,
                call,
                network_proxy,
                log_state,
            )
        })
    }

    fn sdk_call_in_original_invocation(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        lease: &znet_plugin_sandbox::policy::Lease,
        call: Call,
        network_proxy: Option<String>,
        log_state: Option<&crate::state::app_state::AppState>,
    ) -> AppResult<Value> {
        if !call.validate() || !method_matches(call.method, call.request.capability) {
            return Err(AppError::invalid_argument("插件 SDK 请求格式或能力不匹配"));
        }
        let budget = call.budget;
        let started = Instant::now();
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let value = match call.method {
            Method::LogWrite => {
                let state =
                    log_state.ok_or_else(|| AppError::invalid_argument("插件日志宿主不可用"))?;
                self.write_plugin_log(state, plugin_id, component_id, call.arguments)?;
                Value::Bool(true)
            }
            Method::RuntimeStatusRead => {
                let state =
                    log_state.ok_or_else(|| AppError::invalid_argument("运行态宿主不可用"))?;
                let summary = read_runtime_status_summary(state);
                serde_json::to_value(summary).map_err(io::failure)?
            }
            Method::StorageGet => {
                let args: StorageGetArgs = decode(call.arguments)?;
                serde_json::to_value(self.storage_get(plugin_id, args.area, &args.key)?)
                    .map_err(io::failure)?
            }
            Method::StorageCompareExchange => {
                let _guard = self.operation_guard()?;
                let read = Request {
                    capability: Capability::StorageRead,
                    scope: call.request.scope.clone(),
                };
                let check = || {
                    lease.check(Some(&read)).map_err(invocation_failure)?;
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                };
                check()?;
                let args: StateCompareArgs = decode(call.arguments)?;
                let publisher = self.namespace_publisher(plugin_id)?;
                let root = self.root()?;
                let current = namespace::get(
                    &root,
                    &publisher,
                    plugin_id,
                    namespace::Area::State,
                    &args.key,
                )?;
                check()?;
                if current != args.expected {
                    Value::Bool(false)
                } else {
                    namespace::apply_runtime_updates_checked(
                        &root,
                        &publisher,
                        plugin_id,
                        args.updates,
                        &check,
                    )?;
                    Value::Bool(true)
                }
            }
            Method::StoragePut => {
                let args: StoragePutArgs = decode(call.arguments)?;
                self.storage_put_checked(plugin_id, args.area, args.key, args.value, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })?;
                Value::Bool(true)
            }
            Method::StorageDelete => {
                let args: StorageGetArgs = decode(call.arguments)?;
                self.storage_delete_checked(plugin_id, args.area, &args.key, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })?;
                Value::Bool(true)
            }
            Method::StorageList => {
                let args: StorageAreaArgs = decode(call.arguments)?;
                json!({"keys": self.storage_list(plugin_id, args.area)?})
            }
            Method::StorageExport => {
                let args: StorageAreaArgs = decode(call.arguments)?;
                let (schema_version, values) = self.storage_export(plugin_id, args.area)?;
                json!({"schemaVersion":schema_version,"values":values})
            }
            Method::StorageClear => {
                let args: StorageAreaArgs = decode(call.arguments)?;
                self.storage_clear_checked(plugin_id, args.area, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })?;
                Value::Bool(true)
            }
            Method::StorageMigrate => {
                let args: StorageMigrationArgs = decode(call.arguments)?;
                self.storage_migrate_checked(
                    plugin_id,
                    args.area,
                    namespace::Migration {
                        from: args.from,
                        to: args.to,
                        values: args.values,
                    },
                    &|| lease.check(Some(&call.request)).map_err(invocation_failure),
                )?;
                Value::Bool(true)
            }
            Method::NotificationPost => {
                self.notification(plugin_id, component_id, call.arguments)?
            }
            Method::SchedulePut => {
                let args: SchedulePutArgs = decode(call.arguments)?;
                serde_json::to_value(self.schedule_put_checked(
                    plugin_id,
                    component_id,
                    args.task_id,
                    args.action,
                    args.interval_seconds,
                    &|| lease.check(Some(&call.request)).map_err(invocation_failure),
                )?)
                .map_err(io::failure)?
            }
            Method::ScheduleList => {
                serde_json::to_value(self.schedule_list(plugin_id, component_id)?)
                    .map_err(io::failure)?
            }
            Method::ScheduleDelete => {
                let args: ScheduleDeleteArgs = decode(call.arguments)?;
                self.schedule_delete_checked(plugin_id, component_id, &args.task_id, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })?;
                Value::Bool(true)
            }
            Method::BrowserOpen => {
                let args: BrowserOpenArgs = decode(call.arguments)?;
                let origin =
                    znet_client_capabilities::network::origin(&args.url).map_err(io::failure)?;
                if origin != call.request.scope {
                    return Err(AppError::invalid_argument("浏览器地址超出已授权来源"));
                }
                json!({"url":args.url})
            }
            Method::CallbackCreate => serde_json::to_value(self.callback_create_checked(
                manager,
                plugin_id,
                component_id,
                &|| lease.check(Some(&call.request)).map_err(invocation_failure),
            )?)
            .map_err(io::failure)?,
            Method::CallbackPoll => {
                let args: CallbackArgs = decode(call.arguments)?;
                self.callback_poll_checked(
                    manager,
                    plugin_id,
                    component_id,
                    &args.session_id,
                    &|| lease.check(Some(&call.request)).map_err(invocation_failure),
                )?
            }
            Method::CallbackCancel => {
                let args: CallbackArgs = decode(call.arguments)?;
                self.callback_cancel_checked(
                    manager,
                    plugin_id,
                    component_id,
                    &args.session_id,
                    &|| lease.check(Some(&call.request)).map_err(invocation_failure),
                )?;
                Value::Bool(true)
            }
            Method::FileRead => {
                let args: FileReadArgs = decode(call.arguments)?;
                let maximum = args
                    .max_bytes
                    .unwrap_or(4 * 1024 * 1024)
                    .min(4 * 1024 * 1024);
                let selected = znet_client_capabilities::files::Selection::from_user_path(
                    PathBuf::from(&args.selected_path),
                );
                let host_lease = znet_client_capabilities::host::operation(
                    manager,
                    &format!("plugin.file.read:{plugin_id}/{component_id}"),
                    selected.permission(),
                    1,
                    maximum,
                    Duration::from_millis(budget.timeout_ms),
                )
                .map_err(io::failure)?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let bytes = znet_client_capabilities::files::read(&host_lease, &selected, maximum)
                    .and_then(|resource| resource.take(&host_lease))
                    .map_err(io::failure)?;
                json!({
                    "name": PathBuf::from(args.selected_path).file_name().and_then(|value| value.to_str()).unwrap_or("selected-file"),
                    "dataBase64": STANDARD.encode(bytes),
                })
            }
            Method::FileWrite => {
                let args: FileWriteArgs = decode(call.arguments)?;
                let bytes = STANDARD
                    .decode(&args.data_base64)
                    .map_err(|_| AppError::invalid_argument("插件文件内容不是有效的 Base64"))?;
                if bytes.is_empty() || bytes.len() > 4 * 1024 * 1024 {
                    return Err(AppError::invalid_argument("插件文件内容为空或超过 4 MiB"));
                }
                let publication = znet_client_capabilities::files::Publication::from_host_path(
                    PathBuf::from(&args.selected_path),
                );
                let host_lease = znet_client_capabilities::host::operation(
                    manager,
                    &format!("plugin.file.write:{plugin_id}/{component_id}"),
                    publication.permission(),
                    1,
                    bytes.len(),
                    Duration::from_millis(budget.timeout_ms),
                )
                .map_err(io::failure)?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                znet_client_capabilities::files::publish(
                    &host_lease,
                    &publication,
                    &bytes,
                    4 * 1024 * 1024,
                )
                .and_then(|resource| resource.take(&host_lease))
                .map_err(io::failure)?;
                json!({"bytesWritten":bytes.len()})
            }
            Method::MaterialSubmit => {
                let args: MaterialArgs = decode(call.arguments)?;
                let bytes = STANDARD
                    .decode(args.data_base64)
                    .map_err(|_| AppError::invalid_argument("插件材料不是有效的 Base64"))?;
                let (handle, expires_at_unix_ms) = self.sensitive.insert(
                    format!("{plugin_id}/{component_id}"),
                    args.purpose,
                    bytes,
                    args.lifetime_ms.unwrap_or(10 * 60 * 1000),
                )?;
                json!({"handle":handle,"expiresAtUnixMs":expires_at_unix_ms})
            }
            Method::MaterialDrop => {
                let args: HandleArgs = decode(call.arguments)?;
                self.sensitive
                    .remove(&format!("{plugin_id}/{component_id}"), &args.handle)?;
                Value::Bool(true)
            }
            Method::SecretReceive => {
                let args: SecretReceiveArgs = decode(call.arguments)?;
                let origin =
                    znet_client_capabilities::network::origin(&args.url).map_err(io::failure)?;
                if origin != call.request.scope {
                    return Err(AppError::invalid_argument("敏感响应地址超出已授权来源"));
                }
                let body = args
                    .body_base64
                    .map(|value| {
                        STANDARD
                            .decode(value)
                            .map_err(|_| AppError::invalid_argument("请求正文不是有效的 Base64"))
                    })
                    .transpose()?
                    .unwrap_or_default();
                let host_lease = znet_client_capabilities::host::operation(
                    manager,
                    &format!("plugin.secret.receive:{plugin_id}/{component_id}"),
                    Permission::new("network.request", &origin),
                    1,
                    8 * 1024 * 1024,
                    Duration::from_millis(budget.timeout_ms),
                )
                .map_err(io::failure)?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let response = znet_client_capabilities::network::request(
                    &host_lease,
                    &znet_client_capabilities::network::Request {
                        method: args.method,
                        url: args.url,
                        headers: args.headers,
                        body,
                    },
                    8 * 1024 * 1024,
                )
                .and_then(|resource| resource.take(&host_lease))
                .map_err(io::failure)?;
                if !(200..300).contains(&response.status) {
                    return Err(AppError {
                        code: "plugin_secret_transport",
                        message: format!("敏感响应端点返回 HTTP {}", response.status),
                        details: None,
                    });
                }
                let content_type = response.headers.get("content-type").cloned();
                let (handle, expires_at_unix_ms) = self.sensitive.insert(
                    format!("{plugin_id}/{component_id}"),
                    "secret".into(),
                    response.body,
                    args.lifetime_ms.unwrap_or(10 * 60 * 1000),
                )?;
                json!({"handle":handle,"expiresAtUnixMs":expires_at_unix_ms,"contentType":content_type})
            }
            Method::ConfiguredRequest => {
                let args: ConfiguredRequestArgs = decode(call.arguments)?;
                let origin = self.configured_origin(
                    plugin_id,
                    component_id,
                    &call.request.scope,
                    &args.url,
                )?;
                let body = match (args.body, args.body_base64) {
                    (Some(value), None) => value.into_bytes(),
                    (None, Some(value)) => STANDARD
                        .decode(value)
                        .map_err(|_| AppError::invalid_argument("请求正文不是有效的 Base64"))?,
                    (None, None) => Vec::new(),
                    (Some(_), Some(_)) => {
                        return Err(AppError::invalid_argument("请求正文只能使用一种编码"))
                    }
                };
                let route = match args.route.as_str() {
                    "direct" => znet_client_capabilities::network::Route::Direct,
                    "system" => znet_client_capabilities::network::Route::System,
                    "core" => znet_client_capabilities::network::Route::Proxy(
                        network_proxy.clone().ok_or_else(|| {
                            AppError::invalid_argument("客户端代理内核端点不可用")
                        })?,
                    ),
                    _ => return Err(AppError::invalid_argument("插件网络路由无效")),
                };
                let host_lease = znet_client_capabilities::host::operation(
                    manager,
                    &format!("plugin.network.configured:{plugin_id}/{component_id}"),
                    Permission::new("network.configured.request", &call.request.scope),
                    1,
                    8 * 1024 * 1024,
                    Duration::from_millis(budget.timeout_ms),
                )
                .map_err(io::failure)?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let response = znet_client_capabilities::network::configured_request(
                    &host_lease,
                    &znet_client_capabilities::network::Request {
                        method: args.method,
                        url: args.url,
                        headers: args.headers,
                        body,
                    },
                    &call.request.scope,
                    &origin,
                    route,
                    8 * 1024 * 1024,
                )
                .and_then(|resource| resource.take(&host_lease))
                .map_err(io::failure)?;
                let body = String::from_utf8(response.body)
                    .map_err(|_| AppError::invalid_argument("插件网络响应不是 UTF-8 文本"))?;
                json!({
                    "status": response.status,
                    "headers": response.headers,
                    "body": body,
                })
            }
            Method::PersistentSecretGet => {
                let _operation = self.operation_guard()?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let args: PersistentSecretArgs = decode(call.arguments)?;
                match self.vault_get_checked(plugin_id, &args.key, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })? {
                    Some(value) => json!({"valueBase64":STANDARD.encode(value.as_slice())}),
                    None => Value::Null,
                }
            }
            Method::PersistentSecretCompareExchange => {
                // Serialize the read and write with ordinary vault operations, including
                // other processes. Never expose an equality oracle to write-only guests.
                let _operation = self.operation_guard()?;
                let read = Request {
                    capability: Capability::PersistentSecretsRead,
                    scope: call.request.scope.clone(),
                };
                let check = || {
                    lease.check(Some(&read)).map_err(invocation_failure)?;
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                };
                check()?;
                let args: CompareSecretArgs = decode(call.arguments)?;
                let decode_secret = |encoded: String| {
                    let encoded = zeroize::Zeroizing::new(encoded);
                    STANDARD
                        .decode(encoded.as_bytes())
                        .map(zeroize::Zeroizing::new)
                        .map_err(|_| AppError::invalid_argument("插件凭据不是有效的 Base64"))
                };
                let expected = decode_secret(args.expected_base64)?;
                let value = decode_secret(args.value_base64)?;
                let current = self.vault_get_checked(plugin_id, &args.key, &check)?;
                if current.as_ref().map(|v| v.as_slice())
                    == (!expected.is_empty()).then_some(expected.as_slice())
                {
                    self.vault_put_checked(plugin_id, &args.key, &value, &check)?;
                    Value::Bool(true)
                } else {
                    Value::Bool(false)
                }
            }
            Method::PersistentSecretPut => {
                let _operation = self.operation_guard()?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let args: PersistentSecretArgs = decode(call.arguments)?;
                let value = zeroize::Zeroizing::new(
                    args.value_base64
                        .ok_or_else(|| AppError::invalid_argument("缺少凭据内容"))?,
                );
                let value = zeroize::Zeroizing::new(
                    STANDARD
                        .decode(value.as_bytes())
                        .map_err(|_| AppError::invalid_argument("凭据内容不是有效的 Base64"))?,
                );
                self.vault_put_checked(plugin_id, &args.key, &value, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })?;
                Value::Bool(true)
            }
            Method::PersistentSecretDelete => {
                let _operation = self.operation_guard()?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let args: PersistentSecretArgs = decode(call.arguments)?;
                Value::Bool(self.vault_delete_checked(plugin_id, &args.key, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })?)
            }
            Method::CryptoKeyGenerate => {
                let _operation = self.operation_guard()?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let args: CryptoKeyArgs = decode(call.arguments)?;
                let vault_key = format!("keys/{}", args.key_name);
                let seed = match self.vault_get_checked(plugin_id, &vault_key, &|| {
                    lease.check(Some(&call.request)).map_err(invocation_failure)
                })? {
                    Some(value) => value,
                    None if args.existing_only => return Ok(Value::Null),
                    None => {
                        let mut seed = zeroize::Zeroizing::new(vec![0u8; 32]);
                        getrandom::fill(&mut seed).map_err(io::failure)?;
                        self.vault_put_checked(plugin_id, &vault_key, &seed, &|| {
                            lease.check(Some(&call.request)).map_err(invocation_failure)
                        })?;
                        seed
                    }
                };
                let seed: [u8; 32] = seed
                    .as_slice()
                    .try_into()
                    .map_err(|_| AppError::invalid_argument("设备签名密钥无效"))?;
                let signing = SigningKey::from_bytes(&seed);
                json!({"algorithm":"ed25519","publicKeyBase64":STANDARD.encode(signing.verifying_key().as_bytes())})
            }
            Method::CryptoSign => {
                let _operation = self.operation_guard()?;
                lease
                    .check(Some(&call.request))
                    .map_err(invocation_failure)?;
                let args: CryptoKeyArgs = decode(call.arguments)?;
                let data = STANDARD
                    .decode(
                        args.data_base64
                            .ok_or_else(|| AppError::invalid_argument("缺少待签名数据"))?,
                    )
                    .map_err(|_| AppError::invalid_argument("待签名数据不是有效的 Base64"))?;
                let seed = self
                    .vault_get_checked(plugin_id, &format!("keys/{}", args.key_name), &|| {
                        lease.check(Some(&call.request)).map_err(invocation_failure)
                    })?
                    .ok_or_else(|| {
                        AppError::not_found("plugin_device_key", args.key_name.clone())
                    })?;
                let seed: [u8; 32] = seed
                    .as_slice()
                    .try_into()
                    .map_err(|_| AppError::invalid_argument("设备签名密钥无效"))?;
                json!({"signatureBase64":STANDARD.encode(SigningKey::from_bytes(&seed).sign(&data).to_bytes())})
            }
            Method::CryptoVerify => {
                let args: CryptoVerifyArgs = decode(call.arguments)?;
                let public: [u8; 32] = STANDARD
                    .decode(args.public_key_base64)
                    .map_err(|_| AppError::invalid_argument("签名公钥无效"))?
                    .try_into()
                    .map_err(|_| AppError::invalid_argument("签名公钥无效"))?;
                let data = STANDARD
                    .decode(args.data_base64)
                    .map_err(|_| AppError::invalid_argument("验签数据无效"))?;
                let signature: [u8; 64] = STANDARD
                    .decode(args.signature_base64)
                    .map_err(|_| AppError::invalid_argument("签名无效"))?
                    .try_into()
                    .map_err(|_| AppError::invalid_argument("签名无效"))?;
                let valid = VerifyingKey::from_bytes(&public).is_ok_and(|key| {
                    key.verify(&data, &Signature::from_bytes(&signature))
                        .is_ok()
                });
                json!({"valid":valid})
            }
            Method::CryptoDigest => {
                let args: CryptoDigestArgs = decode(call.arguments)?;
                let data = STANDARD
                    .decode(args.data_base64)
                    .map_err(|_| AppError::invalid_argument("摘要数据无效"))?;
                json!({"digestBase64":STANDARD.encode(Sha256::digest(data))})
            }
            Method::CryptoRandom => {
                let mut bytes = zeroize::Zeroizing::new([0u8; 32]);
                getrandom::fill(bytes.as_mut()).map_err(io::failure)?;
                json!({"randomBase64": STANDARD.encode(bytes.as_slice())})
            }
            Method::CryptoHpkeKeyGenerate => {
                let lifetime_ms = match call.arguments.get("lifetimeMs") {
                    Some(value) => value
                        .as_u64()
                        .ok_or_else(|| AppError::invalid_argument("响应密钥有效期无效"))?,
                    None => 10 * 60 * 1000,
                };
                let (private, public) = HpkeKem::gen_keypair();
                let private_bytes = private.to_bytes().to_vec();
                let (handle, expires_at_unix_ms) = self.sensitive.insert(
                    format!("{plugin_id}/{component_id}"),
                    "hpke-private".into(),
                    private_bytes,
                    lifetime_ms,
                )?;
                json!({
                    "privateKeyHandle":handle,
                    "publicKeyBase64":STANDARD.encode(public.to_bytes()),
                    "expiresAtUnixMs":expires_at_unix_ms,
                })
            }
            Method::CryptoHpkeSeal => {
                let args: HpkeSealArgs = decode(call.arguments)?;
                let recipient = <<HpkeKem as KemTrait>::PublicKey as Deserializable>::from_bytes(
                    &STANDARD
                        .decode(args.recipient_public_key_base64)
                        .map_err(|_| AppError::invalid_argument("HPKE 公钥无效"))?,
                )
                .map_err(|_| AppError::invalid_argument("HPKE 公钥无效"))?;
                let info = STANDARD
                    .decode(args.info_base64)
                    .map_err(|_| AppError::invalid_argument("HPKE info 无效"))?;
                let aad = STANDARD
                    .decode(args.aad_base64)
                    .map_err(|_| AppError::invalid_argument("HPKE AAD 无效"))?;
                let plaintext = STANDARD
                    .decode(args.plaintext_base64)
                    .map_err(|_| AppError::invalid_argument("HPKE 明文无效"))?;
                let (encapsulation, mut context) =
                    setup_sender::<HpkeAead, HpkeKdf, HpkeKem>(&OpModeS::Base, &recipient, &info)
                        .map_err(|_| AppError::invalid_argument("HPKE 请求上下文无效"))?;
                let ciphertext = context
                    .seal(&plaintext, &aad)
                    .map_err(|_| AppError::invalid_argument("HPKE 请求加密失败"))?;
                json!({"encapsulationBase64":STANDARD.encode(encapsulation.to_bytes()),"ciphertextBase64":STANDARD.encode(ciphertext)})
            }
            Method::CryptoHpkeOpen => {
                let args: HpkeOpenArgs = decode(call.arguments)?;
                let owner = format!("{plugin_id}/{component_id}");
                let private = self.sensitive.clone_bytes(
                    &owner,
                    &args.private_key_handle,
                    Some("hpke-private"),
                )?;
                let private =
                    <<HpkeKem as KemTrait>::PrivateKey as Deserializable>::from_bytes(&private)
                        .map_err(|_| AppError::invalid_argument("HPKE 临时私钥无效"))?;
                let sender = <<HpkeKem as KemTrait>::PublicKey as Deserializable>::from_bytes(
                    &STANDARD
                        .decode(args.sender_public_key_base64)
                        .map_err(|_| AppError::invalid_argument("HPKE 发送方公钥无效"))?,
                )
                .map_err(|_| AppError::invalid_argument("HPKE 发送方公钥无效"))?;
                let encapsulation =
                    <<HpkeKem as KemTrait>::EncappedKey as Deserializable>::from_bytes(
                        &STANDARD
                            .decode(args.encapsulation_base64)
                            .map_err(|_| AppError::invalid_argument("HPKE 封装密钥无效"))?,
                    )
                    .map_err(|_| AppError::invalid_argument("HPKE 封装密钥无效"))?;
                let info = STANDARD
                    .decode(args.info_base64)
                    .map_err(|_| AppError::invalid_argument("HPKE info 无效"))?;
                let aad = STANDARD
                    .decode(args.aad_base64)
                    .map_err(|_| AppError::invalid_argument("HPKE AAD 无效"))?;
                let ciphertext = STANDARD
                    .decode(args.ciphertext_base64)
                    .map_err(|_| AppError::invalid_argument("HPKE 密文无效"))?;
                let mut context = setup_receiver::<HpkeAead, HpkeKdf, HpkeKem>(
                    &OpModeR::Auth(sender),
                    &private,
                    &encapsulation,
                    &info,
                )
                .map_err(|_| AppError::invalid_argument("HPKE 响应上下文无效"))?;
                let plaintext = context
                    .open(&ciphertext, &aad)
                    .map_err(|_| AppError::invalid_argument("HPKE 响应校验或解密失败"))?;
                if args.release_on_success {
                    self.sensitive.remove(&owner, &args.private_key_handle)?;
                }
                json!({"plaintextBase64":STANDARD.encode(plaintext)})
            }
            Method::CryptoUse => {
                let args: CryptoArgs = decode(call.arguments)?;
                let owner = format!("{plugin_id}/{component_id}");
                let key = self
                    .sensitive
                    .clone_bytes(&owner, &args.key_handle, Some("secret"))?;
                match args.operation.as_str() {
                    "hmac_sha256" => {
                        let data = args
                            .data_base64
                            .ok_or_else(|| AppError::invalid_argument("HMAC 操作缺少数据"))?;
                        let data = STANDARD.decode(data).map_err(|_| {
                            AppError::invalid_argument("HMAC 数据不是有效的 Base64")
                        })?;
                        let key = hmac::Key::new(hmac::HMAC_SHA256, &key);
                        json!({"tagBase64":STANDARD.encode(hmac::sign(&key, &data).as_ref())})
                    }
                    "chacha20poly1305_decrypt" => {
                        let nonce = STANDARD
                            .decode(
                                args.nonce_base64.ok_or_else(|| {
                                    AppError::invalid_argument("解密操作缺少 nonce")
                                })?,
                            )
                            .map_err(|_| AppError::invalid_argument("nonce 不是有效的 Base64"))?;
                        let nonce: [u8; 12] = nonce.try_into().map_err(|_| {
                            AppError::invalid_argument("ChaCha20-Poly1305 nonce 必须是 12 字节")
                        })?;
                        let mut input = match (args.input_handle, args.data_base64) {
                            (Some(handle), None) => {
                                self.sensitive.clone_bytes(&owner, &handle, None)?.to_vec()
                            }
                            (None, Some(value)) => STANDARD
                                .decode(value)
                                .map_err(|_| AppError::invalid_argument("密文不是有效的 Base64"))?,
                            _ => {
                                return Err(AppError::invalid_argument(
                                    "解密操作必须提供一个密文来源",
                                ))
                            }
                        };
                        let aad = args
                            .aad_base64
                            .map(|value| {
                                STANDARD.decode(value).map_err(|_| {
                                    AppError::invalid_argument("AAD 不是有效的 Base64")
                                })
                            })
                            .transpose()?
                            .unwrap_or_default();
                        let key = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, &key).map_err(
                            |_| AppError::invalid_argument("ChaCha20-Poly1305 密钥必须是 32 字节"),
                        )?;
                        let key = aead::LessSafeKey::new(key);
                        let output = key
                            .open_in_place(
                                aead::Nonce::assume_unique_for_key(nonce),
                                aead::Aad::from(aad),
                                &mut input,
                            )
                            .map_err(|_| AppError::invalid_argument("受保护材料校验或解密失败"))?
                            .to_vec();
                        let (handle, expires_at_unix_ms) = self.sensitive.insert(
                            owner,
                            "material".into(),
                            output,
                            args.lifetime_ms.unwrap_or(10 * 60 * 1000),
                        )?;
                        json!({"handle":handle,"expiresAtUnixMs":expires_at_unix_ms})
                    }
                    _ => {
                        return Err(AppError::invalid_argument(
                            "客户端不支持请求的通用密码学操作",
                        ))
                    }
                }
            }
            _ => {
                return Err(AppError::invalid_argument(
                    "此 SDK 操作尚未连接到宿主执行器",
                ))
            }
        };
        if started.elapsed() > Duration::from_millis(budget.timeout_ms) {
            return Err(AppError {
                code: "plugin_sdk_deadline",
                message: "插件 SDK 操作超过声明的时间预算".into(),
                details: None,
            });
        }
        if serde_json::to_vec(&value).map_err(io::failure)?.len() > budget.max_result_bytes {
            return Err(AppError {
                code: "plugin_sdk_result_budget",
                message: "插件 SDK 操作结果超过声明的大小预算".into(),
                details: None,
            });
        }
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        Ok(value)
    }

    pub fn take_protected_material(
        &self,
        manager: &Manager,
        plugin_id: &str,
        component_id: &str,
        call: Call,
    ) -> AppResult<(
        znet_plugin_sandbox::policy::Lease,
        zeroize::Zeroizing<Vec<u8>>,
    )> {
        if !call.validate()
            || call.method != Method::ProtectedLoad
            || call.request.capability != Capability::RuntimeProtectedLoad
        {
            return Err(AppError::invalid_argument("受保护加载 SDK 请求无效"));
        }
        let args: HandleArgs = decode(call.arguments)?;
        let (component, authority) =
            self.sdk_context(manager, plugin_id, component_id, &call.request)?;
        let lease = authority
            .begin_host_call(
                &component,
                Duration::from_millis(call.budget.timeout_ms),
                call.budget.max_result_bytes,
            )
            .map_err(io::failure)?;
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let bytes = self.sensitive.take(
            &format!("{plugin_id}/{component_id}"),
            &args.handle,
            Some("material"),
        )?;
        Ok((lease, bytes))
    }

    fn notification(
        &self,
        plugin_id: &str,
        component_id: &str,
        arguments: Value,
    ) -> AppResult<Value> {
        let args: NotificationArgs = decode(arguments)?;
        let message = args.message.trim();
        if message.is_empty()
            || message.chars().count() > 240
            || !matches!(args.kind.as_str(), "info" | "success" | "warning" | "error")
        {
            return Err(AppError::invalid_argument("插件通知内容或类型无效"));
        }
        let duration_ms = args.duration_ms.unwrap_or(5_000).clamp(2_000, 15_000);
        let action = if let Some(action) = args.action {
            let safe = |value: &str, maximum: usize| {
                !value.is_empty()
                    && value.len() <= maximum
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            };
            if !safe(&action.page_id, 80)
                || !safe(&action.route, 80)
                || action
                    .reference
                    .as_deref()
                    .is_some_and(|value| !safe(value, 160))
                || !self
                    .state
                    .lock()
                    .unwrap()
                    .pages
                    .get(plugin_id)
                    .is_some_and(|pages| pages.contains_key(&action.page_id))
            {
                return Err(AppError::invalid_argument("插件通知的内部跳转目标无效"));
            }
            Some(json!({
                "pageId": action.page_id,
                "route": action.route,
                "reference": action.reference,
            }))
        } else {
            None
        };
        let now = now_unix_ms();
        let key = format!("{plugin_id}/{component_id}");
        let mut notifications = self.notification_times.lock().unwrap();
        let times = notifications.entry(key).or_default();
        while times
            .front()
            .is_some_and(|value| now.saturating_sub(*value) > 3_600_000)
        {
            times.pop_front();
        }
        let recent = times
            .iter()
            .filter(|value| now.saturating_sub(**value) <= 60_000)
            .count();
        if recent >= 3 || times.len() >= 20 {
            return Err(AppError {
                code: "plugin_notification_rate_limited",
                message: "插件通知过于频繁，请稍后重试".into(),
                details: Some(json!({"retryAfterMs":60_000})),
            });
        }
        times.push_back(now);
        let source = self
            .state
            .lock()
            .unwrap()
            .loaded
            .get(&format!("{plugin_id}/{component_id}"))
            .map(|loaded| loaded.name.clone())
            .unwrap_or_else(|| plugin_id.to_owned());
        Ok(json!({
            "kind": args.kind,
            "message": message,
            "durationMs": duration_ms,
            "source": source,
            "pluginId": plugin_id,
            "componentId": component_id,
            "action": action,
        }))
    }
}

fn method_matches(method: Method, capability: Capability) -> bool {
    method.capability() == capability
}

fn read_runtime_status_summary(
    state: &crate::state::app_state::AppState,
) -> znet_plugin_sandbox::sdk::RuntimeStatusSummary {
    let cached = crate::services::runtime_state::latest_cached();
    let traffic = state
        .traffic_sample()
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let active_profile_name = state
        .get_active_proxy_config()
        .ok()
        .flatten()
        .map(|profile| profile.name.chars().take(120).collect());

    let ready = cached
        .as_ref()
        .and_then(|snap| snap.connection.as_ref())
        .is_some_and(|conn| conn.core_available);
    let core_running = cached
        .as_ref()
        .and_then(|snap| snap.connection.as_ref())
        .is_some_and(|conn| {
            conn.process.state == crate::models::core_process::CoreProcessState::Running
        });
    let proxy_mode = cached
        .as_ref()
        .and_then(|snap| snap.proxy_mode.as_ref())
        .and_then(|status| status.mode.as_ref())
        .map(|mode| {
            match mode {
                crate::models::gui_core::GuiProxyMode::Global => "global",
                crate::models::gui_core::GuiProxyMode::Rule => "rule",
                crate::models::gui_core::GuiProxyMode::Direct => "direct",
            }
            .to_string()
        });
    let tun_enabled = cached
        .as_ref()
        .and_then(|snap| snap.tun.as_ref())
        .is_some_and(|tun| tun.enabled);
    let tun_healthy = cached
        .as_ref()
        .and_then(|snap| snap.tun.as_ref())
        .is_some_and(|tun| tun.enabled && tun.healthy);
    let system_proxy_enabled = cached
        .as_ref()
        .and_then(|snap| snap.connection.as_ref())
        .and_then(|conn| conn.system_proxy.as_ref())
        .is_some_and(|proxy| proxy.enabled);

    let (active_connections, upload_total_bytes, download_total_bytes, traffic_sampled_at) =
        if let Some(sample) = traffic {
            (
                sample.stats.active_sessions,
                sample.stats.bytes_up,
                sample.stats.bytes_down,
                sample.sampled_at_unix_ms,
            )
        } else if let Some(conn) = cached.as_ref().and_then(|snap| snap.connection.as_ref()) {
            (
                conn.stats.active_sessions,
                conn.stats.bytes_up,
                conn.stats.bytes_down,
                0,
            )
        } else {
            (0, 0, 0, 0)
        };

    let sampled_at_unix_ms = cached
        .as_ref()
        .map(|snap| snap.sampled_at_unix_ms)
        .unwrap_or(0)
        .max(traffic_sampled_at);

    znet_plugin_sandbox::sdk::RuntimeStatusSummary {
        ready,
        core_running,
        proxy_mode,
        tun_enabled,
        tun_healthy,
        system_proxy_enabled,
        active_profile_name,
        active_connections,
        upload_total_bytes,
        download_total_bytes,
        sampled_at_unix_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use znet_plugin_sandbox::distribution::package::{PageKind, VerifiedPage};

    #[test]
    fn secure_store_failure_is_transport_without_native_details_or_false_regrant() {
        let failure = public_failure(AppError {
            code: "plugin_secure_store_unavailable",
            message: "/private/native-key-token".into(),
            details: None,
        });
        assert_eq!(failure.code, ErrorCode::Transport);
        assert_eq!(failure.message, super::super::vault::unavailable().message);
        assert!(failure.diagnostics.is_empty());
        assert!(failure.field_path.is_none());
    }

    #[test]
    fn vm_file_failure_is_explicit_unsupported_without_echoing_guest_path() {
        let failure = public_failure(AppError {
            code: "plugin_vm_file_unsupported",
            message: "/private/secret-canary".into(),
            details: None,
        });
        assert_eq!(failure.code, ErrorCode::Unsupported);
        assert_eq!(
            failure.message,
            "插件 VM 文件读写尚未接入可信系统文件选择；不能使用脚本提供的路径"
        );
        assert!(failure.diagnostics.is_empty());
        assert!(failure.field_path.is_none());
        assert!(!failure.message.contains("secret-canary"));
    }

    #[test]
    fn native_notification_failures_have_a_safe_plugin_error() {
        let failure = public_failure(AppError {
            code: "plugin_system_notification_unavailable",
            message: "system detail that must not cross the plugin boundary".into(),
            details: None,
        });
        assert_eq!(failure.code, ErrorCode::Transport);
        assert_eq!(
            failure.message,
            "系统通知暂不可用，请检查系统通知设置或稍后重试"
        );

        let denied = public_failure(AppError {
            code: "plugin_system_notification_denied",
            message: "系统通知未获允许，请在系统设置中允许 ZNet Sink 发送通知".into(),
            details: None,
        });
        assert_eq!(denied.code, ErrorCode::PermissionDenied);
        assert!(denied.message.contains("系统设置"));
    }

    #[test]
    fn plugin_logs_require_exact_capability_and_trusted_identity() {
        assert!(method_matches(Method::LogWrite, Capability::LogsWrite));
        assert!(method_matches(
            Method::SubscriptionMetadataUpdate,
            Capability::SubscriptionsManage
        ));
        assert!(!method_matches(
            Method::SubscriptionMetadataUpdate,
            Capability::StorageWrite
        ));
        assert!(!method_matches(Method::LogWrite, Capability::StorageWrite));
        let args: PluginLogArgs = serde_json::from_value(json!({
            "level": "warn", "message": "provider unavailable",
            "fields": {"pluginId": "forged", "token": "secret"}
        }))
        .unwrap();
        args.validate().unwrap();
        let fields = args.trusted_fields("real.plugin", "worker");
        assert_eq!(fields["pluginId"], "real.plugin");
        assert_eq!(fields["componentId"], "worker");
        assert_eq!(fields["data"]["pluginId"], "forged");
        assert!(serde_json::from_value::<PluginLogArgs>(json!({
            "level": "error", "message": "bad", "pluginId": "forged"
        }))
        .is_err());
        assert!(serde_json::from_value::<PluginLogArgs>(json!({
            "level": "fatal", "message": "bad"
        }))
        .is_err());
        assert!(serde_json::from_value::<PluginLogArgs>(json!({
            "level": "info", "message": "x".repeat(2_049)
        }))
        .unwrap()
        .validate()
        .is_err());
        assert!(serde_json::from_value::<PluginLogArgs>(json!({
            "level": "info", "message": "   "
        }))
        .unwrap()
        .validate()
        .is_err());
        assert!(serde_json::from_value::<PluginLogArgs>(json!({
            "level": "info", "message": "ready", "fields": {"large": "x".repeat(4_096)}
        }))
        .unwrap()
        .validate()
        .is_err());
    }

    #[test]
    fn public_plugin_failures_preserve_only_safe_structured_fields() {
        let failure = public_failure(AppError {
            code: "invalid_argument",
            message: "totalBytes must be positive".into(),
            details: Some(json!({
                "fieldPath": "usage.totalBytes",
                "publicDiagnostics": ["provider returned zero quota"],
                "retryAfterMs": 250,
                "databasePath": "/Users/private/znet-sink.db",
                "token": "secret"
            })),
        });
        assert_eq!(failure.code, ErrorCode::InvalidRequest);
        assert_eq!(failure.field_path.as_deref(), Some("usage.totalBytes"));
        assert_eq!(failure.diagnostics, ["provider returned zero quota"]);
        assert_eq!(failure.retry_after_ms, Some(250));
        let encoded = serde_json::to_string(&failure).unwrap();
        assert!(!encoded.contains("/Users/private"));
        assert!(!encoded.contains("secret"));

        let internal = public_failure(AppError {
            code: "internal",
            message: "sqlite failed at /private/path with token".into(),
            details: None,
        });
        assert_eq!(internal.message, "插件宿主拒绝了本次操作");
        assert_eq!(internal.code, ErrorCode::PermissionDenied);
    }

    #[test]
    fn notification_navigation_accepts_only_a_signed_page_and_safe_route() {
        let host = Host::default();
        let arguments = || {
            json!({
                "kind":"info",
                "message":"new message",
                "action":{"pageId":"manage","route":"messages","reference":"message-1"}
            })
        };
        assert!(host
            .notification("org.example.plugin", "worker", arguments())
            .is_err());
        host.state.lock().unwrap().pages.insert(
            "org.example.plugin".into(),
            BTreeMap::from([(
                "manage".into(),
                VerifiedPage {
                    id: "manage".into(),
                    title: "Manage".into(),
                    kind: PageKind::Management,
                    html: "<main></main>".into(),
                    styles: Vec::new(),
                    scripts: Vec::new(),
                },
            )]),
        );
        let value = host
            .notification("org.example.plugin", "worker", arguments())
            .unwrap();
        assert_eq!(value["action"]["reference"], "message-1");
        assert!(host
            .notification(
                "org.example.plugin",
                "worker",
                json!({"message":"bad","action":{"pageId":"manage","route":"../escape"}}),
            )
            .is_err());
    }
}

fn decode<T: for<'de> Deserialize<'de>>(value: Value) -> AppResult<T> {
    serde_json::from_value(value).map_err(|_| AppError::invalid_argument("插件 SDK 参数无效"))
}

/// Reviewed page transport uses the same SDK v1 method/permission contract.
pub(crate) fn validate_page_call(call: &Call) -> AppResult<()> {
    if !call.validate() || !method_matches(call.method, call.request.capability) {
        return Err(AppError::invalid_argument("插件 SDK 请求格式或能力不匹配"));
    }
    Ok(())
}
impl Host {
    pub(crate) fn take_protected_material_with_lease(
        &self,
        plugin_id: &str,
        component_id: &str,
        lease: &znet_plugin_sandbox::policy::Lease,
        call: Call,
    ) -> AppResult<zeroize::Zeroizing<Vec<u8>>> {
        validate_page_call(&call)?;
        if call.method != Method::ProtectedLoad
            || call.request.capability != Capability::RuntimeProtectedLoad
        {
            return Err(AppError::invalid_argument("受保护加载 SDK 请求无效"));
        }
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        let args: HandleArgs = decode(call.arguments)?;
        let bytes = self.sensitive.take(
            &format!("{plugin_id}/{component_id}"),
            &args.handle,
            Some("material"),
        )?;
        lease
            .check(Some(&call.request))
            .map_err(invocation_failure)?;
        Ok(bytes)
    }
}
/// The OS action is performed in the backend with the original plugin lease.
/// A receipt means the OS accepted the request, not that a browser rendered it.
pub(crate) fn open_browser_with_lease(
    app: &tauri::AppHandle,
    lease: &znet_plugin_sandbox::policy::Lease,
    request: &Request,
    value: Value,
) -> AppResult<Value> {
    use tauri_plugin_opener::OpenerExt;
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::invalid_argument("浏览器请求无效"))?;
    if request.capability != Method::BrowserOpen.capability()
        || znet_client_capabilities::network::origin(url).map_err(io::failure)? != request.scope
    {
        return Err(AppError::invalid_argument("浏览器地址超出已授权来源"));
    }
    execute_original(lease, request, || {
        app.opener()
            .open_url(url, None::<String>)
            .map_err(|_| AppError::internal("系统未接受插件浏览器请求"))?;
        Ok(json!({"state":"accepted"}))
    })
}

/// Preserve the original component epoch through execution and resource
/// extraction. A native path/origin adapter may establish its own narrower IO
/// policy inside `run`; it never replaces this parent invocation's authority.
/// Cancellation after dispatch denies delivery, rather than claiming rollback.
pub(super) fn execute_original(
    lease: &znet_plugin_sandbox::policy::Lease,
    request: &Request,
    run: impl FnOnce() -> AppResult<Value>,
) -> AppResult<Value> {
    let permission = Permission::new(request.capability.as_str(), &request.scope);
    let original = lease.host_lease();
    let mut backend_error = None;
    let result = original
        .execute(&permission, || {
            let value = run().map_err(|error| {
                backend_error = Some(error);
                znet_client_core::capability::Error::Transport
            })?;
            let size = serde_json::to_vec(&value)
                .map_err(|_| znet_client_core::capability::Error::InvalidRequest)?
                .len();
            Ok((value, size))
        })
        .and_then(|resource| resource.take(original));
    result.map_err(|reason| {
        // Revocation, closure, expiry and budget denial outrank an older
        // backend error. Preserve an actual backend error only while the
        // original authority still admits delivery.
        if reason == znet_client_core::capability::Error::Transport {
            backend_error.unwrap_or_else(|| original_execution_failure(reason))
        } else {
            original_execution_failure(reason)
        }
    })
}

fn invocation_public_fields(code: &str) -> Option<(ErrorCode, &'static str)> {
    Some(match code {
        "revoked" => (
            ErrorCode::Revoked,
            "原组件授权或安装材料已变化，请重新审阅页面",
        ),
        "disabled" => (ErrorCode::Disabled, "原组件已停用，此调用不可执行"),
        "cancelled" => (
            ErrorCode::Cancelled,
            "页面或宿主已关闭，此调用的结果不可交付",
        ),
        "expired" => (
            ErrorCode::Expired,
            "原页面或授权已过期，请重新审阅；已发出的操作不自动重放",
        ),
        "deadline" => (
            ErrorCode::Deadline,
            "原调用超过时间预算，已发出的操作不自动重放",
        ),
        "budget_exceeded" => (
            ErrorCode::BudgetExceeded,
            "超过原调用的资源预算，请减小单次结果或核对已审阅的组件预算",
        ),
        "busy" => (
            ErrorCode::Busy,
            "宿主操作或页面数量已达上限，请先结束已有操作",
        ),
        "permission_denied" => (ErrorCode::PermissionDenied, "原调用不具备此操作权限"),
        "invalid_request" => (ErrorCode::InvalidRequest, "原调用请求或结果格式无效"),
        "unsupported" => (
            ErrorCode::Unsupported,
            "当前宿主不支持此调用的契约或执行环境",
        ),
        "transport" => (ErrorCode::Transport, "宿主未确认此操作结果"),
        _ => return None,
    })
}
fn typed_invocation_failure(code: &'static str) -> AppError {
    let (_, message) = invocation_public_fields(code).expect("host-owned invocation error code");
    AppError {
        code,
        message: message.into(),
        details: None,
    }
}

pub(crate) fn invocation_failure(reason: znet_plugin_sandbox::contract::Error) -> AppError {
    use znet_plugin_sandbox::contract::Error;
    typed_invocation_failure(match reason {
        Error::Revoked | Error::DigestMismatch => "revoked",
        Error::Disabled => "disabled",
        Error::Cancelled => "cancelled",
        Error::Expired => "expired",
        Error::Deadline => "deadline",
        Error::BudgetExceeded => "budget_exceeded",
        Error::Busy => "busy",
        Error::PermissionDenied | Error::AdmissionDenied => "permission_denied",
        Error::InvalidManifest | Error::InvalidOutput => "invalid_request",
        Error::WrongHost
        | Error::IncompatibleDevice
        | Error::IncompatibleVersion
        | Error::UnsupportedIsolation => "unsupported",
        Error::GuestException | Error::HostFailure => "transport",
    })
}
fn original_execution_failure(reason: znet_client_core::capability::Error) -> AppError {
    use znet_client_core::capability::Error;
    typed_invocation_failure(match reason {
        Error::Revoked => "revoked",
        Error::Disabled => "disabled",
        Error::Cancelled => "cancelled",
        Error::Expired => "expired",
        Error::Deadline => "deadline",
        Error::BudgetExceeded => "budget_exceeded",
        Error::Busy => "busy",
        Error::PermissionDenied | Error::AdmissionDenied => "permission_denied",
        Error::InvalidRequest => "invalid_request",
        Error::Transport => "transport",
    })
}
