package checks

import (
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// The lanes find the table by its module path alone, so a rename would leave a landing without its
// slice and nobody the wiser.
func TestTheTransferTableIsWhereTheLanesLookForIt(t *testing.T) {
	suites := filepath.Join("..", "..", "..", filepath.FromSlash(engineSuitesDir))
	for file, holds := range map[string][]string{
		"main.rs": {"mod " + strings.TrimSuffix(transferTableAtom, "::") + ";"},
		"transfer_table/mod.rs": {
			"mod every_landing {", "mod paused {", "mod canceled {", "mod rolled_back {", "mod undone {",
			"mod copies {", "mod moves {", "(mtp Mtp)", "(adb Adb)", "(smb Smb)", "(local Local)",
		},
	} {
		source, err := os.ReadFile(filepath.Join(suites, filepath.FromSlash(file)))
		if err != nil {
			t.Fatal(err)
		}
		for _, hold := range holds {
			if !strings.Contains(string(source), hold) {
				t.Errorf("%s doesn't hold `%s`, which the lanes select the transfer table by", file, hold)
			}
		}
	}
}

func TestALandingRunsItsSliceOfTheTransferTable(t *testing.T) {
	filter := fixtureIntegrationFilter("")
	for _, want := range []string{"test(transfer_table::every_landing::)", "test(" + transferTableStopsAtom + ")"} {
		if !strings.Contains(filter, want) {
			t.Errorf("the fixture lane's filter leaves out %s: %s", want, filter)
		}
	}
}

func TestALandingStopsAndUndoesTransfersOfThreePairs(t *testing.T) {
	owes := regexp.MustCompile(strings.Trim(transferTableStopsAtom, "/"))
	for cell, want := range map[string]bool{
		"transfer_table::canceled::moves::from::mtp::to::local":       true,
		"transfer_table::undone::copies::from::local::to::smb":        true,
		"transfer_table::paused::copies::from::local::to::local":      false,
		"transfer_table::rolled_back::moves::from::mtp::to::adb":      false,
		"transfer_table::canceled::compresses::from::local::to::smb":  false,
		"transfer_table::every_landing::copies::from::smb::to::local": false,
	} {
		if got := owes.MatchString(cell); got != want {
			t.Errorf("%s: a landing takes it is %v, want %v", cell, got, want)
		}
	}
}

// Some of the table's cells need no Docker and aren't `#[ignore]`d.
func TestTheWholeTransferTableTakesBothKindsOfCells(t *testing.T) {
	lane, _ := recordingLane(nextestRunOptions{RunIgnoredToo: true})
	if got := valueAfter(lane.runArgv("", ""), "--run-ignored"); got != "all" {
		t.Errorf("--run-ignored %q, want all", got)
	}
}
