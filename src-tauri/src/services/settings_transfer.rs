//! Portable settings transfer backed directly by v2 `ClientSettingsBundle`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

use crate::errors::{AppError, AppResult};
use crate::models::app_config::AppConfig;
use crate::models::settings_transfer::{TransferExport, TransferPreview, TransferReceipt};
use crate::services::common::now_unix_ms;
use crate::services::{app_config, kernel_settings};
use crate::state::app_state::AppState;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_PLANS: usize = 16;
const TTL_MS: u64 = 5 * 60 * 1000;

static NEXT_PLAN: AtomicU64 = AtomicU64::new(1);
static PLANS: OnceLock<Mutex<BTreeMap<String, Plan>>> = OnceLock::new();

#[derive(Clone)]
struct Plan {
    owner: String,
    current: AppConfig,
    candidate: AppConfig,
    expires: u64,
    receipt: Option<TransferReceipt>,
}

fn plans() -> &'static Mutex<BTreeMap<String, Plan>> {
    PLANS.get_or_init(Default::default)
}

fn fingerprint(config: &AppConfig) -> AppResult<String> {
    let bytes = serde_json::to_vec(config).map_err(|_| AppError::internal("设置版本计算失败"))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

pub(crate) fn export(current: &AppConfig) -> AppResult<TransferExport> {
    let bundle = kernel_settings::build_bundle(current);
    let document = serde_json::to_string_pretty(&bundle)
        .map_err(|e| AppError::internal(format!("导出设置序列化失败: {e}")))?;
    Ok(TransferExport {
        expected_revision: fingerprint(current)?,
        document,
        omitted_fields: vec![
            "activeProxyConfigId".into(),
            "userEndpoints".into(),
            "update".into(),
        ],
    })
}

pub(crate) fn preview(state: &AppState, owner: &str, content: &str) -> AppResult<TransferPreview> {
    if content.len() > MAX_BYTES {
        return Err(AppError::invalid_argument("导入设置文件超过 2 MiB 限制"));
    }
    let current = state.get_app_config()?;
    let candidate = kernel_settings::import_from_str(&current, content)?;
    let expected_revision = fingerprint(&current)?;
    let target_revision = fingerprint(&candidate)?;
    let runtime_required = app_config::requires_runtime_apply(&current, &candidate);

    let mut changed = Vec::new();
    let mut unchanged = Vec::new();
    for (name, diff) in [
        ("ui", current.ui != candidate.ui),
        ("startup", current.startup != candidate.startup),
        ("logs", current.logs != candidate.logs),
        ("core", current.core != candidate.core),
        (
            "systemProxy",
            current.system_proxy != candidate.system_proxy,
        ),
        (
            "dns",
            current.dns != candidate.dns || current.dns_customized != candidate.dns_customized,
        ),
        ("hosts", current.hosts != candidate.hosts),
    ] {
        if diff {
            changed.push(name.to_string());
        } else {
            unchanged.push(name.to_string());
        }
    }

    let now = now_unix_ms();
    let expires = now.saturating_add(TTL_MS);
    let plan_id = format!("settings-{}", NEXT_PLAN.fetch_add(1, Ordering::SeqCst));
    let scope = state.client_core_snapshot().scope;
    let preview = TransferPreview {
        plan_id: plan_id.clone(),
        expected_revision,
        target_revision,
        scope,
        source_revision: None,
        changed_fields: changed,
        unchanged_fields: unchanged,
        expires_at_unix_ms: expires.to_string(),
        runtime_required,
        compatibility_pending: false,
        notice: "确认后将写入客户端应用配置；如内核正在运行将自动按统一入口应用变更。".into(),
    };

    let mut store = plans().lock().unwrap_or_else(|e| e.into_inner());
    store.retain(|_, p| p.expires > now || p.receipt.is_some());
    while store.len() >= MAX_PLANS {
        let Some(first) = store.keys().next().cloned() else {
            break;
        };
        store.remove(&first);
    }
    store.insert(
        plan_id,
        Plan {
            owner: owner.to_string(),
            current,
            candidate,
            expires,
            receipt: None,
        },
    );
    Ok(preview)
}

pub(crate) async fn commit(
    state: &AppState,
    owner: &str,
    plan_id: &str,
) -> AppResult<TransferReceipt> {
    let (current, candidate) = {
        let mut store = plans().lock().unwrap_or_else(|e| e.into_inner());
        let plan = store
            .get_mut(plan_id)
            .filter(|p| p.owner == owner)
            .ok_or_else(|| AppError::not_found("settings_transfer_plan", plan_id.to_string()))?;

        if let Some(receipt) = &plan.receipt {
            return Ok(receipt.clone());
        }
        if now_unix_ms() > plan.expires {
            return Err(AppError::conflict(
                "settings_transfer_plan",
                plan_id.to_string(),
                "设置导入预览已过期，请重新预览",
            ));
        }
        let live = state.get_app_config()?;
        if live != plan.current {
            return Err(AppError::conflict(
                "settings_transfer_plan",
                plan_id.to_string(),
                "应用设置已在预览后变更，请重新预览",
            ));
        }
        (plan.current.clone(), plan.candidate.clone())
    };

    let requires_apply = app_config::requires_runtime_apply(&current, &candidate);
    let (final_config, outcome) =
        app_config::commit_and_apply_locked(state, current, candidate.clone()).await?;

    let (runtime_state, notice) = match outcome.as_ref().map(|o| o.status) {
        Some(crate::configuration::runtime_apply::ApplyStatus::Succeeded) => {
            ("applied", "设置已保存并应用到运行中的内核".to_string())
        }
        Some(crate::configuration::runtime_apply::ApplyStatus::Failed) => {
            return Err(AppError::internal(format!(
                "导入设置应用失败，已回滚至先前配置：{}",
                outcome
                    .as_ref()
                    .and_then(|o| o.message.as_deref())
                    .unwrap_or("内核拒绝了新配置")
            )));
        }
        Some(crate::configuration::runtime_apply::ApplyStatus::Unknown) => (
            "unknown",
            "设置已保存，但内核应用状态待确认，请检查运行状态".to_string(),
        ),
        _ => (
            if requires_apply {
                "pending-apply"
            } else {
                "not-required"
            },
            "设置已保存至应用配置".to_string(),
        ),
    };

    let receipt = TransferReceipt {
        plan_id: plan_id.to_string(),
        local_state: "committed",
        runtime_state,
        saved_revision: fingerprint(&final_config)?,
        theme: final_config.ui.theme.clone(),
        notice,
    };
    let mut store = plans().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(plan) = store.get_mut(plan_id).filter(|p| p.owner == owner) {
        plan.receipt = Some(receipt.clone());
    }
    Ok(receipt)
}

pub(crate) fn status(state: &AppState, owner: &str, plan_id: &str) -> AppResult<TransferReceipt> {
    let store = plans().lock().unwrap_or_else(|e| e.into_inner());
    let plan = store
        .get(plan_id)
        .filter(|p| p.owner == owner)
        .ok_or_else(|| AppError::not_found("settings_transfer_plan", plan_id.to_string()))?;
    if let Some(receipt) = &plan.receipt {
        return Ok(receipt.clone());
    }
    let live = state.get_app_config()?;
    Ok(TransferReceipt {
        plan_id: plan_id.to_string(),
        local_state: "preview",
        runtime_state: "not-submitted",
        saved_revision: fingerprint(&live)?,
        theme: live.ui.theme,
        notice: "预览尚未提交".into(),
    })
}
