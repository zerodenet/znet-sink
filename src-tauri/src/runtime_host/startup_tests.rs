use super::readiness;
use crate::{
    configuration::runtime_apply::ApplyStatus,
    kernel::configuration::BoundControl,
    models::{
        app_config::AppConfig,
        core_process::CoreProcessState,
        proxy_config::{CreateProxyConfigInput, RemoveProxyConfigInput},
    },
    services::{core_config, proxy_config},
    state::app_state::AppState,
};
use serde_json::{json, Value};
use std::process::{Child, Command, Stdio};

struct Kernel(Child);
impl Drop for Kernel {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

async fn create(state: &AppState, name: &str, mode: &str) -> String {
    proxy_config::create(
        state,
        CreateProxyConfigInput {
            name: name.into(),
            content: json!({
                "mode":{"type":mode},
                "outbounds":[{"tag":name,"protocol":{"type":"direct"}}],
                "route":{"rules":[],"final":{"type":"direct"}}
            }),
            activate: false,
            preserve_rules: None,
            dns_preference: None,
        },
    )
    .await
    .unwrap()
    .0
    .id
}

async fn running(control: &BoundControl) -> Value {
    control
        .call(json!({"type":"query","request":{"config":{}}}))
        .await
        .unwrap()["config"]
        .clone()
}

#[cfg(not(target_os = "android"))]
fn isolated_stop(state: &AppState, cleanup: bool) -> crate::errors::AppResult<()> {
    crate::services::with_test_data_dir(state.db().db_path().parent().unwrap(), || {
        super::stop_managed_child_headless(state, cleanup).map(|_| ())
    })
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_stop_empty_slot_is_not_reap_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    isolated_stop(&state, true).unwrap();
    assert!(state.runtime_host().with_confirmed_stop(|| Ok(())).is_err());
    assert!(super::refresh_status(&state).unwrap().exit_reason.is_none());
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_stop_observed_exit_keeps_the_actual_reason() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let host = state.runtime_host();
    host.install_test_managed_http_proxy("test", "test", "127.0.0.1", 1);
    {
        let mut process = host.process().lock().unwrap();
        let child = process.child.as_mut().unwrap();
        child.stdin.take();
        child.wait().unwrap();
    }
    isolated_stop(&state, true).unwrap();
    host.with_confirmed_stop(|| Ok(())).unwrap();
    assert_eq!(
        super::refresh_status(&state).unwrap().exit_reason,
        Some(crate::models::core_process::CoreProcessExitReason::Exited)
    );
}

#[cfg(not(target_os = "android"))]
fn reserve_refresh(state: &AppState, id: &str) {
    state
        .db()
        .update_proxy_config_tx(id, |row| {
            row.subscription =
                Some(serde_json::from_value(json!({"url":"https://example.invalid"})).unwrap());
            row.subscription.as_mut().unwrap().pending_apply =
                Some(crate::models::proxy_config::SubscriptionApplyPending {
                    candidate_revision: row.revision + 2,
                    started_at_unix_ms: 42,
                });
            Ok(true)
        })
        .unwrap();
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tokio::test]
async fn desktop_stop_pending_refresh_skips_default_start_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let id = create(&state, "old", "direct").await;
    state.db().set_active_proxy_config(Some(&id)).unwrap();
    reserve_refresh(&state, &id);
    drop(state);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    assert!(crate::application::admitted_auto_start(&state).is_err());
    let host = state.runtime_host();
    assert!(!host.snapshot().desired_running);
    assert!(host.snapshot().last_error.is_none());
    isolated_stop(&state, true).unwrap();
    assert!(host.with_confirmed_stop(|| Ok(())).is_err());
    assert!(crate::application::admitted_auto_start(&state).is_err());
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tokio::test]
async fn desktop_stop_after_denied_default_start_retains_history_not_veto() {
    use crate::configuration::runtime_apply::admitted_runtime;
    use crate::models::app_config::PendingProxyConfigActivation;

    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let next = create(&state, "next", "rule").await;
    assert!(
        crate::application::admitted_auto_start(&state)
            .unwrap()
            .unwrap()
            .auto_connect
    );
    let host = state.runtime_host();
    host.install_test_managed_http_proxy("test", "test", "127.0.0.1", 1);
    state
        .db()
        .begin_selection(
            None,
            PendingProxyConfigActivation {
                target_id: next,
                target_revision: 1,
                started_at_unix_ms: 42,
            },
        )
        .unwrap();
    assert!(crate::application::admitted_auto_start(&state).is_err());
    // Exercise the old late-denial path while the owner still holds a child.
    assert!(host
        .run("start", true, || admitted_runtime(&state))
        .is_err());
    let history = host.snapshot().last_error.unwrap();
    assert!(host.with_confirmed_stop(|| Ok(())).is_err());
    isolated_stop(&state, true).unwrap();
    assert_eq!(host.snapshot().last_error, Some(history));
    host.with_confirmed_stop(|| Ok(())).unwrap();
    assert!(admitted_runtime(&state).is_err());
    host.advance_generation();
    assert!(host.with_confirmed_stop(|| Ok(())).is_err());
    drop(state);

    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    assert!(reopened.get_app_config().unwrap().startup.auto_start);
    assert!(crate::application::admitted_auto_start(&reopened).is_err());
    let host = reopened.runtime_host();
    assert!(!host.snapshot().desired_running);
    assert!(host.snapshot().last_error.is_none());
    assert!(host.with_confirmed_stop(|| Ok(())).is_err());
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_stop_needs_full_cleanup_and_can_retry_after_reap() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let host = state.runtime_host();
    assert_eq!(
        host.configuration_state().unwrap(),
        CoreProcessState::NotStarted
    );
    host.install_test_managed_http_proxy("test", "test", "127.0.0.1", 1);
    assert!(host.configuration_state().is_err());
    isolated_stop(&state, false).unwrap();
    assert!(host.with_confirmed_stop(|| Ok(())).is_err());
    let marker = dir.path().join("system-proxy-guard.json");
    std::fs::write(&marker, b"{").unwrap();
    assert!(isolated_stop(&state, true).is_err());
    assert_eq!(
        super::refresh_status(&state).unwrap().state,
        CoreProcessState::Exited
    );
    assert!(host.configuration_state().is_err());
    assert!(host.with_confirmed_stop(|| Ok(())).is_err());
    std::fs::remove_file(marker).unwrap();
    isolated_stop(&state, true).unwrap();
    assert_eq!(
        host.configuration_state().unwrap(),
        CoreProcessState::Exited
    );
    host.with_confirmed_stop(|| Ok(())).unwrap();
    assert!(host.snapshot().last_error.is_some());
}

#[cfg(not(target_os = "android"))]
#[tokio::test]
async fn runtime_apply_reopen_requires_stop_and_the_exact_operation_before_abandonment() {
    use crate::configuration::runtime_apply::{abandon_stopped, admitted_runtime};
    use crate::models::{
        app_config::PendingProxyConfigActivation,
        proxy_config::{AbandonStoppedInput, StoppedIntent},
    };
    for refresh in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open_in_dir(dir.path()).unwrap();
        let old = create(&state, "old", "direct").await;
        let next = create(&state, "new", "rule").await;
        state.db().set_active_proxy_config(Some(&old)).unwrap();
        state.sync_memory_from_db().unwrap();
        let previous = state.get_active_proxy_config().unwrap().unwrap();
        state
            .runtime_host()
            .install_test_managed_http_proxy("test", "test", "127.0.0.1", 1);
        let id = if refresh {
            reserve_refresh(&state, &old);
            old.clone()
        } else {
            state
                .db()
                .begin_selection(
                    Some(&old),
                    PendingProxyConfigActivation {
                        target_id: next.clone(),
                        target_revision: 1,
                        started_at_unix_ms: 42,
                    },
                )
                .unwrap();
            next.clone()
        };
        // Even an unpublished reservation must fence a stale process mirror.
        assert!(admitted_runtime(&state).is_err());
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        assert!(admitted_runtime(&reopened).is_err());
        assert!(reopened
            .runtime_host()
            .with_confirmed_stop(|| Ok(()))
            .is_err());
        drop(reopened);
        state.sync_memory_from_db().unwrap();
        let mut request = AbandonStoppedInput {
            kind: if refresh {
                StoppedIntent::Refresh
            } else {
                StoppedIntent::Switch
            },
            expected_revision: state.get_proxy_config(&id).unwrap().unwrap().revision,
            id,
            expected_selection_generation: state.get_app_config().unwrap().selection_generation,
            started_at_unix_ms: 42,
        };
        assert!(admitted_runtime(&state).is_err());
        assert!(
            crate::mobile_host::android_vpn::prepare_android_proxy_start_request(&state).is_err()
        );
        assert!(abandon_stopped(&state, &request).await.is_err());
        isolated_stop(&state, true).unwrap();
        request.started_at_unix_ms += 1;
        assert!(abandon_stopped(&state, &request).await.is_err());
        request.started_at_unix_ms -= 1;
        abandon_stopped(&state, &request).await.unwrap();
        assert!(abandon_stopped(&state, &request).await.is_err());
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        let (app, row) = admitted_runtime(&reopened).unwrap();
        assert_eq!(app.active_proxy_config_id, Some(old));
        assert_eq!(row.unwrap().content, previous.content);
        assert!(reopened.get_proxy_config(&next).unwrap().is_some());
        assert_eq!(
            app.selection_generation,
            request.expected_selection_generation + 1
        );
    }
}

#[cfg(not(target_os = "android"))]
#[tokio::test]
async fn unavailable_validation_does_not_strand_switch_or_subscription() {
    use crate::configuration::runtime_apply::{
        apply_subscription_refresh, ApplyOutcome, ApplyTrigger,
    };

    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let state = AppState::open_in_dir(dir.path()).unwrap();
    let mut app = state.get_app_config().unwrap();
    app.core.socket = Some(dir.path().join("absent.sock").display().to_string());
    state.db().save_app_config(&app).unwrap();
    state.sync_memory_from_db().unwrap();
    let old = create(&state, "old", "direct").await;
    let next = create(&state, "next", "rule").await;
    proxy_config::set_active(&state, Some(old.clone()))
        .await
        .unwrap();
    let previous = state
        .db()
        .update_proxy_config_tx(&old, |cfg| {
            cfg.subscription =
                Some(serde_json::from_value(json!({"url":"https://example.invalid/sub"})).unwrap());
            Ok(true)
        })
        .unwrap()
        .unwrap();
    state.sync_memory_from_db().unwrap();
    // The child disappeared between the status check and read-only validation.
    state.runtime_host().process().lock().unwrap().status.state = CoreProcessState::Running;
    let switch = proxy_config::set_active(&state, Some(next)).await.unwrap();
    assert_eq!(switch.status, ApplyStatus::Failed);
    let (_, refresh) = apply_subscription_refresh(
        &state,
        &previous,
        state.get_app_config().unwrap().selection_generation,
        None,
        Some(ApplyTrigger::SubscriptionUpdated),
        |cfg| {
            cfg.content.as_mut().unwrap()["outbounds"][0]["tag"] = json!("fresh");
            Ok(true)
        },
        || {
            let reopened = AppState::open_in_dir(dir.path()).unwrap();
            let saved = reopened.get_active_proxy_config().unwrap().unwrap();
            assert_eq!(saved.content, previous.content);
            let marker = saved.subscription.unwrap().pending_apply.unwrap();
            assert_eq!(marker.candidate_revision, saved.revision + 1);
            assert!(reopened.db().admitted_profile(&old, None).is_err());
        },
    )
    .await
    .unwrap();
    let refresh = refresh.unwrap();
    assert_eq!(refresh.status, ApplyStatus::Failed);
    drop(state);
    let reopened = AppState::open_in_dir(dir.path()).unwrap();
    assert!(reopened
        .get_app_config()
        .unwrap()
        .pending_proxy_config_activation
        .is_none());
    let saved = reopened.get_active_proxy_config().unwrap().unwrap();
    assert_eq!(saved.id, old);
    assert_eq!(saved.content, previous.content);
    let sub = saved.subscription.unwrap();
    assert!(sub.pending_apply.is_none());
    assert!(sub.last_error.is_some());

    // An unavailable reply without proof of the phase is still ambiguous.
    let error = crate::errors::AppError {
        code: "core_unavailable",
        message: "offline".into(),
        details: None,
    };
    assert_eq!(
        ApplyOutcome::from_error(ApplyTrigger::SwitchConfig, None, &error).status,
        ApplyStatus::Unknown
    );
}

#[tokio::test]
#[ignore = "requires ZNET_TEST_KERNEL and a disposable ZNET_SINK_DATA_DIR"]
async fn real_kernel_startup_switch_and_rejected_replacement() {
    let dir = std::path::PathBuf::from(std::env::var_os("ZNET_SINK_DATA_DIR").unwrap());
    assert!(dir.join("isolated-test-marker").exists());
    let kernel = std::env::var("ZNET_TEST_KERNEL").unwrap();
    let sockets = tempfile::tempdir_in("/tmp").unwrap();
    let mut app = AppConfig::default();
    app.core.executable_path = Some(kernel.clone());
    app.core.socket = Some(
        sockets
            .path()
            .join("kernel.sock")
            .to_string_lossy()
            .into_owned(),
    );
    app.system_proxy.local_proxy.port = 0;
    let options = core_config::ipc_options_from_app_config(&app.core);
    let state = AppState::new(app.clone());
    let one = create(&state, "first", "direct").await;
    let two = create(&state, "second", "rule").await;
    let rejected = create(&state, "bad", "invalid-mode").await;
    assert_eq!(
        proxy_config::set_active(&state, Some(one.clone()))
            .await
            .unwrap()
            .status,
        ApplyStatus::NotSubmitted
    );
    let export = dir.join("zero-active-config.json");
    std::fs::write(&export, "not a launch file").unwrap();
    for round in 0..2 {
        core_config::prepare_bootstrap(&state).unwrap();
        let snapshot = core_config::snapshot_from_app(&app).unwrap();
        assert!(snapshot
            .launch_args
            .last()
            .unwrap()
            .ends_with("zero-temp-stub.json"));
        state.runtime_host().process().lock().unwrap().status.state = CoreProcessState::Starting;
        let mut child = Kernel(
            Command::new(&kernel)
                .args(snapshot.launch_args)
                .current_dir(&dir)
                .env("ZERO_DNS_STATE_DIR", dir.join("dns-state"))
                .stdout(Stdio::null())
                .stdin(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        // The real host probes synchronously on a blocking worker.
        let instance_id = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    readiness::wait_for_ready_with_instance_id(&mut child.0, &snapshot.endpoint)
                })
                .join()
                .unwrap()
                .unwrap()
        });
        crate::kernel::connection::reset_endpoint(&snapshot.endpoint);
        crate::configuration::runtime_apply::apply_ready_child(
            &state,
            options.clone(),
            instance_id.as_deref(),
        )
        .await
        .unwrap()
        .expect("active profile must be applied to the ready child");
        let control = BoundControl::connect(options.clone()).await.unwrap();
        // Optional read-only contract check. Validation always targets this
        // isolated child, never the socket or executable stored in the database.
        if round == 0 {
            if let Some(source) = std::env::var_os("ZNET_TEST_VALIDATE_DATA_DIR") {
                validate_selection(std::path::Path::new(&source), &control).await;
            }
        }
        let config = running(&control).await;
        assert_eq!(
            config["mode"]["kind"],
            if round == 0 { "direct" } else { "rule" }
        );
        assert_eq!(
            config["outbounds"][0]["tag"],
            if round == 0 { "first" } else { "second" }
        );
        state.runtime_host().process().lock().unwrap().status.state = CoreProcessState::Running;
        if round == 0 {
            let failed = proxy_config::set_active(&state, Some(rejected.clone()))
                .await
                .unwrap();
            assert_eq!(failed.status, ApplyStatus::Failed);
            assert_eq!(
                state
                    .get_app_config()
                    .unwrap()
                    .active_proxy_config_id
                    .as_ref(),
                Some(&one)
            );
            assert!(proxy_config::remove(
                &state,
                RemoveProxyConfigInput {
                    expected_replacement_revision: None,
                    id: one.clone(),
                    expected_revision: None,
                    expected_active: Some(true),
                    replacement_id: Some(rejected.clone()),
                }
            )
            .await
            .is_err());
            assert!(state.get_proxy_config(&one).unwrap().is_some());
            assert_eq!(running(&control).await["mode"]["kind"], "direct");
            proxy_config::remove(
                &state,
                RemoveProxyConfigInput {
                    expected_replacement_revision: None,
                    id: one.clone(),
                    expected_revision: None,
                    expected_active: Some(true),
                    replacement_id: Some(two.clone()),
                },
            )
            .await
            .unwrap();
            assert!(state.get_proxy_config(&one).unwrap().is_none());
            assert_eq!(running(&control).await["outbounds"][0]["tag"], "second");
        }
        drop(control);
        crate::kernel::connection::reset_endpoint(&snapshot.endpoint);
        drop(child.0.stdin.take());
        assert!(child.0.wait().unwrap().success());
    }
    assert_eq!(
        std::fs::read_to_string(export).unwrap(),
        "not a launch file"
    );
}

async fn validate_selection(source: &std::path::Path, control: &BoundControl) {
    let (app, profile) = {
        let db = rusqlite::Connection::open_with_flags(
            crate::services::app_database::database_path(source),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        db.query_row(
            "SELECT a.payload_json, p.payload_json FROM app_config a JOIN proxy_configs p ON a.active_proxy_config_id = p.id WHERE a.id = 1",
            [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ).unwrap()
    };
    let log_path = core_config::managed_core_log_path().unwrap();
    let bundle = crate::configuration::compose::build_runtime_config(
        &serde_json::from_str(&app).unwrap(),
        &serde_json::from_str(&profile).unwrap(),
        source,
        Some(&log_path),
    )
    .unwrap();
    let config = bundle.kernel_config;
    let counts = [
        "/outbounds",
        "/outbound_groups",
        "/route/rules",
        "/route/rule_sets",
    ]
    .map(|path| {
        config
            .pointer(path)
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    });
    let receipt = control
        .command("config.validate", json!({"config":config}))
        .await
        .unwrap();
    assert_eq!(receipt["accepted"], true);
    assert_eq!(receipt["result"]["valid"], true);
    eprintln!("Validated selected configuration (outbounds, groups, rules, rule sets): {counts:?}");
}
