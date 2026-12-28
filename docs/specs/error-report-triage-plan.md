# Error report triage

**The quest**: tell a bug we already fixed, a bug we know, and a new bug apart without opening bundles, and keep one
install's flood cheap. Issue: [#108](https://github.com/getcmdr/cmdr/issues/108).

## What's built

Each part is described beside its code:

- **Signatures in the app**: `apps/desktop/src-tauri/src/logging/DETAILS.md` § "Error signatures", and what a report
  carries in `apps/desktop/src-tauri/src/error_reporter/DETAILS.md` § "What we send".
- **The registry, the counts, and the daily limits** (three full reports per signature, 20 in all, per install and day):
  `apps/api-server/src/telemetry/DETAILS.md` § "Signatures and daily limits".
- **A comment instead of a second card**: `apps/api-server/DETAILS.md` § "The reports repo".

What's open below is what changes a signature's status. Until it's built, every signature stays `new`.

## Loud rules

- ❌ Never group or classify errors by their rendered message (`AGENTS.md`). The signature is the only key.
- ❌ The triage agent never sets `fixed` or `ignored`. `fixed` comes only from a released trailer, `ignored` only from
  David.
- ❌ Reports gain nothing beyond the fields they have now.
- ❗ Retention and the privacy page move in the same commit (`apps/api-server/DETAILS.md` § "Data retention").
- ❗ TDD for the classification and the version compare.

## 1. Marking fixes

- **The trailer**: a fix commit ends its body with `Fixes-error: e_3f9a2c1b0d`, one line per signature. Downgrading
  noise to warn is a fix too. The convention goes in `docs/tooling/feedback-and-error-digest.md`, the doc every agent
  chasing a report reads, with a one-line pointer in `error_reporter/CLAUDE.md`.
- **The release** reads the trailers between the previous tag and the new one after the publish succeeds
  (`git log --format='%(trailers:key=Fixes-error,valueonly)' <previous tag>..<new tag>`) and hands
  `{ version, fixes: [{ sig, commit }] }` to an authenticated Worker route. Every listed signature that isn't `ignored`
  becomes `fixed`, with `fixed_in` set to this version. The columns are there (`error_signatures.status`, `fixed_in`);
  the route, its token, and the step aren't.
- **Idempotent**: running the step twice writes the same rows. When it fails, the release is already out, so the run
  warns and `docs/guides/releasing.md` gets a one-line recovery note.

## 2. Regressions and tail

- A hit from `fixed_in` or later on a `fixed` signature is a **regression**: its status goes back to `new`, its card
  says so, and so does the digest.
- A hit from an older version is **tail**: expected, and shrinking as installs update. It files nothing and stays a
  count. This also ends today's one new card each time a card is closed while old versions still send the error.
- **Version compare**: a small tested helper in the Worker. A pre-release suffix sorts below its release. Intake has to
  keep the version of each counted report for this; today only stored reports have one.
- **`ignored`** files nothing either. It should stay nearly empty: error level means a Cmdr bug by policy
  (`error_reporter/CLAUDE.md`), so noise gets downgraded to warn and marked fixed.

## 3. The triage agent

- `scripts/report-triage/` reads a signature's status and card instead of telling duplicates by reading them.
- When it closes a card as a duplicate, the signature has to move to the card that stays open. Until then, the next
  report of that kind finds a closed card and files a new one.
- **`known`** is what a triaged signature becomes.
- **Renamed kinds**: a reworded message or a renamed target is a new signature. An `alias_of` column would let the agent
  link it to the one it continues, with the counts rolling up.

## 4. Numbers

The digest and the morning brief show stored reports only. A day's counted-only reports show up as "Reports so far" on
the signature's next comment. A "kinds of error, most reports first" list in the morning brief would close that gap.

## Open questions

1. **Your own installs in the numbers**: want them split out? The daily key can't tell them apart, so this needs a
   marker the app sends.

## Later

- **Counting without uploading**: past the limit the app still uploads the bundle for the server to drop. The 429 could
  tell it to send only signatures until the next UTC day.
- **A registry view** in the analytics dashboard.
- **Tell the reporter**: the toast says the next update fixes it.
- **Fatal panics** (`crash_reports`) join the same registry.
