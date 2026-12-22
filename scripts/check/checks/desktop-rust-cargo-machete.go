package checks

import (
	"fmt"
	"os/exec"
	"runtime"
)

const cargoMacheteVersion = "0.9.2"

// cargoMacheteAssets maps `GOOS/GOARCH` to upstream's prebuilt, pinned like `nextestAssets`.
// Refresh with `curl -sSL <url> | shasum -a 256`, in the commit that moves cargoMacheteVersion.
var cargoMacheteAssets = map[string]releaseAsset{
	"darwin/amd64": {"x86_64-apple-darwin", "3e8cb936c9b820f84d047a2b5be8b229b2be67bf2467014885376a6faffdcac3"},
	"darwin/arm64": {"aarch64-apple-darwin", "63e28fee386d82d33f2d12406c857f98e2d4697f3f7df7f71f34dff07fca0fde"},
	"linux/amd64":  {"x86_64-unknown-linux-musl", "48200087f54c55aabcd4db4af1e25742b49846c02a1b1bfa134711945b35b2e9"},
	"linux/arm64":  {"aarch64-unknown-linux-gnu", "6f96c3e6026a5bdd241b6ae600c6fb86c9197c6e189a894f91371baa01fd10f5"},
}

// cargoMacheteAssetURL is where upstream publishes the pinned version's tarball for a triple.
func cargoMacheteAssetURL(triple string) string {
	return fmt.Sprintf("https://github.com/bnjbvr/cargo-machete/releases/download/v%s/cargo-machete-v%s-%s.tar.gz",
		cargoMacheteVersion, cargoMacheteVersion, triple)
}

// ensureCargoMachete installs the pinned cargo-machete when the machine has none.
func ensureCargoMachete() error {
	if CommandExists("cargo-machete") {
		return nil
	}
	if asset, ok := cargoMacheteAssets[runtime.GOOS+"/"+runtime.GOARCH]; ok {
		return installCargoToolAsset("cargo-machete", cargoMacheteAssetURL(asset.triple), asset)
	}
	installCmd := exec.Command("cargo", "install", "cargo-machete", "--version", cargoMacheteVersion, "--locked")
	if output, err := RunCommand(installCmd, true); err != nil {
		return fmt.Errorf("failed to install cargo-machete\n%s", indentOutput(output))
	}
	return nil
}

// RunCargoMachete is the fast local counterpart to cargo-udeps. It greps source
// files for `use crate;` patterns instead of compiling, so it runs in <1s on
// this codebase but has known blind spots: deps used only inside macro
// expansions or build.rs codegen need to be opted out via
// `[package.metadata.cargo-machete] ignored = [...]` in Cargo.toml.
//
// cargo-udeps remains the authoritative check (CIOnly: true); machete catches
// the common case (you removed the last `use foo;` but forgot to drop the dep)
// while iterating, udeps catches the long tail in CI.
func RunCargoMachete(ctx *CheckContext) (CheckResult, error) {
	// machete walks DIRECTORIES, not the cargo graph, so it's handed each member's
	// path explicitly rather than the repo root. Pointing it at the root would also
	// sweep in `benchmarks/smb`, which `[workspace] exclude` deliberately keeps out
	// of the workspace and which carries unused deps of its own.
	members, err := WorkspaceMembers(ctx.RootDir)
	if err != nil {
		return CheckResult{}, err
	}
	args := []string{"machete"}
	for _, m := range members {
		args = append(args, m.Dir)
	}

	if err := ensureCargoMachete(); err != nil {
		return CheckResult{}, err
	}

	cmd := exec.Command("cargo", args...)
	cmd.Dir = ctx.RootDir
	output, err := RunCommand(cmd, true)
	if err != nil {
		return CheckResult{}, fmt.Errorf(
			"cargo-machete found unused deps (false positives can be opted out via [package.metadata.cargo-machete] ignored=[\"name\"] in Cargo.toml)\n%s",
			indentOutput(output),
		)
	}

	return Success(fmt.Sprintf("No unused deps in %d workspace %s",
		len(members), Pluralize(len(members), "member", "members"))), nil
}
