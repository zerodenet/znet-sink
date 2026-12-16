//! Content-addressed ZRS rule-set artifact cache & remote fetcher.
//!
//! All compiled rule artifacts are stored by their verified SHA-256 content
//! digest under `<data_dir>/rule-artifacts/<sha256>.zrs`.
//!
//! Guarantees:
//! - Identical remote or built-in rule sets are deduplicated across all
//!   `ProxyConfig` instances without sharing mutable business state.
//! - Deleting a `ProxyConfig` never removes artifacts referenced by other
//!   configurations; garbage collection runs safely against the full set of
//!   live references.
//! - Remote rule sets are strictly read-only; local mutation of remote matching
//!   data is rejected.
//! - Download, parse, compile, or checksum verification failures preserve the
//!   previous valid `artifact_sha256`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zero_rule::protocol::{decode_json, encode_json};
use zero_rule::zrs::{encode, verify, RuleSetMetadata, VerifyMode};
use zero_rule::RuleSetCompiler;
use znet_client_capabilities::network::Validators;
use znet_client_capabilities::{files, host};
use znet_client_core::capability::Manager as CapabilityManager;

use crate::errors::{AppError, AppResult};
use crate::models::proxy_config::SubscriptionFailureReason as Reason;
use crate::models::proxy_config::{ProxyConfig, ProxyRuleSet, ProxyRuleSetSource};
use crate::models::rule_set::{BuiltinRuleSet, RuleArtifactMeta, UserRuleSet, UserRuleSetSource};
use crate::services::app_database::AppDatabase;
use crate::services::common::now_unix_ms;
use crate::services::subscription_parser::RemoteRuleSetRef;
use znet_client_core::capability::Error as CapabilityError;

use crate::models::proxy_config::{ClassicalKind, EntryFailure, RuleFailure, SubscriptionDiagnostic};

impl ClassicalKind {
    pub(crate) fn classify(source_type: &str) -> Self {
        use ClassicalKind as K;
        match source_type {
            "DOMAIN" => K::Domain,
            "DOMAIN-SUFFIX" => K::DomainSuffix,
            "DOMAIN-KEYWORD" => K::DomainKeyword,
            "IP-CIDR" => K::IpCidr,
            "IP-CIDR6" => K::IpCidr6,
            "PROCESS-NAME" => K::ProcessName,
            "PROCESS-PATH" => K::ProcessPath,
            "DOMAIN-REGEX" => K::DomainRegex,
            "DOMAIN-WILDCARD" => K::DomainWildcard,
            "IP-ASN" => K::IpAsn,
            "IP-SUFFIX" => K::IpSuffix,
            "GEOIP" => K::Geoip,
            "GEOSITE" => K::Geosite,
            "SRC-IP-CIDR" | "SRC-IP-CIDR6" => K::SrcIpCidr,
            "DST-PORT" => K::DstPort,
            "SRC-PORT" => K::SrcPort,
            "NETWORK" => K::Network,
            "USER-AGENT" => K::UserAgent,
            "URL-REGEX" => K::UrlRegex,
            "AND" | "OR" | "NOT" => K::Logical,
            "MATCH" => K::Final,
            "RULE-SET" => K::RuleSet,
            _ => K::Other,
        }
    }
}

impl RuleFailure {
    fn capability(error: CapabilityError) -> Self {
        match error {
            CapabilityError::Transport => Self::Transport,
            CapabilityError::BudgetExceeded => Self::Budget,
            _ => Self::Policy,
        }
    }

    fn classification(self) -> (&'static str, Reason) {
        use RuleFailure::*;
        match self {
            Transport => ("fetch", Reason::RuleTransport),
            Lease | Route | Budget | Policy | Take | Worker => ("fetch", Reason::SubscriptionRules),
            Http408 | Http429 | Http5xx => ("response", Reason::RuleHttpTransient),
            Invalid304 | Http4xx | HttpOther | EmptyBody => ("response", Reason::RuleHttp),
            Encoding | Utf8 | Yaml | Shape | UnsupportedFormat | Classical { .. } | EmptySet => {
                ("convert", Reason::RuleConvert)
            }
            Ir | Compile | Encode | Checksum => ("compile", Reason::RuleCompile),
            Verify | Write | Readback | Metadata => ("publish", Reason::RulePublish),
        }
    }

    fn diagnostic(self) -> Value {
        match self {
            Self::Classical {
                kind,
                rule,
                index,
                arguments,
            } => json!({
                "kind": kind, "rule_kind": rule, "entry_index": index, "argument_count": arguments,
            }),
            _ => json!({ "kind": self }),
        }
    }

    pub(crate) fn reason(self) -> Reason {
        self.classification().1
    }

    pub(crate) fn blocked(self, index: usize, total: usize) -> AppError {
        let mut error = self.error();
        error.details = Some(json!(SubscriptionDiagnostic::Rules {
            index,
            total,
            failure: self,
        }));
        error
    }

    pub(crate) fn error(self) -> AppError {
        AppError::internal("必要规则集更新失败")
    }
}

#[derive(Default)]
pub(crate) struct RuleFailures {
    reported: bool,
}

impl RuleFailures {
    pub(crate) fn recover(
        &mut self,
        db: &AppDatabase,
        entry: &mut ProxyRuleSet,
        failure: RuleFailure,
        completed: usize,
        total: usize,
        guarded: bool,
    ) -> bool {
        let fallback = reusable(db, entry);
        let blocked = guarded || !fallback;
        if !self.reported || blocked {
            let mut diagnostic = failure.diagnostic();
            diagnostic["stage"] = json!(failure.classification().0);
            diagnostic["index"] = json!(completed + 1);
            diagnostic["completed"] = json!(completed);
            diagnostic["total"] = json!(total);
            diagnostic["fallback"] = json!(fallback);
            diagnostic["blocked"] = json!(blocked);
            super::file_logger::emit(
                "warn",
                "subscription",
                "subscription.rule_failure",
                Some(diagnostic),
            );
            self.reported = true;
        }
        if !blocked {
            entry.last_error = Some("规则集更新失败".into());
        }
        !blocked
    }
}

fn reusable(db: &AppDatabase, entry: &ProxyRuleSet) -> bool {
    entry.entry_count.is_some() && verify_profile_artifact(db.data_dir(), entry).is_ok()
}

/// A valid checksum alone cannot prove that an older text converter retained
/// every condition. Apply the refresh gate on cold reads as well as on 304.
pub(crate) fn verify_profile_artifact(data_dir: &Path, entry: &ProxyRuleSet) -> AppResult<PathBuf> {
    if let ProxyRuleSetSource::Remote { format, .. } = &entry.source {
        if !entry.clash_conversion_verified && !format.trim().eq_ignore_ascii_case("zrs") {
            return Err(AppError::invalid_argument("规则集需要重新同步"));
        }
    }
    let sha = entry.artifact_sha256.as_deref().ok_or_else(|| {
        AppError::invalid_argument(format!(
            "rule set '{}' has no verified local artifact yet",
            entry.tag
        ))
    })?;
    verify_cached_artifact(data_dir, sha)
}

pub(crate) fn verify_user_artifact(data_dir: &Path, entry: &UserRuleSet) -> AppResult<PathBuf> {
    if let UserRuleSetSource::Remote { format, .. } = &entry.source {
        // Auto can also resolve to classical YAML. Explicit IR and ZRS are native.
        if !entry.clash_conversion_verified
            && !matches!(
                format.trim().to_ascii_lowercase().as_str(),
                "zero-rule-ir-v1" | "json" | "zrs"
            )
        {
            return Err(AppError::invalid_argument("规则集需要重新同步"));
        }
    }
    let sha = entry
        .artifact_sha256
        .as_deref()
        .ok_or_else(|| AppError::invalid_argument("规则集尚未同步"))?;
    verify_cached_artifact(data_dir, sha)
}

const MAX_RULE_INPUT_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));

pub fn artifacts_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("rule-artifacts")
}

pub fn artifact_path(data_dir: &Path, sha256: &str) -> PathBuf {
    artifacts_dir(data_dir).join(format!("{sha256}.zrs"))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn is_valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Verify an existing content-addressed `.zrs` artifact on disk.
pub fn verify_cached_artifact(data_dir: &Path, sha256: &str) -> AppResult<PathBuf> {
    if !is_valid_sha256(sha256) {
        return Err(AppError::invalid_argument(format!(
            "invalid rule artifact sha256 '{sha256}'"
        )));
    }
    let path = artifact_path(data_dir, sha256);
    let bytes = fs::read(&path).map_err(|error| {
        AppError::internal(format!(
            "rule artifact '{sha256}' is missing or unreadable: {error}"
        ))
    })?;
    if sha256_hex(&bytes) != sha256 {
        return Err(AppError::internal(format!(
            "rule artifact '{sha256}' failed content digest verification"
        )));
    }
    verify(&bytes, VerifyMode::FullChecksum).map_err(|error| {
        AppError::internal(format!(
            "rule artifact '{sha256}' failed ZRS checksum verification: {error}"
        ))
    })?;
    Ok(path)
}

/// Atomically store verified ZRS bytes under `<data_dir>/rule-artifacts/<sha256>.zrs`
/// and record metadata in SQLite. If the exact verified artifact already exists,
/// reuses it immediately without rewriting.
pub fn store_verified_zrs(
    db: &AppDatabase,
    capabilities: &CapabilityManager,
    zrs_bytes: &[u8],
) -> AppResult<RuleArtifactMeta> {
    publish_classified(db, capabilities, zrs_bytes).map_err(|(_, error)| error)
}

fn publish_classified(
    db: &AppDatabase,
    capabilities: &CapabilityManager,
    zrs_bytes: &[u8],
) -> Result<RuleArtifactMeta, (RuleFailure, AppError)> {
    if zrs_bytes.len() > MAX_RULE_INPUT_BYTES {
        return Err((
            RuleFailure::Verify,
            AppError::invalid_argument("ZRS rule artifact exceeds 64 MiB"),
        ));
    }
    let metadata: RuleSetMetadata = verify(zrs_bytes, VerifyMode::FullChecksum)
        .map_err(|e| AppError::invalid_argument(format!("ZRS artifact verification failed: {e}")))
        .map_err(|e| (RuleFailure::Verify, e))?;
    let digest = sha256_hex(zrs_bytes);
    let data_dir = db.data_dir();
    if verify_cached_artifact(data_dir, &digest).is_err() {
        let target = files::Publication::from_host_path(artifact_path(data_dir, &digest));
        let failure = |error| {
            (RuleFailure::Write, {
                AppError::internal(format!(
                    "failed to publish ZRS artifact '{digest}': {error}"
                ))
            })
        };
        let lease = host::operation(
            capabilities,
            "builtin.rules",
            target.permission(),
            1,
            zrs_bytes.len(),
            Duration::from_secs(30),
        )
        .map_err(failure)?;
        match files::publish(&lease, &target, zrs_bytes, MAX_RULE_INPUT_BYTES) {
            Ok(resource) => {
                resource.take(&lease).map_err(failure)?;
                verify_cached_artifact(data_dir, &digest)
                    .map_err(|e| (RuleFailure::Readback, e))?;
            }
            // A concurrent writer may have won. Never mask a denied lease.
            Err(znet_client_core::capability::Error::Transport) => {
                lease.check(None).map_err(failure)?;
                verify_cached_artifact(data_dir, &digest)
                    .map_err(|e| (RuleFailure::Readback, e))?;
            }
            Err(error) => return Err(failure(error)),
        }
    }

    let meta = RuleArtifactMeta {
        sha256: digest,
        file_size: metadata.file_size,
        crc32: metadata.body_checksum,
        major_version: metadata.major_version,
        minor_version: metadata.minor_version,
        entry_count: metadata.entry_count(),
        created_at_unix_ms: now_unix_ms(),
    };
    db.upsert_rule_artifact(&meta)
        .map_err(|e| (RuleFailure::Metadata, e))?;
    Ok(meta)
}

/// Compile raw remote rule text/binary into verified ZRS bytes.
pub fn compile_rule_payload(
    raw_bytes: &[u8],
    format: &str,
    display_name: &str,
) -> AppResult<Vec<u8>> {
    if raw_bytes.len() > MAX_RULE_INPUT_BYTES {
        return Err(AppError::invalid_argument("rule source exceeds 64 MiB"));
    }
    let fmt = format.trim().to_ascii_lowercase();
    if fmt == "zrs" {
        verify(raw_bytes, VerifyMode::FullChecksum).map_err(|e| {
            AppError::invalid_argument(format!("invalid precompiled ZRS rule set: {e}"))
        })?;
        return Ok(raw_bytes.to_vec());
    }
    let text = std::str::from_utf8(raw_bytes).map_err(|e| {
        AppError::invalid_argument(format!("rule source must be valid UTF-8 text: {e}"))
    })?;
    let semantic_ir = convert_rule_text(text, &fmt, display_name)?;
    compile_ir_to_zrs(&semantic_ir)
}

pub fn compile_ir_to_zrs(semantic_ir: &Value) -> AppResult<Vec<u8>> {
    compile_classified(semantic_ir).map_err(|_| AppError::invalid_argument("规则集编译失败"))
}

fn compile_classified(semantic_ir: &Value) -> Result<Vec<u8>, RuleFailure> {
    let ir_bytes = serde_json::to_vec(semantic_ir).map_err(|_| RuleFailure::Ir)?;
    let source = decode_json(&ir_bytes).map_err(|_| RuleFailure::Ir)?;
    let (compiled, _) = RuleSetCompiler
        .compile(source)
        .map_err(|_| RuleFailure::Compile)?;
    let bytes = encode(&compiled).map_err(|_| RuleFailure::Encode)?;
    verify(&bytes, VerifyMode::FullChecksum).map_err(|_| RuleFailure::Checksum)?;
    Ok(bytes)
}

pub fn convert_rule_text(content: &str, format: &str, display_name: &str) -> AppResult<Value> {
    match format {
        "zero-rule-ir-v1" | "json" => raw_ir(content.as_bytes(), display_name),
        "clash-classical-yaml" | "clash" | "yaml" => convert_clash_classical(content, display_name),
        "clash-classical-text" => classical_text(content, display_name)
            .map_err(|_| AppError::invalid_argument("规则集转换失败")),
        "" | "auto" => raw_ir(content.as_bytes(), display_name)
            .or_else(|_| convert_clash_classical(content, display_name)),
        other => Err(AppError::invalid_argument(format!(
            "unsupported rule-set format '{other}'"
        ))),
    }
}

fn canonical_ir(mut value: Value, display_name: &str) -> AppResult<Value> {
    if !value.is_object() {
        return Err(AppError::invalid_argument("规则结构无效"));
    }
    value["name"] = json!(display_name);
    let bytes = serde_json::to_vec(&value)
        .map_err(|e| AppError::invalid_argument(format!("invalid semantic rules: {e}")))?;
    raw_ir(&bytes, display_name)
}

// Decode the original bytes: a Value round trip would collapse duplicate
// fields, including a second rules:[] that hides a malformed first list.
fn raw_ir(bytes: &[u8], display_name: &str) -> AppResult<Value> {
    let mut rule_set = decode_json(bytes)
        .map_err(|e| AppError::invalid_argument(format!("invalid Zero Rule IR: {e}")))?;
    rule_set.display_name = Some(display_name.to_owned());
    let canonical = encode_json(&rule_set)
        .map_err(|e| AppError::internal(format!("failed to encode Zero Rule IR: {e}")))?;
    serde_json::from_slice(&canonical)
        .map_err(|e| AppError::internal(format!("failed to materialize Zero Rule IR: {e}")))
}

fn convert_clash_classical(content: &str, display_name: &str) -> AppResult<Value> {
    classical(content, display_name).map_err(|_| AppError::invalid_argument("规则集转换失败"))
}

fn classical(content: &str, display_name: &str) -> Result<Value, RuleFailure> {
    // serde_yaml's mapping visitor rejects duplicate keys before projection.
    let yaml: serde_yaml::Value = serde_yaml::from_str(content).map_err(|_| RuleFailure::Yaml)?;
    if yaml.get("rules").is_some() {
        return Err(RuleFailure::Shape);
    }
    let payload = yaml
        .get("payload")
        .unwrap_or(&yaml)
        .as_sequence()
        .ok_or(RuleFailure::Shape)?;
    // Only a declared empty sequence is empty by intent. A blank response,
    // filtered text or an invalid item must never manufacture an empty set.
    if payload.is_empty() {
        return canonical_ir(json!({"version":1,"rules":[]}), display_name)
            .map_err(|_| RuleFailure::Ir);
    }
    classical_entries(payload.iter().map(serde_yaml::Value::as_str), display_name)
}

fn classical_text(content: &str, name: &str) -> Result<Value, RuleFailure> {
    let entries = content
        .strip_prefix('\u{feff}')
        .unwrap_or(content)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(Some);
    classical_entries(entries, name)
}

fn classical_entries<'a>(
    entries: impl Iterator<Item = Option<&'a str>>,
    display_name: &str,
) -> Result<Value, RuleFailure> {
    let mut rules = Vec::with_capacity(entries.size_hint().0.min(zero_rule::protocol::MAX_RULES));
    for (offset, entry) in entries.enumerate() {
        use ClassicalKind as K;
        if rules.len() >= zero_rule::protocol::MAX_RULES {
            return Err(RuleFailure::Ir);
        }
        let index = offset + 1;
        let raw = entry.ok_or(RuleFailure::Classical {
            kind: EntryFailure::NonString,
            rule: K::NonString,
            index,
            arguments: 0,
        })?;
        let mut parts = raw.split(',').map(str::trim);
        let source_type = parts.next().unwrap_or_default().to_ascii_uppercase();
        let rule = K::classify(&source_type);
        // Count all comma fields after the kind (including empty ones) only on failure.
        let failure = |kind| RuleFailure::Classical {
            kind,
            rule,
            index,
            arguments: raw.matches(',').count(),
        };
        let value = parts
            .next()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| failure(EntryFailure::MissingValue))?;
        let rule_type = match rule {
            K::Domain => "domain_exact",
            K::DomainSuffix => "domain_suffix",
            K::DomainKeyword => "domain_keyword",
            // IP-CIDR can carry an IPv6 prefix. The IR decoder still validates the CIDR.
            K::IpCidr if value.contains(':') => "ipv6_cidr",
            K::IpCidr => "ipv4_cidr",
            K::IpCidr6 => "ipv6_cidr",
            K::ProcessName => "clash_process_name",
            _ => return Err(failure(EntryFailure::UnsupportedKind)),
        };
        if let Some(option) = parts.next() {
            // ZRS IP ranges request destination IPs; dropping no-resolve changes routing.
            return Err(failure(if parts.next().is_some() {
                EntryFailure::ExtraArguments
            } else if option.eq_ignore_ascii_case("no-resolve") {
                EntryFailure::UnsupportedNoResolve
            } else {
                EntryFailure::UnsupportedOption
            }));
        }
        rules.push(json!({ "type": rule_type, "value": value }));
    }
    if rules.is_empty() {
        return Err(RuleFailure::EmptySet);
    }
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
    .map_err(|_| RuleFailure::Ir)
}

fn compile_remote(body: &[u8], format: &str, name: &str) -> Result<Vec<u8>, RuleFailure> {
    let fmt = format.trim().to_ascii_lowercase();
    if fmt == "zrs" {
        verify(body, VerifyMode::FullChecksum).map_err(|_| RuleFailure::Checksum)?;
        return Ok(body.to_vec());
    }
    let text = std::str::from_utf8(body).map_err(|_| RuleFailure::Utf8)?;
    let ir = match fmt.as_str() {
        "clash-classical-yaml" | "clash" | "yaml" => classical(text, name)?,
        "clash-classical-text" => classical_text(text, name)?,
        "zero-rule-ir-v1" | "json" => raw_ir(body, name).map_err(|_| RuleFailure::Ir)?,
        "" | "auto" => raw_ir(body, name).or_else(|_| classical(text, name))?,
        _ => return Err(RuleFailure::UnsupportedFormat),
    };
    compile_classified(&ir)
}

/// Fetch and update a single remote `ProxyRuleSet` using ETag / Last-Modified
/// and SHA-256 content addressing.
///
/// On failure, preserves the previous valid `artifact_sha256` and returns `Err`.
/// Returns `Ok(true)` if the artifact changed, `Ok(false)` if unchanged/reused.
pub async fn refresh_remote_rule_set(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    rule_set: &mut ProxyRuleSet,
) -> AppResult<bool> {
    refresh_remote_rule_set_routed(capabilities, db, rule_set, None)
        .await
        .map_err(RuleFailure::error)
}

pub(crate) async fn refresh_subscription_rule_set(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    rule_set: &mut ProxyRuleSet,
    route: super::proxy_config::RouteResolver,
) -> Result<bool, RuleFailure> {
    refresh_remote_rule_set_routed(capabilities, db, rule_set, Some(route)).await
}

async fn refresh_remote_rule_set_routed(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    rule_set: &mut ProxyRuleSet,
    route: Option<super::proxy_config::RouteResolver>,
) -> Result<bool, RuleFailure> {
    let (url, format, user_agent) = match &rule_set.source {
        ProxyRuleSetSource::Remote {
            url,
            format,
            user_agent,
            ..
        } => (url.clone(), format.clone(), user_agent.clone()),
        _ => return Err(RuleFailure::Policy),
    };
    let has_valid_existing = reusable(&db, rule_set);

    let validator = if has_valid_existing {
        Validators {
            etag: rule_set.etag.clone(),
            last_modified: rule_set.last_modified.clone(),
        }
    } else {
        Validators::default()
    };

    let ua = user_agent
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(DEFAULT_USER_AGENT)
        .to_string();
    let publisher = capabilities.clone();
    let response = tokio::task::spawn_blocking(move || {
        let lease = znet_client_capabilities::subscription::web_read(
            &capabilities,
            "builtin.rules",
            MAX_RULE_INPUT_BYTES,
        )
        .map_err(|_| RuleFailure::Lease)?;
        use znet_client_capabilities::network;
        let response = if let Some(route) = route {
            network::get_conditional_in_batch_with_route_resolver_headers_and_policy(
                &lease,
                &url,
                &ua,
                MAX_RULE_INPUT_BYTES,
                &["etag", "last-modified", "content-encoding"],
                &validator,
                &Default::default(),
                network::TargetAddressPolicy::PublicDomainsAllowProxied,
                None,
                |hop| route(hop),
            )
            .map_err(|err| match err {
                network::RouteResolveError::Route(_) => RuleFailure::Route,
                network::RouteResolveError::Capability(e) => RuleFailure::capability(e),
            })?
        } else {
            network::get_conditional(
                &lease,
                &url,
                &ua,
                MAX_RULE_INPUT_BYTES,
                &["etag", "last-modified", "content-encoding"],
                &validator,
            )
            .map_err(RuleFailure::capability)?
        };
        let response = response.take(&lease).map_err(|_| RuleFailure::Take)?;
        Ok::<_, RuleFailure>(response)
    })
    .await
    .map_err(|_| RuleFailure::Worker)??;

    let now = now_unix_ms();
    rule_set.last_checked_at_unix_ms = Some(now);
    rule_set.read_only = true;
    let etag = response.headers.get("etag").cloned();
    let last_modified = response.headers.get("last-modified").cloned();

    if response.status == 304 {
        if !has_valid_existing || !response.sent_conditional_headers || !reusable(&db, rule_set) {
            return Err(RuleFailure::Invalid304);
        }
        if etag.is_some() {
            rule_set.etag = etag;
        }
        if last_modified.is_some() {
            rule_set.last_modified = last_modified;
        }
        rule_set.last_error = None;
        return Ok(false);
    }

    match response.status {
        200 if response.body.is_empty() => return Err(RuleFailure::EmptyBody),
        200 => {}
        408 => return Err(RuleFailure::Http408),
        429 => return Err(RuleFailure::Http429),
        400..=499 => return Err(RuleFailure::Http4xx),
        500..=599 => return Err(RuleFailure::Http5xx),
        _ => return Err(RuleFailure::HttpOther),
    }
    if response
        .headers
        .get("content-encoding")
        .is_some_and(|v| !v.trim().eq_ignore_ascii_case("identity"))
    {
        return Err(RuleFailure::Encoding);
    }
    let raw_digest = sha256_hex(&response.body);
    if has_valid_existing
        && rule_set.raw_sha256.as_deref() == Some(raw_digest.as_str())
        && reusable(&db, rule_set)
    {
        rule_set.etag = etag.or(rule_set.etag.clone());
        rule_set.last_modified = last_modified.or(rule_set.last_modified.clone());
        rule_set.last_error = None;
        return Ok(false);
    }

    let zrs_bytes = compile_remote(&response.body, &format, &rule_set.name)?;
    let meta = publish_classified(&db, &publisher, &zrs_bytes).map_err(|(failure, _)| failure)?;
    rule_set.clash_conversion_verified = true;
    // Re-qualifying an unusable cache changes runtime availability even if
    // recompilation produced the same bytes.
    let changed =
        !has_valid_existing || rule_set.artifact_sha256.as_deref() != Some(meta.sha256.as_str());
    rule_set.etag = etag;
    rule_set.last_modified = last_modified;
    rule_set.raw_sha256 = Some(raw_digest);
    rule_set.artifact_sha256 = Some(meta.sha256);
    rule_set.entry_count = Some(meta.entry_count);
    rule_set.last_updated_at_unix_ms = Some(now);
    rule_set.last_error = None;
    Ok(changed)
}

// Validators, raw digests and fallback artifacts all belong to one source.
fn same_remote_source(entry: &ProxyRuleSet, remote: &RemoteRuleSetRef) -> bool {
    entry.tag == remote.tag
        && matches!(&entry.source, ProxyRuleSetSource::Remote { url, format, .. }
            if url == &remote.url && format == &remote.format)
}

/// Persist the declaration without pretending it is a verified empty artifact.
pub(crate) fn unresolved(remote: &RemoteRuleSetRef) -> ProxyRuleSet {
    ProxyRuleSet {
        tag: remote.tag.clone(),
        name: remote.tag.clone(),
        source: ProxyRuleSetSource::Remote {
            url: remote.url.clone(),
            format: remote.format.clone(),
            update_interval_secs: remote.update_interval_secs,
            user_agent: None,
        },
        read_only: true,
        etag: None,
        last_modified: None,
        raw_sha256: None,
        clash_conversion_verified: false,
        artifact_sha256: None,
        entry_count: None,
        last_checked_at_unix_ms: None,
        last_updated_at_unix_ms: None,
        last_error: None,
    }
}

pub async fn sync_remote_rule_sets_for_config(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    refs: &[RemoteRuleSetRef],
    existing: &[ProxyRuleSet],
) -> AppResult<(Vec<ProxyRuleSet>, usize)> {
    sync_remote_rule_sets_for_config_observed(capabilities, db, refs, existing, &|_, _| {}, None)
        .await
        .map_err(|(failure, _)| failure.error())
}

pub(crate) async fn sync_remote_rule_sets_for_config_observed(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    refs: &[RemoteRuleSetRef],
    existing: &[ProxyRuleSet],
    progress: &(dyn Fn(usize, usize) + Sync),
    route: Option<super::proxy_config::RouteResolver>,
) -> Result<(Vec<ProxyRuleSet>, usize), (RuleFailure, usize)> {
    let mut failures = RuleFailures::default();
    let mut result = Vec::with_capacity(refs.len());
    if !refs.is_empty() {
        progress(0, refs.len());
    }
    let mut updated_count = 0usize;

    for remote in refs {
        let mut entry = existing
            .iter()
            .find(|item| same_remote_source(item, remote))
            .cloned()
            .unwrap_or_else(|| unresolved(remote));
        entry.source = ProxyRuleSetSource::Remote {
            url: remote.url.clone(),
            format: remote.format.clone(),
            update_interval_secs: remote.update_interval_secs,
            user_agent: None,
        };
        entry.read_only = true;

        match refresh_remote_rule_set_routed(
            capabilities.clone(),
            db.clone(),
            &mut entry,
            route.clone(),
        )
        .await
        {
            Ok(changed) => {
                if changed {
                    updated_count += 1;
                }
            }
            Err(failure) => {
                if !failures.recover(&db, &mut entry, failure, result.len(), refs.len(), false) {
                    return Err((failure, result.len() + 1));
                }
            }
        }
        result.push(entry);
        progress(result.len(), refs.len());
    }

    Ok((result, updated_count))
}

/// Garbage-collect unreferenced `.zrs` files from `<data_dir>/rule-artifacts/`
/// and SQLite `rule_artifacts` table. Must only be called when no kernel holds
/// stale `.zrs` mappings (e.g., at startup before starting Zero).
pub fn gc_unreferenced_artifacts(
    db: &AppDatabase,
    configs: &[ProxyConfig],
    user_rule_sets: &[UserRuleSet],
    builtins: &[BuiltinRuleSet],
) -> AppResult<usize> {
    let mut keep = HashSet::new();
    for cfg in configs {
        for rs in &cfg.rule_sets {
            if let Some(sha) = &rs.artifact_sha256 {
                keep.insert(sha.clone());
            }
        }
    }
    for rs in user_rule_sets {
        if let Some(sha) = &rs.artifact_sha256 {
            keep.insert(sha.clone());
        }
    }
    for b in builtins {
        keep.insert(b.artifact_sha256.clone());
    }

    let removed_db = db.prune_rule_artifacts(&keep)?;
    let mut removed_files = 0usize;
    let dir = artifacts_dir(db.data_dir());
    if dir.exists() {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("zrs") {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                    if !keep.contains(stem) && fs::remove_file(&path).is_ok() {
                        removed_files += 1;
                    }
                }
            }
        }
    }
    Ok(removed_files.max(removed_db.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_clash_yaml() -> &'static [u8] {
        b"payload:\n  - DOMAIN-SUFFIX,example.com\n  - IP-CIDR,192.0.2.0/24\n"
    }

    #[test]
    fn cached_process_match_requires_strict_text_provenance() {
        use zero_rule::{zrs::MappedRuleSet, Rule, RuleMatcher, RuleSet};

        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let native = RuleSet::new(vec![Rule::ProcessName("Agent Helper.exe".into())]);
        let (native, _) = RuleSetCompiler.compile(native).unwrap();
        let old = store_verified_zrs(&db, &Default::default(), &encode(&native).unwrap()).unwrap();
        let old_path = verify_cached_artifact(dir.path(), &old.sha256).unwrap();
        let generic = MappedRuleSet::open(old_path, VerifyMode::FullChecksum).unwrap();
        assert!(generic.matches_process_name("agent helper.EXE"));
        assert!(!generic.matches_clash_process_name("Agent Helper.exe"));

        let source = RuleSet::new(vec![Rule::ClashProcessName("Agent Helper.exe".into())]);
        assert_eq!(decode_json(&encode_json(&source).unwrap()).unwrap(), source);
        let (set, _) = RuleSetCompiler.compile(source).unwrap();
        let bytes = encode(&set).unwrap();
        let meta = store_verified_zrs(&db, &Default::default(), &bytes).unwrap();
        assert_eq!(meta.entry_count, 1);
        let mut entry: ProxyRuleSet = serde_json::from_value(json!({
            "tag": "test", "name": "test",
            "source": {"kind":"remote", "url":"https://example.invalid/rules", "format":"clash-classical-text"},
            "strictConversion": true, "etag": "old",
            "entryCount": old.entry_count, "artifactSha256": old.sha256
        }))
        .unwrap();
        assert!(!reusable(&db, &entry));
        entry.artifact_sha256 = Some(meta.sha256.clone());
        assert!(!reusable(&db, &entry));
        let mut user: UserRuleSet = serde_json::from_value(json!({
            "tag": "test", "name": "test",
            "source": {"kind":"remote", "url":"https://example.invalid/rules", "format":"auto"},
            "entryCount": meta.entry_count, "artifactSha256": meta.sha256
        }))
        .unwrap();
        assert!(verify_user_artifact(dir.path(), &user).is_err());
        user.clash_conversion_verified = true;
        assert!(verify_user_artifact(dir.path(), &user).is_ok());
        entry.clash_conversion_verified = true;
        entry = serde_json::from_value(serde_json::to_value(&entry).unwrap()).unwrap();
        assert!(reusable(&db, &entry));
        let path = verify_profile_artifact(dir.path(), &entry).unwrap();
        let mapped = MappedRuleSet::open(path, VerifyMode::FullChecksum).unwrap();
        assert_eq!(mapped.metadata().counts.clash_process_name, 1);
        assert!(mapped.requires_clash_process_name());
        assert!(!mapped.requires_process_name());
        assert!(!mapped.matches_process_name("Agent Helper.exe"));
        assert!(mapped.matches_clash_process_name("agent helper.EXE"));
        for other in ["", "Agent", "Agent Helper.exe:worker", "org.example.agent"] {
            assert!(!mapped.matches_clash_process_name(other));
        }
    }

    #[test]
    fn process_condition_readback_preserves_kind_and_case() {
        for kind in ["clash_process_name", "process_name"] {
            let condition = json!({"type": kind, "values": ["Org.Example.App"]});
            let typed: zero_config::RuleConditionConfig =
                serde_json::from_value(condition.clone()).unwrap();
            assert_eq!(serde_json::to_value(typed).unwrap(), condition);
        }
    }

    #[test]
    fn classical_process_name_keeps_mixed_conditions_and_rejects_empty_values() {
        let yaml = "payload: ['DOMAIN,example.org', 'PROCESS-NAME,Agent Helper.exe']";
        let text = "DOMAIN,example.org\nPROCESS-NAME,Agent Helper.exe";
        let ir = convert_rule_text(yaml, "yaml", "test").unwrap();
        assert_eq!(
            ir["rules"],
            json!([
                {"type":"domain_exact", "value":"example.org"},
                {"type":"clash_process_name", "value":"Agent Helper.exe"}
            ])
        );
        assert_eq!(ir["version"], 1);
        assert_eq!(classical_text(text, "test").unwrap(), ir);
        let expected = compile_ir_to_zrs(&ir).unwrap();
        for (content, format) in [(yaml, "yaml"), (text, "clash-classical-text")] {
            assert_eq!(
                compile_remote(content.as_bytes(), format, "test").ok(),
                Some(expected.clone())
            );
        }
        assert!(classical_text("DOMAIN,example.org\nPROCESS-NAME, ", "test").is_err());
    }

    #[test]
    fn declared_empty_set_is_verified_but_missing_or_filtered_content_is_not() {
        for source in ["payload: []", "[]"] {
            let bytes = compile_remote(source.as_bytes(), "yaml", "empty").unwrap();
            assert_eq!(
                verify(&bytes, VerifyMode::FullChecksum)
                    .unwrap()
                    .entry_count(),
                0
            );
        }
        for source in [
            "",
            "  ",
            "{}",
            "payload:",
            "payload: [null]",
            "payload: [BAD]",
        ] {
            assert!(compile_remote(source.as_bytes(), "yaml", "empty").is_err());
        }
        assert!(compile_remote(b"# filtered", "clash-classical-text", "empty").is_err());
        let duplicate = br#"{"version":1,"rules":[null],"rules":[]}"#;
        for format in ["json", "auto"] {
            assert!(compile_remote(duplicate, format, "empty").is_err());
            assert!(compile_rule_payload(duplicate, format, "empty").is_err());
            assert!(compile_remote(br#"{"version":1,"rules":[]}"#, format, "empty").is_ok());
        }
        assert!(compile_remote(b"payload: [BAD]\npayload: []", "yaml", "empty").is_err());
    }

    #[test]
    fn classical_text_is_explicit_and_strict() {
        let format = "clash-classical-text";
        let text = b"# comment\r\n\r\nDOMAIN,example.com\r\n";
        assert!(compile_remote(text, format, "test").is_ok());
        assert!(compile_remote(text, "clash-classical-yaml", "test").is_err());
        assert!(matches!(
            compile_remote(b"# comment\n", format, "test"),
            Err(RuleFailure::EmptySet)
        ));
        let mixed = b"# comment\nDOMAIN,example.com\nIP-CIDR,::/0,no-resolve";
        let failure = compile_remote(mixed, format, "test").unwrap_err();
        assert_eq!(failure.diagnostic()["entry_index"], 2);
        assert_eq!(failure.diagnostic()["kind"], "unsupported_no_resolve");
    }

    #[test]
    fn classical_generic_ipv6_cidr_matches_explicit_family() {
        let generic = compile_remote(b"payload: ['IP-CIDR,2001:db8::/32']", "yaml", "test")
            .unwrap_or_else(|_| panic!("generic IPv6 prefix rejected"));
        let explicit = compile_remote(b"payload: ['IP-CIDR6,2001:db8::/32']", "yaml", "test")
            .unwrap_or_else(|_| panic!("explicit IPv6 prefix rejected"));
        assert_eq!(generic, explicit);
        assert!(compile_remote(b"payload: ['IP-CIDR,::/129']", "yaml", "test").is_err());
    }

    #[test]
    fn classical_failure_has_only_closed_categories_and_counts() {
        for (entry, kind, rule, count) in [
            (
                "IP-CIDR,::/0,no-resolve",
                "unsupported_no_resolve",
                "ip_cidr",
                2,
            ),
            (
                "PROCESS-NAME,private,src",
                "unsupported_option",
                "process_name",
                2,
            ),
            ("PRIVATE,private", "unsupported_kind", "other", 1),
            ("DOMAIN,private,private", "unsupported_option", "domain", 2),
            ("DOMAIN,private,,private", "extra_arguments", "domain", 3),
        ] {
            let text = format!("payload: ['DOMAIN,example.com', '{entry}']");
            let failure = compile_remote(text.as_bytes(), "yaml", "private").unwrap_err();
            assert!(matches!(failure.reason(), Reason::RuleConvert));
            assert_eq!(
                failure.diagnostic(),
                json!({"kind": kind, "rule_kind": rule, "entry_index": 2, "argument_count": count})
            );
        }
    }

    #[test]
    fn same_bytes_cannot_reuse_text_validation_for_zrs_or_a_new_url() {
        let raw = sample_clash_yaml();
        let mut remote = RemoteRuleSetRef {
            tag: "ads".into(),
            url: "https://example.invalid/rules".into(),
            format: "clash-classical-yaml".into(),
            update_interval_secs: None,
        };
        let zrs = compile_rule_payload(raw, &remote.format, "ads").unwrap();
        let cached = ProxyRuleSet {
            tag: remote.tag.clone(),
            name: remote.tag.clone(),
            source: ProxyRuleSetSource::Remote {
                url: remote.url.clone(),
                format: remote.format.clone(),
                update_interval_secs: None,
                user_agent: None,
            },
            read_only: true,
            etag: Some("old".into()),
            last_modified: None,
            raw_sha256: Some(sha256_hex(raw)),
            clash_conversion_verified: false,
            artifact_sha256: Some(sha256_hex(&zrs)),
            entry_count: None,
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        };
        remote.update_interval_secs = Some(3600);
        assert!(same_remote_source(&cached, &remote));
        remote.format = "zrs".into();
        assert!(!same_remote_source(&cached, &remote));
        assert!(compile_rule_payload(raw, &remote.format, "ads").is_err());
        assert!(compile_rule_payload(&zrs, &remote.format, "ads").is_ok());
        remote.format = "clash-classical-yaml".into();
        remote.url.push_str("-new");
        assert!(!same_remote_source(&cached, &remote));
    }

    #[test]
    fn sha256_content_addressing_deduplicates_across_configs() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();

        let zrs_a =
            compile_rule_payload(sample_clash_yaml(), "clash-classical-yaml", "ads").unwrap();
        let zrs_b =
            compile_rule_payload(sample_clash_yaml(), "clash-classical-yaml", "ads").unwrap();
        let manager = CapabilityManager::default();
        let meta_a = store_verified_zrs(&db, &manager, &zrs_a).unwrap();
        let meta_b = store_verified_zrs(&db, &manager, &zrs_b).unwrap();
        assert_eq!(manager.operations().len(), 1);
        assert_eq!(manager.operations()[0].capability, "file.publish");

        assert_eq!(meta_a.sha256, meta_b.sha256);
        assert!(artifact_path(dir.path(), &meta_a.sha256).exists());
        assert_eq!(db.list_rule_artifacts().unwrap().len(), 1);
    }

    #[test]
    fn cache_rejects_bad_bytes_and_denied_publication_then_repairs_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let manager = CapabilityManager::default();
        let zrs = compile_rule_payload(sample_clash_yaml(), "clash", "ads").unwrap();
        let digest = sha256_hex(&zrs);
        let target = artifact_path(dir.path(), &digest);
        let mut damaged = zrs.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert!(store_verified_zrs(&db, &manager, &damaged).is_err());
        assert!(manager.operations().is_empty());
        assert!(db.list_rule_artifacts().unwrap().is_empty());

        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, &damaged).unwrap();
        let closed = CapabilityManager::default();
        closed.shutdown();
        assert!(store_verified_zrs(&db, &closed, &zrs).is_err());
        assert_eq!(fs::read(&target).unwrap(), damaged);
        assert!(db.list_rule_artifacts().unwrap().is_empty());

        store_verified_zrs(&db, &manager, &zrs).unwrap();
        assert_eq!(verify_cached_artifact(dir.path(), &digest).unwrap(), target);
        assert_eq!(fs::read(&target).unwrap(), zrs);
        assert_eq!(db.list_rule_artifacts().unwrap()[0].sha256, digest);
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn failed_publication_cleans_staging_without_recording_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();
        let manager = CapabilityManager::default();
        let zrs = compile_rule_payload(sample_clash_yaml(), "clash", "ads").unwrap();
        let target = artifact_path(dir.path(), &sha256_hex(&zrs));
        fs::create_dir_all(&target).unwrap();
        assert!(store_verified_zrs(&db, &manager, &zrs).is_err());
        assert_eq!(manager.operations()[0].capability, "file.publish");
        assert!(target.is_dir());
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
        assert!(db.list_rule_artifacts().unwrap().is_empty());
    }

    #[test]
    fn gc_preserves_artifacts_still_referenced_by_other_configs() {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDatabase::open_in(dir.path()).unwrap();

        let zrs =
            compile_rule_payload(sample_clash_yaml(), "clash-classical-yaml", "shared").unwrap();
        let meta = store_verified_zrs(&db, &Default::default(), &zrs).unwrap();

        let remaining_config = ProxyConfig {
            preserve_rules: None,
            id: "cfg-b".into(),
            name: "B".into(),
            position: 0,
            content: None,
            subscription: None,
            selections: Default::default(),
            rule_sets: vec![ProxyRuleSet {
                tag: "shared".into(),
                name: "shared".into(),
                source: ProxyRuleSetSource::Remote {
                    url: "https://example.invalid/rules.yaml".into(),
                    format: "clash-classical-yaml".into(),
                    update_interval_secs: None,
                    user_agent: None,
                },
                read_only: true,
                etag: None,
                last_modified: None,
                raw_sha256: None,
                clash_conversion_verified: false,
                artifact_sha256: Some(meta.sha256.clone()),
                entry_count: Some(meta.entry_count),
                last_checked_at_unix_ms: None,
                last_updated_at_unix_ms: None,
                last_error: None,
            }],
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };

        // GC with cfg-b still referencing the artifact must NOT remove it.
        let removed = gc_unreferenced_artifacts(&db, &[remaining_config], &[], &[]).unwrap();
        assert_eq!(removed, 0);
        assert!(verify_cached_artifact(dir.path(), &meta.sha256).is_ok());

        // GC with a client user_rule_set referencing the artifact must NOT remove it.
        let user_rs = UserRuleSet {
            tag: "corp".into(),
            name: "Corp".into(),
            source: crate::models::rule_set::UserRuleSetSource::Local {
                rules_text: "example.com".into(),
            },
            etag: None,
            last_modified: None,
            raw_sha256: None,
            clash_conversion_verified: false,
            artifact_sha256: Some(meta.sha256.clone()),
            entry_count: Some(meta.entry_count),
            last_checked_at_unix_ms: None,
            last_updated_at_unix_ms: None,
            last_error: None,
        };
        let removed = gc_unreferenced_artifacts(&db, &[], &[user_rs], &[]).unwrap();
        assert_eq!(removed, 0);
        assert!(verify_cached_artifact(dir.path(), &meta.sha256).is_ok());

        // GC with no references removes the file and DB record.
        let removed = gc_unreferenced_artifacts(&db, &[], &[], &[]).unwrap();
        assert_eq!(removed, 1);
        assert!(!artifact_path(dir.path(), &meta.sha256).exists());
    }
}
