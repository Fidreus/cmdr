//go:build unix

package targetseed

import (
	"errors"
	"os"
	"syscall"
	"time"
)

// lockFile takes a `flock` on path, creating it, and waits up to `wait`. The kernel drops
// it when the holder dies, so a stopped run never leaves the store locked.
func lockFile(path string, shared bool, wait time.Duration) (unlock func(), ok bool, err error) {
	f, err := os.OpenFile(path, os.O_CREATE|os.O_RDWR, 0o644)
	if err != nil {
		return nil, false, err
	}
	how := syscall.LOCK_EX
	if shared {
		how = syscall.LOCK_SH
	}
	deadline := time.Now().Add(wait)
	for {
		err := syscall.Flock(int(f.Fd()), how|syscall.LOCK_NB)
		if err == nil {
			return func() { _ = f.Close() }, true, nil
		}
		if !errors.Is(err, syscall.EWOULDBLOCK) && !errors.Is(err, syscall.EINTR) {
			_ = f.Close()
			return nil, false, err
		}
		if !time.Now().Before(deadline) {
			_ = f.Close()
			return nil, false, nil
		}
		time.Sleep(50 * time.Millisecond)
	}
}

func freeBytes(path string) (int64, error) {
	var st syscall.Statfs_t
	if err := syscall.Statfs(path, &st); err != nil {
		return 0, err
	}
	return int64(st.Bavail) * int64(st.Bsize), nil
}
