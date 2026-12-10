# Themes (Rust host)

Custom themes' app side. `crates/cmdr-theme/` owns everything that isn't I/O (key table, parsing, merge, completion,
starter text, built-ins); this module reads the selection, the themes folder, and the last good theme, answers the
commands, emits `cmdr-theme-changed`, and paints native window fills. Rust is the ONE source of the applied theme: every
window, restricted ones included, gets it over IPC. Design decisions: `crates/cmdr-theme/DETAILS.md`.

## Module map

- `mod.rs`: the app glue (the host's mutex, `init`, `follow_selection`, `on_policy_applied`, `on_scheme_changed`), the
  commands, `CmdrThemeChanged`. `host.rs`: `ThemeHost`, the state machine, pure of Tauri (`host_tests.rs`).
- `selection.rs`: `theme.active` values and `PolicyPins`. `folder.rs`: the themes folder and `locate`. `read.rs`: safe
  reads plus the one retry. `last_good.rs`: the per-key merge and its persisted copy. `listing.rs`: the theme list.
  `starter_file.rs`: "Create starter theme". `fill.rs`: native fills and `ThemeSupport`. `watch.rs`: the theme file
  watcher (`watch_tests.rs`, real OS events).

## Must-knows

- **A broken save never unpaints.** A failed key keeps its last good value, an unreadable or missing file keeps the
  whole last good theme, persisted in `themes-last-good.json` for the current selection only. It's cache, not truth:
  stored as a theme file and re-parsed on load, so a key-table change drops what no longer passes.
- **A `file:` selection is a bare name inside the folder**, checked on canonical paths (`dunce`); only a symlink the
  user placed there may point out. Reads: regular file, ≤256 kB, UTF-8, one retry when it looks mid-save.
- **❌ Never call a getter that waits on the main thread (`Window::theme`) while holding the host's lock**, and never
  take the lock on the main thread: read first, plan under the lock, paint after. Window-event hooks spawn.
- **No fill until the main window's first `set_theme_support`**, never on a glass window, and none in a mode the theme
  has no payload for. The opener owns a window's creation fill; Rust every later one (`fill.rs`).
- **`theme.active` is a fresh-read key** (`settings::store_watch`): no applier push. It's read through
  `managed_policy::overlay`, and a policy pin on `appearance.appColor` / `theme.mode` marks the theme's `accent` /
  `appearance` overridden (the frontend gives the policy precedence).
- **The watcher runs only while a file theme is selected, `color-mix()` is supported, and the folder exists**; every read
  re-decides (`rewatch`, under the host's lock, then the `WATCH` slot). Its worker re-reads through `read` holding no
  lock; the debouncer's thread only forwards. A re-stat that finds the file unchanged reloads nothing.
- **No English crosses IPC**: host problems are `cmdr-theme`'s closed `ThemeProblemKind` variants.

Flows, decisions, and the per-OS notes: `DETAILS.md`. Read it before any non-trivial work here: editing, planning,
reorganizing, or advising.
