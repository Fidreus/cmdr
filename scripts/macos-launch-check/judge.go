package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"time"
)

// minAlive is how long the app must stay up before it's asked to stop: well past exec (where AMFI
// and dyld kill a bad bundle) and past the backend's 10 s show-the-window fallback
// (`apps/desktop/src-tauri/src/main_window_show.rs`), so a frontend that never mounts has had
// its chance to log.
const minAlive = 20 * time.Second

// stopGrace is how long the app gets to exit after SIGTERM.
const stopGrace = 10 * time.Second

// exitStatus is how a process ended: a code, or the signal that ended it.
type exitStatus struct {
	code     int
	signaled bool
	signal   syscall.Signal
}

func statusOf(ws syscall.WaitStatus) exitStatus {
	if ws.Signaled() {
		return exitStatus{signaled: true, signal: ws.Signal()}
	}
	return exitStatus{code: ws.ExitStatus()}
}

func (s exitStatus) String() string {
	if s.signaled {
		return fmt.Sprintf("killed by signal %d (%s, shell exit %d)", int(s.signal), s.signal, 128+int(s.signal))
	}
	return fmt.Sprintf("exit code %d", s.code)
}

// earlyExitProblem says what it means that the app ended before it was asked to.
func earlyExitProblem(s exitStatus, after time.Duration) string {
	base := fmt.Sprintf("the app ended on its own %s after launch, %s", after.Round(100*time.Millisecond), s)
	if s.signaled && s.signal == syscall.SIGKILL {
		return base + ": a SIGKILL at launch is AMFI refusing the code signature, the entitlements, or the provisioning profile (an expired profile, one that doesn't list the signing certificate, or a bundle missing it). Every Mac would refuse it the same way, installed copies after an update included"
	}
	return base
}

// stopProblem says what's wrong with how the app ended after SIGTERM, if anything. SIGTERM itself
// and a zero exit are both a clean stop.
func stopProblem(s exitStatus) string {
	if s.signaled && s.signal == syscall.SIGTERM {
		return ""
	}
	if !s.signaled && s.code == 0 {
		return ""
	}
	return fmt.Sprintf("the app didn't stop cleanly on SIGTERM: %s", s)
}

// frontendLogged says whether the log holds a line the frontend wrote. Every frontend line's
// target is `FE:<category>` (`docs/tooling/logging.md` § Log format), and the frontend can only
// log once its bundle has parsed and its logger has started.
func frontendLogged(log []byte) bool {
	sc := bufio.NewScanner(bytes.NewReader(log))
	sc.Buffer(make([]byte, 0, 64*1024), 4*1024*1024)
	for sc.Scan() {
		if strings.HasPrefix(lineTarget(sc.Text()), "FE:") {
			return true
		}
	}
	return false
}

// lineTarget returns a log file line's target: `<stamp> <LEVEL> [(<n> MB)] [·]<target>  <message>`.
func lineTarget(line string) string {
	fields := strings.Fields(line)
	i := 2
	if i < len(fields) && strings.HasPrefix(fields[i], "(") {
		for i < len(fields) && !strings.HasSuffix(fields[i], ")") {
			i++
		}
		i++
	}
	if i >= len(fields) {
		return ""
	}
	return strings.TrimPrefix(fields[i], "·")
}

// newCrashReports lists the crash reports for `processName` in `dir` written at or after `since`
// by process `pid`. An `.ips` report names its pid in its JSON body; one whose pid can't be read
// counts, the safe side. The pid matters: the control run's AMFI kill writes a report of its own.
func newCrashReports(dir, processName string, pid int, since time.Time) []string {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	var found []string
	for _, e := range entries {
		if !strings.HasPrefix(e.Name(), processName+"-") && !strings.HasPrefix(e.Name(), processName+"_") {
			continue
		}
		info, err := e.Info()
		if err != nil || info.ModTime().Before(since) {
			continue
		}
		if got, ok := reportPid(filepath.Join(dir, e.Name())); ok && got != pid {
			continue
		}
		found = append(found, filepath.Join(dir, e.Name()))
	}
	return found
}

// tail returns the last `n` lines of `b`.
func tail(b []byte, n int) string {
	lines := strings.Split(strings.TrimRight(string(b), "\n"), "\n")
	if len(lines) > n {
		lines = lines[len(lines)-n:]
	}
	return strings.Join(lines, "\n")
}

// controlAlive is how long the control gets to be killed. AMFI decides at exec, before a single
// instruction of the app runs, so a kill comes in well under a second.
const controlAlive = 10 * time.Second

// controlProblem judges the control run: the app with its provisioning profile removed, which
// AMFI must kill at launch for the real launch to prove anything. `ended` says whether it ended
// on its own within controlAlive, and `s` how.
func controlProblem(ended bool, s exitStatus) string {
	const cant = "can't prove launch safety here"
	if !ended {
		return cant + ": a copy with its provisioning profile removed launched and kept running, so this runner doesn't enforce AMFI's profile check (SIP off?) and a build no Mac can launch would pass here too"
	}
	if s.signaled && s.signal == syscall.SIGKILL {
		return ""
	}
	return fmt.Sprintf("%s: a copy with its provisioning profile removed ended with %s, which isn't AMFI's SIGKILL", cant, s)
}

// gatekeeperProblem judges the source Gatekeeper's assessment names. Only "Notarized Developer
// ID" means it checked a notarized app: "assessments disabled" also exits 0.
func gatekeeperProblem(source string) string {
	if source == "Notarized Developer ID" {
		return ""
	}
	return fmt.Sprintf("Gatekeeper's assessment source is %q, want \"Notarized Developer ID\"", source)
}

// reportPid reads the pid an `.ips` crash report names: a one-line JSON header, then a JSON body.
func reportPid(path string) (int, bool) {
	b, err := os.ReadFile(path)
	if err != nil {
		return 0, false
	}
	_, body, found := bytes.Cut(b, []byte("\n"))
	if !found {
		return 0, false
	}
	var report struct {
		Pid *int `json:"pid"`
	}
	if json.Unmarshal(body, &report) != nil || report.Pid == nil {
		return 0, false
	}
	return *report.Pid, true
}
