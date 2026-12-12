# Zip-on-SMB extraction bench

How fast Quick Look's copy-out (`apps/desktop/src-tauri/src/file_viewer/materialize.rs` →
`ArchiveVolume::open_read_stream`) pulls ONE entry out of a zip on a direct-SMB share, against the same zip on local
disk and a plain `smb2 get`.

(verified on macOS 27.2.1, QNAP TS-464 over Tailscale direct on the home LAN,
`crates/cmdr-archive/examples/zip_on_smb_bench.rs`, 2026-12-12)

The "before" sections below measured the shipped path and prototypes of the fix; § "After" measures the fix as it
shipped (`crates/cmdr-archive/src/volume_remote_source.rs`): one held handle per byte source and read-ahead windows that
double from the decoder's ask up to 4 MiB.

## Verdict (before)

- The hypothesis held. As shipped, a 20 MB stored entry comes out at ~10 MB/s, a third of what the pipe carries.
- Half the cost is the per-call open and close: `SmbVolume::read_range` does CREATE + READ + CLOSE for each of the ~79
  calls, ~25 ms per 256 KiB call. One held `open_random_reader` handle halves it (~12 ms per call, 2.2x faster).
- The other half is small serial reads: a 4 MiB read-ahead window over the held handle cuts 79 backend reads to six and
  reaches ~36 MB/s, about what `smb2 get` achieves on this link. 1 MiB lands in between (~29 MB/s).
- Small and compressed entries gain the same way in relative terms (2–5x), though in absolute terms they're already fast
  (tens of ms).
- The parse (`index()`: one metadata call plus one tail read through `TailCachedSource`) costs ~25–30 ms on SMB in every
  mode, so it isn't the bottleneck.

## Setup (before)

- Client: MacBook, macOS 27.2.1, release build.
- Server: QNAP TS-464 ("Naspolya"), share `naspi`, reached at `100.127.48.122` over Tailscale, which routed direct over
  the LAN (`192.168.1.111:41641`).
- RTT: `ping` avg 3.6–4.3 ms (min 3.0, max 5.7), `tailscale ping` 3 ms.
- Test zip (`bench.zip`, 20,824,863 bytes), made with Info-ZIP `zip`:
  - `photo.jpg`: 20,000,000 random bytes, stored (no compression).
  - `text.txt`: 20,000,000 bytes of numbered text lines, deflated `-9` to 748,335 bytes.
  - `small.txt`: the first 2,000,000 bytes of the same text, deflated to 76,070 bytes.
- Plus `same-size.bin` (20,000,000 random bytes) for the raw download baseline.

## Method (before)

- Each run builds a fresh `ArchiveVolume` (cold parse, as on a first Quick Look), times `index()` (parse), then times
  opening and draining `open_read_stream` for the entry (extract). Five runs per row, median plus min/max. One
  unmeasured warm-up first.
- The parent is a wrapper volume (`BenchParent` in the example) that counts every `read_range` the archive makes and
  serves it one of three ways:
  - **Shipped**: straight to `SmbVolume::read_range` (open, read, close per call).
  - **Held handle**: one `SmbVolume::open_random_reader` handle for the whole extract, one positioned read per call.
  - **Held + read-ahead**: the held handle, reading at least the window (1 MiB or 4 MiB) per backend read and serving
    later calls from that buffer. Serial, no prefetch in the background.
- The local row reads the local copy through the local byte source (`pread`), from the page cache, so it's the CPU floor
  (decode and copy), not a disk number.
- Baseline: `smb2 get` (smb2-cli 0.8.1) of the whole zip and of `same-size.bin`, wall time including process start,
  keychain lookup, and connect. `smb2 stat` of one file measures that fixed part at ~214 ms.

## Results (before)

Extract time of the one entry (median, min–max, ms), then the entry's effective rate.

- `photo.jpg` (20 MB stored):
  - Local: 2 (2–6).
  - SMB shipped: 2,017 (1,818–2,075), 9.9 MB/s.
  - SMB held handle: 932 (893–1,436), 21.5 MB/s.
  - SMB held + 1 MiB read-ahead: 691 (668–804), 28.9 MB/s.
  - SMB held + 4 MiB read-ahead: 559 (531–564), 35.8 MB/s.
- `text.txt` (20 MB deflated to 748 KB):
  - Local: 8 (7–9).
  - SMB shipped: 136 (132–175).
  - SMB held handle: 81 (68–85).
  - SMB held + 1 MiB read-ahead: 44 (39–65).
  - SMB held + 4 MiB read-ahead: 42 (35–46).
- `small.txt` (2 MB deflated to 76 KB):
  - Local: 1 (1–1).
  - SMB shipped: 35 (27–39).
  - SMB held handle: 22 (17–25).
  - SMB held + 1 MiB read-ahead: 7 (6–9).
  - SMB held + 4 MiB read-ahead: 8 (8–9).
- Parse (`index()`): 0 ms local; 21–40 ms on SMB in every mode (medians 25–34).
- `smb2 get` baseline, five runs each:
  - `bench.zip` (20.8 MB): median 710 ms (690–814), so ~29 MB/s wall, ~42 MB/s after the ~214 ms connect.
  - `same-size.bin` (20 MB): median 733 ms (707–801), so ~27 MB/s wall, ~38 MB/s after connect.

## The `read_range` pattern

- `photo.jpg`: 79 calls asking 20,524,355 bytes: 77 of exactly 262,144 (rc-zip's 256 KiB entry buffer), one of 131,139,
  one of 208,128. Strictly serial, ascending offsets. With 1 MiB read-ahead, 21 backend reads; with 4 MiB, six.
- `text.txt`: six calls asking 1,183,345 bytes (three of 256 KiB, three of ~128 KiB), so ~435 KB more than the
  compressed data: the fsm asks for a full buffer near the entry's end. Two backend reads with either window.
- `small.txt`: two calls of 256 KiB each for 76 KB of data (one is mostly the read past the entry's end). One backend
  read with either window.
- Parse reads go through `TailCachedSource` (one tail read, not counted per row since it repeats identically in every
  mode).

## What it implies

- A held handle per extract (the `open_random_reader` path the viewer and restic already use) plus a 4 MiB read-ahead
  window in the remote byte source gets zip-on-SMB extraction to about raw download speed on this link. Both fixes
  matter: either one alone leaves ~1.5–2x on the table for big entries.
- The gain scales with RTT: the shipped path pays ~3 round trips per 256 KiB, so on a 30 ms VPN link the shipped rate
  would drop toward ~2–3 MB/s while 4 MiB windows would still keep the link mostly busy.
- Not measured: a background prefetch of the next window (would overlap decode with I/O; likely small here since decode
  is ~1% of the time), and windows above 4 MiB.

## After

(verified on macOS 27.2.1, same QNAP and Tailscale route, `ping` avg 3.8 ms, fresh zip built the same way,
`crates/cmdr-archive/examples/zip_on_smb_bench.rs` at the fix's commit, 2026-12-12)

- The bench now drives the product path. Its parent wrapper only counts: "held handle" hands out the share's
  `open_random_reader` (what an SMB parent does), "by range" refuses one, so the same windows go through `read_range`
  (what an MTP, ADB, or restic parent gets).
- Each run does `index()` then the entry read, so it opens two handles (the parse's, closed after the parse, and the
  entry's, closed at the entry's end). Both closed every run.
- `photo.jpg` (20 MB stored): 591 ms (540–693), 33.8 MB/s, from 2,017 ms before (3.4x). Nine backend reads: 256 KiB, 512
  KiB, 1, 2, then four 4 MiB windows, plus the tail. By range: 661 ms (643–771).
- `text.txt` (748 KB deflated): 58 ms (51–65), from 136 ms (2.3x). Four backend reads. By range: 78 ms.
- `small.txt` (76 KB deflated): 30 ms (26–32), from 35 ms. Two backend reads (the entry, then the tail the fresh source
  re-reads) plus the open; the prototypes' 7–8 ms reused a handle and window kept open across runs, which the product
  rightly doesn't. By range: 41 ms.
- `smb2 get` of the whole zip the same hour: median 830 ms (750–1,170) wall, so the 20 MB entry now comes out about as
  fast as a raw download after its ~214 ms connect.
- The doubling ramp against a jump straight to 4 MiB, or a 1 MiB first read after a seek: within run-to-run noise on all
  three entries (`photo.jpg` 591–705 ms across the variants and repeats), so the ramp stays for its bounded overshoot
  past a small entry's end. A background prefetch of the next window wasn't built: decode is ~0.5% of the extract (3 ms
  of 591 locally), so there's little to overlap.
- Not changed: the archive's parent `get_metadata` runs once per `index()` and once per entry read (~one round trip,
  under 1% of a big entry). Reusing one across calls would key the index cache on a stat that may be stale.

## Rerun

1. Make the zip: `head -c 20000000 /dev/urandom > photo.jpg`, a 20 MB text file as `text.txt`, its first 2 MB as
   `small.txt`, then `zip -0 bench.zip photo.jpg && zip -9 bench.zip text.txt small.txt`.
2. Upload: `smb2 mkdir //<host>/<share>/tmp-cmdr-zip-bench` and
   `smb2 put bench.zip //<host>/<share>/tmp-cmdr-zip-bench/` (credentials: the smb2-cli note in David's vault). The
   bench's prototype modes from the "before" runs are gone; the commit that added this note has them.
3. Run:
   `SMB_PASSWORD=$(security find-internet-password -s <host> -w) cargo run --release -p cmdr-archive --example zip_on_smb_bench -- <host> <share> <user> tmp-cmdr-zip-bench <local bench.zip> photo.jpg text.txt small.txt`.
4. Baseline: time `smb2 get` of `bench.zip` and of a same-size file; `smb2 stat` for the fixed connect cost; `ping` for
   RTT.
5. Clean up: `smb2 rm` the files and `smb2 rmdir` the folder.
