# cmdr-presets details

## Why its own crate

Two features keep a named presets list with the same rules: Multi-rename and Synchronize folders, and the frontend
already shares one Presets control between them (`apps/desktop/src/lib/presets/CLAUDE.md`). Neither crate can own the
rules: `cmdr-multi-rename` depends on `cmdr-listing`, which depends on `cmdr-sync`, so `cmdr-sync` reaching into
Multi-rename would be a cycle, and Multi-rename reaching into sync would tie a renamer to folder comparison. No shared
crate is about presets either (`cmdr-recents` is a most-recently-used list, whose every add renumbers the menu). So the
rules are a crate of their own, and a fix to them lands once for both dialogs.

## The edge

- **`Preset` asks for four facts**: the id (and a way to replace it), the name (and a way to replace it). `key` is a
  provided method over `name_key`, so every list folds a name the same way. What a preset holds (a rename spec, two
  folders and a mode) and its on-disk shape stay in the feature.
- **The cap is a per-call argument**; `MAX_PRESETS` is the shared default both apps pass.
- **Ids**: `save_in` mints a uuid v4 for a new preset whose id is empty or already in the list. `cmdr-fs`, in every
  graph this crate is in, turns on uuid's `js` feature for the browser, so the browser demo's Multi-rename gets an RNG
  that works there.

## The rules

- `save_in`: trims the name, then replaces the preset with the same key where it stands (healing a list that somehow
  grew two), or appends a new one. A new one past the cap is refused with `PresetSaveRefusal::ListFull`, and nothing
  moves.
- `rename_in`: trims; changes the name in place, and drops another preset with the new key. An unknown id, an empty
  name, or the same name is no change.
- `move_in`: swaps with the neighbor; a no-op at that end.
- `delete_in`: the rest keep their order.
- Each answers whether anything changed (or the refusal), so a host skips a write when nothing did.

## The public surface

Nine root promises, capped by `index-crate-isolation-ceilings.go`: `Preset`, `name_key`, `MAX_PRESETS`,
`PresetSaveRefusal`, `PresetMove`, and the four verbs. A wider surface is argued here first.
