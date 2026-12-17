# Change attributes: edit permissions and attributes from Cmdr

**The quest**: a user who came from Total Commander asked to edit a file's permissions (issue
[#2055](https://github.com/getcmdr/cmdr/issues/2055)). Cmdr can show a mode but can't change one. We're building TC's
"Change attributes" dialog: POSIX modes on local disks, SFTP, and NFS; macOS Locked and Hidden; DOS attributes on
Windows and SMB direct; multi-selection with tri-state boxes and per-file deltas; recursion into folders; run as a
managed, journaled, undoable operation; and an MCP tool that opens the dialog for a person to confirm.

**Status**: planned 2026-12-17, nothing built. Executed by sequential agents in the `file-permissions` worktree, one
milestone each (one commit or a few). Read the whole plan before starting your milestone; do ONLY your milestone.

## Loud rules (every milestone)

- ❗ **Read the `CLAUDE.md` of every dir you touch, and its `DETAILS.md` before non-trivial work there.** This plan
  names files and symbols as of 2026-12-17; the code wins where they disagree. Adapt to the code, keep the intent, and
  say in your report what you changed and why.
- ❗ **Data safety first.** This op changes metadata on user files, recursively, possibly on thousands of them. Every
  write goes through the volume, never follows a symlink, never crosses a mount, and every changed item is journaled
  with its before and after state so the undo can put it back. A per-item refusal is a counted skip, never a failed
  operation, never a guess.
- ❌ **Never classify by message.** Skips map from `VolumeError` variants and errnos (`raw_os_error`), ❌ never from
  text (`error-string-match`, `cmdr/no-error-string-match`).
- ❌ **No user-facing prose in crates.** Crates return typed reasons and structured params; the frontend words them.
- ❌ **Never translate.** English strings plus `@key` descriptions in `apps/desktop/src/lib/intl/messages/en/*.json`; a
  translator agent runs later.
- ❌ **No milestone tags in code, comments, test names, `reason` strings, or `C+D.md` text.** "M3" lives only in this
  file. Before reporting: `rg -n '\b(M[0-9][a-z]?|Milestone\s*[0-9]|Phase\s*[0-9])\b' <touched paths>`.
- **TDD**: write the failing test first and see it fail for the right reason. `InMemoryVolume` is the oracle; the
  conformance suite holds every backend to the same contract.
- **Checks per milestone**: before each commit `pnpm check --fast && pnpm check svelte-tests-related`; if Rust changed,
  `pnpm check clippy` (plus `pnpm check clippy-windows` when you touch `cfg(windows)` code or anything Windows compiles)
  and the Rust tests you touched (`cd apps/desktop/src-tauri && cargo nextest run <name>`; crates the same way by test
  name). ❌ Never a full local `pnpm check`. Never tail or truncate a checker's output.
- **Foreground only**: long commands run as `cmd > log 2>&1; echo "EXIT=$?" >> log` with Bash `timeout` 600000. A
  background command never wakes you. Stop your own background shells before reporting.
- **Docs move with code**: update the nearest `C+D.md` in the same commit (`AGENTS.md` § Docs). Keep `C.md` lean, put
  depth in `D.md`.
- **Allowlists shrink-wrap**: never hand-edit a number. A public-surface ceiling bump (`index-crate-isolation`) needs a
  `reason` naming the caller; `file-length` / `claude-md-length` is your call (split, or bump with a reason).
- **Commits**: conventional, impact-first title, verbose bullet body, no wraps, no AI attribution, ref `#2055`.
- **Report** in ≤350 words: what landed, deviations from this plan and why, open questions, checks run.

## What exists today (fresh look, 2026-12-17)

- **The metadata vocabulary** already speaks most of this, for copies: `crates/cmdr-fs/src/metadata/` holds `UserFlags`
  (`HIDDEN`, `LOCKED`, `APPEND_ONLY`, `NO_DUMP`; `flags.rs`), `MetadataClasses` (`MODE`, `FLAGS`, …), `MetadataCaps`
  (per-backend claims), `CarriedMetadata`, and per-OS setters: `platform/unix.rs::write_mode_at`
  (`std::fs::set_permissions`, which FOLLOWS links), `platform/macos.rs::add_flags` / `write_raw` (`lchflags`, never
  follows), `platform/windows.rs` (`SetFileAttributesW`) with the pure `platform/windows_attributes.rs` (read-only on a
  FILE is Locked; a folder's read-only bit is Explorer's customization marker, never a lock; `NORMAL` for an empty
  word).
- **`FileEntry`** (`crates/cmdr-fs/src/entry.rs`) carries `permissions: u32` (`0` = no permission concept), `owner`,
  `group`, and `is_hidden` (local POSIX folds in `UF_HIDDEN`). No flags or DOS attributes.
- **`Volume`** (`crates/cmdr-fs/src/volume/mod.rs`): `apply_metadata` (copy landing; mode, flags, dates),
  `metadata_caps`, `supported_dates(path)` (the async per-path precedent: the local root volume spans filesystems),
  `notify_mutation`, `clear_blockers`, the xattr trio, and `capabilities()`, a PURE FOLD of predicates
  (`capabilities.rs`; `can_store_xattrs` is the newest field).
- **Backends**: local `crates/cmdr-local/src/platform/local_posix.rs` + `local_windows.rs` (fs type via
  `filesystem_kind.rs::probe_mount_for_path`, classified by `cmdr_fs::filesystem_kind::FilesystemKind`); SFTP
  `crates/cmdr-sftp/src/volume/mutation.rs` (`set_metadata` = `SETSTAT`, see `set_modified_impl`) and `writes.rs`; NFS
  `crates/cmdr-nfs/src/volume/copy.rs::set_attrs` (`SETATTR` on a handle from a fresh lookup, `handle_for_metadata`);
  SMB `crates/cmdr-smb/src/volume/attributes.rs` (`attributes_impl` = one stat, `clear_blockers_impl`, and
  `mutation.rs::set_basic_info_impl`, which REPLACES the settable attribute word).
- **The Tag feature is the precedent for a metadata-only mutation with undo**: `OpKind::Tag`
  (`crates/cmdr-operation-log/src/types.rs`), migration v5 `tags_before`/`tags_after` (`store/migrations.rs`),
  `JournalItem.tags`, `capture.rs` (opens rollbackable), `rollback/action_table.rs` (`RestoreTags`),
  `rollback/tags.rs::restore_tags` (exact-bytes verify, `Drift` / `AlreadyGone` / `Vanished` skips),
  `rollback.rs::inverse_kind` (Tag→Tag), `rollback/proofs.rs` (Kani), `interrupted.rs`, `tree.rs`; the executor arm
  `InverseAct::WriteXattr` in `crates/cmdr-operations/src/rollback.rs`; planner tests
  `crates/cmdr-operations/src/rollback/planner_tests/tag_tests.rs`; the app driver
  `apps/desktop/src-tauri/src/file_system/tags_journal.rs`; frontend `op-kind.ts`, `reversal-wording.ts`,
  `operation-log-labels.ts`, `operation-tree-labels.ts`, `queue/operation-icon.ts`. ❗ Unlike tags, which are an instant
  app-level write, this op is a managed engine op (recursion, progress, cancel).
- **The managed-op precedent**: the volume delete, `crates/cmdr-operations/src/delete/volume_start.rs`
  (`start_volume_delete`: lane, descriptor, deferred async start, journal open, terminal event, settle) with
  `volume_scan.rs` / `volume_walker.rs` (links are leaves, mount is a wall, files first then folders deepest-first).
  `WriteOperationType` and `WriteOperationPhase` in `crates/cmdr-operations/src/types.rs`; `RollbackSupport` there too;
  `WriteCompleteEvent` in `types/events.rs` (typed optional summaries like `locked_kept`, `already_gone`). The crate's
  public surface is CAPPED (`DETAILS.md` § "The public surface is capped").
- **UI precedents**: `ModalDialog` + `SOFT_DIALOG_REGISTRY` (`apps/desktop/src/lib/ui/dialog-registry.ts`), the dialog
  gallery, `Checkbox` with `indeterminate`, `TextInput`, `RadioGroup` / `ToggleGroup`, `TransferProgressDialog` for
  progress, the Multi-Rename dialog (`apps/desktop/src/lib/multi-rename/`, ⌃M) as a TC-shaped dialog with a command.
  Commands: `apps/desktop/src/lib/commands/CLAUDE.md` § the four places (registry, handler,
  `crates/cmdr-menu/src/ids.rs` plus `bar.rs`, `shortcuts/menu-commands.ts`). Context menu rows:
  `crates/cmdr-menu/src/context/file.rs` (`PaneFacts` gates, like `can_tag`). MCP:
  `apps/desktop/src-tauri/src/tools/table.rs` (`delete` is `Access::Initiate`: opens the dialog for a person) and
  `tools/DETAILS.md` § "Adding a tool".
- **The newest managed op type is the checklist**: Synchronize (`19bca6d24e`, `git show --stat 19bca6d24e`) added
  `WriteOperationType::Sync` and touched every place a new op type must answer, FE and BE. Read its file list before
  milestones 2, 3, and 5b; most of those places are a `Record`/`match` the compiler flags, but several are ICU `select`s
  and `Set`s that fall through SILENTLY (§ Milestone 5b, "Silent fall-throughs").

## Decisions made in planning

- **Names follow the UI**: "Change attributes" ⇒ `attributes` internally. Capability `can_change_attributes` (the issue
  said `can_change_permissions`), predicate `Volume::supports_attribute_changes`, `OpKind::Attributes` (token
  `attributes`), `WriteOperationType::Attributes` (wire `attributes`), command id `file.changeAttributes`, MCP tool
  `change_attributes`.
- **Owner and group are read-only.** Changing the group to one of your own is OUT for v1: no backend-neutral way to list
  "my groups" (SFTP has none), and it doubles the dialog's state. File a follow-up issue (`enhancement`, refs #2055 and
  #107) in milestone 6.
- **The model is per PATH, the capability per BACKEND.** `supports_attribute_changes()` is a pure predicate folded into
  `capabilities()` (the UI greys the command); `attribute_model_at(path)` is async, like `supported_dates`, because the
  local root spans filesystems (an exFAT stick, an smbfs mount).
- **Top-level selected items always change.** "Also change what's inside" applies the change to descendants, targeting
  files, folders, or both. Smart execute (`chmod X`) applies only when SETTING an x bit: folders always get it, files
  only if they already have any x bit. Clearing x applies everywhere.
- **Links are skipped, never followed**, top-level or inside, counted as `Link`. A mount point inside a folder is a
  wall: not entered, counted as `OtherDrive`.
- **Scan first, then write in ACCESS order.** A Scanning phase lists the tree (honest totals, cancellable). The writes
  then order each folder by what its change does to the process's own access: a folder whose target REVOKES the owner's
  `r`/`x` is written after its contents (post-order), so it never strands them; a folder whose target GRANTS `r`/`x` it
  lacks (the classic "fix a 700/000 tree" case) is written BEFORE its contents and only then listed, its contents
  joining the totals (`raised_totals`). A fixed post-order can't do the second case: the scan can't list a 000 folder. A
  folder that still can't be listed after its own write counts its contents as `Unreadable`.
- **Undo is the forward order reversed, and nothing else.** The rollback streams an op's rows `seq DESC`
  (`cmdr-operation-log/src/rollback.rs`), so if the forward walk journals each item in the order it WROTE it, the
  reverse is automatically access-safe both ways (a revoked folder gets its access back before its contents are
  restored; a granted one loses it after). ❗ This holds only if `seq` is write order: journal each item right after its
  write, ❌ never batch rows and sort them.
- **Each write lands an EXACT target state**, computed per item from (current state, delta). The backend returns the
  state that RESULTED (a re-read; the kernel may drop setgid on a non-member group), which is what the journal records
  (the journal records what survives). Result ≠ target ⇒ counted `NotFullyApplied`.
- **Undo is exact, like tags.** Verify the file still reads the journaled `after` (every class the model covers); equal
  to `before` ⇒ already reversed; anything else ⇒ `Drift`, untouched. Cancel stops and keeps what changed; undo comes
  from the operation log / done toast. New `RollbackSupport::AttributeChange` (no in-flight rollback).
- **DOS read-only is offered on files only.** A folder's read-only bit is Explorer's customization marker
  (`windows_attributes.rs`). Folders show the box disabled with a reason.
- **Unavailable, with a typed reason**: macOS FAT/exFAT (the driver fakes modes; flags unverified, so off), smbfs OS
  mounts (`ThroughOsMount`: connect directly), NTFS on macOS (read-only driver), read-only volumes (the mount's
  read-only flag, whatever its fs type: a mounted DMG, the sealed system volume), unknown filesystem types, and WebDAV,
  S3, MTP, ADB, archives, git, restic (backend says no). Linux local: POSIX only (`chattr` needs root).
- **ACLs are noted, not edited**: `read_attributes` reports `has_acl` (local macOS; others `false`), and the dialog says
  "Some of these have an access list Cmdr doesn't change."
- **MCP**: `change_attributes` is `Access::Initiate`, `Load::Deferred`: it opens the dialog prefilled with the requested
  change; a person confirms. `operations_rollback` undoes it like any journaled op.
- **Shortcut** (proposal; David may override): macOS `⌃A` (TC-letter pattern like `⌃M`), Windows and Linux `Alt+Shift+A`
  (Ctrl+Alt is AltGr on many layouts; Ctrl+Shift+A is Deselect all). Checked free on 2026-12-17: neither is in
  `apps/desktop/src/lib/commands/__snapshots__/default-keymap.{macos,windows,linux}.txt`, `page_owned_keys.tsv` (only
  off-Mac `Ctrl+A`, the queue window's), or `settings/sections/system-reserved-keys.ts`; `Alt+Shift+<key>` has precedent
  (`Alt+Shift+P` compress on Linux, `Alt+Shift+F5` sync). Re-check at milestone 5b (the keymap moves). ⌃A is Cocoa's
  line-start in text fields, so it must stay in the file-list scope (as ⌃M does), never a dialog scope.

## Milestone 1: the vocabulary, the local backend, and the oracle

**Scope**: `crates/cmdr-fs` (new `metadata/attributes.rs` or `volume/attributes.rs`; executor's call, near
`metadata/flags.rs`), the `Volume` trait, `capabilities.rs`, `InMemoryVolume`, a conformance module, and
`crates/cmdr-local` (POSIX and Windows). No engine, no journal, no UI.

**Intentions**:

- Types (`specta::Type` + serde camelCase where they cross IPC; `#![deny(missing_docs)]` holds):
  - `DosAttributes`: a small typed bit set (`READ_ONLY`, `HIDDEN`, `SYSTEM`, `ARCHIVE`), like `UserFlags`, no raw word
    outside its file.
  - `AttributeModel { mode: bool, flags: UserFlags /* settable here */, dos: DosAttributes /* settable here */ }`, and
    `AttributeModelAnswer = Available(AttributeModel) | Unavailable(AttributesUnavailable)` with typed reasons
    (`NoPermissionsOnThisFilesystem`, `ThroughOsMount`, `ReadOnlyVolume`, `UnknownFilesystem`, `NotSupportedHere`).
  - `AttributeState { mode: Option<u32> /* 0o7777 bits */, flags: UserFlags, dos: DosAttributes, kind: EntryKind-ish (file/dir/link), has_acl: bool, system_locked: bool, identity: Option<(dev, ino)> }`.
    `system_locked` is `schg`/`sappnd` (only root clears them; read-only info, never written); `identity` lets the
    engine check the item it writes is the one it scanned (`None` where a backend has no inode).
  - `AttributeChange`: per-bit tri-state deltas for mode (12 bits), flags, and DOS, plus `smart_execute: bool`. Make an
    overlapping set+clear UNREPRESENTABLE (per-bit `Keep | On | Off`, or masks behind a constructor that can't overlap).
    Pure `fn target(&self, current: &AttributeState) -> AttributeState` (applies smart X; DOS read-only never applies to
    a folder) and `is_noop_for`.
- Trait methods (defaults: `false`, `Unavailable(NotSupportedHere)`, `Err(NotSupported)`):
  `supports_attribute_changes()`, `attribute_model_at(path)`, `read_attributes(path)` (lstat semantics, never follows),
  `write_attributes(path, target) -> Result<AttributeState, AttributeWriteError>` (lands the exact target for the
  classes the model covers, returns the re-read result). A write is several syscalls (unlock, chmod, relock), so a
  refusal midway must not leave an unjournaled change: on a later step's refusal the backend puts back what its earlier
  steps changed (re-lock), and if that too is refused, `AttributeWriteError` carries `resulted: Some(state)` (re-read)
  so the engine journals it like any change; `resulted: None` means the item is exactly as it was. The cause stays a
  typed `VolumeError`. Fold `can_change_attributes` into `capabilities()`; ❌ never override it. Consider a batched
  `read_attributes_many(paths)` only if the dialog's read needs it on remote (milestone 4 decides).
- `InMemoryVolume`: keeps mode in `metadata.permissions`, flags in `extra.flags`, adds DOS; models a configurable
  refusal per path (like its other LIES) so the engine's skip paths are testable.
- `volume::conformance::attributes`: round trip, delta keeps unrelated bits, never follows a link, a missing path is
  `NotFound`, the result read back equals what was written. Every implementing backend runs it.
- Local POSIX: model from the fs type of `path` through a PURE classifier (`raw fs type + OS → AttributeModelAnswer`,
  unit-tested per type: apfs, hfs, ext*, btrfs, xfs, zfs, nfs, tmpfs ⇒ POSIX; macOS adds `LOCKED | HIDDEN` on apfs/hfs;
  msdos/exfat ⇒ `NoPermissionsOnThisFilesystem`; smbfs ⇒ `ThroughOsMount`; macOS ntfs ⇒ `ReadOnlyVolume`; unknown ⇒
  `UnknownFilesystem`; any fs mounted read-only ⇒ `ReadOnlyVolume`, so the classifier takes the mount's read-only flag
  too). The classifier takes the RAW type string, ❌ not `FilesystemKind`: that enum folds tmpfs, nfs, overlay, and f2fs
  into `Other`. Add Docker's `overlay` (POSIX) to the table, or the Linux E2E container greys the command. Write mode
  WITHOUT following links:
  - macOS: `fchmodat(AT_FDCWD, path, mode, AT_SYMLINK_NOFOLLOW)` (`libc` has both for Apple targets).
  - Linux: ❌ not `fchmodat(…, AT_SYMLINK_NOFOLLOW)`. Our floor is glibc 2.31
    (`docs/notes/system-requirements-and-es2025.md`), and before 2.32 glibc answers `ENOTSUP` for EVERY path with that
    flag, so every item on Ubuntu 20.04 / Debian 11 would skip. Do what glibc ≥ 2.32 does inside, ourselves:
    `open(path, O_PATH | O_NOFOLLOW | O_CLOEXEC)`, `fstat` the fd (a link ⇒ refuse; its `(dev, ino)` is the identity, so
    the check and the write hit the same inode), then `chmod("/proc/self/fd/<n>", mode)`. No `/proc` (a bare container)
    ⇒ `NotSupportedHere`, ❌ never a fallback to `chmod(path)`.

  Flags via the existing `lchflags` path: add a sibling of `add_flags` that READ-MODIFY-WRITES only the managed bits
  (`raw & !managed | target`), keeping every other `st_flags` bit. The setters in `metadata/platform/` are `pub(crate)`;
  whatever `cmdr-local` calls becomes a documented `pub` host primitive (`cmdr_host` / `cfg(unix)` gated).

- Keep each write's step ORDER (unlock, chmod, relock; the put-back on refusal) in a pure function over a small syscall
  seam (`any(test, feature = "testing")` fake), so the refusal cells run without root. A real local refusal needs a file
  someone else owns or `schg`, and a test can make neither as a normal user; the Linux Docker test lane runs as root,
  where nothing refuses at all. ❌ Never point a test at a system file (`/etc/hosts`): as root, the chmod lands.
- Local Windows: model `dos` = all four on NTFS/ReFS/FAT/exFAT, `mode: false`. Read with `GetFileAttributesW`, write the
  whole settable word with `SetFileAttributesW` (extend `windows_attributes.rs`'s pure arithmetic and reuse
  `windows.rs::set_attributes`, which takes the verbatim spelling; `NORMAL` for empty), read-modify-write so `TEMPORARY`
  / `OFFLINE` / `NOT_CONTENT_INDEXED` survive. Never on a link (reparse point, junctions included): `kind` says link ⇒
  refuse.

**Landmines**:

- ❗ `std::fs::set_permissions` FOLLOWS symlinks. A chmod through a link changes its target, possibly outside the
  selection. Never call it on a path that may be a link.
- ❗ `uchg` (Locked) makes `chmod` fail with `EPERM`. Order inside one write: clearing Locked goes FIRST, then mode;
  setting Locked goes LAST. Same for `uappnd`. A write that must chmod a Locked file the change DOESN'T unlock clears
  `uchg`, chmods, and relocks; a refused chmod relocks before returning (the `AttributeWriteError` contract above).
- ❗ **A flags write that sends only `UserFlags::to_bsd()` destroys data.** `st_flags` also holds `UF_COMPRESSED`
  (decmpfs: clearing it on a transparently compressed file leaves it reading as empty), `UF_TRACKED`, `UF_DATAVAULT`,
  and the `SF_*` bits (`SF_RESTRICTED`, `SF_FIRMLINK`, …). Read-modify-write the managed bits only, and pin it with a
  macOS test on a `ditto --hfsCompression` file: its bytes read back identical after a Hidden toggle.
- ❗ `EPERM` is ambiguous: not the owner, OR `uchg`/`schg`/`uappnd`. Classify the skip from the item's READ state (wears
  a lock the change didn't clear, or `system_locked` ⇒ `Locked`; else `NotOwner`), ❌ never from the errno alone.
- Windows: `SetFileAttributesW` may honor `PINNED` (`0x80000`) / `UNPINNED` (`0x100000`), OneDrive's "always keep on
  this device"; `windows_attributes.rs::SETTABLE` masks them OUT today (fine for a copy's fresh file, wrong here), so a
  word sent without them could unpin a file and let OneDrive dehydrate it. CI's `windows-latest` has no OneDrive, so
  nothing can verify the call there: keep whatever pin bits the item already wears in the word sent (sending the same
  pin state can't change it), pin that with a pure-arithmetic test, and record the claim as unverified in the crate's
  `DETAILS.md` plus a hand check in `docs/notes/windows-port/` for the port.
- `UF_HIDDEN` and a leading dot are different things: unchecking Hidden on `.foo` leaves it hidden by name. The model
  reports only the flag.
- Linux reports no `st_flags`; `UserFlags` there is always empty, and the model must offer none.
- `cmdr-fs` builds for `wasm32`: host code is `cmdr_host` / `cfg(unix)`, ❌ never `not(target_family = "wasm")`.
- ❌ Never gate behavior on `cfg(test)`; use `any(test, feature = "testing")`.
- `pnpm bindings:regen` once the types cross IPC (they will in milestone 5; regen now only if a `specta` type changed a
  published struct, like `VolumeCapabilities`).

**Test plan**: unit tests for `AttributeChange::target` (tri-state keeps unrelated bits; `644` and `600` files keep
their difference under `g-r`; smart X on file without x, file with x, folder; DOS read-only skipped on folders); the fs
classifier table (incl. `overlay`, `tmpfs`, `nfs`, and a read-only flag on apfs); the write-order seam with a fake that
refuses step N (a refused chmod leaves a Locked file still Locked; a refused relock returns `resulted: Some`);
conformance: the new `crates/cmdr-fs/src/volume/conformance/attributes.rs` exports `assert_attributes_*` fns (the
`xattrs.rs` shape: each takes a seeded fixture), called from `in_memory_test.rs` and
`crates/cmdr-local/src/local_conformance_test.rs` (a `TestDir`, ❌ never a bare tempdir: mode round trip, link not
followed, Locked file chmod succeeds through the ordering, `NotFound`); macOS-only flags cells in `local_flags_test.rs`
(the compressed-file bytes cell asserts `UF_COMPRESSED` is set BEFORE the toggle, or it proves nothing; "unmanaged
`st_flags` bits survive"); a Windows cell for the attribute word (pure arithmetic runs on every OS; the native cell runs
only in CI's Windows `tests` job, so locally it's compiled by `clippy-windows` alone, and a red one blocks the land).
Capabilities test (`capabilities_test.rs`) covers the new field.

**Checks**: `--fast`, `clippy`, `clippy-windows`, `pnpm check desktop-rust-demo-wasm` (`cmdr-fs` builds for wasm32),
`pnpm check desktop-rust-clippy-linux desktop-rust-tests-linux` (Docker, from the Mac: the only local run of the
`O_PATH` path; slow, so once before the commit), the touched crates' tests by name
(`cargo nextest run -p cmdr-fs -p cmdr-local <name>`), `pnpm check bindings-fresh` if `VolumeCapabilities` changed
(regen first).

**DONE**: every type and trait method above exists, documented; local POSIX and Windows implement them; InMemory and
conformance pin the contract; `crates/cmdr-fs/DETAILS.md` gains § "Changing attributes" (model per path, why exact
writes, the ordering rule, links); `crates/cmdr-local` docs updated. One commit.

## Milestone 2: the journal kind and its undo

**Scope**: `crates/cmdr-operation-log` (types, migration, writer/store, capture, rollback planner, Kani proofs,
interrupted, tree) and `crates/cmdr-operations/src/rollback.rs` (executor arm, `write_op_type`), plus
`WriteOperationType::Attributes` and its exhaustive-match fallout (`journal.rs`, `scan_bridge.rs`, `local_start.rs`, app
`operations_host/analytics.rs`, `quit/mod.rs`, `tools/actions/async_tools.rs`, `about/history.rs`; the answers are in §
Intentions), plus `WriteOperationPhase::ChangingAttributes` (added here rather than in milestone 3, so the bindings and
the hand-kept FE `WriteOperationPhase` union move once), and the frontend mirrors (`write-operation-types.ts`,
`op-kind.ts`, `reversal-wording.ts` new variant "undoAttributes": "each item's prior attributes come back, nothing
moves", `operation-log-labels.ts`, `operation-tree-labels.ts`, `queue/operation-icon.ts`, English strings only). Mirror
`OpKind::Tag` everywhere it appears (`rg -n 'OpKind::Tag\b'`).

**Intentions**:

- `OpKind::Attributes => "attributes"`; append it to `tokens_round_trip_and_are_unique`.
- Migration v7 (append; ❌ never edit v1–v6): `operation_items.attrs_before TEXT`, `attrs_after TEXT`, both set or both
  NULL, only on an `attributes` op's rows. The encoding is owned in ONE place in this crate: a stable,
  `sqlite3`-readable JSON with explicit field names (`{"mode":493,"flags":["locked"],"dos":["readOnly"]}`), decoded
  STRICTLY. An undecodable row is a skip (`Failed`), ❌ never a guess.
- `JournalItem.attributes: Option<AttributesChange { before, after }>` (an `AttributeState` subset: mode, flags, dos).
- `capture.rs`: `Attributes` opens rollbackable (with `Tag`). `action_table.rs`: `RestoreAttributes`.
  `inverse_kind(Attributes) = Attributes`. `rollback/attributes.rs::restore_attributes`: read via `read_attributes`,
  compare EXACTLY to `after` (the classes recorded), equal to `before` ⇒ `AlreadyGone` (counted reversed, as tags do),
  `NotFound` ⇒ `vanished_item`, else `Drift`; then `InverseAct::WriteAttributes { volume_id, volume, path, target }`.
- Executor arm in `crates/cmdr-operations/src/rollback.rs`: `volume.write_attributes(path, &before)`, then
  `notify_mutation(Modified)` on the parent so panes refresh (skip it where the backend's write already notifies, like
  SMB's `set_basic_info_impl`). The reversal journals what RESULTED, like the forward op, so a redo verifies against the
  truth.
- Kani: extend `proofs.rs` like `RestoreTags` (an attributes write is undone only by `RestoreAttributes`; a restore
  leaves an op that can be undone again). Each new proof gets a record in `rollback/proofs.mutants.json`
  (`"property": "kani:cmdr-operation-log/<module path>::<fn>"`, a `find`/`replace` aimed at the guarded code, ❌ never
  at the proof; `scripts/check/checks/DETAILS.md` § "Property mutants"). Prove the record by hand: apply it, run
  `cargo kani -p cmdr-operation-log --lib --harness <path> --exact` (after `pnpm check kani` installed the pinned Kani),
  see it red, revert. `pnpm check mutant-records` (in `--fast`) only checks the record still applies.
- `RollbackSupport::AttributeChange` (cancel stops and keeps; history undoes), worded on the FE like `Synchronize`.
- The exhaustive arms, each a decision, not a compile fix:
  - `rollback.rs::write_op_type` ends in `_ => WriteOperationType::Delete`. Add an explicit
    `OpKind::Attributes => WriteOperationType::Attributes` arm, or an attributes undo shows in the queue,
    `cmdr://state`, and the quit prompt as a DELETE. Pin it with a unit test.
  - `quit/mod.rs::blocks_quit`: `true`. It moves no bytes, but quitting mid-walk leaves a half-changed tree; the
    function's own rule is "worth interrupting a quit for", and a tag reversal's `false` reasoning (one tiny write per
    file, fast) doesn't hold for a minutes-long recursive walk.
  - `scan_bridge.rs::MissingSource::of`: `Fails` (the op needs its sources).
  - `operations_host/analytics.rs::completion_category`: a new `CompletionCategory` with its own literal event name
    (`attributes_changed`), counts only; the `analytics-event-catalog` check reads the literal.
  - `async_tools.rs::operation_type_token`: `"attributes"`, the token `cmdr://state` and `await operation_complete`
    show.

**Landmines**:

- ❗ The DB is DURABLE: migrations only append. Test the v6→v7 upgrade on a v6 file.
- ❗ Classification tokens map ONLY in `types.rs`.
- ❗ `verify_snapshot` / `SkipReason` / `SkipTally` are shared: reuse, ❌ don't fork.
- ❗ A folder's row is `EntryType::Dir`, and item order is data-safety-critical (a folder restored to 000 before its
  contents strands them). The reversal already streams rows `seq DESC` (`rollback.rs` module doc); that is exactly right
  for this kind as long as the forward op journals in write order (§ "Decisions": "Undo is the forward order reversed").
  ❌ Don't add a kind-specific sort. (`rollback/order.rs` orders OPERATIONS in a multi-op undo, not items.) Pin both
  directions with planner tests.
- ❗ A migration is forever once it ships. Land this milestone only together with milestone 3 (which proves the encoding
  against a real walk), never alone, so a release can't freeze a column shape the engine then wants changed.
- `WriteOperationType` additions ripple into exhaustive matches across the app and the FE union; let the compiler find
  them, then grep the TS side (`'tag'` sites).

**Test plan**: `planner_tests/attributes_tests.rs` mirroring `tag_tests.rs` (restore exact, drift kept, already back
counted reversed, row without values never acted on, vanished, a revoked-access folder (755→000, journaled after its
children) restores itself BEFORE its children, a granted-access folder (000→755, journaled before) restores after them,
a Locked file's undo unlocks, chmods, and relocks); `write_op_type(Attributes)` is `Attributes`; `blocks_quit` holds a
running attributes op; migration test; capture rule test; token round trip; FE `reversal-wording.test.ts` and label
tests updated.

**Checks**: `--fast`, `svelte-tests-related`, `clippy`, `pnpm check kani` (~4 min), `pnpm check event-catalog` (the new
analytics literal), the crates' tests by name (`cargo nextest run -p cmdr-operation-log -p cmdr-operations <name>`),
`pnpm bindings:regen` + `pnpm check bindings-fresh`. A variant with no producer yet (`ChangingAttributes`,
`WriteOperationType::Attributes`) is fine: `pub` items in a lib crate raise no `dead_code`, and the FE unions are types,
not exports knip counts.

**DONE**: an `attributes` op seeded into a test log rolls back exactly and fails safe; `cmdr-operation-log/DETAILS.md`
gains § "An attributes change restores the exact prior state" (next to the tag one). One or two commits.

## Milestone 3: the recursive operation in the engine

**Scope**: `crates/cmdr-operations` (new `attributes/` module: `start.rs`, `scan.rs` or reuse, `walker.rs`, tests,
`CLAUDE.md` + `DETAILS.md`). No dialog, and ❗ no `#[tauri::command]` or IPC wrapper yet: `desktop-ipc-unused` (in
`--fast`) fails on a `commands.*` entry in `bindings.ts` or a `tauri-commands/` wrapper with no production caller, and
an app-host `pub(crate)` start fn with no caller is a `dead_code` error under clippy. The app command, its wrapper, and
its first caller land together in 5b.

**Intentions**:

- `Operations::start_change_attributes(events, volume_id, sources: Vec<AppPathBuf>, config: AttributesConfig, initiator) -> WriteOperationStartResult`,
  modeled on `start_volume_delete`: lane = `volume.lane_key()`, descriptor with `RollbackSupport::AttributeChange`,
  deferred async start, journal open with `OpKind::Attributes`, terminal event, `on_settled`.
  `AttributesConfig { change: AttributeChange, inside: Option<Inside { files: bool, folders: bool }>, progress_interval_ms }`.
  Argue each new public item against the cap in `DETAILS.md` § "The public surface is capped" and bump the ceiling with
  a `reason`.
- Phases: `Scanning` (list the tree through the volume, descend only `EntryKind::Directory`, ask the mount boundary,
  cancellable and pausable via `ScanPause` / `stop_or_park_*`, under the scan watchdog), then
  `WriteOperationPhase::ChangingAttributes` (milestone 2 added it) in access order (§ "Decisions": revoking folders
  after their contents, granting folders before, then listed). Reuse the volume delete scan's machinery where it fits
  rather than a new walk (`cmdr_fs` `ScanSource` / `scan_walk`, `delete/volume_scan.rs`); ❌ never a hand-rolled walk.
  ❗ What to carry over from `scan_volume_recursive`, and what NOT to: descend by `EntryKind::of(&child)`, ❌ never
  `is_directory` (true for a link to a folder); where `backend_kind().listings_mark_links()` is false (Samba lists a
  link as a folder, #613) ask `entry_kind` before descending; a listing row with a `..` name stops the op
  (`listed_path`). But the delete REFUSES the whole op at a mount (`refuse_a_volume_mount_point`); here a mount is a
  per-folder skip (`OtherDrive`), so call `is_mount_boundary` and skip, ❌ don't reuse the refusal.
- Per item: `read_attributes` → identity matches the scan's (where both have one; else skip as `Vanished`: the name now
  holds a different item) and it's not a link → `change.target(current)` → no-op ⇒ count done, no row →
  `write_attributes` → journal a `RollbackUnit` row with `before` = current and `after` = the RETURNED state, right
  away, in write order (the undo order depends on `seq`; ❌ never collect rows and journal at the end like
  `tags_journal.rs` does) → `notify_mutation(Modified)`. Result ≠ target ⇒ journal what resulted AND count
  `NotFullyApplied`. `Err` with `resulted: Some` ⇒ journal that too, then count the skip.
- The read→write window is a TOCTOU the plan accepts (a concurrent chmod in that window is overwritten); the identity
  check and NOFOLLOW calls close the dangerous part (a swapped-in link). Record it in `DETAILS.md`.
- Skips, typed and counted (`AttributeSkips` tally on `WriteCompleteEvent`, a new optional field): `NotOwner`
  (`PermissionDenied` with `EPERM` / a backend's equivalent, on an item wearing no lock), `NoAccess` (`EACCES`),
  `Locked` (`EPERM` on an item whose read state wears a lock the change didn't clear, or `system_locked`),
  `ReadOnlyVolume` (`ReadOnly`), `Link`, `OtherDrive`, `Unreadable` (a folder the scan couldn't list: its contents),
  `Vanished`, `NotFullyApplied`, `Unavailable` (a subtree on a filesystem whose model says no). The FE words "You don't
  own 3 of these" from the counts. A whole-op failure is only for a volume that left.
- Progress: items done / total from the scan, `raised_totals` if the walk finds more; bytes are zero, both done and
  total (the FE hides the byte row on `bytesTotal == 0`, and `eta.rs` falls back to the files axis). Emit through
  `state.enrich_progress` like every other `write-progress` site so rates and ETA come for free. `files_*` counts ITEMS
  (folders included), so the FE's `progressCountKind` says "items" for this kind (milestone 5b).
- A start refuses up front, typed, when the model at the top-level path is `Unavailable` (the dialog never offers it,
  but an MCP call or a race can).
- Analytics: emit the event milestone 2's `completion_category` arm names (no file names, counts only: items changed,
  skip tally by reason, recursive or not, backend kind).

**Landmines**:

- ❗ The scan must not follow links and must stop at mount points (`delete/CLAUDE.md`: "A symlink is a LEAF", "A mount
  is a wall"), or a recursive chmod reaches outside the selection.
- A recursive change on `/` or the home folder is a big footgun, but unlike a delete it's reversible, so the engine
  doesn't refuse it (delete's `home_folder.rs` wall stays delete's); the dialog warns instead (milestone 5). Record this
  decision in `DETAILS.md`.
- ❗ Every mutation journals through its `OpScope` with the REAL volume id; journal rows are readable at
  `write-settled`, not at the terminal event.
- `spawn_managed`, not `run_instant`: this op can run for minutes and must queue behind a big copy on the same lane.
- Pause parks where the loop checks cancel; cancel beats Pause.
- A huge tree: the scanned list is in memory (as the volume delete's is). Note the bound in `DETAILS.md`.
- A hard link's other names, inside or outside the selection, change with it (one inode); dedupe by identity
  (`seen_inodes`, like the delete) so it's written and journaled once.
- SMB: `or_through_link` follows a DFS link to another share or host; inside a folder, a DFS link is a wall
  (`OtherDrive`), like a mount.

**Test plan**: on `TestOperations` + `InMemoryVolume`: a flat selection, a tree with files-only / folders-only / both,
smart X, a link inside (skipped, target untouched), a mount wall, a refusal per path (counted, op completes), cancel
mid-walk (journal holds exactly the changed items, undo restores them), pause/resume, a `go-rwx` on a tree written
children-first, a `u+rwx` on a 000 tree that the scan couldn't list (folder written first, then listed, its contents
changed and counted in raised totals), journal `seq` equals write order, a link-to-folder listed as a folder (a
`listings_mark_links() == false` fake) never descended, an item swapped between scan and write skipped, a mid-write
refusal with `resulted: Some` journaled, a no-op change journals nothing. One real-local integration test in a `TestDir`
(macOS: a Locked file unlocked and chmodded in one change; as the owner, so it runs unprivileged). Golden/trace tests if
the crate's conventions want one for a new op.

**Checks**: `--fast`, `clippy`, `clippy-windows`, the crate's tests by name
(`cargo nextest run -p cmdr-operations attributes`), `pnpm check index-crate-isolation` (the surface cap),
`bindings:regen` + `bindings-fresh` if a `specta` type changed (`AttributeSkips` on `WriteCompleteEvent`).

**DONE**: `Operations::start_change_attributes` changes a tree's attributes with progress, cancel, skip tally, and an
undoable journal entry, proven by the crate's tests (an attributes op journaled, then rolled back through milestone 2's
planner). `crates/cmdr-operations/src/attributes/CLAUDE.md` + `DETAILS.md` exist and are linked from the crate's
`DETAILS.md`.

## Milestone 4: SFTP, NFS, and SMB direct

**Scope**: `crates/cmdr-sftp`, `crates/cmdr-nfs`, `crates/cmdr-smb` `Volume` impls, their conformance runs, and their
Docker cells. Each backend is its own commit; if one agent can't hold all three (Docker lanes are slow), run SFTP + NFS
and SMB as two agents in sequence.

**Intentions**:

- **SFTP**: model POSIX (`mode` only). Read with `lstat` (`symlink_metadata`), write mode with `SETSTAT` carrying ONLY
  the permissions attribute (`MetaDataBuilder` with permissions, no times), re-`lstat` for the result. A link ⇒ refuse
  before writing (SETSTAT on a link path follows it on OpenSSH). That leaves an lstat→SETSTAT race: OpenSSH's
  `lsetstat@openssh.com` would close it, but `openssh-sftp-client` 0.15.12 neither sends it nor exposes a `support_*`
  predicate for it (read in the registry source, 2026-12-17), so record the accepted race in the backend's `DETAILS.md`.
  ❌ Not `File::set_permissions` (FSETSTAT) either: opening the file follows a link and needs read access a 000 file
  lacks.
- **NFS**: model POSIX. Write through `dir_for_mutation` + a fresh LOOKUP (❌ never a cached leaf handle); refuse a link
  from the LOOKUP reply's `file_type == Symlink` (same round trip, and the handle pins the object, so no race), then
  `SETATTR` mode only; the reply's post-op attributes (`wcc_data`) are the result when present, else `GETATTR`. ❗ Don't
  reuse `copy.rs::set_attrs`: it logs and swallows the server's refusal (a copy's metadata is best effort), so
  `NFS3ERR_PERM` would never reach the skip tally. Add a typed sibling returning the `NfsError`. Pass the read's `ctime`
  as SETATTR's guard (`proto/nfs3/mod.rs::setattr` already takes `guard_ctime`): the server then refuses a write to an
  item changed since the read with `NFS3ERR_NOT_SYNC`, closing the TOCTOU on this backend; count that skip as `Vanished`
  (the item isn't the one read), from the status number. ❗ `errors.rs` folds `NfsStat3::NotSync` into
  `VolumeError::IoError` today, so the sibling must map it before that fold.
- **SMB direct**: model DOS (all four; read-only files only). Read via `attributes_impl`; write the settable word
  through `set_basic_info_impl` with attributes only (no times), re-stat for the result. `set_basic_info_impl` already
  notifies the parent listing, so the engine must not notify twice.
- Each backend's `supports_attribute_changes` = `true`; `capabilities()` folds it.

**Landmines**:

- ❗ SMB `SET_INFO` basic info treats attributes `0` as "don't change", and the server REPLACES the whole settable set.
  `smb2`'s `FileTimes::set_attributes` already masks to `SETTABLE` and sends `NORMAL` for an empty word
  (`smb2/crates/smb2/src/client/times.rs`, `wire_attributes`), so ❌ don't re-implement either; read-modify-write the
  four bits per item so `TEMPORARY` / `OFFLINE` / `NOT_CONTENT_INDEXED` survive, and pin "all four cleared → reads back
  none" with a Docker cell.
- ❗ SMB: a link is `is_link()`, ❌ never the `REPARSE_POINT` bit (`cmdr-smb/CLAUDE.md`). Samba without SMB3 POSIX
  extensions follows a server-side symlink and lists it as its target, so Cmdr can't see the link at all: the write
  lands on the target (inside the share unless `wide links` is on). Record it in `DETAILS.md` as a known limit.
- SFTP: `NotFound` / `PermissionDenied` carry the PATH, ❌ never the server's wording. OpenSSH maps `EPERM` and `EACCES`
  both to `SSH_FX_PERMISSION_DENIED`, so SFTP skips land as `NoAccess` (no errno): say so in the backend's `DETAILS.md`.
- NFS: `AUTH_SYS` uid is a setting; a chmod by a non-owner is `NFS3ERR_PERM` ⇒ `NotOwner`, from the number.
- Samba may map DOS attributes onto mode bits or xattrs depending on `map archive` / `store dos attributes`: verify on
  the fixture and record `(verified on <server>, <method>, <date>)`.

**Test plan**: the `assert_attributes_*` conformance fns on each backend's Docker fixture, beside the existing cells
(`crates/cmdr-sftp/src/volume/conformance_test.rs`, `crates/cmdr-smb/src/volume/conformance_test.rs`, and the NFS
crate's fixture cells), plus unit tests for any pure mapping (SMB word arithmetic, NFS status → skip; `fake_nfs.rs` can
answer `PERM` / `NOT_SYNC` without Docker). Cell rules:

- `#[ignore]` with a reason naming the stack's marker (`sftp-servers/start.sh`, `nfs-servers/start.sh`,
  `smb-servers/start.sh`): the lane selects `cmdr-sftp` / `cmdr-nfs` / `cmdr-smb` by package with `--run-ignored only`,
  and `desktop-fixture-lane-coverage` reads the marker.
- Mutate only a scratch folder the cell creates under a unique name. The seeded trees are shared by other cells, the
  app's suites, and other worktrees' runs (machine-wide leases), and NFS reseeds only on container start.
- NFS from macOS reaches `/insecure` only (`nfs-servers/README.md` § "Reaching /secure"). Its `NotOwner` cell has a
  ready target: `hello.txt` is uid 0 under `root_squash`, so a chmod as uid 1000 is `NFS3ERR_PERM`; assert the refusal
  AND that the mode read back is unchanged.
- SMB: assert the Samba config's DOS-attribute mapping before trusting a round trip (`store dos attributes` / `map *`;
  the fixture sets none, so it runs on Samba's defaults).

Iterate by hand: `apps/desktop/test/<stack>-servers/start.sh`, the cell with
`cargo nextest run -p <crate> --run-ignored only <name>` (the ports the cells read: each stack's README § "Ports"), then
`./stop.sh` (releases your lease only).

**Checks**: `--fast`, `clippy`, the crates' tests by name, and the gate: `pnpm check desktop-rust-integration-tests`
(brings up all five stacks and runs every fixture cell on the warm debug build), or
`pnpm check pre-land --with-fixtures` to scope it to the branch's crates.

**DONE**: SFTP, NFS, and SMB direct pass the attributes conformance against real servers; each backend's `DETAILS.md`
records what its server did, evidence-anchored.

## Milestone 5 (split in two agents: 5a the dialog, 5b its entry points and the run)

One agent can't hold the state model, the dialog, four command places, the context menu, the progress handoff, and an
E2E spec in one context. **5a** owns: the frontend `apps/desktop/src/lib/file-operations/attributes/` (dialog, pure
state model, tests, `C+D.md`), the IPC read command, `SOFT_DIALOG_REGISTRY`, the dialog gallery row and fixtures, and
the English strings. **5b** owns: the app's start command (`#[tauri::command]` + `specta` in
`apps/desktop/src-tauri/src/commands/file_system/…` beside the delete start, calling milestone 3's
`Operations::start_change_attributes`) with its `tauri-commands/` wrapper, the command and its four places, the context
menu row, the confirm → start → `TransferProgressDialog` → done/Undo flow, and the E2E spec. Each has its own commit and
report; 5b reads 5a's report. Each commit adds an IPC command only together with its production caller
(`desktop-ipc-unused`): 5a's read command with the dialog that calls it, 5b's start command with the confirm flow.

**Scope**: frontend `apps/desktop/src/lib/file-operations/attributes/` (dialog, pure state model, tests, `C+D.md`), an
IPC read command (below), the command (`file.changeAttributes`: id in `command-ids.ts`, registry in
`sources/file-list.ts`, handler in `routes/(main)/command-handlers/`, `cmdr-menu` `ids.rs` + `bar.rs` File menu after
Multi-rename, `shortcuts/menu-commands.ts`, the three `commands/__snapshots__/default-keymap.*.txt`,
`settings/sections/keyboard-shortcuts-grouping.ts`, `demo/coverage.ts` + `demo/browser-shortcuts.ts` if the demo's
coverage test asks, and a line in `docs/notes/windows-port/keymap-decisions.md` for the new off-Mac pick), the context
menu row in `crates/cmdr-menu/src/context/file.rs` gated by a new `PaneFacts::can_change_attributes`, the palette
(automatic via registry), `SOFT_DIALOG_REGISTRY` (`whileOpen: BLOCKS_OPERATIONS`, like `multi-rename`), the dialog
gallery row and fixtures (`dialog-gallery/gallery-registry.ts`), and English strings in a new
`apps/desktop/src/lib/intl/messages/en/attributes.json` (or `fileOperations.json`; `docs/guides/i18n.md` § "Add or
change a user-facing string").

- **The read command** (`get_attributes_summary`, 5a): Rust reads and AGGREGATES; the FE gets a summary, never per-item
  states. Input: the pane's volume, folder, and selection as `PaneSelection` (a ⌘A over 200,000 rows is "a range except
  these"; ❌ never expanded in the FE or over IPC). Output: the model (`Available` / `Unavailable` + reason; where the
  top-level items' models differ, the intersection, with a count of items it leaves out), per bit `on | off | mixed` for
  mode, flags, and DOS, owner / group (one value or mixed), counts of files, folders, and links, `any_has_acl`,
  `any_system_locked`, and whether any top-level item is a home folder or `/` (for the caution line). Top-level items
  only (lstat each, no recursion: the recursive part's state shows nowhere until the op runs). `async` with
  `blocking_with_timeout` (`src-tauri/CLAUDE.md`: an SFTP or NFS stat can hang), cancellable when the dialog closes, and
  the dialog shows a spinner row until it lands.
- **`PaneFacts::can_change_attributes` has five hops**, mirror `can_tag` through all of them: the FE's
  `PaneContextMenuFacts` (`file-explorer/pane/input/pane-pointer.ts`, from the volume's `canChangeAttributes` the way
  `rowCanHoldTags` comes from `pane/volume/volume-capabilities.ts`; `search/search-hit-menu.ts`'s constant facts:
  `false` for v1, the dialog reads one pane's selection), `src-tauri/src/commands/menu.rs` (two sites),
  `src-tauri/src/menu/context_menu_facts.rs`, then `cmdr-menu`.

**Intentions**:

- The dialog follows the model:
  - POSIX: a 3×3 grid (Owner / Group / Others × Read / Write / Execute) of `Checkbox`es with `indeterminate` for mixed;
    an octal `TextInput` (`755`, or `4755` with specials) and a symbolic line (`rwxr-xr-x`), all three in live sync;
    Setuid / Setgid / Sticky under a collapsed "Special" row. With mixed bits, the octal field shows a `–` in each mixed
    digit (`7–5`) and the symbolic line a `–` per mixed bit; typing a full octal sets every bit (nothing mixed after).
    Decide the exact rendering in the state model and test it.
  - macOS flags: Locked and Hidden checkboxes, tri-state.
  - DOS: Read-only, Hidden, System, Archive, tri-state. Read-only reads and applies over FILES only: disabled with a
    reason when the selection holds only folders, and with files and folders mixed it stays enabled with a note that
    folders keep theirs (the target rule in milestone 1 already skips them).
  - Owner and group shown read-only ("Owner: david · Group: staff", "Mixed" when they differ).
  - Folders in the selection: "Also change what's inside" + Files / Folders / Both, and "Execute only on folders and
    files that already have it" (smart X).
  - Unavailable: the command is greyed with the reason (palette, menu tooltip); opening anyway shows the reason.
- **Only touched boxes apply**: the state model tracks each control as `untouched | on | off`; the confirm builds an
  `AttributeChange` from touched controls only. A box clicked back to its starting mixed state is untouched again.
- **The boxes are CONTROLLED by the state model**, ❌ never `bind:checked`. Ark reports a click on an indeterminate box
  as `checked: true` and has no way back to mixed, so the dialog passes `checked` / `indeterminate` from the model and
  `onCheckedChange` only calls `model.cycle(control)`, ignoring the boolean. The cycle for a box that started mixed is
  mixed → on → off → mixed; for one that started on or off, it's on ↔ off.
- **Keyboard-first**: the 3×3 grid is one Tab stop (a composite: every box `tabindex={-1}` but the roving one, which is
  what `Checkbox`'s `tabindex` prop is for), arrows move inside it, Space cycles. Tab reaches the octal field, the other
  boxes, and the footer. Return confirms through the default button ("Change", `isDefault`), Escape and ⌘. cancel
  (`ModalDialog`'s `cancelKeys`). Every control has a label and the grid has row/column headers for screen readers.
  Typing digits into the grid to reach the octal field is optional; skip it unless it falls out cheaply (a stray digit
  silently editing a field the person isn't looking at is worse than a Tab). Read `docs/style-guide.md` and
  `docs/design-system.md` § "Dialogs (app)" before laying out; add the dialog to `lib/ui/DETAILS.md` § "The per-dialog
  Return table" and pin it with a return-safety test through `test-return-safety.ts` (it changes data:
  `DeleteDialog.return-safety.svelte.test.ts` is the model).
- **The octal field** is a `TextInput` (one-way `value` + `oninput`): it accepts three or four octal digits, and the
  model treats anything else (a partial `7`, an `8`, a `–` left in) as "not a full mode yet": the grid keeps its last
  state and Change stays enabled for the boxes' delta. Spell the rules out in the model's tests.
- On confirm: start the op (milestone 3), hand over to `TransferProgressDialog` like delete does (foreground slot rules
  in `file-operations/CLAUDE.md`), and the done state offers Undo when anything changed and words the skip tally. Add
  `'attributes'` to `TransferOperationType` (`write-operation-types.ts`), the progress dialog's host type, as sync did.
- **Silent fall-throughs (5b)**: these take a new op type without a compile error and say the WRONG thing. Fix each and
  pin it with a test:
  - ICU selects whose `other` arm is TRASH: `fileOperations.transferProgress.titleActive` (`gerund`) and
    `fileOperations.transferDialog.titleVerbOnly` / `titleWithCounts` (`verb`). Without an `attributes` arm the progress
    title reads "Moving to trash…". Grep the catalogs for every `gerund, select`, `verb, select`, and op-type `select`
    and add the arm.
  - `TransferProgressDialog.svelte`'s `UNDOABLE_TYPES` set: without `'attributes'`, the done state offers no Undo.
  - `transfer-complete-toast.ts::composeOutcome`: falls to the copy/move verb ("Copied 3 files"). Give it its own
    sentence plus the skip tally.
  - `progress-readout.ts::progressCountKind`: `'items'` for this kind.
  - `file-explorer/pane/file-operations/transfer-pane-effects.ts`: `adjustSelectionAfterCancel` re-selects "all" for any
    op but copy and compress (this one leaves the listing intact, so treat it like copy), and
    `refreshPanesAfterTransfer` sends a non-delete to `refreshCopyOrMovePanes`, which assumes a destination. The
    engine's `notify_mutation` already refreshes the listing, so skip the re-read for this kind.
  - `transfer-dispatch.ts` (the start), `cancel-rollback-toast.ts`, `transfer-progress-state.svelte.ts`, and
    `state-recovery/StateRecoveryToastContent.svelte` (an attributes op interrupted by a crash): sync's commit touched
    each one, so check them.
  - `ScanPhaseBody` renders `scanBytesFound` and a byte rate: check what it shows at zero bytes, and show items only.
- A recursive change on a home folder or `/` shows a caution line ("This changes every item inside your home folder").
- The `chmod -R 644` trap: a recursive change that clears the owner's `x` (or `r`) on FOLDERS locks the user out of
  their own tree. The state model flags it (targets include folders, and the delta turns off owner `x`/`r`), and the
  dialog shows a caution line suggesting "Files" only or smart execute. Undo still fixes it, but the person shouldn't
  need it.

**Landmines**:

- ❗ The frontend never computes the per-file result: it sends the delta; Rust applies it per item (smart backend, thin
  frontend).
- ❗ Never a raw `<input>`, never a `<div role=checkbox>` (`cmdr/prefer-ui-primitive`); `Checkbox` has `indeterminate`.
- ❗ `eventMatchesCommand` for keys (`cmdr/no-raw-key-match`); a shortcut in copy is a `<ShortcutChip>`.
- ❗ Copy rules: sentence case, no "error"/"failed", no "just/simple", spelled-out one through nine. Skip-tally copy is
  ICU plural.
- The four places for a menu command; missing one fails silently.
- `command-reachability.test.ts`: the command needs a key on all three OSes or a palette row.

**Test plan**: Vitest for the state model (tri-state from a mixed selection, octal ↔ grid ↔ symbolic sync, untouched
boxes produce no delta, specials, DOS folder rule, the mixed → on → off → mixed cycle, partial and invalid octal input),
component tests for the dialog (keyboard path incl. the roving grid, a11y, return safety), the read command's
aggregation in Rust (mixed bits, mixed owners, intersected models), one test per silent fall-through above (progress
title, Undo offered, toast sentence, count noun), gallery coverage, menu tests in `cmdr-menu` (row present/absent by
`can_change_attributes`, the `ids.rs` maps), and one Playwright E2E spec (5b): in the fixture's `left/`, open via
`defaultKey('file.changeAttributes')` (❌ never a hardcoded ⌃A: the OSes' keys differ), change `g-w` on two files with
different modes, confirm, assert modes on disk keep their differences, undo from the toast. Fixture traps:

- Use the text files (`file-a.txt`, `file-b.txt`: full copies). ❌ Never `bulk/`: on macOS its `.dat` files are HARD
  LINKS into `/tmp/cmdr-e2e-fixtures-cache/`, shared by every shard, so a chmod there leaks into the other shards' runs.
- The fixture manifest compares kind, size, and content, not modes, so the global `afterEach` won't catch a leaked mode.
  Set the starting modes in the test with `fs.chmodSync` and put the originals back in a `finally`, after
  `drainOperations()`.
- The Linux run's `/tmp` sits on the container's `overlay` (or `tmpfs`): the milestone-1 classifier must call both
  POSIX, or the command greys there.

Iterate on the spec alone (`test/e2e-playwright/DETAILS.md` § "Running a single spec": manual launch, then
`pnpm test:e2e:playwright test/e2e-playwright/<spec>.spec.ts`, then kill the recorded pid), then
`pnpm check desktop-e2e-playwright` once (the whole suite, ~10 min). Linux:
`apps/desktop/scripts/e2e-linux.sh --grep "<the spec's describe title>"` (Docker).

**Checks**: `--fast` (incl. `ipc-unused`), `svelte-tests-related`, `pnpm check desktop-svelte-check`, `clippy` (menu
crate + IPC), `bindings:regen` + `bindings-fresh`, `dialog-gallery-coverage`, `i18n-catalogs`, and in 5b the E2E runs
above.

**DONE**: a person changes attributes from the File menu, the context menu, the palette, and the shortcut, keyboard
only, on local, SFTP, NFS, and SMB direct; the command greys with a reason elsewhere. David reviews the copy and layout
before wide release (Humans to humans).

## Milestone 6: MCP tool, docs, and close-out

**Scope**: `apps/desktop/src-tauri/src/tools/` (table entry, schema, handler, `EXPECTED_*_TOOL_NAMES`, rail label, wire
fixture), `docs/architecture.md` (one map line), `cmdr://state` dialog listing if needed, the follow-up issues, and
wiping this spec once shipped (`docs/specs/DETAILS.md` § "Wiping a shipped spec").

**Intentions**:

- `change_attributes`: `Access::Initiate`, `Load::Deferred`, `SubjectSpec::Pane`; params: optional `names`, `mode`
  (octal string) OR `symbolic` (`u+x,g-w`, chmod syntax: parse in Rust into an `AttributeChange`, unit-tested), `flags`
  / `dos` set/clear lists, `inside` (`files` / `folders` / `both`), `smartExecute`. It opens the dialog prefilled
  (touched exactly where the call said) for a person to confirm; the result says nothing changed yet. Schema closes with
  `additionalProperties: false`. Follow `tools/DETAILS.md` § "Adding a tool".
- Docs: every touched `C+D.md` audited; `docs/architecture.md` points at the attributes module; the feature's user
  facing name is consistent.
- File follow-ups: change the group to one of yours (refs #107), "Tell me about this" permissions line opens the dialog,
  SMB3 POSIX extensions for modes on SMB, macOS FAT/exFAT Hidden if `chflags hidden` proves to work there, ACL editing.

**Landmines**: a guarded caller's dialog payload goes through `ctx.stamp`; whatever a user can reach, an agent must
reach and observe (the dialog appears in `cmdr://state`).

**Test plan**: tool registry tests (schema, access class, platform availability), the symbolic parser, an MCP-driven E2E
or integration test opening the prefilled dialog (`e2e-shared/mcp-client.ts` calls tools from a spec; same fixture rules
as 5b's spec).

**Checks**: `--fast`, `clippy`, the tools tests by name, `bindings-fresh`; then `pnpm check pre-land` before the push.

**DONE**: an agent asks, a person confirms, the change runs and undoes; docs audited; follow-up issues filed with labels
and board fields (`docs/tooling/backlog-board.md`).

## Invariants register

1. A write never follows a symlink and never crosses into another mount.
2. Only touched controls change anything; per-file differences in untouched bits survive.
3. Every changed item is journaled with its before and the state that RESULTED; an unchanged item journals nothing.
4. Undo writes `before` only while the item still reads exactly `after`; anything else is skipped and counted.
5. A per-item refusal is a typed, counted skip; the op completes. Only a gone volume fails the op.
6. Classification comes from typed variants and errnos, never from text.
7. Clearing Locked happens before a mode write; setting Locked after; a write refused midway puts back what it already
   changed, or reports what resulted so it's journaled.
8. A folder whose change revokes the process's access is written after its contents, one that grants it before; the
   journal's `seq` is write order, so the undo (`seq DESC`) is access-safe too. A folder's DOS read-only is never
   offered or written.
9. The capability is a pure fold of a predicate; the model is asked per path.
10. No crate produces user-facing prose; the frontend words every reason.
11. SMB never sends an all-zero attribute word; it sends `NORMAL` (`smb2` owns this).
12. A flags or attribute-word write changes only the bits the model manages; every other bit (`UF_COMPRESSED`, `SF_*`,
    `OFFLINE`, …) reads back unchanged.
13. The item written is the item scanned (identity check where the backend has one).
