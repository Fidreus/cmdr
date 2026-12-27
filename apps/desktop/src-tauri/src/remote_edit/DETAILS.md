# Remote edit: details

Must-knows: `CLAUDE.md`. The rules of a session, the disk layout, and the crash table: `crates/cmdr-remote-edit/DETAILS.md`.
The upload itself: `crates/cmdr-operations/DETAILS.md` § "Saving an edited file back".

## One owner

`RemoteEditing` holds the sessions, the put-back checks, and what it was handed: the registry and the write engine.
`host_wiring/remote_edits.rs` makes it once and keeps it as Tauri's managed state. Commands, the quit gate, the data
wipe, and the menus take it from there (`RemoteEditing::of`), and a function below them takes it as an argument.

## Opening

`open_path` (Enter, Open), `commands::file_actions::open_in_editor` (F4), and `menu::open_with::launch_with` ask
`server_file` first and answer at once with "a working copy is on its way". MCP's open tools go through the same frontend
paths. `remote-edit-open-ended` brings the result, with the editor's own `EditorOpenReport` for F4.

- **Decision**: the routing stays in the app, in front of `cmdr-file-tools`. **Why**: a working copy needs sessions, the
  write engine, and events, none of which the file tools know, and every launcher there takes a plain file, which a copy
  is. What this asks of them is `default_app::check_rule_app`, so a rule's missing app is said before a download.
- **The app is a closure** (`Launch`) the caller hands in, since the launchers sit above this module (`commands/`, `menu/`).
  Each is the launcher every local file goes through, given the copy's path. So the `playwright-e2e` build records the copy in
  `open_mock`, and a spec finds the working copy with `e2e_opened_paths`.
- **Decision**: one session per server file, found by volume and path under the lock that also starts one. **Why**: two
  copies of one file would conflict with each other.
- **A file opened again** (`Msg::Open`) has its copy checked, then asks the server, only if the copy is clean. ❗ Clean
  means no edit is known (`has_unsent`), ❌ not `may_have_unsent`: every touch from the last second would count, and a
  question about another file touches this one. A newer version is fetched, then the app starts; with an unsent edit, a
  conflict, or no answer, the copy opens as it is. Opening a dormant copy, or a refreshed one, starts a new operation log
  entry with an original of its own, so its undo goes back to what was opened now.
- **Every other place other apps can't reach** (§ "Places", and inside an archive Cmdr can't write) answers
  `NotOnThisMac` as before.
- **One spelling per file**: `server_file` takes the volume's `listing_path`, since a phone's rows over MTP read
  `/DCIM/…` and a search result `mtp://…/DCIM/…`.
- **Enter on a selection** (`mod.rs::open_selection`): each server file gets a session of its own, the rest go to
  `cmdr-file-tools`' `open_selection` together, and the report names what stayed closed in the order sent. A
  search-results pane's volume is its snapshot, so its rows are found by path (`server_file_at`, the deepest root). The
  copy is launched by that same `open_selection`, which never starts a program. One server sends four files at a time
  (`Host::download_turns`); a waiting one cancels like a running one.
- **A canceled read runs on to its next chunk**, so the session's folder goes only behind `SessionEnd::reached`, after which
  no read makes a file. One that did while the folder was being removed kept it until the next launch, and "Delete all
  Cmdr data" was refused over it. Pinned by `tests/reading.rs`.
- **Over 2 GiB** (`server::BIGGEST_FILE`): `TooLarge`, before a byte is fetched.
- **A look and a read belong together**: the file is looked at before and after the bytes, and read again (three times at
  most) if it changed or came up short.

## Places

A volume switches itself on with `Volume::opens_by_working_copy`, once `Operations::save_back` can guard its writes (a
staged landing, or `Volume::publish_whole` where every write is whole) and its own cells for landing, a file changed
meanwhile, a cancel, a drop, and a zip are green on a live server (`network_save_back_test_support.rs`). Then it moves to
`OTHER_SERVERS` in `tests/routing.rs`, its row in `volume-capabilities.ts` says yes, and it gets an E2E story.

- **SFTP, WebDAV, NFS, and S3**: every server.
- **SMB**: only while the share has no mount (`crates/cmdr-smb/DETAILS.md` § "Saving an edited file back").
- **Android over ADB**: every phone (`crates/cmdr-adb/DETAILS.md` § "Saving an edited file back").
- **MTP**: storages that take writes, on devices that rename and delete (`crates/cmdr-mtp/DETAILS.md` § "Saving an
  edited file back"). A read-only card or a camera that renames nothing answers `NotOnThisMac`, and so does a file the
  device gives no date (`server.rs::read`), since a save of the same size on it would go unseen.

## Files inside a zip

A zip on a local disk, on a share the computer has mounted, or on a server whose own files open this way
(`in_zip.rs::drive_takes_saves`). So a place that gets `opens_by_working_copy` gets its zips too: the zip edit engine
lands them the way that place's archive edits always land. What a save, a conflict, and an undo are for an entry:
`crates/cmdr-operations/DETAILS.md` § "A file inside a zip".

- **By name first** (`may_take_saves`): a zip, or a document that is one. ❌ Not a tar, a 7z, a RAR, an archive inside an
  archive, `.git` history, or a backup's snapshot. A `.docx` INSIDE a zip is a file like any other and opens. An
  extension the person added says no format, so its bytes are asked before the open is promised.
- **A file with a password stays closed** (`PasswordProtected`): no save could go back encrypted. "Open with" asks that
  before it promises anything, and hands the app the read-only copy it always got (`menu/open_with`).
- **One session per file**, so two files of a zip are two sessions. Their saves take turns in the engine, and neither is
  a change to the other, since a look is about the entry.
- **The zip stands where the server's name stood** (`server_name`).
- **A zip that's gone** (`ZipGone`) keeps the edit here. "Try again" finds it once it's back under its name. Nothing
  says where a zip went, so Cmdr doesn't follow one.
- **A drive that takes no writes** is only met by the save (a local disk says it's writable whatever its mount says),
  which is refused with `NoPermission`; the edit is safe.

## Which words

`snapshot.rs::place` says whether a file is on a server, on a device (a phone or camera), or in a zip, off the volume's
id and the path, so an unplugged phone is still one. The frontend picks each sentence by it
(`apps/desktop/src/lib/remote-edit/place-words.ts`).

A save that may have changed more than the content says so in the file's row, for the rest of the session
(`RemoteEdit::attributes_unsure`): who can open it, or on S3 its tags, may differ, and nobody can tell. When a server
says that, and what's said where a row can't: `crates/cmdr-operations/DETAILS.md` § "Saving an edited file back".

## What counts as a touch

FSEvents reports a clone as news about the file it's made FROM (`Create(File)`, with neither of its dates moved; verified
on macOS 27.2 with a `notify` watch, 2026-12-27). So every snapshot of a copy was the next touch, whose read made the
next snapshot, about once a second. So on macOS the actor keeps the copy's `Stamp` (device, inode, size, both times) from
right before the last read, and drops a touch that finds the same one. Anything else, an attribute an app set included, is
read after the quiet second and shows only if it's a save.

- ❗ **Only a stamp more than a second old rules a write out** (a disk's clock ticks), by a clock read before the stamp.
- ❗ **A write through a shared memory mapping can move none of it.** On Linux, the second store into a page changes the
  content and no date (pinned by `platform/linux.rs`'s test). There and on Windows, whose change time `Metadata` lacks, a stamp proves
  nothing, so `platform::stamp` gives none and every touch is read. Neither watcher reports clones, so nothing flickers.
- **On macOS such stores move no date until the file is unmapped**, not even after an `msync`; then the change time moves
  and FSEvents reports it (macOS 27.2 on APFS, `stat` and a `notify` watch around `mmap`, 2026-12-27). Until then such a
  save goes unseen.

A question that speaks of an unsent edit (the quit's, a put-back's) has every copy checked first (`Host::check_copies`),
touched or not, since the watcher gathers events for a moment. So it neither claims an edit that isn't there nor misses a
save from this very second:

- A copy whose stamp is the one last read isn't read again. Any other is: on Linux and Windows, all of them.
- **Half a second in all** (`ANSWER_TIMEOUT`). A copy that isn't read by then counts as maybe unsent, so with a big file
  open the quit can ask about it though nobody saved. A quit that says nothing would be the worse mistake.
- ❗ The check counts as a touch, so a save it finds waits out the quiet second: an app may be halfway through it.
- A save hidden in a mapping on macOS isn't mentioned. It's on disk, and the next launch, which hashes every kept copy,
  shows it.

## Ending, and what follows

- Sessions end on Stop, or when dormant and stale for three days. At launch an unchanged copy comes back dormant: unlisted,
  still watched. The launch's look hashes each kept copy, so it runs in the background, and `starting::open` waits for it.
- **The put-back survives the session**: `Sessions::finished` keeps the log entry of each session that ended in this run and
  uploaded something, for the toast's "Put back the original".
- **Two ways back.** A live session uploads its original itself (`Action::PutBackOriginal`, or `Event::PutBackOver` with the
  changed version the person was shown). An ended one, and every log entry, goes through `Operations::undo_edit`.
  Both leave the log entry rolled back: a live session's upload says so (`EditEntry::puts_original_back`).
- **A rollback from the log reaches a live session** through `KeptOriginals::went_back`, whoever started it (the log's
  dialog, MCP). The session moves to a new entry, since a rolled-back one takes no more saves; its copy follows, unless it
  holds an unsent edit.
- **A pane hears of a version that somebody else made** (`ServerPlace::tell_panes_if_new`) when an upload, a fetch, or a
  put-back's look meets it: nothing watches most servers, so its row would keep the old size and date.
- **Housekeeping** (`Host::keep_house`) sleeps until the next original or dormant session is due, an hour at most: a laptop
  that slept through the date notices then. It says `OriginalNoLongerKept` on expired entries.

## The server comes back

`VolumeManager::on_volume_arrival` covers a new registration and a reconnect in place, and tells every session of that
volume. `Effect::AwaitServer` also asks once by itself after three seconds, for a server that came back before the session
waited. If nobody answers then, what goes on depends on who'd say that it's back (`ServerPlace::says_when_its_back`):

- **A volume that reads as disconnected** announces its return, so the session asks no more.
- **One that reads as live, or has no connection to speak of** (a phone over MTP, a local disk, a WebDAV or S3 server that
  timed out) announces nothing, so the session asks again every 30 seconds.
- **One that's gone from the registry** (an unplugged phone) comes back as an arrival, so the session looks it up afresh each
  time and stops there.

Only a session that still waits asks (`Session::awaits_server`). "Upload now" on its row asks right away.

## Another place under the same name

A NAS can answer before its disks are up, and another box can take over its name. During a save, the write engine holds
the share to its place (`crates/cmdr-smb/DETAILS.md` § "Is it still the same share?"). Between two saves nothing holds
it, which can be days, and a look compares only size and date. So a session knows its place:

- `Volume::place_now` gives a `PlaceLook` where the volume tells (SMB alone does). `Kept::place` keeps it on disk, and
  every look, read, and landed save refreshes it (`Event::PlaceSeen`), since people go on working in the share.
- **Every write asks first**: `SaveBack::place` and `save_beside`'s `in_place`, inside the operation, ❗ once it holds the
  volume. A put-back from the log asks in `put_back.rs` too, about the place its question was about.
- **So does every undo of an edit**, in the engine itself (`rollback/edited_file.rs`), since the history's Roll back, an
  agent's, and `undo_operations` come by no other way. It asks the session (`KeptOriginals::place_of`): one that's live,
  dormant, or ended in this run knows. What the undo leaves the place known by goes back to the sessions (`went_back`).
- **Every look and read asks behind it** (`server::look`), whatever it found: a file that's gone or changed over there
  is no news of ours. Another place answers `ServerAway`, so the session waits. ❌ Never `Gone`, never a conflict.
- Nothing says when the right place is back behind a connection that never dropped, so the waiting session asks again
  every 30 seconds (`Actor::await_server`).
- Over one unbroken connection it's the same place whatever happened to its names (`OneConnection`).
- ❗ **Every landing tells the others** (`Host::place_moved`). A staged save gives its file a new number, and the place is
  told by the numbers in the share's top folder, half of which have to stay. With three files open in a small folder, two
  saves would make the share another one to the third session, for good, once the idle connection ended. A session takes
  such news only if it knew the same place (`PlaceMoved::is_of`), ❌ never by the volume's id alone: another server may have
  answered for a while, with a file open there too. Among looks that cross, the latest counts (`SaveLanded::place_seen_at`).
- **Colleagues' saves do the same, and nobody tells of those.** So a wait whose volume answers from somewhere else has a state
  of its own, `Status::Unrecognized`, with a button by which the person says it's their server (`Action::AcceptPlace`). ❗ That
  accepts the very look they were shown (`PlaceNow::Another` carries it), ❌ and nothing ever does by itself. **It's said of the
  server, so `Host::accept_place` hands it on** to every save that waits on the volume, knew the same place, and was shown that
  same look, or nothing yet. ❌ Not to one that knows another server, or was shown something else, and an open file with nothing
  to send asks for itself once it has.
  The upload then goes on, and the file there still has to be the one last read or written. **Why not a laxer
  `TopFolder::compare`**: it also decides whether a move carries on and deletes its originals.

**An edit whose session ended in an earlier run knows no place** (Decision/Why). Its log entry could keep one, and doesn't:
the numbers go stale with every save anybody makes there, so within days a kept look would refuse the right server, with
no session left to say yes in, and a durable log would hold the names in a person's top folder for it. What guards such an
undo is the file (`crates/cmdr-operation-log/DETAILS.md` § "An edit puts its kept original back"): its size and its date to
the second have to be what the last save left. It's a small window too, since the original goes four hours after the session.

Not covered: a share that can't be told from another even at the open (an empty top folder with a number every file
system gives, a server that numbers nothing) isn't held to anything. And a top folder that won't list shows nothing to
say yes to, so there the row only waits.

## Notifications

The frontend words and posts them (`apps/desktop/src/lib/notifications/`), on `remote-edit-notice`.

**A click has no event.** Cmdr posts through `NSUserNotificationCenter` on macOS and fire-and-forget toasts elsewhere, and
neither tells the app about a click; it brings Cmdr to the front. So a notice that goes out while the main window isn't in
front is remembered, and the next focus asks for the list (`remote-edit-list-requested`), if the file still needs somebody.
Coming back another way opens the list too.

## Quitting

Unsent edits join the quit gate (`../quit/DETAILS.md` § "What counts as blocking the quit"). A running save counts as an
unsent edit, ❌ never as an operation that would be lost. The countdown, an unattended quit, and MCP's confirm keep the edits.

A session in the middle of something slow (a big hash, the Trash) hears of the quit late, so one that hasn't heard counts as
busy (`Host::is_busy`), or "Upload and quit" would leave without its edit. One that never answers holds the quit until the
gate's own limit (`quit::UPLOADS`) or "quit now", and its edit is on disk for the next launch.

## "Delete all Cmdr data"

The folder of working copies goes with the data folder, so `Host::let_go_for_wipe` makes sure that nothing in it is
somebody's only copy:

1. Wait for the launch's look at the kept copies, and hold every open until the wipe is decided (`Host::opens`).
2. Every session reads its copy again (`Event::LookNow`), since a watcher may not have reported a save. Anything unsent, or
   a session that doesn't answer: `EditsNotUploaded`. The person uploads or trashes those first, by name, in the list.
3. Leftovers without a session can't be uploaded and may hold an edit, so they go to the Trash. If it won't take one:
   `EditsNotUploaded`.
4. Every session ends if it's saved (`Event::EndIfSaved`), with the usual last hash.
5. The disk has the last word: any folder that's left, or a parent nobody can read, is `EditsLeft`, with the folder's path,
   since no list shows it. This one is asked with editing off too.

A refused wipe leaves editing as it was, except that clean sessions may have ended when only step 4 or 5 said no. Once it's
through, nothing opens any more in this run, and the originals go.

## Limits

- **A saved server moved to a new address** (`server_move.rs`) has a new volume id. A session on the old one stays
  `waiting`. The copy is safe, and opening the file at its new place starts a session of its own.
- **An app that saves elsewhere** ("Save as…" out of the folder) is out of reach.
- **Linux** has no mark for downloaded files that anything heeds.
- ❗ **A file's path is read back with `read_on_volume`**, ❌ never `AppPathBuf::from_wire`, which takes this computer's own
  kind of path alone: on Windows a phone's `/DCIM/a.jpg` is none, and every file on one read as "the server is away".
