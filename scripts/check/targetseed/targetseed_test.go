package targetseed

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"cmdr/scripts/check/targetprune"
)

// These tests write fake units into a real git repo and never start cargo. What cargo makes
// of a seed is `cargo_test.go`.

const fakeLock = `version = 4
[[package]]
name = "app"
version = "0.1.0"
[[package]]
name = "patched"
version = "1.0.0"
[[package]]
name = "patched"
version = "0.9.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
[[package]]
name = "third"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
[[package]]
name = "from-git"
version = "1.0.0"
source = "git+https://example.com/x#abc"
`

type repo struct {
	t    *testing.T
	main string
	s    *Seeder
}

func newRepo(t *testing.T, files map[string]string) *repo {
	t.Helper()
	root, err := filepath.EvalSymlinks(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	r := &repo{t: t, main: filepath.Join(root, "main")}
	put(t, filepath.Join(r.main, ".gitignore"), "target/\n.claude/worktrees/\n.warming-worktree\n")
	for name, content := range files {
		put(t, filepath.Join(r.main, name), content)
	}
	r.git(r.main, "init", "-q", "-b", "main")
	r.git(r.main, "add", ".")
	r.git(r.main, "commit", "-qm", "init")
	if r.s, err = New(r.main, "app"); err != nil {
		t.Fatal(err)
	}
	r.s.Wait = 10 * time.Second
	r.s.free = func(string) (int64, error) { return 1 << 40, nil }
	return r
}

func newFakeRepo(t *testing.T) *repo {
	return newRepo(t, map[string]string{
		"Cargo.lock": fakeLock, "rust-toolchain.toml": "[toolchain]\nchannel = \"1\"\n", "src.rs": "fn a() {}\n",
	})
}

func (r *repo) git(dir string, args ...string) {
	r.t.Helper()
	args = append([]string{"-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"}, args...)
	if _, err := git(dir, args...); err != nil {
		r.t.Fatal(err)
	}
}

func (r *repo) worktree(slug string) string {
	r.t.Helper()
	wt := filepath.Join(r.main, worktreesDir, slug)
	r.git(r.main, "worktree", "add", "-q", wt, "-b", "worktree-"+slug)
	return wt
}

// unit writes one finished unit, stamped a minute past the checkout.
func (r *repo) unit(wt, pkg, hash, content string) string {
	r.t.Helper()
	dir := filepath.Join(wt, "target", "debug", "build", pkg, hash)
	put(r.t, filepath.Join(wt, "target", "debug", ".cargo-lock"), "")
	put(r.t, filepath.Join(dir, "out", "lib.rlib"), content)
	put(r.t, filepath.Join(dir, "fingerprint", "lib-"+pkg+".json"), `{"profile":1,"features":"","compile_kind":0}`)
	print := filepath.Join(dir, "fingerprint", "lib-"+pkg)
	put(r.t, print, "0123456789abcdef")
	later := time.Now().Add(time.Minute)
	if err := os.Chtimes(print, later, later); err != nil {
		r.t.Fatal(err)
	}
	return dir
}

// built is a worktree that compiled the app and one third-party unit.
func (r *repo) built(slug, hash string) string {
	r.t.Helper()
	wt := r.worktree(slug)
	r.unit(wt, "app", "aaaaaaaaaaaaaaaa", "ours")
	r.unit(wt, "third", hash, slug)
	return wt
}

// land takes a worktree's target/, deletes the worktree, and keeps the seed.
func (r *repo) land(wt string) (string, error) {
	r.t.Helper()
	taken, err := r.s.Take(wt)
	if err != nil {
		r.t.Fatalf("take: %v", err)
	}
	r.git(r.main, "worktree", "remove", "--force", wt)
	return r.s.Keep(taken)
}

func (r *repo) mustLand(wt string) {
	r.t.Helper()
	if _, err := r.land(wt); err != nil {
		r.t.Fatalf("keep: %v", err)
	}
}

func (r *repo) clone(wt string) {
	r.t.Helper()
	if runtime.GOOS != "darwin" {
		r.t.Skip("needs APFS clones")
	}
	if _, err := r.s.Clone(wt, filepath.Join(filepath.Dir(wt), "."+filepath.Base(wt)+".staging")); err != nil {
		r.t.Fatalf("clone: %v", err)
	}
}

// seedUnits lists the seed's units as `<package>/<hash>`.
func (r *repo) seedUnits() []string {
	r.t.Helper()
	found, _ := filepath.Glob(filepath.Join(r.s.current(), "target", "*", "build", "*", "*"))
	var out []string
	for _, path := range found {
		out = append(out, filepath.Base(filepath.Dir(path))+"/"+filepath.Base(path))
	}
	slices.Sort(out)
	return out
}

func (r *repo) wantStore(names ...string) {
	r.t.Helper()
	entries, _ := os.ReadDir(r.s.store())
	var got []string
	for _, e := range entries {
		if !strings.HasPrefix(e.Name(), ".") {
			got = append(got, e.Name())
		}
	}
	if !slices.Equal(got, names) {
		r.t.Errorf("the store holds %v, want %v", got, names)
	}
}

func put(t *testing.T, path, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

func isDeclined(err error) bool {
	_, ok := errors.AsType[Declined](err)
	return ok
}

const (
	hashA = "00000000000000a1"
	hashB = "00000000000000b2"
)

func TestOnlyALandedCleanCurrentAndBuiltWorktreeQualifies(t *testing.T) {
	cases := map[string]func(r *repo, wt string){
		"a commit main lacks": func(r *repo, wt string) {
			put(t, filepath.Join(wt, "src.rs"), "fn b() {}\n")
			r.git(wt, "commit", "-qam", "edit")
		},
		"an uncommitted edit": func(_ *repo, wt string) { put(t, filepath.Join(wt, "src.rs"), "fn b() {}\n") },
		"an untracked file":   func(_ *repo, wt string) { put(t, filepath.Join(wt, "new.rs"), "") },
		"main's toolchain moved": func(r *repo, _ string) {
			put(t, filepath.Join(r.main, "rust-toolchain.toml"), "[toolchain]\nchannel = \"2\"\n")
			r.git(r.main, "commit", "-qam", "bump")
		},
		"the app only came with the clone": func(_ *repo, wt string) {
			print := filepath.Join(wt, "target/debug/build/app/aaaaaaaaaaaaaaaa/fingerprint/lib-app")
			old := time.Now().Add(-time.Hour)
			if err := os.Chtimes(print, old, old); err != nil {
				t.Fatal(err)
			}
		},
		"the app didn't compile": func(_ *repo, wt string) {
			put(t, filepath.Join(wt, "target/debug/build/app/aaaaaaaaaaaaaaaa/fingerprint/lib-app"), "")
			later := time.Now().Add(time.Minute)
			_ = os.Chtimes(filepath.Join(wt, "target/debug/build/app/aaaaaaaaaaaaaaaa/fingerprint/lib-app"), later, later)
		},
		"still warming": func(_ *repo, wt string) { put(t, filepath.Join(wt, ".warming-worktree"), "pid=1\n") },
		"a cargo is building": func(_ *repo, wt string) {
			unlock, ok, err := lockFile(filepath.Join(wt, "target/debug/.cargo-lock"), false, 0)
			if err != nil || !ok {
				t.Fatal(ok, err)
			}
			t.Cleanup(unlock)
		},
	}
	for name, spoil := range cases {
		t.Run(name, func(t *testing.T) {
			r := newFakeRepo(t)
			wt := r.built("w1", hashA)
			spoil(r, wt)
			if taken, err := r.s.Take(wt); !isDeclined(err) {
				t.Errorf("took %q (%v), want it declined", taken, err)
			}
			if _, err := os.Stat(filepath.Join(wt, "target", "debug", "build", "third", hashA)); err != nil {
				t.Errorf("a declined target/ was touched: %v", err)
			}
		})
	}

	r := newFakeRepo(t)
	wt := r.built("w1", hashA)
	put(t, filepath.Join(wt, "src.rs"), "fn b() {}\n")
	r.git(wt, "commit", "-qam", "edit")
	r.git(r.main, "merge", "-q", "--ff-only", "worktree-w1")
	put(t, filepath.Join(r.main, "src.rs"), "fn c() {}\n")
	r.git(r.main, "commit", "-qam", "main moves on")
	if _, err := r.s.Take(wt); err != nil {
		t.Errorf("a landed worktree was declined: %v", err)
	}
}

// `main` moves its lockfile several times a day, so a worktree usually lands under an older one.
func TestAnOlderLockfileSeedsUnlessANewerSeedIsInPlace(t *testing.T) {
	r := newFakeRepo(t)
	older, alsoOlder := r.built("w1", hashA), r.built("w2", hashB)
	put(t, filepath.Join(r.main, "Cargo.lock"), fakeLock+"\n[[package]]\nname = \"more\"\nversion = \"1.0.0\"\n")
	r.git(r.main, "commit", "-qam", "bump")
	newer := r.built("w3", hashB)

	r.mustLand(older)
	if got := r.seedUnits(); !slices.Equal(got, []string{"third/" + hashA}) {
		t.Fatalf("the older lockfile's worktree didn't seed: %v", got)
	}
	r.mustLand(newer)
	if _, err := r.land(alsoOlder); !isDeclined(err) {
		t.Errorf("a seed from an older lockfile replaced a newer one: %v", err)
	}
}

func TestTheSeedHoldsOnlyFinishedThirdPartyUnits(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.built("w1", hashA)
	r.unit(wt, "from-git", hashA, "")
	r.unit(wt, "patched", hashA, "a registry name that's a path package here")
	r.unit(wt, "gone-crate", hashA, "not in the lockfile")
	// Cargo empties the fingerprint before a rebuild, and a unit it never finished has none.
	put(t, filepath.Join(r.unit(wt, "third", hashB, ""), "fingerprint", "lib-third"), "")
	put(t, filepath.Join(wt, "target/debug/build/third/00000000000000c3/out/half.o"), "x")
	// A build script that names a file of the checkout itself, outside target/.
	tied := r.unit(wt, "third", "00000000000000d4", "")
	put(t, filepath.Join(tied, "run", "stdout"), "cargo::metadata=x="+wt+"/apps/file\n")
	// The same path in a line cargo ignores ties it to nothing.
	chatty := r.unit(wt, "third", "00000000000000e5", "")
	put(t, filepath.Join(chatty, "run", "stdout"), "PATH = "+wt+"/node_modules/.bin\n")
	for _, stray := range []string{"debug/app", "debug/libapp.rlib", "debug/incremental/app-1/x", "debug/deps/x", "nextest/x", ".bindings-fresh-marker"} {
		put(t, filepath.Join(wt, "target", stray), "ours")
	}
	r.mustLand(wt)
	if got := r.seedUnits(); !slices.Equal(got, []string{"from-git/" + hashA, "third/" + hashA, "third/00000000000000e5"}) {
		t.Errorf("the seed holds %v", got)
	}
	err := filepath.WalkDir(filepath.Join(r.s.current(), "target"), func(path string, d os.DirEntry, err error) error {
		if err == nil && !d.IsDir() {
			if content, _ := os.ReadFile(path); string(content) == "ours" {
				t.Errorf("%s is ours", path)
			}
		}
		return err
	})
	if err != nil {
		t.Error(err)
	}
	r.wantStore("current")
}

func TestARefusedTeardownGetsItsTargetBack(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.built("w1", hashA)
	taken, err := r.s.Take(wt)
	if err != nil {
		t.Fatal(err)
	}
	if err := r.s.GiveBack(taken, wt); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(wt, "target/debug/build/app/aaaaaaaaaaaaaaaa/out/lib.rlib")); err != nil {
		t.Error(err)
	}
	r.wantStore()
	if err := r.s.GiveBack(filepath.Join(r.main, "src.rs"), wt); err == nil {
		t.Error("gave back something that was never taken")
	}
}

func TestASwapWaitsForACloneReadingTheOldSeed(t *testing.T) {
	r := newFakeRepo(t)
	r.mustLand(r.built("w1", hashA))
	reading, ok, err := lockFile(r.s.swapLock(), true, 0)
	if err != nil || !ok {
		t.Fatal(ok, err)
	}
	wt := r.built("w2", hashB)
	done := make(chan error, 1)
	go func() { _, err := r.land(wt); done <- err }()
	select {
	case err := <-done:
		t.Fatalf("swapped under a reader (%v)", err)
	case <-time.After(500 * time.Millisecond):
	}
	if got := r.seedUnits(); !slices.Equal(got, []string{"third/" + hashA}) {
		t.Errorf("the reader's seed changed to %v", got)
	}
	reading()
	if err := <-done; err != nil {
		t.Fatal(err)
	}
	if got := r.seedUnits(); !slices.Equal(got, []string{"third/" + hashB}) {
		t.Errorf("after the swap the seed holds %v", got)
	}
}

// Clones racing teardowns: each clone is one whole seed, and one seed is left.
func TestClonesRacingTeardownsGetOneWholeSeed(t *testing.T) {
	if runtime.GOOS != "darwin" {
		t.Skip("needs APFS clones")
	}
	r := newFakeRepo(t)
	const rounds, unitsEach = 6, 40
	worktree := func(i int) string {
		wt := r.built(fmt.Sprintf("s%d", i), hashA)
		for u := range unitsEach {
			r.unit(wt, "third", fmt.Sprintf("%014x%02x", i+1, u), fmt.Sprint(i))
		}
		return wt
	}
	r.mustLand(worktree(0))
	var taken, fresh []string
	for i := 1; i <= rounds; i++ {
		wt := worktree(i)
		path, err := r.s.Take(wt)
		if err != nil {
			t.Fatal(err)
		}
		r.git(r.main, "worktree", "remove", "--force", wt)
		taken = append(taken, path)
		fresh = append(fresh, r.worktree(fmt.Sprintf("n%d", i)))
	}
	var wg sync.WaitGroup
	for i := range rounds {
		wg.Go(func() {
			if _, err := r.s.Keep(taken[i]); err != nil {
				t.Errorf("keep %d: %v", i, err)
			}
		})
		wg.Go(func() {
			time.Sleep(time.Duration(i) * 5 * time.Millisecond)
			if _, err := r.s.Clone(fresh[i], fresh[i]+".staging"); err != nil {
				t.Errorf("clone %d: %v", i, err)
			}
		})
	}
	wg.Wait()
	for _, wt := range fresh {
		libs, _ := filepath.Glob(filepath.Join(wt, "target/debug/build/third/*/out/lib.rlib"))
		contents := map[string]bool{}
		for _, lib := range libs {
			if filepath.Base(filepath.Dir(filepath.Dir(lib))) != hashA {
				content, _ := os.ReadFile(lib)
				contents[string(content)] = true
			}
		}
		if len(libs) != unitsEach+1 || len(contents) != 1 {
			t.Errorf("%s got %d units from %d seeds", filepath.Base(wt), len(libs), len(contents))
		}
	}
	r.wantStore("current")
}

func TestAWorseTargetDoesNotReplaceTheSeed(t *testing.T) {
	r := newFakeRepo(t)
	first := r.built("w1", hashA)
	r.unit(first, "from-git", hashA, "")
	r.mustLand(first)

	if _, err := r.land(r.built("w2", hashB)); !isDeclined(err) {
		t.Errorf("a target/ that covers half as much: %v, want it declined", err)
	}
	same := r.built("w3", hashA)
	r.unit(same, "from-git", hashA, "")
	if _, err := r.land(same); !isDeclined(err) {
		t.Errorf("a target/ with nothing new: %v, want it declined", err)
	}
	newer := r.built("w4", hashB)
	r.unit(newer, "from-git", hashA, "")
	r.mustLand(newer)
	r.s.now = func() time.Time { return time.Now().Add(staleAfter + time.Hour) }
	r.mustLand(r.built("w5", hashA))
	r.wantStore("current")
}

func TestDiskLimits(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.built("w1", hashA)
	aged(t, r.unit(wt, "third", hashB, strings.Repeat("x", 5000)), 10*time.Hour, false)
	recorded(t, wt, map[string]time.Duration{"third/" + hashB: 9 * time.Hour})
	r.s.MaxBytes = 4000
	r.mustLand(wt)
	if got := r.seedUnits(); !slices.Equal(got, []string{"third/" + hashA}) {
		t.Errorf("over the cap the seed holds %v; want the longest unused unit gone", got)
	}

	r.s.free = func(string) (int64, error) { return r.s.MinFree - 1, nil }
	r.s.MaxBytes = 1e9
	if _, err := r.land(r.built("w2", hashB)); !isDeclined(err) {
		t.Errorf("kept a seed on a full disk: %v", err)
	}
	if msg, err := r.s.DropIfTight(); err != nil || msg == "" {
		t.Errorf("DropIfTight: %q, %v", msg, err)
	}
	r.wantStore()
}

func TestLeftoversOfStoppedRunsGo(t *testing.T) {
	r := newFakeRepo(t)
	fresh := fmt.Sprintf("%s%d-1", incomingPrefix, time.Now().Unix())
	for _, name := range []string{"next-1-1", "old-1-1", incomingPrefix + "1000-1", fresh} {
		put(t, filepath.Join(r.s.store(), name, "target", "x"), "")
	}
	r.mustLand(r.built("w1", hashA))
	r.wantStore("current", fresh)
}

func TestNoSeedOrAnotherToolchainFallsBack(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.worktree("n1")
	if _, err := r.s.Clone(wt, wt+".staging"); !isDeclined(err) {
		t.Errorf("cloned a seed that isn't there: %v", err)
	}
	r.mustLand(r.built("w1", hashA))
	put(t, filepath.Join(wt, "rust-toolchain.toml"), "[toolchain]\nchannel = \"2\"\n")
	if _, err := r.s.Clone(wt, wt+".staging"); !isDeclined(err) {
		t.Errorf("cloned another toolchain's seed: %v", err)
	}
	if _, err := os.Stat(filepath.Join(wt, "target")); err == nil {
		t.Error("a declined clone left a target/")
	}
}

func TestAnEarlyBuildsTargetStays(t *testing.T) {
	r := newFakeRepo(t)
	r.mustLand(r.built("w1", hashA))
	wt := r.worktree("n1")
	put(t, filepath.Join(wt, "target", "mine"), "")
	r.clone(wt)
	if entries, _ := os.ReadDir(filepath.Join(wt, "target")); len(entries) != 1 {
		t.Errorf("the early target/ now holds %d entries", len(entries))
	}
}

// aged gives a unit a build time, and a last read of its fingerprint: after the build when
// `read`, before it when a prune armed it and nothing asked for it since.
func aged(t *testing.T, unit string, built time.Duration, read bool) {
	t.Helper()
	mtime := time.Now().Add(-built)
	atime := mtime.Add(-time.Second)
	if read {
		atime = mtime.Add(time.Minute)
	}
	stem, _ := filepath.Glob(filepath.Join(unit, "fingerprint", "lib-*[^n]"))
	if len(stem) != 1 {
		t.Fatalf("%s has %d fingerprints", unit, len(stem))
	}
	if err := os.Chtimes(stem[0], atime, mtime); err != nil {
		t.Fatal(err)
	}
}

// recorded writes the prune's record: each unit last seen in use that long ago. Fresh, as
// after a check run's own pass, so an ordinary pass would leave the dir alone.
func recorded(t *testing.T, wt string, uses map[string]time.Duration) {
	t.Helper()
	var records []string
	for id, ago := range uses {
		records = append(records, fmt.Sprintf("%q:{\"used\":%q}", id, time.Now().Add(-ago).Format(time.RFC3339)))
	}
	put(t, filepath.Join(wt, "target/debug", targetprune.StateFile), "{"+strings.Join(records, ",")+"}")
}

// The prune passes at most once an hour, so what the last lanes used is only in the access
// times. Missing that evicted 471 units `rustdoc` had read minutes before the teardown.
func TestOverTheCapWhatTheLastLanesUsedStays(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.worktree("w1")
	r.unit(wt, "app", "aaaaaaaaaaaaaaaa", "ours")
	big := strings.Repeat("x", 5000)
	aged(t, r.unit(wt, "third", hashA, big), 9*24*time.Hour, true)
	aged(t, r.unit(wt, "from-git", hashB, big), 2*time.Hour, false)
	recorded(t, wt, map[string]time.Duration{"third/" + hashA: 9 * time.Hour, "from-git/" + hashB: time.Hour})
	r.s.MaxBytes = 8000
	r.mustLand(wt)
	if got := r.seedUnits(); !slices.Equal(got, []string{"third/" + hashA}) {
		t.Errorf("the seed holds %v; want the unit a lane just read", got)
	}
}

func TestOverTheCapSupersededUnitsGoFirst(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.worktree("w1")
	r.unit(wt, "app", "aaaaaaaaaaaaaaaa", "ours")
	big := strings.Repeat("x", 5000)
	const older, stale = "00000000000000c3", "00000000000000d4"
	// Two versions of one crate share a role, and the lanes read both.
	aged(t, r.unit(wt, "third", hashA, big), 9*24*time.Hour, true)
	aged(t, r.unit(wt, "third", hashB, big), 8*24*time.Hour, true)
	// Older generations: one unused for longer, one whose last use looks the same.
	aged(t, r.unit(wt, "third", stale, big), time.Hour, false)
	aged(t, r.unit(wt, "from-git", older, big), 7*24*time.Hour, false)
	aged(t, r.unit(wt, "from-git", hashB, big), 6*24*time.Hour, false)
	recorded(t, wt, map[string]time.Duration{
		"third/" + hashA: 9 * time.Hour, "third/" + hashB: 9 * time.Hour, "third/" + stale: 30 * time.Minute,
		"from-git/" + older: 20 * time.Hour, "from-git/" + hashB: 20 * time.Hour,
	})
	r.s.MaxBytes = 3 * 5400
	r.mustLand(wt)
	if got := r.seedUnits(); !slices.Equal(got, []string{"from-git/" + hashB, "third/" + hashA, "third/" + hashB}) {
		t.Errorf("the seed holds %v; want both live versions and the newest of the idle crate", got)
	}
}

// When the uses tell nothing apart, an older build of a role is the better guess than the
// only unit of one, however old that is.
func TestOverTheCapWithEqualUsesAnOlderBuildGoesFirst(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.worktree("w1")
	r.unit(wt, "app", "aaaaaaaaaaaaaaaa", "ours")
	big := strings.Repeat("x", 5000)
	aged(t, r.unit(wt, "from-git", hashA, big), 30*24*time.Hour, true)
	aged(t, r.unit(wt, "third", hashA, big), 9*24*time.Hour, true)
	aged(t, r.unit(wt, "third", hashB, big), 8*24*time.Hour, true)
	r.s.MaxBytes = 2 * 5400
	r.mustLand(wt)
	if got := r.seedUnits(); !slices.Equal(got, []string{"from-git/" + hashA, "third/" + hashB}) {
		t.Errorf("the seed holds %v; want the newest build of each", got)
	}
}

// Making a seed must not count as using its units, or no later prune could tell the
// superseded ones, and the cap would pick its victims blind.
func TestTheSeedsUnitsLookUnused(t *testing.T) {
	r := newFakeRepo(t)
	wt := r.built("w1", hashA)
	script := r.unit(wt, "from-git", hashB, "")
	put(t, filepath.Join(script, "run", "stdout"), "")
	for _, unit := range []string{filepath.Join(wt, "target/debug/build/third", hashA), script} {
		aged(t, unit, time.Hour, true)
	}
	r.mustLand(wt)
	seed := filepath.Join(r.s.current(), "target")
	later := time.Now().Add(time.Hour)
	targetprune.RunNow(seed, later)
	uses := targetprune.LastUses(filepath.Join(seed, "debug"))
	if len(uses) < 2 {
		t.Fatalf("the prune knows of %d units", len(uses))
	}
	for id, used := range uses {
		if !used.Before(later) {
			t.Errorf("%s looks used since the seed was made", id)
		}
	}
}
