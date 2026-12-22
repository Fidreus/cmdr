package main

import (
	"errors"
	"runtime"
	"strings"
	"sync"
	"testing"
	"time"

	"cmdr/scripts/check/checks"
	"cmdr/scripts/check/cpubudget"
)

// coreMeter adds up the weights of the fake lanes running at once, across runners.
type coreMeter struct {
	mu        sync.Mutex
	now, peak int
	ran       []string
}

func (m *coreMeter) lane(id string, weight int, hold time.Duration) checks.CheckDefinition {
	def := exclusiveDef(id, "", func(*checks.CheckContext) (checks.CheckResult, error) {
		m.mu.Lock()
		m.now += weight
		m.peak = max(m.peak, m.now)
		m.ran = append(m.ran, id)
		m.mu.Unlock()
		time.Sleep(hold)
		m.mu.Lock()
		m.now -= weight
		m.mu.Unlock()
		return checks.Success("ok"), nil
	})
	def.CpuWeight = weight
	return def
}

func testBudget(t *testing.T, dir string, cores int) cpuBudget {
	t.Helper()
	b, err := cpubudget.Open(dir, cores)
	if err != nil {
		t.Fatal(err)
	}
	return b
}

// runWithBudget runs the lanes as one `pnpm check` would, failing the test if it hangs.
func runWithBudget(t *testing.T, budget cpuBudget, failFast bool, defs ...checks.CheckDefinition) (failed bool) {
	t.Helper()
	r := NewRunner(&checks.CheckContext{RootDir: "/x/worktree"}, defs, nil, failFast, true, true)
	r.budget = budget
	done := make(chan struct{})
	go func() { failed, _ = r.Run(); close(done) }()
	select {
	case <-done:
	case <-time.After(20 * time.Second):
		t.Error("the run never finished")
	}
	return failed
}

func TestRunsShareTheCores(t *testing.T) {
	dir, meter := t.TempDir(), &coreMeter{}
	var wg sync.WaitGroup
	for range 3 {
		wg.Go(func() {
			runWithBudget(t, testBudget(t, dir, 16), false,
				meter.lane("a", 8, 60*time.Millisecond), meter.lane("b", 8, 60*time.Millisecond), meter.lane("c", 11, 60*time.Millisecond))
		})
	}
	wg.Wait()
	if meter.peak > 16 {
		t.Errorf("three runs used %d cores at once, over the machine's 16", meter.peak)
	}
	if len(meter.ran) != 9 {
		t.Errorf("%d lanes ran, want all 9", len(meter.ran))
	}
}

// A light lane is over before a wait would be worth it, and `--fast` has to stay fast.
func TestLightAndFastLanesDontWaitForSharedCores(t *testing.T) {
	budget := testBudget(t, t.TempDir(), 4)
	grant, err := budget.Acquire(4, cpubudget.Holder{Run: "other", Lane: "clippy"})
	if err != nil {
		t.Fatal(err)
	}
	defer grant.Release()
	meter := &coreMeter{}
	fast := meter.lane("fast", 3, 0)
	fast.IsFast = true
	start := time.Now()
	runWithBudget(t, budget, false, meter.lane("light", 1, 0), fast)
	if took := time.Since(start); took > 2*time.Second {
		t.Errorf("took %s with every shared core out", took)
	}
}

// Lanes behind one resource still pass it on when each also needs shared cores, and
// another run holding cores in between can't wedge them.
func TestExclusiveLanesAndSharedCoresDontDeadlock(t *testing.T) {
	dir, meter := t.TempDir(), &coreMeter{}
	var wg sync.WaitGroup
	for range 3 {
		wg.Go(func() {
			var defs []checks.CheckDefinition
			for _, id := range []string{"a", "b", "c", "d"} {
				def := meter.lane(id, 8, 20*time.Millisecond)
				def.Exclusive = checks.ResourceCargoBuildDir
				defs = append(defs, def)
			}
			defs = append(defs, meter.lane("free", 11, 20*time.Millisecond))
			runWithBudget(t, testBudget(t, dir, 12), false, defs...)
		})
	}
	wg.Wait()
	if len(meter.ran) != 15 || meter.peak > 12 {
		t.Errorf("%d lanes ran using up to %d cores, want 15 within 12", len(meter.ran), meter.peak)
	}
}

type brokenBudget struct{ cpuBudget }

func (brokenBudget) Acquire(int, cpubudget.Holder) (*cpubudget.Grant, error) {
	return nil, errors.New("disk full")
}

func TestABrokenBudgetStillRunsTheLane(t *testing.T) {
	meter := &coreMeter{}
	runWithBudget(t, brokenBudget{testBudget(t, t.TempDir(), 4)}, false, meter.lane("a", 4, 0))
	if len(meter.ran) != 1 {
		t.Error("the lane didn't run")
	}
}

func TestFailFastEndsTheRun(t *testing.T) {
	for name, budget := range map[string]cpuBudget{"alone": nil, "sharing": testBudget(t, t.TempDir(), 8)} {
		t.Run(name, func(t *testing.T) {
			meter := &coreMeter{}
			red := exclusiveDef("red", "x", func(*checks.CheckContext) (checks.CheckResult, error) { return checks.CheckResult{}, errChecked })
			red.CpuWeight = 8
			next := meter.lane("next", 8, 0)
			next.Exclusive = "x"
			if !runWithBudget(t, budget, true, red, next) {
				t.Error("a run with a red lane passed")
			}
			if len(meter.ran) != 0 {
				t.Error("a lane started after the failure")
			}
		})
	}
}

func TestCPUWaitNoticeSaysWhoHasTheCores(t *testing.T) {
	budget := testBudget(t, t.TempDir(), 16)
	grant, err := budget.Acquire(11, cpubudget.Holder{Run: "my-worktree", Lane: "svelte-tests"})
	if err != nil {
		t.Fatal(err)
	}
	defer grant.Release()
	def := &checks.CheckDefinition{ID: "clippy", CpuWeight: 8}
	got := cpuWaitNotice(def, budget, 0, 6*time.Second)
	for _, want := range []string{"clippy", "6s", "8 of this Mac's 16", "svelte-tests 11 (my-worktree"} {
		if !strings.Contains(got, want) {
			t.Errorf("%q doesn't say %q", got, want)
		}
	}
}

func TestSharedCoresOverride(t *testing.T) {
	for override, want := range map[string]int{"": 16, "0": 0, " 6 ": 6} {
		if got, err := sharedCores(override, 16); err != nil || got != want {
			t.Errorf("sharedCores(%q) = %d, %v; want %d", override, got, err, want)
		}
	}
	for _, bad := range []string{"-1", "many"} {
		if _, err := sharedCores(bad, runtime.NumCPU()); err == nil {
			t.Errorf("sharedCores(%q) took it", bad)
		}
	}
}

func TestCIDoesntShareTheMachine(t *testing.T) {
	if budget := shareMachine(&cliFlags{ciMode: true}); budget != nil {
		t.Error("a CI run took a shared budget")
	}
}
