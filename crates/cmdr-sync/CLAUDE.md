# cmdr-sync

Synchronize folders (⌘S, Total Commander's "Synchronize dirs", #871): compare two folder trees on any two volumes, plan
an action per pair, check the plan, and keep saved profiles. Tauri-free. The run itself belongs to the write engine
(`cmdr-operations`), and the app hosts the dialog's sessions.

## Module map

- **model.rs**: the shared vocabulary. `SyncTree` (one side's arena) and its builder, `CompareOptions`, `Verdict`,
  `SyncMode`, `PlanAction`, and `SyncPairs` (the pair rows).
- Pure: **classify.rs** (pairing and verdicts, which ⇧F2 shares), **plan.rs** (mode to actions), **guards.rs** (refusals
  and warnings), **profiles.rs** (`sync-profiles.json`'s types and list ops), **view.rs** (the dialog's treegrid).
- Host-only (`cmdr_host`): **walk.rs** (both trees at once), **content.rs** (byte for byte).

## Must-knows

- **The pure half builds for wasm32**: `cmdr-listing` depends on it for ⇧F2, and the browser demo links that. Host-only
  code is gated `cmdr_host`, ❌ never `not(target_family = "wasm")`. Check both:
  `cargo check -p cmdr-listing --target wasm32-unknown-unknown`.
- **A folder one side couldn't read is UNKNOWN, ❌ never empty** (`ChildState::Unreadable`), and so is its subtree: an
  empty answer plans a mirror's deletes against files nobody saw.
- **A run never deletes recursively**: files one by one, each re-checked, then a folder only once it's empty. ❌ No
  whole-folder delete, ever (a hidden file, a skipped child, or a new file would go with it). A COPY recurses only when
  `plan::acts_whole` says so. DETAILS § "Decisions".
- **Every row change obeys `plan::allowed`** (the user's, a cascade's, a pulled folder's); `guards::check` refuses a
  plan that doesn't (`ActionOutsideMode`). A pick the mode can't take climbs the mode ladder (`mode_for_action`) only
  when every row the person changed stays legal. DETAILS § "Picking across modes".
- **Sized for 1M+ entries per side.** ❌ No `String` path or `FileEntry` per pair: a row is 16 bytes and names its
  parent row; a folder's children are one contiguous id run, so a folder is listed (`add_children`) exactly once.
  DETAILS § "Memory layout".
- **Ids are per tree.** A `NodeId` from the left tree means nothing in the right one.
- **Wire types derive serde + `specta::Type` in camelCase, and only those**: the arenas never cross IPC. A renamed word
  is a wire break (`the_wire_words_are_the_frontends`).
- **Nothing here produces prose.** Refusals and warnings are typed; the frontend words them.
- **No `std` clock, ambient runtime, or `std::fs::read_dir`**: `clippy.toml` bans what panics in the browser or when a
  drive leaves.
- **The host half never drops a read mid-flight** (it wedges MTP): each listing and stream runs in its own task on the
  host's runtime, and a stall or Cancel detaches it. It lists through `list_directory_with_cancel`, ❌ never `_for_scan`
  (ADB's scan read believes an empty answer). DETAILS § "The walk".
- The public surface is capped by `index-crate-isolation`; a new `pub` item is argued in DETAILS § "The public surface"
  first.

Data flow, the contracts between the modules, and the decisions: `DETAILS.md`.
