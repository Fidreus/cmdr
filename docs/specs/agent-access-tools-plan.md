# Path-addressed agent tools: the implementation plan

**The problem**: with no window there are no panes, so an agent can't copy a file from A to B at all. Many of today's
tools act on a pane's selection and open a dialog for a person (`apps/desktop/src-tauri/src/tools/DETAILS.md` § Why
agent-centric API?). This plan builds the second family the umbrella asks for: explicit places in, typed results out, no
pane, in a new Tauri-free crate, so the core-only binary ([#1997](https://github.com/getcmdr/cmdr/issues/1997)) can host
the same handlers later.

**Issue**: [#1993](https://github.com/getcmdr/cmdr/issues/1993). Umbrella and decisions:
[#1213](https://github.com/getcmdr/cmdr/issues/1213), `docs/specs/agent-access-plan.md`. Blocked only in its conflict
and rollback milestones, on the spike's question 4 ([#1990](https://github.com/getcmdr/cmdr/issues/1990),
`docs/notes/agent-access/rollbackable-before-start.md`, written in parallel). Everything before M8 can start now.

**Status**: planned 2026-12-19; nothing built. Review rounds come next (`docs/guides/multi-agent-refactors.md` § The
loop), then execution.

## Loud rules (every milestone, every agent)

- ❌ **No `tauri` in the crate, and no `AppHandle` in any handler.** The crate sees its host as a value of seams. If a
  handler seems to need the app, add a seam that reports a fact, never a word (the `cmdr-operations` host rule).
- ❌ **No second tool for a question an existing tool answers.** A read that already exists path-addressed (`list_dir`,
  `search`, `about_item`, `operations_list`, `operations_get`, `queue`) MOVES into the crate with its wire bytes
  unchanged. Two near-identical tools make a model guess (`tools/DETAILS.md` § One tool, both questions).
- **The one table stays the one table.** Every new or moved tool is an entry in
  `apps/desktop/src-tauri/src/tools/table.rs` with its `access`; `policy::admit` alone decides. The crate owns handlers
  and schemas, never the entries.
- **Every write passes its `initiator`** (`Caller::initiator`, mapped into the crate's `CallCtx`), and ❌ never defaults
  to `user`.
- **Every path input passes `agent_path.rs` before the handler**, by declaring its fields in `agent_path::fields`. Every
  content read and every transfer source passes the sensitive gate.
- **A list fits one result** (`fit_to_result_budget`, `total` / `returned` / `truncated`), and **every result voices its
  coverage** as typed fields, ❌ never a wrong zero, ❌ never "done" for an operation that's only queued.
- **No question parks on a person for an agent's operation.** Conflicts, sources gone, Locked items, and a space
  shortfall each get a typed unattended answer at start (M8), because with no window nobody answers.
- ❌ **No permanent delete, anywhere in this family.** Trash only, and only where a trash exists.
- **Wire style**: camelCase params, snake_case tool names, every schema closes itself (`additionalProperties: false`,
  nested too), every property has a `type`, numbers arrive with spoken twins.
- **English only** for new strings (rail labels, the tool-ask copy), each with a good `@key` description. The translator
  agent does the rest. Tool-ask copy is human-facing: the lead approves it per `docs/style-guide.md`, David reviews
  later.
- **Foreground commands only.** Before each commit: `pnpm check --fast && pnpm check svelte-tests-related`, plus
  `pnpm check clippy` and the Rust tests you touched. `pnpm check index-crate-isolation` and `pnpm check module-cycles`
  on every milestone that touches the crate's dependencies or the app's `tools/hosted/`.

## What's there today (read 2026-12-19, `main` at `4d76603476`)

- **The table** (`tools/table.rs`, mechanism in `tools/registry.rs`): `mcp_tools!` entries with `run: <shape> <path>`.
  Shapes: `app_params`, `app_only`, `params_only`, `sync_app`, `sync_app_params`, `nav`, `nav_params`, `ctx_params`.
  `params_only` handlers already take no `AppHandle` (`search`, `queue`, `favorites`).
- **`ToolCtx`** (`tools/policy.rs`): `{ caller, cancel, conversation_id, asked }`. `Caller::initiator()` maps `Agent` to
  `Initiator::Agent` and `External` to `Initiator::AiClient` (`cmdr_operation_log::types::Initiator`).
- **The write engine** (`crates/cmdr-operations`, hosted by `apps/desktop/src-tauri/src/operations_host/`): one
  `Operations` handle, Tauri-free. Starts that return an id at once: `start_volume_copy`, `start_volume_move`,
  `start_rename_by_move`, `start_volume_compress` (`src/routing.rs`), `trash_files_start` (`src/write_start.rs`, local
  OS trash only, guarded by `home_folder_guard`), `start_renames` (`src/rename/bulk/by_move.rs`). Instant ops:
  `rename_managed_as` (`src/rename.rs`), `create_directory_managed_as` / `create_file_managed_as` (`src/create.rs`).
  Controls: `pause_operation`, `resume_operation`, `cancel_operation(s)`, `list_operations`
  (`src/manager/queue_api.rs`), `cancel_write_operation(id, rollback)`, `resolve_write_conflict`,
  `pending_write_conflict` (`src/state/controls.rs`), `continue_without_gone_sources`, `answer_locked_sources`,
  `get_operation_status`, `undo_operations` (`src/rollback.rs`). Each start takes an `Arc<dyn OperationEventSink>` (the
  app's `TauriEventSink`), an `Initiator`, and an optional `ExpectedSources` (`src/source_binding.rs`: hold an operation
  to what its caller was promised, checked after admission).
- **Conflicts**: `ConflictResolution` is `Stop` (default; parks on a person), `Skip`, `Overwrite`, `Rename`,
  `OverwriteSmaller`, `OverwriteOlder` (`src/types.rs`). `SpaceShortfall` is `Refuse` or `Proceed`.
- **The journal** (`crates/cmdr-operation-log`): op ids are the engine's ids (UUIDv7). `NotRollbackableReason` has eight
  tokens (`Overwrote`, `PermanentDelete`, `ArchiveOverwrite`, `ZipEditUnsupported`, `JournalIncomplete`,
  `DirectoryMerge`, `StagedConflictResolved`, `TrashLocationUnknown`).
- **Archives**: an archive path is an app path under its parent volume (`/x/release.zip/docs`); the engine's
  `OperationVolumes::resolve` routes into it. Extract is a copy whose sources are inside an archive; a write INTO an
  archive is a zip edit (`src/archive_edit/`), journaled `ZipEditUnsupported`.
- **Places**: `crate::location` (`apps/desktop/src-tauri/src/location/`). `resolve.rs` and `miss.rs` are pure over
  `VolumeFacts`, except that they import `VolumeKind` / `connection_state_token` from `tools/resources/volumes` and
  `ShareIdentity`, which wraps `network::server_guid::ServerGuid`. `facts.rs` is the shell that gathers facts from app
  stores.
- **The path door** (`tools/agent_path.rs`): `fields(tool)` lists JSON pointers per tool name and a `Use` (`Read`,
  `WriteTarget`, `WriteSource`); `typed_params` rewrites them before a handler. `agent_path_tests.rs`'s `PATH_SHAPED`
  walker knows `path`, `paths`, `sourcePath`, `under`, `scope`, `parent`.
- **The sensitive gate** (`tools/sensitive.rs`): `classify` (pure), `path_gate`, `path_gate_within`, `names_gate`,
  `resolved_gate`. Today it guards content reads only.
- **The human gate** (`tools/ask.rs`, `tools/ask_plans.rs`): `AskFacts` variants (`OpenFile`, `SetSetting`, `Quit`,
  `Eject`, `RemoveServer`, `Indexing`); a plan reads twice; the frontend half is `apps/desktop/src/lib/tool-ask/`.
- **Settled operations**: `apps/desktop/src-tauri/src/ui_state/terminal_ops.rs` keeps a ring of terminal outcomes that
  `await operation_complete` reads (`tools/actions/async_tools.rs`, which polls).
- **The size contract**: `fit_to_result_budget` (`tools/actions/mod.rs`) over
  `agent::chat::budget::MAX_TOOL_RESULT_TOKENS` and `estimate_serialized_tokens` (chars / 4).
- **Shared shapers the read handlers use**: `cmdr_fs::byte_size::format_size` (already a crate), the date formatters in
  the app's `search` module (`zone.rs`, `format_local_date`, `format_local_datetime`), `status_token` and
  `format_number` in `tools/resources/indexing.rs`, `pluralize::grouped`.

## What this plan settles

### 1. The crate: `cmdr-agent-tools`

- **Name**: `crates/cmdr-agent-tools/`, glossed "agent tools by path" in `AGENTS.md` § File structure. It names what it
  is for (agents) and stays right if more of the table follows it later.
- **Owns**: the handlers and their JSON schemas for every path-addressed tool (reads, writes, jobs); the place
  vocabulary and the pure resolver (moved from the app, M1); the job model's shaping; the result-budget fitter (moved,
  M0); the `WriteIntent` every write is planned from.
- **Doesn't own**: the table entries, `admit`, the path door, the human gate, the sensitive rules, or any engine. Those
  stay where they are, and the crate reaches what it needs through seams or as plain crate deps.
- **Depends on** (all Tauri-free): `cmdr-fs`, `cmdr-operations`, `cmdr-operation-log`, `cmdr-index`, `cmdr-search`,
  `cmdr-about`, `serde`, `serde_json`, `tokio`, `tokio-util`. `index-crate-isolation` guards it, with a
  `surfaceGuardedCrates` ceiling at exactly what it exposes.
- **Why not grow `tools/`**: `tools/DETAILS.md` § "Decision: a module, not a crate" was right for pane-driven handlers,
  which need `AppHandle`, events, and pane stores. Path-addressed handlers need none of that, and a crate is what keeps
  the core-only binary cheap (`agent-access-plan.md` Decision 8). M0 amends that section to say both.

### 2. The host seam

The pattern is `cmdr-operations`' `EngineHost`: **the host is a value**, a `Host` struct of `Arc<dyn Seam>` fields built
by a builder, one trait per file under `src/host/`, every seam reporting facts and degrading to a typed "unavailable"
answer. The app answers each in `apps/desktop/src-tauri/src/tools/hosted/` (inside `tools/`, because the answers reach
`sensitive.rs`, `location/facts.rs`, and `ui_state`, and a module outside `tools/` importing those would cycle with the
dispatch that calls it).

The seams, each added by the milestone that first needs it:

- **`Operations` and `OperationLog`**: plain crate handles, passed in as values (both are cheap `Arc` clones). M0.
- **`OperationEvents`**: makes the per-op `Arc<dyn OperationEventSink>`, so an agent's operation shows in the window's
  queue exactly like a person's. M0.
- **`ResultBudget`**: `{ max_tokens }`, the app's `MAX_TOOL_RESULT_TOKENS`. M0.
- **`VolumeFacts`**: an in-memory snapshot for the resolver, ❌ never a `statfs` or a mount-table read (the location
  contract's own rule). M1.
- **`SettledOps`**: one op's terminal outcome (over `ui_state/terminal_ops.rs`) and a subscription that fires when an op
  settles or parks, so waits subscribe rather than poll. M2.
- **`IndexReads`**, **`LiveListing`** (the archive route, the provider readdir, the disk-access gate), **`Space`**: M3.
- **`LiveSearch`**: M4. **`About`**: M6.
- **`ContentGate`**: `transfer_source(&AppPath) -> Result<(), Protected>` and the per-folder / per-leaf leave-out check
  over `sensitive.rs`. M8.

### 3. Registering into the one table

- **A new run shape, `host_params`**: `handler(host, &call_ctx, params).await`, mapped to a `ToolResult`. The macro arm
  calls `tools::hosted::run(app, ctx, params, handler)`, which takes the app's one `Host` (built once at setup from
  managed state, held in a `OnceLock`), converts `ToolCtx` to the crate's `CallCtx { initiator, cancel }`, and maps the
  crate's `ToolFailure` (code + message + typed `data`) onto `ToolError`.
- **Entries stay authored in `table.rs`** (name, id, brief, desc, subject, access, load, needs, ask), with
  `schema: cmdr_agent_tools::schemas::<tool>()`. The schema lives beside the handler that parses it.
- **The `ask:` plan stays app-side** (`ask_plans::plan_path_write`), and it reads through the crate: it calls the
  crate's `intent(host, params)` and maps the `WriteIntent` onto one new `AskFacts::PathWrite` variant. The handler then
  starts from the same intent, so what a person agreed to is what runs, and the plan's second read catches a change.
- **Why this shape**: the crate never sees `ToolCtx`, `ToolError`, `AskFacts`, or `Caller`, so a core-only binary
  supplies its own `Host` and its own table later. Moving the table itself is #1997's job, not this one's.

### 4. The place and address shape

- **Input**: the location contract, unchanged. One place is `path` + optional `volumeId`. Several sources are
  `paths: string[]` + optional `volumeId` (the `inspect_file` precedent; one volume for all). A destination is
  `destination` + optional `destinationVolumeId`.
- **Output**: `location` (`{ volumeId, path }`) everywhere, app paths only, ❌ never a share-relative path.
- **Misses**: the resolver's `Ok` miss shape (`unknownVolume`, `pathOutsideVolume`, `noVolumeAtPath`,
  `volumeNotConnected`, with `nearby` and `sameShareAs`), plus `side: source | destination` on a write.
- **Per kind** (the scheme roots are whatever `list_volumes` reports as `root`; nothing here hardcodes one):
  - **Local disks and OS-mounted shares**: plain app paths; trash works where the OS trash routing says it does.
  - **Direct SMB, SFTP, WebDAV, S3, MTP, ADB**: their scheme or mount roots, through `OperationVolumes::resolve`. A
    saved volume that isn't connected is `volumeNotConnected`, whose `detail` points at `connect_volume`. ❌ No write
    reaches an offline index. Trash refuses typed (`noTrashHere`), ❌ never falls back to delete.
  - **Archives**: a path through an archive component, on the parent volume. As a source, a copy is an extract. As a
    destination (or a rename or trash inside one), it's a zip edit, which journals `ZipEditUnsupported`.
- **One source volume per call**: sources on two volumes refuse `sourcesSpanVolumes`, naming the groups, and the agent
  makes one call per group. Why: one operation is one journal entry and one rollback, and a silent fan-out is how a call
  half-succeeds unseen (the same reason `search` refuses a scope spanning drives).

### 5. The job model

Built on what the engine already has, with no second registry and no second ring:

- **An id at once**: every long write answers `{ operationId, state: "queued" | "running", sources: {...} }` as soon as
  the engine accepts it. An instant write (create, a single rename) answers its outcome inline, with its `operationId`.
- **Status and progress**: `operation_status` (new, M2) reads `Operations::get_operation_status` and `list_operations`
  for a live op, the `SettledOps` ring for a recent one, and the journal header for an older one. Per id: `state`
  (`queued`, `running`, `paused`, `settled`, `unknown`), progress (files and bytes done and total, ETA, each with a
  spoken twin), `outcome` once settled (completed, cancelled, failed, with counts from the journal), `rollbackable` with
  its reason once the journal knows, and `startedBy`.
- **Await**: `operation_status`'s optional `waitSeconds` (0–55) returns when every named op has settled or the wait runs
  out (`waited: "timedOut"`, an answer, ❌ never an error). It subscribes through `SettledOps`, ❌ never a poll loop.
  The cap stays under common MCP client timeouts. `await operation_complete` stays as it is for pane-era callers.
- **Pause, resume, cancel**: `queue`, moved into the crate unchanged (M0). Cancel keeps what's written; undo is
  rollback.
- **List**: `operations_list` and `operations_get`, moved unchanged (M2). In-flight ops stay visible through
  `operation_status` without an id via `list_operations` (the queue's own snapshot).
- **Rollback**: M10, after question 4 (§ Open items).

### 6. Result coverage

- **A write's start** says what it took: `sources: { total, accepted, refused: [{ path, reason }] }`, where `reason` is
  a typed token (`protected`, `notFound`, `pathLeadsOffVolume`, …). A refused source is never silently dropped.
- **A settled write** says what happened per outcome kind (done, skipped as a conflict, left out as protected, failed),
  and `rollbackable` with its `NotRollbackableReason` token.
- **Reads** keep their existing contracts unchanged (`list_dir`'s `coverage`, `search`'s coverage block, `about_item`'s
  `stillGathering`). `folder_sizes` follows `list_dir`'s: `source`, `authoritative`, `sizeIsLowerBound`, `≥` / `~` in
  the spoken twin, and an unknown size with no number at all.
- **Lists** go through `fit_to_result_budget`.

### 7. Conflict policy (provisional; final in M10)

- **Parameter**: `onConflict: "skip" | "keepBoth"`, default `skip`. `keepBoth` maps to the engine's `Rename` (numbered
  names) and stays fully reversible: rollback deletes the numbered copy.
- **Not offered**: `overwrite` and its conditional twins, because the journal marks any overwrite `Overwrote` (originals
  gone) and nobody is there to agree to that. ❌ Never `Stop`, which parks on a person.
- **The start reports** `conflictsSkipped` / `keptBoth` counts in the settled outcome, so "skipped and reported" holds.
- See § Open items for what question 4 can change.

### 8. Access classes under today's rule

Until grants ([#1994](https://github.com/getcmdr/cmdr/issues/1994)) add a third caller, the new tools run under today's
`admit`:

- **`Read`**: `list_dir`, `search`, `folder_sizes`, `operation_status`, `operations_list`, `operations_get` (as today).
- **`ReadContents`**: `about_item` (as today).
- **`AppState`**: `queue` (as today).
- **`LightWrite`**: `create_folder`, `create_file`, `tag_items`, following `mkdir` / `mkfile` / `tag` by name.
- **`Sensitive`**, with the `plan_path_write` ask: `copy_items`, `move_items`, `extract_archive`, `trash_items`,
  `rename_items`, `compress_items`, and the rollback tool. In direct mode (E2E, dev) they run with nobody asked, which
  is how the suite and an agent on a dev build drive them.
- Every new tool is `Load::Deferred`.

### 9. Tool names

New names are distinct from the pane tools they sit beside, so `admit` and a model never confuse `copy` (pane, opens a
dialog) with a copy by path: `copy_items`, `move_items`, `extract_archive`, `trash_items`, `rename_items` (one row or
many), `compress_items`, `create_folder`, `create_file`, `tag_items`, `folder_sizes`, `operation_status`. Moved tools
keep their names. #1995 generates `cmdr <verb>` from these, so a rename later is cheap only before #1995 ships.

## Open items (question 4)

`docs/notes/agent-access/rollbackable-before-start.md` answers whether "fully rollbackable" is known before an operation
starts. It changes M8's and M10's details, not the read side. Provisional picks, each to be confirmed or replaced in
M10:

1. **Known up front from the intent**: `PermanentDelete` (never offered), `Overwrote` / `ArchiveOverwrite` (never
   offered: policy and a compress onto an existing name refuse), `ZipEditUnsupported` (destination inside an archive),
   `TrashLocationUnknown` (from the trash routing answer, before start), `DirectoryMerge` (a move whose destination
   folder already holds a same-named folder: the conflict check sees it). Provisional pick: `intent` computes
   `rollbackable: yes | no(reason)` from these, and the ask facts show it.
2. **Known only mid-run**: `JournalIncomplete` and `StagedConflictResolved`. Provisional pick: the operation finishes
   (stopping halfway leaves a worse half-state than finishing), `operation_status` reports `rollbackable: false` with
   the reason the moment the journal knows, and the settled outcome repeats it. #1994 decides what a granted agent's
   operation does then.
3. **A move that would merge folders**: provisional pick is to skip the clashing folder under `skip` (as any clash)
   rather than merge, so `DirectoryMerge` can't arise from this family.
4. **The rollback tool's shape**: provisional pick is ONE rollback tool, `operations_rollback` moved into the crate and
   turned `Sensitive` (a tool-ask question naming the operation and its counts from the planner's preview, then
   `undo_operations` with the caller's initiator). The full rollback dialog stays the window's own. The alternative is
   keeping today's `Initiate` tool beside a new `Sensitive` one, which is two tools for one question.

## Milestones

Waves run in order; milestones inside a wave run in parallel, one agent and one worktree each. The lead lands parallel
branches one at a time, each rebased on the last (`docs/guides/multi-agent-refactors.md`, one land run at a time).

- **Wave 0**: M0.
- **Wave 1** (after M0): M1 ∥ M2.
- **Wave 2** (after M1; M7 also after M2): M3 ∥ M4 ∥ M6 ∥ M7.
- **Wave 3**: M5 (after M3) ∥ M8 (after M7).
- **Wave 4** (after M8): M9a ∥ M9b.
- **Wave 5**: M10 (after M9 and question 4's note), then M11.

**Hotspot files** every tool milestone appends to (append-only; on a rebase conflict keep both sides and regenerate):
`apps/desktop/src-tauri/src/tools/table.rs`, `tools/agent_path.rs` (`fields`), `tools/tests/tool_registry_tests/mod.rs`
and `access.rs` (`EXPECTED_*`), `tools/tests/fixtures/tools_list_snapshot.json` (regenerate with `UPDATE_SNAPSHOT=1`,
then read the diff), `apps/desktop/src/lib/ask-cmdr/ask-cmdr-tool-label-keys.ts`,
`apps/desktop/src/lib/intl/messages/en/askCmdr.json`, and the crate's `src/lib.rs` and `src/host/mod.rs` (M0
pre-declares every module and seam file listed below, so later milestones fill files rather than add lines there where
possible).

### M0: the crate, the host, and the first moved tool

- **Scope**: create `crates/cmdr-agent-tools/` per `docs/guides/adding-a-crate.md` (all eight steps). `src/host/` with
  `Host`, its builder, and the M0 seams; empty, documented stubs for every later seam file and module (`place/`,
  `jobs/`, `read/`, `write/`, `schemas/`) so parallel milestones fill their own files. `CallCtx`, `ToolFailure`,
  `ToolAnswer`. Move `fit_to_result_budget` / `FittedItems` into `src/budget.rs` (the app's becomes a wrapper passing
  `MAX_TOOL_RESULT_TOKENS`); move the shared shapers every read handler needs into the crates both sides reach
  (`format_local_date` / `format_local_datetime` and `zone.rs` to `cmdr-fs`, beside `byte_size`; `status_token`,
  `format_number`, `grouped` to the crate or `cmdr-fs`, re-exported where the app uses them). Add `tools/hosted/` and
  the `host_params` macro arm. Move `queue` and `queue_move_locked` (`tools/actions/queue.rs`) into `src/jobs/queue.rs`,
  wire unchanged.
- **Files**: new crate; root `Cargo.toml`; `scripts/check/checks/index-crate-isolation.go` and
  `index-crate-isolation-ceilings.go`; `apps/desktop/src-tauri/Cargo.toml`; `tools/registry.rs`; `tools/table.rs` (two
  `run:` lines); `tools/hosted/` (new); `tools/actions/queue.rs` (removed) and `tools/actions/mod.rs`; the app setup
  that builds the `Host`; `search/zone.rs` and its callers' imports; `tools/resources/indexing.rs`; `crates/cmdr-fs/`;
  docs (`AGENTS.md`, `docs/architecture.md`, the crate's `CLAUDE.md` + `DETAILS.md`, `tools/CLAUDE.md` module map,
  `tools/DETAILS.md` § "Decision: a module, not a crate" and § The table's run shapes).
- **Intentions**: prove the whole path (table entry → `host_params` → crate handler → typed answer) on a tool whose
  behavior is already pinned, so any byte that moves is a bug. Land every shared move here so Wave 2 doesn't collide.
- **Landmines**: a `From<ToolFailure> for ToolError` placed outside `tools/` prints as a module reaching back into
  `tools` (`scripts/check/checks/DETAILS.md` § "The six traps"); keep the mapping a plain function in `tools/hosted/`.
  `queue` uses `crate::pluralize`; a message moving must keep its exact text (the wire fixture and the rail read it).
  The `Host` must exist before the first tool call, including on the E2E and capture paths. `module-cycles` isn't in
  `--fast`: run it.
- **Test plan**: the moved `queue` tests pass unchanged in the crate; `tools_list_snapshot.json` is byte-identical with
  no `UPDATE_SNAPSHOT`; a crate test drives `queue` through a fake `Host` over `cmdr_operations::testing`; the app's
  existing `queue` capability tests pass. `pnpm check index-crate-isolation`, `module-cycles`,
  `workspace-member-coverage`.
- **DONE**: `queue` runs from the crate in the dev app (pause and resume a real copy through MCP), every check above is
  green, and the docs name the crate and the new run shape.

### M1: the place vocabulary and resolver move into the crate

- **Scope**: move the pure half of `apps/desktop/src-tauri/src/location/` into `src/place/`: `Location`,
  `LocationInput`, `VolumeFact`, `VolumeFacts`, `IndexSources`, `RootSources`, `volume_root`, `ResolvedLocation`,
  `LocationMiss`, `NearbyVolume`, `resolve`, `nearby`, `miss.rs`, the pure parts of `same_share.rs`, and
  `share_identity.rs`, plus `VolumeKind` and `connection_state_token`. `ShareIdentity` takes the GUID as a small value
  (its canonical text, whether the server minted it, and its proof), built by `facts.rs` from `ServerGuid`, so the crate
  doesn't depend on `network`. The app's `crate::location` keeps `facts.rs`, `last_roots.rs`, `store_path.rs`, and
  re-exports the moved items so no other app file changes. Add the `VolumeFacts` seam, answered by `facts.rs`.
- **Files**: `location/*` (moved or slimmed), `tools/resources/volumes.rs` (re-export), crate `src/place/`,
  `src/host/volume_facts.rs`, `tools/hosted/`, `location`'s docs (`apps/desktop/src-tauri/src/location/` has none: the
  location contract lives in `tools/DETAILS.md` § The location contract; update its paths).
- **Intentions**: one resolver for both hosts. A core-only binary then supplies facts and nothing else.
- **Landmines**: `resolve_tests.rs` and `same_share_tests.rs` are the existing pins: move them, change no assertion.
  `transcript_179_tests.rs` (in `tools/`) must still pass untouched. `VolumeKind::token` must stay one mapping, shared
  with `cmdr://state` and `list_volumes`. A GUID proof rule (Samba `NameDerived` never groups) must survive the value
  type.
- **Test plan**: moved tests green unchanged; app tests using `crate::location` green; tools fixture unchanged.
- **DONE**: no file outside `location/` and `tools/resources/volumes.rs` changed in the app, and the resolver compiles
  with no app dependency.
- **Parallel with**: M2 (disjoint files except the hotspots).

### M2: the job reads

- **Scope**: move `operations_list` / `operations_get` (`tools/actions/operation_log.rs`) into `src/jobs/log.rs`, wire
  unchanged. Add `operation_status` (§ 5): `operationIds` (1–50; none means every in-flight op), `waitSeconds`. Add the
  `SettledOps` seam (the ring plus a settle and park subscription; the app tees it off the sink it already feeds the
  ring from).
- **Files**: `tools/actions/operation_log.rs` (removed or slimmed to `operations_rollback`, which stays until M10),
  crate `src/jobs/`, `src/host/settled_ops.rs`, `tools/hosted/`, `ui_state/terminal_ops.rs` (the subscription),
  hotspots.
- **Intentions**: an agent can follow any operation, its own or a person's, by id, and wait without spinning.
- **Landmines**: an id that aged off the ring and isn't journaled is `unknown`, ❌ never "still running" (the existing
  `classify_operation_complete` honesty). A wait must end on Stop (`CallCtx.cancel`) and on the client going away. A
  journal header's `rollbackable` is only final once the op settles: say `pending` before that.
- **Test plan**: moved tests unchanged; `operation_status` cells for queued, running, paused, settled (each outcome),
  unknown, and a wait that times out, settles mid-wait, and is cancelled, over `cmdr_operations::testing`; a wait test
  that fails if the handler polls (a fake subscription that never fires plus a counter on status reads).
- **DONE**: in the dev app, start a large copy from the window, then `operation_status` with `waitSeconds` reports live
  progress and returns on settle.
- **Parallel with**: M1.

### M3: `list_dir` moves

- **Scope**: move `tools/read/listing.rs` and `tools/read/listing/` (rows, readers, source, live, live_miss, gate) into
  `src/read/listing/`, with the `IndexReads`, `LiveListing`, and `Space` seams. Wire unchanged.
- **Files**: those app files (removed), crate `src/read/listing/`, `src/host/{index_reads,live_listing,space}.rs`,
  `tools/hosted/`, `table.rs` (one `run:`), `tools/DETAILS.md` paths.
- **Intentions**: the listing's rules (unknown sorts last, total order for paging, the live source's gate-first walk,
  the offline answer) move as they are; only their seams are new.
- **Landmines**: the disk-access gate must run BEFORE `lstat` touches a place (`tools/DETAILS.md` § The live source);
  the seam must keep that order, ❌ never `canonicalize` first. The live read's single-flight slot per volume and its
  abandon-on-deadline behavior are app runtime facts: keep them behind the seam with their tests. `sizeIsUpdating` needs
  the walked ground from the same instant as the rest of `VolumeView`.
- **Test plan**: every moved test unchanged; fixture unchanged; `transcript_179_tests.rs` green.
- **DONE**: `list_dir` runs from the crate on a local disk, an archive, and a connected share in the dev app.
- **Parallel with**: M4, M6, M7.

### M4: `search` moves

- **Scope**: move `tools/actions/search.rs` and `tools/actions/search/` (placement, result) into `src/read/search/`,
  with a `LiveSearch` seam over the app's `search::run_live_collected`. Prefer moving `SearchQuery`, `LiveAnswer`, and
  `AnswerEnding` into `cmdr-search` (the search core) over mirroring them.
- **Files**: those app files, crate `src/read/search/`, `src/host/live_search.rs`, `apps/desktop/src-tauri/src/search/`
  (types only, if moved), `crates/cmdr-search/`, `tools/hosted/`, `table.rs`.
- **Landmines**: `matchCount` isn't a `total`; no `offset`; one drive per call. `ai_search` and `open_search_dialog`
  share the scope fields in `agent_path::fields`: leave their entries alone.
- **Test plan**: moved tests unchanged; fixture unchanged.
- **DONE**: `search` runs from the crate, indexed and unindexed drive.
- **Parallel with**: M3, M6, M7.

### M5: `folder_sizes` (new)

- **Scope**: `paths` (1–200) + optional `volumeId`; per row its `location`, `kind`, and size with `list_dir`'s
  `SizeClaim` and coverage (index answer, offline index dated, or `notIndexed` with no number). Files get their size
  from the index row, else one bounded stat through the volume.
- **Files**: crate `src/read/sizes.rs`, `src/schemas/`, hotspots.
- **Intentions**: "how big is this, before I copy it" in one call, across folders.
- **Landmines**: ❌ no live recursive walk here (a walk is the operation's own preview); an unknown size is absent,
  never `0 B`; a symlinked folder earns no recursive total (`RowKind`).
- **Test plan**: shaper cells for each coverage case and both qualifiers; the budget cut.
- **DONE**: sizes for a mix of indexed folders, files, and an unindexed share answer honestly in the dev app.
- **Parallel with**: M8. **After**: M3.

### M6: `about_item` moves

- **Scope**: move `tools/read/about.rs` into `src/read/about.rs` with an `About` seam over `about::lookup::look_up`
  (returning `cmdr_about::model::ModelCard`). `how_cmdr_knows` moves with it.
- **Files**: `tools/read/about.rs`, crate `src/read/about.rs`, `src/host/about.rs`, `tools/hosted/`, `table.rs`.
- **Landmines**: on a turn Cmdr started, network and device volumes are asked nothing; the seam needs the origin's "user
  started" bit, so `CallCtx` grows `user_started: bool` here (an outside client counts as user-started).
- **Test plan**: moved tests (`tools/tests/about_item_tests.rs`) unchanged; fixture unchanged.
- **DONE**: `about_item` runs from the crate.
- **Parallel with**: M3, M4, M7.

### M7: instant writes and the write plumbing

- **Scope**: the shared write layer in `src/write/`: parsing `paths` / `volumeId` / `destination` /
  `destinationVolumeId`, placing both ends through the resolver (live volume required), `sourcesSpanVolumes`, the
  `WriteIntent` type (kind, sources, destination, policy, rollbackable-as-known, expected sources), and the start and
  settled result shapes (§ 6). Tools: `create_folder` (`parent` + `name`), `create_file`, `tag_items`
  (`needs: Needs::ColorTags`), all `LightWrite`.
- **Files**: crate `src/write/`, `src/schemas/`, hotspots, `agent_path_tests.rs` (`PATH_SHAPED` gains `destination`).
- **Intentions**: every later write tool is a small file over this layer.
- **Landmines**: `destination` isn't in `PATH_SHAPED` today, so a missing `fields` entry would pass silently: add it in
  this milestone. A create's `parent` is `Use::WriteTarget`, sources are `Use::WriteSource` (last name not followed).
  `create_*_managed_as` takes the initiator: pass the caller's.
- **Test plan**: intent cells (each miss, each side, spanning volumes); create and tag over a temp dir and an
  `InMemoryVolume`; journal rows credit `agent` / `aiClient`.
- **DONE**: an outside client creates a folder and a file and tags them by path in the dev app, and `operations_list`
  shows each credited to `aiClient`.
- **Parallel with**: M3, M4, M6. **After**: M1, M2.

### M8: transfer safety, then `copy_items` and `extract_archive`

- **Scope**:
  - **The `ContentGate` seam**: a source the sensitive rules name refuses as `protected` in `sources.refused`; a
    protected entry INSIDE a source folder is left out and counted (`protectedLeftOut`), through a leave-out hook in
    `cmdr-operations` next to `os_junk_files` (decision for David, § Decisions).
  - **Unattended answers** in `cmdr-operations`: an op started with them never parks on a person. Conflicts by policy (§
    7), sources gone → continue without and report, Locked items → skip and report, a space shortfall → `Refuse`.
  - **The ask**: `AskFacts::PathWrite { kind, count, names, source, destination, rollbackable }`, its copy in
    `apps/desktop/src/lib/tool-ask/`, and `ask_plans::plan_path_write` over the crate's `intent`.
  - **`ExpectedSources`** from the intent, so a source that changed after the yes is refused at admission.
  - **Tools**: `copy_items`, and `extract_archive` (`path` of an archive or a folder inside one, `destination`; a copy
    of its entries).
- **Files**: crate `src/write/{transfer,copy,extract}.rs`, `src/host/content_gate.rs`; `crates/cmdr-operations/` (the
  leave-out hook and the unattended config: `src/types.rs`, the conflict and preflight paths, their docs);
  `tools/sensitive.rs` (the transfer-source entry point), `tools/ask.rs`, `tools/ask_plans.rs`, `tools/hosted/`;
  `apps/desktop/src/lib/tool-ask/`; hotspots.
- **Intentions**: reversible doesn't mean private (`agent-access-plan.md` § Grants): the gate holds for transfer sources
  for every caller. And an operation an agent started finishes or stops on its own, never waiting on a window.
- **Landmines**: answering a question from inside a sink callback re-enters the engine; put the answers in the start's
  config instead. A conflict `Stop` default anywhere in the path would hang with no window: assert the policy is never
  `Stop`. The leave-out check is per folder and per landed file, ❌ never per chunk (the engine's seam rule). A symlink
  inside a copied folder copies as a link, which carries no contents: don't follow it to judge it. Extract of an
  encrypted entry has no password path: refuse typed.
- **Test plan**: TDD the gate (a source under `.ssh`, a folder holding `.ssh`, a `.env` file inside, a symlink to
  `.ssh`); unattended answers each over `cmdr_operations::testing` (no question event reaches the sink); copy
  local→local and local→`InMemoryVolume`, both policies, journal rows and rollbackability; extract from zip and 7z; the
  ask plan reads twice and refuses `changedWhileAsking` when a source changes between reads.
- **DONE**: with a window open and nothing selected, an outside client copies by path across two volume kinds and
  extracts an archive, after a tool-ask yes (or none in direct mode), and `operation_status` follows it to the end.
- **Parallel with**: M5. **After**: M7. Provisional on question 4 (§ Open items 1 and 3).

### M9a: `move_items` and `trash_items`

- **Scope**: both over M8's layer. Trash asks the engine's trash routing before start and refuses `noTrashHere` where
  only a permanent delete would happen.
- **Files**: crate `src/write/{move_items,trash}.rs`, hotspots.
- **Landmines**: `trash_files_start` is the local OS trash, guarded by `home_folder_guard`; a remote volume has none. A
  cross-volume move resolves conflicts at the final destination (`StagedConflictResolved`): its tests must show the
  status reporting it.
- **Test plan**: move same-volume and cross-volume, with each policy; trash on local and a refusal on a remote fake;
  rollback of each restores.
- **DONE**: move and trash by path work in the dev app and roll back from the window.
- **Parallel with**: M9b.

### M9b: `rename_items` and `compress_items`

- **Scope**: `rename_items` takes `renames: [{ path, newName }]` (1–10,000, one parent volume): one row through
  `rename_managed_as`, several through `start_renames`. `compress_items` takes `paths`, `destination` (the archive's
  path), optional `format`, and never overwrites an existing archive (refuses `destinationExists`).
- **Files**: crate `src/write/{rename,compress}.rs`, hotspots, `agent_path::fields` (`/renames/*/path`).
- **Landmines**: a new name is one name, never a path (`start_rename_by_move` refuses one; the tool refuses first with a
  typed reason). Swaps and chains in a batch are the engine's job: don't pre-sort.
- **Test plan**: single and batch rename, a swap, a refused name; compress to zip and 7z; rollback of each.
- **DONE**: both work by path in the dev app.
- **Parallel with**: M9a.

### M10: conflicts and rollback, final

- **Scope**: read question 4's note; confirm or replace each provisional pick in § Open items and § 7; build the
  rollback tool (provisional: `operations_rollback` moved and turned `Sensitive`, `AskFacts::Rollback`); make `intent`'s
  `rollbackable` match the note. Update this plan's picks into the crate's `DETAILS.md` as decisions.
- **Files**: crate `src/jobs/rollback.rs`, `src/write/intent.rs`, `tools/actions/operation_log.rs` (the last of it),
  `tools/ask.rs`, `tools/ask_plans.rs`, `tools/tests/tool_registry_tests/access.rs` (`EXPECTED_SENSITIVE_*` gains it,
  `EXPECTED_INITIATE_*` loses it, having read the handler), tool-ask copy, hotspots.
- **Landmines**: rollback verifies each item and skips drift (`cmdr-operation-log` must-knows); the tool reports the
  skip tally, ❌ never "rolled back" for a partial. Double rollback is guarded by `rolling_back`; surface that as typed.
- **Test plan**: roll back each write kind; a drifted item is skipped and reported; a running op's rollback.
- **DONE**: an agent rolls back its own copy by id.

### M11: close-out

- **Scope**: the done-when as an E2E (`apps/desktop/test/e2e-playwright/CLAUDE.md` first): with a window open and
  nothing selected, copy, move, trash, rename, compress, and extract by path across a local disk and the Docker SMB
  fixture, watch a long transfer by id, and roll one back, in direct mode. Then the adversarial conformance review
  against the invariants below and the docs audit (`docs/guides/multi-agent-refactors.md` § The loop, step 5). Tick
  #1213, update its status, and review `blocked` on the cards that waited.
- **DONE**: E2E green on Linux and macOS, the review finds nothing open, and the durable decisions live in the crate's
  `DETAILS.md`, so this spec can be wiped.

## Invariants (the close-out review checks each)

1. No `tauri`, `AppHandle`, `ToolCtx`, `ToolError`, `AskFacts`, or `Caller` in `crates/cmdr-agent-tools/`.
2. Every path-addressed tool has exactly one table entry and one `access`; no per-caller list exists.
3. No pane-driven tool changed behavior; the moved tools' wire bytes match the fixture before the move.
4. Every write starts with the caller's initiator, and its journal rows credit `agent` or `aiClient`.
5. Every path field is declared in `agent_path::fields`; `PATH_SHAPED` knows every path-shaped property name in use.
6. No transfer reads a protected source; a protected entry inside a source is left out and counted.
7. No agent-started operation can park on a person: no `Stop` policy, unattended answers on every start.
8. No permanent delete is reachable; trash refuses where a trash doesn't exist.
9. Every list fits one result with `total` / `returned` / `truncated`; no result reports a wrong zero or a queued op as
   done.
10. Waits subscribe; no handler polls the engine in a loop.
11. One resolver, one formatter, one result fitter, one settled-ops ring, one tool per question.

## Decisions for David

1. **A protected entry inside a copied folder**: (a) leave it out and count it (`protectedLeftOut`), or (b) refuse the
   whole call. Recommendation: (a). "Copy my home folder to the NAS" stays possible, nothing private moves, and the
   result says what stayed. Cost: a leave-out hook in the write engine beside the OS junk filter.
2. **No `overwrite` for agents** until the engine can move an overwritten file aside so rollback restores it.
   Recommendation: yes; `skip` and `keepBoth` cover the reversible cases, and an overwrite stays a person's act in the
   window.
3. **Move the existing path-addressed reads into the crate** (`list_dir`, `search`, `about_item`, `operations_*`,
   `queue`) rather than adding second tools. Recommendation: move them; it's more work (M3, M4, M6), and it's what keeps
   one tool per question and makes the core-only binary able to list and search.
4. **The tool names in § 9**, which `cmdr <verb>` inherits. Recommendation: accept them now, since renaming after #1995
   breaks scripts.
