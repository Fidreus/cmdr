package main

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

// The shape of v0.65.0's first attempt (run 50256300555, 2026-12-18): approved, then all three
// sign jobs cancelled ~30 min later with no runner, and everything after them skipped.
func lostSign(arch string) ciJob {
	return ciJob{Name: "Release / Sign and notarize (" + arch + ")", Status: "completed", Conclusion: "cancelled", Labels: []string{"macos-26"}}
}

func ran(name, conclusion string) ciJob {
	return ciJob{Name: "Release / " + name, Status: "completed", Conclusion: conclusion, RunnerID: 1000049111,
		Labels: []string{"macos-26"}, Steps: []json.RawMessage{json.RawMessage(`{}`)}}
}

func v065Jobs() []ciJob {
	return []ciJob{
		ran("Verify this release tag", "success"),
		ran("Compile (aarch64)", "success"),
		ran(signRunnerJob, "success"),
		lostSign("universal"), lostSign("aarch64"), lostSign("x86_64"),
		{Name: "Release / Attest provenance and publish SBOMs", Status: "completed", Conclusion: "skipped"},
	}
}

func TestDecideLossRetriesHostedFirstThenTheM1(t *testing.T) {
	action, lost := decideLoss(1, v065Jobs())
	if action != lossRetryHosted || len(lost) != 3 {
		t.Fatalf("attempt 1: got %v %v, want a hosted retry of all three", action, lost)
	}
	if action, _ := decideLoss(2, v065Jobs()); action != lossM1 {
		t.Fatalf("attempt 2: got %v, want the M1", action)
	}
}

func TestDecideLossLeavesAnyOtherRedToAHuman(t *testing.T) {
	cases := map[string][]ciJob{
		// A sign job that started and was cancelled (a timeout, a human) isn't a lost runner.
		"started then cancelled": {ran("Sign and notarize (aarch64)", "cancelled")},
		// The M1 being offline isn't GitHub's hosted pool: no third try from here.
		"lost on the M1":                   {{Name: "Release / Sign and notarize (aarch64)", Status: "completed", Conclusion: "cancelled", Labels: []string{"self-hosted", "cmdr-m1-sign"}}},
		"a real failure beside a lost one": append(v065Jobs(), ran("Generate SBOMs", "failure")),
		"a lost compile":                   {{Name: "Release / Compile (aarch64)", Status: "completed", Conclusion: "cancelled", Labels: []string{"macos-26"}}},
	}
	for name, jobs := range cases {
		if action, _ := decideLoss(2, jobs); action != lossNone {
			t.Errorf("%s: got %v, want none", name, action)
		}
	}
}

// fakeGH answers `gh` calls from a table and records each, stdin included.
type ghCall struct {
	stdin string
	args  []string
}

type fakeGH struct {
	calls   []ghCall
	secrets []string
	vars    []string
	answer  func(args []string) (string, error)
}

func (f *fakeGH) run(stdin string, args ...string) (string, error) {
	f.calls = append(f.calls, ghCall{stdin, args})
	joined := strings.Join(args, " ")
	// Every `secret` and `variable` call below names its target third; anything shorter is an
	// answer-only call.
	if len(args) < 3 {
		if f.answer != nil {
			return f.answer(args)
		}
		return "", nil
	}
	switch {
	case strings.HasPrefix(joined, "secret set "):
		f.secrets = append(f.secrets, args[2])
	case strings.HasPrefix(joined, "secret delete "):
		f.secrets = slices.DeleteFunc(f.secrets, func(s string) bool { return s == args[2] })
	case strings.HasPrefix(joined, "secret list "):
		return strings.Join(f.secrets, "\n"), nil
	case strings.HasPrefix(joined, "variable set "):
		f.vars = append(f.vars, args[2])
	case strings.HasPrefix(joined, "variable delete "):
		f.vars = slices.DeleteFunc(f.vars, func(s string) bool { return s == args[2] })
	case strings.HasPrefix(joined, "variable list "):
		return strings.Join(f.vars, "\n"), nil
	}
	if f.answer != nil {
		return f.answer(args)
	}
	return "", nil
}

func TestTheWindowPassesValuesOnStdinAndRoutesToTheM1Last(t *testing.T) {
	repo = "getcmdr/cmdr"
	gh := &fakeGH{}
	w := window{gh: gh.run, tag: "v9.9.9"}
	values := map[string]string{"APPLE_CERTIFICATE": "cert-value", "APPLE_API_ISSUER": "issuer-value"}
	if err := w.open(values); err != nil {
		t.Fatal(err)
	}
	for _, c := range gh.calls {
		for _, a := range c.args {
			if a == "cert-value" || a == "issuer-value" {
				t.Fatalf("a secret's value went into gh's arguments: %v", c.args)
			}
		}
	}
	last := gh.calls[len(gh.calls)-1].args
	if !slices.Equal(last[:3], []string{"variable", "set", m1TagVariable}) || !slices.Contains(last, "v9.9.9") {
		t.Fatalf("the last call should point sign-runner at the M1, got %v", last)
	}
	for _, c := range gh.calls[:len(gh.calls)-1] {
		if c.args[0] != "secret" || !slices.Contains(c.args, m1Environment) || c.stdin == "" {
			t.Fatalf("want every secret set into %s from stdin, got %+v", m1Environment, c)
		}
	}

	if err := w.close(); err != nil {
		t.Fatal(err)
	}
	if len(gh.secrets) != 0 || len(gh.vars) != 0 {
		t.Fatalf("the window left secrets %v and variables %v", gh.secrets, gh.vars)
	}
}

func TestCloseFailsLoudlyWhenASecretStays(t *testing.T) {
	repo = "getcmdr/cmdr"
	gh := &fakeGH{secrets: []string{"APPLE_CERTIFICATE"}}
	stuck := func(stdin string, args ...string) (string, error) {
		if args[0] == "secret" && args[1] == "delete" {
			return "", errors.New("HTTP 502")
		}
		return gh.run(stdin, args...)
	}
	err := window{gh: stuck}.close()
	if err == nil || !strings.Contains(err.Error(), "APPLE_CERTIFICATE") {
		t.Fatalf("got %v, want an error naming the secret that stayed", err)
	}
}

func TestM1ValuesNamesEverySopsEntryMissing(t *testing.T) {
	root := filepath.Join("..", "..")
	have := map[string]string{"APPLE_API_ISSUER": "x", "APPLE_API_KEY_BASE64": "y"}
	values, missing, err := m1Values(root, func(name string) (string, error) {
		if v, ok := have[name]; ok {
			return v, nil
		}
		return "", errors.New("no such secret")
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(missing) != len(m1Secrets)-2 || slices.Contains(missing, "APPLE_API_ISSUER") {
		t.Fatalf("got missing %v", missing)
	}
	// The identity comes from the repo, never sops, and names the team.
	if !strings.Contains(values[signingIdentitySecret], "Developer ID Application:") {
		t.Fatalf("got identity %q", values[signingIdentitySecret])
	}
}

func TestM1ReadyRefusesWithoutTheEnvironmentOrAnOnlineRunner(t *testing.T) {
	repo = "getcmdr/cmdr"
	cfg := config{root: filepath.Join("..", "..")}
	noEnv := &fakeGH{answer: func(args []string) (string, error) {
		if strings.Contains(strings.Join(args, " "), "environments/") {
			return "", errors.New("HTTP 404")
		}
		return "", nil
	}}
	if _, err := m1Ready(cfg, noEnv.run, nil); err == nil || !strings.Contains(err.Error(), m1Environment) {
		t.Fatalf("got %v, want the missing environment named", err)
	}
	offline := &fakeGH{answer: func(args []string) (string, error) {
		if strings.Contains(strings.Join(args, " "), "runners") {
			return "0", nil
		}
		return m1Environment, nil
	}}
	if _, err := m1Ready(cfg, offline.run, nil); err == nil || !strings.Contains(err.Error(), m1RunnerLabel) {
		t.Fatalf("got %v, want the offline runner named", err)
	}
}

func TestSignJobsDoneCountsOnlyTheRestartedAttempt(t *testing.T) {
	old := lostSign("aarch64")
	old.RunAttempt = 2
	if done, _ := signJobsDone([]ciJob{old}, "3"); done {
		t.Fatal("the old attempt's cancelled job read as the new attempt's")
	}
	fresh := ran("Sign and notarize (aarch64)", "success")
	fresh.RunAttempt = 3
	if done, failed := signJobsDone([]ciJob{old, fresh}, "3"); !done || len(failed) != 0 {
		t.Fatalf("got done=%v failed=%v", done, failed)
	}
}

// The finish script finds these jobs by name, so they're held to the workflow.
func TestM1JobNamesMatchTheWorkflow(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "..", ".github", "workflows", "release-pipeline.yml"))
	if err != nil {
		t.Fatal(err)
	}
	for _, want := range []string{
		"name: " + signRunnerJob + "\n",
		"name: " + signJobPrefix + "${{ matrix.arch }})\n",
		"M1_TAG: ${{ vars." + m1TagVariable + " }}",
		`'["self-hosted","` + m1RunnerLabel + `"]' ` + m1Environment,
	} {
		if !strings.Contains(string(raw), want) {
			t.Errorf("release-pipeline.yml lacks %q", want)
		}
	}
}
