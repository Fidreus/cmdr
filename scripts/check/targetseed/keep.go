package targetseed

import (
	"bytes"
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/BurntSushi/toml"

	"cmdr/scripts/check/targetprune"
)

// workers is how many files are cloned, read, or moved at once. The time goes to
// filesystem metadata, and APFS stops gaining around here.
const workers = 8

// staleAfter is the age past which any qualifying `target/` replaces the seed.
const staleAfter = 14 * 24 * time.Hour

// Keep turns a taken `target/` into the seed, if it beats the one in place, and deletes the
// rest of it. It runs detached after a teardown, so it takes its time.
func (s *Seeder) Keep(taken string) (string, error) {
	if err := s.ownsTaken(taken); err != nil {
		return "", err
	}
	defer func() { _ = os.RemoveAll(taken) }()
	unlock, ok, err := lockFile(s.keepLock(), false, s.Wait)
	if err != nil {
		return "", err
	}
	if !ok {
		return "", declined("another teardown kept the store busy")
	}
	defer unlock()
	s.sweepLeftovers(taken)

	next := s.scratch("next")
	defer func() { _ = os.RemoveAll(next) }()
	m, units, err := s.prepare(taken, next)
	if err != nil {
		return "", err
	}
	if err := s.worthKeeping(m, units); err != nil {
		return "", err
	}
	if err := writeManifest(next, m); err != nil {
		return "", err
	}
	if err := s.swapIn(next); err != nil {
		return "", err
	}
	return fmt.Sprintf("the target/ seed is now %s's: %d third-party units, %d files, %.1f GB apparent",
		filepath.Base(m.Source), m.Units, m.Files, float64(m.Bytes)/1e9), nil
}

// prepare builds the would-be seed at next out of a taken `target/`, and deletes the rest.
func (s *Seeder) prepare(taken, next string) (manifest, []seedUnit, error) {
	m, err := readManifest(taken)
	if err != nil {
		return m, nil, err
	}
	lockContent, err := os.ReadFile(filepath.Join(taken, "Cargo.lock"))
	if err != nil {
		return m, nil, err
	}
	thirdParty, err := thirdPartyPackages(lockContent)
	if err != nil {
		return m, nil, err
	}
	// Another pass however recent the last one: that one ran BEFORE the last lanes did.
	targetprune.RunNow(filepath.Join(taken, "target"), s.now())
	units, err := s.assemble(filepath.Join(taken, "target"), filepath.Join(next, "target"), thirdParty)
	if err != nil {
		return m, nil, err
	}
	// Before the free-space check, which has to see what the teardown gave back.
	if err := os.RemoveAll(taken); err != nil {
		return m, nil, err
	}
	units, err = s.fitUnderCap(units)
	describe(&m, units)
	return m, units, err
}

// worthKeeping declines a would-be seed that's empty, no better than the one in place, or
// more than the disk can hold.
func (s *Seeder) worthKeeping(m manifest, units []seedUnit) error {
	if m.Units == 0 {
		return declined("it holds no third-party units")
	}
	if old, err := readManifest(s.current()); err == nil {
		if why := s.noBetter(old, m, units); why != "" {
			return declined("%s", why)
		}
	}
	free, err := s.free(s.Main)
	if err != nil {
		return err
	}
	if free < s.MinFree {
		return declined("only %d GiB free", free>>30)
	}
	return nil
}

// noBetter says why the seed in place should stay, or "". Teardowns come in any order, and a
// worktree that started cold holds only the units of the lanes it ran.
func (s *Seeder) noBetter(old, next manifest, units []seedUnit) string {
	if old.Toolchain != next.Toolchain || s.now().Sub(old.Made) > staleAfter {
		return ""
	}
	if next.Roles*10 < old.Roles*9 {
		return fmt.Sprintf("the seed in place covers more (%d kinds of units, this one %d)", old.Roles, next.Roles)
	}
	if old.Lock != next.Lock {
		// `main` moves its lockfile most days, and cargo rebuilds only the crates that moved, so an
		// older one is fine unless the seed in place comes from a newer commit.
		if _, err := git(s.Main, "merge-base", "--is-ancestor", next.Head, old.Head); err == nil {
			return "the seed in place has a newer Cargo.lock"
		}
		return ""
	}
	for _, u := range units {
		if _, err := os.Lstat(filepath.Join(s.current(), "target", u.rel)); err != nil {
			return ""
		}
	}
	return "the seed in place already has all of its units"
}

// swapIn makes next the seed. The exclusive lock means no clone is reading the old one, and
// a run stopped between the two renames leaves no seed, never half of one.
func (s *Seeder) swapIn(next string) error {
	unlock, ok, err := lockFile(s.swapLock(), false, s.Wait)
	if err != nil {
		return err
	}
	if !ok {
		return declined("a clone kept the old seed busy")
	}
	old := s.scratch("old")
	err = os.Rename(s.current(), old)
	if errors.Is(err, fs.ErrNotExist) {
		err = nil
	}
	if err == nil {
		err = os.Rename(next, s.current())
	}
	unlock()
	_ = os.RemoveAll(old)
	return err
}

// sweepLeftovers deletes what stopped runs left. The caller holds the keep lock, so every
// `next-` and `old-` is one; another teardown's fresh `incoming-` isn't.
func (s *Seeder) sweepLeftovers(taken string) {
	entries, _ := os.ReadDir(s.store())
	for _, e := range entries {
		path := filepath.Join(s.store(), e.Name())
		if path == taken {
			continue
		}
		if stamp, isIncoming := strings.CutPrefix(e.Name(), incomingPrefix); isIncoming {
			stamp, _, _ = strings.Cut(stamp, "-")
			seconds, err := strconv.ParseInt(stamp, 10, 64)
			if err == nil && s.now().Sub(time.Unix(seconds, 0)) < abandonedAfter {
				continue
			}
		} else if !strings.HasPrefix(e.Name(), "next-") && !strings.HasPrefix(e.Name(), "old-") {
			continue
		}
		_ = os.RemoveAll(path)
	}
}

// thirdPartyPackages names the packages a lockfile takes from a registry or from git. A
// name that is ALSO a path package here (one of ours, or a patched crate in `vendor/`) is
// out: a unit's dir names the package only.
func thirdPartyPackages(lock []byte) (map[string]bool, error) {
	var parsed struct {
		Package []struct{ Name, Source string }
	}
	if err := toml.Unmarshal(lock, &parsed); err != nil {
		return nil, err
	}
	names := map[string]bool{}
	for _, p := range parsed.Package {
		names[p.Name] = true
	}
	for _, p := range parsed.Package {
		if p.Source == "" {
			delete(names, p.Name)
		}
	}
	return names, nil
}

// seedUnit is one unit that made it into the next seed.
type seedUnit struct {
	path string
	// rel is the unit's place in a `target/`.
	rel string
	// role is what the unit builds and in which profile dir, whatever its generation.
	role string
	used time.Time
	// built is when cargo finished it.
	built   time.Time
	files   int
	bytes   int64
	rewrite []string
}

var unitHash = regexp.MustCompile(`^[0-9a-f]{16}$`)

// assemble builds the seed's tree at to by moving in, from a taken `target/`, only what
// it's sure of: finished third-party units, cargo's lock files, the prune's records, and
// cargo's note on the compiler. Everything else (our crates, `incremental/`, linked
// binaries, unknown packages) stays behind.
func (s *Seeder) assemble(from, to string, thirdParty map[string]bool) ([]seedUnit, error) {
	if err := os.MkdirAll(to, 0o755); err != nil {
		return nil, err
	}
	for _, name := range []string{"CACHEDIR.TAG", ".rustc_info.json"} {
		_ = os.Rename(filepath.Join(from, name), filepath.Join(to, name))
	}
	var candidates []candidate
	for _, dir := range targetprune.ProfileDirs(from) {
		profile, err := filepath.Rel(from, dir)
		if err != nil {
			return nil, err
		}
		found := listUnits(dir, profile, thirdParty)
		if len(found) == 0 {
			continue
		}
		candidates = append(candidates, found...)
		if err := os.MkdirAll(filepath.Join(to, profile), 0o755); err != nil {
			return nil, err
		}
		for _, name := range []string{".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock", targetprune.StateFile} {
			_ = os.Rename(filepath.Join(dir, name), filepath.Join(to, profile, name))
		}
	}

	paths := s.targetPaths()
	found := make([]*seedUnit, len(candidates))
	err := inParallel(len(candidates), func(i int) error {
		u, ok, err := s.inspect(from, candidates[i], paths)
		if err != nil || !ok {
			return err
		}
		u.path = filepath.Join(to, u.rel)
		if err := os.MkdirAll(filepath.Dir(u.path), 0o755); err != nil {
			return err
		}
		found[i] = &u
		return os.Rename(filepath.Join(from, u.rel), u.path)
	})
	if err != nil {
		return nil, err
	}
	var units []seedUnit
	for _, u := range found {
		if u != nil {
			units = append(units, *u)
		}
	}
	return units, nil
}

// candidate is a unit of a third-party package, by its place in `target/`.
type candidate struct {
	rel string
	// used is when the prune last saw it used; zero when it never did.
	used time.Time
}

func listUnits(dir, profile string, thirdParty map[string]bool) []candidate {
	var out []candidate
	uses := targetprune.LastUses(dir)
	found, _ := filepath.Glob(filepath.Join(dir, "build", "*", "*"))
	for _, path := range found {
		pkg, hash := filepath.Base(filepath.Dir(path)), filepath.Base(path)
		if thirdParty[pkg] && unitHash.MatchString(hash) {
			out = append(out, candidate{filepath.Join(profile, "build", pkg, hash), uses[pkg+"/"+hash]})
		}
	}
	return out
}

// inspect reads one unit. It's out when cargo didn't finish it, or when a build script's
// output names a path in a checkout outside `target/`, which would tie it to that checkout.
//
// ❌ It never opens the fingerprint file itself: reading it is how the prune knows cargo used
// a unit, so one read here makes every unit in the seed look used, the superseded ones too.
func (s *Seeder) inspect(from string, c candidate, paths *regexp.Regexp) (seedUnit, bool, error) {
	u := seedUnit{rel: c.rel, used: c.used}
	dir := filepath.Join(from, c.rel)
	stem, ok := finishedUnit(dir)
	if !ok {
		return u, false, nil
	}
	fingerprint := filepath.Join(dir, "fingerprint", stem)
	info, err := os.Stat(fingerprint)
	if err != nil {
		return u, false, err
	}
	u.built = info.ModTime()
	if u.used.IsZero() {
		u.used = u.built
	}
	content, err := os.ReadFile(fingerprint + ".json")
	if err != nil {
		return u, false, err
	}
	var fp struct {
		Profile  json.Number `json:"profile"`
		Features string      `json:"features"`
		Kind     json.Number `json:"compile_kind"`
	}
	if json.Unmarshal(content, &fp) != nil {
		return u, false, nil
	}
	u.role = strings.Join([]string{filepath.Dir(c.rel), stem, fp.Profile.String(), fp.Kind.String(), fp.Features}, "\x00")

	_, noRun := os.Stat(filepath.Join(dir, "run"))
	tied := false
	err = filepath.WalkDir(dir, func(path string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return err
		}
		ofCargo := filepath.Dir(path) == filepath.Dir(fingerprint)
		info, err := d.Info()
		if err != nil {
			return err
		}
		u.files++
		u.bytes += info.Size()
		if noRun != nil || ofCargo || !info.Mode().IsRegular() {
			return nil
		}
		names, elsewhere, err := s.namesACheckout(path, paths)
		if names {
			u.rewrite = append(u.rewrite, filepath.Join(c.rel, strings.TrimPrefix(path, dir)))
		}
		tied = tied || elsewhere
		return err
	})
	return u, err == nil && !tied, err
}

// namesACheckout says whether a text file names the repo's own tree, and whether any of
// those paths lies outside a `target/`.
func (s *Seeder) namesACheckout(path string, paths *regexp.Regexp) (names, elsewhere bool, err error) {
	content, err := os.ReadFile(path)
	if err != nil {
		return false, false, err
	}
	ours := []byte(s.Main + "/")
	if !isText(content) || !bytes.Contains(content, ours) {
		return false, false, nil
	}
	rest := paths.ReplaceAllLiteral(content, nil)
	if filepath.Base(filepath.Dir(path)) == "run" {
		rest = directives(rest)
	}
	return true, bytes.Contains(rest, ours), nil
}

// directives keeps the lines of a build script's output that cargo acts on. The rest is
// chatter: `cc` prints the whole `PATH`, which in a pnpm script names the checkout.
func directives(output []byte) []byte {
	var kept []byte
	for line := range bytes.Lines(output) {
		if bytes.HasPrefix(line, []byte("cargo:")) {
			kept = append(kept, line...)
		}
	}
	return kept
}

// fitUnderCap deletes units until the rest fits, in `evictionOrder`. Cargo rebuilds one it
// misses, plus everything that depends on it, so this can only cost time.
func (s *Seeder) fitUnderCap(units []seedUnit) ([]seedUnit, error) {
	var total int64
	for _, u := range units {
		total += u.bytes
	}
	evictionOrder(units)
	for len(units) > 0 && total > s.MaxBytes {
		if err := os.RemoveAll(units[0].path); err != nil {
			return nil, err
		}
		total -= units[0].bytes
		units = units[1:]
	}
	return units, nil
}

// evictionOrder sorts the units the next worktree misses least first: superseded ones (a unit
// of the same role was used later), then, of the ones the last lanes left alone, the older
// builds of a role before the newest, and last, in the same order, what those lanes used.
// Two live versions of a crate can share a role, so a role alone never outranks a use.
func evictionOrder(units []seedUnit) {
	newestUse, newestBuild := map[string]time.Time{}, map[string]time.Time{}
	var lastUse time.Time
	for _, u := range units {
		if u.used.After(lastUse) {
			lastUse = u.used
		}
		switch use := newestUse[u.role]; {
		case u.used.After(use):
			newestUse[u.role], newestBuild[u.role] = u.used, u.built
		case u.used.Equal(use) && u.built.After(newestBuild[u.role]):
			newestBuild[u.role] = u.built
		}
	}
	group := func(u seedUnit) int {
		if u.used.Before(newestUse[u.role]) {
			return 0
		}
		rank := 1
		if u.used.Equal(lastUse) {
			rank = 3
		}
		if u.built.Before(newestBuild[u.role]) {
			return rank
		}
		return rank + 1
	}
	slices.SortFunc(units, func(a, b seedUnit) int {
		return cmp.Or(cmp.Compare(group(a), group(b)), a.used.Compare(b.used), a.built.Compare(b.built))
	})
}

func describe(m *manifest, units []seedUnit) {
	roles := map[string]bool{}
	m.Units, m.Files, m.Bytes, m.Rewrite = len(units), 0, 0, nil
	for _, u := range units {
		roles[u.role] = true
		m.Files += u.files
		m.Bytes += u.bytes
		m.Rewrite = append(m.Rewrite, u.rewrite...)
	}
	m.Roles = len(roles)
}

// inParallel runs work for each index below n on `workers` goroutines and joins the errors.
func inParallel(n int, work func(i int) error) error {
	var next atomic.Int64
	errs := make([]error, n)
	var wg sync.WaitGroup
	for range min(workers, n) {
		wg.Go(func() {
			for i := int(next.Add(1)) - 1; i < n; i = int(next.Add(1)) - 1 {
				errs[i] = work(i)
			}
		})
	}
	wg.Wait()
	return errors.Join(errs...)
}
