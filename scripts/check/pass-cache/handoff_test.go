package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"testing"
	"time"

	"cmdr/scripts/check/checks"
)

// passFixture is a main clone and a linked worktree of it, both on one commit.
func passFixture(t *testing.T) (mainClone, worktree string) {
	t.Helper()
	root := t.TempDir()
	mainClone, worktree = filepath.Join(root, "main"), filepath.Join(root, "wt")
	if err := os.Mkdir(mainClone, 0o755); err != nil {
		t.Fatal(err)
	}
	git(t, mainClone, "init", "-q", "-b", "main")
	write(t, mainClone, ".gitignore", "node_modules/\n")
	write(t, mainClone, "a.txt", "v1")
	write(t, mainClone, "b.txt", "v1")
	commit(t, mainClone)
	git(t, mainClone, "update-ref", "refs/remotes/origin/main", "HEAD")
	git(t, mainClone, "worktree", "add", "-q", worktree, "-b", "wt")
	return mainClone, worktree
}

func git(t *testing.T, dir string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", append([]string{"-c", "user.name=Test", "-c", "user.email=t@e.com"}, args...)...)
	cmd.Dir = dir
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
}

func commit(t *testing.T, dir string) {
	t.Helper()
	git(t, dir, "add", "-A")
	git(t, dir, "commit", "-qm", "x")
}

func write(t *testing.T, dir, rel, content string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(dir, rel), []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

// pass records a pass of def on root's current tree, the way a run does.
func pass(t *testing.T, root string, def checks.CheckDefinition, at time.Time) string {
	t.Helper()
	data, err := checks.CollectRepoFingerprintData(root)
	if err != nil {
		t.Fatal(err)
	}
	cache := checks.LoadCheckCache(root)
	fp := data.FingerprintFor(&def)
	cache.Entries[def.ID] = checks.CacheEntry{Fingerprint: fp, Message: "passed in " + filepath.Base(root), PassedAt: at}
	if err := cache.Save(root); err != nil {
		t.Fatal(err)
	}
	return fp
}

func promoted(t *testing.T, worktree, mainClone string, def checks.CheckDefinition) (checks.CacheEntry, bool) {
	t.Helper()
	if _, err := promoteChecks(worktree, mainClone, []checks.CheckDefinition{def}, false); err != nil {
		t.Fatal(err)
	}
	entry, ok := checks.LoadCheckCache(mainClone).Entries[def.ID]
	return entry, ok
}

// The land that matters most is a batch: main gets the same content under other
// commits, so only the content can say the pass holds.
func TestPromoteTakesAPassThatHoldsForMainsTree(t *testing.T) {
	mainClone, worktree := passFixture(t)
	def := checks.CheckDefinition{ID: "a-lane", Inputs: []string{"a.txt"}}
	write(t, worktree, "a.txt", "v2")
	commit(t, worktree)
	fp := pass(t, worktree, def, time.Now())

	if entry, ok := promoted(t, worktree, mainClone, def); ok {
		t.Fatalf("an unlanded change's pass reached main: %+v", entry)
	}
	write(t, mainClone, "a.txt", "v2")
	write(t, mainClone, "b.txt", "someone else's change")
	commit(t, mainClone)
	if entry, ok := promoted(t, worktree, mainClone, def); !ok || entry.Fingerprint != fp {
		t.Errorf("after the land: got %+v, %v; want the worktree's pass", entry, ok)
	}
}

func TestPromoteLeavesAStillValidMainPassAlone(t *testing.T) {
	mainClone, worktree := passFixture(t)
	def := checks.CheckDefinition{ID: "a-lane", Inputs: []string{"a.txt"}}
	pass(t, mainClone, def, time.Now())
	pass(t, worktree, def, time.Now().Add(-time.Hour))
	if entry, _ := promoted(t, worktree, mainClone, def); entry.Message != "passed in main" {
		t.Errorf("an older pass replaced main's: %+v", entry)
	}
	write(t, worktree, "a.txt", "v2")
	pass(t, worktree, def, time.Now().Add(time.Hour))
	if entry, _ := promoted(t, worktree, mainClone, def); entry.Message != "passed in main" {
		t.Errorf("a pass on other content replaced main's: %+v", entry)
	}
}

// A narrowed Rust run covered some crates; in main's cache it would read as all.
func TestPromoteNeverTurnsANarrowedRustPassIntoAFullOne(t *testing.T) {
	mainClone, worktree := passFixture(t)
	def := checks.CheckDefinition{ID: "rust-lane", Inputs: []string{"a.txt"}, TakesRustTestScope: true}
	t.Setenv(checks.RustTestScopeEnv, "cmdr-fs")
	pass(t, worktree, def, time.Now())
	if entry, ok := promoted(t, worktree, mainClone, def); ok {
		t.Errorf("a narrowed pass reached main: %+v", entry)
	}
}

// A lane that picks its work from the branch base passed on that base's selection.
func TestPromoteKeepsABranchBasedPassToItsBase(t *testing.T) {
	mainClone, worktree := passFixture(t)
	def := checks.CheckDefinition{ID: "related", Inputs: []string{"a.txt"}, KeyedOnBranchBase: true}
	pass(t, worktree, def, time.Now())
	write(t, mainClone, "b.txt", "v2")
	commit(t, mainClone)
	git(t, mainClone, "update-ref", "refs/remotes/origin/main", "HEAD")
	if entry, ok := promoted(t, worktree, mainClone, def); ok {
		t.Errorf("a pass against an older base reached main: %+v", entry)
	}
}

func TestPromoteDryRunWritesNothing(t *testing.T) {
	mainClone, worktree := passFixture(t)
	def := checks.CheckDefinition{ID: "a-lane", Inputs: []string{"a.txt"}}
	pass(t, worktree, def, time.Now())
	msg, err := promoteChecks(worktree, mainClone, []checks.CheckDefinition{def}, true)
	if err != nil || msg == "" {
		t.Errorf("dry run: got %q, %v; want a line saying what it would do", msg, err)
	}
	if len(checks.LoadCheckCache(mainClone).Entries) != 0 {
		t.Error("a dry run wrote the cache")
	}
}
