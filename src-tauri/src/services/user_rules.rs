//! Client-owned rule sets (`AppConfig.user_rule_sets`) and client-owned custom
//! route rules (`AppConfig.user_route_rules`).
//!
//! Architecture boundaries:
//! - Both live in singleton `AppConfig` and survive profile switches and
//!   subscription refreshes.
//! - Local client rule sets are user-authored text compiled into verified
//!   content-addressed `.zrs` binaries under `<data_dir>/rule-artifacts/`.
//! - Remote client rule sets are read-only matching payloads fetched via ETag /
//!   Last-Modified and stored under `<data_dir>/rule-artifacts/`.
//! - Client custom route rules are prepended ahead of the active
//!   `ProxyConfig`'s rules during pure runtime composition without mutating
//!   any persisted `ProxyConfig` or introducing legacy `profileEdits` overlays.
//! - Rules targeting an outbound/group absent from the active profile (or an
//!   unavailable rule set) are skipped cleanly with an explicit status reason
//!   and are NEVER rewritten to `direct`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::sync::Arc;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zero_config::RouteActionConfig;
use znet_client_capabilities::network::Validators;
use znet_client_core::capability::Manager as CapabilityManager;

use crate::configuration::{compose, route_editor, targets};
use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::proxy_config::ProxyConfig;
use crate::models::route_editor::{
    RouteRuleRow, SaveUserRoutesInput, SaveUserRoutesOutcome, UserRoutePlacement,
    UserRouteRuleStatus, UserRouteRulesSnapshot,
};
use crate::models::rule_set::{
    SaveUserRuleSetInput, UserRuleSet, UserRuleSetLibrary, UserRuleSetSource,
};
use crate::services::app_database::AppDatabase;
use crate::services::common::now_unix_ms;
use crate::services::{app_config as app_config_service, builtin_rules, rule_artifact};
use crate::state::app_state::AppState;

const MAX_USER_RULE_SETS: usize = 128;
const MAX_USER_ROUTE_RULES: usize = 2000;
const MAX_LOCAL_RULE_TEXT_BYTES: usize = 4 * 1024 * 1024;
const MAX_REMOTE_RULE_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = concat!("ZNet-Sink/", env!("CARGO_PKG_VERSION"));

pub fn rule_sets_revision(rule_sets: &[UserRuleSet]) -> String {
    let bytes = serde_json::to_vec(rule_sets).unwrap_or_default();
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn user_routes_revision(rules: &[RouteRuleRow]) -> String {
    let bytes = serde_json::to_vec(rules).unwrap_or_default();
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn list_rule_sets(state: &AppState) -> AppResult<UserRuleSetLibrary> {
    let app = state.get_app_config()?;
    Ok(UserRuleSetLibrary {
        revision: rule_sets_revision(&app.user_rule_sets),
        rule_sets: app.user_rule_sets,
    })
}

/// Parse user-authored local rule-set text into canonical Zero Rule IR JSON.
///
/// Supported line formats (blank lines and `#`/`//`/`;` comments are ignored):
/// - Clash-style explicit lines:
///   `DOMAIN,example.com`
///   `DOMAIN-SUFFIX,starmerx.com`
///   `DOMAIN-KEYWORD,internal`
///   `IP-CIDR,192.168.1.0/24` (optional trailing `,no-resolve` allowed)
///   `IP-CIDR6,fd00::/8`
/// - Shorthand bare lines:
///   `starmerx.com` / `.starmerx.com` / `+.starmerx.com` -> `domain_suffix`
///   `=exact.starmerx.com` -> `domain_exact`
///   `*keyword` -> `domain_keyword`
///   `192.168.1.0/24` / `192.168.1.180` -> `ipv4_cidr`
///   `fd00::/8` / `fd00::1` -> `ipv6_cidr`
pub fn parse_local_rules_text(rules_text: &str, display_name: &str) -> AppResult<Value> {
    if rules_text.len() > MAX_LOCAL_RULE_TEXT_BYTES {
        return Err(AppError::invalid_argument("本地规则集文本不能超过 4 MiB"));
    }

    let mut rules = Vec::new();
    for (idx, raw_line) in rules_text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("//")
            || trimmed.starts_with(';')
        {
            continue;
        }
        // Strip leading YAML bullet `- ` if the user pasted Clash payload lines.
        let line = trimmed
            .strip_prefix("- ")
            .map(str::trim)
            .unwrap_or(trimmed)
            .trim_matches(['"', '\'']);
        if line.is_empty() {
            return Err(AppError::invalid_argument(format!(
                "第 {line_no} 行缺少规则"
            )));
        }

        let (rule_type, value) = if let Some((kind_raw, rest)) = line.split_once(',') {
            let kind = kind_raw.trim().to_ascii_uppercase();
            if rest.contains(',') {
                return Err(AppError::invalid_argument(format!(
                    "第 {line_no} 行包含无法保留的附加条件"
                )));
            }
            let val = rest.trim();
            if val.is_empty() {
                return Err(AppError::invalid_argument(format!(
                    "第 {line_no} 行缺少匹配值：{line}"
                )));
            }
            match kind.as_str() {
                "DOMAIN" | "DOMAIN-EXACT" => ("domain_exact", normalize_domain(val, line_no)?),
                "DOMAIN-SUFFIX" => ("domain_suffix", normalize_domain(val, line_no)?),
                "DOMAIN-KEYWORD" => ("domain_keyword", normalize_keyword(val, line_no)?),
                "IP-CIDR" => normalize_ip_or_cidr(val, line_no, false)?,
                "IP-CIDR6" => normalize_ip_or_cidr(val, line_no, true)?,
                other => {
                    return Err(AppError::invalid_argument(format!(
                        "第 {line_no} 行不支持的规则类型「{other}」，仅支持 DOMAIN、DOMAIN-SUFFIX、DOMAIN-KEYWORD、IP-CIDR、IP-CIDR6 或简写域名/IP"
                    )));
                }
            }
        } else if let Some(exact) = line.strip_prefix('=') {
            ("domain_exact", normalize_domain(exact, line_no)?)
        } else if let Some(kw) = line.strip_prefix('*') {
            if let Some(suffix) = kw.strip_prefix('.') {
                ("domain_suffix", normalize_domain(suffix, line_no)?)
            } else {
                ("domain_keyword", normalize_keyword(kw, line_no)?)
            }
        } else if let Ok(pair) = try_parse_ip_or_cidr(line) {
            pair
        } else {
            let stripped = line
                .strip_prefix("+.")
                .or_else(|| line.strip_prefix('.'))
                .unwrap_or(line);
            ("domain_suffix", normalize_domain(stripped, line_no)?)
        };

        rules.push(json!({ "type": rule_type, "value": value }));
    }

    if rules.is_empty() {
        return Err(AppError::invalid_argument(
            "本地规则集至少需要 1 条有效规则（支持域名、IP/CIDR 或 Clash 格式）",
        ));
    }

    let ir = json!({
        "version": 1,
        "name": display_name,
        "rules": rules,
    });
    let ir_text = serde_json::to_string(&ir)
        .map_err(|e| AppError::internal(format!("规则集序列化失败：{e}")))?;
    rule_artifact::convert_rule_text(&ir_text, "zero-rule-ir-v1", display_name)
}

fn normalize_domain(raw: &str, line_no: usize) -> AppResult<String> {
    let trimmed = raw
        .trim()
        .strip_prefix("+.")
        .or_else(|| raw.trim().strip_prefix("*."))
        .unwrap_or(raw.trim())
        .trim_matches('.')
        .to_ascii_lowercase();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 253
        && trimmed.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
    if !valid {
        return Err(AppError::invalid_argument(format!(
            "第 {line_no} 行域名格式无效：{raw}"
        )));
    }
    Ok(trimmed)
}

fn normalize_keyword(raw: &str, line_no: usize) -> AppResult<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 253 || trimmed.chars().any(char::is_whitespace) {
        return Err(AppError::invalid_argument(format!(
            "第 {line_no} 行域名关键词无效：{raw}"
        )));
    }
    Ok(trimmed)
}

fn try_parse_ip_or_cidr(raw: &str) -> Result<(&'static str, String), ()> {
    let trimmed = raw.trim();
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
        let ip = ip_part.parse::<IpAddr>().map_err(|_| ())?;
        let prefix = prefix_part.parse::<u8>().map_err(|_| ())?;
        match ip {
            IpAddr::V4(v4) if prefix <= 32 => Ok(("ipv4_cidr", format!("{v4}/{prefix}"))),
            IpAddr::V6(v6) if prefix <= 128 => Ok(("ipv6_cidr", format!("{v6}/{prefix}"))),
            _ => Err(()),
        }
    } else {
        let ip = trimmed.parse::<IpAddr>().map_err(|_| ())?;
        match ip {
            IpAddr::V4(v4) => Ok(("ipv4_cidr", format!("{v4}/32"))),
            IpAddr::V6(v6) => Ok(("ipv6_cidr", format!("{v6}/128"))),
        }
    }
}

fn normalize_ip_or_cidr(
    raw: &str,
    line_no: usize,
    require_v6: bool,
) -> AppResult<(&'static str, String)> {
    let (kind, normalized) = try_parse_ip_or_cidr(raw).map_err(|_| {
        AppError::invalid_argument(format!("第 {line_no} 行 IP/CIDR 格式无效：{raw}"))
    })?;
    if require_v6 && kind != "ipv6_cidr" {
        return Err(AppError::invalid_argument(format!(
            "第 {line_no} 行 IP-CIDR6 需要 IPv6 地址：{raw}"
        )));
    }
    Ok((kind, normalized))
}

fn validate_tag(tag: &str) -> AppResult<String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(AppError::invalid_argument(
            "规则集标签长度需在 1 到 64 个字符之间",
        ));
    }
    if trimmed.starts_with('.')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(AppError::invalid_argument(
            "规则集标签仅支持字母、数字、点（不能开头）、横杠和下划线",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_remote_url_and_format(url: &str, format: &str) -> AppResult<(String, String)> {
    let trimmed_url = url.trim();
    if !(trimmed_url.starts_with("https://") || trimmed_url.starts_with("http://")) {
        return Err(AppError::invalid_argument(
            "远端规则集地址必须以 https:// 或 http:// 开头",
        ));
    }
    let fmt = format.trim().to_ascii_lowercase();
    let normalized_fmt = if fmt.is_empty() {
        "auto".to_string()
    } else {
        fmt
    };
    if !matches!(
        normalized_fmt.as_str(),
        "auto" | "zrs" | "clash-classical-yaml" | "clash" | "yaml" | "zero-rule-ir-v1" | "json"
    ) {
        return Err(AppError::invalid_argument(format!(
            "不支持的规则集格式「{normalized_fmt}」"
        )));
    }
    Ok((trimmed_url.to_string(), normalized_fmt))
}

/// Fetch and update a single remote `UserRuleSet` using ETag / Last-Modified
/// and SHA-256 content addressing. Preserves previous valid artifact on error.
pub async fn refresh_remote_user_rule_set(
    capabilities: CapabilityManager,
    db: Arc<AppDatabase>,
    rule_set: &mut UserRuleSet,
) -> AppResult<bool> {
    let (url, format) = match &rule_set.source {
        UserRuleSetSource::Remote { url, format } => (url.clone(), format.clone()),
        UserRuleSetSource::Local { .. } => {
            return Err(AppError::invalid_argument("本地规则集无需从远端下载更新"));
        }
    };

    let data_dir = db.data_dir().to_path_buf();
    let has_valid_existing = rule_artifact::verify_user_artifact(&data_dir, rule_set).is_ok();

    let validator = if has_valid_existing {
        Validators {
            etag: rule_set.etag.clone(),
            last_modified: rule_set.last_modified.clone(),
        }
    } else {
        Validators::default()
    };

    let tag = rule_set.tag.clone();
    let ua = DEFAULT_USER_AGENT.to_string();

    let publisher = capabilities.clone();
    let response = tokio::task::spawn_blocking(move || {
        let lease = znet_client_capabilities::subscription::web_read(
            &capabilities,
            "builtin.rules",
            MAX_REMOTE_RULE_BYTES,
        )
        .map_err(|e| AppError::internal(format!("规则下载能力不可用：{e}")))?;
        let response = znet_client_capabilities::network::get_conditional(
            &lease,
            &url,
            &ua,
            MAX_REMOTE_RULE_BYTES,
            &["etag", "last-modified"],
            &validator,
        )
        .and_then(|res| res.take(&lease))
        .map_err(|e| AppError::internal(format!("下载规则集「{tag}」失败：{e}")))?;
        Ok::<_, AppError>(response)
    })
    .await
    .map_err(|e| AppError::internal(format!("规则下载任务异常：{e}")))??;

    let now = now_unix_ms();
    rule_set.last_checked_at_unix_ms = Some(now);
    let etag = response.headers.get("etag").cloned();
    let last_modified = response.headers.get("last-modified").cloned();

    if response.status == 304 {
        if !has_valid_existing
            || !response.sent_conditional_headers
            || rule_artifact::verify_user_artifact(&data_dir, rule_set).is_err()
        {
            return Err(AppError::invalid_argument("规则集返回未经验证的 304 响应"));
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

    if response.status != 200 || response.body.is_empty() {
        return Err(AppError::invalid_argument("规则集响应无效"));
    }
    let raw_digest = rule_artifact::sha256_hex(&response.body);
    if has_valid_existing
        && rule_set.raw_sha256.as_deref() == Some(raw_digest.as_str())
        && rule_artifact::verify_user_artifact(&data_dir, rule_set).is_ok()
    {
        rule_set.etag = etag.or(rule_set.etag.clone());
        rule_set.last_modified = last_modified.or(rule_set.last_modified.clone());
        rule_set.last_error = None;
        return Ok(false);
    }

    let zrs_bytes = rule_artifact::compile_rule_payload(&response.body, &format, &rule_set.name)?;
    let meta = rule_artifact::store_verified_zrs(&db, &publisher, &zrs_bytes)?;
    let changed =
        !has_valid_existing || rule_set.artifact_sha256.as_deref() != Some(meta.sha256.as_str());
    rule_set.etag = etag;
    rule_set.last_modified = last_modified;
    rule_set.raw_sha256 = Some(raw_digest);
    rule_set.clash_conversion_verified = true;
    rule_set.artifact_sha256 = Some(meta.sha256);
    rule_set.entry_count = Some(meta.entry_count);
    rule_set.last_updated_at_unix_ms = Some(now);
    rule_set.last_error = None;
    Ok(changed)
}

/// Create or update a client-owned `UserRuleSet`.
pub async fn save_rule_set(
    state: &AppState,
    input: SaveUserRuleSetInput,
) -> AppResult<UserRuleSetLibrary> {
    let tag = validate_tag(&input.tag)?;
    let name = {
        let trimmed = input.name.trim();
        if trimmed.is_empty() {
            tag.clone()
        } else {
            trimmed.to_string()
        }
    };
    let original_tag = input
        .original_tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let builtins = state.get_builtin_rule_sets()?;
    if builtins.iter().any(|b| b.id == tag) {
        return Err(AppError::invalid_argument(format!(
            "规则集标签「{tag}」与内置规则集冲突，请换用其他标签"
        )));
    }

    // Prepare compiled / downloaded candidate BEFORE taking the apply lock so
    // network downloads never block other state reads or mutations.
    let pre_app = state.get_app_config()?;
    let existing_before = original_tag
        .as_deref()
        .and_then(|orig| pre_app.user_rule_sets.iter().find(|r| r.tag == orig))
        .cloned();

    let mut prepared = match input.source {
        UserRuleSetSource::Local { rules_text } => {
            let ir = parse_local_rules_text(&rules_text, &name)?;
            let zrs = rule_artifact::compile_ir_to_zrs(&ir)?;
            let meta = rule_artifact::store_verified_zrs(state.db(), state.capabilities(), &zrs)?;
            let now = now_unix_ms();
            UserRuleSet {
                tag: tag.clone(),
                name,
                source: UserRuleSetSource::Local { rules_text },
                etag: None,
                last_modified: None,
                raw_sha256: Some(meta.sha256.clone()),
                clash_conversion_verified: false,
                artifact_sha256: Some(meta.sha256),
                entry_count: Some(meta.entry_count),
                last_checked_at_unix_ms: Some(now),
                last_updated_at_unix_ms: Some(now),
                last_error: None,
            }
        }
        UserRuleSetSource::Remote { url, format } => {
            let (norm_url, norm_fmt) = validate_remote_url_and_format(&url, &format)?;
            let same_remote = existing_before.as_ref().is_some_and(|ex| {
                matches!(
                    &ex.source,
                    UserRuleSetSource::Remote { url: old_url, format: old_fmt }
                        if old_url == &norm_url && old_fmt == &norm_fmt
                )
            });
            let mut candidate = if same_remote {
                let mut ex = existing_before.clone().unwrap();
                ex.tag = tag.clone();
                ex.name = name;
                ex
            } else {
                UserRuleSet {
                    tag: tag.clone(),
                    name,
                    source: UserRuleSetSource::Remote {
                        url: norm_url,
                        format: norm_fmt,
                    },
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
            };
            let need_fetch = !same_remote
                || rule_artifact::verify_user_artifact(state.db().data_dir(), &candidate).is_err();
            if need_fetch {
                if let Err(err) = refresh_remote_user_rule_set(
                    state.capabilities().clone(),
                    Arc::clone(state.db()),
                    &mut candidate,
                )
                .await
                {
                    candidate.last_checked_at_unix_ms = Some(now_unix_ms());
                    candidate.last_error = Some(err.message);
                }
            }
            candidate
        }
    };

    let _guard = state.proxy_config_operation().lock().await;
    let old = state.get_app_config()?;
    let current_rev = rule_sets_revision(&old.user_rule_sets);
    if let Some(expected) = input.expected_revision.as_deref().map(str::trim) {
        if !expected.is_empty() && expected != current_rev {
            return Err(AppError::conflict(
                "user_rule_sets",
                tag.clone(),
                "客户端规则集已在其他位置变更，请刷新后重试",
            ));
        }
    }

    let mut next = old.clone();
    if let Some(orig) = original_tag.as_deref() {
        let Some(pos) = next.user_rule_sets.iter().position(|r| r.tag == orig) else {
            return Err(AppError::not_found("user_rule_set", orig.to_string()));
        };
        if orig != tag {
            if next.user_rule_sets.iter().any(|r| r.tag == tag) {
                return Err(AppError::invalid_argument(format!(
                    "已存在同名客户端规则集「{tag}」"
                )));
            }
            let refs = find_rule_set_references(&old, &state.get_proxy_configs()?, orig);
            if !refs.is_empty() {
                return Err(AppError::invalid_argument(format!(
                    "规则集「{orig}」仍被以下位置引用，暂不能重命名：{}",
                    refs.join("；")
                )));
            }
        }
        // Preserve already-verified remote artifact if same URL was refreshed concurrently.
        if prepared.artifact_sha256.is_none()
            && matches!(prepared.source, UserRuleSetSource::Remote { .. })
            && next.user_rule_sets[pos].source == prepared.source
            && rule_artifact::verify_user_artifact(state.db().data_dir(), &next.user_rule_sets[pos])
                .is_ok()
        {
            prepared.clash_conversion_verified = next.user_rule_sets[pos].clash_conversion_verified;
            prepared.artifact_sha256 = next.user_rule_sets[pos].artifact_sha256.clone();
            prepared.entry_count = next.user_rule_sets[pos].entry_count;
            prepared.etag = next.user_rule_sets[pos].etag.clone();
            prepared.last_modified = next.user_rule_sets[pos].last_modified.clone();
            prepared.raw_sha256 = next.user_rule_sets[pos].raw_sha256.clone();
        }
        next.user_rule_sets[pos] = prepared;
    } else {
        if next.user_rule_sets.len() >= MAX_USER_RULE_SETS {
            return Err(AppError::invalid_argument(format!(
                "客户端规则集数量不能超过 {MAX_USER_RULE_SETS} 个"
            )));
        }
        if next.user_rule_sets.iter().any(|r| r.tag == tag) {
            return Err(AppError::invalid_argument(format!(
                "已存在同名客户端规则集「{tag}」"
            )));
        }
        next.user_rule_sets.push(prepared);
    }

    let (saved, _outcome) = app_config_service::commit_and_apply_locked(state, old, next).await?;
    Ok(UserRuleSetLibrary {
        revision: rule_sets_revision(&saved.user_rule_sets),
        rule_sets: saved.user_rule_sets,
    })
}

/// Manually refresh a client-owned remote `UserRuleSet`.
pub async fn update_remote_rule_set(state: &AppState, tag: &str) -> AppResult<UserRuleSetLibrary> {
    let tag = tag.trim();
    let initial_app = state.get_app_config()?;
    let mut candidate = initial_app
        .user_rule_sets
        .iter()
        .find(|r| r.tag == tag)
        .cloned()
        .ok_or_else(|| AppError::not_found("user_rule_set", tag.to_string()))?;

    let expected_source = candidate.source.clone();
    let refresh_result = refresh_remote_user_rule_set(
        state.capabilities().clone(),
        Arc::clone(state.db()),
        &mut candidate,
    )
    .await;

    let _guard = state.proxy_config_operation().lock().await;
    let old = state.get_app_config()?;
    let Some(pos) = old.user_rule_sets.iter().position(|r| r.tag == tag) else {
        // Deleted while download was in flight — never resurrect deleted items.
        return Err(AppError::not_found("user_rule_set", tag.to_string()));
    };
    if old.user_rule_sets[pos].source != expected_source {
        return Err(AppError::conflict(
            "user_rule_set",
            tag.to_string(),
            "规则集来源在更新期间已变更，请重试",
        ));
    }

    let mut next = old.clone();
    match refresh_result {
        Ok(_changed) => {
            next.user_rule_sets[pos] = candidate;
            let (saved, _) = app_config_service::commit_and_apply_locked(state, old, next).await?;
            Ok(UserRuleSetLibrary {
                revision: rule_sets_revision(&saved.user_rule_sets),
                rule_sets: saved.user_rule_sets,
            })
        }
        Err(err) => {
            // Preserve previous valid artifact and record the error message.
            next.user_rule_sets[pos].last_checked_at_unix_ms = Some(now_unix_ms());
            next.user_rule_sets[pos].last_error = Some(err.message.clone());
            let _ = app_config_service::replace(state, next);
            Err(err)
        }
    }
}

/// Delete a client-owned `UserRuleSet` after verifying nothing references it.
pub async fn delete_rule_set(
    state: &AppState,
    tag: &str,
    expected_revision: Option<&str>,
) -> AppResult<UserRuleSetLibrary> {
    let tag = tag.trim();
    let _guard = state.proxy_config_operation().lock().await;
    let old = state.get_app_config()?;
    let current_rev = rule_sets_revision(&old.user_rule_sets);
    if let Some(expected) = expected_revision.map(str::trim) {
        if !expected.is_empty() && expected != current_rev {
            return Err(AppError::conflict(
                "user_rule_sets",
                tag.to_string(),
                "客户端规则集已在其他位置变更，请刷新后重试",
            ));
        }
    }

    let Some(pos) = old.user_rule_sets.iter().position(|r| r.tag == tag) else {
        return Err(AppError::not_found("user_rule_set", tag.to_string()));
    };

    let configs = state.get_proxy_configs()?;
    let refs = find_rule_set_references(&old, &configs, tag);
    if !refs.is_empty() {
        return Err(AppError::invalid_argument(format!(
            "规则集「{tag}」仍被以下位置引用，请先移除引用后再删除：{}",
            refs.join("；")
        )));
    }

    let mut next = old.clone();
    next.user_rule_sets.remove(pos);
    let (saved, _) = app_config_service::commit_and_apply_locked(state, old, next).await?;
    Ok(UserRuleSetLibrary {
        revision: rule_sets_revision(&saved.user_rule_sets),
        rule_sets: saved.user_rule_sets,
    })
}

/// Find every reference to `tag` across client rules, client DNS, and all
/// saved `ProxyConfig` route/DNS declarations.
pub fn find_rule_set_references(
    app: &AppConfig,
    configs: &[ProxyConfig],
    tag: &str,
) -> Vec<String> {
    let mut refs = Vec::new();

    for (idx, row) in app.user_route_rules.iter().enumerate() {
        if condition_references_tag(row.rule.get("condition"), tag) {
            refs.push(format!("客户端路由规则 #{}", idx + 1));
        }
    }

    for (idx, dispatch) in app.dns.dispatch.iter().enumerate() {
        if condition_references_tag(Some(&dispatch.condition), tag) {
            refs.push(format!("客户端默认 DNS 分流 #{}", idx + 1));
        }
    }

    for cfg in configs {
        let Some(content) = cfg.content.as_ref() else {
            continue;
        };
        // If the profile defines its own ProxyRuleSet with the same tag, the
        // profile resolves that tag from its own declaration.
        if cfg.rule_sets.iter().any(|rs| rs.tag == tag) {
            continue;
        }
        if let Some(rules) = content.pointer("/route/rules").and_then(Value::as_array) {
            for (idx, rule) in rules.iter().enumerate() {
                if condition_references_tag(rule.get("condition"), tag) {
                    refs.push(format!("配置「{}」路由规则 #{}", cfg.name, idx + 1));
                }
            }
        }
        if let Some(dispatches) = content
            .pointer("/runtime/dns/dispatch")
            .and_then(Value::as_array)
        {
            for (idx, dispatch) in dispatches.iter().enumerate() {
                if condition_references_tag(dispatch.get("condition"), tag) {
                    refs.push(format!("配置「{}」DNS 分流 #{}", cfg.name, idx + 1));
                }
            }
        }
    }

    refs
}

pub fn collect_referenced_rule_set_tags(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(obj) => {
            if obj.get("type").and_then(Value::as_str) == Some("rule_set") {
                if let Some(tag) = obj.get("tag").and_then(Value::as_str).map(str::trim) {
                    if !tag.is_empty() {
                        out.insert(tag.to_string());
                    }
                }
            }
            for child in obj.values() {
                collect_referenced_rule_set_tags(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_referenced_rule_set_tags(child, out);
            }
        }
        _ => {}
    }
}

fn condition_references_tag(condition: Option<&Value>, tag: &str) -> bool {
    let Some(cond) = condition else {
        return false;
    };
    let mut tags = BTreeSet::new();
    collect_referenced_rule_set_tags(cond, &mut tags);
    tags.contains(tag)
}

/// Pure evaluation of `AppConfig.user_route_rules` against a composed runtime
/// config (with endpoints, endpoint preferences, and rule sets already merged).
///
/// Returns `(before_profile_rules, after_profile_rules, per_row_statuses)`.
pub(crate) fn evaluate_user_route_rules(
    user_rules: &[RouteRuleRow],
    composed_config: &Value,
    available_rule_set_tags: &BTreeSet<String>,
) -> (Vec<Value>, Vec<Value>, Vec<UserRouteRuleStatus>) {
    let valid_outbound_targets = collect_valid_outbound_tags(composed_config);
    let mut before_rules = Vec::new();
    let mut after_rules = Vec::new();
    let mut statuses = Vec::with_capacity(user_rules.len());

    for row in user_rules {
        if !row.enabled {
            statuses.push(UserRouteRuleStatus {
                id: row.id.clone(),
                active: false,
                inactive_reason: Some("规则已停用".to_string()),
            });
            continue;
        }

        // Verify referenced rule sets are materialized and verified.
        let mut referenced_tags = BTreeSet::new();
        if let Some(cond) = row.rule.get("condition") {
            collect_referenced_rule_set_tags(cond, &mut referenced_tags);
        }
        let missing_rs: Vec<String> = referenced_tags
            .into_iter()
            .filter(|t| !available_rule_set_tags.contains(t))
            .collect();
        if !missing_rs.is_empty() {
            statuses.push(UserRouteRuleStatus {
                id: row.id.clone(),
                active: false,
                inactive_reason: Some(format!(
                    "引用规则集尚未就绪，已跳过：{}",
                    missing_rs.join(", ")
                )),
            });
            continue;
        }

        // Verify route action target exists and is outbound-usable in this profile.
        let action_check = row
            .rule
            .get("action")
            .and_then(|v| serde_json::from_value::<RouteActionConfig>(v.clone()).ok());
        match action_check {
            Some(RouteActionConfig::Direct) | Some(RouteActionConfig::Reject) => {}
            Some(RouteActionConfig::Route { outbound }) => {
                let tag = outbound.trim();
                if tag.is_empty() || !valid_outbound_targets.contains(tag) {
                    statuses.push(UserRouteRuleStatus {
                        id: row.id.clone(),
                        active: false,
                        inactive_reason: Some(format!("当前配置不含可用出站目标「{tag}」，已跳过")),
                    });
                    continue;
                }
            }
            None => {
                statuses.push(UserRouteRuleStatus {
                    id: row.id.clone(),
                    active: false,
                    inactive_reason: Some("规则动作格式无效，已跳过".to_string()),
                });
                continue;
            }
        }

        let mut clean = row.rule.clone();
        if let Some(obj) = clean.as_object_mut() {
            obj.remove("disabled");
        }
        match row.placement {
            UserRoutePlacement::BeforeProfile => before_rules.push(clean),
            UserRoutePlacement::AfterProfile => after_rules.push(clean),
        }
        statuses.push(UserRouteRuleStatus {
            id: row.id.clone(),
            active: true,
            inactive_reason: None,
        });
    }

    (before_rules, after_rules, statuses)
}

fn collect_valid_outbound_tags(config: &Value) -> BTreeSet<String> {
    let mut tags = BTreeSet::new();
    if let Some(outbounds) = config.get("outbounds").and_then(Value::as_array) {
        for item in outbounds {
            if let Some(tag) = item.get("tag").and_then(Value::as_str).map(str::trim) {
                if !tag.is_empty() {
                    tags.insert(tag.to_string());
                }
            }
        }
    }
    if let Some(groups) = config.get("outbound_groups").and_then(Value::as_array) {
        for item in groups {
            if let Some(tag) = item.get("tag").and_then(Value::as_str).map(str::trim) {
                if !tag.is_empty() {
                    tags.insert(tag.to_string());
                }
            }
        }
    }
    if let Some(endpoints) = config.get("endpoints").and_then(Value::as_array) {
        for item in endpoints {
            let enabled = item.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let outbound = item
                .get("directions")
                .map(|d| d.get("outbound").and_then(Value::as_bool).unwrap_or(false))
                .unwrap_or(true);
            if enabled && outbound {
                if let Some(tag) = item.get("tag").and_then(Value::as_str).map(str::trim) {
                    if !tag.is_empty() {
                        tags.insert(tag.to_string());
                    }
                }
            }
        }
    }
    tags
}

/// Layer active client-owned route rules around `config.route.rules`:
/// `before_profile` rules are prepended ahead of profile rules, while
/// `after_profile` rules are appended after profile rules (before `route.final`).
pub(crate) fn apply_user_route_rules(config: &mut Value, app: &AppConfig) -> AppResult<()> {
    if app.user_route_rules.is_empty() {
        return Ok(());
    }
    let available_tags: BTreeSet<String> = config
        .pointer("/route/rule_sets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("tag").and_then(Value::as_str))
        .map(str::to_string)
        .collect();

    let (mut before_rules, after_rules, _) =
        evaluate_user_route_rules(&app.user_route_rules, config, &available_tags);
    if before_rules.is_empty() && after_rules.is_empty() {
        return Ok(());
    }

    let root = config
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("配置必须为对象"))?;
    let route = root
        .entry("route".to_string())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| AppError::invalid_argument("route 必须为对象"))?;
    let rules = route
        .entry("rules".to_string())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| AppError::invalid_argument("route.rules 必须为数组"))?;

    before_rules.append(rules);
    before_rules.extend(after_rules);
    *rules = before_rules;
    Ok(())
}

/// Build the editor snapshot for client-owned custom route rules.
pub fn user_route_rules_snapshot(state: &AppState) -> AppResult<UserRouteRulesSnapshot> {
    let app = state.get_app_config()?;
    let active = state.get_active_proxy_config()?;
    let builtins = state.get_builtin_rule_sets()?;
    let catalog = targets::catalog_for_config(&app, active.as_ref());

    // Build the exact same composed target/rule-set view for accurate status preview.
    let statuses =
        compute_user_route_statuses(&app, active.as_ref(), &builtins, state.db().data_dir());

    Ok(UserRouteRulesSnapshot {
        revision: user_routes_revision(&app.user_route_rules),
        active_config_id: active.as_ref().map(|c| c.id.clone()),
        active_config_name: active.as_ref().map(|c| c.name.clone()),
        rules: app.user_route_rules,
        statuses,
        targets: catalog.targets,
        target_conflicts: catalog.conflicts,
        user_rule_sets: app.user_rule_sets,
        config_rule_sets: active.map(|c| c.rule_sets).unwrap_or_default(),
        builtin_rule_sets: builtins,
    })
}

fn compute_user_route_statuses(
    app: &AppConfig,
    active: Option<&ProxyConfig>,
    builtins: &[crate::models::rule_set::BuiltinRuleSet],
    data_dir: &std::path::Path,
) -> Vec<UserRouteRuleStatus> {
    let Some(proxy) = active else {
        return app
            .user_route_rules
            .iter()
            .map(|row| UserRouteRuleStatus {
                id: row.id.clone(),
                active: false,
                inactive_reason: Some(if row.enabled {
                    "当前未选中活动配置，启用配置后生效".to_string()
                } else {
                    "规则已停用".to_string()
                }),
            })
            .collect();
    };
    let Some(raw_content) = proxy.content.as_ref() else {
        return app
            .user_route_rules
            .iter()
            .map(|row| UserRouteRuleStatus {
                id: row.id.clone(),
                active: false,
                inactive_reason: Some(if row.enabled {
                    "当前配置尚无有效内容，更新订阅后生效".to_string()
                } else {
                    "规则已停用".to_string()
                }),
            })
            .collect();
    };

    let mut preview_config = raw_content.clone();
    let _ = crate::configuration::user_endpoints::merge(&mut preview_config, &app.user_endpoints);
    let _ = compose::apply_endpoint_preferences(&mut preview_config, &proxy.endpoint_preferences);

    let mut available_tags = BTreeSet::new();
    if let Some(items) = preview_config
        .pointer("/route/rule_sets")
        .and_then(Value::as_array)
    {
        for item in items {
            if let Some(tag) = item.get("tag").and_then(Value::as_str).map(str::trim) {
                if !tag.is_empty() {
                    available_tags.insert(tag.to_string());
                }
            }
        }
    }
    for rs in &proxy.rule_sets {
        if rule_artifact::verify_profile_artifact(data_dir, rs).is_ok() {
            available_tags.insert(rs.tag.clone());
        }
    }
    for rs in &app.user_rule_sets {
        if rule_artifact::verify_user_artifact(data_dir, rs).is_ok() {
            available_tags.insert(rs.tag.clone());
        }
    }
    for b in builtins {
        if rule_artifact::verify_cached_artifact(data_dir, &b.artifact_sha256).is_ok() {
            available_tags.insert(b.id.clone());
        }
    }

    let (_, _, statuses) =
        evaluate_user_route_rules(&app.user_route_rules, &preview_config, &available_tags);
    statuses
}

/// Validate and save `AppConfig.user_route_rules` and apply to active runtime.
pub async fn save_user_route_rules(
    state: &AppState,
    input: SaveUserRoutesInput,
) -> AppResult<SaveUserRoutesOutcome> {
    if input.rules.len() > MAX_USER_ROUTE_RULES {
        return Err(AppError::invalid_argument(format!(
            "客户端路由规则不能超过 {MAX_USER_ROUTE_RULES} 条"
        )));
    }

    let _guard = state.proxy_config_operation().lock().await;
    let old = state.get_app_config()?;
    let current_rev = user_routes_revision(&old.user_route_rules);
    if !input.expected_revision.trim().is_empty() && input.expected_revision.trim() != current_rev {
        return Err(AppError::conflict(
            "user_route_rules",
            "app_config",
            "客户端路由规则已在其他位置修改，请刷新后再保存",
        ));
    }

    let active = state.get_active_proxy_config()?;
    let catalog = targets::catalog_for_config(&old, active.as_ref());
    route_editor::validate_route_rows_public(&input.rules, &catalog)?;

    // Normalize stable IDs and strip any stray `"disabled"` field from JSON body.
    let mut normalized_rules = Vec::with_capacity(input.rules.len());
    let mut seen_ids = BTreeSet::new();
    for (idx, row) in input.rules.into_iter().enumerate() {
        let mut clean = row.rule;
        if let Some(obj) = clean.as_object_mut() {
            obj.remove("disabled");
        }
        let candidate_id = row.id.trim().to_string();
        let id = if candidate_id.is_empty() || !seen_ids.insert(candidate_id.clone()) {
            let fallback = format!("user-rule-{}", idx + 1);
            seen_ids.insert(fallback.clone());
            fallback
        } else {
            candidate_id
        };
        normalized_rules.push(RouteRuleRow {
            id,
            enabled: row.enabled,
            rule: clean,
            placement: row.placement,
        });
    }

    let mut next = old.clone();
    next.user_route_rules = normalized_rules;
    let (saved, apply_outcome) =
        app_config_service::commit_and_apply_locked(state, old, next).await?;
    let applied = apply_outcome
        .as_ref()
        .is_some_and(|o| o.status == crate::configuration::runtime_apply::ApplyStatus::Succeeded);

    Ok(SaveUserRoutesOutcome {
        revision: user_routes_revision(&saved.user_route_rules),
        applied,
        apply_outcome,
    })
}

/// Helper used by `compose.rs` to resolve explicitly referenced built-in rule
/// sets from embedded SHA-256 metadata.
pub(crate) fn resolve_builtin_artifact_sha(tag: &str) -> Option<String> {
    builtin_rules::embedded_artifact_sha256(tag)
}

/// Build a map of client rule-set reference counts across client rules, client
/// DNS, and the active profile so UI cards can display accurate usage counts.
pub fn count_rule_set_usage_in_client(app: &AppConfig) -> BTreeMap<String, (usize, usize)> {
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for row in &app.user_route_rules {
        let mut tags = BTreeSet::new();
        if let Some(cond) = row.rule.get("condition") {
            collect_referenced_rule_set_tags(cond, &mut tags);
        }
        for tag in tags {
            counts.entry(tag).or_default().0 += 1;
        }
    }
    for dispatch in &app.dns.dispatch {
        let mut tags = BTreeSet::new();
        collect_referenced_rule_set_tags(&dispatch.condition, &mut tags);
        for tag in tags {
            counts.entry(tag).or_default().1 += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};

    fn wg(tag: &str, enabled: bool, outbound: bool, byte: u8) -> Value {
        json!({
            "tag": tag,
            "enabled": enabled,
            "directions": { "inbound": false, "outbound": outbound },
            "protocol": {
                "type": "wireguard",
                "private_key": STANDARD.encode([byte; 32]),
                "addresses": ["10.9.0.2/32"],
                "peers": [{
                    "public_key": STANDARD.encode([byte + 1; 32]),
                    "endpoint": "198.51.100.10:51820",
                    "allowed_ips": ["192.168.1.0/24"]
                }]
            }
        })
    }

    fn make_profile(id: &str, name: &str, group_tag: &str) -> ProxyConfig {
        ProxyConfig {
            id: id.into(),
            name: name.into(),
            position: 0,
            content: Some(json!({
                "outbounds": [
                    { "tag": "direct", "protocol": { "type": "direct" } },
                    { "tag": "node-1", "protocol": { "type": "socks5", "server": "1.2.3.4", "port": 1080 } }
                ],
                "outbound_groups": [
                    { "tag": group_tag, "type": "selector", "outbounds": ["node-1"] }
                ],
                "route": {
                    "rule_sets": [],
                    "rules": [
                        {
                            "condition": { "type": "domain", "values": ["sub.example.com"] },
                            "action": { "type": "route", "outbound": group_tag }
                        }
                    ],
                    "final": { "type": "route", "outbound": group_tag }
                }
            })),
            subscription: None,
            selections: BTreeMap::new(),
            rule_sets: Vec::new(),
            endpoint_preferences: BTreeMap::new(),
            dns_preference: Default::default(),
            managed_source: None,
            preserve_rules: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        }
    }

    #[test]
    fn parse_local_rules_supports_shorthand_and_clash_lines_and_compiles_zrs() {
        let text = r#"
            # Company internal domains and CIDRs
            starmerx.com
            .hhhh.dev
            =exact.internal.test
            *corp-kw
            192.168.1.0/24
            10.20.30.40
            fd00::/8
            DOMAIN,api.example.org
            DOMAIN-SUFFIX,github.com
            DOMAIN-KEYWORD,openai
            IP-CIDR,172.16.0.0/12
            IP-CIDR6,2001:db8::/32
        "#;
        let ir = parse_local_rules_text(text, "corp").unwrap();
        let zrs = rule_artifact::compile_ir_to_zrs(&ir).unwrap();
        assert!(!zrs.is_empty());

        let rules = ir["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 12);
        assert_eq!(
            rules[0],
            json!({ "type": "domain_suffix", "value": "starmerx.com" })
        );
        assert_eq!(
            rules[2],
            json!({ "type": "domain_exact", "value": "exact.internal.test" })
        );
        assert_eq!(
            rules[5],
            json!({ "type": "ipv4_cidr", "value": "10.20.30.40/32" })
        );
    }

    #[test]
    fn parse_local_rules_rejects_empty_or_invalid_lines() {
        assert!(parse_local_rules_text("   \n# comment only\n", "empty").is_err());
        assert!(parse_local_rules_text("example.org\n- ''", "bad").is_err());
        assert!(parse_local_rules_text("IP-CIDR,172.16.0.0/12,no-resolve", "bad").is_err());
        let err = parse_local_rules_text("PROCESS-NAME,curl.exe", "bad").unwrap_err();
        assert!(err.message.contains("第 1 行"));
    }

    #[tokio::test]
    async fn client_rule_set_crud_blocks_deletion_while_referenced_and_survives_profile_switch() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();

        let mut cfg_a = make_profile("cfg-a", "Sub A", "GroupA");
        let mut cfg_b = make_profile("cfg-b", "Sub B", "GroupB");
        state
            .db()
            .upsert_proxy_config(&mut cfg_a, None, true)
            .unwrap();
        state
            .db()
            .upsert_proxy_config(&mut cfg_b, None, false)
            .unwrap();
        state.sync_memory_from_db().unwrap();

        // Add local WireGuard endpoint Starters + client rule set + client route rules.
        let mut app = state.get_app_config().unwrap();
        app.user_endpoints.push(wg("Starters", true, true, 11));
        app_config_service::replace(&state, app).unwrap();

        let lib = save_rule_set(
            &state,
            SaveUserRuleSetInput {
                expected_revision: None,
                original_tag: None,
                tag: "corp-domains".into(),
                name: "公司内网域名".into(),
                source: UserRuleSetSource::Local {
                    rules_text: "starmerx.com\n192.168.1.0/24\n".into(),
                },
            },
        )
        .await
        .unwrap();
        assert_eq!(lib.rule_sets.len(), 1);
        assert!(lib.rule_sets[0].artifact_sha256.is_some());
        assert_eq!(lib.rule_sets[0].entry_count, Some(2));

        // Save three client route rules: two before_profile (Starters via
        // corp-domains, and GroupA which exists only in cfg-a) plus one
        // after_profile fallback rule.
        let snap_a = user_route_rules_snapshot(&state).unwrap();
        let save_out = save_user_route_rules(
            &state,
            SaveUserRoutesInput {
                expected_revision: snap_a.revision,
                rules: vec![
                    RouteRuleRow {
                        id: "r1".into(),
                        enabled: true,
                        rule: json!({
                            "condition": { "type": "rule_set", "tag": "corp-domains" },
                            "action": { "type": "route", "outbound": "Starters" }
                        }),
                        placement: UserRoutePlacement::BeforeProfile,
                    },
                    RouteRuleRow {
                        id: "r2".into(),
                        enabled: true,
                        rule: json!({
                            "condition": { "type": "domain", "values": ["only-a.example.com"] },
                            "action": { "type": "route", "outbound": "GroupA" }
                        }),
                        placement: UserRoutePlacement::BeforeProfile,
                    },
                    RouteRuleRow {
                        id: "r3".into(),
                        enabled: true,
                        rule: json!({
                            "condition": { "type": "domain", "values": ["fallback.example.com"] },
                            "action": { "type": "direct" }
                        }),
                        placement: UserRoutePlacement::AfterProfile,
                    },
                ],
            },
        )
        .await
        .unwrap();
        assert!(!save_out.revision.is_empty());

        // Deletion of corp-domains MUST fail while referenced by client route rule r1.
        let del_err = delete_rule_set(&state, "corp-domains", None)
            .await
            .unwrap_err();
        assert!(del_err.message.contains("客户端路由规则 #1"));

        // On cfg-a: before_profile -> profile rule -> after_profile.
        let app_now = state.get_app_config().unwrap();
        let bundle_a = compose::build_runtime_config(&app_now, &cfg_a, dir.path(), None).unwrap();
        let rules_a = bundle_a
            .kernel_config
            .pointer("/route/rules")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(rules_a.len(), 4);
        assert_eq!(rules_a[0]["action"]["outbound"], "Starters");
        assert_eq!(rules_a[1]["action"]["outbound"], "GroupA");
        assert_eq!(rules_a[2]["condition"]["values"][0], "sub.example.com");
        assert_eq!(rules_a[3]["condition"]["values"][0], "fallback.example.com");

        // On cfg-b (no GroupA!): r1 stays before profile, r2 is cleanly skipped
        // without failing or rewriting to direct, r3 stays after profile!
        let bundle_b = compose::build_runtime_config(&app_now, &cfg_b, dir.path(), None).unwrap();
        let rules_b = bundle_b
            .kernel_config
            .pointer("/route/rules")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(rules_b.len(), 3);
        assert_eq!(rules_b[0]["action"]["outbound"], "Starters");
        assert_eq!(rules_b[1]["condition"]["values"][0], "sub.example.com");
        assert_eq!(rules_b[2]["condition"]["values"][0], "fallback.example.com");

        // Switch active profile to cfg-b and verify snapshot status explains the skip.
        state.db().set_active_proxy_config(Some("cfg-b")).unwrap();
        state.sync_memory_from_db().unwrap();
        let snap_b = user_route_rules_snapshot(&state).unwrap();
        assert!(snap_b.statuses[0].active);
        assert!(!snap_b.statuses[1].active);
        assert!(snap_b.statuses[1]
            .inactive_reason
            .as_deref()
            .unwrap()
            .contains("GroupA"));
        assert!(snap_b.statuses[2].active);
    }
}
