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
    let _: fn(&std::fs::Metadata) -> Option<Stamp> = stamp;
}

/// Gives a file the OS's mark for downloaded ones, so opening a program from a server asks the same
/// questions as opening one from the web. Linux has no such mark, and answers `Ok`.
pub(super) use imp::mark_downloaded;

/// Keeps the OS from napping Cmdr until the answer is dropped: macOS's App Nap would stretch the second
/// after a save into minutes. Windows and Linux don't nap apps, so theirs holds nothing.
pub(super) use imp::{Awake, stay_awake};

/// What tells a file that was written from one that was only looked at, times counted from 1970. ❗ Not a write
/// through a shared memory mapping: `../DETAILS.md` § "What counts as a touch".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    file: (u64, u64),
    size: u64,
    modified: std::time::Duration,
    changed: std::time::Duration,
}

impl Stamp {
    /// Whether a write after `now` changes it: ❗ one within the same tick of the disk's clock wouldn't, so a file
    /// written in the last second before `now` doesn't count. HFS+ ticks once a second, others faster. ❗ `now` is
    /// from before the stamp was taken, or whatever took long in between would make a fresh file look old.
    pub(super) fn tells_later_writes(&self, now: std::time::Duration) -> bool {
        self.modified.max(self.changed) + std::time::Duration::from_secs(1) <= now
    }
}

/// `None` on Linux and Windows, where every touch is read: their watchers hear no clones, so there's nothing to
/// tell apart, and what they say of a file doesn't rule a write out.
pub(super) use imp::stamp;
