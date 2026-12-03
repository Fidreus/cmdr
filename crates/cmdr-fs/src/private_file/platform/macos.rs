//! macOS: mode `0600` AND an empty ACL, both handed to the one `openx_np(2)` call that creates
//! the file. Mode bits don't override an ACE, and a plain `open(2)` copies every inheritable entry
//! on the parent folder onto the new file, so an `allow read` there would reach the secret. The
//! empty ACL carries `ACL_FLAG_NO_INHERIT`, which tells the kernel to skip inheritance for this
//! create (XNU `kauth_acl_inherit`), so the file never holds another principal's entry, not even
//! for an instant. Stripping the entries after an ordinary create would leave a window in which
//! another account opens the file and keeps the descriptor.

use std::ffi::{CString, c_int, c_void};
use std::fs::File;
use std::io;
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Read and write for the owner, nothing for anyone else.
const OWNER_ONLY: libc::mode_t = 0o600;

/// `sys/acl.h`: the ACL flag that stops a create from inheriting the folder's entries.
const ACL_FLAG_NO_INHERIT: c_int = 1 << 17;
/// `sys/fcntl.h` `filesec_property_t`: the create mode, and the ACL (an `acl_t *`).
const FILESEC_MODE: c_int = 4;
const FILESEC_ACL: c_int = 5;

type AclT = *mut c_void;
type FilesecT = *mut c_void;

// libSystem; `libc` doesn't bind these.
unsafe extern "C" {
    fn acl_init(count: c_int) -> AclT;
    fn acl_free(obj: *mut c_void) -> c_int;
    fn acl_get_flagset_np(obj: *mut c_void, flagset: *mut *mut c_void) -> c_int;
    fn acl_add_flag_np(flagset: *mut c_void, flag: c_int) -> c_int;
    fn filesec_init() -> FilesecT;
    fn filesec_free(fsec: FilesecT);
    fn filesec_set_property(fsec: FilesecT, property: c_int, value: *const c_void) -> c_int;
    fn openx_np(path: *const libc::c_char, flags: c_int, fsec: FilesecT) -> c_int;
}

/// An `acl_t`, freed on drop.
struct Acl(AclT);

impl Drop for Acl {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `acl_init` and is freed only here.
        unsafe { acl_free(self.0) };
    }
}

/// A `filesec_t`, freed on drop. It copies what it's given, so it doesn't borrow the `Acl`.
struct Filesec(FilesecT);

impl Drop for Filesec {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `filesec_init` and is freed only here.
        unsafe { filesec_free(self.0) };
    }
}

/// Fails with the `errno` the last call set when `failed`.
fn check(failed: bool) -> io::Result<()> {
    if failed {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// What a private file is created with: mode `0600` and an empty, non-inheriting ACL.
fn private_filesec() -> io::Result<Filesec> {
    // SAFETY: `acl_init` takes a count and returns an owned ACL or null.
    let acl = unsafe { acl_init(0) };
    check(acl.is_null())?;
    let acl = Acl(acl);
    let mut flags: *mut c_void = std::ptr::null_mut();
    // SAFETY: `acl.0` is a live ACL; `flags` receives a pointer into it, used before it's freed.
    check(unsafe { acl_get_flagset_np(acl.0, &raw mut flags) } != 0)?;
    // SAFETY: `flags` was just set by `acl_get_flagset_np` and `acl` is still alive.
    check(unsafe { acl_add_flag_np(flags, ACL_FLAG_NO_INHERIT) } != 0)?;

    // SAFETY: `filesec_init` takes nothing and returns an owned filesec or null.
    let fsec = unsafe { filesec_init() };
    check(fsec.is_null())?;
    let fsec = Filesec(fsec);
    let mode = OWNER_ONLY;
    // SAFETY: `fsec.0` is live; `FILESEC_MODE` reads a `mode_t` through the pointer and copies it.
    check(unsafe { filesec_set_property(fsec.0, FILESEC_MODE, (&raw const mode).cast()) } != 0)?;
    // SAFETY: `FILESEC_ACL` reads an `acl_t` through the pointer and copies the ACL it names.
    check(unsafe { filesec_set_property(fsec.0, FILESEC_ACL, (&raw const acl.0).cast()) } != 0)?;
    Ok(fsec)
}

/// An `O_EXCL` create at mode `0600` with an empty ACL that inherits nothing. `O_EXCL` also
/// refuses a link at the name, dangling or not.
pub(crate) fn create_new(path: &Path) -> io::Result<File> {
    let fsec = private_filesec()?;
    let c_path = CString::new(path.as_os_str().as_bytes())?;
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC;
    // SAFETY: `c_path` is a NUL-terminated path and `fsec.0` a live filesec, both outliving the call.
    let fd = unsafe { openx_np(c_path.as_ptr(), flags, fsec.0) };
    check(fd < 0)?;
    // SAFETY: `fd` is a descriptor `openx_np` just opened, owned by nothing else.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Owner-only by mode and carrying no ACL entry, since an `allow` entry for another
/// principal opens the file whatever its mode.
pub(crate) fn is_private_to_current_user(path: &Path) -> io::Result<bool> {
    if !super::unix::is_owner_only_by_mode(path)? {
        return Ok(false);
    }
    Ok(exacl::getfacl(path, exacl::AclOption::SYMLINK_ACL)?.is_empty())
}
