//! Builds both sides' [`SyncTree`](crate::model::SyncTree)s at once, over any two
//! volumes. Host-only (`cmdr_host`): it drives `cmdr_fs`'s `Volume` listings on the
//! host's runtime.
//!
//! The contract (S2):
//!
//! - Both trees walk concurrently (`join!`), each with bounded concurrent listings
//!   (`max_concurrent_scan_listings`), stop and progress through `ScanBoundary`,
//!   and every listing under a `cmdr_fs::deadline`, ❌ never `tokio::time::timeout`
//!   (it wedges MTP). Spawn and read the clock through `cmdr_fs::rt`.
//! - Each listing lands as ONE `SyncTreeBuilder::add_children` call; a failed one
//!   is `mark_unreadable`, and the walk goes on (the dialog reports it).
//! - A symlink is a leaf, never followed; `Descent` guards against loops (Samba
//!   shows symlinks as folders).
//! - OS junk and `._` sidecars stay out (`OsJunkFiles`, `apple_double`); hidden
//!   entries per `CompareOptions::include_hidden`; Subfolders off reads only the
//!   two roots.
//! - Reads only entries' names, kinds, sizes, and modification times: a `SyncNode`,
//!   ❌ never a `FileEntry` per node.
