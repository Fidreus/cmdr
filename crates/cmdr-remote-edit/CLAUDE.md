# cmdr-remote-edit

Editing a server's file in the person's own app (#2577): what one editing session is, what each event does to it, and
what it keeps on disk. No Tauri, network, clock, watcher, or Trash: the host brings those, runs the effects, and answers
with events.

## Module map

- `session/`: `mod.rs` is `Session`, its `step` and questions; `vocabulary.rs` the events, effects, and `Status`;
  `editing.rs` the state, `src/session/editing/rules.rs` the rules (`rules/` holds reopening, replacing the copy, and
  ending). `safety_proptest.rs` holds the promises, `session_test.rs` each rule as a story.
- `store.rs`: `SessionStore`: the folders, the record, snapshots, ending, and what a launch finds.
- `originals.rs`: the versions first opened, for undo, in a temp folder.
- `local_name.rs`: a server name this disk can hold.

## Must-knows

- ❗ **An edit the server doesn't have stays on disk or goes to the Trash.** ❌ No handler, launch step, or timer may
  remove a working copy but `SessionStore::end`, which hashes it one last time, and `replace_copy`.
- ❗ **What goes to the Trash is the very version a person was asked about**, named by its hash when they answered. ❌
  Never "whatever the copy holds by now": a later save is another edit.
- ❗ **The server file is only replaced under a look**: the last one we read or wrote, or the one a person was shown. A
  conflict's answer names the conflict, so a stale dialog changes nothing.
- ❗ **`Kept::place` changes by `PlaceSeen` or a person's `AcceptPlace`**, which names what they were shown. ❌ Never
  take a place that `AnotherPlace` speaks of by yourself.
- **`decide` runs after every event** and starts what the facts call for. A handler changes facts and leaves the lane
  `Idle`; ❌ it never starts an automatic upload itself.
- ❗ **`has_unsent` is what a person may be told; `may_have_unsent` guards what could lose a save.** ❌ Never swap them.
- **Leave `Lane::Uploading` only on its answer**, canceled or not: until then nobody knows what the server holds.
- **`maybe_landed` is written before an upload starts** and is what tells our own bytes from someone else's after a
  crash or a cut connection. Only a certain "it didn't land" takes a hash out.
- **`SaveRecord` comes by itself**, first, whenever a `Kept` field changed. A new fact that must outlive a crash goes in
  `Kept`.
- ❗ **`Kept`, `Opening`, `Listing`, and `OriginalState` are the record's format.** A new field needs
  `#[serde(default)]`; a changed meaning needs a higher `VERSION`, which older builds then leave alone.
- **Only Stop ends a listed session.** A launch puts one with nothing unsent to sleep (`Listing::Dormant`, still
  watched); it ends after three days without a save.
- **The host answers every ticket exactly once** and runs one session's effects in order. `DETAILS.md` § "What the host
  owes".
- A change to `rules.rs` gets a long run of the properties (command in `safety_proptest.rs`).

Why, the crash table, and what can't be known: `DETAILS.md`. Read it before any non-trivial work here.
