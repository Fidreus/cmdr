package main

import (
	"testing"

	"cmdr/scripts/release-assets/manifest"
)

// CI's release gate skips the Windows lanes on what `ships` answers, so it must follow the
// shipping list's `Since`, never a fixed answer.
func TestShipsOutputFollowsTheShippingList(t *testing.T) {
	macOnly := []manifest.Shipping{{OS: manifest.MacOS, Prereleases: true}}
	windowsFrom := append(macOnly, manifest.Shipping{OS: manifest.Windows, Since: "0.70.0"})
	for _, tc := range []struct {
		name     string
		release  manifest.Release
		os, want string
	}{
		{"macOS ships", manifest.ForShipping("0.64.0", macOnly), "macos", "true"},
		{"Windows off", manifest.ForShipping("0.64.0", macOnly), "windows", "false"},
		{"before Windows' Since", manifest.ForShipping("0.69.0", windowsFrom), "windows", "false"},
		{"from Windows' Since", manifest.ForShipping("0.70.0", windowsFrom), "windows", "true"},
		{"a prerelease skips Windows", manifest.ForShipping("0.70.0-beta.1", windowsFrom), "windows", "false"},
	} {
		got, err := shipsOutput(tc.release, tc.os)
		if err != nil {
			t.Fatalf("%s: %v", tc.name, err)
		}
		if got.key != "ships" || got.value != tc.want {
			t.Errorf("%s: got %s=%s, want ships=%s", tc.name, got.key, got.value, tc.want)
		}
	}
	if _, err := shipsOutput(manifest.For("0.64.0"), "beos"); err == nil {
		t.Error("an unknown OS answered instead of failing")
	}
}
