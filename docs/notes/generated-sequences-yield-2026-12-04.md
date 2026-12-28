# Generated write sequences: what phase 1 found, and whether to do phase 2

Dated 2026-12-04, at the end of phase 1 of getcmdr/cmdr#881 (branch `worktree-generated-sequences`, head `620e8b8e84`
before this note). The harness itself: `crates/cmdr-operations/src/fuzzing/CLAUDE.md`. Commit SHAs below are this
branch's and may change when it lands; the issue numbers and pinned test names are the stable anchors.

## The question, and the rule fixed before any result

#881's phase 2 is crash-state enumeration (stop an operation at every point and check what startup recovery leaves). The
generated sequences had to say whether it's worth doing, by a rule written into their plan (since wiped; the decisions
live in the harness's `DETAILS.md`) before the harness ran, so no result could bend it. Every finding gets exactly one
class (definitions: `crates/cmdr-operations/src/fuzzing/DETAILS.md` § "A finding, start to end"): ordering bug,
single-op bug, harness bug, or contract question. The verdict:

- One or more ordering bugs: recommend phase 2.
- None, with every route reached and coverage flat for the last three nights: recommend #1637's unread areas instead.
- None, but routes unreached or coverage still climbing: say so and hunt more before deciding.

## What ran

- **Hand hunts** (random programs from a `SplitMix` generator, run under `cargo test` / nextest in the dev build, tokio
  unseeded, while each part of the harness was built): about 62,000 programs over ten sweeps of 1,700–21,000 programs
  each, `k` mostly drawn below 40, plus about 9,500 in the seeded `tokio_unstable` build (7,500 for interrupts, 2,000
  zip-heavy) and a few hundred more in the seeded hunt that found item 9. Every finding below came from these.
- **The fuzz target, locally** (Apple-silicon laptop,
  `CMDR_FUZZ_TARGETS=write_sequences CMDR_FUZZ_SECONDS=300 pnpm check fuzz`, 2026-12-04): the first five-minute run
  re-found item 8 (already known from a hand sweep) after about three minutes. After items 8–10 were fixed, a second run
  was clean: 14,351 inputs in 301 s (about 47 exec/s), coverage 46,573 → 48,174 edges, corpus 1,492 → 2,590 inputs.
- **Witness over the local corpus** (3,015 inputs,
  `CMDR_SEQ_WITNESS_DIR=fuzz/corpus/write_sequences cargo test -p cmdr-operations --features testing,fuzzing --lib print_the_routes -- --nocapture`,
  94 s, 2026-12-04): no input fails, and every one of the 20 `Route` variants is reached.
- **CI nightlies: none yet** when this was written. § "The first nightlies" has the ones since.

## Findings

Ten numbered findings plus one side finding. "Steps" is the shrunk program's step count; "interrupt" is whether it needs
one at a specific call.

- **#1691, single-op bug.** A move of two names that differ only in Unicode form under Overwrite lost the first file:
  the second overwrote it after its source was swept. One step, no interrupt. Found by the first hand hunt (5,000
  programs). Fixed in `88224b0151` (a clash with an entry the op itself placed is skipped); pinned by
  `fuzzing/judge_tests.rs::a_move_of_two_form_twins_under_overwrite_loses_neither`.
- **Item 2, harness bug.** "approved delivery missing" at a ` (1)` name: a Rename's pick took a later source's name,
  which the engine handles correctly. Three steps. Oracle fixed in `f9d10c2fa6`; pinned by
  `a_rename_pick_taking_a_later_sources_name_delivers_both`.
- **Item 3, harness bug.** "a temp was left unreported" for a leftover temp carried along under a cross-type Rename. Two
  steps. Oracle fixed in `f9d10c2fa6`; pinned by `a_leftover_temp_carried_under_a_cross_type_rename_is_a_delivery`.
- **#1693, ordering bug.** A same-volume copy into its own subfolder ran away (about 65 nested levels on SMB, never
  settled on S3) when the self-copy guard's folder probe failed. One step, a fault at call 0 (the probe). Fixed in
  `7fb94bec7e` (the guard fails closed); pinned by `a_copy_into_its_own_subfolder_stops_when_the_guards_probe_fails`.
- **#1694, single-op bug.** A conditional overwrite ("if newer", "if larger") silently skipped a file when a stat
  failed. Found with a session blip at call 17, but it also reproduces with no interrupt at all (a share whose session
  starts down, `00d102cb026c1d27249b5a080000`), so its smallest form is one uninterrupted step. Fixed in `468a71de7f`;
  pinned by `a_conditional_overwrite_rides_out_a_blip_on_its_stat`.
- **#1695, single-op bug.** A move into a zip reported everything moved while sources it couldn't remove stayed. Found
  with a dropped session at call 5, but a delete-refusing personality reproduces it with no interrupt. Fixed in
  `45eeeac58a`; pinned by `a_move_into_a_zip_whose_source_stays_says_so`.
- **#1696, ordering bug.** A zip edit whose swap a share refused after a session blip left its upload temp, unreported.
  One step, the blip at call 26, the one stat that reads what the refused move aside left; without the blip the same
  refusal cleans up. Fixed in `b79c174183`; pinned by
  `a_zip_edit_whose_swap_is_refused_after_a_blip_takes_its_temp_away`.
- **Item 8, harness bug.** A copy of the zip moved into the zip read as lost: the snapshot didn't expand a zip inside a
  zip. Two steps. Snapshot fixed in `04205b3d0b`; pinned by
  `an_archive_moved_into_an_archive_keeps_its_entries_and_trips_clause_5_when_they_go`.
- **#1697, ordering bug.** A move out of a zip whose share went for good mid-swap left the archive's name empty, the
  original whole only at its aside, and the failure never said where. One step, the session gone at call 36. Fixed in
  `4b276a86b5` and `3f7793bc63` (every terminal now names an original left at its aside, which also covers a plain
  Overwrite's aside swap on SFTP, WebDAV, MTP, ADB, and S3); pinned by
  `a_move_out_of_a_zip_whose_session_goes_mid_swap_names_the_original_at_its_aside`.
- **Item 10, harness bug.** After #1697's fix, clause 2 still looked for an archive's dest-only entries at its own name
  and not at the aside the failure names. Six steps. Oracle fixed in `b2e77df2e9`; pinned by
  `a_move_into_a_zip_whose_session_goes_mid_swap_keeps_its_dest_only_entries_at_the_named_aside`.
- **#1692, side finding (single-op, not the harness's).** A local cross-disk move of one name from two folders under
  Rename stopped with "source not found". Found by hand while fixing #1691, on the local engine, which the harness
  doesn't reach. Fixed in `831b59e752`.

Not counted as findings: about a dozen oracle calibrations made while the oracle was built, each where a clause was
stricter than a written contract and settled against that doc (an answered cross-type overwrite is consent, look-alike
names resolve as the engine resolves them, an aside whose delete the volume refused stays on record, and the archive
routes' source rules). They're in `crates/cmdr-operations/src/transfer/volume/DETAILS.md` § "The step oracle".

## Counts

- **Ordering bugs: 3** (#1693, #1696, #1697). Each needs a fault, a blip, or a dropped session at one exact call inside
  one operation. None needs two or more steps.
- **Single-op bugs: 3** from the harness (#1691, #1694, #1695), plus #1692 found by hand beside it.
- **Harness bugs: 4** (items 2, 3, 8, 10). Every multi-step failure was one of these.
- **Contract questions: 0.** Two leaned that way (#1694: is a failed read an unknown date? #1697: does a dropped session
  excuse not saying where the original went?) and the lead settled both as engine bugs against the docs.

## How they were found

All ten numbered findings came from the hand hunts, before the target joined the fuzz lane. The fuzz target's only local
hit was item 8, already known. That's expected: the hand hunts ran about 62,000 programs with `k` drawn below 40, where
most of a step's calls are, while the fuzz runs so far total ten minutes on a laptop. The coverage-guided lane's own
yield starts with the nightlies.

## What stayed unreached

- **Routes**: none. All 20 `Route` variants are reached by the seeds (asserted on every land) and by the local corpus.
- **Interrupt kinds**: all nine fire on a seed each (none, fail, cancel, cancel with rollback, pause then resume, pause
  then cancel, session blip, session gone, late landing).
- **Inside the routes**: the ` (recovered)` rescue needs two refusals in one landing, and a step draws one interrupt;
  `LandingNotRecorded` needs the persisted in-flight ledger; none of the six unbiased `select!` sites is reachable from
  the doubles; compressed tar and 7z sources never occur (the world builds zips only).
- **Out of scope by design**: the local-disk engine, real backend bytes, a process crash and the startup recovery after
  it, journal undo, trash, rename as an op, bulk rename, and fresh compress
  (`crates/cmdr-operations/src/fuzzing/DETAILS.md` § "Scope").

## Costs

Agent effort is out of scope here. CI and per-land costs, measured where a number exists:

- **Per land**: the eight replay shards take 0.60–1.10 s each over 43 seeds (dev profile, laptop, 2026-12-04), and
  `fuzz-compile` gained 13 s with cmdr-operations.
- **`fuzz-write-sequences`, per night**: 30 minutes of fuzzing (300 on Sundays) plus a cold ASan build (3 min 47 s on
  the laptop), the seeds' determinism step, and the artifact upload, under a 350-minute timeout.
- **`property-mutants-write-sequences`, per night**: 11 records, 27 min on the laptop (about 2 min per record's
  rebuild), under a 120-minute timeout.
- **Hosted-runner minutes**: § "The first nightlies". The repo is public, so the minutes are free; the budget that
  matters is each job's timeout.

## Verdict

**Recommend phase 2.** By the rule fixed before results, one ordering bug is enough, and phase 1 found three (#1693,
#1696, #1697). The rule was written for the nightlies' artifacts, but the hand hunts ran the same harness and oracle,
and the nightlies can only add findings, so their numbers can't flip this verdict; they still go in below as the record
of the lane's own yield.

What the three have in common shapes phase 2's scope: each is one operation meeting a fault at one exact call, and two
of the three sit in a swap's aside handling (#1696 in the archive swap's refused move aside, #1697 in the aside a
dropped session stranded). None needed an ordering across steps. So phase 2 should:

- **Enumerate crash points per call** on the phase 1 machinery (personalities, the global call count `k`, the step
  oracle, the shrinker): stop the operation at call `k`, then run what the next launch runs and judge the result.
- **Persist the in-flight ledger** in those runs (`claim_ledger`), so `LandingNotRecorded` and the startup leftover
  sweep are in reach, which phase 1 couldn't touch.
- **Start with the swaps and sweeps**: the aside-first swap, the remote archive's pull-apply-upload-swap, and the
  cross-volume move's source sweep, where phase 1's ordering bugs clustered.
- **Not invest in longer programs**: every multi-step failure was a harness bug.

## The first nightlies

The 23 scheduled `Slow checks` runs on `main` from 2026-12-05 to 2026-12-27, read on 2026-12-28 with
`gh api repos/getcmdr/cmdr/actions/runs/<id>/jobs` and each `Fuzz write sequences` job's log. The uploaded corpora
couldn't be downloaded where this was read (the artifact host was blocked), so what only they tell stays open below.

- **Minutes per job**: `Fuzz write sequences` takes 39–43 minutes on a night without a finding, 30 of them fuzzing. No
  Sunday hunt has run its five hours: all four (2026-12-06, 13, 20, and 27) stopped at a finding, after 18, 61, 47, and
  86 minutes of the job. The write-sequence mutants took 31–69 minutes in a job of their own up to 2026-12-21; since
  2026-12-22 every property's mutants share one job, which finished in 17–41 minutes on five of its six nights and was
  cut off at 90 on the other.
- **Coverage of the committed seeds** (the determinism step's last line, the one number every log prints): 39,370 edges
  over 43 inputs on 2026-12-05, 40,713 over 47 on 2026-12-17, 45,876 over 56 on 2026-12-18, and 56,352 over 64 on
  2026-12-27, at 22–50 executions a second. It grows with the seeds and the engine, so it's no plateau to read. The
  grown corpus' own edges, size, and executions a second: open, they're in the uploaded log only.
- **Routes the grown corpus never reached**: open, it takes the corpus.
- **Findings**: 13 nights ended clean and ten at a finding.

  | Night                  | First line                                    | What it was               |
  | ---------------------- | --------------------------------------------- | ------------------------- |
  | 2026-12-06             | "a temp was left unreported"                  | Engine bug, `6de0dec7e5`  |
  | 2026-12-07             | "a move removed a source that didn't land"    | Harness bug, `0d1a40e85f` |
  | 2026-12-08, 2026-12-09 | "user bytes lost"                             | Harness bug, `c2ab461337` |
  | 2026-12-13             | "approved delivery missing"                   | No commit names it        |
  | 2026-12-19             | "a temp was left unreported"                  | Harness bug, `a05996d8a0` |
  | 2026-12-20, 2026-12-21 | "approved delivery missing"                   | Harness bug, `037aaa168a` |
  | 2026-12-26             | "approved delivery missing"                   | Harness bug, `ac37905ad4` |
  | 2026-12-27             | "an attributes row disagrees with the volume" | Open when this was read   |

  Beside the nights, a run started by hand on 2026-12-07 (47951762315) found a real data loss, `7b1d3979e0`: "approved
  delivery missing", three steps, no fault.

- **LeakSanitizer**: no report in any of the 23 logs.
