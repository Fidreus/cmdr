package targetseed

import (
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

// The acceptance tests of getcmdr/cmdr#2169, against the real pinned cargo: a small
// workspace whose third-party crate comes from a local git repo, so no network. The crate's
// build script hands its dependents a list of files by absolute path, as Tauri's do.

const (
	thirdBuildScript = `use std::{env, fs, path::Path};
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let out = env::var("OUT_DIR").unwrap();
    let rule = Path::new(&out).join("rule.toml");
    fs::write(&rule, "allow = true").unwrap();
    let list = Path::new(&out).join("rule-files");
    fs::write(&list, format!("[\"{}\"]", rule.display())).unwrap();
    println!("cargo::metadata=RULES={}", list.display());
}
`
	appBuildScript = `use std::{env, fs};
fn main() {
    let list = env::var("DEP_THIRD_RULES").unwrap();
    let rule = fs::read_to_string(&list).unwrap();
    let rule = rule.trim_matches(|c| "[]\"".contains(c)).to_string();
    assert!(rule.starts_with(env!("CARGO_MANIFEST_DIR").trim_end_matches("/app")), "{rule} is another checkout's");
    fs::read_to_string(&rule).unwrap_or_else(|e| panic!("{rule}: {e}"));
}
`
	// The crate both false greens need: one with no build script, which cargo reruns in
	// every new checkout.
	plainLib = `pub fn five(a: u8, b: u8, c: u8) -> u8 { a + b + c + third::two() }
#[test]
fn reads_its_own_fixture() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixture.txt");
    assert_eq!(std::fs::read_to_string(path).unwrap().trim(), "good");
}
`
)

type cargoRepo struct {
	*repo
	env []string
}

func newCargoRepo(t *testing.T) *cargoRepo {
	t.Helper()
	if _, err := exec.LookPath("cargo"); err != nil {
		t.Skip("needs cargo")
	}
	toolchain, err := os.ReadFile("../../../rust-toolchain.toml")
	if err != nil {
		t.Fatal(err)
	}
	third, err := filepath.EvalSymlinks(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	put(t, filepath.Join(third, "Cargo.toml"), "[package]\nname = \"third\"\nversion = \"1.0.0\"\nedition = \"2021\"\nlinks = \"third\"\n")
	put(t, filepath.Join(third, "build.rs"), thirdBuildScript)
	put(t, filepath.Join(third, "src/lib.rs"), "pub fn two() -> u8 { 2 }\n")

	inherited := slices.DeleteFunc(os.Environ(), func(kv string) bool {
		return strings.HasPrefix(kv, "CARGO_") || strings.HasPrefix(kv, "RUSTC") || strings.HasPrefix(kv, "RUSTFLAGS")
	})
	c := &cargoRepo{env: append(inherited, "CARGO_HOME="+t.TempDir(), "CARGO_TERM_COLOR=never",
		// ❗ Never let rustup install the pinned toolchain here (`noAutoInstall` in
		// `targetsweep`'s layout test has the story).
		"RUSTUP_AUTO_INSTALL=0")}
	(&repo{t: t}).git(third, "init", "-q", "-b", "main")
	(&repo{t: t}).git(third, "add", ".")
	(&repo{t: t}).git(third, "commit", "-qm", "third")
	dependsOnThird := "[dependencies]\nthird = { git = \"file://" + third + "\" }\n"
	c.repo = newRepo(t, map[string]string{
		"rust-toolchain.toml": string(toolchain),
		"Cargo.toml":          "[workspace]\nmembers = [\"app\", \"plain\"]\nresolver = \"2\"\n",
		"clippy.toml":         "too-many-arguments-threshold = 7\n",
		"app/Cargo.toml":      "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n" + dependsOnThird + "plain = { path = \"../plain\" }\n",
		"plain/Cargo.toml":    "[package]\nname = \"plain\"\nversion = \"0.1.0\"\nedition = \"2021\"\n" + dependsOnThird,
		"app/build.rs":        appBuildScript,
		"app/src/lib.rs":      "pub fn six() -> u8 { plain::five(1, 1, 1) + third::two() }\n",
		"plain/src/lib.rs":    plainLib,
		"plain/fixture.txt":   "good\n",
	})
	if out, ok := c.cargo(c.main, "--version"); !ok {
		giveUp := t.Skipf
		if os.Getenv("CMDR_REQUIRE_LAYOUT_PIN") == "1" {
			giveUp = t.Fatalf
		}
		giveUp("the pinned toolchain isn't here:\n%s", out)
	}
	if out, ok := c.cargo(c.main, "generate-lockfile"); !ok {
		t.Fatalf("no lockfile:\n%s", out)
	}
	c.git(c.main, "add", ".")
	c.git(c.main, "commit", "-qm", "lock")
	return c
}

func (c *cargoRepo) cargo(wt string, args ...string) (string, bool) {
	c.t.Helper()
	cmd := exec.Command("cargo", args...)
	cmd.Dir, cmd.Env = wt, c.env
	out, err := cmd.CombinedOutput()
	return string(out), err == nil
}

func (c *cargoRepo) clippy(wt string) (string, bool) {
	return c.cargo(wt, "clippy", "--locked", "--all-targets", "-v", "--", "-D", "warnings")
}

func (c *cargoRepo) test(wt string) (string, bool) { return c.cargo(wt, "test", "--locked", "-v") }

// wantGreen runs both lanes and wants them to pass with every third-party unit fresh.
func (c *cargoRepo) wantGreen(wt string, thirdFresh bool) {
	c.t.Helper()
	for name, lane := range map[string]func(string) (string, bool){"clippy": c.clippy, "test": c.test} {
		out, ok := lane(wt)
		if !ok {
			c.t.Fatalf("%s in %s didn't pass:\n%s", name, filepath.Base(wt), out)
		}
		rebuilt := strings.Contains(out, "Dirty third ") || strings.Contains(out, "Compiling third ")
		if fresh := strings.Contains(out, "Fresh third "); thirdFresh && (!fresh || rebuilt) {
			c.t.Errorf("%s in %s rebuilt the third-party crate:\n%s", name, filepath.Base(wt), out)
		}
		if thirdFresh && (strings.Contains(out, "Fresh app ") || strings.Contains(out, "Fresh plain ")) {
			c.t.Errorf("%s in %s took our crates from the seed:\n%s", name, filepath.Base(wt), out)
		}
	}
}

// ageSources makes every source file older than any artifact, the worst a checkout made
// before or during a seed swap could be.
func ageSources(t *testing.T, wt string) {
	t.Helper()
	old := time.Date(2001, 1, 1, 0, 0, 0, 0, time.UTC)
	err := filepath.WalkDir(wt, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			if d.Name() == "target" {
				return filepath.SkipDir
			}
			return nil
		}
		return os.Chtimes(path, old, old)
	})
	if err != nil {
		t.Fatal(err)
	}
}

// wantNoPathOf fails when a build script's output under tree still names gone.
func wantNoPathOf(t *testing.T, tree, gone string) {
	t.Helper()
	outputs, _ := filepath.Glob(filepath.Join(tree, "debug/build/*/*/run/*"))
	lists, _ := filepath.Glob(filepath.Join(tree, "debug/build/*/*/out/rule-files"))
	if len(outputs) == 0 || len(lists) == 0 {
		t.Fatal("found no build script outputs; cargo's layout changed")
	}
	for _, path := range append(outputs, lists...) {
		if content, _ := os.ReadFile(path); strings.Contains(string(content), gone+"/") {
			t.Errorf("%s still names %s", path, gone)
		}
	}
}

func TestASeededWorktreeRebuildsOursAndNeverReadsGreenForAnEdit(t *testing.T) {
	c := newCargoRepo(t)
	first := c.worktree("w1")
	c.wantGreen(first, false)
	c.mustLand(first) // and w1 is gone from here on

	fixture := c.worktree("fixture")
	c.clone(fixture)
	wantNoPathOf(t, filepath.Join(fixture, "target"), first)
	put(t, filepath.Join(fixture, "plain/fixture.txt"), "bad\n")
	ageSources(t, fixture)
	if out, ok := c.test(fixture); ok || !strings.Contains(out, "reads_its_own_fixture ... FAILED") {
		t.Errorf("a broken fixture didn't fail its test:\n%s", out)
	}

	strict := c.worktree("strict")
	c.clone(strict)
	put(t, filepath.Join(strict, "clippy.toml"), "too-many-arguments-threshold = 2\n")
	ageSources(t, strict)
	if out, ok := c.clippy(strict); ok || !strings.Contains(out, "too_many_arguments") {
		t.Errorf("a stricter clippy.toml didn't fail clippy:\n%s", out)
	}

	// The seed of a seeded worktree: two sources gone, and still nothing to rebuild. One
	// commit on, so the worktree isn't on the commit the seed was built from either.
	second := c.worktree("w2")
	c.clone(second)
	put(t, filepath.Join(second, "plain/src/lib.rs"), plainLib+"pub fn more() {}\n")
	c.git(second, "commit", "-qam", "more")
	c.wantGreen(second, true)
	c.git(c.main, "merge", "-q", "--ff-only", "worktree-w2")
	c.s.now = func() time.Time { return time.Now().Add(staleAfter + time.Hour) }
	c.mustLand(second)

	third := c.worktree("w3")
	c.clone(third)
	wantNoPathOf(t, filepath.Join(third, "target"), first)
	wantNoPathOf(t, filepath.Join(third, "target"), second)
	c.wantGreen(third, true)
}

// The control: with our own units left in, both edits read green. If this ever fails, the
// tests above stopped proving anything.
func TestAWholeTargetCopyDoesReadGreenForAnEdit(t *testing.T) {
	c := newCargoRepo(t)
	first := c.worktree("w1")
	c.wantGreen(first, false)
	copied := c.worktree("copied")
	if out, err := exec.Command("cp", "-Rp", filepath.Join(first, "target"), filepath.Join(copied, "target")).CombinedOutput(); err != nil {
		t.Fatalf("%v\n%s", err, out)
	}
	put(t, filepath.Join(copied, "plain/fixture.txt"), "bad\n")
	put(t, filepath.Join(copied, "clippy.toml"), "too-many-arguments-threshold = 2\n")
	ageSources(t, copied)
	if out, ok := c.test(copied); !ok {
		t.Errorf("the test went red:\n%s", out)
	}
	if out, ok := c.clippy(copied); !ok {
		t.Errorf("clippy went red:\n%s", out)
	}
}
