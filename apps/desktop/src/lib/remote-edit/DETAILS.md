# Files being edited on servers and in zips: details

Must-knows and the module map: `CLAUDE.md`.

## Opening

Which rows open this way is `row-capabilities.ts::workingCopyVolumeOf`: the volume's `opensByWorkingCopy` (Rust's
answer), for a real file there or one inside a zip there, and a file inside a zip on this computer. ❗ Asked before any
look at the path: a phone's rows over MTP read `/DCIM/…`, as a local file's would. Rust has the last word, a password
included. A search result's own volume is the snapshot, so its server is found by path, deepest root first. F4
(`editor-open.ts`) and Enter, double-click, and Open (`default-app-open.ts`) then call the same commands as for a local
file, with that volume's id. Those answer “on its way”, and `remote-edit-open-ended` says how it went:

- **An editor got it (F4)**: the report goes through `text-editor`'s own words (a missing chosen app, the one-time
  hint), then “Editing …” explains what a save does, once per session.
- **An app got it (Enter)**: nothing. The person may only want to read; the first save explains itself.
- **The app didn't take it**: the toasts a local file gets, whose “open otherwise” button starts over with the volume.
- **Any other reason**: `notOpenedWords`, one sentence each.

A download shows a toast with progress and Cancel once it lasts 300 ms; past three of them, one toast counts them all.
“Open with” is started in Rust; the same event reports it.

Several selected files with “Enter opens the selection” on: `selection-open.ts` sends a server's files along with the
rest, and Rust gives each a working copy. What's known before a download (a rule's missing app) is in that press's one
message; what only the copy shows (a program, which a selection never starts) comes with its `remote-edit-open-ended`.
View in app (⌥F3) without a View rule is Open in app, so it opens a working copy too.

## Words for each place

`place` (server, device, or zip) comes with every list, notice, and check. **Decision**: a sentence per place
(`place-words.ts`) rather than a `select` in one, and only where the plain one would be untrue. **Why**: most sentences
hold everywhere, and a translator gets plain sentences where a `select` over place, platform, and count would be a
puzzle. What a mixed crowd reads (the corner item, the settings, several kept edits, leftovers) says “saved back”. The
quit question does too, but for its main button: “Upload and quit”, or “Save back and quit” with a file in a zip.

## A server that looks different

`unrecognized` is a wait only a person can end sooner: something else answers at the server's address, or the same
server after most of its top folder changed (`apps/desktop/src-tauri/src/remote_edit/DETAILS.md` § "Another place under
the same name"). “It's my server” sends the `place` id the row showed, and the backend accepts it for every file that
waits for that server. **Decision**: it's a secondary button, and the corner item says “Edits not saved back”. **Why**:
a primary one reads as the recommended answer, and only the person knows.

## From lists to news

The backend sends the whole list on every change, and `editNews` compares two. The first list of a window is where
things stand, so only saves kept from the last run are said for it. An answer's end shows only in a later list: the wish
remembers what was asked, whether the file has moved since, and when the server last got a save, so the “On the server
since …” it started from can't pass for its end. A conflict or a refusal on the way calls the wish off; the row says the
rest.

Rust says whether there's an original to put back and an upload it would undo (`canPutBack`). A stop that uploads first
offers it too, since that upload may be the file's first and its list never comes.

A copy that was replaced (“Use the server’s version”, “Put back the original”) says to reopen the file in the app
(`withReopenAdvice`): many apps go on showing the old text, and saving that would send it back.

`serverName` is `null` while a server is away, which is when its name matters most, so the last one is remembered, and
the volume list answers after that.

## Putting the original back

One flow for the list, the “Stopped editing” toast, and the operation log's “Roll back” on an `edit` entry
(`operation-log/OperationLogDialog.svelte`, which asks this question in place of its own): look, ask with what's there,
confirm that check. “Changed again” asks once more with the new facts. Closing the dialog after a yes doesn't stop it; a
toast says how it ended. A rollback an agent or a tool asks for keeps the generic confirmation, whose promise (“if
someone changed the file, Cmdr leaves it alone”) is the engine's own guard.

## Comparing

Both files have the same name, so `compareVersions` tells the compare window whose version each side is
(`CompareWindowInput.version`), and every name there says it (`apps/desktop/src/routes/compare/compare-versions.ts`).

## The corner item and its list

- **Uploading shows after 700 ms**: a small file is up before the word could be read, and the item would flicker with
  every save.
- **The list is a `Popover`**, whose trap and Escape are the primitive's. While it's open, `+page.svelte` counts it as
  an overlay, so the dialog gate refuses commands behind it.
- **Order**: what needs the person first (`troubleFirst`: conflict, refused, unrecognized, waiting, unsent, the rest),
  settled as the list opens. ❗ It stays while the list is open, or a row would move under somebody's pointer.
- **It opens on the file the corner spoke of** (`chipSpeaksOf`), scrolled into view.
- **Where focus goes after** (`edit-focus.ts`): the list gives it back to the pane, ❌ not to the corner item, which
  answers no pane key. A question that came from a row (`askedFrom`) brings the list back on that row; any other gives
  it to the pane. Over the operation log, the dialog's own restore has done it already.
- **Focus in the list**: the rows are keyed by session and the buttons by action, so a live update keeps both. When the
  focused button itself goes, the list moves focus within that row, else to the first control.
- **`remoteEdits.show`** (palette) is the keyboard's way in, since `Tab` is the pane switch. With nothing listed it says
  so, or brings the leftovers' toast back.
- **Leftovers** (`orphans`) have no server to name, so no row: a lasting toast, one at a time, since a stack full of
  lasting toasts drops new ones.

## Notices

`remote-edit-notice` becomes a system notification through `sendMacosNotification`. A click can't reach the page, so the
backend asks for the list with `remote-edit-list-requested` once the person is back. Over an open dialog that request is
dropped: the list would take its focus, and the corner item says the same.

## Quitting

The quit prompt words unsent edits beside running operations: `apps/desktop/src/lib/quit/DETAILS.md`.

## Looking at every state

- Debug > Components > “Files being edited” (`/dev/components`, any browser): the corner texts, a row in every state
  (`edit-fixtures.ts`), and a button per toast.
- Debug > Soft dialogs: `remote-edit-conflict`, `remote-edit-stop`, `remote-edit-put-back`, `quit-confirmation`.

## Testing

- `edit-words.test.ts`, `edit-news.test.ts`: the pure halves, exhaustive over the wire's enums.
- `remote-edit-host.test.ts`: lists in, toasts and commands out, with the backend mocked.
- `remote-edit-ui.a11y.test.ts`: focus, Return, Escape, and axe over the mounted pieces.
