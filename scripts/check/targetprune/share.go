package targetprune

import "time"

// What `targetseed` shares with the prune: which dirs cargo builds in, cargo's own locks on
// them, and the last uses the prune recorded.

// ProfileDirs finds the dirs cargo builds a profile into, under targetDir.
func ProfileDirs(targetDir string) []string { return profileDirs(targetDir) }

// HoldBuildLocks takes cargo's locks on every profile dir under targetDir without waiting.
// free is false, and nothing stays held, when a cargo is building in any of them.
func HoldBuildLocks(targetDir string) (release func(), free bool, err error) {
	var held []func()
	release = func() {
		for _, unlock := range held {
			unlock()
		}
	}
	for _, dir := range profileDirs(targetDir) {
		for _, name := range cargoLocks {
			unlock, free, err := tryLock(dir + "/" + name)
			if err != nil || !free {
				release()
				return nil, false, err
			}
			held = append(held, unlock)
		}
	}
	return release, true, nil
}

// LastUses is when the prune last saw each unit (`<package>/<hash>`) of a profile dir in
// use. A unit no pass has recorded is missing.
func LastUses(profileDir string) map[string]time.Time {
	uses := map[string]time.Time{}
	for id, record := range readState(profileDir) {
		if !record.Used.IsZero() {
			uses[id] = record.Used
		}
	}
	return uses
}

// StateFile is the prune's record inside each profile dir.
const StateFile = stateFile
