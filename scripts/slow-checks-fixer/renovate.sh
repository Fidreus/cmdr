# shellcheck shell=bash
# shellcheck disable=SC2154,SC2034 # run.sh sets the shared vars this reads, and its cleanup trap reads `refresher`
# shellcheck disable=SC2016 # the backticks in the PR comments are Markdown
# The fixer's second job: a Renovate PR whose CI went red for a reason the Renovate finisher can't fix (a bump that
# breaks compilation, a new lint rule flagging our code, a changed API). Sourced by run.sh when no red-run issue has
# work, so it shares run.sh's token handling (`mint_token`, the git credential helper, GH_CONFIG_DIR), its helpers, and
# its cleanup trap. DETAILS.md § Red Renovate PRs is the design; this header is the safety argument.
#
# Rule of Two: this job's input is untrusted in a way the slow-checks job's isn't. Building the PR runs the NEW
# dependency versions' build scripts, proc macros, and install scripts, and the agent reads their source and
# changelogs. So the agent gets neither credentials nor any way to change things outside its worktree:
# - It runs under `env -i` in Claude Code's sandbox (`renovate-settings.json`): no token in its environment, the
#   account's secret store, signing key, and this run's token dir unreadable, no `gh`, no MCP, no hooks, and it can't
#   commit (the clone's git dir isn't writable). Its output is its worktree's diff plus three files in `out/`.
# - This launcher runs NO code from the PR (no install, no build, no git inside the worktree; see `remove_run`). After
#   the agent exits, it refuses any change to CI, the checks, landing, the agents, dependency manifests, locks, and
#   pins (`refuse_path`), commits the rest signed, pushes it to the PR branch, and turns on auto-merge, which still
#   waits for David's approval: every Renovate PR touches a lockfile or manifest, so CI's sensitive-path gate holds
#   `CI OK` red until he approves the new head, and the "PR with approval" ruleset wants an approval anyway.
# - It never lands anything itself, never touches the `tauri` group or the specta pin, and gives up after
#   `renovate_max_attempts` tries on a PR, leaving `needs-human`.

renovate_max_attempts=2
renovate_attempts="$state/renovate-attempts" # one "<pr> <head sha>" line per attempt
touch "$renovate_attempts"
renovate_bot_id=29139614
renovate_email='29139614+renovate[bot]@users.noreply.github.com'
finisher_email='364988125+cmdr-renovate-finisher[bot]@users.noreply.github.com'
maintainers='["OWNER", "MEMBER", "COLLABORATOR"]'
bots='["github-actions[bot]", "cmdr-m1-agents[bot]", "renovate[bot]", "cmdr-renovate-finisher[bot]"]'

# A comment or review on the PR newer than $2 by a maintainer who isn't a bot: someone's on it. Only the author
# association and time are read, never the text. Prints who, or nothing; a failed lookup prints "lookup failed", which
# the callers treat as taken (fail closed).
maintainer_activity_since() {
  local pr="$1" since="$2" comments reviews
  if ! comments=$(public_api "issues/$pr/comments?per_page=100&since=$since") ||
    ! reviews=$(public_api "pulls/$pr/reviews?per_page=100"); then
    echo "lookup failed"
    return
  fi
  jq -rn --argjson c "$comments" --argjson r "$reviews" --arg since "$since" --argjson m "$maintainers" --argjson bots "$bots" '
    [($c[] | {who: .user.login, at: .created_at, assoc: .author_association}),
     ($r[] | {who: .user.login, at: (.submitted_at // ""), assoc: .author_association})]
    | map(select(.at > $since and (.assoc as $a | $m | index($a)) and (.who as $w | $bots | index($w) | not)))
    | last | if . == null then empty else "\(.who) at \(.at)" end'
}

# ── Find this hour's PR ──────────────────────────────────────────────────────
# Oldest first. Each candidate costs up to four anonymous calls, cheapest test first.
pr="" sha="" ref="" ci_run=""
open_prs=$(public_api "pulls?state=open&base=main&sort=created&direction=asc&per_page=100") || exit 1
while IFS=$'\t' read -r c_pr c_sha c_ref c_title; do
  [[ -n "$c_pr" ]] || continue
  # The self-update path waits for David at every update type, and the specta trio is pinned shut: never ours.
  [[ "$c_ref" == renovate/tauri* ]] && continue
  shopt -s nocasematch
  if [[ "$c_title" =~ (tauri|specta|muda) ]]; then
    shopt -u nocasematch
    continue
  fi
  shopt -u nocasematch
  # This head already had its try, or the PR had all of them.
  grep -qx "$c_pr $c_sha" "$renovate_attempts" && continue
  (($(grep -c "^$c_pr " "$renovate_attempts" || true) < renovate_max_attempts)) || continue
  # Only a head Renovate or the finisher made. Anyone else's (David, an agent, or our own fix waiting for approval)
  # means it's taken.
  author=$(public_api "commits/$c_sha" | jq -r '.commit.author.email // empty') || continue
  [[ "$author" == "$renovate_email" || "$author" == "$finisher_email" ]] || continue
  # Every run on this head finished (the finisher may still be about to move it), and CI's newest one is red.
  head_runs=$(public_api "actions/runs?head_sha=$c_sha&per_page=100") || continue
  [[ "$(jq '[.workflow_runs[] | select(.status != "completed")] | length' <<<"$head_runs")" == 0 ]] || continue
  read -r c_run c_conclusion c_started < <(jq -r '[.workflow_runs[]
      | select(.path == ".github/workflows/ci.yml" and .event == "pull_request")] | sort_by(.created_at) | last
      | if . == null then "- none -" else "\(.id) \(.conclusion) \(.created_at)" end' <<<"$head_runs")
  [[ "$c_conclusion" == failure ]] || continue
  who=$(maintainer_activity_since "$c_pr" "$c_started")
  if [[ -n "$who" ]]; then
    log "Renovate PR #$c_pr is red, but a maintainer is on it ($who); leaving it"
    continue
  fi
  pr="$c_pr" sha="$c_sha" ref="$c_ref" ci_run="$c_run" ci_started="$c_started" title="$c_title"
  break
done < <(jq -r --argjson bot "$renovate_bot_id" '.[]
  | select(.user.id == $bot and (.draft | not) and .head.repo.full_name == "getcmdr/cmdr" and (.head.ref | startswith("renovate/")))
  | [.number, .head.sha, .head.ref, (.title | gsub("[\t\n]"; " "))] | @tsv' <<<"$open_prs")
[[ -n "$pr" ]] || exit 0

# ── Ready the run ────────────────────────────────────────────────────────────
mint_token || { log "gh-app-token printed no token; not starting"; exit 1; }
( while sleep 1800; do mint_token || log "re-minting the App token didn't work; gh and git use the old one until it expires"; done ) &
refresher=$!
sync_clone
sweep_leftovers
git -C "$clone" fetch --quiet origin "+refs/heads/$ref:refs/remotes/origin/$ref"
if [[ "$(git -C "$clone" rev-parse "origin/$ref")" != "$sha" ]]; then
  log "Renovate PR #$pr moved past $sha meanwhile; next hour looks again"
  exit 0
fi
# Claude Code reads the project's `.claude/` and `.mcp.json`, and hooks run outside the sandbox. A Renovate head has
# no business changing them; if it does, a human looks.
if ! git -C "$clone" diff --quiet origin/main "$sha" -- .claude .mcp.json; then
  log "Renovate PR #$pr changes .claude/ or .mcp.json; not running an agent on it"
  exit 0
fi

attempt=$(($(grep -c "^$pr " "$renovate_attempts" || true) + 1))
echo "$pr $sha" >>"$renovate_attempts"
log "=== Renovate PR #$pr ($ref at $sha), red CI run $ci_run: attempt $attempt of $renovate_max_attempts (claude $(claude --version 2>/dev/null)) ==="

run_dir="$runs/pr-$pr"
wt="$run_dir/cmdr"
in_dir="$run_dir/in"   # the agent reads it, can't write it
out_dir="$run_dir/out" # the agent writes it: outcome, commit-message, notes.md
mkdir -p "$in_dir" "$out_dir" "$run_dir/tmp"
branch="fixer/pr-$pr"
git -C "$clone" worktree add --quiet -b "$branch" "$wt" "$sha"
# Read now, while only we have written to the worktree. Every later git call on it names this git dir explicitly and
# never reads the worktree's own `.git` file, which the agent could replace.
gitdir="$(git -C "$wt" rev-parse --absolute-git-dir)"
wgit() { git --git-dir="$gitdir" --work-tree="$wt" -c core.hooksPath=/dev/null -c core.fsmonitor=false "$@"; }
cd "$run_dir" || exit 1 # never inside the worktree: mise would read the PR's `.mise.toml` for every shim we run

gh run view "$ci_run" -R "$repo" --log-failed >"$in_dir/failed-jobs.log" 2>&1 || log "gh run view --log-failed exited $?; the agent sees what it printed"
git -C "$clone" diff origin/main..."$sha" >"$in_dir/pr.diff"
printf '%s\n' "$title" >"$in_dir/pr-title.txt"

started=$SECONDS
if [[ -d "$warm_target" ]] && cp -c -R "$warm_target" "$wt/target" 2>"$run_dir/cp-errors.log"; then
  log "cloned the warm target/ in $((SECONDS - started)) s"
else
  log "no warm target/ (cp exited non-zero or $warm_target is missing); the agent builds cold"
fi
# Records trust only; mise runs nothing here. The PR's tools install inside the sandbox, when the agent first runs one.
mise trust --quiet "$wt" >/dev/null 2>&1 || true

sed -e "s|{{RUN_DIR}}|$run_dir|g" -e "s|{{WORKTREE}}|$wt|g" "$here/renovate-settings.json" >"$run_dir/settings.json"
prompt="$(sed -e "s/{{PR}}/$pr/g" -e "s/{{CI_RUN}}/$ci_run/g" -e "s/{{ATTEMPT}}/$attempt/g" \
  -e "s/{{MAX_ATTEMPTS}}/$renovate_max_attempts/g" -e "s|{{IN}}|$in_dir|g" -e "s|{{OUT}}|$out_dir|g" \
  "$here/renovate-prompt.md")"
claude_token="$(secret CLAUDE_CODE_OAUTH_TOKEN)"
claude_bin="$(command -v claude)"

# `env -i` drops the token dir, the git credential helper, and everything else run.sh exported. SHELL + ZDOTDIR keep
# Claude Code's shell snapshot from replaying a startup file (`scripts/report-triage/DETAILS.md` § Lockdown, layer 2).
# `--setting-sources project,local` skips the account's user settings and their hooks, which run outside the sandbox.
# Three hours, then SIGALRM.
started=$SECONDS
status=0
(cd "$wt" && env -i \
  HOME="$HOME" USER="$USER" LOGNAME="$USER" LANG="${LANG:-en_US.UTF-8}" \
  SHELL=/bin/zsh ZDOTDIR=/var/empty TMPDIR="$run_dir/tmp" \
  PATH="$HOME/.local/share/mise/shims:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin" \
  CLAUDE_CODE_OAUTH_TOKEN="$claude_token" CLAUDE_CODE_OAUTH_401_WAIT_MS=60000 \
  /usr/bin/perl -e 'alarm shift; exec @ARGV or die "exec: $!"' 10800 \
  "$claude_bin" -p "$prompt" \
  --model claude-opus-5-5 \
  --settings "$run_dir/settings.json" \
  --setting-sources project,local \
  --strict-mcp-config --mcp-config '{"mcpServers":{}}' \
  --tools Bash,Read,Edit,Write,Grep,Glob \
  --permission-mode dontAsk \
  --permission-prompts none) || status=$?
unset claude_token
log "Renovate PR #$pr: the agent exited $status after $(((SECONDS - started) / 60)) min"

# ── Judge and deliver its work ───────────────────────────────────────────────
outcome="$(head -c 32 "$out_dir/outcome" 2>/dev/null | tr -cd 'a-z-')" || true
case "$outcome" in fixed | needs-david) ;; *) outcome=crashed ;; esac
notes="$run_dir/notes.md" # what goes on the PR: the agent's notes, capped, plus our footer
head -c 20000 "$out_dir/notes.md" >"$notes" 2>/dev/null || true

# Paths the agent's diff may never touch: whatever could change what CI checks, how things land or release, what the
# agents themselves do, or which dependency versions we take. A fix that needs one is David's call.
refuse_path() {
  case "$1" in
    .github/* | .claude/* | .mcp.json | .git* | */.git* | renovate.json) return 0 ;;
    scripts/check/* | scripts/check.sh | scripts/land/* | scripts/land.sh | scripts/lane-markers/*) return 0 ;;
    scripts/release* | scripts/trust-review* | scripts/build-pkg.sh | scripts/slow-checks-fixer/* | scripts/report-triage/*) return 0 ;;
    crates/cmdr-update-trust/* | apps/desktop/src-tauri/src/updater/* | apps/desktop/src-tauri/tauri*.conf.json) return 0 ;;
    vendor/* | */vendor/*) return 0 ;;
    Cargo.toml | */Cargo.toml | Cargo.lock | */Cargo.lock | package.json | */package.json) return 0 ;;
    pnpm-lock.yaml | */pnpm-lock.yaml | pnpm-workspace.yaml | */pnpm-workspace.yaml | .npmrc | */.npmrc) return 0 ;;
    .cargo/* | */.cargo/* | .mise.toml | */.mise.toml | rust-toolchain.toml | */rust-toolchain.toml) return 0 ;;
    go.mod | */go.mod | go.sum | */go.sum | deny.toml | */deny.toml | osv-scanner.toml | */osv-scanner.toml) return 0 ;;
  esac
  return 1
}

pushed=false
if [[ "$outcome" == fixed ]]; then
  wgit add -A
  refused=()
  # NUL-separated, so an odd file name arrives as itself rather than quoted (and slipping past `refuse_path`).
  while IFS= read -r -d '' path; do
    if refuse_path "$path"; then refused+=("$path"); fi
  done < <(wgit diff --cached --name-only --no-renames -z)
  odd_modes=$(wgit diff --cached --summary | grep -cE 'mode (120000|160000)' || true)
  changed=$(wgit diff --cached --name-only | wc -l | tr -d ' ')
  if ((changed == 0)); then
    outcome=needs-david
    printf '\n_The agent said it fixed this but changed nothing, so nothing was pushed._\n' >>"$notes"
  elif ((${#refused[@]} > 0 || odd_modes > 0 || changed > 300)); then
    outcome=refused
    {
      printf '\n_Nothing was pushed: the fix touches what the fixer may not change on a Renovate PR (a symlink or submodule counts, and so do more than 300 files):_\n\n'
      printf -- '- `%s`\n' "${refused[@]}"
    } >>"$notes"
  elif who=$(maintainer_activity_since "$pr" "$ci_started") && [[ -n "$who" ]]; then
    outcome=stood-down
    log "Renovate PR #$pr: a maintainer got on it while the agent worked ($who); not pushing"
  else
    message="$run_dir/commit-message"
    head -c 8000 "$out_dir/commit-message" >"$message" 2>/dev/null || true
    [[ -s "$message" ]] || printf 'fix(deps): make the code build and pass with the bump in #%s\n' "$pr" >"$message"
    if wgit commit --quiet -F "$message" && wgit push --quiet origin "HEAD:refs/heads/$ref"; then
      pushed=true
      log "Renovate PR #$pr: pushed $(wgit rev-parse --short HEAD) to $ref"
    else
      outcome=push-failed
      log "Renovate PR #$pr: the commit or push didn't go through (the branch may have moved); nothing more this hour"
    fi
  fi
fi

if [[ "$pushed" == true ]]; then
  gh pr edit "$pr" -R "$repo" --add-label sensitive-path >/dev/null || log "couldn't label #$pr sensitive-path"
  # Auto-merge waits for the approval the ruleset requires and for a green `CI OK`, which the sensitive-path gate holds
  # until David approves this head. So his approval is the one click; nothing merges without it.
  gh pr merge "$pr" -R "$repo" --auto --squash >/dev/null || log "couldn't turn on auto-merge for #$pr"
  printf '\n---\nThe M1 fixer pushed this fix (attempt %s of %s). It waits for your approval: approving the new head turns `CI OK` green and auto-merges the PR. To redo it, request changes or push your own fix.\n' \
    "$attempt" "$renovate_max_attempts" >>"$notes"
  gh pr comment "$pr" -R "$repo" --body-file "$notes" >/dev/null || log "couldn't comment on #$pr"
elif [[ "$outcome" != stood-down ]]; then
  # Whatever else happened, a human is needed now; `needs-human` stays on the PR (the fixer never removes it).
  gh label create needs-human -R "$repo" --color D93F0B \
    --description "A red Renovate PR the automation couldn't fix; a human takes it" >/dev/null 2>&1 || true
  gh pr edit "$pr" -R "$repo" --add-label needs-human >/dev/null || log "couldn't label #$pr needs-human"
  final=""
  ((attempt >= renovate_max_attempts)) && final=" That was its last try on this PR."
  if [[ -s "$notes" || -n "$final" ]]; then
    printf '\n---\nThe M1 fixer tried this red PR (attempt %s of %s, outcome `%s`) and pushed nothing.%s\n' \
      "$attempt" "$renovate_max_attempts" "$outcome" "$final" >>"$notes"
    gh pr comment "$pr" -R "$repo" --body-file "$notes" >/dev/null || log "couldn't comment on #$pr"
  fi
fi
log "=== Renovate PR #$pr: outcome $outcome ==="
exit 0
