package main

import (
	"fmt"
	"os"
)

// mustLoadCascade is LoadCascade for main, exiting on a problem: a broken
// import or an unmodeled token block is a broken check, not a contrast
// finding. It reads app.css and the token files it imports
// (`app-menu.css`, `app-controls.css`, and the rest), each at its real place
// in the cascade.
func mustLoadCascade(appCSSPath string) *Cascade {
	c, err := LoadCascade(appCSSPath)
	if err != nil {
		fmt.Fprintf(os.Stderr, "%sError reading app.css: %v%s\n", colorRed, err, colorReset)
		os.Exit(1)
	}
	return c
}
