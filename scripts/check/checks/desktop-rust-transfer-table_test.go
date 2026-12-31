package checks

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// The lanes find the table by its module path alone, so a rename would leave a landing without its
// slice and nobody the wiser.
func TestTheTransferTableIsWhereTheLanesLookForIt(t *testing.T) {
	suites := filepath.Join("..", "..", "..", filepath.FromSlash(engineSuitesDir))
	for file, holds := range map[string]string{
		"main.rs":               "mod " + strings.TrimSuffix(transferTableAtom, "::") + ";",
		"transfer_table/mod.rs": "mod every_landing {",
	} {
		source, err := os.ReadFile(filepath.Join(suites, filepath.FromSlash(file)))
		if err != nil {
			t.Fatal(err)
		}
		if !strings.Contains(string(source), holds) {
			t.Errorf("%s doesn't hold `%s`, which the lanes select the transfer table by", file, holds)
		}
	}
}

func TestALandingRunsItsSliceOfTheTransferTable(t *testing.T) {
	want := "test(transfer_table::every_landing::)"
	if filter := fixtureIntegrationFilter(""); !strings.Contains(filter, want) {
		t.Errorf("the fixture lane's filter leaves out %s: %s", want, filter)
	}
}

// Some of the table's cells need no Docker and aren't `#[ignore]`d.
func TestTheWholeTransferTableTakesBothKindsOfCells(t *testing.T) {
	lane, _ := recordingLane(nextestRunOptions{RunIgnoredToo: true})
	if got := valueAfter(lane.runArgv("", ""), "--run-ignored"); got != "all" {
		t.Errorf("--run-ignored %q, want all", got)
	}
}
