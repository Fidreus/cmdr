package main

import (
	"reflect"
	"strings"
	"testing"
)

// anchorHouse is a house cascade with one plain token, one with an increase
// contrast variant, and the live accent (which no theme input fixes).
const anchorHouse = `
:root { --color-bg-primary: #ffffff; --color-text-primary: #262626; --color-border: #dddddd; --color-error-bg: #fef2f2; --color-accent: #d4a006; --color-cursor: #d4a00633; }
html.increase-contrast { --color-border: #8a8a8a; }
@media (prefers-color-scheme: dark) {
  :root { --color-bg-primary: #1e1e1e; --color-text-primary: #dddddd; --color-border: #444444; --color-error-bg: #450a0a; }
  html.increase-contrast { --color-border: #808080; }
}
`

// anchorInputs are the house inputs without anchors, as completion fills them.
var anchorInputs = ThemeInputs{
	ModeLight: {"background": "#ffffffff", "text": "#262626ff", "border": "#ddddddff", "danger": "#d32f2fff"},
	ModeDark:  {"background": "#1e1e1eff", "text": "#ddddddff", "border": "#444444ff", "danger": "#f44336ff"},
}

// anchorCascade parses anchorHouse as `app.css`, the sheet whose tokens the
// snapshot calls themeable.
func anchorCascade(t *testing.T) *Cascade {
	t.Helper()
	c, err := ParseCascade("app.css", anchorHouse)
	if err != nil {
		t.Fatal(err)
	}
	return c
}

func anchorSnapshot(t *testing.T) *HouseSnapshot {
	t.Helper()
	snap, err := BuildHouseSnapshot(anchorCascade(t))
	if err != nil {
		t.Fatal(err)
	}
	return snap
}

func buildAnchors(t *testing.T, sheet string) (*HouseAnchors, error) {
	t.Helper()
	return BuildHouseAnchors(anchorCascade(t), mustParseThemeCSS(t, sheet), anchorSnapshot(t), anchorInputs)
}

func TestAnchorOfReadsPastExplicitKeys(t *testing.T) {
	cases := map[string][3]string{
		"var(--theme-house-error-bg, color-mix(in srgb, var(--theme-danger) 6%, var(--theme-background)))": {"house-error-bg", "color-mix(in srgb, var(--theme-danger) 6%, var(--theme-background))", "true"},
		"var(--theme-surface-raised, var(--theme-house-bg-tertiary, var(--theme-surface)))":                {"house-bg-tertiary", "var(--theme-surface)", "true"},
		"var(--theme-background)": {"", "", "false"},
		"var(--theme-surface-raised, color-mix(in srgb, var(--theme-surface), var(--theme-text) 6%))": {"", "", "false"},
		"color-mix(in srgb, var(--theme-house-x, red) 10%, blue)":                                     {"", "", "false"},
	}
	for value, want := range cases {
		name, formula, ok := anchorOf(value)
		if name != want[0] || formula != want[1] || (ok != (want[2] == "true")) {
			t.Errorf("anchorOf(%q) = %q, %q, %v; want %q", value, name, formula, ok, want)
		}
	}
}

// Each anchor takes the house value per mode wherever its declaration wins,
// and reads the inputs behind its formula, through the tokens it names.
func TestHouseAnchorsTakeTheSnapshotValueAndTheFormulasReads(t *testing.T) {
	got, err := buildAnchors(t, `
:root[data-theme] {
  --color-bg-primary: var(--theme-background);
  --color-text-primary: var(--theme-text);
  --color-border: var(--theme-border);
  --color-error-bg: var(--theme-house-error-bg, color-mix(in srgb, var(--theme-danger) 6%, var(--color-bg-primary)));
}
:root[data-theme].increase-contrast {
  --color-border: var(--theme-house-border-ic, color-mix(in srgb, var(--theme-border), var(--color-text-primary) 45%));
}
`)
	if err != nil {
		t.Fatal(err)
	}
	want := map[string]*HouseAnchor{
		"house-error-bg": {
			Token: "--color-error-bg",
			Light: &ModeAnchor{Value: "#fef2f2ff", Reads: []string{"background", "danger"}},
			Dark:  &ModeAnchor{Value: "#450a0aff", Reads: []string{"background", "danger"}},
		},
		"house-border-ic": {
			Token: "--color-border",
			Light: &ModeAnchor{Value: "#8a8a8aff", Reads: []string{"border", "text"}},
			Dark:  &ModeAnchor{Value: "#808080ff", Reads: []string{"border", "text"}},
		},
	}
	if !reflect.DeepEqual(got.Anchors, want) {
		for name, a := range got.Anchors {
			t.Logf("%s: %+v light %+v dark %+v", name, a, a.Light, a.Dark)
		}
		t.Fatal("anchors differ")
	}
}

func TestHouseAnchorsRefuseWhatTheyCantHold(t *testing.T) {
	cases := map[string]struct{ sheet, wantErr string }{
		"two values in one mode": {
			// The base block also wins under increase contrast, where the
			// house border differs.
			sheet:   `:root[data-theme] { --color-border: var(--theme-house-border, color-mix(in srgb, var(--theme-border), var(--theme-text) 1%)); }`,
			wantErr: "split the block",
		},
		"unneeded": {
			sheet:   `:root[data-theme] { --color-bg-primary: var(--theme-house-bg-primary, var(--theme-background)); }`,
			wantErr: "unneeded",
		},
		"reads the live accent": {
			sheet:   `:root[data-theme] { --color-cursor: var(--theme-house-cursor, color-mix(in srgb, var(--color-accent), transparent 70%)); }`,
			wantErr: "--color-accent",
		},
		"one anchor, two tokens": {
			sheet: `:root[data-theme] {
  --color-error-bg: var(--theme-house-x, color-mix(in srgb, var(--theme-danger) 6%, var(--theme-background)));
  --color-text-primary: var(--theme-house-x, color-mix(in srgb, var(--theme-text), white 1%));
}`,
			wantErr: "anchors both",
		},
		"nested anchor": {
			sheet:   `:root[data-theme] { --color-error-bg: color-mix(in srgb, var(--theme-house-x, red) 6%, var(--theme-background)); }`,
			wantErr: "whole value",
		},
	}
	for name, tc := range cases {
		_, err := buildAnchors(t, tc.sheet)
		if err == nil || !strings.Contains(err.Error(), tc.wantErr) {
			t.Errorf("%s: err = %v, want one mentioning %q", name, err, tc.wantErr)
		}
	}
}
