//! One timed big-file push or pull through `SyncSession`, the code every Cmdr ADB
//! copy runs on, with LZ4 as the device allows or forced off. The numbers it
//! produced: `docs/notes/adb-sendrecv-compression-2026-10-30.md`.
//!
//! ```text
//! cargo run --release -p cmdr-adb --example sendrecv_timing -- <serial> push <local file> <remote path> [--no-lz4]
//! cargo run --release -p cmdr-adb --example sendrecv_timing -- <serial> pull <remote path> [--no-lz4]
//! ```
//!
//! Prints one line: the mode, whether LZ4 was on, the bytes, the seconds, and
//! MB/s (10^6). A push reads the whole file into memory before the clock starts
//! and times through the device's `OKAY`; a pull counts the decoded bytes and
//! keeps none, so only the link and the codec are on the clock. ❗ Release builds
//! only: a debug build is about 10x slower. Uses the local ADB server; it
//! touches nothing on the phone but the remote path.

use cmdr_adb::sync::SyncSession;
use cmdr_adb::{AdbEndpoint, DeviceFeatures};
use std::time::Instant;

const PUSH_SLICE: usize = 1024 * 1024;

fn say(line: &str) {
    std::io::Write::write_all(&mut std::io::stdout(), format!("{line}\n").as_bytes()).expect("stdout");
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let no_lz4 = args.iter().any(|a| a == "--no-lz4");
    let args: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--no-lz4").collect();
    let (serial, mode) = match args.as_slice() {
        [serial, mode, ..] => (*serial, *mode),
        _ => panic!("usage: <serial> push <local> <remote> | <serial> pull <remote> [--no-lz4]"),
    };

    let endpoint = AdbEndpoint::default_local();
    let mut features = DeviceFeatures::fetch(&endpoint, serial).await.expect("features");
    if no_lz4 {
        features.sendrecv_v2_lz4 = false;
    }
    let lz4 = features.sendrecv_v2 && features.sendrecv_v2_lz4;
    let mut session = SyncSession::open(&endpoint, serial, features)
        .await
        .expect("sync session");

    let (bytes, started) = match (mode, &args[2..]) {
        ("push", [local, remote]) => {
            let data = std::fs::read(local).expect("read the local file");
            let started = Instant::now();
            session.send_start(remote, 0o100_644).await.expect("SND2");
            for slice in data.chunks(PUSH_SLICE) {
                session.send_chunk(slice).await.expect("DATA");
            }
            session.send_finish(0).await.expect("DONE");
            (data.len(), started)
        }
        ("pull", [remote]) => {
            let started = Instant::now();
            session.recv_start(remote).await.expect("RCV2");
            let mut total = 0usize;
            while let Some(chunk) = session.recv_chunk().await.expect("DATA") {
                total += chunk.len();
            }
            (total, started)
        }
        _ => panic!("usage: <serial> push <local> <remote> | <serial> pull <remote> [--no-lz4]"),
    };
    let secs = started.elapsed().as_secs_f64();
    session.quit().await;
    say(&format!(
        "{mode} lz4={lz4} bytes={bytes} secs={secs:.3} mbps={:.1}",
        bytes as f64 / secs / 1e6
    ));
}
