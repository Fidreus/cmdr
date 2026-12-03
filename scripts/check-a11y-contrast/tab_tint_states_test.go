package main

import (
	"strings"
	"testing"
)

// TestTabTintStatesClearAAOnTheRealTokens is the readability promise for
// tinted tabs (#1616): every tab label clears 4.5:1 and every tab mark 3:1, on
// every tint, in light and dark, in each look, under every accent. `-v` prints
// the worst case per row.
func TestTabTintStatesClearAAOnTheRealTokens(t *testing.T) {
	a := NewAnalyzer(loadAppCSSVars(t))
	text, marks := a.AnalyzeTabTintStates()
	want := 0
	for _, sc := range tabTintScenarios {
		want += 2 * len(sc.Tiers)
	}
	if got := len(text) + len(marks); got != want {
		t.Fatalf("got %d findings, want %d (one per scenario × look × mode)", got, want)
	}
	for _, f := range append(text, marks...) {
		t.Logf("%-5s %.2f:1 (need %.1f) %s accent=%q", f.Mode, f.Ratio, f.Threshold, f.Selector, f.AccentVariant)
		if !f.IsPassing {
			t.Errorf("tinted tab contrast fails: %s [%s accent=%q] %.2f:1, need %.1f", f.Selector, f.Mode, f.AccentVariant, f.Ratio, f.Threshold)
		}
	}
}

// TestTabTintStatesMixTheTintIn pins that the sweep really composes the tint:
// a red tab's surface isn't the untinted token.
func TestTabTintStatesMixTheTintIn(t *testing.T) {
	vars := loadAppCSSVars(t)
	red := paneTintHue{Name: "red", VarName: "color-tint-red"}
	for _, mode := range []Mode{ModeLight, ModeDark} {
		for _, state := range []tabTintState{tabStateInactive, tabStateHover, tabStateActive} {
			plain, ok1 := resolveTabTintBg(vars, mode, rowPaneTints[0], state)
			tinted, ok2 := resolveTabTintBg(vars, mode, red, state)
			if !ok1 || !ok2 {
				t.Fatalf("%s %s: surface didn't resolve", mode, state.Name)
			}
			if plain == tinted {
				t.Errorf("%s %s: red tint left the surface at %s", mode, state.Name, plain.Hex())
			}
			if tinted.R <= tinted.B {
				t.Errorf("%s %s: red tint isn't warm: %s", mode, state.Name, tinted.Hex())
			}
		}
	}
}

// TestTabTintStatesKeepActiveAndInactiveApart pins the design rule that a
// tinted active tab still reads as the active one: in both modes it stays
// lighter than the inactive tabs around it, as the untinted bar does.
func TestTabTintStatesKeepActiveAndInactiveApart(t *testing.T) {
	vars := loadAppCSSVars(t)
	for _, tier := range []rowContrastTier{tierDefault, tierIncrease} {
		table := tableFor(vars, tier)
		for _, mode := range []Mode{ModeLight, ModeDark} {
			for _, tint := range rowPaneTints {
				active, _ := resolveTabTintBg(table, mode, tint, tabStateActive)
				inactive, _ := resolveTabTintBg(table, mode, tint, tabStateInactive)
				if RelativeLuminance(active) <= RelativeLuminance(inactive) {
					t.Errorf("%s tint=%s%s: active %s isn't lighter than inactive %s", mode, tint.Name, tierTag(tier), active.Hex(), inactive.Hex())
				}
				if ratio := ContrastRatio(active, inactive); ratio < 1.1 {
					t.Errorf("%s tint=%s%s: active and inactive only %.2f:1 apart", mode, tint.Name, tierTag(tier), ratio)
				}
			}
		}
	}
}

// TestTabTintStatesFailOnAnUnreadableLabel guards the gate itself: a label
// token too close to the tinted surface must fail, and a missing token must
// fail too, never skip.
func TestTabTintStatesFailOnAnUnreadableLabel(t *testing.T) {
	vars := loadAppCSSVars(t)
	vars.Light["color-text-secondary"] = "#bbbbbb"
	text, _ := NewAnalyzer(vars).AnalyzeTabTintStates()
	failed := false
	for _, f := range text {
		if strings.HasPrefix(f.Selector, "inactive tab label") && f.Mode == ModeLight && !f.IsPassing {
			failed = true
		}
	}
	if !failed {
		t.Error("a #bbbbbb inactive label passed the light sweep")
	}

	delete(vars.Light, "color-tab-band")
	delete(vars.Differentiate, "color-tab-band")
	_, marks := NewAnalyzer(vars).AnalyzeTabTintStates()
	for _, f := range marks {
		if strings.HasPrefix(f.Selector, "focused pane's tab accent band") && f.Mode == ModeLight && f.IsPassing {
			t.Error("a missing --color-tab-band passed instead of failing")
		}
	}
}
