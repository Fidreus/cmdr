package main

import (
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"time"

	"cmdr/scripts/check/checks"
	"cmdr/scripts/check/cpubudget"
)

// Every `pnpm check` on the machine used to budget all its cores for itself, so
// three worktrees checking at once ran three times the compilers it can carry. The
// heavy lanes now take their cores from one budget all runs share (`cpubudget`).
// DETAILS.md § "The shared CPU budget".

// cpuBudgetEnv overrides the shared budget's core count; 0 switches sharing off.
const cpuBudgetEnv = "CMDR_CHECK_CPU_BUDGET"

// checkNiceness lowers this run and everything it starts below the apps in use. It
// costs an idle machine nothing. ❌ Not `taskpolicy -b`: it pins work to the
// efficiency cores, 4-6 times slower.
const checkNiceness = 10

// How long a lane waits for shared cores before the run says so, and how often it
// repeats it.
const (
	cpuWaitNoticeAfter = 5 * time.Second
	cpuWaitNoticeEvery = 2 * time.Minute
)

// cpuBudget is what the runner needs of `cpubudget.Budget`.
type cpuBudget interface {
	Acquire(want int, who cpubudget.Holder) (*cpubudget.Grant, error)
	Holders() []cpubudget.Holder
	Cores() int
}

// shareMachine makes this a run that shares the machine: lower priority, heavy
// tools capped at the cores their lane is granted, and the budget to take them
// from. CI runs one job per machine slot and gets none of it.
func shareMachine(flags *cliFlags) cpuBudget {
	if flags.ciMode {
		return nil
	}
	if !flags.fast {
		lowerPriority(checkNiceness)
	}
	cores, err := sharedCores(os.Getenv(cpuBudgetEnv), runtime.NumCPU())
	if err != nil {
		printNotice("%v, so this run uses the default", err)
		cores = runtime.NumCPU()
	}
	if cores == 0 {
		return nil
	}
	dir, err := logPath("cpu-budget")
	if err == nil {
		var budget *cpubudget.Budget
		if budget, err = cpubudget.Open(dir, cores); err == nil {
			checks.CapLaneCores()
			return budget
		}
	}
	printNotice("Can't share the CPU with other check runs, so this one doesn't wait for them: %v", err)
	return nil
}

// sharedCores reads the override: unset means every core.
func sharedCores(override string, cores int) (int, error) {
	override = strings.TrimSpace(override)
	if override == "" {
		return cores, nil
	}
	n, err := strconv.Atoi(override)
	if err != nil || n < 0 {
		return 0, fmt.Errorf("%s=%q isn't a number of cores", cpuBudgetEnv, override)
	}
	return n, nil
}

// sharesCPU says whether a check takes its cores from the machine-wide budget. The
// light ones and the `--fast` set don't: they'd wait minutes for a second of work.
func (r *Runner) sharesCPU(def *checks.CheckDefinition) bool {
	return r.budget != nil && def.CpuWeight > 1 && !def.IsFast
}

// runWithSharedCores runs an admitted check once the shared budget has its cores.
// The wait isn't in the check's duration.
func (r *Runner) runWithSharedCores(state *CheckState) {
	def := state.Definition
	granted := make(chan struct{})
	go r.reportCPUWait(def, granted)
	grant, err := r.budget.Acquire(def.CpuWeight, cpubudget.Holder{Run: filepath.Base(r.ctx.RootDir), Lane: def.CLIName()})
	close(granted)
	if err != nil {
		// Checking matters more than sharing.
		r.printLine(fmt.Sprintf("%sCouldn't share the CPU for %s, so it runs without waiting: %v%s", colorYellow, def.CLIName(), err, colorReset))
	}
	defer grant.Release()

	r.mu.Lock()
	over := r.failFast && r.hasFailed
	r.mu.Unlock()
	state.mu.Lock()
	if over {
		state.Status = StatusBlocked
	} else {
		state.Status = StatusRunning
	}
	state.mu.Unlock()
	if !over {
		r.runCheck(state)
	}
}

// reportCPUWait says what a lane waits for, so a waiting run doesn't look hung.
func (r *Runner) reportCPUWait(def *checks.CheckDefinition, granted <-chan struct{}) {
	started := time.Now()
	timer := time.NewTimer(cpuWaitNoticeAfter)
	defer timer.Stop()
	for {
		select {
		case <-granted:
			return
		case <-timer.C:
			r.printLine(cpuWaitNotice(def, r.budget, os.Getpid(), time.Since(started)))
			timer.Reset(cpuWaitNoticeEvery)
		}
	}
}

// cpuWaitNotice names what a waiting lane needs and who has it.
func cpuWaitNotice(def *checks.CheckDefinition, budget cpuBudget, pid int, waited time.Duration) string {
	var using []string
	for _, h := range budget.Holders() {
		where := h.Run
		if h.Pid == pid {
			where = "this run"
		}
		using = append(using, fmt.Sprintf("%s %d (%s, %s)", h.Lane, h.Cores, where, time.Since(h.Since).Round(time.Second)))
	}
	return fmt.Sprintf("%s⏳ %s has waited %s for %d of this Mac's %d shared cores. In use: %s%s", colorDim, def.CLIName(),
		waited.Round(time.Second), min(def.CpuWeight, budget.Cores()), budget.Cores(), strings.Join(using, ", "), colorReset)
}

// printLine prints one line between the check results.
func (r *Runner) printLine(line string) {
	r.outputMu.Lock()
	defer r.outputMu.Unlock()
	r.clearStatusLineUnsafe()
	fmt.Println(line)
}
