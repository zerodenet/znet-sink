//! Public ZNet Sink plugin SDK v1.
//!
//! The host derives plugin and component identity from the signed execution
//! context. The SDK accepts no host command name, plugin id, component id, or
//! raw filesystem path.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SDK_VERSION: u32 = 1;
pub const MAX_ARGUMENT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_RESULT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_TIMEOUT_MS: u64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Capability {
    #[serde(rename = "plugin.self.read")]
    SelfRead,
    #[serde(rename = "records.summary.read")]
    RecordsSummaryRead,
    #[serde(rename = "network.get")]
    NetworkGet,
    #[serde(rename = "network.request")]
    NetworkRequest,
    #[serde(rename = "network.configured.request")]
    NetworkConfiguredRequest,
    #[serde(rename = "plugin.storage.read")]
    StorageRead,
    #[serde(rename = "plugin.storage.write")]
    StorageWrite,
    #[serde(rename = "plugin.logs.write")]
    LogsWrite,
    #[serde(rename = "notifications.post")]
    NotificationsPost,
    #[serde(rename = "tasks.schedule")]
    TasksSchedule,
    #[serde(rename = "browser.open")]
    BrowserOpen,
    #[serde(rename = "browser.callback")]
    BrowserCallback,
    #[serde(rename = "files.selection.read")]
    FilesSelectionRead,
    #[serde(rename = "files.selection.write")]
    FilesSelectionWrite,
    #[serde(rename = "materials.submit")]
    MaterialsSubmit,
    #[serde(rename = "secrets.session.receive")]
    SecretsSessionReceive,
    #[serde(rename = "crypto.session.use")]
    CryptoSessionUse,
    #[serde(rename = "secrets.persistent.read")]
    PersistentSecretsRead,
    #[serde(rename = "secrets.persistent.write")]
    PersistentSecretsWrite,
    #[serde(rename = "crypto.device.use")]
    CryptoDeviceUse,
    #[serde(rename = "subscriptions.manage")]
    SubscriptionsManage,
    #[serde(rename = "runtime.protected.load")]
    RuntimeProtectedLoad,
    #[serde(rename = "runtime.status.read")]
    RuntimeStatusRead,
}

impl Capability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SelfRead => "plugin.self.read",
            Self::RecordsSummaryRead => "records.summary.read",
            Self::NetworkGet => "network.get",
            Self::NetworkRequest => "network.request",
            Self::NetworkConfiguredRequest => "network.configured.request",
            Self::StorageRead => "plugin.storage.read",
            Self::StorageWrite => "plugin.storage.write",
            Self::LogsWrite => "plugin.logs.write",
            Self::NotificationsPost => "notifications.post",
            Self::TasksSchedule => "tasks.schedule",
            Self::BrowserOpen => "browser.open",
            Self::BrowserCallback => "browser.callback",
            Self::FilesSelectionRead => "files.selection.read",
            Self::FilesSelectionWrite => "files.selection.write",
            Self::MaterialsSubmit => "materials.submit",
            Self::SecretsSessionReceive => "secrets.session.receive",
            Self::CryptoSessionUse => "crypto.session.use",
            Self::PersistentSecretsRead => "secrets.persistent.read",
            Self::PersistentSecretsWrite => "secrets.persistent.write",
            Self::CryptoDeviceUse => "crypto.device.use",
            Self::SubscriptionsManage => "subscriptions.manage",
            Self::RuntimeProtectedLoad => "runtime.protected.load",
            Self::RuntimeStatusRead => "runtime.status.read",
        }
    }

    pub fn accepts_scope(self, scope: &str) -> bool {
        match self {
            Self::SelfRead
            | Self::StorageRead
            | Self::StorageWrite
            | Self::LogsWrite
            | Self::NotificationsPost
            | Self::TasksSchedule
            | Self::BrowserCallback
            | Self::CryptoSessionUse
            | Self::PersistentSecretsRead
            | Self::PersistentSecretsWrite
            | Self::CryptoDeviceUse
            | Self::SubscriptionsManage
            | Self::RuntimeStatusRead => scope == "self",
            Self::FilesSelectionRead | Self::FilesSelectionWrite => scope == "user",
            Self::MaterialsSubmit => scope == "configuration",
            Self::RuntimeProtectedLoad => scope == "active-runtime",
            Self::NetworkGet
            | Self::NetworkRequest
            | Self::BrowserOpen
            | Self::SecretsSessionReceive => exact_http_origin(scope),
            Self::NetworkConfiguredRequest => identifier(scope),
            Self::RecordsSummaryRead => scope.strip_prefix("selection:").is_some_and(identifier),
        }
    }
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

fn exact_http_origin(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return false;
    }
    let mut origin = format!("{}://{}", url.scheme(), url.host_str().unwrap());
    if let Some(port) = url.port() {
        origin.push_str(&format!(":{port}"));
    }
    value == origin
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub capability: Capability,
    pub scope: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_result_bytes")]
    pub max_result_bytes: usize,
}
const fn default_timeout_ms() -> u64 {
    30_000
}
const fn default_result_bytes() -> usize {
    MAX_ARGUMENT_BYTES
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            timeout_ms: default_timeout_ms(),
            max_result_bytes: default_result_bytes(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    LogWrite,
    StorageGet,
    StoragePut,
    /// Compare one base64 state value and publish a bounded batch under the same guard.
    StorageCompareExchange,
    StorageDelete,
    StorageList,
    StorageExport,
    StorageClear,
    StorageMigrate,
    NotificationPost,
    SchedulePut,
    ScheduleList,
    ScheduleDelete,
    BrowserOpen,
    CallbackCreate,
    CallbackPoll,
    CallbackCancel,
    FileRead,
    FileWrite,
    MaterialSubmit,
    MaterialDrop,
    SecretReceive,
    ConfiguredRequest,
    CryptoUse,
    PersistentSecretGet,
    PersistentSecretPut,
    /// Conditionally replace a persistent value. Requires both read and write grants.
    /// An empty expectedBase64 means absent. A mismatch returns false without writing.
    PersistentSecretCompareExchange,
    PersistentSecretDelete,
    CryptoKeyGenerate,
    CryptoSign,
    CryptoVerify,
    CryptoDigest,
    /// Return 32 bytes of operating system randomness in standard base64.
    CryptoRandom,
    CryptoHpkeKeyGenerate,
    CryptoHpkeSeal,
    CryptoHpkeOpen,
    SubscriptionApply,
    SubscriptionMetadataUpdate,
    SubscriptionSyncComplete,
    SubscriptionRemove,
    ProtectedLoad,
    RuntimeStatusRead,
}

impl Method {
    /// Capability that must be declared and granted for this method. Keeping
    /// this mapping in the public contract lets package admission and both
    /// host execution paths enforce exactly the same boundary.
    pub const fn capability(self) -> Capability {
        match self {
            Self::LogWrite => Capability::LogsWrite,
            Self::StorageGet | Self::StorageList | Self::StorageExport => Capability::StorageRead,
            Self::StoragePut
            | Self::StorageCompareExchange
            | Self::StorageDelete
            | Self::StorageClear
            | Self::StorageMigrate => Capability::StorageWrite,
            Self::NotificationPost => Capability::NotificationsPost,
            Self::SchedulePut | Self::ScheduleList | Self::ScheduleDelete => {
                Capability::TasksSchedule
            }
            Self::BrowserOpen => Capability::BrowserOpen,
            Self::CallbackCreate | Self::CallbackPoll | Self::CallbackCancel => {
                Capability::BrowserCallback
            }
            Self::FileRead => Capability::FilesSelectionRead,
            Self::FileWrite => Capability::FilesSelectionWrite,
            Self::MaterialSubmit | Self::MaterialDrop => Capability::MaterialsSubmit,
            Self::SecretReceive => Capability::SecretsSessionReceive,
            Self::ConfiguredRequest => Capability::NetworkConfiguredRequest,
            Self::CryptoUse => Capability::CryptoSessionUse,
            Self::PersistentSecretGet => Capability::PersistentSecretsRead,
            Self::PersistentSecretPut
            | Self::PersistentSecretCompareExchange
            | Self::PersistentSecretDelete => Capability::PersistentSecretsWrite,
            Self::CryptoKeyGenerate
            | Self::CryptoSign
            | Self::CryptoVerify
            | Self::CryptoRandom
            | Self::CryptoDigest
            | Self::CryptoHpkeKeyGenerate
            | Self::CryptoHpkeSeal
            | Self::CryptoHpkeOpen => Capability::CryptoDeviceUse,
            Self::SubscriptionApply
            | Self::SubscriptionMetadataUpdate
            | Self::SubscriptionSyncComplete
            | Self::SubscriptionRemove => Capability::SubscriptionsManage,
            Self::ProtectedLoad => Capability::RuntimeProtectedLoad,
            Self::RuntimeStatusRead => Capability::RuntimeStatusRead,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub version: u32,
    pub request: Request,
    pub method: Method,
    #[serde(default)]
    pub budget: Budget,
    #[serde(default)]
    pub arguments: Value,
}
impl Call {
    pub fn validate(&self) -> bool {
        self.version == SDK_VERSION
            && self.request.capability.accepts_scope(&self.request.scope)
            && (1..=MAX_TIMEOUT_MS).contains(&self.budget.timeout_ms)
            && (1..=MAX_RESULT_BYTES).contains(&self.budget.max_result_bytes)
            && serde_json::to_vec(&self.arguments)
                .is_ok_and(|value| value.len() <= MAX_ARGUMENT_BYTES)
    }
}

/// Read-only journal facts, not authorization or an automatic replay permit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduledAttemptState {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
    Unconfirmed,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledAttempt {
    pub id: String,
    pub state: ScheduledAttemptState,
    pub queued_at_unix_ms: String,
    pub dispatch_at_unix_ms: Option<String>,
    pub completed_at_unix_ms: Option<String>,
    pub observed_at_unix_ms: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTask {
    pub plugin_id: String,
    pub component_id: String,
    pub task_id: String,
    pub action: String,
    pub interval_seconds: u64,
    pub next_run_unix_ms: u64,
    #[serde(default)]
    pub failure_count: u8,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub last_attempt: Option<ScheduledAttempt>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    Unsupported,
    PermissionDenied,
    Disabled,
    Revoked,
    Busy,
    Expired,
    Cancelled,
    Deadline,
    BudgetExceeded,
    NotFound,
    Transport,
    Uncertain,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedSubscriptionUsage {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub expire_at_unix_ms: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub version: u32,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}
impl Reply {
    pub fn success(value: Value) -> Self {
        Self {
            version: SDK_VERSION,
            ok: true,
            value: Some(value),
            error: None,
        }
    }
}

pub trait Transport {
    type Error;
    fn send(&self, call: Call) -> Result<Reply, Self::Error>;
}
pub struct Client<T> {
    transport: T,
    budget: Budget,
}
impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            budget: Budget::default(),
        }
    }
    pub fn with_budget(mut self, budget: Budget) -> Self {
        self.budget = budget;
        self
    }
    pub fn transport(&self) -> &T {
        &self.transport
    }
    pub fn call(
        &self,
        capability: Capability,
        scope: impl Into<String>,
        method: Method,
        arguments: Value,
    ) -> Result<Reply, T::Error> {
        self.transport.send(Call {
            version: SDK_VERSION,
            request: Request {
                capability,
                scope: scope.into(),
            },
            method,
            budget: self.budget,
            arguments,
        })
    }
    pub fn storage_get(&self, area: &str, key: &str) -> Result<Reply, T::Error> {
        self.call(
            Capability::StorageRead,
            "self",
            Method::StorageGet,
            json!({"area":area,"key":key}),
        )
    }
    pub fn log(&self, level: &str, message: &str, fields: Value) -> Result<Reply, T::Error> {
        self.call(
            Capability::LogsWrite,
            "self",
            Method::LogWrite,
            json!({"level": level, "message": message, "fields": fields}),
        )
    }
    pub fn storage_put(&self, area: &str, key: &str, value: &str) -> Result<Reply, T::Error> {
        self.call(
            Capability::StorageWrite,
            "self",
            Method::StoragePut,
            json!({"area":area,"key":key,"value":value}),
        )
    }
    pub fn notify(&self, message: &str, kind: &str) -> Result<Reply, T::Error> {
        self.call(
            Capability::NotificationsPost,
            "self",
            Method::NotificationPost,
            json!({"message":message,"kind":kind}),
        )
    }
    pub fn schedule(
        &self,
        task_id: &str,
        action: &str,
        interval_seconds: u64,
    ) -> Result<Reply, T::Error> {
        self.call(
            Capability::TasksSchedule,
            "self",
            Method::SchedulePut,
            json!({"taskId":task_id,"action":action,"intervalSeconds":interval_seconds}),
        )
    }
    pub fn scheduled_tasks(&self) -> Result<Reply, T::Error> {
        self.call(
            Capability::TasksSchedule,
            "self",
            Method::ScheduleList,
            json!({}),
        )
    }
    pub fn delete_scheduled_task(&self, task_id: &str) -> Result<Reply, T::Error> {
        self.call(
            Capability::TasksSchedule,
            "self",
            Method::ScheduleDelete,
            json!({"taskId":task_id}),
        )
    }
    pub fn open_browser(&self, origin: &str, url: &str) -> Result<Reply, T::Error> {
        self.call(
            Capability::BrowserOpen,
            origin,
            Method::BrowserOpen,
            json!({"url":url}),
        )
    }
    pub fn create_callback(&self) -> Result<Reply, T::Error> {
        self.call(
            Capability::BrowserCallback,
            "self",
            Method::CallbackCreate,
            json!({}),
        )
    }
    pub fn read_user_file(&self, max_bytes: usize) -> Result<Reply, T::Error> {
        self.call(
            Capability::FilesSelectionRead,
            "user",
            Method::FileRead,
            json!({"maxBytes":max_bytes}),
        )
    }
    pub fn submit_material(
        &self,
        data_base64: &str,
        purpose: &str,
        lifetime_ms: u64,
    ) -> Result<Reply, T::Error> {
        self.call(
            Capability::MaterialsSubmit,
            "configuration",
            Method::MaterialSubmit,
            json!({"dataBase64":data_base64,"purpose":purpose,"lifetimeMs":lifetime_ms}),
        )
    }
    pub fn receive_secret(&self, origin: &str, arguments: Value) -> Result<Reply, T::Error> {
        self.call(
            Capability::SecretsSessionReceive,
            origin,
            Method::SecretReceive,
            arguments,
        )
    }
    pub fn crypto(&self, arguments: Value) -> Result<Reply, T::Error> {
        self.call(
            Capability::CryptoSessionUse,
            "self",
            Method::CryptoUse,
            arguments,
        )
    }
    pub fn load_protected_runtime(&self, handle: &str) -> Result<Reply, T::Error> {
        self.call(
            Capability::RuntimeProtectedLoad,
            "active-runtime",
            Method::ProtectedLoad,
            json!({"handle":handle}),
        )
    }

    /// Confirm that a successful provider check matched the applied revision.
    pub fn complete_subscription_sync(
        &self,
        provider_id: &str,
        remote_subscription_id: &str,
        revision: &str,
    ) -> Result<Reply, T::Error> {
        self.call(
            Capability::SubscriptionsManage,
            "self",
            Method::SubscriptionSyncComplete,
            json!({"providerId": provider_id, "remoteSubscriptionId": remote_subscription_id, "revision": revision}),
        )
    }

    pub fn update_subscription_metadata(
        &self,
        provider_id: &str,
        remote_subscription_id: &str,
        usage: ManagedSubscriptionUsage,
    ) -> Result<Reply, T::Error> {
        self.call(
            Capability::SubscriptionsManage,
            "self",
            Method::SubscriptionMetadataUpdate,
            json!({
                "providerId": provider_id,
                "remoteSubscriptionId": remote_subscription_id,
                "usage": usage,
            }),
        )
    }

    /// Read a strictly non-sensitive, cached summary of the active runtime state.
    pub fn read_runtime_status(&self) -> Result<Reply, T::Error> {
        self.call(
            Capability::RuntimeStatusRead,
            "self",
            Method::RuntimeStatusRead,
            json!({}),
        )
    }
}

/// Strictly non-sensitive summary of the active client runtime state returned
/// by `runtime.status.read` / `runtime_status_read`. Never carries credentials,
/// subscription URLs, or raw profile payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeStatusSummary {
    pub ready: bool,
    pub core_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_mode: Option<String>,
    pub tun_enabled: bool,
    pub tun_healthy: bool,
    pub system_proxy_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile_name: Option<String>,
    pub active_connections: u64,
    pub upload_total_bytes: u64,
    pub download_total_bytes: u64,
    pub sampled_at_unix_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginWidgetSpan {
    #[default]
    Third,
    Full,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginWidgetTone {
    #[default]
    Neutral,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginWidgetMetric {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<PluginWidgetTone>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginWidgetProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub percent: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<PluginWidgetTone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginWidgetRow {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<PluginWidgetTone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginWidgetAction {
    pub label: String,
    pub page_id: String,
    pub route: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// Host-rendered declarative widget payload returned by a plugin widget action.
/// Contains strictly bounded plain text — never raw HTML, SVG, CSS, or script.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginWidgetData {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_tone: Option<PluginWidgetTone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub metrics: Vec<PluginWidgetMetric>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<PluginWidgetProgress>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<PluginWidgetRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<PluginWidgetAction>,
}

fn sanitize_text(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control() || *ch == ' ')
        .collect::<String>()
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}

fn safe_widget_ref(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

impl PluginWidgetData {
    pub const MAX_METRICS: usize = 6;
    pub const MAX_ROWS: usize = 8;

    pub fn validate_and_clamp(mut self) -> Result<Self, &'static str> {
        self.title = sanitize_text(&self.title, 80);
        if self.title.is_empty() {
            return Err("widget title must not be empty");
        }
        self.subtitle = self
            .subtitle
            .map(|value| sanitize_text(&value, 140))
            .filter(|value| !value.is_empty());
        self.status_label = self
            .status_label
            .map(|value| sanitize_text(&value, 32))
            .filter(|value| !value.is_empty());
        if self.metrics.len() > Self::MAX_METRICS {
            return Err("widget metrics exceed maximum count");
        }
        for metric in &mut self.metrics {
            metric.label = sanitize_text(&metric.label, 40);
            metric.value = sanitize_text(&metric.value, 64);
            if metric.label.is_empty() || metric.value.is_empty() {
                return Err("widget metric label and value must not be empty");
            }
        }
        if let Some(progress) = &mut self.progress {
            if !progress.percent.is_finite() {
                return Err("widget progress percent must be finite");
            }
            progress.percent = progress.percent.clamp(0.0, 100.0);
            progress.label = progress
                .label
                .take()
                .map(|value| sanitize_text(&value, 64))
                .filter(|value| !value.is_empty());
            progress.detail = progress
                .detail
                .take()
                .map(|value| sanitize_text(&value, 96))
                .filter(|value| !value.is_empty());
        }
        if self.rows.len() > Self::MAX_ROWS {
            return Err("widget rows exceed maximum count");
        }
        for row in &mut self.rows {
            row.label = sanitize_text(&row.label, 48);
            row.value = sanitize_text(&row.value, 96);
            if row.label.is_empty() || row.value.is_empty() {
                return Err("widget row label and value must not be empty");
            }
        }
        if let Some(action) = &mut self.action {
            action.label = sanitize_text(&action.label, 32);
            if action.label.is_empty()
                || !safe_widget_ref(&action.page_id, 80)
                || !safe_widget_ref(&action.route, 80)
                || action
                    .reference
                    .as_deref()
                    .is_some_and(|value| !safe_widget_ref(value, 160))
            {
                return Err("widget action target is invalid");
            }
        }
        Ok(self)
    }
}
