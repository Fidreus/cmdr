package checks

import (
	"errors"
	"path/filepath"
	"strings"
	"testing"
)

func lockWith(packages ...string) string {
	return "version = 4\n\n" + strings.Join(packages, "\n")
}

func registryPkg(name, version string) string {
	return "[[package]]\nname = \"" + name + "\"\nversion = \"" + version + "\"\n" +
		"source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
}

func pathPkg(name, version string, deps ...string) string {
	pkg := "[[package]]\nname = \"" + name + "\"\nversion = \"" + version + "\"\n"
	if len(deps) > 0 {
		pkg += "dependencies = [\"" + strings.Join(deps, "\", \"") + "\"]\n"
	}
	return pkg
}

// fuzzTestRepo is a temp repo with a workspace of the given members (directory name →
// the manifest's body after `[package]`), and no lockfiles yet.
func fuzzTestRepo(t *testing.T, members map[string]string) string {
	t.Helper()
	root := t.TempDir()
	globs := "[]"
	if len(members) > 0 {
		globs = "[\"crates/*\"]"
	}
	mustWrite(t, filepath.Join(root, "Cargo.toml"), "[workspace]\nmembers = "+globs+"\n")
	for name, body := range members {
		mustWrite(t, filepath.Join(root, "crates", name, "Cargo.toml"),
			"[package]\nname = \""+name+"\"\nversion = \"0.0.0\"\n\n"+body)
	}
	return root
}

// runFuzzLockInStepOn runs the check as CI does, which only reports; the local auto-fix has
// its own tests at the end.
func runFuzzLockInStepOn(t *testing.T, rootLock, fuzzLock string) (CheckResult, error) {
	t.Helper()
	root := fuzzTestRepo(t, nil)
	mustWrite(t, filepath.Join(root, "Cargo.lock"), rootLock)
	if fuzzLock != "" {
		mustWrite(t, filepath.Join(root, "fuzz", "Cargo.lock"), fuzzLock)
	}
	return RunFuzzLockInStep(&CheckContext{CI: true, RootDir: root})
}

func TestFuzzLockInStep_PassesWhenSharedCratesMatch(t *testing.T) {
	result, err := runFuzzLockInStepOn(t,
		lockWith(registryPkg("twox-hash", "2.1.5"), registryPkg("serde", "1.0.228"), pathPkg("cmdr-adb", "0.1.0")),
		lockWith(registryPkg("twox-hash", "2.1.5"), pathPkg("cmdr-adb", "0.1.0"), registryPkg("libfuzzer-sys", "0.4.10")))
	if err != nil {
		t.Fatalf("every shared crate matches, so this should pass, got: %s", err.Error())
	}
	if !strings.Contains(result.Message, "2 shared crates") {
		t.Errorf("the success line should count the shared crates, got: %s", result.Message)
	}
}

// The regression the check exists for: `fuzz/Cargo.lock` kept `twox-hash` 2.1.2
// while the root moved to 2.1.5, and the lane panicked on a bug the app never had.
func TestFuzzLockInStep_FailsWhenTheFuzzLockLags(t *testing.T) {
	_, err := runFuzzLockInStepOn(t,
		lockWith(registryPkg("twox-hash", "2.1.5")),
		lockWith(registryPkg("twox-hash", "2.1.2")))
	if err == nil {
		t.Fatal("expected a failure for a lagging fuzz lock, got success")
	}
	for _, want := range []string{"twox-hash", "2.1.2", "2.1.5", "cargo update -p twox-hash --precise 2.1.5", "fuzz/"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("expected the failure to mention %q, got: %s", want, err.Error())
		}
	}
}

// Ahead is as wrong as behind: the lane then fuzzes code the app doesn't ship.
func TestFuzzLockInStep_FailsWhenTheFuzzLockIsAhead(t *testing.T) {
	_, err := runFuzzLockInStepOn(t,
		lockWith(registryPkg("serde", "1.0.220")),
		lockWith(registryPkg("serde", "1.0.228")))
	if err == nil {
		t.Fatal("expected a failure for a fuzz lock ahead of the root, got success")
	}
}

// A crate can legitimately resolve on two semver lines at once (`zip` 4 and 9). Each
// line is compared on its own, and a line only one lock has is nobody's business:
// the fuzz crate's own dependencies (or the app's that no target links) pull it.
func TestFuzzLockInStep_ComparesEachSemverLineOnItsOwn(t *testing.T) {
	root := lockWith(registryPkg("zip", "4.6.1"), pathPkg("zip", "9.2.0"), registryPkg("rand", "0.9.2"))
	inStep := lockWith(pathPkg("zip", "9.2.0"), registryPkg("rand", "0.8.5"))
	if _, err := runFuzzLockInStepOn(t, root, inStep); err != nil {
		t.Fatalf("zip 9 matches and rand 0.8 is a line the root doesn't have, got: %s", err.Error())
	}

	lagging := lockWith(registryPkg("zip", "4.6.0"), pathPkg("zip", "9.2.0"))
	_, err := runFuzzLockInStepOn(t, root, lagging)
	if err == nil {
		t.Fatal("expected a failure for zip 4.6.0 against the root's 4.6.1, got success")
	}
	// With two copies in the fuzz lock, a bare `-p zip` is ambiguous to cargo.
	if !strings.Contains(err.Error(), "cargo update -p zip@4.6.0 --precise 4.6.1") {
		t.Errorf("expected a disambiguated fix command, got: %s", err.Error())
	}
	if strings.Contains(err.Error(), "9.2.0") {
		t.Errorf("the matching zip 9 line shouldn't be reported, got: %s", err.Error())
	}
}

func TestFuzzLockInStep_ReportsEveryMismatch(t *testing.T) {
	_, err := runFuzzLockInStepOn(t,
		lockWith(registryPkg("twox-hash", "2.1.5"), registryPkg("lz4_flex", "0.11.5")),
		lockWith(registryPkg("twox-hash", "2.1.2"), registryPkg("lz4_flex", "0.11.3")))
	if err == nil {
		t.Fatal("expected a failure, got success")
	}
	for _, want := range []string{"twox-hash", "lz4_flex"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("expected every mismatch listed, missing %q in: %s", want, err.Error())
		}
	}
}

func TestFuzzLockInStep_SkipsWithoutAFuzzLock(t *testing.T) {
	result, err := runFuzzLockInStepOn(t, lockWith(registryPkg("serde", "1.0.228")), "")
	if err != nil {
		t.Fatalf("no fuzz lock means nothing to compare, got: %s", err.Error())
	}
	if result.Code != ResultSkipped {
		t.Errorf("expected a skip, got code %v: %s", result.Code, result.Message)
	}
}

// A local run brings the fuzz lock in step itself, one `cargo update --precise` per drift, so
// the Renovate finisher (`.github/workflows/renovate-finisher.yml`) and a human both get the
// fix without copying commands out of the failure.
func TestFuzzLockInStep_LocalRunUpdatesEachDriftedCrate(t *testing.T) {
	root := fuzzTestRepo(t, nil)
	rootLock := lockWith(registryPkg("twox-hash", "2.1.5"), registryPkg("zip", "4.6.1"), pathPkg("zip", "9.2.0"))
	mustWrite(t, filepath.Join(root, "Cargo.lock"), rootLock)
	mustWrite(t, filepath.Join(root, "fuzz", "Cargo.lock"),
		lockWith(registryPkg("twox-hash", "2.1.2"), registryPkg("zip", "4.6.0"), pathPkg("zip", "9.2.0")))

	var calls []string
	stubFuzzLockUpdate(t, func(u fuzzLockUpdateArgs) error {
		calls = append(calls, u.Spec+" "+u.Version)
		if u.FuzzDir != filepath.Join(root, "fuzz") {
			t.Errorf("expected cargo to run in the fuzz dir, got %s", u.FuzzDir)
		}
		mustWrite(t, filepath.Join(u.FuzzDir, "Cargo.lock"), rootLock) // what cargo would leave
		return nil
	})

	result, err := RunFuzzLockInStep(&CheckContext{RootDir: root})
	if err != nil {
		t.Fatalf("expected the local run to fix the drift, got: %s", err.Error())
	}
	if !result.MadeChanges {
		t.Errorf("expected the result to report changes, got: %+v", result)
	}
	want := "twox-hash 2.1.5, zip@4.6.0 4.6.1"
	if got := strings.Join(calls, ", "); got != want {
		t.Errorf("expected updates %q, got %q", want, got)
	}
}

// When cargo can't move a crate to the root's version (a root-only upper bound holds it), the
// run still fails, naming what's left, so nobody mistakes a partial fix for a green one.
func TestFuzzLockInStep_LocalRunFailsOnWhatCargoCouldntFix(t *testing.T) {
	root := fuzzTestRepo(t, nil)
	mustWrite(t, filepath.Join(root, "Cargo.lock"), lockWith(registryPkg("twox-hash", "2.1.5")))
	mustWrite(t, filepath.Join(root, "fuzz", "Cargo.lock"), lockWith(registryPkg("twox-hash", "2.1.2")))
	stubFuzzLockUpdate(t, func(fuzzLockUpdateArgs) error { return errors.New("cargo said no") })

	_, err := RunFuzzLockInStep(&CheckContext{RootDir: root})
	if err == nil {
		t.Fatal("expected a failure when cargo can't fix the drift, got success")
	}
	for _, want := range []string{"cargo said no", "cargo update -p twox-hash --precise 2.1.5"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("expected the failure to mention %q, got: %s", want, err.Error())
		}
	}
}

// The regression this half exists for: `cmdr-sync` gained `cmdr-presets`, the fuzz lock
// didn't record it, and `fuzz-compile`'s `--locked` build failed the land (twice, for two
// new crates). Dev-dependencies and optional ones aren't required: outside the workspace
// cargo doesn't resolve the first, and the fuzz graph may leave the second off.
func TestFuzzLockInStep_FailsWhenOurCrateGainedADependencyTheFuzzLockLacks(t *testing.T) {
	root := fuzzTestRepo(t, map[string]string{
		"cmdr-sync": "[dependencies]\nserde = \"1\"\ncmdr-presets = { path = \"../cmdr-presets\" }\n" +
			"extra = { version = \"1\", optional = true }\n\n[dev-dependencies]\nproptest = \"1\"\n\n" +
			"[target.'cfg(unix)'.dependencies]\nlog = \"0.4\"\n",
		"cmdr-presets": "[dependencies]\nserde = \"1\"\n",
	})
	mustWrite(t, filepath.Join(root, "Cargo.lock"), lockWith(registryPkg("serde", "1.0.228")))
	mustWrite(t, filepath.Join(root, "fuzz", "Cargo.lock"),
		lockWith(pathPkg("cmdr-sync", "0.0.0", "serde", "log"), registryPkg("serde", "1.0.228")))

	_, err := RunFuzzLockInStep(&CheckContext{CI: true, RootDir: root})
	if err == nil {
		t.Fatal("expected a failure for the dependency edge the fuzz lock lacks, got success")
	}
	for _, want := range []string{"cmdr-sync depends on cmdr-presets", "cargo check --offline --manifest-path fuzz/Cargo.toml"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("expected the failure to mention %q, got: %s", want, err.Error())
		}
	}
	for _, unwanted := range []string{"proptest", "extra", "serde"} {
		if strings.Contains(err.Error(), "depends on "+unwanted) {
			t.Errorf("%s isn't required in the fuzz lock, got: %s", unwanted, err.Error())
		}
	}
}

func TestFuzzLockInStep_ARenamedDependencyCountsByItsPackageName(t *testing.T) {
	root := fuzzTestRepo(t, map[string]string{
		"cmdr-sync": "[dependencies]\nfs = { package = \"cmdr-fs\", path = \"../cmdr-fs\" }\n",
	})
	mustWrite(t, filepath.Join(root, "Cargo.lock"), lockWith())
	mustWrite(t, filepath.Join(root, "fuzz", "Cargo.lock"), lockWith(pathPkg("cmdr-sync", "0.0.0", "cmdr-fs")))
	if _, err := RunFuzzLockInStep(&CheckContext{CI: true, RootDir: root}); err != nil {
		t.Fatalf("the fuzz lock records cmdr-fs, the renamed dependency's package, got: %s", err.Error())
	}
}

// A local run refreshes the fuzz lock itself, offline, then checks again.
func TestFuzzLockInStep_LocalRunRefreshesAMissingDependency(t *testing.T) {
	root := fuzzTestRepo(t, map[string]string{
		"cmdr-sync": "[dependencies]\ncmdr-presets = { path = \"../cmdr-presets\" }\n",
	})
	mustWrite(t, filepath.Join(root, "Cargo.lock"), lockWith())
	mustWrite(t, filepath.Join(root, "fuzz", "Cargo.lock"), lockWith(pathPkg("cmdr-sync", "0.0.0")))
	refreshed := false
	stubFuzzLockRefresh(t, func(fuzzDir string) error {
		refreshed = true
		mustWrite(t, filepath.Join(fuzzDir, "Cargo.lock"), // what cargo would leave
			lockWith(pathPkg("cmdr-sync", "0.0.0", "cmdr-presets"), pathPkg("cmdr-presets", "0.0.0")))
		return nil
	})

	result, err := RunFuzzLockInStep(&CheckContext{RootDir: root})
	if err != nil {
		t.Fatalf("expected the local run to add the dependency, got: %s", err.Error())
	}
	if !refreshed || !result.MadeChanges {
		t.Errorf("expected a refresh reported as a change, got refreshed=%v, %+v", refreshed, result)
	}
}

func TestFuzzLockInStep_LocalRunFailsWhenTheRefreshDoesntAddIt(t *testing.T) {
	root := fuzzTestRepo(t, map[string]string{
		"cmdr-sync": "[dependencies]\ncmdr-presets = { path = \"../cmdr-presets\" }\n",
	})
	mustWrite(t, filepath.Join(root, "Cargo.lock"), lockWith())
	mustWrite(t, filepath.Join(root, "fuzz", "Cargo.lock"), lockWith(pathPkg("cmdr-sync", "0.0.0")))
	stubFuzzLockRefresh(t, func(string) error { return errors.New("no index offline") })

	_, err := RunFuzzLockInStep(&CheckContext{RootDir: root})
	if err == nil {
		t.Fatal("expected a failure when the refresh couldn't add the dependency, got success")
	}
	for _, want := range []string{"cmdr-sync depends on cmdr-presets", "no index offline"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("expected the failure to mention %q, got: %s", want, err.Error())
		}
	}
}

func stubFuzzLockRefresh(t *testing.T, fn func(string) error) {
	t.Helper()
	original := fuzzLockRefresh
	fuzzLockRefresh = fn
	t.Cleanup(func() { fuzzLockRefresh = original })
}

func stubFuzzLockUpdate(t *testing.T, fn func(fuzzLockUpdateArgs) error) {
	t.Helper()
	original := fuzzLockUpdate
	fuzzLockUpdate = fn
	t.Cleanup(func() { fuzzLockUpdate = original })
}
