//! macOS: the user's folder under `/var/folders`, which the system makes for each user.

use std::ffi::{CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::unix::if_only_we_can_write_in;
use crate::address::NoPlace;

/// `/var/folders/<two letters>/<a user's id, scrambled>/0`, about 50 bytes whatever the account's name.
/// ❌ Not its neighbor `T` (`$TMPDIR`), which the system clears of what nobody touched for three days.
pub(crate) fn short_home() -> Result<Option<PathBuf>, NoPlace> {
    let mut buffer = [0u8; libc::PATH_MAX as usize];
    // SAFETY: `buffer` is writable for the length given, and `confstr` ends what it writes there with a NUL.
    let needs = unsafe { libc::confstr(libc::_CS_DARWIN_USER_DIR, buffer.as_mut_ptr().cast(), buffer.len()) };
    if needs == 0 || needs > buffer.len() {
        return Ok(None);
    }
    let Ok(path) = CStr::from_bytes_until_nul(&buffer) else {
        return Ok(None);
    };
    if_only_we_can_write_in(PathBuf::from(OsStr::from_bytes(path.to_bytes())))
}
