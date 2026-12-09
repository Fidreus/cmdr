# Homebrew cask

How Cmdr ships through Homebrew, and how the cask stays current.

Users install with `brew install --cask vdavid/tap/cmdr`. The live cask lives in the personal tap repo
[`vdavid/homebrew-tap`](https://github.com/vdavid/homebrew-tap) (as `Casks/cmdr.rb`).

Since Homebrew 6.0.0 (2026-06-11), Homebrew refuses to load a cask from any third-party tap until the user trusts it,
since a tap is arbitrary Ruby that runs with the user's privileges. It's a client-side consent gate with no
publisher-side opt-out: nothing the tap can do pre-blesses itself. `brew install` with a fully qualified
`<user>/<tap>/<cask>` name counts as that consent: it auto-taps, then trusts that one cask
(`Homebrew::Trust.trust_fully_qualified_items!`, in Homebrew since 5.1.15) and prints `Trusted cask vdavid/tap/cmdr`.
Upgrades then need nothing more. Landing the cask in `Homebrew/homebrew-cask` (the notability path below) removes the
tap prefix too, since the official taps are trusted by default.

**Keep it one fully qualified command.** (verified on Homebrew 7.0.9, a clean M1 with no tap and an empty trust store:
tap, trust, install, and a follow-up `brew upgrade` all succeeded, 2026-10-16.)

- ❌ Don't go back to `brew trust ... && brew tap ... && brew install`: Homebrew before 5.1 has no `trust` command, so
  that chain dies on its first step, while the single install works there and auto-updates Homebrew first.
- A bare `brew install --cask cmdr` after `brew tap` doesn't trust anything, so it hits the untrusted-tap refusal.
- Homebrew 7.0.0 and 7.0.1 loaded every cask while tapping, so auto-tapping an untrusted tap died with
  `Cannot tap vdavid/tap: invalid syntax in tap!` (getcmdr/cmdr#102; fixed in 7.0.2 by Homebrew/brew#23972).
  `brew install` auto-updates Homebrew before tapping, which moves those users past it.

The cask file in this repo, `apps/desktop/packaging/homebrew/cmdr.rb`, is the source of truth for the cask's **shape**:
the `arch`, `url`, `livecheck`, `depends_on`, `app`, `binary`, `uninstall`, and `zap` blocks. Release CI rewrites only
the `version` and the two `sha256` values, so a shape edit here reaches users at the next release, or sooner when you
copy the file into the tap in the same effort, keeping the tap's `version` and `sha256` values. Skipping that once left
the tap on a Monterey floor and without the `uninstall` block for several releases. Let CI propagate version bumps.

## Release automation: the tap bump

The `bump-tap` job in `.github/workflows/release-pipeline.yml` runs after the release is published. It downloads the
`aarch64` and `x64` DMG release assets, computes their sha256s, clones the tap, copies this repo's
`apps/desktop/packaging/homebrew/cmdr.rb` (at the tagged commit) over `Casks/cmdr.rb`, fills in its `version` and the
`arm:` / `intel:` sha256s, fails if any of those three didn't land, and pushes a `cmdr <version>` commit. Releases need
zero extra work for brew. ❗ Its `sed` patterns match the `sha256 arm:   "…",` / `intel: "…"` layout `brew style`
produces, so reflowing those two lines means updating the job.

### `HOMEBREW_TAP_DEPLOY_KEY` setup

The bump job pushes to the tap over SSH with the `HOMEBREW_TAP_DEPLOY_KEY` Actions secret (stored in `getcmdr/cmdr`):
the private half of a deploy key that can write to `vdavid/homebrew-tap` and nothing else. `smb2` and `mtp-rs` push
their formulas with their own keys of the same kind. The job skips cleanly when the secret is absent, so a missing key
never fails a release. To replace it:

1. `ssh-keygen -t ed25519 -f key -N "" -C "cmdr release workflow (tap bump)"`
2. Add `key.pub` at `vdavid/homebrew-tap` > Settings > Deploy keys, with "Allow write access" on, and delete the old
   one.
3. `gh secret set HOMEBREW_TAP_DEPLOY_KEY -R getcmdr/cmdr < key`, then delete both key files.

❌ Don't go back to a personal access token: even a fine-grained one is tied to your account, and a deploy key can only
ever touch the tap.

## Why the cask looks the way it does

This shape also satisfies a future `Homebrew/homebrew-cask` resubmission, so keep it intact.

- **`url` points at `license.getcmdr.com/download/#{version}/#{arch}`, not GitHub.** The 302 behind it (to the EU
  mirror, `download.getcmdr.com`, or GitHub for releases before 0.59.0) is fine: `brew audit` regex-matches only the
  _declared_ `url`/`homepage` strings, and never follows redirects. Keeping `github.com` out of the cask also keeps it
  clear of the automated notability audit. Bonus: the endpoint logs downloads to D1, so brew installs show up in our
  telemetry.
- **One DMG per arch (`arch arm: "aarch64", intel: "x86_64"`)**, ~70 MB each, where the universal one is ~130 MB. The
  endpoint maps `x86_64` to the `_x64.dmg` asset. `BrewTestBot` bumps both sha256s from one `livecheck` version.
- **`livecheck` reads `https://getcmdr.com/latest.json`**, the same Tauri updater manifest the app polls. The release
  flow already publishes it.
- **`auto_updates true`**: Cmdr ships its own updater, so `brew upgrade` skips it unless `--greedy`.
- **`depends_on :macos`, with no version.** Big Sur is Homebrew's own floor, so `brew style` flags
  `depends_on macos: :big_sur` as a redundant minimum and asks for the bare form (verified Homebrew 7.0.20,
  `brew style`, 2026-12-09). The app's own floor is lower (`minimumSystemVersion` `10.15` in `tauri.macos.conf.json`),
  but nothing below `:big_sur` can be expressed (`MacOSVersion::SYMBOLS` ends at `:big_sur`; `:catalina` raises
  `Calling depends_on macos: :catalina is disabled!` and breaks every `brew install`). Homebrew doesn't run on Catalina
  anyway: those users download from the site. Floor rationale: `../notes/system-requirements-and-es2025.md`.
- **`uninstall script:` hands "Show in Finder" back.** If the user switched on the reveal handler, Cmdr's bundle id sits
  in the machine-wide `NSFileViewer` preference, and macOS does NOT fall back to Finder when that id names an app that's
  gone: the command silently does nothing everywhere (`apps/desktop/src-tauri/src/reveal/DETAILS.md` § "The uninstall
  problem"). The one-liner clears the key, and ONLY when it still holds a Cmdr bundle id: Path Finder and ForkLift write
  the same key, so a blind `defaults delete` would unregister theirs. It never touches `.GlobalPreferences.plist`
  itself.
  - **In `uninstall`, ❌ never only in `zap`.** `zap` runs on `brew uninstall --zap` alone, so a plain
    `brew uninstall cmdr` would leave the key dangling, and that's the case that breaks somebody's Mac.
  - **Known cost: it also runs on `brew reinstall` and on a `--greedy` upgrade.** Homebrew passes `upgrade:` and
    `successor:` to uninstall directives, but only `login_item:` and `signal:` act on them; `script:` cannot tell an
    upgrade from a real uninstall (read in `Cask::Artifact::AbstractUninstall`, Homebrew 6.0.22, 2026-09-09). Those
    cases leave the switch off, which the user can turn back on in Settings. A dangling key can't be turned back on by
    anyone, so this is the right way round. `auto_updates true` keeps plain `brew upgrade` out of it entirely.
  - **`must_succeed: false`** so a `defaults` that fails can't abort somebody's uninstall.
- **`binary` puts the `cmdr` terminal command on PATH**: Homebrew links `<prefix>/bin/cmdr` to the script inside the
  bundle (`Cmdr.app/Contents/Resources/bin/cmdr`) and removes the link on uninstall. Cmdr's app menu sees the
  `<prefix>/Caskroom/cmdr` dir next to that link, reads it as Homebrew's, and won't install its own or remove this one
  (`apps/desktop/src-tauri/src/cli/DETAILS.md` § "The menu item"). ❗ Copy this stanza into the tap only once a release
  that ships the script is out: against an older bundle, `brew install` fails on the missing link source. The script
  path is pinned in three places: here, `tauri.macos.conf.json` `bundle.macOS.files`, and `cli::install::BUNDLE_SCRIPT`.
- **`zap` paths** are what a long-running prod install holds (verified on macOS 27.2, 0.63.0, listing `~/Library`,
  2026-12-09), including the Finder extension's `Application Scripts` and `Containers` folders
  (`com.veszelovszki.cmdr.finder-extension`). `HTTPStorages` and `Saved Application State` are deliberately absent: Cmdr
  doesn't create them, though "Delete all Cmdr data" still sweeps both in case macOS ever does
  (`apps/desktop/src-tauri/src/data_wipe/plan.rs`). Keychain items are out of `zap`'s reach.

## Refresh and test locally

If you change the cask's shape, test it in a throwaway local tap (audit requires a tap; it won't take a bare file path).
To refresh `version` and `sha256` by hand for a test (CI does this automatically on release):

```bash
VERSION=$(curl -s https://getcmdr.com/latest.json | jq -r .version)
for ARCH in aarch64 x86_64; do echo "$ARCH $(curl -sL "https://license.getcmdr.com/download/$VERSION/$ARCH" | shasum -a 256)"; done
```

Then test in the throwaway tap:

```bash
TAP_DIR="$(brew --repository)/Library/Taps/vdavid/homebrew-localtest"
mkdir -p "$TAP_DIR/Casks"
cp apps/desktop/packaging/homebrew/cmdr.rb "$TAP_DIR/Casks/"
(cd "$TAP_DIR" && git init -q && git add -A && git commit -qm init)

brew style vdavid/localtest          # expect: no offenses
brew livecheck vdavid/localtest/cmdr # expect: current version on both sides
brew audit --new --cask vdavid/localtest/cmdr && echo PASS

brew untap vdavid/localtest          # cleanup
```

On a machine that already has Cmdr in `/Applications`, install into a separate folder so the real install stays put:
`brew install --cask --appdir="$HOME/cask-test-apps" vdavid/localtest/cmdr`, then `brew uninstall --cask` it. ❗ The
uninstall script reads the machine's real `NSFileViewer`, so run it where that key doesn't name Cmdr (or set it on
purpose to test the clearing path), and never with `--zap`, which would take the real install's data.
`HOMEBREW_NO_INSTALL_FROM_API=1` clones `homebrew/core` (~1.5 GB) as a side effect; `brew untap` refuses to remove it,
so delete `"$(brew --repo homebrew/core)"` afterwards.

## Resubmitting to Homebrew/homebrew-cask

The tap is the live channel until `Homebrew/homebrew-cask` accepts the cask. Then the goal is a tap-free
`brew install --cask cmdr`.

- **Notability bar**: a self-submission needs 90 forks, 90 watchers, OR 225 stars; anyone else 30 / 30 / 75
  (`docs.brew.sh/Package-Acceptance-Policy#notability`, read 2026-12-09). The bar is also a maintainer's judgment call
  on top of the automated audit: a friend's PR at 102 stars (#292784) passed the non-owner number but was closed with
  "custom tap for now". So the owner's own PR, past 225, is the path. #268854 was the first try, closed at ~15 stars.
- **The PR copy is this file minus its comments.** Homebrew's style guide allows no extra comments in a cask, so the
  "why" for the `uninstall script` goes in the PR description instead. Everything else is identical, so the tap and the
  upstream cask stay one shape.
- **The PR is opened by David, never an agent.** Homebrew requires the human to disclose AI use, review the result
  (including `zap` paths), tick only checks they performed, and answer review comments without AI. An agent preps the
  branch on `vdavid/homebrew-cask` (one commit, `cmdr <version> (new cask)`, authored by David) and fills the PR form in
  David's browser, unsubmitted. The PR template is mandatory: a bot closes PRs that skip it.

If a reviewer asks to swap the `url` for the GitHub asset URL (a common simplification request), that's fine now that
the repo clears the star bar. Keeping our URL is still nicer for the D1 download stats, so offer it but don't insist.

Once accepted, `Homebrew/homebrew-cask` becomes the canonical home, `BrewTestBot` auto-bumps the cask from `latest.json`
via the `livecheck` block, and the `bump-tap` CI job and the tap repo can retire.
