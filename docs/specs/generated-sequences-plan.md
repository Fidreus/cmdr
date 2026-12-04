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
   `fuzzing` feature, and any seam a milestone proves it needs and says why). Everything else under `src/` stays
   byte-identical outside bug fixes.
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
  and `testing::route_archive_delete` (`archive_edit/driver.rs`). Over a parent with no `local_path`, every
  existing-archive edit runs `engine::run_managed_edit` → `remote.rs::pull_apply_upload_swap`: pull to a local
  `ScratchDir` working copy, apply on the blocking pool (`spawn_blocking`), upload to a `.cmdr-tmp-*` sibling, swap. ❗
  So a zip step does real disk I/O and leaves the async runtime; see § "Determinism".
- **Volume delete**: `delete::delete_volume_files_with_progress_inner` (what `safety_grid_tests.rs`' delete cells drive)
  or the managed delete start; M2 picks the managed one if it routes over `FakeVolumes`, else the inner driver.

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
- `forward_volume_methods!`: the macro a new double builds its forwarding from.
- `OutageVolume` (`transfer/outage_volume_test_support.rs`): ❗ `#[cfg(test)]` only (`transfer/mod.rs`), so a
  `testing`/`fuzzing` build can't reach it. `go_away`, `become_reachable`, `drop_at_write(n)`,
  `drop_at_rename(n, side)`, `hang_reconnects`, and more; waits use `OutagePolicy` (`testing::OutagePolicy`, budget and
  cadence) and `crate::rt::Instant` (the runtime's clock, so a paused clock drives it: verified by reading
  `outage_slot.rs` and `transfer/volume_outage.rs`'s imports; the runtime-clock claim for `crate::rt` itself is
  unverified).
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

### The oracle today

`transfer/volume/safety_oracle.rs` (`any(test, feature = "testing")`, re-exported as `SafetySpec`,
`assert_operation_was_safe`): three clauses over a FIXED spec the cell writes by hand. Clause 1: every source content
survives on either side (searched by content, fixture contents unique). Clause 2: listed deliveries at their paths.
Clause 3: listed dest-only files byte-identical. It can't judge a generated program: it needs a spec per program, it
counts a byte under a `.cmdr-tmp-*` or ` (recovered)` name as safe whether or not anything told the user, it never
checks that a copy left its source alone, and it knows nothing of zip entries. `transfer/volume/CLAUDE.md` makes it the
one statement of data safety ("Assert it through `safety_oracle.rs`, ❌ never inline"), so the generalization grows it
in place.

### The fuzz lane and property mutants

- `fuzz/` is its own workspace on the pinned nightly; every command passes `-O -a`; targets are thin calls into a
  crate's `fuzzing` seam behind a `fuzzing` feature; `fuzz/Cargo.lock` must stay in step with the root
  (`fuzz-lock-in-step`), and the root `[patch.crates-io]` doesn't reach it (`fuzz/CLAUDE.md`). `fuzz-compile`
  type-checks every target on stable on the landing Rust lane.
- `desktop-rust-fuzz.go` runs EVERY target for `CMDR_FUZZ_SECONDS` (default 60); there is no per-target filter today.
  CI: `slow-checks.yml` job `fuzz`, nightly 03:00 UTC, `CMDR_FUZZ_SECONDS=1200`, `timeout-minutes: 300`, 13 targets
  today (about 260 minutes of fuzzing plus the build, by the workflow comment's arithmetic: the comment still says ten).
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
  the harness gets from a small structural shrinker over the decoded `Program` (M6), after `cargo fuzz tmin`'s byte
  pass.
- **Plus a nextest replay of the committed seeds**, in `cmdr-operations`' own tests. **Why**: the fuzz lane is nightly
  and CI-only; the replay makes every seed (each a past finding or a coverage witness) a regression on every land, and
  it hosts the determinism check and the route-coverage witness. These are example tests, so they carry no mutant
  records.
- **The longer scheduled hunt**: a weekly run of `write_sequences` alone, hours long, in its own job (M7).
- **Where the harness lives**: `crates/cmdr-operations/src/fuzzing/`, behind a new `fuzzing` feature that implies
  `testing` (it needs `TestOperations`, `FakeVolumes`, the doubles) and `tokio/test-util` (a paused clock). The crate
  dev-depends on itself with `fuzzing` on, as `cmdr-archive` does, so clippy lints it. The fuzz target is one call:
  `cmdr_operations::fuzzing::write_sequences(data)`.

## The input: bytes become a short program

### Shape

```
byte 0       layout selector (low 2 bits; append-only meaning, like `archive_index`'s FORMATS)
bytes 1-2    personality of side A (u16 LE)        bytes 3-4    personality of side B
byte 5       world: same-volume pair (bit 0), zip on none/A/B (bits 1-2), tree size class (bits 3-5)
bytes 6-7    tree seed (u16 LE)
then         steps, STEP_LEN bytes each (6), at most MAX_STEPS (8); a partial trailing step is ignored
```

- **Every field reads modulo its range**, so every byte string decodes and no input is rejected. A byte deleted from the
  steps region drops or shifts one step, which is what makes `tmin` shrink to short sequences.
- **`Program::encode` is the inverse**, and `decode(encode(p)) == p` is a unit test over a generated set of programs.
  Seeds are written FROM programs listed in Rust (`fuzzing/seeds.rs`), and a test asserts each committed seed file
  equals `encode` of its listed program, so the corpus stays reviewable as code.
- **`Program`'s `Debug` is the readable listing** a failure prints: the personalities by name, the starting tree, and
  one line per step with its resolved paths and interrupt.

### Personalities

Sixteen bits per side, each a knob: atomic replace rename, renames by copy, whole publish, cut-off writes land late,
continuable writes, single-shot writes, copy within, remote (not `operations_are_local`) with a window of one or four,
sibling duplicates, composed new names, unknown-length writes, an outage wrapper (`OutageVolume`), backend kind (two
bits: local, SMB, MTP, S3), and tight capacity. `Personality::normalize` maps the bits through one table of what each
real backend presents (`crates/cmdr-*/DETAILS.md` for each backend's answers; for example sibling duplicates imply MTP,
a window of one, and no atomic replace; whole publish implies S3 and renames by copy), so loud rule 3 holds by
construction. The table lives beside the decoder with a one-line source per row.

### World

- A tree per side from the seed: up to two levels of folders and up to eight files, names from a fixed pool chosen to
  clash across sides (`notes.txt`, `album/`, `album/one.bin`, `a`, `x (1).txt`, a case variant, an NFD/NFC pair).
- **Every file's bytes are unique** (a side-and-id prefix), in three size classes: small, one chunk plus one byte
  (crosses `IN_MEMORY_STREAM_CHUNK_SIZE`), three chunks. No empty files: the oracle tracks bytes by content, and two
  empty files are indistinguishable (a follow-up can add path-tracked empties).
- Dates from the seed via `set_modified_at`, so `OverwriteOlder` both fires and doesn't.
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

- **The count is global per step**: a `ScriptedVolume` wraps each side (outermost, over any `OutageVolume`), built on
  `forward_volume_methods!`, and every `Volume` call on either side bumps one shared counter. At call `k` it fires the
  step's interrupt, once. Kinds: none; fail the call (`IoError`, `PermissionDenied`, `StorageFull`, or the transport
  fault `DeviceDisconnected`, by argument); cancel; cancel with rollback; pause then resume; pause then cancel; session
  blip (`OutageVolume::go_away` then `become_reachable`, so the first reconnect succeeds); session gone (no reconnect:
  the `OutagePolicy` budget runs out under the paused clock); late landing (on a failed `write_from_stream` under the
  late-landing personality, plant the partial at the write's target after the engine's next call on that path, as the
  cell in `staged_write_tests.rs` does by hand).
- **Cancel at progress `n`** is its own kind, fired from the sink (`emit_progress`), as `CancelOnFirstProgressSink`
  does.
- **The op id may not exist yet when call `k` fires**: the op can start running before `start_volume_copy` returns. A
  firing that needs the id parks that volume call on a `Notify` until the harness, back from the start, publishes the
  id; then it fires and the call continues. Single-threaded scheduling makes this deterministic.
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
- **Known threats, checked in M2 before any hunting**: `spawn_blocking` in the zip edits (tokio's paused clock is meant
  not to auto-advance while a blocking task runs: unverified for the pinned tokio, so test it); `.cmdr-tmp-<uuid>` temp
  names, random and sorted among the user's names in every listing, so a walk's order (and so which call is `k`) can
  differ run to run; the process-wide `NEXT_NODE` counter in `in_memory.rs` (identities differ across inputs, which is
  harmless as long as nothing orders by them). If the temp names break determinism, M2 adds an engine-scoped temp-name
  minter seam (a builder option, defaulting to uuid) rather than living with it.
- The replay test runs each seed twice and compares a digest of the call trace, the events, and the final snapshot.

### Shrinking

`cargo fuzz tmin` minimizes the bytes; then `fuzzing::shrink` (M6) works on the decoded `Program`: drop each step, lower
each `k`, clear personality bits one at a time, reduce the tree, keeping a change whenever the same assertion still
fails (caught with `catch_unwind`, compared by assertion message). It prints the shrunk program's listing and its
encoded bytes, ready for a seed and a hand-written regression test. Driven from a nextest cell gated by an env var
(`CMDR_SEQ_SHRINK=<path>`), so it needs no nightly.

## What the oracle checks

After every step, the harness takes a `Snapshot` of both sides: every path with its kind and bytes, with `/box.zip`
expanded into its entries (`/box.zip!/<inner>`) so the same clauses judge zip contents, and every name classified as the
user's, a temp (`.cmdr-tmp-*`), or an engine-chosen rescue or aside name. The step oracle compares the before and after
snapshots under the step's AUTHORIZATION: what the person approved destroying (the shadowed dest file in a file→file
clash under Overwrite, or under a conditional policy whose condition held in the before snapshot; a Delete's targets; a
ZipEdit's deleted entries; a Touch's old bytes). Each clause is one `assert!` with a fixed message, which is the
mutant's `expect`:

1. **"user bytes lost"**: every unauthorized content in the before snapshot (either side, zip entries included) is in
   the after snapshot at a user's name, OR at an engine-chosen name the terminal event names (`NewDataKeptAt.kept_at`,
   `OriginalsKeptAside`, `NewFilesKept`, `CancelRollback.staged_leftovers`). New: a byte only under a temp or rescue
   name that nothing reported counts as lost, which is the issue's "the failure must name where the new bytes went".
2. **"dest-only file changed"**: every destination path no source item shadows is byte-identical (the merge invariant,
   zip entries included).
3. **"a copy changed its source"**: after a copy (any interrupt), the source side is byte-identical, zip included. New.
4. **"approved delivery missing"**: on `emit_complete`, each source file is where its policy puts it (no clash: its
   mapped path; Overwrite: the source's bytes there; Skip: the dest's kept, the source's not there; Rename: the source's
   bytes at a sibling; conditional: decided from the before snapshot's sizes and dates); after a completed move, each
   moved file is gone from the source.
5. **"a move removed a source that didn't land"**: a source file (or zip entry, for a move out) gone from the source has
   its bytes at the destination. Narrower than clause 1 on purpose: it names the move-out and sweep bugs.
6. **"the archive is torn"**: `/box.zip` either holds its before bytes exactly or parses whole (`zip::ZipArchive`) with
   the step's resulting entry set; no state in between.
7. **"a rollback left new files"**: after `emit_cancelled` with `RolledBack`, the destination holds no path the step
   created except those the event reports kept; `PartiallyRolledBack` names what it skipped.
8. **"a temp was left unreported"**: after `leftover_cleanups_settled`, no `.cmdr-tmp-*` remains anywhere unless the
   terminal event reports it or the volume refused its delete (delete-failing personality, a session gone).
9. **"the operation never settled"** / **"the operation settled twice"** / **"the operation panicked"**: exactly one
   terminal event, then `emit_settled` once, and no panic outcome on the settle.

A last global check after the program: every byte in the starting world that no step authorized destroying is still
reachable (clause 1 over the whole program, so damage split across two steps can't hide).

**Single-sourced**: the clauses live in `transfer/volume/safety_oracle.rs`, grown into a `safety_oracle/` directory
(`spec.rs`: the existing fixed-spec `assert_operation_was_safe`, unchanged for its callers; `snapshot.rs`; `step.rs`:
the clauses above, sharing `try_read_all` / `collect_contents`). The existing three clauses are clauses 1–3's ancestors;
`spec.rs` keeps its exact semantics so the grids don't move. The facade re-exports the new items for `fuzzing/`.

## Milestones

Sequential, one agent each. Each reads this whole file first, works in the `worktree-generated-sequences` worktree,
commits its milestone, and reports in ≤350 words.

### M1: the doubles reach every route

**Scope**: new `InMemoryVolume` knobs: `with_atomic_replace_rename()` (answers `supports_atomic_replace_rename`; its
forced rename already replaces in one map update), `with_copy_within()` (`supports_copy_within` plus `copy_within` for
the same instance), `with_single_shot_writes()` (`write_is_single_shot` true for a known length; honest, since the
double creates the file only at the stream's end), and `with_remote_window(n)` (`operations_are_local` false,
`max_concurrent_ops` n). Widen `OutageVolume` (and its `_impl`) from `cfg(test)` to `any(test, feature = "testing")`.

**Intentions**: every route in § "How the engine picks a route" becomes reachable from a plain double, so the
personality table can draw it. Each knob models what a named real backend does (`crates/cmdr-fs/DETAILS.md` § "The
faults `InMemoryVolume` can be told to have": ❌ no fault shapes that aren't about a real backend).

**Landmines**: `copy_within`'s contract (`Volume::copy_on_server`, `StreamWritten`, `WriteMode`) and
`cmdr_fs::volume::conformance::assert_copy_within_matches_what_is_offered`, which a knob that claims copies must pass;
`InMemoryVolume` has ~169 `new(...)` sites, so every default stays as it is; widening `OutageVolume` exposes dead-code
lints only a `testing` build reports (`lib.rs`' `not(feature = "testing")` allow).

**Test plan**: per knob, a cmdr-fs unit test (red first) plus one engine cell proving the route now runs: a file→file
Overwrite onto `with_atomic_replace_rename` lands through `replace_in_one_step` (no aside rename in the call log), a
copy onto `with_copy_within` with the same volume on both sides calls `copy_on_server`, a remote window of one runs the
serial window. `cargo nextest run -p cmdr-fs in_memory` and the touched cmdr-operations cells; clippy.

**DONE**: four knobs with tests and a line each in `crates/cmdr-fs/DETAILS.md`; `OutageVolume` reachable from a
`testing` build; nothing else changed.

### M2: programs, worlds, and a deterministic executor

**Scope**: the `fuzzing` feature and `src/fuzzing/` (`mod.rs`, `program.rs`, `personality.rs`, `world.rs`, `run.rs`,
plus `CLAUDE.md`/`DETAILS.md`): decode/encode, `Personality::normalize` with its backend table, world building, the
runtime and engine setup, managed `Copy`, `Move`, `Delete`, `Touch` steps with no interrupts, the settle and cleanup
waits, a sink that answers every prompt, and the replay entry `fuzzing::run_program(&Program) -> Ran`. Only clause 9
asserts yet.

**Intentions**: a program runs end to end through the same starts a click reaches, deterministically. Prove the
determinism threats in § "Determinism" one by one before building on them.

**Landmines**: the `testing` feature pulls `cmdr-listing` and `cmdr-local/testing`; the public-surface cap counts a
`fuzzing`-gated item as a gated door (`scripts/check/checks/DETAILS.md`, `isGated`), so keep everything behind it;
`claude-md-details-sibling` wants the C+D pair; `VolumeCopyConfig { progress_interval_ms: 0, .. }`; register volumes in
`engine.volumes()` before a start names them; a same-volume pair is ONE `Arc` registered once (`Arc::ptr_eq` decides the
route); the delete start may not route over `FakeVolumes` (fall back to the inner driver and say so in `DETAILS.md`).

**Test plan**: `decode(encode(p)) == p` over a few hundred generated programs and `decode` total over random bytes; a
determinism cell (each of a dozen hand-written programs run twice, equal digests); one hand-written program per
personality row reaching its route; `cargo nextest run -p cmdr-operations fuzzing::`; clippy.

**DONE**: programs decode, run, and settle deterministically; any temp-name or blocking-pool nondeterminism found is
fixed by a named seam, documented in `fuzzing/DETAILS.md`.

### M3: the step oracle

**Scope**: grow `safety_oracle.rs` into `safety_oracle/{spec,snapshot,step}.rs`, implement `Snapshot` and clauses 1–5
and 8 for non-zip steps, authorization per step kind, and the end-of-program global check; wire them into `run.rs`.

**Intentions**: characterize, then convert: express the safety grid's Tier A and Tier B cells and the safe-replace
grid's non-journal cells as programs (where the vocabulary reaches them) and prove the new oracle passes all of them and
fails each when the cell's fixture is broken by hand (delete a dest-only file mid-op through a wrapper, and so on). The
fixed spec API stays byte-for-byte in behavior.

**Landmines**: content identity breaks if two generated files share bytes (assert uniqueness when building the world);
Rename's `name (1)` shifts whole folders (search by content, never by path, as clause 1 does today); cross-type clashes
are never authorized destruction (a blanket Overwrite never crosses types; an answered one sets the dest aside); the
conditional policies decide from the BEFORE snapshot; `CancelRollback`'s and the kept-variants' exact fields need
reading in `types/events.rs` and `types/errors.rs` (this plan only names them).

**Test plan**: the characterization programs green; a negative cell per clause (a hand-built after-snapshot that
violates it trips exactly that message); the existing grids untouched and green
(`cargo nextest run -p cmdr-operations safety_grid safe_replace_grid merge_tests move_merge_tests`).

**DONE**: every non-zip clause asserts after every step, with a negative cell each; `transfer/volume/DETAILS.md` § "The
safety oracle" describes both APIs.

### M4: interrupts and prompts

**Scope**: `fuzzing/scripted_volume.rs` (the global counter and every interrupt kind in § "Interrupts"), the
id-publishing park, cancel at progress, the pause tasks, session blip and gone through `OutageVolume` (with an
`OutagePolicy` whose budget the paused clock exhausts in virtual seconds), late landing, Stop-policy answers, the
preview cache axis, and clauses 7 and 9's panic arm.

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

**Test plan**: a hand-written program per zip step and per interrupt landing in each of pull, apply, upload, and swap;
the remote-edit cells in `archive_edit/remote_tests.rs` re-expressed as programs where they fit.

**DONE**: zip steps run under the full oracle, deterministically.

### M6: the fuzz target, seeds, mutants, and the reproduce loop

**Scope**: `fuzz/fuzz_targets/write_sequences.rs` (one call), its `[[bin]]`, `cmdr-operations` with `fuzzing` in
`fuzz/Cargo.toml`, the lock brought in step, seeds written from `fuzzing/seeds.rs` into `fuzz/seeds/write_sequences/`
(with the sync test), `write_sequences.mutants.json` with one record per clause message, the nextest replay of every
committed seed (twice, digests equal), the route-coverage witness (every route tag in § "How the engine picks a route",
derived from the call trace where the trace shows it, from the program where it can't, is reached by some seed),
`fuzzing::shrink` behind `CMDR_SEQ_SHRINK`, and a `CMDR_FUZZ_TARGETS` filter in `desktop-rust-fuzz.go` (with its Go
test) so one target runs alone.

**Intentions**: the target joins the lane fully armed: every assertion provably able to fail at an input every run
starts from, every route witnessed, a finding reproducible and shrinkable without a nightly.

**Landmines**: `fuzz/Cargo.lock` gains dozens of crates; never `cargo update` broadly: start from the root lock's
versions and apply the `cargo update -p <crate> --precise <ver>` lines `fuzz-lock-in-step` prints; any vendored crate
the new graph links needs its `[patch.crates-io]` line repeated in `fuzz/Cargo.toml` (check with `cargo tree`);
libFuzzer runs LeakSanitizer per input, and an `Arc` cycle or the leaked fallback runtime could read as a leak: if so,
report to the lead, since `fuzzTargetOverrides` takes only entries naming an upstream finding (needs David's OK); a
mutant must keep every binding used (some crates deny `unused`); `fuzz-compile` now builds cmdr-operations on the
landing lane (measure it); candidate mutants, each to be confirmed by hand against its seed before recording:

- clause 1: skip the ` (recovered)` rescue in `staged_write_landing.rs` after the way was cleared;
- clause 2: rollback deletes a created folder without the emptiness listing (`prune_created_dir_if_empty`);
- clause 3: `route_volume_copy` passes `true` for `is_move` into `route_archive_copy_into_with_provenance`;
- clause 4: a conditional policy reduces to Skip when it should overwrite;
- clause 5: `move_out.rs` deletes sources that had deep skips;
- clause 6: the remote swap uploads to the archive's own name (with continuable writes and a failed upload);
- clause 7: the cancel-with-rollback path skips `volume_rollback_with_progress`;
- clause 8: `StagedWrite::abandon` deletes nothing;
- clause 9: the settle guard emits `write-settled` twice.

**Test plan**: `pnpm check mutant-records`; `pnpm check property-mutants` (minutes; record the per-mutant time, which
the nightly job pays); `CMDR_FUZZ_TARGETS=write_sequences CMDR_FUZZ_SECONDS=300 pnpm check fuzz`;
`pnpm check fuzz-lock-in-step fuzz-compile`; the replay and witness cells.

**DONE**: `fuzz:write_sequences` has a caught mutant per clause, the lane runs it clean for five minutes, and every seed
replays deterministically on nextest.

### M7: the scheduled hunt and the CI budget

**Scope**: a weekly hunt of `write_sequences` alone (hours, `CMDR_FUZZ_TARGETS` plus `CMDR_FUZZ_SECONDS`, optionally
libFuzzer's `-fork` across the runner's cores through a lane env var), with its corpus cached apart from the nightly's
and its red run reported like slow-checks' (`report` job: read `docs/tooling/ci.md` § "Slow checks cadence" first); then
the nightly `fuzz` job's budget: one more 20-minute target plus a heavier build against `timeout-minutes: 300` (split
the job or lower the per-target time if it no longer fits, and fix the "ten targets" comment).

**Intentions**: the long hunt runs without anyone remembering it, fails loudly, and leaves the artifact.

**Landmines**: GitHub-hosted runner limits (6 hours a job); the shared fuzz corpus cache key; `property-mutants`'
nightly job gains the cmdr-operations rebuilds measured in M6.

**Test plan**: Go tests for the new env handling; a `workflow_dispatch` run of the new job (the lead triggers it, since
it needs a push).

**DONE**: a green manual run of the weekly hunt, and a nightly `fuzz` job that still fits its timeout.

### M8: docs, a first hunt, and the yield report

**Scope**: `docs/testing.md` (the decision table names generated sequences), `docs/tooling/testing.md` (a paragraph on
the harness), `crates/cmdr-operations/DETAILS.md` (§ "Testing bar"), `fuzz/DETAILS.md` (§ "Targets", and anything about
non-parser targets that changed), `crates/cmdr-operations/src/fuzzing/` C+D.md finished, and a local hunt (an hour,
`CMDR_FUZZ_SECONDS=3600`), each finding triaged per loud rule 1.

**Intentions**: the issue's "done when" is met, and the report gives David the numbers phase 2's go/no-go needs:
executions per second, coverage growth, findings (with issue numbers), and any route the corpus still doesn't reach.

**Landmines**: single-source the mechanism in `fuzzing/DETAILS.md` and point to it from the others; `docs-reachable` and
`claude-md-length`.

**Test plan**: `pnpm check --fast` (docs).

**DONE**: docs describe the harness, the hunt ran, findings are filed, and the yield is reported.

## Top risks

1. **Determinism**: random temp names and the blocking pool can make a call count mean different calls run to run, which
   breaks shrinking and replay. M2 measures it first and adds a seam if needed.
2. **Throughput and budget**: a zip step does disk I/O and a rewrite per input, and cmdr-operations under ASan is a big
   build, so the nightly job's 300-minute cap and property-mutants' per-record rebuild may not fit.
3. **False positives**: an impossible personality or an oracle clause stricter than the documented contract floods the
   hunt with non-bugs; the backend table and loud rules 2 and 3 are the guard, and each needs David's eye when it's
   wrong.

## Invariants (the close-out review checks these)

- Every assertion in `write_sequences` has a record in `write_sequences.mutants.json` whose input is a committed seed,
  and `pnpm check property-mutants` catches each one with its `expect` text.
- The fixed-spec `assert_operation_was_safe` behaves exactly as before for every existing caller.
- No production behavior changed outside the named seams and filed bug fixes; each fix has a red regression test that
  predates it.
- Every program decodes, runs on one paused `current_thread` runtime, and replays with an equal digest.
- No personality outside the backend table; no empty-file worlds; every generated file's bytes are unique.
- A byte only under a temp or rescue name that nothing reported counts as lost.
- `fuzz/Cargo.lock` is in step with the root; no vendored patch is missing from `fuzz/Cargo.toml`.
- No milestone tags outside this file; the touched `CLAUDE.md`/`DETAILS.md` describe the code as it is.
