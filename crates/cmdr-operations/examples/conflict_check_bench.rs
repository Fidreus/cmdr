//! Times the transfer dialog's whole conflict check (`Operations::scan_volume_for_conflicts_within`)
//! for every name in a source folder against a destination folder, both on the local disk, with
//! the production budget. Dev-only; the numbers live in `crates/cmdr-operations/DETAILS.md`
//! § "The pre-flight conflict check".
//!
//! ```sh
//! cargo run --release -p cmdr-operations --example conflict_check_bench -- <source-dir> <dest-dir> [runs]
//! ```
//!
//! The source leg stats every path here (no pane holds the folder), so it prices the worst case
//! of that leg; in the app a watched pane answers it from its listing.

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a measurement harness prints its measurements"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "a native harness timing wall-clock runs; it never builds for the browser, where `std`'s clock panics"
)]

use cmdr_fs::testing::test_volume_id;
use std::path::Path;
use std::time::{Duration, Instant};

use cmdr_fs::app_path::AppNameBuf;
use cmdr_fs::deadline::Deadline;
use cmdr_operations::testing::{TestOperations, app_paths_of};
use cmdr_operations::{CONFLICT_CHECK_BUDGET, SourceItemInput};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(source), Some(dest)) = (args.first(), args.get(1)) else {
        eprintln!("usage: conflict_check_bench <source-dir> <dest-dir> [runs]");
        std::process::exit(2);
    };
    let runs: usize = args.get(2).map_or(3, |r| r.parse().expect("runs"));

    let mut items = Vec::new();
    let mut paths = Vec::new();
    for entry in cmdr_fs::dir_read::read_dir(source).expect("the source folder lists") {
        let entry = entry.expect("a source entry");
        let name = AppNameBuf::from_native_os(entry.file_name_ref()).expect("one plain name");
        items.push(SourceItemInput {
            name: name.wire().into_owned(),
            size: 0,
            modified: None,
            is_directory: false,
        });
        paths.push(Path::new(source).join(entry.file_name_ref()));
    }
    let source_paths = app_paths_of(&paths);

    let engine = TestOperations::new();
    engine.register_local_root();

    let mut times: Vec<Duration> = Vec::with_capacity(runs);
    for run in 1..=runs {
        let started = Instant::now();
        let outcome = engine
            .scan_volume_for_conflicts_within(
                Deadline::new(CONFLICT_CHECK_BUDGET),
                format!("bench-{run}"),
                test_volume_id(&String::from("root")),
                items.clone(),
                dest.clone(),
                Some(test_volume_id(&String::from("root"))),
                Some(source_paths.clone()),
            )
            .await;
        let took = started.elapsed();
        match outcome {
            Ok(conflicts) => println!(
                "run {run}: {} item(s), {} collision(s) in {took:.1?}",
                items.len(),
                conflicts.len()
            ),
            Err(e) => println!("run {run}: couldn't answer after {took:.1?}: {e}"),
        }
        times.push(took);
    }
    times.sort();
    println!("median: {:.1?}", times[times.len() / 2]);
}
