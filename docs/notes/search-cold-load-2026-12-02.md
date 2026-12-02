# Search arena: where a cold load's time went (2026-12-02)

GitHub #1155: a cold arena load took 8–9 s on David's boot index, so most dialog opens waited. This note holds the
measurements behind the fix and behind leaving `mmap_size`, the page size, and the idle drop alone. The design they
justify lives in `apps/desktop/src-tauri/src/search/DETAILS.md` § "Loading in parallel" and § "One moment, eight
readers".

## Method

- **Database**: an APFS clone (`cp -c`) of David's prod `index-root.db` taken 2026-12-02 14:44, checkpointed into a
  standalone file: 1.33 GB, 324,286 pages of 4 KiB, 7,955,536 rows, ids 1–214,331,388 (so 27x sparser than dense).
- **Harness**: `search::bench_load::bench_load_phases` (`apps/desktop/src-tauri/src/search/bench_load.rs`), release
  build, which prints the same phase split the `Search index loaded` log line now carries.
- **Cold**: `purge` needs sudo, which this session didn't have. Instead every cold run reads a FRESH `cp -c` clone of
  the master. A clone is a new file to the unified buffer cache, so its pages aren't cached even though the master's
  are; the clone shares the master's blocks on the SSD, so the I/O pattern is the real file's. The second load in the
  same process is the warm one. Cross-check: the baseline below reproduces prod's own log (8.46–8.90 s cold, 1.82 s warm
  on a similar-size index, 2026-11-11/12).
- **Environment**: M3 Max, 64 GB, macOS 27.2.1, Cmdr at `d34c2fa1c3` plus this change. The machine was NOT idle: other
  agent sessions were compiling, load average 25–200 over the session. Runs at load ~25–30 are the ones quoted below;
  the same configs at load ~100–200 ran 20–40% slower, with occasional 7–16 s outliers in which every worker stalled
  alike (device contention, not this code).

## Numbers (three cold + warm pairs each, load average ~25–30)

- **Before** (eight equal id ranges, `SELECT MIN(id), MAX(id)`): cold 8.28 / 8.59 / 16.70 s, warm 1.68–1.70 s. The
  bounds query alone took 4–5 s cold and 0.26 s warm. One range held 4,482,071 of the 7,955,536 rows (56%) and ran
  4.0–12.0 s; the other seven were done in under 3 s.
- **Bounds as two scalar subqueries**: 1–8 ms cold, ~60 µs warm. `SELECT MIN(id), MAX(id)` doesn't get SQLite's min/max
  shortcut (single-aggregate queries only), so `EXPLAIN QUERY PLAN` shows `SCAN entries USING COVERING INDEX idx_inode`.
- **Plus chunks shared by eight workers** (the fix, 64 a worker = 512 chunks, mmap off): cold 2.21 / 2.21 / 2.95 s, warm
  0.45–0.55 s. Merge 70–125 ms. Workers finish within ~0.4 s of each other.
- **Chunks a worker, swept** (at load ~100, mmap on): 8 a worker left two 1.7–1.9 M-row chunks and warm 0.63–0.94 s; 32
  gave warm 0.53–0.55 s; 64 gave warm 0.43–0.44 s. The densest stretch is a nearly solid run of ids (831,095 rows in an
  837,232-id chunk at 256 chunks), so only finer chunks split it.
- **`PRAGMA mmap_size = 4 GiB` on the load readers** (SQLite caps it at 2 GiB): cold 1.88 / 1.94 / 1.99 s, warm
  0.48–0.57 s. About 0.25 s off a cold load once the chunks balance it, nothing warm. Before the chunks it looked bigger
  (cold 2.9–5.6 s down to ~2.0 s at load ~100) because it eased the one overloaded worker.
- **`VACUUM` at 4 KiB pages** (defragments, 324,286 to 282,749 pages): cold 1.38–1.62 s, warm 0.44–0.49 s. The VACUUM
  took 27.4 s.
- **`VACUUM` at 16 KiB pages**: cold 1.62 / 2.41 / 3.52 s, warm 0.43–1.36 s: no better than 4 KiB, noisier. The VACUUM
  took 33.4 s.
- **Arena size** (`bench_arena_bytes`): 530.9 MB of heap for the 7.96 M rows (305.9 MB of rows, 225.1 MB of names and
  the child index), 70 B a row. The card's ~320 MB was a 5.4 M-row index.

## What that decided

- **Shipped**: the bounds fix and the chunked work queue. Cold 8.3–8.6 s to ~2.2 s, warm 1.7 s to ~0.5 s, on a machine
  under load. The new log line names every phase, so a slow load in a user's report says which one.
- **`mmap_size`: left off, a trade-off.** It buys ~0.25 s cold (2.2 to 1.9 s) and nothing warm. The cost is that an I/O
  error on a mapped page arrives as `SIGBUS`, a crash, instead of an `SQLITE_IOERR` the load reports. The readers close
  when the load ends, so memory isn't the concern. David's call; the bench's `CMDR_SEARCH_BENCH_READER_SQL` re-measures
  it without a build.
- **Page size: left at 4 KiB.** 16 KiB measured no faster, needs a 33 s `VACUUM` with the writer stopped on every
  existing index (WAL keeps its page size; only a rollback-journal `VACUUM` changes it), and the process-wide page-cache
  slab is sized in 4 KiB slots (`cmdr_fs::sqlite_util`'s `DB_PAGE_BYTES`), so bigger pages would fall out of it.
- **A periodic `VACUUM`: not now.** It buys ~0.7 s cold, costs 27 s of exclusive writer time per pass on this index, and
  churn fragments the file again. Worth revisiting only if cold loads creep back up.
- **The 30 s idle drop: unchanged.** A reopen now costs ~0.5 s warm (the page cache tends to hold the file for minutes
  after a load: prod's 13:03–13:07 loads were warm) and ~2.2 s cold. Keeping the arena longer would hold 531 MB to save
  that; not a clear win.
- **The mapped arena (#114)**: no longer needed to reach "results in about 2 s". It would remove the 531 MB and the load
  entirely, so it stays the memory answer, not the latency one.
