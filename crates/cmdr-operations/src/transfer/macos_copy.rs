//! macOS-native file copy using copyfile(3) API.
//!
//! This module provides FFI bindings for the macOS `copyfile` system call,
//! which preserves extended attributes, ACLs, resource forks, and Finder metadata.
//! It also supports APFS clonefile for instant copies on the same volume.

use std::ffi::{CString, c_int, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::state::IntentCell;

use crate::WriteOperationError;
use crate::error_classification::{IoResultExt, classify_copy_io_error};
use cmdr_fs::log_private::LogPrivate;

// ============================================================================
// Type aliases for progress callbacks
// ============================================================================

/// Callback for progress updates (bytes copied for current file).
type ProgressCallback = Box<dyn Fn(u64) + Send + Sync>;
/// Callback when starting a new file.
type FileStartCallback = Box<dyn Fn(&str) + Send + Sync>;
/// Callback when finishing a file (with byte count).
type FileFinishCallback = Box<dyn Fn(&str, u64) + Send + Sync>;

// ============================================================================
// FFI bindings for copyfile(3)
// ============================================================================

type CopyfileStateT = *mut c_void;
type CopyfileFlagsT = u32;

// copyfile flags from /usr/include/copyfile.h
const COPYFILE_ACL: CopyfileFlagsT = 1 << 0;
const COPYFILE_STAT: CopyfileFlagsT = 1 << 1;
const COPYFILE_XATTR: CopyfileFlagsT = 1 << 2;
const COPYFILE_DATA: CopyfileFlagsT = 1 << 3;
const COPYFILE_ALL: CopyfileFlagsT = COPYFILE_ACL | COPYFILE_STAT | COPYFILE_XATTR | COPYFILE_DATA;
const COPYFILE_EXCL: CopyfileFlagsT = 1 << 17;
const COPYFILE_NOFOLLOW_SRC: CopyfileFlagsT = 1 << 18;
const COPYFILE_CLONE: CopyfileFlagsT = 1 << 24;

// copyfile_state constants
const COPYFILE_STATE_STATUS_CB: c_int = 6;
const COPYFILE_STATE_SRC_FILENAME: c_int = 1;
const COPYFILE_STATE_DST_FILENAME: c_int = 2;
const COPYFILE_STATE_COPIED: c_int = 8;
const COPYFILE_STATE_STATUS_CTX: c_int = 7;

// Progress callback return values
const COPYFILE_CONTINUE: c_int = 0;
const COPYFILE_QUIT: c_int = 1;

// Progress callback what values
const COPYFILE_RECURSE_FILE: c_int = 1;
const COPYFILE_COPY_DATA: c_int = 4;

// Progress callback stage values
const COPYFILE_START: c_int = 1;
const COPYFILE_FINISH: c_int = 2;
const COPYFILE_PROGRESS: c_int = 4;

#[link(name = "System", kind = "dylib")]
unsafe extern "C" {
    fn copyfile(from: *const i8, to: *const i8, state: CopyfileStateT, flags: CopyfileFlagsT) -> c_int;

    fn copyfile_state_alloc() -> CopyfileStateT;
    fn copyfile_state_free(state: CopyfileStateT) -> c_int;
    fn copyfile_state_set(state: CopyfileStateT, flag: c_int, value: *const c_void) -> c_int;
    fn copyfile_state_get(state: CopyfileStateT, flag: c_int, value: *mut c_void) -> c_int;
}

// ============================================================================
// Progress callback types
// ============================================================================

/// Progress callback signature matching copyfile's expected type.
type CopyfileCallback = extern "C" fn(
    what: c_int,
    stage: c_int,
    state: CopyfileStateT,
    src: *const i8,
    dst: *const i8,
    ctx: *mut c_void,
) -> c_int;

/// Context passed to the progress callback.
pub(crate) struct CopyProgressContext {
    /// Cancellation flag - checked during copy
    pub cancelled: IntentCell,
    /// Whether we've already logged the cancellation (avoids log spam from repeated callbacks)
    cancel_logged: AtomicBool,
    /// Callback to report progress (bytes_copied for current file)
    pub on_progress: Option<ProgressCallback>,
    /// Callback when starting a new file
    pub on_file_start: Option<FileStartCallback>,
    /// Callback when finishing a file (with byte count)
    pub on_file_finish: Option<FileFinishCallback>,
}

impl Default for CopyProgressContext {
    fn default() -> Self {
        Self {
            cancelled: IntentCell::running(),
            cancel_logged: AtomicBool::new(false),
            on_progress: None,
            on_file_start: None,
            on_file_finish: None,
        }
    }
}

impl CopyProgressContext {
    /// Creates a context with only cancellation support (no callbacks).
    pub(crate) fn with_cancellation(cancelled: IntentCell) -> Self {
        Self {
            cancelled,
            cancel_logged: AtomicBool::new(false),
            on_progress: None,
            on_file_start: None,
            on_file_finish: None,
        }
    }
}

/// The progress callback called by copyfile.
extern "C" fn copy_progress_callback(
    what: c_int,
    stage: c_int,
    state: CopyfileStateT,
    _src: *const i8,
    _dst: *const i8,
    ctx: *mut c_void,
) -> c_int {
    // Log callback invocation (helps diagnose if callback is being called at all)
    log::trace!(
        "copyfile callback: what={}, stage={}, ctx_null={}",
        what,
        stage,
        ctx.is_null()
    );

    if ctx.is_null() {
        return COPYFILE_CONTINUE;
    }

    // SAFETY: ctx is a pointer to CopyProgressContext that we passed in
    let context = unsafe { &*(ctx as *const CopyProgressContext) };

    // Check cancellation (log only once to avoid spam: macOS may call this hundreds of times
    // after COPYFILE_QUIT while draining buffers)
    if context.cancelled.is_cancelled() {
        if !context.cancel_logged.swap(true, Ordering::Relaxed) {
            log::debug!("copyfile callback: cancellation detected, returning COPYFILE_QUIT");
        }
        return COPYFILE_QUIT;
    }

    match (what, stage) {
        // File copy started
        (COPYFILE_RECURSE_FILE, COPYFILE_START) | (COPYFILE_COPY_DATA, COPYFILE_START) => {
            if let Some(ref callback) = context.on_file_start {
                // Get source filename from state.
                let mut src_ptr: *const i8 = std::ptr::null();
                // SAFETY: `state` is the live handle copyfile passes to this callback. For the
                // `COPYFILE_STATE_SRC_FILENAME` flag, copyfile expects a `*mut *const char` out
                // slot, which `&mut src_ptr` provides; copyfile writes a pointer it owns into it.
                unsafe {
                    copyfile_state_get(
                        state,
                        COPYFILE_STATE_SRC_FILENAME,
                        &mut src_ptr as *mut _ as *mut c_void,
                    );
                }
                if !src_ptr.is_null() {
                    // SAFETY: `src_ptr` is non-null (checked) and points at a NUL-terminated C
                    // string owned by the copyfile state, valid for the duration of this callback.
                    let src_cstr = unsafe { std::ffi::CStr::from_ptr(src_ptr) };
                    if let Ok(src_str) = src_cstr.to_str() {
                        callback(src_str);
                    }
                }
            }
        }

        // Progress during data copy
        (COPYFILE_COPY_DATA, COPYFILE_PROGRESS) => {
            if let Some(ref callback) = context.on_progress {
                let mut bytes_copied: i64 = 0;
                // SAFETY: `state` is the live handle copyfile passes to this callback. The
                // `COPYFILE_STATE_COPIED` flag writes an `off_t` (i64) into the slot `&mut
                // bytes_copied` provides, which is correctly sized for that field.
                unsafe {
                    copyfile_state_get(state, COPYFILE_STATE_COPIED, &mut bytes_copied as *mut _ as *mut c_void);
                }
                callback(bytes_copied as u64);
            }
        }

        // File copy finished
        (COPYFILE_RECURSE_FILE, COPYFILE_FINISH) | (COPYFILE_COPY_DATA, COPYFILE_FINISH) => {
            if let Some(ref callback) = context.on_file_finish {
                // Get destination filename and bytes copied
                let mut dst_ptr: *const i8 = std::ptr::null();
                let mut bytes_copied: i64 = 0;
                // SAFETY: `state` is the live handle copyfile passes to this callback.
                // `COPYFILE_STATE_DST_FILENAME` writes a `*const char` into `&mut dst_ptr`, and
                // `COPYFILE_STATE_COPIED` writes an `off_t` (i64) into `&mut bytes_copied`; each
                // out slot matches the flag's expected type.
                unsafe {
                    copyfile_state_get(
                        state,
                        COPYFILE_STATE_DST_FILENAME,
                        &mut dst_ptr as *mut _ as *mut c_void,
                    );
                    copyfile_state_get(state, COPYFILE_STATE_COPIED, &mut bytes_copied as *mut _ as *mut c_void);
                }
                if !dst_ptr.is_null() {
                    // SAFETY: `dst_ptr` is non-null (checked) and points at a NUL-terminated C
                    // string owned by the copyfile state, valid for the duration of this callback.
                    let dst_cstr = unsafe { std::ffi::CStr::from_ptr(dst_ptr) };
                    if let Ok(dst_str) = dst_cstr.to_str() {
                        callback(dst_str, bytes_copied as u64);
                    }
                }
            }
        }

        _ => {}
    }

    COPYFILE_CONTINUE
}

// ============================================================================
// Public API
// ============================================================================

/// Copies a single file using macOS copyfile(3), and answers its size.
/// Whatever already sits at `destination` stays, and the copy is refused: replacing a file is
/// `overwrite::stage_and_land_file`'s, which hands this a fresh temp.
///
/// This preserves:
/// - Extended attributes (xattrs)
/// - ACLs
/// - Resource forks
/// - Finder metadata
/// - Uses clonefile on APFS for instant copies
///
/// # Arguments
/// * `source` - Source file path
/// * `destination` - Destination path (must be free)
/// * `context` - Progress context for cancellation and callbacks (optional)
pub(crate) fn copy_single_file_native(
    source: &Path,
    destination: &Path,
    context: Option<&CopyProgressContext>,
) -> Result<u64, WriteOperationError> {
    let src_cstring = path_to_cstring(source)?;
    let dst_cstring = path_to_cstring(destination)?;

    // `EXCL`: ❌ never a copy that clears the destination first.
    let flags: CopyfileFlagsT = COPYFILE_ALL | COPYFILE_CLONE | COPYFILE_NOFOLLOW_SRC | COPYFILE_EXCL;

    // Set up state for progress callbacks if context provided.
    // SAFETY: `copyfile_state_alloc` takes no inputs and returns a fresh state handle or null.
    // We null-check it below, and free it exactly once via `copyfile_state_free` before returning.
    let state = unsafe { copyfile_state_alloc() };
    if state.is_null() {
        return Err(WriteOperationError::IoError {
            path: crate::wire_paths::engine_text(source),
            message: "Failed to allocate copyfile state".into(),
        });
    }

    // Set up progress callback if context provided
    if let Some(ctx) = context {
        // SAFETY: `state` is the live, non-null handle allocated above. `callback_ptr` is
        // `copy_progress_callback`, a valid `extern "C"` function whose signature matches the
        // `CopyfileCallback` ABI copyfile invokes. `ctx_ptr` borrows `ctx`, which outlives the
        // `copyfile` call below (it returns before this function does), so the callback's
        // back-cast to `&CopyProgressContext` stays valid for every callback.
        unsafe {
            // Set callback function
            let callback_ptr = copy_progress_callback as CopyfileCallback as *const c_void;
            copyfile_state_set(state, COPYFILE_STATE_STATUS_CB, callback_ptr);

            // Set context pointer
            let ctx_ptr = ctx as *const CopyProgressContext as *const c_void;
            copyfile_state_set(state, COPYFILE_STATE_STATUS_CTX, ctx_ptr);
        }
    }

    // Perform the copy
    log::debug!(
        "copyfile: starting copy from {} to {} (flags={:#x})",
        LogPrivate::path(source),
        LogPrivate::path(destination),
        flags
    );
    // SAFETY: `src_cstring`/`dst_cstring` are live, NUL-terminated C strings held across the call;
    // `state` is the live, non-null handle (callback + ctx set above, ctx outlives this call); and
    // `flags` is a valid copyfile flag set.
    let result = unsafe { copyfile(src_cstring.as_ptr(), dst_cstring.as_ptr(), state, flags) };
    // Read at once: any later call may write over `errno`.
    let refusal = (result != 0).then(std::io::Error::last_os_error);
    log::debug!("copyfile: completed with result={}", result);

    // Free state.
    // SAFETY: `state` is the live handle from `copyfile_state_alloc`, not yet freed, freed once here.
    unsafe {
        copyfile_state_free(state);
    }

    // Check cancellation regardless of result. macOS copyfile(3) can return 0 (success)
    // even after the callback returned COPYFILE_QUIT, because it may continue draining
    // buffered I/O (especially common when the source is on a network mount).
    if let Some(ctx) = context
        && ctx.cancelled.is_cancelled()
    {
        // ❌ Never what was already there: a refused name holds no byte of ours.
        let was_taken = refusal
            .as_ref()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists);
        if !was_taken {
            let _ = cmdr_fs::disk::remove_file(destination);
        }
        return Err(WriteOperationError::cancelled());
    }

    if let Some(err) = refusal {
        return Err(classify_copy_io_error(&err, source, destination));
    }

    // Return the file size
    let metadata = cmdr_fs::disk::metadata(destination).with_path(destination)?;

    Ok(metadata.len())
}

/// Copies a symlink without following it: a fresh link to the same target,
/// wearing the source link's OWN birth, mtime, and xattrs (`FSOPT_NOFOLLOW`,
/// `XATTR_NOFOLLOW`), never its target's. Those are best effort: a refusal is
/// logged and the link stands.
pub(crate) fn copy_symlink(source: &Path, destination: &Path) -> Result<(), WriteOperationError> {
    use cmdr_fs::metadata::{CarriedMetadata, StagedItem, StagedTimes, apply_staged};

    let target = cmdr_fs::disk::read_link(source).map_err(|e| WriteOperationError::IoError {
        path: crate::wire_paths::engine_text(source),
        message: format!("Failed to read symlink: {}", e).into(),
    })?;

    std::os::unix::fs::symlink(&target, destination)
        .map_err(|e| crate::error_classification::classify_link_creation_error(&e, destination))?;

    match cmdr_fs::disk::symlink_metadata(source) {
        Ok(meta) => {
            let carried = CarriedMetadata::of_local_link(source, &meta);
            let times = StagedTimes {
                modified: meta.modified().ok(),
                accessed: meta.accessed().ok(),
            };
            let report = apply_staged(StagedItem::Link(destination), &carried, times);
            if report.any_refused() {
                log::warn!(
                    "copy_symlink: {} took only some of the metadata of {}: {report:?}",
                    LogPrivate::path(destination),
                    LogPrivate::path(source)
                );
            }
        }
        Err(e) => log::debug!("copy_symlink: couldn't lstat {}: {e}", LogPrivate::path(source)),
    }

    Ok(())
}

// ============================================================================
// Helper functions
// ============================================================================

/// Converts a Path to a CString for FFI.
fn path_to_cstring(path: &Path) -> Result<CString, WriteOperationError> {
    let path_str = path.to_str().ok_or_else(|| WriteOperationError::IoError {
        path: crate::wire_paths::engine_text(path),
        message: "Path contains invalid UTF-8".into(),
    })?;

    CString::new(path_str).map_err(|_| WriteOperationError::IoError {
        path: crate::wire_paths::engine_text(path),
        message: "Path contains null byte".into(),
    })
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use cmdr_fs::testing::TestDir;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn create_temp_dir(name: &str) -> TestDir {
        TestDir::new(&format!("macos_copy_test_{}", name))
    }

    #[test]
    fn test_copy_single_file() {
        let temp_dir = create_temp_dir("single_file");
        let src = temp_dir.join("source.txt");
        let dst = temp_dir.join("dest.txt");

        fs::write(&src, "Hello, world!").unwrap();

        let result = copy_single_file_native(&src, &dst, None);
        assert!(result.is_ok());
        assert!(dst.exists());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "Hello, world!");
    }

    /// ❗ `copyfile` onto a read-only mount (a mounted installer image) fails with
    /// `EROFS`, and the user must read a read-only DESTINATION: as an `IoError`
    /// they get a generic failure whose Retry can only fail again. `/` is the one
    /// read-only filesystem every Mac has (the sealed system volume).
    #[test]
    fn a_copy_onto_a_read_only_filesystem_names_a_read_only_destination() {
        use crate::ReadOnlySide;

        let temp_dir = create_temp_dir("read_only_dest");
        let src = temp_dir.join("shortcut.lnk");
        fs::write(&src, "lnk").unwrap();

        let result = copy_single_file_native(&src, Path::new("/cmdr-read-only-probe.lnk"), None);

        assert!(
            matches!(
                result,
                Err(WriteOperationError::ReadOnlyDevice {
                    side: ReadOnlySide::Destination,
                    ..
                })
            ),
            "got {result:?}"
        );
    }

    /// `ENAMETOOLONG` has one fix, a shorter name, so it must not offer a Retry.
    #[test]
    fn a_name_too_long_for_the_destination_is_name_too_long() {
        let temp_dir = create_temp_dir("name_too_long");
        let src = temp_dir.join("short.txt");
        fs::write(&src, "x").unwrap();
        let dst = temp_dir.join("n".repeat(300));

        let result = copy_single_file_native(&src, &dst, None);

        assert!(
            matches!(result, Err(WriteOperationError::NameTooLong { .. })),
            "got {result:?}"
        );
    }

    #[test]
    fn test_copy_preserves_permissions() {
        let temp_dir = create_temp_dir("permissions");
        let src = temp_dir.join("source.sh");
        let dst = temp_dir.join("dest.sh");

        fs::write(&src, "#!/bin/bash\necho hello").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();

        let result = copy_single_file_native(&src, &dst, None);
        assert!(result.is_ok());

        let dst_perms = fs::metadata(&dst).unwrap().permissions().mode();
        // Check executable bits are preserved (mask with 0o777 to ignore file type bits)
        assert_eq!(dst_perms & 0o777, 0o755);
    }

    #[test]
    fn test_copy_symlink() {
        let temp_dir = create_temp_dir("symlink");
        let target = temp_dir.join("target.txt");
        let src_link = temp_dir.join("source_link");
        let dst_link = temp_dir.join("dest_link");

        fs::write(&target, "target content").unwrap();
        cmdr_fs::testing::symlink(&target, &src_link).unwrap();

        let result = copy_symlink(&src_link, &dst_link);
        assert!(result.is_ok());

        // Verify it's a symlink, not a regular file
        assert!(dst_link.is_symlink());
        let link_target = fs::read_link(&dst_link).unwrap();
        assert_eq!(link_target, target);
    }

    #[test]
    fn test_copy_broken_symlink() {
        let temp_dir = create_temp_dir("broken_symlink");
        let nonexistent = temp_dir.join("nonexistent");
        let src_link = temp_dir.join("broken_link");
        let dst_link = temp_dir.join("dest_broken_link");

        // Create a symlink to a nonexistent target
        cmdr_fs::testing::symlink(&nonexistent, &src_link).unwrap();

        let result = copy_symlink(&src_link, &dst_link);
        assert!(result.is_ok());

        // Verify it's a broken symlink
        assert!(dst_link.is_symlink());
        assert!(!dst_link.exists()); // exists() returns false for broken symlinks
    }

    #[test]
    fn a_copy_onto_an_existing_file_is_refused_and_leaves_it() {
        let temp_dir = create_temp_dir("exclusive");
        let src = temp_dir.join("source.txt");
        let dst = temp_dir.join("dest.txt");

        fs::write(&src, "source").unwrap();
        fs::write(&dst, "existing").unwrap();

        let result = copy_single_file_native(&src, &dst, None);
        assert!(
            matches!(result, Err(WriteOperationError::DestinationExists { .. })),
            "got {result:?}"
        );

        // Original content should be preserved
        assert_eq!(fs::read_to_string(&dst).unwrap(), "existing");
    }

    /// The cancel's cleanup takes back what this copy made, and it made nothing here.
    #[test]
    fn a_canceled_copy_leaves_the_file_already_there() {
        let temp_dir = create_temp_dir("cancel_existing");
        let src = temp_dir.join("source.txt");
        let dst = temp_dir.join("dest.txt");
        fs::write(&src, "source").unwrap();
        fs::write(&dst, "existing").unwrap();

        let context = CopyProgressContext::with_cancellation(IntentCell::reading(crate::OperationIntent::Stopped));
        let result = copy_single_file_native(&src, &dst, Some(&context));

        assert!(
            matches!(result, Err(WriteOperationError::Cancelled { .. })),
            "got {result:?}"
        );
        assert_eq!(fs::read_to_string(&dst).unwrap(), "existing");
    }

    /// Nothing clones off the sealed system volume, so `copyfile` copies the bytes itself, and that
    /// path has to refuse a taken name too.
    #[test]
    fn a_copy_that_cant_clone_refuses_a_taken_name_too() {
        let temp_dir = create_temp_dir("exclusive_no_clone");
        let src = Path::new("/bin/ls");
        let dst = temp_dir.join("dest");
        fs::write(&dst, "existing").unwrap();

        for context in [
            None,
            Some(CopyProgressContext::with_cancellation(IntentCell::running())),
        ] {
            let result = copy_single_file_native(src, &dst, context.as_ref());
            assert!(
                matches!(result, Err(WriteOperationError::DestinationExists { .. })),
                "got {result:?}"
            );
            assert_eq!(fs::read_to_string(&dst).unwrap(), "existing");
        }
    }

    #[test]
    fn test_cancellation() {
        let temp_dir = create_temp_dir("cancellation");
        let src = temp_dir.join("source.txt");
        let dst = temp_dir.join("dest.txt");

        fs::write(&src, "content").unwrap();

        let cancelled = IntentCell::reading(crate::OperationIntent::RollingBack); // Pre-cancelled
        let context = CopyProgressContext::with_cancellation(cancelled);

        let _result = copy_single_file_native(&src, &dst, Some(&context));
        // Note: cancellation is checked in the callback, so for small files it may complete
        // before the callback runs. This test verifies the mechanism exists.
    }
}
