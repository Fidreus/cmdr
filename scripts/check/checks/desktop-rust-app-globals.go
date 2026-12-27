package checks

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// The global-state ratchet of the app crate (#2561). A function that reaches for shared state on
// its own hides that from its signature, and its tests share state they never asked for. So per
// top-level module this counts the globals that change or are set at launch, and the calls to the
// five functions that hand out the big shared objects, and neither number may grow. The pattern to
// use instead is in `apps/desktop/src-tauri/CLAUDE.md` § "Shared state".

const appGlobalsAllowlistRelPath = "scripts/check/checks/app-globals-allowlist.json"

// appGlobalCounts is one module's tally, and its allowlist entry.
type appGlobalCounts struct {
	Globals int `json:"globals,omitempty"`
	Calls   int `json:"calls,omitempty"`
}

// appGlobalsAllowlist is the on-disk shape. Exempt names the globals that belong to the whole
// process, each with the reason; they're in no module's count.
type appGlobalsAllowlist struct {
	Comment string                     `json:"$comment,omitempty"`
	Modules map[string]appGlobalCounts `json:"modules"`
	Exempt  map[string]string          `json:"exempt"`
}

// RunAppGlobals fails when a module of the app crate holds more globals, or more calls to the
// getters, than its entry. A green local run lowers the entries to what's there.
func RunAppGlobals(ctx *CheckContext) (CheckResult, error) {
	roots, err := ScannerRoots(ctx.RootDir, "desktop-rust-app-globals")
	if err != nil {
		return CheckResult{}, err
	}
	if len(roots) != 1 {
		return CheckResult{}, fmt.Errorf("expected the app's source tree alone, got %v", roots)
	}
	globals, calls, files, err := scanAppGlobals(ctx.RootDir, roots[0])
	if err != nil {
		return CheckResult{}, err
	}
	allowlist, err := loadAppGlobalsAllowlist(ctx.RootDir)
	if err != nil {
		return CheckResult{}, err
	}

	globals, usedExempt := withoutExempt(globals, allowlist.Exempt)
	counts := map[string]appGlobalCounts{}
	for _, s := range globals {
		c := counts[s.module]
		c.Globals++
		counts[s.module] = c
	}
	for _, s := range calls {
		c := counts[s.module]
		c.Calls++
		counts[s.module] = c
	}

	if over := formatAppGlobalsOver(globals, calls, counts, allowlist, usedExempt); over != "" {
		// The list stays as it is: after a module's rename, the entry to edit is one of the gone ones.
		return CheckResult{}, fmt.Errorf("%s", over)
	}

	changes := shrinkAppGlobalsAllowlist(&allowlist, counts, usedExempt)
	if len(changes) > 0 && !ctx.CI {
		if err := writeJSONAllowlist(filepath.Join(ctx.RootDir, appGlobalsAllowlistRelPath), allowlist); err != nil {
			return CheckResult{}, err
		}
		reformatWithOxfmt(ctx.RootDir, appGlobalsAllowlistRelPath)
	}
	okMsg := fmt.Sprintf("%s %s scanned, no new global state (%d %s and %d %s to the shared getters in %d %s, %d exempt)",
		FormatThousands(files), Pluralize(files, "file", "files"),
		len(globals), Pluralize(len(globals), "global", "globals"),
		len(calls), Pluralize(len(calls), "call", "calls"),
		len(counts), Pluralize(len(counts), "module", "modules"), len(usedExempt))
	switch {
	case len(changes) == 0:
		return Success(okMsg), nil
	case ctx.CI:
		return Success(fmt.Sprintf("%s; %d stale %s in %s (a local run lowers them):\n  - %s", okMsg,
			len(changes), Pluralize(len(changes), "entry", "entries"), appGlobalsAllowlistRelPath, strings.Join(changes, "\n  - "))), nil
	}
	return SuccessWithChanges(fmt.Sprintf("%s\nLowered %s (commit it):\n  - %s",
		okMsg, appGlobalsAllowlistRelPath, strings.Join(changes, "\n  - "))), nil
}

// loadAppGlobalsAllowlist reads the counts. A missing or broken file is an error: read as empty, it
// would report every global as new. So is an exempt entry that doesn't say why.
func loadAppGlobalsAllowlist(rootDir string) (appGlobalsAllowlist, error) {
	var list appGlobalsAllowlist
	data, err := os.ReadFile(filepath.Join(rootDir, appGlobalsAllowlistRelPath))
	if err != nil {
		return list, err
	}
	if err := json.Unmarshal(data, &list); err != nil {
		return list, fmt.Errorf("%s: %w", appGlobalsAllowlistRelPath, err)
	}
	for _, key := range sortedKeys(list.Exempt) {
		if strings.TrimSpace(list.Exempt[key]) == "" {
			return list, fmt.Errorf("%s: the exempt global %s has no reason", appGlobalsAllowlistRelPath, key)
		}
	}
	return list, nil
}

// withoutExempt takes out the globals the list exempts, and returns the entries that still name
// one. An entry covers one global per file (a platform seam has one file per OS), so a second one
// of the same name in the same file counts.
func withoutExempt(globals []appGlobalSite, exempt map[string]string) ([]appGlobalSite, map[string]bool) {
	used := map[string]bool{}
	seen := map[string]bool{}
	var counted []appGlobalSite
	for _, s := range globals {
		inFile := s.relPath + "#" + s.key
		if _, ok := exempt[s.key]; ok && !seen[inFile] {
			used[s.key], seen[inFile] = true, true
			continue
		}
		counted = append(counted, s)
	}
	return counted, used
}

// shrinkAppGlobalsAllowlist lowers every entry to what's there and drops what's gone.
func shrinkAppGlobalsAllowlist(list *appGlobalsAllowlist, counts map[string]appGlobalCounts, usedExempt map[string]bool) []string {
	var changes []string
	for _, module := range sortedKeys(list.Modules) {
		was, now := list.Modules[module], counts[module]
		switch {
		case now == appGlobalCounts{}:
			delete(list.Modules, module)
			changes = append(changes, fmt.Sprintf("removed `%s` (nothing left to count)", module))
		case now != was:
			list.Modules[module] = now
			changes = append(changes, fmt.Sprintf("lowered `%s`: globals %d → %d, calls %d → %d",
				module, was.Globals, now.Globals, was.Calls, now.Calls))
		}
	}
	for _, key := range sortedKeys(list.Exempt) {
		if !usedExempt[key] {
			delete(list.Exempt, key)
			changes = append(changes, fmt.Sprintf("removed the exempt `%s` (no such global)", key))
		}
	}
	return changes
}

// formatAppGlobalsOver renders every module over its entry, with all its sites of that kind, since
// a count can't tell the new one from the old. It returns "" when none is over.
func formatAppGlobalsOver(globals, calls []appGlobalSite, counts map[string]appGlobalCounts, list appGlobalsAllowlist, usedExempt map[string]bool) string {
	var sb strings.Builder
	section := func(module, what string, now, limit int, sites []appGlobalSite) {
		fmt.Fprintf(&sb, "\n  %s%s%s: %d %s, %d accepted", ansiYellow, module, ansiReset, now, what, limit)
		for _, s := range sites {
			if s.module == module {
				fmt.Fprintf(&sb, "\n    %s:%d  %s  %s", s.relPath, s.line, s.key, s.what)
			}
		}
	}
	for _, module := range sortedKeys(counts) {
		now, limit := counts[module], list.Modules[module]
		if now.Globals > limit.Globals {
			section(module, Pluralize(now.Globals, "global", "globals"), now.Globals, limit.Globals, globals)
		}
		if now.Calls > limit.Calls {
			section(module, Pluralize(now.Calls, "call", "calls")+" to the shared getters", now.Calls, limit.Calls, calls)
		}
	}
	if sb.Len() == 0 {
		return ""
	}
	return "New global state in the app crate:" + sb.String() + `
Hand it in instead: a function takes what it uses as an argument, state lives in a struct with one owner,
and only ` + "`commands/` and `host_wiring/`" + ` fetch the shared objects (apps/desktop/src-tauri/CLAUDE.md § "Shared state").
A global that belongs to the whole process (a system callback, logging, the crash reporter, an id counter) takes
an entry with its reason under "exempt" in ` + appGlobalsAllowlistRelPath + `. That, or a higher number, needs David's OK.` +
		formatMovedAppGlobals(counts, list, usedExempt)
}

// formatMovedAppGlobals says what to do when code moved: the count follows it by hand.
func formatMovedAppGlobals(counts map[string]appGlobalCounts, list appGlobalsAllowlist, usedExempt map[string]bool) string {
	var gone, goneExempt []string
	var total, limit appGlobalCounts
	for _, c := range counts {
		total.Globals, total.Calls = total.Globals+c.Globals, total.Calls+c.Calls
	}
	for _, module := range sortedKeys(list.Modules) {
		c := list.Modules[module]
		limit.Globals, limit.Calls = limit.Globals+c.Globals, limit.Calls+c.Calls
		if _, ok := counts[module]; !ok {
			gone = append(gone, "`"+module+"`")
		}
	}
	for _, key := range sortedKeys(list.Exempt) {
		if !usedExempt[key] {
			goneExempt = append(goneExempt, "`"+key+"`")
		}
	}
	msg := ""
	if len(gone) > 0 {
		msg = fmt.Sprintf("\nNothing is left to count in %s. If you renamed or moved it, move its entry to the new name too.", strings.Join(gone, ", "))
	}
	if len(goneExempt) > 0 {
		msg += fmt.Sprintf("\nNo global is at the exempt %s. If you renamed or moved it, rename its entry too.", strings.Join(goneExempt, ", "))
	}
	if total.Globals <= limit.Globals+len(goneExempt) && total.Calls <= limit.Calls {
		msg += "\nThe totals didn't grow, so if this code only moved between modules, moving its numbers along needs no OK."
	}
	return msg
}
