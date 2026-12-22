//go:build !unix

package targetprune

// tryLock always reports the dir as busy: without cargo's lock nothing here is safe to
// delete, and the leftovers this prunes are a macOS and Linux host's.
func tryLock(string) (unlock func(), free bool, err error) { return nil, false, nil }
