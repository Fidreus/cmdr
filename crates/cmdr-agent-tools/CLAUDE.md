# cmdr-agent-tools

The path-addressed agent tools: explicit places in, typed results out, no pane. Handlers and their JSON schemas,
Tauri-free, so the desktop app and a core-only binary host the same tools. The app hosts it from `tools/hosted/`; the
plan is `docs/specs/agent-access-tools-plan.md` (#1993).

## Module map

- **host/**: `Host` (plain values as fields; one seam trait per file: `volume_facts.rs`, `disk_access.rs`,
  `log_reads.rs`, `settled_ops.rs`, `about.rs`, `live_search.rs`, `index_reads.rs`, `live_listing.rs`, `space.rs`,
  `tags.rs`, `content_gate.rs`) and `HostBuilder`.
- **place/**: `Location`, the one pure resolver over `VolumeFacts`, the miss shape, and the same-share proof. The app
  re-exports it under `crate::location::*` and answers the `VolumeFacts` seam.
- **read/**: the path-addressed reads: `about_item`, `search`, `sizes.rs` (`folder_sizes`: many sizes, each with its
  coverage, no live walk), and `listing/` (`list_dir`: the index, one bounded live read, or an offline index, with
  honest coverage; `stat.rs`: the bounded stat both reuse).
- **write/**: the write tools (`create_folder`, `create_file`, `tag_items`, `copy_items`, `move_items`, `trash_items`,
  `extract_archive`) and their plan; the transfer layer they run on (the sensitive gate over every end, the held
  destination). **path_fields.rs**: path fields read off request types.
- **ctx.rs**: `CallCtx`, `WriteIntent`, `ToolFailure`, `ToolAnswer`. **jobs/**: operations by id (`queue`,
  `operations_list` / `operations_get`, `operation_status`). **schemas.rs**: one fn per tool.
- **tool.rs** + **json.rs**: the typed unit (`Tool`, `WireRefusal`, `Failure`) and its one JSON adapter (decode, run,
  shape, failure mapping, the schema derive).
- **budget.rs**: the one size estimate and result fitter. **shown.rs**, **params.rs**, **index_status.rs**: shapers the
  app's tools share.

## Must-knows

- ❌ **No `tauri`, no app type, no `AppHandle`.** Held by `index-crate-isolation`. A handler that seems to need the app
  gets a seam that reports a FACT, ❌ never a word.
- **Every tool is a typed `Tool`** (`tool.rs`): a request type (its derived schema is the input schema), an answer, and
  refusals as types, behind one handler fn that calls `json::run::<T>`. The app's table entry (with its `access`) stays
  in `tools/table.rs`; ❌ the crate owns no entry, no `admit`, no gate. ❌ No `serde_json::Value` in a request, answer,
  or refusal. A refusal's token rides `data.refusal`, listed in the app's `tools/refusal_tokens.rs`.
- **Characterize, then move.** Golden results through the app's dispatch land FIRST and pass unchanged after. ❌ A moved
  tool's texts don't move a byte outside a named, reviewed commit.
- **Adding a seam is append-only** (`src/host/mod.rs`). A missing seam answers a typed "unavailable", ❌ never a panic.
- **Spawn, wait, and read the clock through the host** (`Host::runtime`, `cmdr_fs::rt`); `clippy.toml` refuses ambient
  ones. ❌ **A wait never polls**: subscribe to a seam's signal before the first read (`operation_status` over
  `SettledOps`), and a test counts the reads.
- **A path field is declared by its TYPE** (`WriteTargetText`, `WriteSourceText`): the host's path door reads
  `path_fields(tool)` off the request types.
- **A write plans first** (undo's verdict is the engine's `plan_reversibility`, ❌ never a table here); `dryRun` starts
  nothing; every engine call passes `CallCtx.initiator`; ❌ no name check here, the engine's `MutationError` maps onto
  typed refusals.
- **A transfer runs from what a person agreed to** (`CallCtx::agreed`), ❌ never a re-derived intent; the gate and the
  destination's identity run again at the start (`DETAILS.md` § The transfer layer).
- **Place a path only through `place::resolve`** over the host's `volume_facts()`; a miss is an `Ok`
  (`LocationMissResult`), ❌ never a `ToolFailure`.
- **A list fits one result**: `fit_to_result_budget(items, host.max_result_tokens())`, voicing `total` / `returned` /
  `truncated`.
- **The surface is capped** (`index-crate-isolation-ceilings.go`): each new tool adds one fn to `schemas` and one to its
  family's module. Raise the ceiling with it, argued in `DETAILS.md` § The public surface.

Why it's shaped this way, the host, and the surface: `DETAILS.md`. Read it before any non-trivial work here.
