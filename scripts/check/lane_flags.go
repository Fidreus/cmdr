package main

import (
	"errors"

	"cmdr/scripts/check/checks"
)

// validateLaneFlags rejects lane flags that contradict each other: `--fast` and
// `--pre-release` each name a lane of their own, and neither combines with the
// slow lanes or with the other.
func validateLaneFlags(fast, slow, preRelease bool) error {
	if fast && slow {
		return errors.New("--fast is mutually exclusive with --include-slow / --only-slow")
	}
	if preRelease && (fast || slow) {
		return errors.New("--pre-release is a lane of its own: it doesn't combine with --fast / --include-slow / --only-slow")
	}
	return nil
}

// validateScopeFlags rejects `--all` beside a lane that isn't the whole suite, and
// `--with-fixtures` anywhere but the plain branch-scoped run, the only one that
// leaves the fixture lane out.
func validateScopeFlags(flags *cliFlags) error {
	if flags.all && (flags.fast || flags.preRelease || flags.onlySlow) {
		return errors.New("--all is the whole suite: it doesn't combine with --fast / --pre-release / --only-slow")
	}
	if flags.withFixtures && (!wantsBranchScope(flags) || flags.includeSlow) {
		return errors.New("--with-fixtures goes with a plain `pnpm check`; --all and --include-slow already take the fixture lane, and it can be named: pnpm check rust-integration-tests")
	}
	return nil
}

// filterOnlySlow keeps only the slow checks when --only-slow is set, else
// returns the input unchanged.
func filterOnlySlow(checksToRun []checks.CheckDefinition, onlySlow bool) []checks.CheckDefinition {
	if !onlySlow {
		return checksToRun
	}
	var slow []checks.CheckDefinition
	for _, c := range checksToRun {
		if c.IsSlow {
			slow = append(slow, c)
		}
	}
	return slow
}
