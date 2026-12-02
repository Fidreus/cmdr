package checks

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func typographyDecls(fs []typographyFinding) []string {
	out := make([]string, len(fs))
	for i, f := range fs {
		out[i] = f.Decl
	}
	return out
}

func TestTypographyFlagsSizeWeightAndTextColour(t *testing.T) {
	svelte := `<div></div>
<style>
    .label {
        font-size: var(--font-size-sm);
        font-weight: 500;
        color: var(--color-text-secondary);
        padding: 4px;
    }
</style>`
	fs, orphans := scanTypographyFile("x/Foo.svelte", svelte)
	if len(orphans) != 0 {
		t.Fatalf("unexpected orphans: %#v", orphans)
	}
	if len(fs) != 3 {
		t.Fatalf("want 3 findings, got %v", typographyDecls(fs))
	}
	got := strings.Join(typographyDecls(fs), " | ")
	want := "font-size: var(--font-size-sm) | font-weight: 500 | color: var(--color-text-secondary)"
	if got != want {
		t.Fatalf("got %q, want %q", got, want)
	}
	if fs[0].Line != 4 || fs[2].Line != 6 {
		t.Errorf("lines: got %d and %d, want 4 and 6", fs[0].Line, fs[2].Line)
	}
	if fs[0].Suggestion != ".type-section-label" || fs[0].Assumptions != "" {
		t.Errorf("suggestion: got %q (%q), want .type-section-label", fs[0].Suggestion, fs[0].Assumptions)
	}
}

func TestTypographyAllowsColourOnlyRulesAndExemptValues(t *testing.T) {
	svelte := `<style>
    .quiet { color: var(--color-text-tertiary); }
    .reset { font-size: inherit; font-weight: inherit; color: var(--color-text-primary); }
    .zero { font-size: 0; }
    .font { font: inherit; }
</style>`
	fs, _ := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 0 {
		t.Fatalf("want no findings, got %v", typographyDecls(fs))
	}
}

func TestTypographyMarksRestatedDefaults(t *testing.T) {
	svelte := `<style>
    .body { font-size: var(--font-size-md); color: var(--color-text-primary); }
    .small { font-size: 12px; color: var(--color-text-tertiary); }
</style>`
	fs, _ := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 4 {
		t.Fatalf("want 4 findings, got %v", typographyDecls(fs))
	}
	if !fs[0].Restates || !fs[1].Restates || fs[2].Restates || fs[3].Restates {
		t.Errorf("restates flags wrong: %+v", fs)
	}
	if fs[2].Suggestion != ".type-hint" || fs[2].Assumptions != "if it inherits regular weight" {
		t.Errorf("12px tertiary: got %q (%q), want .type-hint with an inherited weight", fs[2].Suggestion, fs[2].Assumptions)
	}
}

func TestTypographyNoSuggestionWithoutAMatch(t *testing.T) {
	svelte := `<style>
    .pane { font-size: var(--font-size-pane); }
    .twice { font-size: var(--font-size-sm); }
    @media (max-width: 400px) { .twice { font-size: var(--font-size-xs); } }
</style>`
	fs, _ := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 2+1 {
		t.Fatalf("want 3 findings (the @media rule is scanned too), got %v", typographyDecls(fs))
	}
	if fs[0].Suggestion != "" {
		t.Errorf("13px pane size has no named style, got %q", fs[0].Suggestion)
	}
}

func TestTypographyOptOut(t *testing.T) {
	svelte := `<style>
    .a {
        /* allowed-typography: matches the native menu's 13px */
        font-size: 13px;
        font-weight: 600; /* allowed-typography: native menu weight */
    }
    .b {
        /* allowed-typography: */
        font-size: 11px;
    }
    .c {
        /* allowed-typography: excuses nothing */
        padding: 0;
    }
</style>
<script>
    // Opt out with /* allowed-typography: reason */ in the style block.
</script>`
	fs, orphans := scanTypographyFile("x/Foo.svelte", svelte)
	if got := typographyDecls(fs); len(got) != 1 || got[0] != "font-size: 11px" {
		t.Fatalf("want only the empty-reason declaration flagged, got %v", got)
	}
	if len(orphans) != 2 || orphans[0].line != 8 || orphans[1].line != 12 {
		t.Fatalf("want orphans at lines 8 (empty reason) and 12 (excuses nothing), got %#v", orphans)
	}
}

// A rule that sets no size is emphasis or a colour tweak (a `strong`, the active tab), not a
// text style, so neither its weight nor its colour is flagged.
func TestTypographyAllowsEmphasisWithoutASize(t *testing.T) {
	svelte := `<style>
    strong { font-weight: var(--font-weight-semibold); }
    .tab.active { font-weight: var(--font-weight-medium); color: var(--color-text-primary); }
</style>`
	fs, _ := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 0 {
		t.Fatalf("want no findings for size-less emphasis, got %v", typographyDecls(fs))
	}
}

// `.type-small` keeps its parent's colour, so a 12px rule with no colour suggests it outright,
// while `.type-small-note` is the 10px secondary note.
func TestTypographySuggestsTheSmallStyles(t *testing.T) {
	svelte := `<style>
    .body { font-size: var(--font-size-sm); }
    .note { font-size: var(--font-size-xs); color: var(--color-text-secondary); }
</style>`
	fs, _ := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 3 {
		t.Fatalf("want 3 findings, got %v", typographyDecls(fs))
	}
	if fs[0].Suggestion != ".type-small" || fs[0].Assumptions != "if it inherits regular weight" {
		t.Errorf("12px, no colour: got %q (%q), want .type-small with only the weight assumed", fs[0].Suggestion, fs[0].Assumptions)
	}
	if fs[1].Suggestion != ".type-small-note" {
		t.Errorf("10px secondary: got %q, want .type-small-note", fs[1].Suggestion)
	}
}

// A reason may name a class family with a `*` (".type-*"): the parser must not stop at it.
// Regression anchor: the first parser read `[^*]*`, so such a comment silently excused nothing.
func TestTypographyOptOutReasonMayContainAStar(t *testing.T) {
	svelte := `<style>
    .a {
        /* allowed-typography: no .type-* style pairs xs with the accent colour */
        font-size: var(--font-size-xs);
    }
</style>`
	fs, orphans := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 0 || len(orphans) != 0 {
		t.Fatalf("want the starred reason to excuse the declaration, got findings %v and orphans %#v", typographyDecls(fs), orphans)
	}
}

func TestTypographyScansGlobalAndNestedRules(t *testing.T) {
	svelte := `<style>
    :global(.ni-input) { font-size: var(--font-size-sm); }
    .card {
        & .title { font-size: var(--font-size-xs); }
    }
</style>`
	fs, _ := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 2 {
		t.Fatalf("want 2 findings, got %v", typographyDecls(fs))
	}
	if fs[1].Selector != ".card .title" || fs[1].Line != 4 {
		t.Errorf("nested rule: got %q at line %d", fs[1].Selector, fs[1].Line)
	}
}

func TestTypographyIgnoresCommentsAndStrings(t *testing.T) {
	svelte := `<style>
    /* .old { font-size: 12px; } */
    .x::before { content: '{ font-size: 1px; }'; }
</style>`
	fs, _ := scanTypographyFile("x/Foo.svelte", svelte)
	if len(fs) != 0 {
		t.Fatalf("want no findings, got %v", typographyDecls(fs))
	}
}

func TestTypographyNamedStylesMatchUtilitiesCSS(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join(repoRootForTest(t), "apps", "desktop", "src", "app-utilities.css"))
	if err != nil {
		t.Fatalf("reading app-utilities.css: %v", err)
	}
	css := string(raw)
	for triple, class := range typographyNamedStyles {
		idx := strings.Index(css, class+" {")
		if idx < 0 {
			t.Errorf("%s is missing from app-utilities.css", class)
			continue
		}
		body := css[idx : idx+strings.Index(css[idx:], "}")]
		for _, want := range []string{
			"var(--font-size-" + triple.size + ")",
			"var(--font-weight-" + triple.weight + ")",
		} {
			if !strings.Contains(body, want) {
				t.Errorf("%s: app-utilities.css doesn't set %s", class, want)
			}
		}
		// The `inherit` style keeps its parent's colour, so it must set none.
		if triple.color == "inherit" {
			if strings.Contains(body, "color:") {
				t.Errorf("%s keeps its parent's colour, but app-utilities.css sets one", class)
			}
		} else if want := "var(--color-text-" + triple.color + ")"; !strings.Contains(body, want) {
			t.Errorf("%s: app-utilities.css doesn't set %s", class, want)
		}
	}
}
