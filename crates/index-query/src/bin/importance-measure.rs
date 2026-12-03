//! Measure `importance.db` size + row count for a real index, exercising the SAME
//! walk + score + write path a live recompute uses (so the floored-skip and
//! trimmed-JSON storage shape are measured faithfully).
//!
//! Points at a REAL index DB READ-ONLY (WAL gives a consistent snapshot), writes a
//! fresh scratch `importance.db`, and prints the row count + file size. Reports
//! sizes only — never a folder name.
//!
//! ```text
//! cargo run -p index-query --bin importance-measure -- \
//!   <index.db> <home-or-mount-root> <local|listing-only> <out-importance.db>
//! ```
//!
//! `--last-used` times the Spotlight `kMDItemLastUsedDate` sample instead, at each cap
//! in `<caps>` (comma-separated), over `<rounds>` rounds that alternate the cap order
//! (ABC, CBA, …) so machine load spreads evenly. Each cap runs three ways per round:
//! the first `cap` folders that can score (what a pass samples), the first `cap` in
//! walk order floored or not (the pick before floored folders were skipped), and `cap`
//! spread evenly across the walk. Boot-disk index only.
//!
//! ```text
//! cargo run --release -p index-query --bin importance-measure -- \
//!   --last-used <index-root.db> <home> <rounds> <caps>
//! ```

use std::path::PathBuf;

use cmdr_index::importance::SignalSet;
use cmdr_index::importance::tooling::{SamplePick, measure_last_used_sample, recompute_index_to_db};

fn last_used(args: &[String]) {
    let [index_db, home, rounds, caps] = args else {
        eprintln!("Usage: importance-measure --last-used <index.db> <home> <rounds> <cap,cap,...>");
        std::process::exit(1);
    };
    let rounds: usize = rounds.parse().expect("rounds is a number");
    let caps: Vec<usize> = caps.split(',').map(|c| c.parse().expect("caps are numbers")).collect();
    let mut runs = Vec::new();
    for round in 0..rounds {
        let mut order = caps.clone();
        if round % 2 == 1 {
            order.reverse();
        }
        for cap in order {
            runs.push((SamplePick::FirstScorable, cap));
            runs.push((SamplePick::FirstAny, cap));
            runs.push((SamplePick::Spread, cap));
        }
    }
    let (total, costs) = match measure_last_used_sample(&PathBuf::from(index_db), home, &runs) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("sample failed: {e}");
            std::process::exit(1);
        }
    };
    println!("folders walked: {total}");
    for ((pick, cap), c) in runs.iter().zip(&costs) {
        println!(
            "pick={pick:?} cap={cap} queried={} under_home={} floored={} dated={} scored_reached={} ms={:.1} us_per_query={:.1}",
            c.queried,
            c.under_home,
            c.floored,
            c.dated,
            c.scored_reached,
            c.elapsed.as_secs_f64() * 1000.0,
            c.elapsed.as_secs_f64() * 1e6 / c.queried.max(1) as f64,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--last-used") {
        last_used(&args[2..]);
        return;
    }
    if args.len() != 5 {
        eprintln!(
            "Usage: {} <index.db> <home-or-mount-root> <local|listing-only> <out-importance.db>",
            args[0]
        );
        std::process::exit(1);
    }
    let index_db = PathBuf::from(&args[1]);
    let home = &args[2];
    let available = match args[3].as_str() {
        "local" => SignalSet::all(),
        "listing-only" => SignalSet::listing_only(),
        other => {
            eprintln!("availability must be 'local' or 'listing-only', got '{other}'");
            std::process::exit(1);
        }
    };
    let out_db = PathBuf::from(&args[4]);

    if !index_db.exists() {
        eprintln!("index DB not found: {}", index_db.display());
        std::process::exit(1);
    }
    // Start from a clean scratch store so the size reflects only this pass.
    for p in [
        &out_db,
        &out_db.with_extension("db-wal"),
        &out_db.with_extension("db-shm"),
    ] {
        let _ = std::fs::remove_file(p);
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let outcome = match recompute_index_to_db(&index_db, &out_db, home, available, now) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("recompute failed: {e}");
            std::process::exit(1);
        }
    };

    // Checkpoint the WAL into the main file so the size is the whole store.
    if let Ok(conn) = rusqlite::Connection::open(&out_db) {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
    let main_bytes = std::fs::metadata(&out_db).map(|m| m.len()).unwrap_or(0);
    let wal_bytes = std::fs::metadata(out_db.with_extension("db-wal"))
        .map(|m| m.len())
        .unwrap_or(0);

    let total = outcome.walk_and_score + outcome.write_and_flush;
    println!(
        "rows written (floored omitted): {} of {} folders walked",
        outcome.rows_written, outcome.folders_walked
    );
    let mb = |bytes: Option<u64>| match bytes {
        Some(b) => format!("{:.1} MB", b as f64 / 1e6),
        None => "unavailable on this platform".to_string(),
    };
    println!(
        "walk memory (phys_footprint growth): {}",
        mb(outcome.walk_footprint_bytes)
    );
    println!(
        "whole-pass memory (phys_footprint growth): {}",
        mb(outcome.pass_footprint_bytes)
    );
    println!(
        "importance.db size: {main_bytes} bytes ({:.1} MB)",
        main_bytes as f64 / 1e6
    );
    println!("  wal remaining: {wal_bytes} bytes");
    println!(
        "full-pass wall clock: {:.2?} (walk+score {:.2?}, write+flush {:.2?})",
        total, outcome.walk_and_score, outcome.write_and_flush
    );
}
