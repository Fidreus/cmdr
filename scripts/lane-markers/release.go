package main

import (
	"fmt"
	"regexp"
	"strconv"
	"strings"
)

// A release branch's scope: `scripts/release.sh` commits R (`chore(release): vX.Y.Z`) on
// `release/vX.Y.Z`, tags it, and dispatches `ci.yml` with `run_all` (and `codeql.yml`) there as
// David, so the release gate's full run saves its lane markers under `refs/heads/release/vX.Y.Z`.
// Trusting that scope lets the release's merge-back PR (`pnpm land -merge`, head R) skip every
// lane whose inputs `main` didn't change since R's parent, instead of rerunning every lane R's
// version bump touches (#1645). `DETAILS.md` § Trust argument.

// ownerID is the repository owner's GitHub user id (`vdavid`), the only account that may start a
// run on a release branch whose scope we trust. An id, never a login: a login can be renamed and
// then taken. Same id as `ci.yml`'s `DAVID_ID`.
const ownerID int64 = 2552265

var releaseBranchRef = regexp.MustCompile(`^refs/heads/release/(v[0-9][0-9A-Za-z.+-]*)$`)

// releaseFacts is what GitHub says about a release branch: whether its tag exists, and every
// workflow run on the branch.
type releaseFacts struct {
	tagExists bool
	runs      []branchRun
}

// branchRun is one workflow run whose `head_branch` is the release branch, any workflow.
type branchRun struct {
	id       int64
	event    string
	headRepo string
	// actorIDs: `actor.id` and `triggering_actor.id` of every attempt, so a re-run by someone
	// else counts against the scope too. Zero for a missing actor.
	actorIDs []int64
}

// releaseScopeTrusted: the scope's markers count only when all of these hold:
//   - The branch's tag exists. Only the repository admin creates a `v*` tag
//     (`.github/rulesets/release-tags.json`), so the branch belongs to a real release.
//   - At least one run could have saved there, and every such run was a `workflow_dispatch` of
//     this repo's code that the owner started, every attempt included. A run on the branch
//     with any other event (a push, a future trigger) or any other actor, a bot or the M1 agents
//     App included, makes the scope untrusted: any job of any workflow can save any key.
//   - `pull_request` runs whose head is the branch (the merge-back PR, or a fork's branch of the
//     same name) don't count either way: GitHub saves their caches under their PR's merge ref,
//     never the branch's, and that scope is judged as any PR's.
//
// Every uncertainty (a failed read, an unlisted actor) reads as untrusted, so the lane runs.
func releaseScopeTrusted(f releaseFacts, repo string) bool {
	if !f.tagExists {
		return false
	}
	saved := 0
	for _, r := range f.runs {
		if r.event == "pull_request" {
			continue
		}
		if r.event != "workflow_dispatch" || r.headRepo != repo || len(r.actorIDs) == 0 {
			return false
		}
		for _, id := range r.actorIDs {
			if id != ownerID {
				return false
			}
		}
		saved++
	}
	return saved > 0
}

// release reads a release branch's tag and runs (`releaseFacts`). tag is `vX.Y.Z`.
func (g ghLister) release(tag string) (releaseFacts, error) {
	// `git/ref` matches exactly (`matching-refs` would match a prefix). A 404 and a failure alike
	// come back as an error, and both mean untrusted.
	if _, err := ghAPI("GET", fmt.Sprintf("repos/%s/git/ref/tags/%s", g.repo, tag), "--jq", ".ref"); err != nil {
		return releaseFacts{}, fmt.Errorf("tag %s: %w", tag, err)
	}
	out, err := ghAPI("GET", "repos/"+g.repo+"/actions/runs", "-f", "branch=release/"+tag, "-F", "per_page=100", "--paginate",
		"--jq", `.workflow_runs[] | "\(.id)\t\(.event)\t\(.head_repository.full_name // "")\t\(.run_attempt // 1)\t\(.actor.id // 0)\t\(.triggering_actor.id // 0)"`)
	if err != nil {
		return releaseFacts{}, fmt.Errorf("runs on release/%s: %w", tag, err)
	}
	runs, err := parseBranchRuns(out)
	if err != nil {
		return releaseFacts{}, err
	}
	for i, r := range runs {
		if r.event == "pull_request" || r.attempts <= 1 {
			continue
		}
		// The listing shows only the latest attempt's actors; an earlier attempt could have been
		// someone else's re-run.
		for n := 1; n < r.attempts; n++ {
			a, err := ghAPI("GET", fmt.Sprintf("repos/%s/actions/runs/%d/attempts/%d", g.repo, r.id, n),
				"--jq", `"\(.actor.id // 0)\t\(.triggering_actor.id // 0)"`)
			if err != nil {
				return releaseFacts{}, fmt.Errorf("run %d attempt %d: %w", r.id, n, err)
			}
			ids, err := parseIDs(strings.Split(strings.TrimSpace(a), "\t"))
			if err != nil {
				return releaseFacts{}, fmt.Errorf("run %d attempt %d: %w", r.id, n, err)
			}
			runs[i].actorIDs = append(runs[i].actorIDs, ids...)
		}
	}
	facts := releaseFacts{tagExists: true}
	for _, r := range runs {
		facts.runs = append(facts.runs, r.branchRun)
	}
	return facts, nil
}

type listedRun struct {
	branchRun
	attempts int
}

// parseBranchRuns reads `id \t event \t head repo \t attempt \t actor id \t triggering actor id`
// lines. A line it can't read is an error, which means untrusted.
func parseBranchRuns(out string) ([]listedRun, error) {
	var runs []listedRun
	for line := range strings.SplitSeq(out, "\n") {
		if strings.TrimSpace(line) == "" {
			continue
		}
		f := strings.Split(strings.TrimRight(line, "\r"), "\t")
		if len(f) != 6 {
			return nil, fmt.Errorf("unexpected run line %q", line)
		}
		id, err := strconv.ParseInt(f[0], 10, 64)
		if err != nil {
			return nil, fmt.Errorf("run id %q: %w", f[0], err)
		}
		attempts, err := strconv.Atoi(f[3])
		if err != nil {
			return nil, fmt.Errorf("run %d attempt %q: %w", id, f[3], err)
		}
		ids, err := parseIDs(f[4:])
		if err != nil {
			return nil, fmt.Errorf("run %d: %w", id, err)
		}
		runs = append(runs, listedRun{branchRun: branchRun{id: id, event: f[1], headRepo: f[2], actorIDs: ids}, attempts: attempts})
	}
	return runs, nil
}

func parseIDs(fields []string) ([]int64, error) {
	ids := make([]int64, 0, len(fields))
	for _, s := range fields {
		id, err := strconv.ParseInt(s, 10, 64)
		if err != nil {
			return nil, fmt.Errorf("actor id %q: %w", s, err)
		}
		ids = append(ids, id)
	}
	return ids, nil
}
