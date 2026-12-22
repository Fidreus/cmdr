// Command target-prune prunes a cargo `target/` (`scripts/check/targetprune/`) outside a
// check run. The `pre-create` worktree hook runs it on the main clone, where the check
// runner refuses to run, so its `target/` would otherwise only grow, and every new worktree
// without a seed clones it.
//
//	go run ./target-prune <target-dir> [--dry-run]
//
// It always exits 0 on a prune that found trouble: a cleanup never fails its caller.
package main

import (
	"fmt"
	"os"
	"time"

	"cmdr/scripts/check/targetprune"
)

func main() {
	dryRun := len(os.Args) == 3 && os.Args[2] == "--dry-run"
	if len(os.Args) != 2 && !dryRun {
		fmt.Fprintln(os.Stderr, "usage: target-prune <target-dir> [--dry-run]")
		os.Exit(2)
	}
	if info, err := os.Stat(os.Args[1]); err != nil || !info.IsDir() {
		return // nothing built there yet
	}
	res := targetprune.Run(os.Args[1], time.Now(), dryRun)
	verb := "pruned"
	if dryRun {
		verb = "would prune"
	}
	if !res.Empty() || dryRun {
		fmt.Printf("target/: %s %s\n", verb, res)
	}
	for _, dir := range res.Busy {
		fmt.Printf("target/: left %s alone, a cargo is building in it\n", dir)
	}
	for _, problem := range res.Problems {
		fmt.Printf("target/: %s\n", problem)
	}
}
