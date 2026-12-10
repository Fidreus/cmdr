// CMDR-PATCH: Change 3 in `CMDR-PATCH.md`. A dialog that macOS refused to make
// ends like a cancel (Change 2), so this is how a caller tells the two apart.

use std::sync::atomic::{AtomicBool, Ordering};

static PANEL_REFUSED: AtomicBool = AtomicBool::new(false);

/// Records that AppKit returned nil instead of an open or save panel.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn note_panel_refused() {
    PANEL_REFUSED.store(true, Ordering::Relaxed);
}

/// Whether a file dialog was refused since the last call, clearing the mark.
///
/// A dialog that answers `None` was either cancelled or never shown, because
/// AppKit returned nil for its panel. Call this right after a `None` to tell
/// which. Always `false` off macOS.
pub fn take_panel_refused() -> bool {
    PANEL_REFUSED.swap(false, Ordering::Relaxed)
}
