package checks

import (
	"testing"
)

func focusRingSummaryOf(fs []focusRingFinding) []string {
	out := make([]string, len(fs))
	for i, f := range fs {
		kind := "ring"
		if f.Kind == focusRingRemovedBare {
			kind = "bare"
		}
		out[i] = kind + " " + f.Selector + " " + f.Decl
	}
	return out
}

func TestFocusRingFlagsHandWrittenRings(t *testing.T) {
	svelte := `<style>
    .chip:focus-visible { outline: 2px solid var(--color-accent); outline-offset: 2px; }
    .tree:focus { outline-color: var(--color-focus-ring); }
    .drop-target { outline: 2px dashed var(--color-accent); }
</style>`
	fs, _ := scanFocusRingFile("x/Foo.svelte", svelte)
	got := focusRingSummaryOf(fs)
	if len(got) != 2 || got[0] != "ring .chip:focus-visible outline: 2px solid var(--color-accent)" ||
		got[1] != "ring .tree:focus outline-color: var(--color-focus-ring)" {
		t.Fatalf("got %v", got)
	}
}

func TestFocusRingFlagsBareOutlineNone(t *testing.T) {
	svelte := `<style>
    .list { outline: none; }
    .row:focus-visible { outline: 0; }
</style>`
	fs, _ := scanFocusRingFile("x/Foo.svelte", svelte)
	if got := focusRingSummaryOf(fs); len(got) != 2 || got[0] != "bare .list outline: none" || got[1] != "bare .row:focus-visible outline: 0" {
		t.Fatalf("got %v", got)
	}
}

func TestFocusRingAcceptsReplacementIndicators(t *testing.T) {
	svelte := `<style>
    .search-input { outline: none; border: 1px solid transparent; }
    .field { outline: none; }
    .field:focus { border-color: var(--color-accent); box-shadow: var(--shadow-focus); }
    .scroll { outline: none; }
    .scroll:focus-visible:not([data-quiet-focus]) { box-shadow: var(--shadow-focus); }
    .item:focus-visible { outline: none; box-shadow: inset 0 0 0 2px var(--color-accent); }
    .btn:focus:not(:focus-visible) { outline: none; }
</style>`
	fs, _ := scanFocusRingFile("x/Foo.svelte", svelte)
	if len(fs) != 0 {
		t.Fatalf("want no findings, got %v", focusRingSummaryOf(fs))
	}
}

func TestFocusRingBackgroundIsNoReplacement(t *testing.T) {
	svelte := `<style>
    .row:focus { outline: none; background: var(--color-accent-subtle); }
</style>`
	fs, _ := scanFocusRingFile("x/Foo.svelte", svelte)
	if len(fs) != 1 {
		t.Fatalf("want the background-only focus rule flagged, got %v", focusRingSummaryOf(fs))
	}
}

func TestFocusRingOptOut(t *testing.T) {
	svelte := `<style>
    .pane {
        /* allowed-focus-ring: the cursor row is the indicator */
        outline: none;
    }
    .orphan {
        /* allowed-focus-ring: nothing to excuse */
        padding: 0;
    }
</style>`
	fs, orphans := scanFocusRingFile("x/Foo.svelte", svelte)
	if len(fs) != 0 {
		t.Fatalf("want the opted-out declaration excused, got %v", focusRingSummaryOf(fs))
	}
	if len(orphans) != 1 || orphans[0].line != 7 {
		t.Fatalf("want one orphan at line 7, got %#v", orphans)
	}
}
