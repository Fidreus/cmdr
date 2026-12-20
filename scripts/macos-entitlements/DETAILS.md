# macOS entitlements check: details

Why the release app carries entitlements at all, and what they're for: `docs/security.md` § Entitlements. The profile
and its renewal: `docs/guides/releasing.md` § The provisioning profile.

## What each check stops

- **Exactly the three keys on the app**: a key missing means the grant store can't open its keychain group; a key added
  is a hardened-runtime hole nobody reviewed; a wider `keychain-access-groups` (the profile allows `83H6YAQMNP.*`) would
  let the app reach items it has no business reaching. Values compare exactly, arrays in order. The holes that must
  never come back are listed in `docs/security.md` § Entitlements.
- **None on `Contents/Helpers/cmdr`**: anything that can drive `cmdr` (every agent with a shell) must never read or
  write the grant store. `codesign` signs the helper in its own step before the bundler copies it in, and the bundler
  doesn't re-sign a `files` entry with the app's entitlements (verified on Tauri CLI 2.13.1 with a local release bundle,
  2026-12-20), but that's the bundler's behavior to keep, not ours, so the check holds it.
- **No restricted key on any other nested executable**: every Mach-O under `Contents/` but `MacOS/Cmdr` is read, so a
  framework, an `externalBin` sidecar, or a second `[[bin]]` that Tauri re-signs with the release plist fails the
  release (it would hold the grants group, and with no profile of its own AMFI would kill it at spawn). Restricted means
  `keychain-access-groups`, `com.apple.application-identifier`, or any `com.apple.developer.*`; the Finder extension's
  sandbox keys pass. A dylib can't carry entitlements at all (`codesign --entitlements` drops them for one, verified
  2026-12-20), so in practice the rule bites executables. An unsigned Mach-O fails the walk (`codesign -d` errors).
- **The embedded profile is the committed one, byte for byte**: what was reviewed is what ships.
- **The profile lists the signing certificate**: AMFI refuses an app signed by a certificate its profile doesn't list.
  The signing certificate is read from the signed app itself (`codesign --extract-certificates`, the leaf), not from the
  keychain, so it's the one that actually signed.
- **180+ days left**: AMFI refuses to launch an app whose profile has expired, installed copies included. It's the last
  line of defense: a copy that doesn't update inside those 180 days stops launching, so the profile is meant to be
  regenerated years ahead (`docs/security.md` § When the certificate or the profile expires).
- **The certificate's expiry, as a warning only**: a timestamped app outlives its certificate (`docs/security.md` § When
  the certificate or the profile expires), so nobody's copy is at stake, but the next release needs a renewed
  certificate and a profile listing it. Read from the leaf `codesign` extracts, 180 days ahead.
- **The profile covers the three keys** (strings exact or by a trailing `*`, as AMFI matches them): a profile
  regenerated for another App ID or without the group would pass the other checks and still get the app killed.

## What it doesn't check

- **Apple's signature on the profile**: AMFI checks it at launch. The tool decodes the CMS envelope only to read the
  plist, and the file it reads is the committed, reviewed one.
- **That the app launches**: the next step does (`scripts/macos-launch-check/CLAUDE.md`), since only exec shows AMFI's
  verdict. The keychain round trip and the forgery refusals were proved on signed local bundles, on macOS 27.2.1
  (`docs/notes/agent-access/unforgeable-grants-macos.md` § Closing the untested half) and on 10.15.8
  (`docs/notes/2026-12-20-g2b-catalina-and-update-proof.md`); G12 of `docs/specs/agent-grants-plan.md` repeats it with
  the real store.
- **The Finder extension**: it carries its own sandbox entitlements and no profile, signed by
  `finder-extension/build.sh`.
