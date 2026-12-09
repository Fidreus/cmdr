package main

import (
	"fmt"
	"os"
)

// LoadVarTable builds the house look table from app.css and the token files
// it imports (`app-menu.css`, `app-controls.css`, and the rest), each at its
// real place in the cascade (LoadCascade).
func LoadVarTable(appCSSPath string) (*VarTable, error) {
	c, err := LoadCascade(appCSSPath)
	if err != nil {
		return nil, err
	}
	return c.Table(HouseLook), nil
}

// mustLoadVarTable is LoadVarTable for main, exiting on a problem: a broken
// import or an unmodeled token block is a broken check, not a contrast finding.
func mustLoadVarTable(appCSSPath string) *VarTable {
	vars, err := LoadVarTable(appCSSPath)
	if err != nil {
		fmt.Fprintf(os.Stderr, "%sError reading app.css: %v%s\n", colorRed, err, colorReset)
		os.Exit(1)
	}
	return vars
}
