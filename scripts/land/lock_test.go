package main

import (
	"errors"
	"fmt"
	"os"
	"strings"
	"testing"
)

func TestLockBranchRefusesASecondLandOfTheSameBranch(t *testing.T) {
	dir := t.TempDir()
	first, err := lockBranch(dir, "worktree-feature")
	if err != nil {
		t.Fatalf("first lock: %v", err)
	}
	defer first.release()

	_, err = lockBranch(dir, "worktree-feature")
	var busy *errLandRunning
	if !errors.As(err, &busy) {
		t.Fatalf("second lock of the same branch: got %v, want errLandRunning", err)
	}
	if busy.pid != os.Getpid() {
		t.Errorf("pid = %d, want the holder's %d", busy.pid, os.Getpid())
	}
	if !strings.Contains(err.Error(), fmt.Sprintf("kill %d", os.Getpid())) {
		t.Errorf("message doesn't say how to stop the holder: %q", err)
	}
}

func TestLockBranchLetsOtherBranchesLandAlongside(t *testing.T) {
	dir := t.TempDir()
	a, err := lockBranch(dir, "worktree-a")
	if err != nil {
		t.Fatalf("lock a: %v", err)
	}
	defer a.release()
	b, err := lockBranch(dir, "release/0.62.0")
	if err != nil {
		t.Fatalf("lock of another branch: %v", err)
	}
	b.release()
}

func TestLockBranchIsFreeAgainOnceReleased(t *testing.T) {
	dir := t.TempDir()
	first, err := lockBranch(dir, "worktree-feature")
	if err != nil {
		t.Fatalf("first lock: %v", err)
	}
	first.release()
	again, err := lockBranch(dir, "worktree-feature")
	if err != nil {
		t.Fatalf("lock after release: %v", err)
	}
	again.release()
}
