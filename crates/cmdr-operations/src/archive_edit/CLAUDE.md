# Archive edits

The driver for writes inside a `.zip` (mkdir, mkfile, rename, delete, transfer) and compress. Existing-archive writes
are O(archive) temp+rename rewrites. Up: `../../CLAUDE.md`; mutation: `crates/cmdr-archive/src/mutation/DETAILS.md`.

## Module map

- `routing.rs`: inner-path helpers, the tar/7z write guard, and duplicate pre-check.
- `driver.rs`: managed lifecycle and delete routing. `engine.rs`: local/remote dispatch; `remote.rs`: pull, apply,
  upload, swap; `outage_wait.rs`: their outage wait. `edit_error.rs`: shared error leaf. `conflicts.rs`: archive-index
  resolution.
- Per-shape routes: `copy_into.rs` (transfer routing, plus the remote-source pull), `move_out.rs`, `own_archive.rs` (out
  onto its own archive: refused), and `compress.rs`. Fresh creation: `fresh_plan.rs` (sources/identity),
  `fresh_compress.rs` (driver), `fresh_zip.rs` / `fresh_7z.rs` (producers), `fresh_pipeline.rs` (run, join),
  `fresh_publish.rs` (publish, settle), `fresh_rows.rs` (tree rows), and `fresh_validate.rs` (pre-publish checks).
  Create and rename routes: `../create.rs` and `../rename.rs`.

## Must-knows

- **An archive edit is MANAGED, never instant**: it goes through `spawn_managed`, takes the PARENT drive's lane, and
  marks that drive busy. A `create` / `rename` returns an operation id, ❌ not a path.
- **Every existing-archive apply site runs through `engine::run_managed_edit`**, ❌ never a bare
  `spawn_blocking(mutator::apply(...))`. Fresh compression never enters the mutator.
- **❌ No in-place remote edit.** A remote parent goes pull → apply locally → upload to a temp name → swap, and the
  remote ORIGINAL keeps its bytes until that final swap, a staged write's swap landing
  (`StagedWrite::begin_over_original`), ❌ never its own delete/rename. Keep the order and every early exit's cleanup.
  DETAILS § "Remote edit: the data-safety contract".
- **A dropped share is WAITED for** at every remote step, compress too; a cut-off landing or publish SETTLES first.
- **Routing detection must be PARENT-AWARE**: the seams call the async `OperationVolumes::path_is_inside_archive` /
  `path_crosses_archive_boundary`, ❌ never the sync `std::fs`-only predicates (FALSE for an `smb://` / `mtp://` path).
- **Fresh compression is seedless and publish-last**: reserve source + destination lanes, stream into a tracked stage,
  reconcile writer/producer/stat counts, parse it through `ArchiveVolume`, then publish. Local, SMB, SFTP, and ADB
  generate direct; WebDAV, MTP, and 7z spool. DETAILS § Compress.
- **Fresh-source name collisions honor the requested policy inside the registered op**: Stop prompts through its
  conflict slot; Skip, Rename, Overwrite, and conditional variants retain their ordinary meanings.
- **`fresh_zip`: EOF is never success** on either queue (`Complete` in, `End` out); join off the async runtime. ONE
  cancellation source (a child of `backend_cancel`) reaches producer, feed, stream, and write callback (`Break`). ❌
  Never race a write against it.
- **Compress progress has two different byte axes**: `Compressing` is uncompressed source bytes; remote `Transferring`
  is completed-ZIP bytes. Both finishing phases clear BOTH totals and ETA. Ordinary archive mutation stays
  `ArchiveEdit` + `Copying`.
- **Move OUT deletes only what durably landed**: extract, then ONE batch `{ delete }` over the sources that extracted
  with ZERO deep skips (a hard error deletes the durable prefix; cancel and rollback nothing), with
  `deletes_spare_hidden` so entries the reader hid stay. The deep `skipped_file_count` fold keeps the count honest.
- **Unrepresentable entries (symlinks, fifos, devices, broken links) are SKIPPED, never lost**, and any skip suppresses
  a move's source deletion. Every skip increments `skipped_count` and surfaces as `files_skipped`.
- **Conflicts are planned INSIDE the op**, against the working copy `run_managed_edit` hands the closure (a remote
  edit's is the pull). Stop-mode prompts per FILE (dirs merge silently), storing the sender BEFORE the emit.
- **The terminal `files_processed` is `MutationProgress::entries_changed`**, ❌ not `entries_total`: deleting one file
  from a 3-entry zip reports 1.
- **The level rides `CompressSettings` (fresh) or the `Changeset` (existing)**; `None` is six. **So does a compress
  password, ❌ never `VolumeCopyConfig`** (retry recipes clone it), ❌ nor a `{:?}` of `zip`'s `FileOptions`.

Routing, remote-edit safety, changesets, compress, move-out, conflicts, and test coverage: `DETAILS.md`. Read it before
non-trivial work here.
