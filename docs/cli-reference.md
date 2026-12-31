# The `cmdr` command

What each `cmdr <verb>` takes, answers, and ends with. The rules behind it, and why:
`docs/specs/cli-output-contract.md`.

**The verbs are off in release builds for now.** Until a release turns them on, set `CMDR_CLI_VERBS=1` for the command.
Without it every first word is a path, and `cmdr copy` opens something named `copy`. A dev build has them on.

## In short

```sh
cmdr list ~/docs --json              # ask, and get one line of JSON
cmdr copy a.txt ~/out && rm a.txt    # `rm` runs only when all of the copy is done
cmdr copy big ~/out --no-wait        # start the job, and go on
cmdr jobs                            # what's running and what's done
cmdr copy --help                     # what one verb takes
```

- **Cmdr does the work.** `cmdr` starts it with no window if it isn't running (macOS), and "MCP server" has to be on in
  Settings > AI.
- **A person confirms changes.** Cmdr asks in its window about a copy, move, trash, rename, compress, or extract, and
  the command waits for the answer, for up to five minutes. No flag answers for them.
- **A change waits until it's done**, as `cp` does. Its progress goes to stderr.
- **Ctrl-C cancels the job.** What had arrived stays, and nothing is rolled back. A closed terminal or a `kill` leaves
  the job going.
- **`cmdr completions <shell>`** prints completions for zsh, bash, fish, or PowerShell. `cmdr completions --help` says
  how to load them.

## In a script

- **Always pass `--json`.** stdout then has exactly one JSON object and a newline, a refusal included:
  `{ "refusal": "<token>", "message": "…" }`. Branch on the exit code and on `refusal`, never on a sentence. It also
  keeps you safe with a Cmdr from before the verbs: that one reads every word as a path to open and ends with 0, and
  refuses the line (2) once it has an option it doesn't know.
- **Read any exit code you don't know as "not done".** New codes, verbs, flags, JSON fields, and tokens may come.
- **To open a path, write `cmdr ./docs`, an absolute path, or `cmdr -- docs`.** The first word decides by the list of
  verbs alone, never by what's in the folder.
- **After `--`, every word is a name.** A flag's value that starts with a dash needs `=`: `--name=-x`.
- **An empty word is refused** wherever it stands, since it's most often a variable nobody set.
- **A relative path starts from the shell's folder.** Beside `--volume-id`, a path has to be whole.

## Options every verb has

- `--json`: print the answer as one line of JSON, a refusal too.
- `--jsonl`: print a line of JSON for each thing that happens (`started`, `progress`, and last `end`, with `exit` and
  `answer`). Skip an `event` you don't know.
- `--params <json>`: everything the verb takes as one JSON object, or `-` to read it from stdin. The names are the ones
  in brackets below, or the word itself where there are none. No other argument or option of the verb goes beside it,
  and paths in it have to be whole or start with `~/`. A name that isn't listed for the verb is refused. It can say what
  no flag can, like many renames at once:

  ```sh
  cmdr rename --json --params '{ "renames": [{ "path": "~/a.txt", "newName": "b.txt" }, { "path": "~/c.txt", "newName": "d.txt" }] }'
  ```

- `--help`: show what the verb takes.

## Exit codes

- **0**: done, all of it. With `--no-wait`: begun.
- **1**: something broke inside Cmdr.
- **2**: the command line is wrong, and nothing happened. `paramsNotJson` means that `--params` holds no JSON object.
- **3**: Cmdr refused, and nothing changed. Every token that's in no other list has this code.
- **4**: this program isn't allowed to.
- **5**: it takes a person's yes, and none came.
- **6**: it isn't there, or can't be read.
- **7**: Cmdr can't be reached, or is too old.
- **9**: it ended, and not everything was done: something was left out, or the job was canceled, stopped, or undone
  since.
- **10**: it isn't over: `--timeout` ran out, or the job waits for someone. It goes on, and `cmdr job <id> --wait` picks
  it up.
- **11**: nobody knows if it happened. Look before you try again.
- **130**: Ctrl-C ended it.

## When Cmdr can't be reached

All of these end with 7, and `message` says what to do:

- `notAcceptingAgents`: Cmdr runs, and "MCP server" is off in Settings > AI. Or it was updated and not reopened yet,
  which matters only where the path of its data folder is very long.
- `cmdrNotFound`, `cmdrDidNotStart`: Cmdr isn't running, and couldn't be started from here.
- `cmdrNotRunning`: the same, or it runs with "MCP server" off. A copy of the command outside `Cmdr.app` can't tell.
- `socketBlocked`: the system kept the command from Cmdr's socket, most often a sandbox around the shell. The message
  names the address to allow.
- `cmdrTooOld`: the Cmdr that runs is older than the command. Quit and reopen it.
- `cmdrNotResponding`, `couldNotConnect`: Cmdr hangs, or something else answered.
- `addressTooLong`, `noDataDir`: there's no address to look at. Rare, and only on Linux or with no `HOME`.

A connection that breaks after the question went out is `outcomeUnknown` (11).

<!-- verbs: from crates/cmdr-cli/src/verbs.json, by the test in reference.rs beside it -->

## Verbs that read

### `cmdr importance`

Explain one folder's importance score.

```sh
# cmdr importance <path> [options]
cmdr importance ~/projects
```

- `<path>`: The folder to explain.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for a path on a connected volume.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr job`

Say how a job is going, or how it ended.

```sh
# cmdr job <operation-id> [options]
cmdr job 01a2ba38-f07d-712f-b3cc-9418dc0b34bd --wait --timeout 60
```

- `<operation-id>` (`operationId`): The job's id, as cmdr jobs or the command that started it gives it.
- `--wait`: Stay until the job is over.
- `--timeout <seconds>`: With --wait: stay this long at most, then end with 10.

Ends with 0 only once all of the job is done, 9 when it ended with something left, and 10 while it isn't over.

### `cmdr job-items`

List what a job did to each item.

```sh
# cmdr job-items <operation-id> [options]
cmdr job-items 01a2ba38-f07d-712f-b3cc-9418dc0b34bd --limit 50
```

- `<operation-id>` (`operationId`): The job's id, as cmdr jobs gives it.
- `--limit <number>`: Default 200, max 1000; a page may come back shorter, with returned, total, and truncated; use
  offset for the rest.
- `--offset <number>`: How many to skip. A page that's cut says where to go on.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr jobs`

List file jobs, newest first, with filters.

```sh
# cmdr jobs [options]
cmdr jobs --kind copy --limit 10
```

- `--since <number>`: Start time at or after this (Unix seconds, as startedAt is).
- `--until <number>`: Start time at or before this (Unix seconds, as startedAt is).
- `--name <text>`: Item name to match (case- and Unicode-folded), exact or prefix per --name-match; not a substring
  search.
- `--name-match <exact|prefix>` (`nameMatch`): Default prefix.
- `--kind <text>`: One of copy, move, delete, trash, rename, createFolder, createFile, archiveEdit, tag, attributes,
  edit.
- `--initiator <user|aiClient|agent|agentEdited>`
- `--execution-status <queued|running|done|partlyDone|failed|canceled>` (`executionStatus`)
- `--rollback-state <text>` (`rollbackState`): One of notRollbackable, rollbackable, rollingBack, rolledBack,
  partiallyRolledBack.
- `--limit <number>`: Default 50, max 1000; a page may come back shorter, with returned, total, and truncated; use
  offset for the rest.
- `--offset <number>`: How many to skip. A page that's cut says where to go on.
- `--exact`: Adds exact bytes and timestamps to rounded sizes and dates.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr list`

List a folder.

```sh
# cmdr list [<path>] [options]
cmdr list ~/docs --sort-by size --limit 20
```

- `<path>`: The folder to list. Without it, the one you're in.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for a path on a connected volume.
- `--sort-by <name|size|modified>` (`sortBy`): size ranks files and folders together by space used (a folder by its
  recursive total). Default name.
- `--order <asc|desc>`: Default desc for size and modified, asc for name.
- `--limit <number>`: Default 50, max 1000; a page may come back shorter to fit one result.
- `--offset <number>`: How many to skip. A page that's cut says where to go on.
- `--type <file|dir>`: Only files or only folders; omit for both.
- `--exact`: Adds exact bytes and timestamps to rounded sizes and dates.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr ocr`

Read the recognized text and tags for given images.

```sh
# cmdr ocr <paths>... [options]
cmdr ocr scan.png receipt.jpg
```

- `<paths>`: The images, 200 at most.
- `--volume-id <text>` (`volumeId`): One volume id (see cmdr volumes); omit for every indexed local and SMB volume.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr read`

Read inside files: metadata, text windows, PDF text, spreadsheet rows, archive entries, image facts.

```sh
# cmdr read <paths>... [options]
cmdr read report.pdf --find-query total
```

- `<paths>`: The files to read, 200 at most.
- `--start-line <number>` (`startLine`): Text: first window line; spreadsheet: first row (1-based, default 1).
- `--start-char <number>` (`startChar`): Text: first character within --start-line, to read on in a cut line from cutAt
  (default 1).
- `--max-lines <number>` (`maxLines`): Text: window lines; spreadsheet: rows (default 200).
- `--sheet <text>`: Spreadsheet: the sheet to read or search, from its sheets (default: the first one, or all for find).
- `--find-query <text>` (`find.query`)
- `--find-regex` (`find.regex`)
- `--find-case-sensitive` (`find.caseSensitive`)
- `--page-start <number>` (`pageStart`): PDF: first page to read (default 1).
- `--max-pages <number>` (`maxPages`): PDF: pages to read (default 3).
- `--fields <text>`, as often as needed: Images and --photo-dates entries: keep only these EXIF keys (default: all on an
  image, the date alone on an entry). One of dateTaken, cameraMake, cameraModel, lens, orientation, exposureTime,
  fNumber, iso, focalLength, gps.
- `--offset <number>`: Archive: entries or name matches to skip; resume with offset + returned.
- `--photo-dates` (`photoDates`): An archive, or a folder inside one: date every photo and video under it in one call: a
  camera name's date and time, else its EXIF, else a messaging app's day-only name (the day it arrived), with a count
  per day. Never GPS unless fields names it.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr search`

Find files and folders across one drive by name, size, date, or type.

```sh
# cmdr search [<pattern>] [options]
cmdr search '*.pdf' --scope ~/docs --size-min '1 MB'
```

- `<pattern>`: Glob or regex filename pattern (for example, "\*.pdf", "report\*")
- `--pattern-type <glob|regex>` (`patternType`): Pattern type. Default: glob
- `--size-min <text>` (`sizeMin`): Minimum file size, human-readable (for example, "1 MB", "500 KiB")
- `--size-max <text>` (`sizeMax`): Maximum file size, human-readable
- `--modified-after <text>` (`modifiedAfter`): ISO date, for example "2025-01-01": files modified on or after the start
  of that day in the user's local time zone
- `--modified-before <text>` (`modifiedBefore`): ISO date: files modified before the start of that day in the user's
  local time zone
- `--type <file|dir>`: Filter by type. Omit for both.
- `--tags <text>`, as often as needed: Finder tags by name (for example "Red"): a match carries any of them. Mac drives
  only.
- `--scope <text>`: Scope string: comma-separated paths, ! for excludes (for example, "~/projects, !node_modules"). A
  search covers ONE volume, so every include path must be on the same drive; omit to search the boot volume.
- `--volume-id <text>` (`volumeId`): From cmdr volumes: search its whole root, or the scope's paths on it. Works when
  not connected, from its index.
- `--case-sensitive` (`caseSensitive`): Case-sensitive matching. Default: false on macOS and Windows, true on Linux
- `--exclude-system-dirs` (`excludeSystemDirs`): Skip system, cache, and build folders (node_modules, .git, Caches).
  Default: true.
- `--sort-by <relevance|size|modified>` (`sortBy`): relevance (default), size (biggest first, a folder by its recursive
  total), or modified (newest first).
- `--count-only` (`countOnly`): Answer with the counts and coverage alone, no entries. Default: false.
- `--limit <number>`: Max entries. Default 30, max 200; a page may come back shorter to fit one result.
- `--max-wait-seconds <number>` (`maxWaitSeconds`): Seconds to wait for the walk, 1-120. Default: 20.
- `--exact`: Adds exact bytes and timestamps to rounded sizes and dates.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr size`

Say how big files and folders are, from the drive index.

```sh
# cmdr size <paths>... [options]
cmdr size ~/Downloads ~/Movies
```

- `<paths>`: The files and folders to size, 200 at most.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on connected volumes.

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

### `cmdr volumes`

List every volume with its kind, root, index freshness, and connection state.

```sh
# cmdr volumes [options]
cmdr volumes
```

Ends with 0 once it has the answer, 6 when there's nothing there, and 7 when Cmdr can't be reached.

## Verbs that change something

### `cmdr cancel`

Cancel jobs. What they've done so far stays.

```sh
# cmdr cancel <operation-ids>... [options]
cmdr cancel 01a2ba38-f07d-712f-b3cc-9418dc0b34bd
```

- `<operation-ids>` (`operationIds`): The jobs' ids, as cmdr jobs gives them.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the jobs have stopped, so their files are free after it. Then it ends with 0.

### `cmdr compress`

Pack files and folders into a new zip or 7z archive. A person confirms in Cmdr.

```sh
# cmdr compress <paths>... <destination> [options]
cmdr compress photos notes.txt ~/Desktop/backup.zip
```

- `<paths>`: The files and folders to pack, all on one volume.
- `<destination>`: The new archive's path, ending in .zip or .7z. Nothing may be there yet.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on a connected volume.
- `--destination-volume-id <text>` (`destinationVolumeId`): The archive's volume, when it isn't the sources' own.
- `--format <zip|7z>`: zip or 7z. Needed only when destination has no .zip or .7z ending: it adds one. zip: A zip
  archive. 7z: A 7z archive.
- `--dry-run` (`dryRun`): Answers where the archive would land and what would stay out, and writes nothing.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr connect`

Connect a saved server or share with its stored credentials.

```sh
# cmdr connect <volume-id> [options]
cmdr connect my-nas
```

- `<volume-id>` (`volumeId`): The server's or share's id, as cmdr volumes gives it.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr copy`

Copy files and folders into a folder. A person confirms in Cmdr.

```sh
# cmdr copy <paths>... <destination> [options]
cmdr copy a.txt b.txt ~/out --on-conflict keepBoth --json
```

- `<paths>`: The files and folders to copy, all on one volume.
- `<destination>`: The folder they go in.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on a connected volume.
- `--destination-volume-id <text>` (`destinationVolumeId`): The destination's volume, when it isn't the sources' own.
- `--on-conflict <skip|keepBoth>` (`onConflict`): What a name already taken in the destination gets. Default skip. skip:
  leave the item where it is; the one already at the destination stays (the default). keepBoth: land it under a free "
  (1)" name beside the one already there.
- `--dry-run` (`dryRun`): Answers what would happen (where each item lands, what undo could reverse, any protected
  ground a person would be asked about) and starts nothing.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr create-file`

Create an empty file.

```sh
# cmdr create-file <path> [options]
cmdr create-file ~/notes/today.md
```

- `<path>` (`parent` and `name`): The new file. Its last part is the name, and the folder it goes in has to be there.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for a path on a connected volume.
- `--dry-run` (`dryRun`): Answers where the file would land and whether undo could reverse it, and creates nothing.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr eject`

Eject a disk, unmount a share, or disconnect a phone or server.

```sh
# cmdr eject <volume-id> [options]
cmdr eject usb-stick
```

- `<volume-id>` (`volumeId`): Its id, as cmdr volumes gives it.
- `--scope <volume|disk>`: How much of a physical disk to take down. 'volume' (the default) takes this volume alone
  while its disk keeps others mounted, and the disk with the last one. 'disk' takes every volume on the disk and the
  disk, refusing first with outcome 'heldBeforeEject' when someone is holding one.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr extract`

Extract an archive into a folder. A person confirms in Cmdr.

```sh
# cmdr extract <path> <destination> [options]
cmdr extract photos.zip ~/Pictures/trip
```

- `<path>`: The archive (zip, tar, 7z, and the like), or a folder inside one, like photos.zip/2026.
- `<destination>`: The folder the files land in.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for a path on a connected volume.
- `--destination-volume-id <text>` (`destinationVolumeId`): The destination's volume, when it isn't the archive's own.
- `--on-conflict <skip|keepBoth>` (`onConflict`): What a name already taken in the destination gets. Default skip. skip:
  leave the item where it is; the one already at the destination stays (the default). keepBoth: land it under a free "
  (1)" name beside the one already there.
- `--dry-run` (`dryRun`): Answers what would happen (where each entry lands, what undo could reverse, any protected
  ground a person would be asked about) and starts nothing.
- `--force`: Skips the zip-bomb check and the size and entry limits, for an archive you know is legit. It still stops
  before the destination's free space runs out, and a person still confirms. Default false.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr mkdir`

Create a folder.

```sh
# cmdr mkdir <path> [options]
cmdr mkdir ~/docs/new
```

- `<path>` (`parent` and `name`): The new folder. Its last part is the name, and the folder above it has to be there.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for a path on a connected volume.
- `--dry-run` (`dryRun`): Answers where the folder would land and whether undo could reverse it, and creates nothing.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr move`

Move files and folders into a folder. A person confirms in Cmdr.

```sh
# cmdr move <paths>... <destination> [options]
cmdr move draft.txt ~/archive
```

- `<paths>`: The files and folders to move, all on one volume.
- `<destination>`: The folder they go in.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on a connected volume.
- `--destination-volume-id <text>` (`destinationVolumeId`): The destination's volume, when it isn't the sources' own.
- `--on-conflict <skip|keepBoth>` (`onConflict`): What a name already taken in the destination gets. Default skip. skip:
  leave the item where it is; the one already at the destination stays (the default). keepBoth: land it under a free "
  (1)" name beside the one already there.
- `--dry-run` (`dryRun`): Answers what would happen (where each item lands, what undo could reverse, any protected
  ground a person would be asked about) and starts nothing.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr pause`

Pause a running job.

```sh
# cmdr pause <operation-id> [options]
cmdr pause 01a2ba38-f07d-712f-b3cc-9418dc0b34bd
```

- `<operation-id>` (`operationId`): The job's id, as cmdr jobs gives it.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr pause-all`

Pause every running job.

```sh
# cmdr pause-all [options]
cmdr pause-all
```

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr rename`

Give a file or folder another name in the same folder. A person confirms in Cmdr.

```sh
# cmdr rename <path> <new-name> [options]
cmdr rename draft.txt final.txt
```

- `<path>` (`renames[0].path`): The file or folder to rename.
- `<new-name>` (`renames[0].newName`): Its new name: a name, not a path.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on a connected volume.
- `--dry-run` (`dryRun`): Answers what each rename would do and what undo could reverse, and renames nothing.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr resume`

Go on with a paused job.

```sh
# cmdr resume <operation-id> [options]
cmdr resume 01a2ba38-f07d-712f-b3cc-9418dc0b34bd
```

- `<operation-id>` (`operationId`): The job's id, as cmdr jobs gives it.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr resume-all`

Go on with every paused job.

```sh
# cmdr resume-all [options]
cmdr resume-all
```

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr skip-locked`

Leave the locked items where they are, for a move that asks about them.

```sh
# cmdr skip-locked <operation-id> [options]
cmdr skip-locked 01a2ba38-f07d-712f-b3cc-9418dc0b34bd
```

- `<operation-id>` (`operationId`): The job's id, as cmdr jobs gives it.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr skip-missing`

Go on without the items that are gone, for a job that asks about them.

```sh
# cmdr skip-missing <operation-id> [options]
cmdr skip-missing 01a2ba38-f07d-712f-b3cc-9418dc0b34bd
```

- `<operation-id>` (`operationId`): The job's id, as cmdr jobs gives it.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr start-now`

Start a queued job without waiting for its turn.

```sh
# cmdr start-now <operation-id> [options]
cmdr start-now 01a2ba38-f07d-712f-b3cc-9418dc0b34bd
```

- `<operation-id>` (`operationId`): The job's id, as cmdr jobs gives it.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr tag`

Give files exactly these Finder color tags, by path.

```sh
# cmdr tag <paths>... [options]
cmdr tag report.pdf --colors red --colors blue
```

- `<paths>`: The files to tag: absolute or ~-relative paths, all on one volume.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on a connected volume.
- `--colors <red|orange|yellow|green|blue|purple|gray>`, as often as needed: The Finder colors to set, at least one.
- `--dry-run` (`dryRun`): Answers which files it would tag and whether undo could reverse it, and changes nothing.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

### `cmdr trash`

Move files and folders to the Trash. A person confirms in Cmdr.

```sh
# cmdr trash <paths>... [options]
cmdr trash old.txt
```

- `<paths>`: The files and folders to trash, all on one volume.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on a connected volume.
- `--dry-run` (`dryRun`): Answers what would happen (what undo could reverse, any protected ground a person would be
  asked about) and starts nothing.
- `--no-wait`: End once the job has begun, with 0. It isn't done then: `cmdr job <id> --wait` waits for that.
- `--timeout <seconds>`: Stay this long at most, counted from the job's start, then end with 10. The job goes on.

Stays until the job is over. Ends with 0 only when all of it is done, so what comes after `&&` runs only then; 9 when
something was left out, 10 when it isn't over, and 11 when nobody knows. Ctrl-C cancels the job, and what has arrived
stays.

### `cmdr untag`

Remove every Finder color tag from files, by path.

```sh
# cmdr untag <paths>... [options]
cmdr untag report.pdf
```

- `<paths>`: The files to clear: absolute or ~-relative paths, all on one volume.
- `--volume-id <text>` (`volumeId`): From cmdr volumes or a result's location; omit for paths on a connected volume.
- `--dry-run` (`dryRun`): Answers which files it would tag and whether undo could reverse it, and changes nothing.

Ends with 0 only when all of it is done, so what comes after `&&` runs only then.

## Refusals by exit code

- **2**: `badDate`, `badSize`, `invalidParams`, `invalidValue`, `pathEmpty`, `pathNotAPath`, `pathOffRoot`,
  `pathRelative`, `queryRefused`, `scopeSpansVolumes`, `sourcesSpanVolumes`
- **4**: `agentNotAllowed`, `contentsNotGranted`, `needsGrant`, `outsideGrant`
- **5**: `cancelled`, `changedWhileAsking`, `declined`, `dialogOpen`, `expired`, `needsPerson`, `noWindow`
- **6**: `notControllable`, `parentNotFound`, `sourceUnavailable`, `unknownOperation`, `volumeNotFound`
- **7**: `toolRenamed`, `unknownTool`
- **11**: `timedOut`

<!-- /verbs -->
