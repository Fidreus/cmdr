package main

import (
	"encoding/json"
	"errors"
	"reflect"
	"strings"
	"testing"
)

const (
	repo    = "getcmdr/cmdr"
	prRef   = "refs/pull/12/merge"
	otherPR = "refs/pull/13/merge"
	main_   = "refs/heads/main"
	hashA   = "aaaa"
	laneID  = "desktop-rust"
)

func prCtx() runContext {
	return runContext{event: "pull_request", ref: prRef, mainRef: main_, repo: repo, headRepo: repo, authorType: "User", author: "vdavid"}
}

func pushCtx() runContext {
	return runContext{event: "push", ref: main_, mainRef: main_, repo: repo}
}

// fakePRs answers PR and release lookups; a missing number or tag fails like an API hiccup.
type fakePRs struct {
	byNumber map[int]prAuthor
	byTag    map[string]releaseFacts
	asked    []int
}

func (f *fakePRs) release(tag string) (releaseFacts, error) {
	r, ok := f.byTag[tag]
	if !ok {
		return releaseFacts{}, errors.New("502")
	}
	return r, nil
}

func (f *fakePRs) pr(n int) (prAuthor, error) {
	f.asked = append(f.asked, n)
	a, ok := f.byNumber[n]
	if !ok {
		return prAuthor{}, errors.New("502")
	}
	return a, nil
}

var (
	humanPR = prAuthor{headRepo: repo, authorType: "User", author: "vdavid"}
	forkPR  = prAuthor{headRepo: "someone/cmdr", authorType: "User", author: "someone"}
	botPR   = prAuthor{headRepo: repo, authorType: "Bot", author: "renovate[bot]"}
	botName = prAuthor{headRepo: repo, authorType: "User", author: "dependabot[bot]"}
	gonePR  = prAuthor{headRepo: "", authorType: "User", author: "someone"}
)

func TestResolveTrust(t *testing.T) {
	key := markerKey(laneID, hashA)
	wanted := map[string]bool{key: true}
	fork := prCtx()
	fork.headRepo = "someone/cmdr"
	bot := prCtx()
	bot.authorType, bot.author = "Bot", "renovate[bot]"
	botLogin := prCtx()
	botLogin.author = "dependabot[bot]"
	runAll := prCtx()
	runAll.runAll = true
	attest := pushCtx()
	attest.attest = true
	at := func(ref string) []marker { return []marker{{key, ref}} }
	prs := &fakePRs{byNumber: map[int]prAuthor{13: humanPR, 14: forkPR, 15: botPR, 16: botName, 17: gonePR}}
	cases := []struct {
		name    string
		ctx     runContext
		markers []marker
		want    map[string]bool
	}{
		{"a same-repo human PR trusts main and itself", prCtx(), nil, map[string]bool{main_: true, prRef: true}},
		{"a bot PR never trusts its own scope", bot, at(prRef), map[string]bool{main_: true}},
		{"a [bot] login, whatever its type says", botLogin, at(prRef), map[string]bool{main_: true}},
		{"a fork PR never trusts its own scope", fork, at(prRef), map[string]bool{main_: true}},
		{"another same-repo human PR's scope", prCtx(), at(otherPR), map[string]bool{main_: true, prRef: true, otherPR: true}},
		{"a fork reads another same-repo PR's scope too", fork, at(otherPR), map[string]bool{main_: true, otherPR: true}},
		{"a fork PR's scope", prCtx(), at("refs/pull/14/merge"), map[string]bool{main_: true, prRef: true}},
		{"a bot PR's scope", prCtx(), at("refs/pull/15/merge"), map[string]bool{main_: true, prRef: true}},
		{"a [bot] login's scope", prCtx(), at("refs/pull/16/merge"), map[string]bool{main_: true, prRef: true}},
		{"a PR whose head repo is gone", prCtx(), at("refs/pull/17/merge"), map[string]bool{main_: true, prRef: true}},
		{"a failed lookup", prCtx(), at("refs/pull/99/merge"), map[string]bool{main_: true, prRef: true}},
		{"a release branch's scope", prCtx(), at("refs/heads/release/v1.2.3"), map[string]bool{main_: true, prRef: true}},
		{"a PR's head ref (not its merge ref)", prCtx(), at("refs/pull/13/head"), map[string]bool{main_: true, prRef: true}},
		{"a verified land push trusts main and same-repo PRs", attest, at(otherPR), map[string]bool{main_: true, otherPR: true}},
		{"run_all ignores markers", runAll, at(otherPR), nil},
		{"a push that isn't a verified land", pushCtx(), at(otherPR), nil},
		{"a dispatch", runContext{event: "workflow_dispatch", ref: "refs/heads/release", mainRef: main_, repo: repo, attest: true}, at(otherPR), nil},
		{"a schedule", runContext{event: "schedule", ref: main_, mainRef: main_, repo: repo}, at(otherPR), nil},
	}
	for _, tc := range cases {
		if got := resolveTrust(tc.ctx, tc.markers, wanted, prs); !reflect.DeepEqual(got, tc.want) {
			t.Errorf("%s: %v, want %v", tc.name, got, tc.want)
		}
	}
}

func TestReleaseScopeTrust(t *testing.T) {
	key := markerKey(laneID, hashA)
	const relRef = "refs/heads/release/v1.2.3"
	dispatch := branchRun{id: 1, event: "workflow_dispatch", headRepo: repo, actorIDs: []int64{ownerID, ownerID}}
	mergeBack := branchRun{id: 2, event: "pull_request", headRepo: repo, actorIDs: []int64{ownerID, ownerID}}
	forkPR := branchRun{id: 3, event: "pull_request", headRepo: "someone/cmdr", actorIDs: []int64{42, 42}}
	cases := []struct {
		name  string
		facts *releaseFacts // nil: the lookup fails
		want  bool
	}{
		{"the owner's dispatches, tag pushed", &releaseFacts{tagExists: true, runs: []branchRun{dispatch, {id: 4, event: "workflow_dispatch", headRepo: repo, actorIDs: []int64{ownerID, ownerID}}}}, true},
		{"PR runs from the branch save elsewhere, so they don't count", &releaseFacts{tagExists: true, runs: []branchRun{dispatch, mergeBack, forkPR}}, true},
		{"no tag", &releaseFacts{runs: []branchRun{dispatch}}, false},
		{"a dispatch by someone else", &releaseFacts{tagExists: true, runs: []branchRun{dispatch, {id: 5, event: "workflow_dispatch", headRepo: repo, actorIDs: []int64{354849018, 354849018}}}}, false},
		{"the owner's run re-run by someone else", &releaseFacts{tagExists: true, runs: []branchRun{{id: 6, event: "workflow_dispatch", headRepo: repo, actorIDs: []int64{ownerID, ownerID, ownerID, 42}}}}, false},
		{"a push to the branch", &releaseFacts{tagExists: true, runs: []branchRun{dispatch, {id: 7, event: "push", headRepo: repo, actorIDs: []int64{ownerID, ownerID}}}}, false},
		{"a run with no actor", &releaseFacts{tagExists: true, runs: []branchRun{{id: 8, event: "workflow_dispatch", headRepo: repo, actorIDs: []int64{0, ownerID}}}}, false},
		{"another repo's dispatch", &releaseFacts{tagExists: true, runs: []branchRun{{id: 9, event: "workflow_dispatch", headRepo: "someone/cmdr", actorIDs: []int64{ownerID, ownerID}}}}, false},
		{"no run could have saved there", &releaseFacts{tagExists: true, runs: []branchRun{mergeBack}}, false},
		{"the lookup failed", nil, false},
	}
	for _, tc := range cases {
		prs := &fakePRs{byTag: map[string]releaseFacts{}}
		if tc.facts != nil {
			prs.byTag["v1.2.3"] = *tc.facts
		}
		got := resolveTrust(prCtx(), []marker{{key, relRef}}, map[string]bool{key: true}, prs)[relRef]
		if got != tc.want {
			t.Errorf("%s: trusted=%v, want %v", tc.name, got, tc.want)
		}
	}
	// Only `release/v*` branches: another branch's scope is never trusted, whatever its runs say.
	prs := &fakePRs{byTag: map[string]releaseFacts{"v1.2.3": {tagExists: true, runs: []branchRun{dispatch}}}}
	if resolveTrust(prCtx(), []marker{{key, "refs/heads/v1.2.3"}}, map[string]bool{key: true}, prs)["refs/heads/v1.2.3"] {
		t.Error("a non-release branch's scope was trusted")
	}
}

func TestParseBranchRuns(t *testing.T) {
	out := "11\tworkflow_dispatch\tgetcmdr/cmdr\t2\t2552265\t2552265\n12\tpull_request\tsomeone/cmdr\t1\t0\t0\n"
	runs, err := parseBranchRuns(out)
	if err != nil || len(runs) != 2 || runs[0].attempts != 2 || runs[0].actorIDs[1] != ownerID || runs[1].headRepo != "someone/cmdr" {
		t.Fatalf("runs=%+v err=%v", runs, err)
	}
	if _, err := parseBranchRuns("11\tworkflow_dispatch\tgetcmdr/cmdr\t1\tnope\t2552265\n"); err == nil {
		t.Error("an unreadable actor must be an error (untrusted)")
	}
	if _, err := parseBranchRuns("11\tworkflow_dispatch\n"); err == nil {
		t.Error("a short line must be an error (untrusted)")
	}
}

func TestResolveTrustLooksUpOnlyScopesHoldingAWantedKey(t *testing.T) {
	key := markerKey(laneID, hashA)
	prs := &fakePRs{byNumber: map[int]prAuthor{13: humanPR, 14: humanPR}}
	ms := []marker{{key, otherPR}, {markerKey(laneID, "bbbb"), "refs/pull/14/merge"}, {key, main_}, {key, prRef}, {markerKey("website", hashA), otherPR}}
	resolveTrust(prCtx(), ms, map[string]bool{key: true}, prs)
	if !reflect.DeepEqual(prs.asked, []int{13}) {
		t.Errorf("asked %v, want only PR 13", prs.asked)
	}
}

func TestDecide(t *testing.T) {
	key := markerKey(laneID, hashA)
	trusted := map[string]bool{main_: true, prRef: true, otherPR: true}
	cases := []struct {
		name    string
		ctx     runContext
		markers []marker
		want    bool
		ref     string
	}{
		{"own scope", prCtx(), []marker{{key, prRef}}, true, prRef},
		{"main's scope", prCtx(), []marker{{key, main_}}, true, main_},
		{"main's scope wins over another PR's", prCtx(), []marker{{key, otherPR}, {key, main_}}, true, main_},
		{"own scope wins over another PR's", prCtx(), []marker{{key, otherPR}, {key, prRef}}, true, prRef},
		{"a trusted PR's scope", prCtx(), []marker{{key, otherPR}}, true, otherPR},
		{"an untrusted scope", prCtx(), []marker{{key, "refs/pull/14/merge"}}, false, ""},
		{"other inputs", prCtx(), []marker{{markerKey(laneID, "bbbb"), prRef}}, false, ""},
		{"a lane whose name extends this one", prCtx(), []marker{{markerKey(laneID+"-macos", hashA), prRef}}, false, ""},
		{"no markers", prCtx(), nil, false, ""},
		{"push to main", pushCtx(), []marker{{key, main_}}, false, ""},
	}
	for _, tc := range cases {
		d := decide(laneID, hashA, tc.ctx, tc.markers, trusted)
		if d.Verified != tc.want || d.Key != key || d.Ref != tc.ref {
			t.Errorf("%s: verified=%v ref=%q key=%s, want %v %q", tc.name, d.Verified, d.Ref, d.Key, tc.want, tc.ref)
		}
	}
}

func TestKeysToSaveAndTouch(t *testing.T) {
	k := func(lane string) string { return markerKey(lane, hashA) }
	plan := map[string]decision{
		"a": {Key: k("a"), Verified: true, Ref: main_},
		"b": {Key: k("b"), Verified: true, Ref: prRef},
		"c": {Key: k("c"), Verified: true, Ref: otherPR},
		"d": {Key: k("d")},
	}
	if got, want := keysToSave(prCtx(), plan, nil, nil), []string{k("c")}; !reflect.DeepEqual(got, want) {
		t.Errorf("a PR copies only another PR's markers: %v, want %v", got, want)
	}
	if got, want := touchKeys(prCtx(), plan), []string{k("a"), k("b")}; !reflect.DeepEqual(got, want) {
		t.Errorf("touch: %v, want %v", got, want)
	}
	fork := prCtx()
	fork.headRepo = "someone/cmdr"
	if got := keysToSave(fork, plan, nil, nil); got != nil {
		t.Errorf("a fork's own scope counts for nothing, so it copies nothing: %v", got)
	}

	// A verified land push: the plan verifies nothing (pushes run their filters), but each lane
	// whose key sits in a trusted PR's scope is copied into `main`'s.
	attest := pushCtx()
	attest.attest = true
	pushPlan := map[string]decision{"a": {Key: k("a")}, "b": {Key: k("b")}, "c": {Key: k("c")}, "d": {Key: k("d")}}
	ms := []marker{{k("a"), main_}, {k("b"), otherPR}, {k("c"), "refs/pull/14/merge"}}
	trusted := map[string]bool{main_: true, otherPR: true}
	if got, want := keysToSave(attest, pushPlan, ms, trusted), []string{k("b")}; !reflect.DeepEqual(got, want) {
		t.Errorf("attest: %v, want %v", got, want)
	}
	if got := keysToSave(pushCtx(), pushPlan, ms, trusted); got != nil {
		t.Errorf("a push that isn't a verified land copies nothing: %v", got)
	}
}

func TestParseMarkerListKeepsEveryScope(t *testing.T) {
	out := prRef + "\tlane-green-a-1\n" + otherPR + "\tlane-green-a-2\n" + prRef + "\tv0-rust-x\n\n\tlane-green-c-4\n" + prRef + "\tlane-green-b-3\n"
	got := parseMarkerList(out)
	want := []marker{{"lane-green-a-1", prRef}, {"lane-green-a-2", otherPR}, {"lane-green-b-3", prRef}}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %v, want %v", got, want)
	}
}

type fakeLister struct {
	ms    []marker
	err   error
	asked int
}

func (f *fakeLister) list() ([]marker, error) {
	f.asked++
	return f.ms, f.err
}

func TestTrustedMarkersListsOnlyWhenTheRunUsesThem(t *testing.T) {
	f := &fakeLister{ms: []marker{{"lane-green-x-1", main_}}}
	ms, trusted, err := trustedMarkers(f, &fakePRs{}, prCtx(), nil)
	if err != nil || len(ms) != 1 || !trusted[main_] || f.asked != 1 {
		t.Errorf("markers=%v trusted=%v err=%v asked=%d", ms, trusted, err, f.asked)
	}
	f.asked = 0
	if ms, trusted, _ := trustedMarkers(f, &fakePRs{}, pushCtx(), nil); ms != nil || trusted != nil || f.asked != 0 {
		t.Errorf("a push listed markers: %v %v", ms, trusted)
	}
	f.err = errors.New("502")
	if _, _, err := trustedMarkers(f, &fakePRs{}, prCtx(), nil); err == nil {
		t.Error("a failed listing must come back as an error")
	}
}

// --- CI OK ---

func planJSON(t *testing.T, plan map[string]decision) string {
	t.Helper()
	b, err := json.Marshal(plan)
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

type verifyCase struct {
	result      string
	rustChanged bool
	planned     *decision
	ctx         runContext
	markers     []marker
	listErr     error
	hash        string // this job's recomputed hash
}

func runVerifyCase(t *testing.T, vc verifyCase) []string {
	t.Helper()
	// A sub-gate filter that's on never makes a skip suspicious: only the `if:` gate does.
	outputs := map[string]string{"rust": "false", "finder-extension": "true"}
	if vc.rustChanged {
		outputs["rust"] = "true"
	}
	if vc.planned != nil {
		outputs[laneOutput] = planJSON(t, map[string]decision{laneID: *vc.planned})
	}
	if vc.hash == "" {
		vc.hash = hashA
	}
	prs := &fakePRs{byNumber: map[int]prAuthor{13: humanPR, 14: forkPR}}
	return verifyLanes(verifyInput{
		lanes:   []lane{{id: laneID, gate: []string{"rust"}, filters: []string{"finder-extension", "rust"}}},
		hashes:  map[string]string{laneID: vc.hash},
		needs:   map[string]jobNeed{"changes": {Result: "success", Outputs: outputs}, laneID: {Result: vc.result}},
		ctx:     vc.ctx,
		markers: vc.markers,
		trusted: resolveTrust(vc.ctx, vc.markers, map[string]bool{markerKey(laneID, vc.hash): true}, prs),
		listErr: vc.listErr,
	})
}

func TestVerifyLanes(t *testing.T) {
	key := markerKey(laneID, hashA)
	verified := &decision{Hash: hashA, Key: key, Verified: true, Ref: prRef}
	notVerified := &decision{Hash: hashA, Key: key}
	runAll := prCtx()
	runAll.runAll = true
	fork := prCtx()
	fork.headRepo = "someone/cmdr"
	cases := []struct {
		name   string
		vc     verifyCase
		wantOK bool
	}{
		{"the lane ran and passed", verifyCase{result: "success", rustChanged: true, planned: notVerified, ctx: prCtx()}, true},
		{"the lane ran and failed: the existing gate's call", verifyCase{result: "failure", rustChanged: true, planned: notVerified, ctx: prCtx()}, true},
		{"path-filter skip", verifyCase{result: "skipped", planned: notVerified, ctx: prCtx()}, true},
		{"path-filter skip, no plan at all", verifyCase{result: "skipped", ctx: prCtx()}, true},
		{"verified skip with its marker", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx(), markers: []marker{{key, prRef}}}, true},
		{"verified skip on main's marker", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx(), markers: []marker{{key, main_}}}, true},
		{"verified skip on a same-repo human PR's marker", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx(), markers: []marker{{key, otherPR}}}, true},

		{"skipped although changed, plan said run (a needs cascade)", verifyCase{result: "skipped", rustChanged: true, planned: notVerified, ctx: prCtx(), markers: []marker{{key, prRef}}}, false},
		{"skipped although changed, no plan", verifyCase{result: "skipped", rustChanged: true, ctx: prCtx()}, false},
		{"plan said verified, marker gone", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx()}, false},
		{"plan said verified, marker only in a fork PR's scope", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx(), markers: []marker{{key, "refs/pull/14/merge"}}}, false},
		{"plan said verified, marker only on a release branch", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx(), markers: []marker{{key, "refs/heads/release/v1.2.3"}}}, false},
		{"plan's key isn't this job's hash", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx(), markers: []marker{{key, prRef}}, hash: "bbbb"}, false},
		{"marker lookup failed", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: prCtx(), listErr: errors.New("502")}, false},
		{"a fork's own marker", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: fork, markers: []marker{{key, prRef}}}, false},
		{"a push never trusts markers", verifyCase{result: "skipped", rustChanged: true, planned: verified, ctx: pushCtx(), markers: []marker{{key, main_}}}, false},
		{"a full run never skips", verifyCase{result: "skipped", planned: notVerified, ctx: runAll}, false},
	}
	for _, tc := range cases {
		bad := runVerifyCase(t, tc.vc)
		if ok := len(bad) == 0; ok != tc.wantOK {
			t.Errorf("%s: ok=%v, want %v (%v)", tc.name, ok, tc.wantOK, bad)
		}
	}
}

// The release gate skips the Windows lanes while no release ships Windows: a full run may skip
// exactly the lanes `-full-run-skips` names, and naming something that isn't a lane is red.
func TestVerifyLanesFullRunSkips(t *testing.T) {
	runAll := prCtx()
	runAll.runAll = true
	in := func(ctx runContext, skips ...string) verifyInput {
		v := verifyInput{
			lanes:        []lane{{id: laneID, gate: []string{"rust"}, filters: []string{"rust"}}, {id: "other-lane", gate: []string{"rust"}, filters: []string{"rust"}}},
			needs:        map[string]jobNeed{"changes": {Result: "success", Outputs: map[string]string{"rust": "true"}}, laneID: {Result: "skipped"}, "other-lane": {Result: "success"}},
			ctx:          ctx,
			fullRunSkips: map[string]bool{},
		}
		for _, s := range skips {
			v.fullRunSkips[s] = true
		}
		return v
	}
	if bad := verifyLanes(in(runAll, laneID)); len(bad) != 0 {
		t.Errorf("a named lane skipping on a full run: %v", bad)
	}
	if bad := verifyLanes(in(runAll, "other-lane")); len(bad) != 1 || !strings.Contains(bad[0], "skipped on a full run") {
		t.Errorf("naming another lane doesn't excuse this one: %v", bad)
	}
	if bad := verifyLanes(in(runAll, laneID, "no-such-lane")); len(bad) != 1 || !strings.Contains(bad[0], "isn't a lane") {
		t.Errorf("a name that isn't a lane: %v", bad)
	}
	// Off a full run, the name excuses nothing: the skip needs a marker as always.
	if bad := verifyLanes(in(prCtx(), laneID)); len(bad) != 1 || !strings.Contains(bad[0], "the plan didn't verify it") {
		t.Errorf("a named lane skipping off a full run: %v", bad)
	}
}

func TestVerifyLanesWantsEveryLaneInNeeds(t *testing.T) {
	bad := verifyLanes(verifyInput{
		lanes: []lane{{id: laneID, gate: []string{"rust"}, filters: []string{"rust"}}},
		needs: map[string]jobNeed{"changes": {Result: "success"}},
		ctx:   prCtx(),
	})
	if len(bad) != 1 || !strings.Contains(bad[0], "doesn't need it") {
		t.Errorf("got %v", bad)
	}
	if bad := verifyLanes(verifyInput{needs: map[string]jobNeed{}}); len(bad) != 1 {
		t.Errorf("no changes job: %v", bad)
	}
	// A lane the gate deliberately doesn't need (the Windows E2E smoke) is outside this rule;
	// naming a different lane as not gated doesn't excuse this one.
	notNeeded := verifyInput{
		lanes: []lane{{id: laneID, gate: []string{"rust"}, filters: []string{"rust"}}},
		needs: map[string]jobNeed{"changes": {Result: "success"}},
		ctx:   prCtx(),
	}
	notNeeded.notGated = map[string]bool{laneID: true}
	if bad := verifyLanes(notNeeded); len(bad) != 0 {
		t.Errorf("a not-gated lane: %v", bad)
	}
	notNeeded.notGated = map[string]bool{"another-lane": true}
	if bad := verifyLanes(notNeeded); len(bad) != 1 {
		t.Errorf("another lane not gated: %v", bad)
	}
}
