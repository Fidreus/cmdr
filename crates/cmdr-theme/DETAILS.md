# cmdr-theme details

The pure half of custom themes (#1632). The design, its 12 decisions, and the milestone plan:
`docs/specs/custom-themes-design.md` and `docs/specs/custom-themes-plan.md`.

## Why its own crate

Everything about a theme that isn't contrast math or I/O is pure string-and-table work, fast to test without the app.
The key table must be the ONE source several generators read (the JSON Schema, the starter file, the website reference,
the contrast checker's house inputs, the desktop's key file), and a crate with no `tauri` is where a generator binary or
a drift test can reach it cheaply. Font availability is the frontend's (a canvas probe), so the crate never asks the OS.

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

## The public surface

Capped by `index-crate-isolation` at 23 root promises, every module private and re-exported flat:

- The key table: `THEME_KEYS`, `theme_key`, `ThemeKey`, `KeyGroup`, `ValueKind`, `HouseDefault`.
- Values: `Rgba`, `FontStack`, `FontFamily`, `ThemeValue`, `ThemeValues`, `Appearance`.
- Parsing: `parse_theme`, `ParsedTheme`, `ThemeMetadata`, `KeyStatus`, `KeyOutcome`.
- Problems: `ThemeProblem`, `ThemeProblemKind`, `TextPosition`, `Section`.
- The merge and built-ins: `ResolvedTheme`, `BuiltInTheme`.

Completion, the payload, and the generators add to this; argue each addition here before raising the ceiling.
