package main

import (
	"fmt"
	"os"
	"os/exec"
	"slices"
	"strings"

	"cmdr/scripts/check/checks"
)

// A plain `pnpm check` on a branch runs the lanes the branch can affect: a lane
// whose inputs hold none of the paths changed since the merge base with
// `origin/main` can only repeat `main`'s green, which CI already established. The
// failure to rule out is a green run that skipped something the branch could
// break, so every doubt (no `origin/main`, git misbehaving) runs everything.
// DETAILS.md § "Branch scoping".

// fixtureBackendCrates are the crates the fixture lane's Docker stacks serve. A
// branch whose Rust test scope reaches one gets a nudge toward `--with-fixtures`.
var fixtureBackendCrates = []string{"cmdr-smb", "cmdr-sftp", "cmdr-webdav", "cmdr-s3", "cmdr-nfs"}

// isMilestoneRun reports whether this is the plain `pnpm check` (with or without
// `--all` / `--include-slow`): nothing selected, no lane of its own, not CI. It's
// the run that takes the `JoinsMilestoneRuns` lanes. (`--only-slow` sets
// `includeSlow` too, and is out by its own flag.)
func isMilestoneRun(flags *cliFlags) bool {
	return !flags.hasSelector() && !flags.fast && !flags.preRelease && !flags.onlySlow && !flags.ciMode
}

// wantsBranchScope reports whether the run narrows to the branch: the plain run and
// `--include-slow`, which adds the slow lanes to it. A selector, `--only-slow`, and
// `--all` get exactly what they asked for.
func wantsBranchScope(flags *cliFlags) bool {
	return isMilestoneRun(flags) && !flags.all
}

// addMilestoneLanes appends the lanes that join milestone runs although a lane
// filter (slow, CI-only) took them out.
func addMilestoneLanes(defs []checks.CheckDefinition) []checks.CheckDefinition {
	present := map[string]bool{}
	for _, def := range defs {
		present[def.ID] = true
	}
	out := slices.Clone(defs)
	for _, def := range checks.AllChecks {
		if def.JoinsMilestoneRuns && !present[def.ID] {
			out = append(out, def)
		}
	}
	return out
}

// branchTouch says whether the branch's changed paths reach a check's inputs.
type branchTouch func(def *checks.CheckDefinition) bool

// branchChange is what a run scopes itself to.
type branchChange struct {
	base    string
	paths   []string
	touches branchTouch
}

// readBranchChange works out what the branch changed. A nil change means the run
// can't be scoped, and `why` says so for the reader.
func readBranchChange(rootDir string) (change *branchChange, why string) {
	if onMainBranch(rootDir) {
		return nil, "this is main"
	}
	base, paths, err := checks.BranchChangedPaths(rootDir)
	if err != nil {
		return nil, fmt.Sprintf("couldn't read what this branch changed: %v", err)
	}
	if len(paths) == 0 {
		return nil, "nothing differs from main here, so there's no change to scope to"
	}
	data, err := checks.CollectRepoFingerprintData(rootDir)
	if err != nil {
		return nil, fmt.Sprintf("couldn't read the lanes' inputs: %v", err)
	}
	return &branchChange{
		base:    base,
		paths:   paths,
		touches: func(def *checks.CheckDefinition) bool { return data.Touches(def, paths) },
	}, ""
}

// onMainBranch reports whether `main` is checked out: its unpushed commits have
// no CI run vouching for the lanes a scoped run would drop.
func onMainBranch(rootDir string) bool {
	cmd := exec.Command("git", "symbolic-ref", "--quiet", "--short", "HEAD")
	cmd.Dir = rootDir
	out, err := cmd.Output()
	return err == nil && strings.TrimSpace(string(out)) == "main"
}

// scopeToBranch narrows a plain run to what the branch can affect: the lanes, and
// the crates whose tests the Rust lanes run.
func scopeToBranch(rootDir string, flags *cliFlags, defs []checks.CheckDefinition) []checks.CheckDefinition {
	if !wantsBranchScope(flags) {
		return defs
	}
	change, why := readBranchChange(rootDir)
	if change == nil {
		fmt.Printf("Running every lane: %s\n", why)
		return defs
	}
	// `--include-slow` asks for the lanes that start Docker stacks (both E2E suites do).
	defs, fixtures := splitFixtureLanes(defs, flags.withFixtures || flags.includeSlow)
	defs, offBranch := splitOffBranchLanes(defs, change)
	kept, dropped := dropUntouched(defs, change.touches)
	if len(dropped) > 0 {
		fmt.Printf("Scoped to this branch (%d changed %s): skipping %d %s it can't affect (--all runs them)\n",
			len(change.paths), checks.Pluralize(len(change.paths), "path", "paths"),
			len(dropped), checks.Pluralize(len(dropped), "lane", "lanes"))
		if !flags.quiet {
			fmt.Printf("  %s\n", strings.Join(dropped, ", "))
		}
	}
	if len(offBranch) > 0 {
		fmt.Println(offBranchNotice(offBranch))
	}
	scope := scopeRustTests(rootDir, change, slices.Concat(kept, fixtures))
	if slices.ContainsFunc(fixtures, func(d checks.CheckDefinition) bool { return change.touches(&d) }) {
		fmt.Println(fixtureNotice(fixtureCratesReached(scope)))
	}
	return kept
}

// splitFixtureLanes takes the lanes that start Docker stacks out of a scoped run
// unless `--with-fixtures` asked for them: the stacks are machine-wide leases
// other worktrees share, and any Rust edit is in their inputs.
func splitFixtureLanes(defs []checks.CheckDefinition, withFixtures bool) (rest, fixtures []checks.CheckDefinition) {
	if withFixtures {
		return defs, nil
	}
	for _, def := range defs {
		if len(def.NeedsContainers) > 0 {
			fixtures = append(fixtures, def)
		} else {
			rest = append(rest, def)
		}
	}
	return rest, fixtures
}

// splitOffBranchLanes takes the `OffBranchRuns` lanes out of a scoped run, unless the
// branch changed what one is about (`BranchSubject`). `left` holds those whose inputs
// the branch does touch, for the run to name.
func splitOffBranchLanes(defs []checks.CheckDefinition, change *branchChange) (rest, left []checks.CheckDefinition) {
	for _, def := range defs {
		switch {
		case def.OffBranchRuns == "" || def.ChangesSubject(change.paths):
			rest = append(rest, def)
		case change.touches(&def):
			left = append(left, def)
		}
	}
	return rest, left
}

// offBranchNotice names the lanes a scoped run left out although the branch touches
// their inputs, and where each runs, so its green doesn't read as covering them.
func offBranchNotice(left []checks.CheckDefinition) string {
	lanes := make([]string, len(left))
	for i, def := range left {
		lanes[i] = fmt.Sprintf("%s (%s)", def.CLIName(), def.OffBranchRuns)
	}
	return "Left out, name one to run it now: " + strings.Join(lanes, ", ")
}

// dropUntouched removes the lanes the branch can't affect. The `--fast` lanes
// always stay, and so does everything a kept lane depends on: a scoped-out
// producer may never have run in this worktree, so its consumer would read
// output that isn't there.
func dropUntouched(defs []checks.CheckDefinition, touches branchTouch) (kept []checks.CheckDefinition, dropped []string) {
	byID := make(map[string]*checks.CheckDefinition, len(defs))
	for i := range defs {
		byID[defs[i].ID] = &defs[i]
	}
	keep := map[string]bool{}
	var keepWithDeps func(def *checks.CheckDefinition)
	keepWithDeps = func(def *checks.CheckDefinition) {
		if keep[def.ID] {
			return
		}
		keep[def.ID] = true
		for _, dep := range def.DependsOn {
			if producer := byID[dep]; producer != nil {
				keepWithDeps(producer)
			}
		}
	}
	for i := range defs {
		if defs[i].IsFast || touches(&defs[i]) {
			keepWithDeps(&defs[i])
		}
	}
	for _, def := range defs {
		if keep[def.ID] {
			kept = append(kept, def)
		} else {
			dropped = append(dropped, def.ID)
		}
	}
	return kept, dropped
}

// scopeRustTests narrows the Rust test lanes and rustdoc to the crates the branch can
// affect, through the variable CI uses. A value the caller already set wins, and an error
// leaves every test running. It returns the branch's scope.
func scopeRustTests(rootDir string, change *branchChange, lanes []checks.CheckDefinition) checks.RustTestScope {
	if !slices.ContainsFunc(lanes, func(d checks.CheckDefinition) bool { return d.TakesRustTestScope && change.touches(&d) }) {
		return checks.RustTestScope{}
	}
	scope, _, err := checks.ComputeRustTestScope(rootDir, change.base, nil)
	if err != nil {
		fmt.Fprintf(os.Stderr, "couldn't scope the Rust tests, so they all run: %v\n", err)
		return checks.RustTestScope{}
	}
	if os.Getenv(checks.RustTestScopeEnv) == "" {
		_ = os.Setenv(checks.RustTestScopeEnv, scope.String())
	}
	return scope
}

// fixtureCratesReached names the fixture backends a narrowed scope runs. An
// unnarrowed one ("all") names none: it comes from a safety valve (a lockfile, the
// runner's own source), which says nothing about the backends.
func fixtureCratesReached(scope checks.RustTestScope) []string {
	if !scope.Narrowed {
		return nil
	}
	var out []string
	for _, c := range fixtureBackendCrates {
		if slices.Contains(scope.Packages, c) {
			out = append(out, c)
		}
	}
	return out
}

// fixtureNotice says that the Docker fixture lane applies to the branch and was
// left out, louder when the branch reaches a backend it serves.
func fixtureNotice(reached []string) string {
	if len(reached) == 0 {
		return "Left out: the Docker fixture tests, which CI runs (--with-fixtures adds them)"
	}
	return fmt.Sprintf("This branch reaches %s, which the Docker fixture tests cover. Add them: pnpm check --with-fixtures", strings.Join(reached, ", "))
}
