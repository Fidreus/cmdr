# Files being edited on servers and in zips (frontend)

A file on a server or a phone, or one inside a zip, opened in the person's own app: the corner item, its list, the
questions, and the toasts (#2577). Rust owns the sessions, the watching, and every upload
(`apps/desktop/src-tauri/src/remote_edit/`, whose `wire.rs` is the contract; the rules are
`crates/cmdr-remote-edit/CLAUDE.md`). This side renders whole lists and sends answers.

## Module map

- `remote-edit-host.ts`: listens, reads once, takes in each list. Started from `routes/(main)/window-services.ts`.
- `remote-edit-state.svelte.ts`: the state, and what the lists alone can't say (`editMemory`).
- `edit-words.ts` (pure): state → words, tone, buttons; the corner's pick; every refusal's sentence. `place-words.ts`:
  the sentence each has for a device and for a zip.
- `edit-news.ts` (pure): what changed between two lists that's worth saying. `wishes.ts`: what the person asked for.
- `remote-edit-actions.ts`, `put-back.svelte.ts`: the commands. `edit-toasts.ts`, `plain-toasts.ts`: the toasts.
- `RemoteEditIndicator.svelte` (the `StatusCorner` member) → `RemoteEditList.svelte` → `RemoteEditRow.svelte`.
  `RemoteEditDialogs.svelte` hosts the conflict, stop, and put-back dialogs and the live region.

## Must-knows

- ❗ **Return never takes a version off a server or an edit off this computer.** Conflict and put-back have no default
  button; Stop's uploads. Pinned in `remote-edit-ui.a11y.test.ts`.
- ❗ **A conflict is answered with the id the person was SHOWN**, ❌ never one read at press time. A put-back's yes
  carries its check's id for the same reason.
- **Make the wish before the command** (`wishFor`): the list that shows the end can beat the command's answer.
- **A session that leaves the list isn't news by itself**: Cmdr ends some on its own. “Stopped editing” needs a wish.
- **A sentence that names a server or an upload needs one for a device and one for a zip**
  (`placeKey(key, edit.place)`): neither has them. `edit-words.test.ts` holds the tables complete.
- **No sentence outside `edit-words.ts` and the toasts**, and ❌ no `default` arm there: a new state must not compile
  until it has words.
- **Screen readers hear problems only** (`announcer.ts`), ❌ never an upload: an editor may save every few seconds.
- **A closing list or question leaves focus in a pane or the list** (`edit-focus.ts`), ❌ never on `<body>`.
- **No component subscribes** (the corner's suites mount it bare), and the corner item keeps Enter from the panes.
- **The generic operation surfaces stay quiet about a save**: `status-corner/operation-chip.ts::isFollowedElsewhere`.

Why, the flows, and how to look at every state without a server: `DETAILS.md`. Read it before any non-trivial work here.
