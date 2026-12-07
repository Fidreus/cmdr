# Open-with rules (frontend) details

Must-knows live in `CLAUDE.md`. The rule model, the store, and the open path are the backend's:
`apps/desktop/src-tauri/src/file_system/open_rules/` and `apps/desktop/src-tauri/src/file_system/default_app.rs`.

## Where each piece shows

- **Settings**: the "Apps for file types" card on Behavior › Opening files, under the archive Enter choices. Why one
  page: `apps/desktop/src/lib/settings/sections/DETAILS.md` § "Open-with rules".
- **The open**: Enter, double-click, and Open go through `openWithDefaultAppOrExplain`, and Rust applies the rules
  inside `open_path`. The toasts' side: `apps/desktop/src/lib/file-explorer/pane/DETAILS.md` § "Opening a file in its
  default app".
- **The context menu**: "Cmdr rule for .flac files" lives in Rust (`menu/`); it writes through the same rules code and
  broadcasts `open-rules-changed`, which the card follows. The click opens the files in Rust, so the only word the
  frontend gets is `open-rule-set-by-menu`: `rule-set-bridge.ts` turns it into one replaceable toast
  (`OpenRuleSetToastContent`, surface `open-rules-menu-toast`) that says what was saved, or that the usual app is back.

## Rules on a type Enter browses

Two axes decide what happens to a file: browse or launch (Enter follows `behavior.archiveEnter.*`; ⌘↓ always browses, ⇧⏎
always launches), and which app launches it (a rule's, else the OS default). So a rule on `.zip` while zip is set to
Browse is real but never reached by Enter. `enter-browses.ts` answers which of a rule's extensions Enter browses inside,
through the pane's own resolver (`enterActionForFileExtension` in `archive-enter-policy.ts`, fed the `isArchive` rule),
so the two can't disagree; bundles never count (rules name files). Ask counts as not browsing: the popup's Open uses the
rule. Where it browses, the menu's rule toast names Open in app's live key (or the command, with no key), and the card's
row carries `OpenRuleEnterNote.svelte` (live on the Enter settings and the key). Decision: a note on the row, not a
refusal at save time, since the rule is still what Open in app does (#1778).

## The extensions field

`parseExtensionsInput` reads what people type the forgiving way: commas, semicolons, and whitespace all separate, and a
leading `.` or `*.` drops, so `flac, mp3`, `.flac .mp3`, and `*.flac;*.mp3` are the same rule. It lowercases ASCII only
(the backend's form, so `Ä` stays `Ä` like a file's key) and drops repeats, in typed order. It never refuses: `tar.gz`
passes through, and the backend's `badExtension` says why it can't match (a file's key is its LAST dot's tail). Keeping
the judgment in one place is the point.

## The app chooser

`ruleAppOptions` lists the apps that open ALL the typed extensions (`open_rules_apps_for_extensions`, asked again 250 ms
after typing stops, newest answer wins), the OS's default first, then the chosen app if the list doesn't carry it (the
rule's current app, a picker pick, or an app whose candidacy ended when the extensions changed), then "Choose an app…".
A chosen app stays chosen when the list changes: the person picked it, and the backend accepts any app.

An app's identity is its bundle id, else its path (`ruleAppKey`), the same identity Rust uses to join rules.

## The missing-app toast

A persistent warning on the "Opening…" toast's id, so it replaces that toast. "Open in {OS app}" (named by
`defaultAppName(path, { ignoreRules: true })`, or "Open without the rule" when the OS names none) calls back into the
opener with `ignoreRules`, passed in as a prop so the body doesn't import the module that raises it (an import cycle).
"Edit rules" opens Settings at `OPEN_RULES_ANCHOR_ID` (surface `open-rules-toast`).
