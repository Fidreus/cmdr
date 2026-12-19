//! The person's archive-extension edits, in force for one test.
//!
//! The suffix table is process-wide (`crate::archive_extensions`), and a test of a
//! route, a listing, or a write guard can only reach it through the global. A pure
//! table test builds its own `ArchiveExtensions` instead and never comes here.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::archive_format::{ArchiveExtensionOverrides, set_archive_extensions};

/// Serializes the tests that edit the table, for a runner that shares one process
/// between tests (`cargo test`); `nextest` gives each its own anyway.
static EDITING: Mutex<()> = Mutex::new(());

/// While this lives, `overrides` are in force; dropping it restores the built-in table.
pub struct ScopedArchiveExtensions {
    _editing: MutexGuard<'static, ()>,
}

impl ScopedArchiveExtensions {
    /// Puts `added` and `removed` (bare extensions, `ktmod`) in force until the guard drops.
    pub fn new(added: &[&str], removed: &[&str]) -> Self {
        let editing = EDITING.lock().unwrap_or_else(PoisonError::into_inner);
        set_archive_extensions(&ArchiveExtensionOverrides {
            added: added.iter().map(|x| (*x).to_owned()).collect(),
            removed: removed.iter().map(|x| (*x).to_owned()).collect(),
        });
        Self { _editing: editing }
    }
}

impl Drop for ScopedArchiveExtensions {
    fn drop(&mut self) {
        set_archive_extensions(&ArchiveExtensionOverrides::default());
    }
}
