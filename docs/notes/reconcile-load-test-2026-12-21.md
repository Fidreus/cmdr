# Reconcile cost budget under load (2026-12-21)

Step 1 of issue #1894: does a loaded Mac make the reconcile cost budget (`local_reconcile/cost_budget.rs`) refuse
healthy local subtrees, and is that disk throttling, CPU scheduling, or both? Canonical design context:
`crates/cmdr-index/src/indexing/reconcile/DETAILS.md` § "The reconcile cost budget".

## Verdict

**Confirmed: healthy local subtrees trip only under load, and it's both, with CPU scheduling the bigger lever.**

- **Quiet-ish machine (load ≈ 7): zero trips, zero timeouts** over all 1.17M directories, `~/projects-git` included.
- **CPU contention starves `Utility` and spares `UserInitiated`.** With 48 busy loops (load ≈ 200), a `Utility` walk
  read the same 46,978 directories in 340 s; a `UserInitiated` walk under the same kind of load read them in 19 s
  (17.5×, per-directory median ratio 10×). The `UserInitiated` run looked like an idle one (p99 3.2 ms, zero trips); the
  `Utility` run tripped four subtrees and hit one 15 s timeout within nine minutes. The reader thread was on-CPU for
  only ~4% of its read time while its CPU cost per read stayed at an idle-like 100–500 µs, so the time went to waiting
  for a core, not to work.
- **A disk-write flood slows both classes, `Utility` about 2× more.** Under four `dd` writers (~1–1.5 GB/s, which also
  evicts the metadata cache), a `UserInitiated` walk still tripped four subtrees and hit one timeout, and on the same
  28,403 directories `Utility` took 110 s against `UserInitiated`'s 56 s, with 703 slow reads against 167. That 2× gap
  is the size of the throttling effect; the rest is plain device contention that no QoS class escapes.
- **The incident's shape reproduced**: under load a `Utility` walk refused `projects-git/vdavid/cmdr` (19.3% of 327
  reads slow) and `projects-git/vdavid/infra` (37.7% of 151), plus package caches (`.bun`, `.npm`, `.cargo/registry`,
  `uv`, `pnpm/store`) and an Xcode SDK.

A relative baseline absorbs only the CPU half (§ "Replaying candidate policies"). Raising the walk's QoS would remove
most of the CPU half, but it trades away "yield to the UI" (`crates/cmdr-fs/src/thread_qos/mod.rs`), and it doesn't help
the disk half.

## Method

- Dev instance from the worktree (`pnpm dev --worktree <slug>`), with `CMDR_RECONCILE_LATENCY_SPIKE=1`,
  `CMDR_RECONCILE_LATENCY_SPIKE_DUMP=<file>`, and `CMDR_RECONCILE_QOS` (`utility` or `user-initiated`). The switches are
  documented in the reconcile `DETAILS.md` (§ "Measurement switches").
- One initial fresh scan (10.07M entries, 1.17M dirs, 208 s), then full reconciles triggered over Tauri IPC
  (`rescan_drive_index`; the MCP `indexing rescan` tool waits for a person to confirm). A restart after a cut-short
  reconcile starts a new full reconcile by itself ("a rescan in place was cut short"); C2 and D2 are those.
- Per-read numbers come from the dump; "slow" uses the then-shipped allowance (20 ms + 100 µs per entry); trips and
  timeouts are the `warn` lines. Load is `vm.loadavg` sampled every 10 s. Reader on-CPU share is `cpu_diagnostics` (10 s
  windows, thread `reconcile-read`) divided by the read wall time in the same window.
- Same-directory comparisons join two dumps by path. The walk's BFS order is stable, so even a run stopped early covers
  a prefix the full runs share.
- `sudo` needs a password here, so no `fs_usage`, `spindump`, or `purge`. Cache warmth wasn't controlled: every run
  after the first scan read a warm cache, except where the `dd` flood evicted it.
- Hardware and OS: Apple M3 Max (12P + 4E cores), 64 GB, macOS 27.2.1. `debug.lowpri_throttle_tier1_io_period_ssd_msecs`
  is 5.
- ⚠️ The machine was never idle. Other agents built and cloned worktrees all session (load 5–10 before the first run,
  and `cp -Rc` worktree warm-ups plus `pnpm check` runs during C1, C2, and D2). Every load figure includes them.

## Runs

Latencies are ms, over real (non-synthetic) reads. "Trips" are budget refusals, "TO" are 15 s timeouts.

- **A1, quiet, `Utility`** (load mean 6.6, max 10.7): full, 1,159,932 reads, 598 s. p50 0.16, p90 0.55, p99 2.77, p99.9
  21.9, max 5,609. Slow reads 38. Trips 0, TO 0.
- **B1, two clean `cargo build`s, `Utility`** (load mean 78.5, max 247.7): full, 1,143,590 reads, 1,154 s. p50 0.18, p90
  0.89, p99 10.04, p99.9 80.9, max 6,249. Slow reads 3,919. Trips 1 (`Library/pnpm/store`, 29 of 318 slow), TO 0. Reader
  on-CPU 20% overall, 5–10% in the slow stretches.
- **B2, two clean `cargo build`s, `UserInitiated`** (load mean 37.8, max 67.0): full, 1,161,184 reads, 569 s. p50 0.13,
  p90 0.51, p99 3.50, p99.9 22.3, max 5,957. Slow reads 71. Trips 0, TO 0. Reader on-CPU 37%. The builds were in a
  lighter phase than during B1, so B1 against B2 alone isn't a clean A/B; C1 against C2 is.
- **C1, 48 busy loops, `UserInitiated`** (load mean 182.5, max 272.4): full, 1,166,493 reads, 580 s. p50 0.16, p90 0.56,
  p99 3.22, p99.9 20.6, max 4,792. Slow reads 25. Trips 0, TO 0. Reader on-CPU 39%.
- **C2, 48 busy loops, `Utility`, CPU phase** (load mean ≈ 203): first 557 s of a walk, 70,445 reads (127 dirs/s against
  ~2,000 in C1). p50 1.20, p90 13.45, p99 81.1, p99.9 201, max 15,014. Slow reads 4,277 (6.1%). Trips 4
  (`.bun/install/ cache`, `.claude/projects/<cmdr>`, `.cargo/registry/src`, `.npm/_cacache/index-v5`), TO 1 (a
  200,000-entry scratch dir). Reader on-CPU 4%.
- **C2, continued, `Utility`, disk phase** (busy loops swapped for four `dd` writers; load ≈ 52, decaying from 160):
  next ~240 s, 54,293 reads. p50 0.31, p90 4.94, p99 32.8, p99.9 232, max 9,997. Slow reads 953. Trips 5
  (`.cache/uv/ archive-v0`, a scratch dir, `projects-git/vdavid/infra`, `projects-git/vdavid/cmdr`,
  `Library/pnpm/store`), TO 0. Reader on-CPU 4–11%.
- **D2, four `dd` writers, `UserInitiated`** (load mean 17.0, max 27.6): first 422 s of a walk, 103,885 reads, then
  someone switched indexing off in the dev window's settings, which ended the run. p50 0.37, p90 4.55, p99 37.9, p99.9
  266, max 15,005. Slow reads 1,801. Trips 4 (`Library/Caches/go-build`, `.claude/projects/<cmdr>`,
  `.cache/uv/archive-v0`, an Xcode SDK), TO 1 (the same 200,000-entry dir). Reader on-CPU 5%.

Same-directory pairs (joined by path):

- **C1 against C2-CPU** (46,978 dirs): 19.4 s against 340.4 s; p99 4.2 against 81.5; slow 0 against 2,853. Per-dir ratio
  p50 10.4, p90 147.
- **D2 against C2-disk** (28,403 dirs, both under the `dd` flood): 55.9 s against 109.6 s; p99 17.3 against 42.1; slow
  167 against 703. Per-dir ratio p50 1.40, p90 7.5.
- **A1 against D2** (41,075 dirs): 16.9 s against 155.6 s; slow 5 against 821. The disk flood alone costs a
  `UserInitiated` walk 9× on these directories.
- **A1 against B1 / B2** (full walks): total read time 425 s → 931 s (`Utility`) and → 427 s (`UserInitiated`).

## What this means for the design

- **A relative baseline handles CPU starvation, but not disk contention.** Starvation lifts the median (0.16 to 1.20
  ms); a write flood barely moves it (0.16 to 0.37 ms) while p99 goes from 2.8 to 38 ms, because only cache-missing
  reads pay. Those cluster in particular subtrees, which then look pathological next to their neighbors.
- **The 15 s timeout fires on healthy disks under load.** It hit the same 200,000-entry directory in C2 (`Utility`) and
  D2 (`UserInitiated`); the 2026-07-20 idle run already took 11 s on a 200,000-entry fixture. A big directory under load
  plus a fixed cap is a false "hung" verdict waiting to happen, so the timeout question in #1894 is real.
- **The incident's severity was not reproduced.** Its slow reads averaged 0.7–3.6 s; ours mostly averaged 50–430 ms at
  the trip (`Library/pnpm/store` in C2, at 1.4 s, is the exception). The same subtrees tripped, from milder reads.
- **Not measured**: thermal state, P/E-core placement of the reader, and a cold-cache run without the write flood.

## Replaying candidate policies

The dumps, replayed offline through the `CostBudget` rule with one part changed at a time. Trips on healthy subtrees, as
B1 / C2 (both phases) / D2; A1, B2, and C1 had none under any policy:

- Shipped at the time (20 ms fixed allowance): 1 / 9 / 4
- Slow also needs 50× the rolling median of cost over allowance (last 2,000 reads): 1 / 0 / 3
- The same at 125×: 0 / 0 / 2
- Subtree's slow share also needs 4× the walk's rolling slow share: 1 / 4 / 3
- Fixed allowance 100 ms: 0 / 0 / 1
- Fixed allowance 250 ms, 500 ms, or 1 s: 0 / 0 / 0

Re-reading helps too: of the 713 slow directories in C2's tripped subtrees, 7 were slow in A1, and 42 of the 644 that D2
also read were slow there, under a different load.

Limits: a refused subtree's remaining directories were never read, so the replay can't see them, and no run contained a
truly pathological subtree. The phone mount from the 2026-07-21 calibration listed 92 directories in 0.02 s in A1. Its
reads then took 0.7–4.4 s each, so 250 ms would still have caught it.
