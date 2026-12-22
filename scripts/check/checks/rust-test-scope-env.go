package checks

import "os"

// rustTestScopeFromEnv reads `CMDR_RUST_TEST_SCOPE`. Unset, empty, or "all" is
// everything. A name that isn't a workspace member fails the lane rather than
// dropping out quietly: a typo'd crate would otherwise be a crate nobody tests.
//
// In a file of its own because reaching it is what marks a check as one that reads
// the scope: `TestRustTestScopeLanesDeclareIt` holds those to `TakesRustTestScope`.
func rustTestScopeFromEnv(rootDir string) (RustTestScope, error) {
	raw := os.Getenv(RustTestScopeEnv)
	members, err := WorkspaceMembers(rootDir)
	if err != nil {
		return RustTestScope{}, err
	}
	names := make([]string, 0, len(members))
	for _, m := range members {
		names = append(names, m.Name)
	}
	return parseRustTestScope(raw, names)
}
