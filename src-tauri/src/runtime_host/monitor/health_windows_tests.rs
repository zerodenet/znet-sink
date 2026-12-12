use super::*;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::io::FromRawHandle;
use std::ptr::null;
use std::sync::mpsc;
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{FlushFileBuffers, PIPE_ACCESS_DUPLEX},
    System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE,
    },
};

#[test]
fn watchdog_ping_uses_short_pipe_with_current_and_immediate_close_servers() {
    let nonce = tempfile::tempdir().unwrap();
    for immediate_close in [false, true] {
        let endpoint = CoreEndpoint {
            transport: "named-pipe",
            path: format!(
                r"\\.\pipe\znet-watchdog-{}-{}-{immediate_close}",
                std::process::id(),
                nonce.path().file_name().unwrap().to_string_lossy()
            ),
        };
        let name: Vec<u16> = endpoint.path.encode_utf16().chain(Some(0)).collect();
        let (created, ready) = mpsc::sync_channel(1);
        let worker = std::thread::spawn(move || unsafe {
            let handle = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                2000,
                null(),
            );
            assert_ne!(handle, INVALID_HANDLE_VALUE);
            let mut pipe = File::from_raw_handle(handle);
            created.send(()).unwrap();
            if ConnectNamedPipe(handle, std::ptr::null_mut()) == 0 {
                assert_eq!(
                    io::Error::last_os_error().raw_os_error(),
                    Some(ERROR_PIPE_CONNECTED as i32)
                );
            }
            let mut line = String::new();
            BufReader::new(&pipe).read_line(&mut line).unwrap();
            let frame: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(frame["type"], "ping");
            let ack = json!({"ok": true, "id": frame["id"], "result": "pong"});
            pipe.write_all(format!("{ack}\n").as_bytes()).unwrap();
            if !immediate_close {
                // Model the normal peer retaining the reply until the client reads.
                let _ = FlushFileBuffers(handle);
            }
            DisconnectNamedPipe(handle);
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let result = tauri::async_runtime::block_on(ping(&endpoint, Duration::from_secs(2)));
        result.unwrap();
        worker.join().unwrap();
    }
}
