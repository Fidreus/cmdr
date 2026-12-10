package main

import (
	"fmt"
	"maps"
	"slices"
	"strings"
	"testing"
)

// mustParseAppCSS parses a self-contained token stylesheet into its house
// look table.
func mustParseAppCSS(t *testing.T, css string) *VarTable {
	t.Helper()
	vt, err := ParseAppCSS(css)
	if err != nil {
		t.Fatal(err)
	}
	return vt
}

// withVariantCSS turns a hand-built table into a cascade: its values become
// the bare `:root` blocks (light, then dark), and css's blocks follow them,
// so a fixture adds variant blocks the way app.css writes them.
func withVariantCSS(t *testing.T, base *VarTable, css string) *VarTable {
	t.Helper()
	block := func(m map[string]string) string {
		var b strings.Builder
		for _, name := range slices.Sorted(maps.Keys(m)) {
			fmt.Fprintf(&b, "  --%s: %s;\n", name, m[name])
		}
		return b.String()
	}
	src := ":root {\n" + block(base.Light) + "}\n@media (prefers-color-scheme: dark) {\n:root {\n" + block(base.Dark) + "}\n}\n" + css
	return mustParseAppCSS(t, src)
}

// rawIn reads one token from the table of a look and mode.
func rawIn(t *testing.T, vt *VarTable, l Look, mode Mode, name string) string {
	t.Helper()
	got, _ := vt.WithLook(l).Raw(name, mode)
	return got
}

func lookWith(edit func(*Look)) Look {
	l := HouseLook
	edit(&l)
	return l
}

func TestCascadeScopedPaletteBlocksApplyOnlyToTheirLook(t *testing.T) {
	vt := mustParseAppCSS(t, `
:root { --color-size-kb: #111111; --color-age-old: #222222; }
:root[data-size-colors='app'] { --color-size-kb: #333333; }
:root[data-date-colors='wilting'] { --color-age-old: #444444; }
@media (prefers-color-scheme: dark) {
  :root { --color-age-old: #555555; }
  :root[data-date-colors='wilting'] { --color-age-old: #666666; }
}
`)
	app := lookWith(func(l *Look) { l.SizeColors = "app" })
	wilting := lookWith(func(l *Look) { l.DateColors = "wilting" })
	cases := []struct {
		look       Look
		mode       Mode
		name, want string
	}{
		{HouseLook, ModeLight, "color-size-kb", "#111111"},
		{app, ModeLight, "color-size-kb", "#333333"},
		{app, ModeDark, "color-size-kb", "#333333"},
		{HouseLook, ModeDark, "color-age-old", "#555555"},
		{wilting, ModeLight, "color-age-old", "#444444"},
		{wilting, ModeDark, "color-age-old", "#666666"},
	}
	for _, c := range cases {
		if got := rawIn(t, vt, c.look, c.mode, c.name); got != c.want {
			t.Errorf("%s --%s = %q, want %q", c.look.Key(c.mode), c.name, got, c.want)
		}
	}
}

// The Windows look's `:root[data-look='windows']` (0,2,0) beats
// `html.increase-contrast` (0,1,1) whatever the source order, and Mica's
// `:root[data-window-material='mica']:not(.reduce-transparency)` (0,3,0)
// beats `html.reduce-transparency` but steps aside under it.
func TestCascadeHonorsSpecificityAcrossLooks(t *testing.T) {
	vt := mustParseAppCSS(t, `
:root { --color-bg-dialog: #aaaaaa; --color-bg-sidebar-from: #aaaaaa; }
:root[data-look='windows'] { --color-bg-dialog: #bbbbbb; }
:root[data-window-material='mica']:not(.reduce-transparency) { --color-bg-sidebar-from: #ffffff80; }
html.increase-contrast { --color-bg-dialog: #cccccc; }
html.reduce-transparency { --color-bg-sidebar-from: var(--color-bg-secondary); }
`)
	windowsIC := Look{SizeColors: "rainbow", DateColors: "app", Windows: true, IncreaseContrast: true}
	mica := Look{SizeColors: "rainbow", DateColors: "app", Windows: true, Mica: true}
	micaRT := mica
	micaRT.ReduceTransparency = true
	cases := []struct {
		look       Look
		name, want string
	}{
		{lookWith(func(l *Look) { l.IncreaseContrast = true }), "color-bg-dialog", "#cccccc"},
		{windowsIC, "color-bg-dialog", "#bbbbbb"},
		{mica, "color-bg-sidebar-from", "#ffffff80"},
		{micaRT, "color-bg-sidebar-from", "var(--color-bg-secondary)"},
	}
	for _, c := range cases {
		if got := rawIn(t, vt, c.look, ModeLight, c.name); got != c.want {
			t.Errorf("%s --%s = %q, want %q", c.look.Key(ModeLight), c.name, got, c.want)
		}
	}
}

// Equal specificity falls to source order: the later block wins.
func TestCascadeBreaksSpecificityTiesBySourceOrder(t *testing.T) {
	vt := mustParseAppCSS(t, `
html.reduce-transparency { --color-border-glass: #111111; }
html.increase-contrast { --color-border-glass: #222222; }
`)
	both := lookWith(func(l *Look) { l.IncreaseContrast, l.ReduceTransparency = true, true })
	if got := rawIn(t, vt, both, ModeLight, "color-border-glass"); got != "#222222" {
		t.Errorf("tie went to %q, want the later block's #222222", got)
	}
}

// Forced colors, the old-WebKit fallbacks, and component rules never reach
// the house tables.
func TestCascadeLeavesOutBlocksNoModeledLookApplies(t *testing.T) {
	vt := mustParseAppCSS(t, `
:root { --color-text-primary: #262626; --color-selection-fg: #cc0000; }
@supports (forced-color-adjust: none) {
  @media (forced-colors: active) {
    :root:root { --color-text-primary: CanvasText; }
  }
}
@supports not (color: color-mix(in oklch, red, blue)) {
  :root { --color-text-primary: #000000; }
}
:root[data-force-old-webkit] { --color-text-primary: #000001; }
.file-entry.is-selected { --color-selection-fg: #00ff00; }
html.increase-contrast .file-pane { --color-selection-fg: #0000ff; }
`)
	for _, l := range AllLooks() {
		for _, mode := range []Mode{ModeLight, ModeDark} {
			if got := rawIn(t, vt, l, mode, "color-text-primary"); got != "#262626" {
				t.Fatalf("%s text = %q, want #262626", l.Key(mode), got)
			}
			if got := rawIn(t, vt, l, mode, "color-selection-fg"); got != "#cc0000" {
				t.Fatalf("%s selection-fg = %q, want #cc0000", l.Key(mode), got)
			}
		}
	}
}

// A root block that sets a color token where the model can't place it fails
// the parse: a silent skip is how a variant goes unchecked.
func TestCascadeFailsOnAnUnmodeledColorBlock(t *testing.T) {
	cases := map[string]string{
		"unknown attribute":  `:root[data-mood='blue'] { --color-bg-primary: #0000ff; }`,
		"unknown class":      `html.dimmed { --color-bg-primary: #000000; }`,
		"unknown at-rule":    `@media (min-width: 600px) { :root { --color-bg-primary: #000000; } }`,
		"light-scheme media": `@media (prefers-color-scheme: light) { :root { --color-bg-primary: #000000; } }`,
	}
	for name, css := range cases {
		if _, err := ParseAppCSS(css); err == nil {
			t.Errorf("%s: want an error", name)
		}
	}
}

// A root block outside the grammar that sets no color token is fine: it
// can't move a color.
func TestCascadeIgnoresUnmodeledBlocksWithoutColors(t *testing.T) {
	vt := mustParseAppCSS(t, `
:root { --titlebar-height: 28px; }
:root:not([data-overlay-title-bar]) { --titlebar-height: 0px; }
@media (prefers-reduced-motion: no-preference) { html { --motion: 1; } }
`)
	if got := vt.Light["titlebar-height"]; got != "28px" {
		t.Errorf("titlebar-height = %q, want 28px", got)
	}
}

func TestLookKeysAreUnique(t *testing.T) {
	seen := make(map[string]bool)
	for _, l := range AllLooks() {
		for _, mode := range []Mode{ModeLight, ModeDark} {
			k := l.Key(mode)
			if seen[k] {
				t.Fatalf("duplicate look key %q", k)
			}
			seen[k] = true
		}
	}
	if AllLooks()[0] != HouseLook {
		t.Error("AllLooks must start with HouseLook")
	}
}
