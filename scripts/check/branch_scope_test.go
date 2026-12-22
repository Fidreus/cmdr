package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"cmdr/scripts/check/checks"
)

func ids(defs []checks.CheckDefinition) []string {
	out := make([]string, len(defs))
	for i, d := range defs {
		out[i] = d.ID
	}
	return out
}

func repoGit(t *testing.T, dir string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", append([]string{"-c", "user.name=Test", "-c", "user.email=t@e.com"}, args...)...)
	cmd.Dir = dir
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
}

// branchRepo is a repo with the given files on `main`, `origin/main` at that
// commit, and an untouched branch checked out.
func branchRepo(t *testing.T, files map[string]string) string {
	t.Helper()
	dir := planGitRepo(t, files)
	repoGit(t, dir, "branch", "-M", "main")
	repoGit(t, dir, "update-ref", "refs/remotes/origin/main", "HEAD")
	repoGit(t, dir, "switch", "-qc", "work")
	return dir
}

// changeFile writes a file, its directories included, and commits it.
func changeFile(t *testing.T, dir, rel, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(filepath.Join(dir, rel)), 0o755); err != nil {
		t.Fatal(err)
	}
	writeFile(t, dir, rel, content)
	repoGit(t, dir, "add", "-A")
	repoGit(t, dir, "commit", "-qm", "change "+rel)
}

// runLanes is what a run with these arguments would run in dir, before the cache.
// The Rust test scope it sets is undone after the test.
func runLanes(t *testing.T, dir string, args ...string) []string {
	t.Helper()
	t.Setenv(checks.RustTestScopeEnv, "")
	flags, err := parseFlags(args)
	if err != nil {
		t.Fatalf("parseFlags(%v): %v", args, err)
	}
	selected, err := selectChecks(flags)
	if err != nil {
		t.Fatal(err)
	}
	return ids(scopeToBranch(dir, flags, applyLaneFilters(selected, flags)))
}

func expectLanes(t *testing.T, got []string, want, unwanted []string) {
	t.Helper()
	for _, id := range want {
		if !slices.Contains(got, id) {
			t.Errorf("%s didn't run", id)
		}
	}
	for _, id := range unwanted {
		if slices.Contains(got, id) {
			t.Errorf("%s ran", id)
		}
	}
}

const fixtureLane = "desktop-rust-integration-tests"

// rustCatches and frontendCatches are the lanes that predict a red CI run and that no other local
// lane covers. Losing one from the plain run is what this file exists to prevent.
var rustCatches = []string{
	"desktop-rust-clippy", "desktop-rust-clippy-linux", "desktop-rust-clippy-windows", "desktop-rust-module-cycles",
	"desktop-rust-tests", "desktop-rust-jscpd", "desktop-rust-rustdoc",
}
var frontendCatches = []string{
	"desktop-svelte-tests", "desktop-svelte-check", "desktop-svelte-check-ts6", "desktop-svelte-jscpd",
	"desktop-svelte-e2e-linux-typecheck",
}

// slowLanes are the ones `--include-slow` is for, and nightlyHunts the slow lanes CI runs for
// every branch, which a scoped `--include-slow` leaves to it.
var slowLanes = []string{"desktop-svelte-e2e-playwright", "desktop-svelte-e2e-linux", "desktop-rust-disk-images", "desktop-rust-tests-linux"}
var nightlyHunts = []string{"desktop-rust-miri", "desktop-rust-shuttle"}

func fastLanes() []string {
	return ids(applyLaneFilters(checks.AllChecks, &cliFlags{fast: true}))
}

func TestScopedRunByKindOfBranch(t *testing.T) {
	base := map[string]string{"README.md": "x", "crates/cmdr-fs/src/lib.rs": "a"}
	cases := []struct {
		name, path     string
		want, unwanted []string
	}{
		{"Rust", "crates/cmdr-fs/src/lib.rs", rustCatches, slices.Concat(frontendCatches, []string{"website-build", "scripts-go-nilaway", fixtureLane, "desktop-rust-clippy-e2e-features"})},
		{"frontend", "apps/desktop/src/lib/x.ts", frontendCatches, slices.Concat(rustCatches, []string{"website-build", "scripts-go-nilaway"})},
		{"docs", "docs/guides/x.md", nil, slices.Concat(rustCatches, frontendCatches, []string{"website-build", "scripts-go-nilaway", "scripts-go-tests"})},
		{"Go", "scripts/land/x.go", []string{"scripts-go-nilaway", "scripts-go-tests", "scripts-go-staticcheck"}, slices.Concat(rustCatches, frontendCatches)},
		{"runner core", "scripts/check/runner.go", slices.Concat(rustCatches, frontendCatches, []string{"website-build", "scripts-go-nilaway"}), []string{fixtureLane}},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			dir := branchRepo(t, base)
			changeFile(t, dir, c.path, "changed")
			got := runLanes(t, dir)
			expectLanes(t, got, slices.Concat(c.want, fastLanes()), c.unwanted)
		})
	}
}

// Uncommitted, untracked, and deleted files are part of the branch too.
func TestScopedRunSeesTheWorkingTree(t *testing.T) {
	dir := branchRepo(t, map[string]string{"crates/cmdr-fs/src/lib.rs": "a", "apps/desktop/src/a.ts": "a"})
	writeFile(t, dir, "apps/desktop/src/new.ts", "untracked")
	expectLanes(t, runLanes(t, dir), []string{"desktop-svelte-tests"}, []string{"desktop-rust-tests"})
	if err := os.Remove(filepath.Join(dir, "crates/cmdr-fs/src/lib.rs")); err != nil {
		t.Fatal(err)
	}
	expectLanes(t, runLanes(t, dir), []string{"desktop-svelte-tests", "desktop-rust-tests"}, nil)
}

// Every way of not knowing what changed runs the whole suite.
func TestUnscopableRunsRunEverything(t *testing.T) {
	files := map[string]string{"docs/a.md": "a"}
	all := slices.Concat(rustCatches, frontendCatches, fastLanes(), []string{fixtureLane, "website-build", "scripts-go-nilaway"})

	// Falling back to HEAD as the base would see the edited doc and miss the commit.
	t.Run("no origin/main, a Rust commit and a dirty doc", func(t *testing.T) {
		dir := branchRepo(t, files)
		repoGit(t, dir, "update-ref", "-d", "refs/remotes/origin/main")
		changeFile(t, dir, "crates/cmdr-fs/src/lib.rs", "b")
		writeFile(t, dir, "docs/a.md", "b")
		expectLanes(t, runLanes(t, dir), all, nil)
	})
	t.Run("not a git repo", func(t *testing.T) {
		expectLanes(t, runLanes(t, t.TempDir()), all, nil)
	})
	t.Run("on main with an unpushed commit", func(t *testing.T) {
		dir := branchRepo(t, files)
		repoGit(t, dir, "switch", "-q", "main")
		changeFile(t, dir, "docs/a.md", "b")
		expectLanes(t, runLanes(t, dir), all, nil)
	})
	t.Run("nothing changed", func(t *testing.T) {
		expectLanes(t, runLanes(t, branchRepo(t, files)), all, nil)
	})
}

// Asking for more than the plain run gets it, on a branch that touches docs alone.
func TestExplicitRunsAreNeverScoped(t *testing.T) {
	dir := branchRepo(t, map[string]string{"docs/a.md": "a"})
	changeFile(t, dir, "docs/a.md", "b")
	expectLanes(t, runLanes(t, dir, "--all"), slices.Concat(rustCatches, frontendCatches, []string{fixtureLane}), nil)
	expectLanes(t, runLanes(t, dir, "--all"), []string{"osv-scanner", "website-docker-build", "desktop-bundle-size"}, nil)
	expectLanes(t, runLanes(t, dir, "--all", "--include-slow"), slices.Concat(rustCatches, slowLanes, nightlyHunts, []string{fixtureLane}), nil)
	expectLanes(t, runLanes(t, dir, "--only-slow"), slices.Concat(slowLanes, nightlyHunts), nil)
	expectLanes(t, runLanes(t, dir, "rust", "--include-slow"), slices.Concat(nightlyHunts, []string{fixtureLane, "desktop-rust-disk-images"}), nil)
	expectLanes(t, runLanes(t, dir, "miri", "docker-build"), []string{"desktop-rust-miri", "website-docker-build"}, nil)
	expectLanes(t, runLanes(t, dir, "rust"), []string{"desktop-rust-tests", "desktop-rust-clippy", fixtureLane}, []string{"desktop-rust-clippy-windows"})
	expectLanes(t, runLanes(t, dir, "rust-tests"), []string{"desktop-rust-tests"}, nil)
	expectLanes(t, runLanes(t, dir, "--ci"), []string{"desktop-rust-tests", "desktop-svelte-check-ts6"}, []string{"desktop-rust-clippy-windows"})
	if got, want := runLanes(t, dir, "--fast"), fastLanes(); !slices.Equal(got, want) {
		t.Errorf("--fast changed: got %v, want %v", got, want)
	}
}

// `--include-slow` narrows to the branch like the plain run, and adds the slow lanes it can
// affect, the ones that start Docker stacks included.
func TestIncludeSlowIsScopedToTheBranch(t *testing.T) {
	base := map[string]string{"docs/a.md": "a", "crates/cmdr-fs/src/lib.rs": "a"}
	t.Run("docs", func(t *testing.T) {
		dir := branchRepo(t, base)
		changeFile(t, dir, "docs/a.md", "b")
		expectLanes(t, runLanes(t, dir, "--include-slow"), fastLanes(), slices.Concat(rustCatches, slowLanes, nightlyHunts, []string{fixtureLane}))
	})
	t.Run("Rust", func(t *testing.T) {
		dir := branchRepo(t, base)
		changeFile(t, dir, "crates/cmdr-fs/src/lib.rs", "b")
		expectLanes(t, runLanes(t, dir, "--include-slow"), slices.Concat(rustCatches, slowLanes, []string{fixtureLane}),
			slices.Concat(nightlyHunts, []string{"desktop-svelte-tests", "desktop-svelte-check", "website-build"}))
	})
	t.Run("nothing to scope to", func(t *testing.T) {
		expectLanes(t, runLanes(t, branchRepo(t, base), "--include-slow"), slices.Concat(rustCatches, slowLanes, nightlyHunts), nil)
	})
}

// A lane that runs elsewhere joins a branch's run only when the branch changes what the
// lane is about, not on any edit its inputs hold.
func TestOffBranchLanesRunForTheirOwnSubject(t *testing.T) {
	cases := []struct {
		path           string
		want, unwanted []string
	}{
		{"scripts/check/runner.go", nil, []string{"osv-scanner", "website-docker-build", "desktop-bundle-size"}},
		{"apps/desktop/src/lib/x.ts", nil, []string{"osv-scanner", "website-docker-build", "desktop-bundle-size"}},
		{"apps/website/src/pages/index.astro", []string{"website-build"}, []string{"website-docker-build"}},
		{"apps/website/Dockerfile", []string{"website-docker-build"}, []string{"osv-scanner", "desktop-bundle-size"}},
		{".dockerignore", []string{"website-docker-build"}, nil},
		{"crates/cmdr-fs/Cargo.toml", nil, []string{"osv-scanner"}},
		{"fuzz/Cargo.lock", []string{"osv-scanner"}, []string{"website-docker-build"}},
		{"pnpm-lock.yaml", []string{"osv-scanner", "website-docker-build", "desktop-bundle-size"}, nil},
		{"apps/desktop/vite.config.js", []string{"desktop-bundle-size"}, []string{"website-docker-build"}},
	}
	for _, c := range cases {
		t.Run(c.path, func(t *testing.T) {
			dir := branchRepo(t, map[string]string{"README.md": "x"})
			changeFile(t, dir, c.path, "changed")
			expectLanes(t, runLanes(t, dir), c.want, c.unwanted)
		})
	}
}

// A lane left out although the branch touches its inputs is named, with where it runs: a
// green run must not read as if it had covered it.
func TestOffBranchNoticeSaysWhereEachLaneRuns(t *testing.T) {
	defs := []checks.CheckDefinition{
		{ID: "touched", OffBranchRuns: "nightly"},
		{ID: "untouched", OffBranchRuns: "nightly"},
		{ID: "subject", OffBranchRuns: "nightly", BranchSubject: []string{"a.lock"}},
		{ID: "plain"},
	}
	change := &branchChange{paths: []string{"a.lock"}, touches: func(def *checks.CheckDefinition) bool { return def.ID != "untouched" }}
	rest, left := splitOffBranchLanes(defs, change)
	if want := []string{"subject", "plain"}; !slices.Equal(ids(rest), want) {
		t.Errorf("kept %v, want %v", ids(rest), want)
	}
	if want := []string{"touched"}; !slices.Equal(ids(left), want) {
		t.Errorf("named %v as left out, want %v", ids(left), want)
	}
	if got := offBranchNotice(left); !strings.Contains(got, "touched (nightly)") {
		t.Errorf("the notice doesn't say where the lane runs: %q", got)
	}
}

// The Rust lanes run the changed crate's tests and its dependents', not the rest.
func TestScopedRunNarrowsTheRustTests(t *testing.T) {
	if _, err := exec.LookPath("cargo"); err != nil {
		t.Skip("needs cargo")
	}
	manifest := func(name, deps string) string {
		return "[package]\nname = \"" + name + "\"\nversion = \"0.0.0\"\nedition = \"2021\"\n[dependencies]\n" + deps
	}
	dir := branchRepo(t, map[string]string{
		"Cargo.toml":                   "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n",
		"crates/cmdr-fs/Cargo.toml":    manifest("cmdr-fs", ""),
		"crates/cmdr-fs/src/lib.rs":    "",
		"crates/cmdr-local/Cargo.toml": manifest("cmdr-local", "cmdr-fs = { path = \"../cmdr-fs\" }\n"),
		"crates/cmdr-local/src/lib.rs": "",
		"crates/cmdr-sort/Cargo.toml":  manifest("cmdr-sort", ""),
		"crates/cmdr-sort/src/lib.rs":  "",
	})
	changeFile(t, dir, "crates/cmdr-fs/src/lib.rs", "// changed")
	runLanes(t, dir)
	if got := os.Getenv(checks.RustTestScopeEnv); got != "cmdr-fs cmdr-local" {
		t.Errorf("a change to `cmdr-fs` scoped the Rust tests to %q, want \"cmdr-fs cmdr-local\"", got)
	}
	runLanes(t, dir, "--all")
	if got := os.Getenv(checks.RustTestScopeEnv); got != "" {
		t.Errorf("--all scoped the Rust tests to %q, want every crate", got)
	}
	changeFile(t, dir, "Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n# changed\n")
	runLanes(t, dir)
	if got := os.Getenv(checks.RustTestScopeEnv); got != "all" {
		t.Errorf("a manifest change scoped the Rust tests to %q, want all", got)
	}
}

func TestWithFixturesAddsTheFixtureLane(t *testing.T) {
	dir := branchRepo(t, map[string]string{"crates/cmdr-smb/src/lib.rs": "a"})
	changeFile(t, dir, "crates/cmdr-smb/src/lib.rs", "b")
	expectLanes(t, runLanes(t, dir, "--with-fixtures"), []string{fixtureLane}, nil)
	expectLanes(t, runLanes(t, dir), nil, []string{fixtureLane})
}

func TestScopeFlagsRefuseWhatDoesntGoTogether(t *testing.T) {
	for _, args := range [][]string{
		{"--with-fixtures", "--all"}, {"--with-fixtures", "rust"}, {"--with-fixtures", "--fast"}, {"--with-fixtures", "--include-slow"}, {"--with-fixtures", "--ci"},
		{"--all", "--fast"}, {"--all", "--only-slow"}, {"--all", "--pre-release"}, {"pre-land"},
	} {
		if _, err := parseFlags(args); err == nil {
			t.Errorf("parseFlags(%v) took it, want an error", args)
		}
	}
}

// A kept lane's producer stays with it: in a fresh worktree a dropped one never
// ran, and its output isn't there to read.
func TestDropUntouchedKeepsFastLanesAndDependencies(t *testing.T) {
	defs := []checks.CheckDefinition{
		{ID: "fast-lane", IsFast: true},
		{ID: "producer"},
		{ID: "middle", DependsOn: []string{"producer"}},
		{ID: "consumer", DependsOn: []string{"middle", "not-in-this-run"}},
		{ID: "untouched"},
	}
	kept, dropped := dropUntouched(defs, func(def *checks.CheckDefinition) bool { return def.ID == "consumer" })
	if want := []string{"fast-lane", "producer", "middle", "consumer"}; !slices.Equal(ids(kept), want) {
		t.Errorf("kept %v, want %v", ids(kept), want)
	}
	if want := []string{"untouched"}; !slices.Equal(dropped, want) {
		t.Errorf("dropped %v, want %v", dropped, want)
	}
}

// A second run on the same tree is all cache hits, the scoped Rust tests included,
// and their narrowed pass never answers a fuller or a different scope.
func TestNarrowedRustPassAnswersOnlyItsOwnScope(t *testing.T) {
	dir := planGitRepo(t, map[string]string{"a.rs": "v1"})
	ctx := &checks.CheckContext{RootDir: dir}
	rust := noopCheck("rust-lane", "a.rs")
	rust.TakesRustTestScope = true
	other := noopCheck("other-lane", "a.rs")
	defs := []checks.CheckDefinition{rust, other}
	record := func() {
		plan := planCache(ctx, &cliFlags{}, defs)
		var states []*CheckState
		for i := range plan.toRun {
			states = append(states, &CheckState{Definition: &plan.toRun[i], Status: StatusCompleted, Result: checks.Success("ok")})
		}
		plan.recordRun(dir, states)
	}
	hits := func(scope string) []string {
		t.Setenv(checks.RustTestScopeEnv, scope)
		var out []string
		for _, hit := range planCache(ctx, &cliFlags{}, defs).cached {
			out = append(out, hit.def.ID)
		}
		return out
	}
	both := []string{"rust-lane", "other-lane"}

	t.Setenv(checks.RustTestScopeEnv, "cmdr-fs cmdr")
	record()
	for scope, want := range map[string][]string{
		"cmdr-fs cmdr": both, "cmdr, cmdr-fs": both,
		"cmdr": {"other-lane"}, "cmdr cmdr-fs cmdr-smb": {"other-lane"}, "none": {"other-lane"}, "all": {"other-lane"}, "": {"other-lane"},
	} {
		if got := hits(scope); !slices.Equal(got, want) {
			t.Errorf("after a pass on `cmdr-fs cmdr`, scope %q hits %v, want %v", scope, got, want)
		}
	}

	t.Setenv(checks.RustTestScopeEnv, "")
	record()
	for _, scope := range []string{"", "all", "cmdr"} {
		if got := hits(scope); !slices.Equal(got, both) {
			t.Errorf("after a full pass, scope %q hits %v, want %v", scope, got, both)
		}
	}
}

func TestFixtureCratesReached(t *testing.T) {
	if got := fixtureCratesReached(checks.RustTestScope{}); got != nil {
		t.Errorf("an unnarrowed scope reached %v, want none named", got)
	}
	scope := checks.RustTestScope{Narrowed: true, Packages: []string{"cmdr", "cmdr-fs", "cmdr-smb"}}
	if got := fixtureCratesReached(scope); !slices.Equal(got, []string{"cmdr-smb"}) {
		t.Errorf("got %v, want [cmdr-smb]", got)
	}
}

func TestLandingNoticeNamesWhatCIWillFail(t *testing.T) {
	warned := &CheckState{Definition: &checks.CheckDefinition{ID: "i18n"}, Status: StatusCompleted,
		Result: checks.CheckResult{Code: checks.ResultWarning, BlocksLanding: "needs a translator"}}
	plain := &CheckState{Definition: &checks.CheckDefinition{ID: "x"}, Status: StatusCompleted, Result: checks.Success("ok")}
	if got := formatLandingNotice([]*CheckState{plain, warned}); !strings.Contains(got, "i18n: needs a translator") {
		t.Errorf("the notice doesn't name the check and what it needs: %q", got)
	}
	if got := formatLandingNotice([]*CheckState{plain}); got != "" {
		t.Errorf("a clean run printed %q", got)
	}
}
