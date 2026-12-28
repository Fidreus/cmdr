//! How long a permanent delete of a folder of small files takes on an SFTP server, by how many go at
//! once (`network.deleteConcurrency`) and how far away the server is. A measurement, run by hand,
//! never asserting a duration. The numbers and how they were taken: `docs/notes/overlapping-deletes.md`.
//!
//! ```bash
//! apps/desktop/test/sftp-servers/start.sh minimal
//! cargo test --release -p cmdr-operations --test backend_suites overlapping_delete_bench \
//!   -- --ignored --nocapture --test-threads=1
//! ```
//!
//! The distance is made here, by a relay that holds every byte for half a round trip each way
//! ([`far_away`]), so it needs no `netem`, which some kernels lack. At `0` there's no relay. Optional:
//! `CMDR_BENCH_FILES` (default 2,000), `CMDR_BENCH_REPS` (default 3), `CMDR_BENCH_RTT_MS` (default
//! `0,7,30`), and `CMDR_BENCH_AT_ONCE` (default `1,4,16,32`).

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{test_volume_id, wait_until_async};
use cmdr_fs::volume::Volume;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::host::credentials::InMemoryCredentials;
use cmdr_fs::volume::host::host_keys::InMemoryHostKeys;
use cmdr_operation_log::types::Initiator;
use cmdr_operations::testing::CollectorEventSink;
use cmdr_operations::{OperationEventSink, WriteOperationConfig};
use cmdr_sftp::volume::testing::{FIXTURE_PASSWORD, connect_fixture, fixture_params};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::network_safety_test_support::Registered;
use super::network_transfer_test_support::{clean_deep, place_on};
use super::suite_host::{APP_DELETES_AT_ONCE, AppWidths, set_delete_concurrency, suite_engine};

/// Bounds each delete, so a hang ends the run.
const DEADLINE: Duration = Duration::from_secs(1_200);

fn list(name: &str, default: &str) -> Vec<usize> {
    let text = std::env::var(name).unwrap_or_else(|_| default.to_owned());
    text.split(',').filter_map(|one| one.trim().parse().ok()).collect()
}

/// Passes on what it reads, each piece `delay` after it came in. Pieces travel side by side, as on a
/// long link: a slow one never holds up the next.
async fn relay(
    mut from: impl AsyncReadExt + Unpin + Send + 'static,
    mut to: impl AsyncWriteExt + Unpin + Send + 'static,
    delay: Duration,
) {
    let (send, mut on_its_way) = tokio::sync::mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>)>();
    tokio::spawn(async move {
        while let Some((due, bytes)) = on_its_way.recv().await {
            tokio::time::sleep_until(due).await;
            if to.write_all(&bytes).await.is_err() {
                return;
            }
        }
        let _ = to.shutdown().await;
    });
    let mut piece = vec![0; 64 * 1024];
    while let Ok(read @ 1..) = from.read(&mut piece).await {
        let due = tokio::time::Instant::now() + delay;
        if send.send((due, piece[..read].to_vec())).is_err() {
            return;
        }
    }
}

/// A port on this machine that leads to `port`, `round_trip` away.
async fn far_away(port: u16, round_trip: Duration) -> u16 {
    let door = TcpListener::bind(("127.0.0.1", 0)).await.expect("a free port");
    let here = door.local_addr().expect("bound").port();
    tokio::spawn(async move {
        while let Ok((near, _)) = door.accept().await {
            let far = TcpStream::connect(("127.0.0.1", port)).await.expect("the fixture");
            for end in [&near, &far] {
                end.set_nodelay(true).expect("a socket option");
            }
            let ((near_in, near_out), (far_in, far_out)) = (near.into_split(), far.into_split());
            tokio::spawn(relay(near_in, far_out, round_trip / 2));
            tokio::spawn(relay(far_in, near_out, round_trip / 2));
        }
    });
    here
}

/// Seeds `files` small files over `near` and times their delete over `far`.
async fn one_run(near: &Arc<dyn Volume>, far: &Arc<dyn Volume>, dir: &Path, files: usize) -> Duration {
    // allowed-std-join: a bench's scratch folder
    let docs = dir.join("docs");
    near.create_directory(&place_on(&**near, &docs)).await.expect("mkdir");
    for n in 0..files {
        // allowed-std-join: a bench's scratch folder
        let file = place_on(&**near, &docs.join(format!("{n:05}.txt")));
        near.create_file(&file, b"a small file").await.expect("seed");
    }
    let server = Registered::new(far, "overlapping-delete-bench");
    let events = Arc::new(CollectorEventSink::new());
    let started = Instant::now();
    suite_engine()
        .delete_files_start(
            Arc::clone(&events) as Arc<dyn OperationEventSink>,
            vec![place_on(&**far, &docs)],
            WriteOperationConfig::default(),
            Some(test_volume_id(&server.id)),
            Initiator::User,
            None,
        )
        .await
        .expect("start the delete");
    wait_until_async(DEADLINE, "the delete", || {
        !events.complete.lock_ignore_poison().is_empty() || !events.errors.lock_ignore_poison().is_empty()
    })
    .await;
    let took = started.elapsed();
    assert!(events.errors.lock_ignore_poison().is_empty(), "it failed");
    assert_eq!(events.complete.lock_ignore_poison()[0].files_processed, files);
    server.leave();
    took
}

#[allow(clippy::print_stdout, reason = "a bench prints its numbers by design")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// allowed-out-of-lane-fixture-cell: a measurement that asserts no duration, run by hand
#[ignore = "a measurement, run by hand: needs apps/desktop/test/sftp-servers/start.sh"]
async fn overlapping_delete_bench_sftp() {
    let files = list("CMDR_BENCH_FILES", "2000")[0];
    let reps = list("CMDR_BENCH_REPS", "3")[0];
    let (near, dir) = super::sftp_test_support::fixture("overlapping-delete-bench").await;
    for round_trip in list("CMDR_BENCH_RTT_MS", "0,7,30") {
        let mut params = fixture_params("OPENSSH", 12480);
        if round_trip > 0 {
            params.port = far_away(params.port, Duration::from_millis(round_trip as u64)).await;
        }
        // The fixtures' own host has no settings, and the number under test is one.
        let account = InMemoryCredentials::new().with_entry(
            &params.credential_service(),
            Some(&params.username),
            &params.username,
            FIXTURE_PASSWORD,
        );
        let host = VolumeHost::builder()
            .host_keys(Arc::new(InMemoryHostKeys::new()))
            .credentials(Arc::new(account))
            .settings(Arc::new(AppWidths))
            .build();
        let far: Arc<dyn Volume> = Arc::new(connect_fixture(&host, params).await);
        for at_once in list("CMDR_BENCH_AT_ONCE", "1,4,16,32") {
            set_delete_concurrency(at_once);
            let mut took = Vec::with_capacity(reps);
            for _ in 0..reps {
                took.push(one_run(&near, &far, &dir, files).await);
            }
            took.sort();
            println!(
                "SFTP, round trip: {round_trip} ms, at once: {at_once} ({}), files: {files}, runs: {reps}, median {:.2?}, \
                 from {:.2?} to {:.2?}",
                far.max_concurrent_deletes(),
                took[took.len() / 2],
                took[0],
                took[took.len() - 1]
            );
        }
    }
    set_delete_concurrency(APP_DELETES_AT_ONCE);
    clean_deep(near.as_ref(), &dir).await;
}
