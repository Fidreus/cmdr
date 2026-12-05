package checks

import (
	"bytes"
	"compress/gzip"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"testing"
)

func TestUnpackLargeSeeds_WritesEachSeedDecompressed(t *testing.T) {
	fuzzDir := t.TempDir()
	var packed bytes.Buffer
	writer := gzip.NewWriter(&packed)
	if _, err := writer.Write([]byte("a large seed")); err != nil {
		t.Fatal(err)
	}
	if err := writer.Close(); err != nil {
		t.Fatal(err)
	}
	writeTestFile(t, fuzzDir, "large-seeds/t/big.bin.gz", packed.String())
	writeTestFile(t, fuzzDir, "target/large-seeds/t/stale.bin", "a seed someone deleted")

	dir, err := unpackLargeSeeds(fuzzDir, "t")
	if err != nil {
		t.Fatal(err)
	}

	if dir != filepath.Join("target", "large-seeds", "t") {
		t.Errorf("dir = %q", dir)
	}
	got, err := os.ReadFile(filepath.Join(fuzzDir, dir, "big.bin"))
	if err != nil || string(got) != "a large seed" {
		t.Errorf("got %q, %v", got, err)
	}
	if _, err := os.Stat(filepath.Join(fuzzDir, dir, "stale.bin")); !os.IsNotExist(err) {
		t.Errorf("a stale unpacked seed survived: %v", err)
	}
}

func TestUnpackLargeSeeds_NoneIsNoDir(t *testing.T) {
	dir, err := unpackLargeSeeds(t.TempDir(), "t")
	if err != nil || dir != "" {
		t.Errorf("got %q, %v", dir, err)
	}
}

func TestSelectNamed_EmptyFiltersKeepEverything(t *testing.T) {
	got, err := selectNamed([]string{"a", "b", "c"}, "", "", "fuzz target")
	if err != nil || !slices.Equal(got, []string{"a", "b", "c"}) {
		t.Errorf("got %v, %v", got, err)
	}
}

func TestSelectNamed_OnlyAndSkipNarrowInListedOrder(t *testing.T) {
	got, err := selectNamed([]string{"a", "b", "c", "d"}, " d, a ,b", "b", "fuzz target")
	if err != nil || !slices.Equal(got, []string{"a", "d"}) {
		t.Errorf("got %v, %v", got, err)
	}
	got, err = selectNamed([]string{"a", "b", "c"}, "", "b,", "fuzz target")
	if err != nil || !slices.Equal(got, []string{"a", "c"}) {
		t.Errorf("got %v, %v", got, err)
	}
}

// A typo in a CI job's filter must fail the job, not quietly run nothing (or
// everything but what it meant to skip).
func TestSelectNamed_AnUnknownNameFails(t *testing.T) {
	for _, tc := range []struct{ only, skip string }{{"a,typo", ""}, {"", "typo"}} {
		_, err := selectNamed([]string{"a", "b"}, tc.only, tc.skip, "fuzz target")
		if err == nil || !strings.Contains(err.Error(), "typo") {
			t.Errorf("only=%q skip=%q: want an error naming the typo, got %v", tc.only, tc.skip, err)
		}
	}
}

func TestSelectNamed_SelectingNothingFails(t *testing.T) {
	if _, err := selectNamed([]string{"a", "b"}, "a", "a", "fuzz target"); err == nil {
		t.Error("a filter that leaves nothing must fail")
	}
}

// With no flagged target and every target selected, the lane builds them all in
// one invocation, as it always has.
func TestFuzzBuildTargets_EverythingUnflaggedIsOneBuild(t *testing.T) {
	got := fuzzBuildTargets([]string{"a", "b"}, []string{"a", "b"}, map[string]string{})
	if !slices.Equal(got, []string{""}) {
		t.Errorf("got %q, want one build of every target", got)
	}
}

func TestFuzzBuildTargets_AFilterBuildsOnlyWhatRuns(t *testing.T) {
	got := fuzzBuildTargets([]string{"a", "b", "c"}, []string{"a", "c"}, map[string]string{})
	if !slices.Equal(got, []string{"a", "c"}) {
		t.Errorf("got %q", got)
	}
}

// `cargo fuzz build` with no target builds every bin with one RUSTFLAGS, so a
// flagged target among the selected ones means one build per target.
func TestFuzzBuildTargets_AFlaggedTargetSplitsTheBuild(t *testing.T) {
	got := fuzzBuildTargets([]string{"a", "b"}, []string{"a", "b"}, map[string]string{"b": "--cfg x"})
	if !slices.Equal(got, []string{"a", "b"}) {
		t.Errorf("got %q", got)
	}
}

func TestCargoFuzzTargetCmd_UnflaggedTargetInheritsTheEnvironment(t *testing.T) {
	cmd := cargoFuzzTargetCmd("/f", "run", "a", "corpus/a", "--", "-timeout=20")
	if cmd.Env != nil {
		t.Errorf("an unflagged target must inherit the environment as is, got %v", cmd.Env)
	}
	want := []string{"cargo", "+" + nightlyToolchain, "fuzz", "run", "-O", "-a", "a", "corpus/a", "--", "-timeout=20"}
	if !slices.Equal(cmd.Args, want) {
		t.Errorf("args = %q, want %q", cmd.Args, want)
	}
}

func TestCargoFuzzTargetCmd_FlaggedTargetGetsItsFlagsAndTargetDir(t *testing.T) {
	fuzzTargetRustflags["flagged_for_test"] = "--cfg x"
	t.Cleanup(func() { delete(fuzzTargetRustflags, "flagged_for_test") })
	t.Setenv("RUSTFLAGS", "-Cinherited")

	cmd := cargoFuzzTargetCmd("/f", "cmin", "flagged_for_test", "corpus/flagged_for_test", "--")
	want := []string{"cargo", "+" + nightlyToolchain, "fuzz", "cmin", "-O", "-a",
		"--target-dir", filepath.Join("/f", "target", "rustflags", "flagged_for_test"),
		"flagged_for_test", "corpus/flagged_for_test", "--"}
	if !slices.Equal(cmd.Args, want) {
		t.Errorf("args = %q, want %q", cmd.Args, want)
	}
	if got := lastEnv(cmd.Env, "RUSTFLAGS"); got != "-Cinherited --cfg x" {
		t.Errorf("RUSTFLAGS = %q, want the inherited flags plus the target's", got)
	}
}

func TestWithRustflags_SetsOrAppends(t *testing.T) {
	if got := lastEnv(withRustflags([]string{"A=1"}, "--cfg x"), "RUSTFLAGS"); got != "--cfg x" {
		t.Errorf("unset: got %q", got)
	}
	if got := lastEnv(withRustflags([]string{"RUSTFLAGS=-Cfoo", "A=1"}, "--cfg x"), "RUSTFLAGS"); got != "-Cfoo --cfg x" {
		t.Errorf("set: got %q", got)
	}
	if got := lastEnv(withRustflags([]string{"RUSTFLAGS="}, "--cfg x"), "RUSTFLAGS"); got != "--cfg x" {
		t.Errorf("empty: got %q", got)
	}
}

// lastEnv is the value a child process sees for key: the last entry wins.
func lastEnv(env []string, key string) string {
	value := ""
	for _, entry := range env {
		if k, v, ok := strings.Cut(entry, "="); ok && k == key {
			value = v
		}
	}
	return value
}

// fuzzTargetMaxLen caps `write_sequences` at the decoder's `MAX_INPUT_LEN`, so
// libFuzzer never mutates bytes the decoder ignores. This reads the Rust
// constant so the two can't drift.
func TestFuzzMaxLenMatchesTheWriteSequencesDecoder(t *testing.T) {
	path := filepath.Join(repoRootForTest(t), "crates", "cmdr-operations", "src", "fuzzing", "program.rs")
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	consts := map[string]string{}
	for _, m := range regexp.MustCompile(`(?m)^\s*pub(?:\([a-z]+\))?\s+const\s+([A-Z_]+)\s*:\s*usize\s*=\s*([^;]+);`).FindAllStringSubmatch(string(data), -1) {
		consts[m[1]] = strings.TrimSpace(m[2])
	}
	const formula = "HEADER_LEN + MAX_STEPS * STEP_LEN"
	if consts["MAX_INPUT_LEN"] != formula {
		t.Fatalf("`MAX_INPUT_LEN` in %s is %q; this test computes %q, so update it to the new formula", path, consts["MAX_INPUT_LEN"], formula)
	}
	value := func(name string) int {
		n, err := strconv.Atoi(consts[name])
		if err != nil {
			t.Fatalf("`%s` in %s is %q, not a number literal", name, path, consts[name])
		}
		return n
	}
	want := value("HEADER_LEN") + value("MAX_STEPS")*value("STEP_LEN")
	if got := fuzzTargetMaxLen["write_sequences"]; got != want {
		t.Errorf(`fuzzTargetMaxLen["write_sequences"] = %d, but the decoder's MAX_INPUT_LEN is %d`, got, want)
	}
}

func TestKeepFuzzLog_WritesTheRunsOutputUnderItsTarget(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "logs")
	if err := keepFuzzLog(dir, "write_sequences", "#1 INITED cov: 7\n"); err != nil {
		t.Fatal(err)
	}
	got, err := os.ReadFile(filepath.Join(dir, "write_sequences.log"))
	if err != nil || string(got) != "#1 INITED cov: 7\n" {
		t.Errorf("got %q, %v", got, err)
	}
}

func TestKeepFuzzLog_NoDirKeepsNothing(t *testing.T) {
	if err := keepFuzzLog("", "write_sequences", "output"); err != nil {
		t.Errorf("got %v", err)
	}
}
