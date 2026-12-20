# macOS launch check

The release pipeline's launch gate (`release-pipeline.yml`, "Launch the app the release ships", in each `sign` job): it
extracts the updater archive the job is about to upload and launches each slice of its `Cmdr.app`. First a control: a
copy with its provisioning profile removed must be killed at launch, or the runner doesn't enforce AMFI and the check
fails as "can't prove launch safety here". Then the release fails unless the app passes
`codesign --verify --deep --strict`, `stapler validate`, and Gatekeeper with source "Notarized Developer ID", stays up
20 s, logs a frontend line, and stops cleanly on SIGTERM. The signature checks before it
(`scripts/macos-entitlements/CLAUDE.md`) can't see what AMFI decides at exec, and an app AMFI kills at launch can't
update itself to a fix. A known false failure can be skipped for one tag: `docs/guides/releasing.md` § Skipping the
launch gate.

## Module map

- `judge.go`: every verdict as a pure function (how the app ended, whether the log has a frontend line, new crash
  reports). `main.go`: the CLI, the notarization checks, and the launch with scratch dirs. `repo_test.go`: the workflow
  still runs it, after the signing material is gone and before the upload.

## Must-knows

- **Stdlib only**: it runs in the `sign` job, which takes no third-party code.
- **Scratch everything**: `CMDR_DATA_DIR`, `CMDR_CACHE_DIR`, `CMDR_LOG_DIR`, and `CMDR_INSTANCE_ID=launch-check`, so a
  run never touches an installed Cmdr's data dirs, Keychain items, or socket, and sends no update check or analytics.
  WebKit's storage and `NSUserDefaults` are keyed by bundle id, so a run by hand may share those (unverified).
- **The frontend check needs a GUI session.** Hosted macOS runners have one; the M1's signer runs with nobody logged in,
  so the workflow passes `-frontend=false` there, and skips the x86_64 slice for want of Rosetta, with a warning.
- **Run it on a local bundle** before trusting a signing change: `go run . -app <Cmdr.app> [-arch x86_64|arm64]`. A
  window shows for about 20 s.
- ❗ **A launched copy registers its Finder extension**, and `pluginkit` may then pick it over the installed Cmdr's
  (seen 2026-12-20 on macOS 27.2.1). Afterwards: `pluginkit -r <copy>/Contents/PlugIns/CmdrFinderExtension.appex`,
  `lsregister -u <copy>`, then check `pluginkit -mAvvv -D -i com.veszelovszki.cmdr.finder-extension` lists only
  `/Applications`.

What a failure means, the verified runs, and what it doesn't prove: `DETAILS.md`.
