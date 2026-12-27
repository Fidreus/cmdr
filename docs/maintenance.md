# Maintenance

Recurring maintenance work that nothing automates, and how often to do it. Git history says when a task last ran; to
plan one, file a card on the backlog board (`docs/tooling/backlog-board.md`).

Dependency and toolchain bumps, GitHub Actions, and security advisories aren't here: Renovate, the `advisories.yml`
workflow, and the weekly `/weekly-upgrades` pass cover them (`docs/guides/update-dependencies.md`).

## Tasks

### Pins and ignores

- **Bump the pinned nightly for `cargo-udeps`, fuzz, and Miri**: the three run on a dated nightly pinned in
  `scripts/check/checks/desktop-rust-cargo-udeps.go`, so a nightly lint tightening can't break the scheduled "Slow
  checks" job out of the blue. Procedure: `scripts/check/checks/DETAILS.md` § "Bumping the pinned nightly". Frequency:
  quarterly.
- **Review the `osv-scanner.toml` ignores**: one beside each lockfile, each entry with its reason and removal condition.
  When an entry's fix has shipped, upgrade and remove it (and its `deny.toml` twin, if any). Frequency: quarterly,
  batched with the allowlist cutback.

### Codebase health

- **Split files that grew too big**: Walk the file-length warnings, pick the worst offenders, and split them into
  focused modules. Frequency: quarterly, or whenever the warning list gets noisy.
- **Cut back allowlists (the non-automated rest)**: Most allowlist staleness is now caught automatically — the
  file-length check shrink-wraps its own allowlist on local runs; svelte-tests removes dead coverage-allowlist entries
  and warns on satisfied ones; a11y-coverage fails on dead/redundant entries; the comment scanners (`bare-poll`,
  `lock-poison`, `log-private-values`, `error-string-match`, `btn-restyle`, `workflows-rustup`) fail on orphaned opt-out
  comments; knip treats unused ignores as errors; stylelint reports needless disables; cargo-deny denies unused allowed
  licenses. What's left for the manual pass: Clippy `#[allow]` attributes, ESLint disable comments outside the
  type-aware lane, and judging the "coverage satisfied" warnings. Frequency: quarterly.
- **Dead code sweep**: Hunt for un-wired features, stale `#[allow(dead_code)]`, unused exports, tautological tests,
  mock-only tests. Frequency: quarterly.
- **AI-smell / inelegance review**: Ask a fresh agent (different from any that wrote the code) to review the codebase
  for inelegant patterns, copy-paste duplication, AI-flavored verbosity, name-restating doc comments, and
  over-abstracted helpers. Then fix what comes up. Frequency: quarterly.
- **Review file structure**: Step back, look at the directory tree, and ask whether things still live in the right
  places after the last quarter of growth. Reorganize where it earns its keep. Frequency: quarterly, or after a major
  feature lands.
- **Replace AI-generated content with handcrafted**: Walk user-facing surfaces (icons, marketing copy, privacy policy,
  error messages) and replace anything that smells like AI slop. Frequency: ad hoc, but check at least quarterly.
- **Review a11y-coverage exemptions**: Walk `scripts/check/checks/a11y-coverage-allowlist.json`; for each exempt
  component, verify the reason still holds and whether a tier-3 a11y test is now practical. The automated check already
  fails on dead/redundant entries, so this is a judgment pass only. Frequency: quarterly, batched with the allowlist
  cutback.

### Documentation hygiene

- **Purge old specs**: Delete or archive `docs/specs/` files for features that have shipped. Migrate any still-useful
  intent into colocated `CLAUDE.md` files. Frequency: quarterly, or right after a feature ships.
- **Refresh `CLAUDE.md` files**: Walk the colocated `CLAUDE.md` files, fix anything stale, fill in gaps where new
  modules are missing one. Frequency: quarterly.
- **Refresh `AGENTS.md`**: Slim it down where it grew, clarify where I've been corrected often, prune stale rules.
  Frequency: quarterly.

### Tooling discipline

- **Tighten linter rules**: Add new Clippy denies, ESLint rules, Stylelint rules where the codebase is ready for them.
  Each tightening means fixing existing violations in the same pass. Frequency: ad hoc, when code reviews surface a
  pattern worth ruling on.

### Per macOS release

- **`MallocLargeCache=0` still works**: The app ships with this undocumented libmalloc knob
  (`docs/notes/performance/malloc-large-cache-2026-11-03.md`). On the new macOS, in the installed app, run a search for
  `*.pdf` and open a 100,000-entry folder, then
  `vmmap -summary "$(pgrep -f '^/Applications/Cmdr.app/Contents/MacOS/Cmdr$')" | grep '^Malloc Large'`. One row is
  right; a `Malloc Large (empty)` row with hundreds of MB means libmalloc stopped honoring it. Confirm with
  `open_cost mount lifecycle <repo>` run with and without the variable (`crates/cmdr-restic/examples/open_cost.rs`), and
  note the macOS version in the note's anchor. Frequency: every macOS major release, and any minor that touches
  libmalloc.

### Test-suite health

- **Quarterly: mutation-testing sweep on hot-spot modules**. Run `cargo mutants` on each module listed in
  `docs/testing.md` § "Hot spots" (cmdr-operations, indexing, file_viewer, file_system/index/store). Triage survivors.
  If mutation score drops below 80% on any of them, add tests to bring it back. The pass is slow (~10–15 min per file on
  this hardware); budget half a day. Record the score in the module's `DETAILS.md`.
- **Per release: E2E suite health check**. Three back-to-back `pnpm check desktop-e2e-playwright` runs. All three must
  be green (no flakes). Look at the slowest 5 tests; if any have crept back to `sleep()`-based waits (the lint catches
  new ones, but existing `eslint-disable` annotations may need re-triaging), replace with `pollUntil`.
- **As needed: surviving `eslint-disable cmdr/no-arbitrary-sleep-in-e2e` annotations**. The lint blocks new sleeps; each
  annotation left is a candidate for `pollUntil`.
- **Quarterly: look for clipped translations**. Run `pnpm i18n:shots:overflow` (`docs/guides/i18n.md` § "Overflow
  capture") and review the screenshots. Missing translations need no pass: `pnpm land` stops on them.
