package checks

import (
	"strings"
	"testing"
)

func TestKeyCancelable_FlagsAnInitWithoutCancelable(t *testing.T) {
	got := keyCancelableViolations("a.spec.ts", "page.evaluate(`el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`)\n")
	if len(got) != 1 || got[0].line != 1 {
		t.Fatalf("want one site on line 1, got %+v", got)
	}
}

func TestKeyCancelable_PassesACancelableInitAcrossLines(t *testing.T) {
	content := "page.evaluate(`document.dispatchEvent(new KeyboardEvent('keydown', {\n  key: 'a',\n  bubbles: true,\n  cancelable: true,\n}))`)\n"
	if got := keyCancelableViolations("a.spec.ts", content); len(got) != 0 {
		t.Fatalf("want none, got %+v", got)
	}
}

func TestKeyCancelable_PassesTheSharedHelper(t *testing.T) {
	content := "page.evaluate(`document.dispatchEvent(new KeyboardEvent('keydown', ${keyEventInit({ key: 'Escape' })}))`)\n"
	if got := keyCancelableViolations("a.spec.ts", content); len(got) != 0 {
		t.Fatalf("want none, got %+v", got)
	}
}

func TestKeyCancelable_FollowsANamedInitToItsAssignment(t *testing.T) {
	ok := "const init = JSON.stringify({ key, bubbles: true, cancelable: true })\npage.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', ${init}))`)\n"
	if got := keyCancelableViolations("a.spec.ts", ok); len(got) != 0 {
		t.Fatalf("want none, got %+v", got)
	}
	bad := "var o = { key: 'a', bubbles: true };\nel.dispatchEvent(new KeyboardEvent('keydown', o));\n"
	if got := keyCancelableViolations("a.spec.ts", bad); len(got) != 1 || got[0].line != 2 {
		t.Fatalf("want one site on line 2, got %+v", got)
	}
}

func TestKeyCancelable_SkipsComments(t *testing.T) {
	content := " * `document.activeElement.dispatchEvent(new KeyboardEvent(...))` inside the webview\n"
	if got := keyCancelableViolations("a.spec.ts", content); len(got) != 0 {
		t.Fatalf("want none, got %+v", got)
	}
}

func TestKeyCancelable_ErrorNamesTheSite(t *testing.T) {
	got := keyCancelableViolations("apps/desktop/test/e2e-playwright/x.spec.ts", "\nnew KeyboardEvent('keyup', { key: 'Shift' })\n")
	if len(got) != 1 || !strings.Contains(got[0].text, "keyup") {
		t.Fatalf("want the keyup site, got %+v", got)
	}
}
