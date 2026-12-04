# Slow-checks fixer agent

A headless Claude Code run on the M1 box, started hourly by launchd as the restricted `agents` user. Its first job is
each red nightly "Slow checks" or CodeQL run on `main`: the workflow's `report` job files an issue (`slow-checks` or
`codeql`, via `.github/actions/red-run-issue`), and the agent reruns an outside blip, lands a clear fix through
`pnpm land`, or writes up what needs David. With no such issue, the hour goes to a red Renovate PR: a sandboxed agent
fixes our code for the bump, and the launcher pushes the fix for David's one-click approval.

- `run.sh`: the launcher (finds the issue and run, mints the App token, claims the issue, readies a worktree, starts
  `claude -p`, watches the claim, cleans up). `claim.sh`: the board claim. `prompt.md`: the agent's instructions.
- `renovate.sh` (sourced by `run.sh`), `renovate-prompt.md`, `renovate-settings.json` (its sandbox): the Renovate job.

## Must-knows

- **Rule of Two**: it takes untrusted input and can change Cmdr, so it holds nothing sensitive: the `agents` user, its
  own secret store, and a GitHub App token (DETAILS § Credentials). ❌ Never hand it a token of David's or run it as his
  user.
- **The Renovate job runs untrusted CODE** (the new versions' build scripts), so its agent gets no credentials and no
  way out of its worktree, and the launcher runs no PR code and never runs git inside that worktree. ❌ Don't loosen
  `renovate-settings.json` or `env -i`, or let the launcher build there (DETAILS § Red Renovate PRs).
- **It never reads issue or PR comment TEXT**: the repo is public. `run.sh` reads `github-actions` comments only for run
  ids; `claim.sh` and `renovate.sh` read only a comment's author association and time.
- **It never works on something taken**: a card in Implementing, a maintainer's comment since the report, or a Renovate
  head someone else pushed. The issue job claims the card and stands down on a takeover (DETAILS § The claim).
- **Sensitive paths never auto-land**: CI holds `CI OK` red on an App PR touching
  `.github/workflows/sensitive-paths.txt` until `vdavid` approves its head. Every Renovate fix hits it (lockfiles), on
  purpose. ❌ Don't move the list or the gate out of `.github/workflows/` (DETAILS § The sensitive-path gate).
- **The idle check runs before the token mint**, anonymously, so an idle hour holds no token.
- **Issue notes go in the BODY** (no email); it comments only for the claim and when David's call is needed.
- **It never loosens anything to go green** and never adds a dependency, and the Renovate job never moves a dependency
  version. Those need David, so it writes a recommendation.
- **Each red thing gets a bounded number of tries**: one rerun per red run (attempt 1 only), `handled-runs` before an
  issue run starts, and two attempts per Renovate PR, then `needs-human`.

Credentials, paths, install, and the design decisions: `DETAILS.md`.
