package main

import (
	"fmt"

	"cmdr/scripts/check/checks"
)

// promote copies a worktree's cached passes into the main clone's cache. Checks
// don't run in the main clone, so nothing else ever refreshes it.
//
// ❗ What makes it safe is the fingerprint, not whether the branch landed: a pass
// goes over only when its key equals the one the main clone's tree has right now,
// so it's a pass on exactly those inputs. That holds for a cherry-picked batch land,
// where the branch is no ancestor of `main`, and for an unlanded branch torn down
// with `--force`, which hands over only what it shares with `main`. A pass under a
// narrowed Rust test scope carries the scope in its key, and one keyed on the branch
// base carries that commit, so neither matches unless it answers the same question.
func promote(worktreeRoot, mainRoot string, dryRun bool) (string, error) {
	return promoteChecks(worktreeRoot, mainRoot, checks.AllChecks, dryRun)
}

func promoteChecks(worktreeRoot, mainRoot string, defs []checks.CheckDefinition, dryRun bool) (string, error) {
	from := checks.LoadCheckCache(worktreeRoot)
	if len(from.Entries) == 0 {
		return "", nil
	}
	data, err := checks.CollectRepoFingerprintData(mainRoot)
	if err != nil {
		return "", err
	}
	// Loaded after the slow part, right before the save, so a concurrent teardown's
	// handoff has the smallest window to be overwritten in.
	to := checks.LoadCheckCache(mainRoot)
	promoted := 0
	for i := range defs {
		pass, ok := from.Entries[defs[i].ID]
		if !ok || pass.Fingerprint != data.FullFingerprintFor(&defs[i]) {
			continue
		}
		if have, ok := to.Entries[defs[i].ID]; ok && have.Fingerprint == pass.Fingerprint && !pass.PassedAt.After(have.PassedAt) {
			continue
		}
		to.Entries[defs[i].ID] = pass
		promoted++
	}
	if promoted == 0 {
		return "", nil
	}
	what := fmt.Sprintf("%d cached check %s", promoted, checks.Pluralize(promoted, "pass", "passes"))
	if dryRun {
		return fmt.Sprintf("would hand %s back to the main clone", what), nil
	}
	if err := to.Save(mainRoot); err != nil {
		return "", fmt.Errorf("couldn't write the main clone's check cache: %w", err)
	}
	return fmt.Sprintf("handed %s back to the main clone", what), nil
}
