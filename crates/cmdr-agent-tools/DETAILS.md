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
  / `freshness_token`). The plan adds the place vocabulary and resolver, the job shaping, and `WriteIntent`'s fields.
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

**In the app** (`apps/desktop/src-tauri/src/tools/hosted/mod.rs`): `host(app)` manages a `HostSlot` on the app on first
use (so a test's bare `tauri::test::mock_app()` gets one the same way), builds it in `build_host`, and caches it only
once the write engine is installed. Freezing a host built before `install` would keep its "nothing running" answer
forever; the app can't reach that, since `setup()` installs the engine first. `call_ctx` maps `ToolCtx` onto `CallCtx`
(`initiator` from the caller, `started` from the turn's origin, an outside client counting as person-started), and
`tool_result` / `tool_error` map `ToolFailure` back onto `ToolError` field for field, as plain functions (a `From` would
read as a reach back into `tools`: `scripts/check/checks/DETAILS.md` § "The six traps").

**Decision: `WriteIntent` is declared empty now.** `CallCtx.agreed` holds what a person agreed to, so the field exists
before the write tools fill the type, and `CallCtx` doesn't change shape later. It's `#[non_exhaustive]`, so a host
can't build one by hand.

## The shared helpers

- **One fitter, one estimate.** `fit_to_result_budget` takes the budget as a value; the app's
  `tools::fit_to_result_budget` wraps it at `MAX_TOOL_RESULT_TOKENS`. The estimate (`CHARS_PER_TOKEN_ESTIMATE`,
  `estimate_tokens_str`, `estimate_serialized_tokens`) lives here and `agent::chat::budget` re-exports it, so the
  agent's elision and every tool's self-cap still share ONE divisor.
- **The shown-text helpers** are re-exported from the app's `tools/read/mod.rs`; `shown_location` stays there, since
  `Location` is the app's until the place vocabulary moves in.
- **Counts group through `cmdr_fs::pluralize::grouped`.** The app's `format_number` was a second copy of it, so it's
  gone rather than moved.
- **Dates**: the formatters already live in `cmdr-search`, as `LocalDays::format_date` / `format_datetime` over a zone
  value. A tool that formats dates takes a `LocalDays` from its host; nothing moved for them.

## The public surface

Capped by `index-crate-isolation` at exactly what's exposed (measured 2026-12-19): 23 root promises, two public modules,
four items in them. Item by item:

- **Call types (4)**: `CallCtx`, `WriteIntent`, `ToolFailure`, `ToolAnswer`. Every handler's signature.
- **The host (2)**: `Host`, `HostBuilder`. No `HandleType`: `Host` is a struct of values and seams, not a handle with
  behavior.
- **Seams (2)**: `DiskAccess` and its `DiskAccessFact`. A host implements the trait, so it's public with its answer
  type; each later seam adds its trait (and its answer type, if it has one).
- **The fitter and estimate (5)**: `fit_to_result_budget`, `FittedItems`, `estimate_serialized_tokens`,
  `estimate_tokens_str`, `CHARS_PER_TOKEN_ESTIMATE`. Single-sourced here for the app's agent and tools alike.
- **Shared shapers (8)**: `is_false`, `is_zero`, `holds_escape`, `shown`, `shown_opt`, `string_list_param`,
  `status_token`, `freshness_token`. The app's tools and the crate's both read them, so one copy.
- **`pub mod schemas` (2 items)**: `queue`, `queue_move_locked`. One fn per tool, named after it, so the app's table
  names `cmdr_agent_tools::schemas::<tool>()`.
- **`pub mod jobs` (2 items)**: `queue`, `queue_move_locked`, the handlers.

Each later tool adds one fn to `schemas` and one to its family's module (and a family's first tool one public module):
raise the ceiling in the same commit, adding the item here.

## Testing

- **Crate cells** build a `Host` over `TestOperations` (`src/test_support.rs`) and park operations with
  `QueuedOperationFixture`, so each cell owns its engine. The engine-not-installed answers are pinned only here: the
  app's test binary always builds an engine.
- **The app's golden cells** (`apps/desktop/src-tauri/src/tools/tests/queue_golden_tests.rs`) run each tool through
  `execute_tool` on a mock app and pin the whole answer: text, or code, message, and data. A moved tool's goldens land
  before the move and pass unchanged after it.
- **Wire bytes**: the app's tools-list fixture pins schemas (the app builds serde_json with `preserve_order`, so a
  schema's keys serialize in authored order). The crate's own tests run without it, so ❌ don't compare a schema's text
  here.
