//! Exercise the host and SQLite through a simulated Unix kernel socket.
use crate::{
    configuration::runtime_apply::{admitted_runtime, require_no_pending_activation, ApplyStatus},
    kernel::{connection, protocol},
    models::{
        app_config::PendingProxyConfigActivation, core_process::CoreProcessState,
        proxy_config::RemoveProxyConfigInput,
    },
    services::{app_database::SelectionFence, core_config, proxy_config, with_test_data_dir},
    state::app_state::AppState,
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::Path,
    sync::Arc,
    thread,
    time::Duration,
};

fn fixture(dir: &Path) -> AppState {
    let state = AppState::open_in_dir(dir).unwrap();
    let mut app = state.get_app_config().unwrap();
    app.core.socket = Some(dir.join("switch.sock").display().to_string());
    state.db().save_app_config(&app).unwrap();
    for id in ["old", "next"] {
        let mut profile = serde_json::from_value(json!({
            "id":id, "name":id, "createdAtUnixMs":1, "updatedAtUnixMs":1,
            "content":{"outbounds":[{"tag":id,"protocol":{"type":"direct"}}],
                       "route":{"final":{"type":"direct"}}}
        }))
        .unwrap();
        state
            .db()
            .upsert_proxy_config(&mut profile, None, false)
            .unwrap();
    }
    state.sync_memory_from_db().unwrap();
    state
}

fn check_selection(
    state: &AppState,
    id: &str,
    generation: u64,
    pending: Option<&PendingProxyConfigActivation>,
) {
    let app = state.get_app_config().unwrap();
    assert_eq!(app.active_proxy_config_id.as_deref(), Some(id));
    assert_eq!(state.get_active_proxy_config().unwrap().unwrap().id, id);
    assert_eq!(app.selection_generation, generation);
    assert_eq!(app.pending_proxy_config_activation.as_ref(), pending);
    assert_eq!(
        require_no_pending_activation(&app).is_ok(),
        pending.is_none()
    );
    assert_eq!(admitted_runtime(state).is_ok(), pending.is_none());
}

#[tokio::test]
async fn desktop_stop_failed_wait_blocks_offline_writes_until_clean_retry() {
    use crate::configuration::runtime_apply::{apply_subscription_refresh, ApplyTrigger};
    let dir = tempfile::tempdir().unwrap();
    let state = fixture(dir.path());
    state.db().set_active_proxy_config(Some("old")).unwrap();
    state
        .db()
        .update_proxy_config_tx("old", |row| {
            row.subscription = Some(
                serde_json::from_value(json!({
                    "url":"https://example.invalid"
                }))
                .unwrap(),
            );
            Ok(true)
        })
        .unwrap();
    state.sync_memory_from_db().unwrap();
    let generation = state.get_app_config().unwrap().selection_generation;
    let old = state.get_active_proxy_config().unwrap().unwrap();
    assert!(old.subscription.is_some());
    let host = state.runtime_host();
    host.install_test_managed_http_proxy("test", "test", "127.0.0.1", 1);
    with_test_data_dir(dir.path(), || {
        assert!(host
            .run("stop", false, || {
                super::stop::stop_with_wait(None, &state, true, None, |_, _| {
                    Err(std::io::ErrorKind::TimedOut.into())
                })
            })
            .is_err());
    });
    assert_eq!(
        super::refresh_status(&state).unwrap().state,
        CoreProcessState::Failed
    );
    let live_child = || {
        let mut process = host.process().lock().unwrap();
        let child = process.child.as_mut().unwrap();
        assert!(child.try_wait().unwrap().is_none());
        child.id()
    };
    let original_child = live_child();
    let input = || RemoveProxyConfigInput {
        id: old.id.clone(),
        expected_active: Some(true),
        expected_revision: Some(old.revision),
        replacement_id: None,
        expected_replacement_revision: None,
    };
    let rejected = proxy_config::remove_guarded(&state, input(), generation).await;
    assert_eq!(rejected.err().map(|e| e.code), Some("conflict"));
    assert_eq!(live_child(), original_child);
    check_selection(&state, "old", generation, None);
    assert!(state.get_active_proxy_config().unwrap().as_ref() == Some(&old));
    assert!(proxy_config::set_active(&state, Some("next".into()))
        .await
        .is_err());
    assert!(proxy_config::set_active(&state, None).await.is_err());
    assert!(apply_subscription_refresh(
        &state,
        &old,
        generation,
        None,
        Some(ApplyTrigger::SubscriptionUpdated),
        |_| panic!("unexpected write"),
        || panic!("unexpected dispatch")
    )
    .await
    .is_err());
    let peer = AppState::open_in_dir(dir.path()).unwrap();
    check_selection(&peer, "old", generation, None);
    assert!(peer.get_active_proxy_config().unwrap().as_ref() == Some(&old));
    assert_eq!(live_child(), original_child);
    assert_eq!(
        super::refresh_status(&state).unwrap().state,
        CoreProcessState::Failed
    );
    with_test_data_dir(dir.path(), || {
        super::stop_managed_child_headless(&state, true)
    })
    .unwrap();
    assert_eq!(
        super::refresh_status(&state).unwrap().state,
        CoreProcessState::Exited
    );
    assert!(host.process().lock().unwrap().child.is_none());
    assert!(
        !proxy_config::remove_guarded(&state, input(), generation)
            .await
            .unwrap()
            .stopped_runtime
    );
    let peer = AppState::open_in_dir(dir.path()).unwrap();
    assert!(peer.get_proxy_config("old").unwrap().is_none());
    assert!(peer.get_active_proxy_config().unwrap().is_none());
}

#[tokio::test]
async fn guarded_replacement_rechecks_preview_after_waiting_for_the_apply_lock() {
    for change in ["selection", "old", "next"] {
        let dir = tempfile::tempdir().unwrap();
        let state = fixture(dir.path());
        state.db().set_active_proxy_config(Some("old")).unwrap();
        state.sync_memory_from_db().unwrap();
        let preview = state.get_app_config().unwrap().selection_generation;
        let input = |old, next| RemoveProxyConfigInput {
            id: "old".into(),
            expected_active: Some(true),
            expected_revision: Some(old),
            replacement_id: Some("next".into()),
            expected_replacement_revision: Some(next),
        };
        let guard = state.runtime_apply_lock().lock().await;
        let remove = proxy_config::remove_guarded(&state, input(1, 1), preview);
        tokio::pin!(remove);
        // Poll once through initial admission, without sleeps or a scheduler race.
        tokio::select! {
            biased;
            _ = &mut remove => panic!("active deletion did not wait for the apply lock"),
            _ = std::future::ready(()) => {}
        }
        let peer = AppState::open_in_dir(dir.path()).unwrap();
        if change == "selection" {
            peer.db().set_active_proxy_config(Some("next")).unwrap();
            peer.db().set_active_proxy_config(Some("old")).unwrap();
        } else {
            peer.db()
                .update_proxy_config_tx(change, |row| {
                    row.name.push_str("-edited");
                    Ok(true)
                })
                .unwrap();
        }
        state.sync_memory_from_db().unwrap();
        drop(guard);
        assert_eq!(remove.await.err().unwrap().code, "conflict", "{change}");
        let current = preview + if change == "selection" { 2 } else { 0 };
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        check_selection(&reopened, "old", current, None);
        let old = reopened.get_proxy_config("old").unwrap().unwrap().revision;
        let next = reopened.get_proxy_config("next").unwrap().unwrap().revision;
        assert_eq!(old, if change == "old" { 2 } else { 1 });
        assert_eq!(next, if change == "next" { 2 } else { 1 });
        proxy_config::remove_guarded(&reopened, input(old, next), current)
            .await
            .unwrap();
        let saved = AppState::open_in_dir(dir.path()).unwrap();
        check_selection(&saved, "next", current + 1, None);
        assert!(saved.get_proxy_config("old").unwrap().is_none());
    }
}

#[test]
fn stale_receipt_and_late_delete_failure_preserve_the_exact_reservation() {
    let dir = tempfile::tempdir().unwrap();
    let state = fixture(dir.path());
    let db = state.db();
    db.set_active_proxy_config(Some("old")).unwrap();
    let before = SelectionFence {
        prior: Some("old"),
        generation: db.load_all().unwrap().app_config.selection_generation,
        prior_revision: Some(1),
    };
    let marker = PendingProxyConfigActivation {
        target_id: "next".into(),
        target_revision: 1,
        started_at_unix_ms: 42,
    };
    // Another connection changes only the selection, then restores the ID.
    let peer = AppState::open_in_dir(dir.path()).unwrap();
    peer.db().set_active_proxy_config(Some("next")).unwrap();
    peer.db().set_active_proxy_config(Some("old")).unwrap();
    drop(peer);
    assert_eq!(
        db.begin_selection_fenced(before, marker.clone())
            .unwrap_err()
            .code,
        "conflict"
    );
    let generation = before.generation + 2;
    let fence = SelectionFence {
        generation,
        ..before
    };
    db.begin_selection_fenced(fence, marker.clone()).unwrap();
    assert!(db
        .commit_selection_fenced(before, "next", 1, None, Some(&marker), None)
        .is_err());
    let mut stale = marker.clone();
    stale.started_at_unix_ms -= 1;
    assert!(db
        .compare_exchange_pending_activation(Some(&stale), None)
        .is_err());
    assert!(db
        .commit_selection_fenced(fence, "next", 1, Some("old"), Some(&stale), None)
        .is_err());

    // The active pointer is written first. Abort the *later* delete so that
    // preserving both rows and the pending intent requires a full rollback.
    rusqlite::Connection::open(db.db_path())
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_delete BEFORE DELETE ON proxy_configs
            BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let failure = db.commit_selection_fenced(fence, "next", 1, Some("old"), Some(&marker), None);
    assert_eq!(failure.err().unwrap().code, "database_error");
    drop(state);
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    check_selection(&reopened, "old", generation, Some(&marker));
    assert!(reopened.get_proxy_config("next").unwrap().is_some());
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Reply {
    Applied,
    MissingPersistence,
    RetargetFailure,
    WriteFailure,
}

fn serve(
    listener: UnixListener,
    state: Arc<AppState>,
    generation: u64,
    reply: Reply,
) -> PendingProxyConfigActivation {
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && std::time::Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5))
            }
            Err(_) => panic!("no kernel connection"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut writer = stream.try_clone().unwrap();
    let mut intent = None;
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        let request: Value = serde_json::from_str(&line).unwrap();
        let result = match request["type"].as_str().unwrap() {
            "subscribe" => json!("subscribed"),
            "query" if request["request"].get("runtime").is_some() => {
                json!({"runtime":{"core_instance_id":"one"}})
            }
            "query" if request["request"].get("active_flows").is_some() => {
                json!({"active_flows":[]})
            }
            "query" if request["request"].get("tun_status").is_some() => {
                json!({"tun_status":{"running":false}})
            }
            "command" if request["method"] == "config.validate" => json!({"accepted":true}),
            "command" if request["method"] == "config.apply_runtime" => {
                assert!(intent.is_none(), "replayed apply");
                assert_eq!(request["params"]["config"]["outbounds"][0]["tag"], "next");
                let dir = state.db().data_dir();
                let reopened = AppState::open_in_dir(dir).unwrap();
                let marker = reopened
                    .get_app_config()
                    .unwrap()
                    .pending_proxy_config_activation
                    .unwrap();
                assert_eq!(marker.target_id, "next");
                assert_eq!(marker.target_revision, 1);
                check_selection(&state, "old", generation, Some(&marker));
                check_selection(&reopened, "old", generation, Some(&marker));
                intent = Some(marker);
                if reply == Reply::WriteFailure {
                    rusqlite::Connection::open(state.db().db_path())
                        .unwrap()
                        .execute_batch(
                            "CREATE TRIGGER refuse_switch AFTER UPDATE ON app_config
                            WHEN NEW.active_proxy_config_id = 'next'
                            BEGIN SELECT RAISE(ABORT, 'refused'); END;",
                        )
                        .unwrap();
                }
                let mut receipt = json!({"applied":true,"core_instance_id":"one"});
                if reply != Reply::MissingPersistence {
                    receipt["persistence"] = json!("runtime_only");
                }
                json!({"accepted":true,"result":receipt})
            }
            _ => panic!("unexpected kernel call"),
        };
        let frame = json!({"api_id":zero_api::API_ID,"id":request["id"],"ok":true,"result":result});
        writeln!(writer, "{frame}").unwrap();
    }
    intent.expect("no apply observed")
}

async fn switch(dir: &Path, reply: Reply) {
    let state = Arc::new(fixture(dir));
    let generation = state.get_app_config().unwrap().selection_generation + 1;
    let offline = proxy_config::set_active(&state, Some("old".into()))
        .await
        .unwrap();
    assert_eq!(offline.status, ApplyStatus::NotSubmitted);
    check_selection(&state, "old", generation, None);
    check_selection(
        &AppState::open_in_dir(dir).unwrap(),
        "old",
        generation,
        None,
    );
    if reply == Reply::RetargetFailure {
        // Malformed private marker fails before any OS proxy operation.
        std::fs::write(dir.join("system-proxy-guard.json"), b"{").unwrap();
    }
    let options = core_config::ipc_options_from_app_config(&state.get_app_config().unwrap().core);
    let endpoint = protocol::endpoint_from_options(Some(&options)).unwrap();
    let listener = UnixListener::bind(dir.join("switch.sock")).unwrap();
    let peer = state.clone();
    let worker = thread::spawn(move || serve(listener, peer, generation, reply));
    state.runtime_host().process().lock().unwrap().status.state = CoreProcessState::Running;
    let result = proxy_config::set_active(&state, Some("next".into())).await;
    connection::reset_endpoint(&endpoint);
    let marker = worker.join().unwrap();
    match reply {
        Reply::Applied => {
            let receipt = result.unwrap();
            assert_eq!(receipt.status, ApplyStatus::Succeeded);
            assert_eq!(receipt.profile_id.as_deref(), Some("next"));
            assert_eq!(receipt.core_instance_id.as_deref(), Some("one"));
            assert_eq!(receipt.config_revision.as_deref(), Some("1"));
        }
        Reply::MissingPersistence => assert_eq!(result.unwrap().status, ApplyStatus::Unknown),
        _ => assert_eq!(result.unwrap_err().code, "config_apply_uncertain"),
    }
    let (id, expected, pending) = if reply == Reply::Applied {
        ("next", generation + 1, None)
    } else {
        ("old", generation, Some(&marker))
    };
    check_selection(&state, id, expected, pending);
    drop(state);
    let reopened = AppState::open_in_dir(dir).unwrap();
    check_selection(&reopened, id, expected, pending);
    if pending.is_some() {
        assert!(proxy_config::set_active(&reopened, Some("next".into()))
            .await
            .is_err());
        check_selection(&reopened, id, expected, pending);
    }
}

fn run(reply: Reply) {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    // Retarget reads the thread-local data directory, not the AppState path.
    with_test_data_dir(dir.path(), || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(switch(dir.path(), reply));
    });
}

#[test]
fn confirmed_apply_commits_and_publishes_the_selection() {
    run(Reply::Applied);
}

#[test]
fn ambiguous_apply_preserves_the_reservation() {
    run(Reply::MissingPersistence);
}

#[test]
fn retarget_failure_prevents_selection_commit() {
    run(Reply::RetargetFailure);
}

#[test]
fn final_write_failure_does_not_publish_the_candidate() {
    run(Reply::WriteFailure);
}
