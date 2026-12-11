//! Restore a proxy-config endpoint's client preference (`ProxyConfig.endpoint_preferences`)
//! back to its source definition and optionally re-apply the active runtime config through
//! the single `runtime_apply::apply_active_locked` pipeline.

use crate::{
    configuration::{compose, endpoints, runtime_apply},
    errors::{AppError, AppResult},
    models::{
        app_config::AppConfig, core::CoreIpcOptions, endpoint_restoration::*,
        proxy_config::ProxyConfig,
    },
    services::network_endpoint,
    state::app_state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

mod journal;
pub use journal::EndpointRestoration;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub target: RestorationTarget,
    pub source_digest: String,
    pub source_updated_at: u64,
    pub snapshot: Value,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub plan: RestorationPlan,
    pub binding: Binding,
    pub receipt: RestorationReceipt,
}

fn journal_path() -> AppResult<PathBuf> {
    Ok(crate::services::data_dir()?.join("endpoint-restoration-v2.json"))
}

fn digest(value: &impl Serialize) -> AppResult<String> {
    let bytes = serde_json::to_vec(value).map_err(|e| AppError::internal(e.to_string()))?;
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

fn conflict(message: &str) -> AppError {
    AppError::conflict("endpoint_restoration", "", message)
}

fn active(state: &AppState) -> AppResult<(ProxyConfig, Value, AppConfig)> {
    let profile = state
        .get_active_proxy_config()?
        .ok_or_else(|| conflict("当前没有活动配置"))?;
    if profile.managed_source.is_some() {
        return Err(conflict(
            "托管配置的来源恢复由所属插件管理，不能通过普通配置路径恢复",
        ));
    }
    let source = profile
        .content
        .clone()
        .ok_or_else(|| conflict("缺少普通来源配置，不能恢复客户端覆盖"))?;
    let app = state.get_app_config()?;
    Ok((profile, source, app))
}

fn public_snapshot(row: &Value) -> Value {
    let mut snapshot = json!({});
    for key in [
        "endpoint_id",
        "tag",
        "protocol",
        "core_instance_id",
        "generation",
        "enabled",
        "allowed",
        "effective",
        "state",
        "state_source",
        "inbound_tags",
        "outbound_tags",
    ] {
        snapshot[key] = row[key].clone();
    }
    snapshot["configuration"] = json!({
        "origin": row.pointer("/configuration/origin"),
        "enabled": row.pointer("/configuration/enabled"),
        "directions": row.pointer("/configuration/directions"),
    });
    snapshot["supported"] = json!({
        "directions": row.pointer("/supported/directions"),
        "operations": row.pointer("/supported/operations"),
    });
    snapshot
}

pub(crate) async fn remember_catalog(
    state: &AppState,
    profile_id: Option<&str>,
    rows: &[Value],
    _options: CoreIpcOptions,
) -> AppResult<Vec<RestorationTarget>> {
    let Some(profile_id) = profile_id else {
        return Ok(vec![]);
    };
    let (profile, source, _app) = match active(state) {
        Ok(triple) => triple,
        Err(_) => return Ok(vec![]),
    };
    if profile.id != profile_id {
        return Ok(vec![]);
    }
    let source_digest = digest(&source)?;
    let mut journal = state.endpoint_restoration().read().unwrap_or_default();
    journal.version = 2;
    journal.bindings.clear();

    let mut targets = Vec::new();
    for row in rows {
        let is_canonical =
            row.pointer("/configuration/origin").and_then(Value::as_str) == Some("canonical");
        if !is_canonical || !endpoints::owns(&source, row) {
            continue;
        }
        let Some(tag) = row["tag"].as_str() else {
            continue;
        };
        let Some(endpoint_id) = row["endpoint_id"].as_str() else {
            continue;
        };
        let Some(protocol) = row["protocol"].as_str() else {
            continue;
        };
        let has_proxy_override = profile
            .endpoint_preferences
            .get(tag)
            .is_some_and(|pref| pref.protocol == protocol);
        if !has_proxy_override {
            continue;
        }
        let binding_id = digest(&json!({
            "profile_id": profile.id,
            "endpoint_id": endpoint_id,
            "tag": tag,
            "protocol": protocol,
            "updated_at": profile.updated_at_unix_ms,
        }))?;
        let target = RestorationTarget {
            binding_id: binding_id.clone(),
            endpoint_id: endpoint_id.to_string(),
            profile_id: profile.id.clone(),
            tag: tag.to_string(),
            protocol: protocol.to_string(),
        };
        journal.bindings.insert(
            binding_id,
            Binding {
                target: target.clone(),
                source_digest: source_digest.clone(),
                source_updated_at: profile.updated_at_unix_ms,
                snapshot: public_snapshot(row),
            },
        );
        targets.push(target);
    }
    let _ = state.endpoint_restoration().replace(journal);
    Ok(targets)
}

pub(crate) async fn preview(
    state: &AppState,
    input: PreviewInput,
    options: CoreIpcOptions,
) -> AppResult<RestorationPlan> {
    let mut journal = state.endpoint_restoration().read()?;
    let binding = journal
        .bindings
        .get(&input.binding_id)
        .cloned()
        .ok_or_else(|| conflict("未找到端点恢复绑定，请刷新端点列表后重试"))?;
    let (profile, source, app) = active(state)?;
    if profile.id != binding.target.profile_id || digest(&source)? != binding.source_digest {
        return Err(conflict("配置内容已变化，请刷新端点后重新预检"));
    }
    let next_profile = endpoints::restore_proxy_endpoint(&profile, &source, &binding.snapshot)?;
    let data_dir = crate::services::data_dir()?;
    let before = compose::build_runtime_config(&app, &profile, &data_dir, None)?.kernel_config;
    let after = compose::build_runtime_config(&app, &next_profile, &data_dir, None)?.kernel_config;
    let runtime_available = network_endpoint::get(&binding.target.endpoint_id, options)
        .await
        .is_ok();

    let mut removed_fields = Vec::new();
    if let Some(pref) = profile.endpoint_preferences.get(&binding.target.tag) {
        if pref.enabled.is_some() {
            removed_fields.push("enabled".to_string());
        }
        if pref.directions.is_some() {
            removed_fields.push("directions".to_string());
        }
    }

    let created = crate::services::common::now_unix_ms();
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| AppError::internal("无法生成恢复操作标识"))?;
    let plan_id: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let plan = RestorationPlan {
        plan_id,
        target: binding.target.clone(),
        source_digest: binding.source_digest.clone(),
        source_updated_at_unix_ms: profile.updated_at_unix_ms.to_string(),
        previous_effective_digest: digest(&before)?,
        effective_digest: digest(&after)?,
        removed_fields,
        runtime_available,
        impact: "hot_reload".into(),
        client_scope: state.client_core_snapshot().scope,
        created_at_unix_ms: created.to_string(),
        expires_at_unix_ms: created.saturating_add(300_000).to_string(),
    };
    let receipt = RestorationReceipt {
        operation_id: plan.plan_id.clone(),
        target: plan.target.clone(),
        phase: RestorePhase::Prepared,
        local_saved: false,
        runtime_confirmed: false,
        apply_identity: None,
        endpoint: None,
        message: "预检已创建，尚未保存或提交".into(),
    };
    journal.records.insert(
        plan.plan_id.clone(),
        Record {
            plan: plan.clone(),
            binding,
            receipt,
        },
    );
    state.endpoint_restoration().replace(journal)?;
    Ok(plan)
}

pub(crate) async fn apply(
    state: &AppState,
    input: ApplyInput,
    options: CoreIpcOptions,
) -> AppResult<RestorationReceipt> {
    let mut journal = state.endpoint_restoration().read()?;
    let mut record = journal
        .records
        .get(&input.plan_id)
        .cloned()
        .ok_or_else(|| conflict("恢复计划不存在，请重新预检"))?;
    let (profile, source, _app) = active(state)?;
    if profile.id != record.binding.target.profile_id
        || digest(&source)? != record.binding.source_digest
    {
        return Err(conflict("配置内容已变化，请重新预检"));
    }

    let mut next_profile =
        endpoints::restore_proxy_endpoint(&profile, &source, &record.binding.snapshot)?;
    state
        .db()
        .upsert_proxy_config(&mut next_profile, Some(profile.revision), false)?;
    state.sync_memory_from_db()?;
    record.receipt.local_saved = true;

    match input.mode {
        RestoreMode::SavePending => {
            record.receipt.phase = RestorePhase::SavedPending;
            record.receipt.message = "已清除客户端端点覆盖，将在下次应用配置时生效".into();
        }
        RestoreMode::ApplyRuntime => {
            let outcome = runtime_apply::apply_active_locked(
                state,
                runtime_apply::ApplyTrigger::AppSettingsChanged,
            )
            .await?;
            match outcome.status {
                runtime_apply::ApplyStatus::Succeeded => {
                    record.receipt.runtime_confirmed = true;
                    record.receipt.phase = RestorePhase::Confirmed;
                    record.receipt.apply_identity = outcome
                        .core_instance_id
                        .map(|core_instance_id| RuntimeReceipt { core_instance_id });
                    record.receipt.endpoint =
                        network_endpoint::get(&record.binding.target.endpoint_id, options)
                            .await
                            .ok();
                    if record.receipt.apply_identity.is_none() {
                        record.receipt.apply_identity = record
                            .receipt
                            .endpoint
                            .as_ref()
                            .and_then(|e| e.get("core_instance_id"))
                            .and_then(Value::as_str)
                            .filter(|id| !id.is_empty())
                            .map(|id| RuntimeReceipt {
                                core_instance_id: id.to_string(),
                            });
                    }
                    record.receipt.message = "已恢复端点默认配置并应用至运行内核".into();
                }
                runtime_apply::ApplyStatus::NotSubmitted => {
                    record.receipt.phase = RestorePhase::SavedPending;
                    record.receipt.message = "内核未运行，已保存端点恢复设置".into();
                }
                runtime_apply::ApplyStatus::Failed => {
                    record.receipt.phase = RestorePhase::Rejected;
                    record.receipt.message = outcome
                        .message
                        .unwrap_or_else(|| "应用端点恢复配置失败".into());
                }
                _ => {
                    record.receipt.phase = RestorePhase::ResultUnknown;
                    record.receipt.message = "已提交内核应用，状态待确认".into();
                }
            }
        }
    }

    journal
        .records
        .insert(record.plan.plan_id.clone(), record.clone());
    state.endpoint_restoration().replace(journal)?;
    Ok(record.receipt)
}

pub(crate) async fn reconcile(
    state: &AppState,
    operation_id: String,
    options: CoreIpcOptions,
) -> AppResult<RestorationReceipt> {
    let mut journal = state.endpoint_restoration().read()?;
    let mut record = journal
        .records
        .get(&operation_id)
        .cloned()
        .ok_or_else(|| conflict("未找到指定恢复操作记录"))?;
    if let Ok(endpoint) = network_endpoint::get(&record.binding.target.endpoint_id, options).await {
        if record.receipt.apply_identity.is_none() {
            record.receipt.apply_identity = endpoint
                .get("core_instance_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(|id| RuntimeReceipt {
                    core_instance_id: id.to_string(),
                });
        }
        record.receipt.endpoint = Some(endpoint);
        if record.receipt.local_saved {
            record.receipt.runtime_confirmed = true;
            record.receipt.phase = RestorePhase::Confirmed;
            record.receipt.message = "已核对当前端点运行状态".into();
        }
    }
    journal
        .records
        .insert(record.plan.plan_id.clone(), record.clone());
    state.endpoint_restoration().replace(journal)?;
    Ok(record.receipt)
}

pub(crate) fn receipts(state: &AppState) -> AppResult<Vec<RestorationReceipt>> {
    let Some(profile) = state.get_active_proxy_config()? else {
        return Ok(vec![]);
    };
    let Some(source) = profile.content else {
        return Ok(vec![]);
    };
    let source_digest = digest(&source)?;
    let journal = state.endpoint_restoration().read().unwrap_or_default();
    Ok(journal
        .records
        .into_values()
        .filter(|record| {
            record.binding.target.profile_id == profile.id
                && record.binding.source_digest == source_digest
        })
        .map(|record| record.receipt)
        .collect())
}
