package main

import (
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"time"
)

func TestFrontendLoggedFindsAnFELineInTheLogFile(t *testing.T) {
	// The log file's shape, from a Catalina run of v0.65.0 (2026-12-18).
	log := []byte(`2026-12-18T07:24:27.101+01:00 INFO  ·cmdr_lib  Cmdr 0.65.0 starting
2026-12-18T07:24:28.482+01:00 DEBUG ·FE:shortcuts  Initializing shortcuts store
`)
	if !frontendLogged(log) {
		t.Fatal("an FE: line should count")
	}
}

func TestFrontendLoggedFindsAnFELineWithTheMemoryColumn(t *testing.T) {
	if !frontendLogged([]byte("2026-07-16T22:56:21.829+02:00 DEBUG (374 MB) ·FE:fileExplorer  Loaded\n")) {
		t.Fatal("an FE: line after the memory column should count")
	}
}

func TestFrontendLoggedIgnoresABackendOnlyLog(t *testing.T) {
	log := []byte(`2026-12-18T07:24:27.101+01:00 INFO  ·cmdr_lib  Cmdr starting
2026-12-18T07:24:37.200+01:00 WARN  ·ui  Nothing showed the main window within 10 s of launch, so the frontend likely never mounted; showing it from the backend
2026-12-18T07:24:37.300+01:00 DEBUG ·indexing::writer  a message that mentions FE: in passing
`)
	if frontendLogged(log) {
		t.Fatal("no line's target is FE:, so the frontend didn't run")
	}
}

func TestFrontendLoggedIgnoresAnEmptyLog(t *testing.T) {
	if frontendLogged(nil) {
		t.Fatal("an empty log has no frontend line")
	}
}

func TestASIGKILLAtLaunchNamesAMFI(t *testing.T) {
	p := earlyExitProblem(exitStatus{signaled: true, signal: syscall.SIGKILL}, 300*time.Millisecond)
	for _, want := range []string{"AMFI", "provisioning profile", "shell exit 137", "300ms"} {
		if !strings.Contains(p, want) {
			t.Errorf("%q should mention %q", p, want)
		}
	}
}

func TestAnOrdinaryEarlyExitDoesntBlameAMFI(t *testing.T) {
	p := earlyExitProblem(exitStatus{code: 1}, 2*time.Second)
	if strings.Contains(p, "AMFI") || !strings.Contains(p, "exit code 1") {
		t.Errorf("got %q", p)
	}
}

func TestSIGTERMAndZeroAreCleanStops(t *testing.T) {
	for _, s := range []exitStatus{{signaled: true, signal: syscall.SIGTERM}, {code: 0}} {
		if p := stopProblem(s); p != "" {
			t.Errorf("%v should be a clean stop, got %q", s, p)
		}
	}
}

func TestACrashOrNonZeroExitIsNotACleanStop(t *testing.T) {
	for _, s := range []exitStatus{{signaled: true, signal: syscall.SIGABRT}, {signaled: true, signal: syscall.SIGSEGV}, {code: 101}} {
		if p := stopProblem(s); p == "" {
			t.Errorf("%v should not be a clean stop", s)
		}
	}
}

func TestNewCrashReportsListsOnlyTheAppsRecentOnes(t *testing.T) {
	dir := t.TempDir()
	since := time.Now().Add(-time.Minute)
	write := func(name string, mtime time.Time) {
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, nil, 0o600); err != nil {
			t.Fatal(err)
		}
		if err := os.Chtimes(path, mtime, mtime); err != nil {
			t.Fatal(err)
		}
	}
	write("Cmdr-2026-12-20-101010.ips", time.Now())
	write("Cmdr_2026-12-20-101011_host.crash", time.Now())
	write("Cmdr-2026-12-01-101010.ips", since.Add(-time.Hour))
	write("Cmdrx-2026-12-20-101010.ips", time.Now())
	write("Safari-2026-12-20-101010.ips", time.Now())
	got := newCrashReports(dir, "Cmdr", since)
	if len(got) != 2 {
		t.Fatalf("want the two recent Cmdr reports, got %v", got)
	}
}

func TestNewCrashReportsToleratesAMissingDir(t *testing.T) {
	if got := newCrashReports(filepath.Join(t.TempDir(), "missing"), "Cmdr", time.Now()); got != nil {
		t.Fatalf("got %v", got)
	}
}

func TestTailKeepsTheLastLines(t *testing.T) {
	if got := tail([]byte("a\nb\nc\n"), 2); got != "b\nc" {
		t.Fatalf("got %q", got)
	}
}
