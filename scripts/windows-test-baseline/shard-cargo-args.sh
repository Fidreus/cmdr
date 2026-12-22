#!/usr/bin/env bash
# Prints the cargo arguments that build one shard of the Windows CI test run (`windows-lane.yml`'s
# `tests` job, and `ci-upkeep.yml`'s job that warms its cache), one per line. Git Bash, from the repo
# root, after `scripts/check` was built there. `docs/tooling/ci.md` § Windows lane.
#
#   app      the app crate alone
#   crates   every other member
#
# ❗ Both edit the app's `Cargo.toml` in the throwaway checkout, so they only run in CI. Each marks the
# app's executable as having no tests: true, and its test build is a second link of the whole app that
# only CI's macOS lane has a use for. `crates` marks the app's library too. Cargo then has nothing of the app to build, yet the app stays selected, so every
# crate resolves the features it has in the whole-workspace lanes (and in the cached build). With
# `--exclude cmdr`, 200 dependencies would build again, with fewer features than anyone ships.
#
# `--tests` leaves the examples out: no test needs one, and clippy compiles them.
set -euo pipefail

shard="${1:-}"
manifest=apps/desktop/src-tauri/Cargo.toml
# Captured first, so a failing check runner stops this script.
printed="$(./scripts/check/check.exe --print-host-cargo-args | tr -d '\r')"
mapfile -t host <<<"$printed"

# Marks one of the app's targets, by name, as having no tests.
mark_no_tests() {
  after_name() { grep -A1 "^name = \"$1\"\$" "$manifest" | tail -1; }
  if [ "$(after_name "$1")" != "test = false" ]; then sed -i "s/^name = \"$1\"\$/&\ntest = false/" "$manifest"; fi
  if [ "$(after_name "$1")" != "test = false" ]; then
    echo "::error::Couldn't mark the app's $1 target as having no tests in $manifest." >&2
    exit 1
  fi
}

case "$shard" in
  app | crates)
    if [ -z "${CI:-}" ]; then
      echo "The shards edit $manifest, so they only run in CI." >&2
      exit 1
    fi
    mark_no_tests Cmdr
    ;;
esac

case "$shard" in
  app)
    # The host lanes' features, on the app alone.
    args=(--package cmdr)
    for i in "${!host[@]}"; do
      if [ "${host[$i]}" = --features ]; then args+=(--features "${host[$((i + 1))]}"); fi
    done
    ;;
  crates)
    args=("${host[@]}")
    mark_no_tests cmdr_lib
    ;;
  *)
    echo "usage: shard-cargo-args.sh app|crates" >&2
    exit 2
    ;;
esac
printf '%s\n' "${args[@]}" --tests
