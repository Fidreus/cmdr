# macOS launch check: details

Why a release's app carries entitlements and a profile at all: `docs/security.md` § Entitlements. The release flow
around this step: `docs/guides/releasing.md` § How a release build is split.

## What each verdict means

- **The control failed, "can't prove launch safety here"**: a copy of the app with `Contents/embedded.provisionprofile`
  deleted launched (or ended some way other than SIGKILL). AMFI would have killed it on any Mac users have, so this
  runner doesn't enforce the profile check (SIP off on a VM image is the likely cause), and a pass here would mean
  nothing. `docs/guides/releasing.md` § Skipping the launch gate says what to do. An app with no profile at all can't
  have a control: the tool says so, and `-control=false` is only for a build without the release entitlements.
- **Gatekeeper's source isn't "Notarized Developer ID"**: read from `spctl --assess --raw`'s plist
  (`assessment:authority:source`), since `spctl` also exits 0 with "assessments disabled", which checks nothing.
- **Ended on its own, SIGKILL (shell exit 137), within a second**: AMFI refused the launch. With the release keys that
  means the profile is missing, expired, doesn't list the signing certificate, or doesn't allow an entitlement. The
  failure output includes AMFI's own lines from the unified log (`-413 "No matching profile found"` and the like). Every
  Mac would refuse that bundle the same way, an updated copy included.
- **Ended on its own, anything else**: a crash or exit during startup. The app's stdout and stderr and the last 60 lines
  of its `cmdr.log` follow the error.
- **No frontend line within 90 s**: the backend runs but the webview never ran our bundle. A frontend line is any line
  whose log target is `FE:<category>` (`docs/tooling/logging.md` § Log format), parsed by field, never matched against
  message text. Without a GUI session WebKit draws nothing, so the frontend never starts (see below).
- **Not stopped 10 s after SIGTERM**, or stopped by any other signal or a non-zero code: a teardown that hangs or
  crashes. The process group is killed either way, so nothing outlives the check.
- **A new `Cmdr-*` crash report** in `~/Library/Logs/DiagnosticReports` naming the run's pid fails it too. The pid
  matters: the control's AMFI kill writes a report of its own a moment later. A LaunchDaemon user's reports land in
  `/Library/Logs/DiagnosticReports`, so on the M1 only the exit status catches a crash.

## Decisions

- **The updater archive, not the DMG**: it's what an update installs, so it's the bundle whose failure strands people,
  and the DMG's app is a copy of the same bundle (the M1's DMG step checks that copy's signature and ticket).
- **Exec, not `open`**: exec gives the exit status, which is where AMFI's verdict shows, and passes the scratch env vars
  (`open --env` doesn't exist on every macOS the pipeline might run). AMFI judges an exec the same either way.
- **SIGTERM is the stop**: Cmdr has no SIGTERM handler, so SIGTERM ends it at once, which counts as clean. A polite quit
  (⌘Q's path through the quit gate) needs Apple Events, which TCC may hold for a consent nobody can give on a runner, or
  the agent socket, whose admission depends on settings. What this proves is that the app starts and stays healthy until
  stopped; the quit gate has its own tests.
- **After "Remove the signing material"**: launching runs the app's own code, every crate included, so nothing secret
  may be on the runner by then. The upload step's token is in that step's env only.

## Where it runs and what it can see

- **Hosted `macos-26`**: arm64 with Rosetta (the image runs `install-rosetta.sh`), and a GUI session, so every slice
  launches with the frontend check.
- **The M1's signer runner** (`cmdr-signer`, a LaunchDaemon with nobody logged in, break-glass only): no WindowServer
  connection and no Rosetta. Verified 2026-12-20 with published v0.65.0 aarch64 run as `cmdr-signer` from a root shell:
  the backend ran 90 s and stopped on SIGTERM, but the frontend never logged and the backend's 10 s show-the-window
  fallback fired. So the workflow passes `-frontend=false` there and skips x86_64 with a warning.

## Verified runs (2026-12-20)

- Published v0.65.0 aarch64 on macOS 27.2.1: passes.
- A pipeline-shaped, notarized x86_64 build with the release keys and profile, extracted from its updater archive, on
  macOS 27.2.1 under Rosetta: passes.
- The same bundle with `Contents/embedded.provisionprofile` deleted (`-notarized=false`, since the seal breaks): fails
  in 0 s with SIGKILL, exit 137, and AMFI's `-413 "No matching profile found"` in the output. That's now the control
  every run starts with, and it passed on the laptop (SIP on) before the real x86_64 launch passed.
- The Catalina launch of that build: `docs/notes/2026-12-20-g2b-catalina-and-update-proof.md`.

## What it doesn't prove

- **The bundle after an in-place update**: the gate launches a fresh extract. What the updater writes into an installed
  copy is held by `installer_tests.rs` (`every_file_of_a_full_bundle_is_replaced`) and was replayed on Catalina once
  (`docs/notes/2026-12-20-g2b-catalina-and-update-proof.md`).
- **An old macOS**: runners are macOS 26. Catalina, the floor, is proved by hand per release on the Catalina test Mac
  (`docs/guides/releasing.md` § Pre-release smoke test on old macOS), and once for the release keys in the note above.
- **A launch from quarantine**: the archive is extracted without a quarantine flag, so Gatekeeper's first-launch prompt
  doesn't run; `spctl --assess` stands in for it.
- **That the window paints**: on a runner nothing checks pixels. A frontend line means our bundle parsed and ran.
