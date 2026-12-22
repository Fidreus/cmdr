package main

import (
	"fmt"
	"os"
	"path/filepath"
	"time"

	"cmdr/scripts/check/checks"
	"cmdr/scripts/check/targetprune"
)

// pruneTargetIfNeeded prunes `target/` (`targetprune/`) when a lane about to run compiles
// in the shared build dir, and says so in one line when it freed anything. It runs before
// the lanes start, since it needs cargo's build lock and skips a dir a cargo holds. A
// failure only costs the cleanup, so it's reported, never fatal.
func pruneTargetIfNeeded(rootDir string, toRun []checks.CheckDefinition) {
	compiles := false
	for _, c := range toRun {
		if c.Exclusive == checks.ResourceCargoBuildDir {
			compiles = true
			break
		}
	}
	if !compiles {
		return
	}

	targetDir := os.Getenv("CARGO_TARGET_DIR")
	if targetDir == "" {
		targetDir = filepath.Join(rootDir, "target")
	}
	if _, err := os.Stat(targetDir); err != nil {
		return
	}
	res := targetprune.Run(targetDir, time.Now(), false)
	for _, problem := range res.Problems {
		printNotice("Couldn't prune all of target/: %s", problem)
	}
	if !res.Empty() {
		fmt.Printf("%s🧹 Pruned target/: %s%s\n", colorDim, res, colorReset)
	}
}
