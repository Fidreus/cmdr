# Presets control

The one Presets control every dialog with saved presets mounts (Multi-rename ⌃M, Synchronize folders ⌥⇧F5), so presets
behave the same everywhere and a fix lands once.

- `PresetsControl.svelte` the button (F2 in its tooltip, the loaded preset's name, "(edited)"), its house `Menu`, and
  the name popover (save, rename, the replace ask, the list-full note). Exposes `pressOpenKey` / `openSave`.
- `presets-host.ts` the contract a host fills: its list, `loadedId`, `edited`, `matches`, `presetNamed`, the async
  calls, extra rows, its two commands, its message keys, its logger feature.
- Pure: `preset-menu.ts` (rows, `presetNameClash`), `preset-keys.ts` (`presetKeyOf`, `createKeyRoadEcho`,
  `PresetsControlApi`). `presets-test-host.ts` a plain host for this dir's tests.
- Hosts: `#lib/multi-rename/presets-host.ts`, `#lib/sync/presets-host.ts`. Each keeps an a11y test of its wiring.

## Must-knows

- **What differs lives in the host, ❌ never a branch in the control.** A host-only row goes in `extraRows`
  (Multi-rename's Reset all fields); a host-only word means a new `PresetsMessages` field both hosts fill.
- **The host dialog owns F2 and ⌘S** (its registry commands, `presetKeyOf(e, commands)`) and calls `pressOpenKey` /
  `openSave`; an open menu answers both itself (`onKey`). F2 is also File > Rename's accelerator: both roads end in
  `pressOpenKey`, one toggle per press (`createKeyRoadEcho`). ❌ Don't toggle the menu from a key path any other way.
- **`save` answers a typed refusal** (`{ type: 'listFull', max }`) and the popover stays open; a host whose IPC throws
  it (Multi-rename's `PresetSaveFailure`) converts in its adapter.
- **Each host keeps its own message keys** (same English, its dialog's translator context).
- **Kept selectors**: `.presets button`, `.name-form input`, `.loaded-name`, and `saved:<id>:<action>` row values are
  read by the i18n capture run (`test/e2e-playwright/i18n-capture-translator-requests.ts`).

More: `DETAILS.md`.
