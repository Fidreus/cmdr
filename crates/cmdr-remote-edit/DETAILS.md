# cmdr-remote-edit: details

Must-knows live in `CLAUDE.md`. The feature's rules and pieces: getcmdr/cmdr#2577.

## The reducer

`Session::step(event, now, settings)` answers with the next session and the effects, in order. Two things go on at once,
and `Editing` keeps them apart:

- **The working copy**: `settling` (a quiet period runs), `noticing` (a read runs), `copy` (the newest content seen).
- **The lane**: the one thing going on with the server or the Trash. Every lane that waits holds the ticket it waits
  for, so "uploading with no upload" can't be written down.

`Status` is derived from both and is never stored. The person's own wishes sit beside them: `goal` (stop once saved,
stop and trash), `hold` (kept from the last run, kept for later), and the file's own `auto_upload`.

**Decision**: `CopyTouched` says nothing about content, and the read comes after the quiet period. **Why**: a save is
noticed by content, and hashing a 200 MB file on every file event would cost more than uploading it.

**A touch is not a save**, so nothing says one until the read does: `Status` and `has_unsent` stay what the books say
through the quiet period, and `Settling` is only for a copy that's known to hold a newer save. `may_have_unsent` counts
the touch too, and guards what could lose a save (a refresh, going stale, the quit). **Why**: opening a file touches its
copy (macOS notes the app in an extended attribute), and the row then claimed a save, and a put-back spoke of unsent
changes that would go to the Trash, where there were none.

**Decision**: one read serves both "is this a save?" and the snapshot to send, when an upload would follow. Otherwise
the read only hashes, so a manual file on a disk without clones isn't copied on every save.

**Decision**: `Session<L>` is generic over the look. **Why**: the look is the write engine's guard (`cmdr-operations`),
which this crate must not link, and the reducer only carries it from the answer that read it to the upload it guards. A
type parameter keeps that typed on the host's side, and a stored JSON value would let any value pass as a look. The cost
is an `<L>` on the event, effect, and status types.

**Decision**: an interruption counts when the upload answers `Canceled`, ❌ not when we ask. **Why**: one that landed
all the same is a finished upload, which resets the count.

**An upload canceled from outside** (the queue window) answers `Canceled` though the session asked for nothing. It's the
person's doing, so the edit is held (`KeptForLater`) until they upload it or save again.

**A newer save during an upload the person started** waits for it. After it lands, the save goes up by itself if the
file is on automatic, and shows as unsent if it's manual.

**A save that empties the file** isn't sent by itself (`UnsentReason::Emptied`). **Why**: many editors empty the file
and then write it, and on a full disk the first half is all that happens. The gate is in one place, right before an
edit's upload (`Run::prepared`), so it holds for automatic uploads, a quit, a stop, and "Upload now" alike. The person
sends it by asking again with that shown. It also doesn't interrupt the upload of the save before it, and if that one
doesn't land, its snapshot stays: a launch asks about the two (`CopyEmptied`), and an ending sends it to the Trash.

**The wait for quiet is capped** at ten seconds from the first touch no read has covered (`LONGEST_SETTLING`), so an app
that never stops saving still gets its file uploaded. The price: such a snapshot may catch the app in the middle of a
write. It counts for the interruption rule like any save, so slow uploads still end in manual.

**Save mine as a copy** moves the session to the new file: the person's app still has the copy open, so later saves have
to go somewhere, and the old file is someone else's version now. The old original is released for the old entry's undo,
and the new file has none (`Gone`).

**Another place at the server's address** (`Event::AnotherPlace`, while the lane waits) shows as `Status::Unrecognized`
and changes nothing else, but for one notification as it turns up: the person is in their editor. `Action::AcceptPlace`
names what the person was shown, puts that very look in `Kept::place`, and sends the waiting job under the look it had.
❌ A place that answers since isn't covered by the yes.

**A zip that's gone** (`Refusal::ZipGone`, for a file inside one) isn't a file that's gone: there's nothing to save a
copy beside, so only `UploadNow` looks again.

**A file gone from the server** leaves two ways on: `UploadNow` looks again, and `SaveAsNewFile` uploads the edit as a
"(my edit)" copy. The session follows it the same way. Picking a free name is the write engine's.

**Opened again** (`Event::Reopened`): one session per server file, so a second open lands here. A clean copy with a
newer version on the server is refreshed first (`ReloadFor::Reopen`); anything unsent, or in a conflict, opens as it is
and shows. A refreshed or dormant copy starts a new log entry with an original of its own: undoing the edit must not
reach back past someone else's version, or to a version from days ago. `KeepOriginal` names the hash it has to hold,
since the person's app may be saving in the copy at that very moment.

**A touch nobody has read stands in the way of neither** a refresh nor the copy following a rollback
(`Editing::is_at_rest`). **Why**: any question about an edit has every copy checked, which touches them all where no
stamp says better, so for a second each file read as maybe unsent, came up as it was days ago, and its save met a
conflict. What keeps a save safe is the swap: it names what the copy held, and one that holds anything else stays.

**Undone elsewhere** (`Event::UndoneElsewhere`): the operation log put the original back. A rolled-back entry takes no
more saves, so the session moves to a new one, original included. The copy follows if it's clean; an unsent edit is
held, whatever was going on: a server check, a wait, a stop that would upload first.

**Put back the original** uploads the original first, then replaces the working copy, whose content goes to the Trash.
If the copy can't be replaced, the edit is held (`KeptForLater`), or automatic upload would undo the put-back.

**Which edit may go to the Trash** is settled when the person says so, by its hash, and travels with the effect
(`ReloadCopy::instead_of`, `EndHow::TrashEdit`). **Why**: an answer can take hours (a put-back waits for its server),
and the person's app goes on saving. A copy that holds anything else stays: a refresh opens it as it is, a put-back and
a stop keep it as unsent (`KeptForLater`), and "Use the server's version" asks again. A stop in the quiet second reads
the copy first, since the save that's still unread is the one the person means.

## When a session ends

On Stop, or by going stale. `Listing` says which can happen:

- `Listed`: ends on Stop alone.
- `FromFirstSave`: opened in this run with Enter or "Open with", and not saved yet. Never stale in this run, since its
  original would be gone by the first save.
- `Dormant { since }`: a launch found nothing unsent. It keeps its folder and its watch, because the person's app may
  still have the copy open, and its next save lists it. With no save for three days (`STALE_AFTER`) it ends, at a launch
  or on `Event::TimeWentBy`, after the usual last hash. `since` survives further launches.

**Decision**: a dormant session's original counts as released, so its hours start when the session goes dormant and
aren't started again when it ends. A save after they're up has nothing to put back, which the state says (`Gone`).

A dormant session's copy can be days older than the server's file. Its next save meets that as a conflict, and opening
the file again refreshes it.

## Our own bytes, or someone else's

Before an upload starts, its hash goes into `maybe_landed`, on disk. `Landed` clears the list; `Canceled`, `Refused`,
and `OriginalChanged` take that hash out again; a cut connection or a crash leaves it. When a later upload meets a
changed file while the list isn't empty, the session asks the host to read the server file (`CheckServer`) before it
calls that a conflict. Bytes in the list, or equal to the last synced content or the working copy, are ours: the look is
refreshed and the newest save goes on. `taking_servers` does the same for a crash while the copy was being replaced by
the server's.

What can't be known:

- **Who wrote identical bytes.** Someone else's save of exactly what we sent reads as ours. Nothing of theirs is lost.
- **Our landing, once someone saved over it.** That's a conflict, and rightly so.
- **A new file whose upload was cut off** ("save mine as a copy", or a file that was gone). It isn't checked for, so
  trying again may leave a second one under the next name.
- **The log entry and owner change of a landing nobody heard of.** The engine's journal has to stand on its own.
- **More than 16 cut-off uploads of different content in a row**: the oldest is forgotten, and at worst reads as a
  conflict.

The check costs a download of the file, which is why a plain conflict doesn't run it.

## What a crash leaves

- **During the download**: the record says `opening`. The folder goes; no app was started.
- **Between the download and the record**: an orphan. The host starts the app only once the record that knows of the
  copy is on disk, so nobody edited it, but a record that says `opening` can't prove that, and nothing is removed on a
  guess.
- **Between a save and its snapshot, or the snapshot and its upload**: the copy differs from `synced`. Kept as unsent. A
  snapshot of what the copy holds is cleared; one the copy moved past is kept in `older/`.
- **During an upload, or between landing and the record**: `maybe_landed` isn't empty, so it's kept as unsent even where
  the bytes made it. The next upload finds out.
- **While the copy was being replaced**: what it held is in the Trash. If the copy is missing, the session ends, unless
  a snapshot of an unsent edit is there.
- **While ending**: the record goes last, so what's left is a session with a missing copy, which ends.

`SessionStore::found_at_launch` turns each into a `Found`. An `Orphan` is a folder with files that may hold an edit and
no session to say where they belong: no record, a broken one (renamed to `record.unreadable-N.json`), one a newer build
wrote (nothing is touched), a missing or emptied copy with an unsent snapshot, or files that can't be read now. Orphans
come back at every launch until the person decides: `files` is what to show in the file manager, and `trash_orphan`
moves them to the Trash and removes the folder.

A power cut can leave an editor's half-written file as the newest save. An empty copy beside a snapshot with something
in it is a question for the person (`CopyEmptied`). A cut-off one can't be told from a real save, so the snapshot of the
save before it stays in `older/`, under the file's own name, unless the copy or the server has the same bytes. It goes
to the Trash when the session ends.

## What the host owes

- Run a step's effects in order, and one session's one after another where they touch the same files. An upload, a
  check, a download, and a timer run beside them.
- ❗ Have the record that knows of the copy on disk before any app gets it. If it can't be written, the open didn't
  work: `OpenAnswer::NotOpened`.
- Answer each ticket exactly once. An upload asked to cancel still answers, and `Canceled` means the server file is
  certainly untouched; when that isn't certain, it's `ServerAway`.
- While a session waits (`Session::awaits_server`), say with `AnotherPlace` what answers in its server's stead, and
  `None` once nobody does.
- `AwaitServer` answers at once if the server can be reached now, or a reconnect that came first would be missed.
- `ServerChecked` and `Opened` carry the look of the very read that produced the hash.
- Keep `Trash` answers honest: `Err` means the file is still where it was.
- Keep one `SessionStore` root per app instance, and call `found_at_launch` before opening anything.
- Expire originals (`Originals::expire`) with the log entries of every session that isn't dormant, found ones included,
  and tell a dormant session `OriginalGone` when its own is in `removed`.
- Read the copy before a `Reopened` or an `UndoneElsewhere`, so a save the watcher hasn't told of is known by then.
- Watch dormant sessions, and send `TimeWentBy` now and then, at the latest at `goes_stale_at`.
- Once the watch of a found session is on, send one `CopyTouched`, for a save between the launch's hash and the watch.

## The disk

Layout: `store.rs`'s header. The working copy has a folder of its own so a server file called `record.json` can't meet
the record, and so what a person saved beside it ("Save as…") is told from ours: `end` sends those to the Trash too, OS
junk files aside. A server's file can be named like one (`._site.conf`, `Thumbs.db`), so the session's own name is never
taken for junk, and in a folder without a readable record nothing is.

- **`replace_copy` never renames over the copy**: an editor may save between the Trash and the rename. That save stays
  in place, and the session hears that the copy differs.
- **Between `end`'s last hash and the removal** there's a gap of about a millisecond in which a save would be lost.
- **Names**: the server's own name stays wherever the disk takes it. `:` always becomes `_`, since Finder shows it as
  `/` and Windows opens a stream with it. A cut name leaves room for the names editors make from it.
- **Originals** are a file per log entry and an `.ended` marker with the time. One with neither a session in use nor a
  marker (a crash) gets its hours from the moment it's found, and so does one whose marker lies in the future.
- **The temp folder may be shared** (`/tmp` on Linux): a link, or a folder of someone else's, is refused, and the
  original counts as gone.

## The boundary

The root exports the reducer's vocabulary, the two stores, and the ids. Everything is a root promise; there's no public
module. The record type stays inside: a host saves and restores sessions through the store alone. `cmdr-operations` and
`cmdr-operation-log` are ❌ no dependencies: the host maps their outcomes and ids.
