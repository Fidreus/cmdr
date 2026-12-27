//! What typing pays while a drive is being indexed for the first time: a typed search of the whole drive
//! on 700,000 rows with a walk writing more, as it is and without its check for folders the arena lacks.
//! `#[ignore]`d: it prints numbers, doesn't assert.
//!
//! ```bash
//! # `cargo test`, ❌ not nextest, which stops a test after 8 s.
//! cargo test --release -p cmdr --lib -- --ignored --nocapture bench_typing_during_a_first_scan
//! ```
//!
//! Findings: `docs/notes/search-typing-during-first-scan-2026-12-26.md`.

use std::time::Instant;

use super::*;
use cmdr_index::store::IndexStore;
use rusqlite::{Connection, params};

const ROWS: usize = 700_000;
/// Rows a made-up folder holds, itself included: about what a boot disk averages.
const FOLDER_ROWS: usize = 10;
const FOLDERS_IN_A_GROUP: usize = 100;
/// What the walk writes: this many folders, this often (about 40,000 rows a second).
const FOLDERS_A_COMMIT: usize = 400;
const COMMIT_EVERY: Duration = Duration::from_millis(100);
/// The dialog's pause after the last key is longer, so an arena is behind by at least this.
const BETWEEN_SEARCHES: Duration = Duration::from_millis(300);
const SEARCHES: usize = 15;

/// Lists folders the way a walk does, `sizes_are_in` saying whether their stats rolled up.
struct Walk {
    conn: Connection,
    group: i64,
    folders: usize,
    /// The folders known by name alone.
    unlisted: Vec<(i64, usize)>,
}

impl Walk {
    fn on(bench: &Bench) -> Self {
        let db = bench.data.path().join(format!("index-{VOLUME_ID}.db"));
        let conn = IndexStore::open_write_connection(&db).expect("write connection");
        conn.execute("UPDATE entries SET listed_epoch = 1 WHERE id = 1", [])
            .expect("list the root");
        conn.execute("UPDATE dir_stats SET min_subtree_epoch = 0 WHERE entry_id = 1", [])
            .expect("the root isn't covered whole");
        Self {
            conn,
            group: 1,
            folders: 0,
            unlisted: Vec::new(),
        }
    }

    fn row(&self, parent: i64, name: &str, folder: Option<bool>) -> i64 {
        let id = IndexStore::insert_entry_v2(
            &self.conn,
            parent,
            name,
            folder.is_some(),
            false,
            Some(4096),
            Some(4096),
            Some(1_700_000_000),
            None,
        )
        .expect("insert a row");
        if let Some(listed) = folder {
            self.conn
                .execute(
                    "UPDATE entries SET listed_epoch = ?2 WHERE id = ?1",
                    params![id, i64::from(listed)],
                )
                .expect("list a folder");
        }
        id
    }

    /// List a folder: its files, and its own mark.
    fn list(&self, folder: i64, n: usize, sizes_are_in: bool) {
        for file in 1..FOLDER_ROWS {
            self.row(folder, &format!("file-{n:08}-{file:02}.txt"), None);
        }
        self.conn
            .execute("UPDATE entries SET listed_epoch = 1 WHERE id = ?1", params![folder])
            .expect("list a folder");
        if sizes_are_in {
            self.conn
                .execute(
                    "INSERT OR REPLACE INTO dir_stats (entry_id, min_subtree_epoch) VALUES (?1, 1)",
                    params![folder],
                )
                .expect("roll up");
        }
    }

    /// One folder in fifty is known by name alone, and half of the earlier ones are listed now.
    fn write(&mut self, folders: usize, sizes_are_in: bool) {
        self.conn.execute_batch("BEGIN").expect("begin");
        for (folder, n) in self.unlisted.split_off(self.unlisted.len() / 2) {
            self.list(folder, n, sizes_are_in);
        }
        for _ in 0..folders {
            let n = self.folders;
            if n.is_multiple_of(FOLDERS_IN_A_GROUP) {
                self.group = self.row(1, &format!("group-{n:08}"), Some(true));
            }
            let folder = self.row(self.group, &format!("folder-{n:08}"), Some(false));
            if n.is_multiple_of(50) {
                self.unlisted.push((folder, n));
            } else {
                self.list(folder, n, sizes_are_in);
            }
            self.folders += 1;
        }
        self.conn.execute_batch("COMMIT").expect("commit");
    }
}

fn median(mut waits: Vec<Duration>) -> String {
    waits.sort_unstable();
    format!(
        "median {:.1?}, slowest {:.1?}",
        waits[waits.len() / 2],
        waits[waits.len() - 1]
    )
}

#[test]
#[ignore = "benchmark"]
#[allow(
    clippy::print_stderr,
    reason = "an ignored measurement harness prints its table to stderr for `--no-capture`; it never runs in the app or CI"
)]
fn bench_typing_during_a_first_scan() {
    for (shape, sizes_are_in) in [
        ("sizes rolled up as it goes", true),
        ("one long walk, nothing rolled up", false),
    ] {
        let bench = Bench::with(&drive_of(&[("t/x.txt", 1)]));
        bench.index_folder("t");
        let mut walk = Walk::on(&bench);
        walk.write(ROWS / FOLDER_ROWS, sizes_are_in);
        let whole = || typed(query("", "file-0000012"));

        let started = Instant::now();
        whole();
        eprintln!(
            "\n{shape}\n  the first search, with its load: {:.1?}",
            started.elapsed()
        );

        let stop = AtomicBool::new(false);
        let (mut without, mut with, mut asking) = (Vec::new(), Vec::new(), Vec::new());
        std::thread::scope(|scope| {
            let stop = &stop;
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let started = Instant::now();
                    walk.write(FOLDERS_A_COMMIT, sizes_are_in);
                    // allowed-test-sleep: the walk's pace is what's measured against.
                    std::thread::sleep(COMMIT_EVERY.saturating_sub(started.elapsed()));
                }
            });
            for _ in 0..SEARCHES {
                // allowed-test-sleep: the pause between two typed searches.
                std::thread::sleep(BETWEEN_SEARCHES);
                let marks = volumes::take_marks_for_test(&test_volume_id(VOLUME_ID));
                let started = Instant::now();
                whole();
                without.push(started.elapsed());
                volumes::mark_shown_beyond(&test_volume_id(VOLUME_ID), &marks);

                let started = Instant::now();
                whole();
                with.push(started.elapsed());

                let started = Instant::now();
                let asked =
                    bench
                        .index
                        .coverage(&test_volume_id(VOLUME_ID), ROOT, CoverageDimension::Listing, usize::MAX);
                asking.push(started.elapsed());
                assert!(asked.is_ok_and(|map| map.is_some_and(|map| !map.frontier.is_empty())));
            }
            stop.store(true, Ordering::Relaxed);
        });
        eprintln!("  typed, without the check: {}", median(without));
        eprintln!("  typed: {}", median(with));
        eprintln!("  the whole coverage question alone: {}", median(asking));
    }
}
