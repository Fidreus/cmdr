# Source queue

Translators log English-side problems here while translating: ambiguous or inconsistent English, a weak `@key`
description, a missing screenshot, or a rule every language should follow. One bullet per item, at most two lines: the
key(s), what's wrong, the suggested fix. The lead fixes the English, the description, or the shared docs (promoting a
rule into `translation-principles.md` or `translator-instructions.md`), then deletes the entry; git keeps the history.
Process feedback (a translator's homemade scripts and workarounds) goes under its own heading at the end.

## Open

- Screenshots: `mtp-browse.png` doesn't show the `mtp.readiness.connecting` row, and the AI suggestions dialog keys ship
  without any (the pills and fact lines need them most). Width budgets need pictures too: the Servers list's F-key bar
  (`fileExplorer.network.servers.addServerKey`) and the slot under the progress bars
  (`fileOperations.transferProgress.outgrewCount`). Needs a `pnpm i18n:shots` run with the Mac left alone. (all)
- Counted nouns in the RAW `errors.*` family can't take an ICU plural, so Slavic locales still need a colon form:
  `errors.write.trashRefused.message.*`, `errors.write.deviceDisconnected.sided.*`,
  `errors.eject.unmountRefusedByProcesses`, `errors.write.permissionDenied.deletedSoFar`. Word around the count, or give
  the raw path a plural. Needs David (#739). (uk, cs, ru)
- `menu.window.zoom` and `menu.view.zoom` are both "Zoom", so cs, fr, and uk keep a `zoom` exception; split the English
  or accept it. Needs David: it renames a menu item. (uk)
- "Couldn't X" sentences naming Cmdr as the subject (`search.coverage.line.failedRoots`) collide with an impersonal
  pattern ("X ließ sich nicht öffnen") because `dont-translate` demands "Cmdr". May an actor-only "Cmdr" drop? Needs
  David (#739). (de)
- `aboutThis.what.file` ("File", the item kind) shares its English with `menu.bar.file`, which Apple localizes as a menu
  name (sv `Arkiv`, de `Ablage`), so `term-consistency` needs a reasoned allowlist entry (sv and de added one). Needs
  David's consent (#739). (sv, de)
- `commands.fileTellMeAbout.label` and `aboutThis.continueInAskCmdr.draft` are the user speaking TO Cmdr, which no
  formality ruling covers (de took du, fr vous, cs the vy-plural). Needs David (#739). (cs)
- `menu.view.showMenuBar` and `settings.appearance.menuBar.label` share English, so `term-consistency` forces one form;
  both use the settings form today. Split them with a reasoned allowlist entry if David prefers the menu register
  (#739). (nl, ru)
- `settings.fileOperations.mtpEnabled.description`: "“Android Auto” works too" is unclear (a USB mode that also allows
  file transfer?). Needs David's meaning (#739). (all)

## For the next translator pass

Locale-side fixes translators found, beyond the stale and missing keys the checks list:

- vi: `search.coverage.deniedFullDiskAccess` and `search.coverage.setUpFullDiskAccess` say `quyền truy cập toàn bộ đĩa`,
  but Apple's pane is `Quyền truy cập đầy đủ vào ổ đĩa`;
  `settings.behavior.fileSystemWatching.lowDiskSpaceNotifications.label` uses `Thiếu`, which vi's `free-space` ruling
  avoids.
- hu, cs: `settings.askCmdr.interactiveModel.placeholder` should quote the `sameAs` label exactly (cs also lacks a
  no-break space).
- fr, de, hu, ru: the `windows` branches of `menu.app.settings`, `fileExplorer.functionKeyBar.hiddenToast`,
  `fileExplorer.quickFilter.intro.openSettings`, `onboarding.stepBeta.signup.unreachable`, `whatsNew.optOutToast`, and
  `ai.cloudConsent.logsNote` name the settings window; use Microsoft's word where it differs (es and pt already do).
- New concepts with no rulings yet: `ai-take`, `operating-system`, `system-drive` (nl, pt, uk, vi, and zh reuse the
  words `fileExplorer.dirSize.pausedForSpaceOtherDrive` ships), `hardware`, `library-folder`, `dev-tool`, and
  `photo-location`.

## Process feedback

Translators log here every script they wrote and every workaround they needed (the report's Process feedback section,
`translator-instructions.md`): one bullet per item, the tool or step that was missing, and the locale. The lead reads it
after each wave. Two locales logging the same kind of script is a missing tool: build it or fix the brief, then delete
the entries (`docs/guides/multi-agent-refactors.md` § Fan-out sweeps).

- Being built (#739): `i18n:apply` across several locales in one call and syncing missing batch keys itself (with a
  brief warning), `i18n:pile` with several `--lang`, `i18n:apply-terms --help` plus a duplicate key-scoped `notMatch`
  refusal and a replaced-`note` warning, more everyday words out of "No concept yet", and no coverage finding for a
  deliberately empty English branch.
- Brief size: per-OS and new-feature briefs still run 60–160k tokens. A keys-only first read (`--compact`), and no
  Translation memory when every key is a per-OS restale, would fit them in one or two Reads. (cs, hu, de, es, fr, nl,
  sv, uk)
- Overlays in batches: `--lang all` briefs and `i18n:values` leave out `es-419`, which gets no run directory. The brief
  could pre-list the Spain-only forms a batch's `es` values would need a fork for (including tense: `es-419` forks the
  compound perfect to the preterite), and flag a new key whose sibling is forked. A check could also flag an overlay
  fork with a branch byte-identical to English. (es, es-419)
- Batch selection: a `--untranslated` brief selector (coverage's definition, so a second locale needs no hand-built
  `keys.txt`), `i18n:apply --keep-rest`, and a way to add keys to a run's batch. (de, nl, sv, fr, cs, ru, uk, hu)
- "No ruling" terms: show how the catalog already words each one, and any `style.md` / `decisions.md` hit, beside the
  pile, so a first ruling doesn't flag shipped keys; a dry run of `i18n:apply` or `apply-terms` that reports
  catalog-wide drift before writing; read a ruling's `forms` targets as accepted. (es, pt, nl, vi, fr, zh, zh-Hant)
- `i18n:values`: a `--json` mode, a `--ref <rev>` that prints a past value with escapes, a filter for branches still in
  English, and an `i18n:grep --lang <tag> <regex>` for "how did we ship this word". (fr, hu, de, all)
- Term-consistency allowlist: `i18n-terms` reports a stale entry but never rewrites
  `i18n-term-consistency-allowlist.json`, unlike the shrink-wrapping allowlists. (es, pt)
- Pile gaps worth adding to `i18n:pile-fetch`: AOSP Settings `strings.xml` (Android labels), xdg-user-dirs `po/`,
  7-Zip's `Lang/*.txt` (archiver dialog terms), and a localized source for Windows shell labels ("This PC", "Empty
  Recycle Bin", "Associated Handles", "Storage"), which every locale now records `tentative`. (all)
- Per-OS rulings: a form scoped to `linuxKde` (beside `windows` / `other`), and per-OS forms that judge block branches
  only, so a Linux-only verb doesn't make plain values drift. Checks could warn when a `windows` branch still uses the
  base form, or when a "no ruling" concept is hit only in a Windows branch. (de, nl, sv, fr, vi)
- Matcher: strip a filename-shaped token (`.fuse_hidden*`) like dotted names, and exempt brand words in the mechanics
  check (`SDKMAN!` needed lookbehinds in es and fr). (all, es, fr)
- `i18n:apply` noise: it asks to add a `sameAsSourceJustification` a key already has, `--dry-run` after a real apply
  reports dropped forks as failures, and an overlay run lists never-forked keys as "Not covered". (es, nl, sv, zh-Hant,
  es-419)
