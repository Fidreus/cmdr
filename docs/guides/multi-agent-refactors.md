# Multi-agent refactors

The playbook for any multi-milestone or parallel-agent effort in Cmdr (it shipped the explorer architecture refactor:
about 40 agents, zero regressions).

## Landing rules (each one cost real CI time when missed)

- **One land run at a time.** Batch every branch that hasn't had a land run (a `-no-wait` light run doesn't count) into
  ONE land: cherry-pick them onto a fresh worktree from `origin/main`, resolve conflicts once, run the checks the merge
  touched, and `pnpm land` it in the background. A failed land's fix folds into the next batch, never a parallel land.
  **Why**: each land run holds the macOS runner (mostly the M1's four slots, `docs/tooling/ci.md`) and many Linux ones
  for its whole run (`pnpm land eta`).
- **A branch with a green land run lands as it is**, one after another and outside any batch: `pnpm land` merges it with
  no new CI run, so batching throws that green away (`scripts/land/DETAILS.md` § Decision: land a pushed head as it is).
- **Heavy checks run once, on the batch.** Agents run only `--fast`, `svelte-tests-related`, and their touched Rust
  tests, then commit and push: no plain `pnpm check`, no land. The lead (or an integrator agent) reconciles the
  branches, runs plain `pnpm check` once (it scopes itself to the batch), and hands each failure to its owner
  (`SendMessage`) or a fixer. **Why**: on 2026-12-15, ten batches each ran their own heavy checks and land: load hit ~90
  on the laptop and ~79 on the M1, macOS tests timed out, and 85 Linux jobs queued. Reconciled once, the same ten went
  green on the first land run.
- **The lead decides when a branch lands; an agent with an open PR lands it itself** when told. The lead never relands
  an agent's commits from its own branch: that ran CI twice four times by 2026-12-09 (`scripts/land/DETAILS.md` §
  Decision: adopt the open PR that carries the same commits). Once a batch is on `main`, close its PRs and remove their
  worktrees with `remove-worktree.sh --force`.

## The loop

1. **Plan.** A planner writes a plan in `docs/specs/`: loud rules, a fresh grep of the code, milestones with Scope /
   Intentions / Landmines / Test plan / DONE, and an invariants footer. Intent, not only steps, so agents can adapt.
   Then review rounds, each a NEW agent from a new angle, until one finds nothing (usually 3–4): each round tends to
   catch a real design bug before any code. Template: `command-handler-record-plan.md` in git history.
2. **Execute.** One agent per milestone, sequentially, with a bounded scope (agents skip parts and overrun into the
   next). It reports in ≤350 words. The lead reads every spec and diff and delegates all debugging.
3. **Characterize, then convert** risky rewrites: tests pinning CURRENT behavior land first as their own milestone. Pin
   reality, not the plan, and see timing-sensitive pins go red.
4. **Gates.** `AGENTS.md` § "Checker script", plus `desktop-e2e-linux` when touching its surface. A flake that goes
   isolated-green twice (`e2e-linux.sh --grep`) counts as green; a failure in the change's own surface is real.
5. **Close out.** An adversarial conformance review against the invariants, plus a docs-audit agent that reads ALL
   commit bodies and checks every touched `CLAUDE.md`. Strip milestone tags from code, test names, and docs:
   `rg -n '\b(M[0-9][a-z]?|Milestone\s*[0-9]|Phase\s*[0-9])\b' <touched paths>`.

## What works (from the 2026 holiday run)

- **Build on the Macs, not in the cloud**: pieces of similar size took 35–70 minutes there and up to five hours on a
  cloud machine, mostly waiting for Rust builds.
- **About three agents at once.** Above that, disk space (each worktree's `target/` plus its Linux Docker volume) and
  tests slowed down by load cost more than another agent gains.
- **Plant a violation to prove a check**, when you add one and again after moving code: a check that skips a missing
  path still says OK. After one move, three had gone blind. What else a move out of the app breaks:
  `docs/guides/adding-a-crate.md` § "Moving code out of the app".
- **Try user-facing changes in the running app** as part of the review: some bugs show only there (#2538, on a mounted
  share).

## Every brief carries

- Every added or changed E2E spec runs for real before a push; a "not run" needs a reason.
- Foreground only: Bash `timeout` 600000, `cmd > log 2>&1; echo "EXIT=$?" >> log`; a backgrounded one gets
  `until grep -q '^EXIT=' log; do sleep 15; done`. A background command never wakes a subagent.
- Stop your own background shells and monitors before the final report.
- Parallel code editors get `isolation: "worktree"` and run `git` as plain separate commands: Claude Code refuses one in
  `<(...)`, a loop, or after a computed `cd` (seen 2026-11-12). Read another branch with `git show <branch>:<path>`.

## Fan-out sweeps

Many independent agents over a long list (for example, one doc per language):

- **Pilot ONE agent first**, read its workarounds (Process feedback, scratchpad scripts), fix the tooling or brief, then
  fan out. Two agents writing the same script means a missing tool. **Why**: on 2026-11-12, 13 translators each rebuilt
  a catalog write-back script (~850 lines) and none reported it.
- **Cap concurrency at ~3 agents**: a 14-agent burst got rate-limited and agents silently finished partial.
- **Enter the worktree before spawning; give ABSOLUTE write paths** (subagents inherit the lead's worktree and cwd).
- **Terse returns, output to files**, one line per item; a progress file survives compaction.
- **Guardrails in the prompt** (ground claims locally, mark web-only as unverified, no literal tool-call tags), then a
  meta-check round of independent reviewers against ground truth to catch fabrications.
