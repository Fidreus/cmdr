# Themes (Rust host): details

The app side of custom themes (#1632). The pure half, and the payload's shape: `crates/cmdr-theme/DETAILS.md`. The
design and the milestone plan: `docs/specs/custom-themes-design.md`, `docs/specs/custom-themes-plan.md`.

## The selection

`theme.active` (registry: `lib/settings/definitions/appearance.ts`) holds `cmdr` (the house look, the default), a
built-in id (`retro-blue`, `classic-gray`), or `file:<name>.toml`. `Selection::parse` never fails:

- An id this build doesn't know (a newer built-in synced from another Mac, a typo) is `UnknownBuiltIn`: the house look,
  with that problem on the status line.
- A `file:` name must be one bare `*.toml` component: no `/`, `\`, `:` (a Windows drive or stream), NUL, `.`, or `..`.
  Anything else is `BadFileName`, which reports `NotAFile`.

Rust reads the value from `settings.json` through `managed_policy::overlay` (`selection::stored_value`), at launch
(`init`, off the main thread) and whenever `settings::store_watch` says `theme.active` moved
(`FreshKeyMove::ActiveTheme`, routed in `lib.rs`), and again on every policy change. Each read publishes: it stores the
theme for `get_active_theme`'s timeout fallback and emits `cmdr-theme-changed` to every window.

## Finding the file

`folder::locate` (themes folder: `<data>/themes`, from `config::resolved_app_data_dir`, so `CMDR_DATA_DIR` isolates dev
and E2E):

- The folder and the file are canonicalized with `dunce` (no `\\?\` prefix on Windows; one spelling for macOS' `/tmp` and
  `/private/tmp`), and the file's canonical parent must BE the canonical folder.
- A symlink the user placed in the folder is followed wherever it points (the target must be a regular file).
- Exact name first; then a name that differs only in case. macOS and Windows file systems fold case themselves; the
  fallback is for case-sensitive volumes (Linux, a case-sensitive APFS), where an exact match always wins.
- Outcomes: `FolderMissing`, `Missing` (a dangling symlink too), `NotAFile`.

## Reading it

`read::read_source`: open once, check the handle's metadata (a regular file, ≤256 KB, `TooLarge` past it), read at most
the cap plus one byte, drop a UTF-8 byte order mark (Windows editors write one; TOML refuses it), refuse blank text
(`EmptyFile`) and non-UTF-8 (`NotText`). Permission and other open failures are `Unreadable`.

**The one retry** (`read_with_retry`): a read that looks caught mid-save gets one more try after 150 ms (the watcher's
debounce): an empty file, broken UTF-8, a file renamed away for a moment (vim's `backupcopy=no`), a Windows sharing or
lock violation (`OsErrorClass::InUseByAnotherApp`), or a parse with a `SyntaxProblem` (a file cut off mid-write). A bad
value isn't a save in progress, so it reports at once.

## The last good theme

The newest MERGE that applied for the current selection, in memory and in `<data>/themes-last-good.json`
(`{ version, selection, theme }`, written through `private_file::write_atomically`). `last_good::merge`:

- A key that failed keeps its last good value, where it failed: a top-level color in each mode whose own section doesn't
  set it, a section's color in that mode, a font in the fonts, `appearance` as itself. No last good value: it's left out,
  so it derives (completion's house fill covers a failed `background`).
- A top-level color that failed keeps both modes present, as it would have had it parsed (a `[dark]`-only file whose one
  top-level color has a typo stays a two-mode theme).
- A syntax slip or a failed `extends`: every last good value the merge lacks stays, modes included, since the file may
  have said them in the part that didn't parse.
- A file that doesn't read at all keeps the whole last good theme; the payload then carries no parse (`statuses` and
  `problems` empty) and `ActiveTheme.problems` says why.

Decision/Why the persisted copy is a theme FILE (`ResolvedTheme::to_toml`) rather than a payload: it's re-validated on
load by the same parser, so a key-table or grammar change drops stale values instead of painting them, and the merge
needs the theme's own values (a payload has the house fill and the picks mixed in).

Scope: the last good belongs to one selection (exact value). Selecting the house look, a built-in, or an unknown id
clears it; another file overwrites it on its first good read. A missing file at launch paints its persisted last good
(`MissingAtStartup`), else the house look (the `settings.json`-synced-from-another-Mac case). The first read of a session
is the startup read; a later missing file is `FileMissing`.

## The wire

- `ActiveTheme` (`get_active_theme`, `reload_theme`, the event): `selection`, `payload` (`None` = the house look),
  `problems` (the host's: file-level), `accentOverridden`, `appearanceOverridden`. The payload's own `statuses` and
  `problems` are the latest parse's.
- `ThemeList` (`list_themes`): the house look, the built-ins, then up to 200 `*.toml` files sorted by name ignoring case
  (dotfiles skipped), each with its TOML `name`, its file name, `showFileName` when another entry shares the name (a
  built-in included), and `clean` / `problems` / `unreadable` (a reserved-key note doesn't count). Past 200:
  `TooManyFiles`. A missing folder lists nothing: it's created on demand.
- `create_starter_theme` → `{ path, selection }`: `my-theme.toml`, then `my-theme-2.toml`, …, at the painting theme's
  values. Written to a temp sibling, then claimed with a hard link (fails rather than replace); a file system without
  hard links falls back to an exclusive create. Selecting it is the caller's move.
- `open_themes_folder` creates the folder and returns its path for the caller to show (in a pane, like the agent's memory
  folder). `ThemeFolderError`: `unwritable`, `timedOut`.
- `set_theme_support({ colorMix, forcedColors })` and `set_window_material(label, opaque)`: fire-and-forget reports.
- File work runs under `blocking_with_timeout` (5 s); a timeout answers with the last published theme.
- The demo answers the house look and a house-only list, and leaves the two folder commands out
  (`lib/demo/coverage.ts`).

## Policy

`theme.active` reads through `managed_policy::overlay` like any lockable setting. `PolicyPins` (from `locked_settings`'
ids) marks a theme's `accent` overridden when `appearance.appColor` is pinned and the theme sets one, and its forcing
`appearance` overridden when `theme.mode` is pinned. Rust only marks; the frontend's appearance applier and accent source
give the policy precedence. No MDM key pins any of the three today (`managed_policy/DETAILS.md` § Key catalog): the
policy only restricts, and a key that FORCES a look would be a new kind. The plumbing is ready for one.

## Native fills

`fill::Fills` plans; `mod.rs::paint` sets `set_background_color` after the lock is released.

- Opaque windows only: `main`, `shortcuts`, `viewer-*`, `compare-*`, and a glass window (Settings, the queue, Debug) only
  when its opener reports it opened opaque. A fill on a glass window would cover its material.
- Owner: the opener sets the CREATION fill and reports it (`set_window_material`); Rust records the theme fill it would
  have used, and paints every later change. Rust never touches a window that never showed a theme fill (the house look
  moves nothing); a themed window going back to the house look gets the house `background` (`#ffffff` / `#1e1e1e`).
- No fills until the main window's first `set_theme_support`; while forced colors are on or `color-mix()` is missing,
  the target is the house look. A theme with no payload for the current mode is the house look there.
- The mode: the theme's forced `appearance`, else the main window's (`Window::theme`). A scheme flip
  (`WindowEvent::ThemeChanged` on `main`) repaints (`on_scheme_changed`).
- Closed windows drop out of the plan by label (it only keeps open ones), so a reused label starts fresh.

Decision/Why the threading rule: `Window::theme` blocks until the main thread answers, and a window-event handler runs
ON the main thread, so a handler taking the host's lock while a reader holds it and asks `theme()` would deadlock. So
getters run before the lock, painting after it, and main-thread hooks only spawn.

## Tests

`host_tests.rs` (selection, last good across reads and relaunches, the startup and mid-session missing file, policy
marks, support gating, forced colors, one-mode fills, the hand-off) plus each file's own unit tests. Windows paths: the
`\\?\` containment case runs in `folder.rs` under `cfg(windows)` (compiled by `clippy-windows`, run only on a real
Windows machine, `docs/notes/windows-port/`).
