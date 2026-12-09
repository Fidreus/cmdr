# Custom themes: core color layer and public theme keys

Design spec for [#1632](https://github.com/getcmdr/cmdr/issues/1632) (custom color theme and fonts from a file), leaving
room for [#1857](https://github.com/getcmdr/cmdr/issues/1857) (per-type row colors). Settled: David's decisions are in §
"Decisions" at the end.

Also settled earlier: TOML with flat keys and `[light]` / `[dark]` sections, a published JSON Schema
(`#:schema https://getcmdr.com/theme.schema.json`), Rust parses and validates (strict color grammar, no `url()`, no raw
CSS), one frontend module applies the result in every window and follows `theme-changed` (pattern:
`apps/desktop/src/lib/accent-color.ts`), a watcher reloads on save, problems show with line numbers, the last good theme
stays applied, native-look control tokens (`app-controls*.css`, `app-menu.css`) and forced colors aren't themeable, and
anything a theme omits falls back to the built-in look.

Baseline: `apps/desktop/src/app.css` at `c7310566a4`. A sibling effort is removing single-use tokens and
`app-palette.css` right now, so token names below may shrink; nothing here depends on either.

## Inventory: meaning-based color tokens in `app.css`

About 150 color tokens (the ~290 total includes spacing, radius, type, z-index, motion, and shadows). Grouped by what
they mean, with how they're built today:

- **Neutral surfaces** (hex per mode): `bg-primary` (`#ffffff` / `#1e1e1e`), `bg-secondary` (`#f5f5f5` / `#2a2a2a`),
  `bg-tertiary` (`#e8e8e8` / `#333333`), `bg-dialog` (`#ebebeb` / `#232323`), `bg-tab-inactive` (`#e6e6e6` / `#1e1e1e`).
  Plus `FilePane`'s `--color-pane-bg` (defaults to `bg-primary`, carries the volume tint).
- **Translucent overlays on whatever is beneath** (alpha of black or white, so already surface-relative):
  `tab-separator`, `bg-stripe`, `selection-bg`, `selection-border`, `tint-hover`, `overlay*`, `dialog-border-*`,
  `border-glass`, the shadows.
- **Window materials**: settings translucency (`bg-settings-primary`, `bg-sidebar-from/-to`, `sidebar-border`), glass
  (`--glass-rgb` triplet, `bg-glass`, `bg-glass-steady`, `bg-tooltip`), `drag-overlay-bg`, `checkerboard-*`.
- **Borders**: `border-strong`, `border`, `border-subtle` (decorative), `control-border` and `field-border` (3:1 gated).
- **Text**: `text-primary`, `text-secondary`, `text-tertiary`, `text-quiet` (hidden and restricted rows; its light/dark
  steps are deliberately symmetric in L*), `text-on-selection`, `text-selection-inactive`, `focus-ink`.
- **Accent family**: `accent` (live from macOS or Cmdr gold), and derived `accent-fg`, `-text`, `-hover`, `-subtle`,
  `-pop`, `-selection`, `-fill`, `-fill-fg`, `tab-band*`, `server-icon`. `accent-color.ts` writes concrete hex for most
  of these at runtime (old-WebKit safety and contrast-picked text). Reference-only: `apple-*`, `cmdr-gold`,
  `system-accent`.
- **Cursor**: `cursor-active` (accent 20%), `cursor-inactive` (tertiary 40%), `cursor-outline` (accent 35%),
  `cursor-outline-unfocused` (control border 35%). The cursor never sets a text color today.
- **Selection (marked files)**: `selection-fg-primary` (`#cc0000` / `#ffa0a0`), `-cursor`, `-fallback`, the switching
  `selection-fg`, plus the overlays above. Gated by `row_state_matrix.go`.
- **Status semantics**: `allow`, `error` + `-bg` / `-border` / `-text`, `warning` + `-bg` / `-bg-solid` / `-text`,
  `info-bg` / `-border`, `shortcut-added`. Derived from them already: `disk-*`.
- **Toasts**: five levels × `bg` / `border` / `icon`, two glyph colors, `toast-success-stripe`. Hand-picked hex per
  mode.
- **Identity hues** (fixed meaning, not mood): `git-portal` (+ `-text`, `-subtle`), `sync-to-right` / `-left`, Finder
  tag dots (`tag-*`, mirrored in Rust's `menu/tag_row/model.rs`), volume tint swatches (`tint-*`, picked in Settings).
- **Data palettes**: diff (seven tokens, hand-tuned per mode and per Increase contrast), size tiers (rainbow hex light,
  `color-mix` dark, plus `-selected` derived from selection), date age tiers (App derived from accent, Wilting hex).
- **Search highlight**: `highlight`, `highlight-active`.
- **Fonts**: `--font-system`, `--font-mono`, `--font-size-pane` (13px; 12px under the Windows look), three weights. The
  file list renders in `--font-system` (`FullList.svelte`, `BriefList.svelte`), and `paneFontFamily()` measures it.

Variant blocks that override the base values, which any theme mechanism must keep working: dark mode,
`html.increase-contrast` (light and dark), `html.differentiate-without-color`, `html.reduce-transparency`, the
`data-size-colors` / `data-date-colors` palettes, `:root[data-look='windows']`, forced colors (`:root:root`), and the
old-WebKit `@supports not (color-mix)` blocks.

Two findings while reading:

- `docs/design-system.md` § "Header background" documents `--color-bg-header`, which no longer exists
  (`FullListHeader.svelte` reads `--color-bg-secondary`). Stale doc; left for the token-cleanup sibling to avoid a
  conflict.
- `app.css`'s header comment points to `/.interface-design/system.md`; the design-system source of truth is
  `docs/design-system.md`.

## The core layer

### Shape: theme inputs, a derived sheet, and the house look untouched

1. **Theme inputs live in their own namespace, `--theme-<key>`**, one per public key, written by the theme module. They
   never share a name with a semantic token, so no specificity fight with the variant blocks above: a variant block that
   re-points `--color-cursor-outline` still wins exactly as today.
2. **A static `app-theme.css`**, scoped to `:root[data-theme]`, redefines every themeable semantic token as a
   `color-mix()` of theme inputs, with the explicit key as a `var()` fallback chain:
   `--color-bg-tertiary: var(--theme-surface-raised, color-mix(in srgb, var(--theme-surface), var(--theme-text) 6%))`.
   "The theme set it" vs "derive it" is plain CSS fallback, with no resolver logic.
3. **`app.css` keeps the house look as it is** (hand-tuned hex). With no theme, `data-theme` is absent and nothing
   changes, pixel for pixel. With a theme, Rust fills every core input the theme left out with the house core value, so
   a one-line theme (`accent = "#4b8fe0"`) derives everything else from house core values.
4. **`app-theme.css` carries its own variant blocks** for the tokens it touches, at matching specificity:
   `:root[data-theme].increase-contrast` (light and dark), `.differentiate-without-color`, `.reduce-transparency`, and
   the size and date palettes (`[data-theme][data-size-colors='rainbow']`). Its selectors are `(0,2,0)` and up, so
   they'd beat forced colors' `:root:root` on source order: the theme module removes `data-theme` while
   `(forced-colors: active)` matches, so a contrast theme always wins.
5. **Rust does "core completion"**: the few values that need contrast math rather than a fixed mix, computed on the
   concrete core colors. CSS can't pick black-or-white by contrast on the Safari 15.4 floor (no relative color syntax).
   That's `cursor-text` (when the theme sets an opaque `cursor` but no text), `selection-cursor-text`, the toast glyph,
   and the AA-seeking `*-text` variants of the status hues (step toward `text` until 4.5:1 on their tint). The accent's
   own picks (`accent-fg`, `accent-text`, `accent-selection`) stay in `accent-color.ts`, which reads the theme's accent
   and concrete surfaces from the same payload.

Why this shape over Rust resolving every token to concrete hex: the derivations stay readable CSS next to the house
values, the live macOS accent keeps flowing without re-resolving, the existing Go contrast checker already resolves
`color-mix()` chains, and the house look can't drift because nothing about it moves. Cost: themes need `color-mix()`
(Safari 16.2; `in oklch` 16.4), so themes are off below Safari 16.4, with a note in Settings (decision 3).

### The core set (17 colors)

Values are the current house look, light / dark. Each maps to a `--theme-<key>` input.

1. **`background`**: `#ffffff` / `#1e1e1e`. Window canvas, content wells, the viewer and compare windows.
   (`bg-primary`.)
2. **`surface`**: `#f5f5f5` / `#2a2a2a`. Chrome: title bar, tab bar, column headers, footers, function-key bar, cards.
   (`bg-secondary`.)
3. **`text`**: `#262626` / `#dddddd`. (`text-primary`, `focus-ink`.)
4. **`text-muted`**: `#666666` / `#c4c4c4`. Labels, sizes, dates. A core input, not a mix: the house steps are
   deliberately asymmetric (34 L* down in light, 13 in dark). (`text-secondary`.)
5. **`border`**: `#dddddd` / `#444444`. (`border`.)
6. **`accent`**: absent means the App color setting decides, as today (§ "Accent and the App color setting").
7. **`pane-background`**: defaults to `background`. The file list's canvas, under the volume tint. Exists so a theme can
   paint the panes apart from dialogs and windows (dark panes in a light chrome, or Norton-style blue panes).
8. **`pane-text`**: defaults to `text`. File names. Pane sizes and dates follow a derived `pane-text-muted`.
9. **`cursor`**: the focused pane's cursor fill. Defaults to `accent` at 20% alpha (house). Takes `#rrggbbaa`, so a
   theme can have Cmdr's tint or a classic solid bar.
10. **`cursor-text`**: defaults to unset (rows keep their own colors, as today). Set it (or let Rust pick it, for an
    opaque `cursor`) and every cell on the cursor row takes it, the way `selection-fg` collapses size and date cells
    today. New token `--color-cursor-fg`.
11. **`cursor-unfocused`**: the other pane's cursor fill. Defaults to `surface-raised` at 40%. `transparent` is valid
    (the hairline still marks the position, which keeps it accessible).
12. **`selection-text`**: marked files, `#cc0000` / `#ffa0a0`. (`selection-fg-primary`; the mark bar and the
    `size-*-selected` tiers follow it.)
13. **`success`**: `#2e7d32` / `#66bb6a`. (`allow`.)
14. **`warning`**: `#e65100` / `#f5a623`.
15. **`danger`**: `#d32f2f` / `#f44336`. (`error`.)
16. **`info`**: `#3d77e4` / `#5782f0` (today's `toast-info-icon`, the only named blue). New core: the info tint, toast,
    and `sync-to-left` hang off it.
17. **`highlight`**: `rgba(255, 213, 0, 0.4)` / `rgba(255, 213, 100, 0.9)`. Search matches.

### How each semantic group derives

Mix percentages below reproduce the house values from house core within a few RGB steps; the implementation tunes them
against the parity test (§ "Contrast and parity guards"). All `in srgb` unless noted.

- **Surfaces**: `surface-raised` (`bg-tertiary`) = surface + text 6% light / 5% dark (`#e8e8e8` / `#333333` exact).
  `dialog-background` = surface + text 4% light (`#ececec` vs `#ebebeb`), background + surface 42% dark (`#232323`).
  `tab-inactive` = surface + text 7% light, `background` dark. Pane bg = `pane-background`, and the volume tint mixes
  into it (`volume-tint.svelte.ts` mixes into `--color-bg-primary` today: point it at the pane base).
- **Overlays** (stripe, selection-bg, separators, hover, scrims, shadows, dialog hairlines): stay alpha black or white.
  They're relative to whatever they sit on, so they already work on any palette. `bg-stripe` and `tab-separator` take
  `text` at 4% / 12% instead of black or white, so they lift on a dark-blue pane rather than muddying it.
- **Materials**: glass fill = `surface` at the existing tint-driven alpha (replaces the `--glass-rgb` triplet under a
  theme); settings backdrop and sidebar gradient = `background` at their current alphas. `checkerboard-*` stays neutral
  (an image stage must not color the image). Reduce-transparency's re-points keep working because they're `var()`s.
- **Borders**: `border-strong` = border + text 18% / 11%; `border-subtle` = border + background 32% / 45% (both exact).
  `control-border` = text + background 44% / 49% (`#858585` / `#808080`), and `field-border` follows it. These two carry
  a 3:1 duty, so Rust completion bumps them toward `text` if the theme's pair falls short.
- **Text**: `text-faint` (`text-tertiary`) = `text-muted` light, text-muted + background 16% dark (`#aaaaaa`).
  `text-quiet` = text + background 18% / 26% (`#4d4d4d` / `#aaaaaa`); #1857's `file-type-hidden` defaults to it.
  `text-selection-inactive` = text + background 83% / 79%.
- **Accent family**: unchanged mechanics; `accent-color.ts` gains the theme as its highest-priority source. Under a
  theme, `cursor-outline` = `cursor` at full strength if it's opaque, else accent 35% (house).
- **Cursor**: `cursor-active` = `cursor`; `cursor-inactive` = `cursor-unfocused`; outline as above; the unfocused
  hairline stays control-border 35%.
- **Selection**: `selection-fg-cursor` = selection-text + black 20% light / white 20% dark (`#a30000` exact /
  `#ffb3b3`), unless the cursor is opaque: then Rust completion picks the nearest AA step between `selection-text` and
  `cursor-text`. `selection-fg-fallback` stays `pane-text`.
- **Status**: `error-bg` = danger + background 6% / 18%; `error-border` 25% / 40%; `error-text` = Rust completion
  (danger stepped toward `text` to 4.5:1 on `error-bg`). Same recipe for warning (its `-bg` and `-bg-solid` are already
  formulas) and info. `shortcut-added` and `sync-to-right` = success's text variant; `sync-to-left` = info's. `disk-*`
  are already formulas over these.
- **Toasts**: under a theme, each level's `bg` = its hue + `surface` 5%, `border` = 12%, `icon` = the hue, glyph =
  Rust's black/white pick. Default toast uses `text-muted` as its hue. The house keeps its hand-picked hexes.
- **Highlight**: `highlight-current` defaults to highlight + warning 50%.
- **Git portal**: stays its own teal (it means "history-land", not mood), exposed as `portal`; `-text` is a completion
  step, `-subtle` is already a formula.
- **Diff**: stays independent: three hues with one meaning each, never red. Exposed as `diff-modified`, `diff-inserted`,
  `diff-deleted` (today's `-border` values). Under a theme, `-bg` = hue + `background` at ~22%, `-inline-bg` at ~40%.
  That keeps the diff readable on any canvas, where today's opaque hexes would glare on a blue one.
- **Size tiers**: stay their own palette and setting. `none` and `app` already derive (from `text-muted` and `accent`),
  so they follow a theme for free. Rainbow under a theme uses today's dark-mode recipe in both modes (`pane-text-muted`
  70% + hue), which tracks the canvas; `size-bytes` … `size-tb` override the hues. `-selected` tiers already derive.
- **Age tiers**: `app` already derives. Wilting: `age-fresh` … `age-old` override it, same 70% recipe under a theme.
- **Not themeable**: Finder tag dots (they mean Finder's labels, and the native menu mirrors them), volume tint swatches
  (the user picks them), `apple-*` / `cmdr-gold` / `system-accent`, `checkerboard-*`, shadows and scrims, plus the
  agreed native controls, menus, and forced colors. Native controls read `--color-accent`, so they still follow a
  theme's accent, the way macOS controls follow the system accent.

## Public theme keys

Kebab-case, matching CSS naming and Cargo's TOML style; flat, so Taplo completes every key from the schema.

- **Metadata** (top level only): `name`, `description`, `author`, `appearance` (`"light"`, `"dark"`, or `"system"`,
  default `"system"`), `extends` (a built-in theme id, decision 6).
- **Core colors** (17): `background`, `surface`, `text`, `text-muted`, `border`, `accent`, `pane-background`,
  `pane-text`, `cursor`, `cursor-text`, `cursor-unfocused`, `selection-text`, `success`, `warning`, `danger`, `info`,
  `highlight`.
- **Advanced colors** (each overrides one derived default): `surface-raised`, `dialog-background`, `tab-inactive`,
  `text-faint`, `border-strong`, `border-subtle`, `control-border`, `selection-cursor-text`, `cursor-outline`,
  `highlight-current`, `portal`, `diff-modified`, `diff-inserted`, `diff-deleted`, `size-bytes`, `size-kb`, `size-mb`,
  `size-gb`, `size-tb`, `age-fresh`, `age-recent`, `age-aging`, `age-old`.
- **Pane chrome** (advanced, new tokens; today all read `surface` / `text-muted`): `pane-header-background`,
  `pane-header-text` (column headers), `pane-footer-background`, `pane-footer-text` (selection info),
  `function-keys-background`, `function-keys-text`. Both retro themes need these: Norton's yellow column titles sit on
  the blue pane, and its key bar is black.
- **Reserved prefix for #1857**: `file-type-<category>` and `file-type-<category>-selected`, mapping to
  `--color-file-type-<category>` as that issue proposes. The schema reserves the prefix now, so a theme written today
  can't collide later.
- **Fonts** (top level only, decision 7):
  - `font`: UI family stack (→ `--font-system`, so dialogs, settings, and menus' `--font-menu-family` follow it).
  - `pane-font`: file list family (new `--font-pane`, default `var(--font-system)`).
  - `pane-font-size`: px at 100% text size, 9–24 (→ `--font-size-pane` in rem; the Text size slider still scales it).
  - `pane-font-weight`: 100–900 (new `--font-weight-pane`, default 400).
  - `mono-font`: family stack (→ `--font-mono`: viewer, code, paths).
  - No UI size (the Text size slider owns it) and no UI weight (weights are semantic steps).

Values: colors via the strict grammar (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()` / `rgba()`, `transparent`, plus
`"system"` for `accent` only). Font families: a comma list of quoted names and generic families (`ui-monospace`,
`monospace`, `system-ui`, `sans-serif`, `serif`); Rust warns, without failing, when a named family isn't installed. Keys
at the top level apply to both modes; `[light]` / `[dark]` override per mode (decision 5).

Font plumbing the pane keys need: `paneFontFamily()` reads `--font-pane`, `FullList` / `BriefList` render in it, and the
font metrics ID (`family-weight-size`, `lib/font-metrics/CLAUDE.md`) must vary with the family: `system` for the house
stack, else a short stable hash of the resolved stack (`f3a9c1-400-13`), and the weight part reads `--font-weight-pane`.
Without that, Rust's width cache serves the system font's widths for a monospace pane and Brief mode cuts names.

## Accent and the App color setting

- **No `accent` in the theme**: `appearance.appColor` decides (macOS accent or Cmdr gold), exactly as today.
- **`accent = "#…"`**: the theme wins while it's active. Settings > Appearance > App color shows the theme's swatch with
  a short "Set by your theme" note, and the picker is disabled. A palette is designed around its accent (Norton's cyan
  cursor and focus), so the system blue would clash, and a silent override of the user's pick would confuse.
- **`accent = "system"`**: follow the macOS accent regardless of the setting, for themes that want to stay personal.
- `accent-color.ts` takes the theme as its first source (theme, then setting), so contrast-picked `accent-fg`,
  `accent-text`, and `accent-selection` keep their runtime math. Windows' OS fill shades apply only when the accent is
  the system's.
- Known limit: macOS paints native folder icons with the system accent, which a theme can't reach.

## Applying it (frontend shape)

- Rust sends one payload per change: per mode, the completed core values and explicit keys as concrete colors, the
  fonts, `appearance`, and the warnings. The theme module writes `--theme-*` as inline properties on `:root` (no
  semantic token is ever inline, so the variant blocks keep their cascade), sets `data-theme`, and re-picks per mode on
  a scheme flip with no IPC, like `accent-color.ts`.
- `appearance = "dark"` forces the app's appearance (`AppHandle::set_theme`, to verify in Tauri 2), so native controls,
  menus, and scrollbars match a dark palette in light mode. Superseded on the mechanism: the app already sets its
  appearance through `setTheme` for the `theme.mode` setting, so one frontend applier decides from both (and a managed
  policy beats the theme); see `docs/specs/custom-themes-plan.md` § Decisions on the gaps, 1, and § Round 3 decisions.
- Rust also sets each window's native background color to `background` on apply, so a resize or a new window doesn't
  flash the house color (`src/DETAILS.md` notes the creation-time fill).

## Contrast and parity guards

1. **Built-in themes gated in CI**: the a11y-contrast checker (`scripts/check-a11y-contrast/`) gains a theme tier. For
   each built-in TOML it seeds `--theme-*`, resolves `app-theme.css`, and runs the same pair matrix as the house look
   (`row_state_matrix.go`, `non_text_states.go`, the accent matrix), in both modes and under Increase contrast.
2. **House parity test**: `app-theme.css` fed the house core resolves to `app.css`'s values exactly, per token, so a
   one-line theme doesn't shift the rest of the look. Formulas that miss a hand-tuned house value are held by house
   anchors (plan § M3b, lead decision).
3. **Edge sweep**: synthetic themes (pure black and white, saturated navy, light text on a dark canvas in light mode)
   through the formulas; Rust's completed values are property-tested to always reach their target ratio.
4. **User themes warn, never block**: after applying, the theme module probes the critical pairs (pane text, muted text,
   cursor text, selection text on each row state, error text, control border) from computed styles, and Settings lists
   failures with the TOML lines of the keys involved. The theme still applies: it's the user's call.

## Built-in retro themes

Names: trademarks on both products (Norton Commander is Gen Digital's; Total Commander is Christian Ghisler's registered
mark), so descriptive names with "Inspired by …" in the description only, no logos, no claim of affiliation, and no
bundled DOS font. The names: **Retro blue** and **Classic gray** (avoid "Midnight …": GNU Midnight Commander is a third
product). Not legal advice: worth a quick check before the website markets them.

### Retro blue (Norton Commander style)

CGA palette. One deviation for AA: Norton's selected file under the cursor was yellow on cyan (2.7:1), so here it's
black, and the mark bar plus faux bold keep it reading as selected.

```toml
#:schema https://getcmdr.com/theme.schema.json
name = "Retro blue"
description = "Blue panels and cyan text, inspired by Norton Commander."
appearance = "dark"

background = "#0000aa" # also the viewer and dialogs
surface = "#00aaaa" # tab bar, title bar
text = "#55ffff" # 10.8:1 on the blue
text-muted = "#00cccc"
border = "#55ffff"
accent = "#00aaaa"
cursor = "#00aaaa" # a solid bar
cursor-text = "#000000" # 7.3:1 on cyan
cursor-unfocused = "transparent"
selection-text = "#ffff55" # 12.4:1 on the blue
selection-cursor-text = "#000000"
highlight = "#aa5500"
pane-header-background = "#0000aa"
pane-header-text = "#ffff55"
function-keys-background = "#000000"
function-keys-text = "#55ffff"
dialog-background = "#0000aa"

pane-font = "ui-monospace, 'SF Mono', Menlo, monospace"
pane-font-size = 14
```

Gaps it exposes: Norton's gray dialogs with black text would need a dialog-scoped text scheme, which fights the native
dark controls inside them (decision 9). Double-line box borders are a shape, not a color: out of scope.

### Classic gray (Total Commander style)

```toml
#:schema https://getcmdr.com/theme.schema.json
name = "Classic gray"
description = "White panes in gray chrome with a navy cursor bar, inspired by Total Commander."

[light]
background = "#ffffff"
surface = "#f0f0f0"
text = "#000000"
text-muted = "#505050"
border = "#a0a0a0"
accent = "#000080"
cursor = "#000080"
cursor-text = "#ffffff" # 16:1
cursor-unfocused = "#c0c0c0"
selection-text = "#cc0000" # TC's red; #ff0000 is only 4:1 on white
selection-cursor-text = "#ff8080" # 6.6:1 on navy

[dark]
background = "#1f1f1f"
surface = "#2b2b2b"
text = "#e6e6e6"
text-muted = "#b0b0b0"
border = "#4a4a4a"
accent = "#3a6ea5"
cursor = "#3a6ea5"
cursor-text = "#ffffff"
cursor-unfocused = "#3a3a3a"
selection-text = "#ff8080"
```

Both sketches stay under 25 keys and cover the panes, chrome, dialogs, and every derived group, which is the test the
key set had to pass. Ratios above are hand-computed; the CI tier is what confirms them.

## Decisions

Decided (David, 2026-12-09):

1. **Where derivations live**: theme inputs as `--theme-*`, a static `app-theme.css` of `color-mix()` formulas, and
   house `app.css` untouched; Rust only completes the contrast-picked values. Why: the house look can't drift, the
   formulas stay readable CSS, live accent changes keep flowing, and the existing contrast checker resolves them.
   Rejected: Rust resolving all ~150 tokens to hex (duplicates every variant block), and rewriting `app.css` as formulas
   (moves hand-tuned values for no user gain).
2. **Core set**: the 17 colors above, plus the advanced and pane-chrome keys. Why: `text-muted` has a deliberate
   light/dark asymmetry no mix reproduces, and both retro themes needed `pane-background` / `pane-text`.
3. **Old WebKit**: themes are off below Safari 16.4, with a note in Settings ("Themes need macOS 11 or later"). In
   practice that's Catalina only (its newest Safari is 15.6; Big Sur updates past 16.4), where the built-in look stays
   as today through the existing old-WebKit fallbacks. Why: a Rust fallback resolver would be a second formula source.
   Follow-up if Catalina users ask: generate both `app-theme.css` and a Rust concrete-hex resolver from one formula
   table.
4. **Key naming**: friendly kebab-case keys, mapped to today's CSS token names by one Rust table (key, CSS token,
   default, schema doc) that also generates the JSON Schema and the docs. Why: renaming ~150 CSS tokens is churn with no
   user effect.
5. **Shared colors**: top-level keys apply to both modes, and `[light]` / `[dark]` override them. A theme with only
   `[light]` falls back to the house dark look in dark mode, and Settings says so. Why: a one-mode palette (Retro blue)
   is then just flat keys.
6. **`extends`**: yes, built-in ids only, no chains of user files. Why: "Retro blue, but green selection" becomes a
   three-line file, and the built-ins are the starting point users copy.
7. **Fonts**: top level only, never per mode. Why: a font that changes with dark mode is surprising, and it doubles the
   metric caches.
8. **Accent precedence**: a theme's `accent` wins and the App color picker is disabled with a note; `accent = "system"`
   follows the macOS accent. Why: a palette is designed around its accent, and a silent override of the user's pick
   would confuse.
9. **No per-dialog or per-control colors**: primary buttons, checkboxes, switches, and focus rings follow `accent`,
   which is how a theme gets green buttons. Why: native controls follow the app's light/dark scheme, so a dialog with
   its own text scheme would break them; `dialog-background` covers the rest.
10. **Built-in themes at strict AA**, gated in CI, even where it costs authenticity (Retro blue's selected-under-cursor
    text). User themes only warn. Why: AA is a house principle, and the mark bar plus faux bold still carry selection.
11. **Names**: "Retro blue" and "Classic gray", with "inspired by Norton Commander" / "inspired by Total Commander" in
    the description only. Why: both product names are trademarks.
12. **Unfocused pane look** (`pane-background-unfocused`, dimming the inactive pane): out of v1, filed as
    [#1861](https://github.com/getcmdr/cmdr/issues/1861). Per-type row colors are
    [#1857](https://github.com/getcmdr/cmdr/issues/1857).
