# CLIP compute units: speed against memory (2026-12-03)

The measurement behind #232 (and so #233): what loading the CLIP towers under CPU plus Neural Engine costs in speed,
against the `All` assignment that shipped until this note, and what each holds in memory. Outcome: the towers now load
under `CPUAndNeuralEngine` (`crates/cmdr-index/src/media_index/clip/macos.rs`, `COMPUTE_UNITS`).

**Evidence anchor**: Apple M3 Max (16 cores, 64 GB), macOS 27.2.1 (26B131), the pinned palettized model (image tower
`61ff585e…`, text tower `d48091c5…`, downloaded and compiled fresh into a scratch dir), `e2e` cargo profile (release
minus thin LTO), base commit `6194ffc13e`, 2026-12-03. Harness: `clip::macos::compute_units_bench` (one assignment per
process, arms interleaved A, B, C, A, B, C, …). Image set: 126 real JPEG/PNG images from one home folder, each decoded
the way enrichment does it, then encoded three times over (378 timed predicts per run). Other agents were building on
the machine throughout: load average 16–73 during the clean-process batch and 12–58 during the with-Vision batch.

## Results

Clean process (no Vision first), four interleaved rounds per arm; median (range):

- **`All` (GPU path, shipped until now)**: CLIP predict 200 img/s (192–203), 5.0 ms each; warm query 2.9 ms (2.8–5.7);
  cold load + first encode 251 ms image, 494 ms text; `phys_footprint` +278 MB (277–287) with both towers held.
- **`CPUAndNeuralEngine`**: CLIP predict 90.6 img/s (68–91), 11.0 ms each; warm query 8.5 ms (8.4–9.1); cold load 425 ms
  image, 274 ms text; `phys_footprint` +9.8 MB (9.3–10.4).
- **Split (image tower `All`, text tower `CPUAndNeuralEngine`)**: 197 img/s, warm query 9.0 ms, `phys_footprint` +281
  MB.
- **CPU time per predict** (two rounds): ~4 ms under `All`, ~17 ms under `CPUAndNeuralEngine` (Core ML's CPU kernels run
  multi-threaded, about 1.5 cores for the 11 ms).

What an enrichment pass sees, per image, with the CLIP predict running serially after the decode (and Vision) on the
default single worker:

- **Re-embed pass** (CLIP-stale only, so decode + 224 crop + CLIP, decode median 33.6 ms): 25.7 img/s under `All`
  against 22.4 under `CPUAndNeuralEngine`, **−13%**.
- **First-time pass** (decode + OCR + tags + feature print + CLIP, Vision median 176.5 ms over nine runs): 5.51 against
  5.33 img/s, **−3%**. The three with-Vision rounds per arm measured 5.46 and 5.66 img/s directly; load noise in Vision
  is bigger than the CLIP difference.

Memory once Vision has run in the same process (the enrichment case): the image tower adds ~69 MB under `All` (59–71)
and ~0–2 MB under `CPUAndNeuralEngine`. Vision itself added ~327 MB in that step, a separate cost no compute-unit choice
moves.

## What the numbers say

- **`CPUAndNeuralEngine` runs on the CPU here.** It matched `CPUOnly` to the decimal in a trial round (87.0 img/s both,
  query 8.9 against 8.95 ms), so the Neural Engine takes no part in either tower on this machine. A model converted with
  ANE-friendly ops might change that; nobody has tried.
- **On this OS the GPU bill sits in untagged VM, not `MALLOC_LARGE`.** Under `All` the residency harness reads
  `MALLOC_LARGE` unchanged and +261 MB of footprint in untagged regions. The region-size fingerprint of
  `idle-malloc-large-clip-towers-2026-08-21.md` (macOS 26, M1 Max) no longer appears, and the image tower, not the text
  tower, carries most of the bill: loading it alone costs ~280 MB in a fresh process. That's why the split saves nothing
  here.
- **The decision rule** (David, on #232): switch to CPU plus Neural Engine if enrichment stays within ~25% of today and
  a warm query stays under ~50 ms, otherwise split. Enrichment images/s drop 3–13% and a warm query takes 8.5 ms, so the
  rule picks the switch. The raw CLIP predict alone is 55% slower; that's the stage, not the pass, and the split the
  rule would fall back to keeps the whole ~280 MB on this hardware anyway.

## Cost of the switch

- Enrichment: −3% (first pass) to −13% (re-embed after a model install) images/s, and ~13 ms more CPU per image.
- First query of a launch: the text tower's cold load got faster (494 → 274 ms here).
- Warm query: 2.9 → 8.5 ms, well under the 50 ms the rule allows.
- Memory: ~280 MB (clean process) or ~70 MB (after Vision) down to ~10 MB, for every session that loads a tower.

## Reproduce

```sh
CMDR_CLIP_MODEL_DIR=<dir with both .mlmodelc> CMDR_CLIP_BENCH_DIR=<image dir> \
  CMDR_CLIP_COMPUTE_UNITS=all|cpu-ane|cpu|cpu-gpu [CMDR_CLIP_TEXT_COMPUTE_UNITS=…] [CMDR_CLIP_BENCH_VISION=0] \
  cargo nextest run -p cmdr-index --cargo-profile e2e --run-ignored only clip::macos::compute_units_bench --no-capture
```

Run the arms interleaved in separate processes. The bench needs both towers compiled: against a fresh model dir (the
unzipped `.mlpackage`s), run `clip::macos::residency_test` once first, which compiles and caches the `.mlmodelc`.
