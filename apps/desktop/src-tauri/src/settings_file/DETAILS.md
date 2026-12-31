# Settings files: details

Issue #559. Must-knows in `CLAUDE.md`.

## What's in

`sorting.rs` is the list, with a reason per group. In short:

- **Imported**: how Cmdr looks and behaves, keyboard shortcuts, favorites and picker letters, saved servers, multi-rename
  and sync presets, and theme files. Drive colors are settings (`appearance.tint*`).
- **In the file, but only named by an import**: AI, agents, the MCP server, reports and usage stats, update checks,
  networking, required SMB encryption, and keeping shares inside Cmdr, uploading a server's file on save, which folders
  photo search reads, apps for editing, terminals, and file types (`open-with-rules.json`, `send-to-apps.json`), the
  `adb` program, an SFTP server's key file, and what protects files: the trash, the questions before a delete or an
  overwrite, what happens to a move's originals without dates, the sync limit, the undo history, and the kept originals.
- **Never in the file**: the secret store, trusted host keys and certificates, SMB link consents, agent grants, the
  license, chats, AI memory, and `CMDR.md`, histories and the operation log, indexes and caches, open tabs and window
  places, one-time notices, onboarding answers, the contact email, and AI consent.

Decisions:

- **App rules are named, not imported**, though the file holds them: a rule picks the program a double-click starts, and
  a file from someone else could point `.pdf` at a program on a disk image. The person sees how many there are.
- **What protects files is named, not imported.** Each value is harmless alone, but no trash, no question, and a delete
  key in an unexpected place together lose files, and a shorter history prunes what's there for good, which no backup
  here brings back.
- **"Use the SSH agent" travels**: nothing dials until the person opens the server, the host key is asked about before
  any key is offered (`crates/cmdr-sftp/DETAILS.md`), and the server sees public halves and one signature for that
  session, ❌ never a forwarded agent.
- **Full view's columns stay out**: they belong to each open tab (`app-status.json`).
- **A favorite in the home folder travels as `~/…`**: the account often has another name on the other computer, and
  every Cmdr starts with three such favorites. Sync presets keep the full path: a sync deletes, so a missing folder beats
  one that happens to have the same name.
- **A drive's own color stays out** (`appearance.volumeColors`): it's stored by drive ID, and an import would replace the
  whole map. The colors per kind of drive travel.
- **A share's own "Show “..”" choice stays out**: it's stored by mount spelling, and the default travels.
- **A server noted because Finder had it mounted stays out**: nobody saved it.
- **An S3 access key ID goes in.** It's the account's name, useless without the secret, and Cmdr shows it as one.
- **A stored value goes out, never the organization's.** `gather.rs` reads the stores, not `managed_policy::overlay`. An
  import skips and names what a lock refuses, and asks the policy again at the yes.

## The file

`format` (`cmdr-settings`), `formatVersion`, `appVersion`, `system`, `savedAt`, then one section per store: `settings`,
`shortcuts`, `favorites`, `locationLetters`, `servers` (`sftp`, `webdav`, `s3`, `nfs`, `smbServers`, `smbShares`),
`openRules`, `sendToApps`, `multiRenamePresets`, `syncPresets`, `themes`. Shapes of its own, not the stores': a store can
change its file without changing this one. A newer format is refused; a newer key in the same format is skipped and
named. A setting that's gone (`sorting::RETIRED_SETTINGS`) is passed over without a word: nobody can do anything about
it.

- Written with a temp file and a rename, 2 MB at most (`MAX_BYTES`). Themes share 1 MB of it; what doesn't fit is named.
- `system` decides about shortcuts (`⌘` means nothing on Windows), the keys that work from any app, and favorites on a
  local path: from another OS all three are skipped and named. Server favorites travel.
- `ai.cloudProviderConfigs` is rebuilt from each provider's model and address, so nothing else in it leaves.

## An import

1. `read` (15 s deadline): a regular file only (asked before the open, which waits on a pipe), size before and during the read, no key
   twice, at most 12 levels. Then `Content::read` sorts and checks each section. A bad entry is skipped and named, and
   the rest reads; a sync preset with an unreadable folder is dropped whole, since without it the preset would take the
   pane's folder.
2. The frontend's registries judge each setting and shortcut: `changes`, `same`, or `invalid`. They're the ones that
   check a change in Settings, so there's no second copy of the rules here. Rust decides shape, size, and `theme.active`.
3. `review` drops what's here already (each store's own identity rule), what a lock refuses, and what a registry refused.
4. `apply`: refuses while a list has an unsaved change or an earlier import isn't all out; saves both plugin stores, so the backup has what only memory held;
   then themes, servers, favorites, presets, shortcuts, and settings, in that order.

**Merging.** A setting or shortcut in the file wins. A favorite, server, preset, or theme is added when there's none like
it here; one that is here stays untouched, name included. A letter lands only where it's free. Servers are saved without
contact (`../saved_servers/DETAILS.md` § "Saving without contact"), and an SMB host stays out of discovery until opened.

**All or nothing.** `<data>/settings-backups/<local time>/` gets a copy of every file that could change, plus a manifest
that also names the ones that didn't exist. `<data>/settings-import.json` names that backup while an import runs. A step
that doesn't work is undone with every one before it, last first, through the live stores. When the app dies in between,
the next launch restores the files and removes the record; a file that won't go back keeps the record, and the launch
after tries again. An undo that doesn't land (a full disk, usually the reason the step failed too) keeps the record as
well, for a launch before it lands, and `keep_taking_back` tries it every ten seconds: the live stores are back as they
were in memory from the start, so once they're on disk, the record goes and nothing the person changes later is lost. A backup that's gone or cut short takes the record along: kept, it would undo a
later change at some launch far away. The newest five backups stay.

Why undo through the stores rather than copying the backup over them: windows, connects, and favorites' own bookkeeping
save meanwhile, and a copied file would take those along or be written over by the next save. `finish_interrupted` can
copy because nothing has loaded yet.

**Applying at once.** The settings and shortcuts go into the stores every window shares, so `store://change` drives the
backend's fresh-read keys (`../settings/store_watch.rs`), and `settings:changed` / `shortcuts:changed` reach the windows as
another window's change does. No window saves them again: each writes only what it changed itself.

## Tests

`sorting_tests.rs` derives the settings from `types.ts`, the stores from the shipped Rust source (names ending `.json`,
`.jsonl`, `.db`, `.enc`, and names joined onto a data folder, as text or through a constant), and `main.db`'s tables from its migrations.
`local-storage-users.test.ts` (frontend) holds `localStorage` to caches. `transaction_tests.rs` fails and kills a run at every step; `plan_tests.rs` does
the same over the real stores. A store named some other way (a `format!`, a variable not called `…dir…`) escapes the
scan: add it by hand.
