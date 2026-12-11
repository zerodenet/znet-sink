use super::stop_owned_tun;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    sync::{Arc, Mutex},
    thread,
};

#[test]
fn exit_persists_tun_off_for_next_launch_without_losing_network_settings() {
    use crate::models::app_config::AppConfig;
    use crate::state::app_state::AppState;
    for intent in [true, false] {
        let mut config = AppConfig::default();
        config.system_proxy.tun.enabled = intent;
        config.system_proxy.tun.addr = "10.77.0.1/24".into();
        config.system_proxy.tun.mtu = 1280;
        let state = AppState::new(config.clone());
        let mut expected = config;
        expected.system_proxy.tun.enabled = false;
        super::clear_saved_tun_intent(&state).unwrap();
        assert_eq!(state.get_app_config().unwrap(), expected);
        let loaded = state.db().load_all().unwrap().app_config;
        assert_eq!(loaded, expected);
        let source = json!({"route":{"rules":[],"final":{"type":"direct"}},"runtime":{"tun":{"enabled":true,"addr":"10.99.0.1/24"}}});
        let original = source.clone();
        let candidate = crate::configuration::compose::build_protected_runtime_config(
            &loaded,
            &source,
            state.db().data_dir(),
            None,
        )
        .unwrap();
        assert!(candidate.kernel_config.pointer("/runtime/tun").is_none());
        assert_eq!(source, original);
        super::clear_saved_tun_intent(&state).unwrap();
        assert_eq!(state.db().load_all().unwrap().app_config, expected);
    }
}

#[test]
fn exit_does_not_claim_saved_tun_off_when_storage_fails() {
    let mut config = crate::models::app_config::AppConfig::default();
    config.system_proxy.tun.enabled = true;
    let state = crate::state::app_state::AppState::new(config.clone());
    let path = crate::services::app_database::database_path(state.db().data_dir());
    rusqlite::Connection::open(path).unwrap().execute_batch(
        "CREATE TRIGGER reject_save BEFORE INSERT ON app_config BEGIN SELECT RAISE(ABORT, 'storage failure'); END;"
    ).unwrap();
    assert!(super::clear_saved_tun_intent(&state).is_err());
    assert_eq!(state.get_app_config().unwrap(), config);
    assert_eq!(state.db().load_all().unwrap().app_config, config);
}

#[tokio::test]
async fn shutdown_checks_owned_peer_does_not_replay_and_confirms_stopped_state() {
    // Wrong peer, lost reply, unconfirmed stop, successful cleanup.
    for (peer_pid, lose_reply, still_enabled) in [
        (9, true, true),
        (7, true, true),
        (7, false, true),
        (7, false, false),
    ] {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("cleanup.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let methods = Arc::new(Mutex::new(Vec::new()));
        let recorded = methods.clone();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut submitted = false;
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                let request: Value = serde_json::from_str(&line).unwrap();
                let result = match request["type"].as_str().unwrap() {
                    "subscribe" => json!("subscribed"),
                    "query" if request["request"].get("runtime").is_some() => {
                        json!({"runtime":{"pid":peer_pid}})
                    }
                    "query" => json!({"tun_status":{"running":!submitted || still_enabled}}),
                    "command" => {
                        assert_eq!(request["method"], "tun.stop");
                        recorded.lock().unwrap().push("tun.stop");
                        if lose_reply {
                            break;
                        }
                        submitted = true;
                        json!({"accepted":true})
                    }
                    other => panic!("unexpected {other}"),
                };
                if writeln!(
                    writer,
                    "{}",
                    json!({"api_id":zero_api::API_ID,"id":request["id"],"ok":true,"result":result})
                )
                .is_err()
                {
                    break;
                }
            }
        });
        let result = stop_owned_tun(7, path.to_string_lossy().into_owned()).await;
        assert_eq!(
            result.is_ok(),
            peer_pid == 7 && !lose_reply && !still_enabled,
            "peer={peer_pid}, lost={lose_reply}, enabled={still_enabled}: {result:?}"
        );
        crate::kernel::connection::reset_endpoint(&crate::models::core::CoreEndpoint {
            transport: "unix".into(),
            path: path.to_string_lossy().into_owned(),
        });
        server.join().unwrap();
        assert_eq!(methods.lock().unwrap().len(), usize::from(peer_pid == 7));
    }
}

#[test]
fn stopped_with_cleanup_failure_is_not_reported_as_success() {
    let status = crate::models::zero_runtime::GuiTunStatus {
        enabled: false,
        last_error: Some("route removal failed".into()),
        ..Default::default()
    };
    assert!(super::stopped_without_error(status)
        .unwrap_err()
        .message
        .contains("route removal failed"));
}
