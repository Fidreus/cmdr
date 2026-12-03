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

The first `cap` folders in walk order (what a full pass samples), eight runs each; median (range):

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
- **The cheaper lever is which folders get asked**, not how many. Skipping floored folders before sampling would turn
  ~15% of today's queries into useful ones at no cost, and a pick biased toward folders likely to matter (recently
  modified, or the incremental rescore's changed subtrees, which already feed it) would spend the same budget better.
  That's a follow-up with a design question in it, not part of this cap.

## Reproduce

```sh
cargo build --release -p index-query --bin importance-measure
./target/release/importance-measure --last-used <index-root.db> <home> <rounds> 100,500,2000,10000
./target/release/importance-measure <index-root.db> <home> local <scratch-importance.db>   # the pass without the sample
```
