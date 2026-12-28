# Settings file (frontend)

"Export settings" and "Import settings": two buttons in Settings › Updates & privacy and two palette commands. What's in
the file, and the import itself, are the backend's: `apps/desktop/src-tauri/src/settings_file/CLAUDE.md`.

## Module map

- `settings-file-flow.svelte.ts`: the flow and its `view`, one per window. `SettingsFileDialogs.svelte`: the mount site
  each window that offers it needs once (the main layout, `UpdatesSection.svelte`).
- `registry-verdicts.ts`: what the settings and command registries say about the file's values.
- `SettingsFileDialog.svelte` renders a `SettingsFileView`; `settings-file-text.ts` words it, with `app-names.ts` for
  the apps a file picks (❌ a path from a file is never looked up).

## Must-knows

- **Nothing here changes a setting.** The backend applies the import and tells every window; ❌ never call `setSetting`
  or a shortcut mutator with a value from a file.
- **Verdicts go back, ❌ never values**, and a verdict can only take something out. Whether a setting may come from a
  file at all is `sorting.rs`'s call, in Rust.
- **Judge through the registry's own `validateSettingWrite`**, ❌ no second copy of a rule.
- **An answer that never came to an import reads as `notUndone`** (restart), ❌ never as "nothing changed".
- **The review has no default button** and can't be closed while the import runs.

Depth: `DETAILS.md`.
