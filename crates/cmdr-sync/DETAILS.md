# cmdr-sync details

Total Commander's "Synchronize dirs" for Cmdr, phase 1 of #871: compare-only, both ways, update →, and mirror →; compare
by date and size, size only, or content; saved profiles. Out of scope: a two-way sync with a baseline, text and hex
diffs, and keeping old versions.

## Data flow

1. **Walk** (`walk.rs`, host): both roots at once, into one `SyncTree` per side.
2. **Classify** (`classify.rs`): pair the trees by name into `SyncPairs`, one `Verdict` per row. With
   `CompareBy::Content`, rows whose sizes match start `ContentPending`, and the content pass (`content.rs`, host)
   settles each with a `ContentOutcome`.
3. **Plan** (`plan.rs`): the `SyncMode` gives each row its `default_action`; the user's changes set `action`.
4. **Guard** (`guards.rs`): the plan and each side's `SideFacts` give a `GuardOutcome`. Refusals stop the run; warnings
   are groups in the confirmation.
5. **Run**: the write engine's compound `Sync` operation takes the plan, deletes and type replacements first, then
   copies, re-checking each source and target just before it acts.

Changing `subfolders` or `include_hidden` re-walks; every other option re-classifies the trees in hand, and changing the
mode only re-plans. The contract each step keeps is its module's doc comment, the one place it's written.

## Memory layout

A sync can hold two trees of 1M+ entries each, plus a row per pair, for as long as the dialog is open.

- **`SyncTree`** is two parallel `Vec`s: the `SyncNode`s (name, kind, size, time; 64 bytes plus the name) and their
  links (parent, first child, child count, `ChildState`; 16 bytes). A parallel `Vec` rather than one struct, so
  `node(id)` hands out a plain `&SyncNode`.
- **A folder's children are one contiguous id run** (`NodeRange`), so a node needs no child list of its own and
  `children()` allocates nothing. The price: a folder's listing lands in ONE `add_children` call, and a second is
  refused (`TreeBuildError::AlreadyListed`). Concurrent listings each land as one call, in any order, on one builder.
- **Ids are a `NonZeroU32` holding the index plus one**, so `Option<NodeId>` and `Option<ItemId>` are four bytes and a
  tree caps at `u32::MAX` entries (refused as `TooLarge`, never wrapped).
- **A pair row (`SyncItem`) is 16 bytes**: its parent row, its left and right node, the verdict, and both actions. Its
  path isn't stored: its name is its node's, the folders above it are its parent rows', and each side's real spelling
  comes from that side's tree, since a folded match pairs `Report` with `REPORT`. A `Vec<String>` per row would cost
  more than the row and the node together.
- **Rows are in depth-first pre-order**, so a folder's subtree is one contiguous run: a grid collapses a folder by
  skipping a run, and the run deletes or copies a whole one-sided folder at once.

Rejected: a `FileEntry` per node (hundreds of bytes each, and fields a comparison never reads), and a name pool behind
`(offset, len)`, which saves roughly 16 bytes a node but makes `node()` return a view type instead of a reference.

## Decisions

- **Its own crate**, not a module of `cmdr-listing`: ⇧F2 needs only the classification, and the walk, content
  comparison, and profiles aren't a pane listing's concern. `cmdr-listing` depends on this crate, not the reverse.
- **Only wire types derive serde and specta**: `NodeKind`, the options, `SyncSide`, `Verdict`, `SyncMode`, `PlanAction`,
  the guard outcomes, and the profile types. The arenas never cross IPC; the app's session answers windows of rows built
  from them.
- **Flat-namespace names**: `bindings.ts` holds every wire type at the top level, so a generic one carries the prefix
  (`SyncSide`, `SyncWarning`, `SyncRoute`).
- **Folders are `Equal` when both sides have them**: folder dates can't be set on S3, MTP, WebDAV, or ADB, so comparing
  them would report differences no run can fix.
- **Times are seconds, the right side shifted by `time_offset_secs`**, matching `FileEntry::modified_at`. MTP reads a
  device's clock in the Mac's zone, and FAT stores local time, hence the offset and `ignore_hour_shift`.

## Guards

The plan's checks, before the confirmation (each refusal and warning is documented on its variant in `guards.rs`):

- At most `max_removal_percent` (default 50 %) of one side's entries deleted.
- A mirror from an empty root is refused: the classic unplugged-drive accident.
- No writes to a read-only side, or into an archive, `.git` trees, or a restic snapshot.
- Warnings: older copies overwriting newer ones (shown first), permanent deletes on a side with no trash, unreadable
  folders, and S3's upload-time dates (Size only is the safer comparison there).

The run's per-item check (the source and target as planned, just before each write) is the write engine's.

## The public surface

Capped by `index-crate-isolation` (`index-crate-isolation-ceilings.go`): seven public modules, one per concern, whose
wire types keep their module paths, and the vocabulary's items. Each module's entry points join the count as they land;
a new item beyond those is argued here first.

## The browser build

`cmdr-listing` links this crate, and the browser demo links `cmdr-listing`, so the pure modules compile for
`wasm32-unknown-unknown` and the crate is in `websiteDemoInputs` (`crates/cmdr-demo/DETAILS.md` § The build). `walk` and
`content` are gated on `cmdr_host`, set by `build.rs` through `cmdr-platform-cfg` (`docs/guides/platform-seams.md` §
"Named cfgs").
