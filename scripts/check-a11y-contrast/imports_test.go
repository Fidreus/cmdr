package main

import (
	"os"
	"path/filepath"
	"testing"
)

// The token files `app.css` imports (`app-controls.css`, `app-menu.css`, and the rest) define
// house tokens the components read, so the cascade must see them, at the import's place in the
// source order; their look-keyed blocks (`:root[data-look='windows']`) apply only to that look.
func TestLoadCascadeFollowsImportsInSourceOrder(t *testing.T) {
	dir := t.TempDir()
	tokens := `:root { --color-x: #111111; --color-z: #aaaaaa; }
:root[data-look='windows'] { --color-x: #222222; }
@media (prefers-color-scheme: dark) {
  :root { --color-x: #333333; }
}
@media (prefers-color-scheme: dark) {
  :root[data-look='windows'] { --color-x: #444444; }
}`
	if err := os.WriteFile(filepath.Join(dir, "tokens.css"), []byte(tokens), 0o600); err != nil {
		t.Fatal(err)
	}
	app := "@import './tokens.css';\n:root { --color-y: var(--color-x); --color-z: #bbbbbb; }\n"
	appPath := filepath.Join(dir, "app.css")
	if err := os.WriteFile(appPath, []byte(app), 0o600); err != nil {
		t.Fatal(err)
	}

	vars, err := LoadVarTable(appPath)
	if err != nil {
		t.Fatal(err)
	}
	windows := vars.WithLook(Look{SizeColors: "rainbow", DateColors: "app", Windows: true})
	cases := []struct {
		table *VarTable
		name  string
		mode  Mode
		want  string
	}{
		{vars, "color-x", ModeLight, "#111111"},
		{vars, "color-x", ModeDark, "#333333"},
		{vars, "color-y", ModeLight, "var(--color-x)"},
		// app.css's own block comes after the import, so it wins the tie.
		{vars, "color-z", ModeLight, "#bbbbbb"},
		{windows, "color-x", ModeLight, "#222222"},
		{windows, "color-x", ModeDark, "#444444"},
	}
	for _, c := range cases {
		if got, _ := c.table.Raw(c.name, c.mode); got != c.want {
			t.Errorf("%s --%s (%s) = %q, want %q", c.table.Look().Key(c.mode), c.name, c.mode, got, c.want)
		}
	}
}

func TestLoadCascadeReportsAMissingImport(t *testing.T) {
	path := filepath.Join(t.TempDir(), "app.css")
	if err := os.WriteFile(path, []byte("@import './missing.css';\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := LoadCascade(path); err == nil {
		t.Error("want an error for a missing import")
	}
}
