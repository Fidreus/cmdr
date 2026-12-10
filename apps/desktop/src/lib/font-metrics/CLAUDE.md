# Font metrics module

Measures character pixel widths via the Canvas API and ships them to Rust for Brief mode column sizing. Rust side:
`src-tauri/src/font_metrics/mod.rs`.

## Files

- `ranges.ts` (the eager code points), `measure.ts` (pure core, font-ID parsing), `measure-worker.ts` +
  `worker-client.ts` (the worker, with a chunked main-thread fallback).
- `pane-font-size.ts`: the pane's size, family, and weight from the resolved tokens (`paneCanvasFont`).
- `pane-font.ts`: the ID's family part (`system` or a fingerprint hash) and `onPaneFontChanged`.
- `index.ts`: lifecycle and IPC (`ensureFontMetricsLoaded`, `fillMissingFontMetrics`, `getCurrentFontId`,
  `syncPaneFont`).

## Must-knows

- **Measuring NEVER runs on the main thread when a worker is available**; the fallback yields on a time budget. A
  straight loop froze the UI for ~46 s under load (`requestIdleCallback` defers only the START). ❌ Don't "simplify"
  `worker-client.ts` into a direct call. `DETAILS.md` § Why a worker.
- **Only the window that opted in measures**: `initTextSize({ measuresFontMetrics: true })` in the main layout. Else
  every window measured the same font at once on their shared thread.
- **`ensureFontMetricsLoaded` registers its in-flight entry in the same tick as the lookup** (deliberately not `async`),
  or concurrent callers duplicate the pass. Pinned by `font-metrics.test.ts`.
- **Eager measurements queue one at a time; a size the zoom moved past is skipped.** Rust answers from the nearest
  measured size meanwhile (`approximate`).
- **The eager set stays small (~5k code points)**; CJK and other bulk blocks arrive through the on-demand fill-in.
  `ranges.test.ts` fails past 8,000.
- **Widths cross IPC as two parallel arrays**, ❌ never a `Record<codePoint, width>`.
- **Font ID is `family-weight-size`**, the size to 0.01 px (`system-400-15.6` at 120%; ❌ never whole pixels, which cut
  Brief names). Keep it a stable, font- and size-varying key, or Rust silently serves stale widths.
- **The family part is `system` only while `--font-pane` resolves to the ACTIVE look's `--font-system`** (Segoe UI under
  the Windows look), ❌ not "no `pane-font` key": a theme's `font` moves the pane too. Otherwise it's a hash of a
  RESOLVED fingerprint (stack plus Canvas widths), so a font install changes it. A hash can't name a stack: measure an
  ID in `stackForFamilyId`'s stack (`specFor`).
- **A pane font change goes through `syncPaneFont`** (main window, each theme paint): it notifies, measures once, and
  prunes every hashed family but the current one and any still measuring (`prune_font_metrics`; `system` always stays).
- **Measure on the frontend**: Canvas uses the engine that renders the UI, so widths match exactly.

Architecture, flows, and decisions: `DETAILS.md`. Read it before any non-trivial work here: editing, planning,
reorganizing, or advising.
