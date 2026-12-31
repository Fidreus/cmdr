//! What differs per OS for the socket's address: the folder that a short one goes in
//! (`docs/guides/platform-seams.md`).

use std::path::PathBuf;

use super::NoPlace;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
mod imp;
#[cfg(unix)]
mod unix;

/// Every arm answers with this signature (`docs/guides/platform-seams.md` § The shape).
fn _signatures() {
    let _: fn() -> Result<Option<PathBuf>, NoPlace> = short_home;
}

/// The OS's own folder for this user, which nobody else can write in, so nobody can have put a socket or a
/// link there first. `None` where this system has none, `NotOurs` where it's open to somebody else.
///
/// ❗ Worked out from the user's id alone, ❌ never from the environment: the app and a command in some shell
/// don't share one.
pub(super) use imp::short_home;
