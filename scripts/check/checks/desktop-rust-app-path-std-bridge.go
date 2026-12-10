package checks

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

// appPathStdBridgeAllowlistRelPath is the per-file budget of `std::path` joins in the write engine.
const appPathStdBridgeAllowlistRelPath = "scripts/check/checks/app-path-std-bridge-allowlist.json"

// appPathModuleDir is where the app path is defined and tested; its own code isn't a use.
const appPathModuleDir = "crates/cmdr-fs/src/app_path/"

// appTextToPathPatterns match app TEXT becoming a `std::path` value: a `FileEntry.path` or
// `.name` (or any app path's `.as_str()`) handed to `Path::new`, `PathBuf::from`,
// `OsStr::new`, or `OsString::from`; the text exits that exist, `wire()` and `to_text()`,
// handed to one (with `&`, `&*`, `.into_owned()`, `.as_ref()`, `?`, `.expect(..)`, or
// `.unwrap()` around them); or a listed `.name` handed to `ChildName::new` (a `std::path`-world
// name). App text isn't a native path: the `Path` would carry the escape's own UTF-8 bytes, so
// `std::fs` opens a file literally named with it. The way out is `to_native`.
//
// ❗ A tripwire: no text scan can see app text arrive through a `let`, a closure, `.into()`, an
// `impl AsRef<Path>` parameter, or a `format!` join, so a zero here doesn't prove none is left.
// The sound gate is the type's: no conversion to `std::path`, plus the `clippy.toml` ban on the
// text exits (`app-path-text-exit-ban`). Zero tolerance; `// allowed-native-text:` excuses a
// site whose text is native or no path at all.
var appTextToPathPatterns = gateRegexps(
	regexp.MustCompile(`\b(Path::new|PathBuf::from|OsStr::new|OsString::from)\s*\(\s*&?[\w.\[\]]*\.(path|name)(\.clone\(\)|\.as_str\(\)|\.to_string\(\))?\s*\)`),
	regexp.MustCompile(`\b(Path::new|PathBuf::from|OsStr::new|OsString::from)\s*\([^()]*\.as_str\(\)\s*\)`),
	regexp.MustCompile(`\b(Path::new|PathBuf::from|OsStr::new|OsString::from)\s*\(\s*&?\*?(?:[\w\[\]]+(?:\(\))?\.)*(?:wire|to_text)\(\)(?:\.into_owned\(\)|\.as_ref\(\)|\?|\.expect\([^()]*\)|\.unwrap\(\))*\s*\)`),
	regexp.MustCompile(`\bChildName::new\s*\(\s*&?[\w.\[\]]*\.name\b`),
)

// bareTextToPathPatterns widen the tripwire to a bare path- or name-shaped identifier handed to
// a `std::path` constructor (`PathBuf::from(&path)`, `Path::new(&dest_dir)`, the dominant IPC
// shape) and a whole collection mapped through one (`paths.into_iter().map(PathBuf::from)`). A
// native path keeps its `PathBuf` from where the OS handed it over, so no site needs this
// shape. Zero tolerance.
var bareTextToPathPatterns = gateRegexps(
	regexp.MustCompile(`\b(Path::new|PathBuf::from|OsStr::new|OsString::from)\s*\(\s*&?(path|paths|name|dir|root|\w+_(path|paths|name|dir|root))\s*\)`),
	regexp.MustCompile(`\.map\(\s*(PathBuf::from|Path::new|OsStr::new|OsString::from)\s*\)`),
)

// osTextIntoAppDoorPattern matches review 2's N5, the reverse trap: OS text (`to_str()`,
// `to_string_lossy()`, `.display()`) handed on one line to a door that takes APP spelling, so
// a literal escape code point a native name holds as text turns live. Zero tolerance,
// production and tests alike: the native doors (`from_native_os`, `from_native`) exist.
var osTextIntoAppDoorPattern = gateRegexp(regexp.MustCompile(
	`\b(AppName::from_app_spelling|AppPath::from_normalized(_as)?|AppPathBuf::from_wire|AppPathBuf::parse|RelativeAppPath::new)\s*\(.*\.(to_str|to_string_lossy|display)\(\)`))

type appPathStdBridgeAllowlist struct {
	Comment string `json:"$comment"`
	// StdJoin is the per-file budget of `std::path` joins of a name onto a folder in the write
	// engine's production code (`stdJoinRoots`).
	StdJoin map[string]int `json:"stdJoin"`
}

type appPathScan struct {
	stdJoins    []appPathStdBridgeSite
	joinOrphans []orphanDirective
	// nativeTextOrphans are [nativeTextDirective]s excusing no tripwire site.
	nativeTextOrphans []orphanDirective
	textToPath        []appPathStdBridgeSite
	bareText          []appPathStdBridgeSite
	osTextHops        []appPathStdBridgeSite
}

type appPathStdBridgeSite struct {
	relPath string
	line    int
	text    string
}

// RunAppPathStdBridge is the permanent ban on app text becoming a `std::path` value
// (`crates/cmdr-fs/DETAILS.md` § "App paths"): zero tolerance for app text or bare path text
// handed to a `std::path` constructor and for OS text handed to an app-spelling door, plus a
// shrink-only budget of `std::path` joins in the write engine.
func RunAppPathStdBridge(ctx *CheckContext) (CheckResult, error) {
	roots, err := ScannerRoots(ctx.RootDir, "desktop-rust-app-path-std-bridge")
	if err != nil {
		return CheckResult{}, err
	}
	var scan appPathScan
	scanned := 0
	for _, root := range roots {
		rootScan, rootScanned, scanErr := scanForAppPathStdBridge(ctx.RootDir, root)
		if scanErr != nil {
			return CheckResult{}, fmt.Errorf("failed to scan Rust files: %w", scanErr)
		}
		scan.stdJoins = append(scan.stdJoins, rootScan.stdJoins...)
		scan.joinOrphans = append(scan.joinOrphans, rootScan.joinOrphans...)
		scan.nativeTextOrphans = append(scan.nativeTextOrphans, rootScan.nativeTextOrphans...)
		scan.textToPath = append(scan.textToPath, rootScan.textToPath...)
		scan.bareText = append(scan.bareText, rootScan.bareText...)
		scan.osTextHops = append(scan.osTextHops, rootScan.osTextHops...)
		scanned += rootScanned
	}

	allowlist := loadAppPathStdBridgeAllowlist(ctx.RootDir)
	staleChanges := shrinkwrapCountAllowlist(allowlist.StdJoin, siteCounts(scan.stdJoins), "no std path joins left")
	if len(staleChanges) > 0 && !ctx.CI {
		if err := writeJSONAllowlist(filepath.Join(ctx.RootDir, appPathStdBridgeAllowlistRelPath), allowlist); err != nil {
			return CheckResult{}, err
		}
		reformatWithOxfmt(ctx.RootDir, appPathStdBridgeAllowlistRelPath)
	}
	staleMsg := formatLockPoisonStaleness(staleChanges, ctx.CI)

	if failures := scan.failures(allowlist); len(failures) > 0 {
		return CheckResult{}, fmt.Errorf("%s", strings.Join(appendNonEmpty(failures, staleMsg), "\n"))
	}

	joinTotal := budgetTotal(allowlist.StdJoin)
	okMsg := fmt.Sprintf("%d Rust %s scanned, no app text turned into a std path, %d std path %s in the write engine left",
		scanned, Pluralize(scanned, "file", "files"), joinTotal, Pluralize(joinTotal, "join", "joins"))
	if staleMsg != "" {
		return SuccessWithChanges(okMsg + "; " + staleMsg), nil
	}
	return Success(okMsg), nil
}

// nativeTextDirective opts a line out of the two text bans (app text and bare path text) where the text is native or isn't a path at all (an xattr key, an upstream
// API's `OsStr` node name, a local-only trash record), on the site's line or the line above. A
// native PATH that arrives as text (an env var, a tool's output, the app's own file) goes
// through a named door instead (`cmdr_fs::native_text`), which the scanner doesn't match.
const nativeTextDirective = "// allowed-native-text:"

// textSiteKind is which text tripwire a line trips, if any.
type textSiteKind int

const (
	noTextSite textSiteKind = iota
	appTextSite
	bareTextSite
)

// textSiteOf says which text tripwire the line trips: app text first, then bare text.
func textSiteOf(line string) textSiteKind {
	for _, pattern := range appTextToPathPatterns {
		if pattern.MatchString(line) {
			return appTextSite
		}
	}
	for _, pattern := range bareTextToPathPatterns {
		if pattern.MatchString(line) {
			return bareTextSite
		}
	}
	return noTextSite
}

// classify files one line under the tripwires it trips. `excused` (a [nativeTextDirective] on
// the line or above) takes the line off the two text bans. It returns whether the line trips
// one, so the caller marks the directive used.
func (scan *appPathScan) classify(line string, site appPathStdBridgeSite, excused bool) bool {
	kind := textSiteOf(line)
	switch {
	case excused:
	case kind == appTextSite:
		scan.textToPath = append(scan.textToPath, site)
	case kind == bareTextSite:
		scan.bareText = append(scan.bareText, site)
	}
	if osTextIntoAppDoorPattern.MatchString(line) {
		scan.osTextHops = append(scan.osTextHops, site)
	}
	return kind != noTextSite
}

func budgetTotal(budget map[string]int) int {
	total := 0
	for _, n := range budget {
		total += n
	}
	return total
}

func siteCounts(sites []appPathStdBridgeSite) map[string]int {
	counts := map[string]int{}
	for _, s := range sites {
		counts[s.relPath]++
	}
	return counts
}

// overBudget returns every site in a file holding more sites than its budget allows.
func overBudget(sites []appPathStdBridgeSite, counts, budget map[string]int) []appPathStdBridgeSite {
	var over []appPathStdBridgeSite
	for _, s := range sites {
		if counts[s.relPath] > budget[s.relPath] {
			over = append(over, s)
		}
	}
	return over
}

func formatSites(sites []appPathStdBridgeSite) string {
	sort.Slice(sites, func(i, j int) bool {
		if sites[i].relPath == sites[j].relPath {
			return sites[i].line < sites[j].line
		}
		return sites[i].relPath < sites[j].relPath
	})
	var sb strings.Builder
	for _, s := range sites {
		sb.WriteString(fmt.Sprintf("  %s:%d: %s\n", s.relPath, s.line, s.text))
	}
	return strings.TrimRight(sb.String(), "\n")
}

// shrinkwrapCountAllowlist drops entries whose file has no sites left and ratchets the
// rest down to the current count, reporting each change.
func shrinkwrapCountAllowlist(files map[string]int, counts map[string]int, goneReason string) []string {
	var changes []string
	for _, path := range sortedKeys(files) {
		allowed := files[path]
		current := counts[path]
		switch {
		case current == 0:
			delete(files, path)
			changes = append(changes, fmt.Sprintf("removed %s (%s)", path, goneReason))
		case current < allowed:
			files[path] = current
			changes = append(changes, fmt.Sprintf("ratcheted %s: %d → %d", path, allowed, current))
		}
	}
	return changes
}

// loadAppPathStdBridgeAllowlist reads the budget. A missing or unparsable file yields an
// empty one, so every call gets reported.
func loadAppPathStdBridgeAllowlist(rootDir string) appPathStdBridgeAllowlist {
	var list appPathStdBridgeAllowlist
	if data, err := os.ReadFile(filepath.Join(rootDir, appPathStdBridgeAllowlistRelPath)); err == nil {
		if json.Unmarshal(data, &list) != nil {
			list = appPathStdBridgeAllowlist{}
		}
	}
	if list.StdJoin == nil {
		list.StdJoin = map[string]int{}
	}
	return list
}

// scanForAppPathStdBridge returns, under srcDir and outside the app-path module, every
// app-text-to-std-path site and OS-text hop (tests included) and every std path join in
// production code.
func scanForAppPathStdBridge(rootDir, srcDir string) (appPathScan, int, error) {
	var scan appPathScan
	scanned := 0
	err := corpus.WalkDir(srcDir, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() || !strings.HasSuffix(d.Name(), ".rs") {
			return nil
		}
		scanned++
		relPath, relErr := filepath.Rel(rootDir, path)
		if relErr != nil {
			relPath = path
		}
		relPath = filepath.ToSlash(relPath)
		if strings.HasPrefix(relPath, appPathModuleDir) {
			return nil
		}
		lines, readErr := corpus.Lines(path)
		if readErr != nil {
			return readErr
		}
		testFile := isRustTestFile(relPath) || strings.Contains(relPath, "/testing/") || strings.Contains(relPath, "test_support")
		if !testFile && inStdJoinScope(relPath) {
			joins, orphans := scanStdJoins(relPath, lines)
			scan.stdJoins = append(scan.stdJoins, joins...)
			scan.joinOrphans = append(scan.joinOrphans, orphans...)
		}
		scan.classifyLines(relPath, lines)
		return nil
	})
	return scan, scanned, err
}

// classifyLines files every code line of one file, honoring and tracking its
// [nativeTextDirective]s, and records the file's unused ones.
func (scan *appPathScan) classifyLines(relPath string, lines []string) {
	tracker := newDirectiveTracker(nativeTextDirective, "//")
	for idx, line := range lines {
		tracker.observe(idx+1, line)
		if strings.HasPrefix(strings.TrimLeft(line, " \t"), "//") {
			continue
		}
		prev := ""
		if idx > 0 {
			prev = lines[idx-1]
		}
		excused := strings.Contains(line, nativeTextDirective) || strings.Contains(prev, nativeTextDirective)
		site := appPathStdBridgeSite{relPath: relPath, line: idx + 1, text: strings.TrimSpace(line)}
		if scan.classify(line, site, excused) && excused {
			tracker.markUsed(idx+1, line, prev)
		}
	}
	scan.nativeTextOrphans = append(scan.nativeTextOrphans, tracker.orphans(relPath)...)
}

// failures lists every way the scan breaks its ban, its join budget, or its directive rules.
func (scan *appPathScan) failures(allowlist appPathStdBridgeAllowlist) []string {
	var failures []string
	if over := overBudget(scan.stdJoins, siteCounts(scan.stdJoins), allowlist.StdJoin); len(over) > 0 {
		failures = append(failures, formatStdJoinFailure(over))
	}
	if len(scan.joinOrphans) > 0 {
		failures = append(failures, formatOrphanDirectives(stdJoinDirective, scan.joinOrphans))
	}
	if len(scan.nativeTextOrphans) > 0 {
		failures = append(failures, formatOrphanDirectives(nativeTextDirective, scan.nativeTextOrphans))
	}
	if len(scan.textToPath) > 0 {
		failures = append(failures, fmt.Sprintf(
			"found %d %s turning app text into a std path (a `FileEntry.path` or `.name`, an app path's `wire()` "+
				"or `to_text()`): app text isn't a native path. Build an `AppPath` with `AppPath::from_normalized`, "+
				"a name with `AppName::from_app_spelling`, and cross with `to_native`; if the text is native or no "+
				"path at all, excuse the line with `%s <reason>` (crates/cmdr-fs/DETAILS.md § \"App paths\"):\n%s",
			len(scan.textToPath), Pluralize(len(scan.textToPath), "site", "sites"), nativeTextDirective, formatSites(scan.textToPath)))
	}
	if len(scan.bareText) > 0 {
		failures = append(failures, fmt.Sprintf(
			"found %d %s handing path text to a std path constructor: if it's app text, take it as an "+
				"`AppPathBuf` with `from_wire` at the edge and cross with `to_native`; if it's a native path, keep "+
				"it a `PathBuf` from where the OS handed it over, or excuse the line with `%s <reason>` "+
				"(crates/cmdr-fs/DETAILS.md § \"App paths\"):\n%s",
			len(scan.bareText), Pluralize(len(scan.bareText), "site", "sites"), nativeTextDirective, formatSites(scan.bareText)))
	}
	if len(scan.osTextHops) > 0 {
		failures = append(failures, fmt.Sprintf(
			"%d %s hand OS text (`to_str()`, `to_string_lossy()`, `.display()`) to a door that takes APP spelling: "+
				"a native name holding an escape-range code point as text would cross `to_native` as a different "+
				"file. Cross a native name with `AppNameBuf::from_native_os` and a native path with "+
				"`AppPathBuf::from_native` (crates/cmdr-fs/DETAILS.md § \"App paths\"):\n%s",
			len(scan.osTextHops), Pluralize(len(scan.osTextHops), "site", "sites"), formatSites(scan.osTextHops)))
	}
	return failures
}
