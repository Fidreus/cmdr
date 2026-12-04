package checks

import (
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"sort"
	"strings"

	"github.com/BurntSushi/toml"
)

// RunFuzzLockInStep fails when a crate both lockfiles resolve sits at a different
// version in `fuzz/Cargo.lock` than in the root `Cargo.lock`.
//
// `fuzz/` lives outside the workspace, so its lockfile is its own and nothing
// (Renovate included) moves it when the root one moves. A lagging copy makes the
// lane fuzz code the app doesn't ship: `twox-hash` 2.1.2 there against the root's
// 2.1.5 crashed the `adb_lz4` lane on an overflow fixed upstream in 2.1.3
// (`fuzz/DETAILS.md` § Findings). Ahead is wrong the same way.
//
// Versions compare per semver line, because a crate can legitimately resolve on
// two lines at once (`zip` 4 under one dependent beside `zip` 9 under
// another). A line only one lock has passes: the fuzz crate's own dependencies
// (`libfuzzer-sys`, `arbitrary`) or app code no target links pull it, and there's
// no root version to be in step with.
//
// A local run fixes the drift itself (`cargo update -p <crate> --precise <root's
// version>` in `fuzz/`, one per drift), like the formatters do, and fails only on
// what cargo couldn't move; `--ci` only reports. The Renovate finisher relies on
// the local mode to keep a dependency PR's fuzz lock in step
// (`docs/guides/update-dependencies.md` § The Renovate finisher).
func RunFuzzLockInStep(ctx *CheckContext) (CheckResult, error) {
	fuzzDir := filepath.Join(ctx.RootDir, "fuzz")
	if _, err := os.Stat(filepath.Join(fuzzDir, "Cargo.lock")); errors.Is(err, fs.ErrNotExist) {
		return Skipped("no fuzz/Cargo.lock to compare"), nil
	}
	shared, drifts, err := fuzzLockDrifts(ctx.RootDir)
	if err != nil {
		return CheckResult{}, err
	}
	if len(drifts) == 0 {
		return fuzzLockInStepSuccess(shared), nil
	}
	if ctx.CI {
		return CheckResult{}, fuzzLockDriftError(drifts, nil)
	}

	var updateErrs []string
	for _, d := range drifts {
		if err := fuzzLockUpdate(fuzzLockUpdateArgs{FuzzDir: fuzzDir, Spec: d.spec, Version: d.want}); err != nil {
			updateErrs = append(updateErrs, fmt.Sprintf("cargo update -p %s --precise %s: %v", d.spec, d.want, err))
		}
	}
	shared, remaining, err := fuzzLockDrifts(ctx.RootDir)
	if err != nil {
		return CheckResult{}, err
	}
	if len(remaining) > 0 {
		return CheckResult{}, fuzzLockDriftError(remaining, updateErrs)
	}
	result := fuzzLockInStepSuccess(shared)
	result.MadeChanges = true
	result.Message = fmt.Sprintf("brought %s %s in step; %s", FormatThousands(len(drifts)),
		Pluralize(len(drifts), "crate", "crates"), result.Message)
	return result, nil
}

// fuzzLockUpdateArgs is one `cargo update --precise` in the fuzz crate.
type fuzzLockUpdateArgs struct {
	FuzzDir string // where `fuzz/Cargo.toml` lives
	Spec    string // `<crate>`, or `<crate>@<version>` when the fuzz lock holds two copies
	Version string // the root lock's version to move to
}

// fuzzLockUpdate runs one update. A var so the tests can stand in for cargo.
// The publish-age override is safe here: the root lock already resolved this
// exact version, so the 3-day gate (`.cargo/config.toml`) has nothing to add,
// and David's own crates (`smb2`, `mtp-rs`) skip it by design.
var fuzzLockUpdate = func(u fuzzLockUpdateArgs) error {
	cmd := exec.Command("cargo", "update", "-p", u.Spec, "--precise", u.Version)
	cmd.Dir = u.FuzzDir
	cmd.Env = append(os.Environ(), "CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow")
	if output, err := RunCommand(cmd, true); err != nil {
		return fmt.Errorf("%w\n%s", err, strings.TrimSpace(output))
	}
	return nil
}

type fuzzLockDrift struct {
	name, have, spec, want string
	rootVersions           []string
}

// fuzzLockDrifts compares the two lockfiles: how many crates they share, and every
// shared crate's fuzz-side version the root lock doesn't hold on the same semver
// line, sorted by crate and version.
func fuzzLockDrifts(rootDir string) (int, []fuzzLockDrift, error) {
	root, err := lockedVersionsByLine(filepath.Join(rootDir, "Cargo.lock"))
	if err != nil {
		return 0, nil, err
	}
	fuzz, err := lockedVersionsByLine(filepath.Join(rootDir, "fuzz", "Cargo.lock"))
	if err != nil {
		return 0, nil, err
	}

	names := make([]string, 0, len(fuzz))
	for name := range fuzz {
		if _, shared := root[name]; shared {
			names = append(names, name)
		}
	}
	sort.Strings(names)

	var drifts []fuzzLockDrift
	for _, name := range names {
		fuzzVersionCount := 0
		for _, versions := range fuzz[name] {
			fuzzVersionCount += len(versions)
		}
		for line, fuzzVersions := range fuzz[name] {
			rootVersions, ok := root[name][line]
			if !ok {
				continue
			}
			for _, fuzzVersion := range fuzzVersions {
				if slices.Contains(rootVersions, fuzzVersion) {
					continue
				}
				spec := name
				if fuzzVersionCount > 1 {
					spec = name + "@" + fuzzVersion
				}
				drifts = append(drifts, fuzzLockDrift{name: name, have: fuzzVersion, spec: spec,
					want: highestVersion(rootVersions), rootVersions: rootVersions})
			}
		}
	}
	sort.Slice(drifts, func(i, j int) bool {
		if drifts[i].name != drifts[j].name {
			return drifts[i].name < drifts[j].name
		}
		return compareVersions(drifts[i].have, drifts[j].have) < 0
	})
	return len(names), drifts, nil
}

func fuzzLockDriftError(drifts []fuzzLockDrift, updateErrs []string) error {
	problems := make([]string, 0, len(drifts))
	for _, d := range drifts {
		problems = append(problems, fmt.Sprintf(
			"%s is %s in fuzz/Cargo.lock but %s in Cargo.lock. Fix: cd fuzz && cargo update -p %s --precise %s",
			d.name, d.have, strings.Join(d.rootVersions, ", "), d.spec, d.want))
	}
	msg := strings.Join(problems, "\n")
	if len(updateErrs) > 0 {
		msg += "\nThe automatic fix couldn't move them:\n" + strings.Join(updateErrs, "\n")
	}
	return fmt.Errorf("fuzz/Cargo.lock fell out of step with the root Cargo.lock, so the fuzz "+
		"lane tests different code than the app ships\n%s", indentOutput(msg))
}

func fuzzLockInStepSuccess(shared int) CheckResult {
	return Success(fmt.Sprintf("%s %s the root lock", FormatThousands(shared),
		Pluralize(shared, "shared crate matches", "shared crates match")))
}

// lockedVersionsByLine reads a Cargo.lock into crate name → semver line → versions.
func lockedVersionsByLine(path string) (map[string]map[string][]string, error) {
	var lock cargoLock
	if _, err := toml.DecodeFile(path, &lock); err != nil {
		return nil, fmt.Errorf("couldn't read %s: %w", path, err)
	}
	out := map[string]map[string][]string{}
	for _, pkg := range lock.Package {
		if out[pkg.Name] == nil {
			out[pkg.Name] = map[string][]string{}
		}
		line := semverLine(pkg.Version)
		if !slices.Contains(out[pkg.Name][line], pkg.Version) {
			out[pkg.Name][line] = append(out[pkg.Name][line], pkg.Version)
		}
	}
	return out, nil
}

func highestVersion(versions []string) string {
	best := versions[0]
	for _, v := range versions[1:] {
		if compareVersions(v, best) > 0 {
			best = v
		}
	}
	return best
}
