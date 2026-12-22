// Package targetprune keeps a host `target/` from growing without bound.
//
// Cargo has no garbage collection for a target dir (rust-lang/cargo#5026). Every
// dependency bump, toolchain bump, or feature change mints new build units and leaves the
// old ones, and every recompile leaves a generation of debug objects. The Linux lanes'
// volume has its own mark-and-sweep (`targetsweep`), which trusts that every build in the
// volume is a recorded lane. On the host anything builds into `target/` (the lanes, `tauri
// dev`, an editor, a hand-run cargo), so this one asks the filesystem instead: cargo reads a
// unit's fingerprint file on every build whose graph holds the unit, and that read moves the
// file's access time.
//
// Mechanism, safety argument, and measurements: `scripts/check/DETAILS.md` § "The `target/`
// prune".
package targetprune

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

// UnusedWindow is how long a unit goes unused, while a sibling that replaces it is used,
// before it's superseded. The laptop's daily sweep keeps four days too.
const UnusedWindow = 4 * 24 * time.Hour

// passInterval is the least time between two passes over one profile dir. A pass stats every
// unit, which costs seconds on a cold disk cache, and what it cleans grows by the hour.
const passInterval = time.Hour

// readers is how many units are read at once. The time goes to disk latency, not CPU.
const readers = 16

// legacyWindow is how old an artifact of cargo's pre-1.100 layout has to be. No cargo can
// reuse one (its fingerprint is gone), so the age only spares a build in progress.
const legacyWindow = 24 * time.Hour

// stateFile holds, per profile dir, what the last pass knew about each unit. Its own write
// time is when that pass ran.
const stateFile = ".cmdr-unit-use.json"

// cargoLocks are what cargo holds while it builds in a profile dir: 1.100 takes the first
// exclusively, and older cargos the second.
var cargoLocks = []string{".cargo-build-lock", ".cargo-lock"}

var (
	unitDirRe    = regexp.MustCompile(`^[0-9a-f]{16}$`)
	legacyNameRe = regexp.MustCompile(`-[0-9a-f]{16}(\.|$)`)
)

// Result is what one prune removed (or, on a dry run, would remove).
type Result struct {
	Objects, Units, Legacy int
	Bytes                  int64
	// Busy lists the profile dirs a running cargo held, left alone.
	Busy []string
	// Problems are dirs left alone for another reason. A prune never fails its caller.
	Problems []string
}

// Empty says nothing was removed.
func (r Result) Empty() bool { return r.Objects+r.Units+r.Legacy == 0 }

func (r Result) String() string {
	return fmt.Sprintf("%d stale debug objects, %d superseded units, and %d old-layout leftovers (%.1f GB)",
		r.Objects, r.Units, r.Legacy, float64(r.Bytes)/1e9)
}

// Run prunes every cargo profile dir under targetDir. A dry run deletes nothing and
// records nothing; it takes the access times as they stand, so a unit whose last use
// nobody has recorded counts from its last known read.
func Run(targetDir string, now time.Time, dryRun bool) Result {
	return run(targetDir, now, dryRun, false)
}

// RunNow is a Run that passes over every profile dir, however recent its last pass. After
// it, LastUses knows of everything cargo used until now.
func RunNow(targetDir string, now time.Time) Result {
	return run(targetDir, now, false, true)
}

func run(targetDir string, now time.Time, dryRun, again bool) Result {
	var res Result
	if !dryRun && !readsMoveAccessTime(targetDir) {
		// Without this a unit in daily use looks idle, so only what needs no last use goes.
		res.Problems = append(res.Problems, "this volume doesn't record reads, so no build unit was judged")
	}
	judgeUnits := len(res.Problems) == 0
	for _, dir := range profileDirs(targetDir) {
		if !dryRun && !again && passedRecently(dir, now) {
			continue
		}
		if err := pruneProfileDir(dir, now, dryRun, judgeUnits, &res); err != nil {
			res.Problems = append(res.Problems, fmt.Sprintf("%s: %v", dir, err))
		}
	}
	return res
}

func passedRecently(dir string, now time.Time) bool {
	info, err := os.Stat(filepath.Join(dir, stateFile))
	return err == nil && info != nil && now.Sub(info.ModTime()) < passInterval
}

// profileDirs finds the dirs cargo builds a profile into (`debug`, `<triple>/release`,
// `rustdoc/debug`, …), which are the ones holding its lock file. It never descends into
// one: `build/` alone has hundreds of dirs.
func profileDirs(targetDir string) []string {
	var out []string
	var walk func(dir string, depth int)
	walk = func(dir string, depth int) {
		if _, err := os.Lstat(filepath.Join(dir, ".cargo-lock")); err == nil {
			out = append(out, dir)
			return
		}
		entries, err := os.ReadDir(dir)
		if err != nil || depth == 0 {
			return
		}
		for _, e := range entries {
			if e.IsDir() && e.Name() != "doc" {
				walk(filepath.Join(dir, e.Name()), depth-1)
			}
		}
	}
	walk(targetDir, 3)
	return out
}

func pruneProfileDir(dir string, now time.Time, dryRun, judgeUnits bool, res *Result) error {
	for _, name := range cargoLocks {
		unlock, free, err := tryLock(filepath.Join(dir, name))
		if err != nil {
			return err
		}
		if !free {
			res.Busy = append(res.Busy, dir)
			return nil
		}
		defer unlock()
	}

	state := readState(dir)
	units, err := readUnits(dir, state)
	if err != nil {
		return err
	}
	used := lastUses(units, state, now, dryRun)
	if judgeUnits {
		if units, err = dropSuperseded(units, used, now, dryRun, res); err != nil {
			return err
		}
	}
	if err := pruneObjects(units, now, dryRun, res); err != nil {
		return err
	}
	if err := pruneLegacy(dir, now, dryRun, res); err != nil {
		return err
	}
	if dryRun {
		return nil
	}
	if !judgeUnits {
		used = nil // reads don't show here, so nothing recorded as a last use would be true
	}
	return recordPass(dir, units, used, now)
}

// unitRecord is what a pass remembers of a unit, so the next one needs a single stat for
// each unit nothing rebuilt.
type unitRecord struct {
	// Used is when the unit was last seen in use; zero where reads don't show.
	Used time.Time `json:"used,omitzero"`
	// Written is the fingerprint file's write time when Stem and Role were read. A
	// different one means a rebuild, and everything is read again.
	Written time.Time `json:"written"`
	Stem    string    `json:"stem"`
	Role    string    `json:"role"`
	// Settled says `out/` held one generation of debug objects, which stays true until a
	// rebuild.
	Settled bool `json:"settled,omitempty"`
}

// unit is one `build/<package>/<16 hex>/` dir.
type unit struct {
	path string
	// id is `<package>/<hash>`, its name in the state file.
	id string
	// role is what the unit builds: package, target, profile, features, and platform. Two
	// units with one role are generations of the same thing, or two versions of one
	// dependency side by side, which only their use can tell apart.
	role string
	// fingerprint is the file cargo reads to judge the unit fresh; "" when it has none, so
	// cargo would rebuild the unit whatever else is there.
	fingerprint string
	stem        string
	mtime       time.Time
	atime       time.Time
	// settled is `unitRecord.Settled`.
	settled bool
}

// readUnits lists a profile dir's units. A unit it can't make sense of is left out, and so
// never touched.
func readUnits(dir string, state map[string]unitRecord) ([]unit, error) {
	build := filepath.Join(dir, "build")
	packages, err := os.ReadDir(build)
	if errors.Is(err, fs.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	perPackage := make([][]unit, len(packages))
	err = inParallel(len(packages), func(i int) error {
		pkg := packages[i]
		if !pkg.IsDir() {
			return nil
		}
		hashes, err := os.ReadDir(filepath.Join(build, pkg.Name()))
		if err != nil {
			return err
		}
		for _, h := range hashes {
			if !h.IsDir() || !unitDirRe.MatchString(h.Name()) {
				continue
			}
			u := unit{path: filepath.Join(build, pkg.Name(), h.Name()), id: pkg.Name() + "/" + h.Name()}
			if recallUnit(&u, state[u.id]) || readUnit(&u, pkg.Name()) {
				perPackage[i] = append(perPackage[i], u)
			}
		}
		return nil
	})
	return slices.Concat(perPackage...), err
}

// recallUnit fills a unit in from the last pass's record, when nothing rebuilt it since.
func recallUnit(u *unit, known unitRecord) bool {
	if known.Stem == "" {
		return false
	}
	fingerprint := filepath.Join(u.path, "fingerprint", known.Stem)
	info, err := os.Lstat(fingerprint)
	if err != nil || !info.ModTime().Equal(known.Written) {
		return false
	}
	u.fingerprint, u.stem, u.role, u.settled = fingerprint, known.Stem, known.Role, known.Settled
	u.mtime, u.atime = info.ModTime(), accessTime(info)
	return true
}

// inParallel runs work for each index below n on `readers` goroutines and joins the errors.
func inParallel(n int, work func(i int) error) error {
	var next atomic.Int64
	errs := make([]error, n)
	var wg sync.WaitGroup
	for range min(readers, n) {
		wg.Go(func() {
			for i := int(next.Add(1)) - 1; i < n; i = int(next.Add(1)) - 1 {
				errs[i] = work(i)
			}
		})
	}
	wg.Wait()
	return errors.Join(errs...)
}

func readUnit(u *unit, pkg string) bool {
	dir := filepath.Join(u.path, "fingerprint")
	entries, err := os.ReadDir(dir)
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return false
	}
	stem := ""
	for _, e := range entries {
		if name, isJSON := strings.CutSuffix(e.Name(), ".json"); isJSON {
			if stem != "" {
				return false // two targets in one unit: not a layout this knows
			}
			stem = name
		}
	}
	if stem == "" {
		// An interrupted build, judged by its age alone. An empty `out/` is no such thing:
		// cargo makes one for a unit it plans and never builds, and it costs nothing.
		out := filepath.Join(u.path, "out")
		info, err := os.Lstat(out)
		if err != nil {
			return false
		}
		if files, err := os.ReadDir(out); err != nil || len(files) == 0 {
			return false
		}
		u.mtime = info.ModTime()
		return true
	}
	u.stem, u.fingerprint = stem, filepath.Join(dir, stem)
	info, err := os.Lstat(u.fingerprint)
	if err != nil {
		return false
	}
	u.mtime, u.atime = info.ModTime(), accessTime(info)
	content, err := os.ReadFile(u.fingerprint + ".json")
	if err != nil {
		return false
	}
	var fp struct {
		Profile  json.Number `json:"profile"`
		Features string      `json:"features"`
		Kind     json.Number `json:"compile_kind"`
	}
	if json.Unmarshal(content, &fp) != nil || fp.Profile == "" || fp.Kind == "" {
		return false
	}
	role := sha256.Sum256([]byte(strings.Join([]string{pkg, stem, fp.Profile.String(), fp.Kind.String(), fp.Features}, "\x00")))
	u.role = hex.EncodeToString(role[:8])
	return true
}

// dropSuperseded deletes the superseded units and returns the rest.
func dropSuperseded(units []unit, used map[string]time.Time, now time.Time, dryRun bool, res *Result) ([]unit, error) {
	drop := superseded(units, used, now)
	var kept []unit
	for _, u := range units {
		if !drop[u.id] {
			kept = append(kept, u)
			continue
		}
		res.Units++
		res.Bytes += treeSize(u.path)
		if dryRun {
			continue
		}
		if err := removeUnit(u.path); err != nil {
			return nil, err
		}
	}
	return kept, nil
}

// pruneObjects drops the superseded debug objects of every unit rebuilt since its `out/`
// was last seen settled.
func pruneObjects(units []unit, now time.Time, dryRun bool, res *Result) error {
	results := make([]rcguPruneResult, len(units))
	err := inParallel(len(units), func(i int) (err error) {
		if units[i].settled {
			return nil
		}
		results[i], err = pruneStaleRcguObjects(filepath.Join(units[i].path, "out"), now, dryRun)
		units[i].settled = results[i].settled
		return err
	})
	for _, r := range results {
		res.Objects += r.files
		res.Bytes += r.bytes
	}
	return err
}

// recordPass writes the state, then arms the fingerprint files. In that order: a use this
// pass saw and failed to record must still show next time.
func recordPass(dir string, units []unit, used map[string]time.Time, now time.Time) error {
	next := make(map[string]unitRecord, len(units))
	for _, u := range units {
		next[u.id] = unitRecord{Used: used[u.id], Written: u.mtime, Stem: u.stem, Role: u.role, Settled: u.settled}
	}
	if err := writeState(dir, next, now); err != nil {
		return err
	}
	return inParallel(len(units), func(i int) error {
		u := units[i]
		if u.fingerprint == "" || u.atime.Before(u.mtime) {
			return nil
		}
		return arm(u.fingerprint, u.mtime)
	})
}

// arm sets a file's access time a second BEFORE its write time, so the next read moves it.
// APFS moves only an access time strictly older than the write: an equal one stays put
// however often the file is read (macOS 27.2, a Go probe, 2026-12-22). Linux's relatime
// takes either. The write time stays exactly as it was, since cargo compares it.
func arm(path string, mtime time.Time) error {
	return os.Chtimes(path, mtime.Add(-time.Second), mtime)
}

// lastUses says when each unit was last seen in use. A pass leaves every fingerprint file
// armed, so an access time newer than the write means cargo judged the unit since. A unit
// no pass has recorded counts as used now.
func lastUses(units []unit, state map[string]unitRecord, now time.Time, dryRun bool) map[string]time.Time {
	used := make(map[string]time.Time, len(units))
	for _, u := range units {
		seen := state[u.id].Used
		known := !seen.IsZero()
		switch {
		case u.fingerprint == "":
			used[u.id] = u.mtime
		case dryRun && !known:
			used[u.id] = later(u.atime, u.mtime)
		case !known, u.atime.After(u.mtime), u.mtime.After(seen):
			used[u.id] = now
		default:
			used[u.id] = seen
		}
	}
	return used
}

// superseded picks the units to delete: one whose role another unit has filled for more
// than the window since this one was last used. The most recently used unit of a role
// always stays, however old, so a checkout nobody built in for a month keeps its cache. A
// unit with no fingerprint goes once it's older than the window: cargo can't reuse it.
func superseded(units []unit, used map[string]time.Time, now time.Time) map[string]bool {
	newest := map[string]time.Time{}
	for _, u := range units {
		newest[u.role] = later(newest[u.role], used[u.id])
	}
	drop := map[string]bool{}
	for _, u := range units {
		against := newest[u.role]
		if u.fingerprint == "" {
			against = now
		}
		if against.Sub(used[u.id]) > UnusedWindow {
			drop[u.id] = true
		}
	}
	return drop
}

func later(a, b time.Time) time.Time {
	if a.After(b) {
		return a
	}
	return b
}

// removeUnit deletes the fingerprint first: a unit cut short after that is one cargo
// rebuilds, never one it trusts with files missing.
func removeUnit(path string) error {
	if err := os.RemoveAll(filepath.Join(path, "fingerprint")); err != nil {
		return err
	}
	return os.RemoveAll(path)
}

// pruneLegacy deletes what cargo before 1.100 left: hashed files in `deps/`, `examples/`,
// and `build/`. Only where `.fingerprint/` is empty or gone, which makes them unusable to
// any cargo.
func pruneLegacy(dir string, now time.Time, dryRun bool, res *Result) error {
	if fingerprints, err := os.ReadDir(filepath.Join(dir, ".fingerprint")); err == nil && len(fingerprints) > 0 {
		return nil
	}
	for _, name := range []string{"deps", "examples", "build"} {
		entries, err := os.ReadDir(filepath.Join(dir, name))
		if errors.Is(err, fs.ErrNotExist) {
			continue
		}
		if err != nil {
			return err
		}
		for _, e := range entries {
			// Everything in `deps/` is a unit's own output; the other two also hold what
			// the current layout writes, under unhashed names.
			if name != "deps" && !legacyNameRe.MatchString(e.Name()) {
				continue
			}
			info, err := e.Info()
			if err != nil || now.Sub(info.ModTime()) < legacyWindow {
				continue
			}
			path := filepath.Join(dir, name, e.Name())
			res.Legacy++
			res.Bytes += treeSize(path)
			if dryRun {
				continue
			}
			if err := os.RemoveAll(path); err != nil {
				return err
			}
		}
	}
	return nil
}

func treeSize(path string) int64 {
	var size int64
	_ = filepath.WalkDir(path, func(_ string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return nil
		}
		if info, err := d.Info(); err == nil {
			size += info.Size()
		}
		return nil
	})
	return size
}

// readState reads the last pass's record. A missing or broken one reads as empty, which
// makes every unit count as used now.
func readState(dir string) map[string]unitRecord {
	content, err := os.ReadFile(filepath.Join(dir, stateFile))
	if err != nil {
		return nil
	}
	var state map[string]unitRecord
	if json.Unmarshal(content, &state) != nil {
		return nil
	}
	return state
}

func writeState(dir string, state map[string]unitRecord, now time.Time) error {
	content, err := json.Marshal(state)
	if err != nil {
		return err
	}
	tmp := filepath.Join(dir, stateFile+".tmp")
	if err := os.WriteFile(tmp, content, 0o644); err != nil {
		return err
	}
	if err := os.Chtimes(tmp, now, now); err != nil {
		return err
	}
	return os.Rename(tmp, filepath.Join(dir, stateFile))
}

// readsMoveAccessTime checks on a file of its own that the volume records reads the way
// `lastUses` needs (a `noatime` mount doesn't).
func readsMoveAccessTime(dir string) bool {
	probe, err := os.CreateTemp(dir, ".cmdr-atime-*")
	if err != nil {
		return false
	}
	defer func() { _ = os.Remove(probe.Name()) }()
	_, writeErr := probe.WriteString("x")
	if closeErr := probe.Close(); writeErr != nil || closeErr != nil {
		return false
	}
	if arm(probe.Name(), time.Now().Add(-time.Hour)) != nil {
		return false
	}
	if _, err := os.ReadFile(probe.Name()); err != nil {
		return false
	}
	info, err := os.Lstat(probe.Name())
	return err == nil && info != nil && accessTime(info).After(info.ModTime())
}
