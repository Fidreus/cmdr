package checks

import (
	"fmt"
	"os/exec"
	"sort"
	"strings"
)

// The features a shipped build must never carry. Each opens a test door (fault
// injection, scripted devices, a file-backed secret store, the E2E socket bridge),
// and cargo unifies features per crate: one `features = ["testing"]` on a normal
// dependency anywhere in the tree turns the door on for the release, with every
// test and lint still green, because dev builds have it on anyway.
//
// `index-crate-isolation` runs this: it already reads the cargo graph, in the same lane.

// releasePackages are the packages the release pipeline builds and ships.
var releasePackages = []string{"cmdr", "cmdr-cli", "cmdr-explorer-command"}

// testOnlyFeatures are the test doors of crates outside this workspace (`smb2`, `mtp-rs`),
// refused on any crate. ❌ Not the list for our own crates: see `shippableFeatures`.
var testOnlyFeatures = map[string]bool{
	"fuzzing":        true,
	"testing":        true,
	"virtual-device": true,
}

// shippableFeatures are the only features a crate of this workspace may carry in a release.
// Everything else one declares is for tests, tools, or measuring, so a new feature is refused
// until someone names it here.
var shippableFeatures = map[string]bool{
	"default":  true,
	"mimalloc": true,
}

// releaseFeatureViolations asks cargo's own resolver what a release build of each
// shipped package turns on: default features, every target, no dev-dependencies. The
// release commands pass no `--features`; one that did would need the same here.
func releaseFeatureViolations(rootDir string) ([]string, error) {
	var problems []string
	for _, pkg := range releasePackages {
		cmd := exec.Command("cargo", "tree", "--locked", "-p", pkg, "-e", "no-dev", "--target", "all",
			"--prefix", "none", "--format", "{p}|{f}")
		cmd.Dir = rootDir
		output, err := cmd.Output()
		if err != nil {
			return nil, fmt.Errorf("couldn't read the features `%s` ships with: %w", pkg, err)
		}
		found, err := testOnlyFeaturesIn(string(output), pkg)
		if err != nil {
			return nil, err
		}
		for _, feature := range found {
			problems = append(problems, fmt.Sprintf("a release build of `%s` turns on %s: name it only in `[dev-dependencies]` "+
				"(`cargo tree -p %s -e no-dev,features --target all -i <crate>` shows who asks), or add a feature that's "+
				"meant to ship to `shippableFeatures`", pkg, feature, pkg))
		}
	}
	return problems, nil
}

// testOnlyFeaturesIn reads `cargo tree --prefix none --format "{p}|{f}"` output, a line per
// package with its features after the bar, and answers each one that mustn't ship once, sorted.
// Output without `pkg`'s own line is an error: a format we can't read would pass everything.
func testOnlyFeaturesIn(tree, pkg string) ([]string, error) {
	seen := map[string]bool{}
	sawPackage := false
	for line := range strings.Lines(tree) {
		described, features, hasBar := strings.Cut(strings.TrimSpace(line), "|")
		crate, _, hasVersion := strings.Cut(described, " v")
		if !hasBar || !hasVersion {
			continue
		}
		sawPackage = sawPackage || crate == pkg
		ours := isWorkspaceCrate(described)
		// A package cargo already printed ends in ` (*)`.
		for name := range strings.SplitSeq(strings.TrimSuffix(features, " (*)"), ",") {
			if name != "" && (testOnlyFeatures[name] || (ours && !shippableFeatures[name])) {
				seen[fmt.Sprintf("`%s/%s`", crate, name)] = true
			}
		}
	}
	if !sawPackage {
		return nil, fmt.Errorf("`cargo tree` didn't list `%s` in its own tree, so its features couldn't be read", pkg)
	}
	found := make([]string, 0, len(seen))
	for item := range seen {
		found = append(found, item)
	}
	sort.Strings(found)
	return found, nil
}

// isWorkspaceCrate tells our crates from the rest by how cargo describes them: only a path
// dependency names a folder, and `vendor/` holds other people's.
func isWorkspaceCrate(described string) bool {
	described = strings.ReplaceAll(described, `\`, "/")
	return strings.Contains(described, "/") && !strings.Contains(described, "://") && !strings.Contains(described, "/vendor/")
}
