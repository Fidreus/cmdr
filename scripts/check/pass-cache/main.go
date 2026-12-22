// Command pass-cache is the thin CLI seam the `pre-remove` worktree hook
// (`scripts/worktree-hooks/`) calls to hand a worktree's cached check passes back to
// the main clone, whose cache every new worktree starts from. The logic is
// `handoff.go`.
//
// Verb:
//
//	promote <worktree> <main-clone> [--dry-run]   copy the passes that hold for the main clone's tree
//
// Prints at most one line. Exit 0 covers "nothing to do"; exit 1 means it broke.
package main

import (
	"errors"
	"fmt"
	"os"
	"slices"
)

func main() {
	args := os.Args[1:]
	dryRun := slices.Contains(args, "--dry-run")
	args = slices.DeleteFunc(args, func(a string) bool { return a == "--dry-run" })
	msg, err := "", errors.New("usage: pass-cache promote <worktree> <main-clone> [--dry-run]")
	if len(args) == 3 && args[0] == "promote" {
		msg, err = promote(args[1], args[2], dryRun)
	}
	if err != nil {
		fmt.Fprintf(os.Stderr, "pass-cache: %v\n", err)
		os.Exit(1)
	}
	if msg != "" {
		fmt.Println(msg)
	}
}
