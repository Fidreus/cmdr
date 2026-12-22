package targetprune

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

const day = 24 * time.Hour

// fakeTarget is a target dir holding one `debug/` profile dir.
type fakeTarget struct {
	t    *testing.T
	root string
	now  time.Time
}

func newFakeTarget(t *testing.T) *fakeTarget {
	f := &fakeTarget{t: t, root: t.TempDir(), now: time.Now().Add(-365 * day)}
	if !readsMoveAccessTime(f.root) {
		t.Skip("this volume doesn't record reads")
	}
	f.write("debug/.cargo-lock", "")
	f.write("debug/.cargo-build-lock", "")
	return f
}

func (f *fakeTarget) path(rel string) string { return filepath.Join(f.root, filepath.FromSlash(rel)) }

func (f *fakeTarget) write(rel, content string) {
	f.t.Helper()
	path := f.path(rel)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		f.t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		f.t.Fatal(err)
	}
	if err := os.Chtimes(path, f.now, f.now); err != nil {
		f.t.Fatal(err)
	}
}

// unit builds `build/<pkg>/<hash>`: the layout cargo 1.100 writes.
func (f *fakeTarget) unit(pkg, hash, features string) string {
	dir := "debug/build/" + pkg + "/" + hash
	f.write(dir+"/fingerprint/lib-"+pkg, "0123456789abcdef")
	f.write(dir+"/fingerprint/lib-"+pkg+".json", fmt.Sprintf(`{"profile":18446744073709551615,"compile_kind":0,"features":%q}`, features))
	f.write(dir+"/out/lib"+pkg+".rlib", "rlib")
	return dir
}

// use is cargo judging a unit fresh.
func (f *fakeTarget) use(unitDir string) {
	f.t.Helper()
	files, _ := filepath.Glob(f.path(unitDir) + "/fingerprint/lib-*")
	for _, file := range files {
		if !strings.HasSuffix(file, ".json") {
			if _, err := os.ReadFile(file); err != nil {
				f.t.Fatal(err)
			}
		}
	}
}

func (f *fakeTarget) prune() Result {
	f.t.Helper()
	res := Run(f.root, f.now, false)
	if len(res.Problems)+len(res.Busy) > 0 {
		f.t.Fatalf("prune: %+v", res)
	}
	return res
}

func (f *fakeTarget) has(rel string) bool {
	_, err := os.Stat(f.path(rel))
	return err == nil
}

func TestRunDropsAUnitItsReplacementOutlived(t *testing.T) {
	f := newFakeTarget(t)
	old := f.unit("app", "00000000000000aa", "[]")
	current := f.unit("app", "00000000000000bb", "[]")

	// The first pass knows nobody's last use, so nothing may go, however old it is.
	f.now = f.now.Add(100 * day)
	if res := f.prune(); res.Units != 0 {
		t.Fatalf("the first pass removed %d units it knew nothing about", res.Units)
	}
	f.now = f.now.Add(3 * day)
	f.use(current)
	if res := f.prune(); res.Units != 0 {
		t.Fatalf("removed a unit %v into the %v window", 3*day, UnusedWindow)
	}
	f.now = f.now.Add(2 * day)
	f.use(current)
	if res := f.prune(); res.Units != 1 || f.has(old) || !f.has(current) {
		t.Fatalf("result %+v, old there %v, current there %v; want the old one gone", res, f.has(old), f.has(current))
	}
}

// The three ways a live unit can look idle.
func TestRunKeepsLiveUnits(t *testing.T) {
	t.Run("two generations both in use", func(t *testing.T) {
		f := newFakeTarget(t)
		a, b := f.unit("syn", "00000000000000aa", "[]"), f.unit("syn", "00000000000000bb", "[]")
		for range 5 {
			f.prune()
			f.now = f.now.Add(3 * day)
			f.use(a)
			f.use(b)
		}
		if f.prune(); !f.has(a) || !f.has(b) {
			t.Error("a unit cargo keeps reading was removed")
		}
	})
	t.Run("a checkout nobody built in for months", func(t *testing.T) {
		f := newFakeTarget(t)
		a, b := f.unit("app", "00000000000000aa", "[]"), f.unit("dep", "00000000000000bb", "[]")
		f.prune()
		f.now = f.now.Add(200 * day)
		f.use(a) // one lane runs, and the other's units have no replacement
		if f.prune(); !f.has(a) || !f.has(b) {
			t.Error("idle time alone removed a unit nothing replaced")
		}
	})
	t.Run("another feature set of the same crate", func(t *testing.T) {
		f := newFakeTarget(t)
		a, b := f.unit("app", "00000000000000aa", "[]"), f.unit("app", "00000000000000bb", `["virtual-mtp"]`)
		f.prune()
		f.now = f.now.Add(30 * day)
		f.use(a)
		if f.prune(); !f.has(b) {
			t.Error("the other lane's build was removed")
		}
	})
}

func TestRunLeavesWhatItCantRead(t *testing.T) {
	f := newFakeTarget(t)
	f.unit("app", "00000000000000aa", "[]")
	noRole := f.unit("app", "00000000000000bb", "[]")
	f.write(noRole+"/fingerprint/lib-app.json", `{"something":"else"}`)
	f.write("debug/build/app/README", "not a unit")
	f.prune()
	f.now = f.now.Add(30 * day)
	f.use("debug/build/app/00000000000000aa")
	f.prune()
	if !f.has(noRole) || !f.has("debug/build/app/README") {
		t.Error("removed something it couldn't identify")
	}
}

// A unit whose build never finished has no fingerprint, so cargo can't reuse it.
func TestRunDropsAnInterruptedUnitOnceItsOld(t *testing.T) {
	f := newFakeTarget(t)
	dead := "debug/build/app/00000000000000aa"
	f.write(dead+"/out/x.o", "x")
	if err := os.Chtimes(f.path(dead+"/out"), f.now, f.now); err != nil {
		t.Fatal(err)
	}
	if f.prune(); !f.has(dead) {
		t.Fatal("removed a build that may still be resumed")
	}
	f.now = f.now.Add(5 * day)
	if f.prune(); f.has(dead) {
		t.Error("kept a unit no cargo can reuse")
	}
}

func TestRunDropsOldLayoutLeftovers(t *testing.T) {
	f := newFakeTarget(t)
	f.write("debug/deps/libapp-00000000000000aa.rlib", "x")
	f.write("debug/examples/bench-00000000000000aa.d", "x")
	f.write("debug/examples/bench", "x")
	f.now = f.now.Add(2 * day)
	if res := f.prune(); res.Legacy != 2 || !f.has("debug/examples/bench") {
		t.Errorf("result %+v; want both hashed leftovers gone and the current example kept", res)
	}

	f.write("debug/deps/libapp-00000000000000aa.rlib", "x")
	f.write("debug/.fingerprint/app-00000000000000aa/lib-app", "x")
	f.now = f.now.Add(2 * day)
	if res := f.prune(); res.Legacy != 0 {
		t.Error("removed an old-layout artifact an older cargo can still use")
	}
}

func TestRunDropsSupersededObjectsInAUnit(t *testing.T) {
	f := newFakeTarget(t)
	dir := f.unit("app", "00000000000000aa", "[]")
	f.write(dir+"/out/app.cgu1.gen1.rcgu.o", "x")
	f.now = f.now.Add(time.Hour)
	f.write(dir+"/out/app.cgu1.gen2.rcgu.o", "x")
	f.now = f.now.Add(time.Hour)
	if res := f.prune(); res.Objects != 1 || !f.has(dir+"/out/app.cgu1.gen2.rcgu.o") {
		t.Errorf("result %+v; want the superseded generation gone and the live one kept", res)
	}
}

func TestDryRunChangesNothing(t *testing.T) {
	f := newFakeTarget(t)
	f.write("debug/deps/libapp-00000000000000aa.rlib", "x")
	f.now = f.now.Add(2 * day)
	if res := Run(f.root, f.now, true); res.Legacy != 1 {
		t.Errorf("result %+v; want the leftover reported", res)
	}
	if !f.has("debug/deps/libapp-00000000000000aa.rlib") || f.has("debug/"+stateFile) {
		t.Error("a dry run wrote or deleted something")
	}
}

// A pass stats the whole tree, so a second one right after skips it, and a rebuilt unit is
// read afresh however settled the last pass found it.
func TestRunPassesAtMostHourlyAndSeesARebuild(t *testing.T) {
	f := newFakeTarget(t)
	dir := f.unit("app", "00000000000000aa", "[]")
	f.write(dir+"/out/app.cgu1.gen1.rcgu.o", "x")
	f.prune()

	f.now = f.now.Add(30 * time.Minute)
	f.unit("app", "00000000000000aa", "[]") // a rebuild rewrites the fingerprint
	f.write(dir+"/out/app.cgu1.gen2.rcgu.o", "x")
	f.now = f.now.Add(20 * time.Minute)
	if res := f.prune(); !res.Empty() {
		t.Errorf("result %+v; want no second pass within the hour", res)
	}
	f.now = f.now.Add(time.Hour)
	if res := f.prune(); res.Objects != 1 || f.has(dir+"/out/app.cgu1.gen1.rcgu.o") {
		t.Errorf("result %+v; want the generation the rebuild replaced gone", res)
	}
}

func TestRunSkipsADirCargoHolds(t *testing.T) {
	f := newFakeTarget(t)
	f.write("debug/deps/libapp-00000000000000aa.rlib", "x")
	f.now = f.now.Add(2 * day)
	unlock, free, err := tryLock(f.path("debug/.cargo-build-lock"))
	if err != nil || !free {
		t.Fatal(free, err)
	}
	if res := Run(f.root, f.now, false); len(res.Busy) != 1 || !res.Empty() {
		t.Errorf("result %+v; want the dir left alone", res)
	}
	unlock()
	if res := Run(f.root, f.now, false); res.Legacy != 1 {
		t.Errorf("result %+v; want the prune once cargo is done", res)
	}
}

// tinyCrate is a real cargo project: a lib, a bin, and a build script.
type tinyCrate struct {
	t   *testing.T
	dir string
}

func newTinyCrate(t *testing.T) tinyCrate {
	t.Helper()
	if _, err := exec.LookPath("cargo"); err != nil {
		t.Skip("needs cargo")
	}
	toolchain, err := os.ReadFile("../../../rust-toolchain.toml")
	if err != nil {
		t.Fatal(err)
	}
	c := tinyCrate{t: t, dir: t.TempDir()}
	c.put("rust-toolchain.toml", string(toolchain))
	c.put("src/lib.rs", "pub fn f() {}\n")
	c.put("src/main.rs", "fn main() { tiny::f() }\n")
	c.put("build.rs", "fn main() {}\n")
	c.setVersion("0.1.0")
	return c
}

func (c tinyCrate) put(rel, content string) {
	c.t.Helper()
	path := filepath.Join(c.dir, rel)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		c.t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		c.t.Fatal(err)
	}
}

// setVersion mints a new generation of every unit, as a dependency bump does.
func (c tinyCrate) setVersion(version string) {
	c.t.Helper()
	c.put("Cargo.toml", "[package]\nname = \"tiny\"\nversion = \""+version+"\"\nedition = \"2021\"\n[workspace]\n")
}

func (c tinyCrate) target() string { return filepath.Join(c.dir, "target") }

func (c tinyCrate) build() string {
	c.t.Helper()
	cmd := exec.Command("cargo", "test", "--no-run", "--offline", "-v")
	cmd.Dir = c.dir
	// ❗ Never let rustup install the pinned toolchain here: two installs at once corrupt each
	// other (`noAutoInstall` in `targetsweep`'s layout test has the story). Without it this
	// skips, unless the run says it must be there.
	cmd.Env = append(os.Environ(), "CARGO_TARGET_DIR="+c.target(), "RUSTUP_AUTO_INSTALL=0")
	out, err := cmd.CombinedOutput()
	if err != nil {
		giveUp := c.t.Skipf
		if os.Getenv("CMDR_REQUIRE_LAYOUT_PIN") == "1" {
			giveUp = c.t.Fatalf
		}
		giveUp("the pinned toolchain can't build here: %v\n%s", err, out)
	}
	return string(out)
}

func (c tinyCrate) units() []unit {
	c.t.Helper()
	units, err := readUnits(filepath.Join(c.target(), "debug"), nil)
	if err != nil {
		c.t.Fatal(err)
	}
	return units
}

// The assumptions the prune makes about cargo, against the pinned toolchain itself. A build
// that finds everything fresh still reads every unit's fingerprint, so a live unit shows.
func TestCargoReadsTheFingerprintOfEveryLiveUnit(t *testing.T) {
	c := newTinyCrate(t)
	c.build()
	if n := len(c.units()); n < 4 {
		t.Fatalf("found %d units; want the build script (built and run), the lib, and the tests", n)
	}
	Run(c.target(), time.Now(), false)
	for _, u := range c.units() {
		if u.fingerprint == "" {
			t.Errorf("%s has no fingerprint this can read; cargo's layout changed", u.id)
		}
		if u.atime.After(u.mtime) {
			t.Errorf("the pass left %s looking used", u.id)
		}
	}
	c.build()
	for _, u := range c.units() {
		if !u.atime.After(u.mtime) {
			t.Errorf("a fresh build didn't read %s's fingerprint, so a live unit would look unused", u.id)
		}
	}
}

// A replaced generation goes, and what's left builds nothing.
func TestAPrunedTargetIsStillFreshToCargo(t *testing.T) {
	c := newTinyCrate(t)
	c.build()
	old := c.units()
	c.setVersion("0.2.0")
	c.build()
	Run(c.target(), time.Now().Add(2*time.Hour), false)
	c.build()
	res := Run(c.target(), time.Now().Add(5*day), false)
	if res.Units != len(old) {
		t.Errorf("removed %d units, want the %d of the old generation", res.Units, len(old))
	}
	for _, u := range old {
		if _, err := os.Stat(u.path); err == nil {
			t.Errorf("%s belongs to the replaced generation and is still there", u.id)
		}
	}
	if out := c.build(); strings.Contains(out, "Compiling") || strings.Contains(out, "Running `") {
		t.Errorf("the build after a prune wasn't fresh:\n%s", out)
	}
}
