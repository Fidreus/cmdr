//! Times the local conflict scan (`Volume::scan_for_conflicts`, the transfer dialog's
//! destination leg) for every name in a source folder against a destination folder, so
//! the numbers in `crates/cmdr-local/DETAILS.md` § "The conflict scan" stay re-runnable
//! against shipped code. Dev-only.
//!
//! ```sh
//! cargo run --release -p cmdr-local --example conflict_bench -- <source-dir> <dest-dir> [runs]
//! ```
//!
//! Prints each run's wall time and the collision count, then the median.

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a measurement harness prints its measurements"
)]

use std::path::Path;
use std::time::{Duration, Instant};

use cmdr_fs::app_path::{AppNameBuf, AppPathBuf};
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{SourceItemInfo, Volume};
use cmdr_local::LocalVolume;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(source), Some(dest)) = (args.first(), args.get(1)) else {
        eprintln!("usage: conflict_bench <source-dir> <dest-dir> [runs]");
        std::process::exit(2);
    };
    let runs: usize = args.get(2).map_or(5, |r| r.parse().expect("runs"));

    // The source items the dialog sends: one per top-level name, by app spelling.
    let mut items = Vec::new();
    for entry in cmdr_fs::dir_read::read_dir(source).expect("the source folder lists") {
        let entry = entry.expect("a source entry");
        let name = AppNameBuf::from_native_os(entry.file_name_ref()).expect("one plain name");
        items.push(SourceItemInfo {
            name: name.wire().into_owned(),
            size: 0,
            modified: None,
            is_directory: false,
        });
    }

    let dest = AppPathBuf::from_native(Path::new(dest)).expect("an absolute destination");
    let root = AppPathBuf::from_native(Path::new("/")).expect("the root");
    let volume = LocalVolume::local_folder_at("Bench", root, VolumeHost::detached());

    let mut times: Vec<Duration> = Vec::with_capacity(runs);
    for run in 1..=runs {
        let started = Instant::now();
        let conflicts = volume
            .scan_for_conflicts(&items, &dest)
            .await
            .expect("the scan answers");
        let took = started.elapsed();
        println!(
            "run {run}: {} item(s), {} collision(s) in {took:.1?}",
            items.len(),
            conflicts.len()
        );
        times.push(took);
    }
    times.sort();
    println!("median: {:.1?}", times[times.len() / 2]);
}
