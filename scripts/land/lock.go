package main

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
)

// branchLock is one land's hold on its branch (`lockBranch`), kept until the process ends.
type branchLock struct{ file *os.File }

// errLandRunning: another land of the same branch holds the lock.
type errLandRunning struct {
	branch string
	// pid is the holder's, or 0 when its pid file couldn't be read.
	pid int
}

func (e *errLandRunning) Error() string {
	if e.pid == 0 {
		return fmt.Sprintf("another land of %s is running, so I stopped. Let it finish, or stop it first", e.branch)
	}
	return fmt.Sprintf("another land of %s is running (pid %d), so I stopped. Let it finish, or stop it, then land again:\n  kill %d", e.branch, e.pid, e.pid)
}

// lockBranch takes the branch's land lock in dir (the repo's common git dir, so every worktree
// sees it), or says who holds it. Two lands of one branch race each other: the stale one gives up
// or lands its older head, and its tidy-up cancels the branch's unfinished runs, the newer land's
// among them (DETAILS § Decision: one land per branch). The kernel drops a `flock` when its
// process ends however it ends, so a crash or a `kill -9` never leaves the branch locked.
func lockBranch(dir, branch string) (*branchLock, error) {
	locks := filepath.Join(dir, "cmdr-land-locks")
	if err := os.MkdirAll(locks, 0o755); err != nil {
		return nil, err
	}
	path := filepath.Join(locks, strings.ReplaceAll(branch, "/", "%2F")+".lock")
	file, err := os.OpenFile(path, os.O_RDWR|os.O_CREATE, 0o644)
	if err != nil {
		return nil, err
	}
	if err := syscall.Flock(int(file.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); err != nil {
		file.Close()
		if !errors.Is(err, syscall.EWOULDBLOCK) {
			return nil, fmt.Errorf("couldn't lock %s: %w", path, err)
		}
		pid := 0
		if raw, readErr := os.ReadFile(path); readErr == nil {
			pid, _ = strconv.Atoi(strings.TrimSpace(string(raw)))
		}
		return nil, &errLandRunning{branch: branch, pid: pid}
	}
	// The pid is only for the refusal's message: the lock itself is the flock.
	if err := file.Truncate(0); err == nil {
		_, _ = file.WriteAt([]byte(strconv.Itoa(os.Getpid())+"\n"), 0)
	}
	return &branchLock{file: file}, nil
}

// lockCheckedOutBranch takes the land lock of the branch checked out in r's worktree.
func lockCheckedOutBranch(r runner) (*branchLock, error) {
	branch, err := r.git("rev-parse", "--abbrev-ref", "HEAD")
	if err != nil {
		return nil, err
	}
	common, err := r.git("rev-parse", "--path-format=absolute", "--git-common-dir")
	if err != nil {
		return nil, err
	}
	return lockBranch(common, branch)
}

// release lets the next land of the branch in. Process exit does the same.
func (l *branchLock) release() {
	_ = l.file.Close()
}
