# Change attributes dialog: details

## The read

- `get_attributes_summary` (`src-tauri/src/commands/file_system/attributes.rs`) takes the pane's rows as a
  `PaneSelection` plus the listing's sequence, resolves them to entries in Rust, and answers an `AttributesOverview`:
  the engine's `AttributesSummary` (`crates/cmdr-operations/src/attributes/DETAILS.md` § "The dialog's summary") plus
  the owner, group, and single name the listing already holds (`src-tauri/src/file_system/attributes_overview.rs`).
- The listing's `changed` / `gone` is THROWN by the wrapper (`#lib/tauri-commands` `getAttributesSummary`), so a read
  through `readPressedRows` waits out a busy folder like every pressed read. Every other refusal is a typed answer the
  dialog words (`attributes-copy.ts`).
- The dialog makes one request id per mount and calls `cancelAttributesSummary` on close while the read still runs; the
  backend stops its remaining per-item reads and answers `cancelled`, which nobody sees.
- `overviewReadForPress(pane, volumeId, includeHidden)` is the production binding: the pane's selection, else its cursor
  row, with `announce: false` (the dialog words a refusal itself). The gallery passes its own `read` that answers a
  fixture overview, the same shape Rust sends, so its states are honest.

## The form (`attributes-form.ts`)

- Every control starts at the selection's `on | off | mixed` (`BitSummary` from Rust) and carries a touch. The cycle: a
  box that started mixed goes mixed → on → off → mixed; one that started on or off flips. Landing on the start makes it
  untouched, so "back where it was" sends nothing.
- **Octal field**: three or four octal digits (spaces around them ignored) set every bit they cover: three digits the
  nine `rwx` bits (specials as they are, so typing `755` doesn't silently clear a folder's setgid), four digits all
  twelve. Each bit lands touched, or untouched where it equals its start. Anything else (`7`, `8`, `75555`, a `–` left
  in) isn't a mode yet: the boxes keep their state, the field keeps the text, and Change still sends the boxes' delta. A
  box click or leaving the field shows the boxes' value again.
- **Mixed rendering**: the octal readout puts `–` in each digit with a mixed bit (`6––`); the special digit shows only
  when a special bit is on or mixed (`4755`). The symbolic line (`rwxr-xr-x`) puts `?` for a mixed bit, not `–`: a
  hyphen already means "off" there. The execute slot carries setuid / setgid / sticky as `ls` does (`s`/`S`, `t`/`T`),
  `?` when either bit is mixed.
- **What's sent** (`changeOf`): only the classes the selection offers (`canChangeMode`, the two flags, the DOS four).
  DOS Read-only only when files are selected (`dosReadOnly` is `null` with folders alone): a folder's read-only bit is
  Explorer's customization marker, and the engine never writes it on a folder anyway. `inside` only when folders are
  selected; smart execute only where the mode can change.

## Layout

- Subtitle: the one item's name, or "3 files and 2 folders"; the owner and group line shows only where there's a mode.
- Cards (`SectionCard`): Permissions (grid on the left, octal field and symbolic line on the right, "Special bits"
  disclosure under them, open from the start when a special bit is on or mixed), Flags (macOS Locked and Hidden, only
  those the selection offers), Attributes (the DOS four, with Read-only's note). Then the folder options, the cautions
  (warning tone), and the quiet notes.
- Nothing to change (an unavailable filesystem, only links, a failed read) replaces the body with one sentence and the
  footer with Close.

## Cautions and notes

- **Lock-out** (`locksOwnerOut`): the change turns owner Read or Execute off and folders are selected (a selected folder
  always changes). The `chmod -R 644` trap; Undo fixes it, but nobody should need it.
- **Home folder**: "Also change what's inside" on a selection holding the home folder (or a folder above it). The engine
  doesn't refuse it (unlike a delete, it's undoable).
- Notes: links (never changed or followed), items left out (a filesystem with nothing to change), unreadable items, an
  access list somewhere (left as it is), a system lock somewhere (only an administrator clears it).

## Keyboard

- The grid is a composite: one Tab stop (the active box `tabindex=0`, the rest `-1`), arrows and Home / End move, Space
  cycles. Every box is named "Owner: Read" and the grid has row and column headers.
- The first box takes focus once the form shows. Return presses Change (`isDefault`, disabled until something's
  touched); Escape and ⌘. cancel.
