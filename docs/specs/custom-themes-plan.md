# Custom themes: implementation plan

Execution plan for [#1632](https://github.com/getcmdr/cmdr/issues/1632). The design is settled in
`docs/specs/custom-themes-design.md` (read it whole, including § Decisions, before your milestone; don't re-argue a
decision). This plan adds the agreed UX beyond the spec, a fresh look at the code it lands in, and the milestones. Loop
and gates: `docs/guides/multi-agent-refactors.md`.

Shape in one paragraph: a new app-free crate `cmdr-theme` owns the key table, parsing, validation, completion, built-in
themes, the starter file, and the JSON Schema; `src-tauri/src/themes/` hosts it (themes folder, safe reads, last-good
store, watcher, commands, event); a static `apps/desktop/src/app-theme.css` holds the `color-mix()` formulas;
`apps/desktop/src/lib/theme/` applies the payload in every window; the Go contrast checker gains a house snapshot, a
parity test, and a theme tier.

## Loud rules (read before touching anything)

- **The house look never moves.** With no theme selected, `data-theme` is absent and every pixel is what it is today.
  `app.css` values are not edited; the only `app.css` change allowed is adding a NEW alias token whose house value is
  the exact token it replaces (`--color-pane-header-bg: var(--color-bg-secondary)`), proven by the house snapshot.
- **Characterize, then convert.** The house snapshot (the Go golden of every themeable token, resolved per mode and
  variant, the Windows look and Mica included) lands on `custom-themes` BEFORE `app-theme.css` exists. The parity test
  compares against it; the existing contrast gates (`desktop-svelte-a11y-contrast`) stay green at every commit.
- **One key table, one source.** Key name, CSS token, house default per mode, value kind, schema doc: one Rust table in
  `cmdr-theme`. The JSON Schema, the starter theme, the website reference, the Go checker's house inputs, and the
  frontend's `--theme-*` names all derive from it. ❌ No second hand-kept list anywhere (TS, Go, or docs).
- **Smart backend, thin frontend.** Rust parses, validates, merges `[light]` / `[dark]` / `extends`, completes contrast
  picks, and words nothing: problems cross IPC as typed variants with line and column (in characters) and data (key,
  suggestion), and the frontend words them via `t()` and renders them with components. ❌ No English sentence crosses
  IPC; ❌ never classify a problem by message text; ❌ never `{@html}` a problem or anything from a theme file.
- **A broken save never unpaints.** The last good payload stays applied (and persisted, so a relaunch paints it too);
  keys that parse apply over it; a key that fails keeps its last good value, never the house default. A selected file
  that disappears mid-session keeps the last good theme painted and says so.
- **Values are canonical before they touch CSS.** Rust emits colors as `#rrggbbaa` and font stacks re-quoted from parsed
  names; the theme module and the preboot re-validate each value against the same narrow grammar before `setProperty`.
  `url(`, `local(`, `@font-face`, `;`, `{`, and `}` never pass.
- **No `--theme-*` value ever lands in a semantic token inline.** The theme module writes only `--theme-*` inputs, the
  font tokens (M7), and `data-theme`. Variant blocks (increase contrast, reduce transparency, differentiate without
  color, size and date palettes, the Windows look, Mica) keep their cascade.
- **Forced colors always win.** The theme module removes `data-theme` while `(forced-colors: active)` matches.
- **Themes are off below Safari 16.4.** The gate is the capability (`hasColorMix()` in `lib/utils/webkit-compat.ts`,
  which probes `color-mix(in oklch)`): no `data-theme`, no `--theme-*`, the dropdown disabled with a note naming a macOS
  and Safari update, and Rust told so its watcher never starts. The ES5 preboot (M5) checks the same capability itself.
- **Copy rules.** Problems are friendly and conversational, never "error" or "failed" (`docs/style-guide.md`). David
  won't review this effort's copy, so the plan owns it: authors write to the style guide, and M10 reviews every new
  string. New strings: English plus a good `@key` description only; ❌ never translate (M11 does).
- **No release is cut until M12 lands** (David, 2026-12-09); between milestones the work must stay green on the checks
  each milestone names, but needn't be user-shippable. A half-built Settings row or an unchecked built-in is fine; a red
  check isn't.
- **One integration branch, one PR** (David, 2026-12-09), so CI isn't a bottleneck. The lead creates it from the plan
  commit; its git branch is `worktree-custom-themes` (worktree `.claude/worktrees/custom-themes`), which `custom-themes`
  means below wherever a branch is meant. Each milestone agent works in its own worktree, starts with
  `git merge worktree-custom-themes` (plain, standalone git), runs the local checks its milestone names, commits, and ❌
  never pushes or runs `pnpm land`. The lead merges each milestone branch into `custom-themes` and resolves conflicts
  between parallel agents of a wave at merge. One `pnpm land` of `custom-themes` after M12, plus at most one
  `pnpm land -no-wait` light run mid-effort (lead's call).
- **Strip milestone tags** from code, comments, test names, and docs before landing
  (`rg -n '\b(M[0-9][a-z]?|Milestone\s*[0-9]|Phase\s*[0-9])\b' <touched paths>`).

## Agreed UX beyond the spec (bake in)

- **Themes folder** in the app data dir (`config::resolved_app_data_dir`, so `CMDR_DATA_DIR` isolation holds):
  `<data>/themes/*.toml`. Created on demand (Create starter theme, Open themes folder), never at startup.
- **Watcher on the themes FOLDER** (editors save via temp + rename, which replaces the file), ~150 ms debounce, reacting
  only to events naming the selected file (plus its symlink target's folder). It runs with Settings closed, and only
  while a user-file theme is selected; selecting a built-in or the house look stops it.
- **Problems point at TOML line and column**, worded "line 12, column 5", with "did you mean `text-muted`?" for a
  misspelled key (edit distance against the key table). One toast, updated in place (the toast store's `id` dedup), with
  a keyboard-reachable "Open file" action (`openFileInEditor`, so the user's chosen text editor wins), plus a quiet
  status line in Settings > Appearance with every detail. A clean save clears the toast and the status line says so;
  switching away from the file clears it too.
- **"Create starter theme"** writes a commented file at the current values (the active theme's, else the house look's),
  the `#:schema` line first: the 17 core keys active, every advanced key present but commented, `accent` as a commented
  `"system"` unless the active theme sets one, and `[light]` / `[dark]` sections when the two modes differ. Then it
  opens the file in the editor and selects it.
- **Theme dropdown** in Settings > Appearance: the house look ("Cmdr"), the built-ins, every `*.toml` in the folder (by
  its `name`, with the file name added when two share one), and "Open themes folder".
- **"Reload theme"** command (`view.reloadTheme`): registry entry, handler, palette. Re-reads the selected file now;
  with no file theme selected it says so in a toast.
- **JSON Schema on getcmdr.com** at `https://getcmdr.com/theme.schema.json`, generated from the key table, so Taplo
  (Even Better TOML) autocompletes and validates every key.
- **No flash of house colors**, neither when a child window opens nor at launch: the last good payload is cached in
  `localStorage` and applied by an ES5 preboot in `app.html` before first paint; opaque windows get the theme's
  `background` as their native fill.
- **Built-in themes "Retro blue" and "Classic gray"** gated at AA in CI.

## Fresh look at the code (2026-12-09, `main` at `5f7f5b0091`)

What exists and what each milestone reuses. Re-verify anything you lean on; the code moves.

- **`app.css`**: 415 `--color-*` declarations. Blocks: `:root` (l.18), size/date palettes (`[data-size-colors]`,
  `[data-date-colors]`, l.709–760, plus dark wilting at l.1102), `@supports not (color-mix in oklch)` and
  `[data-force-old-webkit]` fallbacks, dark `@media` (l.866), `html.increase-contrast` (l.1183, specificity `(0,1,1)`),
  dark increase contrast (l.1207), `html.differentiate-without-color` (l.1245), `html.reduce-transparency` (l.1262).
  `app.css` `@import`s `app-controls-windows.css` (about 257 tokens under `:root[data-look='windows']`, `(0,2,0)`),
  `app-controls-windows-contrast.css`, `app-forced-colors.css` (`:root:root`), `app-type-motion-windows.css`, and
  `app-window-material.css` (Mica: `:root[data-window-material='mica']:not(.reduce-transparency)`, `(0,3,0)`). The
  Tailwind palette and `--color-bg-header` are already gone (`09593ff78d`, `131d12dcbb`).
- **Specificity traps**: `:root[data-theme]` is `(0,2,0)`. It beats house `html.increase-contrast` `(0,1,1)`, and it
  TIES the Windows look `(0,2,0)`, where `app-theme.css` wins on source order (it loads after `app.css` and its
  imports), so a bare theme block would flatten the Windows look. Mica's `(0,3,0)` beats it. Hence `app-theme.css`
  carries its own variant blocks, Windows look and Mica included, and a missing one silently drops a variant.
- **`lib/accent-color.ts`**: the pattern for the theme module. Writes `--color-accent` inline only for the system
  accent, computes `accent-fg` / `-hover` / `-subtle` / `-text` / `-selection` as concrete hex, re-picks on
  `prefers-color-scheme` change with no IPC. Hard-coded mirrors of `app.css`: `CMDR_GOLD_*`, `FIELD_COLORS`;
  `fieldColors()` (l.141–147) reads computed `--color-bg-primary` / `--color-text-on-selection` but accepts only
  `#rrggbb`, so under a theme (a `color-mix()` string or `#rrggbbaa`) it would silently fall back to house values. Init
  is per route, not in the root layout: `(main)/+layout`, `settings`, `viewer`, `compare`, `queue`, `shortcuts`,
  `debug/DebugPage.svelte`.
- **`theme.mode` already exists** (Light / Dark / System, `definitions/appearance.ts:131`), applied by
  `settings-applier.ts::applyTheme` through `@tauri-apps/api/app`'s `setTheme`, app-wide.
- **Window creation**: the main window comes from `tauri.conf.json`, hidden until `onMount` shows it. Child windows are
  created by the FRONTEND (`new WebviewWindow` in `settings-window.ts`, `queue-window.ts`, `shortcuts-window.ts`,
  `open-viewer.ts`, `open-compare.ts`, `debug-window.ts`). Settings, the queue, and Debug are glass windows: they open
  with `backgroundColor` `[0,0,0,0]` unless Reduce transparency is on, then `opaqueWindowFill(dark)` (hard-coded house
  `#1e1e1e` / white), per `child-window-material.ts:55`. Painting a native fill on a glass window breaks the material.
- **Init scripts**: `platform/frontend.rs::init_script` is registered once at build time as a plugin `js_init_script`,
  so it can't carry a theme that changes mid-session. `localStorage` is shared across windows and already used at boot
  by `lib/intl/startup-catalog.ts` (precedent for the cache).
- **`app.html`**: one inline ES5 script (the old-WebKit boot guard). `scripts/app-boot-guard.test.ts:27` grabs the FIRST
  `<script>` by regex, so a second script needs both extracted by marker. `pnpm dev` doesn't hot-reload `app.html` edits
  (`lib/utils/DETAILS.md` § Old-WebKit boot guard).
- **Settings**: registry in `lib/settings/definitions/*.ts`, i18n keys only. Rust reads `settings.json` directly
  (`src-tauri/src/settings/`); a key Rust must follow live goes in `store_watch::fresh_key_move` (add a variant), ❌
  never an applier push (#1194). Viewer and queue have no store access (restricted mode), so their theme must arrive
  over IPC, which it does. Dynamic-option selects to copy: `TextEditorSelect.svelte`, `AppChoiceSelect.svelte`.
  `settings.json` may come from another Mac, so a selected file can be absent from the first launch on.
- **Toasts**: `lib/ui/toast/toast-store.svelte.ts`: `addToast(content, { id })` replaces in place; component toasts take
  actions (`ToastActions.svelte`). Opening a file in the user's editor: `lib/text-editor/open-file-in-editor.ts`.
- **Commands**: id in `COMMAND_IDS` (`lib/commands/command-ids.ts`), entry in `sources/*.ts`, handler in
  `routes/(main)/command-handlers/` (compile error if missing), copy in `messages/en/commands.json`.
- **Rust watchers**: `managed_policy/override_watch.rs` is the closest model (folder watch, match by file name because
  FSEvents may report `/private/tmp` for `/tmp`, work off the watcher thread). Debounce with `notify-debouncer-full` 0.7
  (already a dep of `src-tauri` at `Cargo.toml:231` and of `cmdr-viewer`, whose `watcher.rs` uses it).
- **Events and commands**: tauri-specta (`events/`, `lib/ipc/bindings.ts`, `pnpm bindings:regen`), typed wrappers in
  `lib/tauri-commands/` (see `appearance.ts`). Event names follow `-changed` (`settings-changed`). The demo needs an
  answer per new command (`lib/demo/coverage.ts`, `answers.ts`).
- **Font metrics**: ID `family-weight-size`, `'system'` measures as resolved `--font-system` via `paneFontFamily()`
  (`lib/font-metrics/pane-font-size.ts`); consumers `measure-column-widths.ts`, `full-list-utils.ts`, `index.ts`. Rust
  never evicts and preloads every `<data>/font-metrics/{font_id}.bin` (`src-tauri/src/font_metrics/mod.rs`).
- **Contrast checker** (`scripts/check-a11y-contrast/`, Go, check `desktop-svelte-a11y-contrast`, Go tests via
  `scripts-go-tests`): resolves `var()` and `color-mix(in srgb|oklch)` exactly, accent matrix, row-state matrix (with an
  increase-contrast sweep), non-text states, toast states, size tiers. Its model is narrower than the cascade:
  `ParseAppCSS` reads only bare `:root {` blocks (`parser.go:229` `findNextRootBlock`) plus the dark `@media`;
  `VarTable` (`parser.go:29`) has no reduce-transparency, size/date palette, Windows look, or Mica variants; and
  `size_tiers.go:80` validates the rainbow palette only.
- **TOML**: no direct dependency yet; `toml` 1.1.x, `toml_edit`, and `toml_parser` are already in `Cargo.lock` through
  Tauri. `toml`'s spanned de-tables give byte spans (convert to character columns). Verify the latest stable at
  crates.io and run `cargo deny check` before adding (`AGENTS.md` § Dependencies).
- **Golden-file convention**: `CMDR_BLESS_GOLDEN=1` (`cmdr-operations/src/golden_trace_tests.rs`).
- **Check cache fingerprints**: a generated file read by a Rust test must be in `rustEmbeddedInputs`
  (`scripts/check/checks/inputs.go:214`); files read by Svelte tests or the Go checker need the matching input lists, or
  a lane cache-skips a real change. The Go checker's own folder is already fingerprinted by its check
  (`siblingToolInputs`), so files under `scripts/check-a11y-contrast/` need no extra entry.
- **E2E**: the Playwright suite connects to a running app and never launches one (`test/e2e-playwright/CLAUDE.md`), so
  no spec can relaunch to prove launch-time behavior; that's a Vitest boot test's job. The Linux lane is
  `desktop-svelte-e2e-linux` (`e2e-linux.sh --grep` for one spec).
- **Cross-platform checks**: `desktop-rust-clippy-linux`, `desktop-rust-clippy-windows`, `desktop-rust-tests-linux`. A
  Windows watcher is only proven on a real Windows machine (`docs/notes/windows-port/`). `dunce` is already in
  `Cargo.lock` (transitive) for Windows-safe canonical paths. WebView2 honors only alpha 0 or 255 for a native window
  background.
- **Website**: static files in `apps/website/public/` (the `mdm/` files are checked by a Rust `include_str!` test, the
  model for the schema drift test); nginx content types in `apps/website/DETAILS.md`.

## Decisions on the gaps the first draft flagged (lead, David-approved)

1. **`appearance` vs `theme.mode`**: a theme with `appearance = "light"` or `"dark"` locks the Light / Dark / System
   toggle with a "Set by your theme" note; `"system"` leaves the toggle working. One applier decides `setTheme` from
   both, through the existing `settings-applier.ts` path, never a second Rust `set_theme` call that would race it.
2. **Below-16.4 gate**: the capability check (`color-mix(in oklch)`), with copy that names a Safari and macOS update.
   M10 reviews it.
3. **Event name**: `cmdr-theme-changed` (a theme carries fonts too, so not "color"; `-changed` matches the repo). Struct
   `CmdrThemeChanged`. Tauri's own `tauri://theme-changed` (the OS appearance) stays distinct.
4. **`file-type-*` keys**: reserved by the schema, accepted by the parser with an info note ("this key arrives with
   per-type colors"), never applied until #1857.

## Plan-level decisions from the review rounds

- **`background` must be opaque** (a problem otherwise, keeping the last good value): it's the native window fill, and
  WebView2 can't draw a translucent one. Rust composites `pane-background` over `background` before any native fill or
  `opaqueWindowFill` use.
- **The font "not installed" check runs in the frontend**, by a canvas width probe of each named family against its
  generic fallback: real engine resolution on every OS with no `cfg`. It warns only when NO named family in the stack
  resolves. Retro blue's `pane-font` gains `Consolas, 'Cascadia Mono', 'DejaVu Sans Mono'` before `monospace`, a
  deliberate deviation from the spec sketch so Windows and Linux get a real monospace face.
- **A forced `appearance` picks the payload mode itself.** WebKitGTK may not flip `prefers-color-scheme` on `setTheme`,
  so the module, the preboot, and the accent recompute choose by `appearance` when it's `light` or `dark`, and by
  `matchMedia` only for `system`.
- **The problem enum is closed in M1**, host variants included, so bindings don't churn mid-effort. Frontend-only
  problems (the font probe, the contrast probe) are a small TS union the status line renders beside it.

## Round 3 decisions (lead, David-approved where marked)

- **No feature gate.** David holds releases until M12 lands (loud rule above), so nothing hides the half-built feature
  on `custom-themes`; M12 adds the `custom-themes` entry to `feature-status.json` with its release status.
- **A managed policy beats the theme (lead decision).** `theme.active` is policy-settable like other settings (its key
  joins the managed policy catalog, `managed_policy/DETAILS.md`), and Rust reads it through `managed_policy::overlay`,
  never `load_settings`. A policy that pins `appearance.appColor` or `theme.mode` wins over the theme's `accent` or
  `appearance`; the policy's own note replaces "Set by your theme".
- **"No payload for the current mode" means "no theme" everywhere**: the module, the preboot, the native fill, the
  accent source, and the locked-picker notes all treat a one-mode theme in its missing mode exactly like the house look.
- **Theme support starts unknown.** Rust runs no watcher and sets no native fill until the main window's first
  `set_theme_support({ colorMix, forcedColors })`, and it's re-sent whenever forced colors toggle, so Rust's fills
  follow forced colors too.
- **Last good on relaunch**: a selected file missing at startup paints the persisted last good for that file name; the
  house look only when none exists (the synced-from-another-Mac case). Last good is persisted for the current selection
  only. A first read that's broken with no last good treats each failed key as omitted (it derives), and a failed
  `background` falls back to the house value.
- **Appearance applier**: it subscribes to `cmdr-theme-changed` as well as `theme.mode`, and switching away from a
  forcing theme restores `theme.mode`'s choice. The design spec's `AppHandle::set_theme` line now points here.

## Milestones

Dependency graph (`→` means "must be merged into `custom-themes` first"; `∥` means separate worktrees in parallel):

- Wave 1: **M0a** ∥ **M1**.
- Wave 2: **M0b** (→ M0a) ∥ **M3a** (→ M0a).
- Wave 3: **M2** (→ M1, M3a). M0b may still be running.
- Wave 4: **M3b** (→ M0b, M2) ∥ **M4a** (→ M2) ∥ **M9** (→ M2).
- Wave 5: **M4b** (→ M4a) ∥ **M5** (→ M3b, M4a) ∥ **M8** (→ M3b).
- Wave 6: **M6a** (→ M4b, M5).
- Wave 7: **M6b** (→ M6a) ∥ **M7** (→ M6a).
- Then **M10** copy review (→ M6b, M7, M8, M9), **M11** translators (→ M10), **M12** close-out.

Every milestone: start with `git merge worktree-custom-themes` in your own worktree; read
`docs/specs/custom-themes-design.md` and this plan in full; foreground commands only; before each commit
`pnpm check --fast && pnpm check svelte-tests-related`, plus `pnpm check clippy` and the touched Rust tests
(`cargo nextest run …`) if Rust moved; no push, no `pnpm land` (the lead merges). Every added or changed E2E spec runs
for real on macOS (`desktop-e2e-playwright`) and Linux (`e2e-linux.sh --grep <spec>`), with any macOS-only assertion
marked and explained. Report in ≤350 words. Ask yourself "is this solid AND elegant AND documented?" before reporting.

### M0a: the checker models the whole house cascade, and snapshots it (characterize)

- **Scope**: Go only, `scripts/check-a11y-contrast/`. Widen the model to every variant the house cascade has:
  `ParseAppCSS` reads scoped `:root[…]` blocks (not only bare `:root {`), and `VarTable` gains reduce transparency,
  differentiate without color, the size palettes (`rainbow`, `app`, `none`) and date palettes (`app`, `wilting`, `none`,
  incl. dark wilting), the Windows look (`app-controls-windows.css`, light and dark, plus its contrast sheet where it
  sets colors), and Mica (`app-window-material.css`), honoring each selector's real specificity and source order.
  `size_tiers.go` validates every palette, not only rainbow. Then a golden JSON of every themeable color token (the spec
  § Inventory groups, minus the not-themeable list), resolved to RGBA per variant combination the app can show, accent
  at Cmdr gold. A Go test regenerates it in memory and diffs against the committed file (`CMDR_BLESS_GOLDEN=1` rewrites
  it). No extra fingerprinting: `siblingToolInputs` already covers the folder.
- **Intentions**: pin reality before anything moves, so M3b proves parity instead of hoping; and close the gaps where
  the checker passes today only because it never looks (non-rainbow size palettes, the Windows look).
- **Landmines**: widening the model may surface real contrast findings in the house look. Fix them only if trivially
  house-neutral; otherwise list them in the report for the lead, and don't loosen a gate. The resolver composites
  translucent tokens only where it does today; the golden stores RGBA. Keep the regex parser's failure mode loud: an
  unrecognized block that sets `--color-*` fails the run. The golden's shape must let M3a add entries without touching
  existing ones (keyed by token, then variant).
- **Test plan**: fixture tests per newly modeled block shape; golden diff test; a test that an unrecognized color block
  fails.
- **Docs**: `scripts/check-a11y-contrast/README.md` (the modeled variants, the house snapshot).
- **Checks**: `pnpm check scripts-go-tests desktop-svelte-a11y-contrast`, `--fast`.
- **DONE**: golden committed and green; every house variant modeled; no change outside the checker (and any surfaced
  house findings reported).

### M0b: theme layering in the checker

- **Scope**: Go. `ParseThemeCSS` reads a stylesheet's `:root[data-theme]` blocks and their variant blocks under ONE
  documented selector grammar (dark `@media`, `.increase-contrast` both modes, `.differentiate-without-color`,
  `.reduce-transparency`, the palettes, `[data-look='windows']` light and dark, Mica), and a resolver entry point that
  layers "house cascade + theme stylesheet + seeded `--theme-*` inputs" into one token set per variant, with real
  specificity and source order (the theme sheet loads last). Exercise it on fixture stylesheets in `testdata/`;
  `app-theme.css` doesn't exist yet.
- **Intentions**: M3b's parity test and M8's theme tier both call this; build it once.
- **Landmines**: a selector outside the grammar fails loudly (a silent skip is how a variant goes unchecked). The
  fixture must prove the Windows-look trap: a bare `:root[data-theme]` block overriding a Windows-look token wins on
  source order, and a `:root[data-theme][data-look='windows']` block restores it.
- **Test plan**: fixture tests per grammar shape, the Windows-look and Mica precedence cases, an unsupported selector
  failing.
- **Docs**: checker README (the theme selector grammar, layering).
- **Checks**: as M0a.
- **DONE**: layering API tested on fixtures, Windows look and Mica included.

### M1: the `cmdr-theme` crate: key table, parsing, problems

- **Scope**: new crate `crates/cmdr-theme/` (app-free: no `tauri`, `docs/guides/adding-a-crate.md` steps 1–8). Holds:
  the key table (every public key: metadata, 17 core, advanced, pane chrome, the reserved `file-type-*` prefix, fonts;
  per key the `--theme-*` input name, the CSS token it maps to, house default light / dark, value kind, a one-line doc
  string); the strict color grammar (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()` / `rgba()`, `transparent`, `"system"` for
  `accent` only), canonicalized to `#rrggbbaa`, with `background` required opaque; the font stack grammar (quoted names
  and generic families only, re-quoted on output; `url(`, `local(`, `@font-face`, and CSS punctuation rejected); numeric
  ranges; TOML parsing with spans; the merge (top level, then `[light]` / `[dark]`; fonts and metadata top level only);
  `extends` (built-in ids only, no chains). Problems as ONE closed typed enum with line, column (characters, not bytes),
  and data, host variants included so bindings never churn later: parse-level (`UnknownKey { key, suggestion }`,
  `BadColor`, `MustBeOpaque`, `OutOfRange`, `NotAllowedInSection`, `UnknownBuiltIn`, `ReservedKey`, `SyntaxProblem`) and
  file-level, which the host emits (`EmptyFile`, `TooLarge`, `NotText`, `FileMissing`, `FileRenamed { new_name }`,
  `MissingAtStartup`, `FolderMissing`, `TooManyFiles`). Parsing reports per key whether it applied or failed, so the
  host can keep a failed key's last good value. The two built-ins as TOML files in the crate (`include_str!`), ids
  `retro-blue` and `classic-gray`, Retro blue's `pane-font` widened per § Plan-level decisions.
- **Intentions**: everything about a theme that isn't contrast math or I/O, pure and fast to test. The table is THE
  source the schema, starter, docs, Go checker, and frontend derive from. Font availability is the frontend's (§
  Plan-level decisions), so the crate never asks the OS.
- **Landmines**: line and column point at the VALUE for a bad value and at the KEY for an unknown key, and count
  characters (a key after an emoji comment must not drift). A `[light.foo]` sub-table or a dotted key is a problem, not
  a panic. Did-you-mean uses edit distance over the table (≤2, plus prefix), and never suggests a key that's invalid in
  that section (fonts inside `[dark]`). Built-ins parse with zero problems (test). Strings from the file (keys, values)
  are data: the type carries them raw, and only the frontend renders them, as text.
- **Test plan**: table-driven unit tests per grammar rule and parse-level variant (including multibyte columns,
  translucent `background`, and injection attempts like `"Arial; } body { display:none"`); property tests (`proptest` if
  already in the workspace, else generated cases) that parsing never panics on arbitrary input; merge and `extends`
  precedence tests. Host variants get their tests in M4a and M4b.
- **Docs**: crate `CLAUDE.md` + `DETAILS.md`; `AGENTS.md` § File structure `crates/` list; `docs/architecture.md` §
  Workspace crates (app-free list plus a bullet); `index-crate-isolation` entries.
- **Checks**: `cargo nextest run -p cmdr-theme`,
  `pnpm check clippy index-crate-isolation workspace-member-coverage desktop-rust-cargo-deny`,
  `pnpm check module-cycles` once before reporting, `--fast`.
- **DONE**: crate merged, built-ins parse clean, the problem enum closed, every parse-level variant tested.

### M3a: house-valued alias tokens (characterize the new surfaces)

- **Scope**: new alias tokens in `app.css`, each equal to the house token it stands for: `--color-cursor-fg` (unset by
  default; rows read it only when set), pane chrome (`--color-pane-header-bg` / `-fg`, `--color-pane-footer-bg` / `-fg`,
  `--color-function-keys-bg` / `-fg`), and any other token a public key maps to that doesn't exist yet. Point the
  components that render those surfaces at them (`FullListHeader.svelte`, the selection-info footer, the function-key
  bar, row CSS for `cursor-fg`), and `volume-tint.svelte.ts` at the pane base token. Re-bless M0a's golden: new entries
  only.
- **Intentions**: every CSS token the key table names exists with its house value before M2's defaults test runs, and
  the component switch is proven pixel-neutral on its own, apart from any formula.
- **Landmines**: an alias must resolve identically in every variant (a variant block that re-points the source token
  must reach the alias too, so define aliases as `var(<source>)`, never a copied hex). Stylelint rejects undefined vars.
  The volume tint mixes into the pane base: check both tinted and untinted panes.
- **Test plan**: the golden diff shows only added entries, each equal to its source token in every variant; existing
  component tests green.
- **Docs**: `docs/design-system.md` § Color (the new tokens), the touched components' `C+D.md`.
- **Checks**: `pnpm check desktop-svelte-a11y-contrast scripts-go-tests desktop-svelte-stylelint`, `--fast`,
  `svelte-tests-related`.
- **DONE**: existing golden entries unchanged; each new alias equals its source in every variant.

### M2: completion, payload, schema, starter, and generated artifacts

- **Scope**: in `cmdr-theme`: core completion (fill every core input the theme left out with the house core value; then
  the contrast picks per spec § Shape 5: `cursor-text` for an opaque `cursor`, `selection-cursor-text`, toast glyph, the
  AA-seeking `*-text` status steps, the 3:1 bump for `control-border` / `field-border`); `pane-background` composited
  over `background` for native-fill use; the per-mode payload type (`specta`-ready, serde camelCase): completed inputs
  as canonical `#rrggbbaa`, explicit advanced keys, fonts, `appearance`, per-key applied/failed status, and problems;
  WCAG math (relative luminance, ratio, sRGB mix) as one module. Generators, each output committed with a drift test
  that regenerates and diffs (`CMDR_BLESS_GOLDEN=1` rewrites): `apps/website/public/theme.schema.json` (draft 2020-12,
  flat keys, `[light]` / `[dark]` objects, the `file-type-*` pattern reserved, descriptions from the table); the website
  reference data export (M9); `scripts/check-a11y-contrast/testdata/builtin-themes.resolved.json` (house, each built-in,
  and the M8 synthetic edge themes, per mode, completed inputs); and ONE desktop-side key file,
  `apps/desktop/src/lib/theme/theme-keys.generated.json` (key, `--theme-*` name, CSS token, kind, color or font), which
  is the frontend's only source of key names. The starter renderer (§ Agreed UX: core active, advanced commented,
  `accent` commented `"system"` unless set, mode sections when the modes differ, `#:schema` first). Fingerprints: every
  generated file a Rust test reads goes in `rustEmbeddedInputs`, and the desktop key file in the Svelte check inputs.
  Plus the defaults test: every house default in the key table equals M0a's golden (as extended by M3a) for its token.
- **Intentions**: Rust does only the contrast math CSS can't on the 15.4 floor; everything else derives in CSS. The
  completed payload is what the frontend writes and what the Go checker seeds, so CI checks exactly what users get. No
  app reads another app's files: the desktop has its own generated copy.
- **Landmines**: contrast picks run on COMPOSITED colors: a translucent `cursor` (the house 20% accent) is composited
  over `pane-background` before any ratio, and "opaque" means alpha 1. The status `*-text` step targets 4.5:1 against
  the tint (`error-bg` is itself a mix): keep the mix percentages in ONE Rust constant list that M3b's CSS mirrors,
  cross-tested in M3b. `accent` absent or `"system"` means the payload carries no accent; `accent-color.ts` decides. A
  one-mode theme (only `[light]`) yields no dark payload: the frontend falls back to the house in dark (spec decision
  5). Schema descriptions and starter comments are user-facing copy: write them to `docs/style-guide.md` (M10 reviews).
- **Test plan**: property tests that every completed pick reaches its target ratio for random cores (spec § Contrast 3);
  unit tests per completion rule; drift tests for every committed generated file; the starter round-trips for the house,
  each built-in, and a one-mode theme (parse the rendered starter: zero problems, identical values); the
  defaults-vs-golden test.
- **Docs**: crate `DETAILS.md` (completion rules, why only these in Rust, generator outputs); website `DETAILS.md` (the
  schema file).
- **Checks**: as M1, plus `scripts-go-tests` (input-fingerprint tests).
- **DONE**: payload type stable; generated files committed with drift tests and fingerprinted; property and defaults
  tests green.

### M3b: `app-theme.css` and parity

- **Scope**: `apps/desktop/src/app-theme.css`, loaded after `app.css` by `routes/+layout.svelte` (same mechanism as
  `app-field.css`, never `@import`). Every themeable token from the spec's § How each semantic group derives, scoped to
  `:root[data-theme]`, as `var(--theme-<explicit>, color-mix(… core inputs …))`; its own variant blocks in M0b's
  grammar: dark, increase contrast both modes, differentiate without color, reduce transparency, size and date palettes,
  and `[data-look='windows']` light and dark plus Mica for every token both a theme and those sheets set (decide per
  token: a Windows-look control token stays the Windows look's; a surface or text token takes the theme). Wire the Go
  parity test: M0b's layering API, seeded from `builtin-themes.resolved.json`'s house entry, reproduces the golden
  EXACTLY, for every variant including the Windows look and Mica: a formula that misses its hand-tuned house value is
  wrapped in a house anchor (lead decision below). Cross-test that M2's Rust mix constants equal the CSS percentages.
  Add `app-theme.css` to the Svelte check inputs.
- **Intentions**: the formulas are readable CSS next to the house values; a one-line theme shifts nothing else, on macOS
  or Windows.
- **Landmines**: the specificity traps above, per variant block. `--glass-rgb` is a triplet, not a color: under a theme
  re-point `--color-bg-glass` to `surface` with the tint alpha rather than synthesizing a triplet. Reduce transparency
  re-points must stay `var()`s. Don't theme the not-themeable list (tags, volume tint swatches, `apple-*`, `cmdr-gold`,
  checkerboard, shadows, native controls, menus). Diff tokens must not go near red. Size rainbow under a theme uses the
  dark recipe in both modes. No transitions may animate a theme switch (M5 suppresses them while applying). If a token
  can't land on the house value, anchor it: ❌ no tolerance, ❌ no per-token exception.
- **Test plan**: parity test (Go) green for every variant; the existing gate green; stylelint (undefined `var()`s fail);
  a Vitest that `app-theme.css` declares a token for every COLOR key in `theme-keys.generated.json` that maps to a CSS
  token (fonts excluded, never a TS list, never a file from another app); the Rust/CSS mix cross-test.
- **Docs**: `docs/design-system.md` § Color (the theme layer: inputs, derived sheet, house untouched, the variant
  blocks, how to add a themeable token), `apps/desktop/src/DETAILS.md` (global CSS load order).
- **Checks**: `pnpm check desktop-svelte-a11y-contrast scripts-go-tests desktop-svelte-stylelint`, `--fast`,
  `svelte-tests-related`.
- **House anchors (lead decision, M3b)**: completion writes a token's house value as its `--theme-house-<id>` input
  while every input the token's formula reads equals the house's; the sheet reads `var(--theme-house-<id>, <formula>)`.
  Why: the house hexes are hand-tuned (status texts, toasts, the Rainbow and Wilting light palettes, increase-contrast
  diff hexes, `highlight-active`), no sane mix reproduces them, and anchoring makes parity exact while a one-line theme
  moves only what reads that line. The table is generated from the sheet and the house snapshot by the contrast checker,
  never hand-kept (`crates/cmdr-theme/DETAILS.md` § House anchors).
- **DONE**: parity exact across all variants; golden unchanged.

### M4a: the Rust host: reading, last good, commands, event

- **Scope**: `src-tauri/src/themes/`. The themes folder (`<data>/themes`, from `config::resolved_app_data_dir`).
  Selection: the `theme.active` setting (`"cmdr"` default, a built-in id, or `"file:<bare file name>.toml"`): its
  registry entry (`definitions/appearance.ts`, i18n keys, no UI row; M6a renders it), its managed-policy catalog entry,
  and Rust's read through `managed_policy::overlay` with a new `FreshKeyMove` variant. With policy pinning
  `appearance.appColor` or `theme.mode`, the payload marks the theme's `accent` / `appearance` as overridden. A `file:`
  value is a bare file name only: reject separators and `..`; canonicalize BOTH the candidate and the themes folder
  (with `dunce` on Windows, so `\\?\` prefixes don't break the comparison; macOS `/tmp` vs `/private/tmp` as in
  `override_watch.rs`) and require containment, unless the entry is a symlink the user placed there (then follow it).
  Names compare as the listing spells them; the `.toml` extension and name matching are case-insensitive on macOS and
  Windows. Safe reads: regular files only, 256 KB cap, UTF-8 only (`EmptyFile` / `TooLarge` / `NotText`, each keeping
  the last good payload); a Windows sharing violation or a half-written file is transient: retry once after the debounce
  before reporting. Last good: the newest payload that applied for the CURRENT selection, in memory AND persisted to
  `<data>/themes-last-good.json` (atomic write, keyed by the selection's file name), so a relaunch with a now-broken or
  missing file paints it; a key that fails keeps its last good value. A first read that's broken with no last good
  treats each failed key as omitted (it derives), and a failed `background` takes the house value. Listing: built-ins,
  the house look, and up to 200 `*.toml` files (sorted, `name` from the TOML, a disambiguating file name on duplicates,
  `TooManyFiles` past the cap), parse status per file. Commands (all `async`, file work in `spawn_blocking`):
  `get_active_theme` (the current payload), `list_themes`, `reload_theme`, `create_starter_theme` (writes
  `<data>/themes/<unique name>.toml` via temp + rename, never over an existing file, returns the path),
  `open_themes_folder`, `set_theme_support({ colorMix, forcedColors })` (starts unknown: no watcher and no native fill
  until the first report; no `colorMix` stops and blocks the watcher; forced colors suspend native fills), and
  `set_window_material(label, opaque)` (the opener's report). The `cmdr-theme-changed` event (`CmdrThemeChanged`) to
  every window. Native fill: the opener sets the CREATION fill (M5); on every later apply, Rust sets the opaque
  `background` (current mode) on windows flagged opaque only: the main window, `viewer-*`, `compare-*`, `shortcuts`, and
  a glass window only when it opened opaque; a theme with no payload for the current mode means no theme fill (the house
  fill). States without a file: an unknown built-in id (`UnknownBuiltIn`), a file absent at startup
  (`MissingAtStartup`), or no folder (`FolderMissing`) give a status-line problem, no toast, no watcher, and the
  persisted last good for that file name if one exists, else the house look (the `settings.json`-synced-from-another-Mac
  case). This milestone adds the Rust commands, `pnpm bindings:regen`, and the demo answers only; the TS wrappers come
  with their first caller in M5 (knip flags uncalled exports).
- **Intentions**: Rust is the single source of the applied theme; windows, including restricted ones (viewer, queue),
  read it over IPC. Nothing polls. Each window's fill has one owner at a time: the opener at creation, Rust after.
- **Landmines**: the persisted last-good file is cache, not truth: on a key-table change it may hold unknown keys, so
  re-validate it through the crate on load and drop what doesn't pass. If a settings test insists every registry entry
  renders a row, add a minimal row now rather than an exemption (`custom-themes` needn't be shippable). `CMDR_DATA_DIR`
  must isolate dev and E2E instances. Never block the main thread on a slow disk.
- **Test plan**: unit tests for name validation (separators, `..`, symlinks in and out of the folder, a `/tmp` themes
  folder on macOS, a `\\?\` path on Windows via `dunce`, case variants of the name and extension), safe-read limits, the
  transient-retry path, unique-name picking, duplicate-name listing, the file cap, last-good merge per key, persistence
  round-trip and re-validation (current selection only), a broken first read with no last good, startup-missing with and
  without a last good, the unknown-built-in state, unknown support (no watcher, no fill), forced colors suspending
  fills, policy overriding `accent` / `appearance`, the opaque-window filter and the creation-to-Rust hand-off.
- **Docs**: `src-tauri/src/themes/CLAUDE.md` + `DETAILS.md`; `docs/architecture.md` (backend map entry);
  `src-tauri/src/settings/DETAILS.md` § Fresh-read keys.
- **Checks**: `cargo nextest run` for `themes` and `settings`,
  `pnpm check clippy desktop-rust-clippy-linux desktop-rust-clippy-windows`, `--fast`, `svelte-tests-related` (bindings,
  demo).
- **DONE**: payload, listing, starter, and last good answer over IPC; no fill on a glass window.

### M4b: the watcher

- **Scope**: in `src-tauri/src/themes/`: a non-recursive watch on the themes folder with `notify-debouncer-full` (~150
  ms), started only while a `file:` theme is selected and themes are supported, stopped on every switch away and on
  quit. Events match by file name, case-insensitively on macOS and Windows (pattern:
  `managed_policy/override_watch.rs`). A symlinked selected file also watches the target's parent folder,
  non-recursively. An overflow or rescan event with no paths (FSEvents `MustScanSubDirs`, inotify `IN_Q_OVERFLOW`, a
  `ReadDirectoryChangesW` overflow) means "re-stat the selected file". After each debounce, re-stat the selected path:
  present → read and apply (M4a's pipeline); absent → wait a ~1 s grace and re-stat before calling it gone (vim with
  `backupcopy=no` renames the original away and writes a new one). Gone mid-session → keep the last good theme painted
  and emit `FileMissing` (toast-worthy); a Finder rename (the old name gone, a new `.toml` appeared in the same burst) →
  `FileRenamed { new_name }`, status line only, no auto-follow. On app reactivation (wake from sleep, app focus after a
  while away) re-stat the selected file once, since events can be lost across sleep.
- **Intentions**: an author saves in any editor and the theme follows with Settings closed, without false "gone" alarms.
  Idle cost stays near zero (the vendored `notify` sleeps between events).
- **Landmines**: the debouncer's callback runs on its own thread: parse off it. No watcher leak across selects (test). A
  save burst (temp write, rename, attribute change) yields exactly one reload. The folder may not exist when a file
  theme is selected from a synced `settings.json`: no watcher then (M4a's state), and selecting it again after the
  folder appears starts one.
- **Test plan**: integration tests in a temp data dir: a temp + rename save is one event; an in-place write is one
  event; delete-then-recreate within the grace is a reload, not a "gone"; delete past the grace is `FileMissing`; a
  rename is `FileRenamed`; a symlink target edit reloads; a synthesized overflow event re-stats; a case-variant event
  name matches on macOS; a reactivation re-stats once; start and stop follow the selection and `set_theme_support`
  reporting no `color-mix()`. They run in `desktop-rust-tests-linux` too; Windows is covered only by a real-Windows run
  (`docs/notes/windows-port/`), noted in `DETAILS.md`.
- **Docs**: `themes/DETAILS.md` (watcher lifecycle, grace, symlinks, overflow, per-OS coverage).
- **Checks**: as M4a, plus `desktop-rust-tests-linux`.
- **DONE**: watcher proven to follow every save shape and to start and stop with the selection.

### M5: the frontend theme module and no-flash boot

- **Scope**: `apps/desktop/src/lib/theme/` (`theme.ts` apply + listen, `theme-cache.ts`, `CLAUDE.md` + `DETAILS.md`),
  plus the TS wrappers for M4a's commands and event in `lib/tauri-commands/`. On init: report `hasColorMix()` and forced
  colors to Rust (`set_theme_support`, main window only, re-sent whenever forced colors toggle), read the payload,
  re-validate each value against the narrow grammar, write `--theme-*` inline on `:root` (names from
  `theme-keys.generated.json` or the payload, never a TS list) and set `data-theme`, follow `cmdr-theme-changed`, and
  drop everything while `(forced-colors: active)` matches (live, frontend only) or `hasColorMix()` is false. Mode pick:
  by `appearance` when it's `light` or `dark`, else by `prefers-color-scheme`, re-picked on change with no IPC. Apply in
  ONE synchronous pass: suppress transitions (a root class), write every property with no style reads in between, then
  read computed styles (accent, probe) after. Init from the ROOT `routes/+layout.svelte` so every window gets it, and
  extend `window-route-coverage.test.ts` to pin that. `accent-color.ts` takes the theme as its first source (theme
  accent, then the setting); under a theme its field and text colors for `textSelectionFill` come from the payload's
  concrete `background` / `text` (`fieldColors()` accepts only `#rrggbb` and would silently use house values), and its
  dark/light decision follows the same mode pick; on the first apply and every scheme flip, the theme module writes
  first, then triggers the accent recompute. A theme with no payload for the current mode is "no theme" for the module,
  the preboot, the opener fill, and the accent source. Appearance: one applier decides `setTheme` from `theme.mode`, the
  theme's `appearance` (§ Decisions 1), and any managed-policy pin (policy wins); it subscribes to `cmdr-theme-changed`
  as well as `theme.mode`, and switching away from a forcing theme restores `theme.mode`'s choice. The cache: the MAIN
  window alone writes it, on every apply: the applied (last good) payload for both modes plus `appearance` in
  `localStorage` (versioned key); it's cleared when the house look is selected, and forced colors never clear it (they
  only stop applying it). The preboot: a second inline ES5 `<script>` in `app.html` that reads the cache, checks
  `CSS.supports('color', 'color-mix(in oklch, red, blue)')` and `matchMedia('(forced-colors: active)')`, picks the mode
  the same way, re-validates each value, and writes the `--theme-*` properties and `data-theme`. Window openers set the
  creation fill (the theme's opaque `background` for opaque windows and the `opaqueWindowFill` fallback) and report
  their material to Rust (`set_window_material`).
- **Intentions**: the payload is the truth, the cache only avoids a flash; a stale cache is corrected within one IPC
  round-trip.
- **Landmines**: `lib/utils/DETAILS.md` § Old-WebKit boot guard: ES5 only; `app-boot-guard.test.ts` grabs the first
  `<script>`, so extract both scripts by a marker comment and sweep both; `pnpm dev` won't hot-reload `app.html`. The
  preboot never throws on a corrupt cache (try / catch, ignore). The demo has no Rust: its answer is "no theme", and
  `cmdr/demo-isolation` forbids `if (demo)` branches. Restricted windows have no store: never read the setting there,
  only the payload, and their capability files stay unchanged. Don't write a semantic token inline. Scheme flips must
  not wait for IPC. No theme can be selected from the UI yet (M6a), so this milestone's proof is unit-level.
- **Test plan**: Vitest for apply / clear / per-mode re-pick / forced `appearance` ignoring `matchMedia` / forced colors
  / old-WebKit off / rejected values (`url(`, `;`) / accent recompute after the first apply and after a flip, in that
  order / `fieldColors` under a theme / a one-mode theme in its missing mode acting as no theme / the appearance applier
  (policy pin wins, switching away restores `theme.mode`) / only the main window writing the cache, and forced colors
  leaving it intact; a Vitest that after an apply every inline property on `:root` the module wrote is a `--theme-*` or
  font token (Invariant 3); a test that the restricted windows' capability files are unchanged (Invariant 15); the boot
  test over the preboot with the cache present (asserting `--theme-*` and `data-theme` are set synchronously, which is
  the no-flash proof at launch and on a child window open), absent, corrupt, malicious, and below 16.4.
- **Docs**: `lib/theme/CLAUDE.md` + `DETAILS.md`; `lib/utils/DETAILS.md` (the second boot script); `src/DETAILS.md`
  (window creation fill); `docs/architecture.md` frontend entry; `accent-color.ts` doc comment.
- **Checks**: `--fast`, `svelte-tests-related`, `desktop-svelte-stylelint`.
- **DONE**: the module and preboot apply a payload correctly in unit and boot tests; no house-color frame is possible
  when the cache holds a theme.

### M6a: Settings, the author feedback loop, and the theme E2E

- **Scope**: the `theme.active` row (its registry entry landed in M4a; add `keywordsKey`). Settings > Appearance: the
  theme dropdown (house, built-ins, user files with duplicates disambiguated, "Open themes folder"; dynamic options,
  pattern `TextEditorSelect.svelte`; disabled with the below-16.4 note when unsupported, worded per platform via
  `hasCapability` / platform variants), "Create starter theme" (writes, opens via `openFileInEditor`, selects), the
  quiet status line (`role="status"`) rendering EVERY problem variant (Rust's closed enum plus the frontend union, the
  font and contrast-probe ones included, even before M6b and M7 produce them; M6a DEFINES that frontend union in
  `lib/theme/`: font-not-installed with the stack, contrast pair with ratio and TOML keys, and M6b and M7 only produce
  values of it), "line 12, column 5", did-you-mean; the App color picker and the Light / Dark / System toggle locked
  with "Set by your theme" when the theme sets `accent` or a forcing `appearance` (`aria-disabled` plus
  `aria-describedby` pointing at the note, focusable), except where a managed policy pins them: then the policy's own
  note shows instead, and a one-mode theme in its missing mode shows no "Set by your theme"; MCP `set_setting` on a
  theme-locked `appearance.appColor` or `theme.mode` says so in its tool response; the one-mode note (spec decision 5).
  The single toast (stable `id`, updated in place on each save, keyboard-reachable "Open file" action, cleared on a
  clean save and on switching away). The `view.reloadTheme` command: id, `sources/*.ts` entry, handler, copy; with no
  file theme selected it says so. E2E: a global `afterEach` that resets `theme.active` and empties the instance's themes
  folder; a spec that selects Retro blue and asserts the computed `--color-bg-primary` in the main window and in a newly
  opened viewer; a spec that writes a theme file into the instance's themes folder, CLOSES Settings, selects the file,
  saves a typo, sees the toast with did-you-mean, fixes it, sees it clear.
- **Intentions**: an author edits in their editor and watches Cmdr; Settings is for detail, the toast for "your last
  save has a problem on line 12". Owning every variant's rendering here keeps M6b and M7 out of these files.
- **Landmines**: problems render through components with text interpolation, ❌ never `{@html}` (a key or value is
  user-file text). The dropdown's "Open themes folder" is an action: if the `Select` primitive can't hold a non-value
  item cleanly, put a button beside the dropdown and say so in the report. One toast id for the whole loop. The toast
  shows in the main window only. Copy per `docs/style-guide.md`: no "error" or "failed"; key names in `<code>`; line
  numbers as numerals. A missing selected file at startup: status line only; mid-session: toast plus status line.
- **Test plan**: component tests (dropdown options and disabled state, locked pickers with notes and ARIA, the policy
  note winning over "Set by your theme", the MCP tool response on a locked setting, status line for each problem
  variant, a key containing `<img src=x onerror=…>` rendering as text), a11y tests for new rows (`sections.a11y.test.ts`
  pattern), toast keyboard reachability, command registry tests; the two E2E specs on macOS and Linux.
- **Docs**: `lib/settings/sections/DETAILS.md`, `lib/theme/DETAILS.md` (the feedback loop).
- **Checks**: `--fast`, `svelte-tests-related`, `desktop-e2e-playwright` and `e2e-linux.sh --grep` for the new specs,
  `desktop-i18n-source`.
- **DONE**: the full author loop works end to end with Settings closed, on macOS and Linux.

### M6b: the runtime contrast probe (design guard 4)

- **Scope**: after each apply, `lib/theme/` probes the critical pairs on REAL elements (pane text, muted text, cursor
  text, selection text on each row state, error text, control border) via computed `color` / `background-color` (custom
  properties return unresolved `color-mix()` strings, so never read `--color-*`), composites over the real ancestor
  background, and produces contrast problems with the TOML keys involved, which M6a's status line already renders. The
  theme still applies (user themes only warn).
- **Intentions**: user themes get the same AA feedback the built-ins get in CI, without blocking.
- **Landmines**: probe off the critical path (idle callback after paint), once per apply, in the main window only, after
  the batched write; rows may be virtualized or absent, so probe stand-in elements or skip with a note, never a false
  pass. Key-to-pair attribution comes from the key table, not string matching.
- **Test plan**: Vitest with a stubbed computed-style source (pass, fail, missing elements); one E2E assertion that a
  low-contrast theme shows a probe note (macOS and Linux).
- **Docs**: `lib/theme/DETAILS.md` § contrast probe.
- **Checks**: `--fast`, `svelte-tests-related`, the E2E spec on both lanes.
- **DONE**: a low-contrast user theme lists its failing pairs with lines; built-ins list none.

### M7: fonts

- **Scope**: theme fonts per spec § Public theme keys (fonts): `font` → `--font-system`, `pane-font` → new `--font-pane`
  (default `var(--font-system)`), `pane-font-size` → `--font-size-pane` in rem (the Text size slider still scales it),
  `pane-font-weight` → new `--font-weight-pane` (default 400), `mono-font` → `--font-mono`, written in M5's batched
  pass. `FullList` / `BriefList` render in `--font-pane`; `paneFontFamily()` reads `--font-pane`. The font metrics ID
  becomes `system` for the house stack, else a short stable hash of a RESOLVED-font fingerprint (canvas widths of a
  probe string in the stack, plus the stack), so installing or removing a font changes the ID; its weight part reads
  `--font-weight-pane`. On a theme change, prune `<data>/font-metrics/*.bin` files whose ID is neither a house ID nor
  the current one. The availability check (§ Plan-level decisions: canvas probe per named family against its generic
  fallback, warn only when none resolves) produces the font problem M6a's status line already renders.
- **Intentions**: a monospace pane gets its own measured widths, or Brief mode cuts names; hashed IDs don't pile up on
  disk; and a font change on the system can't serve stale widths.
- **Landmines**: "house stack" means the resolved stack equals the ACTIVE platform look's `--font-system` (Segoe UI
  under the Windows look), NOT "no `pane-font` key": a theme setting only `font` changes the pane too, so it hashes.
  `parseFontId` can't recover a family from a hash: pass the resolved stack alongside, as it already does. Keep
  `ensureFontMetricsLoaded`'s same-tick registration (`lib/font-metrics/CLAUDE.md`). Pruning must not race a measure in
  flight for the current ID, and must drop the entries from Rust's in-memory cache too. The Windows look sets 12 px; a
  theme's size overrides both looks. Fonts are top level only: the cache carries them once. The probe runs in the main
  window only, once per theme change.
- **Test plan**: font ID tests (house per look → `system`, theme → hash, a changed fingerprint → new hash, weight part),
  prune tests (keeps house and current, removes the rest, skips in-flight), the availability probe with stubbed widths
  (one family resolves → no warning; none → warning), metrics re-measure once per theme change, not once per window; a
  measured check that applying Retro blue on a 10,000+ row folder in Full and Brief modes costs one re-measure and no
  long main-thread task, with numbers in the report.
- **Docs**: `lib/font-metrics/CLAUDE.md` (ID format and pruning must-know) + `DETAILS.md`; `src-tauri/src/font_metrics/`
  docs; `docs/design-system.md` § Typography.
- **Checks**: `--fast`, `svelte-tests-related`, `cargo nextest run` for `font_metrics`,
  `pnpm check clippy desktop-rust-clippy-linux`.
- **DONE**: Retro blue's pane renders in a monospace face with correct Brief widths on each OS, and the metrics folder
  holds only house and current IDs.

### M8: the theme tier in the contrast checker

- **Scope**: Go: for each theme in `builtin-themes.resolved.json`, seed `--theme-*`, layer `app-theme.css` (M0b's API),
  and run the same matrices as the house look (row-state matrix, non-text states, toast states, every size palette, the
  accent matrix where the theme leaves `accent` unset) in each mode the theme supports, under increase contrast, and
  under the Windows look. The edge sweep: the synthetic themes M2 generates (pure black and white, saturated navy, light
  text on a dark canvas in light mode) through the formulas. Fix failures by changing the built-in TOMLs or the
  formulas, never by exempting.
- **Intentions**: spec decision 10: built-ins at strict AA in CI; the sweep catches formulas that only work near the
  house.
- **Landmines**: Retro blue is `appearance = "dark"`: check dark only, and say so in the report line. The violation line
  names the theme (`theme=retro-blue`). Synthetic themes go through Rust completion (M2's generator), not hand-written
  Go. A fix to a built-in TOML or a formula re-blesses M2's generated files and must keep M3b's parity green.
- **Test plan**: Go tests with a deliberately failing fixture theme; the check green on both built-ins and the sweep.
- **Docs**: checker README (theme tier).
- **Checks**: `pnpm check desktop-svelte-a11y-contrast scripts-go-tests`, `cargo nextest run -p cmdr-theme`,
  `pnpm check clippy`, `--fast`.
- **DONE**: both built-ins pass every matrix in CI, with parity still green.

### M8b: component pairs gated under themes, and panes colored apart (lead-added)

- **Scope**: M8 measured the rule walker's component pairs under themes without gating them (170 of 4,720 under AA). Fix
  each at the root and gate them like the house look's; add `--color-pane-text-muted` and a "dark panes in a light
  chrome" edge theme, and make both pass.
- **What was wrong, and the fixes**:
  - `accent-color.ts` darkened `--color-accent-text` by the SCHEME, so a dark canvas in light mode got dark link text:
    it now picks by the canvas (the field color), mirrored in the checker's `setRuntimeAccent`.
  - Status texts were stepped to AA on the 6% `-bg` tint only, while components lay them on 7–22% tints and solid tints
    on the surface: completion now steps each on the tint it reads worst on (`status_text_backdrop`).
  - The Windows look's WinUI tokens are fixed per OS mode, so a dark canvas in light mode got light-mode ink: under a
    theme the menu bar's titles and fills and the danger button take theme tokens (lead decision (a); a small WinUI
    drift, documented in the sheet and `cmdr-theme/DETAILS.md`); the `appearance` doc line asks a dark theme to say so.
    The checker composites the command menu's rows over the menu surface (`translucentBackdrops`).
  - The transfer tree's focused cursor ignored a theme's cursor text; built-in values tuned (Classic gray's light red
    and dark muted text, Retro blue's muted cyan), and the edge themes' muted text raised to the house dark's.
  - `--color-pane-text-muted` (house: `var(--color-text-secondary)`, so the house look doesn't move) with its sheet
    formula; Full's muted cells and None-palette tiers read it; the row matrix's muted role runs for themes only (#1872
    owns the house values).
- **Dark panes in a light chrome (lead decision (a), done)**: the `edge-dark-panes-in-a-light-chrome` edge theme failed
  ~1,300 pane-row pairs, because tokens shared by panes and chrome derived from chrome inputs and one `selection-text`
  can't read on both a dark pane and the light viewer. Now it's in the gated sweep and passes:
  - House-aliased pane twins (`--color-pane-text-quiet`, `-cursor-inactive`, `-stripe`, `-accent-pop`,
    `-control-border`), whose sheet formulas read the pane's text and canvas (`app-theme.css`'s header has the rule);
    the cursor hairlines, the pane-only selection reds, and the marked size tiers read the pane too
    (`docs/design-system.md` § Pane surfaces).
  - Two reds in completion: `selection-text` is the panes' (house-filled from the pane canvas's mode), and the derived
    `window-selection-text` paints the viewer's `--color-viewer-selection-fg`; plus `pane-contrast-ink`, and
    `pane-text-muted` stepped by the pane canvas's mode (a quarter was too dim on a dark pane's accent wash)
    (`crates/cmdr-theme/DETAILS.md` § Completion).
  - The checker's row matrix and row marks read the twins (README § Theme tier).
- **Checks**: `desktop-svelte-a11y-contrast` (all pairs gated, green), `scripts-go-tests`, `scripts-go-deadcode`,
  `desktop-svelte-stylelint`, `svelte-tests-related`, `cargo nextest run -p cmdr-theme`, `clippy`, `--fast`.

### M9: the published schema and reference

- **Scope**: `apps/website`: serve `theme.schema.json` with `application/schema+json` (nginx, per `DETAILS.md`); a
  themes reference page rendered by an Astro page from M2's data export; an `llms.txt` entry if the site lists docs
  there.
- **Intentions**: Taplo users get completion; humans get one page that can't drift from the table.
- **Landmines**: the website speaks product-first (no "I" or "we"); built-in descriptions say "inspired by" only (spec
  decision 11). The page's prose is copy M10 reviews before it ships.
- **Test plan**: website build; the data export's drift test (M2) covers content.
- **Docs**: `apps/website/DETAILS.md`.
- **Checks**: the website lanes `pnpm check website` scopes to, `--fast`.
- **DONE**: the schema URL resolves on a website build; the page renders every key.

### M10: copy review

- **Scope**: a fresh agent reads every new user-facing string from this effort against `docs/style-guide.md` and the
  writing rules in `AGENTS.md` § Writing voice, and fixes them in place: Settings rows, notes (the per-platform
  below-16.4 note included, § Decisions 2), and the status line; toasts and the "Reload theme" command; every problem
  message (all variants, with real line, column, and did-you-mean data); the starter theme's comments; the JSON Schema
  descriptions and the key table's doc strings they come from; the built-ins' names and descriptions; the website
  reference page. It also checks each `@key` description gives a translator enough context.
- **Intentions**: David won't review this copy, so this milestone is the review. Friendly, concise, conversational,
  actionable; never "error" or "failed"; sentence case; no em dashes.
- **Landmines**: a change to a doc string in the key table regenerates the schema, the starter, and both data exports:
  re-bless all generated files in the same commit. Change English only.
- **Test plan**: the drift tests and i18n checks stay green.
- **Checks**: `--fast`, `svelte-tests-related`, `desktop-i18n-source`, `cargo nextest run -p cmdr-theme`.
- **DONE**: every new string read and fixed or kept on purpose; the report lists notable rewrites.

### M11: translator pass

- **Scope**: every new `@key` from this effort, M4a–M10 (settings, commands, toast, problems), per
  `docs/guides/i18n-translation.md` and `docs/i18n/`. Pilot one language first (`docs/guides/multi-agent-refactors.md` §
  Fan-out sweeps).
- **DONE**: `desktop-i18n-catalogs` green across all 17 catalogs.

### M12: close-out

- **Scope**: an adversarial conformance review agent against § Invariants below and the spec's § Decisions; a docs-audit
  agent that reads every commit body and verifies each touched `CLAUDE.md` / `DETAILS.md`, `docs/design-system.md`, and
  `docs/architecture.md`; a milestone-tag sweep; `pnpm check --only-slow` (backgrounded, per `AGENTS.md`, since this is
  a 5+ agent effort). Then wipe both specs per `docs/specs/DETAILS.md` § Wiping a shipped spec, rehoming durable intent
  (decisions and their why) into `cmdr-theme/DETAILS.md`, `lib/theme/DETAILS.md`, `src-tauri/src/themes/DETAILS.md`, and
  `docs/design-system.md`; file new follow-ups as issues. Add the `custom-themes` entry to `feature-status.json` with
  its release status. Then the lead runs `pnpm check pre-land` and the effort's one `pnpm land` of `custom-themes`.
- **DONE**: review findings fixed or filed; specs wiped; `custom-themes` landed on `main` on green CI; #1632 closed.

## Invariants register

Each names the milestone whose test proves it.

1. No theme selected → `data-theme` absent, no `--theme-*` inline, existing house golden entries unchanged (M0a, M3a,
   M3b).
2. One key table in `cmdr-theme`; schema, starter, website reference, Go inputs, the desktop key file, and
   `app-theme.css` coverage all derive from it (drift tests), and every generated file is in the check input
   fingerprints (M2, M3b).
3. Only `--theme-*` inputs, the font tokens, and `data-theme` are ever written inline by the theme module (M5 Vitest).
4. Every `app-theme.css` token has a variant block for each house variant that touches it (increase contrast,
   differentiate without color, reduce transparency, size and date palettes, the Windows look, Mica), at a specificity
   and source order that reproduce the house cascade; fed the house inputs, the sheet reproduces the house snapshot
   exactly, through house anchors generated from the sheet and the snapshot, never a hand-kept list (M3b parity).
5. Below-16.4 WebKit → no theme applied in the module or the preboot, and no watcher (`set_theme_support`). Forced
   colors → no theme applied, decided live in the frontend, reported to Rust so native fills stop too; the watcher keeps
   running and the cache stays. Support starts unknown: no watcher and no fill until the first report (M5, M4a, M4b). A
   theme with no payload for the current mode is no theme, everywhere (M5).
6. A broken or missing file keeps the last good theme for that selection (persisted across relaunch; house only when
   none exists); a failed key keeps its last good value, or derives when there's none; valid keys still apply; one
   toast, updated in place, cleared on a clean save or a switch away (M4a, M4b, M6a).
7. Problems are one closed typed enum (plus a small frontend union) with line and character column; no English from
   Rust; no string matching; rendered as text, never `{@html}` (M1, M6a).
8. Every value reaching CSS is canonical and re-validated in the module and the preboot; `url(`, `local(`, `@font-face`,
   and CSS punctuation never pass; `background` is opaque (M1, M5).
9. The watcher runs only while a supported file theme is selected, watches the folder (plus a symlink target's folder),
   debounces ~150 ms, treats overflow as a re-stat, re-stats with a ~1 s grace before "gone", works with Settings
   closed, and stops on switch away (M4b, M6a E2E with Settings closed).
10. `theme.active` names a bare file inside the themes folder (or a symlink placed there), checked on canonical paths on
    every OS; reads are regular files, ≤256 KB, UTF-8 (M4a).
11. A theme's `accent` and forcing `appearance` win while active, unless a managed policy pins `appearance.appColor` or
    `theme.mode` (policy wins, with its own note); locked Settings controls say so accessibly; switching away restores
    `theme.mode` (M4a, M5, M6a).
12. Each window's native fill has one owner at a time: the opener at creation, Rust on later applies, opaque windows
    only, always an opaque color (M4a hand-off test, M5).
13. Built-ins pass AA in every supported mode, under increase contrast, and under the Windows look, gated in CI; user
    themes only warn (M8, M6b).
14. The preboot is ES5, swept by the boot test, and never throws (M5).
15. Restricted windows get the theme over IPC only; their capability files are unchanged (M5 test).
16. Rust completion picks always reach their target ratio (M2 property tests).
17. The font metrics ID varies with the resolved font fingerprint and weight; stale hashed IDs are pruned (M7).
18. Every new user-facing string passes the M10 copy review and is English with an `@key` description until M11.
