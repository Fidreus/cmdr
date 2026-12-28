# Settings file (frontend): details

Must-knows in `CLAUDE.md`. The format, the import, and the decisions:
`apps/desktop/src-tauri/src/settings_file/DETAILS.md`.

## The flow

- **Export**: `chooseSaveTarget` → `exportSettingsFile` → the `exported` view with the path.
- **Import**: `pickOneAsAppPath` → `readSettingsFile` → `judgeSettings` and `judgeShortcuts` → `reviewSettingsImport` →
  the `review` view → `applySettingsImport` → the `imported` view with the backup's folder.
- Both windows need `dialog:allow-open` and `dialog:allow-save` (`src-tauri/src/capabilities.rs` pins them): without
  one, no panel shows. `busy` covers the picker and the read, so a second click waits. A refusal at any step is the
  `problem` view, worded per typed reason by `problemText`.

One dialog id (`settings-file`) for every view, so an answer replaces the question in place.

## The review

It lists what changes and to what (`Striped rows: on`), what's added, what the person has to set themselves (with the
file's value when it's a word or two, and an app by its name: `app-names.ts`), what's skipped and why, and where the
backup goes. Settings and commands show their own labels; any other name comes from the file, cleaned by the backend. A
server always shows its address and a favorite its path, since a name alone could pass for one the person knows.

It has to say within seconds what will change, so every list is a `<details>` whose title carries its count, and only a
list of up to three starts open (`startsOpen`). Servers always do, since their address is what tells a stranger's server
from yours. The first line promises the copy of the current settings; its folder is at the end.

## Shortcut verdicts

A combo has to be one a keypress on this OS produces: canonical spelling, this OS's modifiers, one key, and not a key
typing takes first. Commands with a fixed key, the app menu's own, and ones this OS doesn't offer are refused. Two
commands on one key is no refusal: the shortcuts editor shows that conflict like any other.

The keys that work from any app are a setting, stored as free text, so they get their own check: a modifier other than
Shift, and a key. A bare letter there would be taken from every app on the computer.
