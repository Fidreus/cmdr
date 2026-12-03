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
- `operating-system`'s `match` "the system" hits "The system-wide combo"
  (`settings.behavior.fileSystemWatching.globalGoToLatestShortcut.binding.description`), a global shortcut, not the OS.
  Add "the system-wide" to its `notMatch`, then drop the key exceptions es, pt, and uk carry. (es, pt, uk, zh, zh-Hant)
- `onboarding.stepOptional.indexing.title` ("Drive indexing") is a plain value while its Settings twins gained a
  `windows` branch, so Windows shows two names; fr and pt allowlisted the split in `term-consistency`. Give it the same
  branch. Those twins and `errors.write.cantTellIfSameFile.message` also have byte-identical branches with no stated
  reason. (fr, pt, cs, nl, sv)
- `askCmdr.wake.providerRefusing` (and `askCmdr.providerNotice.*`) write "in Settings" where every sibling pointer
  writes "in settings"; pick one casing. (fr, hu, nl, sv, vi, zh)
- Descriptions: `settings.adb.pathPlaceholder` doesn't say what "it" is (fr, nl, sv); the `placeholders` of
  `operationLog.dialog.checkedCount` and `operationLog.tree.backfillProgress` are empty (de, hu, ru, es, nl, vi, zh,
  zh-Hant); `fileExplorer.functionKeyBar.hiddenToast` and `whatsNew.optOutToast` miss a space after a period (de, ru);
  `errors.write.trashRefused.suggestion.trashNotWritableWithKey` still says "the Mac's main drive" (hu).
- `operationLog.tree.backfillProgress`: "Read" reads as a verb or a participle, and `count` is the total, so a
  participle can't agree with the done count. "{doneText} of {totalText} items read", driven by the done count? (es, sv)
- `errors.listing.nfsMountRefused.*`: no `windows` branch ("this PC"), unlike `servers.refusal.exportRefused`. The
  suggestion's description could say "mount" means the system attaching the share as a volume (cs, ru fold it into
  "connect") and point "privileged ports" at `servers.refusal.reservedPortRequired`. A `windows` branch would also let
  Windows take its own word for mounting (zh-Hant 掛接 vs Linux 掛載). (de, uk, cs, ru, pt, zh-Hant)
- `licensing.section.includedAi` is a plain value whose description says on-device means the Mac, so cs ships "na Macu"
  to Windows too. Make it per-OS or neutral. (cs)
- `ai.secretError.removeBody`: the Linux branches say "Unlock your keyring and try again" (copied from `.body`) where
  macOS and Windows say to delete the entry by hand. Deliberate? Then the description should say so. (zh-Hant)
- `commands.shareMountBack.label`: "its list" is terse, and the `go-back` concept (history navigation) hits it. (uk)
- GNOME "Preferences" capitals: the note should say to capitalize only where the language writes the window title as a
  name in prose (ru keeps «в параметрах»). (ru)
- `ai.local.status*` / `*Detail`: the descriptions don't say WHAT each status is about. "Stopped" / "stays off until you
  start it" is the server, "Unloaded to save memory" / "loads on next use" is the model, and gendered languages need the
  subject (ru, uk, cs, es, pt, fr agree a participle or pronoun with it). Name it in each `@key`. (all)
- `ai.local.statusFailed` ("Couldn’t start"): the `start` concept (a task starting) hits a server starting up, which is
  closer to `start-up`; cs had no `start` ruling and got a tentative `spustit` from this key alone. Scope the concept or
  add a `notMatch`. (cs, all)
- `ai.local.statusUnloaded`: "to save memory" hit the `save` concept (storing); a key-scoped `notMatch` now holds it
  out. "to free memory" would read the same and match nothing. (all)

## For the next translator pass

Locale-side fixes translators found, beyond the stale and missing keys the checks list:

- None open.

## Process feedback

Translators log here every script they wrote and every workaround they needed (the report's Process feedback section,
`translator-instructions.md`): one bullet per item, the tool or step that was missing, and the locale. The lead reads it
after each wave. Two locales logging the same kind of script is a missing tool: build it or fix the brief, then delete
the entries (`docs/guides/multi-agent-refactors.md` § Fan-out sweeps).

- Brief size: per-OS and new-feature briefs still run 60–160k tokens. A keys-only first read (`--compact`), and no
  Translation memory when every key is a per-OS restale, would fit them in one or two Reads. (cs, hu, de, es, fr, nl,
  sv, uk, zh, zh-Hant)
- Overlays in batches: `--lang all` briefs and `i18n:values` leave out `es-419`, which gets no run directory. The brief
  could pre-list the Spain-only forms a batch's `es` values would need a fork for (including tense: `es-419` forks the
  compound perfect to the preterite), and flag a new key whose sibling is forked. A check could also flag an overlay
  fork with a branch byte-identical to English. (es, es-419)
- Batch selection: a `--untranslated` brief selector (coverage's definition, so a second locale needs no hand-built
  `keys.txt`), `i18n:apply --keep-rest`, and a way to add keys to a run's batch. (de, nl, sv, fr, cs, ru, uk, hu)
- "No ruling" terms: show how the catalog already words each one, and any `style.md` / `decisions.md` hit, beside the
  pile, so a first ruling doesn't flag shipped keys; a dry run of `i18n:apply` or `apply-terms` that reports
  catalog-wide drift before writing; read a ruling's `forms` targets as accepted. (es, pt, nl, vi, fr, zh, zh-Hant; the
  `idle` rulings of the 2026-12-03 local-AI batch flagged seven shipped keys in seven locales on the next check)
- `i18n:values`: a `--json` mode, a `--ref <rev>` that prints a past value with escapes, a filter for branches still in
  English, and an `i18n:grep --lang <tag> <regex>` for "how did we ship this word". (fr, hu, de, all)
- Term-consistency allowlist: `i18n-terms` reports a stale entry but never rewrites
  `i18n-term-consistency-allowlist.json`, unlike the shrink-wrapping allowlists; the zh-Hant "Starting" entry was
  dropped by hand. (es, pt, zh-Hant)
- Pile gaps worth adding to `i18n:pile-fetch`: AOSP Settings `strings.xml` (Android labels), xdg-user-dirs `po/`,
  7-Zip's `Lang/*.txt` (archiver dialog terms), and a localized source for Windows shell labels ("This PC", "Empty
  Recycle Bin", "Associated Handles", "Storage"), which every locale now records `tentative`. (all)
- Per-OS rulings: a form scoped to `linuxKde` (beside `windows` / `other`), and per-OS forms that judge block branches
  only, so a Linux-only verb doesn't make plain values drift. Checks could warn when a `windows` branch still uses the
  base form, or when a "no ruling" concept is hit only in a Windows branch. (de, nl, sv, fr, vi)
- Matcher: strip a filename-shaped token (`.fuse_hidden*`) like dotted names, and exempt brand words in the mechanics
  check (`SDKMAN!` needed lookbehinds in es and fr). (all, es, fr)
- `i18n:apply` noise: it asks to add a `sameAsSourceJustification` a key already has, `--dry-run` after a real apply
  reports dropped forks as failures, an overlay run lists never-forked keys as "Not covered", and the write summary
  prints before that list, so a piped `tail` hides it. (es, nl, sv, zh-Hant, es-419)
- Concept hits: settling an unruled concept needs every key its `match` hits beside the locale's value (and which would
  drift); every translator in the 2026-12-03 batch wrote that lookup by hand. Build
  `pnpm i18n:term <concept> --hits --lang <tag>`. (all)
- Brief scope: concepts the lead asks to settle outside the batch, and keys outside the batch that quote a batch label
  (a label that gained a per-OS branch dragged four Windows pointers along), appear nowhere in the brief. List both.
  (hu, sv, pt, uk, fr, cs, vi)
- `--help` fails on `i18n:term`, `i18n:values`, and `i18n:apply` (unknown option); `i18n:values --keys` aborts on one
  unmatched glob and has no `--grep <English text>`; the scoped `check-locale` doesn't print the locale-wide drift count
  a translator must not grow; the brief doesn't say `i18n:apply` takes keys outside `keys.txt`, nor how to keep an empty
  per-OS branch. (all, nl, uk, de, cs)
- Parallel runs: the `--parallel` block doesn't say whether `i18n-term-consistency-allowlist.json` counts as shared;
  this batch let each translator add a reasoned entry for its own locale. (fr)
