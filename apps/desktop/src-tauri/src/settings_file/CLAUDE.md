# Settings files

"Export settings" and "Import settings" (Settings › Updates & privacy, and the palette): what a person set up in Cmdr,
as one JSON file without passwords and keys. Commands: `../commands/settings_file.rs`. Frontend:
`apps/desktop/src/lib/settings-file/CLAUDE.md`.

## Module map

- `mod.rs`: the doors (`export`, `read` → `review` → `apply`), the one pending import, and telling the windows.
- `sorting.rs`: ❗ the ONE list of what goes in, both ways. `gather.rs`: the live stores, for an export.
- `strict_json.rs`: the bounded read and the parse. `content.rs`, `servers.rs`: the file's shape, out and in.
  `skipped.rs`: field-by-field reading that names what nobody took. `address.rs`: takes passwords out of addresses.
- `plan.rs`: settles an import and its summary together. `steps.rs`: each store's change and its undo.
  `transaction.rs`: backup, record, all or nothing, and the launch's `finish_interrupted`. `wire.rs`: IPC types.

## Must-knows

- **A new setting or data file goes into `sorting.rs`**, or `sorting_tests.rs` fails: it reads the ids from `types.ts`
  and the file names from the Rust source. In doubt, `StaysHere`.
- **❗ `SetYourself` for whatever lets something in, sends something out, picks a program to run, or protects files**
  (the trash, a question before a delete, the undo history). An import names it, ❌ never applies it, however the file or
  the frontend puts it.
- **The file is hostile.** ❌ Never `serde_json::from_*` it: `strict_json::parse`, then `Fields`, ending in `finish()`.
  Text from it reaches a person only through `skipped::shown`.
- **It's read once.** The frontend sends verdicts, ❌ never values, and a missing verdict is a no. The summary and the
  plan come from one `settle`.
- **An SMB share never takes an address from a file**: a saved password is found by the server's NAME, so a name with
  someone else's address would hand it over (`servers.rs` `smb_share_in`).
- **An entry going out is taken apart with no `..`**, so a new field doesn't compile until someone decides.
- **A step writes through the live store** and asks `landed` afterwards: a list's own save reports a failure through the
  unsaved-list notice, not its caller. ❌ Never write a store's file behind it.
- **The backup is whole before the record, and the record before the first write.** A launch that finds the record puts
  the backup back, so `finish_interrupted` stays ahead of everything that loads a store (`lib.rs`), and an undo that
  didn't land goes on until it does (`keep_taking_back`): a record left behind takes later changes back too.
- **Windows hear the new values after the import counts**, ❌ never during it.

What's in and out and why, the format, and the decisions: `DETAILS.md`. Read it before any non-trivial work here.
