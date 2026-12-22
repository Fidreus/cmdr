// Package targetseed keeps one seed: the third-party build units of the last landed
// worktree's `target/`, which new worktrees clone so their first Rust build compiles only
// this repo's own crates.
//
// The rule everything rests on: a seed holds ONLY units of registry and git packages. Their
// sources never change under a given unit hash, so no seed can make an edited file look
// built, whatever commit, checkout time, or fixture the new worktree has. Our own crates'
// units are what caused both false greens of getcmdr/cmdr#2169, and they're left out by
// construction: the seed is built by moving known-good units IN, never by deleting bad ones.
//
// Steps: `Take` (teardown: qualify, one rename), `Keep` (background: build the seed, swap it
// in), `Clone` (a new worktree's warm-up). Mechanism, races, and measurements:
// `scripts/worktree-hooks/DETAILS.md` § "The target seed".
package targetseed

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"cmdr/scripts/check/targetprune"
)

// Seeder is one repo's seed.
type Seeder struct {
	// Main is the main clone's real path; the store lives under it.
	Main string
	// App is the package that depends on (nearly) everything. A worktree that compiled it
	// has current third-party units; one that never did has nothing worth keeping.
	App string
	// MaxBytes caps the seed's apparent size, an upper bound on what it really costs.
	MaxBytes int64
	// MinFree is the free space under which no seed is kept.
	MinFree int64
	// Wait bounds how long `Keep` waits for another `Keep` or for a clone in progress.
	Wait time.Duration

	// free reads the free space; tests replace it.
	free func(string) (int64, error)
	// now is the clock; tests replace it.
	now func() time.Time
}

// New opens the repo's seed with the real limits.
func New(mainClone, app string) (*Seeder, error) {
	real, err := filepath.EvalSymlinks(mainClone)
	if err != nil {
		return nil, err
	}
	return &Seeder{
		Main: real, App: app,
		MaxBytes: 40e9, MinFree: 30 << 30, Wait: 10 * time.Minute,
		free: freeBytes, now: time.Now,
	}, nil
}

const (
	worktreesDir = ".claude/worktrees"
	// storeName starts with a dot, which no worktree slug can.
	storeName    = ".target-seed"
	currentName  = "current"
	manifestName = "seed.json"
	// incomingPrefix marks a taken `target/` waiting for `Keep`; the Unix time follows.
	incomingPrefix = "incoming-"
	// abandonedAfter is when a taken `target/` nobody is processing counts as a leftover of
	// a stopped run.
	abandonedAfter = time.Hour
	// cloneWait is how long a warm-up waits out a swap, which holds the lock for two renames.
	cloneWait = 30 * time.Second
)

func (s *Seeder) store() string   { return filepath.Join(s.Main, worktreesDir, storeName) }
func (s *Seeder) current() string { return filepath.Join(s.store(), currentName) }

// swapLock is held shared by every clone and exclusively by a swap, so a swap never pulls a
// seed from under its reader. keepLock lets one `Keep` work at a time.
func (s *Seeder) swapLock() string { return filepath.Join(s.store(), ".swap-lock") }
func (s *Seeder) keepLock() string { return filepath.Join(s.store(), ".keep-lock") }

// manifest describes a taken `target/`, then the seed made from it.
type manifest struct {
	Source    string    `json:"source"`
	Head      string    `json:"head"`
	Toolchain string    `json:"toolchain"`
	Lock      string    `json:"lock"`
	Made      time.Time `json:"made"`
	Units     int       `json:"units,omitempty"`
	// Roles is how many distinct things the seed's units build, whatever their generation.
	Roles int   `json:"roles,omitempty"`
	Files int   `json:"files,omitempty"`
	Bytes int64 `json:"bytes,omitempty"`
	// Rewrite lists the build scripts' text files that name their `target/` by absolute
	// path. Each clone points its copies at itself.
	Rewrite []string `json:"rewrite,omitempty"`
}

func readManifest(dir string) (manifest, error) {
	var m manifest
	content, err := os.ReadFile(filepath.Join(dir, manifestName))
	if err != nil {
		return m, err
	}
	return m, json.Unmarshal(content, &m)
}

func writeManifest(dir string, m manifest) error {
	content, err := json.Marshal(m)
	if err != nil {
		return err
	}
	return os.WriteFile(filepath.Join(dir, manifestName), content, 0o644)
}

// Declined is a normal "no": nothing went wrong, and the caller does what it always did.
type Declined struct{ Why string }

func (d Declined) Error() string { return d.Why }

func declined(format string, args ...any) error { return Declined{Why: fmt.Sprintf(format, args...)} }

// Take moves a landed worktree's `target/` into the store and returns where it went. It's
// one rename, right before the teardown deletes the worktree; `GiveBack` undoes it.
func (s *Seeder) Take(worktree string) (string, error) {
	worktree, err := filepath.EvalSymlinks(worktree)
	if err != nil {
		return "", err
	}
	target := filepath.Join(worktree, "target")
	if info, err := os.Lstat(target); err != nil || !info.IsDir() {
		return "", declined("it has no target/ of its own")
	}
	if _, err := os.Lstat(filepath.Join(worktree, ".warming-worktree")); err == nil {
		return "", declined("it's still warming")
	}
	m, lockContent, err := s.qualify(worktree)
	if err != nil {
		return "", err
	}
	release, free, err := targetprune.HoldBuildLocks(target)
	if err != nil {
		return "", err
	}
	if !free {
		return "", declined("a cargo is building in it")
	}
	defer release()

	if err := os.MkdirAll(s.store(), 0o755); err != nil {
		return "", err
	}
	taken, err := os.MkdirTemp(s.store(), incomingPrefix+strconv.FormatInt(s.now().Unix(), 10)+"-")
	if err != nil {
		return "", err
	}
	err = errors.Join(
		writeManifest(taken, m),
		os.WriteFile(filepath.Join(taken, "Cargo.lock"), lockContent, 0o644),
	)
	if err == nil {
		err = os.Rename(target, filepath.Join(taken, "target"))
	}
	if err != nil {
		_ = os.RemoveAll(taken)
		return "", err
	}
	return taken, nil
}

// qualify says whether a worktree's `target/` is worth keeping: clean, on a commit in
// `main`, with `main`'s `Cargo.lock` and toolchain, and the app compiled there since its
// checkout (a cloned unit is older than the checkout).
func (s *Seeder) qualify(worktree string) (manifest, []byte, error) {
	var m manifest
	head, err := git(worktree, "rev-parse", "HEAD")
	if err != nil {
		return m, nil, err
	}
	mainRef := ""
	for _, ref := range []string{"refs/heads/main", "refs/remotes/origin/main"} {
		if _, err := git(s.Main, "merge-base", "--is-ancestor", head, ref); err == nil {
			mainRef = ref
			break
		}
	}
	if mainRef == "" {
		return m, nil, declined("its branch isn't on main")
	}
	if dirty, err := git(worktree, "status", "--porcelain"); err != nil || dirty != "" {
		return m, nil, errors.Join(err, declined("it has uncommitted changes"))
	}
	lock, err := os.ReadFile(filepath.Join(worktree, "Cargo.lock"))
	if err != nil {
		return m, nil, declined("it has no Cargo.lock")
	}
	toolchain, err := os.ReadFile(filepath.Join(worktree, "rust-toolchain.toml"))
	if err != nil {
		return m, nil, declined("it pins no toolchain")
	}
	for name, mine := range map[string][]byte{"Cargo.lock": lock, "rust-toolchain.toml": toolchain} {
		mains, err := git(s.Main, "show", mainRef+":"+name)
		if err != nil {
			return m, nil, err
		}
		if strings.TrimSpace(string(mine)) != mains {
			return m, nil, declined("main has another %s by now", name)
		}
	}
	checkout, err := os.Stat(filepath.Join(worktree, ".git"))
	if err != nil {
		return m, nil, err
	}
	if !s.builtAppSince(filepath.Join(worktree, "target"), checkout.ModTime()) {
		return m, nil, declined("%s was never built in it", s.App)
	}
	return manifest{Source: worktree, Head: head, Toolchain: digest(toolchain), Lock: digest(lock), Made: s.now()}, lock, nil
}

// builtAppSince looks for a finished unit of the app itself. Its build script doesn't
// count: that compiles long before the last third-party crate does.
func (s *Seeder) builtAppSince(target string, since time.Time) bool {
	for _, dir := range targetprune.ProfileDirs(target) {
		hashes, _ := os.ReadDir(filepath.Join(dir, "build", s.App))
		for _, h := range hashes {
			stem, ok := finishedUnit(filepath.Join(dir, "build", s.App, h.Name()))
			if !ok || strings.Contains(stem, "build-script") {
				continue
			}
			info, err := os.Stat(filepath.Join(dir, "build", s.App, h.Name(), "fingerprint", stem))
			if err == nil && info.ModTime().After(since) {
				return true
			}
		}
	}
	return false
}

// GiveBack returns a taken `target/` to a worktree whose teardown was refused.
func (s *Seeder) GiveBack(taken, worktree string) error {
	if err := s.ownsTaken(taken); err != nil {
		return err
	}
	if err := os.Rename(filepath.Join(taken, "target"), filepath.Join(worktree, "target")); err != nil {
		return err
	}
	return os.RemoveAll(taken)
}

func (s *Seeder) ownsTaken(taken string) error {
	if filepath.Dir(taken) != s.store() || !strings.HasPrefix(filepath.Base(taken), incomingPrefix) {
		return fmt.Errorf("%s isn't a taken target/ of this repo", taken)
	}
	return nil
}

// Clone puts a copy of the seed at `<worktree>/target`, assembled in staging (which the
// caller cleans up) and renamed in whole. Declined means there's no seed to use.
func (s *Seeder) Clone(worktree, staging string) (string, error) {
	start := s.now()
	worktree, err := filepath.EvalSymlinks(worktree)
	if err != nil {
		return "", err
	}
	if _, err := os.Stat(s.current()); err != nil {
		return "", declined("no seed yet")
	}
	unlock, ok, err := lockFile(s.swapLock(), true, cloneWait)
	if err != nil {
		return "", err
	}
	if !ok {
		return "", declined("a seed swap didn't finish")
	}
	defer unlock()

	m, err := readManifest(s.current())
	if err != nil {
		return "", err
	}
	toolchain, err := os.ReadFile(filepath.Join(worktree, "rust-toolchain.toml"))
	if err != nil || digest(toolchain) != m.Toolchain {
		return "", declined("the seed is from another toolchain")
	}
	if err := os.RemoveAll(staging); err != nil {
		return "", err
	}
	if err := cloneTree(filepath.Join(s.current(), "target"), staging); err != nil {
		_ = os.RemoveAll(staging)
		return "", err
	}
	if err := s.repoint(staging, m.Rewrite, filepath.Join(worktree, "target")); err != nil {
		_ = os.RemoveAll(staging)
		return "", err
	}
	// rename(2) refuses a non-empty target/: a build that didn't wait made it, and it stays.
	if err := os.Rename(staging, filepath.Join(worktree, "target")); err != nil {
		_ = os.RemoveAll(staging)
		return "a build made target/ before the clone finished; keeping it (cold build)", nil
	}
	msg := fmt.Sprintf("target/ cloned from the seed of %s (%d third-party units, %d files) in %s",
		filepath.Base(m.Source), m.Units, m.Files, s.now().Sub(start).Round(100*time.Millisecond))
	if lock, err := os.ReadFile(filepath.Join(worktree, "Cargo.lock")); err == nil && digest(lock) != m.Lock {
		msg += "; Cargo.lock differs, so the crates it moved rebuild"
	}
	return msg, nil
}

// targetPaths matches the `target/` of the main clone or of any worktree, dead or alive, in
// a build script's output.
func (s *Seeder) targetPaths() *regexp.Regexp {
	return regexp.MustCompile(regexp.QuoteMeta(s.Main) + `(?:/\.claude/worktrees/[^/\s"']+)?/target/`)
}

// repoint makes the build scripts' text outputs in a copy name the copy's own final place.
// Tauri's are lists of files that OUR build script opens, so left alone they'd break every
// worktree once the seed's source is gone. Write times stay: cargo compares them.
func (s *Seeder) repoint(tree string, files []string, target string) error {
	paths := s.targetPaths()
	return inParallel(len(files), func(i int) error {
		path := filepath.Join(tree, files[i])
		info, err := os.Lstat(path)
		if err != nil {
			return err
		}
		content, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		content = paths.ReplaceAllLiteral(content, []byte(target+"/"))
		if err := os.WriteFile(path, content, info.Mode().Perm()); err != nil {
			return err
		}
		return os.Chtimes(path, info.ModTime(), info.ModTime())
	})
}

// DropIfTight deletes what stopped runs left, and the seed itself when the disk has under
// MinFree left. A `Keep` or a clone in progress wins: the next call gets it.
func (s *Seeder) DropIfTight() (string, error) {
	if _, err := os.Stat(s.store()); err != nil {
		return "", nil
	}
	if unlock, ok, err := lockFile(s.keepLock(), false, 0); err == nil && ok {
		s.sweepLeftovers("")
		unlock()
	}
	if _, err := os.Stat(s.current()); err != nil {
		return "", nil
	}
	free, err := s.free(s.Main)
	if err != nil || free >= s.MinFree {
		return "", err
	}
	unlock, ok, err := lockFile(s.swapLock(), false, 0)
	if err != nil || !ok {
		return "", err
	}
	gone := s.scratch("old")
	err = os.Rename(s.current(), gone)
	unlock()
	if err != nil {
		return "", err
	}
	return fmt.Sprintf("dropped the target/ seed: only %d GiB free", free>>30), os.RemoveAll(gone)
}

// scratch names a dir in the store that only this process uses.
func (s *Seeder) scratch(kind string) string {
	return filepath.Join(s.store(), fmt.Sprintf("%s-%d-%d", kind, s.now().UnixNano(), os.Getpid()))
}

func git(dir string, args ...string) (string, error) {
	out, err := exec.Command("git", append([]string{"-C", dir}, args...)...).Output()
	if err != nil {
		return "", fmt.Errorf("git %s in %s: %w", strings.Join(args, " "), dir, err)
	}
	return strings.TrimSpace(string(out)), nil
}

func digest(content []byte) string {
	sum := sha256.Sum256(content)
	return hex.EncodeToString(sum[:])
}

// finishedUnit returns the stem of a unit cargo finished: one fingerprint, not empty. Cargo
// empties it before it starts a rebuild and fills it in only after success.
func finishedUnit(unit string) (stem string, ok bool) {
	entries, err := os.ReadDir(filepath.Join(unit, "fingerprint"))
	if err != nil {
		return "", false
	}
	for _, e := range entries {
		if name, isJSON := strings.CutSuffix(e.Name(), ".json"); isJSON {
			if stem != "" {
				return "", false
			}
			stem = name
		}
	}
	if stem == "" {
		return "", false
	}
	content, err := os.ReadFile(filepath.Join(unit, "fingerprint", stem))
	return stem, err == nil && len(bytes.TrimSpace(content)) > 0
}

// isText says a file is one whose paths can be rewritten: no NUL byte.
func isText(content []byte) bool { return bytes.IndexByte(content, 0) < 0 }

// cloneTree clones every file under from into a new dir to, `cloners` at once.
func cloneTree(from, to string) error {
	var files []string
	err := filepath.WalkDir(from, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(from, path)
		if err != nil {
			return err
		}
		if d.IsDir() {
			return os.MkdirAll(filepath.Join(to, rel), 0o755)
		}
		files = append(files, rel)
		return nil
	})
	if err != nil {
		return err
	}
	return inParallel(len(files), func(i int) error {
		return cloneFile(filepath.Join(from, files[i]), filepath.Join(to, files[i]))
	})
}
