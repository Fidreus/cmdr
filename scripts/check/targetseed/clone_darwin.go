package targetseed

import "golang.org/x/sys/unix"

// cloneFile shares from's blocks with a new file at to, times included. Per file, never per
// directory: Apple warns that one `clonefile` over a big tree can stall the whole volume.
func cloneFile(from, to string) error { return unix.Clonefile(from, to, unix.CLONE_NOFOLLOW) }
