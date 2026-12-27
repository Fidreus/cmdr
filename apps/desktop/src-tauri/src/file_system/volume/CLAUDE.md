# Volume abstraction

What the app still has to know about a volume. Every operation goes through a `Volume`, **relative to its root**.

## Module map

- `mod.rs` re-exports all of `cmdr_fs::volume`; the trait is `crates/cmdr-fs/src/volume/mod.rs`.
- `unlock.rs`: a password for whatever locked container a sent path leads into.
- `backends/` (own `CLAUDE.md`), `friendly_error/` (in `cmdr-fs`). Registering a mount, eject, and the
  index stop/start gate: `crates/cmdr-drives/`.

## Must-knows

- **The registry is `cmdr-volumes`'** (`resolve`, mount roots, arrivals), reached at
  `volume_registry::get_volume_manager()`: read `crates/cmdr-volumes/src/registry/CLAUDE.md` first. ❌ Never re-export it here.
- **Cross-volume copy flows only through `open_read_stream` / `write_from_stream`, chunk by chunk**, ❌ never draining
  a `VolumeReadStream` or collecting a remote file into a `Vec<u8>`. Every mutation must call `notify_mutation`,
  `write_from_stream` included: its default is a no-op and SMB/MTP events are lossy, so skipping it strands the pane.
- **Generated streams use `StreamLength::Unknown`, never `Known(0)`; unopted backends refuse before I/O.**
- **Capability flags default conservative** (`Err(NotSupported)` / `false`), so a backend opts in; several break
  silently when answered wrong (`is_writable` is button state). `capabilities()` is a pure fold, ❌ never overridden.
- **Two more rules each own a `DETAILS.md` section; read it before touching that area**: a row a pane sees that no
  volume holds is a `ListingOverlay`, ❌ never a `Volume` impl (§ Architecture), and a path from the UI is anchored by
  its CALLER, ❌ never the backend (§ Path handling gotchas).

Every rule above owns a `DETAILS.md` section carrying its rationale and edge cases. Read the one you're touching, and
the rest before any non-trivial work here: editing, planning, reorganizing, or advising.
