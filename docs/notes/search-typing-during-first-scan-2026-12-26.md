# What typing in search pays while a drive is first indexed (2026-12-26)

GitHub #2534: a search of a whole drive has to notice folders the index listed after the arena was read, so typing asks
the index's coverage question on a volume with marks. On a settled index that's a few milliseconds. In the middle of a
first scan it isn't, because sizes roll up at the end of a walk, and until then the question visits every folder listed
so far. **Verdict: asked without a limit it added 55–80 ms to each typed search on 700,000 rows. With a limit of 10,000
folders, past which the arena catches up without asking, it adds 2–8 ms.** The mechanism lives in
`apps/desktop/src-tauri/src/search/DETAILS.md` § "Decision 12".

## Method

- **Harness**: `bench_typing_during_a_first_scan` (`apps/desktop/src-tauri/src/search/ground/tests/scan_bench.rs`),
  release build, on a made-up index of 700,000 rows (folders of 10 rows, a hundred to a group), with a second connection
  writing about 40,000 rows a second meanwhile. A search every 300 ms, 15 per shape, each once with the volume's marks
  taken away and once with them. Two runs of each build.
- **Environment**: M1 Max, macOS 27, shared with other jobs (load average 5–7).
- In the build without the limit, the harness never listed a folder that was known by name alone, so its searches paid
  for the question and not for a catch-up. The later build's harness lists them, so its numbers include the catch-up.

## Numbers

Median per typed search, first run / second run:

- **Sizes rolled up as it goes**
  - Without the check: 27.3 / 30.4 ms in the build without the limit, 32.9 / 31.8 ms in the one with it.
  - With the check, no limit: 84.2 / 84.9 ms.
  - With the check and the limit: 34.9 / 34.9 ms (slowest 40.5 ms).
- **One long walk, nothing rolled up**
  - Without the check: 31.7 ms in the build without the limit, 29.5 / 33.5 ms in the one with it.
  - With the check, no limit: 112.5 / 109.2 ms.
  - With the check and the limit: 37.7 / 38.2 ms (slowest 44.4 ms).

The coverage question alone, unlimited: 62–65 ms rolled up, 86–91 ms in one long walk. The first search, which loads the
arena and marks what isn't listed: 263–278 ms before, 217–221 ms after, because the marking has the same limit.

## What this doesn't cover

A catch-up waits while a background refresh rebuilds the arena, which happens at most once per 30 s
(`search-fresh-files-2026-12-25.md` has what a rebuild costs). The harness doesn't refresh.

Nor does it keep a read in memory. Once a live run read folders the index doesn't have (`ground::has_any`), a typed
search needs the whole coverage answer to know which of them memory still answers for, so it pays the unlimited question
until the reads are dropped, as it did before #2534.
