//! Durable, redacted history for client-owned probe jobs.

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use znet_client_core::{
    capability::{Budget, Lease, Manager, Permission},
    ProbeJobSnapshot,
};

use super::app_database::storage::{self, Change};
use crate::{
    errors::{AppError, AppResult},
    kernel::redaction,
    state::app_state::AppState,
};

const KEY: &str = "history";
const MAX_PERSISTED_JOBS: usize = 64;
const MAX_VALUE_BYTES: usize = 60 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredJobs {
    schema_version: u32,
    jobs: Vec<ProbeJobSnapshot>,
}

fn failure() -> AppError {
    AppError::internal("节点测速任务状态无法保存或恢复，请检查客户端本地存储")
}

fn lease(manager: &Manager) -> AppResult<Lease> {
    let grants = BTreeSet::from([
        Permission::new("storage.read", "self"),
        Permission::new("storage.write", "self"),
    ]);
    let policy = manager
        .admit(
            "builtin.probe-jobs".to_owned(),
            grants.clone(),
            grants.clone(),
            &grants,
        )
        .map_err(|_| failure())?;
    policy
        .authorize(grants, Duration::from_secs(30))
        .map_err(|_| failure())?;
    policy
        .begin(
            Budget {
                calls: 1,
                resource_bytes: 65_544,
                timeout: Duration::from_secs(10),
            },
            Arc::new(AtomicBool::new(false)),
        )
        .map_err(|_| failure())
}

pub(crate) fn load(state: &AppState) -> AppResult<(Vec<ProbeJobSnapshot>, Option<i64>)> {
    let lease = lease(state.capabilities())?;
    let entry = storage::get_with(&lease, KEY, || Ok(state.db().as_ref()))
        .and_then(|value| value.take(&lease))
        .map_err(|_| failure())?;
    let Some(entry) = entry else {
        return Ok((Vec::new(), None));
    };
    let stored: StoredJobs = serde_json::from_slice(&entry.value).map_err(|_| failure())?;
    if stored.schema_version != 1 || stored.jobs.len() > MAX_PERSISTED_JOBS {
        return Err(failure());
    }
    Ok((stored.jobs, Some(entry.revision)))
}

pub(crate) fn save(
    state: &AppState,
    snapshots: &[ProbeJobSnapshot],
    revision: &mut Option<i64>,
) -> AppResult<()> {
    let mut jobs = snapshots
        .iter()
        .rev()
        .take(MAX_PERSISTED_JOBS)
        .cloned()
        .map(sanitized)
        .collect::<Vec<_>>();
    jobs.reverse();
    let value = loop {
        let value = serde_json::to_vec(&StoredJobs {
            schema_version: 1,
            jobs: jobs.clone(),
        })
        .map_err(|_| failure())?;
        if value.len() <= MAX_VALUE_BYTES {
            break value;
        }
        match jobs.as_mut_slice() {
            [] => return Err(failure()),
            [job] => {
                // Keep the latest job and its counters even if only some detail fits.
                if job.results.iter().any(|result| result.message.is_some()) {
                    for result in &mut job.results {
                        result.message = None;
                    }
                } else {
                    let excess = trim_json_tail(&mut job.results, value.len() - MAX_VALUE_BYTES)?;
                    if trim_json_tail(&mut job.target_tags, excess)? > 0 {
                        return Err(failure());
                    }
                }
            }
            _ => {
                jobs.remove(0);
            }
        }
    };
    let lease = lease(state.capabilities())?;
    let revisions = storage::change_with(
        &lease,
        &[Change::Put {
            key: KEY.into(),
            expected: *revision,
            value,
        }],
        || Ok(state.db().as_ref()),
    )
    .and_then(|value| value.take(&lease))
    .map_err(|_| failure())?;
    *revision = revisions.last().copied();
    Ok(())
}

fn trim_json_tail<T: Serialize>(entries: &mut Vec<T>, mut excess: usize) -> AppResult<usize> {
    while excess > 0 {
        let Some(entry) = entries.pop() else { break };
        // The removed element also takes a comma unless the array is now empty.
        let comma = if entries.is_empty() { 0 } else { 1 };
        let bytes = serde_json::to_vec(&entry).map_err(|_| failure())?.len() + comma;
        excess = excess.saturating_sub(bytes);
    }
    Ok(excess)
}

fn sanitized(mut job: ProbeJobSnapshot) -> ProbeJobSnapshot {
    for tag in &mut job.target_tags {
        *tag = redaction::text(tag);
    }
    for result in &mut job.results {
        result.target_tag = redaction::text(&result.target_tag);
        result.message = result.message.as_deref().map(redaction::text);
    }
    job
}
