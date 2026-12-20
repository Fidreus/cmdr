package main

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func TestNestedCodeFindsEveryMachOButTheAppItself(t *testing.T) {
	app := filepath.Join(t.TempDir(), "Cmdr.app")
	thin64 := []byte{0xcf, 0xfa, 0xed, 0xfe, 0, 0, 0, 0}
	fat := []byte{0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2}
	files := map[string][]byte{
		"Contents/MacOS/Cmdr":                        thin64, // the app: its entitlements are checked on their own
		"Contents/Helpers/cmdr":                      fat,
		"Contents/Frameworks/Some.framework/Some":    thin64,
		"Contents/Resources/resources/ai/libx.dylib": thin64,
		"Contents/PlugIns/X.appex/Contents/MacOS/X":  fat,
		"Contents/MacOS/sidecar":                     thin64, // a future externalBin
		"Contents/Info.plist":                        []byte("<?xml"),
		"Contents/Resources/tiny":                    {0xcf},
		"Contents/embedded.provisionprofile":         {0x30, 0x82},
	}
	for rel, data := range files {
		path := filepath.Join(app, rel)
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, data, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.Symlink("libx.dylib", filepath.Join(app, "Contents/Resources/resources/ai/libx.1.dylib")); err != nil {
		t.Fatal(err)
	}

	got, err := nestedCode(app)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{
		"Contents/Frameworks/Some.framework/Some",
		"Contents/Helpers/cmdr",
		"Contents/MacOS/sidecar",
		"Contents/PlugIns/X.appex/Contents/MacOS/X",
		"Contents/Resources/resources/ai/libx.dylib",
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %v\nwant %v", got, want)
	}
}

func TestNestedCodeMayHoldNoRestrictedEntitlement(t *testing.T) {
	// The Finder extension's sandbox keys are fine; none needs a profile.
	if problems := checkNestedEntitlements("Contents/PlugIns/X.appex/Contents/MacOS/X", map[string]any{
		"com.apple.security.app-sandbox": true,
	}); len(problems) != 0 {
		t.Errorf("sandbox only: %v", problems)
	}
	for _, key := range []string{"keychain-access-groups", "com.apple.application-identifier", "com.apple.developer.team-identifier", "com.apple.developer.icloud-services"} {
		problems := checkNestedEntitlements("Contents/MacOS/sidecar", map[string]any{key: "x", "com.apple.security.app-sandbox": true})
		if len(problems) != 1 || !strings.Contains(problems[0], key) || strings.Contains(problems[0], "app-sandbox") {
			t.Errorf("%s: %v, want one problem naming only it", key, problems)
		}
	}
}
