// Command target-seed is the CLI the `target-seed` worktree hook (`scripts/worktree-hooks/`)
// calls. The logic is `targetseed/`. Every verb gets the worktree and the main clone first:
//
//	take      <worktree> <main-clone>             move a landed worktree's target/ into the store; prints where
//	give-back <worktree> <main-clone> <taken>     undo a take: the teardown was refused
//	keep      <worktree> <main-clone> <taken>     make the seed from it (slow; run it detached)
//	clone     <worktree> <main-clone> <staging>   give a new worktree a copy of the seed
//	trim      <worktree> <main-clone>             drop the seed when the disk is nearly full
//
// Exit 0: done (for `take` and `clone`, only when there is a result). Exit 3: declined, with
// the reason on stderr, so the caller does what it did before seeds. Exit 1: it broke.
package main

import (
	"errors"
	"fmt"
	"os"

	"cmdr/scripts/check/targetseed"
)

const usage = "usage: target-seed --app <package> take|give-back|keep|clone|trim <worktree> <main-clone> [<path>]"

func main() {
	out, err := run(os.Args[1:])
	if err != nil {
		fmt.Fprintf(os.Stderr, "target seed: %v\n", err)
		if _, ok := errors.AsType[targetseed.Declined](err); ok {
			os.Exit(3)
		}
		os.Exit(1)
	}
	if out != "" {
		fmt.Println(out)
	}
}

func run(args []string) (string, error) {
	if len(args) < 5 || args[0] != "--app" {
		return "", errors.New(usage)
	}
	verb, worktree, rest := args[2], args[3], args[5:]
	s, err := targetseed.New(args[4], args[1])
	if err != nil {
		return "", err
	}
	switch {
	case verb == "take" && len(rest) == 0:
		return s.Take(worktree)
	case verb == "trim" && len(rest) == 0:
		return s.DropIfTight()
	case verb == "give-back" && len(rest) == 1:
		return "", s.GiveBack(rest[0], worktree)
	case verb == "keep" && len(rest) == 1:
		return s.Keep(rest[0])
	case verb == "clone" && len(rest) == 1:
		return s.Clone(worktree, rest[0])
	}
	return "", errors.New(usage)
}
