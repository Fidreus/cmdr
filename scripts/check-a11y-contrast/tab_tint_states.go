package main

import "fmt"

// Tab text and marks on volume-tinted tabs (GitHub issue #1616).
//
// A tab whose folder sits on a tinted volume mixes its own surface with the
// volume's tint (`volume-tint.svelte.ts::getTabTintBgs`, written inline on the
// tab by `TabBar.svelte`), so the rule walker only ever sees the untinted
// tokens. This sweep composes the surface each tab state really paints, for
// every tint (plus none) × mode × look × accent, and pairs every text role and
// mark the tab draws on it:
//
//   - Text, 4.5:1: the inactive label (`--color-text-secondary`, or the
//     deeper `--color-text-tab-tinted` once tinted: the secondary gray falls
//     under AA on a warm light tint), the hovered
//     inactive label and the active label (`--color-text-primary`).
//   - Marks, 3:1: the close glyph (`--color-text-tertiary`, shown on hover and
//     on the active tab), the glyph on the close button's hover circle, and,
//     under Increase contrast, the focus ring's ink layer, which sits just
//     outside a tab, over its tinted neighbours.
//   - The focused pane's accent band on a tinted active tab, gated under
//     Differentiate without color like the untinted one in `non_text_states.go`.
//
// Mirrors the CSS in `TabBar.svelte`: change a tab state's color or surface
// there and this list must follow.

// tabTintState is one surface a tab paints.
type tabTintState struct {
	// Name labels the state in the report.
	Name string
	// BaseVar is the untinted surface token the tint mixes into (without `--`).
	BaseVar string
	// Hover darkens (light) or lightens (dark) the tinted surface by 5%, the
	// `.tab:hover:not(.active)` rule.
	Hover bool
}

var (
	tabStateInactive = tabTintState{Name: "inactive tab", BaseVar: "color-bg-tab-inactive"}
	tabStateHover    = tabTintState{Name: "hovered inactive tab", BaseVar: "color-bg-tab-inactive", Hover: true}
	tabStateActive   = tabTintState{Name: "active tab", BaseVar: "color-bg-secondary"}
)

// tabTintScenario pairs one fg token with the tab states it's drawn on.
type tabTintScenario struct {
	Name  string
	FgVar string
	// TintedFgVar replaces FgVar on a tinted tab, when the tab swaps its text
	// token there (empty: the same token on every tab).
	TintedFgVar string
	States      []tabTintState
	// OnCloseHover draws the fg on the close button's hover circle (the
	// tertiary text at 20% over the tab surface) instead of the bare surface.
	OnCloseHover bool
	Threshold    float64
	Tiers        []rowContrastTier
}

var tabTintScenarios = []tabTintScenario{
	{Name: "inactive tab label", FgVar: "color-text-secondary", TintedFgVar: "color-text-tab-tinted", States: []tabTintState{tabStateInactive}, Threshold: 4.5, Tiers: []rowContrastTier{tierDefault, tierIncrease}},
	{Name: "hovered tab label", FgVar: "color-text-primary", States: []tabTintState{tabStateHover}, Threshold: 4.5, Tiers: []rowContrastTier{tierDefault, tierIncrease}},
	{Name: "active tab label", FgVar: "color-text-primary", States: []tabTintState{tabStateActive}, Threshold: 4.5, Tiers: []rowContrastTier{tierDefault, tierIncrease}},
	{Name: "tab close glyph", FgVar: "color-text-tertiary", States: []tabTintState{tabStateHover, tabStateActive}, Threshold: 3, Tiers: []rowContrastTier{tierDefault, tierIncrease}},
	{Name: "tab close glyph on its hover circle", FgVar: "color-text-primary", States: []tabTintState{tabStateHover, tabStateActive}, OnCloseHover: true, Threshold: 3, Tiers: []rowContrastTier{tierDefault, tierIncrease}},
	{Name: "tab focus ring ink layer", FgVar: "color-focus-ink", States: []tabTintState{tabStateInactive, tabStateActive}, Threshold: 3, Tiers: []rowContrastTier{tierIncrease}},
	{Name: "focused pane's tab accent band on a tinted tab", FgVar: "color-tab-band", States: []tabTintState{tabStateActive}, Threshold: 3, Tiers: []rowContrastTier{tierDifferentiate}},
}

// AnalyzeTabTintStates returns the worst finding per (scenario, look, mode).
// The text findings feed the WCAG gate and the APCA floor; the marks join the
// non-text gate, so they stay out of the APCA text floor.
func (a *Analyzer) AnalyzeTabTintStates() (text, marks []Finding) {
	for _, sc := range tabTintScenarios {
		for _, tier := range sc.Tiers {
			for _, mode := range []Mode{ModeLight, ModeDark} {
				f := a.worstTabTint(sc, tier, mode)
				if sc.Threshold >= 4.5 {
					text = append(text, f)
				} else {
					marks = append(marks, f)
				}
			}
		}
	}
	return text, marks
}

// worstTabTint sweeps tints × states × accents for one (scenario, look, mode).
// A token that doesn't resolve fails the finding: a renamed token must not
// turn the gate green.
func (a *Analyzer) worstTabTint(sc tabTintScenario, tier rowContrastTier, mode Mode) Finding {
	base := tableFor(a.Vars, tier)
	worst := Finding{File: syntheticTabTintPath(), Mode: mode, Threshold: sc.Threshold, Ratio: -1}
	for _, tint := range rowPaneTints {
		for _, state := range sc.States {
			for _, accent := range AccentVariants {
				vars := base
				if !accent.IsDefault {
					vars = withAccentOverride(base, accent)
				}
				a.RulesEvaluated++
				selector := fmt.Sprintf("%s (worst: tint=%s, %s)%s", sc.Name, tint.Name, state.Name, tierTag(tier))
				bg, okBg := resolveTabTintBg(vars, mode, tint, state)
				if okBg && sc.OnCloseHover {
					circle, ok := resolveExpr(vars, mode, "color-mix(in srgb, var(--color-text-tertiary), transparent 80%)")
					bg, okBg = CompositeOver(circle, bg), ok
				}
				fgVar := sc.FgVar
				if tint.VarName != "" && sc.TintedFgVar != "" {
					fgVar = sc.TintedFgVar
				}
				fg, okFg := resolveVar(vars, mode, fgVar)
				if !okBg || !okFg {
					worst.Selector, worst.Ratio, worst.IsPassing = selector, 0, false
					worst.Warnings = append(worst.Warnings, fmt.Sprintf("%s: couldn't resolve --%s or the tab bg", selector, fgVar))
					return worst
				}
				if !fg.Opaque() {
					fg = CompositeOver(fg, bg)
				}
				ratio := ContrastRatio(fg, bg)
				if worst.Ratio < 0 || ratio < worst.Ratio {
					worst.FG, worst.BG, worst.Ratio, worst.Selector = fg, bg, ratio, selector
					worst.AccentVariant = ""
					if !accent.IsDefault {
						worst.AccentVariant = accent.Name
					}
				}
			}
		}
	}
	worst.IsPassing = worst.Ratio >= worst.Threshold
	return worst
}

// resolveTabTintBg returns the opaque surface one tab state paints: its base
// token, mixed with the tint at `--pane-tint-fg-pct` the way the pane is
// (`resolvePaneBg`), then the hover shift.
func resolveTabTintBg(vars *VarTable, mode Mode, tint paneTintHue, state tabTintState) (RGBA, bool) {
	expr := fmt.Sprintf("var(--%s)", state.BaseVar)
	if tint.VarName != "" {
		tintPct, ok := resolvePercent(vars, mode, "pane-tint-fg-pct")
		if !ok {
			return RGBA{}, false
		}
		expr = fmt.Sprintf("color-mix(in oklch, %s %d%%, var(--%s) %d%%)", expr, 100-tintPct, tint.VarName, tintPct)
	}
	if state.Hover {
		shift := "black"
		if mode == ModeDark {
			shift = "white"
		}
		expr = fmt.Sprintf("color-mix(in srgb, %s, %s 5%%)", expr, shift)
	}
	bg, ok := resolveExpr(vars, mode, expr)
	if !ok {
		return RGBA{}, false
	}
	if !bg.Opaque() {
		primary, ok := resolveVar(vars, mode, "color-bg-primary")
		if !ok {
			return RGBA{}, false
		}
		bg = CompositeOver(bg, primary)
	}
	return bg, true
}

// resolveExpr resolves an arbitrary CSS color expression against the table.
func resolveExpr(vars *VarTable, mode Mode, expr string) (RGBA, bool) {
	c, err := NewResolver(vars, mode).Resolve(expr)
	return c, err == nil
}

func syntheticTabTintPath() string {
	return "scripts/check-a11y-contrast/tab_tint_states.go"
}
