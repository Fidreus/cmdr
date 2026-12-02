package main

import (
	"slices"
	"strings"
	"testing"
	"time"
)

// A fresh run that never starts ends the wait with the next step, and never tells a release or a
// record to change its commit ID.
func TestErrSlotLostSaysWhatToRun(t *testing.T) {
	head, hiding := "30ac144c45d47dedcb7e919c2027402fe533929e", workflowRun{ID: 43160663212}
	plain := errSlotLost(head, hiding, config{}).Error()
	for _, want := range []string{"30ac144c45d4", "actions/runs/43160663212", "pnpm land", "git commit --amend --no-edit"} {
		if !strings.Contains(plain, want) {
			t.Errorf("the message misses %q:\n%s", want, plain)
		}
	}
	if msg := errSlotLost(head, hiding, config{merge: true}).Error(); strings.Contains(msg, "--amend") || !strings.Contains(msg, "pnpm land -merge") {
		t.Errorf("-merge keeps the commit's ID:\n%s", msg)
	}
}

// GitHub's ruleset reads `CI OK` off the newest CI run on a commit, so a land run with a newer run
// beside it can't land the head, however green. PR #1010 (2026-11-05) and PR #1116 (2026-11-12,
// issue #1127): the push's light run was made after the label's land run and cancelled it; the
// land run was re-run to green, and GitHub refused the push: `Required status check "CI OK" is
// expected`.
func TestNeedsFreshRun(t *testing.T) {
	at := func(s int) time.Time { return time.Date(2026, 11, 12, 5, 19, s, 0, time.UTC) }
	run := func(id int64, status, conclusion, title string, created int) workflowRun {
		return workflowRun{ID: id, Status: status, Conclusion: conclusion, DisplayTitle: title, CreatedAt: at(created)}
	}
	cancelledLand := run(10, "completed", "cancelled", "docs: a thing", 53)
	greenLand := run(10, "completed", "success", "docs: a thing", 53)
	liveLand := run(10, "in_progress", "", "docs: a thing", 53)
	redLand := run(10, "completed", "failure", "docs: a thing", 53)
	// The incident's shape: the same second, the higher ID.
	laterLight := run(11, "completed", "cancelled", "Light: docs: a thing", 53)
	olderLight := run(4, "completed", "success", "Light: docs: a thing", 10)
	// One event burst can start several land runs in a second; `newestLandRun` follows the live one.
	cancelledTwin := run(12, "completed", "cancelled", "docs: a thing", 53)

	cases := []struct {
		name string
		v    verdict
		run  workflowRun
		runs []workflowRun
		want int64
	}{
		{"a light run made after the land run cancelled it", verdictRed, cancelledLand, []workflowRun{cancelledLand, laterLight}, 11},
		{"a green land run with a newer light run beside it (the incident, after the re-run)", verdictGreen, greenLand, []workflowRun{laterLight, greenLand}, 11},
		{"a green land run behind a cancelled twin of the same burst", verdictGreen, greenLand, []workflowRun{greenLand, cancelledTwin}, 12},
		{"the usual land: the light run is the older one", verdictGreen, greenLand, []workflowRun{olderLight, greenLand}, 0},
		{"a land run alone", verdictGreen, greenLand, []workflowRun{greenLand}, 0},
		{"a person cancelled the land run: nothing newer", verdictRed, cancelledLand, []workflowRun{olderLight, cancelledLand}, 0},
		// The lanes it ran still count: wait for green, then ask (the fresh run skips them).
		{"a land run still going, with a newer run beside it", verdictPending, liveLand, []workflowRun{liveLand, laterLight}, 0},
		{"a red land run stays red", verdictRed, redLand, []workflowRun{redLand, laterLight}, 0},
		{"no land run at all", verdictMissing, workflowRun{}, []workflowRun{laterLight}, 0},
	}
	for _, c := range cases {
		got, ok := needsFreshRun(c.v, c.run, c.runs)
		if ok != (c.want != 0) || got.ID != c.want {
			t.Errorf("%s: got run %d, %v; want run %d", c.name, got.ID, ok, c.want)
		}
	}
}

// One ask per hiding run: the fresh run takes a poll or two to be listed, and asking again would
// start another. A fresh run that never shows up ends the wait with what to do, never a push; one
// GitHub has on its way (`landRunOnItsWay`) keeps it waiting, since asking again would order a
// second fresh run that cancels the first when both turn up (PR #1660, 2026-12-02).
func TestSlotRetakerAsksOncePerHidingRun(t *testing.T) {
	t0 := time.Date(2026, 11, 12, 5, 20, 0, 0, time.UTC)
	light, another := workflowRun{ID: 11}, workflowRun{ID: 15}
	late := time.Minute + successorWithin + time.Second
	var s slotRetaker
	steps := []struct {
		name     string
		hiding   workflowRun
		hidden   bool
		onItsWay bool
		at       time.Duration
		want     slotStep
	}{
		{"nothing hides the land run", workflowRun{}, false, false, 0, slotHeld},
		{"a newer run does: ask", light, true, false, 0, slotAsk},
		{"the fresh run isn't listed yet", light, true, false, 10 * time.Second, slotAwait},
		{"it's listed, and is the newest now", workflowRun{}, false, false, 20 * time.Second, slotHeld},
		{"another run hides that one: ask again", another, true, false, time.Minute, slotAsk},
		{"still not listed just inside the grace", another, true, false, time.Minute + successorWithin, slotAwait},
		{"on its way inside the grace changes nothing", another, true, true, time.Minute + successorWithin, slotAwait},
		{"past the grace, but GitHub has it on its way: wait, no second ask", another, true, true, late, slotGitHubSlow},
		{"still on its way later on", another, true, true, late + 10*time.Minute, slotGitHubSlow},
		{"no fresh run after the grace, and none on its way", another, true, false, late, slotLost},
	}
	for _, c := range steps {
		if got := s.next(c.hiding, c.hidden, c.onItsWay, t0.Add(c.at)); got != c.want {
			t.Errorf("%s: got %d, want %d", c.name, got, c.want)
		}
	}
}

// The label goes on only once the runs this land's own push or new PR starts are listed: a run
// made after the label's land run would cancel it and hide its `CI OK` (issue #1127).
func TestRunsToAwait(t *testing.T) {
	cases := []struct {
		name           string
		pushed, opened bool
		want           int
	}{
		{"a head origin already had: its runs are long listed", false, false, 0},
		{"a push to an open PR: its `synchronize` run", true, false, 1},
		{"a new PR: its `opened` run and the agent label's", true, true, 2},
		{"a new PR for a branch origin already had", false, true, 2},
	}
	for _, c := range cases {
		if got := runsToAwait(c.pushed, c.opened); got != c.want {
			t.Errorf("%s: got %d, want %d", c.name, got, c.want)
		}
	}
}

func TestNextAwait(t *testing.T) {
	cases := []struct {
		name               string
		listed, want       int
		waited, sinceFirst time.Duration
		wantStep           awaitStep
	}{
		{"nothing to wait for", 0, 0, 0, 0, awaitDone},
		{"the push's run isn't listed yet", 0, 1, 4 * time.Second, 0, awaitMore},
		{"it's listed", 1, 1, 6 * time.Second, 0, awaitDone},
		{"runs from an earlier push are listed too", 3, 1, 0, 0, awaitDone},
		// GitHub runs no `pull_request` workflow on a PR that conflicts with its base.
		{"no run at all: the label would start none either", 0, 1, appearWithin + time.Second, 0, awaitNoRun},
		{"a new PR's second run isn't listed yet", 1, 2, 8 * time.Second, 2 * time.Second, awaitMore},
		{"a second run that never comes doesn't hold the land up", 1, 2, time.Minute, burstWithin + time.Second, awaitDone},
	}
	for _, c := range cases {
		if got := nextAwait(c.listed, c.want, c.waited, c.sinceFirst); got != c.wantStep {
			t.Errorf("%s: got %d, want %d", c.name, got, c.wantStep)
		}
	}
}

func TestNextLandAsk(t *testing.T) {
	light := workflowRun{ID: 1, DisplayTitle: "Light: fix: x"}
	landing := workflowRun{ID: 2, DisplayTitle: "fix: x"}
	cases := []struct {
		name     string
		labeled  bool
		runs     []workflowRun
		onItsWay bool
		want     landAsk
	}{
		{"no label: add it", false, nil, false, askAddLabel},
		{"no label, a light run on head: add it", false, []workflowRun{light}, false, askAddLabel},
		// A push while the label is on starts a land run; it may not be listed yet.
		{"label on, no run yet: wait for the push's land run", true, nil, false, askNothing},
		{"label on, a land run on head: wait for it", true, []workflowRun{light, landing}, false, askNothing},
		{"label on, only light runs on head: off and on again", true, []workflowRun{light}, false, askRelabel},
		// PR #1660 (2026-12-02): the label's run was made but not listed; asking again ordered
		// another land run, and each one that turned up cancelled the one before.
		{"label on, only light runs listed, the label's run on its way: wait", true, []workflowRun{light}, true, askNothing},
	}
	for _, c := range cases {
		if got := nextLandAsk(c.labeled, c.runs, c.onItsWay); got != c.want {
			t.Errorf("%s: got %d, want %d", c.name, got, c.want)
		}
	}
}

// A run that showed up once and then dropped out of GitHub's list (2026-10-20: "no CI run after
// 5m0s" right after "Waiting for CI OK: …/runs/39442510363") is still on its way, so only a run
// that never appeared ends the wait.
//
// Past `appearWithin`, a conflict stops it (GitHub runs no CI on one), a land run on its way keeps
// it waiting (PR #1660, 2026-12-02: GitHub listed the label's run minutes after it made it), and
// anything else stops it without blaming the PR.
func TestNextMissingStep(t *testing.T) {
	yes, no := true, false
	late := appearWithin + time.Second
	cases := []struct {
		name      string
		seen      bool
		waited    time.Duration
		mergeable *bool
		onItsWay  bool
		want      missingStep
	}{
		{"just pushed", false, time.Minute, nil, false, missingWait},
		{"seen, then missing", true, appearWithin + time.Hour, &no, false, missingWait},
		{"never appeared, and the PR conflicts", false, late, &no, false, missingConflict},
		{"a conflict wins over a suite: GitHub runs no CI on it", false, late, &no, true, missingConflict},
		{"never listed, but GitHub has it on its way", false, late, &yes, true, missingGitHubSlow},
		{"on its way while GitHub still works out mergeability", false, late, nil, true, missingGitHubSlow},
		{"no conflict and no sign of a run", false, late, &yes, false, missingGiveUp},
		{"mergeability unknown and no sign of a run", false, late, nil, false, missingGiveUp},
	}
	for _, c := range cases {
		if got := nextMissingStep(c.seen, c.waited, c.mergeable, c.onItsWay); got != c.want {
			t.Errorf("%s: got %d, want %d", c.name, got, c.want)
		}
	}
}

// The no-run message blames the PR only when GitHub says it conflicts (PR #1660 had no conflict,
// yet the old message asked about one).
func TestNoRunMessage(t *testing.T) {
	head := "a04372220069bd86013e2e392144f6c805005195"
	yes, no := true, false
	conflict := noRunMessage(head, "pnpm land", &no)
	if !strings.Contains(conflict, "conflicts with main") || strings.Contains(conflict, "githubstatus") {
		t.Errorf("a conflict says so, and only that:\n%s", conflict)
	}
	clean := noRunMessage(head, "pnpm land", &yes)
	for _, want := range []string{"a04372220069", "doesn't conflict", "githubstatus.com", "pnpm land"} {
		if !strings.Contains(clean, want) {
			t.Errorf("a clean PR's message misses %q:\n%s", want, clean)
		}
	}
	if strings.Contains(clean, "Does the PR conflict") {
		t.Errorf("a clean PR's message still asks about a conflict:\n%s", clean)
	}
	unknown := noRunMessage(head, "pnpm land", nil)
	for _, want := range []string{"githubstatus.com", "conflict"} {
		if !strings.Contains(unknown, want) {
			t.Errorf("an unknown PR's message misses %q:\n%s", want, unknown)
		}
	}
}

// PR #1660 (2026-12-02, GitHub's "Incident with Webhooks and Actions"): `land` labelled it at
// 16:13:27Z, GitHub made the label's run (suite 126901145707, queued) at 16:17:25Z, and the runs
// list didn't show it for many minutes. Each re-run of `land` saw only light runs and took the
// label off and on again, ordering land runs that cancelled each other as they turned up.
func TestLandRunOnItsWay(t *testing.T) {
	at := func(hms string) time.Time {
		ts, err := time.Parse(time.RFC3339, "2026-12-02T"+hms+"Z")
		if err != nil {
			t.Fatal(err)
		}
		return ts
	}
	ask := at("16:13:27")
	pushRun := workflowRun{ID: 46922917311, CreatedAt: at("16:09:24"), CheckSuiteID: 126897681195, DisplayTitle: "Light: feat(selection): x"}
	agentLabelRun := workflowRun{ID: 46923086822, CreatedAt: at("16:10:30"), CheckSuiteID: 126898149894, DisplayTitle: "Light: checks nothing (the claude-created label): feat(selection): x"}
	runs := []workflowRun{pushRun, agentLabelRun}
	labelSuite := checkSuite{ID: 126901145707, Status: "queued", CreatedAt: at("16:17:25")}
	codeqlSuite := checkSuite{ID: 126897679875, Status: "in_progress", CreatedAt: at("16:09:24")}
	suites := []checkSuite{codeqlSuite, labelSuite}
	pastGrace := ask.Add(askGrace + time.Minute)
	cases := []struct {
		name   string
		ask    time.Time
		runs   []workflowRun
		suites []checkSuite
		now    time.Time
		want   bool
	}{
		{"never asked", time.Time{}, runs, suites, pastGrace, false},
		{"asked a minute ago, nothing made yet", ask, runs, []checkSuite{codeqlSuite}, ask.Add(time.Minute), true},
		{"the label's suite is queued, its run not listed (16:25Z re-run)", ask, runs, suites, at("16:25:06"), true},
		{"a queued, unlisted suite keeps it on its way past the grace", ask, runs, suites, pastGrace, true},
		{"past the grace with no suite: the ask is lost", ask, runs, []checkSuite{codeqlSuite}, pastGrace, false},
		{"a land run made after the ask answers it", ask,
			append(slices.Clone(runs), workflowRun{ID: 46924176538, CreatedAt: at("16:17:25"), CheckSuiteID: labelSuite.ID, DisplayTitle: "feat(selection): x"}),
			suites, ask.Add(time.Minute), false},
		{"a listed light run's suite is no unlisted run", ask,
			append(slices.Clone(runs), workflowRun{ID: 9, CreatedAt: at("16:17:25"), CheckSuiteID: labelSuite.ID, DisplayTitle: "Light: feat(selection): x"}),
			suites, pastGrace, false},
		{"a light push run after the ask: the label came off since", ask,
			append(slices.Clone(runs), workflowRun{ID: 10, CreatedAt: at("16:14:00"), DisplayTitle: "Light: feat(selection): x"}),
			suites, ask.Add(time.Minute), false},
		{"another label's run after the ask doesn't answer it", ask,
			append(slices.Clone(runs), workflowRun{ID: 11, CreatedAt: at("16:14:00"), DisplayTitle: "Light: checks nothing (the bug label): feat(selection): x"}),
			[]checkSuite{codeqlSuite}, ask.Add(time.Minute), true},
		{"a finished unlisted suite isn't a run on its way", ask, runs,
			[]checkSuite{{ID: 12, Status: "completed", CreatedAt: at("16:20:00")}}, pastGrace, false},
		{"a suite from before the ask isn't its run", ask, runs, []checkSuite{{ID: 13, Status: "queued", CreatedAt: at("16:12:00")}}, pastGrace, false},
	}
	for _, c := range cases {
		if got := landRunOnItsWay(c.ask, c.runs, c.suites, c.now); got != c.want {
			t.Errorf("%s: got %v, want %v", c.name, got, c.want)
		}
	}
}

// The newest `land` label event is the ask; another label's events and removals aren't.
func TestNewestLandAsk(t *testing.T) {
	at := func(hms string) time.Time {
		ts, _ := time.Parse(time.RFC3339, "2026-12-02T"+hms+"Z")
		return ts
	}
	var events []labelEvent
	if got := newestLandAsk(events); !got.IsZero() {
		t.Errorf("no events: got %v", got)
	}
	events = []labelEvent{
		{Type: "LabeledEvent", CreatedAt: at("16:08:04"), Label: prLabel{Name: agentLabel}},
		{Type: "LabeledEvent", CreatedAt: at("16:13:27"), Label: prLabel{Name: landLabel}},
		{Type: "UnlabeledEvent", CreatedAt: at("16:25:06"), Label: prLabel{Name: landLabel}},
		{Type: "LabeledEvent", CreatedAt: at("16:25:08"), Label: prLabel{Name: landLabel}},
		{Type: "LabeledEvent", CreatedAt: at("16:26:00"), Label: prLabel{Name: "bug"}},
	}
	if got := newestLandAsk(events); !got.Equal(at("16:25:08")) {
		t.Errorf("got %v, want 16:25:08", got)
	}
}
