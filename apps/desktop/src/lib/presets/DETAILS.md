# Presets control details

Must-knows: `CLAUDE.md`. The hosts' own sides: `#lib/multi-rename/DETAILS.md` § Presets and `#lib/sync/DETAILS.md` §
Presets.

## What the control does

- **The button** reads "Presets ▾", then the loaded preset's name, then `<name> (edited)` once the host's `edited` says
  the settings differ. The name truncates with an ellipsis past 260px.
- **The menu** (TC's F2 "Load/save settings"): the presets under a "Your presets" heading, in the user's order, numbered
  1–9 by place (a digit picks one), then the host's `extraRows`, then Save as preset… (the save command's chip). Each
  preset has a submenu (→, hover, or right-click): Rename…, Update with current settings (greyed when `matches` says
  nothing would change), Move up, Move down (greyed at the ends; the numbers follow the places), Delete. Picking a
  preset calls `load`; nothing runs.
- **The name popover**: ⌘S, Save as preset…, and Rename… open a `Popover` anchored to the button, one name field
  prefilled (the loaded preset's name for a save, the preset's own for a rename) and selected. Enter or the button
  submits; a name another preset has (`presetNameClash`, through the host's `presetNamed`, the backends'
  trimmed-lowercase rule) asks inline first, and a second Enter or Replace confirms. A rename to its own name in any
  case replaces nothing. A `listFull` refusal keeps the popover open and says how many presets Cmdr keeps; editing the
  name clears either note. Escape closes the popover only, and focus goes back to the button. The field's Enter is
  claimed, so it never reaches the host's own Enter (Rename, Start).
- **Failures**: a host call that throws is logged under the host's `logFeature` and the menu or popover carries on.

## Keys and the F2 echo

- The host routes its registry commands (`multiRename.openPresets` / `multiRename.savePreset`,
  `synchronizeFolders.openPresets` / `synchronizeFolders.savePreset`) to `pressOpenKey('keyboard')` / `openSave()`. The
  open menu's capture listener takes every key, so its `onKey` answers the same two commands (`presetKeyOf`).
- **F2 vs File > Rename's accelerator.** wry hands a key equivalent to WKWebView first for a top-level webview
  (`WryWebView::performKeyEquivalent` defers to super), and WebKit lets the menu fire only when the page didn't handle
  the key, which the host's `claimKey` does; an unhandled keyDown bubbles to `WryWebViewParent`, which runs the main
  menu's key equivalent (wry 0.57.0 source, 2026-10-09). But this repo has recorded the menu firing first (⌘A) and both
  firing (⇧Space), and a disabled item's accelerator still fires (`routes/(main)/DETAILS.md` § Native-menu and
  input-focus interactions). Not verified in the running app. So both roads land in one place: each host claims the
  `file.rename` menu command (`#lib/commands/menu-claims.ts`) and calls `pressOpenKey('menu')`, its keydown and the
  menu's `onKey` call `pressOpenKey('keyboard')`, and `createKeyRoadEcho` drops the other road's fire within 300 ms, so
  one F2 toggles the menu once whichever arrives first.
- The menu portals through the host's `providePortalTarget`, so it sits above a modal's scrim and inside its focus trap.

## Decisions

- **Decision/Why: `lib/presets/`, not a `lib/ui/` primitive.** It's a composite of primitives (`Button`, `Menu`,
  `Popover`, `TextInput`) bound to a domain contract (numbered saved presets, F2 / ⌘S, the clash rule), not a general
  control a third surface would reach for unchanged. A feature-shared module, like `query-ui/`, fits that; a `lib/ui/`
  primitive would owe a Debug > Components row for something that's only meaningful over a host.
- **Decision/Why: one `host` object.** The host adapts its state into getters plus calls once (`presets-host.ts` in its
  own dir), so the mount line stays one prop and the control reads live state without the host re-passing a dozen props.
- **Decision/Why: per-host message keys.** The English is the same everywhere, but each dialog's keys carry its own
  translator context ("Update with current settings" covers fields in one, folders and options in the other), and
  Multi-rename's 13 translations stay where they are.
- **Decision/Why: object-payload calls** (`rename({ id, name })`, `move({ id, direction })`): two same-typed positional
  params are a silent-swap trap (`cmdr/no-confusable-callback-params`).
