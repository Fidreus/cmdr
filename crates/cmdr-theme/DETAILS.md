# cmdr-theme details

Read this before any non-trivial work on custom themes: it's the pure half (#1632) and the home of the feature's design
decisions (§ Design decisions). The host: `apps/desktop/src-tauri/src/themes/DETAILS.md`. The frontend:
`apps/desktop/src/lib/theme/DETAILS.md`. The CSS layer: `docs/design-system.md` § The theme layer.

## Design decisions

The feature-wide choices and their why, decided by David (2026-12-09). Mechanisms live in the docs named above; this is
the why, so the next agent doesn't re-argue them.

- **Where derivations live**: theme inputs as `--theme-*`, a static `app-theme.css` of `color-mix()` formulas, and the
  house `app.css` untouched; Rust completes only the contrast picks CSS can't make (§ Completion). Why: the house look
  can't drift, the formulas stay readable CSS next to the house values, the live OS accent keeps flowing without a round
  trip, and the contrast checker already resolves `color-mix()` chains. Rejected: Rust resolving all ~150 tokens to hex
  (it would duplicate every variant block), and rewriting `app.css` as formulas (moves hand-tuned values for no user
  gain).
- **The core set**: 17 colors, plus the advanced and pane chrome keys, each overriding one derived default. Why
  `text-muted` is a core input rather than a mix: the house steps are deliberately asymmetric (34 L* down in light, 13
  in dark), which no one mix reproduces. Why `pane-background` / `pane-text` exist: both retro built-ins paint the panes
  apart from dialogs and windows (Norton-style blue panes, dark panes in a light chrome). The pane chrome keys exist
  because Norton's yellow column titles sit on the blue pane and its key bar is black.
- **Key naming**: friendly kebab-case keys (CSS's naming, Cargo's TOML style), flat so Taplo completes every key, mapped
  to today's CSS token names by `THEME_KEYS`. Why: renaming ~150 CSS tokens is churn with no user effect.
- **Shared colors**: top-level colors apply to both modes, and `[light]` / `[dark]` override them. A theme with only one
  section shows the house look in the other mode, and Settings says so. Why: a one-mode palette (Retro blue) is then
  flat keys.
- **`extends`**: built-in ids only, no chains of user files. Why: "Retro blue, but green selection" becomes a three-line
  file, and the built-ins are what users copy from.
- **Fonts**: top level only, never per mode. Why: a font that changes with dark mode is surprising, and per-mode fonts
  would double the font metric caches. No UI size key (the Text size slider owns it) and no UI weight key (weights are
  semantic steps).
- **Accent precedence**: a theme's `accent` wins while it's active, and App color is locked with "Set by your theme";
  `accent = "system"` follows the OS accent whatever the setting says; no `accent` leaves the App color setting in
  charge. A managed policy pin beats the theme. Why: a palette is designed around its accent (Norton's cyan cursor and
  focus), so the system blue would clash, and silently overriding the user's pick would confuse. Known limit: macOS
  paints native folder icons with the system accent, which no theme reaches.
- **No per-dialog or per-control colors**: buttons, checkboxes, switches, and focus rings follow `accent`, which is how
  a theme gets green buttons; `dialog-background` covers dialogs. Why: native controls follow the app's light or dark
  scheme, so a dialog with its own text scheme would break them. That's also why Retro blue can't have Norton's gray
  dialogs with black text. Shapes (Norton's double-line box borders) are out of scope.
- **Built-ins at strict AA, user themes only warn**: the built-ins are gated in CI even where it costs authenticity (§
  Built-ins); a user theme always applies, and the frontend's contrast probe lists its faint pairs. Why: AA is a house
  principle, but a user's theme is the user's call.
- **Old WebKit**: themes are off below Safari 16.4 (`color-mix(in oklch)`), with a note in Settings. In practice that's
  Catalina only (its newest Safari is 15.6; Big Sur updates past 16.4), where the house look stays through the existing
  old-WebKit fallbacks. Why: a Rust fallback resolver would be a second formula source. If Catalina users ask: generate
  both `app-theme.css` and a Rust concrete-hex resolver from one formula table.
- **Not in v1**: an unfocused-pane look (`pane-background-unfocused`, dimming the inactive pane) is
  [#1861](https://github.com/getcmdr/cmdr/issues/1861); per-type row colors are
  [#1857](https://github.com/getcmdr/cmdr/issues/1857), whose `file-type-*` keys are reserved now (§ Parsing).

## Why its own crate

Everything about a theme that isn't I/O is pure string, table, and color math work, fast to test without the app. The
key table must be the ONE source several generators read (the JSON Schema, the starter file, the website reference, the
contrast checker's house inputs, the desktop's key file), and a crate with no `tauri` is where a generator binary or a
drift test can reach it cheaply. Font availability is the frontend's (a canvas probe), so the crate never asks the OS.

## The key table

`THEME_KEYS` in `keys.rs`, in schema order: metadata (5), core colors (17), advanced (23), pane chrome (6), fonts (5).

- **Groups decide placement.** Metadata and fonts are top level only (`KeyGroup::allowed_in_mode_sections`); colors may
  sit at the top level (both modes) or in `[light]` / `[dark]`.
- **`theme_input()`** is `--theme-<key>` for color keys, the inline input the frontend writes. Font keys write their CSS
  token directly (`--font-pane`, …) and metadata writes nothing, so both return `None`.
- **Tokens that exist for themes**, house-valued aliases in `app.css` (`docs/design-system.md` § Pane surfaces):
  `--color-pane-base-bg` (`pane-background`, the pane base the volume tint mixes into), `--color-pane-fg` (`pane-text`),
  `--color-cursor-fg` (`cursor-text`, unset in the house look), `--color-info` (`info`), the six pane chrome tokens
  (`--color-pane-header-bg` / `-fg`, `--color-pane-footer-bg` / `-fg`, `--color-function-keys-bg` / `-fg`), and the
  fonts `--font-pane` and `--font-weight-pane`.
- **House values** (`HouseDefault`), read off `app.css` and resolved per mode with the accent at Cmdr gold:
  - `Colors`: the token's resolved house value; translucent ones as `rgba`, alpha rounded to 1/255
    (`rgba(255, 213, 100, 0.9)` is `#ffd564e6`).
  - `AppColor`: `accent` only. Absent means the App color setting decides; the values are Cmdr gold, what the house
    snapshot resolves the accent to.
  - `Unset`: `cursor-text`. Rows keep their own colors until a theme sets it.
  - `Hue`: the size and age tiers. Under a theme these are hues a formula mixes into the token (the 70% recipe), so the
    token's resolved value isn't the hue in every mode. Light is the house light value (Rainbow / Wilting); dark is the
    house dark hue before its mix (`#44bb44` for bytes, the Wilting dark hexes for ages). A defaults-versus-snapshot
    test compares only `Colors`.
  - `PlatformFont`: the font stacks, which the platform look sets in CSS. `Number`: `pane-font-size` (13 px; the Windows
    look sets 12) and `pane-font-weight` (400).
  - The pane chrome values follow what the components read today: headers and the footer on `surface` with `text-muted`
    text, the function-key bar on `surface` with `text`.
- **Doc lines are user-facing copy** (the schema descriptions, the starter comments, the reference page): sentence case,
  no "error" or "failed", one sentence or two, ending in a period (`docs/style-guide.md`).

## The grammars

- **Colors** (`color.rs`): `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(r, g, b)`, `rgba(r, g, b, a)` with integer channels
  0–255 and a decimal alpha 0–1, and `transparent`. `"system"` is accepted for `accent` only, by the parser, not the
  grammar. No named colors, percentages, `hsl()`, or `var()`: nothing a value could smuggle CSS through. Output is
  always `#rrggbbaa`. `background` must be opaque (`MustBeOpaque`): it's the native window fill, and WebView2 can't draw
  a translucent one.
- **Font stacks** (`font.rs`): a comma list of quoted names, bare names (words of letters, digits, `-`, `_`, single
  spaces, starting with a letter: `Menlo`, `DejaVu Sans Mono`), and generic families. Names allow letters and digits in
  any script plus space, `-`, `_`, and `.`, so `url(`, `local(`, `@font-face`, `;`, `{`, `}`, quotes, and backslashes
  can't pass. Output re-quotes every named family in double quotes and writes generics bare. Caps: 16 families, 100
  UTF-16 units a name (what the frontend's `FONT_STACK` `{1,100}` counts, so an astral character is two).
- **Numbers**: TOML integers in any radix, range-checked per key (`pane-font-size` 9–24, `pane-font-weight` 100–900). A
  float or a string is `BadValue { expected: Integer }`.

## Parsing

`parse_theme` reads the file with `toml`'s `DeTable::parse_recoverable`, which keeps byte spans for every key and value
and recovers past syntax slips. Each slip becomes `SyntaxProblem` at the spot the parser stopped (no text: `toml`'s
message is English), and every key it recovered still goes through validation. That's what lets a half-broken save still
apply its good keys over the last good theme.

- **Per key** a `KeyStatus` (key, section, `Applied` / `Failed` / `Reserved`, and the key's position), in file order. A
  failed key is absent from `ParsedTheme`'s maps; the host keeps its last good value, or lets it derive when there's
  none. The position lets the frontend's contrast probe point a faint pair at the line of a key that feeds it.
- **Positions** (`position.rs`): byte offsets to 1-based line and character column, clamped to a character boundary so a
  ragged recovered span can't panic. A bad value points at the value; an unknown, misplaced, or reserved key at the key.
- **Did-you-mean** (`suggest.rs`): Levenshtein over characters up to two edits (earliest table key on a tie), then the
  longest real key the typed one starts with (`background-color` → `background`), then the first real key starting with
  the typed one (`pane-header` → `pane-header-background`, three characters at least). Candidates are only keys valid in
  the section the typo sits in, so `[dark]`'s `fnt` suggests nothing rather than the top-level-only `font`.
- **Odd shapes**: a sub-table (`[light.foo]`) is a key whose value is a table, so it's `UnknownKey` or `BadValue`. A
  nested `[light.light]` is `NotAllowedInSection`. A dotted key that turns a value key into a table
  (`surface.raised = …`) is `BadValue`. `light.text = …` is TOML for `[light] text = …`, so it reads as that.
- **Reserved `file-type-*` keys** (for #1857's per-type row colors): `file-type-<category>` and
  `file-type-<category>-selected`, a category of lowercase letters, digits, and inner hyphens. The value is checked as a
  color; a good one gets `ReservedKey` (informational) and status `Reserved`, and nothing is applied.
- **Caps**: 100 problems, then one `TooManyProblems { omitted }`; any key or value a problem echoes is cut at 120
  characters.

## The problem enum

`ThemeProblem { at: Option<TextPosition>, kind: ThemeProblemKind }`, serialized as
`{"at":{"line":12,"column":5},"kind":{"type":"unknownKey","key":"text-mute","suggestion":"text-muted"}}`. The parser
emits the parse-level variants; the host emits the file-level ones (`EmptyFile`, `TooLarge`, `NotText`, `NotAFile`,
`Unreadable`, `FileMissing`, `FileRenamed`, `MissingAtStartup`, `FolderMissing`, `TooManyFiles`) with `at: None`. The
set is closed so the bindings don't churn: `NotAFile` and `Unreadable` cover safe reads (regular files only, permission
and lock failures). Multi-word fields carry an explicit `#[serde(rename)]` (`newName`, `maxBytes`, `maxFiles`), so
`bindings.ts` doesn't hang on specta honoring serde's `rename_all_fields`.

## The merge

`ResolvedTheme::from(&ParsedTheme)` flattens the layers: per mode, the `extends` built-in's values, then the file's top
level, then the file's `[light]` / `[dark]`. So the file beats the built-in at every level, and a file section beats its
own top level. Fonts are one shared map, the built-in's under the file's. `appearance` is the file's, else the
built-in's, else `System`; `name`, `description`, and `author` are never inherited.

A mode is present when the file colors it (top-level colors, or its section, even an empty one), when the file has no
mode sections at all (one palette, or fonts only), or when the extended built-in has it. A file with only `[light]` has
no dark payload, and the host and frontend treat that mode as "no theme" (§ Design decisions, shared colors).

`extends` takes built-in ids only, and a built-in never extends (tested), so the recursion is one level at most.

`ResolvedTheme::to_toml` writes a merge back out as a plain theme file (metadata, fonts, then a `[light]` / `[dark]`
section per present mode; `extends` already flattened in) that `parse_theme` reads back to the same merge
(round-trip-tested). The host persists its last good theme this way, so reading it back re-validates every value against
today's table and grammars (`apps/desktop/src-tauri/src/themes/DETAILS.md` § The last good theme).

**Module layering** (`module-cycles` holds it): `builtin` is a leaf (ids and sources, no parser), `parse` names
`builtin` for `extends`, and `resolve` sits on both. That's why the merge is a `From` on `ResolvedTheme` rather than a
`ParsedTheme::resolve` method, which cargo-modules attributes back to `parse`, and why a built-in is parsed as
`parse_theme(theme.source())` rather than through a method on `BuiltInTheme`.

## Built-ins

`themes/retro-blue.toml` and `themes/classic-gray.toml`, embedded with `include_str!` and parsed by the same parser
(tested clean). Ids `retro-blue` and `classic-gray`. Retro blue's `pane-font` lists `Consolas`, `'Cascadia Mono'`, and
`'DejaVu Sans Mono'` before `monospace`, so Windows and Linux get a real monospace face too.

- **Names**: "Retro blue" (Norton Commander style, CGA palette) and "Classic gray" (Total Commander style), with
  "inspired by …" in the description only: no logos, no claim of affiliation, and no bundled DOS font. Why: Norton
  Commander is Gen Digital's trademark and Total Commander is Christian Ghisler's registered mark; "Midnight …" is
  avoided because GNU Midnight Commander is a third product. Not legal advice: worth a check before marketing pushes
  them harder.
- **What a built-in must cover**: the panes, chrome, dialogs, and every derived group, in under 25 keys. That was the
  test the key set had to pass.

Both pass WCAG AA in every pass the contrast checker's theme tier runs (`scripts/check-a11y-contrast/README.md` § Theme
tier), which cost some authenticity: Retro blue's marked file under the cursor is black on cyan (Norton's yellow on cyan
was 2.7:1; the mark bar and faux bold still say "selected"), its chrome is navy (Norton's cyan bars can't carry cyan
text) and its box edges and cursor outline cyan; Classic gray's light unfocused cursor is a pale `#e4e4e4` (the marked
red must read on it), its light marked red a deeper `#b00000` (the viewer lays it on the navy accent's tint), and its
dark muted text `#b8b8b8` (its faint step reads on the raised surface); Retro blue's muted cyan is `#00dcdc` (it reads
on a striped, lime-tinted pane).

## Dependencies

- **`toml`**, `parse` feature only (no serde layer, no writer). The requirement is `1.1.2`, the version Tauri already
  locks, though crates.io had 1.2.3 (2026-11-25): asking for 1.2 made cargo re-resolve the whole lockfile, swapping
  `windows-sys` and `syn` majors under unrelated crates (verified with cargo 1.100.1, 2026-12-09). Renovate moves the
  one shared `toml` for every user.
- **`serde` + `specta`** (pinned to the app's exact version) for the wire types.

## Completion

`complete.rs`, per mode, on a merged `ThemeValues` (`complete_mode`). Rust does only the contrast math CSS can't on the
Safari 15.4 floor (no relative color syntax, so no "black or white, by contrast"); every other derived token is a
`color-mix()` in `app-theme.css`, readable next to the house values, and the live OS accent keeps flowing through it
without a round trip.

- **House fill**: every plain core input the theme left out (`HOUSE_FILLED_CORE`: `background`, `surface`, `text`,
  `text-muted`, `border`, `selection-text`, the four status hues, `highlight`) takes the house value, so a one-line
  theme derives the rest from house values. The core keys with a "defaults to" of their own aren't filled: `accent` (the
  App color setting decides), `cursor` (the accent at 20%), `cursor-unfocused` (raised surface at 40%), `cursor-text`
  (unset). Nor are `pane-background` and `pane-text`: the sheet follows them to the background and text TOKENS, so
  increase contrast still lifts the pane text (a copied `pane-text` input would pin it at the unlifted text).
- **Hue fill**: the identity hues the sheet reads with no fallback (`HOUSE_FILLED_HUES`: `portal`, the three diff hues,
  the size and age hues) take their house hue as derived inputs, so a starter file keeps them commented. A size or age
  hue is the hue before the sheet's 70% mix (`HouseDefault::Hue`).
- **Hues follow the canvas, not the mode**: the canvas keys (`HOUSE_CANVAS_CORE`: `background`, `surface`, `text`,
  `text-muted`, `border`) fill from the mode, and every other house-filled color from the mode the canvas reads as
  (`canvas_mode`: dark where white beats black on `background`). The house hues are tuned per canvas, so a dark canvas
  in light mode takes the dark-mode reds, greens, and size hues. Why: the contrast checker's edge sweep
  (`edge-dark-canvas-in-light-mode`) failed every light hue on its canvas.
- **Two marked reds, each fitted to its canvas** (`fit_red`): a red that misses 4.5:1 on its canvas steps toward that
  canvas's text until 6:1 (`SELECTION_FIT_TARGET`, the house red's own headroom on white for the stripe, volume tints,
  and cursor fills); a red that reads is left alone, so the house keeps its own.
  - `selection-text` is the PANES' red (the key means "marked files"). House-filled, it's the house red of the mode the
    pane canvas reads as (`canvas_mode(window_fill)`), fitted to the pane.
  - `window-selection-text` (derived; the viewer's `--color-viewer-selection-fg`) is the theme's `selection-text`, or
    the house red of the window canvas's mode, fitted to `background`.
  - Why: one red can't serve a dark pane and a light window (on white it needs luminance ≤ 0.18, on `#1e1e1e` ≥ 0.21).
    With no pane keys both reds are one color; a theme's own red that misses on the window is fitted there only.
- **Pane muted text** (`pane-text-muted`, derived only when a theme sets `pane-text` or `pane-background`): the pane
  text stepped toward the pane canvas by `PANE_MUTED_SHARE` of the mode the pane canvas reads as (a quarter on a light
  pane, the house dark's 13% on a dark one). Why: a quarter put a dark pane's muted text under AA on the focused
  cursor's accent wash over a tint. Without pane keys the sheet keeps the window's muted text, which increase contrast
  lifts; the sheet's increase contrast blocks lift this one toward the pane text the same way.
- **Picks**, each measured on COMPOSITED colors (a translucent color over what it sits on) and each reaching its target
  by construction (`contrast::step_until` walks from the hue toward the target color in 1% steps, then on to black or
  white, one of which always reaches 4.58:1; property-tested on random palettes):
  - An opaque `cursor` (alpha 1, set by the theme): `cursor-text` black or white, `selection-cursor-text` the nearest AA
    step from `selection-text` toward the cursor text, and `cursor-outline` the cursor itself. A translucent cursor
    picks nothing: rows keep their own colors and the house outline.
  - The status `-text` inputs (`danger-text`, `warning-text`, `info-text`, `success-text`): the hue stepped toward
    `text` until AA (plus 0.03, so the browser's unrounded mix still clears it) on the tint it reads worst on
    (`status_text_backdrop`): its status tint on the background, or the strongest tint components lay status text on
    (`mixes::STATUS_TEXT_TINT`, the hue at 22%, the Full Disk Access badge's hover) on the background or the surface,
    whichever sits nearest the text. Why: components mix their own 7–22% tints and solid tints on the surface, and a
    step tuned to the 6% `error-bg` alone fell under AA on them. `portal-text`: the same step on the portal's tint.
  - `control-border`, only when the CSS formula falls short of 3:1 on `background`: bumped toward `text`.
  - Toast glyphs: black or white on the icon fill. Four levels share `toast-glyph` (the better worst case);
    `toast-warning-glyph` is the warning level's.
  - `field-selection-text`, the ink of text selected in a field (`--color-text-on-selection`): the theme's `text` where
    some accent fill clears 3:1 on `background` and 4.5:1 under it, else black, else white. `accent-color.ts` shades the
    fill against this same ink (`lib/theme/DETAILS.md`). Why: Retro blue's cyan on blue leaves no such fill.
  - `contrast-ink`: black or white on `background`, what the sheet's `accent-pop` mixes toward (the house mixes toward
    black in light mode and white in dark, which a dark canvas in light mode inverts). `pane-contrast-ink`: the same on
    the pane (`window_fill`), what `pane-accent-pop`, the focused cursor's stronger hairline, mixes toward.
  - A key the theme sets is never picked over. Every other pick always computes, house inputs included (the house
    anchors, below, hold the house's own hand-tuned values), so the property test checks every pick.
- **Mix constants**: `complete::mixes` (status tints, the portal tint, the control border's text share, the toast fills,
  each with the token that paints it) is THE list `app-theme.css` mirrors. Completion records each mix as it computes it
  (`CompletedMode::tints`); the generated `builtin-themes.resolved.json` carries them, and the contrast checker's
  `TestCompletionTintsMatchTheSheet` holds the sheet's formulas to them for every completed theme. Tune a share in both,
  then re-bless.
- **Derived inputs** (`DERIVED_INPUTS`): the picks that aren't public keys (`danger-text`, the toast glyphs, …), each
  with the house token it stands in for and the public inputs its pick reads (`reads`). The user can't set them; the
  payload carries them, and the desktop key file lists them with `"public": false`.

## House anchors

The house look's values are hand-tuned hexes, and a formula fed the house inputs lands near them, not on them (the house
error text is `#b91c1c`, deeper than the nearest passing step; the house toasts sit on a hand-picked palette; the
Rainbow light sizes are saturated hexes no mix of the muted text reproduces). So each token whose formula misses is
wrapped in the sheet as `var(--theme-house-<id>, <formula>)`, and completion writes `house-<id>` with the house value
while every input the formula reads is the house's (`CompletedMode::is_house`: a public key absent or at its house
value, a derived input whose `reads` all are). Change any one and the anchor drops, so the formula takes over.

- **Why**: the house inputs then reproduce the house look EXACTLY (parity without a tolerance or a per-token exception),
  and a one-line theme moves only the tokens that read that line. The alternative, tuning every formula toward the
  house, can't land on hexes like the Rainbow light palette and would trade sane formulas for curve-fitting.
- **Generated, never hand-kept** (`anchors.rs`, `house-anchors.generated.json` beside `Cargo.toml`): the contrast
  checker derives the table from the sheet and its house snapshot (`scripts/check-a11y-contrast/README.md` § Theme
  layer): which declarations are anchors and what each formula reads come from the sheet, and each value per mode from
  the snapshot, wherever its declaration wins. It refuses an anchor holding two values in one mode and one whose formula
  already lands on the house value. The crate embeds the file and parses it once (`HOUSE_ANCHORS`); a test parses it and
  checks every read names an input.
- **Naming**: `house-<token without color->`, plus `-ic` / `-windows` for a variant block's own anchor. Light and dark
  share a name: each mode's payload carries its own value.
- **Order of blessing**: a sheet change re-blesses the checker's anchor table first, then this crate's generated files
  (the house entry carries the anchors, the desktop key file lists them as `"public": false`).

## The Windows look under a theme

The Windows look's control tokens are WinUI's, fixed per OS mode, and stay so under a theme, except where one paints
text or a fill straight on a themed surface: the menu bar's titles and fills (the bar is transparent over the window)
and the danger button (WinUI's red is tuned for its light fill, so it takes the house look's tokens). `app-theme.css`'s
`[data-look='windows']` block re-points those to theme tokens. Why: a dark canvas in light mode put WinUI's light-mode
ink on it, at 1.3:1. The cost is a small drift from pure WinUI under a theme. The `appearance` doc line asks a theme
with a dark background to set `"dark"`, so native controls and menus match it.

## The payload

`ThemePayload` (`payload.rs`), the wire shape (serde camelCase, `specta::Type`): `appearance`; `light` / `dark`, each
`Option<ModePayload>` (`None` is "no theme" in that mode); `fonts` by key as CSS values (stacks re-quoted, numbers in
decimal); `statuses` and `problems` from the parse. A `ModePayload` holds `inputs` (every input by name, `#rrggbbaa`:
the theme's colors, the house and hue fills, the picks, and the house anchors in force; `accent` only when the theme
names a color), `systemAccent` (`accent = "system"`), and `windowFill` (`pane-background` over `background`, opaque, for
native fills). `From<&ParsedTheme>` merges, completes, and carries the parse's statuses and problems;
`From<&ResolvedTheme>` completes a merge the host built itself (the last good values put back under failed keys).

## The starter file

`starter_theme(Option<&ResolvedTheme>)` (`starter.rs`): the `#:schema` line, a short header, `name = "My theme"`, the
other metadata commented, the fonts, then the colors. A key is active when it has a value of its own (set by the theme,
or a house-filled core input), else commented at its house value in that mode (`accent` as `"system"`); each key's doc
line shows once, above its first appearance. Keys equal in both modes go at the top level, the rest in `[light]` /
`[dark]`; a theme whose two modes are identical gets no sections, and a one-mode theme only its one section. Picks and
the pane aliases stay commented, so they keep following the keys they derive from; `extends` stays commented because the
file already holds every value. Round-trip tests: the house, each built-in, a one-mode theme, and an `extends` one parse
back clean to the same payload.

## Generated files

`generated_tests.rs` regenerates each from the table and diffs it as data against the committed copy
(`CMDR_BLESS_GOLDEN=1 cargo nextest run -p cmdr-theme` rewrites them). Each is in the check runner's
`rustEmbeddedInputs`, so a Rust lane can't cache-skip an edit to one.

- `apps/website/public/theme.schema.json`: the JSON Schema (draft 2020-12) Taplo validates and completes against: flat
  keys, `light` / `dark` objects holding the keys allowed there, the `file-type-*` prefix reserved, descriptions from
  the doc lines.
- `apps/website/src/lib/theme-reference.generated.json`: the website reference page's data (every key's group, kind,
  default, range, and doc; the built-ins with their sources).
- `apps/desktop/src/lib/theme/theme-keys.generated.json`: the frontend's only list of input names (key, `--theme-*`
  input, CSS token, color or font, public or not: derived inputs and house anchors). The desktop gets its own copy: no
  app reads another app's files.
- `scripts/check-a11y-contrast/testdata/builtin-themes.resolved.json`: the completed inputs per mode for the house, each
  built-in, and four synthetic edge themes (black and white, saturated navy, a dark canvas in light mode, dark panes in
  a light window), keyed like the checker's `ThemeInputs` (public key, no `--theme-`), plus each mode's `tints` (the mix
  cross-test's side).
- The edge themes' muted text is as bright as the house dark mode's: the row matrix's muted role (sizes and dates on the
  focused cursor's accent wash over a volume tint) is the strictest pair it faces.
- Read, not written: `house-anchors.generated.json`, which the contrast checker generates (§ House anchors).
- The defaults test holds every `Colors` house value in the table equal to the checker's house snapshot
  (`house-snapshot.golden.json`) for its token.

## The public surface

Capped by `index-crate-isolation` at 26 root promises, every module private and re-exported flat:

- The key table: `THEME_KEYS`, `theme_key`, `ThemeKey`, `KeyGroup`, `ValueKind`, `HouseDefault`.
- Values: `Rgba`, `FontStack`, `FontFamily`, `ThemeValue`, `ThemeValues`, `Appearance`.
- Parsing: `parse_theme`, `ParsedTheme`, `ThemeMetadata`, `KeyStatus`, `KeyOutcome`.
- Problems: `ThemeProblem`, `ThemeProblemKind`, `TextPosition`, `ThemeSection` (`Theme`-prefixed because the app's
  `bindings.ts` is one flat namespace that already holds `cmdr-about`'s `Section`, and specta names a type by its Rust
  ident).
- The merge and built-ins: `ResolvedTheme`, `BuiltInTheme`.
- The payload: `ThemePayload` (what the host emits and every window applies) and `ModePayload` (its per-mode half, a
  field type, so it must be nameable for `specta` and the host's tests).
- `starter_theme`: the host's "Create starter theme" writes its output.

The contrast math, completion, and the generators stay private: the payload is their only output the host needs, and the
generators run as tests.
