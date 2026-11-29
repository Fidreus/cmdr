# ADB `sendrecv_v2` compression, measured

Why `cmdr-adb` turns on LZ4 for `RCV2` and `SND2` and leaves brotli and zstd off (#191). What the crate does with it:
`crates/cmdr-adb/DETAILS.md` § "The wire contract".

## Setup

Pixel 9 Pro XL, Android 17 (`CP3A.261005.005`), on AC power and idle, USB 3, Mac load around 11–30 (not idle), adb
37.0.0, 2026-10-30. Timed `adb pull -z <algo>` and `adb push -z <algo>`, which use the same `sendrecv_v2` compression
Cmdr turns on. Three interleaved runs per cell; each number is the median MB/s, with min–max in parentheses.

## Numbers

- **Compressible** (290 MB, six copies of a Rust and TS source tarball):
  - Pull: none 177 (124–215), **lz4 232 (146–245)**, zstd 242 (221–245), brotli 231 (229–232).
  - Push: none 138 (109–180), **lz4 318 (294–382)**, zstd 343 (329–391), brotli 262 (258–306).
- **Photos** (215 MB, 60 camera JPEGs, already compressed):
  - Pull: none 150 (132–157), **lz4 155 (135–163)**, zstd 113 (95–121), brotli 90 (68–94).
  - Push: none 106 (106–114), **lz4 114 (113–126)**, zstd 126 (98–149), brotli 115 (115–121).

## Verdict

Turn on LZ4 both ways. It's +30% pulling and 2.3× pushing compressible data, and neutral on photos. zstd is a hair
faster on compressible data but costs about 25% pulling photos, and brotli costs up to 40%.

## Caveats

- Short runs (1–3 s each), on one phone that was idle and on AC power. A busy or battery-saving phone might weaken LZ4's
  pull gain, but LZ4 is the cheapest of the three for the phone's CPU.
- The numbers above time the reference client. Cmdr's own codec was `lz4_flex` at the time, and it holds up in a release
  build (256 MB, three runs, quiet Mac, same phone): compressible data pushes at 300 MB/s against 197 uncompressed and
  pulls at 346 against 298, and random data pushes at 198 against 202 and pulls at 312 against 203. ❗ A debug build is
  far slower (compressible push 32 MB/s), so don't time copies on a dev build. Its ratio barely differs from `liblz4`'s:
  on the same inputs with the same frame settings (linked, 64 KiB), 5 MiB of source text came to 2,315,375 bytes against
  `liblz4`'s 2,314,936, and 20 MiB of zeros to 87,209 against 86,412 (`lz4` 1.10.0 CLI, 2026-10-30). Each codec also
  read the other's frames byte for byte.
- Cmdr's codec is now `lz4rip` (0.12.10), with pushes in its ratio profile, 2026-11-28. On 60 KB of Cmdr's own Rust
  source (linked, 64 KiB) it came to 26,817 bytes against `lz4_flex`'s 28,396 and `liblz4`'s 27,497 (`lz4` 1.11.1 CLI);
  across larger compressible inputs on an M3 Max it was 4–10% smaller than `lz4_flex` and compressed 1–14% slower.
  `liblz4` reads its frames back byte for byte. Timed on the phone below: a tie for pushes once the Mac is calm.

## `lz4_flex` to `lz4rip` on the phone, 2026-11-28

Same Pixel 9 Pro XL (Android 17, `CP3A.261005.005`), on AC power, screen off (dozing), battery 50–55%, 33 °C, USB 3, M3
Max. ❗ The Mac was heavily loaded by other agents' builds: 1-minute load 13–73 on 16 cores, so single runs swing up to
3×. Release builds of `crates/cmdr-adb/examples/sendrecv_timing.rs` (`SyncSession` itself) at `816dc586e1` (`lz4rip`)
and its parent (`lz4_flex`), 256 MB files, 18 rounds; each round ran old and new back to back (order alternating) plus
an uncompressed run (`--no-lz4`). A push is timed from `SND2` through the device's `OKAY`; a pull counts decoded bytes
and keeps none. Compressible data is a tarball of Cmdr's `crates/` and `apps/desktop/src` (LZ4 ratio 0.549 with
`lz4_flex`, 0.529 with `lz4rip`); random data is `/dev/urandom`. Median MB/s (min–max):

- **Compressible push**: `lz4_flex` 220 (94–281), `lz4rip` 208 (103–261), none 148 (112–213).
- **Compressible pull**: `lz4_flex` 263 (132–374), `lz4rip` 245 (150–310), none 167 (108–301).
- **Random push**: `lz4_flex` 147 (94–234), `lz4rip` 186 (87–248), none 159 (100–214).
- **Random pull**: `lz4_flex` 173 (108–231), `lz4rip` 174 (98–292), none 174 (114–283).
- **Paired** (`lz4rip` / `lz4_flex` within a round): compressible push 0.91, slower in 13 of 18 rounds; compressible
  pull 0.97 (10 of 18); random push 1.02 and random pull 1.02 (9 and 8 of 18).
- **Codec alone on this Mac** (same files, best of three, in memory): `lz4rip` encodes the tarball at 478 MB/s against
  `lz4_flex`'s 649 (26% slower, more than the 1–14% above) and decodes it at 2.5 GB/s against 2.0. Random data encodes
  at about 2.8 GB/s with both.

Verdict: no measurable speedup on the phone. The 3.6% fewer bytes are worth about 0.02 s per 256 MB at this link's
speed, while the slower encode costs about 0.15 s, and the push compresses inline with the sending, so on a busy Mac the
switch more likely costs compressible pushes a few percent than saves them (the paired 0.91, with the quietest six
rounds alone reversing it: 232 against 214). Pull differences are noise: we decode at GB/s, and the uncompressed pulls
swing just as much.

### Pushes retimed on a quieter Mac, 2026-11-28

Same phone, same tool and method, pushes only (pulls decode at GB/s, so the codec can't move them): 18 rounds at
`1d109a1dd0` (`lz4rip`) and `816dc586e1^` (`lz4_flex`), 256 MB files, 1-minute load 8–17 for rounds 1–10 and 19–40 for
11–18 (another agent's build). Compressible data is the same kind of tarball. Median MB/s (min–max):

- **Compressible push**: `lz4_flex` 238 (160–293), `lz4rip` 235 (205–262), none 169 (114–187).
- **Random push**: `lz4_flex` 180 (133–194), `lz4rip` 187 (36–198), none 181 (140–191).
- **Paired** (`lz4rip` / `lz4_flex`): compressible 1.005 (slower in 9 of 18), random 1.02 (5 of 18). The nine rounds
  under load 15 alone: compressible 1.02 (slower in 3), random 1.02 (slower in 1).

Verdict: a tie, with `lz4rip` a hair ahead when the Mac is calm. The earlier paired 0.91 was the busy Mac, so the ratio
profile stays. Overlapping the compression with the sending would help either codec more than the codec choice does.
