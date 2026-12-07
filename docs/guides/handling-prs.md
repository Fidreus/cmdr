# Handling an outside contributor's pull request

Our own PRs are plumbing that `pnpm land` opens (`scripts/land/CLAUDE.md`), but people send real ones. The goal is that
a contributor does nothing beyond opening one: no rebase request, no formatting fixups, no "please squash". `main` moves
several times an hour, so anything we ask someone to redo is stale before they read the message.

## The flow

1. **Check the CLA first.** A contributor's code lands only after every author of the PR signed `CLA.md` (§ The CLA). If
   the PR's `CLA signed` check is red, wait: its summary already tells them how to sign.
2. **Take the code into a worktree.** `~/.claude/scripts/new-worktree.sh pr<N>-<slug>`, then
   `git fetch origin pull/<N>/head` and `git cherry-pick FETCH_HEAD`. A conflict in a generated file (`bindings.ts`) is
   normal: resolve it and let `bindings-fresh` confirm.
3. **Fix whatever CI would reject, ourselves.** An outside tree is usually not `rustfmt` / `oxfmt` clean, and new
   must-knows can push a `CLAUDE.md` past its word budget. Land those as separate `style:` / `docs:` commits so the
   contributor's own commit stays theirs.
4. **Leave their commit message alone.** It feeds the release notes, but our conventional-commits rule is for us, and
   rewriting someone's words to satisfy it buys nothing.
5. **Land with `pnpm land -record <N>`.** It lands the branch like a plain `pnpm land`, then records the PR as merged
   (below). Re-run it at any stage; once PR N reads merged, it says so and stops.
6. **Comment and thank them**, naming what landed and what we changed on top.

## The CLA

`CLA.md` is the contributor license agreement: authors keep their copyright and grant Rymdskottkärra AB a perpetual,
irrevocable license, relicensing (commercial included) and their past contributions covered. `.github/workflows/cla.yml`
enforces it, with no app to install and no `pull_request_target` (`workflows-hardening` bans it):

- **`CLA signed`** (job `check`) runs on a fork PR's `pull_request` with a read-only token. It reads the signatures and
  goes red naming each unsigned author, with the signing phrase in its job summary. A commit whose email links to no
  GitHub account also keeps it red, since nothing ties it to a signature. Same-repo PRs (`pnpm land`, Renovate, the M1
  agents) skip it, and it isn't a required check, so it never slows a land.
- **Reminder** (job `remind`): every 10 minutes from `main` (a fork PR's own run can't comment), it keeps one "please
  sign" comment on each open fork PR with an unsigned author, naming who. A hidden `<!-- cla-reminder -->` marker finds
  it again, so it's posted once and edited when the list changes. Once everyone has signed, it's edited once more to a
  thank-you (marker kept), and a PR that never had one gets none. It also reaches a first-timer's PR whose `check` waits
  for "Approve and run". `check` and `remind` carry twin "who hasn't signed" scripts: change both together.
- **Signing** (job `sign`): the author comments `I have read the CLA and I agree to it.` on any PR (the PR template says
  so too). `issue_comment` runs `main`'s copy of the file with this repo's token, also for a fork PR, so it can record
  the commenter, thank them on the PR, rerun the red `CLA signed` run, and dispatch `remind` so the reminder flips to
  its thank-you right away (`workflow_dispatch` is the one event a `GITHUB_TOKEN` may start a run with). The comment
  must be the phrase alone, but case, whitespace runs, and trailing `.` / `!` don't matter. A near miss (mentions
  reading the CLA and agreeing, but isn't the phrase alone) gets a reply with the exact line to post.
- **Gotcha / Why:** the match was once exact, and a signer who left off the final period signed nothing, silently.
  Signatures the bot missed get added by hand through the contents API in the bot's JSON shape.
- **Signatures** live in `signatures/cla.json` on the `cla-signatures` branch (account id, login, time, PR, comment URL,
  CLA version), committed through the contents API, so GitHub signs them. Its ruleset
  (`.github/rulesets/cla-signatures.json`) only blocks deletion and force-push, so the bot never fights `main`'s, and
  nothing from it merges anywhere.
- **Write tokens**: `sign`'s `contents: write` and `actions: write` are accepted Scorecard warnings
  (`scripts/check/checks/scorecard-local-baseline.json`); `remind` asks only for `pull-requests: write`.
- **Never asked to sign**: `vdavid`, `renovate[bot]`, `github-actions[bot]`, `dependabot[bot]`, `claude`, and
  `claude[bot]` (`ALLOWLIST` in the workflow).
- **How to check by hand**: the PR's `CLA signed` check, or
  `gh api -H 'Accept: application/vnd.github.raw' 'repos/getcmdr/cmdr/contents/signatures/cla.json?ref=cla-signatures'`
  and look for each commit author's account id.
- **Gotcha / Why:** a new CLA version doesn't ask anyone to sign again: the check matches account ids, whatever
  `cla_version` they signed. Changing that means teaching `check` to compare `cla_version` with `CLA_VERSION`.

## Recording the PR head so GitHub marks it merged

GitHub marks a PR merged only when its head SHA becomes an ancestor of the base branch, or when the merge runs through
GitHub's own API. Cherry-picking rewrites SHAs, so without a record the PR stays open forever. The record is an `ours`
merge of the PR head on top of `main`: it makes the head an ancestor while leaving the tree byte-identical.

`-record N` builds it in a land of its own, after the branch landed: a `record-pr-<N>` branch holding the current
`origin/main` plus that merge (`chore: record PR #<N> as merged`), checked for an empty tree diff and the PR head's
ancestry before it's pushed. It goes through CI like any land, fast-forwards `main`, waits for PR N to read merged, and
deletes the record branch. Since it changes no file, CI skips every lane, the light lane's hygiene included, and goes
green in about a minute (`docs/tooling/ci.md` § The light lane). The why and the mechanics: `scripts/land/DETAILS.md` §
Decision: record a contributor PR in its own land.

- **Gotcha / Why:** the record's diff against `main` is empty, which reads like a mistake. That's what it's for: it
  carries only the ancestry. Don't "clean it up".
- ❌ **Don't put the merge on the content branch.** A merge commit can't ride a rebase, so `land` refuses such a branch
  whenever a conflict with a moved `main` needs one.
- **Gotcha / Why:** the record brings the contributor's own commits into `main`'s history, so their unsigned commits
  land unsigned. The signatures ruleset lets the admin bypass it for this (`scripts/land/DETAILS.md` § The rulesets).

We take these record merges on purpose: the Merged badge is part of what a contributor gets for the work, and a gray
"Closed" reads as a rejection.
