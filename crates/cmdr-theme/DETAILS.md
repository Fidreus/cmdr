# cmdr-theme details

The pure half of custom themes (#1632). The design, its 12 decisions, and the milestone plan:
`docs/specs/custom-themes-design.md` and `docs/specs/custom-themes-plan.md`.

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
- **CSS tokens that don't exist yet** (named here first, added to `app.css` as house-valued aliases):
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
  characters a name.
- **Numbers**: TOML integers in any radix, range-checked per key (`pane-font-size` 9–24, `pane-font-weight` 100–900). A
  float or a string is `BadValue { expected: Integer }`.

## Parsing

`parse_theme` reads the file with `toml`'s `DeTable::parse_recoverable`, which keeps byte spans for every key and value
and recovers past syntax slips. Each slip becomes `SyntaxProblem` at the spot the parser stopped (no text: `toml`'s
message is English), and every key it recovered still goes through validation. That's what lets a half-broken save still
apply its good keys over the last good theme.

- **Per key** a `KeyStatus` (key, section, `Applied` / `Failed` / `Reserved`), in file order. A failed key is absent
  from `ParsedTheme`'s maps; the host keeps its last good value, or lets it derive when there's none.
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
set is closed so the bindings don't churn: `NotAFile` and `Unreadable` are there for safe reads (regular files only,
permission and lock failures), and `BadValue` / `BadFontStack` / `TooManyProblems` for shapes the first sketch didn't
name. Multi-word fields carry an explicit `#[serde(rename)]` (`newName`, `maxBytes`, `maxFiles`), so `bindings.ts`
doesn't hang on specta honoring serde's `rename_all_fields`.

## The merge

`ResolvedTheme::from(&ParsedTheme)` flattens the layers: per mode, the `extends` built-in's values, then the file's top
level, then the file's `[light]` / `[dark]`. So the file beats the built-in at every level, and a file section beats its
own top level. Fonts are one shared map, the built-in's under the file's. `appearance` is the file's, else the
built-in's, else `System`; `name`, `description`, and `author` are never inherited.

A mode is present when the file colors it (top-level colors, or its section, even an empty one), when the file has no
mode sections at all (one palette, or fonts only), or when the extended built-in has it. A file with only `[light]` has
no dark payload, and the host and frontend treat that mode as "no theme" (spec decision 5).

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
`'DejaVu Sans Mono'` before `monospace`, beyond the spec's sketch, so Windows and Linux get a real monospace face too.
Names say "inspired by" only, in the description (trademarks, spec decision 11).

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
  (unset). `pane-background` and `pane-text` copy the completed `background` and `text`.
- **Picks**, each measured on COMPOSITED colors (a translucent color over what it sits on) and each reaching its target
  by construction (`contrast::step_until` walks from the hue toward the target color in 1% steps, then on to black or
  white, one of which always reaches 4.58:1; property-tested on random palettes):
  - An opaque `cursor` (alpha 1, set by the theme): `cursor-text` black or white, `selection-cursor-text` the nearest AA
    step from `selection-text` toward the cursor text, and `cursor-outline` the cursor itself. A translucent cursor
    picks nothing: rows keep their own colors and the house outline.
  - The status `-text` inputs (`danger-text`, `warning-text`, `info-text`, `success-text`) and `portal-text`: the hue
    stepped toward `text` until 4.5:1 on its tint.
  - `control-border`, only when the CSS formula falls short of 3:1 on `background`: bumped toward `text`.
  - Toast glyphs: black or white on the icon fill. Four levels share `toast-glyph` (the better worst case);
    `toast-warning-glyph` is the warning level's.
  - A key the theme sets is never picked over.
- **Mix constants**: `complete::mixes` (status tints, the portal tint, the control border's text share, the toast fill)
  is THE list `app-theme.css` mirrors (cross-tested against the sheet once it exists). Tune a share there, then
  re-bless.
- **Derived inputs** (`DERIVED_INPUTS`): the picks that aren't public keys (`danger-text`, the toast glyphs, …), each
  with the house token it stands in for. The user can't set them; the payload carries them, and the desktop key file
  lists them with `"public": false`.
- **House parity caveat**: the house look's status texts are hand-tuned deeper hexes (`--color-error-text` `#b91c1c`),
  while completion takes the NEAREST passing step (`#d32f2f` already passes 4.5:1 on its light tint), so the house
  entry's picks don't reproduce those tokens exactly.

## The payload

`ThemePayload` (`payload.rs`), the wire shape (serde camelCase, `specta::Type`): `appearance`; `light` / `dark`, each
`Option<ModePayload>` (`None` is "no theme" in that mode); `fonts` by key as CSS values (stacks re-quoted, numbers in
decimal); `statuses` and `problems` from the parse. A `ModePayload` holds `inputs` (every input by name, `#rrggbbaa`:
the theme's colors, the house fill, and the picks; `accent` only when the theme names a color), `systemAccent`
(`accent = "system"`), and `windowFill` (`pane-background` over `background`, opaque, for native fills).
`From<&ParsedTheme>` merges, completes, and carries the parse's statuses and problems; `From<&ResolvedTheme>` completes
a merge the host built itself (the last good values put back under failed keys).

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
  input, CSS token, color or font, public or derived). The desktop gets its own copy: no app reads another app's files.
- `scripts/check-a11y-contrast/testdata/builtin-themes.resolved.json`: the completed inputs per mode for the house, each
  built-in, and three synthetic edge themes (black and white, saturated navy, a dark canvas in light mode), keyed like
  the checker's `ThemeInputs` (public key, no `--theme-`).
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
