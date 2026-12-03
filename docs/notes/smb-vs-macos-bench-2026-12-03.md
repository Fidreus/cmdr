# Cmdr's SMB client against macOS's (2026-12-03)

The one measured source for every public SMB speed claim (getcmdr/cmdr#1088). The site's sentence lives in
`apps/website/src/lib/smb-speed.ts`; the listings in `brand/listings/` carry the same sentence by hand. Change any of
them only together with a re-measurement here.

## Headline

On a QNAP NAS over Wi-Fi, Cmdr against the macOS `smbfs` mount, cold, medians of five runs:

- **Many small files (1,000 × 32 KiB)**: download 34x, upload 42x, copy within the share 26x faster.
- **Folders**: walking 511 small folders 7.6x faster; listing one 10,000-file folder 138x faster, but see the caveat
  under "Environment" before quoting that one.
- **One big file (1 GiB)**: download and upload both 1.16x faster. Wi-Fi is the ceiling for both clients here.
- **Copy within the share (1 GiB)**: 34x faster, because Cmdr asks the server to copy (`FSCTL_SRV_COPYCHUNK`) and `cp`
  on the mount pulls every byte down and pushes it back. Finder does the same as `cp`: one Finder "Duplicate to" of the
  same file through AppleScript, on a fresh mount, took 69 s (a single run, not a median).
- **Deleting a folder tree (1,000 files, 111 folders)**: 2.3x faster.

So the public sentence names what earns a multiplier (listing folders and copying small files: 8–40x, rounded inward
from the walk's 7.6x and the small-file copies' 26–42x) and says copies within a share stay on the server. It doesn't
promise a multiplier for big files, where the two clients are close. The old "4–200x" and "up to 100x" claims had no
measurement behind them; the 2026-08-01 smb2-only numbers (`~/projects-git/vdavid/smb2/docs/benchmark-findings.md`,
1.3–5x) measured the bare crate on 100-file sets, not Cmdr's engine.

## Method

- **Harness**: `crates/cmdr-operations/examples/smb_vs_macos_bench/bench.rs`. Its module docs carry the reproduce
  commands.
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
- **Per scenario**: one discarded warm-up pair, then five measured pairs (three for the 10,000-file listing, at about
  100 s a macOS run), the side that goes first alternating per pair. Setup (fixtures, destination folders, the delete
  tree's fresh copy) and cleanup run on the NAS's own shell over SSH, untimed. Every run is checked after the timer:
  file counts and the big file's byte length on the far side.
- **Data**: random bytes (incompressible, so ZFS compression doesn't flatter reads). Big: 1 GiB. Small: 1,000 files of
  32 KiB in one folder. Huge folder: 10,000 empty files. Walked tree: 10 × 50 folders of 10 files (5,000 files, 511
  folders). Deleted tree: 10 × 10 folders of 10 files (1,000 files, 111 folders). Copies land in an existing folder (the
  F5-into-the-other-pane case). All in `_tmp-cmdr-bench-1088/` at the share's root, removed at the end.

## Environment

- **Client**: MacBook Pro, Apple M3 Max, 64 GB, macOS 27.2.1, on Wi-Fi (802.11ax, 5 GHz, 80 MHz, −68 dBm). RTT to the
  NAS about 3 ms. Cmdr at `4c7ee118aa` (0.62.0 plus main), release build.
- **Server**: QNAP TS-464 (Celeron N5095, 64 GB), QTS 5.2.9, kernel 6.6.32, ksmbd, share on a raidz1 of four HDDs. SMB
  3.1.1, AES-128-GMAC signing (the server requires it), no encryption, for both clients.
- ⚠️ **This Mac's `/etc/nsmb.conf` isn't stock**, and the global file can't be overridden per user: it sets
  `dir_cache_off=yes` (plus `notify_off`, `mc_on`, `signing_required=no`, which the server's own requirement overrides).
  With the directory cache off, `smbfs` pays round trips per entry: a bare `ls -f` of the 10,000-file folder took 49 s,
  twice in a row on one mount. The listing and walking numbers are what macOS does on THIS configuration; a stock Mac
  likely lists faster. That's why the public range leans on the walk's 7.6x and leaves the 138x out. The small-file
  copies may carry some of it too (a lookup per file). A re-measurement on a stock `nsmb.conf` would settle it.
- The macOS mount shared the Mac with David's own idle mount of the same share; nothing else ran on either machine.

## Results (ms; median, min–max)

NAS, five runs each (listing: three):

- `list-huge-folder`: Cmdr 711 (585–724), macOS 98,416 (98,375–101,582), 138x.
- `walk-small-folders`: Cmdr 7,907 (7,715–8,258), macOS 60,026 (59,408–60,199), 7.6x.
- `download-big`: Cmdr 25,134 (24,955–25,340), macOS 29,216 (28,905–29,527), 1.16x. About 43 and 37 MB/s.
- `upload-big`: Cmdr 41,158 (40,611–46,524), macOS 47,678 (47,537–47,959), 1.16x.
- `download-small`: Cmdr 1,498 (1,458–1,649), macOS 51,412 (48,835–53,085), 34x.
- `upload-small`: Cmdr 3,505 (3,362–5,463), macOS 145,467 (138,363–203,784), 42x.
- `server-copy-big`: Cmdr 2,209 (2,115–2,531), macOS 74,079 (73,104–87,522), 34x.
- `server-copy-small`: Cmdr 6,810 (6,670–7,499), macOS 176,696 (174,786–189,498), 26x.
- `delete-tree`: Cmdr 9,462 (9,012–10,065), macOS 21,667 (21,191–22,690), 2.3x.

Docker corroboration (the guest fixture, Samba 4.23.8 on Alpine 3.24.2, loopback, same Mac and `nsmb.conf`, five runs
each). Loopback has almost no round-trip cost, so it says little about a real network, but the order matches:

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

- **Per-file and per-entry round trips decide everything**: where macOS makes one or more synchronous round trips per
  file and Cmdr overlaps them (compound requests, a window of 10 transfers, extra sessions for scans), the gap is 8–40x.
  Where one stream fills the link (a big file over Wi-Fi), the clients are within about 15% of each other. On a wired
  link the big-file gap may differ; this run doesn't say.
- **The delete gap is smaller (2.3x)** than the copy gaps: about 9 ms per entry for Cmdr's volume delete walker against
  1.5 ms per file for its small-file download. Not measured further here; a lead for a faster delete, not a claim.
- **Server-side copy** isn't a speed-up so much as not moving the bytes at all; its ratio grows with file size and
  shrinks with link speed.
