//! Manual probe execution resources belong to one client instance.
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use crate::client_core::ProbeJobId;

#[cfg(target_os = "android")]
pub const MAX_CONCURRENT_PROBES: usize = crate::mobile_host::android_vpn::ANDROID_PROBE_CONCURRENCY;
#[cfg(not(target_os = "android"))]
pub const MAX_CONCURRENT_PROBES: usize = 24;

pub(crate) struct ProbeRuntime {
    pub(crate) jobs: Mutex<znet_client_core::probe_jobs::ProbeJobs>,
    controls: Mutex<HashMap<ProbeJobId, Control>>,
    concurrency: Arc<tokio::sync::Semaphore>,
    turns: Mutex<VecDeque<(ProbeJobId, usize)>>,
    turn_changed: tokio::sync::Notify,
    operations: Mutex<HashMap<(ProbeJobId, String), String>>,
    restored: std::sync::OnceLock<crate::errors::AppResult<()>>,
    storage_revision: Mutex<Option<i64>>,
}

impl Default for ProbeRuntime {
    fn default() -> Self {
        Self {
            jobs: Mutex::new(Default::default()),
            controls: Mutex::new(HashMap::new()),
            concurrency: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_PROBES)),
            turns: Mutex::new(VecDeque::new()),
            turn_changed: tokio::sync::Notify::new(),
            operations: Mutex::new(HashMap::new()),
            restored: Default::default(),
            storage_revision: Mutex::new(None),
        }
    }
}

impl ProbeRuntime {
    pub(crate) fn restore(
        &self,
        jobs: Vec<crate::client_core::ProbeJobSnapshot>,
        revision: Option<i64>,
        now: u64,
    ) {
        self.jobs
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .restore_probe_jobs(jobs, now);
        *self
            .storage_revision
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = revision;
    }

    // First admission and maintenance share this store's revision barrier.
    pub(crate) fn ensure_restored(
        &self,
        manager: &crate::client_core::capability::Manager,
    ) -> crate::errors::AppResult<()> {
        self.restored
            .get_or_init(|| {
                let (jobs, revision) = crate::services::probe_job_store::load(manager)?;
                let had_history = !jobs.is_empty();
                self.restore(jobs, revision, crate::services::common::now_unix_ms());
                if had_history {
                    self.persist(manager)?;
                }
                Ok(())
            })
            .clone()
    }

    pub(crate) fn checkpoint(
        &self,
        manager: &crate::client_core::capability::Manager,
    ) -> crate::errors::AppResult<()> {
        self.restored
            .get()
            .ok_or_else(|| crate::errors::AppError::internal("任务历史尚未恢复"))?
            .clone()?;
        self.persist(manager)
    }

    fn persist(
        &self,
        manager: &crate::client_core::capability::Manager,
    ) -> crate::errors::AppResult<()> {
        let mut revision = self
            .storage_revision
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let jobs = self
            .jobs
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .list_probe_jobs(None);
        crate::services::probe_job_store::save(manager, &jobs, &mut revision)
    }

    #[cfg(test)]
    pub(crate) fn semaphore(&self) -> Arc<tokio::sync::Semaphore> {
        self.concurrency.clone()
    }

    pub(crate) fn remember(&self, job: ProbeJobId, target: &str, operation: String) {
        self.operations
            .lock()
            .expect("probe operations poisoned")
            .insert((job, target.to_owned()), operation);
    }

    /// A completion/core loss may arrive before the command acknowledgement.
    /// Never resurrect an operation that has already retired.
    pub(crate) fn acknowledge(&self, job: ProbeJobId, target: &str, operation: String) {
        if let Some(current) = self
            .operations
            .lock()
            .expect("probe operations poisoned")
            .get_mut(&(job, target.to_owned()))
        {
            *current = operation;
        }
    }

    pub(crate) fn expected(&self, job: ProbeJobId, target: &str) -> Option<String> {
        self.operations
            .lock()
            .expect("probe operations poisoned")
            .get(&(job, target.to_owned()))
            .cloned()
    }

    pub(crate) fn forget(&self, job: ProbeJobId, target: &str) {
        self.operations
            .lock()
            .expect("probe operations poisoned")
            .remove(&(job, target.to_owned()));
    }

    #[cfg(test)]
    pub(crate) fn forget_job(&self, job: ProbeJobId) {
        self.operations
            .lock()
            .expect("probe operations poisoned")
            .retain(|(id, _), _| *id != job);
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

pub(crate) const MAX_TARGETS_PER_JOB: usize = 2048;
const MAX_ACTIVE_JOBS: usize = 16;

pub(crate) fn check_job_size(tags: &[String]) -> Result<(), crate::client_core::ClientCoreError> {
    let mut seen = HashSet::new();
    for tag in tags.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if seen.insert(tag) && seen.len() > MAX_TARGETS_PER_JOB {
            return Err(crate::client_core::ClientCoreError {
                code: "probe_job_too_large".into(),
                message: format!(
                    "单次最多测速 {MAX_TARGETS_PER_JOB} 个节点；请选择较小的分组分批测速"
                ),
            });
        }
    }
    Ok(())
}
struct Control {
    cancelled: tokio::sync::watch::Sender<bool>,
    remaining: usize,
    targets: HashSet<String>, // Only dispatched targets own execution records.
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProbeRuntimeSnapshot {
    max_concurrency: usize,
    max_targets_per_job: usize,
    max_pending_targets: usize,
    queued: usize,
    in_flight: usize,
    draining: usize,
    jobs: usize,
    kernel_cancellation: &'static str,
}
impl ProbeRuntime {
    pub(crate) fn start(
        &self,
        scope: &crate::client_core::ClientScope,
        request: crate::client_core::StartProbeRequest,
        now: u64,
    ) -> Result<crate::client_core::StartProbeOutcome, crate::client_core::ClientCoreError> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut controls = self.controls.lock().unwrap_or_else(|e| e.into_inner());
        check_job_size(&request.target_tags)?;
        // Compare without cloning the current job's result history.
        let mut seen = HashSet::new();
        let tags: Vec<_> = request
            .target_tags
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && seen.insert(*s))
            .collect();
        if controls.len() >= MAX_ACTIVE_JOBS && !jobs.has_active_probe(scope, request.kind, &tags) {
            return Err(crate::client_core::ClientCoreError {
                code: "probe_queue_full".into(),
                message: "测速队列已满；请等待或取消排队任务".into(),
            });
        }
        let outcome = jobs.start_probe(scope, request, now)?;
        if outcome.created {
            controls.insert(
                outcome.job.id,
                Control {
                    cancelled: tokio::sync::watch::channel(false).0,
                    remaining: outcome.job.target_tags.len(),
                    targets: HashSet::new(),
                },
            );
        }
        Ok(outcome)
    }
    pub(crate) fn cancel_execution(&self, id: ProbeJobId) {
        let mut controls = self.controls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(control) = controls.get_mut(&id) {
            control.cancelled.send_replace(true);
            control.remaining = 0;
            if control.targets.is_empty() {
                controls.remove(&id);
            }
        }
    }
    pub(crate) fn invalidate(&self, reason: crate::client_core::ProbeJobState, now: u64) {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .invalidate_active_jobs(reason, now);
        let ids: Vec<_> = self
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect();
        for id in ids {
            self.cancel_execution(id);
        }
        if reason == crate::client_core::ProbeJobState::InvalidatedByCoreRestart {
            self.operations
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
        }
    }
    pub(crate) fn cancellation(
        &self,
        id: ProbeJobId,
    ) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .map(|v| v.cancelled.subscribe())
    }
    pub(crate) async fn acquire(&self, id: ProbeJobId, target: &str) -> Option<Lease<'_>> {
        self.acquire_limited(id, target, MAX_CONCURRENT_PROBES)
            .await
    }

    pub(crate) async fn acquire_limited(
        &self,
        id: ProbeJobId,
        target: &str,
        limit: usize,
    ) -> Option<Lease<'_>> {
        let mut cancelled = self.cancellation(id)?;
        if *cancelled.borrow() {
            return None;
        }
        let mut turn = Turn::register(self, id);
        loop {
            let changed = self.turn_changed.notified();
            if self
                .turns
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .front()?
                .0
                == id
            {
                break;
            }
            tokio::select! {
                biased;
                _ = cancelled.changed() => return None,
                _ = changed => {},
            }
        }
        // A single job may have multiple waiters. Recheck its turn after the
        // semaphore wakes; if another job is next, return capacity and wait.
        let mut permit = tokio::select! {
            biased;
            _=cancelled.changed()=>return None,
            permit=self.concurrency.clone().acquire_owned()=>permit.ok()?,
        };
        loop {
            let changed = self.turn_changed.notified();
            {
                // Concurrent jobs share the instance limit. Check and reserve under
                // one lock, including cancelled operations that are still draining.
                let mut controls = self.controls.lock().unwrap_or_else(|e| e.into_inner());
                let capacity = limit >= MAX_CONCURRENT_PROBES
                    || controls.values().map(|c| c.targets.len()).sum::<usize>() < limit;
                if capacity && turn.take() {
                    let control = controls.get_mut(&id)?;
                    if *control.cancelled.borrow()
                        || control.remaining == 0
                        || !control.targets.insert(target.to_owned())
                    {
                        return None;
                    }
                    control.remaining -= 1;
                    return Some(Lease {
                        owner: self,
                        id,
                        target: target.to_owned(),
                        permit: Some(permit),
                    });
                }
            }
            drop(permit);
            tokio::select! {
                biased;
                _ = cancelled.changed() => return None,
                _ = changed => {},
            }
            permit = tokio::select! {
                biased;
                _ = cancelled.changed() => return None,
                permit = self.concurrency.clone().acquire_owned() => permit.ok()?,
            };
        }
    }
    pub(crate) fn snapshot(&self) -> ProbeRuntimeSnapshot {
        let controls = self.controls.lock().unwrap_or_else(|e| e.into_inner());
        let mut snapshot = ProbeRuntimeSnapshot {
            max_concurrency: MAX_CONCURRENT_PROBES,
            max_targets_per_job: MAX_TARGETS_PER_JOB,
            max_pending_targets: MAX_ACTIVE_JOBS * MAX_TARGETS_PER_JOB,
            queued: 0,
            in_flight: 0,
            draining: 0,
            jobs: controls.len(),
            kernel_cancellation: "unsupported",
        };
        for control in controls.values() {
            snapshot.in_flight += control.targets.len();
            if *control.cancelled.borrow() {
                snapshot.draining += control.targets.len();
            } else {
                snapshot.queued += control.remaining;
            }
        }
        snapshot
    }
}

// FIFO within a job (the semaphore), round robin across jobs contending for
// capacity. Only bounded dispatch-window tasks register, never all tags.
struct Turn<'a> {
    owner: &'a ProbeRuntime,
    id: ProbeJobId,
    waiting: bool,
}

impl<'a> Turn<'a> {
    fn register(owner: &'a ProbeRuntime, id: ProbeJobId) -> Self {
        let mut turns = owner.turns.lock().unwrap_or_else(|e| e.into_inner());
        match turns.iter_mut().find(|turn| turn.0 == id) {
            Some(turn) => turn.1 += 1,
            None => turns.push_back((id, 1)),
        }
        Self {
            owner,
            id,
            waiting: true,
        }
    }

    fn take(&mut self) -> bool {
        let mut turns = self.owner.turns.lock().unwrap_or_else(|e| e.into_inner());
        if turns.front().map(|turn| turn.0) != Some(self.id) {
            return false;
        }
        let (id, waiters) = turns.pop_front().expect("front job was checked");
        if waiters > 1 {
            turns.push_back((id, waiters - 1));
        }
        self.waiting = false;
        self.owner.turn_changed.notify_waiters();
        true
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if !self.waiting {
            return;
        }
        let mut turns = self.owner.turns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(index) = turns.iter().position(|turn| turn.0 == self.id) {
            turns[index].1 -= 1;
            if turns[index].1 == 0 {
                turns.remove(index);
            }
        }
        self.owner.turn_changed.notify_waiters();
        drop(turns);
        let mut controls = self
            .owner
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(control) = controls.get_mut(&self.id) {
            control.remaining = control.remaining.saturating_sub(1);
            if control.remaining == 0 && control.targets.is_empty() {
                controls.remove(&self.id);
            }
        }
    }
}
/// Submitted work retains its permit until the response/deadline. Dropping a
/// UI subscription or cancelling a job cannot free capacity for more kernel work.
pub(crate) struct Lease<'a> {
    owner: &'a ProbeRuntime,
    id: ProbeJobId,
    target: String,
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut controls = self
            .owner
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(control) = controls.get_mut(&self.id) {
            control.targets.remove(&self.target);
            if control.targets.is_empty() && control.remaining == 0 {
                controls.remove(&self.id);
            }
        }
        drop(controls);
        self.owner.forget(self.id, &self.target);
        self.permit.take();
        self.owner.turn_changed.notify_waiters();
    }
}
