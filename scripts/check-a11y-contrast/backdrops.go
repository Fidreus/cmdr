package main

import (
	"path/filepath"
	"strings"
)

// translucentBackdrops names, per file (by path suffix), the surface its
// translucent backgrounds sit on when that isn't the window canvas
// (`--color-bg-primary`): a menu row's hover fill sits on the menu's own
// surface, which the Windows look paints with WinUI's light acrylic even on a
// custom theme's dark canvas. Each file must declare its surface as a
// background (TestTranslucentBackdropsNameTheirFilesSurface), so a moved or
// renamed one fails a test rather than silently compositing over the canvas.
var translucentBackdrops = map[string]string{
	"lib/ui/command-menu/MenuSurface.svelte": "color-menu-surface-bg",
}

// compositeOverBackdrop lays a translucent bg over its file's backdrop (itself
// composited over the canvas when translucent), or else over the canvas.
func compositeOverBackdrop(vars *VarTable, mode Mode, file string, bg RGBA) RGBA {
	canvas, ok := resolveVar(vars, mode, "color-bg-primary")
	if !ok {
		bg.A = 1
		return bg
	}
	if token, ok := backdropFor(file); ok {
		if surface, ok := resolveVar(vars, mode, token); ok {
			return CompositeOver(bg, CompositeOver(surface, canvas))
		}
	}
	return CompositeOver(bg, canvas)
}

// backdropFor returns the surface token translucentBackdrops names for file.
func backdropFor(file string) (string, bool) {
	slashed := filepath.ToSlash(file)
	for suffix, token := range translucentBackdrops {
		if strings.HasSuffix(slashed, "/"+suffix) || slashed == suffix {
			return token, true
		}
	}
	return "", false
}
