package main

import (
	"fmt"
	"regexp"
	"slices"
	"strconv"
	"strings"
)

// runContext is what decides whether markers count at all, and from where.
type runContext struct {
	event    string // github.event_name
	ref      string // github.ref; on a PR, `refs/pull/<n>/merge`, the scope its caches save under
	mainRef  string // the default branch's ref, `refs/heads/main`
	repo     string // github.repository
	headRepo string // the PR head's repository (github.event.pull_request.head.repo.full_name)
	runAll   bool   // a `run_all` dispatch
	// The PR author: github.event.pull_request.user.type and .login. A bot's PR (Renovate,
	// Dependabot) brings third-party code that its own lanes execute, and any process in a job
	// can save a cache entry in the PR's scope, so a bot PR's scope is never trusted.
	authorType, author string
	// attest: a push to `main` that skipped its lanes because it landed a green head (`ci.yml`'s
	// `verified` step). Its plan copies into `main`'s scope every marker whose key matches this
	// commit's lane hash in a trusted scope (`attestKeys`).
	attest bool
}

// readsMarkers: only `pull_request` runs skip lanes on markers. A push to `main`, a dispatch (the
// release gate's `run_all`), or a schedule always runs its lanes on their filters alone, so a
// filter that misses an input gets caught there rather than skipped forever.
func (c runContext) readsMarkers() bool {
	return c.event == "pull_request" && !c.runAll && c.mainRef != ""
}

// attests: a verified land push to `main`, which re-saves trusted markers into `main`'s scope.
func (c runContext) attests() bool {
	return c.attest && c.event == "push" && c.ref != "" && c.ref == c.mainRef
}

// prAuthor is what makes a PR's cache scope trustworthy: where its head lives and who opened it.
// Both are fixed for a PR's lifetime (GitHub can't move a PR's head to another repository).
type prAuthor struct {
	headRepo, authorType, author string
}

func (a prAuthor) bot() bool {
	return a.authorType == "Bot" || strings.HasSuffix(a.author, "[bot]")
}

// trustedIn: a PR whose head is a branch of this repo (so someone with write access pushed it,
// and its runs execute this repo's workflows as that person wrote them) and whose author is a
// person. A fork's PR runs the fork's own workflow, which can save a marker for any key it likes;
// a bot's PR runs third-party code (an npm install script, a crate's build script) that can reach
// the job's cache token and do the same (the CI gate review of 2026-11-05, F3).
func (a prAuthor) trustedIn(repo string) bool {
	return a.headRepo != "" && a.headRepo == repo && !a.bot()
}

// ownScopeTrusted: this run's own PR scope is one a marker may come from.
func (c runContext) ownScopeTrusted() bool {
	return c.readsMarkers() && strings.HasPrefix(c.ref, "refs/pull/") &&
		prAuthor{headRepo: c.headRepo, authorType: c.authorType, author: c.author}.trustedIn(c.repo)
}

var prMergeRef = regexp.MustCompile(`^refs/pull/([0-9]+)/merge$`)

// prLookup reads what makes a scope trustworthy: a PR's head repository and author, and a
// release branch's tag and runs (`release.go`).
type prLookup interface {
	pr(number int) (prAuthor, error)
	release(tag string) (releaseFacts, error)
}

// resolveTrust picks the scopes whose markers count, among those holding one of the wanted keys:
//   - `main`'s: only runs on `main` (landed code) save there. Workflows that run in `main`'s scope
//     on other events (`workflow_run`, `schedule`, a dispatch) run `main`'s own code; never add a
//     `pull_request_target` or `workflow_run` job that executes a PR's code, since it would save
//     into `main`'s scope.
//   - A PR's `refs/pull/<n>/merge`, when PR n is `trustedIn` this repo (`prAuthor`). Only that
//     PR's `pull_request` runs save there: GitHub sets a cache's scope from the run that saved it,
//     never from the run's own say. This run's own PR is judged from the event payload; any other
//     PR by one lookup. A failed lookup leaves that scope untrusted, so it means "run".
//   - A release branch's `refs/heads/release/vX.Y.Z`, only while `releaseScopeTrusted`: its tag
//     exists and every run that could have saved there was the owner's dispatch (`release.go`).
//   - Nothing else: any other branch's scope (a dispatch or a push there), even though the cache
//     API lists them all.
//
// nil when the run neither reads nor attests markers.
func resolveTrust(ctx runContext, markers []marker, wanted map[string]bool, prs prLookup) map[string]bool {
	if !ctx.readsMarkers() && !ctx.attests() {
		return nil
	}
	trusted := map[string]bool{ctx.mainRef: true}
	if ctx.ownScopeTrusted() {
		trusted[ctx.ref] = true
	}
	looked := map[string]bool{}
	for _, m := range markers {
		if !wanted[m.key] || trusted[m.ref] || looked[m.ref] || m.ref == ctx.ref {
			continue
		}
		looked[m.ref] = true
		if otherScopeTrusted(m.ref, ctx.repo, prs) {
			trusted[m.ref] = true
		}
	}
	return trusted
}

// otherScopeTrusted judges a scope that's neither `main`'s nor this run's own: a release branch's
// (`releaseScopeTrusted`) or another PR's merge ref (`prAuthor.trustedIn`). Anything else, and
// any failed lookup, is untrusted.
func otherScopeTrusted(ref, repo string, prs prLookup) bool {
	if rel := releaseBranchRef.FindStringSubmatch(ref); rel != nil {
		f, err := prs.release(rel[1])
		return err == nil && releaseScopeTrusted(f, repo)
	}
	sub := prMergeRef.FindStringSubmatch(ref)
	if sub == nil {
		return false
	}
	n, err := strconv.Atoi(sub[1])
	if err != nil {
		return false
	}
	a, err := prs.pr(n)
	return err == nil && a.trustedIn(repo)
}

// marker is one Actions cache entry: its key and the ref (scope) GitHub saved it under. The ref
// comes from GitHub, never from the run that saved it, so a run can't claim another scope.
type marker struct {
	key, ref string
}

// decision is a lane's verdict for this run.
type decision struct {
	Hash     string `json:"hash"`
	Key      string `json:"key"`
	Verified bool   `json:"verified"`
	Ref      string `json:"ref,omitempty"` // the scope whose marker verified it
	reason   string
}

// decide says whether a lane's exact inputs already passed: true only when a marker with exactly
// this key sits in a trusted scope (`resolveTrust`). It prefers `main`'s scope, then this run's
// own, whose markers `changes` can keep alive (`touch-lane-markers`). A lookup that failed reaches
// here as no markers, so every uncertainty means "run".
func decide(laneID, hash string, ctx runContext, markers []marker, trusted map[string]bool) decision {
	d := decision{Hash: hash, Key: markerKey(laneID, hash)}
	if !ctx.readsMarkers() {
		d.reason = "this run ignores markers (not a pull request, or a full run)"
		return d
	}
	if ref, ok := trustedScopeOf(d.Key, ctx, markers, trusted); ok {
		d.Verified, d.Ref = true, ref
		d.reason = "these exact inputs already passed (marker on " + ref + ")"
		return d
	}
	d.reason = "no trusted marker for these inputs"
	return d
}

// trustedScopeOf finds a trusted scope holding key: `main`'s first, then this run's own, then the
// first other in name order, so a plan is reproducible.
func trustedScopeOf(key string, ctx runContext, markers []marker, trusted map[string]bool) (string, bool) {
	var refs []string
	for _, m := range markers {
		if m.key == key && trusted[m.ref] {
			refs = append(refs, m.ref)
		}
	}
	for _, pref := range []string{ctx.mainRef, ctx.ref} {
		if slices.Contains(refs, pref) {
			return pref, true
		}
	}
	if len(refs) == 0 {
		return "", false
	}
	slices.Sort(refs)
	return refs[0], true
}

// keysToSave are the trusted markers this run copies into its own scope (`attest-keys`, saved by
// `.github/actions/attest-lane-markers`). A copy makes the same claim as its source: these exact
// inputs passed in a trusted run.
//   - A PR run copies each marker it verified from another PR's scope into its own (when its own
//     is trusted): `changes` can't keep another PR's marker alive (a restore never reaches a
//     sibling's scope), and LRU could evict it before `CI OK` looks again (#1368).
//   - A verified land push copies into `main`'s scope each marker matching this commit's lane
//     hash from a trusted PR's scope, so the land's results seed every later PR, and a land onto
//     a moved `main` does too wherever the merge left a lane's inputs as the PR run tested them.
func keysToSave(ctx runContext, plan map[string]decision, markers []marker, trusted map[string]bool) []string {
	var keys []string
	switch {
	case ctx.attests():
		for _, d := range plan {
			if ref, ok := trustedScopeOf(d.Key, ctx, markers, trusted); ok && ref != ctx.mainRef {
				keys = append(keys, d.Key)
			}
		}
	case ctx.ownScopeTrusted():
		for _, d := range plan {
			if d.Verified && d.Ref != ctx.mainRef && d.Ref != ctx.ref {
				keys = append(keys, d.Key)
			}
		}
	}
	slices.Sort(keys)
	return keys
}

// touchKeys are the verified markers `changes` can restore (lookup only) to keep alive: those in
// `main`'s scope or this run's own. A copied one (`keysToSave`) is fresh already.
func touchKeys(ctx runContext, plan map[string]decision) []string {
	keys := []string{}
	for _, d := range plan {
		if d.Verified && (d.Ref == ctx.mainRef || d.Ref == ctx.ref) {
			keys = append(keys, d.Key)
		}
	}
	slices.Sort(keys)
	return keys
}

// markerLister lists every lane marker in the repo, whatever its scope.
type markerLister interface {
	list() ([]marker, error)
}

// ghLister reads the repo's Actions caches through `gh api` (needs `actions: read`), and PRs
// (needs `pull-requests: read`, or a public repo).
type ghLister struct{ repo string }

func (g ghLister) list() ([]marker, error) {
	out, err := ghAPI("GET", "repos/"+g.repo+"/actions/caches",
		"-f", "key="+markerPrefix, "-F", "per_page=100", "--paginate",
		"--jq", `.actions_caches[] | "\(.ref)\t\(.key)"`)
	if err != nil {
		return nil, fmt.Errorf("list lane markers: %w", err)
	}
	return parseMarkerList(out), nil
}

func (g ghLister) pr(number int) (prAuthor, error) {
	out, err := ghAPI("GET", fmt.Sprintf("repos/%s/pulls/%d", g.repo, number),
		"--jq", `"\(.head.repo.full_name // "")\t\(.user.type // "")\t\(.user.login // "")"`)
	if err != nil {
		return prAuthor{}, err
	}
	parts := strings.Split(strings.TrimSpace(out), "\t")
	if len(parts) != 3 {
		return prAuthor{}, fmt.Errorf("PR #%d: unexpected answer %q", number, out)
	}
	return prAuthor{headRepo: parts[0], authorType: parts[1], author: parts[2]}, nil
}

// parseMarkerList keeps every lane marker with its scope. Which scopes count is
// `resolveTrust`'s call, by exact ref equality, never the API's query semantics.
func parseMarkerList(out string) []marker {
	var ms []marker
	for line := range strings.SplitSeq(out, "\n") {
		r, key, ok := strings.Cut(strings.TrimSpace(line), "\t")
		if !ok || r == "" || !strings.HasPrefix(key, markerPrefix) {
			continue
		}
		ms = append(ms, marker{key: key, ref: r})
	}
	return ms
}

// trustedMarkers lists every marker and resolves which scopes count, for the lanes' keys
// (`resolveTrust`). nil, nil when the run neither reads nor attests markers.
func trustedMarkers(l markerLister, prs prLookup, ctx runContext, keys map[string]bool) ([]marker, map[string]bool, error) {
	if !ctx.readsMarkers() && !ctx.attests() {
		return nil, nil, nil
	}
	ms, err := l.list()
	if err != nil {
		return nil, nil, err
	}
	return ms, resolveTrust(ctx, ms, keys, prs), nil
}
