package main

import (
	"encoding/json"
	"fmt"
	"maps"
	"regexp"
	"slices"
	"strings"
)

// House anchors: the house look's exact values, carried as theme inputs.
//
// The theme sheet derives each token from the core inputs with a formula, and
// a formula fed the house inputs lands near the house value, not on it: the
// house values are hand-tuned hexes. So a formula that misses is wrapped in an
// anchor, `var(--theme-house-<id>, <formula>)`, and completion (cmdr-theme)
// writes `--theme-house-<id>` with the house value while every input the
// formula reads is still the house's. Change one and the anchor drops, so the
// formula takes over. The house inputs then reproduce the house look exactly,
// and a one-line theme moves only what reads the line.
//
// BuildHouseAnchors derives the table from the sheet and the house snapshot,
// never from a hand-kept list: which declarations are anchored and what their
// formulas read come from the sheet, and each anchor's value per mode from the
// snapshot, in every look where its declaration wins. It's committed as
// `crates/cmdr-theme/house-anchors.generated.json`, which the crate embeds.

// houseAnchorPrefix starts every anchor input's name (without `--theme-`).
const houseAnchorPrefix = "house-"

// HouseAnchors is the generated file's shape.
type HouseAnchors struct {
	Comment string `json:"$comment"`
	// Anchors are keyed by input name (`house-error-bg`, written as
	// `--theme-house-error-bg`).
	Anchors map[string]*HouseAnchor `json:"anchors"`
}

// HouseAnchor is one anchored declaration family: one token, and per mode the
// house value and the inputs its formula reads. A mode it never wins in has
// no entry.
type HouseAnchor struct {
	Token string      `json:"token"`
	Light *ModeAnchor `json:"light,omitempty"`
	Dark  *ModeAnchor `json:"dark,omitempty"`
}

// ModeAnchor is an anchor's half for one mode.
type ModeAnchor struct {
	// Value is the house value, `#rrggbbaa`.
	Value string `json:"value"`
	// Reads are the inputs the formula reads, through any token it names:
	// public keys and completion's derived inputs, sorted.
	Reads []string `json:"reads"`
}

func (a *HouseAnchor) half(mode Mode) **ModeAnchor {
	if mode == ModeDark {
		return &a.Dark
	}
	return &a.Light
}

const houseAnchorsNote = "Generated from apps/desktop/src/app-theme.css and the house snapshot by the contrast checker's TestHouseAnchorsMatchTheSheetAndTheGolden; rewrite with CMDR_BLESS_GOLDEN=1. Don't edit by hand."

var (
	varRefPattern    = regexp.MustCompile(`var\(\s*--([a-z0-9-]+)`)
	anchorRefPattern = regexp.MustCompile(`var\(\s*--` + themeInputPrefix + houseAnchorPrefix)
)

// anchorOf returns the anchor a theme declaration's value is, past any
// explicit key in front of it (`var(--theme-surface-raised,
// var(--theme-house-bg-tertiary, <formula>))`), with the formula it falls
// back to.
func anchorOf(value string) (name, formula string, ok bool) {
	for {
		value = strings.TrimSpace(value)
		if !strings.HasPrefix(value, "var(") || matchParenEnd(value, 3) != len(value)-1 {
			return "", "", false
		}
		args := splitTopLevelCommas(value[len("var(") : len(value)-1])
		input, isInput := strings.CutPrefix(strings.TrimSpace(args[0]), "--"+themeInputPrefix)
		if !isInput || len(args) < 2 {
			return "", "", false
		}
		rest := strings.Join(args[1:], ",")
		if strings.HasPrefix(input, houseAnchorPrefix) {
			return input, strings.TrimSpace(rest), true
		}
		value = rest
	}
}

// BuildHouseAnchors derives the anchor table. formulaInputs are the house
// inputs without any anchor, which the unneeded-anchor check resolves the
// formulas with.
func BuildHouseAnchors(house *Cascade, sheet *ThemeSheet, snap *HouseSnapshot, formulaInputs ThemeInputs) (*HouseAnchors, error) {
	if err := checkAnchorPlacement(sheet); err != nil {
		return nil, err
	}
	gated, err := house.WithTheme(sheet, ThemeInputs{ModeLight: {}, ModeDark: {}})
	if err != nil {
		return nil, err
	}
	formulas, err := house.WithTheme(sheet, formulaInputs)
	if err != nil {
		return nil, err
	}
	b := &anchorBuilder{
		out:    &HouseAnchors{Comment: houseAnchorsNote, Anchors: make(map[string]*HouseAnchor)},
		snap:   snap,
		sites:  make(map[string][]anchorSite),
		seenIn: make(map[string]string),
		reads:  make(map[string]map[string]bool),
	}
	tokens := slices.Sorted(maps.Keys(snap.Tokens))
	for _, l := range AllLooks() {
		for _, mode := range snapshotModes {
			won := gated.winners(l, mode)
			for _, token := range tokens {
				if d, ok := won[token]; ok && d.theme {
					if err := b.record(d, l, mode, won); err != nil {
						return nil, err
					}
				}
			}
		}
	}
	if err := b.finish(formulas); err != nil {
		return nil, err
	}
	return b.out, nil
}

// anchorSite is one look and mode where an anchor's declaration wins.
type anchorSite struct {
	look    Look
	mode    Mode
	formula string
}

// anchorBuilder collects the anchors across every look and mode.
type anchorBuilder struct {
	out    *HouseAnchors
	snap   *HouseSnapshot
	sites  map[string][]anchorSite
	seenIn map[string]string          // anchor + mode → the first look key it was valued in
	reads  map[string]map[string]bool // anchor + mode → its reads
}

// record notes the winning theme declaration d of its token in one look and
// mode, if it's an anchor.
func (b *anchorBuilder) record(d cascadeDecl, l Look, mode Mode, won map[string]cascadeDecl) error {
	name, formula, ok := anchorOf(d.value)
	if !ok {
		return nil
	}
	a := b.out.Anchors[name]
	if a == nil {
		a = &HouseAnchor{Token: "--" + d.name}
		b.out.Anchors[name] = a
	}
	if a.Token != "--"+d.name {
		return fmt.Errorf("%s:%d: --theme-%s anchors both %s and --%s; give each token its own", d.file, d.line, name, a.Token, d.name)
	}
	want, _ := b.snap.Value(d.name, l, mode)
	half := a.half(mode)
	key := name + " " + string(mode)
	switch {
	case *half == nil:
		*half = &ModeAnchor{Value: want}
		b.seenIn[key] = l.Key(mode)
		b.reads[key] = make(map[string]bool)
	case (*half).Value != want:
		return fmt.Errorf("%s:%d: --theme-%s (--%s) is %s in %s but %s in %s: one anchor holds one value per mode, so split the block",
			d.file, d.line, name, d.name, (*half).Value, b.seenIn[key], want, l.Key(mode))
	}
	if err := themeReads(formula, won, b.reads[key], map[string]bool{}); err != nil {
		return fmt.Errorf("%s:%d: --theme-%s in %s: %w", d.file, d.line, name, l.Key(mode), err)
	}
	b.sites[name] = append(b.sites[name], anchorSite{l, mode, formula})
	return nil
}

// finish sorts each anchor's reads and refuses an unneeded one: a formula
// that, fed the house inputs, already lands on the house value everywhere its
// declaration wins.
func (b *anchorBuilder) finish(formulas *Cascade) error {
	for name, a := range b.out.Anchors {
		for _, mode := range snapshotModes {
			if half := *a.half(mode); half != nil {
				half.Reads = slices.Sorted(maps.Keys(b.reads[name+" "+string(mode)]))
			}
		}
		needed := false
		for _, s := range b.sites[name] {
			got, err := NewResolver(formulas.Table(s.look), s.mode).Resolve(s.formula)
			if err != nil {
				return fmt.Errorf("--theme-%s's formula in %s: %w", name, s.look.Key(s.mode), err)
			}
			if rgbaHex(got) != (*a.half(s.mode)).Value {
				needed = true
				break
			}
		}
		if !needed {
			return fmt.Errorf("--theme-%s is unneeded: its formula already lands on the house value of %s everywhere it applies, so drop the anchor", name, a.Token)
		}
	}
	return nil
}

// checkAnchorPlacement fails on an anchor anywhere but a declaration's whole
// value (past explicit keys): the generator, and so completion, wouldn't know
// it.
func checkAnchorPlacement(sheet *ThemeSheet) error {
	for _, d := range sheet.decls {
		refs := len(anchorRefPattern.FindAllStringIndex(d.value, -1))
		if refs == 0 {
			continue
		}
		if _, _, ok := anchorOf(d.value); !ok || refs > 1 {
			return fmt.Errorf("%s:%d: --%s: an anchor must be the declaration's whole value, after any explicit key, and the only one", d.file, d.line, d.name)
		}
	}
	return nil
}

// themeReads adds the inputs expr reads to into: each `--theme-*` it names
// (anchors aside: an anchor is a constant, and its formula reads what it
// reads), and the inputs behind each token it names, which must be the theme
// sheet's in this look: a house token the theme can't move (the live accent,
// say) has no single house value to anchor.
func themeReads(expr string, won map[string]cascadeDecl, into, seen map[string]bool) error {
	for _, m := range varRefPattern.FindAllStringSubmatch(expr, -1) {
		name := m[1]
		input, isInput := strings.CutPrefix(name, themeInputPrefix)
		switch {
		case isInput && strings.HasPrefix(input, houseAnchorPrefix):
		case isInput:
			into[input] = true
		case !seen[name]:
			seen[name] = true
			d, ok := won[name]
			if !ok || !d.theme {
				return fmt.Errorf("the formula reads --%s, which the theme sheet doesn't set here, so its house value isn't the theme's to hold", name)
			}
			if err := themeReads(d.value, won, into, seen); err != nil {
				return err
			}
		}
	}
	return nil
}

// MarshalHouseAnchors renders the generated file's bytes: indented JSON with
// a trailing newline.
func MarshalHouseAnchors(a *HouseAnchors) ([]byte, error) {
	out, err := json.MarshalIndent(a, "", "  ")
	if err != nil {
		return nil, err
	}
	return append(out, '\n'), nil
}
