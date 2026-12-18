//! `FSMoveObjectToTrashSync`: CarbonCore's in-process trash, the fallback for a
//! cloud-drive item `trashItemAtURL` refused (cmdr-reports#164).
//!
//! ❗ Deprecated since macOS 10.8, and the ONE deprecated API this arm calls, on
//! purpose and only here. It's the only non-Finder route that does a real trash:
//! it lands in `~/.Trash`, de-duplicates the name (`… 22-41-14-004.txt`), writes
//! the Put Back record Finder reads, and the File Provider sends the item to the
//! provider's online recycle bin. DesktopServices runs in-process and does a plain
//! rename, so it never asks `fileproviderd` the per-app question `trashItemAtURL`
//! does, and it sends no Apple Event. It needs only the File Provider consent Cmdr
//! already needs to list the folder (a denied app gets `-5000`, `afpAccessDenied`).
//!
//! (verified on macOS 27.2.1 (26B131) with OneDrive 26.228.1122, a C probe and an
//! ad-hoc-signed app calling it on files other apps made and on an online-only
//! web-made file, then Finder's Put Back restoring one into OneDrive, 2026-12-17,
//! cmdr-reports#164 "Non-Finder routes".) Swift can't see the symbol; C and FFI can.
//!
//! The calls are resolved at run time (`carbon_calls`), so a macOS that drops them
//! turns this route off (`CarbonRefusal::Unavailable`) and the Finder route is
//! what's left (`finder.rs`). Regression anchor: `a_cloud_drive_permission_refusal_falls_back_to_carbon_core_then_finder_when_allowed`.

use std::ffi::{CString, c_int};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

/// `FSRef`: 80 opaque bytes (`Files.h`).
#[repr(C)]
struct FsRef {
    hidden: [u8; 80],
}

/// `kFSPathMakeRefDoNotFollowLeafSymlink`: a symlink names the LINK, as every
/// other trash in Cmdr does.
const FS_PATH_MAKE_REF_DO_NOT_FOLLOW_LEAF_SYMLINK: u32 = 0x01;
/// `kFSFileOperationDefaultOptions`.
const FS_FILE_OPERATION_DEFAULT_OPTIONS: u32 = 0;
/// `FSRefMakePath`'s buffer: `PATH_MAX` is 1024 on macOS, so this is roomy.
const MAX_PATH_BYTES: usize = 4096;

/// The three CarbonCore calls, resolved at RUN time (`dlsym`), ❌ never linked by
/// name: Apple has deprecated them since 10.8, and a symbol a future macOS drops
/// would stop a by-name-linked Cmdr from LAUNCHING (dyld refuses a missing
/// symbol). Resolved, a missing one only turns this route off.
///
/// The C signatures are CarbonCore's `Files.h` (`OSStatus` is `SInt32`,
/// `OptionBits` is `UInt32`, `Boolean` is `unsigned char`).
struct CarbonCalls {
    path_make_ref: PathMakeRef,
    move_to_trash: MoveToTrash,
    ref_make_path: RefMakePath,
}

/// `FSPathMakeRefWithOptions(path, options, ref, isDirectory)`.
type PathMakeRef = unsafe extern "C" fn(*const u8, u32, *mut FsRef, *mut u8) -> i32;
/// `FSMoveObjectToTrashSync(source, target, options)`.
type MoveToTrash = unsafe extern "C" fn(*const FsRef, *mut FsRef, u32) -> i32;
/// `FSRefMakePath(ref, path, maxPathSize)`.
type RefMakePath = unsafe extern "C" fn(*const FsRef, *mut u8, u32) -> i32;

// Links `CoreServices.framework` so `dlsym` finds CarbonCore in every process
// this crate runs in, test binaries included. No symbol is named here.
#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {}

/// The calls, looked up once per process; `None` once macOS no longer has one.
fn carbon_calls() -> Option<&'static CarbonCalls> {
    static CALLS: std::sync::OnceLock<Option<CarbonCalls>> = std::sync::OnceLock::new();
    CALLS
        .get_or_init(|| {
            let lookup = |name: &std::ffi::CStr| {
                // SAFETY: `name` is NUL-terminated; `RTLD_DEFAULT` searches every
                // loaded image and returns null when none exports it.
                let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
                (!symbol.is_null()).then_some(symbol)
            };
            let path_make_ref = lookup(c"FSPathMakeRefWithOptions")?;
            let move_to_trash = lookup(c"FSMoveObjectToTrashSync")?;
            let ref_make_path = lookup(c"FSRefMakePath")?;
            // SAFETY: each symbol is the CarbonCore function of that name, whose C
            // signature (`Files.h`) is the pointer type it's transmuted to.
            unsafe {
                Some(CarbonCalls {
                    path_make_ref: std::mem::transmute::<*mut std::ffi::c_void, PathMakeRef>(path_make_ref),
                    move_to_trash: std::mem::transmute::<*mut std::ffi::c_void, MoveToTrash>(move_to_trash),
                    ref_make_path: std::mem::transmute::<*mut std::ffi::c_void, RefMakePath>(ref_make_path),
                })
            }
        })
        .as_ref()
}

/// Why `FSMoveObjectToTrashSync` didn't take an item: its `OSStatus`, or a path
/// the C API can't be handed (an interior NUL, which no path the OS produced has).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CarbonRefusal {
    /// The `OSStatus` from resolving the path or from the move.
    Status(i32),
    /// The path holds a NUL byte.
    Unrepresentable,
    /// This macOS no longer exports the calls.
    Unavailable,
}

impl CarbonRefusal {
    /// The refusal's code, for the error-code chain a report reads.
    pub(super) fn code(self) -> String {
        match self {
            Self::Status(status) => format!("OSStatus {status}"),
            Self::Unrepresentable => "unrepresentable path".to_string(),
            Self::Unavailable => "FSMoveObjectToTrashSync unavailable".to_string(),
        }
    }
}

/// Moves `path` to its Trash through CarbonCore, returning the in-trash location
/// (`None` if the move landed but the path couldn't be read back).
pub(super) fn move_to_trash(path: &Path) -> Result<Option<PathBuf>, CarbonRefusal> {
    let calls = carbon_calls().ok_or(CarbonRefusal::Unavailable)?;
    let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| CarbonRefusal::Unrepresentable)?;
    let mut source = FsRef { hidden: [0; 80] };
    // SAFETY: `c_path` is NUL-terminated and outlives the call; `source` is a
    // writable `FSRef` on this stack; a null `is_directory` is documented as allowed.
    let status = unsafe {
        (calls.path_make_ref)(
            c_path.as_ptr().cast(),
            FS_PATH_MAKE_REF_DO_NOT_FOLLOW_LEAF_SYMLINK,
            &mut source,
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return Err(CarbonRefusal::Status(status));
    }
    let mut target = FsRef { hidden: [0; 80] };
    // SAFETY: `source` was filled by the successful call above; `target` is writable.
    let status = unsafe { (calls.move_to_trash)(&source, &mut target, FS_FILE_OPERATION_DEFAULT_OPTIONS) };
    if status != 0 {
        return Err(CarbonRefusal::Status(status));
    }
    let mut buffer = vec![0u8; MAX_PATH_BYTES];
    // SAFETY: `target` was filled by the successful move; `buffer` holds
    // `MAX_PATH_BYTES` writable bytes, the size passed.
    let status = unsafe {
        (calls.ref_make_path)(
            &target,
            buffer.as_mut_ptr(),
            u32::try_from(MAX_PATH_BYTES).expect("4096 fits a u32"),
        )
    };
    if status != 0 {
        return Ok(None);
    }
    let length = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    buffer.truncate(length);
    Ok(Some(PathBuf::from(std::ffi::OsString::from_vec(buffer))))
}

/// `IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES`, `IOPOL_SCOPE_THREAD`, and
/// `IOPOL_MATERIALIZE_DATALESS_FILES_ON` from `sys/resource.h` (verified against
/// the macOS 27 Command Line Tools SDK, 2026-12-17). The `libc` crate (0.2.191)
/// exports neither the constants nor the two calls.
const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: c_int = 3;
const IOPOL_SCOPE_THREAD: c_int = 1;
const IOPOL_MATERIALIZE_DATALESS_FILES_ON: c_int = 2;

// SAFETY: `sys/resource.h`'s two calls; both take plain ints and touch no memory of ours.
unsafe extern "C" {
    fn setiopolicy_np(iotype: c_int, scope: c_int, policy: c_int) -> c_int;
    fn getiopolicy_np(iotype: c_int, scope: c_int) -> c_int;
}

/// Lets this THREAD materialize dataless (online-only) files while it lives, and
/// puts the thread's previous policy back on drop.
///
/// A process launched from a shell that turned materialization off inherits it
/// (Claude Code's shell does, so a dev build would), and then a File Provider
/// folder answers `EDEADLK` and a folder trash `-8013`. Finder materializes before
/// it moves, and so does `FSMoveObjectToTrashSync` with this on. Thread scope, so
/// no other thread's I/O changes. Apple's TN3150 covers dataless files and `EDEADLK`.
pub(super) struct MaterializeDataless {
    previous: c_int,
}

impl MaterializeDataless {
    /// Turns materialization on for this thread.
    pub(super) fn on() -> Self {
        // SAFETY: plain-int syscalls (see the extern block).
        let previous = unsafe { getiopolicy_np(IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES, IOPOL_SCOPE_THREAD) };
        // SAFETY: as above. A failure leaves the thread's policy as it was, which
        // only costs the dataless case; the route then reports its own refusal.
        unsafe {
            setiopolicy_np(
                IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                IOPOL_SCOPE_THREAD,
                IOPOL_MATERIALIZE_DATALESS_FILES_ON,
            )
        };
        Self { previous }
    }
}

impl Drop for MaterializeDataless {
    fn drop(&mut self) {
        if self.previous < 0 {
            return;
        }
        // SAFETY: plain-int syscall restoring the value read in `on`.
        unsafe {
            setiopolicy_np(
                IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                IOPOL_SCOPE_THREAD,
                self.previous,
            )
        };
    }
}
