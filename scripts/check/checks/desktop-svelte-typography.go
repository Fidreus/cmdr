package checks

import (
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

// typographyEnforce flips the `typography` check from warn to fail. It warns
// until the #1665 sweep has replaced the hand-rolled text styles; flip it to
// `true` then, and the same findings fail the run.
const typographyEnforce = false

// AllowTypographyComment is the per-declaration opt-out:
// `/* allowed-typography: <reason> */` trailing the declaration or on the line
// above it, with a non-empty reason.
const AllowTypographyComment = "/* allowed-typography:"

var typographyDirectiveRE = regexp.MustCompile(`/\*\s*allowed-typography:\s*((?:[^*]|\*[^/])*?)\s*\*/`)

// typographyNamedStyles mirrors the `.type-*` classes in
// `apps/desktop/src/app-utilities.css`: (size, weight, colour) → class. The colour
// `inherit` marks the one style that sets none and keeps its parent's (`.type-small`).
var typographyNamedStyles = map[typographyTriple]string{
	{"sm", "regular", "inherit"}:   ".type-small",
	{"xs", "regular", "secondary"}: ".type-small-note",
	{"md", "regular", "secondary"}: ".type-description",
	{"md", "medium", "primary"}:    ".type-field-label",
	{"md", "semibold", "primary"}:  ".type-panel-title",
	{"lg", "semibold", "primary"}:  ".type-title",
	{"sm", "regular", "secondary"}: ".type-caption",
	{"sm", "regular", "tertiary"}:  ".type-hint",
	{"sm", "semibold", "primary"}:  ".type-small-heading",
	{"sm", "medium", "secondary"}:  ".type-section-label",
	{"xs", "regular", "tertiary"}:  ".type-fine-print",
	{"xs", "semibold", "tertiary"}: ".type-group-heading",
}

type typographyTriple struct{ size, weight, color string }

// typographyFinding is one flagged declaration.
type typographyFinding struct {
	File        string
	Line        int
	Selector    string
	Decl        string // "prop: value"
	Restates    bool   // the value restates the text-surface default
	Suggestion  string // a `.type-*` class matching the rule, or ""
	Assumptions string // which parts of the match were inherited, or ""
}

// RunTypography scans `<style>` blocks in `apps/desktop/src/**/*.svelte` for
// hand-rolled text styles: every `font-size`, `font-weight`, and `font`
// shorthand, plus a `color: var(--color-text-*)` in a rule that also sets a
// size or weight. Components use a `.type-*` class (`app-utilities.css`) or
// inherit the surface's body text instead. Global `app*.css` files are where
// the styles live, so they're never scanned.
//
// Exempt: `inherit` and `0` values, and every rule that sets no size: a weight
// or colour on its own is emphasis (a `strong`, the active tab) or a colour
// tweak, not a text style. `:global(...)`
// rules are scanned like any other: they style markup the component owns
// (Ark parts), so the same choice applies.
func RunTypography(ctx *CheckContext) (CheckResult, error) {
	findings, orphans, scanned, err := scanTypographyTree(ctx.RootDir)
	if err != nil {
		return CheckResult{}, fmt.Errorf("scanning svelte styles for hand-rolled text styles: %w", err)
	}
	if len(findings) == 0 && len(orphans) == 0 {
		return Success(fmt.Sprintf("%d %s scanned, no hand-rolled text styles",
			scanned, Pluralize(scanned, "component", "components"))), nil
	}

	details := formatTypographyFindings(findings)
	if len(orphans) > 0 {
		if details != "" {
			details += "\n\n"
		}
		details += formatOrphanDirectives(AllowTypographyComment, orphans)
	}
	summary := typographySummary(findings, orphans)
	if typographyEnforce {
		return CheckResult{}, fmt.Errorf("%s\n%s", summary, indentOutput(details))
	}
	return CheckResult{
		Code:    ResultWarning,
		Message: summary,
		Details: details,
		Total:   scanned,
		Issues:  len(findings) + len(orphans),
		Changes: -1,
	}, nil
}

func typographySummary(findings []typographyFinding, orphans []orphanDirective) string {
	files := map[string]bool{}
	restates, suggested := 0, 0
	for _, f := range findings {
		files[f.File] = true
		if f.Restates {
			restates++
		}
		if f.Suggestion != "" {
			suggested++
		}
	}
	msg := fmt.Sprintf(
		"%s hand-rolled text-style %s in %s %s (%s restate the surface default, %s match a `.type-*` class); "+
			"use a `.type-*` class or inherit body text, or opt out with `/* allowed-typography: <reason> */`",
		FormatThousands(len(findings)), Pluralize(len(findings), "declaration", "declarations"),
		FormatThousands(len(files)), Pluralize(len(files), "file", "files"),
		FormatThousands(restates), FormatThousands(suggested),
	)
	if len(orphans) > 0 {
		msg += fmt.Sprintf("; %d unused opt-out %s", len(orphans), Pluralize(len(orphans), "comment", "comments"))
	}
	return msg
}

func scanTypographyTree(rootDir string) ([]typographyFinding, []orphanDirective, int, error) {
	srcDir := filepath.Join(rootDir, "apps", "desktop", "src")
	var findings []typographyFinding
	var orphans []orphanDirective
	scanned := 0
	err := corpus.WalkDir(srcDir, func(path string, d os.DirEntry, walkErr error) error {
		if walkErr != nil {
			if os.IsNotExist(walkErr) {
				return nil
			}
			return walkErr
		}
		if d.IsDir() || filepath.Ext(path) != ".svelte" {
			return nil
		}
		content, readErr := corpus.ReadFile(path)
		if readErr != nil {
			return readErr
		}
		scanned++
		f, o := scanTypographyFile(relToRoot(rootDir, path), content)
		findings = append(findings, f...)
		orphans = append(orphans, o...)
		return nil
	})
	return findings, orphans, scanned, err
}

// scanTypographyFile returns the flagged declarations and unused opt-outs of
// one `.svelte` file.
func scanTypographyFile(relPath, content string) ([]typographyFinding, []orphanDirective) {
	lines := strings.Split(content, "\n")
	tracker := newStyleDirectiveTracker(AllowTypographyComment, content, lines)
	var out []typographyFinding
	for _, rule := range parseSvelteStyleRules(content) {
		var sizeDecls, weightDecls, colorDecls []styleDecl
		for _, d := range rule.Decls {
			switch {
			case d.Prop == "font-size" || d.Prop == "font-weight":
				if typographyExemptValue(d.Value) {
					continue
				}
				if d.Prop == "font-size" {
					sizeDecls = append(sizeDecls, d)
				} else {
					weightDecls = append(weightDecls, d)
				}
			case d.Prop == "font":
				if !cssGlobalKeyword(d.Value) {
					sizeDecls = append(sizeDecls, d)
				}
			case d.Prop == "color" && strings.Contains(d.Value, "--color-text-"):
				colorDecls = append(colorDecls, d)
			}
		}
		if len(sizeDecls) == 0 {
			continue // size-less emphasis or a colour tweak isn't a text style
		}
		suggestion, assumptions := typographySuggest(sizeDecls, weightDecls, colorDecls)
		flagged := append(append(append([]styleDecl{}, sizeDecls...), weightDecls...), colorDecls...)
		sort.SliceStable(flagged, func(i, j int) bool { return flagged[i].Line < flagged[j].Line })
		for _, d := range flagged {
			if tracker.excuses(typographyDirectiveRE, d.Line) {
				continue
			}
			out = append(out, typographyFinding{
				File:        relPath,
				Line:        d.Line,
				Selector:    rule.Selector,
				Decl:        d.Prop + ": " + d.Value,
				Restates:    typographyRestatesDefault(d),
				Suggestion:  suggestion,
				Assumptions: assumptions,
			})
		}
	}
	return out, tracker.orphans(relPath)
}

func typographyExemptValue(v string) bool {
	return v == "inherit" || v == "0"
}

func cssGlobalKeyword(v string) bool {
	switch v {
	case "inherit", "initial", "unset", "revert", "revert-layer":
		return true
	}
	return false
}

// typographyRestatesDefault reports a value that equals what every text
// surface already sets (14px regular primary; `app.css`).
func typographyRestatesDefault(d styleDecl) bool {
	switch d.Prop {
	case "font-size":
		return typographySizeTier(d.Value) == "md"
	case "font-weight":
		return typographyWeightName(d.Value) == "regular"
	case "color":
		return typographyColorName(d.Value) == "primary"
	}
	return false
}

func typographySizeTier(v string) string {
	switch strings.ReplaceAll(v, " ", "") {
	case "var(--font-size-xs)", "10px", "0.625rem":
		return "xs"
	case "var(--font-size-sm)", "12px", "0.75rem":
		return "sm"
	case "var(--font-size-md)", "14px", "0.875rem":
		return "md"
	case "var(--font-size-lg)", "16px", "1rem":
		return "lg"
	}
	return ""
}

func typographyWeightName(v string) string {
	switch v {
	case "var(--font-weight-regular)", "400", "normal":
		return "regular"
	case "var(--font-weight-medium)", "500":
		return "medium"
	case "var(--font-weight-semibold)", "600":
		return "semibold"
	}
	return ""
}

func typographyColorName(v string) string {
	switch v {
	case "var(--color-text-primary)":
		return "primary"
	case "var(--color-text-secondary)":
		return "secondary"
	case "var(--color-text-tertiary)":
		return "tertiary"
	}
	return ""
}

// typographySuggest names the `.type-*` class whose (size, weight, colour)
// matches the rule. The size must be explicit; a missing weight is taken as
// inherited regular. A missing colour first matches the style that keeps its
// parent's colour (`.type-small`), else is taken as inherited primary (the
// surface default); the second return says which were assumed. A rule that sets
// one property twice (a media query override, say) gets no suggestion.
func typographySuggest(sizes, weights, colors []styleDecl) (string, string) {
	if len(sizes) != 1 || len(weights) > 1 || len(colors) > 1 || sizes[0].Prop != "font-size" {
		return "", ""
	}
	t := typographyTriple{size: typographySizeTier(sizes[0].Value), weight: "regular", color: "primary"}
	var assumed []string
	if len(weights) == 1 {
		t.weight = typographyWeightName(weights[0].Value)
	} else {
		assumed = append(assumed, "regular weight")
	}
	if len(colors) == 1 {
		t.color = typographyColorName(colors[0].Value)
	} else if keeps := (typographyTriple{t.size, t.weight, "inherit"}); typographyNamedStyles[keeps] != "" {
		t = keeps
	} else {
		assumed = append(assumed, "primary colour")
	}
	class, ok := typographyNamedStyles[t]
	if !ok {
		return "", ""
	}
	if len(assumed) == 0 {
		return class, ""
	}
	return class, "if it inherits " + strings.Join(assumed, " and ")
}

func formatTypographyFindings(findings []typographyFinding) string {
	if len(findings) == 0 {
		return ""
	}
	sort.SliceStable(findings, func(i, j int) bool {
		if findings[i].File != findings[j].File {
			return findings[i].File < findings[j].File
		}
		return findings[i].Line < findings[j].Line
	})
	perFile := map[string]int{}
	for _, f := range findings {
		perFile[f.File]++
	}
	files := make([]string, 0, len(perFile))
	for f := range perFile {
		files = append(files, f)
	}
	sort.Slice(files, func(i, j int) bool {
		if perFile[files[i]] != perFile[files[j]] {
			return perFile[files[i]] > perFile[files[j]]
		}
		return files[i] < files[j]
	})

	var b strings.Builder
	b.WriteString("=== Hand-rolled text styles by file ===\n")
	for _, f := range files {
		fmt.Fprintf(&b, "  %4d  %s\n", perFile[f], f)
	}
	b.WriteString("\n=== Declarations ===\n")
	for _, f := range findings {
		fmt.Fprintf(&b, "  %s:%d  %s { %s }", f.File, f.Line, f.Selector, f.Decl)
		if f.Restates {
			b.WriteString("  [restates the surface default: delete it, or opt out if it resets inside smaller text or sits outside a text surface]")
		}
		if f.Suggestion != "" {
			fmt.Fprintf(&b, "  → %s", f.Suggestion)
			if f.Assumptions != "" {
				fmt.Fprintf(&b, " (%s)", f.Assumptions)
			}
		}
		b.WriteByte('\n')
	}
	b.WriteString("\nPut a `.type-*` class (apps/desktop/src/app-utilities.css) on the text, or let it inherit the\n")
	b.WriteString("surface's 14px regular primary body text. Where a component must own the style, add\n")
	b.WriteString("`/* allowed-typography: <reason> */` on the declaration or the line above it.")
	return b.String()
}
