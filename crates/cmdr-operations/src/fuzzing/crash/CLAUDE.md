# Crash points (`fuzzing/crash/`)

The app dying in the middle of an operation (#881): the volumes and the ledger's log as they were at one moment, a new
engine that claims that ledger and sweeps, and the crash oracle on what's left.

## Module map

`capture.rs` (`CrashWatch`: the states at every volume call), `recover.rs` (`Launches`: the next launch), `check.rs`
(both ledgers, the launch after a launch, the failures), `mod.rs` (what the fuzz target judges), `save_run.rs` (saves of
an edited file, which no program step starts). The rules: `../../transfer/volume/safety_oracle/crash.rs`. The log on a
tape: `../../in_flight_log_tape.rs`; the other ledger seams: `../../in_flight_crash_seams.rs`.

Tests: `seeds_tests.rs` (every seed at every point, on every land), `cells_tests.rs` (one per way a file reaches its
name; the mutants' inputs), `freeze_tests.rs`, `finding_tests.rs` (open findings, red), `hunt_tests.rs` (by hand).

## Must-knows

- **A crash state is a COPY of the stores and the log**, ❌ never a flag that turns the old engine's calls down: a flag
  misses a stream already open, a cleanup on drop, or the next `Volume` method. `freeze_tests.rs` proves it.
- **❌ Never loosen a rule to pass a crash** (`crash.rs`; that needs David's OK), and ❌ never raise a number in
  `seeds_tests.rs`' `OPEN` before reading each failure it stands for. A failure is a finding or a harness fault, shown
  to be one.
- **An open finding goes by its number alone** in code, docs, and commits, ❌ never by what it does: this repo is
  public.
- **A new way a volume leaves a write half done** (a new streaming method, a call that does two things) needs its
  `Moment::Partway` in `capture.rs`: the copy catches every state between calls by itself, not the ones inside one.
- **The launch gets everything new** (runtime, stores, wrappers, engine, folder). A `static` a sweep reads would carry
  the dead app's knowledge over: extend `no_knowledge_of_the_dead_app_is_left_in_the_process`.

What's modeled and what isn't, the hunt, and why: `DETAILS.md`. Read it before any non-trivial work here: editing,
planning, reorganizing, or advising.
