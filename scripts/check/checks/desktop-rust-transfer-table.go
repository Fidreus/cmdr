package checks

import (
	"fmt"
	"regexp"
	"strconv"
)

// The transfer table: copy, move, and compress between every pair of drive types, plus trash and
// delete on each, over the real drive code
// (`crates/cmdr-operations/tests/backend_suites/transfer_table/`).
//
// Two sizes. A landing runs `every_landing`, in the lanes it already has: the cells with only this
// computer and a virtual phone in `desktop-rust-tests`, the ones with a server in
// `desktop-rust-integration-tests` (`fixtureIntegrationFilter` takes them in by the atom below). That
// second lane also takes the paused, canceled, rolled back, and undone copies and moves of three pairs.
// This check runs the whole table, on CI's full runs (the nightly and the release gate) and by name.

// transferTableAtom is the `test()` argument that selects the whole table, by its module path.
const transferTableAtom = "transfer_table::"

// transferTableSliceAtom selects the cells every landing runs.
const transferTableSliceAtom = transferTableAtom + "every_landing::"

// transferTableStopsAtom selects the runs a landing owes where something happens on the way or after:
// a copy and a move, paused, canceled, rolled back, and undone, between the local disk and each phone
// and one server. Every other pair waits for the nightly.
const transferTableStopsAtom = "/^" + transferTableAtom + "(paused|canceled|rolled_back|undone)::(copies|moves)::from::" +
	"(local::to::(mtp|adb|smb)|(mtp|adb|smb)::to::local)$/"

// transferTablePackage is the crate the table lives in.
const transferTablePackage = "cmdr-operations"

// RunRustTransferTable runs the whole transfer table.
func RunRustTransferTable(ctx *CheckContext) (CheckResult, error) {
	if err := awaitFixtureStacks(); err != nil {
		return CheckResult{}, err
	}

	lane, output, _, err := runNextestLane(ctx.RootDir, nextestRunOptions{RunIgnoredToo: true},
		"test("+transferTableAtom+")")
	if lane == nil {
		return rustLaneNotRun(err)
	}
	defer lane.remove()
	ctx.RecordTests(ParseNextestResults(output)...)
	if err != nil {
		return resolveRustFailure("the transfer table has red cells",
			lane.contentionRunner(), LoadPerCore, trimRustTestProgress(output))
	}

	count := -1
	message := "Every cell of the transfer table passed"
	if m := regexp.MustCompile(`(\d+) tests? run`).FindStringSubmatch(output); len(m) > 1 {
		count, _ = strconv.Atoi(m[1])
		message = fmt.Sprintf("%d %s of the transfer table passed", count, Pluralize(count, "cell", "cells"))
	}
	// Zero is a failure: a moved module would select nothing, and nextest calls that a clean run.
	if count == 0 && lane.scope.includes(transferTablePackage) {
		return CheckResult{}, fmt.Errorf("the filter test(%s) selected no cell; the module moved or was renamed", transferTableAtom)
	}

	result := Success(message + lane.scope.note())
	result.Total = count
	return result, nil
}
