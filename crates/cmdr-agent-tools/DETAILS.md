# cmdr-agent-tools: details

## Why a crate

Many of the app's tools act on a pane's selection and open a dialog for a person, which needs a window. With no window
there are no panes, so an agent couldn't copy a file from A to B at all. The path-addressed family takes explicit places
and answers typed results, and needs no pane, events, or `AppHandle`. A crate keeps that family Tauri-free, so the
core-only binary (#1997) can host the same handlers (`docs/specs/agent-access-plan.md` Decision 8). The pane-driven
handlers stay in the app's `tools/`: `apps/desktop/src-tauri/src/tools/DETAILS.md` § The rule, "Decision: a module for
pane-driven handlers, a crate for path-addressed ones".

## What it owns, and what it doesn't

- **Owns**: each path-addressed tool's handler and schema; the `Host` and the call types; the one result fitter and size
  estimate; the shapers more than one tool shares (`shown*`, `is_false` / `is_zero`, `string_list_param`, `status_token`
  / `freshness_token`); the place vocabulary and the pure resolver (`place/`). The plan adds the job shaping and
  `WriteIntent`'s fields.
- **Doesn't own**: the table entries, `admit`, the path door (`agent_path.rs`), the human gate, the sensitive rules, or
  any engine. The crate can't name `ToolCtx`, `ToolError`, `AskFacts`, or `Caller`, so those stay out by construction.

## The host

`Host` follows the write engine's `EngineHost` pattern: a value built by `HostBuilder`, plain values as fields, and only
what the app must answer as a trait (`Arc<dyn Seam>`, one per file under `src/host/`, each reporting facts).

- **The engine is a value**: `Option<Operations>`, `None` before the app installs one, where a job tool answers as an
  engine with nothing running. Tests build one with `cmdr_operations::testing::TestOperations`. An agent's operation
  reaches the window's queue through the engine's own sink factory, so there's no sink seam here.
- **The runtime**: `cmdr_fs::rt::Runtime`, the volume host's in the app.
- **The result budget**: `max_result_tokens`, the app's `MAX_TOOL_RESULT_TOKENS`.
- **`OperationLogReads`** (seam): a fresh read-only journal connection on demand, `Ok(None)` when no journal exists ("no
  history"). Blocking, so handlers call it on the runtime's blocking pool. The app answers it in
  `apps/desktop/src-tauri/src/tools/hosted/log_reads.rs` (holding its `AppHandle` for the data folder);
  `operations_rollback`, still app-side, reads through the same function.
- **`SettledOps`** (seam): how a recently settled op ended (`SettledOp`: kind, `SettledEnding`, the terminal event's
  counts, the typed error), plus one `watch` signal that changes on every settle AND every park on a question. The app
  answers it from its terminal ring (`ui_state/terminal_ops.rs`, via
  `apps/desktop/src-tauri/src/tools/hosted/settled_ops.rs`); the ring stores `SettledOp` itself, so there's one outcome
  type, not a mirror.

The seams, one trait per file under `src/host/`, each `Option<Arc<dyn …>>` on the `Host` (`None` when a host supplied
none, which the caller answers as "unavailable"):

- **`DiskAccess`** (`disk_access.rs`): the Full Disk Access facts a read asks of a native place, as a `DiskAccessFact`
  (`Open`, `Pending`, `Refused`). `before_touch` is asked BEFORE anything stats the place and does no I/O itself
  (`Pending` while the in-app question is on screen and a macOS privacy rule covers it); `after_denial` is asked after
  the OS refused it and may probe the privacy anchor (`Refused` when privacy shut it, `Open` when the folder's own
  permissions did); `holds_full_disk_access` is the quiet grant check, so advice to grant it is offered only when it'd
  help. The app answers it in `apps/desktop/src-tauri/src/tools/hosted/disk_access.rs` over `fda_gate`,
  `cmdr_fs::tcc_paths`, and `permissions::check_full_disk_access_quiet`, the sources `list_dir`'s live gate and search's
  refusal note read today. **Decision**: two moment-shaped questions, not one "fact for a place": the pre-touch answer
  must never stat, and the post-refusal one has to (an anchor that opens means the refusal wasn't privacy's), so one
  call couldn't be both prompt-free and right.

- **`Tags`** (`tags.rs`): a tag write over files on one volume (`TagChange`: action, colors, paths, initiator), answered
  as `TagsWritten` (files changed, files already as asked, skips with a typed reason, the journaled operation, and where
  a write stopped partway). The host owns the I/O and the journal, so the window's menu and an agent write tags through
  one path; a host with no Finder tags supplies no seam, and `tag_items` answers "unavailable". The app answers it in
  `apps/desktop/src-tauri/src/tools/hosted/tags/platform/macos.rs` over `actions::tags::apply_tag_action`, the write the
  pane `tag` tool makes too. **Decision: the seam's `TagAction` / `TagColor` are plain facts, and the request has its
  own enums** (`crates/cmdr-agent-tools/src/write/tag.rs`), since a request's enums are the tool's own types.

**In the app** (`apps/desktop/src-tauri/src/tools/hosted/mod.rs`): `host(app)` manages a `HostSlot` on the app on first
use (so a test's bare `tauri::test::mock_app()` gets one the same way), builds it in `build_host`, and caches it only
once the write engine is installed. Freezing a host built before `install` would keep its "nothing running" answer
forever; the app can't reach that, since `setup()` installs the engine first. `call_ctx` maps `ToolCtx` onto `CallCtx`
(`initiator` from the caller, `started` from the turn's origin, an outside client counting as person-started), and
`tool_result` / `tool_error` map `ToolFailure` back onto `ToolError` field for field, as plain functions (a `From` would
read as a reach back into `tools`: `scripts/check/checks/DETAILS.md` § "The six traps").

**Decision: `WriteIntent` is a fact a host reads, never builds.** `CallCtx.agreed` holds what a person agreed to; the
type is `#[non_exhaustive]`, so only the tools plan one, from a call's params
(`crates/cmdr-agent-tools/src/write/intent.rs`). Its verdict is the engine's `Reversibility`, its kind the engine's
`PlannedWrite`, its policy the engine's `ConflictResolution` (never `Stop`), so a rule the engine learns reaches every
write; a transfer's expected sources join it with the transfer tools.

## The place vocabulary

`place/` is where a tool's place lives: `Location`, `LocationInput`, the resolver (`resolve`, `volume_root`), the facts
it reads (`VolumeFact`, `VolumeFacts`, `IndexSources`, `RootSources`), the miss shape (`LocationMissResult`,
`MissToken`, `volume_not_connected`), the same-share proof (`ShareIdentity`, `ServerGuidFact`, `Via`, and the
`VolumeFacts` methods `same_share_as`, `readers`, `preferred_member`, `redirect_group_ids`, `connect_target`), and the
wire words (`VolumeKind`, `connection_state_token`). The rules: `apps/desktop/src-tauri/src/tools/DETAILS.md` § The
location contract.

- **The app keeps what reads its state**: `location/facts.rs` gathers the facts (`facts::now`, the registry, the saved
  stores, the index), `last_roots.rs` and `store_path.rs` stay, and `resolve.rs`, `miss.rs`, `same_share.rs`, and
  `share_identity.rs` there are re-export shims, so the app's callers kept their paths.
- **The `VolumeFacts` seam** (`src/host/volume_facts.rs`, `VolumeFactsSource`): `Host::volume_facts()` answers the
  host's snapshot, `None` when a host supplies none. The app answers it in
  `apps/desktop/src-tauri/src/tools/hosted/volume_facts.rs` over `facts::now`.

**Decision: a `ShareIdentity` is built from proven facts, ❌ not stored text.** The crate compares a `ServerGuidFact`
(the GUID's canonical text, whether the server minted it, whether a signed-in session recorded it) and an account the
host already folded. Parsing a stored GUID, telling a Samba (name-derived) one by its bytes, and the guest rule stay in
the app (`apps/desktop/src-tauri/src/location/share_identity.rs` `from_stored`, over `network::server_guid`), so the
crate needn't own SMB's persisted `GuidProof` (a serde- and specta-exported store field) or a second GUID parser. The
cells that start from stored text (a GUID's spelling, the all-zero GUID, a Samba GUID, a guest sign-in, `identity_of`)
stay in `apps/desktop/src-tauri/src/location/same_share_tests.rs`; the rules over facts are tested here.

**Decision: `VolumeFacts::now` became `location::facts::now`.** An inherent method can't live in the app once the type
is the crate's, so the app's callers read `crate::location::facts::now()` until each tool moves onto
`Host::volume_facts()`.

## The job reads

- **`operations_list` / `operations_get`** moved in from the app unchanged (decision 3 of the plan): same params, same
  texts, same key order. Under the app's `preserve_order` serde_json, `Map::remove` swap-removes, so renaming `opId` to
  `operationId` puts `devSummary` first in a row; the app's goldens pin that byte order
  (`apps/desktop/src-tauri/src/tools/tests/operation_log_golden_tests.rs`).
- **`operation_status`** reads three sources per call, in this order: the settled record (just finished), the engine's
  live snapshot (queued, running, paused, or a retained failure), the journal (finished long ago). An id in none, or
  journaled as still running with the engine holding nothing, is `unknown`, ❌ never "running".
  - **Decision: `rollbackState` comes from the journal only**, and reads `pending` until the journal holds the op's
    ending (the writer thread finalizes after the terminal event), `notJournaled` when the journal never recorded it.
    Why: invariant 9, a verdict from `plan_reversibility` or the journal, never a guess from the event.
  - **The wait.** Subscribe first, read, then `select!` over the signal (bounded by the deadline) and the call's Stop;
    each wake re-reads once. It returns when the op settles, is unknown, is paused, or parks on a question
    (`pendingQuestion`: `conflict`, `sourcesGone`, `lockedSources`, the engine's armed slots), with `waited` only when
    the deadline (`timedOut`) or the Stop (`cancelled`) ended it. A closed signal falls back to waiting out the
    deadline, ❌ never a spin. `waitSeconds` caps at 55, under an MCP client's usual minute.
  - **No wrong zero**: a total the scan hasn't counted is `null`, and a count the source doesn't keep (the journal has
    no skip count) is left out. Sizes carry `…Human` twins and progress a `spoken` line.

## The typed tool (`tool.rs`, `json.rs`)

A tool is one caller-facing verb over explicit places: a typed request, a typed answer, typed refusals, and a `run` over
the host's seams (`docs/specs/typed-core-plan.md` § 1). Only `shape` and the adapter know the wire.

- **A trait, not a macro**: `Tool`'s associated types give the adapter one generic `json::run::<T>` that reads every
  part typed, the signature stays visible to readers and codegraph, and a compile error points at the tool's own code.
  Static dispatch only (`async fn` in the impl, `+ Send` in the trait), so no `async_trait` and no `dyn`.
- **The request** derives only `Deserialize`, `JsonSchema`, and `Debug`, with `pub(crate)` fields, so a field `run`
  never reads is a compiler warning (a derived `Serialize` or `PartialEq` would read every field and silence it). A cell
  checks a request through its fields, ❌ never `==`. Its filter enums are the tool's own types, never an engine's, so a
  contract changes only on purpose; a cell pins each token to the engine enum's wire spelling. A doc comment on an enum
  becomes its field's description, so those use plain `//`.
- **Decoding** is the adapter's. A bad field is named from the deserializer's path (`serde_path_to_error`), the value it
  got from the params at that path, and what its schema takes, as `refusal: "invalidParams"` with `field`, `got` (absent
  when the field was), and `takes`. A failure at the root names the first required field the params lack, read off the
  schema and the params, ❌ never off serde's message. A clamp stays a clamp: `limit` decodes wide and clamps in `run`,
  where a narrow type would start refusing.
- **The schema is derived** (`json::schema_of`) from the request through `schemars`, then tidied to the keywords every
  provider takes (`type`, `properties`, `required`, `additionalProperties`, `items`, `enum`, `minimum`, `maximum`,
  `minItems`, `maxItems`, `description`): subschemas inlined, every object closed down to the leaves, an `Option` as its
  inner type (and not required), a documented enum's `oneOf` folded into one `enum` with the variants' docs moved into
  the field's description, `default`, `format`, `title`, and `$schema` dropped, and the keys put in the order a model
  reads them. Anything the pass doesn't know stays, so the allowed-keyword cell (`schemas/tests.rs`) fails loudly.
  **Fallback** if a future request can't derive cleanly: the hand `json!` schema stays and a cell pins it to the type
  (properties, types, enums, required).
- **`queue` stays one flat object** (an `action` enum with snake_case renames, and optional ids checked in `run`): a
  serde-tagged enum derives a top-level `oneOf`, which Anthropic refuses.
- **Failures map once**, in the adapter, onto `ToolFailure`: a tool's refusal (`WireRefusal`, internally tagged) puts
  its token in `data.refusal`, its fields beside it, and its sentence in `message`, as -32602; `Failure::InvalidParam`
  is `invalidParams`; `Failure::Unavailable(seam)` is -32603 with `refusal: "unavailable"` and `seam`;
  `Failure::Internal` keeps `data: null`.
- **One refusal key, `data.refusal`.** The token list is the app's `tools/refusal_tokens.rs`; the crate's
  `refusal_tokens()` is the typed tools' share of it, and the app's cell checks the two agree. `unknownOperation` means
  "no journal row with this id" (as rollback's does); `notControllable` is `queue`'s "not queued, running, or paused".
- **Key order**: under the app's `preserve_order`, a typed answer serializes in field order, so fields are declared in
  the goldens' order (`operations_list` rows lead with `devSummary`), and a refusal's tag comes first. The crate's own
  build has no `preserve_order`, so its cells compare values, ❌ never text.

## The write tools (`write/`)

`create_folder`, `create_file`, and `tag_items`: path-addressed writes with no pane and no dialog. Each plans a
`WriteIntent` first (`crates/cmdr-agent-tools/src/write/intent.rs`: kind, volume, placed sources, destination, policy,
and the engine's `plan_reversibility` verdict), so a `dryRun` answers the plan and the real call runs from the same one.

- **Placing** (`crates/cmdr-agent-tools/src/write/place.rs`): a path goes through `place::resolve` and must land on a
  LIVE volume; a miss is an `Ok` answer with `side: source | destination` beside the location contract's fields, and a
  saved volume that isn't connected is `volumeNotConnected`, ❌ never a try. `tag_items` takes one volume per call (one
  call is one operation and one undo): paths on two volumes refuse `sourcesSpanVolumes`, naming the groups.
- **The create is the engine's** (`create_directory_managed_as`, `create_file_managed_as`): the check, the write, the
  journal row, and the listing patch all happen there, credited to `CallCtx.initiator`. ❌ No name check here: the
  engine's typed `MutationError` maps onto `CreateRefusal` (`nameEmpty`, `nameNotAllowed` with the validation `reason`,
  `alreadyExists`, `parentNotFound`, `parentNotWritable`, `fileLocked`, `sipProtected`, `readOnly`, `storageFull`,
  `volumeUnreachable`), and what nothing above names (a timeout that may still have landed, a panicked task) is the
  host's `Internal`, with no token. **A dry run can't vouch for a name**: it doesn't touch the volume, so its answer
  says `nameChecked: false`.
- **A parent inside a zip is the engine's archive edit**, an operation of its own: the engine answers that operation's
  id where an instant create answers the new path. The tool tells them apart by the plan's verdict,
  `Not(ZipEditUnsupported)` read before anything starts, and answers `started` with `operationId` (follow it with
  `operation_status`) instead of `created`. Both predicates read the engine's own routing. A cell pins the verdict,
  another the `started` shape; the zip edit itself is pinned by the engine's cells.
- **`tag_items` never reports an `OK` on nothing done**: every file left alone (an unreadable or undecodable value, a
  volume that stores no tags) is the refusal `nothingTagged`; a partial write answers what changed, the skips (ten
  named, the rest counted), and `stoppedAt`; files already as asked count as `alreadyAsAsked` and journal nothing.
  `clear` takes no colors, `set` and `toggle` need at least one.
- **Path fields come from the types** (`path_fields.rs`): `WriteTargetText` (a create's `parent`) and `WriteSourceText`
  (a tag's `paths`) are strings on the wire, marked in the derived schema with `x-cmdr-path`, which the tidy pass
  strips; `path_fields(tool)` walks the raw schema (arrays as `*`, options and branches included) and the app's path
  door answers its `fields(tool)` from it for these tools.

## The card read (`about_item`)

`read/about.rs`. The tool shapes what the host's card lookup found; the gathering is the app's (`About` seam,
`host/about.rs`), so the card and the tool read one path (`apps/desktop/src-tauri/src/about/DETAILS.md` § The agent's
lookup).

- **The seam reports facts**: `About::look_up(place, user_started, cancel)` answers an `AboutLookup` (the item's
  `Location`, the model's `ModelCard`, the rows the card has, the rows still out, whether the drive wasn't asked) or the
  location contract's miss. A turn Cmdr started (`CallCtx.started == false`) asks no network or device volume.
- **The answer** keeps its words in `shape`: `howCmdrKnows` (one sentence per row, exhaustive over `FactKind`), and the
  two `notes` (`stillGathering`, `refusedInBackground`). A miss is an `Ok` answer.
- **The request refuses by field**: an empty `path`, a `path` or `volumeId` that isn't text, each `invalidParams` naming
  the field (the schema gate's required check passes all three). An empty `volumeId` still counts as absent. Accepted by
  the lead (2026-12-19) as consistent with the typed decode.
- **Decision: the biggest-card cell runs here, over a `Speak` of the longest words**, not the app's. The result has no
  list a model could page, so its largest shape must fit whole.

## The shared helpers

- **One fitter, one estimate.** `fit_to_result_budget` takes the budget as a value; the app's
  `tools::fit_to_result_budget` wraps it at `MAX_TOOL_RESULT_TOKENS`. The estimate (`CHARS_PER_TOKEN_ESTIMATE`,
  `estimate_tokens_str`, `estimate_serialized_tokens`) lives here and `agent::chat::budget` re-exports it, so the
  agent's elision and every tool's self-cap still share ONE divisor.
- **The shown-text helpers** are re-exported from the app's `tools/read/mod.rs`; `shown_location` stays there with its
  only users, the app's pane-driven tools, until a path-addressed tool needs it.
- **Counts group through `cmdr_fs::pluralize::grouped`.** The app's `format_number` was a second copy of it, so it's
  gone rather than moved.
- **Dates**: the formatters already live in `cmdr-search`, as `LocalDays::format_date` / `format_datetime` over a zone
  value. A tool that formats dates takes a `LocalDays` from its host; nothing moved for them.

## The public surface

Capped by `index-crate-isolation` at exactly what's exposed (measured 2026-12-19, at M1 + M2 + M3a + TC1 + M6 + M7): 44
root promises (39 names plus the five `pub mod` lines), five public modules, 37 items in them. Item by item:

- **Call types (4)**: `CallCtx`, `WriteIntent`, `ToolFailure`, `ToolAnswer`. Every handler's signature.
- **The host (2)**: `Host`, `HostBuilder`. No `HandleType`: `Host` is a struct of values and seams, not a handle with
  behavior.
- **Seams (9)**: `VolumeFactsSource` (M1); `DiskAccess` and its `DiskAccessFact` (M3a); `OperationLogReads`,
  `SettledOps`, and the two types a `SettledOps` host fills, `SettledOp` and `SettledEnding` (M2); `About` and the
  `AboutLookup` it answers (M6). A host implements or builds each, so each is a promise by nature; each later seam adds
  its trait (and its answer type, if it has one).
- **The fitter and estimate (5)**: `fit_to_result_budget`, `FittedItems`, `estimate_serialized_tokens`,
  `estimate_tokens_str`, `CHARS_PER_TOKEN_ESTIMATE`. Single-sourced here for the app's agent and tools alike.
- **The `Tags` seam (7, M7)**: the trait and the six types it speaks (`TagChange`, `TagAction`, `TagColor`,
  `TagsWritten`, `TagSkip`, `TagSkipReason`); a host with Finder tags implements it.
- **The path door's list (3, M7)**: `path_fields`, `PathField`, `PathUse`: the app's path door can't name a crate tool's
  path fields itself, and a list kept beside the tool would be the second definition the types replace.
- **The typed tools' token list (1)**: `refusal_tokens()`, the refusal tokens the crate's typed tools can answer, which
  the app's `tools/refusal_tokens.rs` checks itself against (one token, one meaning, across every door). The unit and
  the adapter (`Tool`, `json::run`) stay crate-private: the surface is still one handler fn and one schema fn per tool.
- **Shared shapers (8)**: `is_false`, `is_zero`, `holds_escape`, `shown`, `shown_opt`, `string_list_param`,
  `status_token`, `freshness_token`. The app's tools and the crate's both read them, so one copy.
- **`pub mod schemas` (9 items)**: `queue`, `queue_move_locked`, `operations_list`, `operations_get`,
  `operation_status`, `about_item`, `create_folder`, `create_file`, `tag_items`. One fn per tool, named after it, so the
  app's table names `cmdr_agent_tools::schemas::<tool>()`.
- **`pub mod jobs` (5 items)**: the same five tools' handlers.
- **`pub mod write` (3 items, M7)**: the three write tools' handlers.
- **`pub mod read` (1 item, M6)**: `about_item`'s handler. The reads' family, so `list_dir` and `search` join it.
- **`pub mod place` (19 items, M1)**: `Location`, `LocationInput`, `ResolvedLocation`, `LocationMiss`, `NearbyVolume`,
  `resolve`, `volume_root`, `RootSources`, `VolumeFact`, `VolumeFacts`, `IndexSources`, `LocationMissResult`,
  `MissToken`, `volume_not_connected`, `ShareIdentity`, `ServerGuidFact`, `Via`, `VolumeKind`, `connection_state_token`.
  The resolver's whole contract: dozens of app callers and every later path tool speak it, so it's one module rather
  than a facade. `nearby` stays crate-private (only the miss builder calls it).

Each later tool adds one fn to `schemas` and one to its family's module (and a family's first tool one public module);
its request type, refusal, and `Tool` impl stay private: raise the ceiling in the same commit, adding the item here.

## Testing

- **Crate cells** build a `Host` over `TestOperations` (`src/test_support.rs`) and park operations with
  `QueuedOperationFixture`, so each cell owns its engine. The engine-not-installed answers are pinned only here: the
  app's test binary always builds an engine.
- **The app's golden cells** (`apps/desktop/src-tauri/src/tools/tests/queue_golden_tests.rs`,
  `operation_log_golden_tests.rs`) run each tool through `execute_tool` on a mock app and pin the whole answer: text, or
  code, message, and data. The journal goldens seed a scratch `CMDR_DATA_DIR` per cell (nextest is process-per-test) and
  compare serialized text, so key order counts.
- **`operation_status` cells** use a fake `SettledOps` (a hand-fired signal and a read counter) and a scratch journal: a
  wait whose signal never fires reads exactly twice, which is the no-poll proof. A moved tool's goldens land before the
  move and pass unchanged after it.
- **Wire bytes**: the app's tools-list fixture pins schemas (the app builds serde_json with `preserve_order`, so a
  schema's keys serialize in authored order). The crate's own tests run without it, so ❌ don't compare a schema's text
  here.
