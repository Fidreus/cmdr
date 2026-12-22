//go:build unix

package main

import "syscall"

// lowerPriority sets this process's niceness, which everything it starts inherits.
// It can only go down, and a refusal costs nothing but the politeness.
func lowerPriority(nice int) {
	_ = syscall.Setpriority(syscall.PRIO_PROCESS, 0, nice)
}
