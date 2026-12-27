# Remote edit (the host)

Editing a file on a server or a phone, or one inside a zip, in the person's own app (#2577): F4, Enter, and "Open with"
fetch a working copy, hand it to the app the person's rules pick, and send each save back. Where: `DETAILS.md` § "Places".
What a session does is decided by
`crates/cmdr-remote-edit` (`crates/cmdr-remote-edit/CLAUDE.md` first); this module runs it.

## Module map

- `mod.rs`: the door, `RemoteEditing`: `server_file` (does this row open this way?), `open`, `open_path`, the person's
  actions, quitting, the data wipe. One per app, made by `../host_wiring/remote_edits.rs`. IPC: `../commands/remote_edit.rs`. `wire.rs`: every type that crosses.
- `host.rs`: all sessions (`sessions.rs`), the list, the settings, the originals' expiry. `starting.rs`: where sessions
  begin. `actor.rs`: one session, one task, its effects.
- `server.rs`: a look and a read that belong together. `in_zip.rs`: which files inside an archive open this way. `put_back.rs`: prepare, then confirm. `snapshot.rs`: what the list shows.
- `outside.rs`: the seam to the app (`app.rs`), which the tests replace. `watch.rs`, `platform/` (download mark, App Nap).
- `tests/`: stories through the real queue, store, and write engine; `rig.rs` is the server, clock, and editor.

## Must-knows

- **Ask `server_file`, ❌ never a path scheme.** It asks `Volume::opens_by_working_copy`. Saying yes there takes writes
  `Operations::save_back` can guard and a live `*_save_back_test.rs`, and opens the files inside that place's zips too.
- **Reach the file through `ServerPlace`, ❌ never the volume its id names**: a file inside a zip is served by the zip's
  own volume, which comes and goes as others are browsed.
- ❗ **Another place can answer under the volume's id**: it counts as `ServerAway`, ❌ never as gone or changed. A new
  write or look at the server's file goes by `ServerPlace::known`, ❗ and a new landing tells the others
  (`Host::place_moved`). Only a person's word makes another place the session's. `DETAILS.md` § "Another place under the
  same name".
- ❗ **What touches a session's own files runs in its actor, awaited, in order.** A download, an upload, a check, and an
  app launch run beside it and answer with a `Msg`. ❌ Never read or move the working copy from a spawned task.
- ❌ **Never drop a read of the server's file halfway** (`select!`, `abort`): a phone's session breaks. Cancel its token.
- **An effect answered on the spot is told to the session before the next message**, so an open can't land in the middle
  of an ending and hand an app a copy that's about to go.
- **The watch is on the copy's folder and starts before any app gets the copy.** No watch, no app: a save would go unseen.
  ❗ No record on disk that knows of the copy, no app either (`save_as_if`).
- **Mark as downloaded before the copy is in place** (`mark_downloaded` on `incoming`).
- **The rules are asked before the download and again by the launch itself**, so a rule's missing app is said at once.
- **Whoever adds a way to undo an edit** needs nothing here: the engine tells `KeptOriginals::went_back`.
- **Ended means unreachable**: `Host::retire` runs before a session's last effects.
- ❗ **`unsent()` reads touched copies, else says what the books say, and guards the quit. A wipe asks the disk** (`let_go_for_wipe`), with editing off
  too: a watcher may not have reported a save, and the launch may still be hashing. A new way to remove
  `<data>/remote-edits/` goes through that one.
- No name, path, or server in a log (`LogPrivate`) or an analytics event.

Decisions, flows, what a click on a notification is, and limits: `DETAILS.md`. Read it before any non-trivial work here.
