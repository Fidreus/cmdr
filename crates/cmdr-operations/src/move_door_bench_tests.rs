//! How long a move takes to START through each of the two move starts (typed-core plan
//! TC2a's bound, `docs/specs/typed-core-plan.md` § 6): N runs each of a same-filesystem
//! move of a flat folder and a cross-filesystem move onto a real HFS+ image, the median of
//! the start's wall time and of its `StartClock` "since the start" at the last lap.
//! Ignored: it builds thousands of files and attaches a disk image, so it runs by hand, in
//! a release build:
//!
//! `cargo test --release -p cmdr-operations --lib move_door_bench -- --ignored --nocapture --test-threads 1`
//!
//! `CMDR_BENCH_RUNS`, `CMDR_BENCH_SAME_FS_FILES`, and `CMDR_BENCH_CROSS_FS_FILES` set the sizes
//! (20, 10,000, and 1,000). `CMDR_BENCH_DOORS` picks `local`, `router`, or both.
#![cfg(target_os = "macos")] // The cross-filesystem leg attaches an HFS+ image, which only macOS can.
#![expect(
    clippy::print_stderr,
    reason = "a by-hand harness: its numbers are what it's run for, on the terminal it's run in"
)]

use cmdr_fs::volume::root_volume_id;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::TestDir;
use cmdr_fs::testing::disk_images::{DiskImage, DiskImageSession, ImageSpec};
use cmdr_operation_log::types::Initiator;

use super::conflict_slot::ArmedConflict;
use super::event_sinks::OperationEventSink;
use super::testing::{TestOperationLog, TestOperations, app_path_of, app_paths_of};
use super::types::{
    ConflictInfo, DryRunResult, ScanProgressEvent, VolumeCopyConfig, WriteCancelledEvent, WriteCompleteEvent,
    WriteConflictResolvedEvent, WriteErrorEvent, WriteOperationConfig, WriteProgressEvent, WriteSettledEvent,
    WriteSourceItemDoneEvent,
};

/// One run's start wall time and the `StartClock` lap that ends the start (when the door has one).
type Run = (Duration, Option<Duration>);

fn env_number(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(default)
}

/// Collects the `move start:` lines the engine's `StartClock` logs.
struct LapLogger(Mutex<Vec<String>>);

impl log::Log for LapLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Debug
    }
    fn log(&self, record: &log::Record) {
        let line = format!("{}", record.args());
        if line.starts_with("move start:") {
            self.0.lock_ignore_poison().push(line);
        }
    }
    fn flush(&self) {}
}

fn laps() -> &'static LapLogger {
    static LOGGER: OnceLock<&'static LapLogger> = OnceLock::new();
    LOGGER.get_or_init(|| {
        let logger: &'static LapLogger = Box::leak(Box::new(LapLogger(Mutex::new(Vec::new()))));
        log::set_logger(logger).expect("one logger");
        log::set_max_level(log::LevelFilter::Debug);
        logger
    })
}

/// `"12.3ms"`, `"456.7µs"`, `"1.2s"`: a `Duration`'s debug text, back to a duration.
fn parse_duration(text: &str) -> Option<Duration> {
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let value: f64 = text[..split].parse().ok()?;
    let seconds = match &text[split..] {
        "ns" => value / 1e9,
        "µs" => value / 1e6,
        "ms" => value / 1e3,
        "s" => value,
        _ => return None,
    };
    Some(Duration::from_secs_f64(seconds))
}

/// The "since the start" of the lap that ends the start itself, `registering the operation`,
/// out of the lines one run logged. The op's own laps that follow it run on the worker.
fn last_since_start(lines: &[String]) -> Option<Duration> {
    let line = lines
        .iter()
        .rev()
        .find(|line| line.contains("registering the operation"))?;
    let inside = line.rsplit_once('(')?.1;
    parse_duration(inside.split(" since the start").next()?)
}

struct Settles(Mutex<bool>);

impl OperationEventSink for Settles {
    fn emit_progress(&self, _event: WriteProgressEvent) {}
    fn emit_complete(&self, _event: WriteCompleteEvent) {}
    fn emit_cancelled(&self, _event: WriteCancelledEvent) {}
    fn emit_error(&self, event: WriteErrorEvent) {
        eprintln!("error: {:?}", event.error);
    }
    fn emit_conflict(&self, _event: ArmedConflict) {}
    fn emit_conflict_resolved(&self, _event: WriteConflictResolvedEvent) {}
    fn emit_source_item_done(&self, _event: WriteSourceItemDoneEvent) {}
    fn emit_scan_progress(&self, _event: ScanProgressEvent) {}
    fn emit_scan_conflict(&self, _conflict: ConflictInfo) {}
    fn emit_dry_run_complete(&self, _result: DryRunResult) {}
    fn emit_settled(&self, _event: WriteSettledEvent) {
        *self.0.lock_ignore_poison() = true;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Door {
    Local,
    Router,
}

/// One run: `count` empty files in a fresh folder, moved to `landing` through `door`.
/// Answers the start's wall time and its last lap's "since the start".
async fn one_run(door: Door, count: usize, landing: &std::path::Path) -> Run {
    let dir = TestDir::new("move_door_bench");
    let big = dir.join("big");
    std::fs::create_dir_all(&big).expect("source folder");
    let files: Vec<PathBuf> = (0..count)
        .map(|i| {
            let path = big.join(format!("file-{i:06}.txt"));
            std::fs::File::create(&path).expect("a fixture file");
            path
        })
        .collect();
    let log = TestOperationLog::new("move_door_bench_log");
    let engine = TestOperations::journaling_into(&log);
    engine.register_local_root();
    let settles = Arc::new(Settles(Mutex::new(false)));
    let events: Arc<dyn OperationEventSink> = settles.clone();
    laps().0.lock_ignore_poison().clear();

    let begun = Instant::now();
    let started = match door {
        Door::Local => {
            engine
                .move_files_start(
                    events,
                    app_paths_of(&files),
                    app_path_of(landing),
                    WriteOperationConfig::default(),
                    vec![],
                    None,
                    Initiator::User,
                    None,
                    None,
                )
                .await
        }
        Door::Router => {
            engine
                .start_volume_move(
                    events,
                    root_volume_id(),
                    app_paths_of(&files),
                    root_volume_id(),
                    landing.to_string_lossy().into_owned(),
                    VolumeCopyConfig::default(),
                    Initiator::User,
                    None,
                )
                .await
        }
    };
    let wall = begun.elapsed();
    started.expect("the move starts");
    cmdr_fs::testing::wait_until_async(Duration::from_secs(600), "the move to settle", || {
        *settles.0.lock_ignore_poison()
    })
    .await;
    if std::env::var_os("CMDR_BENCH_LAPS").is_some() {
        for line in laps().0.lock_ignore_poison().iter() {
            eprintln!("LAP {door:?}: {line}");
        }
    }
    let since_start = last_since_start(&laps().0.lock_ignore_poison());
    (wall, since_start)
}

fn median(mut values: Vec<Duration>) -> Option<Duration> {
    values.sort();
    values.get(values.len() / 2).copied()
}

fn report(label: &str, door: Door, runs: &[Run]) {
    let ms = |d: Option<Duration>| d.map_or("-".to_owned(), |d| format!("{:.1} ms", d.as_secs_f64() * 1000.0));
    let walls = median(runs.iter().map(|run| run.0).collect());
    let laps = median(runs.iter().filter_map(|run| run.1).collect());
    eprintln!(
        "BENCH {label} via {door:?}: {} runs, median start wall {}, median `StartClock` since the start at the last lap {}",
        runs.len(),
        ms(walls),
        ms(laps)
    );
}

fn doors() -> Vec<Door> {
    match std::env::var("CMDR_BENCH_DOORS").as_deref() {
        Ok("local") => vec![Door::Local],
        Ok("router") => vec![Door::Router],
        _ => vec![Door::Local, Door::Router],
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "builds thousands of files; run by hand in a release build"]
async fn move_door_bench_same_filesystem() {
    let (runs, files) = (
        env_number("CMDR_BENCH_RUNS", 20),
        env_number("CMDR_BENCH_SAME_FS_FILES", 10_000),
    );
    // Interleaved, so drift in the machine's load lands on both doors alike.
    let mut results: Vec<(Door, Vec<Run>)> = doors().into_iter().map(|d| (d, Vec::new())).collect();
    for run in 0..=runs {
        for (door, collected) in &mut results {
            let landing = TestDir::new("move_door_bench_landing");
            let result = one_run(*door, files, &landing.join("dest")).await;
            // The first round warms the caches and isn't counted.
            if run > 0 {
                collected.push(result);
            }
        }
    }
    for (door, collected) in &results {
        report(&format!("same filesystem, files={files}"), *door, collected);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "attaches a real HFS+ disk image; run by hand in a release build"]
async fn move_door_bench_cross_filesystem() {
    let (runs, files) = (
        env_number("CMDR_BENCH_RUNS", 20),
        env_number("CMDR_BENCH_CROSS_FS_FILES", 1_000),
    );
    let session = DiskImageSession::acquire();
    let image = DiskImage::attach(&session, ImageSpec::Hfs).expect("attach an HFS+ image");
    let mount = image.volumes()[0].mount_point.clone();
    let mut results: Vec<(Door, Vec<Run>)> = doors().into_iter().map(|d| (d, Vec::new())).collect();
    for run in 0..=runs {
        for (door, collected) in &mut results {
            let landing = mount.join(format!("run-{door:?}-{run}"));
            let result = one_run(*door, files, &landing).await;
            if run > 0 {
                collected.push(result);
            }
        }
    }
    for (door, collected) in &results {
        report(&format!("cross filesystem, files={files}"), *door, collected);
    }
}
