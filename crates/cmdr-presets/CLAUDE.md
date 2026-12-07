# cmdr-presets

The rules of a named presets list (the user's order, one preset per name, a cap on new ones, unique ids), as pure `Vec`
work over a `Preset` trait. Multi-rename (`cmdr-multi-rename`'s `presets`) and Synchronize folders (`cmdr-sync`'s
`presets`) both keep them, and re-export them from their own `presets` modules.

## Module map

- **lib.rs**: the whole crate. `Preset` (id, name, their setters, and `key`), `name_key`, `MAX_PRESETS`, the wire types
  `PresetSaveRefusal` and `PresetMove`, and the verbs `save_in`, `move_in`, `rename_in`, `delete_in`. Tests in
  `tests.rs`.

## Must-knows

- **A preset's number is its place**: a new one goes last, a save over a taken name and a rename keep the place. ❌ Not
  a recents list (that's `cmdr-recents`).
- **A preset is its name, trimmed and in any case** (`name_key`). Save and rename drop any other preset with that key in
  the same step, so no reader sees two.
- **The payload, the file, and the seeds are the feature's**, ❌ never here.
- **`PresetSaveRefusal` and `PresetMove` are wire types** in both dialogs' `bindings.ts` words: a renamed word or a
  reworded doc comment shows up in `bindings.ts`.
- No `tauri`, no I/O; the public surface is capped by `index-crate-isolation`.

Why its own crate: `DETAILS.md`.
