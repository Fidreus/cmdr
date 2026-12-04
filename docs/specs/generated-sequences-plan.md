# Generated write-engine sequences: execution plan

Phase 1 of [#881](https://github.com/getcmdr/cmdr/issues/881), as David decided on 2026-12-04 (the issue's "Decided"
comment is the scope): generated operation sequences on `InMemoryVolume` pairs, a capability personality drawn per side
so every transfer route is reached, plus zip as a destination, zip edits, and moves out of a zip (an archive over an
`InMemoryVolume` parent). Judged by the safety oracle, failures shrink to a short sequence, it runs in the fuzz lane
plus a longer scheduled hunt, and every property has a failing mutant on record (#883, closed: the rule is live).

Out of scope, deliberately: crash-state enumeration (phase 2) and real `kill -9` (phase 3), which wait on this phase's
yield; the local-FS engine (`transfer/copy/`, `transfer/move_op/`, `transfer/copy_strategy.rs`: an `InMemoryVolume` has
no `local_path`, so `copy_between_volumes`' both-local shortcut never fires); journal undo through the operation log's
rollback planner (`rollback::Reversal`); trash, rename-as-op, bulk rename, and fresh compress; real backend code (SMB
bytes, MTP USB, WebDAV/S3 quirks), which stays on its Docker conformance and hardware tests.

Line numbers below were read on `ed81012491` and drift; symbol names are the anchor.

## Loud rules (read before touching anything)

1. **A finding is a bug, never a seed to tune away.** A program that loses or misplaces a user byte gets its own `bug`
   issue (labels per `docs/tooling/backlog-board.md`, plus `claude-created`, on the board), a red regression test in the
   owning module first (a plain `#[tokio::test]` beside the code, not only a seed), then the fix as its own commit. Copy
   the minimized input into `fuzz/seeds/write_sequences/` once it passes. Report every finding to the lead.
2. **❌ Never weaken an oracle clause to make a program pass.** If a clause is wrong (it flags behavior the docs call
   correct), stop and report it with the doc that says so: loosening a clause is loosening an allowlist and needs
   David's OK. Tightening is free.
3. **❌ Never produce a personality no real backend presents.** A capability combination that no backend has (MTP's
   sibling duplicates with an atomic replace rename) yields findings that aren't bugs. The decoder normalizes through
   one documented table (§ "Personalities"); a finding that needs an impossible combination is a decoder bug.
4. **Properties are `assert!`s that survive release settings**, ❌ never `debug_assert!`, and each message is the
   `expect` text of a mutant record. ❌ Never classify an outcome by string-matching a message: match typed variants
   (`WriteOperationError::NewDataKeptAt { .. }`, `CancelRollbackOutcome::RolledBack`). Enforced by `error-string-match`.
5. **The target lands WITH its mutant records.** `mutant-records` (in `--fast`) fails a property with neither a record
   nor an allowlist entry, and a new allowlist entry needs David's OK. So no commit adds `[[bin]] write_sequences`
   without its `write_sequences.mutants.json`.
6. **Determinism is a property of the harness.** Same input, same volume-call trace, same events, same final state.
   Anything that breaks it (a thread pool, wall-clock time, a random name the walk sorts by) is a harness bug to fix
   before hunting. A non-reproducible finding is worth a report, never a skipped assertion.
7. **Production code changes only through the seams this plan names** (new `InMemoryVolume` knobs, cfg widenings, a
   `fuzzing` feature, the barrier-interval knob, the fallback-runtime probe, and any seam a milestone proves it needs
   and says why). Every new seam is gated `any(test, feature = "testing")` (`crates/cmdr-fs/CLAUDE.md`), ❌ never
   `cfg(test)` alone. ❌ No `biased;` edits in `src/`: production keeps tokio's unbiased `select!`, and only the fuzz
   build seeds tokio's RNG (§ "Determinism"). Everything else under `src/` stays byte-identical outside bug fixes.
8. **Test data looks fake** (`/album/one.bin`, `test_share_1`), per `AGENTS.md`. Generated names come from a fixed pool.
9. **Foreground only.** Every command a subagent runs is foreground; a background run never wakes it.
10. **No milestone tags in code, comments, `reason` strings, test names, or `CLAUDE.md` text.** This file keeps its own.
    Before reporting: `rg -n '\b(M[0-9][a-z]?|Milestone\s*[0-9]|Phase\s*[0-9])\b' <touched paths>`.
11. **Checker cadence per `AGENTS.md`**: `pnpm check --fast && pnpm check svelte-tests-related`, `pnpm check clippy`,
    and the touched tests (`cargo nextest run -p cmdr-operations <filter>`). ❌ Never a local full `pnpm check`, ❌
    never `--include-slow`. A fuzz run is `pnpm check fuzz` with `CMDR_FUZZ_TARGETS=write_sequences` once that filter
    exists.

## The code the harness drives (fresh map)

### Entry points

- **Copy, move**: `Operations::start_volume_copy` and `start_volume_move` (`crates/cmdr-operations/src/routing.rs`),
  which resolve both sides through `OperationVolumes` and fork in `route_volume_copy` / `route_volume_move`:
  - a source a route serves (`RoutedKind::Archive`) reads through its `ArchiveVolume` (an extract); a MOVE out of one is
    the compound `route_archive_move_out` (`archive_edit/move_out.rs`: extract through the copy engine, then ONE
    `{ delete }` changeset over the sources that extracted with zero deep skips);
  - a destination a route serves as `RoutedKind::Archive` goes to `route_archive_copy_into_with_provenance`
    (`archive_edit/copy_into.rs`: one `{ add }` changeset; a move deletes its sources after the commit, only when
    nothing was skipped);
  - everything else reaches `copy_between_volumes` (`transfer/volume/copy.rs`) or the move facade
    (`transfer/volume/move.rs`), each a managed op (`spawn_managed`, lanes, admission, journal open and finalize).
- **The test engine routes both zip shapes**: `host::testing::FakeVolumes::route(under, RoutedKind::Archive, volume)`
  makes `resolve` answer `routed: Some(Archive)` for every path strictly under `under`, which is exactly what both forks
  read. Its `path_is_inside_archive` / `path_crosses_archive_boundary` always answer `false` and `forget_archive_index`
  is a no-op (verified by reading `host/testing.rs`), so the harness re-routes after every step that edits a zip (§ M5
  Landmines).
- **Zip edits**:
  `testing::archive_edit_start(engine, events, ArchiveEditRequest { archive_path, parent_volume_id, changeset, .. }, interval)`
  and `testing::route_archive_delete` (`archive_edit/driver.rs`). `engine.rs::apply_local_or_remote` takes the remote
  path when the parent (a plain `get` of `parent_volume_id`) answers `supports_local_fs_access() == false`, which is
  `InMemoryVolume`'s default (review: the gate is that answer, not `local_path`). Then every existing-archive edit runs
  `engine::run_managed_edit` → `remote.rs::pull_apply_upload_swap`: pull to a local `ScratchDir` working copy, apply on
  the blocking pool (`spawn_blocking`), upload to a `<archive>.cmdr-tmp-<uuid>` sibling, swap. ❗ So a zip step does
  real disk I/O and leaves the async runtime; see § "Determinism". ❌ Never draw `with_local_fs_access` on a zip's
  parent: the local arm runs the mutator on `archive_path` as a HOST path.
- **Volume delete**: the managed start is `Operations::delete_files_start(events, sources, config, Some(volume_id), ..)`
  (`write_start.rs`), which reaches `start_volume_delete` over `FakeVolumes` (review: verified; it does route, so no
  inner-driver fallback is needed). ❗ It defaults a `None` id to `"root"`, and `FakeVolumes::local_disk_id` answers
  `"root"` by default, so a side registered as `"root"` takes `local_delete_start`: `std::fs` on the REAL disk. Side ids
  are `test_side_a` / `test_side_b`, and the harness asserts `local_disk(id).is_none()` for both at setup. An in-zip
  delete through this start asks `path_is_inside_archive` (`FakeVolumes`: always `false`) and is refused as a routed
  write, so zip deletes go through `route_archive_delete`.

### How the engine picks a route per volume pair

- `copy_volumes_with_progress` (`transfer/volume/copy.rs`): `transfer_concurrency(source, dest)` (both
  `operations_are_local()` → the smaller `max_concurrent_ops()`; one remote side → only its cap; clamped at
  `MAX_TRANSFER_CONCURRENCY`), then `use_concurrent_path = source_paths.len() >= 3 && concurrency > 1` picks the
  concurrent driver (`copy_concurrent*.rs`) over the serial one (`copy_serial.rs`). ONE `merge_ctx::FileWindow` per op.
  A directory onto a directory merges (`merge.rs`); a compressed-tar/7z source takes `sequential_extract.rs`.
- Per file (`stream_pipe.rs`, `strategy.rs::copy_single_path`): `server_side_copy::try_server_side_copy` asks
  `Volume::may_copy_on_server_from` (default: the very same instance AND `supports_copy_within`); otherwise it streams.
  Staging is `staged_write::resolve_staging(requested, write_is_single_shot || publishes_writes_whole)`.
- Landing (`staged_write_landing.rs::land`): a file→file Overwrite (`LandingName::ReplacesOriginal`) takes
  `replace_in_one_step` when `supports_atomic_replace_rename()`, else `swap_through_an_aside` (original aside under a
  record, temp onto the name, aside deleted). A failure after the way was cleared keeps the temp as the only copy and
  rescues it to ` (recovered)`, reported as `WriteOperationError::NewDataKeptAt { path, kept_at, .. }`
  (`types/errors.rs`, `transfer/recovered_name.rs`). Whole-publish destinations write in place (`Replaces::InPlace` →
  `SingleShot(ClaimedByTheCaller)`).
- Move (`transfer/volume/move.rs`): `Arc::ptr_eq(source, dest)` → `move_within_same_volume` (`move_same.rs`:
  rename-merge, or the copy-then-delete engine when any source's `Volume::rename_work` answers `CopyThenDelete`);
  otherwise `move_cross.rs` copies, then `source_sweep.rs` deletes the copy's LEDGER (never the tree), behind
  `held_sweeps.rs`' barrier.
- ❗ **A pair the volume engine never sees in production is not a route to test.** `copy_between_volumes` hands any pair
  whose both sides have a `local_path` to the local engine (`native_roots`), so in the app a Local-backend side reaches
  the volume engine only opposite a remote one. The doubles have no `local_path`, so nothing stops the harness from
  running Local→Local (or a same-volume Local pair) through the volume engine, and a finding there is no user's bug. §
  "Personalities" forbids those pairs (review: added).

### `InMemoryVolume` knobs (`crates/cmdr-fs/src/volume/in_memory.rs`, `in_memory/volume_impl.rs`)

Exist today: `with_renames_by_copy` (`rename_work` → `CopyThenDelete`, `rename` → `NotSupported`), `with_whole_publish`,
`with_cut_off_writes_landing_late` (only the answer; the cell plants the late partial itself,
`staged_write_tests.rs::a_cut_off_upload_that_lands_after_the_abandon_is_taken_on_the_recheck`),
`with_continuable_writes` (a failed write leaves its partial at the name), `with_delete_failing`,
`with_rename_failing(err)`, `set_rename_to_failing(path)`, `set_stat_failing(path)`, `with_sibling_duplicates_allowed`
(MTP), `with_composed_new_names`, `with_unknown_length_writes`, `with_connection_state`, `with_backend_kind`,
`with_capacity`, `with_links`, `set_modified_at`, `with_space_info`. Listings sort; streams chunk at
`IN_MEMORY_STREAM_CHUNK_SIZE` (64 KiB); a write buffers and creates the file at the end.

Missing, so some routes are unreachable today (gaps M1 closes):

- **No `supports_atomic_replace_rename`**: the trait default `false` holds, so `replace_in_one_step` (and #445's cases)
  never run on the double. `OutageVolume::replace_atomically` has it, but only behind the outage wrapper.
- **No `supports_copy_within`**: server-side copy never runs on a plain double. `OutageVolume::copy_on_the_server` has
  it.
- **No `write_is_single_shot`**: `OutageVolume::write_single_shot` has it.
- **Always `operations_are_local() == true` and `max_concurrent_ops() == 32`**: the one-remote-side cap and width-1
  (MTP-serial) windows are unreachable.

### Doubles and their gates

- `FaultyVolume` (`transfer/volume/faulty_volume_test_support.rs`, `any(test, feature = "testing")`, re-exported from
  `testing`): fails the Nth call to a named `FaultyOp`, or the Nth at one path. Per-op counters, no global count.
- `forward_volume_methods!`: the macro a new double builds its forwarding from. ❗ It has arms for about 37 of the
  `Volume` trait's ~131 methods (no `supports_atomic_replace_rename`, `supports_copy_within`, `copy_within`,
  `copy_on_server`, `may_copy_on_server_from`, `rename_work`, `cut_off_write_may_land_late`, `composes_new_names`,
  `backend_kind`, `continue_write_from_stream`, …), and an unlisted method silently takes the TRAIT DEFAULT (verified by
  reading the macro's arms at `ed81012491`). A wrapper built on it alone answers the engine with a different personality
  than the one drawn.
- `OutageVolume` (`transfer/outage_volume_test_support.rs`): ❗ `#[cfg(test)]` only (`transfer/mod.rs`), so a
  `testing`/`fuzzing` build can't reach it. `wrap(Arc<InMemoryVolume>, lane)`, `go_away`, `become_reachable`,
  `drop_at_write(n)`, `drop_at_rename(n, side)`, `hang_reconnects`, `serve_as(kind)` (default `BackendKind::Smb`), and
  more. ❗ It is an SMB-shaped double, not a transparent wrapper: it answers `supports_atomic_replace_rename`,
  `supports_copy_within`, and `write_is_single_shot` from its OWN flags (`replace_atomically`, `copy_on_the_server`,
  `write_single_shot`), owns its `lane_key`, and doesn't override `operations_are_local` (trait default `false`),
  `publishes_writes_whole`, `cut_off_write_may_land_late`, `composes_new_names`, `supports_unknown_length_writes`, or
  `rename_work`, so the inner volume's knobs for those vanish under it (verified by reading
  `outage_volume_test_support_impl.rs`; review: the plan composed knobs under it as if they forwarded).
- **Decision (lead, 2026-12-04): `OutageVolume` gains an opt-in transparent mode**
  (`OutageVolume::forwarding(inner, lane)`): every `Volume` method and capability answer comes from the inner volume,
  and the wrapper only adds the outage (`go_away`, `become_reachable`, `hang_reconnects`, the drops). **Why**: outages
  then apply to every personality the table draws, with no second table of rows the SMB shape happens to match. `wrap`
  stays exactly as it is, so every existing SMB-shaped cell keeps its routes: the opt-in is the only thing that makes it
  forward (a blanket forward would flip `operations_are_local` to the inner's `true` under every existing outage cell).
  In forwarding mode the SMB arming calls (`replace_atomically`, `write_single_shot`, `copy_on_the_server`, `serve_as`)
  panic, since the inner's knobs own those answers. It still owns its `lane_key` in both modes: the outage wait joins by
  lane, and the lane is the session the outage drops. It forwards through the same full forward `ScriptedVolume` uses (§
  "Interrupts").
- Clocks (review: corrected; `crate::rt::Instant` is `std`'s, per `rt.rs`): the outage WAIT runs on tokio's clock
  (`crate::rt::time::{now, sleep_until, timeout}` in `volume_outage.rs`), so a paused clock drives it; the give-up
  memory (`Outage::gave_up_at`, `gave_up_on`'s `since(gave_up_at) < budget`) is the real `std` clock, which in a short
  run always reads "just now". Deterministic within one input, but not virtual time.
- `OutagePolicy` lives on `WriteOperationState` (`with_outage_policy`); a managed start builds its own state with
  `OutagePolicy::default()`, and no start takes a policy. Under the paused clock the default budget elapses in virtual
  time anyway, so the harness needs no policy seam (review: the plan assumed one).
- `ConflictResponderSink` (`transfer/conflict_responder_test_support.rs`): `#[cfg(test)]`, built from a
  `WriteOperationState`, so it suits the inner-driver style only. The harness's sink answers through
  `Operations::resolve_write_conflict(op_id, conflict_id, resolution, apply_to_all)` on `emit_conflict(ArmedConflict)`.

### How a test drives an operation today

- **Inner driver** (`safety_grid_tests.rs`, `safe_replace_grid_tests.rs`): build an `InMemoryVolume` pair, a state from
  `TestOperations::new_operation_state(Duration::ZERO)` (a zero interval is load-bearing: it makes every file emit
  progress), call `copy_volumes_with_progress` / `move_volumes_with_progress` directly, cancel from a sink
  (`CancelOnFirstProgressSink` → `engine.cancel_write_operation(&id, false)`), assert through
  `safety_oracle::assert_operation_was_safe`.
- **Managed start** (`archive_edit/*_tests.rs`): `TestOperations`, register volumes in `engine.volumes()`, start, then
  `wait_until_async` for a terminal event on a `CollectorEventSink`.
- **Decision: the harness drives managed starts.** **Why**: they run what a click runs (routing, both zip forks,
  admission, the settle contract, cancel and rollback through `cancel_write_operation`), and they are the only way the
  zip routes are reached at all. The inner drivers skip exactly the seams where a sequence can go wrong between steps.
- After a terminal event, the harness awaits `emit_settled`, then `engine.leftover_cleanups_settled()`
  (`state/controls.rs`): a stop's cleanup and a late-landing recheck run in the background, and a snapshot taken before
  them reads half a cleanup.

### Cancel, pause, rollback, conflict seams

- `Operations::cancel_write_operation(&OperationId, rollback: bool)`, `cancel_all_write_operations()` (no rollback
  flag), `testing::pause_write_operation` / `resume_write_operation`, `resolve_write_conflict`. Cancel keeps copied
  files; Rollback verifies each entry before acting (`reversal.rs`); cancel beats pause.
- Terminal events: `emit_complete`, `emit_cancelled(WriteCancelledEvent { rollback: CancelRollback, .. })` (outcome
  `CancelRollbackOutcome::{NotRolledBack, RolledBack, PartiallyRolledBack}`, plus `staged_leftovers` and
  `OriginalsStillInPlace`; field shapes to confirm in `types/events.rs`), `emit_error(WriteErrorEvent)`; then
  `emit_settled` exactly once (`types/events.rs` § `WriteSettledEvent`, which also covers a panicked op).
- ❗ A sink must answer or forward every prompt (`emit_conflict`, `emit_sources_gone`, the Locked-items ask): an
  unanswered one parks the op for good.
- The in-flight ledger runs unpersisted under `TestOperations::new()` (no `claim_ledger`): `in_flight_landing.rs`'
  `hold_aside` / `hold_for_landing` then answer `Ok(None)`, so `LandingNotRecorded` is unreachable here by design. That
  path belongs to phase 2.
- `WriteSettledEvent` carries only `operation_id`, `operation_type`, and `volume_id`: no panic outcome. A panicked op
  settles (`WriteSettledGuard`'s `Drop`) with no terminal event
  (`settle_event_tests.rs::settled_fires_on_panic_unwind`).
- Leftovers and kept items are reported in GROUPS, not by path:
  `StagedLeftovers { fate, count, example_name, volume_name }` (`types/leftovers.rs`) in
  `CancelRollback.staged_leftovers` and `NewFilesKept.kept`; `OriginalsKeptAside.recovered` and
  `CancelRollback.recovered` are `RecoveredOriginal` lists; `NewDataKeptAt` names one `kept_at`. `WriteCompleteEvent`
  reports what a move left (`appeared_during_move`, `locked_kept`, `top_level_skipped`, `files_skipped`), and a move
  never completes with `durability_unconfirmed`.

### The oracle today

`transfer/volume/safety_oracle.rs` (`any(test, feature = "testing")`, re-exported as `SafetySpec`,
`assert_operation_was_safe`): three clauses over a FIXED spec the cell writes by hand. Clause 1: every source content
survives on either side (searched by content, fixture contents unique). Clause 2: listed deliveries at their paths.
Clause 3: listed dest-only files byte-identical. It can't judge a generated program: it needs a spec per program, it
counts a byte under a scratch name (`<name>.cmdr-tmp-<uuid>`, `cmdr_fs::staging::names`) or a ` (recovered)` name as
safe whether or not anything told the user, it never checks that a copy left its source alone, and it knows nothing of
zip entries. `transfer/volume/CLAUDE.md` makes it the one statement of data safety ("Assert it through
`safety_oracle.rs`, ❌ never inline"), so the generalization grows it in place.

### The fuzz lane and property mutants

- `fuzz/` is its own workspace on the pinned nightly; every command passes `-O -a`; targets are thin calls into a
  crate's `fuzzing` seam behind a `fuzzing` feature; `fuzz/Cargo.lock` must stay in step with the root
  (`fuzz-lock-in-step`), and the root `[patch.crates-io]` doesn't reach it (`fuzz/CLAUDE.md`). `fuzz-compile`
  type-checks every target on stable on the landing Rust lane.
- `desktop-rust-fuzz.go` builds EVERY target (`cargo fuzz build -O -a`, no target named) and runs each for
  `CMDR_FUZZ_SECONDS` (default 60), with `-timeout=20` and `-max_len` only from `fuzzTargetMaxLen`; there is no
  per-target filter today. CI: `slow-checks.yml` job `fuzz`, nightly 03:00 UTC, `CMDR_FUZZ_SECONDS=1200`,
  `timeout-minutes: 300`, 13 targets. ❗ It's FULL: the 2026-12-04 run took 264 of its 300 minutes (run 47262890154,
  `gh run view --json jobs`), so one more 20-minute target plus a cmdr-operations ASan build can't join it. Its corpus
  cache restores by the prefix `fuzz-corpus-`, so any new cache key starting with that prefix would be restored INTO it.
- `desktop-rust-property-mutants` (job `property-mutants`, `timeout-minutes: 90`, no build cache on purpose) took 69.5
  minutes on the same night for 46 fuzz records plus the Kani and Shuttle ones. Per record it applies the one-line edit
  in a mirror, rebuilds the target under ASan, and runs the record's input once; before any mutant it runs every
  record's input on the clean tree, which must pass. A `cargo fuzz` build is a release build (no incremental), so each
  cmdr-operations record recompiles that whole crate (~94k non-test lines, plus the `testing` code `fuzzing` pulls in).
- Property mutants (`scripts/check/checks/DETAILS.md` § "Property mutants"): a `fuzz:<target>` property needs one record
  per assertion in `fuzz/fuzz_targets/<target>.mutants.json` with `file`/`find`/`replace`, an `input` in
  `fuzz/seeds/<target>/` (or `large-seeds/`), and the `expect` text the failure prints. The slow half rebuilds the
  mutated crate under the sanitizer per record (about 25 s each for the small crates; cmdr-operations is far bigger,
  unmeasured).

## Decision: how it runs

- **A cargo-fuzz target, `write_sequences`, in the existing lane.** **Why**: coverage feedback is what finds an ordering
  nobody wrote (a rename-refusing personality, an Overwrite clash, and a rollback at the seventh call reach a landing
  arm no random program hits by chance); the lane already has seeds, a grown corpus cached across runs, artifact upload,
  and the reproduce loop; and `property-mutants` already has a `fuzz` kind whose catching inputs double as the corpus's
  coverage witness.
- **Not proptest as the hunter.** It has no coverage feedback, and the property-mutants rule has no proptest kind
  (adding one is a new `propertyKind` plus records nobody asked for). What proptest does better, structural shrinking,
  the harness gets from a small structural shrinker over the decoded `Program` (M6a).
- **Plus a nextest replay of the committed seeds**, in `cmdr-operations`' own tests. **Why**: the fuzz lane is nightly
  and CI-only; the replay makes every seed (each a past finding or a coverage witness) a regression on every land, and
  it hosts the route-coverage witness. **Decision (lead, 2026-12-04): the replay asserts only the oracle's VERDICT**
  (every clause passes, on every run), never trace-digest equality, so it can't flake on tokio's unseeded RNG; exact
  trace determinism is checked only in the seeded fuzz build (§ "Determinism", last bullets). These are example tests,
  so they carry no mutant records.
- **The longer scheduled hunt**: the same nightly job, run five hours long once a week (§ "Decision: the CI budget").

## Decision: the CI budget

- **Mutants: one source-edit rebuild each, in a job of their own.** The lead asked for one build with the mutants picked
  at runtime (an env var compiled into the fuzz build only) if the property-mutants contract can take it honestly. It
  can't. **Why**: (1) a record is proof only because the runner edits the REAL line and `mutant-records` fails the day
  that `find` stops occurring; a runtime switch is a second, hand-written copy of the buggy behavior beside the real
  code, so the real line can be rewritten until the property no longer guards it while the switched copy still "gets
  caught": exactly the rot the rule exists to stop. (2) It plants mutant branches in production `src/` files (loud
  rule 7) and in the build the nightly hunts with. (3) An input-level switch is out on its own: libFuzzer would flip it
  and report the mutant as a finding. So `fuzz:write_sequences`' records run in a new nightly job,
  `property-mutants-write-sequences` (`CMDR_MUTANT_PROPERTIES=fuzz:write_sequences`, a filter M6a adds; the existing job
  sets `CMDR_MUTANT_SKIP_PROPERTIES=fuzz:write_sequences`, so its 69.5 of 90 minutes don't move). Cap: at most 12
  records (one per oracle message), `timeout-minutes: 120`; M6b measures the per-record rebuild and, if 12 don't fit in
  100 minutes, tries `CARGO_INCREMENTAL=1` for this job's builds (the same code compiled incrementally: still the real
  edit, so still honest) before raising the cap, which needs the lead.
- **Nightly fuzz: its own job, 30 minutes of fuzzing.** `fuzz-write-sequences` runs `CMDR_FUZZ_TARGETS=write_sequences`,
  `CMDR_FUZZ_SECONDS=1800` (a cold cmdr-operations ASan build plus 30 minutes plus `cmin` fits in 75 minutes); the
  `fuzz` job sets `CMDR_FUZZ_SKIP_TARGETS=write_sequences` and keeps its 264 minutes. The filter applies to the BUILD
  too (`cargo fuzz build -O -a <target>` per selected target), or the `fuzz` job would still pay for compiling
  cmdr-operations. Corpus cache prefix `fuzz-seq-corpus-` (❌ never `fuzz-corpus-…`: the `fuzz` job's restore prefix
  would pick it up and drop every other target's corpus).
- **Weekly hunt: the same job, 5 hours on Sundays.** A step picks `CMDR_FUZZ_SECONDS=18000` when the scheduled run falls
  on a Sunday (UTC) and 1800 otherwise (`workflow_dispatch` takes an input), and the job's `timeout-minutes` is 350
  (GitHub's hosted cap is 360; the timeout is only a cap, so the short nights don't pay for it). **Why one job** (review
  round 3: was a separate job and milestone): the hunt is the nightly with a longer clock, so one job keeps one corpus
  cache, one `report` wiring, and one `-max_total_time` budget to get right, and a second schedule in `slow-checks.yml`
  would fire every other job too.
- **Per-land replay: under 20 seconds, no nextest override.** `.config/nextest.toml` caps every test at 8 s, and the bar
  for an exception is high. At most 64 committed seeds, each under 150 ms per run in the dev profile; the replay is
  eight `#[test]` shards (`seed index % 8`), each about 2.5 s with its double run, so the whole replay costs under 20 s
  of nextest CPU and runs in parallel. The 8 s cap per shard is the alarm (❌ no timing assert in a test: it flakes on a
  loaded runner); M6a records each shard's time in `fuzzing/DETAILS.md`, and a seed that pushes a shard past 2.5 s gets
  a shorter program, not an override.
- **Input length**: `fuzzTargetMaxLen["write_sequences"]` is the decoder's `MAX_INPUT_LEN` (8 header bytes plus
  `MAX_STEPS × STEP_LEN` = 56), so libFuzzer never spends mutations on bytes the decoder ignores; a Go test reads the
  Rust constant from `program.rs` so the two can't drift.
- **Where the harness lives**: `crates/cmdr-operations/src/fuzzing/`, behind a new `fuzzing` feature that implies
  `testing` (it needs `TestOperations`, `FakeVolumes`, the doubles) and `tokio/test-util` (a paused clock). The crate
  dev-depends on itself with `fuzzing` on, as `cmdr-archive` does, so clippy lints it. The fuzz target is one call:
  `cmdr_operations::fuzzing::write_sequences(data)`.

## The input: bytes become a short program

### Shape

```
byte 0       layout selector (low 2 bits; append-only meaning, like `archive_index`'s FORMATS)
bytes 1-2    personality of side A (u16 LE)        bytes 3-4    personality of side B
byte 5       world: same-volume pair (bit 0), zip on none/A/B (bits 1-2), tree size class (bits 3-5),
             barrier interval ZERO/MAX (bit 6; § "Determinism"), bit 7 free
bytes 6-7    tree seed (u16 LE)
then         steps, STEP_LEN bytes each (6), at most MAX_STEPS (8); a partial trailing step is ignored
```

- **Every field reads modulo its range**, so every byte string decodes and no input is rejected. Bytes past
  `MAX_INPUT_LEN` (56) are ignored, and the lane caps `-max_len` there (§ "Decision: the CI budget"). ❗ A byte deleted
  inside the steps region RE-FRAMES every later step (each reads its six bytes from a shifted offset), which is why
  shrinking works on the decoded program and never on bytes (§ "Shrinking").
- **`Program::encode` is the inverse**, and `decode(encode(p)) == p` is a unit test over a generated set of programs.
  Seeds are written FROM programs listed in Rust (`fuzzing/seeds.rs`), and a test asserts each committed seed file
  equals `encode` of its listed program, so the corpus stays reviewable as code; the same test with
  `CMDR_SEQ_WRITE_SEEDS=1` rewrites them (a format change regenerates every seed in one run, and the sync test catches a
  hand-edited one). Each listed seed also names the routes it witnesses (§ "Milestones", M6a's witness). The CI-grown
  corpus is bytes only and needs no migration: an old entry still decodes (to some other program), which is all a
  coverage seed has to do.
- **`Program`'s `Debug` is the readable listing** a failure prints: the personalities by name, the starting tree, and
  one line per step with its resolved paths and interrupt.

### Personalities

Sixteen bits per side, decoded backend-first (review: free bits plus a two-bit kind of local/SMB/MTP/S3 couldn't express
late landing, which only WebDAV presents, nor copy-within's SFTP/ADB/WebDAV, so `normalize` would have had to pair it
with a kind that doesn't have it):

- **A backend row** (three bits): Local, SMB, SFTP, WebDAV, S3, NFS, MTP, ADB. The row FIXES every capability answer to
  what that crate's `volume_impl.rs` overrides say (verified by reading the overrides at `ed81012491`): atomic replace
  rename on Local, NFS, SMB; copy within on SMB, SFTP, WebDAV, ADB (same instance only in phase 1); whole publish and
  renames by copy on S3 (S3's `rename_work` is per entry: a small file is `OneCall`, so the double's all-entries
  `CopyThenDelete` is a superset that only drops one fast path); cut-off writes land late on WebDAV; sibling duplicates
  (`create_directory_errors_on_existing_dir == false`) on MTP and ADB; window one on MTP; composed new names on SMB,
  NFS, SFTP, WebDAV, S3; unknown-length writes everywhere but MTP and WebDAV; continuable writes on the disk-like rows;
  remote (`operations_are_local == false`) everywhere but Local; `with_backend_kind` the row.
- **Knobs the row's backend really varies** (the remaining bits, ignored on a row that doesn't vary them): the window
  (one, two, four, or ten: SMB's `network.smbConcurrency` slider, 1..=32), single-shot writes (SMB's compound write for
  a small file), the outage double (every remote row; never Local, per the lead), and the fault knobs any backend can
  show, which David's "Decided" comment lists and the bits didn't (review: added): delete failing, rename failing, and a
  starting connection state (`with_connection_state`). No capacity bit (review round 3: cut): a full disk is the
  `StorageFull` interrupt at call `k`, one mechanism for one fault; a persistent bit earns its place only where the
  fault is persistent in real life (a share that refuses every delete).
- **Pair rules**: at most one side is the Local row, and a same-volume pair is never Local (§ "How the engine picks a
  route", last bullet).
- **Under the outage double**, the harness always builds `OutageVolume::forwarding` (§ "Doubles and their gates"), so
  the row's answers are the inner double's and the outage bit is valid on every remote row. Not on Local: a local disk
  has no session to drop and reconnect (its unplug is the `DeviceDisconnected` fault, an interrupt kind). The row test
  below runs every row with and without the outage bit and asserts identical capability answers.

`Personality::normalize` is that table, so loud rule 3 holds by construction. It lives beside the decoder with a
one-line source per row, and a unit test asserts, per row, that the volume the harness hands the engine (scripted
wrapper, outage double, and all) answers every capability exactly as the row says.

### World

- A tree per side from the seed: up to two levels of folders and up to eight files, names from a fixed pool chosen to
  clash across sides (`notes.txt`, `album/`, `album/one.bin`, `a`, `x (1).txt`, a case variant, an NFD/NFC pair).
- **Every file's bytes are unique** (a side-and-id prefix), in three size classes: small, one chunk plus one byte
  (crosses `IN_MEMORY_STREAM_CHUNK_SIZE`), three chunks. No empty files: the oracle tracks bytes by content, and two
  empty files are indistinguishable (a follow-up can add path-tracked empties).
- Dates from the seed via `set_modified_at`, so `OverwriteOlder` both fires and doesn't. The dates are fixed instants
  (an epoch offset from the seed), never `SystemTime::now()`-relative, so a conditional policy decides the same way on
  every run and the remote archive reap's 24-hour age gate (`REMOTE_TEMP_REAP_MIN_AGE`) never meets a seeded temp.
- An optional `/box.zip` on one side (`zip` crate writer, unique entry bytes), routed through `FakeVolumes::route` to an
  `ArchiveVolume::new(parent, path, ArchiveFormat::Zip, host)` built on the engine's `VolumeHost`.

### Steps

Each step resolves its operands against the CURRENT state (the snapshot after the previous step), so a program adapts as
it runs and shrinking a step away doesn't strand the rest:

- `Copy` / `Move { from, sources, to, policy, preview, interrupt }`: `sources` is a bitmask over the source side's
  sorted entries at depth one and two (one to three picked; three or more top-level sources reach the concurrent
  driver), `to` indexes the other side's folders (or the same side's, when the world is a same-volume pair), `policy` is
  a `ConflictResolution` (with Stop, the answers come from the step's bytes: per-prompt resolution and apply-to-all),
  `preview` is the safety grid's cache axis (miss, hit with per-path, hit without per-path, seeded as
  `safety_grid_tests.rs::seed_cache` does).
- `CopyIntoZip` / `MoveIntoZip`, `CopyOutOfZip` (extract) / `MoveOutOfZip`: the same, with one end inside `/box.zip`.
- `ZipEdit { delete | rename | mkdir }`: an `ArchiveEditRequest` changeset over the zip's entries.
- `Delete { side, sources, interrupt }`.
- `Touch { side, path }`: an outside writer replaces a file's bytes (unique new content, new date): sets up Overwrite,
  OverwriteSmaller, and OverwriteOlder clashes the starting tree didn't have.

### Interrupts (deterministic injection)

One per step, decoded from two bytes: a kind and an argument `k`.

- **The count is global per step**: a `ScriptedVolume` wraps each side (outermost, over any `OutageVolume`), and every
  async `Volume` call on either side bumps one shared counter (the sync capability getters, `operations_are_local` and
  the like, don't count: they carry no I/O and would spend `k` on questions). ❗ It forwards EVERY trait method (M1's
  full `forward_volume_methods!`), except `may_copy_on_server_from`, which it answers itself with the default identity
  test on the wrapper, since the engine passes the wrapper as `source` and the inner volume would compare itself to it
  and say no (review: the macro alone covers ~37 of ~131 methods, so the engine would see trait defaults; § "Doubles and
  their gates"). The zip's `ArchiveVolume` sits on the wrapper, so zip I/O counts too. At call `k` it fires the step's
  interrupt, once. Kinds: none; fail the call (`IoError`, `PermissionDenied`, `StorageFull`, or the transport fault
  `DeviceDisconnected`, by argument); cancel; cancel with rollback; pause then resume; pause then cancel; session blip
  (`OutageVolume::go_away` then `become_reachable`, so the first reconnect succeeds); session gone (no reconnect: the
  default `OutagePolicy` budget runs out in virtual time under the paused clock; after the step settles, the harness
  calls `become_reachable` so the next step's outage wait reconnects, or every later step on that side is dead weight);
  late landing (on a failed `write_from_stream` under the late-landing personality, plant the partial at the write's
  target after the engine's next call on that path, as the cell in `staged_write_tests.rs` does by hand).
- No cancel-at-progress kind (review round 3: cut): progress fires between volume calls, so a cancel at call `k` already
  reaches every point a progress cancel would, at finer grain, through the one counter.
- **The op id may not exist yet when call `k` fires**: the op can start running before `start_volume_copy` returns, and
  the start itself makes volume calls before it spawns anything (`resolve_destination`, `landing_parent`, the
  same-volume guard's `is_directory`). A firing that needs the id reads it from the engine's registry at fire time (the
  harness is in-crate, and one op runs per step); if no op is registered yet, the firing moves to the first call after
  one is. ❌ Never park the call until the start returns: a call made INSIDE the start would wait on the start's own
  return and deadlock, which the settle timeout would then report as "the operation never settled" (review: the
  park-on-`Notify` design had that deadlock).
- **Pause's resume** is a task the interrupt spawns: `sleep(1 s)` then `resume_write_operation` (or the cancel). Under
  the paused clock it runs exactly when everything else is parked.
- **An interrupt that never fired is recorded** (`k` past the step's last call), so the oracle judges that step as
  uninterrupted, and the route witness can tell a seed whose interrupt went dead.

### Determinism

- One `current_thread` runtime per input, `start_paused(true)`, and the engine on it:
  `TestOperations::with(|b| b.volume_host(VolumeHost::builder().runtime(Handle::current()).build()))`, the same
  `VolumeHost` handed to every `ArchiveVolume`. Without it, spawned work runs on `cmdr-fs`' shared fallback runtime
  (`crates/cmdr-operations/DETAILS.md` § "Test isolation"), on other threads, and on a clock the pause doesn't stop.
- Every settle wait sits under `tokio::time::timeout(1 h)`: under auto-advance a deadlock fires the timeout at once and
  fails as "the operation never settled", where a real wait would hang the fuzzer's unit.
- **Known threats, checked in M2b before any hunting**: `spawn_blocking` in the zip edits (tokio's paused clock is meant
  not to auto-advance while a blocking task runs: unverified for the pinned tokio 1.54.1, so test it); scratch names are
  `<name>.cmdr-tmp-<uuid>` (`cmdr_fs::staging::names`; review: a SUFFIX on the final name, not a `.cmdr-tmp-` prefix),
  so a listing sorts a temp right after its own base name and the uuid only orders two temps of one base (or a shortened
  long name) against each other: smaller than feared, still measured; HashMap and HashSet iteration in the engine
  (`source_sweep.rs`' `files`, `held_sweeps.rs`' `skipped`, and any other map an I/O loop walks: `RandomState` reseeds
  per map, so call order can differ run to run; review: added); `std`-clock reads that steer control flow (§ "Doubles
  and their gates", Clocks); the process-wide `NEXT_NODE` counter in `in_memory.rs` (identities differ across inputs,
  which is harmless as long as nothing orders by them). If temp names or a map's order break determinism, M2b adds a
  named seam (a temp-name minter over the existing `StagingTemp::mint_with_uuid` / `temp_sibling_name_with_uuid`, an
  ordered map) rather than living with it.
- **More threats (review round 2, each read at `ed81012491`)**, also proven or fixed in M2b before hunting:
  - **`std`-clock cadences that change the CALL sequence.** `held_sweeps.rs::sweep_if_due` sweeps a cross-volume move's
    held sources when `since(last_barrier) >= state.barriers.interval()`, which is `cmdr_fs::durable::BARRIER_INTERVAL`
    (2 s, real clock). A fast run never crosses it; a step under ASan on a loaded runner can, and then the source
    deletes happen mid-op instead of at the end, so call `k` is a different call. Seam (lead-accepted): an
    `any(test, feature = "testing")` `OperationsBuilder` knob that builds each op's barriers through
    `DeviceBarriers::with_interval` (exists; the production default stays `BARRIER_INTERVAL`), with the interval drawn
    per program from `ZERO` (sweep after every landed source) or `Duration::MAX` (one sweep at the end), so both arms
    are reached on purpose. Every progress throttle (`rt::since(last) >= progress_interval`, about a dozen sites,
    delete's walkers included) is safe only at interval zero: the delete start's config gets `progress_interval_ms: 0`
    too, not only the copy's.
  - **Unbiased `tokio::select!`.** tokio picks a random ready branch unless `biased;`. Six non-test sites lack it:
    `cmdr-operations/src/scan_bridge.rs`, `cmdr-fs/src/deadline/mod.rs`, `volume/host/activity.rs`, `volume/liveness.rs`
    (two), `volume/scan_walk.rs`. Under the paused clock a timer and a ready result coincide far more often than in real
    time. **Decision (lead, 2026-12-04): production keeps them unbiased; the fuzz build alone seeds tokio's RNG.** tokio
    1.54.1 has `runtime::Builder::rng_seed(RngSeed::from_bytes(..))`, documented as making `select!`'s branch order
    deterministic, but only under `cfg_unstable!`, so it exists only when tokio itself compiles with
    `--cfg tokio_unstable` (verified in `tokio-1.54.1/src/runtime/builder.rs`, 2026-12-04; the unseeded generator seeds
    from `RandomState`). So: the fuzz lane's builds of this target (`desktop-rust-fuzz.go` and the property-mutants
    runner) add `--cfg tokio_unstable` to `RUSTFLAGS` (cargo-fuzz appends an inherited `RUSTFLAGS` to its own: confirm
    on the pinned `cargoFuzzVersion`); `run.rs` calls `rng_seed` with fixed bytes under `#[cfg(tokio_unstable)]`, and
    `#[cfg(all(fuzzing, not(tokio_unstable)))] compile_error!` stops a fuzz build that lost the flag (cargo-fuzz sets
    `--cfg fuzzing`; `fuzz-compile`'s stable `cargo check` doesn't, so it still builds). Declare both cfgs in
    `cmdr-operations`' `[lints.rust] unexpected_cfgs` check-cfg list. ❗ The nextest replay and the shrinker build
    without the flag (a workspace-wide cfg would rebuild everything and touch production), so their tokio RNG is
    unseeded. That's why they judge by verdict only (§ "Decision: how it runs"): a reachable site can change which calls
    happen, which is harmless there unless it flips a clause. M2b reads which of the six sites a program can reach and
    records it in `fuzzing/DETAILS.md`; a seed whose VERDICT flips on one is a harness bug (rework the seed to avoid the
    site, or report the site to the lead).
  - **Work off the runtime.** `spawn_blocking` holds auto-advance off (tokio's documented behavior; still prove it on
    1.54.1), but a `std::thread` (`cancellable.rs`, `utility_pool.rs`) doesn't, so a tokio timeout racing such a thread
    fires at once under the paused clock. `ScriptedVolume` records the thread of every call; the determinism cell fails
    a call that arrives off the runtime thread or a blocking-pool thread the op is awaiting. The interactive copy-into's
    Stop prompts block a `spawn_blocking` thread on a oneshot
    (`copy_into_plan.rs::build_copy_into_changeset_interactive`), so the sink answers inline in `emit_conflict`, never
    from a task that needs the clock to move.
  - **State that outlives an input.** libFuzzer runs every input in one process, after thousands of others; nextest runs
    a seed in a fresh one. The shared fallback runtime (`cmdr-fs/src/volume/host/runtime.rs`, `FALLBACK`, multi-threaded
    and never dropped) would carry tasks from one input into the next: anything built on a `VolumeHost::detached()`
    reaches it. Seam (lead-accepted): an `any(test, feature = "testing")` probe in cmdr-fs (`fallback_runtime_built()`),
    asserted false after every input. Other process statics the harness touches (`host::testing::PANE_ORDER_LISTINGS`'
    collator, `NEXT_NODE`) are init-once or identity-only; M2b lists every one it finds in `fuzzing/DETAILS.md`. A
    `ScratchDir` is cleaned on drop, so a zip step leaves no disk behind unless the process aborts on a finding.
  - **`HashMap` order is only probabilistically caught by a double run**: std reseeds per map, so two runs of a
    two-entry map agree half the time. The double run is a net; the proof is M2b reading each map an I/O loop walks.
- **The nextest replay (verdict only)** runs each seed twice, then its shard's seeds once more in REVERSE order, and
  every run must pass every clause, make no call off the runtime, and leave the fallback runtime unbuilt; so state one
  seed leaves for the next (the fuzz lane's situation) shows wherever it changes a verdict. No digest is compared.
- **The trace digest** (`Ran::digest`): a hash of the call trace, the events, and the final snapshot. It canonicalizes
  every scratch name (each uuid replaced by its first-seen ordinal, recognized through
  `cmdr_fs::staging::is_cmdr_scratch_name`), or two equal runs never hash equal. It covers terminal, prompt, and
  write-progress events only; a scan preview's progress is throttled on a fixed 200 ms real clock
  (`scan_preview/volume.rs`), and the harness never runs a live preview (the cache axis is seeded).
- **Exact trace determinism is checked only where tokio's RNG is seeded** (`cfg(tokio_unstable)`), in two places: (1) a
  `#[cfg(tokio_unstable)]` determinism cell that M2b runs by hand in a separate target dir
  (`RUSTFLAGS='--cfg tokio_unstable' CARGO_TARGET_DIR=target/tokio-unstable cargo nextest run -p cmdr-operations --features fuzzing determinism`;
  it doesn't exist in the per-land build); (2) in CI, the `fuzz-write-sequences` job runs the fuzz binary over the
  committed seeds twice with `CMDR_SEQ_DIGEST_OUT=<dir>` (the harness writes one digest file per input; no assertion, so
  no mutant record) and fails on any difference between the two dirs. The shrinker runs under nextest (unseeded), so it
  checks no digest: it compares candidates by assertion message (§ "Shrinking").
- ❗ libfuzzer-sys installs a panic hook that aborts the process on ANY panic, a spawned task's included, so in the fuzz
  lane a panic is the finding at its own site and no harness assertion runs after it (verified in libfuzzer-sys 0.4.13's
  `initialize`, 2026-12-04).

### Shrinking

One shrinker (review round 3: `cargo fuzz tmin` cut; its byte pass re-frames steps and, with `-minimize_crash=1`, drifts
to any cheaper crash, so it added a mechanism and a guard against itself for nothing the structural pass can't do on a
56-byte input). `fuzzing::shrink` (M6a) decodes the artifact and works on the `Program`: drop each step, lower each `k`,
clear personality bits one at a time, reduce the tree, keeping a change whenever the same assertion still fails (caught
with `catch_unwind` around the whole input's `block_on`, compared by assertion message; each candidate gets a fresh
runtime and engine, so a caught panic leaves nothing behind but the statics the fallback-runtime probe already watches).
It prints the shrunk program's listing and its encoded bytes, ready for a seed and a hand-written regression test.
Driven from a nextest cell gated by an env var (`CMDR_SEQ_SHRINK=<path>`), so it needs no nightly, and it runs in the
dev profile, which keeps overflow checks on like the lane's `-a`. Its tokio RNG is unseeded, so an artifact whose
failure hangs on one of the unseeded `select!` sites may not reproduce there: the shrinker then says so (the original
passed under nextest) and stops, and the finding is reproduced in the fuzz build by hand (`fuzz/DETAILS.md`).

- The target is the ORIGINAL artifact's message: the shrinker runs it first and records the message, so a candidate that
  fails some other way is rejected.
- A panic inside the ENGINE (a spawned task) doesn't unwind into `catch_unwind` under nextest: tokio catches it, and the
  op settles with no terminal event, which clause 9's no-outcome arm reports. So the shrinker's target for an engine
  panic is that message, while the fuzz lane reports the panic at its own site (libfuzzer-sys' abort hook).

## What the oracle checks

After every step, the harness takes a `Snapshot` of both sides: every path with its kind and bytes, with `/box.zip`
expanded into its entries (`/box.zip!/<inner>`) so the same clauses judge zip contents, and every name classified as the
user's, a scratch name (`cmdr_fs::staging::is_cmdr_scratch_name`: temps, asides, `.cmdr-deleting` folders), or an
engine-chosen rescue name (` (recovered)`). The step oracle compares the before and after snapshots under the step's
AUTHORIZATION: what the person approved destroying (the shadowed dest file in a file→file clash under Overwrite, or
under a conditional policy whose condition held in the before snapshot; a Delete's targets and every descendant the
before snapshot lists under them; a ZipEdit's deleted entries; a Touch's old bytes). Each clause is one `assert!` with a
fixed message, which is the mutant's `expect`:

1. **"user bytes lost"**: every unauthorized content the before snapshot holds at a USER's or rescue name (either side,
   zip entries included; bytes held only under a scratch name are the engine's, which the next transfer into that folder
   may reap on sight, `in_flight_landing.rs`) is in the after snapshot at a user's name, OR at an engine-chosen name the
   terminal event accounts for. Accounting is by GROUP where the event reports groups (review: the events carry `count`
   plus one `example_name` per `(volume, fate)`, so a by-name match would flag every second leftover):
   `NewDataKeptAt.kept_at` and the `RecoveredOriginal` lists by path, `NewFilesKept.kept` and
   `CancelRollback.staged_leftovers` by matching the count of unexplained scratch files per volume and fate. New: a byte
   only under a scratch or rescue name that nothing accounts for counts as lost, which is the issue's "the failure must
   name where the new bytes went".
2. **"dest-only file changed"**: every destination path no source item shadows is byte-identical (the merge invariant,
   zip entries included).
3. **"a copy changed its source"**: after a copy (any interrupt), every path under the step's SOURCES is byte-identical,
   zip included (review: "the source side" would flag a same-volume copy's own deliveries). New.
4. **"approved delivery missing"**: on `emit_complete`, each source file is where its policy puts it (no clash: its
   mapped path; Overwrite: the source's bytes there; Skip: the dest's kept, the source's not there; Rename: the source's
   bytes at a sibling; conditional: decided from the before snapshot's sizes and dates); after a completed move, each
   moved file is gone from the source, except what the complete event says it left (`files_skipped`,
   `top_level_skipped`, `locked_kept`, `appeared_during_move`).
5. **"a move removed a source that didn't land"**: a source file (or zip entry, for a move out) gone from the source has
   its bytes at the destination. Narrower than clause 1 on purpose: it names the move-out and sweep bugs.
6. **"the archive is torn"**: `/box.zip` either holds its before bytes exactly or parses whole (`zip::ZipArchive`) with
   the step's resulting entry set; no state in between.
7. **"a rollback left new files"**: after `emit_cancelled` with `RolledBack`, the destination holds no path the step
   created except those the event reports kept; `PartiallyRolledBack` names what it skipped.
8. **"a temp was left unreported"**: after `leftover_cleanups_settled`, no scratch file remains anywhere unless the
   terminal event's groups account for it (as in clause 1) or the volume refused its delete (delete-failing personality,
   a session gone).
9. **"the operation never settled"** / **"the operation settled twice"** / **"the operation ended with no outcome"**:
   exactly one terminal event, then `emit_settled` once. `WriteSettledEvent` has no panic field, so a panicked op shows
   as a settle with no terminal event (review: the plan read a "panic outcome" the type doesn't have). A driver that
   settles without emitting trips the third message everywhere; an engine PANIC trips it only under the nextest replay
   and the shrinker, since in the fuzz lane the panic hook aborts first (§ "Determinism"). So its mutant is a missing
   emit, not a panic, and its `expect` is this message.

A last global check after the program: every byte in the starting world that no step authorized destroying is still
reachable (clause 1 over the whole program, so damage split across two steps can't hide). It asserts with clause 1's
message through the same function, so clause 1's record covers it and the message count stays 11.

**Single-sourced**: the clauses live in `transfer/volume/safety_oracle.rs`, grown into a `safety_oracle/` directory
(`spec.rs`: the existing fixed-spec `assert_operation_was_safe`, unchanged for its callers; `snapshot.rs`; `step.rs`:
the clauses above, sharing `try_read_all` / `collect_contents`). The existing three clauses are clauses 1–3's ancestors;
`spec.rs` keeps its exact semantics so the grids don't move. The facade re-exports the new items for `fuzzing/`.

## Milestones

Sequential, one agent each. Each reads this whole file first, works in the `worktree-generated-sequences` worktree,
commits its milestone, and reports in ≤350 words. (Review round 2 split M1, M2, and M6 in two: each held two agents'
worth of work, and M6's second half can't start before its first half's seeds exist.)

### M1a: the doubles reach every route

**Scope**: new `InMemoryVolume` knobs: `with_atomic_replace_rename()` (answers `supports_atomic_replace_rename`; its
forced rename already replaces in one map update), `with_copy_within()` (`supports_copy_within` plus `copy_within` for
the same instance), `with_single_shot_writes()` (`write_is_single_shot` true for a known length; honest, since the
double creates the file only at the stream's end), and `with_remote_window(n)` (`operations_are_local` false,
`max_concurrent_ops` n).

**Intentions**: every route in § "How the engine picks a route" becomes reachable from a plain double, so the
personality table can draw it. Each knob models what a named real backend does (`crates/cmdr-fs/DETAILS.md` § "The
faults `InMemoryVolume` can be told to have": ❌ no fault shapes that aren't about a real backend).

**Landmines**: `copy_within`'s contract (`Volume::copy_on_server`, `StreamWritten`, `WriteMode`) and
`cmdr_fs::volume::conformance::assert_copy_within_matches_what_is_offered`, which a knob that claims copies must pass;
`InMemoryVolume` has ~169 `new(...)` sites, so every default stays as it is.

**Test plan**: per knob, a cmdr-fs unit test (red first) plus one engine cell proving the route now runs: a file→file
Overwrite onto `with_atomic_replace_rename` lands through `replace_in_one_step` (no aside rename in the call log), a
copy onto `with_copy_within` with the same volume on both sides calls `copy_on_server`, a remote window of one runs the
serial window. `cargo nextest run -p cmdr-fs in_memory` and the touched cmdr-operations cells; clippy.

**DONE**: four knobs with tests and a line each in `crates/cmdr-fs/DETAILS.md`; nothing else changed.

**As built** (correction, M1a): the knobs live in `in_memory/server.rs` (one `ServerAnswers` field on the struct, since
`in_memory.rs` sits at its file-length cap). A plain double has no call log, so the engine cells
(`transfer/volume/double_routes_tests.rs`) tell the routes apart without a wrapper: the Overwrite cells run on a
delete-refusing destination, where a swap's aside survives and a one-step replace leaves the folder clean; the
copy-within knob gained a `server_copies()` counter (the observation half of the knob, mirroring
`OutageVolume::server_copies`); the window cell asserts `transfer_concurrency` on the doubles, the one width both serial
decisions read. Single-shot also gates `with_continuable_writes`' kept partial off, since a single-shot write lands
whole or not at all.

### M1b: the full forward and the transparent outage double

**Scope**: extend `forward_volume_methods!` to every `Volume` trait method (the full forward both wrappers share); widen
`OutageVolume` (and its `_impl`) from `cfg(test)` to `any(test, feature = "testing")`; add its opt-in
`OutageVolume::forwarding` mode on that full forward (§ "Doubles and their gates", the lead's decision); `wrap`
unchanged.

**Intentions**: a wrapper answers the engine with exactly the personality under it, so outages compose with every row.

**Landmines**: widening `OutageVolume` exposes dead-code lints only a `testing` build reports (`lib.rs`'
`not(feature = "testing")` allow); a full forward of `copy_on_server` hands the inner a `source` that is the OUTERMOST
wrapper, so the inner's same-instance test says no unless each layer swaps itself for its inner first (`Arc::ptr_eq` on
the source, then pass `self.inner`); `forward_volume_methods!` has other users, and a new arm changes an existing
double's answer wherever it used to take the trait default: check each user, and give it an explicit default arm where
its cells relied on one.

**Test plan**: for `OutageVolume::forwarding`, a cell per capability getter asserting it equals the inner's (over an
inner with every M1a knob on, and one with none), and one blip cell over a non-SMB inner (S3-shaped) reconnecting. Every
existing outage cell and every other `forward_volume_methods!` user's cells green, untouched
(`cargo nextest run -p cmdr-operations outage faulty`); clippy, with and without `--features testing`.

**DONE**: the full forward; `OutageVolume` reachable from a `testing` build with its forwarding mode, `wrap` unchanged;
a line in `transfer/DETAILS.md` naming both modes.

**As built** (correction, M1b): the macro moved to `transfer/volume/forward_volume_test_support.rs` (the faulty-volume
file sits near its cap) and has an arm for every trait method but `as_any` and the `playwright-e2e`-gated
`inject_error`; `forward_volume_tests.rs` parses `cmdr-fs/src/volume/mod.rs` and fails on a method with no arm. Two
forms: the old list form (existing users untouched, since they name their methods), and a FULL form,
`forward_volume_methods!(impl Volume for T, inner => every_other_method, field => [..]; gated by check => [..] { fns })`,
which writes the whole `impl`, so no method reaches a trait default unseen: hand-written `fn`s win, `field => [..]`
routes names elsewhere, `gated by` runs `self.check()?` first. ScriptedVolume (M2a) should use this form; one full
forward per module (it defines a helper `macro_rules!`). The server-copy arms swap a `source` that is the wrapper for
its inner (an `Arc` field), so ScriptedVolume needn't answer `may_copy_on_server_from` itself. ❗ A full forward hands a
DERIVED method (`open_read_stream_for_copy`, `list_directory_for_scan`, `delete_files`) to the inner whole, past the
wrapper's own base method, so a wrapper that intercepts calls must route the derived ones to its interception;
ScriptedVolume counting calls at every layer is fine either way. `OutageVolume::forwarding(inner, lane)` returns an
`Arc<ForwardingOutageVolume>` (a separate type: one struct can't carry two `impl Volume`s, and hand-writing each trait
default in a mode branch would copy ~70 default bodies), which `Deref`s to the `OutageVolume` arming API: the session
methods and every call the outage arms on, plus the defaults built on them, go through the outage; every other `Result`
call is gated on the session; the rest forwards; `server_copies()` reads the inner's. `connection_state`,
`connection_generation`, and reconnects stay the session's, so an inner's `with_connection_state` doesn't show through
(a personality drawing both picks one). The four SMB arming calls panic in forwarding mode. FaultyVolume now also
forwards M1a's four server answers (`supports_atomic_replace_rename`, `supports_copy_within`, `copy_within`,
`may_copy_on_server_from`); its other trait defaults are unchanged. The widened module carries a
`cfg_attr(not(test), allow(dead_code, unused_imports))`, and its one `SystemTime::now` became `crate::rt::wall_now()`
(clippy's ban only bites outside `cfg(test)`). The capability cells compare one `Answers` struct (27 getters) per volume
rather than a test per getter.

### M2a: the fuzzing feature, personalities, and the scripted wrapper

**Scope**: the `fuzzing` feature (implies `testing` and `tokio/test-util`; the self dev-dependency) and `src/fuzzing/`
(`mod.rs`, `personality.rs`, `scripted_volume.rs`, plus `CLAUDE.md`/`DETAILS.md`): `Personality` decode and `normalize`
with its backend table, the pair rules, `ScriptedVolume`'s full forwarding with its call trace (path, method, thread)
and no firing yet, and the per-row capability test (every row, with and without the outage bit, through the wrapper
stack the harness hands the engine).

**Intentions**: loud rule 3 holds by construction before any program runs: every volume the harness can build answers as
some real backend does.

**Landmines**: the `testing` feature pulls `cmdr-listing` and `cmdr-local/testing`; the public-surface cap counts a
`fuzzing`-gated item as a gated door (`scripts/check/checks/DETAILS.md`, `isGated`), so keep everything behind it;
`claude-md-details-sibling` wants the C+D pair; the capability test must list every getter the engine reads, or a getter
the forward misses still takes the trait default unseen.

**Test plan**: the per-row capability test; `normalize` idempotent and total over every `u16`; a pair-rule test (no two
Local sides, no Local same-volume pair); `cargo nextest run -p cmdr-operations fuzzing::`; clippy.

**DONE**: every personality bit pattern normalizes to a table row, and the wrapper stack answers as the row says.

**As built** (correction, M2a): the bit layout is fixed in `fuzzing/DETAILS.md` § "Personalities" (backend 0–2, window
3–4, single-shot 5, outage 6, starts-down 7, deletes fail 8, renames fail 9; 10–15 free): 320 distinct personalities,
and the stack cell builds every one. Corrections against § "Personalities": (1) the window varies on every row that
reads `max_concurrent_operations(BACKEND)` (SFTP, WebDAV, S3, NFS, ADB as well as SMB), MTP fixed at one; (2) MTP never
draws the outage double: it has no `connection_state` and no `attempt_reconnect` (loud rule 3), so "every remote row"
reads "every row that holds a session"; (3) the starting-connection-state knob is the outage double's "starts down"
(`go_away` then `become_reachable`, so the first reconnect succeeds), since a plain double reporting `Disconnected`
still serves every call, which no backend does; a plain session row reports `Direct`; (4) renames-fail is ignored on S3
(its `rename` already refuses). Pair rules normalize, not reject: a second Local side or a same-volume Local side plays
SMB, knob bits kept (`Pair`). `forward_volume_methods!`' full form gained a `traced by hook` clause (every async method
reaching the rest field calls `self.hook(name, paths)` at call time; path arguments picked by type through `TracedArg`),
which is how `ScriptedVolume` traces without hand-writing ~90 methods; a `Call` also records its `Side`. M1b's `Answers`
moved to `transfer/capability_answers_test_support.rs` and grew 14 getters, so the outage forwarding cells and the
personality cells read one list. Each side has its own lane (`with_lane_key(name)`): a plain double's default lane is
its root, so two sides would have shared `/`. For M2b: `Personality::store(name)` returns the knobbed double to seed
before `Personality::stack(store, side, &trace)`; the engine gets `SideStack::volume`, the outage handle is
`SideStack::outage`.

### M2b: programs, worlds, and a deterministic executor

**Scope**: `program.rs` (decode/encode, `MAX_INPUT_LEN`), `world.rs`, `run.rs`: world building, the runtime and engine
setup, managed `Copy`, `Move`, `Delete`, `Touch` steps with no interrupts, the settle and cleanup waits, a sink that
answers every prompt inline, the barrier-interval seam and its program bit, the fallback-runtime probe, and the replay
entry `fuzzing::run_program(&Program) -> Ran` (`Ran` carries the trace, the digest, and which interrupts fired).
`program.rs` fixes the FULL byte layout now (every step kind, policy, preview, and interrupt kind), so later milestones
fill in behavior without re-framing it; a step or interrupt kind not built yet runs as a recorded no-op. Only clause 9's
never-settled and settled-twice arms assert yet.

**Intentions**: a program runs end to end through the same starts a click reaches, deterministically. Prove every threat
in § "Determinism" one by one before building on them, and write down the verdict for each in `fuzzing/DETAILS.md`.

**Landmines**: `VolumeCopyConfig { progress_interval_ms: 0, .. }` and the delete start's config the same; register
volumes in `engine.volumes()` before a start names them; a same-volume pair is ONE `Arc` registered once (`Arc::ptr_eq`
decides the route); side ids are never `"root"` (§ "Entry points", Volume delete: that id runs `std::fs` on the real
disk); the `tokio_unstable` seed and its `compile_error!` guard (§ "Determinism"), with no `biased;` edits; any
production seam beyond the named ones goes to the lead before it changes (loud rule 7).

**Test plan**: `decode(encode(p)) == p` over a few hundred generated programs and `decode` total over random bytes; a
per-land cell (each of a dozen hand-written programs run twice, then the set in reverse: every run passes, no call off
the runtime, the fallback runtime never built); the `#[cfg(tokio_unstable)]` determinism cell over the same programs
(equal digests), run by hand with the command in § "Determinism" and its result recorded in `fuzzing/DETAILS.md`; one
hand-written program per personality row reaching its route, written into `fuzzing/seeds.rs` from the start (review
round 3: these ARE M6a's witness seeds, so one set, not two); `cargo nextest run -p cmdr-operations fuzzing::`; clippy.

**DONE**: programs decode, run, and settle deterministically; every threat has a verdict, and each one that bit is fixed
by a named seam, documented in `fuzzing/DETAILS.md`.

**As built** (correction, M2b): the byte layout and every verdict are in `fuzzing/DETAILS.md`. Byte 0's "layout
selector" is the tree `Layout` (Flat, Nested, Deep, Mirrored). Five threats bit, each fixed by a seam of the plan's
named kinds: (1) scratch uuids, through one minter `cmdr_fs::staging::scratch_uuid()` that every scratch-name mint now
calls, with a one-way, process-wide `mint_scratch_uuids_in_order()` (`testing` only) counting in DECIMAL digits, since
the panes' natural sort orders hex `…69` after `…6a`; (2) map order, three sites in `src/` made ordered
(`preflight.rs::unsize_unknown_lengths` asks in path order, `move_same.rs`' displaced destinations are a `BTreeMap`) and
two in the double (`list_directory` breaks a case-only tie by bytes; `record_subtree` walks in path order); (3) the
DOUBLE's wall clock, which the plan didn't list: every date `InMemoryVolume` stamps itself read `SystemTime::now`, so a
folder's date differed by a second between runs. New knob `with_frozen_clock(secs)`, set on every row in
`Personality::store` at 2100-01-01 (past every seeded date, as the real clock is; the stale-temp reap's saturating age
gate then never reaps a fresh temp). New `testing` seams beside the named ones: `replace_file_from_outside` (a touch,
which a delete-refusing double would otherwise block). No `select!` site is reachable yet (recheck in M5). The check-cfg
for `fuzzing` and `tokio_unstable` went into the WORKSPACE `unexpected_cfgs` list: the crate's
`[lints] workspace = true` can't carry its own table. Stop answers are built already (the sink answers with the step's
answer, inline), so M4 only adds what an interrupt does to them. Clause 9's two arms assert in `run.rs`
(`NEVER_SETTLED`, `SETTLED_TWICE`); M3 may move them into `safety_oracle/step.rs` with their messages unchanged. The
transcript (`Ran::transcript`, what the digest hashes) exists so a mismatch prints its first differing line. Sources are
one pane's selection: picks outside the first pick's folder are dropped.

### M3: the step oracle

**Scope**: grow `safety_oracle.rs` into `safety_oracle/{spec,snapshot,step}.rs`, implement `Snapshot` and clauses 1–5
and 8 for non-zip steps, authorization per step kind, and the end-of-program global check; wire them into `run.rs`.

**Intentions**: characterize before trusting: express one existing grid cell per clause family as a program (a
safety-grid Tier A merge, a Tier B cancel, a safe-replace Overwrite through the aside, a cross-volume move sweep, a
Rename clash: five or so, where the vocabulary reaches them) and prove the new oracle passes each and fails it when the
fixture is broken by hand (delete a dest-only file mid-op through a wrapper, and so on). Review round 3 cut "every Tier
A, Tier B, and non-journal safe-replace cell": those grids already guard their cells, and the yield question needs the
oracle to agree with the documented contract, which a few cells per clause show as well as all of them. The fixed spec
API stays byte-for-byte in behavior.

**Landmines**: content identity breaks if two generated files share bytes (assert uniqueness when building the world);
Rename's `name (1)` shifts whole folders (search by content, never by path, as clause 1 does today); cross-type clashes
are never authorized destruction (a blanket Overwrite never crosses types; an answered one sets the dest aside); the
conditional policies decide from the BEFORE snapshot; `CancelRollback`'s and the kept-variants' exact fields need
reading in `types/events.rs` and `types/errors.rs` (this plan only names them).

**Test plan**: the characterization programs green; a negative cell per clause (a hand-built after-snapshot that
violates it trips exactly that message); the existing grids untouched and green
(`cargo nextest run -p cmdr-operations safety_grid safe_replace_grid merge_tests move_merge_tests`).

**DONE**: clauses 1–5 and 8 assert after every non-zip step, plus the global check, with a negative cell each;
`transfer/volume/DETAILS.md` § "The safety oracle" describes both APIs.

**As built** (correction, M3): `safety_oracle.rs` stays as the facade (it keeps the shared readers, so their
`app-path-std-bridge` allowlist entries didn't move) over `safety_oracle/{spec,snapshot,step}.rs`; the harness side is
`fuzzing/judge.rs`. Clause 9's two messages moved into `step.rs::messages` unchanged. The clauses assert narrowest first
(5, 3, 2, 4, 1, 8), which settles M6b's "first clause to fail" landmine for the existing set. Calls made where the plan
and the contract disagreed, each against the docs:

1. **An ANSWERED cross-type overwrite is authorized destruction**, against the landmine "cross-type clashes are never
   authorized". The root `CLAUDE.md` makes a person's answer the consent ("per SHAPE"), and `displaced_destination.rs`
   drops the aside when the operation ends; a clause flagging it would be stricter than the contract. A BLANKET policy
   still authorizes nothing across types (it skips).
2. **Names resolve as the engine resolves them** (`Snapshot::find`): exact bytes, else the one sibling that differs only
   in Unicode form (`transfer/volume/DETAILS.md` § "Look-alike names and new-name spelling"), so a composing volume's
   NFC landing of an NFD source is its delivery. Two sources whose names differ only in form land on one name in an
   order nothing fixes, so clause 4 doesn't judge either (clauses 1, 3, and 5 still do).
3. **A leftover scratch file inside a source folder is a file to a transfer** (an unowned leftover shows in the pane:
   `cmdr_fs::staging`), so its carried copy, at its mapped name or a Rename sibling, isn't a temp the step left
   (clause 8) and lands under whatever name it had (clause 5).
4. A rescue name the before snapshot already held reads as the user's; clause 1 counts group accounting against the
   new-data fates only (`holds_new_data`), clause 8 against every fate.
5. A refused start is judged (no outcome, so nothing may change); a step that resolved nothing isn't.

New seam: `unique_name::is_recovered_name` (`any(test, feature = "fuzzing")`, its one caller's gate), so the
` (recovered)` suffix stays single-sourced. The Tier B cancel characterization waits for interrupts (M4); the other four
families are programs in `fuzzing/judge_tests.rs`, each clean and then broken by hand through `Tamper`. Hunted by hand
over 5,000 random programs (nextest, unseeded): one finding, the only failure family (§ "Yield so far"). For M4:
`Outcome` has no "settled with no terminal event" arm yet and `run.rs` judges the FIRST terminal event; clause 7 and
clause 9's no-outcome arm belong in `step.rs`, and `Leniency` needs the session-gone exemption clause 8 names.

### M4: interrupts and prompts

**Scope**: `fuzzing/scripted_volume.rs`'s firing (the global counter and every interrupt kind in § "Interrupts"), the
registry lookup for the op id, the pause tasks, session blip and gone through `OutageVolume` (the default
`OutagePolicy`, exhausted in virtual time), late landing, Stop-policy answers, the preview cache axis, and clauses 7 and
9's no-outcome arm.

**Intentions**: every interrupt fires at an exact, reproducible call, and the oracle judges interrupted steps by what
cancel, rollback, and failure promise (`transfer/CLAUDE.md`: cancel keeps copied files; rollback verifies before each
act; nothing cleans a final name; leftovers are reported).

**Landmines**: an `OutageVolume` armed by the scripted count must not also be armed by its own counters; the stall
watchdog is SMB-only and gated (`transfer/CLAUDE.md` § "Retry is per-FILE"): a backend-kind bit of SMB plus a session
gone may reach it, which is wanted; a retried call can succeed after a failed one (per-file retry), so "a fault fired"
never implies "the op failed"; `cancel_all_write_operations` has no rollback flag, so rollback always names the id.

**Test plan**: per kind, a hand-written program asserting the interrupt fired at call `k` (the trace) and the oracle
holds; determinism cells re-run with interrupts; the shrinker's input shape (failing programs) exists from here on.

**DONE**: every interrupt kind fires deterministically; clauses 1–5, 7–9 hold on a hand-written program per kind.

**As built** (correction, M4): the firing is `fuzzing/interrupt.rs`' `Script`, which the shared `CallTrace` asks on
every traced call; the forward macro's `traced by` hook now answers a `Firing` (an error to answer instead of calling
the inner volume, plus work to run after the inner call returns) and is told whether the call's answer can carry a
`VolumeError` (`FaultProbe`, autoref like `TracedArg`), so a fault drawn at a call that answers a count or a `bool`
moves to the next fallible call. `k` counts from the step's arming, calls the start makes included. The op id comes from
a new `fuzzing`-gated seam, `Operations::live_operation_ids` (the registry's ids; M3's `is_recovered_name` precedent for
a `fuzzing` gate, since a `testing`-only build would carry it dead); a cancel at `k = 0` already finds the copy
registered. `insert_scan_result` widened to `any(test, feature = "fuzzing")` for the preview axis, seeded from the
store's state at the start. Calls made against the plan and the docs:

1. **A delete the volume turned down once exempts what sits at its path from clause 8** (`Leniency::deletes_refused_at`,
   beside the session-gone exemption the plan names). Clause 8's text says "or the volume refused its delete", and
   `staged_write_landing_aside.rs::discard_aside` documents that a swap's aside whose delete is refused keeps its record
   for the volume's next sweep and goes unreported; a Fail on that delete tripped clause 8 on a completed copy
   (`interrupt_tests.rs::an_aside_whose_delete_the_volume_refuses_stays_on_record` pins it), and so did a session blip
   landing on it (the seeded determinism run, input
   `4dca24cc62229a9010a2ad15aa0bd9f3eb3714249f1fd3622d115d5a90122d16e1e8fdcba127ae7a67e21e1d119ca902b61b9bee11a04718`,
   step 6). "Refused" is a fault on the delete or the delete meeting the dropped session; narrowed to the refused path,
   so a temp elsewhere on that volume still trips.
2. **A second terminal event asserts with the settled-twice message**
   (`"the operation settled twice: it emitted 2 terminal events"`): the plan's three clause 9 messages cover "exactly
   one terminal event" only through that arm, and the message count stays 11. A terminal event after the settle reads as
   no outcome (`Outcome::Silent`).
3. **Clause 7 judges the destination by path against the before snapshot**: `RolledBack` leaves no new user-named entry
   beyond the event's `recovered` paths (a new folder only to hold a kept leftover); `PartiallyRolledBack` no more new
   files than its `skips` count. The Tier B cancel characterization M3 deferred is
   `interrupt_tests.rs::a_rollback_takes_back_the_landed_file_and_trips_clause_7_when_one_stays`.
4. A late landing fires only on a `write_from_stream` to a volume whose cut-off writes land late (WebDAV), and plants
   its partial after the engine's next call on the write's target returns; on any other volume it never fires.
5. Session interrupts fire on the first call at or past `k` on a side under the outage double, so a draw on a pair with
   no session never fires.

Hand hunts (`k` drawn below 40): 21,000 random programs over three generator seeds in the dev build (unseeded), and
7,500 more in the seeded `tokio_unstable` build (1,084 of them run twice with equal digests), same-volume copies under
an interrupt skipped once finding 4 showed they can run away; the families found are § "Yield so far" 4 and 5, plus the
refused-aside leniency in call 1. With `k` uniform over a byte, under 2% of drawn interrupts fire (a step makes 20–60
calls), and about 10% with `k` below 40 (many steps resolve nothing or are zip no-ops): libFuzzer's mutations steer `k`
into range.

### M5: zip as destination, zip edits, moves out

**Scope**: the zip world (a `/box.zip` on either side, routed through `FakeVolumes::route` to an `ArchiveVolume`), the
`CopyIntoZip`/`MoveIntoZip`/`CopyOutOfZip`/`MoveOutOfZip`/`ZipEdit` steps, the snapshot's zip expansion, clause 6, and
clauses 1–5 over entries.

**Intentions**: the three zip shapes David named get the same oracle as plain transfers: a remote original keeps its
bytes until the swap (`archive_edit/CLAUDE.md`), a move out deletes only what durably landed, and a copy into a zip
never touches its sources.

**Landmines**: after any step that edits the zip, rebuild the `ArchiveVolume` and re-route (`FakeVolumes` forgets no
index, and a stale index reads entries that are gone); the remote edit pulls into a real `ScratchDir` and applies on the
blocking pool (re-check determinism here; mind the per-input disk cost against the lane's 20 s unit timeout); tar and 7z
can't be edited (`ensure_zip_writable`), so the world builds zips only; Stop prompts per FILE inside the op
(`archive_edit/CLAUDE.md`).

**Test plan**: a hand-written program per zip step kind, plus one per edit phase (pull, apply, upload, swap) with a
failing call landing in it; all of them join the determinism cell. (Review round 3 cut re-expressing
`archive_edit/remote_tests.rs` as programs: those cells already guard themselves.)

**DONE**: each of the five zip step kinds and each of the four edit phases has a program in `fuzzing/seeds.rs` that
passes the full oracle, passes the per-land double run, and gives equal digests in the `tokio_unstable` determinism
cell; clause 6 has a negative cell.

**As built** (correction, M5): the steps are `fuzzing/zip_steps.rs`, the archive reader the snapshot uses
`safety_oracle/archive_read.rs`, clause 6 `safety_oracle/torn.rs`; details in `fuzzing/DETAILS.md` § "Zip steps" and
`transfer/volume/DETAILS.md` § "The step oracle". Calls made against the plan and the docs:

1. **The snapshot names an entry `/box.zip!/<inner>` and counts it at or under `/box.zip`**, so deleting, overwriting,
   or carrying the file takes its entries, while a plan never maps an entry as a file of its own. Entries are read
   through an `ArchiveVolume` over the store (the reader's tree, names, and dates, as the engine sees them), only once
   the `zip` crate reads every entry back; any `.zip` outside scratch space expands, so a copied or renamed archive
   keeps being judged. Names inside an archive match exactly (no look-alike fallback).
2. **A step that rewrites an archive names it** (`Transfer::rewrites`, `StepAct::ZipEdit`): its old raw bytes are
   released as a file, and clause 6 holds its name instead (torn when gone or unreadable). Two doc-sanctioned shapes the
   plan's clause text didn't name: a swap through an aside whose share stayed away may leave the name empty with the
   original whole at its aside (`archive_edit/DETAILS.md` § "Remote edit: the data-safety contract"), and clause 6 also
   checks a completed edit's exact entry set, a failed one's old-or-new set.
3. **Clause 4 follows the archive routes' documented source rules** (each found by the hand hunt as a false positive): a
   move into an archive that skipped anything keeps every source; a move out whose destination couldn't confirm its
   writes durable keeps every source (`durability_unconfirmed`); out of an archive a source with a skip under it stays
   whole, so it counts once. `archive_edit/DETAILS.md` states all three.
4. **New seams, each proven needed**: `PauseGate::sync_parks` (`testing`; a zip edit's apply parks on the blocking pool,
   which holds the paused clock still, so a pause's timer-only resume hung the program: pinned by
   `zip_steps_tests.rs::a_pause_that_lands_in_the_apply_parks_it_and_its_resume_lets_it_finish`); `FakeVolumes::route`
   replaces a route at the same prefix and `resolve` routes the prefix itself (the app's registry routes an archive's
   own path, so a copy into `/box.zip` is its root folder). The harness's `Turnstile` (the runtime's
   `on_thread_park`/`on_thread_unpark`) admits a blocking-pool call into the trace only while the runtime is parked: a
   remote-backed archive reads its parent from the pool (`cmdr-archive`'s `volume_streams.rs`), and its place among the
   runtime's calls had been the wall clock's. Residual digest leaks (verdict-neutral, documented in `fuzzing/DETAILS.md`
   § "Determinism"): a three-wide extract's pool reads, a copy-into's listing order for names that differ run to run, a
   nested archive's size; the seeded cell leaves out programs that extract three or more items in one step.
5. **Scope calls**: the archive is never one of its own into-sources; rename and new-folder edits go straight to
   `archive_edit_start` with a free name (the instant routes' duplicate pre-check is out of reach, as
   `FakeVolumes::path_crosses_archive_boundary` answers `false`). `StepRecord::unbuilt` and `StepOutcome::NotBuilt` are
   gone: every kind is built.
6. **For M6a**: on the S3 row every zip edit fails (the double's `rename` refuses every file, real S3 renames an object
   under its part floor), so no seed or hunt sees an S3 archive edit succeed; the row's rename is a lead call. The zip
   seeds' copy-out and move-out run one or two items, which the turnstile keeps deterministic.

Hand hunts (dev build, `k` below 40): about 4,400 random programs, two thirds with every step a zip step; after the
oracle calls above, 1,700 more with no failure outside Yield 5–7. Seeded build: 2,000 zip-heavy programs run twice,
equal digests but for the residual leaks.

### M6a: seeds, replay, witness, shrinker, and the lane filters

**Scope**: seeds written from `fuzzing/seeds.rs` into `fuzz/seeds/write_sequences/` (with the sync test and its
`CMDR_SEQ_WRITE_SEEDS=1` writer), each seed naming the routes it witnesses; the nextest replay in eight shards (§
"Decision: the CI budget"; twice, then reversed, verdicts only); the `CMDR_SEQ_DIGEST_OUT=<dir>` mode (one digest file
per input, named by the input's hash) with a cell proving it writes them; `CMDR_SEQ_WITNESS_DIR=<dir>`, an env-gated
cell that replays a directory of inputs and prints every `Route` variant none reached (M7 runs it over the grown
corpus); the route-coverage witness, split so it stays inside the shards: each shard asserts its seeds reached the
routes they name, read from the call trace only (a route the trace can't show gets a trace entry that shows it; a route
read off the program is asserted, not witnessed), and one static test asserts the named routes cover every variant of a
`Route` enum listing § "How the engine picks a route"; `fuzzing::shrink` behind `CMDR_SEQ_SHRINK`; and the Go filters,
with their Go tests: `CMDR_FUZZ_TARGETS` / `CMDR_FUZZ_SKIP_TARGETS` in `desktop-rust-fuzz.go` (applied to the build as
well as the runs; a name that matches no target fails, so a typo can't empty a job), `CMDR_MUTANT_PROPERTIES` /
`CMDR_MUTANT_SKIP_PROPERTIES` in `desktop-rust-property-mutants.go` (the same rule), `fuzzTargetMaxLen`'s
`write_sequences` entry with the Go test that reads `MAX_INPUT_LEN`, and a per-target `RUSTFLAGS` addition
(`--cfg tokio_unstable` for `write_sequences` only, in both the fuzz and the property-mutants build, beside
`fuzzTargetMaxLen`; § "Determinism"). No `[[bin]]` yet (loud rule 5).

**Intentions**: everything the target needs exists and is proven on nextest before the fuzz workspace sees it, so M6b is
wiring plus mutants.

**Landmines**: the 8 s nextest cap per shard (measure each, record in `fuzzing/DETAILS.md`); the Go filters' empty-env
behavior must stay exactly today's (every target, every record); the `ci-coverage` check reads workflow invocations, so
the filters change no registry entry.

**Test plan**: the sync, replay, and witness cells; a committed shrinker cell over a synthetic failure (the shrinker
takes the run-and-judge function as a parameter; the cell passes one that panics whenever a `Delete` step with `k ≥ 3`
remains) starting from a six-step program and ending at exactly that one step with `k == 3`;
`cd scripts/check && go test ./...` for the filters; clippy.

**DONE**: every seed passes its per-land replay within budget, every route is witnessed, the synthetic failure shrinks
to one step, the digest and witness-dir modes work, and the lane can run or skip one target and one property.

**As built** (correction, M6a): details in `fuzzing/DETAILS.md` §§ "Seeds and the replay", "Routes", "The fuzz entry and
the digest mode", "Shrinking", and "Determinism". Calls made against the plan:

1. **The S3 row renames as S3 does** (lead): new `InMemoryVolume::with_object_store_renames()` (a file in one call, a
   server copy then a delete, so a refused delete fails it with both names holding the bytes; a folder `NotSupported`
   with `rename_work` `CopyThenDelete`), modeled on `cmdr-s3`'s `rename_impl`; `with_renames_by_copy` is untouched for
   its cells. Every zip seed passes with S3 holding the archive, and two S3 zip seeds join. Yield 7's input no longer
   reproduces (its S3 swap now lands; #1696's refused-swap path is unchanged on other rows).
2. **The digest drift is fixed, not skipped** (lead): two seams of the named kinds, both `testing`-gated in cmdr-fs.
   `staging::restart_scratch_uuids_in_order()` restarts the counter per program (a pulled folder lists in APFS's
   name-hash order, so a leftover temp whose name counted on packed elsewhere), and `rt::freeze_wall_clock` stops
   `wall_now()` at the stores' frozen instant for the program (the mutator dated new folder entries by it, so a nested
   archive's bytes and size drifted). `run_program` holds a process-wide lock while both are set. The transcript now
   hashes raw bytes and real dates (no `<the wall clock>`, no entry-wise archive hash), and the determinism cell runs
   three-wide extracts again: measured, they don't drift (numbers in `fuzzing/DETAILS.md`).
3. **`k` leans small** (lead): bytes 0–191 fold onto `k` 0–47, 192–255 reach 48–237 in threes; a byte below 48 reads as
   itself, so no seed or recorded input needed migrating.
4. **Routes**: `Route` has 20 variants. The serial and concurrent drivers are read off the step (the engine's own
   `transfer_concurrency`, a `fuzzing` re-export), since on one paused thread the concurrent driver's calls look serial;
   every other route is read from the step's call slice. No ` (recovered)` rescue route: it needs two refusals in one
   landing, and a step draws one interrupt. `Witness` is gone: each seed names `Route`s.
5. **The shrinker and the witness-dir cell run under `cargo test`**, not nextest: a real artifact's shrink takes
   minutes, past the 8 s cap, and an env-gated cell is no reason for an override. A failure matches by its clause
   (`failure_key`), since paths and bytes change as the tree shrinks.
6. **The seeds' folder is a Rust-lane input**: `rust-test-scope.go` names `cmdr-operations` its reader, and `ci.yml`'s
   `rust` filter lists it (the Go test demands both).
7. **For M6b**: the fuzz target is `cmdr_operations::fuzzing::write_sequences(data)`; the lane filters, the per-target
   `RUSTFLAGS` (its own `--target-dir` under `fuzz/target/rustflags/`), and `fuzzTargetMaxLen` are in. A zip-heavy hunt
   now reaches Yield 9 within a few hundred programs: the target will find it until it's triaged. (Yield 6, #1695, which
   it also reached, is fixed.)

### M6b: the fuzz target and its mutants, with its CI jobs

**Scope**: `fuzz/fuzz_targets/write_sequences.rs` (one call), its `[[bin]]`, `cmdr-operations` with `fuzzing` in
`fuzz/Cargo.toml`, the lock brought in step, `write_sequences.mutants.json` with one record per clause message (at most
12), and, in the SAME commit, the two new nightly jobs (`fuzz-write-sequences`, `property-mutants-write-sequences`), the
skip lines on the existing `fuzz` and `property-mutants` jobs, both new jobs in the `report` job's `needs:`, and the
`fuzz` job comment's target count fixed. The fuzz job carries the weekly hunt too: its Sunday-picks-18000 seconds step
and `timeout-minutes: 350` (§ "Decision: the CI budget"; `-max_total_time` must leave the build, `cmin`, and the
artifact upload room inside the cap; no `-fork` in phase 1: one process is enough to measure yield). Before fuzzing, the
job runs the determinism step (§ "Determinism": the seeds twice under `CMDR_SEQ_DIGEST_OUT`, diffed); after, it uploads
the minimized corpus and the run's libFuzzer log as an artifact (`fuzz-seq-corpus`, 14-day retention), since M7 reads
coverage, exec/s, and unreached routes from them and an Actions cache can't be downloaded. Read `docs/tooling/ci.md` §
"Slow checks cadence" before wiring `report`. **Why one commit**: the nightly runs whatever is on `main`; a `[[bin]]`
that landed without the skips would push the `fuzz` job past 300 minutes and `property-mutants` past 90 that same night.

**Intentions**: the target joins the lane fully armed: every assertion provably able to fail at an input every run
starts from, and no existing job gets slower.

**Landmines**: `fuzz/Cargo.lock` gains dozens of crates; never `cargo update` broadly: start from the root lock's
versions and apply the `cargo update -p <crate> --precise <ver>` lines `fuzz-lock-in-step` prints; any vendored crate
the new graph links needs its `[patch.crates-io]` line repeated in `fuzz/Cargo.toml` (check with `cargo tree`);
libFuzzer runs LeakSanitizer per input, and an `Arc` cycle or the leaked fallback runtime could read as a leak: if so,
report to the lead, since `fuzzTargetOverrides` takes only entries naming an upstream finding (needs David's OK); a
mutant must keep every binding used (some crates deny `unused`); `fuzz-compile` now builds cmdr-operations on the
landing lane (measure it); the clauses assert in a FIXED order and the fuzz lane prints only the first panic, so a
record's input must make ITS clause the first to fail (a mutant that also trips an earlier clause is "caught by
something other than `expect`": pick the input, or the clause order, so it can't); candidate mutants, each to be
confirmed by hand against its seed before recording:

- clause 1: skip the ` (recovered)` rescue in `staged_write_landing.rs` after the way was cleared;
- clause 2: a blanket Overwrite on a dir-vs-dir clash replaces the dest folder instead of merging
  (`apply_volume_conflict_resolution`) (review: the old candidate, pruning a created folder without its emptiness
  listing, can't reach a dest-only file: a folder this op created held none);
- clause 3: `route_volume_copy` passes `true` for `is_move` into `route_archive_copy_into_with_provenance`;
- clause 4: a conditional policy reduces to Skip when it should overwrite;
- clause 5: `move_out.rs` deletes sources that had deep skips;
- clause 6: the remote swap uploads to the archive's own name (with continuable writes and a failed upload);
- clause 7: the reversal pops a created-file entry as reversed without deleting it, so the outcome still reads
  `RolledBack` (review: skipping `volume_rollback_with_progress` whole most likely reports `NotRolledBack`, which clause
  7 doesn't judge, so it would survive);
- the no-outcome arm of clause 9: a terminal emit removed from one driver's exit path;
- clause 8: `StagedWrite::abandon` deletes nothing;
- clause 9's settled-twice arm: the settle guard emits `write-settled` twice;
- clause 9's never-settled arm: `WriteSettledGuard`'s `Drop` skips its emit (the harness's 1 h timeout fires at once
  under auto-advance).

**Test plan**: `pnpm check mutant-records`; `CMDR_MUTANT_PROPERTIES=fuzz:write_sequences pnpm check property-mutants`
(record the per-record rebuild time; past 100 minutes for the set, try `CARGO_INCREMENTAL=1` per § "Decision: the CI
budget", then report to the lead); `CMDR_FUZZ_TARGETS=write_sequences CMDR_FUZZ_SECONDS=300 pnpm check fuzz`;
`pnpm check fuzz-lock-in-step fuzz-compile`; the replay and witness cells; a `workflow_dispatch` run of both new jobs,
the fuzz job once at the short length and once at the hunt's (the lead triggers them, since they need a push).

**DONE**: `fuzz:write_sequences` has a caught mutant per assertion message, the lane runs it clean for five minutes,
both new jobs ran green inside their timeouts (the fuzz job at both lengths, its determinism step included, its corpus
artifact uploaded), and the existing `fuzz` and `property-mutants` jobs don't build it.

**As built** (correction, M6b): the records, their inputs, and the jobs are in `fuzzing/DETAILS.md` § "The fuzz target
and its jobs" and `docs/tooling/ci.md` § "Slow checks cadence". Calls made against the plan:

1. **Five mutants differ from the candidates**, each because the candidate couldn't make its clause fire first:
   - clause 1: the ` (recovered)` rescue needs two refusals in one landing, which no step draws (M6a's call 4), and
     clauses 2–7 claim every byte a transfer touches. The record breaks the remote zip edit's stale-temp reap so it
     takes the archive's neighbors (`archive_edit/remote.rs`), on a zip-delete seed.
   - clause 2: a blanket Overwrite of a folder onto a folder merges before `apply_volume_conflict_resolution` reads the
     policy (`conflict.rs`' dir-vs-dir short-circuit), so that arm is dead for it (tried: the mutant survived every
     seed). The record breaks the copy's stale-temp reap so it takes a destination file for a temp (`cleanup.rs`).
   - clause 3: `routing.rs`' `false` and `true` lines aren't unique one-liners, and `copy_into.rs`' `should_delete`
     alone deletes nothing (a copy stamps no sources to sweep). The record turns `is_move` on at the top of
     `archive_copy_into_start`, which is the candidate's bug.
   - clause 8: `StagedWrite::abandon` meets no temp in any seed (the double writes a file only at the stream's end, and
     a fault answers without calling it). The record breaks `recovered_name.rs::discard_unplaced_temp`, a refused
     landing's temp cleanup.
   - clause 5 is the move INTO a zip (`copy_into.rs`, a move that skipped still deletes every source), since no seed's
     move out of a zip has a deep skip.
2. **Two seeds join** for the records no seed reached: an `OverwriteOlder` copy with an older destination, and a move
   into a zip that skips a clash (40 seeds).
3. **Tooling the jobs needed**: `CMDR_FUZZ_LOG_DIR` (the lane keeps each run's libFuzzer log for the artifact) and
   `--print-cargo-fuzz-version` (the determinism step runs cargo-fuzz before the lane installs it; `pinToPrint` moved to
   `scripts/check/print_pins.go` to keep `main.go` under its length limit). The witness-dir cell prints each failure's
   first line, which is how the records' inputs were picked.
4. **The corpus artifact is the grown corpus**, minimized only past the lane's 32 MiB budget, which 56-byte inputs won't
   reach in phase 1; a forced `cmin` would replay the whole corpus at the end of every night.
5. **`notify` joined `fuzz/Cargo.toml`'s `[patch.crates-io]`**: `cmdr-archive` already linked it unpatched, and
   `cmdr-operations` links it too.
6. **No build cache on either job** (the 10 GB ceiling), as `property-mutants` does. Measured on an Apple-silicon laptop
   (2026-12-04): a cold build of the target 3 min 47 s, a record's rebuild of cmdr-operations about 2 min (one crate,
   one core), and `CMDR_MUTANT_PROPERTIES=fuzz:write_sequences pnpm check property-mutants` 27 min for all 11, every one
   caught by its own message. Twice that on a hosted runner still fits 100 minutes, so `CARGO_INCREMENTAL` wasn't
   needed; the first nightly gives the hosted number. `fuzz-compile` took 13 s with cmdr-operations new to it.
7. **The five-minute run**: the first local run (`CMDR_FUZZ_SECONDS=300`) hit Yield 8 after about three minutes
   (`/box (1).zip` moved into `/box.zip`, clause 5). Rerun after items 8–10's fixes (`b2e77df2e9`, 2026-12-04, Apple
   silicon laptop): clean, 14,351 runs in 301 s (about 47 exec/s), coverage 46,573 → 48,174 edges, corpus 1,492 → 2,590
   inputs (it started from the first run's grown corpus). The `workflow_dispatch` runs (both lengths) need a push, so
   the lead triggers them; a dispatch runs every slow job, not only these two. LeakSanitizer is Linux-only, so the first
   CI run is its first verdict.

### M7: docs and the yield report

(Review round 3 folded the old weekly-hunt milestone into M6b's fuzz job and dropped the local one-hour hunt: an hour on
a laptop is less fuzzing than one nightly and says nothing the CI runs don't.)

**Scope**: `docs/testing.md` (the decision table names generated sequences), `docs/tooling/testing.md` (a paragraph on
the harness), `crates/cmdr-operations/DETAILS.md` (§ "Testing bar"), `fuzz/DETAILS.md` (§ "Targets", and anything about
non-parser targets that changed), `crates/cmdr-operations/src/fuzzing/` C+D.md finished; then, once `main` has run the
target for seven nightlies and one Sunday hunt (about 8.5 fuzzing hours), the yield report from those runs, each finding
triaged per loud rule 1 as it lands. Inputs: the jobs' `fuzz-seq-corpus` artifacts and `fuzz-artifacts` uploads
(`gh run download`), the witness-dir cell run over the last corpus, and the libFuzzer logs for edges and exec/s.

**Intentions**: the issue's "done when" is met, and the report answers "phase 2 or #1637" by a rule fixed now, before
any result can bend it. Every artifact gets exactly one class:

- **Ordering bug** (the phase-2 signal): a real bug per loud rule 1 (a plain `#[tokio::test]` beside the code reproduces
  it on a backend-table personality, and the behavior contradicts a written contract: `transfer/CLAUDE.md`,
  `archive_edit/CLAUDE.md`, or `docs/design-principles.md`'s data rules) whose shrunk program still needs two or more
  steps, or an interrupt at a specific call `k`. No existing grid cell could have been the one to catch it.
- **Single-op bug**: real by the same test, but its shrunk program is one uninterrupted step. Fixed and counted, and it
  argues for more hand-written grid cells, not for phase 2.
- **Harness bug**: a decoder, personality, oracle, determinism, or wrapper fault (the regression test needs the harness
  to fail, or the shrunk program doesn't replay). Fixed in `fuzzing/` or `safety_oracle/`, counted separately, never
  filed as a product bug.
- **Contract question**: the oracle flags behavior no doc settles. Goes to David (loud rule 2), counts as neither.

The report states: fuzzing hours and executions per second; corpus size and coverage (edges) per night, so a plateau
shows; each finding with its class, shrunk step count, and issue number; any `Route` variant the grown corpus never
reached (read by replaying the corpus through the witness); and the verdict by the rule: one or more ordering bugs →
recommend phase 2; none, with every route reached and coverage flat for the last three nights → recommend #1637's unread
areas; none but routes unreached or coverage still climbing → say so and recommend more hunting before deciding.

**Landmines**: single-source the mechanism in `fuzzing/DETAILS.md` and point to it from the others; `docs-reachable` and
`claude-md-length`; the report goes to the lead, who brings it to David (❌ no comment on #881 without David's go).

**Test plan**: `pnpm check --fast` (docs).

**DONE**: docs describe the harness; every artifact from the seven nightlies and the Sunday hunt has a class and, if
real, an issue; the report carries every number above and a verdict that follows from the rule.

## Yield so far

Findings before the fuzz lane runs, each to be triaged per loud rule 1 by the lead (none fixed in its milestone).

1. **A move of two form-twin files destroys one** (found in M3 by the hand hunt; single-op: one uninterrupted step).
   Program: Nested layout, seed 1, five files a side, SMB on A and SFTP on B, both bare; one step, `Move` from B,
   sources `0b110` (`/cafe\u{301}.txt` and `/caf\u{e9}.txt`, the same name in NFD and NFC), to A's folder #2 (`/inbox`,
   empty), `Overwrite`. The first lands, the second meets it as a look-alike clash and overwrites it, and the first's
   source is already swept: its bytes (`b006|…`) are on neither side ("a move removed a source that didn't land").
   `Skip` and `Rename` keep both; any overwrite (blanket, a conditional that holds, or a Stop answered with one) loses
   one. The person's consent covered a destination file that only existed because this operation put it there, so the
   oracle (authorization from the before snapshot) calls it lost; `transfer/volume/DETAILS.md` § "Look-alike names and
   new-name spelling" settled look-alikes against the DESTINATION only. **Fixed (#1691, `88224b0151`)**: a clash with an
   entry the operation placed itself is skipped (Rename keeps both) on every route, local and cross-volume
   (`crates/cmdr-operations/src/transfer/DETAILS.md` § "An item the batch itself placed"); the program is pinned as
   `crates/cmdr-operations/src/fuzzing/judge_tests.rs::a_move_of_two_form_twins_under_overwrite_loses_neither`. Two hand
   sweeps of 5,000 random programs each (`SplitMix` seeds `0x1691` and `424242`) show no form-twin failure left (558 and
   566 steps moved or copied both twins); with the fix off, the first seed's sweep hits this family 15 times.
2. **"approved delivery missing" at a ` (1)` name** (the #1691 sweep, seed `0x1691` round 644; present with the fix off
   too, so not caused by it; multi-step, interrupts drawn but unbuilt until M4). Input bytes (hex):
   `d46164b4929a14fbeacbb8e000b7281ae1eb5578390faa6e2d546cbd5d5bdfc83e294ff352b3d0ed0067ae1accc5d4ba37c2ece74123a963`.
   SMB (single-shot writes) on A, S3 on B, zip on A. Message:
   `/a (1) (a002|_fm) should be Deliver at test_side_a:/a (1), which holds a file (b002|\cj)`. **Harness bug, fixed
   (`f9d10c2fa6`)**: shrunk to three steps, the last a copy of `/Notes (1).txt`, `/a`, `/a (1)` onto A's root under Stop
   answered Rename for all, where A holds `/a`. The `/a` clash renames to `/a (1)`, so the later `/a (1)` meets the
   batch's own landing and numbers on to `/a (2)`, as `transfer/DETAILS.md` § "An item the batch itself placed" says;
   every byte delivered. The oracle predicted `/a (1)` as a plain delivery; clause 4 now leaves a name a Rename in the
   same batch may pick unjudged (like form twins; clauses 1, 3, 5 still judge it). Pinned as
   `fuzzing/judge_tests.rs::a_rename_pick_taking_a_later_sources_name_delivers_both`.
3. **"a temp was left unreported"** (the same sweep, round 851; present with the fix off too). Input bytes (hex):
   `9a53ecf5339015350a57c4a29b0758880e99df3a71b9b8d5f8e8fc12c67ebbd0d043d91f327d162a504c3cc854760c52f387be539278eaaa`.
   WebDAV on A, NFS on B (starts down, deletes and renames fail). Message:
   `["/a (1)/a.cmdr-tmp-…"] on test_side_a, and the outcome reports 0`. **Harness bug, fixed (`f9d10c2fa6`)**: shrunk to
   two moves. The first leaves a temp inside NFS's `/a` (excused: NFS refuses deletes); the second moves that folder to
   WebDAV's root under Rename, where `/a` is a file, so it lands as `/a (1)` carrying the leftover. The oracle's "a
   carried leftover is a delivery" rule saw only predicted files, and nothing under a cross-type clash is predicted; it
   now counts every scratch file under any source. Pinned as
   `fuzzing/judge_tests.rs::a_leftover_temp_carried_under_a_cross_type_rename_is_a_delivery`. A third hand sweep of
   5,000 random programs (`SplitMix` seed `0x881c0de`, interrupts decoded but unfired) after this fix: no failures.
4. **A copy into its own subfolder runs away when the same-volume guard's probe fails** (found in M4 by the hand hunt;
   one step with an interrupt at a specific call). `transfer/volume/copy.rs` Phase 0 refuses a same-volume copy whose
   destination is inside a source only when `is_directory(source)` answers `Ok(true)`, so an `Err` (a refused stat, a
   dropped session) lets `/album` copy into `/album/inner`, re-listing what it just wrote. Input bytes (hex):
   `030100000021c5dee0627e179a00`: same-volume SMB, Mirrored layout, seed 57029, five files; one step, `Copy` of
   `/album`, `/inbox`, `/x.txt` into `/album/inner`, `Skip`, `Fail(PermissionDenied)` at call 0 (the guard's probe). It
   nests about 65 levels of `/album/inner/album/inner/…` before a `SymlinkLoop` ends it; on S3 behind a starts-down
   outage (`4fdc30066ca3c5dee0627e179a01`, the same step at call 1) it ran three minutes without settling. No clause
   message: no user byte is lost, the volume fills. **Engine bug, fixed (#1693, `7fb94bec7e`)**: the guard fails closed
   (`transfer/volume/preflight.rs::refuse_destination_inside_source`, shared by the same-volume copy and move): the
   probe rides out an outage, and any answer but "a file" refuses, an error with its own typed failure on the source.
   The compress containment check (`archive_edit/fresh_plan.rs::validate_aliases`) had the same shape and fails closed
   too. Pinned as `fuzzing/judge_tests.rs::a_copy_into_its_own_subfolder_stops_when_the_guards_probe_fails`
   (`crates/cmdr-operations/src/transfer/volume/DETAILS.md` § "Dest-inside-source guard on the same volume").
5. **A conditional overwrite becomes a skip when a stat fails** (M4 hand hunt; one step, interrupt at a call).
   `conflict.rs::reduce_volume_conditional_resolution` reads both sides' `get_metadata` with `.ok()`, so a transient
   failure (a session blip, any fault) reads as "date unknown", which skips: an `OverwriteOlder` (or `OverwriteSmaller`
   without hints) the person approved doesn't happen, reported only as a skip. Input bytes (hex):
   `4c9312c33072ce981aaa583dff11`: WebDAV on both sides (A renames fail; B behind a starts-down outage), Flat layout,
   seven files, seed 39118; one step, `Move` from B of `/a`, `/café.txt`, `/notes.txt` to A's root, `OverwriteOlder`,
   `SessionBlip` at call 17 (B's stat of `/notes.txt`). Message:
   `approved delivery missing: /notes.txt (b000|bip) should be Overwrite at test_side_a:/notes.txt, which holds a file (a000|aho)`.
   No byte is lost (both files stay, `files_skipped: 3`); the doc calls an unknown date's skip "the safe default", and
   doesn't say whether a failed read is an unknown date, so this may be a contract question for David. All three hand
   hunts' "approved delivery missing" hits ran a conditional policy. **Engine bug, fixed (#1694, `468a71de7f`)**: a
   failed read is never an unknown date. The volume reducer asks each stat through `through_outages` (a blip is waited
   out and asked again) and fails the item on its side with what the wait can't cure; the local twin
   (`conflict.rs::reduce_with_stats`) fails it with the classified `io::Error`. Only a side that answered without the
   fact, or isn't there, still skips (`crates/cmdr-operations/DETAILS.md` § "Conditional conflict policies"). Replayed,
   the blip is ridden out and the overwrite is attempted; WebDAV A refuses its landing's rename, so the step fails,
   reported. Pinned as `fuzzing/judge_tests.rs::a_conditional_overwrite_rides_out_a_blip_on_its_stat`.

After both fixes: the three inputs above (items 4 and 5, plus item 4's S3 twin `4fdc30066ca3c5dee0627e179a01`) replay
clean, and a hand sweep of 5,000 random programs (`SplitMix` seed `0x16931694`, `k` drawn below 40, same-volume
transfers under an interrupt included again) settles every program in under 5 s with no failures: 3,506 interrupts
fired, 938 of them on same-volume transfers.

6. **A move into a zip completes while sources it couldn't remove stay, reported nowhere** (M5 hand hunt; one step with
   an interrupt, or a delete-refusing personality with none). `archive_edit/copy_into.rs::delete_originals` only logs a
   source whose removal failed (`Err(e) => log::warn!`), so the move ends in `write-complete` with `files_skipped: 0`
   and the originals still in place: no byte lost, but the person is told everything moved. A plain cross-volume move
   reports what it left. Input bytes (hex): `024a0203001cc1e6234a2a0c0705`: SFTP (renames fail, outage) on A, WebDAV on
   B with the zip, Deep layout, seed 59073; one step, `MoveIntoZip` from A, `Overwrite`, `SessionGone` at call 5.
   Message: `approved delivery missing: a completed move left ["/a/notes.txt"] on test_side_a and reported 0 left`.
   **Engine bug, fixed (#1695, `45eeeac58a`)**: a source the sweep can't remove (after it waited out the share) stops
   the sweep with `SourceNotRemoved`, as a plain cross-volume move's does, naming the leaf and the archive its copy
   landed in. The move-out direction had the same shape: a rewrite refused after a clean extract reported its bare
   refusal ("nothing moved"); it's now `SourceNotRemoved` too, unless the extract failed as well
   (`crates/cmdr-operations/src/archive_edit/DETAILS.md` § "A move whose sources couldn't be removed"). The
   random-program cells' skip for these programs is gone. Replayed, the edit commits, the sweep meets the gone session,
   and the step fails with `SourceNotRemoved` on `/a/notes.txt`. Pinned as
   `fuzzing/judge_tests.rs::a_move_into_a_zip_whose_source_stays_says_so`.
7. **A zip edit whose swap is refused after a session blip leaves its upload temp, reported nowhere** (M5 hand hunt; one
   step with an interrupt). Input bytes (hex): `024c0000004b9f24255a0e11061a`: same-volume S3 behind the outage double,
   Deep layout, seed 9375; one step, `MoveOutOfZip` of two entries to `/inbox/album/album`, Stop answered Overwrite,
   `SessionBlip` at call 26. The edit fails (`IoError` "does not support this operation": S3's rename, M5's As built
   call 6) and `/box.zip.cmdr-tmp-…` stays. Message:
   `a temp was left unreported: ["/box.zip.cmdr-tmp-…"] on test_side_a, and the outcome reports 0`. Without the blip the
   same refusal cleans its temp. **Engine bug, fixed (#1696, `b79c174183`)**: the blip hit the one stat that reads what
   the swap's refused move aside left (call 26, after the refused `rename` at 25), and a failed stat read as "can't
   tell", whose arm left the spare temp listed, and the move-out never handed it to any cleanup. That stat now waits a
   transport fault out (the swap is cut off at the move aside, and the resume asks the aside again, which settles it),
   as the landing's other settle stats do (`crates/cmdr-operations/src/transfer/DETAILS.md`, the aside-first swap); a
   stat that can't tell for another reason keeps the pinned "not the moment to guess" rule
   (`swap_landing_tests.rs::a_refused_move_aside_nobody_can_confirm_keeps_the_temp`), its temp listed for the
   operation's cleanup. The other archive-edit failure paths, checked: the move-out was the one route that skipped
   `EditLeftovers`, so its rewrite's temps went unreported and waited for the next launch; it now hands them off and
   names them as every edit does (`archive_edit/DETAILS.md` § "An upload temp the abandon couldn't delete"). Replayed,
   the blip is waited out, the temp goes, and the step fails with `SourceNotRemoved` (#1695's move-out arm) over the
   rename's refusal. Since M6a's S3 renames as S3 does, this input's swap lands, so the pin replays the same shape on
   SFTP (renames refused, behind the outage) moving out to SMB (`02420201004a9f24355a0e11061c`, the blip at call 28) and
   checks the resumed aside in the trace:
   `fuzzing/judge_tests.rs::a_zip_edit_whose_swap_is_refused_after_a_blip_takes_its_temp_away`. Both pinned inputs are
   committed seeds too.

After both fixes: items 6 and 7's inputs replay clean, and a hand sweep of 5,000 random programs (`SplitMix` seed
`0x16951696`, `k` drawn below 40, the random cells' zip-move skip gone) settles every program in under 0.4 s: 7,115
interrupts fired, six failures, all one family (item 8), present on `8ce09e5e82` too, so neither fix caused it.

8. **A move of an archive copy into the archive: its entries read as lost** (the #1695/#1696 sweep, rounds 312, 1106,
   1457, 1489, 1571, 2525; multi-step, any backend). A copy of `/box.zip` (`/box (1).zip`, or `/inbox/box.zip` after an
   earlier copy) is moved into `/box.zip`, where it lands as a `.zip` entry. Message, for example:
   `a move removed a source that didn't land: test_side_a:/box (1).zip!/album/two.bin (z007|…) is gone, and test_side_a:/box.zip! holds it under no real name`.
   The bytes are found inside the outer archive but at no entry name, so the suspicion is the snapshot
   (`fuzzing/judge.rs` with `safety_oracle/archive_read.rs`), which expands a `.zip` file but not a `.zip` entry nested
   in one, rather than the engine. Input bytes (hex):
   `0202000000034e2843a52a0a031600bd170b0515842c1511030383651603210f02c42b03030bc22f020a041f239b370a060c03bd53020706`,
   `000c000000741ce410cd1f040602888d2f01060710a348140524423c1a100306165f3302020f23905b030000b6cd43010000114b08020615`,
   `03060000005b9fe927fe0608042206050308030e00e125020722837e2309040c04454c00051346131c080406810a18090508c53919030707`,
   `010d00000053ddeb80cc3b020221207616010000c3ca26080427c4631303080803e609120816081b3a01070da3fb1e02081f23825f133107`,
   `010f0000004b92b780c7180a041525d92a001116a88e0513081c86500108061e05ce1d00000083631f020606a21d190c0312211b3b030511`,
   `0053000000333276005658110520c2c424110000036a2f01022686f71b03310440841d02060906eb17090110a3325a12030ac26d4c09041d`.
   **Harness bug, fixed (`04205b3d0b`)**: the moved copy rides inside as the entry `box (1).zip`, byte for byte, but the
   snapshot expanded only top-level archives, so its entries read as gone. It now expands a `.zip` entry inside an
   archive too (`<archive>!/<inner>!/<its inner>`, four levels), and the plan matches an entry to its innermost archive
   (`snapshot::archive_of`). All six inputs pass. Shrunk to two steps (`010100000053ddeb201216010000c38226080000`: a
   copy of `/box.zip` on one SMB share, then a move of `/album` and `/box (1).zip` into it), pinned as
   `fuzzing/judge_tests.rs::an_archive_moved_into_an_archive_keeps_its_entries_and_trips_clause_5_when_they_go` (a new
   `Tamper` change, `Change::ReplaceEntry`, breaks the landed entry inside a still-whole archive to prove clause 5 still
   bites) and a committed seed.

9. **A move out of an S3-held zip whose session goes for good mid-swap leaves the archive's name empty, its original
   whole only at its aside** (M6a seeded hunt, newly reachable once S3 renames; one step with an interrupt). Shrunk
   input (hex): `02440000005a38f6450b46080724`: S3 behind the outage double on A with the zip, Local on B, Deep layout,
   seed 63032; one step, `MoveOutOfZip` of three entries to `/album/inner`, `OverwriteSmaller`, `SessionGone` at
   call 36. The swap renamed the original aside (`/box.zip.cmdr-temp-…`), then the landing met the dropped session: the
   step fails `ServerConnectionLost` on `/box.zip`, the upload temp and the aside stay, `/box.zip` is gone. Message:
   `user bytes lost: z005|… (held at [("test_side_a", "/box.zip!/café.txt")]) is gone from every volume`. **Engine bug
   (lead's call), fixed (#1697, `4b276a86b5`; the kept-aside copy in `3f7793bc63`)**: a dropped session doesn't excuse a
   failure that never says where the original went (the same rule as `NewDataKeptAt` and `SourceNotRemoved`).
   `DisplacedDestination::keep_for_arrival` notes every original left at its aside on
   `WriteOperationState::kept_originals`, and every terminal names them: a failure wraps its cause in
   `OriginalsKeptAside`, a cancel lists them in `recovered` (archive edits through `EditLeftovers`, the volume copy and
   move through `DisplacedLedger`). That covers every aside swap, so a copy's Overwrite onto SFTP, WebDAV, MTP, ADB, or
   S3 gets it too, and a cross-type Overwrite's aside the share took away (which only logged its kept original). The
   oracle stays strict: the snapshot expands an archive's scratch sibling, whose entries wear the scratch class, and
   clause 1 counts them kept only when the outcome names their file. Replayed, the step fails `SourceNotRemoved` around
   `OriginalsKeptAside` naming `/box.zip.cmdr-temp-…`. Pinned as
   `fuzzing/judge_tests.rs::a_move_out_of_a_zip_whose_session_goes_mid_swap_names_the_original_at_its_aside` and a
   committed seed, plus
   `step_archive_tests.rs::clause_1_an_original_whole_only_at_its_aside_needs_the_failure_to_name_it`.

After the three fixes, a hand sweep of 5,000 random programs (`SplitMix` seed `0x16971692`, `k` drawn below 40) settles
every program, about 0.06 s each: one failure, item 10.

10. **A move into a zip whose session goes mid-swap: clause 2 reads the archive's dest-only entries as changed** (the
    item 8 and 9 sweep, round 1153; multi-step, one step with an interrupt). Input bytes (hex):
    `15eaec25665520bff58d5986030e5d2c8b9b1a0a140deab2b90b3e7546b4c60a59f0db873a1cdbf77c9835224ca93175371eade9bba8150d`.
    Shrunk to six steps (`01420000005320bf44000b03110804050a12000025344614000040305b020000c2801c00000043813110071e`):
    one SFTP server behind an outage, Nested layout, seed 48928, the zip on it; the last step a `MoveIntoZip` of `/a`
    and `/inbox` into `/box.zip!/inbox` under Rename, `SessionGone` at call 30. The swap set `/box.zip` aside and the
    session stayed gone, so the name is empty and the original whole at `/box.zip.cmdr-temp-…`; the failure names it
    (`OriginalsKeptAside` around `ServerConnectionLost`, #1697). Message:
    `dest-only file changed: test_side_a:/box.zip!/inbox/album was a folder, is gone`. Clause 6 already accepts the
    aside shape (with the session gone), clause 1 the reported aside, but clause 2 still looks for the dest-only entries
    at the archive's own name. Not caused by #1697's fix: clause 2 runs before clause 1 and saw the same empty name
    before it. **Harness bug, fixed (`b2e77df2e9`)**: every dest-only entry sits byte for byte inside the named aside
    (the aside is the archive's old bytes), so no byte is lost and the failure says where they are; the gap was the one
    clause 1 had before #1697's fix. Clause 2 now counts an archive's entry unchanged inside an aside the outcome names
    for that archive (`Accounts::kept_asides`, keyed by the `RecoveredOriginal`'s path), and nowhere else. Both inputs
    pass. Pinned as
    `fuzzing/judge_tests.rs::a_move_into_a_zip_whose_session_goes_mid_swap_keeps_its_dest_only_entries_at_the_named_aside`
    and a committed seed, plus
    `step_archive_tests.rs::clause_2_a_dest_only_entry_whole_only_at_its_archives_aside_needs_the_failure_to_name_it`,
    whose negative cells (no aside named, one named for another file, a named aside missing an entry) still trip
    clause 2. Clause 2's M6b mutant record still fails first on its own message against its seed.

Also fixed on this branch, filed while fixing item 1: #1692 (`831b59e752`), a local cross-FS move of one name from two
folders under Rename stopped with `SourceNotFound`; each top-level source now stages under a root of its own
(`named_destination.rs::Landings::apart`), so the repeat meets the final destination's conflict step.

Finding 5 also reproduced with no interrupt at all (fixed by the same commit): a side whose session starts down fails
the destination's stat, so `OverwriteOlder` skips (`00d102cb026c1d27249b5a080000`: `CopyOutOfZip` onto a starts-down
SMB, per-path preview hit).

## Top risks

1. **Determinism**: random temp names, `std`-clock cadences (the 2 s sweep barrier), unbiased `select!` (seeded in the
   fuzz build only, so the per-land replay judges by verdict and the digest check runs only there), and work off the
   runtime can make a call count mean different calls run to run, which breaks shrinking and replay. M2b proves each
   threat in § "Determinism" first and adds a named seam where one bites.
2. **Throughput and budget**: a zip step does disk I/O and a rewrite per input, and each mutant recompiles
   cmdr-operations under ASan; the existing `fuzz` (264 of 300 min) and `property-mutants` (69.5 of 90) jobs are full,
   so the target gets its own capped jobs (§ "Decision: the CI budget") and M6b measures them.
3. **False positives**: an impossible personality or an oracle clause stricter than the documented contract floods the
   hunt with non-bugs; the backend table and loud rules 2 and 3 are the guard, and each needs David's eye when it's
   wrong.

## Invariants (the close-out review checks these)

- Every assertion in `write_sequences` has a record in `write_sequences.mutants.json` whose input is a committed seed,
  and `pnpm check property-mutants` catches each one with its `expect` text.
- The fixed-spec `assert_operation_was_safe` behaves exactly as before for every existing caller.
- No production behavior changed outside the named seams and filed bug fixes; each fix has a red regression test that
  predates it.
- Every program decodes and runs on one paused `current_thread` runtime; every seed passes the per-land replay (verdict
  only) and gives equal digests in the seeded fuzz build's determinism step.
- No personality outside the backend table; no empty-file worlds; every generated file's bytes are unique.
- A byte only under a temp or rescue name that nothing reported counts as lost.
- `fuzz/Cargo.lock` is in step with the root; no vendored patch is missing from `fuzz/Cargo.toml`.
- The `fuzz` and `property-mutants` jobs neither build nor run `write_sequences`; its own jobs fit their timeouts.
- `OutageVolume::wrap` answers exactly as before; only `forwarding` forwards.
- Every `select!` under `src/` is as it was; the `write_sequences` fuzz build seeds tokio's RNG and refuses to compile
  without `tokio_unstable`; every new seam is gated `any(test, feature = "testing")`.
- Every replay shard stays under nextest's 8 s cap with no override.
- No milestone tags outside this file; the touched `CLAUDE.md`/`DETAILS.md` describe the code as it is.
