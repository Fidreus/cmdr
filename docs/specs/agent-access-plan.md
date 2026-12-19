# Agent access

**The quest**: AI agents now run on people's computers and do file work for them, more and more with nobody watching. An
agent with a shell reaches for `cp` and `mv`: no undo, no reach into a phone or a share that isn't mounted, no idea
what's on the disk without walking it. Cmdr has all of that built (one way to reach local disks, shares, SFTP, WebDAV,
S3, phones, and archives; a live whole-drive index; a write engine with a journal and rollback), but only a person at
the window, or our own test tooling, can use it.

**What we're building**: one Cmdr that a person drives through the window and an agent drives through a `cmdr` command
(a CLI and an MCP server in one binary). A person grants each agent a standing permission at the window; inside it the
agent works with nobody there, every change journaled and undoable; everything outside it waits for a person. The window
becomes the control room: where you grant, watch, and undo.

**Status**: decided in shape with David on 2026-12-15; nothing built. The spike
([#1990](https://github.com/getcmdr/cmdr/issues/1990)) answers the open questions at the end before any milestone builds
on them. Umbrella: [#1213](https://github.com/getcmdr/cmdr/issues/1213).

## What already exists

- **One tool table, one rule.** Every AI-callable tool is declared once, with what it does (`access`), and
  `policy::admit` alone answers Allow, Ask, or Refuse for both callers (Ask Cmdr and an outside client).
  `apps/desktop/src-tauri/src/tools/DETAILS.md` § The rule.
- **An MCP server**, for outside clients: HTTP on loopback, a per-start token in an owner-only file, behind a developer
  setting that's off by default in release builds. `apps/desktop/src-tauri/src/mcp/DETAILS.md`.
- **A person is the guard today.** Off direct mode (every release build), an outside client can't read file contents,
  and anything `Sensitive` waits for a click at the window. Direct mode skips the person and exists only in debug and
  E2E builds, from the environment, never from a setting: a setting would let any process running as the user hand
  itself Cmdr's Full Disk Access. `tools/DETAILS.md` § Direct mode.
- **Provenance.** Every write command carries an `initiator`, and the operation log credits `agent` or `aiClient`.
  `tools/DETAILS.md` § Who's calling.
- **Proposals.** The agent stages changes on a durable spine; only a person approves, in the "Suggested ops" dialog.
  `apps/desktop/src-tauri/src/agent/DETAILS.md` § The promise.
- **A sensitive-content gate** for every caller: SSH keys, cloud credentials, keychains, password managers, and browser
  data never yield contents. `tools/DETAILS.md` § The sensitive-content gate.
- **Engines with no `tauri`.** The write engine, the journal, the index, search, and every volume kind live in crates
  (`AGENTS.md` § File structure), about 846,000 lines against about 487,000 in the app (counted 2026-12-15).
- **What's coupled to the window**: many tools drive panes (`copy` acts on the selection toward the other pane), and
  closing the main window quits the app (`apps/desktop/src-tauri/src/app_lifecycle.rs`).

## The pieces

- **The core**: whatever owns the state: the index writers, the operation log, the transfer queue, server sessions,
  grants, and the tool table with `admit`. One owner per computer, always.
- **The window**: the UI a person uses.
- **`cmdr`**: a small binary inside the app bundle, on the PATH. `cmdr <verb>` is the CLI; `cmdr mcp` speaks MCP over
  stdio. It holds no logic and no secrets: it forwards to the core over a local socket (a Unix domain socket; a named
  pipe on Windows) and prints the answer, so it starts in milliseconds. If Cmdr isn't running, it starts it with no
  window.

```
person ──▶ window ───────────────────┐
                                     ├──▶ core: index, queue, journal, servers, grants
agent  ──▶ cmdr (CLI or `cmdr mcp`) ─┘
```

**Stage 1** (this plan): the core is the Cmdr.app process, as today, plus a "keep running in the background" mode, the
socket, and `cmdr`. One download, one app, no new permission prompt: the file work still happens in the process that
already holds Full Disk Access, and `cmdr` touches no files itself.

**Stage 2** (later, on evidence): two separate things that both got called "stage 2".

- **A core-only binary for machines with no screen** (a Linux server, a NAS). Nothing else owns the index there, so
  there's no split to do. [#1997](https://github.com/getcmdr/cmdr/issues/1997).
- **Window and core as two processes on one computer**, for crash isolation and separate resource accounting.
  [#1998](https://github.com/getcmdr/cmdr/issues/1998).

On macOS and Windows the product stays one app with `cmdr` inside, whatever stage 2 becomes.

## Grants

The person's yes moves from each operation to a standing permission.

- **A grant says** which agent, which places (folders, volumes, saved servers), which kinds of action, whether it may
  read file contents, and until when.
- **Only a person makes one, at Cmdr's window.** No tool, setting file, environment variable, or CLI flag creates,
  widens, or approves a grant. Nothing answers for a person.
- **Defaults are opt-out** (David, 2026-12-15): the dialog comes pre-ticked with the whole home folder, external drives,
  network shares, saved servers, and reading contents, and "only the folders I pick" is one click away. A person
  confirms it once per agent; the first confirmation may happen in onboarding or at the first `cmdr` setup.
- **Never grantable**: the places macOS reserves for Full Disk Access (Mail, Messages, Safari data, and the like);
  everything the sensitive-content rules name, as a read AND as a transfer source; permanent delete; credentials;
  settings; grants themselves.
- **What runs with nobody there**: an action inside the grant's places that Cmdr can say, before it starts, is fully
  rollbackable. Copy, move, trash, rename, compress, extract, new folder, new file, and tag qualify when that holds.
- **Everything else queues** on the proposal spine for a person to approve or reject in the window.
- **Conflicts** can't ask anyone: skip and report by default, with an explicit policy for the reversible alternatives.
- **A credential is worth its grant, never Cmdr's Full Disk Access.** Grants are stored so another process running as
  the user can't forge one, and bound to the agent's identity where the OS can tell.
- **Organizations** can restrict or switch off grants and their defaults by policy.
- **Everything a granted agent does is recorded** with which agent did it.

Three rules carry most of the safety, and each closes a hole that's easy to miss:

- **Reversible doesn't mean private.** Copy, move, and compress are reads by another name: copying a private file to a
  shared place leaks it, and rollback doesn't unleak it. So a grant names places, BOTH ends of a transfer must be inside
  them, and the sensitive-content rules apply to transfer sources.
- **Search is a read of everything.** The index knows every name on the disk, so listings and search return only what's
  inside the grant's places.
- **What Cmdr lends is narrow, so that's what a grant guards.** A process running as the user already reads most of the
  home folder. What it can't reach without its own consent prompts, and Cmdr can, is Desktop, Documents, Downloads,
  external and network volumes, and the servers whose credentials Cmdr stores. Those are where a mistake here hurts.

In `admit`: a third outside caller next to `External { direct }`, an outside client holding a grant. `admit` stays pure
and the only thing deciding; the grant is data it's handed. A tool still declares only what it does.

## Tools

- **Path-addressed tools**, a second family beside the pane-driven ones: explicit places in, typed results out, no
  window needed. Transfers and changes, reads (list, search, sizes, what an item is), and jobs (an id at once; poll,
  await, pause, resume, cancel, progress, list, roll back).
- **They live in a new Tauri-free crate with host seams**, never in the app's `tools/` module. The app hosts it in stage
  1; the core-only binary hosts it later, and that stays cheap only if these handlers never see an `AppHandle`.
- **The build plan** (crate, seams, places, jobs, milestones): `docs/specs/agent-access-tools-plan.md`.
- **The CLI is generated from the same table**, so `cmdr <verb>`, the MCP tools, and Ask Cmdr can't drift.
- **The license is a stated fact**: `cmdr status` and the MCP server info say `license: personal` or name the licensed
  organization. No result tells an agent what to say to its user: careful harnesses treat that as prompt injection, and
  rightly.

## Running and installing

- **Agent access is off until a person turns it on.** Nobody who doesn't use agents gets a background process.
- **Turning it on enables background mode**: closing the window keeps Cmdr running, with a menu bar item (a tray icon on
  Windows and Linux) and optional start at login. Quit still stops everything, through the quit gate.
- **`cmdr` ships in the bundle.** The Homebrew cask links it; other installs get a button that puts it on the PATH.
- **Release builds drop the HTTP door** (David, 2026-12-15). The loopback server, port file, and token file stay in
  debug and E2E builds for our own tooling. Users run no TCP listener, and no token sits on disk.
- **Licensing is unchanged**: one license covers the window and `cmdr`, and an agent working at work is commercial use.

## Presentation

One product, two doors. The homepage stays about the file manager for people; an `/agents` page speaks to someone
setting up an agent. What joins them is trust: the journal, rollback, grants, and source anyone can read. The window is
what makes the agent half safe to use, which is something a tool with no window can't offer. Copy is David's: avoid "the
first", and describe what it does.

## Milestones

In build order. Each issue is self-contained and names its own files, tests, and done-when.

1. **Spike** the five unknowns below. [#1990](https://github.com/getcmdr/cmdr/issues/1990).
2. **Background mode**: run with no window. [#1991](https://github.com/getcmdr/cmdr/issues/1991).
3. **The socket and `cmdr mcp`**, and no HTTP door in release. [#1992](https://github.com/getcmdr/cmdr/issues/1992).
4. **Path-addressed tools** in a Tauri-free crate. [#1993](https://github.com/getcmdr/cmdr/issues/1993).
5. **Grants**: the caller, the dialog, the Agents settings, the queue.
   [#1994](https://github.com/getcmdr/cmdr/issues/1994).
6. **`cmdr <verb>`**. [#1995](https://github.com/getcmdr/cmdr/issues/1995).
7. **Being findable and connectable**: the page, connect buttons, a registry listing, a skill.
   [#1996](https://github.com/getcmdr/cmdr/issues/1996).

Alongside: the activity view ([#198](https://github.com/getcmdr/cmdr/issues/198)), so a person can see which agent did
what under which grant, and how each command was triggered ([#1198](https://github.com/getcmdr/cmdr/issues/1198)), which
is how we'll know whether agents use this at all.

Milestones 2 to 4 are useful before grants exist, under today's rule (a person confirms): an agent connects with no
token, and works by path with a window open.

## Decisions

All David, 2026-12-15, unless noted.

1. **Both a CLI and MCP, one binary, one table.** Agents with a shell want a command; desktop agents without one want
   MCP; registries list MCP servers.
2. **Grants, made by a person at the window, opt-out defaults.** Why opt-out: an agent that has to ask for every folder
   is one people stop using, and reversible actions plus a visible record bound the damage. Why a person and never a
   file: see § What already exists, direct mode.
3. **Reading contents is on by default in a grant.** It makes agents far more useful, and the sensitive-content gate
   already holds for every caller. The dialog says the agent can send what it reads to its own AI provider.
4. **External drives, network shares, and saved servers are on by default too**, shown in the same confirmation.
5. **The value for agents**: one consistent way to reach every place Cmdr can; instant whole-drive search; safe bulk
   changes with a journal and rollback; folder sizes.
6. **Same licensing as the app.**
7. **Release builds drop the HTTP door** once the socket exists.
8. **New path-addressed handlers go in a Tauri-free crate.** It costs a host seam now and keeps the no-screen binary
   cheap later.
9. **Stage 1 first; both stage 2 routes stay open**, each decided on evidence.
10. **No instruction to the agent in any result** (the license, a nudge, anything): state facts. Recommended by the
    agent that wrote this plan, accepted in conversation.

## Open questions

The spike answers 1 to 5; the rest are David's.

1. **Who's on the socket?** How strongly can Cmdr tell which app is calling, per OS, and what when the caller is an
   interpreter? If identity is weak for a client, its grant dialog has to say so.
2. **Can a grant be stored so same-user code can't forge it?** Proposed: signed with a Keychain key only Cmdr's
   signature can read. Windows and Linux equivalents unknown.
3. **What does Cmdr cost with no window?** Memory, CPU, and whether to hide or destroy the webview.
4. **Is "fully rollbackable" known before an operation starts?** `NotRollbackableReason`
   (`crates/cmdr-operation-log/src/types.rs`) has seven reasons; two (`JournalIncomplete`, `StagedConflictResolved`)
   look knowable only mid-run. What does a granted agent's operation do when it stops being rollbackable halfway?
5. **Does the forwarding trick hold** for a later two-process split?
6. **One confirmation per agent, or one for all agents?** Planned: per agent. David's answer was a hesitant yes, so the
   grant dialog's design should make it one click.
7. **How does a queued request reach a person who isn't at that computer?** Not in stage 1: it waits in the window.
8. **Where does "Personal use only" show with no window?** The menu bar item, the Agents settings, and the grant dialog,
   pending design. The timing of the reminder is its own issue ([#1999](https://github.com/getcmdr/cmdr/issues/1999)).
