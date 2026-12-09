package main

import (
	"encoding/json"
	"fmt"
	"slices"
	"strings"
)

// The house snapshot: every themeable color token, resolved to RGBA in every
// look the app can show (AllLooks × both modes), with the accent at Cmdr gold
// (app.css's static value). It pins the house look before the theme layer
// moves anything: the theme layer's parity test resolves the house core
// through the theme stylesheet and compares against it.
//
// The committed golden is `testdata/house-snapshot.golden.json`;
// `TestHouseSnapshotMatchesGolden` regenerates it in memory and diffs, and
// `CMDR_BLESS_GOLDEN=1` rewrites it.

// themeableSheets are the stylesheets that own the house semantic tokens. A
// token whose base block lives elsewhere (the native-control and menu sheets,
// `app-controls*.css` and `app-menu.css`) isn't themeable; the Windows look
// re-pointing a house token from there doesn't change who owns it.
var themeableSheets = map[string]bool{
	"app.css":                 true,
	"app-window-material.css": true,
}

// notThemeable is the design spec's not-themeable list among the house
// tokens: Finder tag dots, the volume tint swatches (`tint-hover` is a hover
// overlay, so it stays), the reference accents, the image checkerboard, and
// the scrims.
func notThemeable(name string) bool {
	switch {
	case strings.HasPrefix(name, "color-tag-"),
		strings.HasPrefix(name, "color-tint-") && name != "color-tint-hover",
		strings.HasPrefix(name, "color-apple-"),
		strings.HasPrefix(name, "color-checkerboard-"),
		strings.HasPrefix(name, "color-overlay"),
		name == "color-cmdr-gold",
		name == "color-system-accent":
		return true
	}
	return false
}

// ThemeableTokens lists the themeable color tokens (names without `--`),
// sorted.
func (c *Cascade) ThemeableTokens() []string {
	var out []string
	for name, files := range c.baseFiles() {
		if !strings.HasPrefix(name, "color-") || notThemeable(name) {
			continue
		}
		for file := range files {
			if themeableSheets[file] {
				out = append(out, name)
				break
			}
		}
	}
	slices.Sort(out)
	return out
}

// lookSwitch is one independent dimension of a Look, named as in Look.Key.
type lookSwitch struct {
	name string
	copy func(dst *Look, src Look)
}

var lookSwitches = []lookSwitch{
	{"increase-contrast", func(d *Look, s Look) { d.IncreaseContrast = s.IncreaseContrast }},
	{"differentiate-without-color", func(d *Look, s Look) { d.DifferentiateWithoutColor = s.DifferentiateWithoutColor }},
	{"reduce-transparency", func(d *Look, s Look) { d.ReduceTransparency = s.ReduceTransparency }},
	{"size-colors", func(d *Look, s Look) { d.SizeColors = s.SizeColors }},
	{"date-colors", func(d *Look, s Look) { d.DateColors = s.DateColors }},
	// The platform look and Mica move together: Mica exists only under the
	// Windows look.
	{"look", func(d *Look, s Look) { d.Windows, d.Mica = s.Windows, s.Mica }},
}

// project keeps only the named switches of l, the rest at HouseLook.
func project(l Look, switches []string) Look {
	out := HouseLook
	for _, sw := range lookSwitches {
		if slices.Contains(switches, sw.name) {
			sw.copy(&out, l)
		}
	}
	return out
}

// switchSettings returns one look per setting the switch takes across looks.
func switchSettings(sw lookSwitch, looks []Look) []Look {
	var out []Look
	for _, l := range looks {
		setting := HouseLook
		sw.copy(&setting, l)
		if !slices.Contains(out, setting) {
			out = append(out, setting)
		}
	}
	return out
}

// HouseSnapshot is the golden's shape, keyed by token, then by look key
// (Look.Key), with the color as `#rrggbbaa`.
//
// Most tokens ignore most switches, so each token lists the switches that
// can change it (Switches) and keys its values by those alone: a look keys
// as its projection onto them (project), and a projection equal to the
// mode's base (`light`, `dark`) isn't repeated. Value expands it back. A new
// token adds an entry without touching the others.
type HouseSnapshot struct {
	Tokens map[string]*SnapshotToken `json:"tokens"`
}

// SnapshotToken is one token's entry.
type SnapshotToken struct {
	// Switches are the look switches that change this token, in
	// lookSwitches order.
	Switches []string `json:"switches"`
	// Values maps a projected look key to its color.
	Values map[string]string `json:"values"`
}

// Value returns a token's color in one look and mode.
func (s *HouseSnapshot) Value(token string, l Look, mode Mode) (string, bool) {
	entry, ok := s.Tokens[token]
	if !ok {
		return "", false
	}
	if v, ok := entry.Values[project(l, entry.Switches).Key(mode)]; ok {
		return v, true
	}
	v, ok := entry.Values[string(mode)]
	return v, ok
}

// tokenColors is one token's color per look (AllLooks order) and mode
// (light, dark).
type tokenColors [][2]string

var snapshotModes = [2]Mode{ModeLight, ModeDark}

// BuildHouseSnapshot resolves every themeable token in every look and mode.
// A token that doesn't resolve to a color in some look is an error: the
// snapshot has no gaps.
func BuildHouseSnapshot(c *Cascade) (*HouseSnapshot, error) {
	tokens := c.ThemeableTokens()
	looks := AllLooks()
	colors, err := resolveEveryLook(c, tokens, looks)
	if err != nil {
		return nil, err
	}
	index := make(map[Look]int, len(looks))
	for i, l := range looks {
		index[l] = i
	}
	settings := make([][]Look, len(lookSwitches))
	for s, sw := range lookSwitches {
		settings[s] = switchSettings(sw, looks)
	}

	snap := &HouseSnapshot{Tokens: make(map[string]*SnapshotToken, len(tokens))}
	for _, name := range tokens {
		values := colors[name]
		entry := &SnapshotToken{Switches: relevantSwitches(values, looks, index, settings), Values: make(map[string]string)}
		for i, l := range looks {
			if project(l, entry.Switches) != l {
				continue
			}
			for m, mode := range snapshotModes {
				if base, ok := entry.Values[string(mode)]; !ok || base != values[i][m] {
					entry.Values[l.Key(mode)] = values[i][m]
				}
			}
		}
		snap.Tokens[name] = entry
		if err := checkExpansion(snap, name, values, looks); err != nil {
			return nil, err
		}
	}
	return snap, nil
}

// resolveEveryLook resolves each token in every look and mode.
func resolveEveryLook(c *Cascade, tokens []string, looks []Look) (map[string]tokenColors, error) {
	out := make(map[string]tokenColors, len(tokens))
	for _, name := range tokens {
		out[name] = make(tokenColors, len(looks))
	}
	for i, l := range looks {
		table := c.Table(l)
		for m, mode := range snapshotModes {
			for _, name := range tokens {
				color, err := NewResolver(table, mode).Resolve("var(--" + name + ")")
				if err != nil {
					return nil, fmt.Errorf("%s in %s: %w", name, l.Key(mode), err)
				}
				out[name][i][m] = rgbaHex(color)
			}
		}
	}
	return out, nil
}

// relevantSwitches returns the switches that change a token: those where
// flipping the switch alone changes its color in some look.
func relevantSwitches(values tokenColors, looks []Look, index map[Look]int, settings [][]Look) []string {
	out := []string{}
	for s, sw := range lookSwitches {
		if switchMatters(values, looks, index, sw, settings[s]) {
			out = append(out, sw.name)
		}
	}
	return out
}

func switchMatters(values tokenColors, looks []Look, index map[Look]int, sw lookSwitch, settings []Look) bool {
	for i, l := range looks {
		for _, setting := range settings {
			flipped := l
			sw.copy(&flipped, setting)
			if values[i] != values[index[flipped]] {
				return true
			}
		}
	}
	return false
}

// checkExpansion proves the projected entry reproduces every look exactly.
func checkExpansion(snap *HouseSnapshot, name string, values tokenColors, looks []Look) error {
	for i, l := range looks {
		for m, mode := range snapshotModes {
			if got, _ := snap.Value(name, l, mode); got != values[i][m] {
				return fmt.Errorf("%s in %s: the snapshot keys lose a switch (%s, want %s)", name, l.Key(mode), got, values[i][m])
			}
		}
	}
	return nil
}

// rgbaHex formats a color as lowercase `#rrggbbaa`.
func rgbaHex(c RGBA) string {
	return fmt.Sprintf("#%02x%02x%02x%02x", clampByte(c.R), clampByte(c.G), clampByte(c.B), clampByte(c.A*255))
}

// MarshalHouseSnapshot renders the golden file's bytes: indented JSON (map
// keys sorted by encoding/json), with a trailing newline.
func MarshalHouseSnapshot(s *HouseSnapshot) ([]byte, error) {
	out, err := json.MarshalIndent(s, "", "  ")
	if err != nil {
		return nil, err
	}
	return append(out, '\n'), nil
}
