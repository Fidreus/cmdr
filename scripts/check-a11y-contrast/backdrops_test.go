package main

import (
	"os"
	"path/filepath"
	"regexp"
	"testing"
)

// Each entry's file still paints its surface, or the entry composites a
// translucent fill over a surface the file no longer has.
func TestTranslucentBackdropsNameTheirFilesSurface(t *testing.T) {
	for suffix, token := range translucentBackdrops {
		b, err := os.ReadFile(filepath.Join(repoRoot(t), "apps", "desktop", "src", suffix))
		if err != nil {
			t.Errorf("%s: %v", suffix, err)
			continue
		}
		decl := regexp.MustCompile(`background(-color)?:\s*var\(--` + regexp.QuoteMeta(token) + `\)`)
		if !decl.Match(b) {
			t.Errorf("%s no longer paints var(--%s) as a background", suffix, token)
		}
	}
}

// A translucent row fill in a listed file sits on the file's surface: a light
// surface over a dark canvas keeps dark text readable.
func TestATranslucentFillSitsOnItsFilesSurface(t *testing.T) {
	vars := NewVarTable()
	for _, bucket := range []map[string]string{vars.Light, vars.Dark} {
		bucket["color-bg-primary"] = "#202020"
		bucket["color-menu-surface-bg"] = "#fcfcfcd9"
		bucket["color-row-bg"] = "#00000009"
		bucket["color-row-fg"] = "#000000e4"
	}
	a := NewAnalyzer(vars)
	css := "<style>\n.row { color: var(--color-row-fg); background: var(--color-row-bg); }\n</style>\n"
	listed := a.AnalyzeFile(ParseSvelteFile("/repo/apps/desktop/src/lib/ui/command-menu/MenuSurface.svelte", css))
	other := a.AnalyzeFile(ParseSvelteFile("/repo/apps/desktop/src/lib/ui/Other.svelte", css))
	if len(listed) == 0 || len(other) == 0 {
		t.Fatalf("want a pair from each file, got %d and %d", len(listed), len(other))
	}
	if !listed[0].IsPassing {
		t.Errorf("the menu row on its light surface: %.2f, want a pass", listed[0].Ratio)
	}
	if other[0].IsPassing {
		t.Errorf("an unlisted file's row on the dark canvas: %.2f, want a fail", other[0].Ratio)
	}
}
