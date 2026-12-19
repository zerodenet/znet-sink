//! Admit automatic v2 subscription work only from the native main window.

#[derive(Default)]
struct Admission {
    foreground: bool,
    generation: u64,
    running: Option<u64>,
}

impl Admission {
    fn resume(&mut self) -> Option<u64> {
        if self.foreground {
            return None;
        }
        self.foreground = true;
        self.generation = self.generation.wrapping_add(1);
        if self.running.is_some() {
            return None;
        }
        self.running = Some(self.generation);
        self.running
    }

    fn suspend(&mut self) {
        self.foreground = false;
    }

    fn admits(&self, generation: u64) -> bool {
        self.foreground && self.generation == generation && self.running == Some(generation)
    }

    fn finish(&mut self, generation: u64) -> Option<u64> {
        if self.running != Some(generation) {
            return None;
        }
        self.running =
            (self.foreground && self.generation != generation).then_some(self.generation);
        self.running
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod native {
    use super::Admission;
    use crate::state::app_state::AppState;
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };
    use tauri::{AppHandle, Manager};

    static LIFECYCLE: Mutex<Admission> = Mutex::new(Admission {
        foreground: false,
        generation: 0,
        running: None,
    });

    pub(crate) fn is_foreground() -> bool {
        LIFECYCLE.lock().is_ok_and(|gate| gate.foreground)
    }

    pub(crate) fn resume(app: &AppHandle) {
        let Some(state) = app
            .try_state::<AppState>()
            .map(|state| state.inner().clone())
        else {
            return;
        };
        let Some(mut generation) = LIFECYCLE.lock().ok().and_then(|mut gate| gate.resume()) else {
            return;
        };
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let deadline = Instant::now() + Duration::from_secs(45);
                // Only admit new work while foreground. Let an already
                // submitted operation settle under its own durable receipt;
                // cancelling its future does not cancel kernel effects.
                crate::services::proxy_config::run_scheduled_pass(&state, Some(&app), 8, || {
                    Instant::now() < deadline
                        && LIFECYCLE.lock().is_ok_and(|gate| gate.admits(generation))
                })
                .await;
                let Some(next) = LIFECYCLE
                    .lock()
                    .ok()
                    .and_then(|mut gate| gate.finish(generation))
                else {
                    break;
                };
                generation = next;
            }
        });
    }

    pub(crate) fn suspend(_: &AppHandle) {
        if let Ok(mut gate) = LIFECYCLE.lock() {
            gate.suspend();
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) use native::{is_foreground, resume, suspend};

#[cfg(test)]
#[test]
fn foreground_generation_never_overlaps_and_revoked_pass_cannot_admit_more_targets() {
    let mut gate = Admission::default();
    assert!(!gate.admits(0));
    let first = gate.resume().unwrap();
    assert!(gate.admits(first));
    assert_eq!(gate.resume(), None);
    gate.suspend();
    assert!(!gate.admits(first));
    assert_eq!(gate.resume(), None);
    assert!(!gate.admits(first));
    let second = gate.finish(first).unwrap();
    assert_ne!(first, second);
    assert!(gate.admits(second));
    assert_eq!(gate.finish(first), None);
    assert!(gate.admits(second));
    assert_eq!(gate.finish(second), None);
    assert_eq!(gate.resume(), None);
    gate.suspend();
    assert!(gate.resume().is_some());
}

#[cfg(test)]
#[tokio::test]
async fn foreground_pass_uses_v2_due_and_receipt_owners_without_background_io() {
    use super::{collect_due_config_ids, create, get, now_unix_ms, run_scheduled_pass};
    use crate::{
        models::proxy_config::{CreateProxyConfigInput, SubscriptionOptions},
        state::app_state::AppState,
    };
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::Mutex,
        time::{Duration, Instant},
    };

    let state = AppState::default();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let before = json!({"route":{"final":{"type":"direct"}}});
    let after = json!({"outbounds":[{"tag":"fresh","protocol":{"type":"socks5","server":"192.0.2.1","port":1080}}],"route":{"final":{"type":"direct"}}});
    let mut ids = Vec::new();
    for (name, interval, pending) in [
        ("due", 60, false),
        ("manual", 0, false),
        ("unknown", 60, true),
    ] {
        let (mut config, _) = create(
            &state,
            CreateProxyConfigInput {
                name: name.into(),
                content: before.clone(),
                activate: false,
                preserve_rules: None,
                dns_preference: None,
            },
        )
        .await
        .unwrap();
        let mut sub: SubscriptionOptions = serde_json::from_value(json!({
            "url": format!("http://{address}/{name}"), "format": "zero-base64-json", "updateIntervalSecs": interval, "useProxy": false,
        })).unwrap();
        if pending {
            sub.pending_apply = Some(crate::models::proxy_config::SubscriptionApplyPending {
                candidate_revision: 1,
                started_at_unix_ms: 1,
            });
        }
        config.subscription = Some(sub);
        let revision = config.revision;
        state
            .db()
            .upsert_proxy_config(&mut config, Some(revision), false)
            .unwrap();
        ids.push(config.id);
    }
    state.sync_memory_from_db().unwrap();
    let gate = Mutex::new(Admission::default());
    let stale = gate.lock().unwrap().resume().unwrap();
    gate.lock().unwrap().suspend();
    run_scheduled_pass(&state, None, 8, || gate.lock().unwrap().admits(stale)).await;
    assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    assert_eq!(
        get(&state, &ids[0]).unwrap().content.as_ref(),
        Some(&before)
    );

    gate.lock().unwrap().resume();
    let generation = gate.lock().unwrap().finish(stale).unwrap();
    let body = STANDARD.encode(after.to_string());
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(error) => panic!("foreground sync did not reach the fixture: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with("GET /due "));
        loop {
            line.clear();
            let bytes = reader.read_line(&mut line).unwrap();
            if bytes == 0 || line == "\r\n" {
                break;
            }
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    run_scheduled_pass(&state, None, 8, || gate.lock().unwrap().admits(generation)).await;
    server.join().unwrap();
    let saved = get(&state, &ids[0]).unwrap();
    assert_eq!(saved.content.as_ref(), Some(&after));
    assert!(saved
        .subscription
        .unwrap()
        .last_checked_at_unix_ms
        .is_some());
    for id in &ids[1..] {
        assert_eq!(get(&state, id).unwrap().content.as_ref(), Some(&before));
    }
    assert!(collect_due_config_ids(&state, now_unix_ms())
        .unwrap()
        .is_empty());
    assert!(state
        .get_app_config()
        .unwrap()
        .active_proxy_config_id
        .is_none());
}
