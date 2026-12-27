//! Reads never publish state. A single connection owner consumes completions;
//! dropping that owner's set cancels both waiters and unconsumed results.
use super::*;
use crate::models::core::CoreIpcOptions;
use crate::models::gui_core::{GuiDeviceLoadSnapshot, GuiTrafficStats};
use std::collections::HashMap;
use std::future::Future;
use tokio::task::JoinSet;
use znet_engine_client::Binding;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Kind {
    Baseline,
    Traffic,
    Flows,
    Device,
}

pub(super) enum Reply {
    Baseline(Value),
    Traffic(Value, GuiTrafficStats),
    Flows(Value, Vec<GuiConnection>),
    Device(Option<GuiDeviceLoadSnapshot>),
}

pub(super) enum Completion {
    Ready(Reply),
    Failed(Kind, AppError),
    Superseded(Kind),
    WorkerLost,
}

pub(super) async fn read(
    kind: Kind,
    binding: Binding,
    conn: connection::MultiplexedConnection,
    adapter: AppResult<std::sync::Arc<dyn crate::kernel::KernelAdapter>>,
) -> AppResult<Reply> {
    let observer = FlowObservation::from_connection(binding.clone(), conn);
    match kind {
        Kind::Baseline => observer.snapshot().await.map(Reply::Baseline),
        Kind::Traffic => {
            // Preserve the independent short probe and pinned fallback.
            let (runtime, stats) = match traffic_once(&binding).await {
                Ok(result) => result,
                Err(_) => observer.traffic().await?,
            };
            Ok(Reply::Traffic(runtime, stats))
        }
        Kind::Flows => {
            let (runtime, items) = observer.reconcile_active().await?;
            Ok(Reply::Flows(runtime, items))
        }
        Kind::Device => {
            let adapter = adapter?;
            if !adapter.descriptor().capabilities.device_load {
                return Ok(Reply::Device(None));
            }
            // Do not re-resolve the socket from a possibly newer profile.
            let options = CoreIpcOptions {
                socket: Some(binding.endpoint.path),
                timeout_ms: Some(binding.timeout.as_millis() as u64),
            };
            adapter.device_load(options).await.map(Reply::Device)
        }
    }
}

#[derive(Default)]
pub(super) struct Reads {
    tasks: JoinSet<(Kind, AppResult<Reply>)>,
    // A newer push supersedes a read, but does not free a slot early.
    superseded: HashMap<Kind, bool>,
}

impl Reads {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    pub fn invalidate(&mut self, kind: Kind) {
        if let Some(stale) = self.superseded.get_mut(&kind) {
            *stale = true;
        }
    }

    pub fn start<F: Future<Output = AppResult<Reply>> + Send + 'static>(
        &mut self,
        kind: Kind,
        timeout: Duration,
        trace: super::pump::Trace,
        query: &impl Fn(Kind) -> F,
    ) {
        if self.superseded.contains_key(&kind) {
            return;
        }
        // The initial baseline and live reads are mutually exclusive.
        debug_assert!(self.tasks.len() < 3);
        self.superseded.insert(kind, false);
        let future = query(kind);
        let budget = match kind {
            Kind::Baseline => timeout * 5,
            Kind::Traffic => timeout * 3 + Duration::from_millis(4500),
            Kind::Flows => timeout * 3,
            Kind::Device => timeout,
        }
        .min(Duration::from_secs(30));
        let started = tokio::time::Instant::now();
        let mut span = ReadSpan {
            kind,
            trace,
            started,
            result: "cancelled",
        };
        self.tasks.spawn(async move {
            let result = tokio::time::timeout_at(started + budget, future)
                .await
                .unwrap_or_else(|_| {
                    Err(AppError {
                        code: "timeout",
                        message: "observation read deadline exceeded".into(),
                        details: None,
                    })
                });
            span.result = result.as_ref().err().map_or("ok", |e| e.code);
            drop(span);
            (kind, result)
        });
    }

    pub async fn next(&mut self) -> Completion {
        let Some(Ok((kind, result))) = self.tasks.join_next().await else {
            return Completion::WorkerLost;
        };
        match self.superseded.remove(&kind) {
            Some(false) => match result {
                Ok(reply) => Completion::Ready(reply),
                Err(error) => Completion::Failed(kind, error),
            },
            _ => Completion::Superseded(kind),
        }
    }

    pub async fn shutdown(&mut self) {
        self.tasks.shutdown().await;
        self.superseded.clear();
    }
}

struct ReadSpan {
    result: &'static str,
    kind: Kind,
    trace: super::pump::Trace,
    started: tokio::time::Instant,
}

impl Drop for ReadSpan {
    fn drop(&mut self) {
        self.trace.record(
            "read",
            serde_json::json!({
                "kind": format!("{:?}", self.kind),
                "startUs": self.trace.us(self.started.into_std()),
                "endUs": self.trace.us(Instant::now()),
                "result": self.result
            }),
        );
    }
}
