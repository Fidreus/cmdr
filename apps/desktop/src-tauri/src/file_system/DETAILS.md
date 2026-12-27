# File system details

Depth and rationale. `CLAUDE.md` holds the must-knows; this is everything else. Submodule depth lives in each
submodule's own `DETAILS.md` (`volume/`); the listing engine's is `crates/cmdr-listing/DETAILS.md`, the write engine's
`crates/cmdr-operations/DETAILS.md`.

## Module map

Submodule with its own docs: `volume/`. Mounts, the change watches, and the `.git` and backup views are
`crates/cmdr-drives/`, whose one instance is `drives_host.rs`, answered by `host_wiring/drives.rs`. What a person does with a file beyond copying it (opening, tagging, the cloud's
actions) is `crates/cmdr-file-tools`, whose modules `mod.rs` re-exports. The leaves here:

- `attributes_change.rs`: what the Change attributes dialog confirms as it crosses IPC (`AttributeChangeRequest`: only the touched bits, by name), turned into the engine's `AttributeChange` and `AttributesInside`.
- `tool_wiring/`: the app's side of the file tools (`crates/cmdr-file-tools/DETAILS.md`), for what needs `tauri` or a
  part of the app: `open_rules.rs` and `send_to.rs` (point each list at its file, broadcast its changes), `tags.rs`
  (the `tags-skipped` event and the command around a toggle), `app_picker/` (macOS's open panel for "Other…"), and
  `state_files.rs`, the one place here that names `state_recovery`. What the tools need at launch is
  `host_wiring/file_tools/`.

## Hiding transient scratch (`cmdr_fs::staging`)

Every write lands on a `.cmdr-tmp-*` sibling and takes its real name by a rename, so a copy makes files appear under
names the user didn't create for as long as it takes to write them. The 2026-07-31 incident's visible tail was one of
those left in the pane after an otherwise successful 768-file copy: the SMB watcher won the race against the rename, and
its batched add landed after the rename event that would have cleared it.

**Read-path, not watcher.** Filtering where the frontend asks for a range (`CachedListing::rows`) rather than where the
cache is filled is what makes the fix safe. The cache stays the truth; read boundaries reconcile scratch visibility
through the revisioned projection (`crates/cmdr-listing/DETAILS.md` § "Diff event coalescing"). Filtering the watcher instead inverts the bug into a worse one:
a full listing shows the temp, the watcher skips the removal that would clear it, and the pane keeps an entry pointing
at nothing. The `.sb-` filter lived in `crates/cmdr-smb/src/volume/watcher.rs` from 2026-04-10 to 2026-08-01 and had exactly that ghost — its
`continue` sat above the `match action`, so it skipped `Removed` too.

**Re-testing scratch does not require re-deriving every row on every fetch.** Cached row maps and the scratch-candidate
gate keep ordinary directory reads constant-time; `crates/cmdr-listing/DETAILS.md` § "Row numbers" explains their split.

**Other apps' scratch hides by NAME, and that's a different rule on purpose.** macOS safe-save writes
`file.txt.sb-<uuid>` next to the original on every save (TextEdit, Preview, anything on `NSDocument`). There's no
ownership signal available for a file another process is writing and no way to tell a live one from an abandoned one, so
`advanced.showSafeSaveFiles` is a plain name filter over every drive. That coarseness is acceptable only because the
files aren't ours: an abandoned `.sb-` says something about TextEdit's day, not about a Cmdr bug, so nothing diagnostic
is lost by not surfacing it. It defaults to ON (shown), where Cmdr's own defaults to hidden — hiding another app's files
by name is a bigger claim to make on someone's behalf than hiding our own.

**Ownership, not name.** A scratch file a live operation owns is noise; one nobody owns is a leftover from an
interrupted transfer, and hiding that misreports what's on disk. The mint, the in-flight registry, and why the RAII
guard needs a liveness token behind it all live in `crates/cmdr-fs/src/staging.rs`, so a backend crate can stage a write
without reaching into the app; `staging.rs` re-exports them and adds only the two visibility settings.

**Three shapes, one rule.** Cmdr's scratch is the two file markers (`.cmdr-tmp-`, `.cmdr-temp-`) plus a
cross-filesystem move's staging DIRECTORY (`.cmdr-staging-<op>`), which sits in the destination the user is watching for
the length of the move. `cmdr_fs::staging::is_cmdr_scratch_name` is the union the gate asks, and the directory
registers through the same `StagingTemp` mint, so it hides and un-hides by ownership like everything else. ❗ The
union is the LISTING's question only: the sweep that removes one asks the strict per-kind test instead
(`crates/cmdr-operations/DETAILS.md` § "What the sweep does with each kind"), because a staging directory can hold the user's
only copy and a look-alike name must never reach a `remove_dir`.

**Which token the app hands it.** An operation's temps carry a `Weak` to `WriteOperationState`'s liveness token, dropped
by `end_liveness` wherever the operation leaves its engine's registry. ❌ Not `Arc<WriteOperationState>` reachability —
a task the driver abandoned holds one of those too, and the whole point is that its leftovers stop being hidden. A temp
minted outside any operation (the local safe-overwrite's two files) passes `None` and hides only until its function
returns.

**Known gap.** A leftover only becomes visible on the next fetch, and nothing forces one at settle. In practice
`transfer/volume/cleanup.rs::clean_abandoned_staged_writes` deletes the leftovers and that delete fires a watcher event,
so the pane updates on its own; the gap is the narrow case where the DELETE also fails. An immediate reveal would need
the volume-path to display-path mapping the name-keyed registry deliberately avoids.

**The escape hatch.** `advanced.showStagingTempFiles` (Settings > Advanced, off) shows the in-flight ones too. It's a
separate axis from `showHiddenFiles`: turning on dotfiles isn't a request to watch Cmdr's scratch.

