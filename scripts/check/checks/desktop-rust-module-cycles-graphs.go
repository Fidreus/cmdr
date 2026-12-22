package checks

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

// How `module-cycles` gets its graphs: measured by cargo-modules, a few crates at a time,
// or from the per-crate cache.
//
// One crate's graph costs seconds (the app crate's, close to a minute) and moves only
// when something rust-analyzer resolves it from moves. So each graph is stored under a
// hash of everything that can reach it, and a run measures only the crates whose hash is
// new. The verdict always comes from every crate's graph, cached or measured: a run
// missing one fails, so a partial measurement never reaches the allowlist.
//
// What a graph depends on, and what each key therefore holds:
// `scripts/check/checks/DETAILS.md` § "The per-crate graph cache".

// moduleGraphCacheFormat is bumped when the key or the file format changes meaning.
const moduleGraphCacheFormat = "1"

// moduleGraphCacheTTL is how long an unused graph stays. A hit refreshes it.
const moduleGraphCacheTTL = 14 * 24 * time.Hour

// moduleGraphExtraInputs are read by the analysis and by no `rustCompileInputs` glob: the
// patched crates (`[patch.crates-io]` puts them in the graph) and cargo's own config.
var moduleGraphExtraInputs = []string{"vendor/**", ".cargo/**"}

// moduleGraphCacheDir is machine-wide on purpose: the key is content only, so every
// worktree shares it, and a fresh worktree starts with whatever any other one measured.
func moduleGraphCacheDir() (string, error) {
	cache := os.Getenv("XDG_CACHE_HOME")
	if cache == "" {
		home, err := os.UserHomeDir()
		if err != nil {
			return "", err
		}
		cache = filepath.Join(home, ".cache")
	}
	return filepath.Join(cache, "cmdr-check", "module-graphs"), nil
}

// moduleGraphTree is the content picture the keys are computed from.
type moduleGraphTree struct {
	crates rustCrateGraph
	// hashes maps every repo-relative input path to its content hash.
	hashes map[string]string
	// read returns a repo-relative file's content.
	read func(path string) (string, error)
	// environment is what sits outside the repo and can still change a graph.
	environment []string
}

// loadModuleGraphTree reads the tree. An error means "no cache this run": the caller
// measures every crate.
func loadModuleGraphTree(rootDir string) (moduleGraphTree, error) {
	crates, err := loadRustCrateGraph(rootDir)
	if err != nil {
		return moduleGraphTree{}, err
	}
	data, err := CollectRepoFingerprintData(rootDir)
	if err != nil {
		return moduleGraphTree{}, err
	}
	patterns := inputs(rustCompileInputs, moduleGraphExtraInputs)
	hashes := map[string]string{}
	for p, sha := range data.indexBlobs {
		if !data.deleted[p] && matchesAny(p, patterns) {
			hashes[p] = sha
		}
	}
	for p, sha := range data.dirtyContentHashes {
		if matchesAny(p, patterns) {
			hashes[p] = sha
		}
	}
	// Git leaves ignored files out of both lists, and an ignored source still compiles. Only
	// the source dirs are asked about: git would walk all of `target/` for a bare `*.rs`.
	args := []string{"ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", "vendor/**/*.rs"}
	for _, name := range sortedKeys(crates.dirs) {
		args = append(args, crates.dirs[name]+"/**/*.rs")
	}
	ignored, err := runGit(rootDir, args...)
	if err != nil {
		return moduleGraphTree{}, err
	}
	for _, p := range strings.Split(ignored, "\x00") {
		if p == "" || !matchesAny(p, patterns) {
			continue
		}
		if hashes[p], err = hashFileContent(filepath.Join(rootDir, p)); err != nil {
			return moduleGraphTree{}, err
		}
	}
	environment, err := moduleGraphEnvironment(rootDir)
	if err != nil {
		return moduleGraphTree{}, err
	}
	return moduleGraphTree{
		crates: crates,
		hashes: hashes,
		read: func(p string) (string, error) {
			content, err := os.ReadFile(filepath.Join(rootDir, filepath.FromSlash(p)))
			return string(content), err
		},
		environment: environment,
	}, nil
}

// moduleGraphEnvironment is everything outside the repo a graph can depend on: the host
// (build scripts and proc macros run on it), the variables that change cfgs, and the cargo
// config files cargo merges in from the parents and the home dir. Configs go in by content,
// deduplicated, so a worktree nested in its main clone keys like a lone checkout.
func moduleGraphEnvironment(rootDir string) ([]string, error) {
	seen := map[string]bool{}
	for _, kv := range os.Environ() {
		name, _, _ := strings.Cut(kv, "=")
		switch {
		case name == "CARGO_TARGET_DIR":
		case strings.Contains(name, "RUSTFLAGS"), name == "RUSTC", name == "RUSTC_BOOTSTRAP", name == "RUSTUP_TOOLCHAIN",
			strings.HasPrefix(name, "CARGO_BUILD_"), strings.HasPrefix(name, "CARGO_TARGET_"),
			strings.HasPrefix(name, "CARGO_PROFILE_"):
			seen["env "+kv] = true
		}
	}

	var dirs []string
	for dir := filepath.Clean(rootDir); ; dir = filepath.Dir(dir) {
		dirs = append(dirs, filepath.Join(dir, ".cargo"))
		if dir == filepath.Dir(dir) {
			break
		}
	}
	if cargoHome := os.Getenv("CARGO_HOME"); cargoHome != "" {
		dirs = append(dirs, cargoHome)
	} else if home, err := os.UserHomeDir(); err == nil {
		dirs = append(dirs, filepath.Join(home, ".cargo"))
	}
	for _, dir := range dirs {
		for _, name := range []string{"config", "config.toml"} {
			hash, err := hashFileContent(filepath.Join(dir, name))
			if errors.Is(err, os.ErrNotExist) {
				continue
			}
			if err != nil {
				return nil, err
			}
			seen["cargo config "+hash] = true
		}
	}
	return append(sortedKeys(seen), "host "+runtime.GOOS+"/"+runtime.GOARCH), nil
}

var (
	// manifestPathRe matches a `path = "…"` value in a manifest: a path dependency, a
	// patch, or a target's own source file.
	manifestPathRe = regexp.MustCompile(`\bpath\s*=\s*["']([^"']+)["']`)
	// rustPathAttrRe matches `#[path = "…"]`.
	rustPathAttrRe = regexp.MustCompile(`#!?\[[^\]]*\bpath\s*=\s*"([^"]*)"`)
	// rustIncludeRe matches an `include!(…)` and captures what follows the paren.
	// `include_str!` and `include_bytes!` add no modules, so they don't count.
	rustIncludeRe = regexp.MustCompile(`\binclude!\s*[(\[{]\s*([^;]*)`)
)

// keys returns each package's cache key. An error means no crate can be keyed.
//
// A key holds every input of the check except the sources of members the crate doesn't
// depend on (through any edge: normal, build, dev). Everything unowned (the lockfile, the
// toolchain pin, vendored patches, embedded files) and EVERY member's `Cargo.toml` stays in
// every key, because cargo unifies features across the workspace. A closure whose sources
// can read outside themselves gets the whole tree.
func (t moduleGraphTree) keys(packages []string) (map[string]string, error) {
	shared := newContentHash()
	members := map[string]*contentHash{}
	sources := map[string][]string{}
	for name := range t.crates.dirs {
		members[name] = newContentHash()
	}
	for _, p := range sortedKeys(t.hashes) {
		owner := t.crates.owner(p)
		if path.Base(p) == "Cargo.toml" {
			if err := t.checkManifestPaths(p); err != nil {
				return nil, err
			}
			owner = ""
		}
		member := members[owner]
		if member == nil { // no member's file, so it counts for all of them
			shared.add(p, t.hashes[p])
			continue
		}
		member.add(p, t.hashes[p])
		if strings.HasSuffix(p, ".rs") {
			sources[owner] = append(sources[owner], p)
		}
	}
	reachesOut := map[string]bool{}
	for name, files := range sources {
		out, err := t.readsOutside(t.crates.dirs[name], files)
		if err != nil {
			return nil, err
		}
		reachesOut[name] = out
	}

	keys := map[string]string{}
	for _, pkg := range packages {
		if _, known := t.crates.dirs[pkg]; !known {
			return nil, fmt.Errorf("cargo metadata lists no member %s", pkg)
		}
		closure := t.crates.dependencyClosure(pkg)
		for _, name := range closure {
			if reachesOut[name] {
				closure = sortedKeys(t.crates.dirs)
				break
			}
		}
		key := newContentHash()
		key.add("format", moduleGraphCacheFormat)
		key.add("tool", cargoModulesVersion)
		key.add("flags", strings.Join(moduleCyclesFlags, "\x00"))
		key.add("package", pkg)
		for _, line := range t.environment {
			key.add("environment", line)
		}
		key.add("shared", shared.sum())
		if err := addMembers(key, members, closure); err != nil {
			return nil, err
		}
		keys[pkg] = key.sum()
	}
	return keys, nil
}

// addMembers adds each named member's content to a key.
func addMembers(key *contentHash, members map[string]*contentHash, names []string) error {
	for _, name := range names {
		member := members[name]
		if member == nil {
			return fmt.Errorf("no content was read for the member %s", name)
		}
		key.add(name, member.sum())
	}
	return nil
}

// checkManifestPaths refuses a manifest naming a path outside what the keys cover: a
// dependency or patch pointed at a checkout next door is source no key can see.
func (t moduleGraphTree) checkManifestPaths(manifest string) error {
	content, err := t.read(manifest)
	if err != nil {
		return err
	}
	for _, match := range manifestPathRe.FindAllStringSubmatch(content, -1) {
		target := path.Join(path.Dir(manifest), match[1])
		if path.IsAbs(match[1]) || !(t.crates.owner(target+"/") != "" || strings.HasPrefix(target, "vendor/")) {
			return fmt.Errorf("%s names %s, which no cache key covers", manifest, match[1])
		}
	}
	return nil
}

// readsOutside says whether a member's sources can pull modules in from beyond its own
// dir: a `#[path]` that climbs out, an `include!` of anything but its build script's
// output, or a build script that builds paths of its own.
func (t moduleGraphTree) readsOutside(dir string, files []string) (bool, error) {
	for _, file := range files {
		content, err := t.read(file)
		if err != nil {
			return false, err
		}
		if file == dir+"/build.rs" && (strings.Contains(content, "..") || strings.Contains(content, "CARGO_MANIFEST_DIR")) {
			return true, nil
		}
		if !strings.Contains(content, "#[path") && !strings.Contains(content, "include!") && !strings.Contains(content, "cfg_attr") {
			continue
		}
		for _, match := range rustPathAttrRe.FindAllStringSubmatch(content, -1) {
			target := path.Join(path.Dir(file), match[1])
			if path.IsAbs(match[1]) || !strings.HasPrefix(target, dir+"/") {
				return true, nil
			}
		}
		for _, match := range rustIncludeRe.FindAllStringSubmatch(content, -1) {
			if !strings.HasPrefix(match[1], `concat!(env!("OUT_DIR")`) {
				return true, nil
			}
		}
	}
	return false, nil
}

// dependencyClosure is the package plus every member it reaches, sorted.
func (g rustCrateGraph) dependencyClosure(pkg string) []string {
	var out []string
	for _, name := range sortedKeys(g.dirs) {
		for _, dependent := range g.closeOverDependents(map[string]bool{name: true}) {
			if dependent == pkg {
				out = append(out, name)
				break
			}
		}
	}
	return out
}

// contentHash accumulates name/value pairs into one hash.
type contentHash struct{ buf strings.Builder }

func newContentHash() *contentHash { return &contentHash{} }

func (h *contentHash) add(name, value string) {
	fmt.Fprintf(&h.buf, "%d:%s%d:%s", len(name), name, len(value), value)
}

func (h *contentHash) sum() string {
	sum := sha256.Sum256([]byte(h.buf.String()))
	return hex.EncodeToString(sum[:])
}

func moduleGraphHeader(pkg, key, dot string) string {
	sum := sha256.Sum256([]byte(dot))
	return fmt.Sprintf("// cmdr module graph %s %s %s %s\n", moduleGraphCacheFormat, pkg, key, hex.EncodeToString(sum[:]))
}

func moduleGraphFile(dir, pkg, key string) string {
	return filepath.Join(dir, pkg+"-"+key+".dot")
}

// loadCachedModuleGraph returns the stored DOT for a key. Anything but an intact file
// written for exactly this package and key is a miss.
func loadCachedModuleGraph(dir, pkg, key string) (string, bool) {
	file := moduleGraphFile(dir, pkg, key)
	content, err := os.ReadFile(file)
	if err != nil {
		return "", false
	}
	header, dot, found := strings.Cut(string(content), "\n")
	if !found || header+"\n" != moduleGraphHeader(pkg, key, dot) || checkModuleGraphOutput(pkg, dot) != nil {
		return "", false
	}
	now := time.Now()
	_ = os.Chtimes(file, now, now) // the TTL counts from the last use
	return dot, true
}

// storeModuleGraph writes one graph atomically.
func storeModuleGraph(dir, pkg, key, dot string) error {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".tmp-*")
	if err != nil {
		return err
	}
	defer func() { _ = os.Remove(tmp.Name()) }()
	if _, err := tmp.WriteString(moduleGraphHeader(pkg, key, dot) + dot); err != nil {
		_ = tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmp.Name(), moduleGraphFile(dir, pkg, key))
}

// pruneModuleGraphs drops the graphs nothing asked for within the TTL.
func pruneModuleGraphs(dir string, now time.Time) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	for _, e := range entries {
		if info, err := e.Info(); err == nil && now.Sub(info.ModTime()) > moduleGraphCacheTTL {
			_ = os.Remove(filepath.Join(dir, e.Name()))
		}
	}
}

// checkModuleGraphOutput refuses output holding no crate root: cargo-modules exiting 0
// with an empty graph would read as "no tangles left" and shrink the allowlist.
func checkModuleGraphOutput(pkg, dot string) error {
	if parseModuleGraph(pkg, dot).root == "" {
		return fmt.Errorf("cargo-modules printed no module graph for %s", pkg)
	}
	return nil
}

// runCargoModules prints one crate's module graph as DOT. cargo-modules takes no
// `--locked`: it loads the workspace rust-analyzer-style rather than resolving
// dependencies, so there's no resolution for a lockfile to pin.
func runCargoModules(rootDir, pkg string) (string, error) {
	args := append([]string{"modules", "dependencies", "--lib", "--package", pkg}, moduleCyclesFlags...)
	cmd := exec.Command("cargo", args...)
	cmd.Dir = rootDir
	output, err := RunCommand(cmd, true)
	if err != nil {
		return "", fmt.Errorf("cargo-modules couldn't read %s\n%s", pkg, indentOutput(output))
	}
	if err := checkModuleGraphOutput(pkg, output); err != nil {
		return "", fmt.Errorf("%w\n%s", err, indentOutput(output))
	}
	return output, nil
}

// buildModuleGraphPrerequisites builds the build scripts and proc macros every crate's
// analysis loads, with the arguments rust-analyzer's own loader uses
// (`ra_ap_project_model` 0.0.358, `build_dependencies.rs`), so each cargo-modules process
// finds them fresh. It also closes a silent hole: that loader IGNORES a failed build, and
// a crate analyzed without its build script's cfgs loses every module gated on them, which
// reads as fewer tangles.
//
// On a Mac any failure is one. CI's Linux host can't cross-compile the C++ some third-party
// build scripts want for the macOS target, and no graph holds those crates (`--no-externs`),
// so there the question is the one that matters: did every member's own build script run?
func buildModuleGraphPrerequisites(rootDir string) error {
	cmd := exec.Command("cargo", "check", "--quiet", "--workspace", "--target", moduleCyclesTarget,
		"--keep-going", "--compile-time-deps", "--all-targets", "-Zunstable-options", "--message-format=json")
	cmd.Dir = rootDir
	// Lets the pinned stable cargo take `--compile-time-deps`, as rust-analyzer does.
	cmd.Env = withCargoJobs(append(os.Environ(), "__CARGO_TEST_CHANNEL_OVERRIDE_DO_NOT_USE_THIS=nightly"), 4)
	var stdout, stderr bytes.Buffer
	cmd.Stdout, cmd.Stderr = &stdout, &stderr
	err := cmd.Run()
	if err == nil {
		return nil
	}
	if runtime.GOOS != "darwin" {
		crates, graphErr := loadRustCrateGraph(rootDir)
		if graphErr != nil {
			return graphErr
		}
		scripted := map[string]string{}
		for name, dir := range crates.dirs {
			if fileExists(filepath.Join(rootDir, dir, "build.rs")) {
				scripted[name] = filepath.Join(rootDir, dir)
			}
		}
		missing := membersWithoutBuildScriptRun(stdout.Bytes(), scripted)
		if len(missing) == 0 {
			return nil
		}
		err = fmt.Errorf("%w; no build script run for %s", err, strings.Join(missing, ", "))
	}
	return fmt.Errorf("the build scripts and proc macros the module graphs need don't build (%w)\n%s", err, indentOutput(stderr.String()))
}

// membersWithoutBuildScriptRun names the members (name to absolute dir) whose build script
// cargo's JSON messages don't report as run, sorted.
func membersWithoutBuildScriptRun(messages []byte, members map[string]string) []string {
	ran := map[string]bool{}
	for _, line := range bytes.Split(messages, []byte("\n")) {
		var message struct {
			Reason    string `json:"reason"`
			PackageID string `json:"package_id"`
		}
		if json.Unmarshal(line, &message) != nil || message.Reason != "build-script-executed" {
			continue
		}
		dir, _, _ := strings.Cut(strings.TrimPrefix(message.PackageID, "path+file://"), "#")
		ran[dir] = true
	}
	var missing []string
	for _, name := range sortedKeys(members) {
		if !ran[filepath.ToSlash(members[name])] {
			missing = append(missing, name)
		}
	}
	return missing
}

// moduleGraphWorkers bounds how many cargo-modules processes run at once. The app crate's
// takes ~4 GB, the others far less, and a CI runner has 16.
const moduleGraphWorkers = 3

// moduleGraphs is how a run gets its graphs, with the three outside effects as fields so
// the caching and the fail-closed paths are testable without cargo-modules.
type moduleGraphs struct {
	// dir is the cache, or "" to measure everything and store nothing.
	dir string
	// keys computes the cache keys of the current tree.
	keys func() (map[string]string, error)
	// prepare runs once before the first measurement.
	prepare func() error
	measure func(pkg string) (string, error)
}

// collect returns every package's DOT and how many it had to measure. It's all or
// nothing: one crate it can neither load nor measure is an error, so no caller ever judges
// (or shrink-wraps the allowlist from) a partial picture.
func (g moduleGraphs) collect(packages []string) (dots map[string]string, measured int, err error) {
	var keys map[string]string
	if g.dir != "" {
		// A tree that can't be keyed is measured in full.
		keys, _ = g.keys()
	}

	dots = map[string]string{}
	var missing []string
	for _, pkg := range packages {
		if key := keys[pkg]; key != "" {
			if dot, hit := loadCachedModuleGraph(g.dir, pkg, key); hit {
				dots[pkg] = dot
				continue
			}
		}
		missing = append(missing, pkg)
	}
	if len(missing) == 0 {
		return dots, 0, nil
	}
	if err := g.prepare(); err != nil {
		return nil, 0, err
	}

	fresh, errs := g.measureAll(missing)

	// A file edited while cargo-modules read it would file the new graph under the old
	// content's key, so only a key that still holds is stored under.
	var after map[string]string
	if keys != nil {
		after, _ = g.keys()
	}
	for i, pkg := range missing {
		if errs[i] != nil {
			continue
		}
		dots[pkg] = fresh[i]
		if key := keys[pkg]; key != "" && key == after[pkg] {
			_ = storeModuleGraph(g.dir, pkg, key, fresh[i]) // costs the next run a measurement
		}
	}
	if err := errors.Join(errs...); err != nil {
		return nil, 0, err
	}
	return dots, len(missing), nil
}

// measureAll measures the packages on `moduleGraphWorkers` workers, in the order given (the
// app crate, by far the longest, sorts first). Results line up with packages.
func (g moduleGraphs) measureAll(packages []string) (dots []string, errs []error) {
	dots = make([]string, len(packages))
	errs = make([]error, len(packages))
	var next atomic.Int64
	var wg sync.WaitGroup
	for range min(moduleGraphWorkers, len(packages)) {
		wg.Go(func() {
			for i := int(next.Add(1)) - 1; i < len(packages); i = int(next.Add(1)) - 1 {
				dots[i], errs[i] = g.measure(packages[i])
			}
		})
	}
	wg.Wait()
	return dots, errs
}

// newModuleGraphs wires collect to the real tree. CI reads the cache too (the key is the
// content), and a local `--fresh` doesn't.
func newModuleGraphs(ctx *CheckContext) moduleGraphs {
	g := moduleGraphs{
		prepare: func() error { return buildModuleGraphPrerequisites(ctx.RootDir) },
		measure: func(pkg string) (string, error) { return runCargoModules(ctx.RootDir, pkg) },
	}
	if !ctx.CI && !ctx.ReuseArtifacts {
		return g
	}
	dir, err := moduleGraphCacheDir()
	if err != nil {
		return g
	}
	pruneModuleGraphs(dir, time.Now())
	g.dir = dir
	g.keys = func() (map[string]string, error) {
		packages, err := moduleCyclesPackages(ctx.RootDir)
		if err != nil {
			return nil, err
		}
		tree, err := loadModuleGraphTree(ctx.RootDir)
		if err != nil {
			return nil, err
		}
		return tree.keys(packages)
	}
	return g
}
