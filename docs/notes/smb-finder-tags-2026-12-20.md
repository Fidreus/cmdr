# Finder tags on a share, round two: extra sessions, and why there's no skip yet

Follows `docs/notes/smb-finder-tags-2026-10-31.md` (one session: about 1,100 files/s). The design that came out of this:
`crates/cmdr-smb/DETAILS.md` § "Tag sweep pool". Lane D of `docs/specs/file-list-columns-plan.md`.

## Rig

- QNAP TS-464 (QuTS hero, ZFS, Samba with `fruit qnap_macea streams_depot`), from a Mac on Wi-Fi, 2026-12-20, `smb2`
  0.44.0, release build of `crates/cmdr-smb/examples/tag_sweep_bench.rs`.
- Two scratch folders on the share (removed afterward): 2,000 files and 20,000 files, every 20th tagged.
- Sweep shape: 500-path chunks, four in flight (`--inflight 4`, the app's `TAG_READS` budget). `CMDR_TAG_POOL_SIZE=N` is
  the number of sessions the sweep spreads over (1 is the main session alone, what shipped before).
- "LAN" is 192.168.1.111, "Tailscale" is 100.127.48.122 (both ~3.4 ms from this Mac that day).

## Numbers (files a second, three runs each, `AssumePathsExist`, what `enrich_tags` sends)

- **LAN, 20,000 files, pool 1**: 888, 1,169, 1,050 (about 1,050). 17–22 s.
- **LAN, 20,000 files, pool 2**: 1,981, 2,018, 1,945 (about 2,000). About 10 s.
- **LAN, 20,000 files, pool 4**: 2,515, 2,166, 2,228 (about 2,200). 8–9 s.
- **Tailscale, 20,000 files, pool 1**: 1,010, 1,055, 1,059. About 19 s.
- **Tailscale, 20,000 files, pool 4**: 2,219, 1,438, 1,781 (about 1,800). 9–14 s.
- **LAN, 2,000 files, pool 1 / 4**, four in flight: about 1,200 / about 1,900 (1,728, 1,860, 2,495).
- `Verified` (a listing of streams, not used by the app): pool 1 about 1,400, pool 4 2,523–3,849.

So the pool roughly doubles the sweep (2.1× on LAN, 1.7× on Tailscale). 200,000 files at about 2,200 a second is about
90 s, not the 3 minutes of one session. **The 3,000 files/s target isn't met** for the mode the app uses (only
`Verified` reaches it). The server is still the limit: past two sessions the gain per session shrinks (1.0, 1.9, 2.1×),
which fits the QNAP's metadata path, not the client.

## Why `AssumePathsExist` was slower than `Verified` at 5% tagged, and the fix

Wire per file (smb2 0.44.0, `client/xattr.rs::get_xattr_item`):

- **`Verified`**: one compound CREATE(file) + QUERY_INFO(streams) + CLOSE lists the file's streams. An untagged file is
  answered right there (one round trip); a tagged one costs a second compound CREATE(stream) + READ(exact size) + CLOSE.
  Credits: 3 per compound, window 16 per call.
- **`Assume`**: one compound CREATE(stream by name) + READ(`BATCH_READ`) + CLOSE for every file. An untagged file is a
  failed open (`OBJECT_NAME_NOT_FOUND`), and the compound's READ and CLOSE come back with related-failure statuses. Same
  credits, same round trip count (one) for untagged files, so the difference is the server's cost of the open.
- On this QNAP (`streams_depot`, `qnap_macea`) a failed stream open costs more than a stream listing, and a listing of
  one file's streams is cheap. So per file `Verified` costs about 0.27 ms + 0.56 ms × (share tagged), `Assume` about
  0.38 ms flat. They cross near 20% tagged.

Measured, four sessions, four chunks in flight, 5,000 files, files/s (three runs each, middle one):

- **5% tagged**: `Verified` about 3,500, `Assume` about 2,500.
- **50% tagged**: `Verified` about 1,900, `Assume` about 2,700.
- **100% tagged**: `Verified` about 1,200, `Assume` about 2,800.

The fix, with no smb2 change (`tag_density.rs`): the app's `AssumePathsExist` read stays the same in meaning (a row gone
since the listing reads as no tags), but the wire follows the share's running tag density (an average over its reads).
Under 20% tagged it lists streams first and turns "file not found" into no tags; from 20% up it opens by name. A share
starts sparse. After the change the app's path on the 5% folder reads about 2,800–2,900 files/s (it was about 2,500),
and on the 100% folder it keeps about 2,800. Run-to-run spread on this NAS is about ±30%, so read these as a band.

## Where it plateaus

Sessions 4, 6, 8, 12 with four or eight chunks in flight, 5% tagged, 5,000 files: about 2,400 files/s ±400 at every
setting. More sessions or deeper windows buy nothing past four on this QNAP (smb2's window is 16 per call, so four
500-path calls already keep each session 16+ deep). The limit is the NAS, not the client or the window.

## The skip (reading only files that might be tagged): not available on this NAS

The idea: `EaSize` in each listing entry says whether a file has extended attributes, so a folder with 5% tagged files
needs 20× fewer opens. Checked on this QNAP:

- **How it stores a tag**: as a plain Linux xattr, `user.com.apple.metadata:_kMDItemUserTags` (`getfattr -d` on the
  NAS), which `streams_depot` and `qnap_macea` map to and from the SMB named stream.
- **What the listing says**: with a patched copy of smb2 (scratch only, nothing in the smb2 repo changed) that exposes
  `EaSize`, a 2,000-file folder with 100 tagged files listed `EaSize == 0` for every one of the 2,002 entries, in both
  `FileBothDirectoryInformation` and `FileFullDirectoryInformation`. The signal carries nothing here.
- **Not tried**: AAPL `READ_DIR_ATTR` returns FinderInfo (label colors), not tag names or colorless tags, so it can't
  prove a file is untagged. Not a safe skip.

So no skip ships on the QNAP. A per-share calibration (read everything on the first sweep, record `EaSize`, skip later
only if every tagged file had `EaSize > 0`) would be safe everywhere, because any miss turns it off, but it needs smb2
to expose `ea_size` on `DirectoryEntry`. That's a change in the separate smb2 repo, so it waits for David's go.

## What a server type can and can't do (honest coverage)

The pool changes how many sessions read, not what a read asks, so it's as correct as a single session on any server that
accepts several logins. A server that rejects an extra login gives a smaller pool (down to none, reading on the main
session).

- **Proved** (integration tests, `smb_integration_a_tag_sweep_*`): the Docker Samba with `vfs_fruit` and named streams
  (rows and order right, no pool for a screenful, a dead member, all members dead, the shared login budget with an index
  scan; a gone row reads as no tags on both wires), and the QNAP (benchmark runs assert the tagged rows read back). The
  Docker fixture is localhost, so no throughput was measured on it.
- **Not tested**: Windows Server/NTFS, macOS's SMB server, Synology, TrueNAS, NetApp, Azure Files. Azure Files and some
  filers cap sessions per client, which the smaller-pool path should absorb but hasn't been seen.
