//go:build !darwin && !linux

package targetprune

import (
	"io/fs"
	"time"
)

// accessTime is unknown here, so `readsMoveAccessTime` says no and no unit is judged.
func accessTime(fs.FileInfo) time.Time { return time.Time{} }
