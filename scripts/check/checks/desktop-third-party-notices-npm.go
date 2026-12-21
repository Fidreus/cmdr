package checks

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os/exec"
	"strings"
)

// The npm half of `third-party-notices`: what `pnpm licenses list` says ships in the
// desktop frontend.

type pnpmPackage struct {
	Name     string   `json:"name"`
	Versions []string `json:"versions"`
	License  string   `json:"license"`
	Homepage string   `json:"homepage"`
}

func collectNpmPackages(ctx *CheckContext) ([]attributedPackage, error) {
	cmd := exec.Command("pnpm", "licenses", "list", "--json", "--prod", "--filter", "@cmdr/desktop")
	cmd.Dir = ctx.RootDir
	// stdout is the data and stderr the log: pnpm warnings (12.30's deprecated-setting
	// notice, for one) go to stderr and must never reach the JSON parse.
	var stdout, stderr bytes.Buffer
	if err := RunCommandTo(cmd, &stdout, &stderr); err != nil {
		return nil, fmt.Errorf("`pnpm licenses list` failed\n%s", indentOutput(stdout.String()+stderr.String()))
	}

	byLicense, err := parsePnpmLicenses(stdout.String())
	if err != nil {
		return nil, err
	}

	var packages []attributedPackage
	for license, entries := range byLicense {
		for _, entry := range entries {
			for _, version := range entry.Versions {
				packages = append(packages, attributedPackage{
					Name:    entry.Name,
					Version: version,
					License: firstNonEmpty(entry.License, license),
					URL:     entry.Homepage,
				})
			}
		}
	}
	sortPackages(packages)
	return packages, nil
}

// parsePnpmLicenses reads `pnpm licenses list --json` output: the first JSON object
// in it, skipping progress noise before it and ignoring anything after it, so a
// warning pnpm prints on the same stream can't break the parse.
func parsePnpmLicenses(output string) (map[string][]pnpmPackage, error) {
	start := strings.Index(output, "{")
	if start < 0 {
		return nil, fmt.Errorf("`pnpm licenses list` produced no JSON\n%s", indentOutput(output))
	}
	byLicense := map[string][]pnpmPackage{}
	if err := json.NewDecoder(strings.NewReader(output[start:])).Decode(&byLicense); err != nil {
		return nil, fmt.Errorf("couldn't parse `pnpm licenses list` output: %w", err)
	}
	return byLicense, nil
}
