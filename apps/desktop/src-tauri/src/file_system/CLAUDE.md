# File system module

The app's side of files. The engines are crates: drives, mounts, and watches `crates/cmdr-drives`, listing `crates/cmdr-listing`, writes
`crates/cmdr-operations`, and opening, tagging, and cloud actions `crates/cmdr-file-tools` (re-exported here by name).

## Module map

- `volume/`: the volume types under the app's name for them, and unlocking a password-locked one.
- `tool_wiring/`: the app's side of the file tools. ❌ Name `state_recovery` for them only in its `state_files.rs`.
- `mod.rs` is a facade: it re-exports downward.

## Gotchas

- **Reach the volume manager at `volume_registry::get_volume_manager()`; ❌ never re-export it here**: that ties
  everything below back into one circle. `crates/cmdr-volumes/src/registry/CLAUDE.md`.
- **Transient scratch hides on the listing READ path only** (`CachedListing::rows`): a watcher-side skip strands an
  entry forever. Cmdr's own (`.cmdr-tmp-*`) hides by OWNERSHIP, others' (`.sb-`) by NAME. § "Hiding transient scratch".
- **The rules of a listing's watch** are `crates/cmdr-drives/src/watcher/CLAUDE.md`.

Read `DETAILS.md` before non-trivial work here: scratch and the file tools' wiring.
