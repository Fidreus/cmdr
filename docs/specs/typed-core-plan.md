# One typed core: the plan

**The problem** ([#2103](https://github.com/getcmdr/cmdr/issues/2103)): the window and the agents reach the same engines
through two doors, each with its own edge code, and an agent's write mostly rides the person's door: the pane `copy`
tool opens the window's dialog, and `mkdir` with a name round-trips through the frontend
(`apps/desktop/src-tauri/src/tools/actions/file_ops.rs`, `execute_create`). The card's idea: one typed core both doors
call, holding path checks, the initiator, and admission once.

**What reading the code found**: that core mostly exists. It's the engine crates: every door that writes calls the same
`Operations` start per verb, except move, which has two and lets the frontend pick. What differs between the doors
differs because the callers do, apart from a few decisions the window's door makes that belong to the engine or the
backend: which move engine runs, which volume a preview reads, and who started a write. So this plan makes the agent
door typed, gives every verb one door with its checks and routing in the engine, gets every write's credit right in the
backend, and cuts the rest of the window's migration. Verdict and criteria: § 6. Live bugs found on the way: § 7.

**Status**: designed 2026-12-19 against `36f978107a`; review rounds 1 and 2 folded in; more rounds next; nothing built.
Builds on `docs/specs/agent-access-plan.md` (umbrella [#1213](https://github.com/getcmdr/cmdr/issues/1213)) and reshapes
`docs/specs/agent-access-tools-plan.md` ([#1993](https://github.com/getcmdr/cmdr/issues/1993): M0, M1, M2, M3a, and M8a
built) before its Wave 2 goes on.

## Loud rules (every milestone, every agent)

- ❌ **No `serde_json::Value` in a typed operation's request, answer, or failure.** JSON lives only in the crate's
  adapter: decoding, shaping, failure mapping, and the schema.
- **Request types and their fields are `pub(crate)`**, so a field the operation never reads is a compiler warning.
- **One door per verb.** A verb has one public engine start that every door calls, and a check or routing choice that
  holds whoever calls lives inside it (`crates/cmdr-operations/src/routed_writes.rs` is the model). A door adds only
  what its caller needs. ❌ No new layer between a window command and the engine it calls.
- ❌ **A person is never a `Caller`.** `admit` changes only with [#1994](https://github.com/getcmdr/cmdr/issues/1994),
  which hands it a grant as data.
- **Provenance is decided in the backend** (from TC4a): who proposed, who opened a dialog, and whether a person edited a
  proposal are facts the backend holds; ❌ the frontend relays at most what the backend stamped.
- **One table, one `admit`, one path door, one ask gate, one result fitter**, as #1993's loud rules have it. The crate
  owns handlers and schemas, never the table's entries.
- **Characterize, then convert.** A converted tool's goldens pass unchanged; a text that has to move moves in its own
  reviewed commit that names it.
- **Provider-safe schemas**: a derived schema uses only the keywords today's hand schemas use (`type`, `properties`,
  `required`, `additionalProperties`, `items`, `enum`, `minimum`, `maximum`, `minItems`, `maxItems`, `description`),
  every object closed (nested too), a `type` on every property, and a flat object at the top.
- **Waits subscribe** to a host signal. ❌ No poll, ❌ no second sink seam.
- **The window's hot paths** (listing range reads, search streaming, progress events) get no new hop and no copy.
- Foreground commands only. Before each commit: `pnpm check --fast && pnpm check svelte-tests-related`,
  `pnpm check clippy`, and the Rust tests you touched; `pnpm check index-crate-isolation module-cycles` when the crate's
  dependencies change.

## What's there today (read 2026-12-19 at `36f978107a`)

- **Every door that writes calls the engine's starts**, adding only its own edge: the window's commands
  (`apps/desktop/src-tauri/src/commands/file_system/volume_copy.rs`, `write_ops.rs`, `commands/rename.rs`), the approval
  bridge ("an ORDINARY executor call": `apps/desktop/src-tauri/src/agent/suggested_ops/bridge/mod.rs`), and the browser
  demo (174 window commands answered by name over the same engines: `crates/cmdr-demo/src/operations_host/commands/`,
  listed in `apps/desktop/src/lib/demo/engine-command-names.ts`). #1993's path tools will too.
- **One start per verb, except move.** Copy has one entry (`copyBetweenVolumes`). Move has two: the window's
  `move_files` command calls `move_files_start` (the same-root local engine,
  `crates/cmdr-operations/src/write_start.rs`), `move_between_volumes` calls `start_volume_move`, and the frontend picks
  with `isVolumeMove` (`apps/desktop/src/lib/file-operations/transfer/transfer-dispatch.ts`), restating the engine's
  archive predicates in TS. The two aren't equivalent: `start_volume_move`'s dispatcher
  (`crates/cmdr-operations/src/transfer/volume/move.rs`) asks "same volume?" before "both local?", so a root→root move
  takes the per-entry `Volume::rename` path (`transfer/volume/move_same.rs`, `LocalPosixVolume::rename`), which has no
  cross-device fallback, where the local engine splits same-filesystem renames from staged copies
  (`transfer/move_op/dispatch.rs`). The approval bridge moves through `start_volume_move` (§ 7, bug 1).
- **The engines take the caller as data.** Every start takes an `Initiator`, most an optional `ExpectedSources`
  (`crates/cmdr-operations/src/source_binding.rs`), and the start configs (`WriteOperationConfig`, `VolumeCopyConfig`)
  an optional `StartAnswers` (`crates/cmdr-operations/src/types/start_answers.rs`: the clash answer,
  `requires_rollbackable`). The window and the approval bridge pass no answers, so a clash parks on the person; an
  agent's start passes them and never parks. One engine path, switched by data, and
  `crates/cmdr-operations/src/approved_op_parity_tests.rs` pins it: "Nothing in the engine knows who called it".
- **Checks and routing mostly live in the engine**: the routed-write refusal ("holds the line for every other caller
  (Ask Cmdr, MCP)", `routed_writes.rs`), the home-folder guard, and repeated-source collapsing. **The gaps are in the
  window's door**: `move_files_start` has no routed refusal, so the `move_files` command makes it (`write_ops.rs`,
  `local_transfer_request` → `reject_if_routed_over_a_parent`); `trash_files` makes that check twice, in the command and
  in `trash_files_start`; and the scan preview's routing (an archive or `.git` source read through its routed volume,
  the fix for a 0-file preview) is the command's `scan_preview_source_volume`, which the demo lacks (it passes `None`).
- **Provenance is part relayed, part guessed.** The window's write commands take an `initiator` the webview supplies
  (`write_ops.rs`, `volume_copy.rs`, `commands/rename.rs`, `commands/file_system/attributes.rs`,
  `commands/operation_log.rs`, `commands/sync.rs`); an agent-started dialog or round trip relays what `ToolCtx::stamp`
  put on its payload (`tools/actions/file_ops.rs`), and the guarded dialog's line words itself from it
  (`apps/desktop/src/lib/ui/started-elsewhere-guard.ts`). The approval bridge credits `Initiator::Agent` whoever
  proposed (`bridge/mod.rs`; `bulk_rename_initiator` in `commands/agent/bulk_rename.rs` knows only `Agent` and
  `AgentEdited`), though outside clients may propose (`Propose` is allowed for them in `tools/policy.rs`).
  `route_archive_move_out` takes no initiator at all (`crates/cmdr-operations/src/archive_edit/move_out.rs`). A sync's
  `agentEdited` is a touched flag in TS (`apps/desktop/src/lib/sync/sync-state.svelte.ts`), set by a preset load even
  when nothing ends up changed, and a preset that moves a folder opens a new session.
- **Path reading is one resolver, the caller as data**: `cmdr_fs::typed_path::TypedBy` (`Person` for the transfer box
  and Go to, `PersonViaCommandLine` for a deep link, `Agent` for tools). The window reads pane paths at
  `apps/desktop/src-tauri/src/commands/wire_path.rs`, where a pane's `..` is a sender bug; agents at
  `apps/desktop/src-tauri/src/tools/agent_path.rs`, which adds the off-volume link check and the U+FFFD check. Different
  trust, one primitive.
- **The window's door is typed and testable already.** Engine wire types derive `specta::Type` in their own crates
  (`cmdr-operations`, `cmdr-listing`, and `cmdr-fs` pin `specta` for it), and commands test without Tauri through their
  `_on` / `_with` twins (`copy_between_volumes_on`, `move_files_with`).
- **The agent door**: the table (`tools/table.rs`), then `admit` (`tools/policy.rs`: pure, `Caller::{Agent, External}`),
  the schema gate (`tools/params.rs`: required and closed, one level, types left to handlers), the path door, the ask
  gate, and a handler. A crate handler is `async fn(&Host, &CallCtx, &Value) -> ToolAnswer`, its schema a hand `json!`
  block (`crates/cmdr-agent-tools/src/schemas.rs`), its answer a hand-built map (`jobs/status.rs`). The app's best read
  tools already parse into options and answer a `Serialize` struct (`tools/read/listing.rs`: `ListOptions` in,
  `ListDirResult` out). `operations_list`'s `initiator` filter lists three of the journal's four initiators: no
  `agentEdited` (`crates/cmdr-operation-log/src/types.rs`).
- **Streams.** Jobs: the window gets every event through `TauriEventSink`
  (`apps/desktop/src-tauri/src/operations_host/sinks.rs`); agents get the engine's snapshot plus `SettledOps`' watch,
  fed beside it (`operations_host/terminal_effects.rs`). Listing: a pane's listing is a session
  (`commands/file_system/listing.rs` over `cmdr_listing::Listings`); `list_dir` is a page query (the index first, else
  one bounded read through `cmdr_listing::entries_as_stored`, capped at 10,000 entries: `tools/read/listing/live.rs`),
  sorted by byte order (`tools/read/listing.rs`, `sort_and_page`) where panes sort through `cmdr-collation`. Search:
  both through the app's `search/` host.
- **Dependencies**: `schemars` 1.2.1 (pulled in by `rmcp`) and `serde_path_to_error` 0.1.20 are already in `Cargo.lock`.
  Both are alive: schemars' latest stable is 1.2.3 (2026-10-12), and 0.1.20 is serde_path_to_error's latest (2025-09-15)
  (crates.io, read 2026-12-19). Strict tool schemas stay off for every provider
  (`apps/desktop/src-tauri/src/agent/llm/types.rs`), and the per-provider live smokes live in
  `apps/desktop/src-tauri/src/ai/smoke_providers.rs`.

## The decisions

### 1. The unit: a typed operation behind each tool, in `cmdr-agent-tools`

An operation is one caller-facing verb over explicit places: a typed request, a typed answer, typed failures, and a run
over the host's seams. Only its `shape` knows the wire.

```rust
// Crate-private, request types and fields included: the public surface stays one handler fn and one schema fn.
trait Tool {
    /// What the caller asked, its page included. Its derived schema is the tool's input schema.
    type Request: DeserializeOwned + JsonSchema;
    /// What it found or did: raw values, no spoken twins, no budget cut. A miss is an answer.
    type Answer;
    /// What only this tool refuses: one variant per `data.reason` token, carrying typed fields.
    type Refusal: WireRefusal;
    /// The operation itself.
    async fn run(host: &Host, call: &CallCtx, request: Self::Request) -> Result<Self::Answer, Failure<Self::Refusal>>;
    /// The adapter's half: the answer as a model reads it, fitted to the budget, numbers spoken.
    fn shape(answer: Self::Answer, budget: usize) -> Value;
}

/// What any operation can fail with besides its own refusals: one token set for every door.
enum Failure<R> { Tool(R), Unavailable(&'static str), Internal(String) }

// What the app's table names, its shape unchanged:
pub async fn copy_items(host: &Host, ctx: &CallCtx, params: &Value) -> ToolAnswer {
    json::run::<CopyItems>(host, ctx, params).await
}
```

A trait or a macro is the implementer's call; the parts aren't.

- **Decoding** is the adapter's, after the app's schema gate. A failure names its field from the deserializer's path
  (`serde_path_to_error`), the value it got from the params at that path, and what the field takes from its schema; ❌
  never a reading of serde's message. A clamp stays a clamp: a field the hand parser clamped (`jobs/log.rs`,
  `parse_limit`) decodes wide and clamps in `run`, where a narrow type would start refusing.
- **The schema is derived** through a transform that keeps only the allowed keywords: subschemas inlined, every object
  closed down to the leaves (schemars closes only a `deny_unknown_fields` struct), an `Option` as its inner type (and
  not required), a documented enum's `oneOf` of `const`s folded into one `enum` with the variants' docs moved into the
  field's description, and `default`, `format`, `title`, and `$schema` dropped. A request's enums are the tool's own
  types, ❌ never an engine type, so a contract changes only on purpose (adding `agentEdited` to `operations_list`'s
  filter is a decision, and a derive from `Initiator` would make it silently); their wire tokens keep today's spelling,
  `queue`'s snake_case ones included, by per-variant renames. Fallback, if TC1 shows the derive can't do this: the hand
  schema stays and a cell pins it to the type (properties, types, enums, required).
- **Failures map once**: a tool's own refusals and the shared `Failure` each map their token to `data.reason`, their
  fields to `data`, and their sentence to `message`, onto `ToolFailure`. One cell in the app lists every token across
  every door's refusals, the app's included (`directModeOff`, the schema gate's, the path door's), so a token means one
  thing everywhere; the CLI ([#1995](https://github.com/getcmdr/cmdr/issues/1995)) maps that set to exit codes.
- **The app's pane tools keep their shape**: they drive the window (acks, round trips), and nothing here needs them
  typed.
- **Why this is the unit**: the input contract gets one definition, so a declared but ignored param becomes a compiler
  warning (the same silent wrong zero the schema gate exists to stop); failures become a vocabulary three doors read
  alike; tests assert values.
- **Where**: `cmdr-agent-tools` as it is, no rename and no split. Considered:
  - **A new `cmdr-core` crate** that both doors call: a facade over the engines' own typed API, whose person side would
    have nothing to decide.
  - **Typed operations and the JSON adapter as two crates**: the operations' only consumer is the adapter (the window
    doesn't call them, and `cmdr` forwards JSON without linking the crate), so the line would guard nothing the
    signatures don't. Split once a second consumer exists.
  - **Operations inside the engine crates**: engines would learn text places, misses, the content gate, and intents.
  - **One crate per domain**: jobs, reads, and writes share `Host`, `CallCtx`, `place/`, and the fitter.
  - **A rename**: "agent tools" still says what it is, and a rename costs every import, doc, check, and ceiling entry.

### 2. Streams: each engine's own signal, projected per door

- **Jobs**: one source, the engine's per-operation events at the host's sink, projected twice: the window's Tauri events
  (every event, unchanged) and the agents' settled record with its watch (M2). Progress for agents comes from the same
  projection (TC3). One stream type isn't the goal: the window draws per-event detail (a clash to answer, an item done),
  an agent wants state and progress, and both read the same events, so they can't disagree.
- **Listing**: one model, `cmdr-listing`. The pane's session stays as it is (`start`, `file_range` over 200,000 rows,
  diffs), with no layer and no copy. An agent's page stays a bounded query over the same engine read. ❌ An agent never
  opens a pane session: a session brings watchers, a cache entry, diffs, and a navigation's side effects
  (`list_directory_start_streaming` notes foreground activity, tries the SMB pane upgrade, and announces the folder).
  What the two should share and don't is the name order (§ 5).
- **Search**: one model, `cmdr-search` behind the app's `search/` host. The window streams, an agent collects within a
  deadline, and #1993's M4 moves the agent's half. No change.

### 3. The caller axis: data at the engine and in `CallCtx`

- **At the engine** (built): `StartAnswers` (answer clashes at start, and under a grant do nothing beyond undo),
  `ExpectedSources` (hold the operation to what was shown or agreed), and `Initiator` (who's credited). A person's
  dialog passes neither of the first two; an agent's start passes both. The parity cells keep the engine blind to
  everything else.
- **At the agent door**: `admit(caller, access)` decides before an operation runs. The operation reads `CallCtx`
  (`initiator`, `cancel`, `started`, `agreed`, and #1994's grant scope): it starts from `agreed` when a person said yes
  and plans from the request otherwise, and under a grant it checks both ends against the grant's places. ❌ No
  operation calls `admit` or asks who's calling.
- **A person's interactive pieces** (the scan preview, the conflict scan, a live "replace?") are the window's flows over
  engine calls. An agent's preview is `dryRun`, and its answer to a clash is `onConflict` at start.
- **Provenance is decided where the facts are.** For an agent's own call the backend credits `Caller::initiator()`, as
  today. A proposal records who proposed it, and its approval credits that (TC4a). Whether a person changed an agent's
  proposal is the backend session's call, from the plan against the proposal (TC4a). For a dialog or round trip an agent
  opened, the frontend relays the backend's stamp until #1994 seals it (TC4b); a window command given no stamp credits
  the person.
- **Why a person isn't a caller**: every person cell of `admit` would say Allow. The window's guard is the person
  (dialogs, the started-elsewhere guard), and an approved proposal runs with the person's authority
  (`docs/design-principles.md`, "An approved action is the user's own") while the journal still credits who proposed it.
  A rule that binds a person too, such as an organization's, holds for every caller, so it belongs in the engine.
- **`admit` stays in the app** until a host without the app needs it
  ([#1997](https://github.com/getcmdr/cmdr/issues/1997)). It's pure, so it moves with the table then, unchanged.

### 4. The adapters

- **The window's**: today's Tauri commands, carrying the engines' specta types, so `bindings.ts` and
  `src/lib/tauri-commands/` keep their shape. The contract is `apps/desktop/src-tauri/src/commands/CLAUDE.md`'s: read
  the window's wire, add what only the window needs (the webview sink, the drop and cut claims, foreground notes, IPC
  reply deadlines), and call the verb's one engine start. Choosing an engine or a volume leaves the window's door (TC2a,
  TC2b), and so do provenance decisions (TC4a). A crate type that ever crosses to the window derives `specta::Type` in
  the crate, as `Location` does; ❌ never a mirror type in the app.
- **The JSON adapter** (MCP, Ask Cmdr, `cmdr <verb>`): the table, `admit`, the schema gate, the path door, and the ask
  gate stay in the app; then the crate's per-tool adapter decodes, runs, shapes, and maps failures. Paging belongs to
  the request (`offset`, `limit`, and `total` in the answer); the token budget belongs to the edge.
- **Ask Cmdr** is the same table's in-process client (`agent/tool_gate.rs` → `execute_tool`), and its results stay JSON
  (provider replay, the rail). `propose_rename_plan` keeps its own route.
- **The CLI** (#1995) reads the derived schemas and the failure tokens; `cmdr` stays thin and never links the crate.

### 5. What changes in #1993

- **Built**: M1's place vocabulary and M3a's `DiskAccess` stay as they are; `LocationInput` and the miss types are
  already the typed words the write requests use. M8a stays: it's § 3's engine half. M0's and M2's tools (`queue`,
  `queue_move_locked`, `operations_list`, `operations_get`, `operation_status`) convert in TC1, while `Host`, the seams,
  `CallCtx`, `ToolFailure`, and the `host_params` arm stay.
- **Moves to come** (M3b `list_dir`, M4 `search`, M6 `about_item`): characterize and move as planned, with a typed
  request and failures; each keeps the answer types it has (`ListDirResult`) and its shaping, so goldens hold byte for
  byte. M3b: `list_dir` sorts names by byte order where panes use `cmdr-collation`; leave that in the move and align it
  after, as its own reviewed answer change.
- **New tools** (M5, M7, M8b2, M8c, M9a, M9b, M10b): typed from the start. M7: a request type marks its path fields by
  type (read, write target, write source), and the crate answers `agent_path::fields` for its own tools from them, so a
  path field the door misses can't exist (#1993's `destination` landmine); `PATH_SHAPED` stays the net for the app's
  tools. M7's creates map the engine's typed refusal (`create_directory_managed_as`'s `MutationError`), ❌ never a hand
  name check like the pane `mkdir`'s (`tools/actions/file_ops.rs`), which words the same rule differently. M8b1: the
  gate's refusals (`protected`, `changedWhileAsking`, `destinationChanged`) are variants.
- **Order**: M9a and M10a run after TC2a (M9a needs the one move start; M10a edits the same move engines TC2a reorders);
  M10b runs after TC4a (rollback's credit); #1994 after TC4a, designing TC4b with its grant record.
- **The tools plan's text** (its handler-shape loud rule and § 3's code block) names the typed unit; TC1 amends it.

### 6. Verdict: split, with the window's share in

The card's promise, both doors reaching the engines through the same operations, already holds one layer down for every
verb but move. So the engines stay the core, the agent door goes typed, and the window takes the share that's a clear
win on its own.

**In, from the window's side, and why**:

- **One door per verb (TC2a, TC2b).** Move's second entry, the frontend's `isVolumeMove`, and the command's duplicate
  routed checks go, after the engine's dispatcher sends every both-local move to the local engine; the preview's routing
  moves into the engine. The frontend stops making a decision the engine already makes, the bridge's cross-device bug
  and the routed-write gap leave with the paths that had them, the demo gets the preview fix, and the code shrinks.
- **Credit decided in the backend (TC4a).** Proposals remember who proposed them, a move out of an archive carries its
  caller, and a sync's `agentEdited` comes from its session. "The initiator, once" is the card's own goal, and three of
  the four fixes are live bugs (§ 7).

**Designed with #1994 (TC4b)**: a sealed stamp the webview can carry and not change, so who opened a dialog, and later
which agent, never rides it as plain data. It earns its keep when the relayed fact becomes an identity.

**Still cut, behind the #1998 trigger**: a core layer between commands and engines, `admit` for a person, and moving job
control, the remaining writes, search, and listing behind a typed core API.

Judged by:

- **Fewer concepts**: the full migration adds two (a core facade over the engines' own calls, and a person caller that
  always gets Allow). TC2 and TC4a take two kinds of decision out of the window's door (engine routing, provenance), and
  the agent half removes one (the hand schema as a second definition).
- **One admission rule**: already true; nothing here changes it, since a person has nothing to admit.
- **Testability**: the full migration adds nothing (commands already test without Tauri). The agent half gives typed
  values and a failure vocabulary tests can enumerate; TC2a replaces two move starts with one.
- **A narrower window contract for [#1998](https://github.com/getcmdr/cmdr/issues/1998)**: its cheaper route is
  [#2099](https://github.com/getcmdr/cmdr/issues/2099)'s forwarding, which runs the same commands in the core's process;
  what that route needs is each command marked native or core, a list that costs no migration. TC2 and TC4a narrow the
  contract anyway: the window sends what a person picked, and the backend decides the rest.
- **Performance**: neutral. After TC2a a plain local move runs the local engine through either entry; the full
  migration's one risk, the listing hot path, goes with the cut.
- **Line count**: the card guessed a 1,000–3,000 cut for the full migration. Sampled across copy, move, trash, create,
  and pause, the edge around each engine call is window-only on one side (wire reading, IPC reply deadlines, the webview
  sink, claims) and agent-only on the other, so a shared layer would cut close to nothing and add a request type per
  operation. TC2 is net negative; the agent half comes out about even, its win being correctness.
- **Bugs removed**: schema-against-parse drift and a path field the door misses become unrepresentable (TC1, M7); TC2a
  fixes the bridge's cross-device move and deletes the entry with the routed-write gap before M9a reaches either; TC4a
  fixes three credit bugs.

**Costs and risks**: five agents (TC1, TC2a, TC2b, TC4a, and TC3 with #1995) plus review rounds, against the card's
19–25; the derive's output (a reviewed content diff, the fallback ready); goldens' key order; TC2a's reordered
dispatcher, which every local move through `start_volume_move` takes (characterized first, per kind and side); TC4a's
per-flow credit, pinned per command.

**What would make it a no**: TC1 can't keep the five tools' answers byte-identical (beyond its one named refusal
commit), or a provider refuses a derived schema and the fallback cell costs more than it catches: stop after TC1's first
commit and keep JSON handlers. TC2a: the reordered path can't match the local engine's results or speed for a plain
local move. TC4a: a flow turns up whose credit only the frontend can know (none found: every edit to a sync's review
reaches its backend session through `sync_set_action` and its siblings, and a preset re-open can hand the session's
record on).

**The rest of the window comes back only on a trigger**: #1998 picks the engine-by-engine split (its option c) because
#2099's forwarding fails on a hot path. A later plan then expands this order, smallest surface first: W1 job control and
the operation event stream (every write hands job control an id, so the stream comes first, ahead of the card's order),
W2 the remaining writes with their previews and probes, W3 search, and W4 listing, behind a gate that a 200,000-row
scroll benchmark doesn't move. A window feature that wants an agent-shaped answer (the transfer dialog showing
`plan_reversibility`'s verdict, say) calls the engine from its command, with no migration. Apart from this card: a
host-neutral command layer would let the browser demo stop mirroring 174 commands, a parity card if that mirror's drift
starts to bite (it has drifted already: § 7, bug 5).

**The card's open questions**: 1, a person's admission: nothing to decide (§ 3). 2, where the core lives: it's the
engines, and the typed agent operations live in `cmdr-agent-tools` (§ 1). 3, reshape #1993 now: yes, before Wave 2, so
no tool moves twice (§ 5). 4, measure the cut: sampled above. The explainer's extras: a drop claim stays in the window's
command (§ 4), listing stays put (§ 2), and one stream type isn't needed (§ 2).

### 7. Live bugs found while planning (the shipped macOS app, read 2026-12-19)

Each was verified by reading the code; the fixing milestone's first cell proves it before the fix.

1. **An approved agent move between two filesystems under the boot volume fails instead of copying.** The bridge's
   `start_volume_move` takes the same-volume rename path, which has no cross-device fallback (§ What's there today).
   Rare on macOS (a mount inside the boot volume that Cmdr doesn't list as its own volume, such as a FUSE mount in the
   home folder); common on Linux, which isn't shipped. Fixed by TC2a.
2. **An outside client's approved proposal is credited to Ask Cmdr** (`agent` where it should be `aiClient`): the bridge
   hard-codes `Initiator::Agent`. Reachable only with the MCP server on (a developer setting, off by default in release
   builds). Fixed by TC4a.
3. **A move out of an archive can't credit an agent**: no initiator reaches `route_archive_move_out`, so an agent-opened
   move out of a zip can't journal as the agent's. Fixed by TC4a, whose first cell pins what it journals today.
4. **A sync loaded from a preset journals `agentEdited` even when the plan ends up as proposed**: the flag records a
   touch, not a change. Fixed by TC4a.
5. **The browser demo doesn't resolve a typed `..` in the transfer box**: its copy hands the box's text to the engine as
   typed, where the desktop resolves it first (`crates/cmdr-demo/src/operations_host/commands/transfers.rs` against
   `commands/file_system/volume_copy.rs`). Not fixed here: a card of its own.
6. **`operations_list` can't filter for `agentEdited` operations**: its schema offers three of the journal's four
   initiators. A decision for TC1's reviewed content diff.

Not bugs, but they change in TC2a: a read-only refusal names the route's root and device on the routed path and the item
with no device on `move_files`, so a person's words depend on the entry the frontend picked.

## Milestones

TC1 before #1993's Wave 2 goes on; TC2a before M9a and M10a; TC2b before M9a; TC4a before M10b and #1994; TC4b inside
#1994's design; TC3 with #1995.

### TC1: the typed tool, proven on the five built job tools

- **Scope**: `schemars` (the lockfile's 1.x, already older than three days; `cargo deny check`) and
  `serde_path_to_error` in the crate. The unit, the shared `Failure`, and the adapter (`src/json.rs`: decode, run,
  shape, failure mapping, the derive and its transform). Convert `queue` and `queue_move_locked` (`jobs/queue.rs`),
  `operations_list` and `operations_get` (`jobs/log.rs`), and `operation_status` (`jobs/status.rs`); their five
  `schemas.rs` functions become derived. The token cell, in the app. Docs: the crate's C+D.md (the unit, the adapter,
  the transform, the fallback), `apps/desktop/src-tauri/src/tools/DETAILS.md` § Adding a tool, and the tools plan per
  § 5.
- **Intentions**: prove the unit where goldens show every byte. The app's table, `host_params`, `hosted/`, and the
  crate's public surface don't change, so neither does the `index-crate-isolation` ceiling.
- **Landmines**:
  - `queue` stays one flat object (an `action` enum with per-variant snake_case renames, and optional ids checked in
    `run`): a serde-tagged enum derives a top-level `oneOf`, which Anthropic refuses.
  - Under the app's `preserve_order`, a typed answer serializes in field order, so declare fields in the goldens' order,
    quirks included (`operations_list` rows lead with `devSummary`: `crates/cmdr-agent-tools/DETAILS.md` § The job
    reads). The crate's own build has no `preserve_order`, so its cells compare values, ❌ never text.
  - A golden that pins a bad-value refusal changes once, in its own reviewed commit, to the decode failure (field,
    value, what it takes); ❌ never keep the old words by decoding the field as a string, which drops its `enum` from
    the schema. `limit` keeps clamping past 1,000.
  - The derived schemas differ from the hand ones in content (an added `minimum: 0` on an unsigned field, say), so the
    fixture diff is reviewed line by line, each change named in the commit; ❌ none may loosen a contract. A request
    field's doc comment is text a model reads.
- **Test plan**: the first commit derives `operation_status`'s schema (its `waitSeconds` is an unsigned `Option`, the
  two shapes schemars spells differently) and proves it equal to the hand one, plus a cell that every derived schema
  uses only the allowed keywords. Then: `tools/tests/queue_golden_tests.rs` and `operation_log_golden_tests.rs` green,
  changed only by the named refusal commit; the table's structural tests
  (`every_tool_in_the_table_closes_its_schema_all_the_way_down`,
  `every_declared_property_has_a_type_a_local_server_can_read`); the tools-list fixture regenerated
  (`UPDATE_SNAPSHOT=1`) with its diff reviewed; a cell per failure variant; the token cell; `operation_status`'s no-poll
  cell unchanged.
- **DONE**: in the dev app, `queue` pauses and resumes a real copy over MCP and `operation_status` waits it out, both
  typed; one live smoke per provider (`ai/smoke_providers.rs`) sends a derived schema and gets a tool call back; the
  tools plan amended.

### TC2a: one move door, the local engine first

- **Scope**: characterize, then fix the dispatcher, then delete. (1) Cells through today's two entries: a plain local
  move, a root→root move across a filesystem boundary, archive moves both ways, each routed refusal by kind and side;
  the cross-device cell fails through `start_volume_move` today. (2) `start_volume_move`'s dispatcher sends a both-local
  move with no new names to the local engine (`local_move_start`, which splits same-filesystem renames from staged
  copies) before it asks "same volume?"; a rename that runs as a move keeps the same-volume path. (3) The window moves
  through `move_between_volumes` alone: `move_files`, its `moveFiles` wrapper, `isVolumeMove`, and
  `reject_if_routed_over_a_parent` go; `move_files_start` becomes crate-private (its engine cells stay) or goes; the
  demo drops its `move_files` mirror.
- **Intentions**: one move start every door calls, running the local engine for every local move, so the frontend picks
  nothing and the bridge's agent moves behave as the person's.
- **Landmines**:
  - Keep what `move_files` gave a plain local move, each with a cell: the home-folder guard, leaf validation
    (`validate_leaves_for_route`), lanes and sides (real ones now, where `move_files` passed none), a `~` in the box
    (the engine's `resolve_dest_path` expands it), the Explorer-cut claim (`clipboard::cut_paste`), and `StartClock`'s
    laps (#1952 reads them). `move_files` also expanded a `~` in sources: confirm no caller sends one (pane rows are
    absolute).
  - A move through `start_volume_move` gains the queue's Retry (`routing.rs` attaches a recipe): keep it, with a cell
    that a retried local move moves only what's left.
  - The conflict defaults agree today (`'stop'` on one entry, unset on the other, which the engine reads as `Stop`): a
    cell keeps them agreeing.
  - A destination inside a read-only view (the `.git` portal, a restic view) refuses through the routed path, now naming
    the route's root and device: check `transfer-error-messages.ts` words it, and pin the new words. The window's restic
    check confirmed with I/O (`file_system/restic/wiring.rs`) where `route_serving` fails closed on a folder it can't
    decide: keep a person's answer where it was (the app's seam answer may confirm with I/O too), or pin the new
    refusal.
  - `desktop-ipc-unused` and the demo's coverage (`coverage.test.ts`, `engine_command_names_test.rs`) fail until every
    trace of `move_files` goes, the `apps/desktop/src/lib/ipc/` examples included.
- **Test plan**: step 1's cells, green through `move_between_volumes` alone after step 3, the cross-device one included;
  the approval bridge's move cells; `operations_host/backend_suites/` and `operations_host/portal_rename_tests.rs`
  green; a local move's start time unchanged.
- **DONE**: one public move start; the frontend picks no engine; an approved agent move across a filesystem boundary
  copies.

### TC2b: the preview's routing in the engine, and the audit

- **Scope**: `Operations::start_scan_preview` takes the volume id alone and picks a routed volume itself through its
  `OperationVolumes` seam, as `scan_preview_source_volume` does today; the command passes the id. `trash_files`'
  duplicate routed check goes (`trash_files_start` refuses routed sources already). Then the audit: the window's write
  and job commands (`commands/file_system/{write_ops,volume_copy,attributes}.rs`, `commands/rename.rs`,
  `commands/operation_log.rs`), plus `rename_file`'s volume guess (`local_volume_id_for_path`), `prepare_search_index`'s
  warm-up (`commands/search.rs`), and the pane `mkdir`'s hand name checks. Each moves into its engine start with a cell,
  or `apps/desktop/src-tauri/src/commands/DETAILS.md` lists it with why it's the caller's.
- **Intentions**: no door picks a volume or repeats a check the engine owns.
- **Landmines**: the preview's routed pick runs before the scan watchdog exists, so it keeps its own bound (15 s today)
  and falls back to the parent volume. Trash's refusal keeps its variant and side.
- **Test plan**: an archive and a `.git` source scan through their routed volumes from the engine, the demo's host
  included; trash's routed refusals unchanged in kind.
- **DONE**: no window command checks or routes anything its engine start doesn't, and the audit's list is in
  `commands/DETAILS.md`.

### TC3: progress for agents, from the same projection (with #1995)

- **Scope**: the signal `operation_status` waits on also ticks when an operation's progress publishes, throttled to the
  engine's progress interval and fed where the settled record is. A wait may end on progress, and a door that streams
  (#1995's `--wait`, MCP progress where the transport carries it) forwards each tick. The param's name is #1995's to
  settle.
- **Intentions**: live progress with no poll and no second sink.
- **Landmines**: the window's events and their order (`operations_host/terminal_effects.rs`) don't change; a tick never
  wakes a wait faster than the progress interval.
- **Test plan**: a wait woken by progress reads once per tick; the no-poll cell (a silent signal, two reads) holds; a
  throttle cell.
- **DONE**: a `cmdr` copy with `--wait` shows live progress in the dev app, with no poll.

### TC4a: every write credits who started it (before M10b and #1994)

- **Scope**:
  - **Proposals** record their proposer's `Initiator` (the propose call's `Caller::initiator()`; #1994 adds which agent)
    on the proposal row, through a store migration, and the approval bridge and `bulk_rename_initiator` read it: an
    outside client's approved proposal credits `aiClient`, and a reviewed edit still makes it mixed provenance.
  - **The archive move-out** takes its caller's initiator (`route_archive_move_out`).
  - **Sync**: the session records its proposal's provenance at `sync_open` and hands it on when a preset re-opens the
    dialog on new folders; `sync_start` stops taking an initiator, and the session decides `agentEdited` from the plan
    against the proposal, as `commands/agent/bulk_rename.rs` decides a bulk rename's.
- **Intentions**: every provenance decision is the backend's; the frontend relays only the stamp on an agent-opened
  dialog or round trip (sealed in TC4b).
- **Landmines**: the proposal row's new column is an appended `Migration` in the agent store's ladder
  (`apps/desktop/src-tauri/src/agent/store/CLAUDE.md`), and a row stored before it reads as `agent`, today's credit for
  every stored proposal. "Edited" is a diff against the proposal, ❌ never a touch: a preset that lands back on the
  proposed plan isn't an edit. The guard's line keeps its initiator (`started-elsewhere-guard.ts`).
- **Test plan**: per command that takes an initiator today (`write_ops.rs`: create, delete, trash; `volume_copy.rs`:
  copy, move, rename by move, compress; `rename.rs`: rename, move to trash; `attributes.rs`; `operation_log.rs`:
  rollback; `sync.rs`; `agent/bulk_rename.rs`), a cell that an agent-opened flow credits the agent and a person's own
  credits `user`. Plus: an outside client's approved proposal credits `aiClient`; an agent-opened move out of a zip
  credits the agent (first pinning what it journals today); a preset that changes nothing journals `agent`, and one that
  changes a row journals `agentEdited`.
- **DONE**: § 7's bugs 2, 3, and 4 are fixed and pinned, and no command decides provenance from a frontend flag.

### TC4b: a sealed stamp (inside #1994's design)

- **Scope**: `ToolCtx::stamp` adds a sealed value beside the display `initiator`: the backend's own MAC over the
  initiator and, with #1994, which agent, keyed per process, so nothing is stored and nothing expires. Write commands
  unseal it and never read the display field; a missing stamp credits the person, and one that fails to unseal credits
  `aiClient`, ❌ never `user` (today's rule in `mcp-listeners.ts`).
- **Intentions**: when the relayed fact becomes an identity, the webview can carry it and can't change it.
- **Landmines**: the guard keeps reading the display field; a stamp from before a restart fails to unseal, so it credits
  `aiClient`.
- **Test plan**: a forged, altered, and pre-restart stamp each credit `aiClient`; an intact one credits its agent.
- **DONE**: decided and built with #1994's grant record; no write command reads provenance from plain wire data.

## Invariants (the close-out review checks each)

1. No `serde_json::Value` in a typed operation's request, answer, or failure; JSON only in the adapter.
2. Request types and their fields are `pub(crate)`.
3. Every crate tool's input schema derives from its request type (or a cell pins it there, under the fallback), uses
   only the allowed keywords, and is pinned by the tools-list fixture; a request's enums are the tool's own.
4. A miss is an answer; a failure is a typed variant, a tool's own or the shared `Failure`, whose `data.reason` token
   means one thing across every door; ❌ never classified by its words.
5. The budget cut, the paging remainder, and spoken twins happen in `shape`; `run` returns raw values, the caller's
   page, and totals.
6. One table, one `admit`, one path door, one ask gate; no `Caller` for a person; no operation calls `admit`.
7. One door per verb: each verb has one public engine start that every door calls, holding the checks and routing that
   apply to every caller; no door repeats them, and the frontend picks no engine. Every local move runs the local
   engine.
8. Provenance is decided in the backend: who proposed, who opened, and whether a person edited; the frontend relays only
   a backend stamp (sealed from TC4b).
9. Agents' waits subscribe to a host signal fed beside the window's events: no poll, no second sink seam.
10. Window commands call their engine directly; no hot path gained a hop or a copy.
11. Converted and moved tools' goldens match their earlier commit, or a reviewed commit names each text that moved.
12. A crate tool's path fields come from its request type (from M7), and every path field passes the path door.

## For David

1. **The window's share**: TC2a and TC2b (one door per verb, the local engine first) land; the core layer and the rest
   of the migration stay cut behind the #1998 trigger. Recommended: yes.
2. **TC4a**: credit decided in the backend (proposals remember their proposer, sync decides `agentEdited` from a real
   diff, the archive move-out carries its caller). Recommended: yes, before M10b and #1994.
3. **TC4b**: a sealed stamp so the webview never carries an agent's identity as plain data. Recommended: decide inside
   #1994's design, leaning yes.
4. **Derive tool schemas from the typed requests** (schemars, already in the lockfile), with one reviewed content diff
   of the tools-list fixture. Recommended: yes, with the hand-schema fallback.
5. **Keep the crate's name** (`cmdr-agent-tools`, no `cmdr-core`). Recommended: keep.
