# Crash points: details

The second part of getcmdr/cmdr#881: what a volume holds once the app died in the middle of an operation and the next
launch swept the ledger. The programs, personalities, and trace are the generated sequences' (`../DETAILS.md`).

## How a crash is played

- **One run gives every crash point.** The trace tells `CrashWatch` of each volume call before the inner volume gets it
  and after it returned (`CallWatch`). Each time, the watch copies both stores (`InMemoryVolume::image`) and the
  ledger's log, and the run goes on. A state equal to the last one is kept once, so reads cost nothing.
- **A write over a file that's there** is partway only once the call has changed that file, since a volume that refused
  it touched nothing: `CrashWatch::after` puts the partial into the state from before the call. The doubles take such a
  write in place, as their backends do (`Row::writes_in_place`), so an engine that skipped its staging shows here.
- **A call from the blocking pool** gives no state after it, only before. Each has to be a read
  (`READS_OFF_THE_RUNTIME`), and a step that ends with any other panics.
- **Three moments per call** (`Moment`): before it, after it (done, and the engine hasn't heard), and partway where a
  real volume does it in parts: some of a write's bytes at its target (not where a volume publishes writes whole), over
  a file that was there too, an object store's rename copied and not yet deleted, the first half of a `delete_files`
  batch gone.
- **The next launch** (`Launches::launch`) builds new stacks over the copies, writes the copied log into a data folder,
  and runs production's `claim_ledger` on a new engine, which reads the file, empties it, and sweeps on its own thread.
  A log that claims nothing needs no engine: the volumes stay as the crash left them.
- **And that launch can die too** (`Launched::Twice`): where it had something to settle, every state of it goes through
  one more launch.

Decision: copies, ❌ not a frozen wrapper. Why: a wrapper has to turn down every way in, and each miss is a silent false
"safe". The old engine keeps the store it had, so its open streams, drops, and tasks do what they like, and the next
launch can't see it. It also makes one run answer for all its crash points, which keeps the replay under two seconds.

## The ledger at a crash

A temp's record is only queued for the writer thread, so the last lines may not have reached the disk. A run keeps its
log on a `LogTape`: the ops a real writer gets, in order, and which of them somebody waited for. Each crash is judged
with the whole queue written and, where that changes what the log claims, without anything queued since the last line
somebody waited for. The states between those two aren't tried. A compaction is one op, whole or not there, as its
rename makes it. No line is torn: a `write(2)` of one line isn't cut by a kill, and a power loss is out of scope (the
log isn't fsynced on purpose, `../../../DETAILS.md`).

Every run keeps its ledger this way, crash points or not, so `LandingNotRecorded` is in reach of all programs. On a tape
nothing waits for a thread, which the paused clock would jump past.

## The rules

`../../transfer/volume/DETAILS.md` § "The crash oracle". What explains a scratch name after a sweep is `check.rs`': its
record still waits because the volume turns the change down, or it's a temp whose record was among the lines the crash
cost, which `../../in_flight_log_writer.rs` accepts as litter. ❌ Nothing explains an original that's only there.

An Overwrite the person then rolled back is let through: the rollback takes the new file away and what it had replaced
stays gone, crash or no crash (`../../transfer/volume/DETAILS.md` § "Overwrite isn't reversible"). Only for files that
had landed by the crash, only once the rollback was asked for, ❌ not from the moment the earlier file has its name back
(`check.rs::Undone`), and ❌ never for one that's still on the volume under a name nobody was told.

## What's covered

Every committed seed at every state, on every land: copies, moves, deletes, one-step replaces and swaps through an
aside, an object store's whole writes, zips rewritten by copies, moves, and edits, each under its interrupt too, so also
the way back after a cancel. `cells_tests.rs` adds a folder taking a file's place and small uploads that land with their
write (#2117, SMB's personality with bit 5), `save_tests.rs` saves of an edited file over its original, beside it, and
into a zip.

## What isn't

- **Anything on the local disk**: its engines, Trash (macOS, Windows, and Linux move to it by the OS, and no double has
  one), and the scratch folder a remote zip edit works in, which a crash leaves in the temp folder.
- **A batch rename's parked items**, which have crash cells of their own
  (`../../rename/batch_order_tests/cut_off_tests.rs`), and a synchronize run's held files (`ItemKind::HeldForFolder`).
- **A drive or server that isn't there at the next launch.** The sweep then waits for it and runs the same rules
  (`../../in_flight_sweep_tests.rs`, `../../in_flight_temps_tests.rs`).
- **Two writes under way at once**: only the one the crash is in has a partial; the other's temp isn't there yet.
- **The rest of a call done in parts**: a `delete_files` batch at other places than its half, a server that only takes
  uploads under their own name (`LandedWrite::Unstaged`), an upload to a server with access lists, and a `create_file`,
  which never replaces a file and has no state partway through.
- **How much of a file is there**: a write cut off leaves one marker of fixed bytes (`capture.rs::PARTIAL`), ❌ never a
  real prefix, so nothing here meets a partial that happens to have the size a rule asks for.
- **What the operation's own last event says**: it counts as told only through `leftovers_kept`, so a file an operation
  names in its terminal event alone reads as untold until its record is settled.
- **What the next transfer into the folder does** with litter (`reap_stale_transfer_temps`), and the operation log.
- **A volume that changed its mind**: the next launch meets the same refusals the crashed one did.
- **Power loss**, and a real `kill -9`.

## Findings

Five are open. `finding_tests.rs` keeps the shortest program of each, ignored; `OPEN` in `seeds_tests.rs` holds the
seeds that meet one (1, 2, or 3; none meets 4 or 5) to the exact number of points each rule turns down. After a fix:
take the `#[ignore]` off, correct `OPEN`, and let the fuzz target judge what waited for it (`mod.rs::is_hunted`).

## Hunting

- **Every night, in part.** The `write_sequences` target judges crashes in the job that already runs it: four states per
  input, drawn by the input, all of a committed seed's. Until the findings are fixed it leaves out whole areas, ❌ never
  single failures: moves out of a zip, steps with an interrupt, and the launch after a launch (`mod.rs::is_hunted`).
  Otherwise each night would stop at a known finding within seconds, the plain sequences' hunt with it. Findings 4 and 5
  stay in reach: some 52,000 random programs met one of them once, so a night can stop at one before its fix lands.
- **What it costs the night**: about a third fewer programs a second (19 against 29 over the same 473 inputs with the
  lane's sanitizer build, four-core Linux box, 2026-12-28).
- **By hand, everything**: from the repo root,
  `CMDR_SEQ_CRASH_HUNT=<generator seed>:<seconds> cargo test -p cmdr-operations --features testing,fuzzing --lib hunt_as_long_as_cmdr_seq_crash -- --nocapture`.
  It runs random programs at every point and prints each kind of failure with its shortest program in hex, shrunk (which
  can take longer than the hunt). `CMDR_SEQ_CRASH_REPLAY=<hex>` with the filter
  `replay_the_program_named_by_cmdr_seq_crash` prints every failure of one.
- Every other step answers its clashes with Replace one by one, since a file and a folder trade places only then and
  random bits seldom draw it.

## Mutants

`cells.mutants.json` holds at least one per message (`replay:crash_points`), and
`fuzz/fuzz_targets/write_sequences.mutants.json` one more that proves the target judges crashes at all.
