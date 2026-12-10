# cmdr-theme

Custom themes minus I/O: THE key table, the value grammars, the TOML parser, the `[light]` / `[dark]` / `extends` merge,
completion into the payload, the starter file, and the built-ins. Pure and app-free; the app's `themes/` module hosts
it. The feature's design decisions live in `DETAILS.md`.

## Module map

- **keys.rs**: `THEME_KEYS` and the reserved `file-type-*` prefix. **color.rs** / **font.rs**: grammars. **parse.rs**,
  **problem.rs**, **suggest.rs**: parsing, the closed enum, did-you-mean. **resolve.rs**: the merge. **builtin.rs** +
  `themes/*.toml`. **contrast.rs**: WCAG math. **complete.rs**: house fill, picks, mixes. **anchors.rs**: the
  checker-generated house anchors. **payload.rs**, **starter.rs**. `generated_tests.rs`: the generated files' drift
  tests.

## Must-knows

- **One key table, one source.** The schema, starter file, website reference, contrast checker inputs, and the
  frontend's `--theme-*` names all derive from `THEME_KEYS`. ❌ Never hand-keep a second key list (TS, Go, or docs).
- **No English crosses the wire.** `ThemeProblemKind` carries data; the frontend words it. ❌ No message strings in a
  variant; ❌ never classify by `toml`'s error text. Strings in the data are the user's file text: render as text.
- **The problem enum is closed**, host variants included: a new variant is a wire change.
- **Values leave canonical**: colors as `#rrggbbaa`, font stacks re-quoted from parsed names. The grammars refuse
  anything CSS reads as syntax; keep them that narrow.
- **Positions**: 1-based line and CHARACTER column, at the value for a bad value, at the key for a bad key.
- **Parsing never fails whole.** Syntax slips are problems and recovered keys still count; a failed key is absent from
  the parse (status `Failed`) so the host can keep its last good value.
- **Built-ins never `extends`**, and parse with zero problems (tested).
- **Picks run on composited colors and always reach their target** (property-tested). Only contrast picks CSS can't make
  live in Rust; everything else derives in `app-theme.css` from `complete::mixes`, the ONE list it mirrors.
- **House anchors hold the house look exactly**: while every input a formula reads is the house's, completion writes the
  token's house value (`--theme-house-*`). The checker generates the table; ❌ never hand-edit it.
- **Generated files are never hand-edited**: a table change re-blesses them all (`CMDR_BLESS_GOLDEN=1`) in the same
  commit; after a sheet change, the checker's anchor table first. `DETAILS.md` § Generated files.

Design decisions, completion, house anchors, and the public surface: `DETAILS.md`. Read it before any non-trivial work
here: editing, planning, reorganizing, or advising.
