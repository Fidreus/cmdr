//! Measurement harness for the arena LOAD, phase by phase. `#[ignore]`d: it prints
//! numbers, doesn't assert, and needs a real index DB on disk.
//!
//! ```bash
//! # Cold, then warm: point it at a FRESH APFS clone (`cp -c`) of an index. A clone is
//! # a new file to the page cache, so its first load reads the SSD even though the
//! # original is warm, and the next load in the same process is the warm one.
//! cp -c index-root.db /tmp/x/index.db && cp -c index-root.db-wal /tmp/x/index.db-wal
//! CMDR_SEARCH_BENCH_DB=/tmp/x/index.db CMDR_SEARCH_BENCH_RUNS=2 \
//!   cargo test -p cmdr --lib --release -- --ignored --nocapture --exact search::bench_load::bench_load_phases
//!
//! # Try a reader pragma without a build per value:
//! CMDR_SEARCH_BENCH_READER_SQL="PRAGMA mmap_size = 4294967296" CMDR_SEARCH_BENCH_DB=... \
//!   cargo test ...same...
//! ```
//!
//! Findings: `docs/notes/search-cold-load-2026-12-02.md`.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use cmdr_index::ReadPool;

use super::index::{CHUNKS_PER_WORKER_OVERRIDE, READER_SETUP_SQL, load_search_index_timed};
use crate::pluralize::{pluralize, pluralize_with};

#[test]
#[ignore = "benchmark; needs CMDR_SEARCH_BENCH_DB pointing at a real index-*.db"]
#[allow(
    clippy::print_stderr,
    reason = "an ignored measurement harness prints its table to stderr for `--nocapture`; it never runs in the app or CI"
)]
fn bench_load_phases() {
    let Ok(db) = std::env::var("CMDR_SEARCH_BENCH_DB") else {
        eprintln!("CMDR_SEARCH_BENCH_DB not set; skipping");
        return;
    };
    let runs: usize = std::env::var("CMDR_SEARCH_BENCH_RUNS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(2);
    let setup = std::env::var("CMDR_SEARCH_BENCH_READER_SQL").ok();
    READER_SETUP_SQL.with(|sql| sql.borrow_mut().clone_from(&setup));
    let chunks_per_worker = std::env::var("CMDR_SEARCH_BENCH_CHUNKS_PER_WORKER")
        .ok()
        .and_then(|n| n.parse().ok());
    CHUNKS_PER_WORKER_OVERRIDE.set(chunks_per_worker);

    let opened = Instant::now();
    let pool = ReadPool::new(db.clone().into()).expect("open index DB");
    eprintln!(
        "\n{db} (reader SQL: {setup:?}, chunks a worker: {chunks_per_worker:?}), pool open {:.0?}",
        opened.elapsed()
    );
    for run in 1..=runs {
        let t = Instant::now();
        let (index, timings) = load_search_index_timed(&pool, &AtomicBool::new(false)).expect("load index");
        eprintln!(
            "  run {run}: {} in {:.2?} ({timings})",
            pluralize_with(index.len() as u64, "entry", "entries"),
            t.elapsed()
        );
    }
}

/// Rewrite a COPY of an index with `VACUUM`, at a page size of choice, and time it:
/// what changing an existing database's page size would cost, and the file to point
/// [`bench_load_phases`] at to see what it buys. The `sqlite3` CLI can't do this: the
/// index's name indexes use the `platform_case` collation only Cmdr registers.
///
/// ```bash
/// CMDR_SEARCH_BENCH_VACUUM_DB=/tmp/x/copy.db CMDR_SEARCH_BENCH_PAGE_SIZE=16384 \
///   cargo test -p cmdr --lib --release -- --ignored --nocapture --exact search::bench_load::bench_vacuum_copy
/// ```
///
/// ❌ Never point it at a live index: it rewrites the file in place.
#[test]
#[ignore = "benchmark; rewrites the database CMDR_SEARCH_BENCH_VACUUM_DB names"]
#[allow(
    clippy::print_stderr,
    reason = "an ignored measurement harness prints its table to stderr for `--nocapture`; it never runs in the app or CI"
)]
fn bench_vacuum_copy() {
    let Ok(db) = std::env::var("CMDR_SEARCH_BENCH_VACUUM_DB") else {
        eprintln!("CMDR_SEARCH_BENCH_VACUUM_DB not set; skipping");
        return;
    };
    let page_size: u32 = std::env::var("CMDR_SEARCH_BENCH_PAGE_SIZE")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(4096);
    let conn = cmdr_index::store::IndexStore::open_write_connection(std::path::Path::new(&db)).expect("open copy");
    let t = Instant::now();
    // A WAL database keeps its page size; only a rollback-journal VACUUM changes it.
    conn.execute_batch(&format!(
        "PRAGMA journal_mode = DELETE; PRAGMA page_size = {page_size}; VACUUM; PRAGMA journal_mode = WAL;"
    ))
    .expect("vacuum");
    let took = t.elapsed();
    let got: u32 = conn
        .pragma_query_value(None, "page_size", |r| r.get(0))
        .expect("page_size");
    let pages: u64 = conn
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .expect("page_count");
    eprintln!(
        "\n{db}: VACUUM at page size {got} took {took:.2?}, {}",
        pluralize(pages, "page")
    );
}
