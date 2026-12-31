//! Linux: the user's runtime folder, which `systemd-logind` makes at login.

use std::path::PathBuf;

use super::unix::if_only_we_can_write_in;
use crate::address::NoPlace;

/// `/run/user/<uid>`, where `$XDG_RUNTIME_DIR` points. A system without it has no short place: ❌ never `/tmp`,
/// where anybody could have made the folder first.
pub(crate) fn short_home() -> Result<Option<PathBuf>, NoPlace> {
    // SAFETY: a plain call with no arguments.
    let me = unsafe { libc::geteuid() };
    if_only_we_can_write_in(PathBuf::from(format!("/run/user/{me}")))
}
