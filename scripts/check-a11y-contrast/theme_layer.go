package main

import (
	"errors"
	"fmt"
	"maps"
	"regexp"
	"slices"
	"strings"
)

// The theme layer: a theme stylesheet (custom themes, #1632) layered over the
// house cascade, plus the `--theme-*` inputs the theme module writes inline
// on the root, resolved together the way the browser resolves them. The
// house cascade loads first and the theme sheet last, so specificity decides
// first and the theme sheet wins ties.
//
// The theme selector grammar is the house grammar (cascade.go) with every
// block gated: each selector is a root compound that tests `[data-theme]`
// (never negated), bare for both modes or `[data-theme='dark']` /
// `[data-theme='light']` for one, the blocks declare custom properties only,
// and there's no at-rule. The theme module sets `data-theme` to the mode it
// paints, which a forcing `appearance` picks whatever the OS scheme says, so
// a dark block keyed on the scheme's media query would paint light formulas
// under a forced-dark theme on a light OS. Anything else fails the parse,
// whether or not it sets a color: an ungated block would move the house
// look, and a silent skip is how a variant goes unchecked.

// themeInputPrefix turns a public theme key into its input property name
// (without `--`): `background` is `--theme-background`.
const themeInputPrefix = "theme-"

// themeAccentKey is the input that carries a theme's own accent. The sheet
// never reads it: the accent module writes it to `--color-accent` and its
// derived tokens, as for the App color, so the cascade does the same
// (Cascade.Table). A theme without one leaves the App color in charge.
const themeAccentKey = "accent"

// ThemeInputs are a theme's seeded inputs per mode, keyed by public theme key
// (`background`, `text-muted`), each a CSS color. A mode without an entry is
// a mode the theme doesn't paint: `data-theme` is absent there, and the house
// look shows.
type ThemeInputs map[Mode]map[string]string

// ThemeSheet is a parsed theme stylesheet, ready to layer over a house
// cascade.
type ThemeSheet struct {
	decls []cascadeDecl
}

// ParseThemeCSS parses a theme stylesheet under the theme selector grammar.
func ParseThemeCSS(name, content string) (*ThemeSheet, error) {
	p := &cascadeParser{out: &Cascade{}, theme: true}
	if err := p.parseFile(name, content, nil); err != nil {
		return nil, err
	}
	return &ThemeSheet{decls: p.out.decls}, nil
}

var themeKeyPattern = regexp.MustCompile(`^[a-z][a-z0-9]*(-[a-z0-9]+)*$`)

// WithTheme returns the cascade with sheet loaded after it and inputs seeded
// inline. Its tables (Table, VarTable.WithLook) resolve the themed look in
// every look and mode.
func (c *Cascade) WithTheme(sheet *ThemeSheet, inputs ThemeInputs) (*Cascade, error) {
	if c.layered {
		return nil, errors.New("the cascade already has a theme layered over it")
	}
	for mode, values := range inputs {
		if mode != ModeLight && mode != ModeDark {
			return nil, fmt.Errorf("theme inputs for unknown mode %q", mode)
		}
		for _, key := range slices.Sorted(maps.Keys(values)) {
			if !themeKeyPattern.MatchString(key) {
				return nil, fmt.Errorf("theme input %q: want a kebab-case theme key, like `text-muted`", key)
			}
			if strings.TrimSpace(values[key]) == "" {
				return nil, fmt.Errorf("theme input %q (%s) has no value", key, mode)
			}
		}
	}
	out := &Cascade{
		decls:   slices.Concat(c.decls, sheet.decls),
		layered: true,
		inputs:  make(ThemeInputs, len(inputs)),
	}
	for i := len(c.decls); i < len(out.decls); i++ {
		out.decls[i].order += len(c.decls)
	}
	for mode, values := range inputs {
		out.inputs[mode] = maps.Clone(values)
	}
	return out, nil
}

// checkThemeBlock returns why a rule doesn't belong in a theme sheet, or nil.
func checkThemeBlock(prelude, body string) error {
	for _, sel := range splitSelectorList(prelude) {
		if !isRootCompound(sel) {
			return fmt.Errorf("`%s` isn't a root token block; a theme sheet holds only those", sel)
		}
		parsed, ok := parseRootSelector(sel)
		if !ok {
			return fmt.Errorf("`%s` is outside the theme selector grammar; model it in cascade.go", sel)
		}
		if !slices.ContainsFunc(parsed.conds, isThemeGate) {
			return fmt.Errorf("`%s` doesn't test `[data-theme]` (or `[data-theme='dark']`), so it would move the house look", sel)
		}
	}
	for _, d := range splitDeclarations(body) {
		name, _, _ := strings.Cut(strings.TrimSpace(d), ":")
		if name = strings.TrimSpace(name); name != "" && !strings.HasPrefix(name, "--") {
			return fmt.Errorf("`%s` sets `%s`; a theme sheet sets custom properties only", prelude, name)
		}
	}
	return nil
}

func isThemeGate(c rootCondition) bool {
	return c.attr == "data-theme" && !c.negated
}
