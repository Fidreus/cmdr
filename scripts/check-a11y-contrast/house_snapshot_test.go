package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"testing"
)

const houseSnapshotGolden = "testdata/house-snapshot.golden.json"

func loadHouseCascade(t *testing.T) *Cascade {
	t.Helper()
	root, err := findRootDir()
	if err != nil {
		t.Fatalf("findRootDir: %v", err)
	}
	c, err := LoadCascade(filepath.Join(root, "apps", "desktop", "src", "app.css"))
	if err != nil {
		t.Fatalf("load app.css: %v", err)
	}
	return c
}

// TestHouseSnapshotMatchesGolden pins every themeable house token in every
// look. A diff here means the house look moved: bless only a change that's
// meant to (`CMDR_BLESS_GOLDEN=1 go test -run TestHouseSnapshotMatchesGolden`).
func TestHouseSnapshotMatchesGolden(t *testing.T) {
	snap, err := BuildHouseSnapshot(loadHouseCascade(t))
	if err != nil {
		t.Fatal(err)
	}
	if os.Getenv("CMDR_BLESS_GOLDEN") != "" {
		got, err := MarshalHouseSnapshot(snap)
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(houseSnapshotGolden, got, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	want, err := os.ReadFile(houseSnapshotGolden)
	if err != nil {
		t.Fatalf("read the golden (bless it with CMDR_BLESS_GOLDEN=1): %v", err)
	}
	// Compared as data, not bytes: the repo's formatter reflows the JSON on
	// commit.
	var old HouseSnapshot
	if err := json.Unmarshal(want, &old); err != nil {
		t.Fatalf("parse the golden: %v", err)
	}
	if reflect.DeepEqual(&old, snap) {
		return
	}
	reportSnapshotDiff(t, &old, snap)
	t.Fatal("the house snapshot moved; bless with CMDR_BLESS_GOLDEN=1 only if that's intended")
}

// reportSnapshotDiff names each token and look that changed, so a failure
// reads as "what moved" rather than a JSON blob.
func reportSnapshotDiff(t *testing.T, old, cur *HouseSnapshot) {
	t.Helper()
	shown := 0
	for _, l := range AllLooks() {
		for _, mode := range []Mode{ModeLight, ModeDark} {
			for name := range cur.Tokens {
				was, _ := old.Value(name, l, mode)
				now, _ := cur.Value(name, l, mode)
				if was != now && shown < 40 {
					t.Errorf("--%s in %s: %q -> %q", name, l.Key(mode), was, now)
					shown++
				}
			}
		}
	}
	for name := range old.Tokens {
		if _, ok := cur.Tokens[name]; !ok {
			t.Errorf("--%s left the snapshot", name)
		}
	}
}

// The snapshot covers the surfaces the theme layer maps, with the house's
// own values, and leaves out what the spec calls not themeable.
func TestHouseSnapshotCoversTheThemeableTokens(t *testing.T) {
	c := loadHouseCascade(t)
	snap, err := BuildHouseSnapshot(c)
	if err != nil {
		t.Fatal(err)
	}
	for token, want := range map[string]string{
		"color-bg-primary":   "#ffffffff",
		"color-text-primary": "#262626ff",
		"color-accent":       "#d4a006ff",
	} {
		if got, _ := snap.Value(token, HouseLook, ModeLight); got != want {
			t.Errorf("--%s light = %q, want %q", token, got, want)
		}
	}
	if got, _ := snap.Value("color-bg-primary", HouseLook, ModeDark); got != "#1e1e1eff" {
		t.Errorf("--color-bg-primary dark = %q, want #1e1e1eff", got)
	}
	for _, token := range []string{"color-tag-red", "color-tint-blue", "color-apple-blue", "color-cmdr-gold", "color-checkerboard-base", "color-overlay", "color-button-primary-bg"} {
		if _, ok := snap.Tokens[token]; ok {
			t.Errorf("--%s isn't themeable but is in the snapshot", token)
		}
	}
	if _, ok := snap.Tokens["color-tint-hover"]; !ok {
		t.Error("--color-tint-hover is a hover overlay, not a volume swatch, and belongs in the snapshot")
	}
}

// The variant looks reach the snapshot: the Windows look re-points the
// dialog surface, a size palette re-points the tiers, and Increase contrast
// darkens the borders.
func TestHouseSnapshotRecordsTheVariantLooks(t *testing.T) {
	snap, err := BuildHouseSnapshot(loadHouseCascade(t))
	if err != nil {
		t.Fatal(err)
	}
	windows := lookWith(func(l *Look) { l.Windows = true })
	none := lookWith(func(l *Look) { l.SizeColors = "none" })
	ic := lookWith(func(l *Look) { l.IncreaseContrast = true })
	for _, c := range []struct {
		token string
		look  Look
	}{
		{"color-bg-dialog", windows},
		{"color-size-kb", none},
		{"color-border", ic},
	} {
		base, _ := snap.Value(c.token, HouseLook, ModeLight)
		got, _ := snap.Value(c.token, c.look, ModeLight)
		if got == base {
			t.Errorf("--%s in %s equals the house value %s", c.token, c.look.Key(ModeLight), base)
		}
	}
	if got, _ := snap.Value("color-size-kb", none, ModeLight); got != mustValue(t, snap, "color-text-secondary", HouseLook, ModeLight) {
		t.Errorf("--color-size-kb under the none palette = %s, want --color-text-secondary's", got)
	}
}

func mustValue(t *testing.T, s *HouseSnapshot, token string, l Look, mode Mode) string {
	t.Helper()
	v, ok := s.Value(token, l, mode)
	if !ok {
		t.Fatalf("--%s missing from the snapshot", token)
	}
	return v
}
