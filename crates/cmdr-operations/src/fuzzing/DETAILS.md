# Generated write sequences: details

Plan and decisions in flight: `docs/specs/generated-sequences-plan.md` (getcmdr/cmdr#881). This file describes what's
built.

## Personalities

A side's 16 input bits, low to high:

- **0–2 backend**: Local, SMB, SFTP, WebDAV, S3, NFS, MTP, ADB (`Backend::ALL`'s order is the encoding).
- **3–4 window**: an index into `WINDOWS` (1, 2, 4, 10), read only on a row whose window is its concurrency setting
  (`RowWindow::Setting`: every remote row but MTP, which is fixed at one).
- **5 single-shot writes**: SMB only (its compound write for a small file).
- **6 outage**: `OutageVolume::forwarding` over the store, on a row that holds a session.
- **7 starts down**: with bit 6, the session starts dropped and the server reachable, so the first reconnect succeeds.
- **8 deletes fail**: `with_delete_failing`, any row (a share that refuses every delete).
- **9 renames fail**: `with_rename_failing(PermissionDenied)`, any row but S3 (its rename is a copy and a delete, which
  bit 8 already refuses).
- **10–15**: free, ignored.

`Personality::normalize` is total: a knob the row doesn't vary reads as off, and `encode` writes back only the bits
`normalize` read, so `normalize(encode(p)) == p` over every u16 (`personality_tests.rs`). There are 320 distinct
personalities; the stack cell builds every one.

### The table (`Backend::row`)

Each row copies its backend's `Volume` overrides, cited on the row (verified by reading each crate's
`src/volume/volume_impl.rs` and `cmdr-local/src/platform/local_posix.rs`, 2026-12-04):

- **Local**: local, atomic replace rename, unknown-length writes, continuable writes; no session.
- **SMB**: atomic replace rename, copy within, composed names, unknown-length and continuable writes, single-shot drawn.
- **SFTP**: copy within, composed names, unknown-length writes.
- **WebDAV**: copy within, cut-off writes land late, composed names.
- **S3**: whole publish, object-store renames (`with_object_store_renames`: a file renames in one call, a server copy
  then a delete; a folder's `rename_work` is copy-then-delete; every world file sits under S3's part floor), composed
  names, unknown-length writes.
- **NFS**: atomic replace rename, composed names, unknown-length writes.
- **MTP**: window one, sibling duplicates; no session (no `connection_state`, no `attempt_reconnect`: its unplug is a
  `DeviceDisconnected` fault, so it never draws the outage double).
- **ADB**: copy within, sibling duplicates, unknown-length writes.

Every side gets its own lane (`with_lane_key(name)`; the outage double owns the same one), and a session-holding row's
plain double reports `ConnectionState::Direct` as its backend always does. Under the outage double the session's state
shows instead (`../transfer/DETAILS.md`, the outage double).

Decision: the windows vary on every row whose backend reads `max_concurrent_operations(BACKEND)` (SFTP, WebDAV, S3, NFS,
ADB too), not only SMB's slider. Why: each of those backends sizes its window from the same host setting.

Decision: "starts disconnected" is an outage-double state, never `with_connection_state(Disconnected)` on a plain
double. Why: a plain double still serves every call, so it would report a dropped session while answering like a live
one, which no backend does.

### The pair rules (`Pair::normalize`)

At most one Local side, and a same-volume pair is never Local: the app hands a pair whose both sides have a `local_path`
to the local engine, so the volume engine never sees either shape. A second Local side (or a same-volume Local one)
plays SMB with its knob bits kept, so every input still decodes. Side B's bits are ignored for a same-volume pair.

## The wrapper stack

`Personality::store(name)` builds the knobbed `InMemoryVolume` (seed it before stacking); `Personality::stack` wraps it
in `OutageVolume::forwarding` when the session is an outage, then in `ScriptedVolume`. The stack cell asserts, per
personality, that the stack's `Answers` (`../transfer/capability_answers_test_support.rs`) equal the store's (the
wrappers add nothing; with a down session, the two gated calls refuse) and that the store's answers are the row's, plus
the connection state, the lane, and both fault knobs through the whole stack.

## The call trace

`ScriptedVolume`'s full forward (`forward_volume_methods!` with `traced by trace`) records every async call in the
`CallTrace` both sides share: side, method, the `&AppPath` / `&[AppPathBuf]` arguments, and the calling thread. A call's
index is its global count. A derived method (`open_read_stream_for_copy`, `delete_files`) is recorded once, as the
engine called it, and reaches the inner volume whole. Sync capability getters carry no I/O and aren't recorded. The
server-copy pair swaps a `source` that is the wrapper for its inner volume at each layer, so a same-volume server copy
still runs on the store.

## The input (`program.rs`)

`Program::decode` is total (every field reads modulo its range; a short header reads as zeros; a partial trailing step
and everything past `MAX_INPUT_LEN`, 56, are ignored), and `Program::encode` is its inverse (`program_tests.rs`).
Header:

- **Byte 0** low two bits: the `Layout` (Flat, Nested, Deep, Mirrored; append-only).
- **Bytes 1–4**: side A's and side B's personality bits (§ "Personalities").
- **Byte 5**: bit 0 same-volume pair, bits 1–2 the zip side (none, A, B; B reads as A in a same-volume pair), bits 3–5
  files per side minus one, bit 6 barriers at the end (else after every note), bit 7 free.
- **Bytes 6–7**: the tree seed.

Each step is six bytes:

- **b0**: bits 0–3 the `StepKind` (nine, modulo), bit 4 side B (always A in a same-volume pair), bits 5–6 the preview
  axis, bit 7 apply-to-all for a Stop answer.
- **b1**: the sources mask (a touch reads it as a file index).
- **b2**: bits 0–3 the destination folder index, bits 4–6 the policy (Stop, Skip, Overwrite, Rename, OverwriteSmaller,
  OverwriteOlder).
- **b3**: bits 0–2 the Stop answer (the five non-Stop policies), bits 3–4 the zip edit (delete, rename, mkdir).
- **b4**: bits 0–3 the interrupt kind (none, fail, cancel, cancel with rollback, pause then resume, pause then cancel,
  session blip, session gone, late landing), bits 4–5 the fault for a fail (I/O, permission, full, disconnected).
- **b5**: the interrupt's call index `k` (zero when the kind is none), leaning toward a step's first calls
  (`program.rs::decode_k`): bytes 0–191 fold onto `k` 0–47 (a byte below 48 reads as itself, so every listed seed kept
  its bytes), and 192–255 reach 48–237 in steps of three. Why: a step makes 20–60 calls, and with `k` uniform over a
  byte under 2% of drawn interrupts fired; three bytes in four now land where most calls are.

The layout is fixed for every step kind and interrupt, so a harness part fills in behavior without re-framing a seed.
For a zip step, b0's side bit names the end outside the archive (a transfer's source into it, its destination out of
it), b1 picks among the archive's entries for a step out of it or an edit, and b2's folder index picks among the
archive's folders (root first) for a step into it or a new folder.

## The world (`world.rs`)

- **Ids**: `test_side_a`, `test_side_b`; ❌ never `"root"`, which the delete start sends to `std::fs` on the real disk.
  `no_side_is_the_local_disk` pins that neither is the engine's local disk. A same-volume pair registers side A alone,
  and side B reads as A.
- **Trees**: every side gets an empty `/inbox`, then draws `files` names from one 12-name pool (a case variant, an
  NFC/NFD pair, `x (1).txt` for Rename to collide with, and `a` as a file on one side and a folder on another), limited
  to depth one (Flat), two (Nested), or three (Deep, Mirrored). Mirrored gives side B side A's picks. A pick whose path
  the tree already holds as the other kind is left out, the same way every run.
- **Bytes**: a `<side><pool index>|` prefix and a filler, so no two files share bytes; sizes are small (16–63 bytes), a
  chunk plus one (crosses the double's 64 KiB stream chunk), or three chunks. A touch writes `t<n>|` bytes.
- **Dates**: fixed instants from 2020-09-13 over three years, a touch's after all of them, and every store's clock
  frozen at 2100-01-01 (`personality::FROZEN_CLOCK`), so whatever the engine writes is newer than the world, as on the
  real clock.
- **The archive**: with a zip side drawn, that side also holds `/box.zip` (`world::ZIP`), written by the `zip` crate:
  two to five pool names (salted apart from both trees, so they clash with them), each under explicit folder entries,
  every byte its own (`z<pool index>|`), every date fixed through `cmdr_archive::mutator::with_entry_mtime` (folder
  entries too: the `zip` crate's default is the wall clock). A same-volume pair's archive is on side A.
- **Seeding** goes to `SideStack::store` (`import_folder`, `import_file`), under every wrapper, so it isn't traced; a
  touch is `replace_file_from_outside`, another client's write, which no fault knob refuses.

## Interrupts (`interrupt.rs`)

- **Where it fires**: the trace's `Script`, armed for one step at a time, is asked on every traced call (`CallTrace`
  records the call, then asks its `CallHook`, a trait so `scripted_volume.rs` knows nothing of interrupts and the
  modules stay acyclic). A call's place in its step is its count since the step was armed, across both sides, so calls
  the start itself makes count. The interrupt fires once, at the first call at or past `k` where it can:
  - **fail** (`IoError`, `PermissionDenied`, `StorageFull`, `DeviceDisconnected`): a call whose answer is a `Result`
    carrying a `VolumeError` (`FaultProbe` tells the hook); the wrapper answers the error and never calls the inner
    volume. A count (`unknown_length_files`), a `bool`, or a `Presence` lets it pass to the next call.
  - **cancel, cancel with rollback, pause then resume, pause then cancel**: once the engine has registered the step's
    operation (`Operations::live_operation_ids`, a `fuzzing` seam over the registry): the start's own calls may come
    first, and the call never waits for the start to return (a call made inside the start would deadlock on it). The
    pause's other half is a task on the runtime: `PAUSE_HOLD` (1 s, virtual) later it resumes, or cancels keeping what
    landed; `disarm` stops it if the step settled first. Rollback always names the id (`cancel_all_write_operations` has
    no rollback flag). A pause also releases once a blocking thread parks on the operation's gate
    (`PauseGate::sync_parks`, a `testing` seam): a zip edit's apply parks on the blocking pool, which holds the paused
    clock still, so a timer-only release never came.
  - **session blip, session gone**: a call on a side under the outage double (`OutageVolume::forwarding`); a side with
    no session lets it pass. Blip: `go_away` then `become_reachable`, so the call meets a dropped session and the first
    reconnect succeeds. Gone: `go_away` alone; the default `OutagePolicy` budget runs out in virtual time, and after the
    step settles the run calls `become_reachable`, so the next step's wait reconnects. The outage double's own counters
    (`drop_at_*`) are never armed.
  - **late landing**: a `write_from_stream` on a volume whose cut-off uploads land late (WebDAV) fails as cut off; at
    the engine's next call on that write's target, once that call returns, the partial (`late<step>|…`, unique bytes)
    appears there if nothing is, the way a server that reads the dropped request late stores it. `Fired::planted` says
    whether it did.
- **What it records**: `InterruptFate::Fired(Fired { at, side, method, paths, planted })`, or `NeverFired` when `k` is
  past the step's last call where the kind can fire (the oracle then judges an uninterrupted step), or `NoneDrawn`.
- **What the oracle learns**: a session gone exempts its side's scratch for that step, and a delete the interrupt fired
  on (a fault answered it, or it met the dropped session) exempts what sits at its path (`Leniency`,
  `../transfer/volume/DETAILS.md` § "The step oracle"): the volume turned that delete down.
- **Decision**: the firing lives in the forward macro's `traced by` shape (the hook answers a `Firing`), ❌ not in
  hand-written `ScriptedVolume` methods. **Why**: the full forward is what keeps every answer the inner volume's, and a
  hand-written method per fallible call would be ~90 bodies to keep in step with the trait.

## The run (`run.rs`)

- **One `current_thread` runtime per program**, `start_paused(true)`, its blocking pool's threads recorded at start; the
  engine is `TestOperations` on that runtime's handle with `barrier_interval` from the program.
- **Steps go through the managed starts** (`start_volume_copy`, `start_volume_move`, `delete_files_start`) with
  `progress_interval_ms: 0`. Operands resolve against the stores as the previous step left them: sources from the side's
  entries at depth one and two (no scratch names), sorted; up to three, and only those in the FIRST pick's folder, since
  one pane's selection always shares a parent. The destination indexes the other side's folders, root first.
- **The preview axis**: a hit seeds the engine's previews (`test_preview_<step>`) from what the source store holds at
  the start, as a scan just before it would have read it: `HitWithPerPath` through `insert_scan_result` (a `fuzzing`
  widening) with a `CopyScanResult` per source, `HitWithoutPerPath` through the incoherent seeder the safety grid uses.
  A miss seeds nothing and the start scans for itself.
- **The sink** (`StepSink`, `sink.rs`) answers every prompt inline: a Stop clash with the step's answer, sources gone
  with "carry on", Locked items with "move anyway". It holds the engine weakly: an op's state (and a retained failure)
  holds its sink. It records each terminal event with how many settles came before it: the oracle reads the terminal
  event that came BEFORE the settle, and an operation that settled with none reads as `Outcome::Silent` (clause 9's
  no-outcome arm, in `step.rs`).
- **Settling**: each started op waits (under a one-hour virtual timeout, which fires at once on a wedge) for
  `write-settled`, then for `leftover_cleanups_settled`. Clause 9's waiting arms assert here, by message
  (`transfer::volume::messages::NEVER_SETTLED`, `SETTLED_TWICE`, the second also for a second terminal event; rechecked
  for every step after the program). A start that refuses records `Refused` and waits for nothing.
- **`Ran`**: the call trace, the calls off the runtime (neither its thread nor its blocking pool), a `StepRecord` per
  step (resolved operands, outcome, interrupt fate, what wasn't built), and the transcript and its digest.
- **The transcript**: one line per call (side, method, paths), per recorded event (progress, terminal, prompts, settle;
  keys that read the real clock dropped: `…At`, `…Ms`, rates, ETAs, durations, the bottleneck), and per held entry of
  both final trees (sorted after canonicalizing), every uuid replaced by its first-seen ordinal.

## Zip steps (`zip_steps.rs`)

- **Where the archive is**: the world's zip side, while the before snapshot holds `/box.zip` there reading whole. A step
  that moved, removed, or replaced it leaves every later zip step with nothing to do.
- **Routing**: before each zip step, a fresh `ArchiveVolume::new_at` over the side's stack (so its reads of the parent
  are traced and an interrupt can land in them), on the run's `VolumeHost`, replaces the route at `/box.zip`
  (`FakeVolumes::route`). Its `resolve` routes the archive's own path, so a destination at `/box.zip` is the archive's
  root folder, as in the app.
- **Into the archive** (`CopyIntoZip` / `MoveIntoZip`): sources from the step's side (never the archive itself), a
  destination among the archive's folders, through `start_volume_copy` / `start_volume_move`, which route to
  `route_archive_copy_into_with_provenance`. **Out of it** (`CopyOutOfZip` / `MoveOutOfZip`): up to three of the
  archive's entries at depth one and two, in one folder, onto a folder of the step's side; the move routes to
  `route_archive_move_out`. **Edits**: a delete through `route_archive_delete`, a rename (to a free `name (renamed)`) or
  a new folder (a free `new folder`) through `archive_edit_start`, so neither meets the duplicate pre-check the instant
  routes run (the names are free anyway). Every start takes `progress_interval_ms: 0`.
- **What the oracle sees**: the snapshot expands every archive into `<archive>!/<inner>` entries
  (`../transfer/volume/DETAILS.md` § "The step oracle"), a transfer names the archive it rewrites
  (`Transfer::rewrites`), and an edit is a `StepAct::ZipEdit`.

## The oracle (`judge.rs`)

- **Every step is judged** after its settle and cleanups: a `Snapshot` of both stores before and after it, the step's
  `StepAct` (its resolved operands), and its first terminal event, through `assert_step_was_safe`
  (`../transfer/volume/DETAILS.md` § "The step oracle"). A step that resolved nothing to act on isn't judged; a refused
  start is, with no outcome. After the last step, `ProgramWatch` checks the whole program against the starting world.
- **Leniency** is read off the personalities (a side whose deletes fail keeps scratch it can't remove), plus, per step,
  off its interrupt (a session gone, a delete it turned down).
- **`world.rs` asserts every file's bytes are unique** when it builds the trees: the oracle tracks a file by its bytes.
- **`Tamper`** breaks the world by hand between one step's settle and its after-snapshot (`run_program_tampered`), so
  `judge_tests.rs` proves each clause fires on a real run: the characterization programs (a Tier A merge into a folder
  with a dest-only file, an Overwrite through the aside, a Rename clash, a cross-volume move into an empty folder, a
  delete with a bystander) run clean, then trip exactly their clause once broken. The safety grid's Tier B cancel is
  `interrupt_tests.rs`' rollback cell: a cancel with rollback after the first landing takes it back, and a new file
  planted after it trips clause 7.

## Determinism

What each threat came to, read and run on the pinned tokio 1.54.1, 2026-12-04. "Bit" means two runs of one input made
different calls or ended differently until the named fix.

- **The paused clock and blocking work**: a `spawn_blocking` task holds auto-advance off; a plain `std::thread` doesn't
  (`run_tests.rs`, both cells). Every run records each call's thread, and the per-land cells fail any call off the
  runtime: none so far.
- **Scratch-name uuids** (bit): two leftover temps of one name list in uuid order, so a move or delete walking them took
  them in a different order each run. Fix: every scratch-name mint goes through `cmdr_fs::staging::scratch_uuid()`, and
  `run_program` turns on `mint_scratch_uuids_in_order()` (one-way, process-wide): a counter in decimal digits, so mint
  order is listing order under both byte order and the panes' natural sort (hex sorted `…69` after `…6a` there).
- **Map order in I/O loops**: three bit and are fixed. `preflight.rs::unsize_unknown_lengths` asked
  `unknown_length_files` in `source_hints` map order (now path order); the double's `list_directory` broke a tie between
  names equal but for case by map order (now by bytes); `move_same.rs`' orphaned displaced destinations went home in map
  order (now a `BTreeMap`, reachable only once a move stops between its resolver and its rename). The double's
  `record_subtree` also walks in path order now (the same map shape, fixed alongside). Read and safe (lookups only):
  `source_sweep.rs` `files` / `walked_dirs` (the sweep's doomed list is a `Vec` in walk order), `held_sweeps.rs`
  `skipped`, `source_hints` and `pre_skip_paths` in the copy and move drivers, `merge.rs`' `seen`, `already_gone.rs`'
  `probed`. Not reached yet: `sequential_extract.rs`' `writes` (compressed tar sources; the zip world builds zips only).
- **Real-clock cadences**: the held-source sweep runs on the barrier interval, which the program draws (`ZERO` or
  `Duration::MAX`) through `OperationsBuilder::barrier_interval`; every progress throttle sits at interval zero in both
  configs. The double's own dates read the wall clock (bit: a folder's date differed by a second between two runs), so
  every store is `with_frozen_clock`. The engine's wall-clock reads: the status cache and the journal (no decision), the
  stale-temp reap's age gate (saturating against a frozen future date: never reaps a fresh temp, as on the real clock),
  and the remote zip reap (zip steps). The outage give-up memory (`Outage::gave_up_at`) is the real clock, which in a
  short run always reads "just now": deterministic within an input, never virtual time.
- **Zip edits on the blocking pool** (bit): the apply runs in `spawn_blocking`, and a remote-backed archive reads its
  parent there too (`cmdr-archive`'s `volume_streams.rs` `block_on`s `read_range` from a pool thread), side by side with
  the runtime. Two fixes. The trace admits a pool thread's call only while the runtime's one thread is parked, and holds
  that thread parked until the call is recorded (`scripted_volume.rs::Turnstile`, on the runtime's `on_thread_park` /
  `on_thread_unpark`): the runtime parks only once every task it could run has run, the same point on every run. And a
  pause releases on the gate's park as well as on its timer (§ "Interrupts"). Left over: two pool threads waiting at one
  park are admitted in the order they arrive, so an extract the concurrent driver runs three items wide may still order
  its reads differently; the seeded determinism cell leaves out programs that extract three or more items in one step
  (`run_tests.rs::extracts_concurrently`), and verdicts hold.
- **Wall-clock dates from the archive engine** (bit, canonicalized): a rewritten archive is dated by its local working
  copy, and a folder a copy adds to it by its pulled local folder, on the wall clock, and so is a nested archive entry
  or a folder later extracted from it. The transcript hashes an archive by its entries (sorted by name, then
  canonicalized) and writes `<the wall clock>` for an archive's or a folder's date that is neither a seeded instant nor
  the frozen clock. Left over: a copy into an archive adds a pulled folder's items in the local disk's listing order,
  and a packed leftover temp's name differs run to run (the uuid counter is process-wide), so their order, and the
  progress lines that follow it, can differ (one in about 300 zip-heavy programs, 2026-12-04); and a nested archive's
  deflated size can differ by a byte. Verdicts hold.
- **`select!` and threads, rechecked for zip steps**: none of the six sites is reachable; a zip edit's preview wait
  (`scan_bridge.rs`) only meets a seeded, finished preview, and the only `std::thread` in `archive_edit/` is fresh
  compression's (`fresh_zip.rs`), which no step starts. `sequential_extract.rs`' `writes` map serves compressed tar
  sources only, which the zip world never builds.
- **Interrupts**: one firing per step, at a count, from one lock; the pause's task runs on the runtime's virtual clock
  and is stopped at disarm, so nothing it does leaks into the next step. `interrupt_tests.rs` runs every kind twice and
  compares the firing call and the whole call sequence. A planted partial's scratch name counts on across runs in one
  process (the uuid counter), so only its presence is compared.
- **Unbiased `select!`**: no site is reachable from the doubles so far. `scan_bridge.rs` waits only on a claimed live
  preview (the harness seeds none), `scan_walk.rs::unless_stopped` races only a source that `abandons_reads_on_stop`
  (restic), `deadline/mod.rs` only a stall-limited blocking run (no caller in this crate or the double), `liveness.rs`
  is a backend's watcher, and `activity.rs::wait_until_volume_free` is SMB's foreground yield. Recheck when zip steps
  land. The fuzz build still seeds tokio (`rng_seed` under `cfg(tokio_unstable)`), and a `fuzzing` build without that
  cfg refuses to compile (`compile_error!` in `run.rs`). Both cfgs are declared in the workspace's `unexpected_cfgs`
  list, since this crate's lints are the workspace's.
- **State that outlives an input**: the shared fallback runtime (`fallback_runtime_built()`, asserted false in every
  per-land cell, never built so far); `cmdr_fs::staging`'s in-flight registry (keyed by name, owners weak, names never
  repeat under the counter); the counter itself; `InMemoryVolume`'s `NEXT_NODE` (identity only); the pane-order collator
  (init-once). The determinism cell runs every input in one process, the fuzz lane's situation.
- **Results**:
  `RUSTFLAGS='--cfg tokio_unstable' CARGO_TARGET_DIR=target/tokio-unstable cargo nextest run -p cmdr-operations --features fuzzing determinism`
  passes (every seed and 24 random programs, four runs each, equal digests); by hand, the same cell over 3,000 random
  programs at two generator seeds (`cargo test`, past nextest's 8 s cap) gave equal digests on every run (2026-12-04).
  The per-land cells (`every_seed_runs_clean_twice_and_again_in_reverse`, the random-program cell) judge by verdict only
  and take well under a second.

## Seeds (`seeds.rs`)

One program per backend row reaching its route, each with a `Witness` list read from the call trace
(`every_seed_reaches_the_route_it_names`): a Local source onto SMB; an Overwrite onto SMB and NFS with no delete on the
destination (one-step replace) and onto SFTP with one (the aside); a same-volume copy on SMB, SFTP, and ADB through
`copy_on_server`; a WebDAV destination; an Overwrite onto S3 with no rename (in place); a same-volume S3 move that
copies and deletes; an MTP source moved across to SMB; plus one program mixing a touch, a copy, a delete, and a move.
One more per interrupt kind (`interrupted_copy`: an MTP phone's three files copied into SMB's or WebDAV's inbox, the
interrupt at the call that lands it in the middle of the first file); `every_seed_runs_clean_twice_and_again_in_reverse`
fails a seed whose interrupt went dead. One per zip step kind over an SMB share holding the archive beside an SFTP
server (`zip_program`: into, out of, and each edit), and one per phase of a remote edit (`zip_edit_phase`: a fault in
the pull, a pause then cancel landing in the apply, a fault in the upload, a refused one-step swap on SMB, and a refused
landing after the aside on SFTP), whose firing calls `zip_steps_tests.rs` pins.

The random-program cells leave out a program that moves into the archive from a side whose delete can be turned down
(`run_tests.rs::meets_an_unreported_zip_move`): that move completes with its sources unremoved and unreported, an
untriaged finding (`docs/specs/generated-sequences-plan.md` § "Yield so far").
