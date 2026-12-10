package main

import (
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
)

// The house token cascade: every custom property `app.css` and the token
// files it imports declare on the root element, with the selector's real
// specificity and source order, so any look the app can show resolves the
// way the browser resolves it.
//
// A root token block is a compound selector on the root element (`:root…` or
// `html…`, no combinator) in the selector grammar below. A rule on any other
// element (`.file-entry.is-selected { --color-selection-fg: … }`) is a
// component rule, which the rule walker and the scenario synthesizers own. A
// root block the grammar doesn't cover, or a root block inside an at-rule it
// doesn't know, fails the parse when it sets a `--color-*` token: a silent skip
// is how a variant goes unchecked.

// Look is one combination of the root-level switches the app can turn on, the
// conditions the house cascade's variant blocks key on. The zero value isn't
// a valid look: start from HouseLook.
type Look struct {
	// IncreaseContrast is the `increase-contrast` class (macOS Increase
	// contrast, or `prefers-contrast: more`).
	IncreaseContrast bool
	// DifferentiateWithoutColor is the `differentiate-without-color` class.
	DifferentiateWithoutColor bool
	// ReduceTransparency is the `reduce-transparency` class.
	ReduceTransparency bool
	// SizeColors is `data-size-colors`: `rainbow` (the default), `app`, or `none`.
	SizeColors string
	// DateColors is `data-date-colors`: `app` (the default), `wilting`, or `none`.
	DateColors string
	// Windows is `data-look='windows'`, the Windows look (else `macos`).
	Windows bool
	// Mica is `data-window-material='mica'`, Windows 11's Mica behind a glass
	// child window. Only under the Windows look.
	Mica bool

	// theme is `data-theme`'s value, the mode a theme paints (`light` or
	// `dark`), or "" while no theme paints. It's no switch of its own: the
	// cascade sets it per mode from its theme inputs (theme_layer.go), so
	// looks and their keys leave it out.
	theme Mode
}

// HouseLook is the default look: macOS, every accessibility switch off, the
// default size and date palettes.
var HouseLook = Look{SizeColors: "rainbow", DateColors: "app"}

var (
	sizePalettes = []string{"rainbow", "app", "none"}
	datePalettes = []string{"app", "wilting", "none"}
)

// AllLooks lists every look the app can show, HouseLook first.
func AllLooks() []Look {
	out := []Look{}
	for _, win := range []struct{ windows, mica bool }{{false, false}, {true, false}, {true, true}} {
		for _, size := range sizePalettes {
			for _, date := range datePalettes {
				for flags := range 8 {
					out = append(out, Look{
						IncreaseContrast:          flags&1 != 0,
						DifferentiateWithoutColor: flags&2 != 0,
						ReduceTransparency:        flags&4 != 0,
						SizeColors:                size,
						DateColors:                date,
						Windows:                   win.windows,
						Mica:                      win.mica,
					})
				}
			}
		}
	}
	return out
}

// Key names the look in one mode: the mode, then each switch that differs
// from HouseLook, in a fixed order (`dark+increase-contrast+look=windows`).
func (l Look) Key(mode Mode) string {
	parts := []string{string(mode)}
	if l.IncreaseContrast {
		parts = append(parts, "increase-contrast")
	}
	if l.DifferentiateWithoutColor {
		parts = append(parts, "differentiate-without-color")
	}
	if l.ReduceTransparency {
		parts = append(parts, "reduce-transparency")
	}
	if l.SizeColors != HouseLook.SizeColors {
		parts = append(parts, "size-colors="+l.SizeColors)
	}
	if l.DateColors != HouseLook.DateColors {
		parts = append(parts, "date-colors="+l.DateColors)
	}
	if l.Windows {
		parts = append(parts, "look=windows")
	}
	if l.Mica {
		parts = append(parts, "mica")
	}
	return strings.Join(parts, "+")
}

// rootClasses are the `<html>` classes a root token block may key on.
var rootClasses = map[string]func(Look) bool{
	"increase-contrast":           func(l Look) bool { return l.IncreaseContrast },
	"differentiate-without-color": func(l Look) bool { return l.DifferentiateWithoutColor },
	"reduce-transparency":         func(l Look) bool { return l.ReduceTransparency },
}

// rootAttributes are the `<html>` attributes a root token block may key on,
// each with the value it has in a look ("" for absent).
var rootAttributes = map[string]func(Look) string{
	"data-size-colors": func(l Look) string { return l.SizeColors },
	"data-date-colors": func(l Look) string { return l.DateColors },
	"data-look": func(l Look) string {
		if l.Windows {
			return "windows"
		}
		return "macos"
	},
	"data-window-material": func(l Look) string {
		if l.Mica {
			return "mica"
		}
		return ""
	},
	// The old-WebKit simulation (`#lib/utils/webkit-compat`). The check models
	// modern WebKit, so no look sets it; `scripts/check-css-fallbacks/` covers
	// the fallbacks.
	"data-force-old-webkit": func(Look) string { return "" },
	// The theme layer's gate (theme_layer.go): the mode the theme paints,
	// which a forcing `appearance` picks whatever the OS scheme says.
	"data-theme": func(l Look) string { return string(l.theme) },
}

// attributeValues are the only values a selector may test some rootAttributes
// for (`[data-theme='dark']`, never `[data-theme='retro-blue']`); a bare
// presence test stays open to them.
var attributeValues = map[string][]string{"data-theme": {string(ModeLight), string(ModeDark)}}

// specificity is a selector's (ids, classes, types) weight.
type specificity [3]int

func (s specificity) less(o specificity) bool {
	for i := range s {
		if s[i] != o[i] {
			return s[i] < o[i]
		}
	}
	return false
}

// rootCondition is one simple selector of a root compound: a class or an
// attribute test, possibly negated by `:not()`.
type rootCondition struct {
	class   string // set for a class test
	attr    string // set for an attribute test
	value   string // the attribute value; "" with hasValue false is a presence test
	hasVal  bool
	negated bool
}

func (c rootCondition) matches(l Look) bool {
	var ok bool
	if c.class != "" {
		ok = rootClasses[c.class](l)
	} else {
		got := rootAttributes[c.attr](l)
		ok = got != "" && (!c.hasVal || got == c.value)
	}
	return ok != c.negated
}

// rootSelector is a parsed root compound selector.
type rootSelector struct {
	conds []rootCondition
	spec  specificity
}

func (s rootSelector) matches(l Look) bool {
	for _, c := range s.conds {
		if !c.matches(l) {
			return false
		}
	}
	return true
}

// The grammar: `:root` or `html`, then any run of `:root`, `.class`,
// `[attr]`, `[attr='value']`, and `:not(<one of those>)`, with classes and
// attributes from rootClasses and rootAttributes.
var (
	rootClassPattern = regexp.MustCompile(`^\.([a-z][a-z0-9-]*)`)
	rootAttrPattern  = regexp.MustCompile(`^\[([a-z][a-z0-9-]*)(?:=(?:'([^']*)'|"([^"]*)"))?\]`)
)

// parseRootSelector parses one root compound selector. It returns ok=false
// for a selector outside the grammar.
func parseRootSelector(sel string) (rootSelector, bool) {
	var out rootSelector
	rest := sel
	switch {
	case strings.HasPrefix(rest, ":root"):
		out.spec[1]++
		rest = rest[len(":root"):]
	case strings.HasPrefix(rest, "html"):
		out.spec[2]++
		rest = rest[len("html"):]
	default:
		return rootSelector{}, false
	}
	for rest != "" {
		if r, ok := strings.CutPrefix(rest, ":root"); ok {
			out.spec[1]++
			rest = r
			continue
		}
		negated := false
		inner := rest
		if r, ok := strings.CutPrefix(rest, ":not("); ok {
			end := strings.IndexByte(r, ')')
			if end < 0 {
				return rootSelector{}, false
			}
			negated, inner, rest = true, r[:end], r[end+1:]
		}
		cond, n, ok := parseRootSimple(inner)
		if !ok || (negated && n != len(inner)) {
			return rootSelector{}, false
		}
		if !negated {
			rest = rest[n:]
		}
		cond.negated = negated
		out.conds = append(out.conds, cond)
		out.spec[1]++
	}
	return out, true
}

// parseRootSimple parses one class or attribute test at the start of s and
// returns it with the bytes it consumed.
func parseRootSimple(s string) (rootCondition, int, bool) {
	if m := rootClassPattern.FindStringSubmatch(s); m != nil {
		if _, known := rootClasses[m[1]]; !known {
			return rootCondition{}, 0, false
		}
		return rootCondition{class: m[1]}, len(m[0]), true
	}
	if m := rootAttrPattern.FindStringSubmatch(s); m != nil {
		if _, known := rootAttributes[m[1]]; !known {
			return rootCondition{}, 0, false
		}
		hasVal := strings.Contains(m[0], "=")
		value := m[2] + m[3]
		if allowed, limited := attributeValues[m[1]]; hasVal && limited && !slices.Contains(allowed, value) {
			return rootCondition{}, 0, false
		}
		return rootCondition{attr: m[1], value: value, hasVal: hasVal}, len(m[0]), true
	}
	return rootCondition{}, 0, false
}

// cascadeDecl is one custom property declaration in a root token block.
type cascadeDecl struct {
	name  string // without the leading `--`
	value string
	sel   rootSelector
	dark  bool // inside `@media (prefers-color-scheme: dark)`
	order int  // source order across every file
	file  string
	line  int
	theme bool // from a theme sheet (Cascade.WithTheme)
}

// Cascade is the parsed house token cascade, optionally with a theme sheet
// layered over it (Cascade.WithTheme).
type Cascade struct {
	decls []cascadeDecl

	// layered marks a cascade with a theme sheet; inputs are its seeded
	// `--theme-*` values per mode, and a mode without an entry has no theme.
	layered bool
	inputs  ThemeInputs
	// runtimeAccent paints each themed mode's accent tokens as the accent
	// module writes them (Table), for the theme tier. House parity and the
	// anchors leave it off: they compare the sheet with app.css as written.
	runtimeAccent bool
}

// WithRuntimeAccent returns the layered cascade with its themed modes'
// accent tokens painted as the accent module writes them.
func (c *Cascade) WithRuntimeAccent() *Cascade {
	out := *c
	out.runtimeAccent = true
	return &out
}

// atContext is what the at-rules around a block say about it.
type atContext struct {
	dark bool
	// skip names why the blocks inside never apply to a modeled look (forced
	// colors, old WebKit); empty when they may.
	skip string
	// unknown is the prelude of an at-rule the model doesn't know; a root
	// token block inside one can't be placed in the cascade.
	unknown string
}

// importer reads the file a relative `@import` names, returning its content
// and the importer for the files it imports in turn.
type importer func(rel string) (name, content string, next importer, err error)

// cascadeParser walks one stylesheet (and its imports) into a Cascade.
type cascadeParser struct {
	out   *Cascade
	order int
	// theme parses a theme sheet under the stricter theme grammar
	// (theme_layer.go).
	theme bool
}

// LoadCascade parses the stylesheet at path, following its relative
// `@import`s in place, so the imported files' blocks take their real source
// order.
func LoadCascade(path string) (*Cascade, error) {
	content, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	p := &cascadeParser{out: &Cascade{}}
	if err := p.parseFile(filepath.Base(path), string(content), fileImporter(filepath.Dir(path))); err != nil {
		return nil, err
	}
	return p.out, nil
}

func fileImporter(dir string) importer {
	return func(rel string) (string, string, importer, error) {
		path := filepath.Join(dir, rel)
		body, err := os.ReadFile(path)
		if err != nil {
			return "", "", nil, fmt.Errorf("read %s: %w", rel, err)
		}
		return filepath.Base(path), string(body), fileImporter(filepath.Dir(path)), nil
	}
}

var importPattern = regexp.MustCompile(`^@import\s+['"](\./[^'"]+\.css)['"]$`)

func (p *cascadeParser) parseFile(name, content string, imp importer) error {
	return p.parseBody(name, imp, blankComments(content), 0, len(content), atContext{})
}

// parseBody walks the rules in s[start:end].
func (p *cascadeParser) parseBody(file string, imp importer, s string, start, end int, ctx atContext) error {
	i := start
	for i < end {
		for i < end && isSpace(s[i]) {
			i++
		}
		if i >= end {
			return nil
		}
		stop := strings.IndexAny(s[i:end], "{;")
		if stop < 0 {
			return nil
		}
		stop += i
		prelude := collapseWhitespace(s[i:stop])
		if s[stop] == ';' {
			if err := p.statement(file, imp, prelude, lineAt(s, i)); err != nil {
				return err
			}
			i = stop + 1
			continue
		}
		close := matchingBrace(s, stop)
		if close < 0 || close > end {
			return fmt.Errorf("%s:%d: unbalanced braces", file, lineAt(s, i))
		}
		var err error
		if strings.HasPrefix(prelude, "@") {
			err = p.atBlock(file, imp, s, prelude, stop, close, ctx)
		} else {
			err = p.ruleBlock(file, s, prelude, stop, close, ctx)
		}
		if err != nil {
			return err
		}
		i = close + 1
	}
	return nil
}

// statement handles an at-rule statement (`@import …;`). A declaration
// outside a block can't happen in valid CSS; anything else is ignored.
func (p *cascadeParser) statement(file string, imp importer, prelude string, line int) error {
	if !strings.HasPrefix(prelude, "@import") {
		return nil
	}
	if p.theme {
		return fmt.Errorf("%s:%d: a theme sheet imports nothing (%q)", file, line, prelude)
	}
	m := importPattern.FindStringSubmatch(prelude)
	if m == nil {
		return fmt.Errorf("%s:%d: unsupported import %q (only `@import './x.css';`)", file, line, prelude)
	}
	if imp == nil {
		return fmt.Errorf("%s:%d: %q needs LoadCascade", file, line, prelude)
	}
	name, content, next, err := imp(m[1])
	if err != nil {
		return err
	}
	return p.parseFile(name, content, next)
}

func (p *cascadeParser) atBlock(file string, imp importer, s, prelude string, open, close int, ctx atContext) error {
	lower := strings.ToLower(prelude)
	inner := ctx
	if p.theme {
		// A forcing `appearance` picks the theme's mode whatever the OS scheme
		// says, so a mode block keys on `[data-theme='dark']`, never the
		// scheme's media query.
		return fmt.Errorf("%s:%d: a theme sheet allows no at-rule (%q); key a dark block on `:root[data-theme='dark']`", file, lineAt(s, open), prelude)
	}
	switch {
	case strings.HasPrefix(lower, "@keyframes"), strings.HasPrefix(lower, "@font-face"):
		return nil
	case strings.HasPrefix(lower, "@layer"):
	case lower == "@media (prefers-color-scheme: dark)":
		inner.dark = true
	case lower == "@media (forced-colors: active)":
		// Forced colors aren't themeable, and the theme layer steps aside
		// under them, so the house model leaves them out.
		inner.skip = "forced colors"
	case lower == "@supports (forced-color-adjust: none)":
		// Only ever wraps the forced-colors media query.
	case strings.HasPrefix(lower, "@supports not (color: color-mix("):
		// Old-WebKit fallbacks; `scripts/check-css-fallbacks/` covers them.
		inner.skip = "old WebKit"
	default:
		if inner.unknown == "" {
			inner.unknown = prelude
		}
	}
	return p.parseBody(file, imp, s, open+1, close, inner)
}

func (p *cascadeParser) ruleBlock(file, s, prelude string, open, close int, ctx atContext) error {
	if p.theme {
		if err := checkThemeBlock(prelude, s[open+1:close]); err != nil {
			return fmt.Errorf("%s:%d: %w", file, lineAt(s, open), err)
		}
	}
	if ctx.skip != "" {
		return nil
	}
	decls := customProperties(s[open+1 : close])
	if len(decls) == 0 {
		return nil
	}
	line := lineAt(s, open)
	for _, sel := range splitSelectorList(prelude) {
		if !isRootCompound(sel) {
			continue // a component rule
		}
		parsed, ok := parseRootSelector(sel)
		if !ok || ctx.unknown != "" {
			if name := firstColorToken(decls); name != "" {
				where := "outside the root selector grammar"
				if ok {
					where = fmt.Sprintf("inside the unmodeled at-rule %q", ctx.unknown)
				}
				return fmt.Errorf("%s:%d: `%s` sets --%s %s; model it in cascade.go", file, line, sel, name, where)
			}
			continue
		}
		for _, d := range decls {
			p.out.decls = append(p.out.decls, cascadeDecl{
				name: d[0], value: d[1], sel: parsed, dark: ctx.dark,
				order: p.order, file: file, line: line, theme: p.theme,
			})
			p.order++
		}
	}
	return nil
}

// isRootCompound reports whether sel is one compound selector on the root
// element: it starts with `:root` or `html` and has no combinator.
func isRootCompound(sel string) bool {
	if !strings.HasPrefix(sel, ":root") && !strings.HasPrefix(sel, "html") {
		return false
	}
	depth := 0
	for i := 0; i < len(sel); i++ {
		switch c := sel[i]; c {
		case '(', '[':
			depth++
		case ')', ']':
			depth--
		case ' ', '>', '+', '~':
			if depth == 0 {
				return false
			}
		}
	}
	return true
}

// customProperties returns the `--name: value` pairs declared at the top
// of a token block body, in source order, names without the `--`.
func customProperties(body string) [][2]string {
	var out [][2]string
	for _, d := range splitDeclarations(body) {
		name, value, found := strings.Cut(strings.TrimSpace(d), ":")
		name = strings.TrimSpace(name)
		if found && strings.HasPrefix(name, "--") {
			out = append(out, [2]string{name[2:], strings.TrimSpace(value)})
		}
	}
	return out
}

func firstColorToken(decls [][2]string) string {
	for _, d := range decls {
		if strings.HasPrefix(d[0], "color-") {
			return d[0]
		}
	}
	return ""
}

// blankComments replaces every `/* … */` with spaces, newlines kept, so byte
// offsets and line numbers stay true to the file.
func blankComments(s string) string {
	b := []byte(s)
	for i := 0; i+1 < len(b); i++ {
		if b[i] != '/' || b[i+1] != '*' {
			continue
		}
		end := strings.Index(s[i+2:], "*/")
		stop := len(b)
		if end >= 0 {
			stop = i + 2 + end + 2
		}
		for j := i; j < stop; j++ {
			if b[j] != '\n' {
				b[j] = ' '
			}
		}
		i = stop - 1
	}
	return string(b)
}

func lineAt(s string, offset int) int {
	return 1 + strings.Count(s[:offset], "\n")
}

// winners returns every custom property's winning declaration in one look
// and mode: among the declarations whose selector matches, the highest
// specificity wins, then the latest in source order. A layered cascade sets
// `data-theme` to the mode when it has theme inputs for it.
func (c *Cascade) winners(l Look, mode Mode) map[string]cascadeDecl {
	return c.winnersUnder(c.paintedLook(l, mode), mode)
}

// paintedLook is l with `data-theme` set to painted when the cascade has
// theme inputs for it, else absent.
func (c *Cascade) paintedLook(l Look, painted Mode) Look {
	l.theme = ""
	if _, ok := c.inputs[painted]; ok {
		l.theme = painted
	}
	return l
}

// winnersUnder is winners with the OS scheme apart from the look's
// `data-theme`: the house's dark media query follows scheme, the theme
// sheet's mode blocks follow l.theme. They differ under a forcing theme
// (`appearance = "dark"` on a light OS).
func (c *Cascade) winnersUnder(l Look, scheme Mode) map[string]cascadeDecl {
	won := make(map[string]cascadeDecl)
	for _, d := range c.decls {
		if (d.dark && scheme != ModeDark) || !d.sel.matches(l) {
			continue
		}
		if w, ok := won[d.name]; ok && d.sel.spec.less(w.sel.spec) {
			continue
		}
		won[d.name] = d
	}
	return won
}

// values returns every custom property's winning value in one look and mode
// (winners), plus a layered cascade's theme inputs for that mode.
func (c *Cascade) values(l Look, mode Mode) map[string]string {
	return c.valuesUnder(l, mode, mode)
}

// valuesUnder is values with the OS scheme apart from the mode the theme
// paints (winnersUnder): the inputs and `data-theme` are painted's.
func (c *Cascade) valuesUnder(l Look, scheme, painted Mode) map[string]string {
	won := c.winnersUnder(c.paintedLook(l, painted), scheme)
	modeInputs := c.inputs[painted]
	out := make(map[string]string, len(won)+len(modeInputs))
	for name, d := range won {
		out[name] = d.value
	}
	// The theme module writes the inputs inline on the root, which outranks
	// every selector.
	for key, value := range modeInputs {
		out[themeInputPrefix+key] = value
	}
	return out
}

// Table returns the var table for one look, both modes resolved through the
// cascade. The table remembers the cascade, so its With… methods can switch
// looks.
func (c *Cascade) Table(l Look) *VarTable {
	t := &VarTable{
		Light:   c.values(l, ModeLight),
		Dark:    c.values(l, ModeDark),
		cascade: c,
		look:    l,
		perMode: true,
	}
	if !c.runtimeAccent {
		return t
	}
	// Under a theme the accent module writes the accent tokens on the root
	// from the theme's own accent (its first source, themeAccentKey), else
	// from the App color, Cmdr gold by default. app.css's static accent
	// tokens are the house's first paint, tuned for the house canvas, so a
	// themed mode never shows them.
	for mode, inputs := range c.inputs {
		accent, ok := inputs[themeAccentKey]
		if !ok {
			accent = defaultAccent.hex(mode)
		}
		setRuntimeAccent(t, mode, accent)
	}
	return t
}

// baseFiles returns, per token, the files whose base block (a bare `:root`
// or `html`, in either mode) declares it.
func (c *Cascade) baseFiles() map[string]map[string]bool {
	out := make(map[string]map[string]bool)
	for _, d := range c.decls {
		if len(d.sel.conds) != 0 {
			continue
		}
		if out[d.name] == nil {
			out[d.name] = make(map[string]bool)
		}
		out[d.name][d.file] = true
	}
	return out
}
