# cmdr-theme

Custom themes minus contrast math and I/O: THE key table, the strict color and font grammars, the TOML parser with a
line and column for every problem, the `[light]` / `[dark]` / `extends` merge, and the built-in themes. Pure and
app-free; the app's `themes/` module hosts it (reading, watching, last good, IPC). Design:
`docs/specs/custom-themes-design.md`.

## Module map

- **keys.rs**: `THEME_KEYS` (name, group, kind, CSS token, house value, range, doc line) and the reserved `file-type-*`
  prefix. **color.rs** / **font.rs**: the value grammars. **parse.rs**: `parse_theme`, per-key statuses. **problem.rs**:
  the closed problem enum. **resolve.rs**: the merge. **builtin.rs** + `themes/*.toml`: the built-ins. **suggest.rs**:
  did-you-mean. Tests: `parse_tests.rs` plus each module's own.

## Must-knows

- **One key table, one source.** The schema, starter file, website reference, contrast checker inputs, and the
  frontend's `--theme-*` names all derive from `THEME_KEYS`. ❌ Never hand-keep a second key list (TS, Go, or docs).
- **No English crosses the wire.** `ThemeProblemKind` carries data (key, value, suggestion, range); the frontend words
  it. ❌ No message strings in a variant; ❌ never classify by `toml`'s error text. Strings in the data are the user's
  file text, to render as text, never markup.
- **The problem enum is closed**, host variants included, so `bindings.ts` doesn't churn. A new variant is a wire
  change.
- **Values leave canonical**: colors as `#rrggbbaa` (`Rgba::to_hex`), font stacks re-quoted from parsed names
  (`FontStack::to_css`). The grammars refuse anything CSS reads as syntax; keep them that narrow.
- **Positions**: 1-based line and CHARACTER column; at the value for a bad value, at the key for an unknown or misplaced
  key. `position.rs` clamps ragged spans, so a recovered parse can't panic.
- **Parsing never fails whole.** Syntax slips are problems and recovered keys still count; a failed key is absent from
  the parse (its status says `Failed`) so the host can keep its last good value.
- **Built-ins never `extends`** (no chains), and parse with zero problems (tested).

Decisions, the public surface, and the house-value rules: `DETAILS.md`.
