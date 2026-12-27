package checks

import (
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strings"
)

// bareIDPattern matches an operation, listing, or volume id declared as bare text: a field, a
// parameter, or a `let` named `op_id`, `operation_id`, `listing_id`, `volume_id`, or `vid` (with
// any prefix, such as `inverse_op_id`, and in the plural), whose type is `String` or `str` behind
// any mix of references, slices, `Option`, `Vec`, sets, `Arc`, and `impl Into` / `impl AsRef`.
// `&(impl Borrow<str> + ?Sized)` doesn't match: it takes the typed id, for reading only.
var bareIDPattern = regexp.MustCompile(
	`\b(?:\w*_)?(?:op_id|operation_id|listing_id|volume_id|vid)s?\s*:\s*` +
		`(?:&\s*(?:'\w+\s+)?|mut\s+|\[\s*|(?:Option|Vec|HashSet|BTreeSet|Arc|Box|Rc|Cow)\s*<\s*(?:'\w+\s*,\s*)?|impl\s+(?:Into|AsRef)\s*<\s*)*` +
		`(?:str|String)\b`)

// wireItemAttribute matches an attribute that makes an item part of the wire, where an id is
// text: a serde or specta derive (an IPC struct, an event, a tool's request), or an IPC command.
var wireItemAttribute = regexp.MustCompile(
	`#\[(?:derive\([^)]*\b(?:Serialize|Deserialize|Type)\b[^)]*\)|tauri::command\b[^\]]*)\]`)

// testingFeatureGate matches the gate on a crate's test kit (`cmdr-fs`'s scripted hosts): test
// code, which other crates' tests link.
var testingFeatureGate = regexp.MustCompile(`#\[cfg\(any\(test,[^\]]*\]`)

// RunBareOperationID keeps operation, listing, and volume ids typed: in production Rust, one is an
// `OperationId`, a `ListingId`, or a `VolumeId`, and bare text only on the wire ([bareIDSites]).
func RunBareOperationID(ctx *CheckContext) (CheckResult, error) {
	roots, err := ScannerRoots(ctx.RootDir, "desktop-rust-bare-operation-id")
	if err != nil {
		return CheckResult{}, err
	}
	var sites []appPathStdBridgeSite
	scanned := 0
	for _, root := range roots {
		rootSites, rootScanned, scanErr := scanForBareIDs(ctx.RootDir, root)
		if scanErr != nil {
			return CheckResult{}, fmt.Errorf("failed to scan Rust files: %w", scanErr)
		}
		sites = append(sites, rootSites...)
		scanned += rootScanned
	}

	if len(sites) > 0 {
		return CheckResult{}, fmt.Errorf(
			"found %d bare %s: take an `OperationId`, a `ListingId`, or a `VolumeId`, and wrap text with `from_wire` where it arrives "+
				"(an IPC argument, an event's field, a store row), so an id can't be swapped with a path or another id:\n%s",
			len(sites), Pluralize(len(sites), "id", "ids"), formatSites(sites))
	}
	return Success(fmt.Sprintf("%d Rust %s scanned, no bare ids", scanned, Pluralize(scanned, "file", "files"))), nil
}

// bareIDSites returns the ids one file declares as bare text, outside test code and outside the
// wire: an item with a serde or specta derive, and an IPC command's signature (its body holds
// typed ids like any other code).
func bareIDSites(relPath, source string) []appPathStdBridgeSite {
	masked := maskRustNonCode(source)
	matches := bareIDPattern.FindAllStringIndex(masked, -1)
	if len(matches) == 0 {
		return nil
	}
	exempt := findRustTestRegions(masked)
	for _, gate := range testingFeatureGate.FindAllStringIndex(masked, -1) {
		// `any(test, target_os = "macos")` compiles into the app: only the feature's name makes a gate a
		// test kit's, and the mask blanked it, so it's read off the source.
		if !strings.Contains(source[gate[0]:gate[1]], `feature = "testing"`) {
			continue
		}
		exempt = append(exempt, [2]int{gate[0], endOfRustItem(masked, gate[1])})
	}
	for _, attr := range wireItemAttribute.FindAllStringIndex(masked, -1) {
		end := endOfRustItem(masked, attr[1])
		if strings.HasPrefix(masked[attr[0]:], "#[tauri::command") {
			if body := strings.IndexByte(masked[attr[1]:end], '{'); body >= 0 {
				end = attr[1] + body
			}
		}
		exempt = append(exempt, [2]int{attr[0], end})
	}
	lines := strings.Split(source, "\n")
	lineStarts := lineStartOffsets(source)
	var sites []appPathStdBridgeSite
	for _, m := range matches {
		// `operation_id: String::new()` builds a value; it declares nothing.
		if inRegions(exempt, m[0]) || strings.HasPrefix(masked[m[1]:], "::") {
			continue
		}
		line := lineForOffset(lineStarts, m[0])
		sites = append(sites, appPathStdBridgeSite{relPath: relPath, line: line, text: strings.TrimSpace(lines[line-1])})
	}
	return sites
}

// scanForBareIDs returns the bare ids of every production Rust file under srcDir.
func scanForBareIDs(rootDir, srcDir string) ([]appPathStdBridgeSite, int, error) {
	var sites []appPathStdBridgeSite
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
		if isRustTestFile(relPath) || strings.Contains(relPath, "/testing/") || strings.Contains(relPath, "test_support") {
			return nil
		}
		source, readErr := corpus.ReadFile(path)
		if readErr != nil {
			return readErr
		}
		sites = append(sites, bareIDSites(relPath, source)...)
		return nil
	})
	return sites, scanned, err
}
