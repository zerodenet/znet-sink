//! Unified `ProxyConfig` domain model.
//!
//! Each `ProxyConfig` is a complete, independent configuration unit.
//! Subscriptions are an optional attribute (`subscription: Option<SubscriptionOptions>`)
//! on a `ProxyConfig` rather than a separate business entity.
//! Plugin-managed subscriptions are likewise `ProxyConfig` instances carrying
//! `managed_source: Option<ManagedSource>`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Minimum independent proxy configuration unit.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub position: u32,
    /// Full Zero kernel configuration JSON (inbounds, outbounds, outbound_groups,
    /// route{rules, rule_sets, final}, runtime{dns}, endpoints).
    /// May be `None` when a newly added subscription failed its initial download.
    #[serde(default)]
    pub content: Option<Value>,
    /// Optional subscription attribute: present for subscription-backed configs,
    /// `None` for ordinary/manual configs.
    #[serde(
        default,
        deserialize_with = "read_subscription",
        skip_serializing_if = "Option::is_none"
    )]
    pub subscription: Option<SubscriptionOptions>,
    /// Authoritative selector choices (`group_tag -> member_tag`).
    #[serde(default)]
    pub selections: BTreeMap<String, String>,
    /// Rule sets declared/referenced by this proxy configuration.
    #[serde(default)]
    pub rule_sets: Vec<ProxyRuleSet>,
    /// Optional per-configuration endpoint enablement/direction preferences.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub endpoint_preferences: BTreeMap<String, EndpointPreference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    /// Persisted per-configuration DNS source preference (`auto` | `use-client`
    /// | `use-profile`). Stored outside `content` so subscription refreshes and
    /// plugin-managed syncs preserve user intent.
    #[serde(default)]
    pub dns_preference: ProxyDnsPreference,
    /// Optional plugin source provenance & read-only/sealed protection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_source: Option<ManagedSource>,
    /// Monotonic revision used for optimistic concurrency control (CAS).
    #[serde(default = "default_revision")]
    pub revision: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    #[serde(default)]
    pub capabilities: ProxyConfigCapabilities,
}

impl ProxyConfig {
    pub fn is_managed(&self) -> bool {
        self.managed_source.is_some()
    }

    pub fn is_sealed(&self) -> bool {
        self.managed_source.as_ref().is_some_and(|m| m.sealed)
    }

    pub fn is_subscription(&self) -> bool {
        self.subscription.is_some()
    }

    pub fn has_content(&self) -> bool {
        self.content.is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyDnsPreference {
    /// Follow global precedence: explicit client DNS (P1) > profile DNS (P2) > client default (P3).
    #[default]
    Auto,
    /// Explicitly force using client local DNS (`AppConfig.dns`).
    UseClient,
    /// Explicitly prefer this configuration's own `runtime.dns` when declared.
    UseProfile,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SubscriptionFormat {
    #[default]
    Auto,
    ZeroBase64Json,
    ClashYaml,
    Uri,
}

impl SubscriptionFormat {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "zero" | "zero-base64-json" | "base64-json" => Self::ZeroBase64Json,
            "clash" | "clash-yaml" | "yaml" | "clash-base64-yaml" => Self::ClashYaml,
            "uri" => Self::Uri,
            _ => Self::Auto,
        }
    }
}

/// Decryption input is stored with the private configuration row; never debug-log it.
/// IPC callers get a redacted copy, not this value.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct SubscriptionSecret(pub String);

impl std::fmt::Debug for SubscriptionSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AbandonStoppedInput {
    pub kind: StoppedIntent,
    pub id: String,
    pub expected_revision: u64,
    pub expected_selection_generation: u64,
    pub started_at_unix_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StoppedIntent {
    Switch,
    Refresh,
}

/// Missing active identity is not the same as explicitly expecting no selection.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileOperationGuard {
    pub expected_url: Option<String>,
    pub expected_selection_generation: Option<u64>,
    pub expected_revision: u64,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub expected_active_id: Option<String>,
    #[serde(default)]
    pub recover_empty: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeclarationStage {
    Declaration,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeclarationFormat {
    DeclaredMrs,
    UnknownToken,
    NonString,
    DeclaredDomainSet,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeclarationBehavior {
    #[serde(rename = "omitted_or_empty")]
    Auto,
    Domain,
    #[serde(rename = "ipcidr")]
    IpCidr,
    Classical,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeclarationDiagnostic {
    pub stage: DeclarationStage,
    pub format_class: DeclarationFormat,
    pub behavior_class: DeclarationBehavior,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectStage {
    Refused,
    Unreachable,
    Tls,
    UnexpectedEof,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GroupBinding {
    Explicit,
    Providers,
    Include,
    Mixed,
    Unspecified,
}

/// Only source positions, never kernel offsets or names. Converted counts
/// include generated chains; a positional mismatch is not proof of loss.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "cause", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroupDiagnostic {
    List {},
    Name {
        group_index: usize,
    },
    OutboundConflict {
        group_index: usize,
    },
    GroupConflict {
        group_index: usize,
    },
    Alignment {
        group_index: usize,
        declared_groups: usize,
        converted_groups: usize,
        binding: GroupBinding,
    },
    Count {
        declared_groups: usize,
        converted_groups: usize,
    },
    GroupType {
        group_index: usize,
    },
    MemberList {
        group_index: usize,
    },
    MemberType {
        group_index: usize,
        member_index: usize,
    },
    MemberEmpty {
        group_index: usize,
        member_index: usize,
    },
    MemberReference {
        group_index: usize,
        member_index: usize,
    },
    GraphGroup {},
    GraphOutbound {},
    GraphConflict {},
    GraphTarget {},
    GraphSchema {},
    GraphOther {},
}

impl GroupDiagnostic {
    pub(crate) fn valid(&self) -> bool {
        use GroupDiagnostic::*;
        let bounded = |n| n <= usize::from(u16::MAX);
        let position = |n| n > 0 && bounded(n);
        match *self {
            Name { group_index }
            | OutboundConflict { group_index }
            | GroupConflict { group_index }
            | GroupType { group_index }
            | MemberList { group_index } => position(group_index),
            MemberType {
                group_index,
                member_index,
            }
            | MemberEmpty {
                group_index,
                member_index,
            }
            | MemberReference {
                group_index,
                member_index,
            } => position(group_index) && position(member_index),
            Alignment {
                group_index,
                declared_groups,
                converted_groups,
                ..
            } => {
                position(group_index)
                    && group_index <= declared_groups
                    && bounded(declared_groups)
                    && bounded(converted_groups)
                    && group_index <= converted_groups + 1
            }
            Count {
                declared_groups,
                converted_groups,
            } => bounded(declared_groups) && converted_groups < declared_groups,
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeSource {
    Main,
    Provider,
    ProviderUri,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeProtocol {
    Shadowsocks,
    Ssr,
    Vmess,
    Vless,
    Trojan,
    Socks5,
    Http,
    Hysteria2,
    Hysteria,
    Mieru,
    Other,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeReason {
    Shape,
    Identity,
    Dialer,
    Unsupported,
    Endpoint,
    Authentication,
    Plugin,
    Transport,
    WebSocket,
    Grpc,
    Reality,
    Obfuscation,
    Tls,
    Option,
    Uri,
    PrefixLimit,
    Special,
    KernelSchema,
    KernelProtocol,
    KernelOther,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeDisposition {
    Blocking,
    Advisory,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NodeIssue {
    pub source: NodeSource,
    pub protocol: NodeProtocol,
    pub reason: NodeReason,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NodeIssues {
    pub disposition: NodeDisposition,
    pub dynamic: bool,
    pub relay: bool,
    pub provider: bool,
    pub ambiguous: bool,
    pub duplicates: bool,
    pub rows: Vec<NodeIssue>,
    pub other: usize,
}

impl NodeIssues {
    pub const LIMIT: usize = 8;

    pub fn total(&self) -> Option<usize> {
        let bounded = |n| n <= usize::from(u16::MAX);
        if self.rows.is_empty()
            || self.rows.len() > Self::LIMIT
            || !bounded(self.other)
            || (self.other > 0 && self.rows.len() != Self::LIMIT)
            || (self.provider
                && self.other == 0
                && self.rows.iter().all(|row| row.source == NodeSource::Main))
            || (self.disposition == NodeDisposition::Advisory
                && (self.dynamic
                    || self.relay
                    || self.provider
                    || self.ambiguous
                    || self.duplicates))
        {
            return None;
        }
        let mut total = self.other;
        for (i, row) in self.rows.iter().enumerate() {
            if row.count == 0
                || !bounded(row.count)
                || !bounded(total + row.count)
                || (row.source != NodeSource::Main && !self.provider)
                || (row.reason == NodeReason::Uri) != (row.source == NodeSource::ProviderUri)
                || (matches!(
                    row.reason,
                    NodeReason::PrefixLimit | NodeReason::Unsupported
                ) && row.source != NodeSource::Provider)
                || self.rows[..i].iter().any(|old| {
                    (old.source, old.protocol, old.reason) == (row.source, row.protocol, row.reason)
                })
            {
                return None;
            }
            total += row.count;
        }
        Some(total)
    }

    fn decode(value: Value) -> Option<Self> {
        if value.get("rows")?.as_array()?.len() > Self::LIMIT {
            return None;
        }
        let issues: Self = serde_json::from_value(value.clone()).ok()?;
        issues.total()?;
        (serde_json::to_value(&issues).ok()? == value).then_some(issues)
    }
}

fn rule_node_issues<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<NodeIssues>, D::Error> {
    Ok(Option::<Value>::deserialize(d)?
        .and_then(NodeIssues::decode)
        .filter(|s| s.disposition == NodeDisposition::Blocking))
}

type MainDiagnosticFields = (
    MainFailure,
    Option<usize>,
    Option<DeclarationDiagnostic>,
    Option<ConnectStage>,
    Option<GroupDiagnostic>,
    Option<NodeIssues>,
);

// A malformed optional extension must neither erase the original reason nor
// make the containing profile unreadable. Keep the outer schema strict.
fn read_main_diagnostic<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<MainDiagnosticFields, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        kind: MainFailure,
        index: Option<usize>,
        declaration: Option<Value>,
        connect_stage: Option<Value>,
        group: Option<Value>,
        node_issues: Option<Value>,
    }
    let Fields {
        kind,
        index,
        declaration,
        connect_stage,
        group,
        node_issues,
    } = Fields::deserialize(deserializer)?;
    let node_issues = node_issues
        .and_then(NodeIssues::decode)
        .filter(|s| match kind {
            MainFailure::Nodes { invalid, .. } => s.total() == Some(invalid),
            _ => s.disposition == NodeDisposition::Blocking,
        });
    let group = group
        .filter(|_| {
            kind == MainFailure::GroupPruned
                && index.is_none()
                && declaration.is_none()
                && connect_stage.is_none()
        })
        .and_then(|v| serde_json::from_value::<GroupDiagnostic>(v).ok())
        .filter(GroupDiagnostic::valid);
    let connect_stage = connect_stage
        .filter(|v| v.is_string() && kind == MainFailure::TransportConnect && index.is_none())
        .and_then(|v| serde_json::from_value(v).ok());
    let declaration = declaration
        .filter(|_| kind == MainFailure::RuleProviderFormat && index.is_some_and(|i| i > 0))
        .and_then(|v| serde_json::from_value::<DeclarationDiagnostic>(v).ok())
        .filter(|d| {
            d.format_class != DeclarationFormat::DeclaredDomainSet
                || matches!(
                    d.behavior_class,
                    DeclarationBehavior::Classical | DeclarationBehavior::IpCidr
                )
        });
    Ok((kind, index, declaration, connect_stage, group, node_issues))
}

/// Saved diagnostics contain only closed categories and one-based positions.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum SubscriptionDiagnostic {
    #[serde(deserialize_with = "read_main_diagnostic")]
    Main {
        kind: MainFailure,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        declaration: Option<DeclarationDiagnostic>,
        #[serde(skip_serializing_if = "Option::is_none")]
        connect_stage: Option<ConnectStage>,
        #[serde(skip_serializing_if = "Option::is_none")]
        group: Option<GroupDiagnostic>,
        #[serde(skip_serializing_if = "Option::is_none")]
        node_issues: Option<NodeIssues>,
    },
    Rule {
        kind: MainFailure,
        index: usize,
        category: ClassicalKind,
        fields: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        option: Option<RuleOptionKind>,
        /// One-based path through nested logic operands, excluding the outer rule.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<Vec<usize>>,
        /// Closed classification of the unsupported nested condition.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        condition: Option<ClassicalKind>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "rule_node_issues"
        )]
        node_issues: Option<NodeIssues>,
    },
    Rules {
        index: usize,
        total: usize,
        failure: RuleFailure,
    },
}

/// Closed classification for a rejected RULE-SET option. Never store raw text.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuleOptionKind {
    NoResolve,
    Src,
    Empty,
    Other,
}

impl RuleOptionKind {
    pub fn classify(value: &str) -> Self {
        match value {
            "no-resolve" => Self::NoResolve,
            "src" => Self::Src,
            "" => Self::Empty,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MainFailure {
    YamlSyntax,
    NoUsableNodes,
    Nodes {
        unsupported: usize,
        invalid: usize,
        duplicate: usize,
    },
    ProxyList,
    RuleList,
    RuleNonString,
    RuleFinalPosition,
    ProxyProvider,
    ProviderTable,
    ProviderLimit,
    ProviderName,
    ProviderEntry,
    ProviderMerge,
    ProviderType,
    ProviderUrlMissing,
    ProviderUrlInvalid,
    ProviderFilter,
    ProviderExclude,
    ProviderEmpty,
    ProviderEnvelope,
    ProviderShape,
    ProviderFormat,
    ProviderUri,
    ProviderBase64Uri,
    ProviderMissing,
    GroupFilter,
    GroupPruned,
    Relay,
    RuleArity,
    RuleTargetGroupPruned,
    RuleTargetMissing,
    RuleKind,
    RuleOption,
    Transport,
    TransportTimeout,
    TransportConnect,
    TransportResponseBody,
    TransportOther,
    AdmissionDenied,
    PermissionDenied,
    Disabled,
    Busy,
    Revoked,
    Expired,
    Deadline,
    Cancelled,
    BudgetExceeded,
    InvalidRequest,
    DecodeCancelled,
    Worker,
    Route,
    RuleProviderMissing,
    RuleProviderType,
    RuleProviderBehavior,
    RuleProviderFormat,
    RuleProviderUrl,
    ProviderSource,
    ProviderResolve,
    Parse,
    Html,
    JsonResponse,
    PlainZero,
    Clash,
    SingBox,
    Surge,
    Uri,
    Base64,
    UnknownFormat,
    TooLarge,
    EmptyBody,
    Utf8,
    Encoding,
    Gzip,
    Decrypt,
    Compose,
    Validate,
    #[serde(rename = "invalid_304")]
    Invalid304,
    Http {
        status: u16,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuleFailure {
    Lease,
    Route,
    Budget,
    Policy,
    Transport,
    Take,
    Worker,
    #[serde(rename = "invalid_304")]
    Invalid304,
    #[serde(rename = "http_408")]
    Http408,
    #[serde(rename = "http_429")]
    Http429,
    #[serde(rename = "http_4xx")]
    Http4xx,
    #[serde(rename = "http_5xx")]
    Http5xx,
    HttpOther,
    EmptyBody,
    Encoding,
    Utf8,
    Yaml,
    Shape,
    UnsupportedFormat,
    Classical {
        kind: EntryFailure,
        rule: ClassicalKind,
        index: usize,
        arguments: usize,
    },
    EmptySet,
    Ir,
    Compile,
    Encode,
    Checksum,
    Verify,
    Write,
    Readback,
    Metadata,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EntryFailure {
    NonString,
    MissingValue,
    UnsupportedKind,
    UnsupportedOption,
    UnsupportedNoResolve,
    ExtraArguments,
    InvalidValue,
    UnsupportedPattern,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClassicalKind {
    Final,
    RuleSet,
    NonString,
    Domain,
    DomainSuffix,
    DomainKeyword,
    IpCidr,
    IpCidr6,
    ProcessName,
    ProcessPath,
    DomainRegex,
    DomainWildcard,
    IpAsn,
    SrcIpAsn,
    IpSuffix,
    SrcIpSuffix,
    Geoip,
    SrcGeoip,
    Geosite,
    SrcIpCidr,
    DstPort,
    SrcPort,
    InPort,
    Dscp,
    Network,
    Uid,
    InType,
    InUser,
    InName,
    RematchName,
    ProcessNameRegex,
    ProcessPathRegex,
    ProcessNameWildcard,
    ProcessPathWildcard,
    UserAgent,
    UrlRegex,
    Script,
    SubRule,
    Logical,
    Other,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionFailureReason {
    Unknown,
    SubscriptionDownload,
    SubscriptionHttp,
    ProviderDownload,
    ProviderHttp,
    SubscriptionParse,
    SubscriptionRules,
    RuleTransport,
    RuleHttpTransient,
    RuleHttp,
    RuleConvert,
    RuleCompile,
    RulePublish,
    KernelConfigSchema,
    KernelDnsValidation,
    SubscriptionCandidate,
    RefreshRollback,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RoutingState {
    Pending,
    Blocked,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParsedFormat {
    ZeroBase64Json,
    ClashYaml,
    Uri,
    SingBox,
    Surge,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinAgent {
    ClashMeta,
    Mihomo,
    ClashVerge,
    SingBox,
    V2ray,
    Shadowrocket,
    Surge,
    Zero,
    ZeroCombo,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParsedSource {
    pub parsed_format: ParsedFormat,
    pub base64_wrapped: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MainDownload {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builtin_agent: Option<BuiltinAgent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempts: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<ParsedSource>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_main_download: Option<MainDownload>,
    /// Format of committed content, not of a later rejected response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_parsed_source: Option<ParsedSource>,
    /// A persisted inventory is not permission to submit an incomplete route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing_state: Option<RoutingState>,
    /// Nonblocking node conversion warning, independent of routing failures.
    #[serde(
        default,
        deserialize_with = "read_saved_detail",
        skip_serializing_if = "Option::is_none"
    )]
    pub node_warning: Option<SubscriptionDiagnostic>,
    pub url: String,
    /// Whether scheduled automatic refresh is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The host persisted intent before attempting an active refresh. This is
    /// not a runtime receipt and cannot be cleared by reading current identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_apply: Option<SubscriptionApplyPending>,
    /// Refresh interval in seconds. `0` means manual refresh only; otherwise `>= 60`.
    #[serde(default)]
    pub update_interval_secs: u64,
    #[serde(default)]
    pub format: SubscriptionFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_after_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_device_id: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_icon_data_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_resolved_user_agent: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "decryptPassword"
    )]
    pub decrypt_secret: Option<SubscriptionSecret>,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        rename = "hasDecryptPassword"
    )]
    pub has_decrypt_secret: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    /// Retained rules validated under Clash-specific process semantics. A legacy
    /// strictRules flag does not establish that a 304 is safe.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clash_rules_verified: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_reason: Option<SubscriptionFailureReason>,
    #[serde(
        default,
        deserialize_with = "read_saved_detail",
        skip_serializing_if = "Option::is_none"
    )]
    pub last_error_detail: Option<SubscriptionDiagnostic>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire_at_unix_ms: Option<u64>,
}

// A misplaced optional key must not make a saved rule diagnostic unreadable.
// Keep all other fields subject to the original strict schema.
fn read_saved_detail<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<SubscriptionDiagnostic>, D::Error> {
    let Some(mut value) = Option::<Value>::deserialize(deserializer)? else {
        return Ok(None);
    };
    if let Some(fields) = value.as_object_mut() {
        if fields.get("source").and_then(Value::as_str) != Some("main") {
            fields.remove("connect_stage");
        }
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

// The reason lives beside the diagnostic, not inside it. Check both when
// accepting a saved profile as well as when recording a new failure.
fn read_subscription<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<SubscriptionOptions>, D::Error> {
    let mut sub = Option::<SubscriptionOptions>::deserialize(deserializer)?;
    if let Some(sub) = &mut sub {
        sub.restrict_diagnostic_context();
    }
    Ok(sub)
}

impl SubscriptionOptions {
    pub(crate) fn restrict_diagnostic_context(&mut self) {
        if let Some(
            SubscriptionDiagnostic::Main { node_issues, .. }
            | SubscriptionDiagnostic::Rule { node_issues, .. },
        ) = &mut self.last_error_detail
        {
            if self.last_error_reason != Some(SubscriptionFailureReason::SubscriptionParse)
                || node_issues
                    .as_ref()
                    .is_some_and(|s| s.disposition != NodeDisposition::Blocking)
            {
                *node_issues = None;
            }
        }
        if self.last_error_reason != Some(SubscriptionFailureReason::SubscriptionParse) {
            if let Some(SubscriptionDiagnostic::Main { group, .. }) = &mut self.last_error_detail {
                *group = None;
            }
        }
        if self.last_error_reason != Some(SubscriptionFailureReason::SubscriptionDownload) {
            if let Some(SubscriptionDiagnostic::Main { connect_stage, .. }) =
                &mut self.last_error_detail
            {
                *connect_stage = None;
            }
        }
        if let Some(SubscriptionDiagnostic::Main {
            connect_stage,
            group,
            node_issues,
            ..
        }) = &mut self.node_warning
        {
            if node_issues
                .as_ref()
                .is_some_and(|s| s.disposition != NodeDisposition::Advisory)
            {
                *node_issues = None;
            }
            *group = None;
            *connect_stage = None;
        } else if let Some(SubscriptionDiagnostic::Rule { node_issues, .. }) =
            &mut self.node_warning
        {
            *node_issues = None;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubscriptionApplyPending {
    pub candidate_revision: u64,
    pub started_at_unix_ms: u64,
}

/// Plugin ownership metadata attached to a `ProxyConfig`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedSource {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    /// When true, client UI must not display or decrypt raw configuration material.
    #[serde(default)]
    pub sealed: bool,
}

impl ManagedSource {
    pub fn same_namespace(&self, other: &Self) -> bool {
        self.plugin_id == other.plugin_id
            && self.provider_id == other.provider_id
            && self.remote_subscription_id == other.remote_subscription_id
    }
}

/// Rule set entry owned by a specific `ProxyConfig`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyRuleSet {
    pub tag: String,
    pub name: String,
    pub source: ProxyRuleSetSource,
    /// Enforced `true` for remote and built-in rule sets; local modification of
    /// remote rule-set matching payloads is forbidden.
    #[serde(default = "default_true")]
    pub read_only: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_sha256: Option<String>,
    /// Legacy strictConversion artifacts may encode generic process names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clash_conversion_verified: bool,
    /// Content-addressed ZRS artifact digest (`rule-artifacts/<sha256>.zrs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ProxyRuleSetSource {
    Remote {
        url: String,
        #[serde(default = "default_rule_format")]
        format: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        update_interval_secs: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_agent: Option<String>,
    },
    Builtin {
        id: String,
    },
    Local,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointDirections {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EndpointPreference {
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directions: Option<EndpointDirections>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigCapabilities {
    pub has_proxy_nodes: bool,
    pub has_proxy_groups: bool,
    pub has_route_rules: bool,
    pub has_rule_sets: bool,
    pub has_selector: bool,
    pub has_url_test: bool,
    pub feature_keys: Vec<String>,
}

// ── Operation Request / Response DTOs ──

/// Bind IPC intent to the selection seen at preview, independently of row edits.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectionPreview<T> {
    pub expected_selection_generation: Option<u64>,
    #[serde(flatten)]
    pub input: T,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProfileOperationKind {
    Switch,
    Refresh,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProfileOperationStatus {
    Pending,
    Committed,
    Published,
    Failed,
    Unknown,
}

/// Deliberately no row, URL, runtime diagnostics or free-form error fields.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileOperationReceipt {
    pub operation_id: String,
    pub kind: ProfileOperationKind,
    pub status: ProfileOperationStatus,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateProxyConfigInput {
    pub name: String,
    pub content: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateProxyConfigInput {
    pub id: String,
    pub name: Option<String>,
    pub content: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    pub subscription: Option<SubscriptionOptionsPatch>,
    pub expected_revision: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportProxyConfigInput {
    pub name: String,
    pub content: Option<String>,
    pub path: Option<String>,
    #[serde(default = "default_true")]
    pub preserve_rules: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddSubscriptionInput {
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub update_interval_secs: u64,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_after_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_device_id: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
    #[serde(rename = "decryptPassword")]
    pub decrypt_secret: Option<SubscriptionSecret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserve_rules: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_preference: Option<ProxyDnsPreference>,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubscriptionOptionsPatch {
    pub url: Option<String>,
    pub enabled: Option<bool>,
    pub update_interval_secs: Option<u64>,
    pub format: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable_user_agent")]
    pub user_agent: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_after_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_device_id: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch_site_icon: Option<bool>,
    #[serde(rename = "decryptPassword")]
    pub decrypt_secret: Option<SubscriptionSecret>,
    #[serde(rename = "clearDecryptPassword")]
    pub clear_decrypt_secret: Option<bool>,
}

fn deserialize_nullable_user_agent<'de, D>(value: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(value).map(Some)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveProxyConfigInput {
    pub expected_replacement_revision: Option<u64>,
    pub id: String,
    pub expected_revision: Option<u64>,
    pub expected_active: Option<bool>,
    /// When removing the active config, optionally specify which remaining
    /// config to switch to. If `None`, runtime is stopped and
    /// `active_proxy_config_id` becomes `None`.
    #[serde(default)]
    pub replacement_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveProxyConfigOutcome {
    pub removed_id: String,
    pub was_active: bool,
    pub next_active_id: Option<String>,
    pub stopped_runtime: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProxyConfigOutcome {
    pub config: ProxyConfig,
    pub content_updated: bool,
    pub rule_sets_updated: usize,
    pub apply_outcome: Option<crate::configuration::runtime_apply::ApplyOutcome>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAllOutcome {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub errors: Vec<SyncFailureItem>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFailureItem {
    pub id: String,
    pub status: &'static str,
    pub name: String,
    pub message: String,
}

/// Plugin SDK managed-config apply payload.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedConfigApplyInput {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub name: String,
    pub url: String,
    pub format: String,
    pub content: String,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub source_name: Option<String>,
    #[serde(default)]
    pub sealed: bool,
    #[serde(default)]
    pub used_bytes: Option<u64>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub expire_at_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedConfigMetadataUpdate {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub used_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_at_unix_ms: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedConfigSyncComplete {
    pub plugin_id: String,
    pub provider_id: String,
    pub remote_subscription_id: String,
    pub revision: Option<String>,
}

fn default_revision() -> u64 {
    1
}

fn default_true() -> bool {
    true
}

fn default_rule_format() -> String {
    "auto".to_string()
}

#[cfg(test)]
mod subscription_option_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn v2_options_reject_removed_subscription_controls() {
        assert!(serde_json::from_value::<AddSubscriptionInput>(json!({
            "name": "Example", "url": "https://example.invalid/sub", "reloadAfterUpdate": false
        }))
        .is_err());
        assert!(serde_json::from_value::<AddSubscriptionInput>(json!({
            "name": "Example", "url": "https://example.invalid/sub", "nodeFilter": "HK"
        }))
        .is_err());
        assert!(serde_json::from_value::<SubscriptionOptionsPatch>(
            json!({"reloadAfterUpdate": false})
        )
        .is_err());
        assert!(
            serde_json::from_value::<SubscriptionOptionsPatch>(json!({"nodeFilter": "HK"}))
                .is_err()
        );
        let input: AddSubscriptionInput = serde_json::from_value(json!({
            "name": "Example", "url": "https://example.invalid/sub"
        }))
        .unwrap();
        let opts: SubscriptionOptions = serde_json::from_value(json!({"url": input.url})).unwrap();
        let serialized = serde_json::to_value(opts).unwrap();
        assert!(serialized.get("reloadAfterUpdate").is_none());
        assert!(serialized.get("nodeFilter").is_none());
    }

    #[test]
    fn v2_options_distinguish_clearing_ua_and_reject_old_target_binding() {
        let absent: SubscriptionOptionsPatch = serde_json::from_value(json!({})).unwrap();
        assert_eq!(absent.user_agent, None);
        let cleared: SubscriptionOptionsPatch =
            serde_json::from_value(json!({"userAgent": null})).unwrap();
        assert_eq!(cleared.user_agent, Some(None));
        assert!(serde_json::from_value::<AddSubscriptionInput>(json!({
            "url": "https://example.invalid/source", "name": "X", "targetProxyConfigId": "legacy"
        }))
        .is_err());
    }
}
