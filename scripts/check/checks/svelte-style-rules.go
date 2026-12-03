package checks

import (
	"regexp"
	"strings"
)

// The scoped-CSS rule model the per-declaration Svelte style scanners share
// (`typography`, `focus-ring`). It parses each `<style>` block of a `.svelte`
// file into flat rules with their declarations and 1-indexed file lines.
//
// What it understands, on purpose and no more:
//   - Comments are blanked before parsing (newlines kept, so lines stay put).
//   - Quoted strings are skipped when matching braces.
//   - Grouping at-rules (`@media`, `@supports`, `@container`, `@layer`,
//     `@scope`, `@starting-style`) are descended into with the enclosing
//     selector; every other at-rule (`@keyframes`, `@font-face`, ...) is
//     skipped, since its blocks aren't element rules.
//   - Nested rules (native CSS nesting) resolve `&` against the parent; a
//     nested selector without `&` is a descendant of the parent.

// styleDecl is one `prop: value` declaration.
type styleDecl struct {
	Prop  string // lowercased property name
	Value string // trimmed, `!important` dropped, whitespace collapsed
	Line  int    // 1-indexed file line of the property name
}

// styleRule is one selector block with its own declarations (not those of
// rules nested inside it, which are their own `styleRule`s).
type styleRule struct {
	Selector string // whitespace-collapsed, nesting resolved
	Line     int    // 1-indexed file line of the opening brace
	Decls    []styleDecl
}

// styleGroupingAtRules are the at-rules whose blocks hold ordinary rules.
var styleGroupingAtRules = map[string]bool{
	"media":          true,
	"supports":       true,
	"container":      true,
	"layer":          true,
	"scope":          true,
	"starting-style": true,
}

// parseSvelteStyleRules returns every rule in every `<style>` block of a
// `.svelte` file's content, in source order.
func parseSvelteStyleRules(content string) []styleRule {
	var rules []styleRule
	for _, block := range svelteStyleBlockRanges(content) {
		blanked := blankCSSComments(content[block[0]:block[1]])
		p := styleParser{text: blanked, base: block[0], lineAt: newLineIndex(content)}
		_, nested := p.parseBlock(0, len(blanked), "")
		rules = append(rules, nested...)
	}
	return rules
}

// svelteStyleBlockRanges returns the [start, end) byte range of each
// `<style ...>` element's body.
func svelteStyleBlockRanges(content string) [][2]int {
	var out [][2]int
	i := 0
	for {
		start := strings.Index(content[i:], "<style")
		if start < 0 {
			return out
		}
		start += i
		after := start + len("<style")
		if after >= len(content) || (content[after] != '>' && content[after] != ' ' && content[after] != '\n' && content[after] != '\t') {
			i = after
			continue
		}
		tagEnd := strings.IndexByte(content[after:], '>')
		if tagEnd < 0 {
			return out
		}
		bodyStart := after + tagEnd + 1
		end := strings.Index(content[bodyStart:], "</style>")
		if end < 0 {
			return out
		}
		out = append(out, [2]int{bodyStart, bodyStart + end})
		i = bodyStart + end + len("</style>")
	}
}

// blankCSSComments replaces every `/* ... */` with spaces, keeping newlines,
// so byte offsets and line numbers still match the source.
func blankCSSComments(s string) string {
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

// lineIndex maps a byte offset to its 1-indexed line.
type lineIndex []int

func newLineIndex(content string) lineIndex {
	starts := []int{0}
	for i := 0; i < len(content); i++ {
		if content[i] == '\n' {
			starts = append(starts, i+1)
		}
	}
	return starts
}

func (li lineIndex) line(offset int) int {
	lo, hi := 0, len(li)-1
	for lo < hi {
		mid := (lo + hi + 1) / 2
		if li[mid] <= offset {
			lo = mid
		} else {
			hi = mid - 1
		}
	}
	return lo + 1
}

type styleParser struct {
	text   string // one style block's body, comments blanked
	base   int    // offset of text[0] in the file
	lineAt lineIndex
}

// parseBlock parses text[from:to] as a block body: declarations directly in
// it, plus every rule inside it (flattened, nested ones included).
func (p styleParser) parseBlock(from, to int, parent string) ([]styleDecl, []styleRule) {
	var decls []styleDecl
	var rules []styleRule
	segStart := from
	parens := 0
	for i := from; i < to; i++ {
		switch c := p.text[i]; c {
		case '"', '\'':
			i = skipCSSString(p.text, i, to)
		case '(':
			parens++
		case ')':
			if parens > 0 {
				parens--
			}
		case ';':
			if parens == 0 {
				if d, ok := p.decl(segStart, i); ok {
					decls = append(decls, d)
				}
				segStart = i + 1
			}
		case '{':
			end := matchingCSSBrace(p.text, i, to)
			header := collapseCSSWhitespace(p.text[segStart:i])
			if strings.HasPrefix(header, "@") {
				name := strings.ToLower(strings.TrimPrefix(strings.Fields(header)[0], "@"))
				if styleGroupingAtRules[name] {
					innerDecls, innerRules := p.parseBlock(i+1, end, parent)
					// Declarations directly in a grouping at-rule nested in a
					// rule belong to that rule (CSS nesting).
					decls = append(decls, innerDecls...)
					rules = append(rules, innerRules...)
				}
			} else if header != "" {
				selector := resolveNestedSelector(parent, header)
				ownDecls, nested := p.parseBlock(i+1, end, selector)
				rules = append(rules, styleRule{Selector: selector, Line: p.lineAt.line(p.base + i), Decls: ownDecls})
				rules = append(rules, nested...)
			}
			i = end
			segStart = end + 1
			parens = 0
		case '}':
			// Stray brace (unbalanced source): reset the segment.
			segStart = i + 1
		}
	}
	if d, ok := p.decl(segStart, to); ok {
		decls = append(decls, d)
	}
	return decls, rules
}

func (p styleParser) decl(from, to int) (styleDecl, bool) {
	seg := p.text[from:to]
	trimmedLeft := strings.TrimLeft(seg, " \t\r\n")
	if trimmedLeft == "" {
		return styleDecl{}, false
	}
	colon := strings.IndexByte(trimmedLeft, ':')
	if colon <= 0 {
		return styleDecl{}, false
	}
	prop := strings.ToLower(strings.TrimSpace(trimmedLeft[:colon]))
	if strings.ContainsAny(prop, " \t\n{}") {
		return styleDecl{}, false
	}
	value := collapseCSSWhitespace(trimmedLeft[colon+1:])
	if idx := strings.LastIndex(strings.ToLower(value), "!important"); idx >= 0 {
		value = strings.TrimSpace(value[:idx])
	}
	propOffset := from + (len(seg) - len(trimmedLeft))
	return styleDecl{Prop: prop, Value: value, Line: p.lineAt.line(p.base + propOffset)}, true
}

func skipCSSString(s string, open, to int) int {
	quote := s[open]
	for i := open + 1; i < to; i++ {
		switch s[i] {
		case '\\':
			i++
		case quote, '\n':
			return i
		}
	}
	return to - 1
}

// matchingCSSBrace returns the index of the `}` closing s[open], or to-1 when
// the block runs to the end unclosed.
func matchingCSSBrace(s string, open, to int) int {
	depth := 0
	for i := open; i < to; i++ {
		switch s[i] {
		case '"', '\'':
			i = skipCSSString(s, i, to)
		case '{':
			depth++
		case '}':
			depth--
			if depth == 0 {
				return i
			}
		}
	}
	return to - 1
}

func collapseCSSWhitespace(s string) string {
	return strings.Join(strings.Fields(s), " ")
}

// splitSelectorList splits a selector list on top-level commas (not those
// inside `:is(...)`, `:not(...)`, or `:global(...)`).
func splitSelectorList(selector string) []string {
	var out []string
	depth := 0
	start := 0
	for i := 0; i < len(selector); i++ {
		switch selector[i] {
		case '(', '[':
			depth++
		case ')', ']':
			if depth > 0 {
				depth--
			}
		case ',':
			if depth == 0 {
				out = append(out, strings.TrimSpace(selector[start:i]))
				start = i + 1
			}
		}
	}
	return append(out, strings.TrimSpace(selector[start:]))
}

// resolveNestedSelector expands a nested selector against its parent: `&`
// becomes each parent selector, and a selector without `&` is a descendant.
func resolveNestedSelector(parent, nested string) string {
	if parent == "" {
		return nested
	}
	var out []string
	for _, p := range splitSelectorList(parent) {
		for _, n := range splitSelectorList(nested) {
			if strings.Contains(n, "&") {
				out = append(out, strings.ReplaceAll(n, "&", p))
			} else {
				out = append(out, p+" "+n)
			}
		}
	}
	return strings.Join(out, ", ")
}

// styleDirectiveTracker tracks one per-declaration opt-out comment
// (`/* allowed-x: <reason> */`) across a `.svelte` file's `<style>` blocks:
// only lines inside a style block are sites, so a script comment quoting the
// directive is never one.
type styleDirectiveTracker struct {
	*directiveTracker
	lines []string
}

func newStyleDirectiveTracker(directive, content string, lines []string) *styleDirectiveTracker {
	t := &styleDirectiveTracker{directiveTracker: newDirectiveTracker(directive, "/*"), lines: lines}
	li := newLineIndex(content)
	for _, block := range svelteStyleBlockRanges(content) {
		for line := li.line(block[0]); line <= li.line(block[1]) && line <= len(lines); line++ {
			t.observe(line, lines[line-1])
		}
	}
	return t
}

// excuses reports whether a directive with a non-empty reason trails the
// declaration on `line` or sits alone on the line above it, and marks that
// directive used. A directive with an empty reason excuses nothing, so it
// stays an orphan.
func (t *styleDirectiveTracker) excuses(re *regexp.Regexp, line int) bool {
	if line < 1 || line > len(t.lines) {
		return false
	}
	if t.sites[line] != "" && styleDirectiveHasReason(re, t.lines[line-1]) {
		t.markLineUsed(line)
		return true
	}
	above := line - 1
	if above >= 1 && t.sites[above] != "" && strings.HasPrefix(strings.TrimSpace(t.lines[above-1]), "/*") &&
		styleDirectiveHasReason(re, t.lines[above-1]) {
		t.markLineUsed(above)
		return true
	}
	return false
}

func styleDirectiveHasReason(re *regexp.Regexp, line string) bool {
	m := re.FindStringSubmatch(line)
	return m != nil && strings.TrimSpace(m[1]) != ""
}
