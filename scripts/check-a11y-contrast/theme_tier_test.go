package main

import (
	"maps"
	"slices"
	"strings"
	"testing"
)

// The theme tier on the real house and sheet: the completed themes pass, a
// failing theme is caught and named, only painted modes are checked, and
// stale inputs fail before any pass runs.

func runTier(t *testing.T, themes map[string]resolvedTheme) *ThemeTierResult {
	t.Helper()
	tier, err := AnalyzeThemeTier(loadHouseCascade(t), loadAppThemeSheet(t), themes, nil)
	if err != nil {
		t.Fatal(err)
	}
	return tier
}

func gatedViolations(tier *ThemeTierResult) []Finding {
	return FilterViolations(slices.Concat(tier.Text, tier.NonText))
}

func TestEveryCompletedThemePassesTheTier(t *testing.T) {
	tier := runTier(t, mustLoadResolvedThemes(t))
	for _, f := range gatedViolations(tier) {
		t.Errorf("theme=%s %s (%s): %.2f, need %.1f", f.Theme, f.Selector, f.Mode, f.Ratio, f.Threshold)
	}
	if len(tier.Checked) != len(mustLoadResolvedThemes(t))-1 {
		t.Errorf("checked %v, want every theme but the house", tier.Checked)
	}
}

// failingTheme is the house inputs with the marked red pinned to the
// canvas, which no row can read.
func failingTheme(t *testing.T, appearance string) resolvedTheme {
	t.Helper()
	house := mustLoadResolvedThemes(t)[themeTierHouseID]
	inputs := withoutAnchors(house.Inputs)
	for mode := range inputs {
		inputs[mode]["selection-text"] = inputs[mode]["background"]
	}
	return resolvedTheme{Appearance: appearance, Inputs: inputs}
}

func TestTheTierCatchesAndNamesAFailingTheme(t *testing.T) {
	tier := runTier(t, map[string]resolvedTheme{
		themeTierHouseID:  mustLoadResolvedThemes(t)[themeTierHouseID],
		"invisible-marks": failingTheme(t, "system"),
	})
	violations := gatedViolations(tier)
	if len(violations) == 0 {
		t.Fatal("a theme whose marked red is its canvas passed")
	}
	looks := map[string]bool{}
	for _, f := range violations {
		if !strings.HasPrefix(f.Theme, "invisible-marks") {
			t.Fatalf("a finding names %q, not the theme", f.Theme)
		}
		looks[f.Theme] = true
	}
	if !looks["invisible-marks"] || !looks["invisible-marks, look=windows"] {
		t.Errorf("want findings on macOS and under the Windows look, got %v", slices.Sorted(maps.Keys(looks)))
	}
}

func TestAForcedAppearanceChecksItsModeOnly(t *testing.T) {
	tier := runTier(t, map[string]resolvedTheme{
		themeTierHouseID: mustLoadResolvedThemes(t)[themeTierHouseID],
		"dark-marks":     failingTheme(t, "dark"),
	})
	if want := []string{"dark-marks (dark only)"}; !slices.Equal(tier.Checked, want) {
		t.Errorf("checked %v, want %v", tier.Checked, want)
	}
	for _, f := range slices.Concat(tier.Text, tier.NonText, tier.Walked) {
		if f.Mode != ModeDark {
			t.Fatalf("%s checked in %s, which the theme never shows", f.Selector, f.Mode)
		}
	}
}

func TestStaleHouseAnchorsFailTheInputsCheck(t *testing.T) {
	house, sheet := loadHouseCascade(t), loadAppThemeSheet(t)
	themes := mustLoadResolvedThemes(t)
	if err := checkThemeTierInputs(house, sheet, themes); err != nil {
		t.Fatalf("the committed inputs: %v", err)
	}
	stale := maps.Clone(themes)
	inputs := ThemeInputs{ModeLight: maps.Clone(themes[themeTierHouseID].Inputs[ModeLight]), ModeDark: themes[themeTierHouseID].Inputs[ModeDark]}
	inputs[ModeLight]["house-error-bg"] = "#123456ff"
	stale[themeTierHouseID] = resolvedTheme{Appearance: "system", Inputs: inputs}
	err := checkThemeTierInputs(house, sheet, stale)
	if err == nil || !strings.Contains(err.Error(), "--theme-house-error-bg in light") {
		t.Fatalf("want the stale anchor named, got %v", err)
	}
}

// A per-mode table never lends a light-only theme input to dark: a house
// anchor that holds in light but drops in dark must stay undefined there.
func TestAThemedTableKeepsEachModesInputsApart(t *testing.T) {
	themed := mustLayer(t, loadHouseCascade(t), loadAppThemeSheet(t), ThemeInputs{
		ModeLight: {"house-error-bg": "#123456ff"},
		ModeDark:  {},
	})
	if _, ok := themed.Table(HouseLook).Raw("theme-house-error-bg", ModeDark); ok {
		t.Error("dark reads the light-only input")
	}
}
