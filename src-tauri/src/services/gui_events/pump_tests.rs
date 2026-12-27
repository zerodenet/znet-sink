use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tokio::time::sleep;
use znet_engine_client::{Binding, Endpoint, SubscriptionOwner};

fn binding() -> Binding {
    Binding {
        endpoint: Endpoint {
            transport: "test",
            path: "isolated".into(),
        },
        timeout: Duration::from_secs(30),
    }
}

fn baseline(id: &str) -> Reply {
    Reply::Baseline(json!({"runtime":{"core_instance_id":id}, "stats":{"active_sessions":2}}))
}

fn frame(id: &str, seq: u64, name: &str) -> ReceivedEvent {
    ReceivedEvent {
        received: now(),
        enqueued: now(),
        frame: Arc::new(
            json!({"event_type":name,"core_instance_id":id,"sequence":seq,"payload":{}}),
        ),
    }
}

fn healthy() -> Health {
    Health {
        alive: true,
        visible: true,
        last_push: now(),
        pending: false,
        control_deadline: None,
        received_recently: true,
    }
}

#[derive(Default)]
struct Calls {
    active: AtomicUsize,
    peak: AtomicUsize,
    started: Mutex<HashMap<Kind, usize>>,
}
struct Running(Arc<Calls>);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, SeqCst);
    }
}

impl Calls {
    async fn slow(self: Arc<Self>, kind: Kind) -> AppResult<Reply> {
        *self.started.lock().unwrap().entry(kind).or_default() += 1;
        if kind == Kind::Baseline {
            return Ok(baseline("a"));
        }
        let count = self.active.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(count, SeqCst);
        let _running = Running(self);
        sleep(Duration::from_secs(23)).await;
        let runtime = json!({"core_instance_id":"a"});
        Ok(match kind {
            // Report idle after the initial two active sessions; otherwise
            // the separate missing-flow safety net intentionally runs again.
            Kind::Traffic => Reply::Traffic(runtime, Default::default()),
            Kind::Flows => Reply::Flows(runtime, vec![]),
            Kind::Device => Reply::Device(None),
            Kind::Baseline => unreachable!(),
        })
    }
}

#[tokio::test(start_paused = true)]
async fn three_slow_lanes_keep_consuming_one_hz_without_rebinding_or_fanout() {
    let owner = SubscriptionOwner::default();
    let sub = owner.begin(binding());
    let (tx, rx) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
    let calls = Arc::new(Calls::default());
    let start = now();
    let last = Mutex::new(start);
    let mut consumed = vec![];
    let reader = drive(
        &sub,
        1,
        rx,
        || Health {
            // Restore with two active sessions after the first traffic
            // deadline. All three lanes must be occupied concurrently.
            visible: now().duration_since(start) >= Duration::from_secs(5),
            last_push: *last.lock().unwrap(),
            pending: calls.active.load(SeqCst) > 0,
            ..healthy()
        },
        |kind| calls.clone().slow(kind),
        |update| {
            match update {
                Update::Event(frame, event) => {
                    assert!(now().duration_since(frame.received) < Duration::from_millis(100));
                    consumed.push(event.sequence.unwrap());
                }
                Update::Gap(reason) => panic!("false gap: {reason}"),
                _ => {}
            }
            Duration::ZERO
        },
    );
    let peer = async {
        for seq in 1..=55 {
            sleep(Duration::from_secs(1)).await;
            *last.lock().unwrap() = now();
            tx.send(frame("a", seq, "engine.warning")).unwrap();
            assert_eq!(tx.receiver_count(), 1);
        }
        sleep(Duration::from_millis(150)).await;
        owner.stop();
    };
    let (end, _) = tokio::join!(reader, peer);
    tokio::task::yield_now().await;
    assert_eq!(end, End::Stopped);
    assert_eq!(consumed, (1..=55).collect::<Vec<_>>());
    assert_eq!(calls.active.load(SeqCst), 0);
    assert_eq!(calls.peak.load(SeqCst), 3);
    assert_eq!(tx.receiver_count(), 0);
    let launches = calls.started.lock().unwrap();
    assert_eq!(launches[&Kind::Baseline], 1);
    assert_eq!(launches[&Kind::Device], 1);
    assert_eq!(launches[&Kind::Flows], 1);
    assert_eq!(launches[&Kind::Traffic], 3);
}

#[tokio::test(start_paused = true)]
async fn real_silence_recovers_despite_responses_failed_reads_or_perpetual_pending() {
    for (pending, expected) in [(false, 20), (true, 25)] {
        let owner = SubscriptionOwner::default();
        let sub = owner.begin(binding());
        let (_tx, rx) = broadcast::channel(8);
        let start = now();
        let end = drive(
            &sub,
            1,
            rx,
            || Health {
                last_push: start,
                pending,
                ..healthy()
            },
            |kind| async move {
                if kind == Kind::Baseline {
                    Ok(baseline("a"))
                } else {
                    Err(AppError::internal("failed read"))
                }
            },
            |_| Duration::ZERO,
        )
        .await;
        assert_eq!(end, End::Silent);
        assert_eq!(now().duration_since(start).as_secs(), expected);
    }
}

#[test]
fn silence_grace_respects_an_existing_control_deadline_but_cannot_be_renewed() {
    let start = now();
    let mut gate = Silence::default();
    let mut status = Health {
        pending: true,
        control_deadline: Some(start + Duration::from_secs(60)),
        ..healthy()
    };
    for sec in [19, 20, 25, 59, 60] {
        let elapsed = Duration::from_secs(sec);
        assert_eq!(gate.expired(start + elapsed, elapsed, &status), sec == 60);
        if sec == 20 {
            status.control_deadline = Some(start + Duration::from_secs(90));
        }
    }
    assert!(!gate.expired(start + Duration::from_secs(61), Duration::ZERO, &status));
    assert!(gate.grace.is_none());
}

#[tokio::test(start_paused = true)]
async fn hidden_host_keeps_only_one_push_owner_and_cancels_reads_on_restore_and_exit() {
    let owner = SubscriptionOwner::default();
    let sub = owner.begin(binding());
    let calls = Arc::new(Calls::default());
    let visible = AtomicBool::new(true);
    let (tx, rx) = broadcast::channel(8);
    let mut events = 0;
    let reader = drive(
        &sub,
        1,
        rx,
        || Health {
            visible: visible.load(SeqCst),
            ..healthy()
        },
        |kind| calls.clone().slow(kind),
        |update| {
            if matches!(update, Update::Event(..)) {
                events += 1;
            }
            Duration::ZERO
        },
    );
    let peer = async {
        sleep(Duration::from_secs(4)).await;
        assert_eq!(calls.active.load(SeqCst), 2);
        visible.store(false, SeqCst);
        sleep(Duration::from_secs(35)).await;
        assert_eq!(calls.active.load(SeqCst), 0);
        assert_eq!(tx.receiver_count(), 1);
        // This is an active, not an idle, restore: an idle host correctly
        // skips the connection safety net.
        let mut sample = frame("a", 1, "stats.sampled");
        Arc::make_mut(&mut sample.frame)["payload"]["active_sessions"] = json!(2);
        tx.send(sample).unwrap();
        sleep(Duration::from_secs(5)).await;
        visible.store(true, SeqCst);
        sleep(Duration::from_secs(1)).await;
        assert_eq!(calls.active.load(SeqCst), 3);
        owner.begin(binding());
    };
    assert_eq!(tokio::join!(reader, peer).0, End::Stopped);
    tokio::task::yield_now().await;
    assert_eq!(calls.active.load(SeqCst), 0);
    assert_eq!(events, 1);
    assert_eq!(tx.receiver_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn loss_uses_one_receiver_and_a_new_baseline_while_rejecting_old_sequences_and_instances() {
    let owner = SubscriptionOwner::default();
    let sub = owner.begin(binding());
    let (tx, rx) = broadcast::channel(4);
    let mut delivered = vec![];
    let mut gaps = vec![];
    let mut snapshots = 0;
    let replacement = AtomicBool::new(false);
    let reader = drive(
        &sub,
        7,
        rx,
        healthy,
        |kind| {
            let next = replacement.load(SeqCst);
            async move {
                if kind != Kind::Baseline {
                    return std::future::pending().await;
                }
                Ok(baseline(if next { "b" } else { "a" }))
            }
        },
        |update| {
            match update {
                Update::Baseline(_) => snapshots += 1,
                Update::Gap(reason) => gaps.push(reason),
                Update::Event(_, e) => {
                    delivered.push((e.core_instance_id.unwrap(), e.sequence.unwrap()))
                }
                _ => {}
            }
            Duration::ZERO
        },
    );
    let peer = async {
        let pause = Duration::from_millis(300);
        sleep(pause).await;
        for seq in [1, 2, 1, 4] {
            tx.send(frame("a", seq, "engine.warning")).unwrap();
        }
        sleep(pause).await;
        for seq in 5..=16 {
            tx.send(frame("a", seq, "engine.warning")).unwrap();
        }
        sleep(pause).await;
        tx.send(frame("a", 17, "znet.transport_gap")).unwrap();
        sleep(pause).await;
        replacement.store(true, SeqCst);
        tx.send(frame("b", 1, "engine.warning")).unwrap();
        sleep(pause).await;
        tx.send(frame("a", 18, "engine.warning")).unwrap();
        tx.send(frame("b", 2, "engine.warning")).unwrap();
        sleep(pause).await;
        assert_eq!(tx.receiver_count(), 1);
        drop(tx);
    };
    assert_eq!(tokio::join!(reader, peer).0, End::Closed);
    assert_eq!(
        gaps,
        [
            "sequence_gap",
            "consumer_lag",
            "transport_gap",
            "instance_changed"
        ]
    );
    assert_eq!(snapshots, 5);
    assert_eq!(
        delivered,
        [
            ("a", 1),
            ("a", 2),
            ("a", 4),
            ("a", 13),
            ("a", 14),
            ("a", 15),
            ("a", 16),
            ("b", 1),
            ("b", 2)
        ]
        .map(|(s, n)| (s.to_string(), n))
    );
}

#[tokio::test(start_paused = true)]
async fn fresh_push_supersedes_recovery_and_deadlines_release_a_wedged_slot() {
    let mut reads = Reads::default();
    let trace = Trace {
        generation: 8,
        connection: 1,
        epoch: 1,
    };
    let timeout = Duration::from_secs(2);
    for kind in [Kind::Traffic, Kind::Device, Kind::Flows] {
        reads.start(kind, timeout, trace, &|_| async { Ok(Reply::Device(None)) });
        reads.invalidate(kind);
        assert!(matches!(reads.next().await, Completion::Superseded(k) if k == kind));
    }
    let at = now();
    reads.start(Kind::Device, timeout, trace, &|_| std::future::pending());
    assert!(matches!(reads.next().await,Completion::Failed(Kind::Device,e) if e.code=="timeout"));
    assert_eq!(now().duration_since(at), timeout);
    assert!(reads.is_empty());
}

#[test]
fn old_read_cannot_replace_current_counters_or_flows_even_on_the_same_transport() {
    let mut live = Live::new(
        &json!({"runtime":{"core_instance_id":"new"},"stats":{"active_sessions":8}}),
        now(),
    );
    for reply in [
        Reply::Traffic(json!({"core_instance_id":"old"}), Default::default()),
        Reply::Flows(json!({"core_instance_id":"old"}), vec![]),
        Reply::Device(crate::kernel::zero::parsing::parse_device_load(
            &json!({"core_instance_id":"old", "sampled_at_unix_ms":1234}),
        )),
    ] {
        assert!(matches!(
            live.reconcile(reply, now()),
            Err("read_instance_changed")
        ));
        assert_eq!(live.sessions, 8);
    }
    assert!(matches!(
        live.reconcile(
            Reply::Flows(json!({"core_instance_id":"new"}), vec![]),
            now()
        ),
        Ok(Some(Update::Flows(_)))
    ));
}

#[tokio::test(start_paused = true)]
async fn loss_during_bootstrap_discards_the_overflowed_baseline_and_retries_in_place() {
    let owner = SubscriptionOwner::default();
    let sub = owner.begin(binding());
    let (tx, rx) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
    let reads = AtomicUsize::new(0);
    let mut delivered = vec![];
    let reader = drive(
        &sub,
        2,
        rx,
        healthy,
        |kind| {
            if kind == Kind::Baseline {
                reads.fetch_add(1, SeqCst);
            }
            async move {
                if kind != Kind::Baseline {
                    return std::future::pending().await;
                }
                sleep(Duration::from_secs(2)).await;
                Ok(baseline("a"))
            }
        },
        |update| {
            if let Update::Event(_, e) = update {
                delivered.push(e.sequence.unwrap());
            }
            Duration::ZERO
        },
    );
    let peer = async {
        sleep(Duration::from_millis(200)).await;
        for seq in 1..=129 {
            tx.send(frame("a", seq, "engine.warning")).unwrap();
            sleep(Duration::from_millis(2)).await;
        }
        sleep(Duration::from_secs(5)).await;
        assert_eq!(tx.receiver_count(), 1);
        owner.stop();
    };
    assert_eq!(tokio::join!(reader, peer).0, End::Stopped);
    assert_eq!(reads.load(SeqCst), 2);
    assert_eq!(delivered, [129]);
}

#[tokio::test(start_paused = true)]
async fn closed_transport_is_not_hidden_by_live_sender_or_blocked_reads() {
    let owner = SubscriptionOwner::default();
    let sub = owner.begin(binding());
    let (tx, rx) = broadcast::channel(8);
    let start = now();
    let calls = Arc::new(Calls::default());
    let end = drive(
        &sub,
        2,
        rx,
        || Health {
            alive: now().duration_since(start) < Duration::from_secs(4),
            pending: true,
            ..healthy()
        },
        |kind| calls.clone().slow(kind),
        |_| Duration::ZERO,
    )
    .await;
    assert_eq!(end, End::Closed);
    assert_eq!(now().duration_since(start).as_secs(), 4);
    assert_eq!(tx.receiver_count(), 0);
    assert_eq!(calls.active.load(SeqCst), 0);
}
