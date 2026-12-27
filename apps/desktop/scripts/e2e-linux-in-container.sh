#!/usr/bin/env bash
# The Linux E2E run itself, inside the container: installs the Linux node_modules, launches the
# app, runs the Playwright suite, then the in-page menu group against a second launch.
# `e2e-linux.sh` starts it with `docker run`, never you: that script mounts the volumes, picks the
# fixtures, and sets the environment this one reads (`TAURI_BINARY`, `E2E_SHARD`, `E2E_GREP`,
# `E2E_REPEAT_EACH`, `E2E_STACK_DUMP_AFTER_SECS`, `CMDR_E2E_JSON_REPORT`). The working directory is
# `/app/apps/desktop`.
set -e

# Install dependencies if needed (node_modules is a Docker volume)
# Compare lockfile hash to detect changes since last install
LOCK_HASH=$(md5sum /app/pnpm-lock.yaml | cut -c1-32)
if [ ! -f "/app/node_modules/.linux-installed" ] || [ "$(cat /app/node_modules/.linux-installed)" != "$LOCK_HASH" ]; then
    echo "Installing Linux node_modules..."
    pnpm install --frozen-lockfile
    echo "$LOCK_HASH" > /app/node_modules/.linux-installed
fi

# No Playwright browser install: the fixture pins tauri mode, so no
# spec launches Chromium (test/e2e-linux/DETAILS.md).

SOCKET_PATH="/tmp/tauri-playwright.sock"

# Canonical "under E2E" marker. Soft test hooks (delays,
# diagnostic logging) gate on this. See docs/testing.md.
export CMDR_E2E_MODE=1

# Drive Ask Cmdr through the deterministic scripted fake LLM so
# ask-cmdr.spec.ts can assert send-and-render with no provider. Must
# be exported on the APP process (launched below), which reads it in
# commands/agent.rs resolve_agent_llm. The macOS harness sets the
# same flag on its app launch; keep them in sync.
export CMDR_E2E_ASK_CMDR_FAKE=1

# Hold the fake AI take of the "Tell me about this" card mid-stream until the
# spec releases it, so about-this-verdict.spec.ts can press Stop on a take
# still writing.
# The macOS harness sets the same value; keep them in sync.
export CMDR_E2E_ABOUT_VERDICT_PACE=0,held

# Pause a search cover walk before each directory read, so the live-walk
# specs (search-live, search-walk-handoff) have a window to watch results
# arrive in. They walk a directory CHAIN, so this is a per-level floor no
# parallelism can shorten. Cover walks only; background indexing is
# untouched. The macOS harness sets the same value; keep them in sync.
export CMDR_E2E_WALK_THROTTLE_MS=100

# Isolated data dir, shared by the app (writes settings.json there
# via the CMDR_DATA_DIR precedence) and the test runner (specs that
# assert on persisted state, for example
# viewer-wordwrap-persistence.spec.ts, read the same path). Without
# it, that spec throws at collection time and no test runs at all.
export CMDR_DATA_DIR="/tmp/cmdr-e2e-data"
mkdir -p "$CMDR_DATA_DIR"

# Pin the UI language before the app reads its settings: it resolves the
# language from the machine otherwise, so a container (or a runner) with a
# non-English locale would quietly rewrite every asserted string. The macOS
# harness pins the same value in desktop-svelte-e2e-playwright.go; keep them
# in sync. Its companion `-AppleLocale` launch args are macOS-only and have
# no meaning here: Linux has no NSUserDefaults.
npx tsx -e "import { pinUiLanguage } from \"./test/e2e-shared/pin-locale.js\"; pinUiLanguage(\"$CMDR_DATA_DIR\")"

# Create fixtures via the shared helper
export CMDR_E2E_START_PATH
CMDR_E2E_START_PATH=$(npx tsx -e "import { createFixtures } from \"./test/e2e-shared/fixtures.js\"; console.log(createFixtures())" | tail -1)
echo "Fixtures at: $CMDR_E2E_START_PATH"
# The home folder of the "Tell me about this" card: about-this.spec.ts builds its QA
# tree there (e2e-shared/about-fixtures.ts), with a fake Library of its own. The
# macOS harness sets the same, in e2e-playwright-app.go.
export CMDR_ABOUT_FIXTURE_HOME="$CMDR_E2E_START_PATH/about-this-qa/home"

# Launch the Tauri app in the background and wait for its socket. Runs
# twice: once for the suite, once more for the in-page menu group below.
launch_app() {
    # Remove the stale socket from the run before
    rm -f "$SOCKET_PATH"
    echo "Starting Tauri app..."
    "$TAURI_BINARY" &
    APP_PID=$!

    # Wait for the Unix socket to appear (timeout 30s)
    echo "Waiting for playwright socket at $SOCKET_PATH..."
    for i in $(seq 1 60); do
        [ -S "$SOCKET_PATH" ] && break
        if ! kill -0 $APP_PID 2>/dev/null; then
            echo "ERROR: Tauri app exited prematurely"
            exit 1
        fi
        sleep 0.5
    done
    if [ ! -S "$SOCKET_PATH" ]; then
        echo "ERROR: Socket did not appear within 30s"
        exit 1
    fi
    echo "Socket ready."
}
launch_app
# Escaped, so the trap reads APP_PID when it fires: the relaunch below moves it.
trap "kill \$APP_PID 2>/dev/null; wait \$APP_PID 2>/dev/null || true" EXIT

# Every app thread stack, into the host-mounted /e2e-stacks. Never fails
# the run: a dump is evidence, not a verdict. The argument names why it
# was taken and becomes the filename.
dump_app_stacks() {
    dump_file="/e2e-stacks/app-stacks-$1.txt"
    if kill -0 $APP_PID 2>/dev/null; then
        echo "Dumping every app thread stack ($1) to $dump_file"
        timeout 120 gdb -p $APP_PID -batch -ex "set pagination off" -ex "thread apply all bt" > "$dump_file" 2>&1 || true
    else
        echo "The app had already exited, so there is no stack to dump ($1)" > "$dump_file"
    fi
}

# A run still going this long is a runaway (a green slice in CI takes about
# 4 min of tests, the whole suite about 14), and the job timeout would end
# it before any on-failure step ran, so take a dump while the app is alive.
#
# gdb stops every app thread while it reads them, which could push a
# test in flight past its timeout. So this dump waits until the run is
# already lost: a test has failed its LAST attempt (the list reporter
# marks that line with a cross and "retry #1", since retries is 1). A
# slow run that is still passing never gets attached to, so the dump can
# never turn a pass into a failure.
PLAYWRIGHT_PROGRESS=/tmp/playwright-progress.log
: > "$PLAYWRIGHT_PROGRESS"
(
    sleep "${E2E_STACK_DUMP_AFTER_SECS:-900}"
    until grep -q "✘.*(retry #1)" "$PLAYWRIGHT_PROGRESS"; do sleep 15; done
    dump_app_stacks still-running
) &
DUMP_TIMER_PID=$!

# Run Playwright tests. We deliberately do NOT pass --reporter
# here — the config (`playwright.config.ts`) declares both
# `list` (for human-readable progress in the check output) and
# `json` (for `scripts/e2e-test-timings/`). Passing `--reporter=list`
# would override that pair and drop the json output.
set +e
if [ -n "${E2E_GREP:-}" ]; then
    npx playwright test \
        --config test/e2e-playwright/playwright.config.ts \
        --project tauri \
        --grep "$E2E_GREP" ${E2E_REPEAT_EACH:+--repeat-each "$E2E_REPEAT_EACH"} \
        ${E2E_SHARD:+--shard "$E2E_SHARD"} \
        2>&1 | tee "$PLAYWRIGHT_PROGRESS"
else
    npx playwright test \
        --config test/e2e-playwright/playwright.config.ts \
        --project tauri ${E2E_REPEAT_EACH:+--repeat-each "$E2E_REPEAT_EACH"} \
        ${E2E_SHARD:+--shard "$E2E_SHARD"} \
        2>&1 | tee "$PLAYWRIGHT_PROGRESS"
fi
playwright_status=${PIPESTATUS[0]}
set -e
kill $DUMP_TIMER_PID 2>/dev/null || true
# A green slice proves only its own tests, so this asks Playwright for the whole
# split and is red when a test sits in no slice, or this run left one out.
if [ "$playwright_status" -eq 0 ] && [ -n "${E2E_SHARD:-}" ] && [ -z "${E2E_GREP:-}${E2E_REPEAT_EACH:-}" ]; then
    npx tsx scripts/check-e2e-slices.ts "$E2E_SHARD" "$CMDR_E2E_JSON_REPORT" || playwright_status=1
fi
# The app is still running here, so a hang that failed tests is still
# in place to be read.
if [ "$playwright_status" -ne 0 ]; then
    dump_app_stacks after-failure
fi

# The in-page right-click menus (Windows draws them, Linux keeps native
# ones): one more launch with CMDR_E2E_CONTEXT_MENUS=inPage, which only a
# playwright-e2e build reads (src-tauri/src/platform/frontend.rs), and
# the @in-page-menus group against it. Their tests skip themselves on the
# first launch. On shard 1 only, and only when a grep asks for them.
in_page_status=0
run_in_page=1
case "${E2E_SHARD:-1/1}" in 1/*) ;; *) run_in_page=0 ;; esac
if [ -n "${E2E_GREP:-}" ] && ! printf "%s" "$E2E_GREP" | grep -q "in-page"; then run_in_page=0; fi
if [ "$run_in_page" = 1 ]; then
    echo "Relaunching the app with in-page right-click menus..."
    kill $APP_PID 2>/dev/null || true
    wait $APP_PID 2>/dev/null || true
    CMDR_E2E_CONTEXT_MENUS=inPage launch_app
    # Its own JSON report, so the first run report keeps every result it holds.
    if [ -n "${CMDR_E2E_JSON_REPORT:-}" ]; then
        export CMDR_E2E_JSON_REPORT="${CMDR_E2E_JSON_REPORT%.json}-in-page-menus.json"
    fi
    set +e
    npx playwright test \
        --config test/e2e-playwright/playwright.config.ts \
        --project tauri \
        --grep "@in-page-menus" \
        2>&1 | tee -a "$PLAYWRIGHT_PROGRESS"
    in_page_status=${PIPESTATUS[0]}
    set -e
    if [ "$in_page_status" -ne 0 ]; then
        dump_app_stacks after-in-page-menus-failure
    fi
fi
if [ "$playwright_status" -ne 0 ]; then
    exit "$playwright_status"
fi
exit "$in_page_status"
