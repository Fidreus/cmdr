package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"time"
)

// When GitHub never gives the `sign` jobs a hosted macOS runner (v0.64.0 and v0.65.0 lost them
// that way, each after David had approved): the first time, re-run the failed jobs on hosted again;
// the second time, sign on David's M1 through a break-glass window. The window fills the
// `release-m1` environment from sops, points `sign-runner` at the M1 with the repository variable
// `RELEASE_SIGN_ON_M1_TAG`, re-runs that job (which re-runs `sign` and everything after it), waits
// for the sign jobs, and empties both again however it ends. Between releases `release-m1` holds no
// secret at all. `docs/guides/releasing.md` § The M1 fallback for `sign`.

const (
	m1Environment = "release-m1"
	m1TagVariable = "RELEASE_SIGN_ON_M1_TAG"
	m1RunnerLabel = "cmdr-m1-sign"
	// `release-pipeline.yml`'s job names, matched like `jobIs` does (a reusable workflow's jobs
	// carry the caller's prefix). `m1_test.go` holds them to the workflow.
	signRunnerJob = "Pick the sign jobs' runner"
	signJobPrefix = "Sign and notarize ("
	// David approves `release-m1` from his phone; past this the window closes anyway.
	m1SignWithin = 4 * time.Hour
)

// m1Secret is one secret `release-m1` gets for the window: its GitHub name and the sops name
// `secret` resolves. Where each value comes from: the vault note
// `projects/Cmdr/workflow/Cmdr signing keys.md`. No updater key: the fallback is for `local`
// signing only, so the updater key never reaches the M1.
type m1Secret struct{ github, sops string }

var m1Secrets = []m1Secret{
	{"APPLE_CERTIFICATE", "APPLE_CERTIFICATE"},
	{"APPLE_CERTIFICATE_PASSWORD", "APPLE_CERTIFICATE_PASSWORD"},
	{"APPLE_API_KEY", "APPLE_API_KEY"},
	{"APPLE_API_KEY_BASE64", "APPLE_API_KEY_BASE64"},
	{"APPLE_API_ISSUER", "APPLE_API_ISSUER"},
	{"APPLE_INSTALLER_CERTIFICATE", "APPLE_INSTALLER_CERTIFICATE"},
	{"APPLE_INSTALLER_CERTIFICATE_PASSWORD", "APPLE_INSTALLER_CERTIFICATE_PASSWORD"},
}

// The one secret that isn't one: the identity's name, from the file that already names it for
// the bundler and the pkg step.
const signingIdentitySecret = "APPLE_SIGNING_IDENTITY"

// ghFunc runs `gh` with stdin (a secret's value goes there, never into the arguments) and answers
// its trimmed stdout. A seam, so the window's open and close are testable without GitHub.
type ghFunc func(stdin string, args ...string) (string, error)

func ghCLI(stdin string, args ...string) (string, error) {
	cmd := exec.Command("gh", args...)
	cmd.Stdin = strings.NewReader(stdin)
	var stderr strings.Builder
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		// The arguments carry names only, so the error may name them.
		return "", fmt.Errorf("gh %s: %w\n%s", strings.Join(args, " "), err, strings.TrimSpace(stderr.String()))
	}
	return strings.TrimSpace(string(out)), nil
}

func baseName(job string) string {
	if _, after, ok := strings.Cut(job, " / "); ok {
		return after
	}
	return job
}

func isSignJob(name string) bool { return strings.HasPrefix(baseName(name), signJobPrefix) }

// lostToNoRunner: a hosted macOS job GitHub cancelled without ever giving it a runner, read from
// GitHub's typed fields (`ci-upkeep.yml`'s `retry-lost-nightly-macos` reads the same), never an
// annotation's words. A job cancelled after it started, or one on the M1, isn't this.
func lostToNoRunner(j ciJob) bool {
	return j.Status == "completed" && j.Conclusion == "cancelled" && j.RunnerID == 0 && len(j.Steps) == 0 &&
		slices.ContainsFunc(j.Labels, func(l string) bool { return strings.HasPrefix(l, "macos-") })
}

type lossAction int

const (
	// lossNone: the build run is red for some other reason, which a human reads.
	lossNone lossAction = iota
	// lossRetryHosted: the first attempt lost its sign jobs: re-run them on hosted.
	lossRetryHosted
	// lossM1: hosted lost them again: sign on the M1.
	lossM1
)

// decideLoss reads a red build run's latest jobs: only when every red job is a sign job hosted
// macOS never ran does a retry help. Attempt 1 gets hosted again; any later attempt the M1.
func decideLoss(attempt int, jobs []ciJob) (lossAction, []string) {
	var lost []string
	for _, j := range jobs {
		switch {
		case isSignJob(j.Name) && lostToNoRunner(j):
			lost = append(lost, baseName(j.Name))
		case j.red():
			return lossNone, nil
		}
	}
	switch {
	case len(lost) == 0:
		return lossNone, nil
	case attempt <= 1:
		return lossRetryHosted, lost
	default:
		return lossM1, lost
	}
}

// recoverLostSign handles a build run whose red is only lost sign jobs, answering whether it did
// (the wait then goes on with the new attempt) or the red is another kind for the caller to report.
func recoverLostSign(cfg config, id int64, v runView) (bool, error) {
	jobs, err := runJobs(id)
	if err != nil {
		return false, err
	}
	action, lost := decideLoss(v.Attempt, jobs)
	if action == lossNone {
		return false, nil
	}
	if v.Status != "completed" {
		// The Windows leg may still be going; a re-run waits for the run to end.
		return true, nil
	}
	switch action {
	case lossRetryHosted:
		step("GitHub gave %s no hosted macOS runner (attempt %d). Re-running them on hosted; approve `release` again on the run's page", strings.Join(lost, ", "), v.Attempt)
		if _, err := output(cfg.root, nil, "gh", "run", "rerun", fmt.Sprint(id), "-R", repo, "--failed"); err != nil {
			return false, err
		}
		return true, waitUntilRestarted(id)
	default:
		step("GitHub gave %s no hosted macOS runner again (attempt %d). Signing on the M1 through the break-glass window", strings.Join(lost, ", "), v.Attempt)
		return true, signOnM1(cfg, id, ghCLI)
	}
}

// m1Values reads every value the window needs, and names the sops entries that aren't there, so
// nothing opens half-filled.
func m1Values(root string, read func(string) (string, error)) (map[string]string, []string, error) {
	values := map[string]string{}
	var missing []string
	for _, s := range m1Secrets {
		v, err := read(s.sops)
		if err != nil || v == "" {
			missing = append(missing, s.sops)
			continue
		}
		values[s.github] = v
	}
	identity, err := signingIdentity(root)
	if err != nil {
		return nil, nil, err
	}
	values[signingIdentitySecret] = identity
	return values, missing, nil
}

func signingIdentity(root string) (string, error) {
	raw, err := os.ReadFile(filepath.Join(root, "apps", "desktop", "src-tauri", "tauri.macos.conf.json"))
	if err != nil {
		return "", err
	}
	var conf struct {
		Bundle struct {
			MacOS struct {
				SigningIdentity string `json:"signingIdentity"`
			} `json:"macOS"`
		} `json:"bundle"`
	}
	if err := json.Unmarshal(raw, &conf); err != nil {
		return "", fmt.Errorf("reading tauri.macos.conf.json: %w", err)
	}
	if conf.Bundle.MacOS.SigningIdentity == "" {
		return "", errors.New("tauri.macos.conf.json has no bundle.macOS.signingIdentity")
	}
	return conf.Bundle.MacOS.SigningIdentity, nil
}

// window is the break-glass window on `release-m1`.
type window struct {
	gh  ghFunc
	tag string
}

// open fills the environment, then points `sign-runner` at the M1: the variable last, so the M1
// never gets picked with the environment half-filled.
func (w window) open(values map[string]string) error {
	names := make([]string, 0, len(values))
	for name := range values {
		names = append(names, name)
	}
	slices.Sort(names)
	for _, name := range names {
		if _, err := w.gh(values[name], "secret", "set", name, "--env", m1Environment, "-R", repo); err != nil {
			return err
		}
	}
	_, err := w.gh("", "variable", "set", m1TagVariable, "--body", w.tag, "-R", repo)
	return err
}

// close empties `release-m1` and deletes the variable, then proves both are gone. Safe to call
// on an already closed window.
func (w window) close() error {
	var errs []error
	vars, err := w.gh("", "variable", "list", "-R", repo, "--json", "name", "--jq", ".[].name")
	if err != nil {
		errs = append(errs, err)
	} else if slices.Contains(strings.Fields(vars), m1TagVariable) {
		if _, err := w.gh("", "variable", "delete", m1TagVariable, "-R", repo); err != nil {
			errs = append(errs, err)
		}
	}
	left, err := w.secrets()
	if err != nil {
		return errors.Join(append(errs, err)...)
	}
	for _, name := range left {
		if _, err := w.gh("", "secret", "delete", name, "--env", m1Environment, "-R", repo); err != nil {
			errs = append(errs, err)
		}
	}
	if left, err = w.secrets(); err != nil {
		errs = append(errs, err)
	} else if len(left) > 0 {
		errs = append(errs, fmt.Errorf("the %s environment still holds %s. Delete them by hand: gh secret delete NAME --env %s -R %s", m1Environment, strings.Join(left, ", "), m1Environment, repo))
	}
	if len(errs) > 0 {
		return fmt.Errorf("couldn't close the M1 signing window: %w", errors.Join(errs...))
	}
	return nil
}

func (w window) secrets() ([]string, error) {
	out, err := w.gh("", "secret", "list", "--env", m1Environment, "-R", repo, "--json", "name", "--jq", ".[].name")
	if err != nil {
		return nil, err
	}
	return strings.Fields(out), nil
}

// closeStaleM1Window runs at the start of every real run: a window left open by a run that died
// (a closed laptop, a killed terminal) closes here. A sign job already running keeps the
// secrets it started with; one still waiting for approval then fails, and the next window reopens.
func closeStaleM1Window(cfg config, gh ghFunc) error {
	if _, err := gh("", "api", "repos/"+repo+"/environments/"+m1Environment, "--jq", ".name"); err != nil {
		return nil // Not set up (yet): nothing to close.
	}
	w := window{gh: gh, tag: cfg.tag}
	left, err := w.secrets()
	if err != nil {
		return err
	}
	vars, err := gh("", "variable", "list", "-R", repo, "--json", "name", "--jq", ".[].name")
	if err != nil {
		return err
	}
	if len(left) == 0 && !slices.Contains(strings.Fields(vars), m1TagVariable) {
		return nil
	}
	step("Closing an M1 signing window an earlier run left open")
	return w.close()
}

// m1Ready checks what the window needs before anything opens: the environment, a signer runner
// online, and every value in sops.
func m1Ready(cfg config, gh ghFunc, read func(string) (string, error)) (map[string]string, error) {
	if _, err := gh("", "api", "repos/"+repo+"/environments/"+m1Environment, "--jq", ".name"); err != nil {
		return nil, fmt.Errorf("there's no %s environment, so the M1 can't sign. One-time setup: docs/guides/releasing.md § The M1 fallback for `sign`", m1Environment)
	}
	online, err := gh("", "api", "repos/"+repo+"/actions/runners?per_page=100", "--jq",
		fmt.Sprintf(`[.runners[] | select(.status == "online" and any(.labels[]; .name == %q))] | length`, m1RunnerLabel))
	if err != nil {
		return nil, err
	}
	if online == "0" || online == "" {
		return nil, fmt.Errorf("no %s runner is online (the M1 asleep, or its signer runner down), so the sign jobs stay unsigned. Wake it, or re-run the failed jobs on hosted: gh run rerun --failed -R %s", m1RunnerLabel, repo)
	}
	values, missing, err := m1Values(cfg.root, read)
	if err != nil {
		return nil, err
	}
	if len(missing) > 0 {
		return nil, fmt.Errorf("sops lacks %s, so the M1 can't sign. Add each from Bitwarden (`… | secret add NAME`; vault note projects/Cmdr/workflow/Cmdr signing keys.md), then run this again", strings.Join(missing, ", "))
	}
	return values, nil
}

// signOnM1 opens the window, re-runs `sign-runner` so `sign` runs on the M1, waits for the sign
// jobs, and closes the window however that ends, Ctrl-C included.
func signOnM1(cfg config, id int64, gh ghFunc) (err error) {
	values, err := m1Ready(cfg, gh, func(name string) (string, error) {
		return output(cfg.root, nil, "secret", name)
	})
	if err != nil {
		return err
	}
	w := window{gh: gh, tag: cfg.tag}
	interrupted := make(chan os.Signal, 1)
	signal.Notify(interrupted, os.Interrupt, syscall.SIGTERM)
	defer signal.Stop(interrupted)
	go func() {
		if _, ok := <-interrupted; ok {
			fmt.Fprintln(os.Stderr, "\nInterrupted: closing the M1 signing window first")
			if err := w.close(); err != nil {
				fmt.Fprintln(os.Stderr, err)
			}
			os.Exit(130)
		}
	}()
	defer func() {
		if cerr := w.close(); cerr != nil {
			err = errors.Join(err, cerr)
		} else {
			step("Closed the M1 signing window: %s holds no secret and %s is gone", m1Environment, m1TagVariable)
		}
	}()

	step("Opening the M1 signing window: %d secrets into %s, and %s=%s", len(values), m1Environment, m1TagVariable, cfg.tag)
	if err := w.open(values); err != nil {
		return err
	}
	jobs, err := runJobs(id)
	if err != nil {
		return err
	}
	i := slices.IndexFunc(jobs, func(j ciJob) bool { return baseName(j.Name) == signRunnerJob })
	if i < 0 {
		return fmt.Errorf("run %s has no %q job to re-run", runURL(id), signRunnerJob)
	}
	if _, err := gh("", "api", "-X", "POST", fmt.Sprintf("repos/%s/actions/jobs/%d/rerun", repo, jobs[i].ID)); err != nil {
		return err
	}
	if err := waitUntilRestarted(id); err != nil {
		return err
	}
	step("Approve `%s` on the run's page (%s); the sign jobs then run on the M1", m1Environment, runURL(id))
	return waitForM1Sign(cfg, id)
}

// waitForM1Sign waits for the restarted sign jobs to finish, and requires them green.
func waitForM1Sign(cfg config, id int64) error {
	attempt, err := output("", nil, "gh", "api", fmt.Sprintf("repos/%s/actions/runs/%d", repo, id), "--jq", ".run_attempt")
	if err != nil {
		return err
	}
	seen := map[string]string{}
	deadline := time.Now().Add(m1SignWithin)
	for time.Now().Before(deadline) {
		jobs, err := runJobs(id)
		if err != nil {
			return err
		}
		for _, line := range jobChanges(seen, jobs) {
			fmt.Println("    Build: " + line)
		}
		if awaitingApproval(jobs) {
			alerts.send(approvalPing(cfg.tag, runURL(id), m1Environment, attempt))
		}
		done, failed := signJobsDone(jobs, attempt)
		if done && len(failed) > 0 {
			return fmt.Errorf("the M1 sign jobs didn't succeed: %s (%s). docs/guides/releasing.md § The M1 fallback for `sign`", strings.Join(failed, ", "), runURL(id))
		}
		if done {
			step("The sign jobs signed on the M1")
			return nil
		}
		time.Sleep(ciPollEvery)
	}
	return fmt.Errorf("the M1 sign jobs didn't finish within %s (%s); the window closes now", m1SignWithin, runURL(id))
}

// signJobsDone: every sign job of the restarted attempt has finished, and those that didn't
// succeed. Only that attempt's jobs count: until GitHub lists them, the old attempt's cancelled
// ones would read as done.
func signJobsDone(jobs []ciJob, attempt string) (bool, []string) {
	var failed []string
	seen := false
	for _, j := range jobs {
		if !isSignJob(j.Name) || fmt.Sprint(j.RunAttempt) != attempt {
			continue
		}
		seen = true
		if j.Status != "completed" {
			return false, nil
		}
		if j.Conclusion != "success" {
			failed = append(failed, fmt.Sprintf("%s (%s)", baseName(j.Name), j.Conclusion))
		}
	}
	return seen, failed
}
