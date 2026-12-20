package main

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"
)

const entitlementsXML = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>com.apple.application-identifier</key>
	<string>83H6YAQMNP.com.veszelovszki.cmdr</string>
	<key>com.apple.developer.team-identifier</key>
	<string>83H6YAQMNP</string>
	<key>keychain-access-groups</key>
	<array>
		<string>83H6YAQMNP.com.veszelovszki.cmdr.grants</string>
	</array>
</dict>
</plist>`

func TestParsePlistReadsEveryKind(t *testing.T) {
	got, err := parsePlist([]byte(`<plist version="1.0"><dict>
		<key>s</key><string>a &amp; b</string>
		<key>i</key><integer>6570</integer>
		<key>r</key><real>1.5</real>
		<key>t</key><true/>
		<key>f</key><false/>
		<key>d</key><date>2044-12-14T08:25:28Z</date>
		<key>b</key><data>
			aGVs
			bG8=
		</data>
		<key>a</key><array><string>x</string><dict/></array>
	</dict></plist>`))
	if err != nil {
		t.Fatal(err)
	}
	want := map[string]any{
		"s": "a & b",
		"i": int64(6570),
		"r": 1.5,
		"t": true,
		"f": false,
		"d": time.Date(2044, 12, 14, 8, 25, 28, 0, time.UTC),
		"b": []byte("hello"),
		"a": []any{"x", map[string]any{}},
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %#v\nwant %#v", got, want)
	}
}

func TestParsePlistRefusesWhatItCantHold(t *testing.T) {
	for name, doc := range map[string]string{
		"duplicate key":  `<plist><dict><key>a</key><string>1</string><key>a</key><string>2</string></dict></plist>`,
		"key, no value":  `<plist><dict><key>a</key></dict></plist>`,
		"value, no key":  `<plist><dict><string>a</string></dict></plist>`,
		"unknown kind":   `<plist><dict><key>a</key><uid>1</uid></dict></plist>`,
		"not a plist":    `<dict/>`,
		"empty plist":    `<plist></plist>`,
		"key in array":   `<plist><array><key>a</key></array></plist>`,
		"truncated":      `<plist><dict><key>a</key>`,
		"bad base64":     `<plist><data>!!</data></plist>`,
		"bad date":       `<plist><date>yesterday</date></plist>`,
		"nothing at all": ``,
	} {
		if _, err := parsePlist([]byte(doc)); err == nil {
			t.Errorf("%s: parsed, want an error", name)
		}
	}
}

func TestAppEntitlementsMustBeExactlyTheThree(t *testing.T) {
	exact, err := parsePlist([]byte(entitlementsXML))
	if err != nil {
		t.Fatal(err)
	}
	if problems := checkAppEntitlements(exact.(map[string]any)); len(problems) != 0 {
		t.Errorf("the three keys: %v", problems)
	}

	cases := map[string]struct {
		edit func(map[string]any)
		want string
	}{
		"a missing key": {func(m map[string]any) { delete(m, "keychain-access-groups") }, "missing entitlement keychain-access-groups"},
		"an extra key": {func(m map[string]any) { m["com.apple.security.cs.disable-library-validation"] = true },
			"unexpected entitlement com.apple.security.cs.disable-library-validation"},
		"a wider group":  {func(m map[string]any) { m["keychain-access-groups"] = []any{"83H6YAQMNP.*"} }, "entitlement keychain-access-groups is"},
		"a second group": {func(m map[string]any) { m["keychain-access-groups"] = []any{grantsGroup, teamID + ".other"} }, "entitlement keychain-access-groups is"},
		"another app id": {func(m map[string]any) { m["com.apple.application-identifier"] = teamID + ".com.example" }, "entitlement com.apple.application-identifier is"},
	}
	for name, c := range cases {
		got := wantAppEntitlements()
		c.edit(got)
		problems := checkAppEntitlements(got)
		if len(problems) != 1 || !strings.Contains(problems[0], c.want) {
			t.Errorf("%s: %v, want one problem containing %q", name, problems, c.want)
		}
	}
	if problems := checkAppEntitlements(map[string]any{}); len(problems) != 3 {
		t.Errorf("no entitlements at all: %v, want three missing", problems)
	}
}

func TestTheHelperCarriesNoEntitlement(t *testing.T) {
	if problems := checkHelperEntitlements(map[string]any{}); len(problems) != 0 {
		t.Errorf("none: %v", problems)
	}
	problems := checkHelperEntitlements(map[string]any{"keychain-access-groups": []any{grantsGroup}})
	if len(problems) != 1 || !strings.Contains(problems[0], "Contents/Helpers/cmdr") {
		t.Errorf("one: %v", problems)
	}
}

// signedOn is a day the committed profile was valid and far from expiry.
var signedOn = time.Date(2026, 12, 20, 0, 0, 0, 0, time.UTC)

func TestTheCommittedProfileCoversARelease(t *testing.T) {
	p := committedProfile(t)
	if len(p.Certificates) == 0 {
		t.Fatal("the committed profile lists no certificate")
	}
	if problems := checkProfile(p, p.Certificates[0], signedOn); len(problems) != 0 {
		t.Errorf("the committed profile: %v", problems)
	}
}

func TestProfileProblems(t *testing.T) {
	base := committedProfile(t)
	leaf := base.Certificates[0]
	cases := map[string]struct {
		edit func(*profile) ([]byte, time.Time)
		want string
	}{
		"another certificate signed": {func(p *profile) ([]byte, time.Time) { return []byte("another certificate"), signedOn }, "doesn't list the signing certificate"},
		"expires in 179 days":        {func(p *profile) ([]byte, time.Time) { return leaf, p.Expires.Add(-179 * 24 * time.Hour) }, "under 180 days out"},
		"another team":               {func(p *profile) ([]byte, time.Time) { p.Teams = []string{"TEAM123456"}; return leaf, signedOn }, "not 83H6YAQMNP"},
		"groups don't cover ours": {func(p *profile) ([]byte, time.Time) {
			p.Entitlements = copyMap(p.Entitlements)
			p.Entitlements["keychain-access-groups"] = []any{teamID + ".com.example.*"}
			return leaf, signedOn
		}, "doesn't allow keychain-access-groups"},
		"another app id": {func(p *profile) ([]byte, time.Time) {
			p.Entitlements = copyMap(p.Entitlements)
			p.Entitlements["com.apple.application-identifier"] = teamID + ".com.example.app"
			return leaf, signedOn
		}, "doesn't allow com.apple.application-identifier"},
	}
	for name, c := range cases {
		p := base
		signer, now := c.edit(&p)
		problems := checkProfile(p, signer, now)
		if len(problems) != 1 || !strings.Contains(problems[0], c.want) {
			t.Errorf("%s: %v, want one problem containing %q", name, problems, c.want)
		}
	}
	if problems := checkProfile(base, leaf, base.Expires.Add(-181*24*time.Hour)); len(problems) != 0 {
		t.Errorf("181 days out: %v", problems)
	}
}

func TestProfileAllowsMatchesLikeAMFI(t *testing.T) {
	cases := []struct {
		allowed, want any
		ok            bool
	}{
		{"A.b", "A.b", true},
		{"A.*", "A.b", true},
		{"A.b", "A.c", false},
		{[]any{"A.*"}, []any{"A.b.c"}, true},
		{[]any{"B.*"}, []any{"A.b"}, false},
		{[]any{"A.b"}, []any{"A.b", "A.c"}, false},
		{nil, "A.b", false},
	}
	for _, c := range cases {
		if got := profileAllows(c.allowed, c.want); got != c.ok {
			t.Errorf("profileAllows(%v, %v) = %v, want %v", c.allowed, c.want, got, c.ok)
		}
	}
}

func TestDecodeProfileRefusesWhatIsntOne(t *testing.T) {
	for name, der := range map[string][]byte{
		"empty":     nil,
		"plain xml": []byte(entitlementsXML),
		"garbage":   {0x30, 0x03, 0x02, 0x01, 0x01},
	} {
		if _, err := decodeProfile(der); err == nil {
			t.Errorf("%s: decoded, want an error", name)
		}
	}
}

func committedProfile(t *testing.T) profile {
	t.Helper()
	der, err := os.ReadFile(filepath.Join(repoRoot(t), "apps/desktop/src-tauri/macos/embedded.provisionprofile"))
	if err != nil {
		t.Fatal(err)
	}
	p, err := decodeProfile(der)
	if err != nil {
		t.Fatal(err)
	}
	return p
}

func copyMap(m map[string]any) map[string]any {
	out := make(map[string]any, len(m))
	for k, v := range m {
		out[k] = v
	}
	return out
}

func repoRoot(t *testing.T) string {
	t.Helper()
	root, err := filepath.Abs("../..")
	if err != nil {
		t.Fatal(err)
	}
	return root
}

func TestTheSigningCertificateWarnsHalfAYearAhead(t *testing.T) {
	leaf := committedProfile(t).Certificates[0]
	if w := certificateWarning(leaf, signedOn); w != "" {
		t.Errorf("2026-12-20 is years before the 2031-03-03 expiry, got %q", w)
	}
	w := certificateWarning(leaf, time.Date(2030, 12, 1, 0, 0, 0, 0, time.UTC))
	for _, want := range []string{"2031-03-03", "F8F226BA7F03E9CD043C424A7E63E496D26CF28F", "regenerate"} {
		if !strings.Contains(w, want) {
			t.Errorf("%q should mention %q", w, want)
		}
	}
	if w := certificateWarning([]byte("not a certificate"), signedOn); !strings.Contains(w, "couldn't read") {
		t.Errorf("an unreadable certificate should say so, got %q", w)
	}
}
