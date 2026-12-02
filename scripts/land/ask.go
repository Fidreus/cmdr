package main

import (
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"
)

// Asking CI for a land run: the PR's `land` label, when it goes on, and the fresh run a land run
// gets when a newer run on the commit hides it. GitHub's ruleset reads `CI OK` off the newest run
// of the workflow on a commit, so the land run must be the newest one there (DETAILS.md § Gotcha:
// GitHub reads only the newest run on a commit).

// landAsk is how `land` asks CI to land the head (`ci.yml`'s `mode` step reads the PR's labels).
type landAsk int

const (
	// askAddLabel: the PR lacks the `land` label; adding it starts a land run on the head.
	askAddLabel landAsk = iota
	// askNothing: the label is on, so the head's land run exists or is on its way (a push while
	// the label is on runs as a land run).
	askNothing
	// askRelabel: the label is on, yet every run on the head is light (it went on before this
	// head, or its run never started), so taking it off and on again starts one.
	askRelabel
)

// nextLandAsk decides how to get a land run on the head, from whether the PR has the label, the
// CI runs on the head so far, and whether the label's last ask still has its land run coming
// (`landRunOnItsWay`). No run at all with the label on is a push whose land run hasn't shown up
// yet. Asking again while one is on its way orders a second land run, and in the PR's
// concurrency group each that turns up cancels the one before (PR #1660, 2026-12-02).
func nextLandAsk(labeled bool, runs []workflowRun, onItsWay bool) landAsk {
	switch {
	case !labeled:
		return askAddLabel
	case len(runs) > 0 && len(landRuns(runs)) == 0 && !onItsWay:
		return askRelabel
	default:
		return askNothing
	}
}

// burstWithin: how long a new PR's second run (the agent label's, beside the `opened` one) gets to
// be listed once the first is. Both come within seconds; past this the label goes on anyway.
const burstWithin = 30 * time.Second

// runsToAwait is how many CI runs this land's own push or new PR starts on the head, which must
// be listed before the `land` label goes on: a run made after the label's land run reads a
// payload without the label, runs light, cancels the land run, and hides its `CI OK`. A push to
// an open PR starts one (`synchronize`); a new PR starts two (`opened`, and `labeled` for the
// agent label), and its branch push none, since no PR existed yet. A head origin already had
// starts nothing now.
func runsToAwait(pushed, opened bool) int {
	switch {
	case opened:
		return 2
	case pushed:
		return 1
	default:
		return 0
	}
}

type awaitStep int

const (
	awaitMore awaitStep = iota
	// awaitDone: the runs are listed (or the last of a burst never came), so the label can go on.
	awaitDone
	// awaitNoRun: the push started no run within `appearWithin`, so the label would start none
	// either: GitHub runs no `pull_request` workflow on a PR that conflicts with its base.
	awaitNoRun
)

// nextAwait decides whether the runs this land started are all listed. listed counts the CI runs
// on the head, want is `runsToAwait`, waited is the time since the wait began, and sinceFirst the
// time since a run was first listed.
func nextAwait(listed, want int, waited, sinceFirst time.Duration) awaitStep {
	switch {
	case listed >= want:
		return awaitDone
	case listed == 0 && waited > appearWithin:
		return awaitNoRun
	case listed > 0 && sinceFirst > burstWithin:
		return awaitDone
	default:
		return awaitMore
	}
}

// hiddenBy finds the newest CI run on the head made after run: the one GitHub's ruleset reads
// instead of it.
func hiddenBy(runs []workflowRun, run workflowRun) (workflowRun, bool) {
	if len(runs) == 0 {
		return workflowRun{}, false
	}
	if newest := slices.MaxFunc(runs, byAge); byAge(newest, run) > 0 {
		return newest, true
	}
	return workflowRun{}, false
}

// needsFreshRun says whether the land run the wait follows (`ciVerdict`'s) can no longer land the
// head and a fresh land run must replace it, and names the run in its way. Two cases, both a run
// made after it:
//   - it was cancelled: a light run took its slot in the PR's concurrency group (the push's run,
//     made after the label's; PR #1010, 2026-11-05). With nothing newer, a person cancelled it,
//     which stays red.
//   - it's green: GitHub won't read its `CI OK` (PR #1116, 2026-11-12, issue #1127).
//
// A land run still going isn't replaced yet: the lanes it passes let the fresh run skip them. A
// re-run never helps here: it stays in the old run's check suite, behind the newer one.
func needsFreshRun(v verdict, run workflowRun, runs []workflowRun) (workflowRun, bool) {
	if v != verdictGreen && (v != verdictRed || !run.cancelled()) {
		return workflowRun{}, false
	}
	return hiddenBy(runs, run)
}

// slotStep is what the wait does about a land run that needs replacing (`needsFreshRun`).
type slotStep int

const (
	// slotHeld: nothing hides the land run.
	slotHeld slotStep = iota
	// slotAsk: ask CI for a fresh land run (the label off and on again), which is the newest then.
	slotAsk
	// slotAwait: asked, and the fresh run isn't listed yet.
	slotAwait
	// slotGitHubSlow: asked, past `successorWithin`, and GitHub has the fresh run on its way
	// (`landRunOnItsWay`) but doesn't list it yet. Keep waiting, bounded by the wait's own timeout.
	slotGitHubSlow
	// slotLost: asked, and no fresh run showed up within `successorWithin`, nor is one on its way.
	slotLost
)

// slotRetaker asks for a fresh land run once per hiding run: GitHub's list takes a poll or two to
// show the fresh run, and a second ask would start another.
type slotRetaker struct{ asked map[int64]time.Time }

// next decides the step for this poll. hiding is the run in the land run's way, when hidden, and
// onItsWay is `landRunOnItsWay` for the fresh run's ask, which only counts past `successorWithin`.
func (s *slotRetaker) next(hiding workflowRun, hidden, onItsWay bool, now time.Time) slotStep {
	if !hidden {
		return slotHeld
	}
	since, ok := s.asked[hiding.ID]
	switch {
	case !ok:
		if s.asked == nil {
			s.asked = map[int64]time.Time{}
		}
		s.asked[hiding.ID] = now
		return slotAsk
	case now.Sub(since) <= successorWithin:
		return slotAwait
	case onItsWay:
		return slotGitHubSlow
	default:
		return slotLost
	}
}

// retake acts on this poll's verdict when the land run needs replacing: it asks for the fresh run
// (once), and returns whether the wait should poll again instead of reading the verdict (which
// must never reach a push while a newer run hides the green) and the delay before that poll. It
// reads whether the fresh run is on its way (watch) only once `successorWithin` has passed.
func (s *slotRetaker) retake(r runner, watch *askWatch, pr pullRequest, head string, v verdict, run workflowRun, runs []workflowRun, cfg config) (bool, time.Duration, error) {
	hiding, hidden := needsFreshRun(v, run, runs)
	now := time.Now()
	step := s.next(hiding, hidden, false, now)
	if step == slotLost {
		onItsWay, err := watch.onItsWay(r, pr, head, runs)
		if err != nil {
			return false, 0, err
		}
		step = s.next(hiding, hidden, onItsWay, now)
	}
	switch step {
	case slotAsk:
		if run.cancelled() {
			say("A light run took the land run's slot (GitHub started the push's run after the label's), so asking CI for a fresh land run.")
		} else {
			say("%s is green, but a newer CI run on the commit hides it from GitHub's ruleset, which reads only the newest (https://github.com/%s/actions/runs/%d). Asking CI for a fresh land run: the lanes that passed skip.", ciCheck, repo, hiding.ID)
		}
		// This ask is now the newest: the watch reads it afresh.
		watch.read = false
		return true, fastPoll, freshLandRun(r, pr)
	case slotAwait:
		return true, fastPoll, nil
	case slotGitHubSlow:
		if !watch.said {
			say("The fresh land run isn't listed on %s after %s, but GitHub has it on its way (an Actions slowdown? https://www.githubstatus.com), so waiting for it rather than asking again.", head[:12], successorWithin)
			watch.said = true
		}
		return true, slowPoll, nil
	case slotLost:
		return false, 0, errSlotLost(head, hiding, cfg)
	case slotHeld:
	}
	return false, 0, nil
}

// errSlotLost: the fresh land run `land` asked for never showed up, so nothing on the head can
// land it.
func errSlotLost(head string, hiding workflowRun, cfg config) error {
	msg := fmt.Sprintf("A newer CI run on %s hides its land run from GitHub's ruleset (https://github.com/%s/actions/runs/%d), and the fresh land run I asked for didn't start within %s. Nothing landed. Ask again: %s", head[:12], repo, hiding.ID, successorWithin, cfg.command())
	if cfg.keepsCommitID() {
		return errors.New(msg)
	}
	return errors.New(msg + "\nStill stuck? A new commit ID gets one clean run:\n  git commit --amend --no-edit && " + cfg.command())
}

// dropLandLabel takes the `land` label off the branch's open PR, so the push that follows runs
// light. No PR, or no label, is nothing to do.
func dropLandLabel(r runner, branch string) error {
	pr, ok, err := findOpenPR(r, branch)
	if err != nil || !ok || !pr.hasLabel(landLabel) {
		return err
	}
	if _, err := r.gh("pr", "edit", fmt.Sprint(pr.Number), "-R", repo, "--remove-label", landLabel); err != nil {
		return fmt.Errorf("couldn't take the %q label off %s, so I didn't push (the push would run every lane):\n%w", landLabel, pr.URL, err)
	}
	return nil
}

// askToLand makes sure a land run is on its way for head (`nextLandAsk`): it adds the PR's `land`
// label, or takes it off and on again when the label is on but every run on head is light. A PR
// this land just opened lacks the label, so it gets it here: one `labeled` event, one land run.
//
// The label goes on only once the runs this land itself started on head are listed (started, from
// `runsToAwait`), so the label's land run is the newest run on the commit.
func askToLand(r runner, pr pullRequest, head string, started int, cfg config) error {
	var runs struct {
		WorkflowRuns []workflowRun `json:"workflow_runs"`
	}
	labeled := pr.hasLabel(landLabel)
	// Without the label, the runs don't change the answer.
	if labeled {
		if err := r.ghAPI(&runs, ciRunsPath(head, cfg.merge)); err != nil {
			return err
		}
	}
	// Only light runs listed: is the label's land run made, or being made, but not listed yet?
	onItsWay := false
	if labeled && len(runs.WorkflowRuns) > 0 && len(landRuns(runs.WorkflowRuns)) == 0 {
		var watch askWatch
		var err error
		if onItsWay, err = watch.onItsWay(r, pr, head, runs.WorkflowRuns); err != nil {
			return err
		}
	}
	switch nextLandAsk(labeled, runs.WorkflowRuns, onItsWay) {
	case askNothing:
		if onItsWay {
			say("The %q label already asked CI to land %s, and GitHub hasn't listed that run yet, so waiting for it rather than asking again (a second ask would cancel it).", landLabel, head[:12])
		}
		return nil
	case askRelabel:
		if err := freshLandRun(r, pr); err != nil {
			return err
		}
	case askAddLabel:
		if err := awaitStartedRuns(r, pr, head, started, cfg); err != nil {
			return err
		}
		if err := addLandLabel(r, pr); err != nil {
			return err
		}
	}
	say("Asked CI to land %s: every lane it needs runs now.", head[:12])
	return nil
}

func addLandLabel(r runner, pr pullRequest) error {
	if _, err := r.gh("pr", "edit", fmt.Sprint(pr.Number), "-R", repo, "--add-label", landLabel); err != nil {
		return fmt.Errorf("couldn't add the %q label to %s, which asks CI for the land run:\n%w", landLabel, pr.URL, err)
	}
	return nil
}

// freshLandRun takes the `land` label off and on again: one `labeled` event, one new land run on
// the PR's head, newer than every run there.
func freshLandRun(r runner, pr pullRequest) error {
	if _, err := r.gh("pr", "edit", fmt.Sprint(pr.Number), "-R", repo, "--remove-label", landLabel); err != nil {
		return fmt.Errorf("couldn't take the %q label off %s to put it back on:\n%w", landLabel, pr.URL, err)
	}
	return addLandLabel(r, pr)
}

// listPoll is how often `awaitStartedRuns` looks for runs that show up within seconds.
const listPoll = 2 * time.Second

// awaitStartedRuns waits until the CI runs this land's own push or new PR started on head are
// listed (`nextAwait`), so none of them can be made after the label's land run.
func awaitStartedRuns(r runner, pr pullRequest, head string, want int, cfg config) error {
	if want == 0 {
		return nil
	}
	start := time.Now()
	var first time.Time
	for {
		var runs struct {
			WorkflowRuns []workflowRun `json:"workflow_runs"`
		}
		if err := r.ghAPI(&runs, ciRunsPath(head, cfg.merge)); err != nil {
			return err
		}
		listed := len(runs.WorkflowRuns)
		if listed > 0 && first.IsZero() {
			first = time.Now()
		}
		var sinceFirst time.Duration
		if !first.IsZero() {
			sinceFirst = time.Since(first)
		}
		switch nextAwait(listed, want, time.Since(start), sinceFirst) {
		case awaitDone:
			return nil
		case awaitNoRun:
			// A failed read leaves it unknown, and the message then names both causes.
			mergeable, _ := prMergeable(r, pr.Number)
			return errors.New(noRunMessage(head, cfg.command(), mergeable))
		case awaitMore:
		}
		time.Sleep(listPoll)
	}
}

// actionsAppID is the GitHub Actions app, the one that makes CI's check suites (and the only app
// `main`'s CI ruleset takes `CI OK` from).
const actionsAppID = 15368

// askWatch reads what `landRunOnItsWay` needs. The ask (the PR's newest `land` label event) is read
// once per wait, and again after `slotRetaker` asks, through GraphQL: REST lists a PR's events
// oldest first, so the newest could sit on any page. The suites are a REST list, so an unchanged
// one is a free 304.
type askWatch struct {
	ask  time.Time
	read bool
	// said: the wait told the user GitHub is slow (`missing`, `retake`), once.
	said bool
}

func (w *askWatch) onItsWay(r runner, pr pullRequest, head string, runs []workflowRun) (bool, error) {
	if !w.read {
		ask, err := readLandAsk(r, pr.Number)
		if err != nil {
			return false, err
		}
		w.ask, w.read = ask, true
	}
	var suites struct {
		CheckSuites []checkSuite `json:"check_suites"`
	}
	if err := r.ghAPI(&suites, fmt.Sprintf("repos/%s/commits/%s/check-suites?app_id=%d&per_page=100", repo, head, actionsAppID)); err != nil {
		return false, err
	}
	return landRunOnItsWay(w.ask, runs, suites.CheckSuites, time.Now()), nil
}

// labelTimelineQuery reads a PR's newest label events.
const labelTimelineQuery = `query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      timelineItems(last: 50, itemTypes: [LABELED_EVENT]) {
        nodes { __typename ... on LabeledEvent { createdAt label { name } } }
      }
    }
  }
}`

// readLandAsk is when the PR's `land` label last went on (`newestLandAsk`), zero if never.
func readLandAsk(r runner, number int) (time.Time, error) {
	owner, name, _ := strings.Cut(repo, "/")
	var out struct {
		Data struct {
			Repository struct {
				PullRequest struct {
					TimelineItems struct {
						Nodes []labelEvent `json:"nodes"`
					} `json:"timelineItems"`
				} `json:"pullRequest"`
			} `json:"repository"`
		} `json:"data"`
	}
	if err := r.ghJSON(&out, "api", "graphql", "-f", "owner="+owner, "-f", "name="+name, "-F", fmt.Sprintf("number=%d", number), "-f", "query="+labelTimelineQuery); err != nil {
		return time.Time{}, err
	}
	return newestLandAsk(out.Data.Repository.PullRequest.TimelineItems.Nodes), nil
}

// missingStep is what a poll that lists no land run on the head does.
type missingStep int

const (
	// missingWait: too early to tell, or a run was seen and dropped out of the list.
	missingWait missingStep = iota
	// missingConflict: the PR conflicts with `main`, so GitHub runs no CI on it. Stop.
	missingConflict
	// missingGitHubSlow: GitHub has the land run on its way but doesn't list it yet. Keep waiting,
	// bounded by the wait's own timeout.
	missingGitHubSlow
	// missingGiveUp: no conflict, and no sign of a run. Stop without blaming the PR.
	missingGiveUp
)

// nextMissingStep decides what a poll that lists no land run does. Only a run that never showed
// up can end the wait: one that was seen and then dropped out of the list (it happened
// 2026-10-20, with the run still queued) is still on its way, and the wait's own timeout bounds
// it. Past `appearWithin`, mergeable (GitHub's view, nil while computing) false is a conflict,
// which wins: GitHub runs no CI on one. onItsWay is `landRunOnItsWay`.
func nextMissingStep(seen bool, waited time.Duration, mergeable *bool, onItsWay bool) missingStep {
	switch {
	case seen || waited <= appearWithin:
		return missingWait
	case mergeable != nil && !*mergeable:
		return missingConflict
	case onItsWay:
		return missingGitHubSlow
	default:
		return missingGiveUp
	}
}

// noRunMessage says why no CI run is on head after `appearWithin`, blaming the PR only when GitHub
// says it conflicts (mergeable false). mergeable nil: GitHub hasn't worked it out, so both.
func noRunMessage(head, again string, mergeable *bool) string {
	const status = "GitHub may be having trouble (https://www.githubstatus.com)"
	switch {
	case mergeable != nil && !*mergeable:
		return fmt.Sprintf("no CI run on %s after %s: the PR conflicts with main, and GitHub runs no CI on one that does. Rebase onto main, then land again: %s", head[:12], appearWithin, again)
	case mergeable != nil:
		return fmt.Sprintf("no CI run on %s after %s, and the PR doesn't conflict with main, so GitHub never started one. %s. Land again, which asks for a fresh run: %s", head[:12], appearWithin, status, again)
	default:
		return fmt.Sprintf("no CI run on %s after %s, and GitHub hasn't worked out yet whether the PR conflicts with main. Check the PR page: a conflict needs a rebase; without one, %s. Then land again: %s", head[:12], appearWithin, status, again)
	}
}

// checkSuite is one of `repos/{repo}/commits/{sha}/check-suites`' `check_suites`, read for the
// GitHub Actions app only. GitHub makes a run's suite with the run, and in a GitHub incident it
// can list the suite while the workflow-runs list still lacks the run (PR #1660, 2026-12-02).
type checkSuite struct {
	ID        int64     `json:"id"`
	Status    string    `json:"status"`
	CreatedAt time.Time `json:"created_at"`
}

// labelEvent is one `LabeledEvent` of a PR's GraphQL timeline.
type labelEvent struct {
	Type      string    `json:"__typename"`
	CreatedAt time.Time `json:"createdAt"`
	Label     prLabel   `json:"label"`
}

// newestLandAsk is when the `land` label last went on the PR, zero if never.
func newestLandAsk(events []labelEvent) time.Time {
	var newest time.Time
	for _, e := range events {
		if e.Type == "LabeledEvent" && e.Label.Name == landLabel && e.CreatedAt.After(newest) {
			newest = e.CreatedAt
		}
	}
	return newest
}

// askGrace: how long GitHub gets to make the run a `land` label asked for before the ask counts as
// lost. PR #1660 (2026-12-02, an Actions incident): labelled 16:13:27Z, its run made 16:17:25Z.
const askGrace = 15 * time.Minute

// landRunOnItsWay says whether the newest `land` label ask (ask, zero if none) still has its land
// run coming though none is listed, so asking again would only order another run that cancels
// this one when both turn up (PR #1660, 2026-12-02). Not when a land run made since is listed
// (answered), or a light run that isn't another label's (a push while the label was off: the ask
// was undone). Then yes when GitHub Actions has an unfinished suite on head made since the ask
// that no listed run owns (made, just not listed yet), or the ask is younger than `askGrace` (not
// made yet). A suite another workflow made since (only `ci.yml` runs on `labeled`; a review's run
// is quick) can hold the wait, bounded by its own timeout, never land anything.
func landRunOnItsWay(ask time.Time, runs []workflowRun, suites []checkSuite, now time.Time) bool {
	if ask.IsZero() {
		return false
	}
	listed := map[int64]bool{}
	for _, run := range runs {
		listed[run.CheckSuiteID] = true
		if run.CreatedAt.Before(ask) || run.isLabelRun() {
			continue
		}
		return false
	}
	for _, s := range suites {
		if s.Status != "completed" && !s.CreatedAt.Before(ask) && !listed[s.ID] {
			return true
		}
	}
	return now.Sub(ask) < askGrace
}
