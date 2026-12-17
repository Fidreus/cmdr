# Change attributes dialog

TC's "Change attributes": the mode grid, macOS Locked and Hidden, the DOS four, "Also change what's inside". The
operation itself is `crates/cmdr-operations/src/attributes/CLAUDE.md`.

## Files

- `ChangeAttributesDialog.svelte` the dialog; `PermissionGrid.svelte` the 3×3 grid (one Tab stop, arrows inside).
- `attributes-form.ts` the pure state model: tri-state controls, octal and symbolic readouts, the change to send.
- `overview-read.ts` how the dialog reads its selection (`OverviewRead`; `overviewReadForPress` binds a pane's press).
  `attributes-copy.ts` the "nothing can change here" sentence per answer.

## Must-knows

- **Only touched controls change anything.** Each control is `untouched | on | off` over a tri-state start; a box
  clicked back to its start is untouched again. ❌ Never send a bit nobody touched: two files' different modes must
  survive.
- **The frontend never computes a file's result.** It sends the per-bit change; Rust applies it per item.
- **The boxes are CONTROLLED by the form**, ❌ never `bind:checked`: Ark can't cycle back to mixed. `onCheckedChange`
  ignores Ark's boolean and cycles the form a microtask later (`#lib/ui/DETAILS.md` § Checkbox).
- **The read is Rust's aggregate** (`get_attributes_summary`): ❌ never a state per item over IPC. The dialog owns WHEN
  (mount, cancel on close); its opener owns WHAT (`read`).
- **Return presses Change only through `isDefault`**: ❌ no dialog-wide Enter handler (it would confirm from a focused
  Cancel). Pinned by `ChangeAttributesDialog.return-safety.svelte.test.ts`.

Depth (the octal rules, the mixed rendering, the cautions): `DETAILS.md`.
