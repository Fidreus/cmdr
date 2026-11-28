# RAR decode throughput (2026-11-28)

How fast Cmdr's RAR reader (our container parser plus compcol 0.8.0) decodes a whole archive, against `unar` and
RARLAB's `rar`, for the three shapes users meet most: RAR 5 normal, RAR 5 solid, and RAR 4 normal. Taken for the RAR
read plan's Risk 3 (compcol's rar5 moves bytes one at a time through `VecDeque`s), which asked for a follow-up only if
rar5 ran under a third of `unar`'s speed.

## Setup

- Apple M3 Max, macOS 27.0.1, on AC, the machine otherwise idle. One run per cell, so treat differences under ~15% as
  noise.
- Corpus (local only, not committed): 183 MB in 6,021 files. 63 MB of this repo's own sources (`.rs`, `.ts`, `.svelte`,
  `.md`, 6,000 files), 76 MB of seeded English-like text in 20 files (`awk` over a 200-word list, seeds 7 and 8), and
  one 45 MB file from `/dev/urandom`.
- Archives, each `rar a -idq -r -m3` from the corpus folder: `rar5_normal.rar` (`-ma5`, 86.4 MB), `rar5_solid.rar`
  (`-ma5 -s`, 80.3 MB), and `rar4_normal.rar` (`rar6 a -ma4`, 86.2 MB). `rar` 7.23 and 6.24.
- Cmdr: `crates/cmdr-archive/src/read/rar/throughput_test.rs` in release, a whole-archive one-pass extract into nothing
  (decode and CRC check, no writes, one decoder thread).
- References: `lsar -t` (unar 1.10.7's decoder with its CRC test, no writes: the like-for-like comparison), `unar -o`
  (extract to disk), `rar t` (RARLAB's decoder, multi-threaded, no writes), and `rar x` (extract to disk).

## Results (wall seconds; MB/s of unpacked data)

- RAR 5 normal: Cmdr 2.16 (83 MB/s), `lsar -t` 2.81, `unar` 3.54, `rar t` 0.40, `rar x` 1.09.
- RAR 5 solid: Cmdr 2.60 (69 MB/s), `lsar -t` 1.09, `unar` 1.78, `rar t` 0.32, `rar x` 1.09.
- RAR 4 normal: Cmdr 0.84 (214 MB/s), `lsar -t` 1.12, `unar` 1.76, `rar t` 0.56, `rar x` 1.18.

## Reading

- Against `unar`'s decoder, Cmdr is faster on RAR 5 normal (1.3x) and RAR 4 (1.3x), and slower on RAR 5 solid (0.42x of
  `lsar -t`, 0.68x of `unar` with its writes). That's above the plan's one-third bar, so no follow-up is filed for it.
- RARLAB's `rar` is 5–8x faster at decoding (`rar t`), most of it from running several threads; with writes to disk
  (`rar x`) the gap is about 2x on RAR 5 normal and RAR 5 solid, and Cmdr matches it on RAR 4.
- RAR 5 solid trails RAR 5 normal by about 20% in Cmdr, while the other decoders run solid faster. Unmeasured guesses:
  the solid run's window is the whole run's (up to the dictionary), so the window and its copies are bigger, and the
  one-stream feed holds a block plus a feed across member boundaries. Worth a profile if a solid RAR copy ever feels
  slow; compcol's per-byte queues (Risk 3) are the first suspect either way.
- To re-measure: rebuild the corpus as above, then
  `CMDR_RAR_THROUGHPUT=<archive> cargo nextest run --release -p cmdr-archive rar_throughput --run-ignored all --no-capture`
  per archive, and the reference tools with `/usr/bin/time -p`.
