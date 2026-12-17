//! What "Change attributes" offers on a macOS or Linux path: the mount's raw fs type and its
//! read-only flag, through `crate::attributes::model_for`.

use std::path::Path;

use cmdr_fs::metadata::AttributeModelAnswer;
#[cfg(target_os = "linux")]
use cmdr_fs::metadata::AttributesUnavailable;

use crate::attributes::{HostOs, model_for};

#[cfg(target_os = "macos")]
const THIS_OS: HostOs = HostOs::MacOs;
#[cfg(target_os = "linux")]
const THIS_OS: HostOs = HostOs::Linux;

/// One mount probe for the type, one `statvfs` for the read-only flag. Blocking.
pub(super) fn model_at(path: &Path) -> AttributeModelAnswer {
    let raw_type = crate::filesystem_kind::detect_filesystem_for_path(path).raw_type;
    let answer = model_for(raw_type.as_deref(), mounted_read_only(path), THIS_OS);
    // The Linux write goes through `/proc/self/fd` (`cmdr_fs::metadata`'s Linux arm); a bare
    // container without `/proc` has no safe way in.
    #[cfg(target_os = "linux")]
    if matches!(answer, AttributeModelAnswer::Available(_)) && !Path::new("/proc/self/fd").is_dir() {
        return AttributeModelAnswer::Unavailable(AttributesUnavailable::NotSupportedHere);
    }
    answer
}

/// Whether the mount holding `path` is read-only (`ST_RDONLY`: a mounted disk image, the
/// sealed system volume). `false` when `statvfs` can't tell: each write then meets the
/// refusal itself, a counted skip.
fn mounted_read_only(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c_path` is NUL-terminated and outlives the call; `stat` is a correctly typed
    // out-buffer the kernel fills on success.
    if unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: `statvfs` returned 0, so it initialized `stat`.
    let stat = unsafe { stat.assume_init() };
    #[allow(
        clippy::useless_conversion,
        reason = "`f_flag` is a `c_ulong` whose width differs by target"
    )]
    let flags = u64::from(stat.f_flag);
    flags & libc::ST_RDONLY != 0
}
