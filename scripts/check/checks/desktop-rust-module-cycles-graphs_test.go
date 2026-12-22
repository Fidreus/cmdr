package checks

import (
	"errors"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// graphTree is a four-crate workspace: `app` → `mid` → `base`, and `other` alone.
func graphTree() (moduleGraphTree, map[string]string) {
	files := map[string]string{
		"Cargo.toml":              `rc-zip = { path = "vendor/rc-zip" }`,
		"Cargo.lock":              "lock",
		"vendor/rc-zip/src/x.rs":  "x",
		"crates/app/Cargo.toml":   `mid = { path = "../mid" }`,
		"crates/app/src/lib.rs":   "mod a;",
		"crates/mid/Cargo.toml":   `base = { path = "../base" }`,
		"crates/mid/src/lib.rs":   "mod b;",
		"crates/base/Cargo.toml":  "",
		"crates/base/src/lib.rs":  "mod c;",
		"crates/other/Cargo.toml": "",
		"crates/other/src/lib.rs": "mod d;",
	}
	return moduleGraphTree{
		crates: rustCrateGraph{
			dirs:       map[string]string{"app": "crates/app", "mid": "crates/mid", "base": "crates/base", "other": "crates/other"},
			dependents: map[string][]string{"base": {"mid"}, "mid": {"app"}},
		},
		read: func(p string) (string, error) { return files[p], nil },
	}, files
}

func graphKeys(t *testing.T, tree moduleGraphTree, files map[string]string) map[string]string {
	t.Helper()
	tree.hashes = maps.Clone(files) // the content stands in for its own hash
	keys, err := tree.keys([]string{"app", "mid", "base", "other"})
	if err != nil {
		t.Fatal(err)
	}
	return keys
}

// Every way a crate's graph can move has to move its key, and nothing else may.
func TestModuleGraphKeysFollowWhatAGraphDependsOn(t *testing.T) {
	cases := []struct {
		name, path, content string
		moved               string
	}{
		{"its own source and its dependents'", "crates/mid/src/lib.rs", "mod b2;", "app mid"},
		{"a leaf dependency reaches every dependent", "crates/base/src/lib.rs", "mod c2;", "app mid base"},
		{"a crate nothing depends on moves alone", "crates/other/src/lib.rs", "mod d2;", "other"},
		{"a new file in a crate", "crates/other/src/new.rs", "", "other"},
		{"any member's manifest, since features unify", "crates/other/Cargo.toml", "[features]", "app mid base other"},
		{"the lockfile", "Cargo.lock", "lock2", "app mid base other"},
		{"a vendored patch", "vendor/rc-zip/src/x.rs", "y", "app mid base other"},
		{"a file no member owns", "apps/desktop/src/ids.ts", "ids", "app mid base other"},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			tree, files := graphTree()
			before := graphKeys(t, tree, files)
			files[c.path] = c.content
			after := graphKeys(t, tree, files)
			var moved []string
			for _, pkg := range []string{"app", "mid", "base", "other"} {
				if before[pkg] != after[pkg] {
					moved = append(moved, pkg)
				}
			}
			if got := strings.Join(moved, " "); got != c.moved {
				t.Errorf("moved keys = %q, want %q", got, c.moved)
			}
		})
	}

	t.Run("the environment", func(t *testing.T) {
		tree, files := graphTree()
		before := graphKeys(t, tree, files)
		tree.environment = []string{"env RUSTFLAGS=--cfg x"}
		if after := graphKeys(t, tree, files); after["base"] == before["base"] {
			t.Error("a changed environment kept the key")
		}
	})
}

// A crate whose sources can read past its own dir is keyed on the whole tree, and so is
// everything depending on it.
func TestModuleGraphKeysWidenWhenSourcesReachOutside(t *testing.T) {
	cases := []struct {
		name, path, content string
		widens              bool
	}{
		{"a path attribute that climbs out", "crates/mid/src/x.rs", `#[path = "../../other/src/lib.rs"] mod o;`, true},
		{"a cfg_attr path that climbs out", "crates/mid/src/x.rs", `#[cfg_attr(unix, path = "../../other/src/lib.rs")] mod o;`, true},
		{"a path attribute that stays in", "crates/mid/src/a/mod.rs", `#[path = "../a_test.rs"] mod o;`, false},
		{"an include of a source", "crates/mid/src/x.rs", `include!("../../other/src/lib.rs");`, true},
		{"an include of build script output", "crates/mid/src/x.rs", `include!(concat!(env!("OUT_DIR"), "/x.rs"));`, false},
		{"include_str adds no module", "crates/mid/src/x.rs", `include_str!("../../other/x.txt");`, false},
		{"a build script building its own paths", "crates/mid/build.rs", `env::var("CARGO_MANIFEST_DIR")`, true},
		{"a build script that only sets cfgs", "crates/mid/build.rs", `println!("cargo::rustc-cfg=x")`, false},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			tree, files := graphTree()
			files[c.path] = c.content
			before := graphKeys(t, tree, files)
			files["crates/other/src/lib.rs"] = "mod moved;"
			after := graphKeys(t, tree, files)
			for _, pkg := range []string{"mid", "app"} {
				if (before[pkg] != after[pkg]) != c.widens {
					t.Errorf("%s keyed on an unrelated crate = %v, want %v", pkg, before[pkg] != after[pkg], c.widens)
				}
			}
			if before["base"] != after["base"] {
				t.Error("base doesn't depend on mid, so it must keep its key")
			}
		})
	}
}

func TestModuleGraphKeysRefuseAPathNoKeyCovers(t *testing.T) {
	for _, manifest := range []string{`smb2 = { path = "../smb2" }`, `x = { path = "/abs/x" }`, `x = { path = "tools/x" }`} {
		tree, files := graphTree()
		files["Cargo.toml"] = manifest
		tree.hashes = files
		if _, err := tree.keys([]string{"app"}); err == nil {
			t.Errorf("%s was keyed; its sources are in no key", manifest)
		}
	}
}

// fakeGraphs is a collector over a fake tool: `graphs.keys` answers `keys`, and each
// measurement counts itself.
func fakeGraphs(t *testing.T, keys map[string]string) (*moduleGraphs, *atomic.Int64) {
	t.Helper()
	var measured atomic.Int64
	return &moduleGraphs{
		dir:     t.TempDir(),
		keys:    func() (map[string]string, error) { return maps.Clone(keys), nil },
		prepare: func() error { return nil },
		measure: func(pkg string) (string, error) {
			measured.Add(1)
			return dotFixture([]string{pkg, pkg + "::m"}, nil), nil
		},
	}, &measured
}

func TestCollectMeasuresOnlyWhatMoved(t *testing.T) {
	keys := map[string]string{"a": "1", "b": "1", "c": "1"}
	graphs, measured := fakeGraphs(t, keys)
	packages := []string{"a", "b", "c"}

	first, n, err := graphs.collect(packages)
	if err != nil || n != 3 || measured.Load() != 3 {
		t.Fatalf("cold run: measured %d (%d calls), err %v; want all 3", n, measured.Load(), err)
	}
	prepared := false
	graphs.prepare = func() error { prepared = true; return nil }
	second, n, err := graphs.collect(packages)
	if err != nil || n != 0 || prepared {
		t.Fatalf("unchanged run: measured %d, prepared %v, err %v; want neither", n, prepared, err)
	}
	if !maps.Equal(first, second) {
		t.Error("the cached graphs differ from the measured ones")
	}
	keys["b"] = "2"
	if third, n, err := graphs.collect(packages); err != nil || n != 1 || len(third) != 3 {
		t.Errorf("one crate moved: measured %d, %d graphs, err %v; want 1 and all 3", n, len(third), err)
	}
}

// Fail closed: whatever goes wrong with the cache, every crate is measured or the run fails.
func TestCollectFailsClosed(t *testing.T) {
	t.Run("a tree that can't be keyed is measured in full and stored nowhere", func(t *testing.T) {
		graphs, _ := fakeGraphs(t, nil)
		graphs.keys = func() (map[string]string, error) { return nil, errors.New("no git") }
		for range 2 {
			if dots, n, err := graphs.collect([]string{"a", "b"}); err != nil || n != 2 || len(dots) != 2 {
				t.Errorf("measured %d, %d graphs, err %v; want 2 and 2", n, len(dots), err)
			}
		}
	})
	t.Run("one failed crate fails the run", func(t *testing.T) {
		graphs, _ := fakeGraphs(t, map[string]string{"a": "1", "b": "1"})
		measure := graphs.measure
		graphs.measure = func(pkg string) (string, error) {
			if pkg == "b" {
				return "", errors.New("boom")
			}
			return measure(pkg)
		}
		if dots, _, err := graphs.collect([]string{"a", "b"}); err == nil || dots != nil {
			t.Errorf("collect = %v, %v; a missing crate must never reach the allowlist", dots, err)
		}
	})
	t.Run("failed prerequisites fail the run before anything is measured", func(t *testing.T) {
		graphs, measured := fakeGraphs(t, map[string]string{"a": "1"})
		graphs.prepare = func() error { return errors.New("build.rs panicked") }
		if _, _, err := graphs.collect([]string{"a"}); err == nil || measured.Load() != 0 {
			t.Errorf("err %v after %d measurements; want an error and none", err, measured.Load())
		}
	})
	t.Run("a tree edited mid-run stores nothing under the old key", func(t *testing.T) {
		keys := map[string]string{"a": "1"}
		graphs, _ := fakeGraphs(t, keys)
		measure := graphs.measure
		graphs.measure = func(pkg string) (string, error) { keys["a"] = "2"; return measure(pkg) }
		if _, _, err := graphs.collect([]string{"a"}); err != nil {
			t.Fatal(err)
		}
		if _, hit := loadCachedModuleGraph(graphs.dir, "a", "1"); hit {
			t.Error("the graph of the edited tree was stored under the old content's key")
		}
	})
}

func TestCachedModuleGraphRejectsAnythingButItsOwnFile(t *testing.T) {
	dir := t.TempDir()
	dot := dotFixture([]string{"a", "a::m"}, nil)
	if err := storeModuleGraph(dir, "a", "k", dot); err != nil {
		t.Fatal(err)
	}
	if got, hit := loadCachedModuleGraph(dir, "a", "k"); !hit || got != dot {
		t.Fatal("a stored graph must load back unchanged")
	}

	stored, err := os.ReadFile(moduleGraphFile(dir, "a", "k"))
	if err != nil {
		t.Fatal(err)
	}
	write := func(pkg, key, content string) {
		if err := os.WriteFile(moduleGraphFile(dir, pkg, key), []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("a", "short", strings.Replace(string(stored[:len(stored)-8]), " k ", " short ", 1))
	write("a", "renamed", string(stored))
	write("b", "k", string(stored))
	write("a", "empty", moduleGraphHeader("a", "empty", "digraph {}")+"digraph {}")
	for _, c := range [][2]string{{"a", "short"}, {"a", "renamed"}, {"b", "k"}, {"a", "empty"}, {"a", "missing"}} {
		if _, hit := loadCachedModuleGraph(dir, c[0], c[1]); hit {
			t.Errorf("%s-%s was a hit; want a miss", c[0], c[1])
		}
	}
}

func TestPruneModuleGraphsKeepsWhatWasUsed(t *testing.T) {
	dir := t.TempDir()
	dot := dotFixture([]string{"a"}, nil)
	old := time.Now().Add(-2 * moduleGraphCacheTTL)
	for _, key := range []string{"used", "unused"} {
		if err := storeModuleGraph(dir, "a", key, dot); err != nil {
			t.Fatal(err)
		}
		if err := os.Chtimes(moduleGraphFile(dir, "a", key), old, old); err != nil {
			t.Fatal(err)
		}
	}
	if _, hit := loadCachedModuleGraph(dir, "a", "used"); !hit {
		t.Fatal("want a hit")
	}
	pruneModuleGraphs(dir, time.Now())
	left, _ := filepath.Glob(filepath.Join(dir, "*"))
	if len(left) != 1 || !strings.Contains(left[0], "a-used") {
		t.Errorf("left %v, want only the used graph", left)
	}
}

// The real tree has to be keyable, or the cache is silently off, and a crate must not be
// keyed on the app that depends on it.
func TestModuleGraphKeysOnTheRealTree(t *testing.T) {
	if !CommandExists("cargo") {
		t.Skip("needs cargo for the workspace graph")
	}
	root := repoRootForTest(t)
	packages, err := moduleCyclesPackages(root)
	if err != nil {
		t.Fatal(err)
	}
	tree, err := loadModuleGraphTree(root)
	if err != nil {
		t.Fatal(err)
	}
	before, err := tree.keys(packages)
	if err != nil {
		t.Fatal(err)
	}
	tree.hashes["apps/desktop/src-tauri/src/lib.rs"] = "edited"
	after, err := tree.keys(packages)
	if err != nil {
		t.Fatal(err)
	}
	for _, pkg := range packages {
		if (before[pkg] != after[pkg]) != (pkg == "cmdr") {
			t.Errorf("an app edit moved %s's key: %v", pkg, before[pkg] != after[pkg])
		}
	}
}

func TestMembersWithoutBuildScriptRun(t *testing.T) {
	members := map[string]string{"cmdr": "/repo/apps/desktop/src-tauri", "cmdr-fs": "/repo/crates/cmdr-fs"}
	app := `{"reason":"build-script-executed","package_id":"path+file:///repo/apps/desktop/src-tauri#cmdr@0.1.0"}`
	lib := `{"reason":"build-script-executed","package_id":"path+file:///repo/crates/cmdr-fs#0.1.0"}`
	thirdParty := `{"reason":"build-script-executed","package_id":"registry+https://github.com/rust-lang/crates.io-index#libc@0.2.0"}`
	artifact := `{"reason":"compiler-artifact","package_id":"path+file:///repo/crates/cmdr-fs#0.1.0"}`

	if got := membersWithoutBuildScriptRun([]byte(app+"\n"+lib+"\n"+thirdParty), members); len(got) != 0 {
		t.Errorf("both ran, got %v", got)
	}
	// Compiling a member's build script isn't running it.
	if got := membersWithoutBuildScriptRun([]byte(app+"\n"+artifact), members); !slices.Equal(got, []string{"cmdr-fs"}) {
		t.Errorf("want cmdr-fs, got %v", got)
	}
	if got := membersWithoutBuildScriptRun(nil, members); len(got) != 2 {
		t.Errorf("no messages means nothing ran, got %v", got)
	}
}
