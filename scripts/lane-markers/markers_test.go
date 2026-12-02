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

// fakePRs answers PR lookups; a missing number fails like an API hiccup.
type fakePRs struct {
	byNumber map[int]prAuthor
	asked    []int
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
}
