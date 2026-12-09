package main

import (
	"maps"
	"os"
	"path/filepath"
	"testing"
)

// fixtureInputs are the `--theme-*` inputs the fixture tests seed, both
// modes, as Rust's completed payload carries them (`#rrggbbaa`).
var fixtureInputs = ThemeInputs{
	ModeLight: {"background": "#102030ff", "surface": "#203040ff", "text": "#e0e0e0ff", "selection-text": "#ffff55ff"},
	ModeDark:  {"background": "#000000ff", "surface": "#111111ff", "text": "#eeeeeeff", "selection-text": "#ff8080ff"},
}

func readFixture(t *testing.T, name string) string {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("testdata", "theme-layer", name))
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

func mustParseCascade(t *testing.T, css string) *Cascade {
	t.Helper()
	c, err := ParseCascade("house.css", css)
	if err != nil {
		t.Fatal(err)
	}
	return c
}

func mustParseThemeCSS(t *testing.T, css string) *ThemeSheet {
	t.Helper()
	s, err := ParseThemeCSS("theme.css", css)
	if err != nil {
		t.Fatal(err)
	}
	return s
}

func mustLayer(t *testing.T, house *Cascade, sheet *ThemeSheet, inputs ThemeInputs) *Cascade {
	t.Helper()
	c, err := house.WithTheme(sheet, inputs)
	if err != nil {
		t.Fatal(err)
	}
	return c
}

// fixtureLayer layers the fixture theme over the fixture house.
func fixtureLayer(t *testing.T, inputs ThemeInputs) (house, themed *Cascade) {
	t.Helper()
	house = mustParseCascade(t, readFixture(t, "house.css"))
	return house, mustLayer(t, house, mustParseThemeCSS(t, readFixture(t, "theme.css")), inputs)
}

// resolvedIn resolves one token of a cascade in a look and mode to `#rrggbbaa`.
func resolvedIn(t *testing.T, c *Cascade, l Look, mode Mode, name string) string {
	t.Helper()
	color, err := NewResolver(c.Table(l), mode).Resolve("var(--" + name + ")")
	if err != nil {
		t.Fatalf("%s --%s: %v", l.Key(mode), name, err)
	}
	return rgbaHex(color)
}

type layerCase struct {
	look       Look
	mode       Mode
	name, want string
}

func checkLayerCases(t *testing.T, c *Cascade, cases []layerCase) {
	t.Helper()
	for _, tc := range cases {
		if got := resolvedIn(t, c, tc.look, tc.mode, tc.name); got != tc.want {
			t.Errorf("%s --%s = %s, want %s", tc.look.Key(tc.mode), tc.name, got, tc.want)
		}
	}
}

var (
	windowsLook = Look{SizeColors: "rainbow", DateColors: "app", Windows: true}
	micaLook    = Look{SizeColors: "rainbow", DateColors: "app", Windows: true, Mica: true}
)

// Each shape in the theme selector grammar takes effect in its look, over
// the house block of the same variant.
func TestThemeLayerAppliesEveryGrammarShape(t *testing.T) {
	_, themed := fixtureLayer(t, fixtureInputs)
	ic := lookWith(func(l *Look) { l.IncreaseContrast = true })
	micaRT := micaLook
	micaRT.ReduceTransparency = true
	checkLayerCases(t, themed, []layerCase{
		// The base block, both modes, reading the seeded inputs.
		{HouseLook, ModeLight, "color-bg-primary", "#102030ff"},
		{HouseLook, ModeDark, "color-bg-primary", "#000000ff"},
		{HouseLook, ModeLight, "color-text-primary", "#e0e0e0ff"},
		// The dark media query.
		{HouseLook, ModeDark, "color-bg-dialog", "#070707ff"},
		// Increase contrast, light and dark.
		{ic, ModeLight, "color-text-primary", "#000000ff"},
		{ic, ModeDark, "color-text-primary", "#ffffffff"},
		// Differentiate without color.
		{lookWith(func(l *Look) { l.DifferentiateWithoutColor = true }), ModeLight, "color-selection-fg", "#bfbf40ff"},
		// Reduce transparency, re-pointing at the themed tokens.
		{lookWith(func(l *Look) { l.ReduceTransparency = true }), ModeLight, "color-border-glass", "#e0e0e0ff"},
		{lookWith(func(l *Look) { l.ReduceTransparency = true }), ModeLight, "color-bg-sidebar-from", "#102030ff"},
		// The size and date palettes.
		{lookWith(func(l *Look) { l.SizeColors = "app" }), ModeLight, "color-size-kb", "#e0e0e0ff"},
		{lookWith(func(l *Look) { l.DateColors = "wilting" }), ModeDark, "color-age-old", "#111111ff"},
		// The Windows look, light and dark.
		{windowsLook, ModeLight, "color-bg-dialog", "#203040ff"},
		{windowsLook, ModeDark, "color-bg-dialog", "#000000ff"},
		// Mica, and Mica stepping aside under reduce transparency.
		{micaLook, ModeLight, "color-bg-sidebar-from", "#203040ff"},
		{micaRT, ModeLight, "color-bg-sidebar-from", "#102030ff"},
	})
}

// The trap a theme sheet must avoid: `:root[data-theme]` (0,2,0) ties the
// Windows look's `:root[data-look='windows']` and wins on source order (the
// theme sheet loads last), and it beats house `html.increase-contrast`
// (0,1,1), so a bare theme block flattens both variants. Mica's (0,3,0)
// beats it instead, so the theme loses there. The theme's own variant
// blocks restore each.
func TestThemeLayerVariantBlocksRestoreWhatABareBlockFlattens(t *testing.T) {
	house := mustParseCascade(t, `
:root { --color-bg-dialog: #ebebeb; --color-text-primary: #262626; --color-bg-sidebar-from: #ffffffcc; }
html.increase-contrast { --color-text-primary: #000000; }
:root[data-look='windows'] { --color-bg-dialog: #f3f3f3; }
:root[data-window-material='mica']:not(.reduce-transparency) { --color-bg-sidebar-from: #ffffff00; }
`)
	bare := `
:root[data-theme] {
  --color-bg-dialog: var(--theme-surface);
  --color-text-primary: var(--theme-text);
  --color-bg-sidebar-from: var(--theme-background);
}
`
	ic := lookWith(func(l *Look) { l.IncreaseContrast = true })

	flat := mustLayer(t, house, mustParseThemeCSS(t, bare), fixtureInputs)
	checkLayerCases(t, flat, []layerCase{
		{windowsLook, ModeLight, "color-bg-dialog", "#203040ff"},
		{ic, ModeLight, "color-text-primary", "#e0e0e0ff"},
		{micaLook, ModeLight, "color-bg-sidebar-from", "#ffffff00"},
	})

	restored := mustLayer(t, house, mustParseThemeCSS(t, bare+`
:root[data-theme][data-look='windows'] { --color-bg-dialog: #f3f3f3; }
:root[data-theme].increase-contrast { --color-text-primary: #000000; }
:root[data-theme][data-window-material='mica']:not(.reduce-transparency) { --color-bg-sidebar-from: var(--theme-surface); }
`), fixtureInputs)
	checkLayerCases(t, restored, []layerCase{
		{windowsLook, ModeLight, "color-bg-dialog", "#f3f3f3ff"},
		{ic, ModeLight, "color-text-primary", "#000000ff"},
		{micaLook, ModeLight, "color-bg-sidebar-from", "#203040ff"},
	})
}

// A mode without inputs is a mode without a theme: `data-theme` is absent
// there, so the house resolves untouched (a one-mode theme in its other
// mode, or no theme at all).
func TestThemeLayerWithoutInputsForAModeIsTheHouseLook(t *testing.T) {
	lightOnly := ThemeInputs{ModeLight: fixtureInputs[ModeLight]}
	for name, inputs := range map[string]ThemeInputs{"no theme": {}, "light only": lightOnly} {
		house, themed := fixtureLayer(t, inputs)
		for _, l := range AllLooks() {
			if got, want := themed.Table(l).Dark, house.Table(l).Dark; !maps.Equal(got, want) {
				t.Fatalf("%s: %s differs from the house", name, l.Key(ModeDark))
			}
			if _, ok := inputs[ModeLight]; !ok && !maps.Equal(themed.Table(l).Light, house.Table(l).Light) {
				t.Fatalf("%s: %s differs from the house", name, l.Key(ModeLight))
			}
		}
	}
	_, themed := fixtureLayer(t, lightOnly)
	if got := resolvedIn(t, themed, HouseLook, ModeLight, "color-bg-primary"); got != "#102030ff" {
		t.Errorf("light-only theme in light: --color-bg-primary = %s, want the theme's #102030ff", got)
	}
}

// The inputs land inline on the root, which outranks any selector: a sheet
// declaring an input itself never beats the seeded value.
func TestThemeLayerInputsOutrankTheSheet(t *testing.T) {
	house := mustParseCascade(t, `:root { --color-bg-primary: #ffffff; }`)
	sheet := mustParseThemeCSS(t, `
:root[data-theme] { --theme-background: #ff0000; --color-bg-primary: var(--theme-background); }
:root[data-theme].increase-contrast { --theme-background: #00ff00; }
`)
	themed := mustLayer(t, house, sheet, fixtureInputs)
	ic := lookWith(func(l *Look) { l.IncreaseContrast = true })
	checkLayerCases(t, themed, []layerCase{
		{HouseLook, ModeLight, "color-bg-primary", "#102030ff"},
		{ic, ModeLight, "color-bg-primary", "#102030ff"},
	})
}

// Layering the real house cascade under an empty theme sheet with no inputs
// moves nothing in any look: the layer adds only what's gated on
// `data-theme`.
func TestThemeLayerOverTheRealHouseMovesNothingWithoutATheme(t *testing.T) {
	house := loadHouseCascade(t)
	themed := mustLayer(t, house, mustParseThemeCSS(t, readFixture(t, "theme.css")), ThemeInputs{})
	for _, l := range AllLooks() {
		got, want := themed.Table(l), house.Table(l)
		if !maps.Equal(got.Light, want.Light) || !maps.Equal(got.Dark, want.Dark) {
			t.Fatalf("%s moved with no theme selected", l.Key(ModeLight))
		}
	}
}

// Every block in a theme sheet is a root token block keyed on a bare
// `[data-theme]`, in the grammar, at the top level or in the dark media
// query. Anything else fails: a silent skip is how a variant goes unchecked,
// and an ungated block would move the house look.
func TestParseThemeCSSFailsOutsideTheGrammar(t *testing.T) {
	cases := map[string]string{
		"ungated root block":    `:root { --color-bg-primary: var(--theme-background); }`,
		"ungated class block":   `html.increase-contrast { --color-text-primary: #000000; }`,
		"negated data-theme":    `:root:not([data-theme]) { --color-bg-primary: #000000; }`,
		"data-theme value":      `:root[data-theme='retro-blue'] { --color-bg-primary: #000000; }`,
		"unknown attribute":     `:root[data-theme][data-mood='blue'] { --color-bg-primary: #000000; }`,
		"unknown class":         `:root[data-theme].dimmed { --color-bg-primary: #000000; }`,
		"component rule":        `.file-entry { --color-selection-fg: var(--theme-text); }`,
		"descendant rule":       `:root[data-theme] .file-pane { --color-bg-primary: #000000; }`,
		"plain property":        `:root[data-theme] { color: red; }`,
		"no color tokens":       `:root[data-theme] { --titlebar-height: 0px; } body { margin: 0; }`,
		"unknown media query":   `@media (min-width: 600px) { :root[data-theme] { --color-bg-primary: #000000; } }`,
		"forced colors":         `@media (forced-colors: active) { :root[data-theme] { --color-bg-primary: Canvas; } }`,
		"old-WebKit fallback":   `@supports not (color: color-mix(in oklch, red, blue)) { :root[data-theme] { --color-bg-primary: #000000; } }`,
		"layer":                 `@layer theme { :root[data-theme] { --color-bg-primary: #000000; } }`,
		"import":                `@import './more.css';`,
		"one bad selector of 2": `:root[data-theme], :root { --color-bg-primary: #000000; }`,
	}
	for name, css := range cases {
		if _, err := ParseThemeCSS("theme.css", css); err == nil {
			t.Errorf("%s: want an error", name)
		}
	}
}

func TestWithThemeRejectsBadInputs(t *testing.T) {
	house := mustParseCascade(t, `:root { --color-bg-primary: #ffffff; }`)
	sheet := mustParseThemeCSS(t, `:root[data-theme] { --color-bg-primary: var(--theme-background); }`)
	cases := map[string]ThemeInputs{
		"input named as a property": {ModeLight: {"--theme-background": "#000000ff"}},
		"input with a space":        {ModeLight: {"pane background": "#000000ff"}},
		"empty value":               {ModeLight: {"background": " "}},
		"unknown mode":              {Mode("sepia"): {"background": "#000000ff"}},
	}
	for name, inputs := range cases {
		if _, err := house.WithTheme(sheet, inputs); err == nil {
			t.Errorf("%s: want an error", name)
		}
	}
	themed := mustLayer(t, house, sheet, fixtureInputs)
	if _, err := themed.WithTheme(sheet, fixtureInputs); err == nil {
		t.Error("layering a second theme: want an error")
	}
}
