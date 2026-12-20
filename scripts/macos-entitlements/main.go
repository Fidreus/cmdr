// Command macos-entitlements checks a signed Cmdr.app before a release ships it: the app holds
// exactly the three entitlements of `Entitlements.release.plist`, `Contents/Helpers/cmdr` holds
// none, the bundle embeds the committed provisioning profile, that profile lists the certificate
// that signed the app, and it's valid for at least 180 more days. Any miss fails the release,
// never the users: AMFI kills an app at launch whose entitlements its profile doesn't cover. It
// also warns, without failing, once the signing certificate is under 180 days from expiry.
//
// Usage (macOS, after `tauri bundle`):
//
//	go run ./scripts/macos-entitlements -app <Cmdr.app> -profile apps/desktop/src-tauri/macos/embedded.provisionprofile
package main

import (
	"bytes"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

func main() {
	app := flag.String("app", "", "the signed Cmdr.app")
	profilePath := flag.String("profile", "", "the committed provisioning profile the app must embed")
	flag.Parse()
	if *app == "" || *profilePath == "" {
		flag.Usage()
		os.Exit(2)
	}
	problems, err := checkBundle(*app, *profilePath, time.Now())
	if err != nil {
		report([]string{err.Error()})
		os.Exit(1)
	}
	if len(problems) > 0 {
		report(problems)
		os.Exit(1)
	}
	fmt.Printf("%s: exactly the release entitlements, none on Contents/Helpers/cmdr, the committed profile embedded, listing the signing certificate and valid for %d+ days.\n", *app, minProfileDays)
}

func checkBundle(app, profilePath string, now time.Time) ([]string, error) {
	var problems []string

	appEnts, err := signedEntitlements(app)
	if err != nil {
		return nil, err
	}
	problems = append(problems, checkAppEntitlements(appEnts)...)

	helper := filepath.Join(app, "Contents", "Helpers", "cmdr")
	if _, err := os.Stat(helper); err != nil {
		return nil, fmt.Errorf("the bundle has no Contents/Helpers/cmdr: %w", err)
	}
	helperEnts, err := signedEntitlements(helper)
	if err != nil {
		return nil, err
	}
	problems = append(problems, checkHelperEntitlements(helperEnts)...)

	nested, err := nestedCode(app)
	if err != nil {
		return nil, err
	}
	for _, rel := range nested {
		ents, err := signedEntitlements(filepath.Join(app, rel))
		if err != nil {
			return nil, err
		}
		problems = append(problems, checkNestedEntitlements(rel, ents)...)
	}

	committed, err := os.ReadFile(profilePath)
	if err != nil {
		return nil, err
	}
	embedded, err := os.ReadFile(filepath.Join(app, "Contents", "embedded.provisionprofile"))
	if err != nil {
		problems = append(problems, fmt.Sprintf("the bundle embeds no Contents/embedded.provisionprofile: %v", err))
	} else if !bytes.Equal(embedded, committed) {
		problems = append(problems, fmt.Sprintf("Contents/embedded.provisionprofile isn't %s", profilePath))
	}

	p, err := decodeProfile(committed)
	if err != nil {
		return nil, err
	}
	leaf, err := signingLeaf(app)
	if err != nil {
		return nil, err
	}
	problems = append(problems, checkProfile(p, leaf, now)...)
	if w := certificateWarning(leaf, now); w != "" {
		warn(w)
	}
	return problems, nil
}

// warn says something the release should hear about but mustn't stop for.
func warn(message string) {
	prefix := ""
	if os.Getenv("GITHUB_ACTIONS") == "true" {
		prefix = "::warning::"
	}
	fmt.Fprintln(os.Stderr, prefix+message)
}

// signedEntitlements reads the entitlements `codesign` sealed into `path`'s signature. No
// entitlements prints nothing.
func signedEntitlements(path string) (map[string]any, error) {
	var stdout, stderr bytes.Buffer
	cmd := exec.Command("codesign", "-d", "--entitlements", "-", "--xml", path)
	cmd.Stdout, cmd.Stderr = &stdout, &stderr
	if err := cmd.Run(); err != nil {
		return nil, fmt.Errorf("codesign -d --entitlements on %s: %w: %s", path, err, strings.TrimSpace(stderr.String()))
	}
	if len(bytes.TrimSpace(stdout.Bytes())) == 0 {
		return map[string]any{}, nil
	}
	value, err := parsePlist(stdout.Bytes())
	if err != nil {
		return nil, fmt.Errorf("%s's entitlements: %w", path, err)
	}
	dict, ok := value.(map[string]any)
	if !ok {
		return nil, fmt.Errorf("%s's entitlements aren't a dict", path)
	}
	return dict, nil
}

// signingLeaf returns the DER of the certificate that signed `app`.
func signingLeaf(app string) ([]byte, error) {
	dir, err := os.MkdirTemp("", "macos-entitlements")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(dir)
	prefix := filepath.Join(dir, "cert")
	var stderr bytes.Buffer
	cmd := exec.Command("codesign", "-d", "--extract-certificates="+prefix, app)
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		return nil, fmt.Errorf("codesign --extract-certificates on %s: %w: %s", app, err, strings.TrimSpace(stderr.String()))
	}
	leaf, err := os.ReadFile(prefix + "0")
	if err != nil {
		return nil, fmt.Errorf("%s has no signing certificate (signed ad hoc?): %w", app, err)
	}
	return leaf, nil
}

func report(problems []string) {
	prefix := ""
	if os.Getenv("GITHUB_ACTIONS") == "true" {
		prefix = "::error::"
	}
	for _, p := range problems {
		fmt.Fprintln(os.Stderr, prefix+p)
	}
}
