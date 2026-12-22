package checks

import (
	"os/exec"
	"slices"
	"strings"
	"testing"
)

// The app depends on `mid` and `gated`, `mid` on `base`; `side` stands beside the app.
// `gated` and `side` have features, `mid` and `base` don't.
const rustdocMetadata = `{
  "workspace_root": "/repo",
  "packages": [
    {"name": "cmdr", "manifest_path": "/repo/app/Cargo.toml", "features": {"e2e": []},
     "dependencies": [{"name": "mid", "path": "/repo/crates/mid", "kind": null},
                      {"name": "gated", "path": "/repo/crates/gated", "kind": null},
                      {"name": "gated", "path": "/repo/crates/gated", "kind": "dev"},
                      {"name": "devonly", "path": "/repo/crates/devonly", "kind": "dev"}]},
    {"name": "mid", "manifest_path": "/repo/crates/mid/Cargo.toml", "features": {},
     "dependencies": [{"name": "base", "path": "/repo/crates/base", "kind": null}]},
    {"name": "base", "manifest_path": "/repo/crates/base/Cargo.toml", "features": {}, "dependencies": []},
    {"name": "gated", "manifest_path": "/repo/crates/gated/Cargo.toml",
     "features": {"testing": [], "default": []}, "dependencies": []},
    {"name": "devonly", "manifest_path": "/repo/crates/devonly/Cargo.toml", "features": {"x": []}, "dependencies": []},
    {"name": "side", "manifest_path": "/repo/crates/side/Cargo.toml", "features": {"y": []}, "dependencies": []}
  ]
}`

func rustdocGraph(t *testing.T, metadata string) rustCrateGraph {
	t.Helper()
	graph, err := parseRustCrateGraph([]byte(metadata))
	if err != nil {
		t.Fatalf("parseRustCrateGraph: %v", err)
	}
	return graph
}

func rustdocMembers(names ...string) []WorkspaceMember {
	var out []WorkspaceMember
	for _, n := range names {
		out = append(out, WorkspaceMember{Name: n, Kind: KindApp})
	}
	return out
}

func scopeOf(names ...string) RustTestScope {
	return RustTestScope{Narrowed: true, Packages: names}
}

// packagesIn lists what `-p` selects.
func packagesIn(args []string) []string {
	var out []string
	for i, a := range args {
		if a == "-p" {
			out = append(out, args[i+1])
		}
	}
	return out
}

func TestScopedRustdocDocumentsTheScopeAndKeepsTheRestsFeatures(t *testing.T) {
	members := rustdocMembers("base", "cmdr", "devonly", "gated", "mid", "side")
	args, documented, ok := scopedRustdocArgs(members, "macos", scopeOf("cmdr", "mid"), rustdocGraph(t, rustdocMetadata))
	if !ok || documented != 2 || !slices.Equal(packagesIn(args), []string{"cmdr", "mid"}) {
		t.Fatalf("got %v (%d documented, ok=%v), want cmdr and mid", args, documented, ok)
	}
	// `gated` isn't documented, but `cmdr`'s docs can link to its `testing` items, which the full
	// run's `--all-features` turns on. A dev-only dependency isn't built for docs at all.
	if got := valueAfter(args, "--features"); got != "gated/default,gated/testing" {
		t.Errorf("--features %q, want the undocumented dependency's own features", got)
	}
	if !slices.Contains(args, "--all-features") {
		t.Error("the documented crates still need all of their own features")
	}
}

// Wherever a narrowed build can't ask the full run's question, the full run answers it.
func TestScopedRustdocFallsBackToEveryCrate(t *testing.T) {
	members := rustdocMembers("base", "cmdr", "gated", "mid", "side")
	// The feature-bearing crate is two hops away, so `--features gated/…` has no selected
	// crate that could take it.
	indirect := strings.Replace(rustdocMetadata, `"features": {}, "dependencies": []}`, `"features": {"z": []}, "dependencies": []}`, 1)
	renamed := strings.Replace(rustdocMetadata, `{"name": "gated", "path": "/repo/crates/gated", "kind": null}`,
		`{"name": "gated", "rename": "g", "path": "/repo/crates/gated", "kind": null}`, 1)
	for name, c := range map[string]struct {
		scope    RustTestScope
		metadata string
	}{
		"every crate":                       {RustTestScope{}, rustdocMetadata},
		"without the app":                   {scopeOf("side"), rustdocMetadata},
		"features on an indirect crate":     {scopeOf("cmdr"), indirect},
		"features behind a renamed crate":   {scopeOf("cmdr"), renamed},
		"a crate cargo's metadata lacks":    {scopeOf("cmdr", "ghost"), rustdocMetadata},
		"the app doesn't build on this OS ": {scopeOf("cmdr"), rustdocMetadata},
	} {
		t.Run(name, func(t *testing.T) {
			targetOS, ms := "macos", slices.Clone(members)
			if strings.HasPrefix(name, "the app doesn't") {
				targetOS = "windows"
				ms[1].Platforms = []string{"macos"}
			}
			if name == "a crate cargo's metadata lacks" {
				ms = append(ms, rustdocMembers("ghost")...)
			}
			if args, _, ok := scopedRustdocArgs(ms, targetOS, c.scope, rustdocGraph(t, c.metadata)); ok {
				t.Errorf("narrowed to %v, want every crate", args)
			}
		})
	}
}

// CI and a run nobody scoped cover every crate, whatever the environment says.
func TestRustdocScopeIsLocalOnly(t *testing.T) {
	root := t.TempDir()
	writeFiles(t, root, map[string]string{
		"Cargo.toml":     "[workspace]\nmembers = [\"app\"]\n",
		"app/Cargo.toml": "[package]\nname = \"cmdr\"\nversion = \"0.0.0\"\n",
	})
	t.Setenv(RustTestScopeEnv, "cmdr")
	if scope, err := rustdocScope(&CheckContext{RootDir: root, CI: true}); err != nil || scope.Narrowed {
		t.Errorf("CI narrowed to %v (%v)", scope, err)
	}
	if scope, err := rustdocScope(&CheckContext{RootDir: root}); err != nil || !scope.Narrowed {
		t.Errorf("a scoped local run got %v (%v), want it narrowed", scope, err)
	}
	t.Setenv(RustTestScopeEnv, "")
	if scope, err := rustdocScope(&CheckContext{RootDir: root}); err != nil || scope.Narrowed {
		t.Errorf("an unscoped local run narrowed to %v (%v)", scope, err)
	}
}

// Every scope a change to one crate can produce either documents that crate and all its
// dependents, or everything. The app's own edit, the most common one, must really narrow.
func TestScopedRustdocOnTheRealWorkspace(t *testing.T) {
	if _, err := exec.LookPath("cargo"); err != nil {
		t.Skip("no cargo on PATH")
	}
	root := repoRootForTest(t)
	members, err := WorkspaceMembers(root)
	if err != nil {
		t.Fatal(err)
	}
	graph, err := loadRustCrateGraph(root)
	if err != nil {
		t.Fatal(err)
	}
	for _, m := range members {
		scope := RustTestScope{Narrowed: true, Packages: graph.closeOverDependents(map[string]bool{m.Name: true})}
		args, _, ok := scopedRustdocArgs(members, "macos", scope, graph)
		if ok && !slices.Equal(packagesIn(args), scope.Packages) {
			t.Errorf("a %s edit documents %v, want %v", m.Name, packagesIn(args), scope.Packages)
		}
		if !ok && slices.Contains(scope.Packages, appPackage) {
			t.Errorf("a %s edit reaches the app but documents every crate", m.Name)
		}
	}
}
