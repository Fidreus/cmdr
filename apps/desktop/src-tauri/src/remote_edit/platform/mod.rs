//! What editing servers' files asks of each OS: the mark for a downloaded file, and not being slowed
//! down in the background. A platform seam (`docs/guides/platform-seams.md`).

use std::io;
use std::path::Path;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
mod imp;

/// Every arm answers with these signatures (`docs/guides/platform-seams.md` § The shape).
fn _signatures() {
    let _: fn(&Path) -> io::Result<()> = mark_downloaded;
    let _: fn() -> Awake = stay_awake;
}

/// Gives a file the OS's mark for downloaded ones, so opening a program from a server asks the same
/// questions as opening one from the web. Linux has no such mark, and answers `Ok`.
pub(super) use imp::mark_downloaded;

/// Keeps the OS from napping Cmdr until the answer is dropped: macOS's App Nap would stretch the second
/// after a save into minutes. Windows and Linux don't nap apps, so theirs holds nothing.
pub(super) use imp::{Awake, stay_awake};
