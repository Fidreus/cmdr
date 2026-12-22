//go:build !darwin

package targetseed

import "errors"

// No clone here means no seed: a plain copy of one would take minutes and its full size.
func cloneFile(string, string) error { return errors.ErrUnsupported }
