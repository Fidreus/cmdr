# macOS entitlements check

What the release pipeline reads off a signed `Cmdr.app`'s signature before it ships (`release-pipeline.yml`, "Check the
app's entitlements and provisioning profile", in each `sign` job): the app holds exactly the three keys of
`apps/desktop/src-tauri/Entitlements.release.plist`, `Contents/Helpers/cmdr` holds none, no other nested executable
holds a restricted key, the bundle embeds the committed `macos/embedded.provisionprofile`, and that profile lists the
signing certificate (by SHA-1) and has 180+ days left. A miss fails the release, never the users: AMFI kills an app at
launch whose entitlements its profile doesn't cover. It also warns (never fails) once the signing certificate is under
180 days from expiry. The next step launches the app (`scripts/macos-launch-check/CLAUDE.md`).

## Module map

- `nested.go`: the walk over every Mach-O under `Contents/` but the app's own executable, and the restricted-key rule.
  `checks.go`: the three keys (the spec), the profile decode (CMS content, no signature check), and every judgement as a
  pure function. `plist.go`: an XML plist decoder. `main.go`: the CLI, which shells out to `codesign` (macOS only).
- `repo_test.go`: holds the real tree to the spec: the release plist IS the three keys, `Entitlements.plist` stays an
  empty dict, `tauri.macos.conf.json` names it and embeds no profile, and the workflow's overlay and check step exist.

## Must-knows

- **Stdlib only**: it runs in the `sign` job, which takes no third-party code.
- **The three keys live in `wantAppEntitlements` AND the release plist**; `TestReleasePlistIsTheSpec` keeps them equal.
  Changing one means changing both, plus `docs/security.md` § Entitlements.
- ❌ Never add the keys to `Entitlements.plist`: every dev and E2E bundle signs with it and has no profile, so AMFI
  would kill them at launch (exit 137).
- **Run it on a local signed bundle** to check one before a release:
  `go run . -app <Cmdr.app> -profile ../../apps/desktop/src-tauri/macos/embedded.provisionprofile`.

More, including what it deliberately doesn't check: `DETAILS.md`.
