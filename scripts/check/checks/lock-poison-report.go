package checks

import (
	"fmt"
	"sort"
	"strings"
)

// What a `lock-poison` run prints: one section per lane, plus the allowlist changes.

// appendNonEmpty appends the non-empty extras to parts, so the report builders
// can hand over optional sections without each one re-checking for "".
func appendNonEmpty(parts []string, extras ...string) []string {
	for _, e := range extras {
		if e != "" {
			parts = append(parts, e)
		}
	}
	return parts
}

func formatLockPoisonViolations(violations []lockPoisonSite) string {
	sort.Slice(violations, func(i, j int) bool {
		if violations[i].relPath == violations[j].relPath {
			return violations[i].line < violations[j].line
		}
		return violations[i].relPath < violations[j].relPath
	})
	var sb strings.Builder
	for _, v := range violations {
		sb.WriteString(fmt.Sprintf("  %s:%d: %s\n", v.relPath, v.line, v.text))
	}
	return fmt.Sprintf(
		"found %d std-lock %s acquired without recorded poison-handling intent "+
			"(use `lock_ignore_poison()` / `read_ignore_poison()` / `write_ignore_poison()` to recover, "+
			"or `.expect(\"<lock> poisoned: <why>\")` to abort deliberately; "+
			"add `%s <reason>` on the line above or as a trailing comment to opt a site out):\n%s",
		len(violations), Pluralize(len(violations), "site", "sites"), AllowLockPoisonComment,
		strings.TrimRight(sb.String(), "\n"),
	)
}

// formatLockSwallows lists the over-budget files, each followed by every
// discarding site it holds: the budget is per file, so which of its sites to fix
// is the reader's pick.
func formatLockSwallows(sites []lockSwallowSite, allowlist lockPoisonAllowlist) string {
	byFile := map[string][]lockSwallowSite{}
	for _, s := range sites {
		byFile[s.relPath] = append(byFile[s.relPath], s)
	}
	var sb strings.Builder
	for _, relPath := range sortedKeys(byFile) {
		fileSites := byFile[relPath]
		sort.Slice(fileSites, func(i, j int) bool { return fileSites[i].line < fileSites[j].line })
		sb.WriteString(fmt.Sprintf("  - %s: %d %s (allowlist: %d)\n",
			relPath, len(fileSites), Pluralize(len(fileSites), "site", "sites"), allowlist.Files[relPath]))
		for _, s := range fileSites {
			sb.WriteString(fmt.Sprintf("      %s:%d [%s] %s\n", relPath, s.line, s.shape, s.text))
		}
	}
	return fmt.Sprintf(
		"%d %s over budget for silently discarded poisoned-lock results "+
			"(on poison the block is skipped and the caller sees empty or default data; recover with "+
			"`lock_ignore_poison()`, hand the failure to the caller, or abort with `.expect(\"<lock> poisoned: <why>\")`; "+
			"`%s <reason>` opts one site out):\n%s",
		len(byFile), Pluralize(len(byFile), "file", "files"), AllowLockPoisonComment,
		strings.TrimRight(sb.String(), "\n"),
	)
}

func formatLockPoisonStaleness(changes []string, ci bool) string {
	if len(changes) == 0 {
		return ""
	}
	verb := "Shrink-wrapped allowlist"
	if ci {
		verb = "Stale allowlist entries (a local run shrink-wraps them)"
	}
	return fmt.Sprintf("%s:\n  - %s", verb, strings.Join(changes, "\n  - "))
}
