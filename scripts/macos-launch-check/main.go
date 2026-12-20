// Command macos-launch-check launches a signed, notarized Cmdr.app the way a person's Mac would
// run it and fails unless it starts, its frontend runs, and it stops cleanly. The release
// pipeline runs it on every macOS build before upload, because AMFI kills an app at launch whose
// entitlements its provisioning profile doesn't cover, and an app that can't launch can't
// update itself to a fix either.
//
// Usage (macOS):
//
//	go run ./scripts/macos-launch-check -app <Cmdr.app> [-arch x86_64|arm64]
//
// The app runs with scratch data, cache, and log dirs and its own instance id, so it never
// touches an installed Cmdr's data dirs, Keychain items, or socket. First it launches a copy with
// its provisioning profile removed and requires AMFI to kill it, so a pass means something here.
package main

import (
	"errors"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"time"
)

func main() {
	app := flag.String("app", "", "the signed, notarized Cmdr.app")
	arch := flag.String("arch", "", "run this slice of a universal binary (x86_64 or arm64); empty runs the native one")
	frontend := flag.Bool("frontend", true, "require a frontend log line: needs a GUI session for the app's user")
	notarized := flag.Bool("notarized", true, "first require a valid signature, a stapled ticket, and Gatekeeper's yes")
	maxWait := flag.Duration("max-wait", 90*time.Second, "how long the frontend gets to log before the check fails")
	control := flag.Bool("control", true, "first launch a copy with its provisioning profile removed and require AMFI to kill it, so a pass means something on this Mac")
	flag.Parse()
	if *app == "" || (*arch != "" && *arch != "x86_64" && *arch != "arm64") {
		flag.Usage()
		os.Exit(2)
	}
	if *notarized {
		if err := checkNotarized(*app); err != nil {
			report([]string{err.Error()})
			os.Exit(1)
		}
	}
	if *control {
		if problems := runControl(*app, *arch); len(problems) > 0 {
			report(problems)
			os.Exit(1)
		}
		fmt.Println("Control: a copy with its provisioning profile removed was killed at launch, so AMFI enforces the profile here.")
	}
	problems, err := launch(*app, *arch, *frontend, *maxWait)
	if err != nil {
		problems = append(problems, err.Error())
	}
	if len(problems) > 0 {
		report(problems)
		os.Exit(1)
	}
	what := "started"
	if *frontend {
		what = "started, its frontend ran,"
	}
	slice := "native"
	if *arch != "" {
		slice = *arch
	}
	fmt.Printf("%s (%s slice): %s stayed up %s, and stopped cleanly on SIGTERM.\n", *app, slice, what, minAlive)
}

// checkNotarized holds the app to what a downloaded copy must pass: a valid, strict signature
// over the whole bundle, a stapled notarization ticket, and Gatekeeper's assessment.
func checkNotarized(app string) error {
	for _, args := range [][]string{
		{"codesign", "--verify", "--deep", "--strict", "--verbose=2", app},
		{"xcrun", "stapler", "validate", app},
	} {
		out, err := exec.Command(args[0], args[1:]...).CombinedOutput()
		if err != nil {
			return fmt.Errorf("%s: %w: %s", strings.Join(args[:len(args)-1], " "), err, strings.TrimSpace(string(out)))
		}
		fmt.Printf("%s: %s\n", strings.Join(args[:len(args)-1], " "), strings.TrimSpace(string(out)))
	}
	// The assessment's source, read from its plist: Gatekeeper also exits 0 with assessments
	// disabled, which checks nothing.
	raw, err := exec.Command("spctl", "--assess", "--type", "execute", "--raw", app).Output()
	if err != nil {
		return fmt.Errorf("spctl --assess --type execute: %w", err)
	}
	cmd := exec.Command("plutil", "-extract", "assessment:authority.assessment:authority:source", "raw", "-o", "-", "-")
	cmd.Stdin = strings.NewReader(string(raw))
	source, err := cmd.Output()
	if err != nil {
		return fmt.Errorf("spctl's assessment names no source: %w: %s", err, strings.TrimSpace(string(raw)))
	}
	if p := gatekeeperProblem(strings.TrimSpace(string(source))); p != "" {
		return errors.New(p)
	}
	fmt.Printf("spctl --assess --type execute: accepted, source=%s\n", strings.TrimSpace(string(source)))
	return nil
}

// runControl launches a copy of the app with its provisioning profile removed and requires AMFI to
// kill it at launch. If this Mac lets that copy run, it would let a release no Mac can launch run
// too, so the real launch would prove nothing.
func runControl(app, arch string) []string {
	if _, err := os.Stat(filepath.Join(app, "Contents", "embedded.provisionprofile")); err != nil {
		return []string{"the app embeds no Contents/embedded.provisionprofile, so there's nothing for AMFI to refuse in a control run; pass -control=false only for a build without the release entitlements"}
	}
	dir, err := os.MkdirTemp("", "cmdr-launch-control")
	if err != nil {
		return []string{err.Error()}
	}
	defer os.RemoveAll(dir)
	copied := filepath.Join(dir, "Cmdr.app")
	if out, err := exec.Command("ditto", app, copied).CombinedOutput(); err != nil {
		return []string{fmt.Sprintf("couldn't copy the app for the control run: %v: %s", err, strings.TrimSpace(string(out)))}
	}
	if err := os.Remove(filepath.Join(copied, "Contents", "embedded.provisionprofile")); err != nil {
		return []string{err.Error()}
	}
	r := &run{alive: controlAlive}
	if r.scratch, err = os.MkdirTemp("", "cmdr-launch-check"); err != nil {
		return []string{err.Error()}
	}
	defer os.RemoveAll(r.scratch)
	if err := r.start(copied, arch); err != nil {
		return []string{err.Error()}
	}
	_, ended := r.waitUntilUp(false, controlAlive+5*time.Second)
	var s exitStatus
	if ended {
		s = r.status
	} else {
		r.stop()
	}
	if p := controlProblem(ended, s); p != "" {
		return []string{p}
	}
	return nil
}

// run is one launch of the app under test, with its scratch dirs.
type run struct {
	scratch    string
	outputPath string
	cmd        *exec.Cmd
	started    time.Time
	done       chan exitStatus
	alive      time.Duration // how long it must stay up before it counts as up
	status     exitStatus    // how it ended, once `waitUntilUp` saw it end
}

func launch(app, arch string, requireFrontend bool, maxWait time.Duration) (problems []string, err error) {
	r := &run{alive: minAlive}
	if r.scratch, err = os.MkdirTemp("", "cmdr-launch-check"); err != nil {
		return nil, err
	}
	defer os.RemoveAll(r.scratch)
	if err := r.start(app, arch); err != nil {
		return nil, err
	}
	defer func() {
		if len(problems) > 0 {
			r.printDiagnostics()
		}
	}()
	if p, ended := r.waitUntilUp(requireFrontend, maxWait); p != "" {
		problems = append(problems, p)
		if ended {
			return problems, nil
		}
	}
	problems = append(problems, r.stop()...)
	for _, report := range newCrashReports(filepath.Join(os.Getenv("HOME"), "Library", "Logs", "DiagnosticReports"), "Cmdr", r.cmd.Process.Pid, r.started) {
		problems = append(problems, "the run left a crash report: "+report)
	}
	return problems, nil
}

// start execs the app with scratch dirs and its own instance id.
func (r *run) start(app, arch string) error {
	for _, d := range []string{"data", "cache", "log"} {
		if err := os.Mkdir(filepath.Join(r.scratch, d), 0o700); err != nil {
			return err
		}
	}
	bin := filepath.Join(app, "Contents", "MacOS", "Cmdr")
	name, args := bin, []string(nil)
	if arch != "" {
		// `arch` execs the binary in place, so the pid and every signal stay the app's.
		name, args = "arch", []string{"-" + arch, bin}
	}
	// A file, never a pipe: a child that inherits the pipe would hold `Wait` open past the app.
	r.outputPath = filepath.Join(r.scratch, "output.txt")
	output, err := os.Create(r.outputPath)
	if err != nil {
		return err
	}
	r.cmd = exec.Command(name, args...)
	r.cmd.Stdout, r.cmd.Stderr = output, output
	r.cmd.Env = append(os.Environ(),
		"CMDR_DATA_DIR="+filepath.Join(r.scratch, "data"),
		"CMDR_CACHE_DIR="+filepath.Join(r.scratch, "cache"),
		"CMDR_LOG_DIR="+filepath.Join(r.scratch, "log"),
		// Its own Keychain service name and socket, and no update check or analytics
		// (`apps/desktop/src-tauri/src/prod_instance.rs`).
		"CMDR_INSTANCE_ID=launch-check",
	)
	r.cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	r.started = time.Now()
	if err := r.cmd.Start(); err != nil {
		output.Close()
		return fmt.Errorf("couldn't start %s: %w", bin, err)
	}
	fmt.Printf("Launched %s as pid %d, scratch dirs in %s\n", bin, r.cmd.Process.Pid, r.scratch)
	r.done = make(chan exitStatus, 1)
	go func() {
		_ = r.cmd.Wait()
		output.Close()
		ws, _ := r.cmd.ProcessState.Sys().(syscall.WaitStatus)
		r.done <- statusOf(ws)
	}()
	return nil
}

func (r *run) log() []byte {
	b, _ := os.ReadFile(filepath.Join(r.scratch, "log", "cmdr.log"))
	return b
}

// waitUntilUp waits until the app has been up `r.alive` and, if asked, its frontend has logged.
// It answers a problem, if any, and whether the app already ended.
func (r *run) waitUntilUp(requireFrontend bool, maxWait time.Duration) (problem string, ended bool) {
	deadline := time.NewTimer(maxWait)
	defer deadline.Stop()
	ticker := time.NewTicker(500 * time.Millisecond)
	defer ticker.Stop()
	for {
		select {
		case s := <-r.done:
			r.status = s
			return earlyExitProblem(s, time.Since(r.started)), true
		case <-deadline.C:
			return fmt.Sprintf("the frontend logged nothing within %s of launch: its bundle didn't parse or a startup step never finished (on an old macOS, an unsupported JavaScript or CSS feature is the usual cause)", maxWait), false
		case <-ticker.C:
			if time.Since(r.started) >= r.alive && (!requireFrontend || frontendLogged(r.log())) {
				return "", false
			}
		}
	}
}

// stop sends SIGTERM and judges how the app ends. Anything left in its process group goes too.
func (r *run) stop() []string {
	var problems []string
	pid := r.cmd.Process.Pid
	if err := r.cmd.Process.Signal(syscall.SIGTERM); err != nil && !errors.Is(err, os.ErrProcessDone) {
		problems = append(problems, fmt.Sprintf("couldn't send SIGTERM: %v", err))
	}
	select {
	case s := <-r.done:
		if p := stopProblem(s); p != "" {
			problems = append(problems, p)
		}
	case <-time.After(stopGrace):
		_ = syscall.Kill(-pid, syscall.SIGKILL)
		// Bounded too: a process stuck in the kernel ignores even SIGKILL.
		select {
		case <-r.done:
		case <-time.After(stopGrace):
		}
		problems = append(problems, fmt.Sprintf("the app was still running %s after SIGTERM, so it was killed", stopGrace))
	}
	_ = syscall.Kill(-pid, syscall.SIGKILL)
	return problems
}

// printDiagnostics prints what a failed run leaves to read: the app's own output, its log, and
// AMFI's verdicts from the unified log.
func (r *run) printDiagnostics() {
	out, _ := os.ReadFile(r.outputPath)
	fmt.Fprintf(os.Stderr, "--- the app's stdout and stderr (last 40 lines) ---\n%s\n", tail(out, 40))
	fmt.Fprintf(os.Stderr, "--- cmdr.log (last 60 lines) ---\n%s\n", tail(r.log(), 60))
	amfi, _ := exec.Command("/usr/bin/log", "show", "--last", "3m", "--style", "compact", "--predicate",
		`(sender == "AppleMobileFileIntegrity" OR process == "amfid" OR sender == "AppleSystemPolicy") AND eventType == logEvent AND (eventMessage CONTAINS[c] "cmdr" OR eventMessage CONTAINS[c] "profile" OR eventMessage CONTAINS[c] "entitlement")`).CombinedOutput()
	fmt.Fprintf(os.Stderr, "--- AMFI's verdicts on Cmdr, its profile, and entitlements, last 3 minutes (last 40 lines) ---\n%s\n", tail(amfi, 40))
}

func report(problems []string) {
	prefix := ""
	if os.Getenv("GITHUB_ACTIONS") == "true" {
		prefix = "::error::"
	}
	for _, p := range problems {
		fmt.Fprintln(os.Stderr, prefix+p)
	}
}
