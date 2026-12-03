# Cmdr's SMB client against macOS's (2026-12-03)

The one measured source for every public SMB speed claim (getcmdr/cmdr#1088). The site's sentence lives in
`apps/website/src/lib/smb-speed.ts`; the listings in `brand/listings/` carry the same sentence by hand. Change any of
them only together with a re-measurement here.

Two runs, same harness, same day: the stock-config run is the baseline every public claim rests on; the earlier run
(David's tweaked `nsmb.conf`, laptop upstairs) stays below for comparison.

## Headline (stock macOS SMB config)

On a QNAP NAS over Wi-Fi, Cmdr against the macOS `smbfs` mount on a stock `nsmb.conf`, cold, medians of five runs:

- **Many small files (1,000 × 32 KiB)**: download 30x, upload 46x, copy within the share 23x faster.
- **Folders**: listing one 10,000-file folder 5.2x faster; walking 511 small folders 1.7x faster.
- **One big file (1 GiB)**: download 1.23x and upload 1.21x faster. Wi-Fi is the ceiling for both clients here.
- **Copy within the share (1 GiB)**: 15x faster, because Cmdr asks the server to copy (`FSCTL_SRV_COPYCHUNK`) and `cp`
  on the mount pulls every byte down and pushes it back. Finder does the same as `cp` (one Finder "Duplicate to" in the
  earlier run took 69 s; a single run, not a median).
- **Deleting a folder tree (1,000 files, 111 folders)**: 2.5x faster.

So the public sentence quotes a multiplier only for small-file copies (25–45x, rounded inward from 23–46x), says Cmdr
lists folders faster without a number, and says copies within a share stay on the server. It doesn't promise a
multiplier for listing or for big files: the walk's 1.7x and the big files' 1.2x are real but too small to headline, and
the 10,000-file listing's 5.2x is one shape of folder. The earlier "lists folders … 8–40x" leaned on the tweaked
config's walk (7.6x) and doesn't hold on a stock Mac. The old "4–200x" and "up to 100x" claims had no measurement behind
them; the 2026-08-01 smb2-only numbers (`~/projects-git/vdavid/smb2/docs/benchmark-findings.md`, 1.3–5x) measured the
bare crate on 100-file sets, not Cmdr's engine.

## Why stock is the baseline

- **What David's tweak changed** (`/etc/nsmb.conf`, now kept aside as `/etc/nsmb.conf.david-tweaks`): it turned the
  directory cache off (`dir_cache_off=yes`, `dir_cache_max=0`, `dir_cache_max_cnt=0`), plus `notify_off`, `soft`,
  `mc_on`/`mc_prefer_wired`, `signing_required=no`, `validate_neg_off`, `protocol_vers_map=6`, `port445=no_netbios`, and
  `streams=yes`. The global file can't be overridden per user, so it applied to every mount.
- **The directory cache is what moved the numbers**: with it off, `smbfs` pays round trips per entry. macOS's
  10,000-file listing went from 98 s (tweaked) to 4.2 s (stock), and the 511-folder walk from 60 s to 14 s. Its
  small-file copies barely moved (download 51 s → 48 s, upload 145 s → 147 s, in-share copy 177 s → 181 s): those are
  per-file round trips the directory cache doesn't save.
- **Signing didn't change**: the server requires it (`server signing = mandatory`), so both runs signed with
  AES-128-GMAC whatever the Mac asked for.
- **A public claim compares against what a reader's Mac does**, and almost nobody edits `nsmb.conf`. A tweaked Mac is a
  fair data point for David's setup, not for the claim.
- **The tweak exists for a reason: freshness.** macOS's directory cache can show a folder stale, or empty, until it
  expires; that's why David turned it off (the file's own comment: "preventing 'empty folder' bugs"). So a stock Mac
  buys its faster listings by sometimes showing an old view, and a Mac tuned to always show the truth lists as slowly as
  the earlier run. Cmdr reads each folder from the server over its own session, with no client-side directory cache, and
  its watcher (SMB change notifications on a dedicated session) keeps an open folder live. Its numbers are the same
  fresh read in both runs; it doesn't trade freshness for speed. That's a point for the article (#1681), not a number
  this harness measures.

## Method

- **Harness**: `crates/cmdr-operations/examples/smb_vs_macos_bench/bench.rs`. Its module docs carry the reproduce
  commands. The NAS runs used `CMDR_BENCH_HOST=192.168.1.111 CMDR_BENCH_SHARE=naspi CMDR_BENCH_USER=david`,
  `CMDR_BENCH_SERVER_SHELL='ssh naspi'`, `CMDR_BENCH_SERVER_SHARE_PATH=/share/naspi`, the listing with
  `CMDR_BENCH_REPS=3 CMDR_BENCH_SCENARIOS=list-huge-folder`, then the rest at the default five.
- **Cmdr's side is the app's real path**: a `connect_smb_volume` volume (smb2 0.43.3, what the app builds when it talks
  to a share itself) with the app's default SMB concurrency (10), driven through the engine's own drivers:
  `copy_volumes_with_progress` (every cross-volume copy, including the server-side one within a share) and the volume
  delete walker. Listing is the pane's `list_directory_for_pane`; walking is the copy preview's `scan_for_copy_batch`. A
  fresh volume per run (connect untimed). What it skips from the app: the IPC, the progress events reaching a webview (a
  no-op sink), and the operation journal.
- **macOS's side is a fresh `mount_smbfs` per run**, unmounted after, so no page, attribute, or directory cache carries
  from one run to the next (the caching pitfall in smb2's `benchmark-findings.md`). Mounting is untimed. Listings use
  `getattrlistbulk`, what Finder lists with; copies use `/bin/cp` (`cp -R` for folders), which sits on `copyfile` like
  Finder's copies; the delete is `rm -rf`.
- **Per scenario**: one discarded warm-up pair, then five measured pairs (three for the 10,000-file listing), the side
  that goes first alternating per pair. Setup (fixtures, destination folders, the delete tree's fresh copy) and cleanup
  run on the NAS's own shell over SSH, untimed. Every run is checked after the timer: file counts and the big file's
  byte length on the far side.
- **Data**: random bytes (incompressible, so ZFS compression doesn't flatter reads). Big: 1 GiB. Small: 1,000 files of
  32 KiB in one folder. Huge folder: 10,000 empty files. Walked tree: 10 × 50 folders of 10 files (5,000 files, 511
  folders). Deleted tree: 10 × 10 folders of 10 files (1,000 files, 111 folders). Copies land in an existing folder (the
  F5-into-the-other-pane case). All in `_tmp-cmdr-bench-1088/` at the share's root, removed at the end.

## Stock-config run (2026-12-03, 22:48–23:55 CET, laptop downstairs)

Environment:

- **Client**: MacBook Pro, Apple M3 Max, 64 GB, macOS 27.2.1, on Wi-Fi (802.11ax, 5 GHz, 80 MHz, −61 dBm, 648 Mbit/s
  transmit rate), downstairs, closer to the router than the earlier run. RTT to the NAS about 2.9 ms (10 pings). Cmdr at
  `3f4fe93966`, release build.
- **Config**: no `/etc/nsmb.conf` and no `~/Library/Preferences/nsmb.conf`, checked before and after the run, so `smbfs`
  ran on its defaults.
- **Server**: QNAP TS-464 (Celeron N5095, 64 GB), QTS 5.2.9, ksmbd, share on a raidz1 of four HDDs. SMB 3.1.1,
  AES-128-GMAC signing, no encryption, for both clients. Load average about 2–3 from its own background services; no
  other client work.
- **Caveat**: David's own `/Volumes/naspi` mount of the same share stayed up (idle), and it was mounted under the
  tweaked config; `smbfs` may share that session with a new mount of the same server and user. The directory-cache
  setting is clearly per mount (the listing dropped 23x), and signing is the server's call either way.

Results (ms; median, min–max; then every measured run in order, warm-up in parens):

- `list-huge-folder`: Cmdr 805 (734–922), macOS 4,166 (4,090–4,291), 5.2x. Cmdr 805, 734, 922 (803); macOS 4,090, 4,166,
  4,291 (4,060).
- `walk-small-folders`: Cmdr 8,064 (7,714–8,561), macOS 14,025 (13,737–14,085), 1.7x. Cmdr 7,714, 8,064, 8,561, 8,225,
  7,779 (7,526); macOS 14,045, 13,737, 14,025, 13,849, 14,085 (13,675).
- `download-big`: Cmdr 17,800 (17,372–18,413), macOS 21,896 (21,518–22,454), 1.23x. About 60 and 49 MB/s. Cmdr 17,372,
  17,800, 18,309, 18,413, 17,740 (17,553); macOS 21,518, 21,896, 21,668, 22,454, 22,002 (21,741).
- `upload-big`: Cmdr 23,653 (20,361–27,200), macOS 28,541 (25,549–29,702), 1.21x. The noisiest pair (both sides spread
  about 20%). Cmdr 23,653, 20,361, 22,323, 26,092, 27,200 (25,740); macOS 26,954, 28,541, 25,549, 29,003, 29,702
  (31,507).
- `download-small`: Cmdr 1,587 (1,454–1,725), macOS 48,288 (47,192–49,005), 30x. Cmdr 1,587, 1,669, 1,725, 1,511, 1,454
  (1,847); macOS 47,404, 48,288, 48,303, 49,005, 47,192 (47,696).
- `upload-small`: Cmdr 3,186 (2,978–3,481), macOS 147,395 (146,019–149,072), 46x. Cmdr 3,186, 2,978, 3,169, 3,286, 3,481
  (3,069); macOS 147,395, 146,761, 146,019, 147,598, 149,072 (146,056).
- `server-copy-big`: Cmdr 2,640 (2,409–3,015), macOS 40,760 (39,695–41,150), 15x. Cmdr 2,514, 2,640, 3,015, 2,409, 2,673
  (2,332); macOS 41,150, 41,101, 40,760, 39,695, 39,795 (42,731).
- `server-copy-small`: Cmdr 8,003 (7,583–9,194), macOS 180,729 (179,383–186,002), 23x. Cmdr 8,109, 7,966, 7,583, 8,003,
  9,194 (7,971); macOS 181,170, 180,729, 179,383, 186,002, 179,414 (180,821).
- `delete-tree`: Cmdr 10,515 (10,401–10,981), macOS 26,189 (25,365–26,869), 2.5x. Cmdr 10,515, 10,401, 10,791, 10,981,
  10,452 (10,300); macOS 25,365, 26,168, 26,624, 26,869, 26,189 (23,410).

`/etc/nsmb.conf` didn't come back during the run, so there's no same-spot tweaked run; the comparison across configs
below also crosses the move downstairs. The Docker fixture wasn't rerun on stock.

## Earlier run: David's tweaked `nsmb.conf`, laptop upstairs (2026-12-03)

Environment:

- **Client**: same MacBook Pro, macOS 27.2.1, on Wi-Fi (802.11ax, 5 GHz, 80 MHz, −68 dBm), upstairs. RTT to the NAS
  about 3 ms. Cmdr at `4c7ee118aa` (0.62.0 plus main), release build.
- **Config**: the tweaked `/etc/nsmb.conf` (directory cache off and the rest; see "Why stock is the baseline"). With it,
  a bare `ls -f` of the 10,000-file folder took 49 s, twice in a row on one mount.
- **Server**: same NAS, SMB 3.1.1, AES-128-GMAC signing, no encryption. The macOS mount shared the Mac with David's own
  idle mount of the same share; nothing else ran on either machine.

NAS results (ms; median, min–max), five runs each (listing: three):

- `list-huge-folder`: Cmdr 711 (585–724), macOS 98,416 (98,375–101,582), 138x.
- `walk-small-folders`: Cmdr 7,907 (7,715–8,258), macOS 60,026 (59,408–60,199), 7.6x.
- `download-big`: Cmdr 25,134 (24,955–25,340), macOS 29,216 (28,905–29,527), 1.16x. About 43 and 37 MB/s.
- `upload-big`: Cmdr 41,158 (40,611–46,524), macOS 47,678 (47,537–47,959), 1.16x.
- `download-small`: Cmdr 1,498 (1,458–1,649), macOS 51,412 (48,835–53,085), 34x.
- `upload-small`: Cmdr 3,505 (3,362–5,463), macOS 145,467 (138,363–203,784), 42x.
- `server-copy-big`: Cmdr 2,209 (2,115–2,531), macOS 74,079 (73,104–87,522), 34x.
- `server-copy-small`: Cmdr 6,810 (6,670–7,499), macOS 176,696 (174,786–189,498), 26x.
- `delete-tree`: Cmdr 9,462 (9,012–10,065), macOS 21,667 (21,191–22,690), 2.3x.

Docker corroboration (the guest fixture, Samba 4.23.8 on Alpine 3.24.2, loopback, same Mac and tweaked `nsmb.conf`, five
runs each). Loopback has almost no round-trip cost, so it says little about a real network, but the order matches:

- `list-huge-folder`: Cmdr 51 (51–53), macOS 2,041 (2,023–2,085), 40x.
- `walk-small-folders`: Cmdr 309 (297–339), macOS 1,355 (1,238–1,441), 4.4x.
- `download-big`: Cmdr 521 (453–583), macOS 1,398 (1,082–1,478), 2.7x.
- `upload-big`: Cmdr 737 (713–778), macOS 2,338 (1,926–2,950), 3.2x.
- `download-small`: Cmdr 132 (128–138), macOS 1,319 (1,236–1,605), 10x.
- `upload-small`: Cmdr 932 (860–1,016), macOS 23,013 (22,656–23,545), 25x. This share has no named streams, so macOS
  also writes an AppleDouble `._` file per copied file (the local sources carry `com.apple.provenance`).
- `server-copy-big`: Cmdr 23 (21–24), macOS 1,982 (1,937–2,104), 86x (1 GiB in 23 ms: the copy never leaves the
  container's disk, and its filesystem doesn't need to move the bytes either).
- `server-copy-small`: Cmdr 1,425 (1,381–1,447), macOS 22,081 (21,811–22,169), 15x.
- `delete-tree`: Cmdr 567 (555–588), macOS 1,670 (1,657–1,697), 2.9x.

Raw per-run lines (`raw,<scenario>,<side>,<run>,<ms>`) are what the harness prints; rerun it rather than trusting a
copy.

## Reading it

- **Per-file round trips decide the copies**: where macOS makes one or more synchronous round trips per file and Cmdr
  overlaps them (compound requests, a window of 10 transfers), the gap is 23–46x, on either config. The directory cache
  doesn't help macOS there.
- **Listing depends on the Mac's directory cache**: on stock, `getattrlistbulk` answers a big folder from one
  enumeration and Cmdr leads by about 5x on 10,000 entries and 1.7x on a walk of 511 small folders (where Cmdr's extra
  scan sessions matter less than each folder's own round trips). With the cache off, macOS pays per entry and the gap
  becomes 8–140x.
- **Big files fill the link**: within about 20% of each other on Wi-Fi. Closer to the router, both got faster (Cmdr's
  download 43 → 60 MB/s); on a wired link the gap may differ; neither run says.
- **The delete gap is smaller (2.5x)** than the copy gaps: about 10 ms per entry for Cmdr's volume delete walker against
  1.6 ms per file for its small-file download. A lead for a faster delete, not a claim.
- **Server-side copy** isn't a speed-up so much as not moving the bytes at all; its ratio grows with file size and
  shrinks with link speed (34x upstairs, 15x downstairs, where macOS's round trip through the Mac got faster).
