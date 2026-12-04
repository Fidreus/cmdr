# Generated write sequences: details

Plan and decisions in flight: `docs/specs/generated-sequences-plan.md` (getcmdr/cmdr#881). This file describes what's
built.

## Personalities

A side's 16 input bits, low to high:

- **0–2 backend**: Local, SMB, SFTP, WebDAV, S3, NFS, MTP, ADB (`Backend::ALL`'s order is the encoding).
- **3–4 window**: an index into `WINDOWS` (1, 2, 4, 10), read only on a row whose window is its concurrency setting
  (`RowWindow::Setting`: every remote row but MTP, which is fixed at one).
- **5 single-shot writes**: SMB only (its compound write for a small file).
- **6 outage**: `OutageVolume::forwarding` over the store, on a row that holds a session.
- **7 starts down**: with bit 6, the session starts dropped and the server reachable, so the first reconnect succeeds.
- **8 deletes fail**: `with_delete_failing`, any row (a share that refuses every delete).
- **9 renames fail**: `with_rename_failing(PermissionDenied)`, any row but S3 (no rename to refuse).
- **10–15**: free, ignored.

`Personality::normalize` is total: a knob the row doesn't vary reads as off, and `encode` writes back only the bits
`normalize` read, so `normalize(encode(p)) == p` over every u16 (`personality_tests.rs`). There are 320 distinct
personalities; the stack cell builds every one.

### The table (`Backend::row`)

Each row copies its backend's `Volume` overrides, cited on the row (verified by reading each crate's
`src/volume/volume_impl.rs` and `cmdr-local/src/platform/local_posix.rs`, 2026-12-04):

- **Local**: local, atomic replace rename, unknown-length writes, continuable writes; no session.
- **SMB**: atomic replace rename, copy within, composed names, unknown-length and continuable writes, single-shot drawn.
- **SFTP**: copy within, composed names, unknown-length writes.
- **WebDAV**: copy within, cut-off writes land late, composed names.
- **S3**: whole publish, renames by copy (S3's `rename_work` is per entry; the double's all-entries copy-then-delete
  drops only the small-file fast path), composed names, unknown-length writes.
- **NFS**: atomic replace rename, composed names, unknown-length writes.
- **MTP**: window one, sibling duplicates; no session (no `connection_state`, no `attempt_reconnect`: its unplug is a
  `DeviceDisconnected` fault, so it never draws the outage double).
- **ADB**: copy within, sibling duplicates, unknown-length writes.

Every side gets its own lane (`with_lane_key(name)`; the outage double owns the same one), and a session-holding row's
plain double reports `ConnectionState::Direct` as its backend always does. Under the outage double the session's state
shows instead (`../transfer/DETAILS.md`, the outage double).

Decision: the windows vary on every row whose backend reads `max_concurrent_operations(BACKEND)` (SFTP, WebDAV, S3, NFS,
ADB too), not only SMB's slider. Why: each of those backends sizes its window from the same host setting.

Decision: "starts disconnected" is an outage-double state, never `with_connection_state(Disconnected)` on a plain
double. Why: a plain double still serves every call, so it would report a dropped session while answering like a live
one, which no backend does.

### The pair rules (`Pair::normalize`)

At most one Local side, and a same-volume pair is never Local: the app hands a pair whose both sides have a `local_path`
to the local engine, so the volume engine never sees either shape. A second Local side (or a same-volume Local one)
plays SMB with its knob bits kept, so every input still decodes. Side B's bits are ignored for a same-volume pair.

## The wrapper stack

`Personality::store(name)` builds the knobbed `InMemoryVolume` (seed it before stacking); `Personality::stack` wraps it
in `OutageVolume::forwarding` when the session is an outage, then in `ScriptedVolume`. The stack cell asserts, per
personality, that the stack's `Answers` (`../transfer/capability_answers_test_support.rs`) equal the store's (the
wrappers add nothing; with a down session, the two gated calls refuse) and that the store's answers are the row's, plus
the connection state, the lane, and both fault knobs through the whole stack.

## The call trace

`ScriptedVolume`'s full forward (`forward_volume_methods!` with `traced by trace`) records every async call in the
`CallTrace` both sides share: side, method, the `&AppPath` / `&[AppPathBuf]` arguments, and the calling thread. A call's
index is its global count. A derived method (`open_read_stream_for_copy`, `delete_files`) is recorded once, as the
engine called it, and reaches the inner volume whole. Sync capability getters carry no I/O and aren't recorded. The
server-copy pair swaps a `source` that is the wrapper for its inner volume at each layer, so a same-volume server copy
still runs on the store.
