package main

import (
	"fmt"
	"strings"
)

// printLandingNotice says, after the summary, what a green run left for before
// the land: findings that only warn locally and go red in CI
// (`CheckResult.BlocksLanding`). The warning itself scrolls away above a "checks
// OK" line, and lands went red on it.
func printLandingNotice(states []*CheckState) {
	if notice := formatLandingNotice(states); notice != "" {
		fmt.Println(notice)
	}
}

func formatLandingNotice(states []*CheckState) string {
	var lines []string
	for _, st := range states {
		if st.Result.BlocksLanding != "" {
			lines = append(lines, fmt.Sprintf("  - %s: %s", st.Definition.CLIName(), st.Result.BlocksLanding))
		}
	}
	if len(lines) == 0 {
		return ""
	}
	return fmt.Sprintf("%s🚧 Fine to keep working, but not ready to land: CI fails on this.%s\n%s", colorYellow, colorReset, strings.Join(lines, "\n"))
}
