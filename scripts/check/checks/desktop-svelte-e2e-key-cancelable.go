package checks

import (
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

// keyCancelableCtor finds a synthetic key event an E2E file builds, usually inside a string the
// webview evaluates, which is why a text scan and not an ESLint rule guards it.
var keyCancelableCtor = regexp.MustCompile(`new\s+KeyboardEvent\s*\(`)

// keyCancelableMarkers make an init cancelable: the field itself, or the shared helper that sets it.
var keyCancelableMarkers = []string{"cancelable", "keyEventInit("}

// keyCancelableLookback is how far above a constructor a named init (`o`, `${init}`) is looked for.
const keyCancelableLookback = 30

// keyCancelableIdentifier is an init passed by name: `o`, or a template's `${init}`.
var keyCancelableIdentifier = regexp.MustCompile(`^\$?\{?\s*([A-Za-z_$][A-Za-z0-9_$]*)\s*\}?$`)

type keyCancelableSite struct {
	relPath string
	line    int
	text    string
}

// RunKeyCancelable fails when an E2E file under `apps/desktop/test/` builds a `KeyboardEvent`
// that isn't `cancelable`. A real key is, so the app's handlers can claim one with
// `preventDefault()` and later ones stand off it (`defaultPrevented`). A non-cancelable one lets
// two handlers act on the same key: #1426, where one `Alt+R` switched the search dialog's mode and
// then pressed the access key underlined R, which switched it back.
// `apps/desktop/test/e2e-playwright/DETAILS.md` § "Keyboard: no press in this suite is a real one".
func RunKeyCancelable(ctx *CheckContext) (CheckResult, error) {
	testDir := filepath.Join(ctx.RootDir, "apps", "desktop", "test")
	violations, scanned, err := scanForKeyCancelable(ctx.RootDir, testDir)
	if err != nil {
		return CheckResult{}, fmt.Errorf("failed to scan test files: %w", err)
	}
	if len(violations) > 0 {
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
		return CheckResult{}, fmt.Errorf(
			"found %d synthetic `KeyboardEvent` %s that %s not `cancelable`, so a handler's `preventDefault()` "+
				"is invisible to the next one and two of them can act on one key. Build the init with "+
				"`keyEventInit({...})` (`helpers/core.ts`), or add `cancelable: true` to it:\n%s",
			len(violations), Pluralize(len(violations), "site", "sites"), Pluralize(len(violations), "is", "are"),
			strings.TrimRight(sb.String(), "\n"),
		)
	}
	return Success(fmt.Sprintf(
		"%d test %s scanned, every synthetic key event cancelable",
		scanned, Pluralize(scanned, "file", "files"),
	)), nil
}

func scanForKeyCancelable(rootDir, testDir string) ([]keyCancelableSite, int, error) {
	var violations []keyCancelableSite
	scanned := 0
	err := corpus.WalkDir(testDir, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			if d.Name() == "node_modules" || d.Name() == "test-results" || d.Name() == "playwright-report" {
				return filepath.SkipDir
			}
			return nil
		}
		// E2E sources only: a Vitest `*.test.ts` builds its events for jsdom, not for the app.
		if !strings.HasSuffix(d.Name(), ".ts") || strings.HasSuffix(d.Name(), ".test.ts") {
			return nil
		}
		scanned++
		relPath, relErr := filepath.Rel(rootDir, path)
		if relErr != nil {
			relPath = path
		}
		content, readErr := corpus.ReadFile(path)
		if readErr != nil {
			return readErr
		}
		violations = append(violations, keyCancelableViolations(relPath, content)...)
		return nil
	})
	return violations, scanned, err
}

// keyCancelableViolations returns every constructor in `content` whose init isn't cancelable.
func keyCancelableViolations(relPath, content string) []keyCancelableSite {
	lines := strings.Split(content, "\n")
	var out []keyCancelableSite
	for _, loc := range keyCancelableCtor.FindAllStringIndex(content, -1) {
		lineIdx := strings.Count(content[:loc[0]], "\n")
		if isKeyCancelableComment(lines[lineIdx]) {
			continue
		}
		args := keyCancelableArgs(content[loc[1]:])
		if keyCancelableInitOK(args, lines, lineIdx) {
			continue
		}
		out = append(out, keyCancelableSite{relPath: relPath, line: lineIdx + 1, text: strings.TrimSpace(lines[lineIdx])})
	}
	return out
}

func isKeyCancelableComment(line string) bool {
	trimmed := strings.TrimLeft(line, " \t")
	return strings.HasPrefix(trimmed, "//") || strings.HasPrefix(trimmed, "*") || strings.HasPrefix(trimmed, "/*")
}

// keyCancelableArgs is the constructor's argument text: everything up to the `)` that closes it.
func keyCancelableArgs(rest string) string {
	depth := 1
	for i, r := range rest {
		switch r {
		case '(':
			depth++
		case ')':
			depth--
			if depth == 0 {
				return rest[:i]
			}
		}
	}
	return rest
}

// keyCancelableInitOK reports whether the init carries a marker, itself or, when it's passed by
// name, where that name was last assigned above the constructor.
func keyCancelableInitOK(args string, lines []string, lineIdx int) bool {
	if hasKeyCancelableMarker(args) {
		return true
	}
	comma := strings.Index(args, ",")
	if comma < 0 {
		return false
	}
	m := keyCancelableIdentifier.FindStringSubmatch(strings.TrimSpace(args[comma+1:]))
	if m == nil {
		return false
	}
	assigned := regexp.MustCompile(`\b` + regexp.QuoteMeta(m[1]) + `\s*=[^=]`)
	for i := lineIdx - 1; i >= 0 && i >= lineIdx-keyCancelableLookback; i-- {
		if assigned.MatchString(lines[i]) {
			return hasKeyCancelableMarker(lines[i])
		}
	}
	return false
}

func hasKeyCancelableMarker(text string) bool {
	for _, marker := range keyCancelableMarkers {
		if strings.Contains(text, marker) {
			return true
		}
	}
	return false
}
