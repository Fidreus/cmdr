package main

// The root-level switches the app turns on (the macOS display options
// `#lib/display-accessibility` mirrors onto `<html>` as classes, the size and
// date palettes, the Windows look, Mica) each re-point tokens through a
// variant block. These helpers switch a table to another look by resolving
// the cascade again (cascade.go), so specificity and source order decide, as
// in the browser.

// WithLook returns the table for another look. A hand-built table has no
// cascade to re-resolve, so it comes back unchanged.
func (v *VarTable) WithLook(l Look) *VarTable {
	if v.cascade == nil {
		return v
	}
	return v.cascade.Table(l)
}

// Look returns the look the table resolves.
func (v *VarTable) Look() Look {
	return v.look
}

// WithIncreaseContrast returns the table with the `increase-contrast` class on.
func (v *VarTable) WithIncreaseContrast() *VarTable {
	l := v.look
	l.IncreaseContrast = true
	return v.WithLook(l)
}

// WithDifferentiateWithoutColor returns the table with the
// `differentiate-without-color` class on.
func (v *VarTable) WithDifferentiateWithoutColor() *VarTable {
	l := v.look
	l.DifferentiateWithoutColor = true
	return v.WithLook(l)
}
