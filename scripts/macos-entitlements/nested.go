package main

import (
	"bytes"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// Every Mach-O magic a signed file can start with: thin 32- and 64-bit in either byte order,
// and fat (universal). The fat magic is also a Java class file's, which a bundle never holds;
// a false hit only means one more `codesign -d`, which an unsigned file fails loudly.
var machOMagics = [][]byte{
	{0xfe, 0xed, 0xfa, 0xce}, {0xce, 0xfa, 0xed, 0xfe},
	{0xfe, 0xed, 0xfa, 0xcf}, {0xcf, 0xfa, 0xed, 0xfe},
	{0xca, 0xfe, 0xba, 0xbe}, {0xbe, 0xba, 0xfe, 0xca},
}

func isMachO(header []byte) bool {
	for _, magic := range machOMagics {
		if bytes.HasPrefix(header, magic) {
			return true
		}
	}
	return false
}

// nestedCode lists every Mach-O file under `app`/Contents except the app's own executable, as
// paths relative to `app`: frameworks, dylibs, helpers, extensions' executables, and any sidecar
// added later. Symlinks are skipped (their targets are walked where they live).
func nestedCode(app string) ([]string, error) {
	mainExe := filepath.Join("Contents", "MacOS", "Cmdr")
	var out []string
	err := filepath.WalkDir(filepath.Join(app, "Contents"), func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if !d.Type().IsRegular() {
			return nil
		}
		rel, err := filepath.Rel(app, path)
		if err != nil {
			return err
		}
		if rel == mainExe {
			return nil
		}
		header, err := readHeader(path)
		if err != nil {
			return err
		}
		if isMachO(header) {
			out = append(out, rel)
		}
		return nil
	})
	return out, err
}

func readHeader(path string) ([]byte, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	header := make([]byte, 4)
	n, err := io.ReadFull(f, header)
	if err == io.ErrUnexpectedEOF || err == io.EOF {
		return header[:n], nil
	}
	return header, err
}

// isRestricted says whether an entitlement needs a provisioning profile (AMFI's "restricted"
// set as it bears on us): the keychain group, the app identifier, and anything Apple grants a
// developer account (`com.apple.developer.*`, the team identifier included).
func isRestricted(key string) bool {
	return key == "keychain-access-groups" || key == "com.apple.application-identifier" ||
		strings.HasPrefix(key, "com.apple.developer.")
}

// checkNestedEntitlements fails nested code that holds a restricted entitlement: only the app
// itself may reach the grant store's keychain group, and nested code has no profile of its own,
// so AMFI would kill it at spawn anyway.
func checkNestedEntitlements(rel string, ents map[string]any) []string {
	var restricted []string
	for _, key := range sortedKeys(ents) {
		if isRestricted(key) {
			restricted = append(restricted, key)
		}
	}
	if len(restricted) == 0 {
		return nil
	}
	return []string{fmt.Sprintf("%s carries restricted entitlements only the app may hold: %s", rel, strings.Join(restricted, ", "))}
}
