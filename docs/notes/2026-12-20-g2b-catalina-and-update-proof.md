# G2b on the macOS floor, and the update into it (2026-12-20)

The first release carrying the release entitlements and the "Cmdr Developer ID" profile (#1994 G2b,
`docs/specs/agent-grants-plan.md`) is the first Cmdr that macOS refuses to launch without that profile, and an app that
can't launch can't update itself to a fix. G2b's own proof ran on macOS 27.2.1 only
(`docs/notes/agent-access/unforgeable-grants-macos.md` § Closing the untested half). This note proves the two things it
left open: a launch on Cmdr's floor, macOS 10.15 on Intel, and an installed release updating into such a build.

**Verdict: both hold.** One latent updater bug turned up on the way, which would have stranded every install at a later
profile renewal; it's fixed in the same change (§ Finding).

## The build

The merged `worktree-agent-access` tree (version 0.65.0), built for `x86_64-apple-darwin` the way `release-pipeline.yml`
does it, on the laptop (macOS 27.2.1, Apple silicon), non-interactively, with no prompt:

- `compile`'s steps: `pnpm install --frozen-lockfile`, `svelte-kit sync`,
  `pnpm tauri build --no-bundle --target x86_64-apple-darwin` (release profile, thin LTO),
  `finder-extension/build.sh compile`, and `cargo build --release --locked -p cmdr-cli`.
- `sign`'s steps: the llama-server fetch and signing, a throwaway updater key (as `local` mode makes one), the Finder
  extension assembled and signed, the `cmdr` helper signed with its identifier, the bundle overlay from the workflow's
  own `jq`, then `tauri bundle --target x86_64-apple-darwin -c <overlay>` with `CI=true` (the M1's DMG shape). The
  identity came from the login keychain, with no hermetic keychain.
- Notarized by the bundler (submission `0d825e74-2633-44d2-b810-c1e79814c4cd`, `Accepted`) and stapled.
- `scripts/macos-entitlements` passes it; `codesign -d -r-` is byte for byte the shipped designated requirement.

## 1. The launch on Catalina

The Catalina test Mac (MacBook Air 2015, macOS 10.15.8 19H2036, Intel; David logged in at the console). Everything under
`~/cmdr-test/g2b/`, nothing in `/Applications`, the installed 0.59.0 untouched. Programs ran as one-shot launchd jobs in
the console user's GUI domain (`launchctl bootstrap gui/501`), so they got the WindowServer and the login keychain the
way a Finder launch does, with env vars that `open` on Catalina can't pass.

- **Gatekeeper**: on the updater archive as extracted there, `spctl -a -vv -t exec` says "accepted, source=Notarized
  Developer ID", and `codesign --verify --deep --strict` passes.
- **The app**, with scratch `CMDR_DATA_DIR`, `CMDR_CACHE_DIR`, `CMDR_LOG_DIR`, and `CMDR_INSTANCE_ID`: AMFI let it run,
  it logged `app_version=0.65.0`, the frontend mounted (`[FilePane] onMount` for both panes) and both panes listed the
  home folder (16 entries), with zero ERROR lines. Still running 40+ s later, then stopped on SIGTERM, with no crash
  report. Its "No frame within 10 s" warning is the Air's display being asleep (`IODisplayWrangler` `CurrentPowerState`
  0); every earlier release logged the same there (0.62.0, 0.63.0).
- **The keychain group**, through a probe making the grant store's calls (`security-framework` 3.7.0 with `OSX_10_15`:
  the data protection keychain, access group `83H6YAQMNP.com.veszelovszki.cmdr.grants`,
  `AccessibleAfterFirstUnlockThisDeviceOnly`), bundled with bundle id `com.veszelovszki.cmdr`, x86_64:
  - Developer ID + the release keys + the profile: add, read (bytes match), delete, read after delete `-25300`. Pass.
  - Developer ID, no entitlements: every call `-34018` ("A required entitlement isn't present").
  - Ad hoc + the keys + the profile: killed at launch, exit 137.
  - Developer ID + the keys, no profile: killed at launch, `OS_REASON_CODESIGNING`; amfid logged "No eligible
    provisioning profiles found" and the kernel "AMFI: bailing out because of restricted entitlements".

The real app doesn't touch the group yet (G2a's store isn't built), so the probe stands in for it, signed the same way.

## 2. The update into it

**Why not the app's own updater end to end**: it has no switch for another feed, by design, and its TLS trust is
macOS's, so the 2026-10-15 proof's seam (`docs/notes/2026-10-15-update-path-proof.md`) needs a CA trusted in the System
keychain: on the Air that takes David's password, and on the M1 recent macOS asks for a person at the screen to change
admin trust settings (not tried). It also needs the production updater key to sign a test archive. Neither fits an
unattended run, so this proves the pieces G2b changes, on Catalina, with the shipped code:

- **The release gate**: `cmdr-vet-update` built for x86_64 from this tree and run on the Air (Catalina's
  Security.framework) passes the archive: "Cmdr's Developer ID build of 0.65.0, as the updater requires".
  `crates/cmdr-update-trust` is unchanged since v0.65.0, and since v0.59.0 only in its `Display` impls.
- **The install step**: published v0.64.0 x64 (asset digest checked against GitHub's) extracted under
  `~/cmdr-test/g2b/upd/`, launched once with scratch dirs (0.64.0, frontend up), then updated by a replay of the shipped
  install step: the real `extract_tarball`, `verify_release_bundle`, and `bundle_version` from `cmdr-update-trust`, then
  `sync_bundle` and its helpers copied verbatim from `installer.rs` at v0.65.0 (identical in v0.64.0). The sync copied
  `embedded.provisionprofile` and `Helpers/cmdr` in its last pass. Afterwards the installed copy said 0.65.0, passed
  `codesign --verify --deep --strict`, Gatekeeper said "Notarized Developer ID", and its profile matched the archive's
  byte for byte.
- **The relaunch**: the updated copy, on the same scratch data dir, ran as 0.65.0, logged "First launch of 0.65.0 (last
  launched: 0.64.0): FirstAfterUpdate", mounted its frontend, listed the home folder, stayed up, and stopped on SIGTERM,
  with no crash report.

**Every shipped updater copies a file the install lacks**: `sync_remaining` has existed since 0.8.0 (`190a637767`), and
0.7 and earlier replaced the whole bundle through the Tauri plugin, so the first release with a profile reaches every
install that can update at all.

**What stays unproven**: the network leg (manifest, redirect, download, minisign with the real key) and the app's own
relaunch waiter. G2b changes none of them: the archive is signed and served the way every release's is, and the relaunch
runs the same binary this proof launched.

## Finding: a same-length profile would never have been replaced

`sync_remaining` skipped any file outside the ordered phases whose installed copy had the same length, assuming the
phases had just written it. A regenerated profile is very likely the same length as the one it replaces (fixed-width
dates and UUID), so after a renewal, updated installs would have kept the old profile: its 2044 expiry, and its
certificate list. If the renewal came with a new certificate (due by 2031-03-03), the updated binary would be signed by
a certificate the kept profile doesn't list, and AMFI would kill it at every launch, so it couldn't update itself out of
that. Fixed: the pass now copies every file the ordered phases didn't write, always
(`an_update_replaces_a_same_length_profile_and_helper`, seen failing first). Because the fix ships in the first release
that carries a profile, every install that ever has a profile also has the fixed updater. That holds only while this fix
reaches `main` in the same release as the committed profile, or before it. A `Helpers/cmdr` of the same length was never
replaced either, so some installs may carry a stale helper from an earlier release; the first update with the fix heals
them.

## Also checked

- **The M1's break-glass signer** can't run the frontend (no GUI session) or x86_64 (no Rosetta), which shaped the
  launch gate (`scripts/macos-launch-check/DETAILS.md`).
- **Apple on expiry**: `docs/security.md` § When the certificate or the profile expires.
