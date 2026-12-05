# Spotlight "last used" sample: cost per pass and the cap (2026-12-03)

The measurement behind #229: what importance's `kMDItemLastUsedDate` sample
(`crates/cmdr-index/src/importance/last_used.rs`, `SAMPLE_CAP`) costs per pass at several caps, against a real Spotlight
index, and what share of a pass that is. Outcome: `SAMPLE_CAP` stays 500.

**Evidence anchor**: Apple M3 Max (16 cores, 64 GB), macOS 27.2.1 (26B131), David's boot-disk index (`index-root.db`,
read-only while the app kept it live, so the folder count grew 883,396 → 922,515 across runs), release build of
`importance-measure` (`crates/index-query/`), base commit `6194ffc13e`, 2026-12-03. Method:
`importance-measure --last-used` walks the index once, then times each sample through the same dedicated sampler thread
a pass uses (spawn and join included), caps 100, 500, 2,000, and 10,000, eight rounds over two batches with the cap
order alternating per round (ABCD, DCBA, …). Load average 7–98: other agents were building throughout, and the spread
below is mostly that. Counts and timings only; no folder names.

## Results

The first `cap` folders in walk order (what a full pass sampled before it skipped floored folders), eight runs each;
median (range):

- **100**: 37 ms (31–294).
- **500**: 159 ms (132–1,134).
- **2,000**: 638 ms (605–8,237).
- **10,000**: 3.37 s (2.90–19.8).

Per query that's ~0.30 ms on a quiet machine, rising to 1–4 ms while the load average sat near 100. The first round of
each batch ran slower than later ones (Spotlight warming up), which is the case a real pass meets once an hour.

A full pass without the sample (`importance-measure`, three runs): 7.32 s median (6.67–7.93), 893,000 folders walked,
33,839 of them scored (the rest floor and get no row).

**The sample's share of a pass at 500: ~2% (159 ms of ~7.5 s)**, ~13% at the worst observed load. At 2,000 it would be
~8%, at 10,000 ~31%.

## What the sample finds

- **Spotlight knows most folders.** 477 of the first 500 came back dated (95%); a sample spread evenly across the whole
  walk found 381 of 500 (76%).
- **Some of the sample is wasted on floored folders**, which get no row and gain nothing from a date: 73 of the first
  500, 58 of the first 100, 7,911 of the first 10,000. A spread pick is worse: 482 of 500 floored, because ~96% of the
  boot disk's folders floor.
- **Coverage is small at any affordable cap.** 500 queries reach ~427 of 33,839 scored folders (1.3%) per full pass.
  Covering every scored folder would take ~10 s on a quiet machine, longer than the pass itself.

## Decision: keep `SAMPLE_CAP` at 500

- **Why**: it costs ~2% of a full pass, and raising it buys coverage linearly at the same linear cost: 4× the cap is 4×
  of a 1.3% sample for ~8% of the pass, and a loaded machine multiplies every number by 5–10×. 500 keeps the worst
  observed sample near a second.
- **Why not lower**: at ~0.3 ms a query, cutting to 100 saves ~120 ms an hour on a full pass and loses four fifths of an
  already thin signal.
- **The cheaper lever is which folders get asked**, not how many. Skipping floored folders landed with this note (next
  section). A pick biased toward folders likely to matter (recently modified, or the incremental rescore's changed
  subtrees, which already feed it) is the further step, and it carries a design question.

## Skipping floored folders: before and after

Both full-pass and incremental samples now take only folders that can score (`WalkedFolders::first_scorable_paths`,
`walk::can_score`, scoring's own floor test). Same index, cap 500, four interleaved rounds at load average 6–13:

- **Before** (first 500 in walk order): 73 floored, 477 dated, **409 scored folders reached** per pass.
- **After** (first 500 that can score): 0 floored, 482 dated, **482 scored folders reached** per pass, +18% for the same
  500 queries.
- Cost: unchanged in kind, 500 queries either way (medians 344 against 523 ms in this noisy batch; the earlier batches'
  ~160 ms is the quiet-machine figure). Finding the 500 walks past the 73 floored ones; a floored subtree costs no path
  rebuild.

## Reproduce

```sh
cargo build --release -p index-query --bin importance-measure
./target/release/importance-measure --last-used <index-root.db> <home> <rounds> 100,500,2000,10000
./target/release/importance-measure <index-root.db> <home> local <scratch-importance.db>   # the pass without the sample
```
