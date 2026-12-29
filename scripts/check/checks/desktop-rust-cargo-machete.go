package checks

import (
	"fmt"
	"os/exec"
	"runtime"
)

const cargoMacheteVersion = "0.10.1"

// cargoMacheteAssets maps `GOOS/GOARCH` to upstream's prebuilt, pinned like `nextestAssets`.
// Refresh with `curl -sSL <url> | shasum -a 256`, in the commit that moves cargoMacheteVersion.
var cargoMacheteAssets = map[string]releaseAsset{
	"darwin/amd64": {"x86_64-apple-darwin", "19c7384d636a27032ff0b4695b67e79b75a366e5c0573b220bd12bc71b59b435"},
	"darwin/arm64": {"aarch64-apple-darwin", "0659860970e26179d730d1a2e99fc6513e41fea122ad5451d7ae43234fc1ebab"},
	"linux/amd64":  {"x86_64-unknown-linux-musl", "785d381985140ffa172246d82089adeb7f2eb9c774d961c48f77a4494023afb5"},
	"linux/arm64":  {"aarch64-unknown-linux-musl", "32271da65eee1b52af60aad7ed34c0466d05b58988fbaeadda510bcef5765282"},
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
