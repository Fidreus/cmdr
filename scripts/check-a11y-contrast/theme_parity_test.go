package main

import (
	"encoding/json"
	"maps"
	"math"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"testing"
)

// The real theme sheet against the real house: the anchor table it implies,
// house parity, and the themes cmdr-theme completes.

const (
	builtinThemesResolved = "testdata/builtin-themes.resolved.json"
	// houseAnchorsFile is relative to the repo root: cmdr-theme embeds it.
	houseAnchorsFile = "crates/cmdr-theme/house-anchors.generated.json"
)

// resolvedTheme is one theme of the file cmdr-theme generates.
type resolvedTheme struct {
	Inputs ThemeInputs `json:"inputs"`
	// Tints are, per mode, the mixes completion's contrast picks target,
	// keyed by the token that paints each (no `--`), as `#rrggbbaa`.
	Tints map[Mode]map[string]string `json:"tints"`
}

func loadResolvedThemes(t *testing.T) map[string]resolvedTheme {
	t.Helper()
	b, err := os.ReadFile(builtinThemesResolved)
	if err != nil {
		t.Fatal(err)
	}
	var file struct {
		Themes map[string]resolvedTheme `json:"themes"`
	}
	if err := json.Unmarshal(b, &file); err != nil {
		t.Fatal(err)
	}
	if _, ok := file.Themes["house"]; !ok {
		t.Fatalf("%s has no house theme", builtinThemesResolved)
	}
	return file.Themes
}

// withoutAnchors drops the anchor inputs, leaving what the formulas read.
func withoutAnchors(inputs ThemeInputs) ThemeInputs {
	out := make(ThemeInputs, len(inputs))
	for mode, values := range inputs {
		out[mode] = maps.Clone(values)
		maps.DeleteFunc(out[mode], func(key, _ string) bool { return strings.HasPrefix(key, houseAnchorPrefix) })
	}
	return out
}

func repoRoot(t *testing.T) string {
	t.Helper()
	root, err := findRootDir()
	if err != nil {
		t.Fatal(err)
	}
	return root
}

func loadAppThemeSheet(t *testing.T) *ThemeSheet {
	t.Helper()
	b, err := os.ReadFile(filepath.Join(repoRoot(t), "apps", "desktop", "src", "app-theme.css"))
	if err != nil {
		t.Fatal(err)
	}
	sheet, err := ParseThemeCSS("app-theme.css", string(b))
	if err != nil {
		t.Fatal(err)
	}
	return sheet
}

func loadHouseSnapshot(t *testing.T) *HouseSnapshot {
	t.Helper()
	b, err := os.ReadFile(houseSnapshotGolden)
	if err != nil {
		t.Fatal(err)
	}
	var snap HouseSnapshot
	if err := json.Unmarshal(b, &snap); err != nil {
		t.Fatal(err)
	}
	return &snap
}

// TestHouseAnchorsMatchTheSheetAndTheGolden keeps the anchor table cmdr-theme
// embeds in step with the sheet and the house snapshot. After a change,
// rewrite it here (`CMDR_BLESS_GOLDEN=1 go test -run
// TestHouseAnchorsMatchTheSheetAndTheGolden`), then re-bless cmdr-theme's
// generated files, whose house entry carries the anchors.
func TestHouseAnchorsMatchTheSheetAndTheGolden(t *testing.T) {
	house := loadResolvedThemes(t)["house"]
	anchors, err := BuildHouseAnchors(loadHouseCascade(t), loadAppThemeSheet(t), loadHouseSnapshot(t), withoutAnchors(house.Inputs))
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(repoRoot(t), houseAnchorsFile)
	if os.Getenv("CMDR_BLESS_GOLDEN") != "" {
		got, err := MarshalHouseAnchors(anchors)
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, got, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s (bless it with CMDR_BLESS_GOLDEN=1): %v", houseAnchorsFile, err)
	}
	// As data: the repo's formatter reflows the JSON on commit.
	var committed HouseAnchors
	if err := json.Unmarshal(b, &committed); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(&committed, anchors) {
		for _, name := range slices.Sorted(maps.Keys(anchors.Anchors)) {
			if !reflect.DeepEqual(committed.Anchors[name], anchors.Anchors[name]) {
				t.Errorf("--theme-%s differs", name)
			}
		}
		for name := range committed.Anchors {
			if anchors.Anchors[name] == nil {
				t.Errorf("--theme-%s is gone", name)
			}
		}
		t.Fatalf("%s is stale: bless it with CMDR_BLESS_GOLDEN=1, then re-bless cmdr-theme's generated files", houseAnchorsFile)
	}
}

// TestThemeSheetFedTheHouseInputsReproducesTheHouseLook is house parity: the
// house inputs (anchors included) through the theme sheet land on the house
// snapshot exactly, in every look and mode, so a one-line theme moves only
// what reads that line. A miss is a formula to fix or wrap in an anchor (see
// theme_anchors.go), never a tolerance.
func TestThemeSheetFedTheHouseInputsReproducesTheHouseLook(t *testing.T) {
	snap := loadHouseSnapshot(t)
	themed := mustLayer(t, loadHouseCascade(t), loadAppThemeSheet(t), loadResolvedThemes(t)["house"].Inputs)
	tokens := slices.Sorted(maps.Keys(snap.Tokens))
	misses := map[string]string{}
	for _, l := range AllLooks() {
		table := themed.Table(l)
		for _, mode := range snapshotModes {
			r := NewResolver(table, mode)
			for _, name := range tokens {
				if _, seen := misses[name]; seen {
					continue
				}
				want, _ := snap.Value(name, l, mode)
				got, err := r.Resolve("var(--" + name + ")")
				switch {
				case err != nil:
					misses[name] = l.Key(mode) + ": " + err.Error()
				case rgbaHex(got) != want:
					misses[name] = l.Key(mode) + ": " + rgbaHex(got) + ", house " + want
				}
			}
		}
	}
	if len(misses) > 0 {
		var lines []string
		for _, name := range slices.Sorted(maps.Keys(misses)) {
			lines = append(lines, "--"+name+" in "+misses[name])
		}
		t.Errorf("the theme sheet fed the house inputs misses %d tokens (first look each):\n%s", len(lines), strings.Join(lines, "\n"))
	}
}

// TestCompletionTintsMatchTheSheet holds cmdr-theme's mix constants to the
// sheet: each mix a contrast pick targets (a status tint, the portal tint,
// a toast fill, the control border) paints the same color through the
// sheet's formula, for every completed theme, within the one step of 8-bit
// rounding. Anchors are left out: the formulas are what a theme paints.
func TestCompletionTintsMatchTheSheet(t *testing.T) {
	house := loadHouseCascade(t)
	sheet := loadAppThemeSheet(t)
	themes := loadResolvedThemes(t)
	for _, id := range slices.Sorted(maps.Keys(themes)) {
		theme := themes[id]
		if len(theme.Tints) == 0 {
			t.Fatalf("%s carries no tints", id)
		}
		table := mustLayer(t, house, sheet, withoutAnchors(theme.Inputs)).Table(HouseLook)
		for mode, tints := range theme.Tints {
			r := NewResolver(table, mode)
			canvas, err := r.Resolve("var(--color-bg-primary)")
			if err != nil {
				t.Fatal(err)
			}
			for _, token := range slices.Sorted(maps.Keys(tints)) {
				want, _ := ParseColor(tints[token])
				got, err := r.Resolve("var(--" + token + ")")
				if err != nil {
					t.Fatalf("%s: --%s in %s: %v", id, token, mode, err)
				}
				got = CompositeOver(got, canvas)
				if d := max(math.Abs(got.R-want.R), math.Abs(got.G-want.G), math.Abs(got.B-want.B)); d > 1 {
					t.Errorf("%s: --%s in %s paints %s, but completion targets %s: tune the sheet's share or the one in `complete::mixes`",
						id, token, mode, rgbaHex(got), tints[token])
				}
			}
		}
	}
}

// Every theme cmdr-theme completes resolves every themeable token in every
// look it paints: completion fills every input the sheet reads without a
// fallback.
func TestEveryCompletedThemeResolvesEveryToken(t *testing.T) {
	house := loadHouseCascade(t)
	sheet := loadAppThemeSheet(t)
	tokens := slices.Sorted(maps.Keys(loadHouseSnapshot(t).Tokens))
	themes := loadResolvedThemes(t)
	for _, id := range slices.Sorted(maps.Keys(themes)) {
		themed := mustLayer(t, house, sheet, themes[id].Inputs)
		for _, l := range AllLooks() {
			table := themed.Table(l)
			for mode := range themes[id].Inputs {
				for _, name := range tokens {
					if _, err := NewResolver(table, mode).Resolve("var(--" + name + ")"); err != nil {
						t.Fatalf("%s: --%s in %s: %v", id, name, l.Key(mode), err)
					}
				}
			}
		}
	}
}
