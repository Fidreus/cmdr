//! Claims Cmdr's AppUserModelID at startup and answers which one toasts go out under. Which ID
//! and why: `platform/windows_app_identity.rs`.

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{
    APPMODEL_ERROR_NO_APPLICATION, APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS,
};
use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentApplicationUserModelId;
use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

use super::super::windows_app_identity::{AppIdentity, PackageAnswer, resolve};

static IDENTITY: OnceLock<AppIdentity> = OnceLock::new();

/// Resolves the identity once and claims its ID for the process. ❗ Call before any window
/// exists: Windows reads the ID when it creates the taskbar button (Microsoft Learn,
/// `SetCurrentProcessExplicitAppUserModelID`, read 2026-12-08).
pub(crate) fn claim(identifier: &str) {
    let identity = IDENTITY.get_or_init(|| {
        let installed = tauri::utils::platform::bundle_type().is_some();
        resolve(package_answer(), installed, identifier)
    });
    let Some(id) = identity.explicit_id() else {
        log::debug!(target: "app_identity", "Running as {identity:?}, claiming no AppUserModelID");
        return;
    };
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that lives past the call; the Shell copies
    // it and keeps no pointer.
    let hresult = unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
    if hresult < 0 {
        log::warn!(target: "app_identity", "Couldn't claim the AppUserModelID {id} (HRESULT {hresult:#x})");
    }
}

/// The ID a toast goes out under (`None`: PowerShell's). Before `claim` ran, as unregistered.
pub(crate) fn toast_id() -> Option<String> {
    IDENTITY
        .get()
        .and_then(|identity| identity.toast_id().map(str::to_string))
}

/// Asks `GetCurrentApplicationUserModelId` (`appmodel.h`, Windows 8+) for the package's AUMID.
fn package_answer() -> PackageAnswer {
    let mut length: u32 = 0;
    // SAFETY: a zero length with a null buffer is the documented size query: the call writes only
    // into `length`, a live local.
    let status = unsafe { GetCurrentApplicationUserModelId(&mut length, std::ptr::null_mut()) };
    match status {
        APPMODEL_ERROR_NO_PACKAGE | APPMODEL_ERROR_NO_APPLICATION => return PackageAnswer::Unpackaged,
        ERROR_INSUFFICIENT_BUFFER => {}
        other => return PackageAnswer::Unreadable(other),
    }
    // `length` counts the terminating NUL.
    let mut buffer = vec![0u16; length.max(1) as usize];
    // SAFETY: `buffer` holds `length` u16s (at least one), the size the call was told, and lives
    // past the call; the call writes at most that many, NUL included.
    let status = unsafe { GetCurrentApplicationUserModelId(&mut length, buffer.as_mut_ptr()) };
    if status != ERROR_SUCCESS {
        return PackageAnswer::Unreadable(status);
    }
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    PackageAnswer::Packaged(String::from_utf16_lossy(&buffer[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test binary is a plain process, so the real call must read as unpackaged.
    #[test]
    fn a_test_process_reads_as_unpackaged() {
        assert_eq!(package_answer(), PackageAnswer::Unpackaged);
    }
}
