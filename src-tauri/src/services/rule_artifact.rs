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

mod mrs;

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

use crate::models::proxy_config::{
    ClassicalKind, EntryFailure, RuleFailure, SubscriptionDiagnostic,
};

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
            "SRC-IP-ASN" => K::SrcIpAsn,
            "IP-SUFFIX" => K::IpSuffix,
            "SRC-IP-SUFFIX" => K::SrcIpSuffix,
            "GEOIP" => K::Geoip,
            "SRC-GEOIP" => K::SrcGeoip,
            "GEOSITE" => K::Geosite,
            "SRC-IP-CIDR" | "SRC-IP-CIDR6" => K::SrcIpCidr,
            "DST-PORT" => K::DstPort,
            "SRC-PORT" => K::SrcPort,
            "IN-PORT" => K::InPort,
            "DSCP" => K::Dscp,
            "NETWORK" => K::Network,
            "UID" => K::Uid,
            "IN-TYPE" => K::InType,
            "IN-USER" => K::InUser,
            "IN-NAME" => K::InName,
            "REMATCH-NAME" => K::RematchName,
            "PROCESS-NAME-REGEX" => K::ProcessNameRegex,
            "PROCESS-PATH-REGEX" => K::ProcessPathRegex,
            "PROCESS-NAME-WILDCARD" => K::ProcessNameWildcard,
            "PROCESS-PATH-WILDCARD" => K::ProcessPathWildcard,
            "USER-AGENT" => K::UserAgent,
            "URL-REGEX" => K::UrlRegex,
            "SCRIPT" => K::Script,
            "SUB-RULE" => K::SubRule,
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
    let (path, meta) = verified_cache(data_dir, sha)?;
    if let ProxyRuleSetSource::Remote { format, .. } = &entry.source {
        if let Some(kind) = mrs::Kind::from_format(format) {
            if !kind.accepts(meta.counts) || entry.entry_count != Some(meta.entry_count()) {
                return Err(AppError::invalid_argument("规则集需要重新同步"));
            }
        }
    }
    Ok(path)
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
    verified_cache(data_dir, sha256).map(|(path, _)| path)
}

fn verified_cache(data_dir: &Path, sha256: &str) -> AppResult<(PathBuf, RuleSetMetadata)> {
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
    let metadata = verify(&bytes, VerifyMode::FullChecksum).map_err(|error| {
        AppError::internal(format!(
            "rule artifact '{sha256}' failed ZRS checksum verification: {error}"
        ))
    })?;
    Ok((path, metadata))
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
    if mrs::Kind::from_format(&fmt).is_some() {
        return compile_remote(raw_bytes, &fmt, display_name).map_err(RuleFailure::error);
    }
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
    compile_source(source)
}

fn compile_source(source: zero_rule::RuleSet) -> Result<Vec<u8>, RuleFailure> {
    let (compiled, _) = RuleSetCompiler
        .compile(source)
        .map_err(|_| RuleFailure::Compile)?;
    let bytes = encode(&compiled).map_err(|_| RuleFailure::Encode)?;
    verify(&bytes, VerifyMode::FullChecksum).map_err(|_| RuleFailure::Checksum)?;
    Ok(bytes)
}

pub fn convert_rule_text(content: &str, format: &str, display_name: &str) -> AppResult<Value> {
    let fmt = format.trim().to_ascii_lowercase();
    if let Some((behavior, provider_format)) = parse_clash_provider_format(&fmt) {
        return convert_clash_provider(content.as_bytes(), behavior, provider_format, display_name)
            .map_err(|_| AppError::invalid_argument("规则集转换失败"));
    }
    match fmt.as_str() {
        "zero-rule-ir-v1" | "json" => raw_ir(content.as_bytes(), display_name),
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClashProviderBehavior {
    Auto,
    Domain,
    IpCidr,
    Classical,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClashProviderFormat {
    Auto,
    Yaml,
    Text,
    DomainSet,
}

fn parse_clash_provider_format(
    format: &str,
) -> Option<(ClashProviderBehavior, ClashProviderFormat)> {
    use ClashProviderBehavior as B;
    use ClashProviderFormat as F;
    Some(match format {
        "clash-classical-yaml" | "clash" | "yaml" => (B::Classical, F::Yaml),
        "clash-classical-text" => (B::Classical, F::Text),
        "clash-classical-auto" => (B::Classical, F::Auto),
        "clash-domain-yaml" => (B::Domain, F::Yaml),
        "clash-domain-text" => (B::Domain, F::Text),
        "clash-domain-domain-set" => (B::Domain, F::DomainSet),
        "clash-domain-auto" => (B::Domain, F::Auto),
        "clash-ipcidr-yaml" => (B::IpCidr, F::Yaml),
        "clash-ipcidr-text" => (B::IpCidr, F::Text),
        "clash-ipcidr-auto" => (B::IpCidr, F::Auto),
        "clash-auto-yaml" => (B::Auto, F::Yaml),
        "clash-auto-text" => (B::Auto, F::Text),
        "clash-auto-auto" => (B::Auto, F::Auto),
        _ => return None,
    })
}

fn classical(content: &str, display_name: &str) -> Result<Value, RuleFailure> {
    convert_clash_provider(
        content.as_bytes(),
        ClashProviderBehavior::Classical,
        ClashProviderFormat::Yaml,
        display_name,
    )
}

fn classical_text(content: &str, name: &str) -> Result<Value, RuleFailure> {
    convert_clash_provider(
        content.as_bytes(),
        ClashProviderBehavior::Classical,
        ClashProviderFormat::Text,
        name,
    )
}

fn provider_mrs_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x28, 0xB5, 0x2F, 0xFD])
        || (bytes.len() >= 4
            && (0x50..=0x5F).contains(&bytes[0])
            && bytes[1] == 0x2A
            && bytes[2] == 0x4D
            && bytes[3] == 0x18)
}

fn provider_yaml_head(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.strip_prefix('\u{feff}').unwrap_or(line);
        let trimmed = line.trim_start();
        if !matches!(
            trimmed.chars().next(),
            Some('p' | 'r' | '"' | '\'' | '\u{feff}')
        ) {
            return false;
        }
        let trimmed = trimmed.trim();
        let Some((key, after)) = trimmed.split_once(':') else {
            return false;
        };
        let key = key.trim().trim_matches(['"', '\'']);
        if key != "payload" && key != "rules" {
            return false;
        }
        let after = after.trim();
        after.is_empty() || after.starts_with('#')
    })
}

fn detect_provider_format(text: &str) -> Result<ClashProviderFormat, RuleFailure> {
    if provider_yaml_head(text) {
        return Ok(ClashProviderFormat::Yaml);
    }
    let first = text
        .lines()
        .map(|line| line.strip_prefix('\u{feff}').unwrap_or(line).trim())
        .find(|line| {
            !line.is_empty()
                && !line.starts_with('#')
                && !line.starts_with("//")
                && !line.starts_with("---")
        });
    let Some(first) = first else {
        return Ok(ClashProviderFormat::Text);
    };
    if first.starts_with('<') {
        return Err(RuleFailure::UnsupportedFormat);
    }
    let looks_mapping = first.starts_with('{')
        || first.contains(": ")
        || (first.ends_with(':') && !first.contains("::"));
    if !looks_mapping {
        return Ok(ClashProviderFormat::Text);
    }
    let yaml: serde_yaml::Value = serde_yaml::from_str(text).map_err(|_| RuleFailure::Yaml)?;
    if yaml.as_mapping().is_some() {
        if yaml.get("payload").is_some() || yaml.get("rules").is_some() {
            Ok(ClashProviderFormat::Yaml)
        } else {
            Err(RuleFailure::Shape)
        }
    } else {
        Ok(ClashProviderFormat::Text)
    }
}

fn resolve_provider_content(
    body: &[u8],
    format: ClashProviderFormat,
) -> Result<(ClashProviderFormat, String), RuleFailure> {
    if format == ClashProviderFormat::Auto {
        if provider_mrs_magic(body) {
            return Err(RuleFailure::UnsupportedFormat);
        }
        let text = std::str::from_utf8(body).map_err(|_| RuleFailure::Utf8)?;
        let detected = detect_provider_format(text)?;
        return Ok((detected, text.to_owned()));
    }
    let text = std::str::from_utf8(body).map_err(|_| RuleFailure::Utf8)?;
    Ok((format, text.to_owned()))
}

fn provider_yaml_entries(content: &str) -> Result<Vec<Option<String>>, RuleFailure> {
    // serde_yaml's mapping visitor rejects duplicate keys before projection.
    let yaml: serde_yaml::Value = serde_yaml::from_str(content).map_err(|_| RuleFailure::Yaml)?;
    if yaml.get("payload").is_some() && yaml.get("rules").is_some() {
        return Err(RuleFailure::Shape);
    }
    let payload = yaml
        .get("payload")
        .or_else(|| yaml.get("rules"))
        .unwrap_or(&yaml)
        .as_sequence()
        .ok_or(RuleFailure::Shape)?;
    Ok(payload
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect())
}

fn provider_text_entries(content: &str, domain_set: bool) -> Vec<Option<String>> {
    content
        .split('\n')
        .map(|line| line.strip_prefix('\u{feff}').unwrap_or(line).trim())
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("//"))
        .map(|line| {
            if domain_set {
                match line.strip_prefix('.') {
                    Some(rest) => Some(format!("+.{rest}")),
                    None => Some(line.to_owned()),
                }
            } else {
                Some(line.to_owned())
            }
        })
        .collect()
}

fn parse_provider_cidr(raw: &str) -> Option<&str> {
    if raw.is_empty() || raw.trim() != raw {
        return None;
    }
    let (addr, bits) = raw.split_once('/')?;
    if bits.is_empty() || bits.contains('/') || !bits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if bits.len() > 1 && bits.starts_with('0') {
        return None;
    }
    let prefix: u32 = bits.parse().ok()?;
    let ip: std::net::IpAddr = addr.parse().ok()?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    (prefix <= max).then_some(raw)
}

fn provider_entry_failure(
    kind: EntryFailure,
    rule: ClassicalKind,
    index: usize,
    arguments: usize,
) -> RuleFailure {
    RuleFailure::Classical {
        kind,
        rule,
        index,
        arguments,
    }
}

fn provider_domain_rule(raw: &str, index: usize) -> Result<Value, RuleFailure> {
    let fail = |kind| provider_entry_failure(kind, ClassicalKind::Domain, index, 0);
    if raw.is_empty() || raw.trim() != raw || raw.ends_with('.') {
        return Err(fail(EntryFailure::InvalidValue));
    }
    if raw.contains('*') {
        return Err(fail(EntryFailure::UnsupportedPattern));
    }
    let (rule_type, value) = if let Some(rest) = raw.strip_prefix("+.") {
        if rest.is_empty() || rest.starts_with('.') || rest.ends_with('.') {
            return Err(fail(EntryFailure::InvalidValue));
        }
        if rest.contains(['+', '*']) {
            return Err(fail(EntryFailure::UnsupportedPattern));
        }
        ("domain_suffix", rest)
    } else if raw.starts_with('.') {
        return Err(fail(EntryFailure::UnsupportedPattern));
    } else if raw.contains('+') {
        return Err(fail(EntryFailure::UnsupportedPattern));
    } else {
        ("domain_exact", raw)
    };
    if value.is_empty()
        || value.starts_with('.')
        || value.ends_with('.')
        || value.split('.').any(str::is_empty)
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, ',' | '/' | '\\' | ':'))
    {
        return Err(fail(EntryFailure::InvalidValue));
    }
    Ok(json!({ "type": rule_type, "value": value }))
}

fn provider_ip_rule(raw: &str, index: usize) -> Result<Value, RuleFailure> {
    let value = parse_provider_cidr(raw).ok_or_else(|| {
        provider_entry_failure(EntryFailure::InvalidValue, ClassicalKind::IpCidr, index, 0)
    })?;
    let rule_type = if value.contains(':') {
        "ipv6_cidr"
    } else {
        "ipv4_cidr"
    };
    Ok(json!({ "type": rule_type, "value": value }))
}

fn provider_bare_ip(raw: &str) -> Option<String> {
    if let Some(cidr) = parse_provider_cidr(raw) {
        return Some(cidr.to_owned());
    }
    raw.parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| format!("{ip}/{}", if ip.is_ipv4() { 32 } else { 128 }))
}

fn provider_domain_entries(entries: &[Option<String>]) -> Result<Vec<Value>, RuleFailure> {
    let mut rules = Vec::with_capacity(entries.len());
    for (offset, entry) in entries.iter().enumerate() {
        let index = offset + 1;
        let raw = entry.as_deref().ok_or_else(|| {
            provider_entry_failure(EntryFailure::NonString, ClassicalKind::NonString, index, 0)
        })?;
        rules.push(provider_domain_rule(raw, index)?);
    }
    Ok(rules)
}

fn provider_ip_entries(entries: &[Option<String>]) -> Result<Vec<Value>, RuleFailure> {
    let mut rules = Vec::with_capacity(entries.len());
    for (offset, entry) in entries.iter().enumerate() {
        let index = offset + 1;
        let raw = entry.as_deref().ok_or_else(|| {
            provider_entry_failure(EntryFailure::NonString, ClassicalKind::NonString, index, 0)
        })?;
        rules.push(provider_ip_rule(raw, index)?);
    }
    Ok(rules)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NarrowProviderBehavior {
    Domain,
    IpCidr,
}

fn narrow_provider_rule(raw: &str) -> Option<(NarrowProviderBehavior, String)> {
    let (kind, value) = raw.split_once(',')?;
    if value.contains(',') {
        return None;
    }
    let (kind, value) = (kind.trim(), value.trim());
    let is = |name: &str| kind.eq_ignore_ascii_case(name);
    if (is("DOMAIN") || is("DOMAIN-SUFFIX"))
        && !value.is_empty()
        && !value.starts_with('.')
        && !value.contains(['+', '*', '/'])
    {
        Some((
            NarrowProviderBehavior::Domain,
            if is("DOMAIN-SUFFIX") {
                format!("+.{value}")
            } else {
                value.to_owned()
            },
        ))
    } else if (is("IP-CIDR") || is("IP-CIDR6")) && parse_provider_cidr(value).is_some() {
        Some((NarrowProviderBehavior::IpCidr, value.to_owned()))
    } else {
        None
    }
}

fn provider_inferred_rules(entries: &[Option<String>]) -> Result<Vec<Value>, RuleFailure> {
    let mut all_bare = true;
    for (offset, entry) in entries.iter().enumerate() {
        let index = offset + 1;
        let raw = entry.as_deref().ok_or_else(|| {
            provider_entry_failure(EntryFailure::NonString, ClassicalKind::NonString, index, 0)
        })?;
        if raw.contains(',') {
            all_bare = false;
            break;
        }
    }
    if all_bare {
        let mut rules = Vec::with_capacity(entries.len());
        for (offset, entry) in entries.iter().enumerate() {
            let index = offset + 1;
            let raw = entry.as_deref().ok_or_else(|| {
                provider_entry_failure(EntryFailure::NonString, ClassicalKind::NonString, index, 0)
            })?;
            if let Some(cidr) = provider_bare_ip(raw) {
                rules.push(provider_ip_rule(&cidr, index)?);
            } else {
                rules.push(provider_domain_rule(raw, index)?);
            }
        }
        return Ok(rules);
    }
    let mut narrow_behavior = None;
    let mut narrowed = Vec::with_capacity(entries.len());
    let mut all_narrow = true;
    for (offset, entry) in entries.iter().enumerate() {
        let index = offset + 1;
        let raw = entry.as_deref().ok_or_else(|| {
            provider_entry_failure(EntryFailure::NonString, ClassicalKind::NonString, index, 0)
        })?;
        let Some((behavior, value)) = narrow_provider_rule(raw) else {
            all_narrow = false;
            break;
        };
        if narrow_behavior.is_some_and(|old| old != behavior) {
            all_narrow = false;
            break;
        }
        narrow_behavior = Some(behavior);
        narrowed.push(value);
    }
    if all_narrow {
        let entries = narrowed.into_iter().map(Some).collect::<Vec<_>>();
        return match narrow_behavior {
            Some(NarrowProviderBehavior::Domain) => provider_domain_entries(&entries),
            Some(NarrowProviderBehavior::IpCidr) => provider_ip_entries(&entries),
            None => Err(RuleFailure::EmptySet),
        };
    }
    classical_rule_values(entries.iter().map(|entry| entry.as_deref()))
}

fn convert_clash_provider(
    body: &[u8],
    behavior: ClashProviderBehavior,
    format: ClashProviderFormat,
    display_name: &str,
) -> Result<Value, RuleFailure> {
    let (resolved_format, text) = resolve_provider_content(body, format)?;
    let entries = match resolved_format {
        ClashProviderFormat::Yaml => provider_yaml_entries(&text)?,
        ClashProviderFormat::Text => provider_text_entries(&text, false),
        ClashProviderFormat::DomainSet => provider_text_entries(&text, true),
        ClashProviderFormat::Auto => return Err(RuleFailure::UnsupportedFormat),
    };
    if entries.is_empty() {
        if resolved_format == ClashProviderFormat::Yaml {
            return canonical_ir(json!({"version":1,"rules":[]}), display_name)
                .map_err(|_| RuleFailure::Ir);
        }
        return Err(RuleFailure::EmptySet);
    }
    let rules = match behavior {
        ClashProviderBehavior::Classical => {
            return classical_entries(entries.iter().map(|entry| entry.as_deref()), display_name);
        }
        ClashProviderBehavior::Domain => provider_domain_entries(&entries)?,
        ClashProviderBehavior::IpCidr => provider_ip_entries(&entries)?,
        ClashProviderBehavior::Auto => provider_inferred_rules(&entries)?,
    };
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
    .map_err(|_| RuleFailure::Ir)
}

fn classical_entries<'a>(
    entries: impl Iterator<Item = Option<&'a str>>,
    display_name: &str,
) -> Result<Value, RuleFailure> {
    let rules = classical_rule_values(entries)?;
    if rules.is_empty() {
        return Err(RuleFailure::EmptySet);
    }
    canonical_ir(
        json!({ "version": 1, "name": display_name, "rules": rules }),
        display_name,
    )
    .map_err(|_| RuleFailure::Ir)
}

fn classical_rule_values<'a>(
    entries: impl Iterator<Item = Option<&'a str>>,
) -> Result<Vec<Value>, RuleFailure> {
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
            K::IpCidr | K::IpCidr6 => {
                let cidr = parse_provider_cidr(value)
                    .ok_or_else(|| failure(EntryFailure::InvalidValue))?;
                if cidr.contains(':') {
                    "ipv6_cidr"
                } else {
                    "ipv4_cidr"
                }
            }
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
    Ok(rules)
}

fn compile_remote(body: &[u8], format: &str, name: &str) -> Result<Vec<u8>, RuleFailure> {
    let fmt = format.trim().to_ascii_lowercase();
    if let Some(kind) = mrs::Kind::from_format(&fmt) {
        return compile_source(mrs::decode(body, kind)?.with_display_name(name));
    }
    if fmt == "zrs" {
        verify(body, VerifyMode::FullChecksum).map_err(|_| RuleFailure::Checksum)?;
        return Ok(body.to_vec());
    }
    if let Some((behavior, provider_format)) = parse_clash_provider_format(&fmt) {
        let ir = convert_clash_provider(body, behavior, provider_format, name)?;
        return compile_classified(&ir);
    }
    let text = std::str::from_utf8(body).map_err(|_| RuleFailure::Utf8)?;
    let ir = match fmt.as_str() {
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
    let limit = if mrs::Kind::from_format(&format).is_some() {
        mrs::MAX_DOWNLOAD
    } else {
        MAX_RULE_INPUT_BYTES
    };
    let response = tokio::task::spawn_blocking(move || {
        let lease =
            znet_client_capabilities::subscription::web_read(&capabilities, "builtin.rules", limit)
                .map_err(|_| RuleFailure::Lease)?;
        use znet_client_capabilities::network;
        let response = if let Some(route) = route {
            network::get_conditional_in_batch_with_route_resolver_headers_and_policy(
                &lease,
                &url,
                &ua,
                limit,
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
                limit,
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

    fn provider_zrs_matches(bytes: &[u8], domain: Option<&str>, ip: Option<&str>) -> bool {
        use zero_rule::RuleMatcher;
        let set =
            zero_rule::zrs::VerifiedRuleSet::from_bytes(bytes, VerifyMode::FullChecksum).unwrap();
        let ip = ip.map(|value| value.parse::<std::net::IpAddr>().unwrap());
        set.matches(&zero_rule::PreparedRuleQuery::new(domain, ip).unwrap())
    }

    #[test]
    fn clash_provider_domain_and_ipcidr_behaviors_convert_losslessly() {
        let domain_yaml = compile_remote(
            b"payload:\n  - example.com\n  - +.example.org\n",
            "clash-domain-yaml",
            "d",
        )
        .unwrap();
        assert!(provider_zrs_matches(
            &domain_yaml,
            Some("example.com"),
            None
        ));
        assert!(!provider_zrs_matches(
            &domain_yaml,
            Some("www.example.com"),
            None
        ));
        assert!(provider_zrs_matches(
            &domain_yaml,
            Some("example.org"),
            None
        ));
        assert!(provider_zrs_matches(
            &domain_yaml,
            Some("sub.example.org"),
            None
        ));

        let domain_text = compile_remote(
            b"// comment\n# comment\nexample.com\n+.example.org\n",
            "clash-domain-text",
            "d",
        )
        .unwrap();
        assert!(provider_zrs_matches(
            &domain_text,
            Some("example.com"),
            None
        ));
        assert!(provider_zrs_matches(
            &domain_text,
            Some("sub.example.org"),
            None
        ));

        let domain_set = compile_remote(
            b".example.org\nexample.com\n",
            "clash-domain-domain-set",
            "d",
        )
        .unwrap();
        assert!(provider_zrs_matches(&domain_set, Some("example.org"), None));
        assert!(provider_zrs_matches(
            &domain_set,
            Some("sub.example.org"),
            None
        ));
        assert!(provider_zrs_matches(&domain_set, Some("example.com"), None));
        assert!(!provider_zrs_matches(
            &domain_set,
            Some("sub.example.com"),
            None
        ));

        let domain_auto_text = compile_remote(b"example.com\n", "clash-domain-auto", "d").unwrap();
        assert!(provider_zrs_matches(
            &domain_auto_text,
            Some("example.com"),
            None
        ));
        let domain_auto_yaml =
            compile_remote(b"payload:\n  - +.example.org\n", "clash-domain-auto", "d").unwrap();
        assert!(provider_zrs_matches(
            &domain_auto_yaml,
            Some("sub.example.org"),
            None
        ));

        let ipcidr_yaml = compile_remote(
            b"payload: ['10.0.0.0/8', '2001:db8::/32']",
            "clash-ipcidr-yaml",
            "i",
        )
        .unwrap();
        assert!(provider_zrs_matches(&ipcidr_yaml, None, Some("10.1.2.3")));
        assert!(!provider_zrs_matches(&ipcidr_yaml, None, Some("11.0.0.1")));
        assert!(provider_zrs_matches(
            &ipcidr_yaml,
            None,
            Some("2001:db8::1")
        ));
        assert!(!provider_zrs_matches(
            &ipcidr_yaml,
            None,
            Some("2001:db9::1")
        ));

        for format in ["clash-ipcidr-text", "clash-ipcidr-auto"] {
            let bytes = compile_remote(b"10.0.0.0/8\n", format, "i").unwrap();
            assert!(provider_zrs_matches(&bytes, None, Some("10.1.2.3")));
        }
        let ipcidr_auto_yaml =
            compile_remote(b"payload: ['10.0.0.0/8']", "clash-ipcidr-auto", "i").unwrap();
        assert!(provider_zrs_matches(
            &ipcidr_auto_yaml,
            None,
            Some("10.1.2.3")
        ));

        let mixed = compile_remote(b"example.com\n10.0.0.0/8\n", "clash-auto-auto", "a").unwrap();
        assert!(provider_zrs_matches(&mixed, Some("example.com"), None));
        assert!(provider_zrs_matches(&mixed, None, Some("10.1.2.3")));
        assert!(!provider_zrs_matches(&mixed, Some("www.example.com"), None));

        let auto_text_rules = compile_remote(
            b"DOMAIN,example.com\nIP-CIDR,10.0.0.0/8\n",
            "clash-auto-text",
            "a",
        )
        .unwrap();
        assert!(provider_zrs_matches(
            &auto_text_rules,
            Some("example.com"),
            None
        ));
        assert!(provider_zrs_matches(
            &auto_text_rules,
            None,
            Some("10.1.2.3")
        ));

        let auto_yaml_rules = compile_remote(
            b"payload: ['DOMAIN,example.com', 'IP-CIDR,10.0.0.0/8']",
            "clash-auto-yaml",
            "a",
        )
        .unwrap();
        assert!(provider_zrs_matches(
            &auto_yaml_rules,
            Some("example.com"),
            None
        ));
        assert!(provider_zrs_matches(
            &auto_yaml_rules,
            None,
            Some("10.1.2.3")
        ));

        let bare_ip = compile_remote(b"192.0.2.1\n", "clash-auto-text", "a").unwrap();
        assert!(provider_zrs_matches(&bare_ip, None, Some("192.0.2.1")));
        assert!(!provider_zrs_matches(&bare_ip, None, Some("192.0.2.2")));
    }

    #[test]
    fn clash_provider_rejects_unsupported_patterns_and_values_closed() {
        for (body, format, kind, rule, index) in [
            (
                b"payload: ['.example.com']".as_slice(),
                "clash-domain-yaml",
                "unsupported_pattern",
                "domain",
                1,
            ),
            (
                b"payload: ['*.example.com']".as_slice(),
                "clash-domain-yaml",
                "unsupported_pattern",
                "domain",
                1,
            ),
            (
                b"payload: ['10.0.0.0']".as_slice(),
                "clash-ipcidr-yaml",
                "invalid_value",
                "ip_cidr",
                1,
            ),
            (
                b"payload: ['10.0.0.0/08']".as_slice(),
                "clash-ipcidr-yaml",
                "invalid_value",
                "ip_cidr",
                1,
            ),
            (
                b"payload: [null]".as_slice(),
                "clash-domain-yaml",
                "non_string",
                "non_string",
                1,
            ),
            (
                b"DOMAIN,example.com\nIP-CIDR,10.0.0.0/8,no-resolve\n".as_slice(),
                "clash-auto-text",
                "unsupported_no_resolve",
                "ip_cidr",
                2,
            ),
        ] {
            let failure = compile_remote(body, format, "private-marker").unwrap_err();
            let diagnostic = failure.diagnostic();
            assert_eq!(diagnostic["kind"], kind, "{format}");
            assert_eq!(diagnostic["rule_kind"], rule, "{format}");
            assert_eq!(diagnostic["entry_index"], index, "{format}");
            assert!(!diagnostic.to_string().contains("private-marker"));
        }
        let failure = compile_remote(
            b"payload: ['.private-marker']",
            "clash-domain-yaml",
            "private-marker",
        )
        .unwrap_err();
        assert_eq!(failure.diagnostic()["kind"], "unsupported_pattern");
        assert!(!failure.diagnostic().to_string().contains("private-marker"));
        assert!(matches!(
            compile_remote(
                &[0x28, 0xB5, 0x2F, 0xFD, 0, 0, 0, 0],
                "clash-auto-auto",
                "m"
            ),
            Err(RuleFailure::UnsupportedFormat)
        ));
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
