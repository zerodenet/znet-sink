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

#[tokio::test]
#[ignore = "requires ZNET_TEST_KERNEL and a disposable ZNET_SINK_DATA_DIR"]
async fn real_kernel_startup_switch_and_rejected_replacement() {
    let dir = std::path::PathBuf::from(std::env::var_os("ZNET_SINK_DATA_DIR").unwrap());
    assert!(dir.join("isolated-test-marker").exists());
    let kernel = std::env::var("ZNET_TEST_KERNEL").unwrap();
    let sockets = {
        #[cfg(unix)]
        {
            tempfile::tempdir_in("/tmp").unwrap()
        }
        #[cfg(not(unix))]
        {
            tempfile::tempdir().unwrap()
        }
    };
    let mut app = AppConfig::default();
    app.core.executable_path = Some(kernel.clone());
    #[cfg(unix)]
    {
        app.core.socket = Some(
            sockets
                .path()
                .join("kernel.sock")
                .to_string_lossy()
                .into_owned(),
        );
    }
    #[cfg(windows)]
    {
        let _ = &sockets;
        app.core.socket = Some(format!(
            r"\\.\pipe\znet-startup-test-{}",
            std::process::id()
        ));
    }
    app.system_proxy.local_proxy.port = 0;
    let options = core_config::ipc_options_from_app_config(&app.core);
    let state = AppState::new(app.clone());
    let one = create(&state, "first", "direct").await;
    let two = create(&state, "second", "rule").await;

    // 1. Pre-persistence admission rejects invalid schema before writing to SQLite.
    let invalid_create = proxy_config::create(
        &state,
        CreateProxyConfigInput {
            name: "bad-admission".into(),
            content: json!({
                "mode":{"type":"invalid-mode"},
                "outbounds":[{"tag":"bad-admission","protocol":{"type":"direct"}}],
                "route":{"rules":[],"final":{"type":"direct"}}
            }),
            activate: false,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(invalid_create.code, "native_validation_failed");

    // 2. Seed a pre-existing broken row directly in SQLite (simulating legacy/corrupted
    //    stored data or a newer-schema config rejected by the running kernel) to verify
    //    live kernel replacement rejection and preservation of the active profile.
    let mut rejected_row = state.get_proxy_config(&one).unwrap().unwrap();
    rejected_row.id = "cfg-runtime-rejected".into();
    rejected_row.name = "bad-runtime".into();
    rejected_row.position = 99;
    rejected_row.content = Some(json!({
        "mode":{"type":"invalid-mode"},
        "outbounds":[{"tag":"bad-runtime","protocol":{"type":"direct"}}],
        "route":{"rules":[],"final":{"type":"direct"}}
    }));
    state
        .db()
        .upsert_proxy_config(&mut rejected_row, None, false)
        .unwrap();
    state.sync_memory_from_db().unwrap();
    let rejected = rejected_row.id;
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
        let adapter = state.active_kernel().unwrap();
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    readiness::wait_for_ready(&mut child.0, &snapshot.endpoint, adapter.as_ref())
                })
                .join()
                .unwrap()
                .unwrap();
        });
        crate::kernel::connection::reset_endpoint(&snapshot.endpoint);
        core_config::apply_active_runtime(&state, options.clone())
            .await
            .unwrap();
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
                    id: one.clone(),
                    replacement_id: Some(rejected.clone())
                }
            )
            .await
            .is_err());
            assert!(state.get_proxy_config(&one).unwrap().is_some());
            assert_eq!(running(&control).await["mode"]["kind"], "direct");
            proxy_config::remove(
                &state,
                RemoveProxyConfigInput {
                    id: one.clone(),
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
