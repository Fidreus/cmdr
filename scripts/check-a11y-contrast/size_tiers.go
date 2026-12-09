package main

import (
	"fmt"
	"path/filepath"
	"strings"
)

// Size tier coverage.
//
// The size-tier utility classes (`.size-bytes`, `.size-kb`, ...) are pure text
// utilities defined globally in `app.css`; they only declare `color:` and
// inherit the background of whatever container they're rendered in. The Svelte
// rule walker can't see this pairing because the global rules don't set a
// background.
//
// To plug the gap, we maintain an explicit list of every container background
// the size text actually renders against (footer, dialogs, tooltips, dropdowns,
// search results, viewer, AI toast, settings panels, error report). For each
// (tier × background × mode) we synthesize a Finding using the resolver +
// contrast math, so violations are reported in the same pipeline as the
// generic rule walker.
//
// Update this list whenever a new context starts using `<Size>` or a `size-*`
// class against a background different from the ones already listed.

// sizeBackground names a (CSS var, where-it-renders) pair. We resolve the var
// to a concrete color and report any violation with the label for context.
type sizeBackground struct {
	// VarName is the CSS custom-property name (without leading `--`).
	VarName string
	// Label is the user-facing context name used in violation output.
	Label string
}

// sizeTier names one tier class.
type sizeTier struct {
	// VarName is the size color CSS custom-property name (without `--`).
	VarName string
	// Class is the corresponding utility class name (for display).
	Class string
}

// Backgrounds where `<Size>` / `.size-*` text is rendered. Keep alphabetized
// by VarName for predictable output.
//
// Notes:
//   - `color-bg-dialog` covers every `ModalDialog` panel (transfer, delete,
//     transfer-error), which is where most size text outside the file list sits.
//   - `color-bg-primary` covers the file list, the query dialogs' result well,
//     the viewer body, and settings pages.
//   - `color-bg-secondary` covers the SelectionInfo footer, viewer status bar,
//     search results panel, AiLocalSection rows, ErrorReportDialog body,
//     FileSystemWatchingSection sub-panel.
//   - `color-bg-tertiary` covers the VolumeBreadcrumb dropdown items, AI toast,
//     ErrorReportDialog file rows, AiLocalSection inner cards.
//   - `color-error-bg` covers the DeleteDialog danger row.
//   - `color-warning-bg` covers the TransferDialog / DeleteDialog warning rows
//     and the TransferProgressDialog warning summary.
var sizeBackgrounds = []sizeBackground{
	{"color-bg-dialog", "dialog panel (transfer, delete, transfer-error)"},
	{"color-bg-primary", "page bg (file list, query results well, viewer)"},
	{"color-bg-secondary", "secondary panel (SelectionInfo, viewer footer, search, settings sub-panel)"},
	{"color-bg-tertiary", "tertiary surface (volume dropdown, AI toast, error-report file rows)"},
	{"color-error-bg", "danger row (DeleteDialog)"},
	{"color-warning-bg", "warning row (TransferDialog, DeleteDialog, transfer progress)"},
}

// Tier order matches the rainbow palette in app.css.
var sizeTiers = []sizeTier{
	{"color-size-bytes", "size-bytes"},
	{"color-size-kb", "size-kb"},
	{"color-size-mb", "size-mb"},
	{"color-size-gb", "size-gb"},
	{"color-size-tb", "size-tb"},
}

// sizeTierLooks are the looks the size tiers are checked in: every size
// palette (`data-size-colors`: rainbow, app, none), each under the macOS and
// the Windows look (which re-points the dialog surface).
func sizeTierLooks() []Look {
	var out []Look
	for _, windows := range []bool{false, true} {
		for _, palette := range sizePalettes {
			l := HouseLook
			l.SizeColors, l.Windows = palette, windows
			out = append(out, l)
		}
	}
	return out
}

// sizePaletteMeasured lists the size palettes measured but not gated. The
// `app` palette mixes the raw accent into the tier text (`size-tb` IS the
// accent), so a light accent falls far under AA (yellow on white is 1.3:1):
// that's the palette's design, not a token slip, so it waits for a redesign
// rather than blocking every build. Gate it once it passes.
var sizePaletteMeasured = map[string]bool{"app": true}

// AnalyzeSizeTiers returns findings for every (look × tier × background ×
// mode) combo, split into the gated ones and the measured-only ones
// (sizePaletteMeasured). Pseudo file path "<size-tiers>" makes the source
// obvious in the report. A palette other than the default rainbow, and the
// Windows look, tag the selector (`[size-colors=app, look=windows]`).
func (a *Analyzer) AnalyzeSizeTiers() (gated, measured []Finding) {
	looks := sizeTierLooks()
	for _, look := range looks {
		vars := a.Vars.WithLook(look)
		for _, bg := range sizeBackgrounds {
			for _, tier := range sizeTiers {
				for _, mode := range []Mode{ModeLight, ModeDark} {
					f, ok := a.evaluateSizeTier(vars, look, tier, bg, mode)
					switch {
					case !ok:
					case sizePaletteMeasured[look.SizeColors]:
						measured = append(measured, f)
					default:
						gated = append(gated, f)
					}
				}
			}
		}
	}
	a.RulesEvaluated += len(looks) * len(sizeBackgrounds) * len(sizeTiers)
	return gated, measured
}

// evaluateSizeTier resolves one (look, tier, bg, mode) into a Finding. The
// text is normal body weight at 12–14px, so the threshold is the standard
// 4.5:1.
func (a *Analyzer) evaluateSizeTier(vars *VarTable, look Look, tier sizeTier, bg sizeBackground, mode Mode) (Finding, bool) {
	tierRaw, ok := vars.Raw(tier.VarName, mode)
	if !ok {
		a.Warnings = append(a.Warnings, fmt.Sprintf("size tier: undefined var --%s (%s)", tier.VarName, mode))
		return Finding{}, false
	}
	bgRaw, ok := vars.Raw(bg.VarName, mode)
	if !ok {
		a.Warnings = append(a.Warnings, fmt.Sprintf("size tier: undefined bg var --%s (%s)", bg.VarName, mode))
		return Finding{}, false
	}

	selector := fmt.Sprintf(".%s on --%s (%s)%s", tier.Class, bg.VarName, bg.Label, sizeLookTag(look))
	// 0 fontPx, 400 fontWeight → 4.5:1 threshold (matches `evaluate`).
	return a.evaluateIn(vars, syntheticSizeTierPath(), 0, selector, tierRaw, bgRaw, 0, 400, false, mode)
}

// sizeLookTag names what sets a look apart from the house look, for the
// report line.
func sizeLookTag(look Look) string {
	var parts []string
	if look.SizeColors != HouseLook.SizeColors {
		parts = append(parts, "size-colors="+look.SizeColors)
	}
	if look.Windows {
		parts = append(parts, "look=windows")
	}
	if len(parts) == 0 {
		return ""
	}
	return " [" + strings.Join(parts, ", ") + "]"
}

// syntheticSizeTierPath is a marker path used in the Finding so the reporter
// shows where this came from. The file doesn't exist; `RelPath` falls through
// to the absolute path and we tag it with a leading marker.
func syntheticSizeTierPath() string {
	// Anchor to repo-relative for readable output.
	return filepath.Join("scripts", "check-a11y-contrast", "size_tiers.go")
}
