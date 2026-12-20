package main

import (
	"crypto/sha1" //nolint:gosec // Apple names certificates by SHA-1; this matches, it doesn't protect.
	"crypto/x509"
	"encoding/asn1"
	"encoding/hex"
	"fmt"
	"reflect"
	"slices"
	"sort"
	"strings"
	"time"
)

// The three entitlements a release's app carries, and nothing else (`agent-grants-plan.md` § 12).
// `Entitlements.release.plist` must say exactly this; `TestReleasePlistIsTheSpec` holds them equal.
const (
	teamID        = "83H6YAQMNP"
	appIdentifier = teamID + ".com.veszelovszki.cmdr"
	grantsGroup   = teamID + ".com.veszelovszki.cmdr.grants"
)

func wantAppEntitlements() map[string]any {
	return map[string]any{
		"com.apple.application-identifier":    appIdentifier,
		"com.apple.developer.team-identifier": teamID,
		"keychain-access-groups":              []any{grantsGroup},
	}
}

// minProfileDays is how far out the profile must still be valid when a release is signed: half a
// year to regenerate it before AMFI starts refusing to launch the app (`docs/guides/releasing.md`
// § The provisioning profile).
const minProfileDays = 180

// checkAppEntitlements says how the app's signed entitlements differ from the three, if at all.
func checkAppEntitlements(got map[string]any) []string {
	return diffEntitlements(got, wantAppEntitlements())
}

// checkHelperEntitlements fails any entitlement on `Contents/Helpers/cmdr`: anything that can
// drive `cmdr` must not reach the grant store's keychain group.
func checkHelperEntitlements(got map[string]any) []string {
	if len(got) == 0 {
		return nil
	}
	return []string{fmt.Sprintf("Contents/Helpers/cmdr carries entitlements and must carry none: %s", strings.Join(sortedKeys(got), ", "))}
}

func diffEntitlements(got, want map[string]any) []string {
	var problems []string
	for _, key := range sortedKeys(want) {
		value, ok := got[key]
		switch {
		case !ok:
			problems = append(problems, fmt.Sprintf("missing entitlement %s (want %v)", key, want[key]))
		case !reflect.DeepEqual(value, want[key]):
			problems = append(problems, fmt.Sprintf("entitlement %s is %v, want %v", key, value, want[key]))
		}
	}
	for _, key := range sortedKeys(got) {
		if _, ok := want[key]; !ok {
			problems = append(problems, fmt.Sprintf("unexpected entitlement %s = %v", key, got[key]))
		}
	}
	return problems
}

// profile is what a release needs to know about the provisioning profile.
type profile struct {
	Name         string
	Expires      time.Time
	Certificates [][]byte // DER, each a certificate the profile lets sign
	Entitlements map[string]any
	Teams        []string
}

// decodeProfile reads a `.provisionprofile`: CMS SignedData whose content is an XML plist. It
// doesn't verify Apple's signature (AMFI does that at launch, and the file under test is the one
// committed and reviewed); it reads the facts a release depends on.
func decodeProfile(der []byte) (profile, error) {
	content, err := cmsContent(der)
	if err != nil {
		return profile{}, fmt.Errorf("not a provisioning profile: %w", err)
	}
	value, err := parsePlist(content)
	if err != nil {
		return profile{}, fmt.Errorf("the profile's plist: %w", err)
	}
	dict, ok := value.(map[string]any)
	if !ok {
		return profile{}, fmt.Errorf("the profile's plist isn't a dict")
	}
	var p profile
	p.Name, _ = dict["Name"].(string)
	if p.Expires, ok = dict["ExpirationDate"].(time.Time); !ok {
		return profile{}, fmt.Errorf("the profile has no ExpirationDate")
	}
	certs, _ := dict["DeveloperCertificates"].([]any)
	for _, c := range certs {
		if b, ok := c.([]byte); ok {
			p.Certificates = append(p.Certificates, b)
		}
	}
	if p.Entitlements, ok = dict["Entitlements"].(map[string]any); !ok {
		return profile{}, fmt.Errorf("the profile has no Entitlements")
	}
	teams, _ := dict["TeamIdentifier"].([]any)
	for _, t := range teams {
		if s, ok := t.(string); ok {
			p.Teams = append(p.Teams, s)
		}
	}
	return p, nil
}

// checkProfile fails a profile that won't let `leafDER` sign the app, that doesn't cover the
// app's entitlements, or that expires within minProfileDays of now.
func checkProfile(p profile, leafDER []byte, now time.Time) []string {
	var problems []string
	leaf := sha1Hex(leafDER)
	listed := false
	var have []string
	for _, c := range p.Certificates {
		have = append(have, sha1Hex(c))
		if sha1Hex(c) == leaf {
			listed = true
		}
	}
	if !listed {
		problems = append(problems, fmt.Sprintf("the profile %q doesn't list the signing certificate (SHA-1 %s; it lists %s): regenerate it for the current certificate (docs/guides/releasing.md § The provisioning profile)", p.Name, leaf, strings.Join(have, ", ")))
	}
	if left := p.Expires.Sub(now); left < minProfileDays*24*time.Hour {
		problems = append(problems, fmt.Sprintf("the profile %q expires %s, under %d days out: regenerate it (docs/guides/releasing.md § The provisioning profile)", p.Name, p.Expires.Format("2006-01-02"), minProfileDays))
	}
	if !slices.Contains(p.Teams, teamID) {
		problems = append(problems, fmt.Sprintf("the profile is for team %v, not %s", p.Teams, teamID))
	}
	for key, value := range wantAppEntitlements() {
		if !profileAllows(p.Entitlements[key], value) {
			problems = append(problems, fmt.Sprintf("the profile doesn't allow %s = %v (it says %v)", key, value, p.Entitlements[key]))
		}
	}
	sort.Strings(problems)
	return problems
}

// minCertificateDays is how far out the signing certificate's expiry starts a warning. Never a
// failure: a timestamped app keeps launching after its certificate expires, profile included, so
// users lose nothing. But the next release needs a new certificate AND a profile regenerated to
// list it, or the profile check above stops it (`docs/security.md` § When the certificate or the
// profile expires).
const minCertificateDays = 180

// certificateWarning says, half a year ahead, that the certificate that signed the app expires.
func certificateWarning(leafDER []byte, now time.Time) string {
	cert, err := x509.ParseCertificate(leafDER)
	if err != nil {
		return fmt.Sprintf("couldn't read the signing certificate to check its expiry: %v", err)
	}
	if cert.NotAfter.Sub(now) >= minCertificateDays*24*time.Hour {
		return ""
	}
	return fmt.Sprintf("the signing certificate (SHA-1 %s) expires %s, under %d days out: renew it, regenerate the provisioning profile to list the new one, and land both before the next release (docs/security.md § When the certificate or the profile expires)", sha1Hex(leafDER), cert.NotAfter.UTC().Format("2006-01-02"), minCertificateDays)
}

// profileAllows says whether a profile's entitlement value permits the app's. Strings match
// exactly or by a trailing `*`; for an array, every app value must match one profile value.
func profileAllows(allowed, want any) bool {
	switch w := want.(type) {
	case string:
		return matchesAny(allowed, w)
	case []any:
		for _, item := range w {
			s, ok := item.(string)
			if !ok || !matchesAny(allowed, s) {
				return false
			}
		}
		return true
	}
	return false
}

func matchesAny(allowed any, want string) bool {
	var patterns []string
	switch a := allowed.(type) {
	case string:
		patterns = []string{a}
	case []any:
		for _, item := range a {
			if s, ok := item.(string); ok {
				patterns = append(patterns, s)
			}
		}
	}
	for _, pattern := range patterns {
		if pattern == want || (strings.HasSuffix(pattern, "*") && strings.HasPrefix(want, strings.TrimSuffix(pattern, "*"))) {
			return true
		}
	}
	return false
}

// cmsContent returns the encapsulated content of a DER CMS SignedData (RFC 5652 § 5.1).
func cmsContent(der []byte) ([]byte, error) {
	var contentInfo struct {
		ContentType asn1.ObjectIdentifier
		Content     asn1.RawValue `asn1:"explicit,tag:0"`
	}
	if rest, err := asn1.Unmarshal(der, &contentInfo); err != nil {
		return nil, err
	} else if len(rest) != 0 {
		return nil, fmt.Errorf("%d trailing bytes", len(rest))
	}
	if !contentInfo.ContentType.Equal(asn1.ObjectIdentifier{1, 2, 840, 113549, 1, 7, 2}) {
		return nil, fmt.Errorf("content type %v isn't signedData", contentInfo.ContentType)
	}
	var signedData struct {
		Version          int
		DigestAlgorithms asn1.RawValue
		EncapContentInfo struct {
			EContentType asn1.ObjectIdentifier
			EContent     []byte `asn1:"explicit,optional,tag:0"`
		}
		Rest asn1.RawValue `asn1:"optional"`
	}
	if _, err := asn1.Unmarshal(contentInfo.Content.Bytes, &signedData); err != nil {
		return nil, err
	}
	if len(signedData.EncapContentInfo.EContent) == 0 {
		return nil, fmt.Errorf("no encapsulated content")
	}
	return signedData.EncapContentInfo.EContent, nil
}

func sha1Hex(der []byte) string {
	sum := sha1.Sum(der) //nolint:gosec // see the import
	return strings.ToUpper(hex.EncodeToString(sum[:]))
}

func sortedKeys(m map[string]any) []string {
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}
