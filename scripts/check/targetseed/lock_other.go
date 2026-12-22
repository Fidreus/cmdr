//go:build !unix

package targetseed

import (
	"errors"
	"time"
)

func lockFile(string, bool, time.Duration) (func(), bool, error) {
	return nil, false, errors.ErrUnsupported
}

func freeBytes(string) (int64, error) { return 0, errors.ErrUnsupported }
