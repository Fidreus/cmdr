# Agent grants: the build plan

**The problem**: with no window open there's nobody to click, so an outside agent can do nothing useful in Cmdr, and
direct mode, which skips the person, is rightly impossible in a release build. This plan builds the standing permission
a person makes once per agent at the window (a **grant**), the scope every outside agent works in, the dialog,
Settings > Agents, the queue for everything outside a grant, and the signing that makes grants unforgeable on macOS.

**Issue**: [#1994](https://github.com/getcmdr/cmdr/issues/1994). Umbrella:
[#1213](https://github.com/getcmdr/cmdr/issues/1213), `docs/specs/agent-access-plan.md` § Grants. Builds on
`docs/specs/agent-access-tools-plan.md` (#1993, the path tools) and designs TC4b of `docs/specs/typed-core-plan.md`
(#2103). Evidence: the spike notes in `docs/notes/agent-access/`.

**Status**: planned 2026-12-20 against `a02b0a6098`; two self-review passes folded in (§ How this plan was reviewed).
Nothing built.

## What's binding

From the card and David's comments on it (2026-12-15 and 2026-12-19). A builder doesn't reopen these.

- **Shape** (card): a grant says which agent, which places, which kinds of action, whether it reads contents, and until
  when. Only a person makes one, at the window. Never grantable: the places macOS reserves for Full Disk Access, what
  the sensitive-content rules name (as a read AND as a transfer source), permanent delete, credentials, settings, and
  grants. Inside a grant, an action Cmdr can say up front is fully rollbackable runs with nobody there; both ends of a
  transfer must be inside. Everything else queues for a person. Reads are scoped too. Organizations can restrict or
  switch off grants and their defaults. Everything a granted agent does is recorded with which agent did it.
- **The design recommendation, approved as written** (David, 2026-12-19, the card's first comment): the request flow
  (the dialog opens by itself, behind the started-elsewhere guard, when the window is focused, otherwise it queues and
  is announced; one pending request per agent; "Don't allow" sticks), the dialog's layout and strings (§ 2 of that
  comment), one confirmation per agent with "Allow" as the default button, Settings > Agents as a top-level section
  between "AI" and "File systems" with § 3's contents, the menu bar dot plus a throttled notification, and "Personal use
  only" in three places. Until someone answers, an agent works under today's rule (window open, a person confirms
  anything sensitive, no contents).
- **Identity tier (b)** (David): every agent reached through a terminal or an interpreter counts as unverified, signed
  parent app or not. Its grant starts with what Cmdr lends unticked (external drives, network shares, saved servers,
  phones and devices, Desktop, Documents, Downloads, file contents).
- **Phones and devices** (MTP, ADB) are their own row.
- **No extra identity measures**: no default short grants, no re-confirm on a binary change, no pairing code, and no
  per-agent secret in the agent's config (the connect button writes only `cmdr mcp`; a self-declared client name shows
  as an unverified label).
- **Grants start on the agent's first call** (`cmdr setup` and onboarding only turn agent access on).

## Loud rules (every milestone, every agent)

- ❌ **Nothing answers for a person.** No tool, setting, file, environment variable, CLI flag, or MCP call creates,
  widens, or approves a grant. The grant writers take a `ByPerson` token only the grant IPC module can build (G6a).
- ❌ **Identity is a label, never a lock**, and no surface claims more: what the OS proves is shown as proven, a
  self-declared name only as "It calls itself …", and ❌ never in a title or a key.
- **`admit` stays pure and the only thing deciding.** Grants, scopes, and judgements are data it's handed. ❌ No handler
  decides run-or-queue. A tool still declares only what it does (`access`, and from G4a `reach`).
- **A scope judges the physical place**: links followed (a write source's last name not), `..` answered by the volume,
  names compared with the volume's case and Unicode folding, mounts by volume. ❌ Never a text `starts_with`.
- **Fail closed**: an unreadable store, an unknown identity, a check past its deadline, or a fact the host can't supply
  means less access, ❌ never more.
- **Nothing runs unattended unless it will be journaled and is fully rollbackable before it starts** (the engine's
  `plan_reversibility`, ❌ never a guess), and it runs from exactly the intent that was judged.
- **Every refusal is a typed token in `data.refusal`**, listed in `apps/desktop/src-tauri/src/tools/refusal_tokens.rs`
  (append-only). ❌ No result tells an agent what to say to its user: facts only (`agent-access-plan.md` Decision 10).
- **Ask Cmdr and the debug HTTP door don't change.** `Caller::Agent` and `Caller::External` keep every `admit` cell they
  have; the existing cells pin it.
- **English only** for new strings, each with a good `@key` description; the translator agent does the rest. Approved
  copy is used verbatim; new copy is lead-approved per `docs/style-guide.md` and David reviews it later.
- **Foreground commands only.** Before each commit: `pnpm check --fast && pnpm check svelte-tests-related`, plus
  `pnpm check clippy` (and `clippy-windows` for `cfg(windows)` code) and the Rust tests you touched.
  `pnpm check index-crate-isolation module-cycles` on any milestone that touches a crate's dependencies.
  `pnpm check pre-land` before `pnpm land`.

## What's there today (read 2026-12-20 at `a02b0a6098`)

- **The socket** (`apps/desktop/src-tauri/src/mcp/socket/`): owner-only folder, peer read at accept into a
  `PeerIdentity` (`peer_is_cmdr`, `IdentityLevel` App / CommandLine / Unknown from `platform/signing.rs::level_from`,
  and an `AgentLabel` of path, identifier, signer), the audit-token pin rechecked after every read (`pinned.rs`). The
  identity is only logged: `serve_connection` builds `CmdrMcpHandler::new(app, Door::Socket)` without it, and every call
  gets `ToolCtx::over_the_socket` (today's off-direct rule). On macOS the agent is `cmdr`'s parent when the peer passes
  `CMDR_REQUIREMENT`; a dev `cmdr-cli` is ad hoc, so in dev every agent reads as the `cmdr-cli` binary itself.
- **The rule** (`tools/policy.rs`): `admit(caller: Caller, access: Access) -> Verdict` (Allow, Ask, Refuse). `Caller` is
  `Copy`: `Agent { origin }` or `External { direct }`. `ToolCtx { caller, cancel, conversation_id, asked }` (33 struct
  literals). An outside client off direct mode: `Sensitive` asks, `ReadContents`, `Memory`, and `DevOnly` refuse, the
  rest (`LightWrite` included) allow, anywhere on disk.
- **The dispatch** (`tools/registry.rs::execute_tool`): `admit`, the schema gate, the path door
  (`tools/agent_path.rs::typed_params`, with `Use::Read`, `WriteTarget`, `WriteSource`; write places get a physical
  walk), the ask gate (`tools/ask.rs::gate`, a plan that reads twice), then the handler. The table is 82 entries in
  `tools/table.rs`.
- **The crate** (`crates/cmdr-agent-tools/`): `CallCtx { initiator, cancel, started, agreed }`, `WriteIntent` (kind,
  volume, sources, destination, policy, the engine's `Reversibility`), the `ContentGate` seam (`write_target` today;
  #1993 M8b1 adds `write_source`, the leave-out check, and `place_identity`). Built tools: `list_dir`, `search`,
  `folder_sizes`, `about_item`, the job tools, `create_folder`, `create_file`, `tag_items`.
- **The engine** (`crates/cmdr-operations/`): `StartAnswers { on_clash, requires_rollbackable, skips_folder_merges }`,
  `plan_reversibility`, `ExpectedSources`, and an `Initiator` on every start. "Nothing in the engine knows who called
  it" (`approved_op_parity_tests.rs`).
- **The journal** (`crates/cmdr-operation-log/`): `operations.initiator` (user, aiClient, agent, agentEdited), no "which
  agent" column, migrations at v7.
- **The proposal spine** (`apps/desktop/src-tauri/src/agent/store/proposals/`, `agent/suggested_ops/`): `NewGroup` with
  `proposer: Initiator` (TC4a), `GroupIntent` for move, copy, extract, compress, rename, trash, delete, and save-server
  (no create, no tag), the store ladder at v18. Validation lives inside the propose tool
  (`tools/suggestions/propose.rs::propose_in_thread`, JSON in). Groups sit with no window and never expire; approve and
  reject need the window. `SuggestedGroupView` doesn't carry the proposer.
- **The activity view** (#198, `agent/activity/`, `apps/desktop/src/lib/activity/`): sources AskCmdr,
  `OutsideClient { client_name }`, Person, Unattributed; `client_name` is always `None`.
- **Background mode** (`apps/desktop/src-tauri/src/background/`): the window is destroyed with no window open, the tray
  has one icon (`icons/tray/menu-bar.png`), a reserved slot for agent rows before Open Cmdr, and commands by registry id
  through `when_frontend_ready` (no payload). Tray labels are raw `menu.tray.*` keys with no plurals.
- **Notifications** (`apps/desktop/src-tauri/src/notifications/`): two IPC commands, nothing in Rust calls the platform
  arm, no click handling, no throttle.
- **Settings**: sections from `apps/desktop/src/lib/settings/settings-registry.ts` plus `TOP_LEVEL_ORDER` in
  `components/SettingsSidebar.svelte`, a block in `components/SettingsContent.svelte`, a title in `section-i18n.ts`;
  checklist `sections/CLAUDE.md`; the list is pinned by `test/e2e-playwright/settings.spec.ts`. Locked rows:
  `SettingRow.svelte` with `settings.managed.rowNote`.
- **Turning agents on**: there's no agent switch. The socket starts when `developer.mcpEnabled` is on
  (`mcp/config.rs::McpConfig::from_settings_and_env`, read in `lib.rs` setup), and `CMDR_MCP_ENABLED` overrides it **in
  every build**, release included (a gap G0 closes).
- **Secrets**: macOS keeps them in the legacy login keychain (`secrets/platform/macos/keychain.rs`); dev builds use
  `CMDR_SECRET_STORE=file` (`secrets.json`). Nothing uses the data protection keychain. `security-framework` 3.7.0 has
  `PasswordOptions::use_protected_keychain()` (needs the crate's `OSX_10_15` feature, off today) and `set_access_group`.
  `sha2`, `hmac`, and `blake3` are already in the workspace.
- **Signing**: `apps/desktop/src-tauri/Entitlements.plist` is a deliberately empty dict, and `tauri.macos.conf.json`
  points every macOS bundle at it, local builds included. Tauri 2.13.1 (bundler 2.11.1) has no provisioning-profile key;
  the profile ships through `bundle.macOS.files`. The release pipeline signs `Contents/Helpers/cmdr` itself
  (`release-pipeline.yml`, "Sign the cmdr command", identifier `com.veszelovszki.cmdr.cli`, no entitlements) and writes
  an overlay before `tauri bundle`; the bundler never re-signs `files` entries. Nothing checks entitlements.
- **The profile**: `~/Downloads/Cmdr_Developer_ID.provisionprofile` is "Cmdr Developer ID": App ID
  `83H6YAQMNP.com.veszelovszki.cmdr`, `com.apple.developer.team-identifier` `83H6YAQMNP`, `keychain-access-groups`
  `[83H6YAQMNP.*]`, all devices, created 2026-12-19, expires 2044-12-14, and it lists ONE certificate, "Developer ID
  Application: Rymdskottkarra AB", which expires 2031-03-03 (decoded with `security cms -D`, 2026-12-20).
- **Managed policy** (`apps/desktop/src-tauri/src/managed_policy/`): ten keys; a new key touches `keys.rs`, `mod.rs`,
  `locked.rs`, `policies.json`, the DETAILS catalog, the website's `public/mdm/` files, and `trust-mdm.ts`, held
  together by `public_docs_test.rs`. `DisableMCPServer` was kept out on 2026-10-05 "until an admin asks".

## What this plan settles

### 1. The caller: every socket connection is an agent with a standing

- **`Caller::Socket { standing: Standing }`**, a third arm beside `Agent` and `External` (which becomes the debug HTTP
  door's alone). `Standing` is `Copy`: `Granted { contents: bool }`, `Ungranted` (never seen, pending, expired, removed,
  or grants off by policy), or `NotAllowed`. `Caller` stays `Copy`, so `admit` still takes it by value and stays a pure
  function of small data (§ 4).
- **`ToolCtx.agent: Option<Arc<AgentCall>>`** carries the rest for socket callers: the `AgentKey`, the `AgentId`, the
  `AgentLabel`, and the call's `ResolvedScope`. The handler builds both from ONE lookup per call (G6a's book), so a
  removed grant stops the agent at its next call. A debug assertion holds `caller` and `agent` to each other.
- **The identity is the one pinned at accept**: `serve_connection` hands its `PeerIdentity` (as a `SocketPeer`) to the
  handler, which never re-reads a pid. A connection whose agent the kernel can't name at all (no path) has no key: no
  request, no grant, the `Ungranted` rule.
- `Caller::initiator()` is `AiClient` and `guarded()` is `true` for `Socket`, so dialogs it opens arm and the journal
  credits an outside client, plus which agent (§ 8).

### 2. Identity: what the OS proves is the key

- **`AgentKey { level: IdentityLevel, by: KeyBy }`**, with `KeyBy::CodeIdentity { identifier, team: Option<String> }`
  (macOS, a signature chaining to Apple's root) or `KeyBy::Executable { path, signer: Option<String> }` (Windows with
  its Authenticode signer, Linux, and any unsigned or ad hoc macOS agent). Team ID plus identifier survives app updates
  and moves, so a grant needs no re-confirm on a binary change (binding).
- **The level is part of the key.** Claude Desktop launched by LaunchServices (App) and the same binary started by
  another process (CommandLine) are two agents with two grants. Why: a same-user process that starts a signed app as its
  own child gets CommandLine, so it can't inherit the App-level grant and its lent places; the exec swap and config
  editing stay open, as the spike says, which is why the level is honest only as a label.
- **The self-declared client name is never part of the key.** Why: a key built from text the client sends would let a
  hostile process mint a new "agent" per request, and re-ask past "Don't allow" forever. It's stored in the label
  (latest seen, sanitized with `fact_text`, at most 100 characters) and shown as "It calls itself …".
- **`AgentId` is a hash of the key** (BLAKE3 over a canonical encoding, 16 bytes as hex). Why: attribution (§ 8) needs a
  stable id before any grant exists and across restarts, with nothing stored.
- **Strong is `IdentityLevel::App`; weak is `CommandLine` and `Unknown`** (tier (b)). Both can hold a grant; weak starts
  with the lent rows unticked.
- **Dev builds** (`E2E_HONORED`: debug or `playwright-e2e`): the peer counts as our `cmdr` when its executable is the
  running app's sibling `cmdr-cli`, so a dev agent is `cmdr-cli`'s parent as in release. ❌ Never compiled into a
  release build. Why: without it every dev agent is one identity and nothing about grants can be tried.
- **The residual, said plainly** (threat model § 2 gets it in G6a): a program running as the person can borrow a grant
  by posing as its agent (the exec swap, an edited agent config, a real agent run with its own prompt, a replaced
  unsigned binary at a granted path). What it gains is that grant's places and nothing more, which is why weak agents
  start with nothing lent.

### 3. The scope: what an agent may see and touch

- **The rows** (approved, plus tier (b)'s consequence): under "Home folder, drives, shares, and servers", the checkboxes
  Home folder, External drives, Network shares, Saved servers, Phones and devices; under Home folder, the lent folders
  as their own rows: Desktop, Documents, Downloads, "Pictures, Movies, and Music", and "iCloud Drive and cloud storage"
  (macOS; Windows and Linux name their media folders and have no cloud row). Or "Only the folders I pick": a list of
  folders on any volume.
- **Lent** means what Cmdr can reach that a same-user process can't without its own consent prompt: macOS's guarded
  folders (`cmdr_fs::tcc_paths`' per-folder and FileProvider anchors), external and network volumes, saved servers
  (Cmdr's credentials), and phones. The same rows and defaults hold on every OS, for one product; only the store's
  promise differs (§ 7).
- **Defaults**: an App-level agent starts with every row ticked, contents on, "Until I remove it". A weak agent starts
  with Home folder ticked, every lent row unticked, contents off, "Until I remove it" (no default short grants).
- **The baseline**: a socket caller with no live grant gets the home folder minus every lent folder, no other volume, no
  contents. That's roughly what any process running as the user reaches anyway, so an agent nobody allowed (or a
  same-user process posing as a new one) borrows nothing. See Open question 2.
- **Never grantable**, carved out of every scope, for names, contents, and both ends of a write: whatever
  `tools/sensitive.rs` classifies (credentials, browser data, message stores including Mail, Messages, and Safari,
  Cmdr's own data dir), and other apps' containers (`~/Library/Containers`, `~/Library/Group Containers`: chat databases
  and private app data no file task needs). A picked folder that is or sits inside one is refused when the person picks
  it. As a write target, the places a program starts from by itself stay refused too (the content gate's `Autostart`,
  whatever the scope).
- **One walk**: the physical place comes from `cmdr_fs::physical_walk::resolve_physical`, the walk the listing gate and
  the local reader's link following share, with the scope as its check, so each place on the way is judged before
  anything opens it, behind the same Full Disk Access gate `list_dir` uses.
- **`ResolvedScope`** (pure data, built per call from the grant or the baseline plus the host's current facts): include
  roots and exclude roots, each `{ volume_id, physical path, folding }`, plus `contents` and a host-supplied
  never-grantable predicate. Class rows resolve to the volumes mounted right now, so a drive plugged in later counts at
  its next call. `contains(&PlaceFacts) -> Inside | Outside | Never(kind)`.
- **A place is inside only on its own volume**: Home folder is a folder on the boot volume, so a share mounted at
  `~/mnt/nas` is a network share, inside only when Network shares is ticked or a picked folder on it holds it.
- **Scheme volumes** (direct SMB, SFTP, WebDAV, S3, MTP, ADB) aren't canonicalized: links there are the server's, so a
  place is its volume id plus its app path.

### 4. `admit` with grants

`admit(caller, facts: &CallFacts) -> Verdict`, where
`CallFacts { access, reach, pane_inside: Option<bool>, write: Option<WriteJudgement> }`. `Verdict` gains **`PlanFirst`**
(judge this write, then ask again) and **`Queue`**. The `Agent` and `External` arms read only `access`, as today.

For `Socket { standing }`, in order:

1. `NotAllowed` → Refuse `agentNotAllowed` (pending Open question 1).
2. `DevOnly` or `Memory` → Refuse `directModeOff`, as today.
3. `reach` is `Unscoped` → Refuse `unscopedTool`.
4. `reach` is `Pane` and `pane_inside == Some(false)` → Refuse `paneOutsideGrant`.
5. `ReadContents` → Allow when `Granted { contents: true }`, else Refuse `contentsNotGranted`. (The door already refused
   any input outside the scope.)
6. `LightWrite` with `reach: Pane` (the pane `mkdir`, `mkfile`, `tag`) → Allow: the pane is inside (rule 4).
7. `LightWrite` or `Sensitive` with `reach: Inputs`, no judgement yet → `PlanFirst`. With a judgement:
   - any place `Never` → Refuse `protected` (with `kind`);
   - `Granted`, every place inside, `FullyRollbackable`, history on, no journal fault → Allow (unattended);
   - `Granted`, otherwise → `Queue` when the verb can queue (copy, move, extract, compress, rename, trash), else Ask;
   - `Ungranted` and `LightWrite` → Allow when every place is inside the baseline, else Ask;
   - `Ungranted` and `Sensitive` → Ask (today's rule: a person confirms each).
8. `Sensitive` with any other `reach` (settings, quit, eject, indexing, remove a server, open under the cursor, and
   rollback until G10) → Ask, for every standing. Never grantable means a grant never runs these; a person still can.
9. Everything else (`Read`, `AppState`, `Initiate`, `Propose`, `Session`) → Allow; the door and the `reach` rules keep
   it inside the scope.

**The door refuses any path field outside the scope** (`outsideGrant`, or `protected` for a never-grantable place),
whatever its `Use`, unless the call goes through `PlanFirst`, where the write fields are judged instead. Why: a propose
tool's selector root, a sync's two folders, or a viewer's file outside the scope would otherwise let an agent learn
what's there from the answer. A search scope's include parts are judged; its `!` exclude parts reveal nothing and pass.

A dry run (`dryRun: true`) of a write with any place outside the scope refuses `outsideGrant` before the plan runs, so
clashes and names outside can't be probed.

### 5. The `reach` column: what a tool can reveal

Every table entry declares `reach` (required, so a new tool can't forget):

- **`Nothing`**: names and touches no place.
- **`Inputs`**: reads and changes only under its declared path fields, which the door checks against the scope.
- **`Pane`**: acts on or reveals a pane; refused while that pane's folder is outside the scope, and its answer never
  names a folder outside.
- **`Filters`**: names places it wasn't given, and filters every row by the caller's scope itself. Hand-allowlisted
  (`EXPECTED_SCOPE_FILTERING_TOOL_NAMES`): a person reads the filter before a name goes on the list.
- **`Unscoped(reason)`**: can't keep to a scope yet; every socket caller is refused. Hand-allowlisted too. Each one gets
  a follow-up issue to make it scope-aware.

The classification for today's 82 entries (G4a writes it; a name that surprises its builder on reading the handler moves
to `Unscoped` with a reason, never to a looser value):

- **Nothing**: `toggle_hidden`, `set_view_mode`, `sort`, `switch_pane`, `swap_panes`, `quit`, `set_setting`, `indexing`,
  `eject`, `remove_manual_server`, `propose_server`, `open_search_dialog`, `memory_diagnostics`, `cpu_diagnostics`,
  `tool_details`, `use_tool`, `nothing_to_suggest`, `memory_write`, `memory_edit`, `dialog_confirm`, `resolve_conflict`,
  `queue_move_locked`, `connect_to_server`, `ai_search`.
- **Inputs**: `nav_to_path`, `dialog`, `unlock`, `compare_folders`, `propose_sync`, `list_dir`, `folder_sizes`,
  `about_item`, `inspect_file`, `image_facts`, `folder_importance` (if its answer names nothing beyond its path; else
  `Unscoped`), `multi_rename`, `propose_rename_plan`, `propose_suggestions`, `create_folder`, `create_file`,
  `tag_items`; #1993's coming `copy_items`, `move_items`, `extract_archive`, `trash_items`, `rename_items`,
  `compress_items`.
- **Pane**: `select_volume`, `nav_to_parent`, `nav_back`, `nav_forward`, `scroll_to`, `move_cursor`,
  `open_under_cursor`, `select`, `copy`, `move`, `compress`, `delete`, `change_attributes`, `rename`, `mkdir`, `mkfile`,
  `tag`, `refresh`, `tab`, `go_to_latest_download`, `list_pane_files`.
- **Filters**: `search`, `operations_list`, `operations_get`, `operation_status`, `queue`, `list_volumes`, `app_state`,
  `read_resource`, `await`, `connect_volume`, `upgrade_smb_to_direct`, `favorites`.
- **Unscoped**: `find_copies` and `search_photos` (matches anywhere, unfiltered), `important_folders`,
  `list_suggestions`, `get_suggestion_group` (Cmdr's own sweeps name places anywhere), `operations_rollback` (until
  G10).

### 6. Unattended writes and the queue

- **The judgement** (`WriteJudgement`): the places' containment from the door's facts for the write fields (the same
  physical places the door already walked), the intent's `Reversibility` from the plan, whether the verb can queue,
  whether history is on (`operationLog.enabled`), and whether grants are in queue-only mode. The dispatch builds it;
  `admit` reads it.
- **Allow runs from the judged intent.** The plan's `WriteIntent` rides into the handler as the call's cleared intent:
  after #1993 M8b1 lands, `CallCtx.agreed` becomes `cleared` ("what a person's yes or a grant's check cleared this call
  to run"), and the crate's start path is the same one a yes takes: `ExpectedSources` from the intent, the destination
  held to its `place_identity`, and `requires_rollbackable` set because the verdict was `FullyRollbackable`. A change
  between the judgement and the start refuses (`changedWhileAsking` / `destinationChanged`, M8b1's).
- **Queue** stages one group per call on the spine through a typed core extracted from `propose_in_thread` (the same
  place, name, and snapshot checks the propose tool runs), with `proposer: AiClient` plus the agent (§ 8), and answers
  Ok with a typed queued answer: `{ state: "queued", proposalId, why }`, `why` one of `outsideGrant`, `notRollbackable`
  (with the engine's reason), `unknown` (with why), `historyOff`, `queueOnly`. ❌ Never reported as done. A write the
  spine can't hold (a destination it refuses, more items than a reviewable group) refuses typed (`tooBigToQueue`, or the
  propose core's own token) instead.
- **Caps**: at most 16 pending queued groups per agent (`queueFull` past it), each within the spine's review cap.
- **Creates and tags outside a grant ask** (the spine carries neither verb; a lone new folder isn't worth a review
  card). Adding `GroupIntent` variants for them is a follow-up if agents hit it.
- **History off means nothing unattended**: no journal, no undo, so every granted write queues (`historyOff`), and
  Settings > Agents says so.
- **A journal fault** (`JournalIncomplete` on an unattended op) switches every grant to queue-only (`queueOnly`) until
  an operation finalizes with a complete journal or Cmdr restarts, with a notice in the window and a security-log line.
  Why: the next op would likely fail the same way (`docs/notes/agent-access/rollbackable-before-start.md`).
- **Halfway**: an unattended op that stops before an irreversible act (#1993 M10a) has its remainder queued as one group
  credited to the agent; `operation_status`'s outcome names it (`queuedAs`).
- **Removing a grant doesn't stop running operations**: they're rollbackable and in the window's queue to cancel. The
  agent's next call is un-granted.

### 7. The grant store

- **macOS release builds: one data protection keychain item holds the whole grant set** (service
  `com.veszelovszki.cmdr.grants`, account `grants-v1-<hash of the data dir>`, access group
  `83H6YAQMNP.com.veszelovszki.cmdr.grants`, accessible after first unlock, this device only, no user interaction). Why
  one item and no signed file: only code carrying our access group can read, write, or delete it (the spike's AMFI
  result), and there is no copy anywhere to replay after a revoke, so the spike's generation counter has nothing to
  guard. The data dir in the account keeps grants per data dir, like the socket's address. Residual: restoring the whole
  keychain database file rolls back every app's secrets at once; out of scope.
- **"Delete all Cmdr data"** (`data_wipe/`) removes the grant store too: the keychain item, or the file and its key.
- **Everywhere else** (Windows, Linux, dev, E2E, and any build without the entitlement): `<data_dir>/agent-grants.json`
  through `cmdr_fs::private_file`, with an HMAC-SHA256 over it under a key in the OS secret store (`crate::secrets`;
  dev's `secrets.json`). The promise is "a grant limits what this agent does through Cmdr", and docs never call it
  tamper-proof (`docs/notes/agent-access/unforgeable-grants-windows-linux.md`).
- **The backend is chosen by the running code's own entitlements** (`SecCode` for self, its `keychain-access-groups`),
  ❌ never by an error. Why: a fallback on error would let a fault downgrade a release build to the forgeable store.
- **Fail closed**: a MAC that doesn't verify, a parse failure, or a keychain error other than "not found" means no
  grants in effect, one notice in the window ("Cmdr couldn't read what agents may do, so it set that aside. Allow each
  agent again when it asks."), a typed security-log line, and for the file store a timestamped copy kept beside it.
- **Writes**: the in-memory book changes only after the store saved; a save that fails answers the dialog with an error
  and grants nothing.

### 8. Which agent did it

- **The journal**: a side table `operation_agents (op_id, agent_id, agent_label, client_name)` in the operation log
  (v8), written through the op-log writer right after a start returns its id. `agent_label` is the OS-proven name;
  `client_name` is the self-declared one, nullable, and every surface shows it as the agent's own claim. Why a side
  table: the engine stays blind to callers (the `Initiator` threads about 27 files; an opaque label doesn't need to),
  and the writer's one channel keeps the attribution after the open.
- **The credit seam**: the crate gains an `OperationCredit` seam (append-only, § "Adding a seam" of the tools plan); its
  write paths call it after every start when `CallCtx.agent` is set. The app also keeps an in-memory `AgentOps` map (op
  id to agent id) so "is this op mine?" holds for live ops whatever the journal's timing.
- **Proposals**: the agent store's v19 adds `proposer_agent_id`, `proposer_agent_label`, and `proposer_client_name` to
  groups; approval journals the agent beside the proposer's initiator, and "AI suggestions" marks each group "From
  {agent}".
- **The activity view**'s `OutsideClient` source gains the agent's id and OS-proven name beside `client_name` (now the
  claim, filled at last), and a per-agent filter, which Settings' "See what it did" opens.
- **Dialogs an agent opens** (TC4b, G5b): `ToolCtx::stamp` adds a seal, an HMAC under a per-process key over the
  initiator and the agent id; write commands unseal it and never read the display field. A missing seal credits the
  person; one that fails to unseal credits `aiClient` with no agent, ❌ never `user`.

### 9. The request flow

- **The first `tools/call`** (or resource read) from an agent with no record raises one request, if the caps allow (one
  pending per agent, three pending overall, `grantRequestsFull` as a fact past it). `initialize` and `tools/list` never
  do.
- **Window open, frontend registered, focused, nothing blocking**: the dialog opens by itself with the started-elsewhere
  guard, and the call that raised it (and any other call from that agent meanwhile) waits for the answer, bounded by the
  ask gate's five minutes and the client's cancel, then runs under the result. Why wait: one dialog, one decision, and
  the agent's call goes on with no refusal to retry.
- **Otherwise**: the request queues, the call goes on at once under the un-granted rule, and G8 announces it. When the
  main window gains focus with a request pending and nothing blocking, the dialog opens then.
- **Answers**: "Allow" stores the grant; "Don't allow" stores `NotAllowed`, sticky until "Ask me again" in Settings;
  closing the dialog leaves the request pending. Remove and expiry delete the record, so the agent's next call asks
  again. One request shows in one place at a time (the main window, or Settings' "Review…").
- **The answer is validated in the backend**: the request must be open; the key and label come from the request, ❌
  never the frontend; picked folders are canonicalized and refused when never grantable; every choice is clamped to
  policy.

### 10. The surfaces

- **The grant dialog**: the approved § 2 layout and strings, plus the phones row and the lent sub-rows; "Allow" is the
  default button for every level (a weak agent's lent rows start unticked, so Return grants only what it could reach
  anyway). Agent-raised: guarded, `opensOnItsOwn`. Person-opened (Settings' Review… and Change…): armed at once. With
  history off, a line under "Changes Cmdr can undo happen on their own" says every change waits for an OK until history
  is back on, since that sentence would otherwise promise what can't happen.
- **Settings > Agents**: the approved § 3, with "Let agents use Cmdr" (`agents.enabled`), "Tell me when an agent waits
  for my OK" (`agents.notifyWhenWaiting`), and a line when history is off. A card's scope summary names what's left out
  ("Home folder without Desktop, Documents, and Downloads"), never only what's in.
- **Onboarding's switch and `cmdr setup`** are #1996's (with the connect buttons); they set `agents.enabled` and nothing
  else.
- **No window**: the tray's dot (a second template image), the rows, and notifications (§ 4 of the approved design).
- **Queued changes** show in "AI suggestions", each group marked "From {agent}", the header worded for any proposer.
- **"Personal use only"** in the dialog's footer, Settings > Agents, and the tray's first row, under the free license
  only, never blocking.

### 11. Managed policy

Recommended keys (Open question 3); each only narrows, per the module's rule:

- `DisableAgentAccess` (bool): no agent socket at all; locks `agents.enabled` off.
- `DisableAgentGrants` (bool): no standing grants and no requests; agents work under the un-granted rule; stored grants
  stay dormant.
- `DisableAgentGrantContents` (bool): no grant reads contents; the row shows locked off.
- `AllowedAgentGrantPlaces` (string list of row tokens: `home`, `desktop`, `documents`, `downloads`, `media`, `cloud`,
  `externalDrives`, `networkShares`, `savedServers`, `devices`, `pickedFolders`): rows outside it show locked off, and
  live grants are clamped at use.
- `DisableAgentGrantDefaults` (bool): every row starts unticked for every agent.

### 12. Signing and provisioning

- **The app gets three entitlements, in release only**: `com.apple.application-identifier` =
  `83H6YAQMNP.com.veszelovszki.cmdr`, `com.apple.developer.team-identifier` = `83H6YAQMNP`, and
  `keychain-access-groups` = `[83H6YAQMNP.com.veszelovszki.cmdr.grants]`, in a new `Entitlements.release.plist` the
  pipeline's overlay names, with the profile embedded as `Contents/embedded.provisionprofile` through the overlay's
  `files`. Local and E2E builds keep the empty `Entitlements.plist`: a bundle with these keys and no profile is killed
  at launch.
- **`Contents/Helpers/cmdr` gets nothing**: anything that can drive `cmdr` can't read the key. The pipeline asserts it.
- **None of the three is a hardened-runtime hole**; `docs/security.md` § Entitlements says so when it changes.
- **What David does, and when**: § For David.

## Milestones

Waves run in order; milestones in a wave run in parallel, one agent and one worktree each
(`docs/guides/multi-agent-refactors.md`). The lead lands parallel branches one at a time, each rebased on the last.
**NOW** means it doesn't wait for #1993's remaining write tools (M8b2, M8c, M9a, M9b, M10b, M11).

- **Wave 1, NOW**: G0 ∥ G1 ∥ G2b ∥ G11.
- **Wave 2, NOW** (after G1): G2a ∥ G3.
- **Wave 3, NOW** (after G3): G4a ∥ G5a.
- **Wave 4, NOW** (G4b after G4a and G5a; G5b after G5a; G6a after G2a and G4a): G4b ∥ G5b ∥ G6a.
- **Wave 5** (after G6a's contract commit): G6b ∥ G7 ∥ G8, NOW; G9a, which WAITS on #1993 M8b1.
- **Wave 6, WAITS**: G9b (after G9a and #1993 M8b2, M8c, M9a, M9b, each as it lands) ∥ G10 (after G9a and #1993 M10b).
- **Wave 7**: G12 (after everything; reuses #1993 M11's E2E harness).

**Hotspot files**: append-only ones (on a rebase conflict keep both sides and regenerate) are `tools/refusal_tokens.rs`,
`apps/desktop/src/lib/intl/messages/en/agents.json`, the crate's host seam lines, and the two migration ladders (the op
log's v8 is G5a's, the agent store's v19 is G5a's; anything else takes the next number at land time). Contended ones
(rebase onto the latest, re-run their cells, never resolve by taking one side) are `tools/policy.rs`,
`tools/registry.rs`, `tools/agent_path.rs`, `mcp/handler.rs`, `tools/hosted/mod.rs`, and
`crates/cmdr-agent-tools/src/ctx.rs`. ⚠️ **`tools/table.rs` in G4a** touches every entry (the `reach` line): land it as
ONE mechanical commit, rebased last, at a quiet moment; from then on every new entry must carry `reach` (the build
refuses it otherwise), so tell the #1993 builders in flight.

### G0: one switch turns agents on

- **Scope**:
  - A new setting `agents.enabled` (`mcpSettable: false`; default off in release, on in debug builds, as
    `developer.mcpEnabled` defaults today) starts and stops the agent socket in every build. `developer.mcpEnabled`
    keeps only the HTTP door (debug and `playwright-e2e` builds) and stays hidden where `HTTP_DOOR` is false, so a
    release build shows one switch. Until G7 moves it, that switch sits in Settings > Developer.
  - Migration, once: a stored `developer.mcpEnabled: true` with no `agents.enabled` sets `agents.enabled: true`, so
    nobody who had agents on loses them.
  - ❌ `CMDR_MCP_ENABLED` is honored only where `E2E_HONORED` holds (both doors there). Today it starts the socket in a
    release build with nobody asked. Why it matters even though `settings.json` is also same-user writable: an
    environment variable can be set for every process at once (`launchctl setenv`), and the codebase already holds
    direct mode to the same rule. Turning agents on or off records the security log's existing MCP on/off event.
  - Agents on means closing the window keeps Cmdr running in the menu bar (the approved switch description): the close
    and exit paths read `mode_on || agents_enabled`, `--background` reads `agents_enabled` as `agents_reach`, and the
    first such close shows background mode's first-close notice (`apps/desktop/src/lib/background/`), so a migrated user
    learns why Cmdr stayed.
  - `DisableAgentAccess` (G11) locks it off, once that key exists; until then this reads no key.
- **Files**: `apps/desktop/src-tauri/src/mcp/config.rs`, `mcp/mod.rs` (split socket and HTTP starts), `commands/mcp.rs`,
  `lib.rs` (setup), `settings/loader.rs`, `apps/desktop/src/lib/settings/definitions/` (the new entry),
  `background/mod.rs` and `launch.rs`, the settings migration's home (find it from `settings/loader.rs`), docs:
  `mcp/CLAUDE.md` and `DETAILS.md`, `background/CLAUDE.md`, `docs/security.md` § The agent socket,
  `docs/tooling/mcp.md`.
- **Landmines**: `start_mcp_server` starts both doors today and `rebind_interactive` serves the settings window's
  toggle: keep "bind new before stop" for HTTP. A release build with `CMDR_MCP_ENABLED=1` must come up with no socket.
  `agents_reach` feeds `background::init` at the end of setup: read the new setting there.
- **Test plan** (red first): `a_release_build_ignores_cmdr_mcp_enabled` (the env is set, `E2E_HONORED` false, nothing
  starts); the migration cells (old key on, both set, neither); the socket follows `agents.enabled` with the HTTP door
  off; closing the window with agents on and background mode off keeps the process (`keeps_process` cell) and spends the
  first-close notice; the settings registry hides `developer.mcpEnabled` without `HTTP_DOOR` (a vitest cell on the
  registry's visibility rule).
- **DONE**: in the dev app (`pnpm dev --worktree <slug>`), `agents.enabled` off: `target/debug/cmdr-cli mcp`, pointed at
  the worktree's data dir (`docs/tooling/instance-isolation.md`), answers `notListening`; on: it lists tools; closing
  the window with agents on leaves the menu bar item; docs updated.
- **Depends on**: nothing. NOW.

### G1: `cmdr-grants`, the vocabulary and the rules

- **Scope**: a new Tauri-free, I/O-free crate `crates/cmdr-grants/` per `docs/guides/adding-a-crate.md` (steps 1–4, 6,
  8; 5 and 7 don't apply: neither the demo nor a fuzz target links it; re-check if that changes):
  - `identity.rs`: `IdentityLevel` (moved from `mcp/socket/peer.rs`, same tokens), `AgentKey`, `KeyBy`, `AgentId::of`,
    `AgentLabel` (name, signer name, runtime, parent, client name: display only), and `AgentRef` (id, OS-proven name,
    client name), the plain value attribution carries.
  - `places.rs`: `GrantPlaces` (`Broad(BroadPlaces)` or `Picked(Vec<PickedFolder>)`), `LentFolder` (Desktop, Documents,
    Downloads, Media, Cloud), the row tokens policy uses.
  - `grant.rs`: `Grant` (agent id, key, label, places, contents, `Until`, made and changed times), `AgentRecord`
    (`Allowed(Grant)` or `NotAllowed { since }`), `GrantSet { version, records }` with serde, at most 64 records.
  - `defaults.rs`: `defaults(level, &GrantLimits)` per § 3.
  - `limits.rs`: `GrantLimits` (the five policy facts) with `clamp` for a choice and for a live grant; only narrows.
  - `scope.rs`: `HostPlaces` (home, the lent folders' physical paths, the mounted volumes with their class and folding),
    `ResolvedScope::for_grant` and `::baseline`, `PlaceFacts`, `contains`, and `NeverGrantable` (a trait the host
    implements).
  - `requests.rs`: the pending-request state machine (one per agent, a cap overall, sticky `NotAllowed`, ask-again,
    remove, expiry), pure over `(state, event, now)`.
  - `store.rs`: the `GrantStore` trait (`load`, `save`, `promise`), `StoreFault`, `StorePromise` (`CantBeForged`,
    `ResistsCasualEditing`), and an in-memory fake for tests.
- **Files**: the new crate (`Cargo.toml`, `src/*.rs`, `CLAUDE.md`, `DETAILS.md`); root `Cargo.toml`;
  `scripts/check/checks/index-crate-isolation.go` and `-ceilings.go` (ceilings measured at the end, no headroom);
  `AGENTS.md` § File structure ("grants and scope"); `docs/architecture.md` § Workspace crates.
- **Landmines**: comparisons are component-wise with the volume's folding (case-insensitive APFS, NFC against NFD), the
  way `tcc_paths::strip_folded` reads a spelling; a root `/a/b` doesn't hold `/a/bc`. The `Data` volume prefix
  (`/System/Volumes/Data`) is the same place as `/`. A class row with no mounted volume contributes nothing, never
  "everything". `AgentId::of` must not change across versions: pin it with a golden. Use the lockfile's `blake3` and
  `serde`; no new dependency.
- **Test plan** (red first): containment cells (inside, outside, a sibling-prefix name, a case variant, an NFD variant,
  the Data prefix, a mount under home on another volume, a never-grantable name inside a picked folder, a picked folder
  on an external drive, a class row with two drives, a carve-out inside an include); baseline cells; defaults per level;
  every `clamp` narrows and never widens (property test over random choices); `GrantSet` round trip and a newer
  `version` refused; the state machine (one pending per agent, the cap, sticky `NotAllowed`, ask-again, remove then a
  new request, expiry at its instant); `AgentId::of` golden.
- **DONE**: crate green, `pnpm check index-crate-isolation module-cycles workspace-member-coverage` green, docs name it.
  The live dev-app check is G3's (nothing here runs in the app yet).
- **Depends on**: nothing. NOW.

### G2a: the grant store

- **Scope**: `apps/desktop/src-tauri/src/grants/store/`:
  - `keychain_group.rs` (macOS): § 7's item through `security-framework` (`PasswordOptions::new_generic_password`,
    `use_protected_keychain`, `set_access_group`; turn on the crate's `OSX_10_15` feature in
    `apps/desktop/src-tauri/Cargo.toml`). Not found is `Ok(None)`; `-34018` is `MissingEntitlement`; anything else
    `Unreadable`.
  - `file.rs`: § 7's file, its HMAC key through `crate::secrets` (name `agent-grants-key`, made on first save).
  - `select.rs`: the backend from the running code's own entitlements (macOS: `SecCode::for_self`, signing information,
    `keychain-access-groups` contains our group), else the file store.
  - Fail closed per § 7: the notice (through `security_notices` or `state_recovery`, whichever fits a once-per-launch
    message), a `SecurityEvent::AgentGrantsSetAside { reason }` (typed tokens, no paths), the kept copy.
  - The item's account carries a hash of the data dir (§ 7), and `data_wipe/` removes the store.
- **Files**: `grants/store/*`, `grants/mod.rs` (just `pub(crate) mod store` for now), `security_log/` (the event),
  `data_wipe/`, `apps/desktop/src-tauri/Cargo.toml`, docs: `grants/CLAUDE.md` + `DETAILS.md` (new), `docs/security.md` §
  Files only the user can open (the file) and § The agent socket (the promise per OS).
- **Landmines**: the data protection keychain never prompts, but set no-interaction anyway, and ❌ never touch the
  legacy keychain here (its ACL prompt hangs an unattended core: `unforgeable-grants-macos.md` § Gotchas). A dev build
  must never reach the keychain item (it can't: no entitlement; `CMDR_SECRET_STORE=file` keeps `secrets` off the
  keychain too). Windows and Linux compile the file store only. A full set (64 records) must fit the item: the signed
  proof round-trips one.
- **Test plan** (red first): file store round trip; a flipped byte, a swapped MAC, a truncated file, and a missing key
  each load as `StoreFault` and keep a copy; a save that fails leaves the old file; the selection cell with injected
  entitlement facts (with the group: keychain; without: file; an error reading them: file, logged); the keychain store's
  pure parts (the query it builds, the status-to-fault map) as cells. A test binary can't carry the profile, so the
  store's real keychain calls are proven by G2b's probe (the same calls in a scratch bundle signed with the profile) and
  by G12's signed check.
- **DONE**: the dev app loads an empty store at launch with no notice; with garbage written into its
  `agent-grants.json`, the next launch shows the notice once, logs the security event, and keeps the copy; "Delete all
  Cmdr data" removes the file and its key. (A grant surviving a restart is G6a's live check: nothing makes one yet.)
- **Depends on**: G1. NOW.

### G2b: signing for the keychain group

- **Scope**:
  - Copy the profile to `apps/desktop/src-tauri/macos/embedded.provisionprofile` and commit it (it ships inside every
    app, so it's public by nature).
  - `apps/desktop/src-tauri/Entitlements.release.plist` with § 12's three keys.
  - The release pipeline's overlay (the step that writes `files` before `tauri bundle`): `entitlements` points at the
    release plist, and `files` gains `embedded.provisionprofile`.
  - Assertions after the bundle step, failing the release (never the users): the app's entitlements hold exactly the
    three keys; `Contents/Helpers/cmdr` has none; the profile's `DeveloperCertificates` contain the signing certificate
    (by SHA-1); the profile expires more than 180 days out.
  - The local proof, on David's Mac (`docs/guides/apple-signing-and-notarization.md` § "Notarizing a local build", with
    the overlay applied by hand): a Developer ID-signed, notarized, stapled bundle launches;
    `codesign -d --entitlements -` shows the keys; a throwaway probe bundle (scratchpad, never committed) signed with
    our App ID and the profile adds, reads, updates, and deletes an item in the group, a 64-record set included; the
    spike's `kc-evil` and ad hoc probes claiming the group are killed at launch (exit 137); the signed build's
    designated requirement is unchanged by the keys (`codesign -d -r-` against the shipped app), so Full Disk Access and
    the legacy keychain's saved-server passwords, both pinned to it, carry over; launched from a scratch folder with a
    scratch data dir, it lists a protected folder and reads a saved password. ❌ Never replace `/Applications/Cmdr.app`
    for the proof.
- **Files**: `.github/workflows/release-pipeline.yml`, the new plist and profile, `docs/security.md` § Entitlements
  (rewritten: three keys, none a hole), `docs/guides/releasing.md` (the profile and its renewal duty),
  `docs/guides/apple-signing-and-notarization.md` (the profile), `docs/threat-model.md` § 6 and § 11.
- **Landmines**: ❌ never add the keys to `Entitlements.plist`: `tauri.macos.conf.json` points every macOS build at it,
  and a local or E2E bundle with them and no profile dies at launch. The AI binaries must be signed before a local
  notarization (the guide's ❗). The probe's bundle id must match the profile's App ID. If `codesign` asks for the
  Developer ID key, that's David's click.
- **Test plan**: the pipeline assertions run on a dry tag build or the next release; the local proof's steps above, each
  result written into `docs/notes/agent-access/unforgeable-grants-macos.md` § "Closing the untested half" with
  `(verified on <macOS>, <method>, <date>)`.
- **DONE**: the proof recorded, the pipeline change landed, the docs say what ships. The first release carrying it is
  David's normal approval (§ For David).
- **Depends on**: nothing for the pipeline and the probe. NOW. (G12 repeats the proof with the real app's store.)

### G3: the socket caller

- **Scope**:
  - `mcp/socket/peer.rs`: `PeerIdentity` gives an `AgentKey` and an `AgentLabel` (§ 2) on each OS arm: macOS reads the
    agent's bundle name (its enclosing `.app`'s `CFBundleDisplayName` or `CFBundleName`, else the file name), the leaf
    certificate's organization for App level, and one more parent hop (the agent's own parent, a label) for the weak
    copy's "started by {parent}"; Windows its file description or exe name and signer; Linux the exe name.
  - The dev sibling rule (§ 2), behind `E2E_HONORED`.
  - `mcp/socket/mod.rs::serve_connection` passes an `Arc<SocketPeer>` into `Door::Socket(peer)`.
  - `mcp/handler.rs`: per call, the client's name from `context.peer.peer_info()` (`client_info.name`), the standing
    from `grants::lookup` (returns `Ungranted` for everyone until G6a wires the book), and
    `ToolCtx::over_the_socket(cancel, agent_call)`.
  - `tools/policy.rs`: `Caller::Socket { standing }`, `Standing`, `ToolCtx.agent`; `admit`'s `Socket` arms equal
    `External { direct: false }`'s for now (no behavior change in G3). Every match on `Caller::External` (18 files)
    handles `Socket`; `execute_tool`'s "Meta isn't a tool to an outside client" check covers it.
  - `CallCtx.agent: Option<AgentRef>`, filled in `tools/hosted/mod.rs::call_ctx` (the crate gains the `cmdr-grants`
    dependency here, so G4a and G5a, which both read it, don't race for `ctx.rs`).
  - `scripts/mcp-call.sh --socket`: drives the dev app through `target/debug/cmdr-cli mcp` with the worktree's data dir,
    building `cmdr-cli` if missing, so every later DONE runs as an agent would.
  - The connect log line adds `agent_id` in the clear.
- **Files**: `mcp/socket/{peer,mod}.rs`, `mcp/socket/platform/{macos,linux,windows/*}.rs`, `mcp/handler.rs`,
  `tools/policy.rs`, `tools/registry.rs`, `tools/hosted/mod.rs` (`call_ctx`), the 18 `Caller::External` files,
  `grants/lookup.rs` (new), `crates/cmdr-agent-tools/{Cargo.toml,src/ctx.rs}`, `scripts/mcp-call.sh`, docs:
  `mcp/CLAUDE.md` + `DETAILS.md`, `tools/DETAILS.md` § Who's calling. Run
  `pnpm check index-crate-isolation module-cycles` for the new dependency.
- **Landmines**: the identity is the one from accept, ❌ never re-read by pid. The 33 `ToolCtx { … }` literals gain
  `agent: None`. `IdentityLevel::App` keeps its `allow(dead_code)` on Linux. The sibling rule must not reach a
  `playwright-e2e` build's signed bundle path in a way that widens anything there beyond dev.
- **Test plan** (red first): key cells per arm over injected facts (a trusted signature is `CodeIdentity`; ad hoc is
  `Executable`; the level is in the key; the client name never is); the sibling rule holds in a debug build and the
  release cfg never compiles it; a socket integration cell (`mcp/socket/tests.rs`) with an injected identity reaches
  `ToolCtx.agent` on every call of a connection; a pin that every `Socket` cell of `admit` equals the
  `External { direct: false }` cell.
- **DONE**: `scripts/mcp-call.sh --socket list_volumes` works on the dev app; the log names the agent with its id and
  `level=commandLine`; the same call from a `python3` subprocess logs a different id.
- **Depends on**: G1. NOW.

### G4a: `admit` with scopes, the `reach` column, and the door

- **Scope**:
  - `reach:` in `mcp_tools!` (required), `Reach`, the generated `tool_reach`, and § 5's classification in
    `tools/table.rs` (one mechanical commit).
  - `admit(caller, &CallFacts)` and the full § 4 table; `Verdict::PlanFirst` and `Verdict::Queue` (Ask Cmdr's
    `tool_gate` never sees either: pin it).
  - The door: for a `Socket` caller, every path field also gets its physical place through
    `cmdr_fs::physical_walk::resolve_physical` with the scope as the walk's check (§ 3, "One walk"; scheme paths as they
    are; the registry's volume), the never-grantable check, and `ResolvedScope::contains`. A field outside refuses
    `outsideGrant` (facts `field`, `path`, `grantState`: `none`, `pending`, `granted`) and `Never` refuses `protected`
    with `kind`, for every `Use`, unless the call goes `PlanFirst` (§ 4): then its write fields are recorded as door
    facts for the judgement.
  - The pane check for `reach: Pane`: the target pane (the `pane` param, else the focused one) and its folder from
    `ui_state::PaneStateStore`, judged physically.
  - `PlanFirst` for `LightWrite` + `Inputs` (the crate's creates and tags): run the crate's plan
    (`cmdr_agent_tools::write::intent`; extend M8b1's if it landed, else add it for the three tools), build the whole
    `WriteJudgement` (§ 6: containment from the door facts, the intent's reversibility, whether the verb queues, history
    on; queue-only stays `false` until G9a adds the switch), ask `admit` again: Allow runs the handler, Ask runs today's
    gate.
  - The dry-run rule (§ 4, last paragraph).
  - The baseline for every socket caller (no grants exist until G6a).
  - `CallCtx.scope: Option<Arc<ResolvedScope>>`.
  - Refusal tokens: `outsideGrant`, `paneOutsideGrant`, `contentsNotGranted`, `unscopedTool`, `agentNotAllowed`.
- **Files**: `tools/{registry,table,policy,agent_path,refusal_tokens}.rs`, `tools/hosted/mod.rs`, `grants/scope.rs` (the
  host's `HostPlaces` and `NeverGrantable` over `sensitive.rs` and `tcc_paths`),
  `crates/cmdr-agent-tools/src/{ctx.rs,write/intent.rs}`, `tools/tests/tool_registry_tests/` (the allowlists), docs:
  `tools/CLAUDE.md` (the `reach` must-know) + `DETAILS.md` (§ The rule, § An agent's path, a new § Scopes),
  `docs/threat-model.md` § 2 residual risk, `docs/security.md` § The agent socket.
- **Landmines**: ❌ never `canonicalize` a place the Full Disk Access question guards before the disk-access check: run
  the door's walk under the same gate `list_dir` uses (`DiskAccess`, `fda_gate`). The walk has the door's 2 s deadline;
  past it is `pathUnanswered`, never "inside". `typed_params` gains the scope as a parameter; Ask Cmdr and the HTTP door
  pass `None` and change nothing (their cells stay byte-identical). The `Sensitive + Inputs` routing is pinned by a cell
  that every such entry names `plan_path_write`. A search scope's `!` parts aren't judged (§ 4).
- **Test plan** (red first): `admit` cells for every standing × access × reach × judgement; door cells over real links
  on `AppTestDir` (a link out of a baseline folder, `..` out, a case variant, a never-grantable path, a dangling link
  whose target is outside, a scheme path); structural cells (`every_entry_declares_reach`,
  `each_scope_filtering_tool_is_exactly_its_allowlist`, `each_unscoped_tool_is_exactly_its_allowlist`,
  `an_unscoped_tool_refuses_every_socket_caller`); a create inside the baseline runs, outside asks; a dry run outside
  refuses; the tools-list fixture unchanged (`reach` isn't wire).
- **DONE**: on the dev app over `--socket`: `list_dir ~/Documents` refuses `outsideGrant`; a baseline folder lists;
  `create_folder` in a baseline folder creates and journals; in `~/Documents` the tool-ask shows in the window;
  `about_item` refuses `contentsNotGranted`; `nav_to_path ~/Documents` refuses.
- **Depends on**: G1, G3. NOW.

### G4b: readers that answer for the scope

- **Scope**: every `Filters` tool, plus the `Pane` answers and the content readers:
  - `search`: the scope becomes the query's include and exclude roots; each hit passes `contains` as a guard; a hit the
    guard drops sets a coverage flag (`someLeftOut`), ❌ never a silently wrong `matchCount`.
  - The job tools: a scoped caller sees only operations credited to its own agent (G5a's `AgentOps` for live ops, the
    journal's side table for history); another's op is `unknownOperation` (or `state: unknown`), ❌ never "not yours",
    which would confirm it exists.
  - `list_volumes`: rows for volumes inside the scope only.
  - `app_state`, `read_resource` (the tool AND `mcp/handler.rs`'s `resources/read`, which today bypasses `admit` and
    gets the caller passed in): `cmdr://state` withholds a pane outside the scope (its path line says `outsideGrant`, no
    file lines, no cursor name) and drops tabs outside; `cmdr://importance` and `cmdr://indexing` filter rows;
    `cmdr://settings` drops path values outside; `cmdr://logs` refuses socket callers; `cmdr://dialogs/available` stays.
  - `await`: operation conditions own-ops only; the path condition is the door's.
  - `connect_volume`, `upgrade_smb_to_direct`: the target's class or folder inside the scope, else `outsideGrant`.
  - `favorites`: the list filtered; add and remove through the door.
  - `Pane` tools that navigate: an answer that would name a folder outside says `outsideGrant` in its place.
  - Content readers (`about_item`, `inspect_file`, `image_facts`): judge the scope on the file they OPENED (`F_GETPATH`
    on macOS, `GetFinalPathNameByHandle` on Windows, `/proc/self/fd` on Linux), the way `sensitive.rs::resolved_gate`
    judges the resolved place, so a link swapped in after the door's check can't redirect a read.
  - `list_dir` and `folder_sizes` judge the scope inside their own walk
    (`crates/cmdr-agent-tools/src/read/listing/ gate.rs`, over `physical_walk`), so the place they read is the place
    they judged. Residual, documented in the threat model: a same-user program racing a rename between that walk and the
    `readdir` can make one listing show names from another folder; contents can't follow (the opened-file check).
- **Files**: `crates/cmdr-agent-tools/src/read/search.rs`, `src/jobs/*`, `tools/read/{volumes,state,pane_listing}.rs`,
  `tools/resources/*`, `mcp/handler.rs`, `tools/actions/{async_tools,favorites,nav}.rs`, `tools/connect.rs`,
  `tools/read/inspect/`, `tools/hosted/` (scope into seams as needed), docs per module.
- **Landmines**: the `resources/read` path has no `ToolCtx` today: thread the caller from the handler. Each `Filters`
  name goes on the allowlist only in the commit that implements its filter, with a cell. The pane check reads the
  window's mirror (`PaneStateStore`), so a person navigating between the check and the act can let one pane tool act on
  the new folder: a residual the threat model names (it needs the person at the window, moving the pane).
- **Test plan** (red first): per reader, a fixture scope and a row outside it that must not appear; a swap between the
  door's check and the open (a test hook) refuses; another agent's op id reads as unknown.
- **DONE**: on the dev app over `--socket`: `search` for a name that exists only in `~/Documents` finds nothing there;
  with the left pane in `~/Documents`, `cmdr://state` withholds it; `operations_list` shows only this agent's creates.
- **Depends on**: G4a, G5a. NOW.

### G5a: which agent did it

- **Scope**: § 8, minus the seal:
  - `crates/cmdr-operation-log`: migration v8 (`operation_agents` with its four columns, FK to `operations` with delete
    cascade, or an explicit delete in the prune path if the store doesn't enforce FKs), the writer message
    `AttributeOperation`, reads that join the label, a filter by agent id for the scoped job reads.
  - The crate's `OperationCredit` seam, called after every start when `CallCtx.agent` is set (creates and tags now; the
    transfer tools through M8b1's shared start path, a cell per tool as each lands).
  - The app: the seam's answer over the op-log handle, the `AgentOps` map, and the pane writes credited from the seal
    once G5b lands.
  - The agent store's v19 (§ 8's three columns), `NewGroup.proposer_agent: Option<AgentRef>`, the propose tools filling
    it from `ToolCtx.agent`, and the bridge crediting the agent after an approved start.
  - "AI suggestions": `SuggestedGroupView` gains the proposer and the agent; `SuggestedOpsDialog` marks each group "From
    {agent}" (with the self-declared name as the agent's own claim) and words its header for any proposer, since "The
    agent suggested…" assumes the built-in agent (copy lead-approved). Socket agents can propose today, so this lands
    here, ahead of the queue (G9a).
  - The activity view: the OS-proven name first and the self-declared one as its claim, and a per-agent filter.
- **Files**: `crates/cmdr-operation-log/src/{store,writer,query}*`, its migrations and docs;
  `crates/cmdr-agent-tools/src/host/operation_credit.rs` (+ the seam lines) and the write paths;
  `tools/hosted/operation_credit.rs`; `agent/store/migrations.rs`, `agent/store/proposals/`, `tools/suggestions/`,
  `tools/propose/`, `agent/suggested_ops/bridge/`, `commands/agent/suggested_ops.rs`,
  `apps/desktop/src/lib/suggested-ops/`, `en/suggestedOps.json`; `agent/activity/`, `apps/desktop/src/lib/activity/`;
  docs: `crates/cmdr-operation-log/DETAILS.md`, `agent/store/CLAUDE.md` + `DETAILS.md`, `agent/activity/DETAILS.md`,
  `agent/suggested_ops/DETAILS.md`.
- **Landmines**: ❌ the engine learns nothing about agents. Journaling off (`operationLog.enabled`) means no
  `operations` row: the attribution insert then does nothing, quietly. A store row from before v19 reads as no agent. ❌
  A self-declared name is never stored or shown as the agent's name.
- **Test plan** (red first): migration cells (v7 to v8, v18 to v19); a socket caller's create and tag journal its agent;
  the prune removes side rows; a proposal by a socket caller stores and reads its agent; the dialog marks a socket
  agent's group and not Ask Cmdr's; the activity page lists the name and filters by agent.
- **DONE**: on the dev app, a `--socket` create shows in the activity window from that agent, and the filter shows only
  its rows; a `--socket` `propose_suggestions` group shows in "AI suggestions" marked "From" that agent.
- **Depends on**: G1 (the id), G3 (`ToolCtx.agent`). NOW.

### G5b: TC4b, the sealed stamp

- **Scope**: `typed-core-plan.md` TC4b as written there, with the agent id in the sealed payload: `ToolCtx::stamp` adds
  the seal; every write command that takes an initiator gets an `_on(engine, sink, …)` seam and unseals (missing:
  `user`; bad or from before a restart: `aiClient`, no agent); the guard keeps reading the display field; the pane
  writes credit the agent through G5a.
- **Files**: `tools/policy.rs` (`stamp`), `commands/file_system/{write_ops,volume_copy,attributes}.rs`,
  `commands/rename.rs`, `commands/operation_log.rs`, `apps/desktop/src/routes/(main)/mcp-listeners.ts`,
  `apps/desktop/src/lib/ui/started-elsewhere-guard.ts` (docs only), docs: `tools/DETAILS.md` § Who's calling.
- **Landmines**: the key is per process and in memory only; ❌ never logged or sent to the webview except inside a seal.
  The frontend relays the seal opaquely.
- **Test plan** (red first): a forged, an altered, and a pre-restart seal each credit `aiClient` with no agent; an
  intact one credits its agent; per command, an agent-opened flow credits the agent and a person's own credits `user`.
- **DONE**: on the dev app, with the left pane in a folder inside the agent's scope, `--socket` `copy` (the pane tool)
  opens the transfer dialog; a person confirms; the journal and the activity window credit that agent.
- **Depends on**: G5a. NOW.

### G6a: the book and the request flow

- **Scope**: `apps/desktop/src-tauri/src/grants/`:
  - `book.rs`: the managed `GrantBook` over the store (loaded at setup, before the socket starts), clamped by policy at
    use, expiry checked at lookup, `last_used` kept in memory and saved at most once per 10 minutes.
  - `lookup.rs` (wired for real now): `standing(&key, now)` and `scope(&key, &HostPlaces)` for `mcp` and `tools`.
  - `requests.rs`: § 9 over G1's state machine: raise on the first call, open when focused and nothing blocks, wait
    channels for the agent's calls, focus gain shows the oldest pending, announce hooks for G8.
  - `person.rs`: `ByPerson`, constructible only in `commands.rs`; every book writer takes one.
  - `commands.rs` (IPC): `answer_agent_grant(request_id, answer)`, `list_agents()`,
    `change_agent_grant(agent_id, choices)`, `remove_agent_grant(agent_id)`, `allow_asking_again(agent_id)`,
    `review_agent_request(agent_id)`.
  - Events: `agent-grant-requested` (request id, `AgentView`, defaults, locks), `agent-grant-dismissed`,
    `agents-changed`. The contract commit (types, events, IPC stubs) lands FIRST, so G6b, G7, and G8 start from it.
  - `dialog_confirm agent-grant` (`DevOnly`): answers the open request with its defaults, for E2E.
  - The socket door's `initialize` instructions state the facts of grants (an agent's first call may wait up to five
    minutes while a person decides; a call outside the places queues or asks; a queued call answers `state: "queued"`;
    the path tools work with no window), separate from the HTTP door's text.
  - Security-log events: made, changed, removed, not allowed, asking again, expired.
  - `DisableAgentGrants` (G11) means no requests and every standing `Ungranted`.
- **Files**: `grants/{mod,book,lookup,requests,person,commands,events}.rs`, `ipc.rs` (commands), `lib.rs` (managed
  state), `mcp/handler.rs` (the first-call hook, the instructions), `tools/actions/dialog_confirm.rs`,
  `ui_state/dialog_state.rs` (the focus and blocking facts), `security_log/`, `scripts/check/checks/` (extend
  `tools-module-boundary`: `tools` and `mcp` may import `grants::lookup` only), docs: `grants/CLAUDE.md` + `DETAILS.md`,
  `mcp/DETAILS.md`, `tools/DETAILS.md` § The rule, `docs/security.md` § The agent socket, and `docs/threat-model.md` § 2
  with the residuals: borrowing a grant by posing as its agent (§ 2), a process holding macOS Accessibility clicking the
  dialog like a person, a script in a compromised webview answering it (boundary 1's existing residual, now with more at
  stake), and the store's per-OS promise.
- **Landmines**: the waiting call holds no lock across the wait; a reload answers waiting calls the way
  `window_reloaded` answers a question (`Gone`, the request stays pending). The answer's key comes from the request, ❌
  never the payload. Picked folders are canonicalized in the backend. The book changes only after the store saved.
- **Test plan** (red first): first-call wait (allowed, declined, expired, cancelled, the window reloaded); unfocused
  queues and goes on at once; focus gain opens it; one pending per agent; the overall cap; sticky "Don't allow";
  ask-again; remove then the next call raises a new request; expiry at its instant; a payload naming a never-grantable
  picked folder, a choice wider than policy, and a stale request id each refuse; a removed grant stops the agent at its
  next call while its running op continues; the boundary check fails on a `tools` import of `grants::commands`.
- **DONE**: on the dev app started with `CMDR_MCP_DIRECT_MODE=1`, focused: a `--socket` call raises the request and
  waits; `scripts/mcp-call.sh dialog_confirm '{"type":"agent-grant"}'` (the HTTP door) allows it with the weak defaults,
  and the waiting call answers; `list_agents` shows the grant, and it survives a restart; removing it through the IPC
  makes the next `--socket` call raise the request again. (Ticking a lent row is G6b's check, through the UI.)
- **Depends on**: G2a, G4a. NOW.

### G6b: the grant dialog

- **Scope**: `apps/desktop/src/lib/agent-grants/`: `AgentGrantDialog.svelte` and its state, listening for
  `agent-grant-requested` and `agent-grant-dismissed`; the approved § 2 layout and strings verbatim; the phones row and
  the lent sub-rows (new copy, lead-approved); weak and strong identity sentences from `AgentView`; `RadioGroup` for the
  two place modes, `Checkbox` rows, `Select` for until, "Add folder…" through the native picker; locked rows with the
  managed note; the footer's personal-use line (free license only, from the licensing store); `isDefault` on "Allow".
  Agent-raised: `ModalDialog` with `opensOnItsOwn` and `startedBy` (the guard: 800 ms of quiet, `keysWait`); person-
  opened (Review…, Change…): armed. `SOFT_DIALOG_REGISTRY` id `agent-grant`, a gallery row. Strings in `en/agents.json`
  (new namespace: `"agents": true` in `scripts/check/checks/desktop-message-key-naming.go`, then `pnpm intl:keys` and
  `node apps/desktop/scripts/sync-locale-keys.ts`).
- **Files**: `apps/desktop/src/lib/agent-grants/*`, `src/lib/ui/dialog-registry.ts`, the gallery, `+page.svelte`
  (mount), `src/lib/intl/messages/en/agents.json`, `src/lib/tauri-commands/` and `bindings.ts` (generated),
  `docs/guides/building-ui.md` first.
- **Landmines**: the agent's self-declared name renders only in its sentence, as a text node; the title's `{agent}` is
  `AgentView.name`. The guard's quiet period starts at open, and ❌ Return before it arms never answers. "Until" offers
  exactly the three approved choices. `{platform, select, …}` strings keep their arms. The history-off line (§ 10) reads
  `operationLog.enabled` live.
- **Test plan** (red first): vitest cells for each level's defaults, the locks, the personal-use line by license, the
  answer payload per choice, the guard (a key in the first 800 ms does nothing); an a11y test (`*.a11y.test.ts`); a
  Playwright cell in G12.
- **DONE**: on the dev app, a `--socket` call raises the dialog; a screenshot (`mcp__tauri__webview_screenshot`) shows
  the weak layout with lent rows unticked; Allow with Documents ticked lets `list_dir ~/Documents` through.
- **Depends on**: G6a's contract commit. NOW.

### G7: Settings > Agents

- **Scope**: the approved § 3: a top-level section between "AI" and "File systems" (`TOP_LEVEL_ORDER`,
  `SettingsContent.svelte`, `section-i18n.ts`, `SPECIAL_SETTINGS_SECTIONS` for the non-registry parts); "Let agents use
  Cmdr" (moved from Developer); the personal-use line; "Waiting for your OK" with Review…; "Allowed" cards (name,
  Verified / Not verified, last used, "See what it did" opening the activity window filtered to the agent, the scope
  summary, Change…, Remove with no confirmation); "Not allowed" with "Ask me again"; "Tell me when an agent waits for my
  OK"; the empty state; the history-off line ("History is off, so every change waits for your OK.", lead-approved). Live
  on `agents-changed`.
- **Files**: `apps/desktop/src/lib/settings/` (definitions, sidebar, content, sections), `en/agents.json` and
  `en/settings.json`, `test/e2e-playwright/settings.spec.ts` (the section list), docs: `settings/sections/CLAUDE.md`
  where its checklist applies.
- **Landmines**: Remove and Change… call `grants::commands` (the person's door); ❌ nothing here is MCP-settable. The
  settings window is its own window: the dialog component renders there for Review… and Change…, and one request shows
  in one place at a time. The scope summary names what's left out (§ 10); its composed strings need plural and list care
  (ICU `select` per row, the house list formatting), lead-approved.
- **Test plan** (red first): vitest per state (empty, waiting, allowed weak and strong, not allowed, history off, locked
  by policy); the section list in `settings.spec.ts`; an a11y test.
- **DONE**: on the dev app, the section lists the dev agent after G6b's Allow; Remove makes the next `--socket` call
  raise the request again; "See what it did" shows that agent's creates.
- **Depends on**: G6a's contract commit, G5a (the activity filter). NOW.

### G8: with no window

- **Scope**: the tray's dot (`icons/tray/menu-bar-attention.png` and `@2x`, a template image derived from the current
  one; David reviews the art later) swapped in with `set_icon_with_as_template` while a request or a queued change
  waits; the rows in the reserved slot, "{agent} wants to work in Cmdr…" (command `agents.reviewRequest`, opening the
  window at the oldest request) and the queued-changes row (command `suggestedOps.show`); the first row "Cmdr – Personal
  use only" under the free license; notifications through a new `notifications::notify` in Rust (the platform arm made
  `pub(crate)`), throttled to one per agent per 30 minutes and three per 30 minutes overall, gated by
  `agents.notifyWhenWaiting` and the OS permission.
- **Files**: `background/{tray,rows}.rs`, `icons/tray/`, `notifications/{mod,platform}*`, `grants/requests.rs` (the
  announce hooks), the command registry (the new command id), `menu.json` (tray rows), `en/agents.json` (notification
  text), docs: `background/DETAILS.md` § The menu bar item, `notifications/` docs.
- **Landmines**: tray labels are raw `menu.tray.*` keys with no plurals (`background/CLAUDE.md`): add plural support to
  the Rust message lookup, or word the queued-changes row and notification without a count (lead-approved). Clicking a
  macOS notification activates Cmdr: verify it rebuilds the window (`RunEvent::Reopen` or activation); if not, wire it.
  Redraws stay keyed on the menu's shape. Windows and Linux trays show the colored icon: give it a dotted twin, or say
  in `background/DETAILS.md` that those trays rely on the row. When the OS refuses notifications, Settings' switch row
  says so (the existing permission IPC), so a switch that's on never silently does nothing.
- **Test plan** (red first): row-builder cells (no request, one, two agents, queued changes, personal vs commercial);
  throttle cells (per agent, overall, the switch off); the dot follows the pending count.
- **DONE**: on the dev app with agents on, close the window; a `--socket` call from a new agent shows the dot, the row,
  and one notification; a second call in the same minute sends none; the row opens the window at the dialog.
- **Depends on**: G6a. NOW.

### G9a: unattended writes and the queue

- **Scope**: § 6, for every `Sensitive` + `Inputs` tool:
  - `PlanFirst` in the dispatch: run the tool's `ask:` plan (`plan_path_write`, read-only) to get the `WriteIntent`,
    build the judgement, ask `admit` again; Allow runs the handler with the intent as `CallCtx.cleared` (rename `agreed`
    to `cleared` in this milestone, across the crate and `tools/hosted/`); `Queue` stages the group and answers the
    typed queued answer; Ask runs today's gate; Refuse refuses.
  - The typed core extracted from `propose_in_thread` (characterize it first with goldens through the tool), and a
    `NewGroup` built from a `WriteIntent` (verb from the intent's kind, the placed sources, the destination, the policy,
    `proposer: AiClient`, the agent), one sweep per queued call.
  - The queued answer shaper in the crate, shared by every write tool.
  - Caps (`queueFull`, `tooBigToQueue`), history off (`historyOff`), the journal-fault switch (`grants::health`, a
    notice, a security-log line), clearing it on the next complete finalize.
  - Refusal tokens `queueFull` and `tooBigToQueue`.
- **Files**: `tools/{registry,policy,ask_plans,refusal_tokens}.rs`, `tools/hosted/mod.rs`,
  `crates/cmdr-agent-tools/src/{ctx.rs,write/*}`, `tools/suggestions/propose.rs` (the extraction),
  `grants/{queue,health}.rs`, docs: `tools/DETAILS.md` § The human gate and § Scopes, `agent/suggested_ops/DETAILS.md`,
  the crate's `DETAILS.md`.
- **Landmines**: the start runs from `cleared`, ❌ never a re-planned intent; the judgement's places are the door's
  facts for the write fields, and the intent's places must equal them (a cell). A granted run always sets
  `requires_rollbackable`. ❌ No queued call answers like a done one.
- **Test plan** (red first): each condition of § 4 rule 7 flipped one at a time (a place outside, `Not(reason)`,
  `Unknown`, history off, queue-only, a never-grantable source) gives Queue, Ask, or Refuse as the table says; the
  queued group equals the intent; approving it runs and journals the agent; a destination swapped for a link between the
  judgement and the start refuses; the caps; through M8b1's test-only transfer tool and the creates.
- **DONE**: the cells green through M8b1's test-only transfer tool; on the dev app, a granted agent's create runs
  unattended and attributed with history on, asks with history off, and a forced journal fault (a test hook) switches
  grants to queue-only with its notice. No transfer tool is on `tools/list` until M8b2, so the live transfer check is
  G9b's; if M8b2 has landed by then, run G9b's copy check here too.
- **Depends on**: G4a, G5a, G6a, and #1993 M8b1. WAITS on M8b1.

### G9b: every write tool under a grant, and the halfway remainder

- **Scope**: as each of `copy_items` (M8b2), `extract_archive` (M8c), `move_items` and `trash_items` (M9a),
  `rename_items` and `compress_items` (M9b) lands: its grant cells, and its `OperationCredit` call. Then the halfway
  remainder (§ 6): after an unattended op settles with items stopped before an irreversible act, one queued group for
  them, and `operation_status`'s outcome names it (`queuedAs`).
- **Files**: the crate's `write/*` cells, `tools/tests/`, `grants/queue.rs`, the settle hook
  (`operations_host/ terminal_effects.rs`), `crates/cmdr-agent-tools/src/jobs/status.rs`.
- **Landmines**: a tool that never got the cells isn't done, whatever its own milestone says.
- **Test plan** (red first): per tool, inside runs unattended (journaled, attributed, rollbackable), outside queues,
  never-grantable refuses, not-rollbackable queues (into an archive, a KeepBoth staged clash, Linux trash), a dry run
  reveals nothing outside; a race-born folder on a move stops, and its remainder queues as one group.
- **DONE**: the card's done-when on the dev app: with no window, a granted agent copies and renames inside its places,
  journaled, attributed, and rolled back from the window; a copy outside waits in "AI suggestions".
- **Depends on**: G9a and #1993 M8b2, M8c, M9a, M9b. WAITS.

### G10: rollback under a grant

- **Scope**: `operations_rollback` (after M10b makes it `Sensitive`): for a `Granted` socket caller, an operation
  credited to that agent whose places are all inside the grant rolls back unattended; anything else is today's rule. Its
  `reach` leaves `Unscoped` for `Filters`, moving between the two hand allowlists in the same commit.
- **Files**: `tools/{policy,table}.rs`, the crate's `jobs/rollback.rs` (M10b's), cells.
- **Test plan** (red first): own op inside: runs; another agent's or the person's op: asks; own op with a place now
  outside the grant: asks; a drifted item reports the tally.
- **DONE**: on the dev app, the granted agent rolls back its own copy by id with no window.
- **Depends on**: G9a and #1993 M10b. WAITS.

### G11: managed policy keys

- **Scope**: § 11's keys (as David settles Open question 3): `keys.rs`, the typed answers in `mod.rs` (`agents()`
  returning G1's `GrantLimits` plus `access_off`), `locked.rs` (`agents.enabled` locked off by `DisableAgentAccess`),
  `policies.json` (kinds, display names, explain texts), the catalog in `DETAILS.md`, the website's `public/mdm/` files
  and `trust-mdm.ts` effect copy, the Group Policy template regenerated
  (`apps/desktop/packaging/group-policy/CLAUDE.md`). Wiring: G0 reads `DisableAgentAccess` when this lands first, else
  this milestone adds the read; G6a's book reads the limits.
- **Files**: `apps/desktop/src-tauri/src/managed_policy/*`, `apps/website/public/mdm/*`,
  `apps/website/src/lib/trust-mdm.ts`, `apps/desktop/packaging/group-policy/`.
- **Landmines**: "Policy only restricts": a key forced to its permissive value is "not managed". A list value we can't
  read restricts as much as the key can (rule 4): for `AllowedAgentGrantPlaces`, an unreadable value allows no row. ❗
  Key names are settled for good once a release ships them.
- **Test plan** (red first): `public_docs_test.rs`, `registry_values.rs` per kind, parse cells, an unreadable list
  allows nothing, clamp cells through G1.
- **DONE**: with `CMDR_MANAGED_PREFS_FILE` (debug) forcing `DisableAgentGrantContents`, the dev app's dialog shows the
  contents row locked off, and a granted agent's `about_item` refuses `contentsNotGranted`.
- **Depends on**: nothing to start; G1 for the clamp. NOW.

### G12: close-out

- **Scope**: the done-when as an E2E (`apps/desktop/test/e2e-playwright/CLAUDE.md` first), with a stdio MCP client
  spawning `cmdr-cli mcp`: agents on, window closed; a new agent's first call queues a request; the tray command opens
  the window at the dialog; Playwright allows Documents; the window closes; the agent copies and renames inside
  (journaled, attributed, rolled back); a copy outside queues and shows in "AI suggestions" from that agent; approving
  it runs; Remove in Settings makes the next call raise a request again; a tampered file store sets grants aside. The
  macOS signed-build check (an agent on David's Mac, as G2b's proof): a grant made in a Developer ID build lives in the
  keychain item, and a second process can neither read nor write it. Then the conformance review against the invariants
  below, the docs audit (`docs/guides/multi-agent-refactors.md` § The loop, step 5), and #1213's tick and status. A
  release-notes line for the release that ships it: agents connected through `cmdr` now ask once for a standing
  permission, and until a person allows one, it sees only what any program could.
- **DONE**: E2E green on macOS and Linux (a part a lane can't run, such as the tray in a container, named with why); the
  signed check recorded in the macOS grants note; durable decisions in `crates/cmdr-grants/DETAILS.md` and
  `grants/DETAILS.md`; this spec ready to wipe.
- **Depends on**: everything above; #1993 M11's harness if it landed.

## Security invariants (the close-out review checks each)

1. **Only a person at the window creates, widens, or approves a grant.** G6a: `ByPerson` is built only in
   `grants/commands.rs`; the boundary check fails a `tools` or `mcp` import of the writers; `dialog_confirm` is
   `DevOnly` and a release build is never direct (`a_release_build_is_never_direct_whatever_the_environment_says`).
2. **On a macOS release build, no other process forges, widens, or replays a grant.** G2a (selection by own
   entitlements, `select.rs` cells), G2b (the probe proof: `kc-evil` killed at launch), G12 (the signed check).
   Elsewhere the promise says less, and docs say so (G2a docs).
3. **A grant store that can't be read or verified grants nothing**, says so once, and logs it. G2a's fault cells.
4. **No environment variable turns agent access on in a release build**, and with it on, a caller nobody allowed borrows
   nothing (invariant 5's baseline). G0's `a_release_build_ignores_cmdr_mcp_enabled`, G4a's baseline cells.
5. **Every socket caller has a scope**: its live grant's places or the baseline. G4a's `admit` cells and baseline cells.
6. **No path leaves a scope** through a link, `..`, a spelling, or a mount present when it's judged; a link swapped in
   later can't redirect a content read (the opened file is judged) or a write (the destination's physical identity is
   held). G1's containment cells, G4a's door cells over real links, G4b's opened-file and walk cells, G9a's swap cell.
   The one residual (names of one folder through a rename race) is written in the threat model.
7. **Never-grantable places are outside every scope**, for names, contents, and both ends of a write. G1 cells, G4a door
   cells, G9b per-tool cells.
8. **Contents reach a socket caller only under a grant that includes them, only inside it, and never past the
   sensitive-content gate.** G4a's `ReadContents` cells, G4b's reader cells.
9. **A scoped caller reaches only tools that declare how they keep to a scope**: `reach` is required, `Filters` and
   `Unscoped` are hand-allowlisted, `Unscoped` refuses. G4a's structural cells.
10. **No write runs on a grant's say-so unless** every place is inside the grant, the engine says `FullyRollbackable`,
    history is on with no journal fault, and it starts from the judged intent with `requires_rollbackable`. G4a's create
    cells, G9a's flip cells, G9b's per-tool cells. (What any outside client may do without a grant, a create or a tag
    inside its scope, stays today's rule.)
11. **What was judged is what starts**: sources held by `ExpectedSources`, the destination by its physical identity, a
    change between refused. G9a's swap cell (on M8b1's mechanism).
12. **Everything outside a grant waits for a person**, and a queued call never reads as done. G9a's queued-answer cells.
13. **Re-asking can't wear a person down**: the key ignores self-declared names, one pending request per agent, three
    overall, "Don't allow" sticks, notifications throttle. G1's state machine, G3's key cells, G6a, G8.
14. **The dialog never presents a self-declared name as the agent**, and states the identity level honestly. G6b cells.
15. **An identity can't change after accept.** The existing pin (`pinned.rs` cells) and G3's "identity from accept on
    every call" cell.
16. **Every write a socket agent starts is credited to that agent**, and write commands read provenance only from a
    sealed stamp. G5a cells, G5b cells.
17. **Policy only narrows.** G1's clamp property test, G11's parse cells.
18. **Removing a grant stops the agent at its next call.** G6a's cell.
19. **The `cmdr` helper never holds the key**: no entitlement, asserted by the release pipeline (G2b).

## Open questions for David

1. **What "Don't allow" means.** (a) Recommended: a denied agent is refused every call (`agentNotAllowed`), so it can't
   ask per operation either. It matches the dialog's words ("Let {agent} work in Cmdr?") and closes the last re-ask
   channel, a stream of tool-asks. (b) It keeps today's rule (a person confirms each change). If (b): § 4's rule 1 goes
   (G4a), and nothing else changes.
2. **Before a grant, an agent sees only what any program could.** Recommended: an agent with no grant (new, waiting,
   removed) lists, searches, and creates only in the home folder outside Desktop, Documents, Downloads, and the other
   protected folders, and on no other volume; it can still ask a person for any change. Without this, any same-user
   program posing as a new agent lists `~/Documents` through Cmdr's Full Disk Access, and a grant's narrower places
   would protect nothing. It narrows "today's rule", which the approved design invoked for that state and which never
   said reads. If no: the baseline becomes "everywhere" in G1 and G4a.
3. **The policy keys.** Recommended: § 11's five, including `DisableAgentAccess`, which reverses 2026-10-05's "no
   `DisableMCPServer` until an admin asks" now that agent access is a user feature an organization will want to turn
   off. Names are settled for good once shipped.

## For David

- **Apple portal: nothing now.** The "Cmdr Developer ID" profile already grants exactly what's needed (App ID
  `83H6YAQMNP.com.veszelovszki.cmdr`, team identifier, `83H6YAQMNP.*` groups).
- **G2b, once**: the profile gets committed to the public repo (it ships inside every app; say if you'd rather it
  didn't). The local proof signs with your Developer ID key on your Mac: if `codesign` asks for the key, click Allow; if
  a release build can't run beside your Cmdr, quit yours for about ten minutes.
- **The first release with G2b**: your normal approval. It's the first Cmdr that macOS refuses to launch without a valid
  profile, so read the pipeline's new entitlement checks in that run.
- **Before you renew the Developer ID certificate (it expires 2031-03-03), and before 2044-12-14**: regenerate the
  profile (Certificates, Identifiers & Profiles → Profiles → "Cmdr Developer ID" → Edit → the new certificate → Generate
  → Download) and hand it to an agent to replace the repo file. The pipeline refuses to release a build whose signing
  certificate the profile doesn't list, so users are never hit, but releases stop until then.
- **Later review** (no blocker): the new dialog rows, Settings > Agents copy, and the tray's dot icon.

## Decided here (technical calls)

Each is in the section that uses it; listed so a reviewer finds them:

- A new Tauri-free crate for the vocabulary and rules (testable without the app, ready for #1997's core); OS stores,
  flows, and UI in the app (§ G1, § 7).
- The key is what the OS proves plus the level; the self-declared name never; the id is the key's hash (§ 2).
- One keychain item on macOS release builds, no signed file or counter; the backend chosen by own entitlements (§ 7).
- `reach` as a required column, secure by default (§ 5); `PlanFirst` and `Queue` verdicts keep `admit` pure (§ 4).
- The door refuses any field outside the scope unless the call is judged, and one walk (`physical_walk`) finds every
  physical place (§ 3, § 4).
- The judgement's places come from the door's facts; reversibility from the plan; `agreed` becomes `cleared` (§ 6).
- Creates and tags outside a grant ask (§ 6); history off and journal faults mean nothing unattended (§ 6).
- The first call waits on a dialog it opened; queued otherwise; remove and expiry ask again (§ 9).
- Other apps' containers are never grantable; the protected folders under Home get rows so tier (b) can leave them
  unticked (§ 3).
- "Allow" stays the default button for every level (§ 10).
- Attribution through an op-log side table and a credit seam; the engine stays blind (§ 8).
- The dev `cmdr-cli` counts as our `cmdr` by sibling path in `E2E_HONORED` builds only (§ 2).
- `CMDR_MCP_ENABLED` is honored only in `E2E_HONORED` builds; `agents.enabled` is the one switch (G0).

## How this plan was reviewed

Two passes after the draft, each read end to end from one angle, with the fixes folded in above:

- **Security and threat model** (who borrows what, and where a check and an act come apart):
  - A propose tool's selector root, a sync's folders, or a viewer's path outside the scope passed the door (it only
    refused reads), and an answer could tell what was there: the door now refuses any field outside unless the call is
    judged (§ 4).
  - Read scopes had no physical walk of their own: the door now uses `physical_walk` with the scope as its check, behind
    the Full Disk Access gate (§ 3), and `list_dir` and the content readers judge what they actually read (G4b), with
    the one remaining race written down.
  - The borrowed-grant residual, an Accessibility-holding process clicking the dialog, and a compromised webview
    answering it are now said in the threat model (§ 2, G6a).
  - One keychain item served every data dir: its account now carries the data dir (§ 7); "Delete all Cmdr data" now
    removes grants (§ 7, G2a).
  - Self-declared names could have become the stored agent name in the journal and the activity view: they're stored and
    shown only as the agent's claim (§ 8, G5a).
  - Invariant 4 overclaimed ("off until a person turns it on", while `settings.json` stays same-user writable): it now
    says what holds, and G0 says why the environment rule still matters.
  - `CallCtx.agent` was added by two parallel milestones: it moved to G3.
- **Migration and UX honesty** (what an existing user meets, and whether every surface tells the truth):
  - A release build would have shown two agent switches; `developer.mcpEnabled` now hides without the HTTP door, and
    debug keeps today's default (G0).
  - A migrated user's window would stop quitting Cmdr with no word: the first such close shows background mode's notice
    (G0).
  - With history off, "Changes Cmdr can undo happen on their own" would promise what can't happen: the dialog and
    Settings both say every change waits (§ 10).
  - A card's scope summary could read "Home folder" while Documents was left out: it names what's left out (§ 10, G7).
  - "From {agent}" waited for the queue though socket agents can propose today: it moved to G5a.
  - The socket's `initialize` text now says a first call may wait for a person (G6a); notification permission and the
    Windows and Linux trays are covered (G8); onboarding and `cmdr setup` are named #1996's (§ 10); the release notes
    get a line (G12).
  - Live checks that couldn't run were rewritten to ones that can (G2a, G6a, G9a), and a pure crate's (G1) says it has
    none.
