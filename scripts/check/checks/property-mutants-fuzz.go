package checks

import (
	"compress/gzip"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
)

// fuzzPropertyKind: every target in `fuzz/` is a property. Its catcher is one
// input, run once through the target the way `fuzz/DETAILS.md` reproduces a
// finding, so a record is deterministic where a fuzzing run would not be.
var fuzzPropertyKind = propertyKind{
	name:        "fuzz",
	properties:  fuzzTargetNames,
	checkRecord: checkFuzzMutantRecord,
	prepare:     ensureNightlyToolchain,
	run:         runFuzzMutantCatcher,
}

// fuzzBinNamePattern reads a `[[bin]]` table's `name = "…"` line.
var fuzzBinNamePattern = regexp.MustCompile(`^name\s*=\s*"([^"]+)"`)

// fuzzTargetNames reads the target names from `fuzz/Cargo.toml`, the list
// `cargo fuzz list` prints, without needing the nightly to ask it.
func fuzzTargetNames(rootDir string) ([]string, error) {
	data, err := os.ReadFile(filepath.Join(rootDir, "fuzz", "Cargo.toml"))
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	var names []string
	inBin := false
	for line := range strings.SplitSeq(string(data), "\n") {
		line = strings.TrimSpace(line)
		if strings.HasPrefix(line, "[") {
			inBin = line == "[[bin]]"
			continue
		}
		if m := fuzzBinNamePattern.FindStringSubmatch(line); inBin && m != nil {
			names = append(names, m[1])
			inBin = false
		}
	}
	return names, nil
}

// checkFuzzMutantRecord: a fuzz record names the input that reaches the
// property, and that input is part of the target's corpus (a seed, or a
// gzipped large seed the fuzz lane unpacks), so the mutant run doubles as the
// coverage witness: every fuzzing run starts from an input that reaches the
// property.
func checkFuzzMutantRecord(rootDir string, r mutantRecord) []string {
	if r.Input == "" {
		return []string{"`input` is empty; a fuzz record names the input its target fails on"}
	}
	if !isRepoRelative(r.Input) {
		return []string{fmt.Sprintf("`input` %q isn't a repo-relative path", r.Input)}
	}
	info, err := os.Stat(filepath.Join(rootDir, filepath.FromSlash(r.Input)))
	if err != nil || !info.Mode().IsRegular() {
		return []string{fmt.Sprintf("`input` %s isn't a file", r.Input)}
	}
	_, target := r.kindAndName()
	inSeeds := strings.HasPrefix(r.Input, "fuzz/seeds/"+target+"/")
	inLargeSeeds := strings.HasPrefix(r.Input, "fuzz/large-seeds/"+target+"/") && strings.HasSuffix(r.Input, ".gz")
	if !inSeeds && !inLargeSeeds {
		return []string{fmt.Sprintf("`input` %s isn't in the target's corpus; put it in `fuzz/seeds/%s/`, "+
			"or gzipped in `fuzz/large-seeds/%s/`", r.Input, target, target)}
	}
	return nil
}

// runFuzzMutantCatcher builds the record's target in tree's `fuzz/` and runs
// its input through it once. A non-zero exit after a good build is the target
// going red: a panic, or `-timeout` for a hang.
func runFuzzMutantCatcher(tree string, r mutantRecord) (mutantRun, error) {
	_, target := r.kindAndName()
	fuzzDir := filepath.Join(tree, "fuzz")
	if output, err := RunCommand(fuzzMutantBuildCmd(fuzzDir, target), true); err != nil {
		return mutantRun{}, fmt.Errorf("the target doesn't build\n%s", indentOutput(trimBuildNoise(output)))
	}

	input, cleanup, err := materializeFuzzInput(filepath.Join(tree, filepath.FromSlash(r.Input)))
	if err != nil {
		return mutantRun{}, err
	}
	defer cleanup()
	// A red run saves its input here; the record already has it.
	artifacts, err := os.MkdirTemp("", "cmdr-mutant-artifacts-*")
	if err != nil {
		return mutantRun{}, err
	}
	defer func() { _ = os.RemoveAll(artifacts) }()
	runCmd := exec.Command(filepath.Join(fuzzMutantTargetDir(fuzzDir), "debug", target),
		input, "-timeout=20", "-artifact_prefix="+artifacts+string(filepath.Separator))
	runCmd.Dir = fuzzDir
	output, err := RunCommand(runCmd, true)
	var exitErr *exec.ExitError
	switch {
	case err == nil:
		return mutantRun{output: output}, nil
	case errors.As(err, &exitErr):
		return mutantRun{failed: true, output: fuzzFindingReport(output)}, nil
	default:
		return mutantRun{}, fmt.Errorf("couldn't run the target: %w", err)
	}
}

// fuzzMutantBuildCmd builds one target to replay one input, which is all a
// mutant needs: cargo's dev profile (debug assertions and overflow checks on, as
// the lane's `-O -a` has them), incremental, with none of cargo-fuzz's sanitizer
// and coverage flags. The lane's build recompiles whole crates optimized per
// mutant and takes over ten times as long, and every record's `expect` is an
// assertion's own message, which needs no sanitizer (`DETAILS.md` § "Property
// mutants"). `--cfg fuzzing` is what cargo-fuzz sets. Every target gets every
// flagged target's flags, so they all share one build of the dependencies.
func fuzzMutantBuildCmd(fuzzDir, target string) *exec.Cmd {
	cmd := exec.Command("cargo", "+"+nightlyToolchain, "build", "--bin", target, "--target-dir", fuzzMutantTargetDir(fuzzDir))
	cmd.Dir = fuzzDir
	flags := []string{"--cfg fuzzing"}
	for _, name := range sortedKeys(fuzzTargetRustflags) {
		flags = append(flags, fuzzTargetRustflags[name])
	}
	cmd.Env = append(withRustflags(os.Environ(), strings.Join(flags, " ")),
		"CARGO_INCREMENTAL=1", "CARGO_PROFILE_DEV_DEBUG=0")
	return cmd
}

// fuzzMutantTargetDir is the mutant builds' cargo target dir, in the mirror.
func fuzzMutantTargetDir(fuzzDir string) string {
	return filepath.Join(fuzzDir, "target", "mutants")
}

// materializeFuzzInput returns a path libFuzzer can read: the input itself, or
// a decompressed copy of a `.gz` one, which is how a large seed (a READ past
// 1 MiB, say) stays small in git.
func materializeFuzzInput(path string) (string, func(), error) {
	if !strings.HasSuffix(path, ".gz") {
		return path, func() {}, nil
	}
	compressed, err := os.Open(path)
	if err != nil {
		return "", nil, err
	}
	defer compressed.Close()
	reader, err := gzip.NewReader(compressed)
	if err != nil {
		return "", nil, fmt.Errorf("%s: %w", path, err)
	}
	out, err := os.CreateTemp("", "cmdr-mutant-input-*")
	if err != nil {
		return "", nil, err
	}
	cleanup := func() { _ = os.Remove(out.Name()) }
	if _, err := io.Copy(out, reader); err != nil {
		_ = out.Close()
		cleanup()
		return "", nil, fmt.Errorf("%s: %w", path, err)
	}
	if err := out.Close(); err != nil {
		cleanup()
		return "", nil, err
	}
	return out.Name(), cleanup, nil
}
