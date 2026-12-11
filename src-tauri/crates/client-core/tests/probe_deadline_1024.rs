use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use znet_client_core::{
    probe_jobs::ProbeJobs, ClientScope, ConfigRevision, CoreInstanceId, ProbeJobKind,
    ProbeObservationSource, ProbeTargetResult, ProfileId, StartProbeRequest,
};

thread_local! { static MEASURE: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }

struct Counted;

impl Counted {
    fn count(size: usize, pointer: *mut u8) {
        if pointer.is_null() {
            return;
        }
        let _ = MEASURE.try_with(|cell| {
            if let Some((count, bytes)) = cell.get() {
                cell.set(Some((count + 1, bytes + size)));
            }
        });
    }
}

// SAFETY: Delegate exactly the supplied layouts and pointers to System; the
// allocation hooks only record successful requests on the active test thread.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        Self::count(layout.size(), pointer);
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        Self::count(layout.size(), pointer);
        pointer
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let pointer = unsafe { System.realloc(ptr, layout, size) };
        Self::count(size, pointer);
        pointer
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

fn measure(f: impl FnOnce()) -> (usize, usize) {
    MEASURE.set(Some((0, 0)));
    f();
    MEASURE.take().unwrap()
}

#[test]
fn scalar_deadline_matches_clone_at_every_1024_node_step_without_allocation() {
    let tags: Vec<_> = (0..1024).map(|i| format!("fixture-node-{i:04}")).collect();
    let scope = ClientScope {
        profile_id: Some(ProfileId("fixture".into())),
        core_instance_id: CoreInstanceId(1),
        config_revision: ConfigRevision(1),
    };
    let mut jobs = ProbeJobs::default();
    let mut old = (0, 0);
    for _ in 0..5 {
        let job = jobs
            .start_probe(
                &scope,
                StartProbeRequest {
                    kind: ProbeJobKind::Outbound,
                    target_tags: tags.clone(),
                    timeout_ms: Some(30000),
                },
                1000,
            )
            .unwrap()
            .job;
        for (index, tag) in tags.iter().enumerate() {
            let cloned = measure(|| {
                let current = black_box(jobs.get_probe_job(job.id).unwrap());
                assert_eq!(current.deadline_at_unix_ms, job.deadline_at_unix_ms);
            });
            old.0 += cloned.0;
            old.1 += cloned.1;
            assert_eq!(
                measure(|| {
                    assert_eq!(
                        black_box(jobs.probe_job_deadline_at_unix_ms(job.id)),
                        Some(job.deadline_at_unix_ms)
                    );
                }),
                (0, 0)
            );
            let reachable = index % 4 != 0;
            jobs.record_probe_result(
                job.id,
                &scope,
                ProbeTargetResult {
                    target_tag: tag.clone(),
                    reachable,
                    latency_ms: reachable.then_some(25),
                    message: (!reachable).then(|| "fixture timeout".into()),
                    source: ProbeObservationSource::ManualOutbound,
                    observed_at_unix_ms: 2000 + index as u64,
                },
            )
            .unwrap();
        }
        let terminal = jobs.get_probe_job(job.id).unwrap();
        assert!(terminal.state.is_terminal());
        assert_eq!(
            (terminal.completed, terminal.succeeded, terminal.failed),
            (1024, 768, 256)
        );
        assert_eq!(jobs.take_observations().len(), 1024);
    }
    assert!(old.0 > 0 && old.1 > 0);
    println!(
        "five 1024-node lookups per job: clone requests={} bytes={}; scalar requests=0 bytes=0",
        old.0, old.1
    );
}
