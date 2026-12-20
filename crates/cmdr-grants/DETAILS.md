# cmdr-grants: details

Read `CLAUDE.md` first. The plan is `docs/specs/agent-grants-plan.md` (#1994); this crate is its G1.

## What lives where

- **identity.rs**: `IdentityLevel` (a copy of the app's, same tokens; G3 swaps the app's for this one), `KeyBy`
  (`CodeIdentity` or `Executable`), `AgentKey`, `IdentityClass` (strong is `CodeIdentity` at `App`; everything else,
  `Unknown` included, is weak), `AgentId` (BLAKE3 over a length-prefixed canonical encoding, 16 bytes as hex),
  `AgentLabel` (display only), `ClientName` (cleaned: control characters dropped, 100 characters, never empty),
  `AgentRef`.
- **places.rs**: `VolumeId` (the stable id, never a mount path), `LentFolder`, `LentClass`/`LentPlace`, `HomeRow` (`Off`
  or `On { lent }`), `BroadPlaces`, `PickedFolder`, `GrantPlaces`, `Allowance` (places + contents, with `is_within`, the
  relation "narrows" means), `RowToken` (policy's words).
- **grant.rs**: `Until`, `Grant` (id derived from the key), `AgentRecord` (`Allowed`, `NotAllowed`, `Removed`),
  `GrantSet` and `Standing` (one lookup, one answer).
- **limits.rs / defaults.rs**: four policy facts (`grants_disabled`, `contents_disabled`, `allowed_rows`,
  `defaults_disabled`; `DisableAgentAccess` isn't a limit on a grant, it turns the socket off). Defaults: strong starts
  with every row and contents; weak (and `Unknown`) with Home alone and no contents.
- **scope.rs**: see below. **requests.rs**: see below. **store.rs**: `GrantStore` (`load`, `save`, `promise`),
  `StoreFault`, `StorePromise`, `MemoryStore` (public so the app's tests use the same fake).

## The scope

- `HostPlaces` is what the host says is true now: the boot volume (id, folding), Home, each lent folder's physical
  anchors, the carve-outs (macOS `~/Library`, `~/.Trash`), and every other mounted volume (id, class, folding, root).
- A grant resolves to **rules**: an include or an exclude root on one volume. Home On includes Home, excludes the
  carve-outs and each unticked lent folder's anchors, and includes each ticked lent folder's anchors (so cloud storage
  inside `~/Library` is reached). A class row includes each mounted volume of its class. A picked folder is one include.
- **The deepest matching root decides; an exclude wins a tie.** That one rule makes Library excluded, a Cloud anchor
  inside it included again, and a picked folder inside `~/Library` inside.
- `contains` checks `NeverGrantable` first, then the rules. `Inside` carries the place's `LentClass`, which is a fact
  about the place (`HostPlaces::lent_class`), not about the root that matched.
- `leads_inside` says a place is a folder above an include root, for the walk that must touch it to get there.
- `lands_within_lent(sources, destination)`: the destination has every source's lent class, or every source is
  `NotLent`.

## The request machine

- Strong and weak never share a slot, a budget, or a record slot. Caps: three pending per class, 60 s after the last
  connection closes, one auto-open per 10 minutes and three per hour per class, a weak pause of 24 hours after two weak
  denials within an hour, 64 allowed, 256 denials.
- `announce` spends a slot; opening the same request again is free (a notification must not cost the dialog). A request
  raised after a person's Remove is `silent`: it never announces.
- `NotAllowed` also covers a weak agent's copies: same file name (folded) or same folder, weak `Executable` keys only.
- An answer takes the key and label from the request. `Allow` is cut to the limits before it's stored.

## Decisions made in G1 (the plan was silent or off)

- **Weak denials are capped at 192 of the 256**, so a process minting weak keys can't fill every denial slot and block
  strong agents' requests ("weak never uses strong's slots" needs it).
- **`GrantLimits` has four facts**, not five: `DisableAgentAccess` is the socket's switch.
- **`Unknown` may hold a grant**, with the weak defaults (Open question 4, recommended answer).
- **Never wins over Outside**: a never-grantable name reports `Never` wherever it is.
- **`Grant` holds no `agent_id` field**: it's `AgentId::of(&key)`, so the two can't disagree.
- **Time is `UnixMillis` everywhere**, passed in; there is no clock in the crate.

## Public surface

63 root promises, no public module, no handle: it's vocabulary, which the app's grant book, `admit`, the dialog, and the
stores all name. A new item here is argued in this file first.

## Not here (later milestones)

The OS stores (G2a), the identity read at accept (G3), `admit` and the door (G4a), the grant book and IPC (G6a), the
dialog and Settings (G6b, G7), notifications (G8), attribution (G5a), policy parsing (G11).
