# Generated write sequences (`fuzzing/`)

The harness behind getcmdr/cmdr#881: a volume pair of `InMemoryVolume`s, each playing a real backend, driven by the
write engine. Behind `feature = "fuzzing"` (implies `testing` and `tokio/test-util`); the crate's self dev-dependency
turns it on, so clippy and nextest cover it.

## Module map

`personality.rs` (`Backend::row`, the one capability table; `Personality::normalize`; `Pair`; the wrapper stack),
`scripted_volume.rs` (`ScriptedVolume`, the outermost layer, and the shared `CallTrace`). Bit layout, table sources, and
why: `DETAILS.md`.

## Must-knows

- **Every personality comes from `Backend::row`.** ❌ Never set an `InMemoryVolume` knob on a side outside
  `Personality::store`: a combination no backend presents yields findings that aren't bugs. A row changes only with the
  backend crate's `volume_impl.rs`, cited on the row.
- **The stack is `ScriptedVolume` over (`OutageVolume::forwarding` over) the store**, built by `Personality::stack`. The
  engine gets `SideStack::volume`; seeding and snapshots read `SideStack::store`.
- **`ScriptedVolume` is a full forward with `traced by`**: every async call is traced once, at call time, with its
  thread; sync getters aren't. ❌ Don't hand-write a forwarding method there: the full forward is what keeps every
  answer the inner volume's.
- **Pair rules**: never two Local sides, never a same-volume Local side (`Pair::normalize` turns that side into SMB).
- **No `local_path`, no `supports_local_fs_access`** on any side: the first would hand the pair to the local engine, the
  second would run a zip edit on a host path.
- **❌ No `std` clock, thread pool, or random name in the harness**: the same input must make the same calls.
