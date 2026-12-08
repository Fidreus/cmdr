//! Which AppUserModelID Cmdr runs and posts toasts under on Windows. Pure, so its tests run on
//! every OS; the Win32 reads and the startup call live in `windows/app_identity.rs`.
//!
//! Windows groups taskbar buttons, jump lists, and notifications by AppUserModelID (AUMID). A
//! process that doesn't claim one gets an ID Windows derives from its exe, so the taskbar button
//! doesn't match the Start menu shortcut, and a toast posted under an ID no shortcut or package
//! carries never shows (Microsoft Learn, "Application User Model IDs" and "Send a local toast
//! notification from a C# app", read 2026-12-08).
//!
//! - **A package (MSIX)**: Windows gave it `<PackageFamilyName>!Cmdr` already. Claiming another
//!   would split the taskbar from the package's Start entry, and toasts must go out under the
//!   package's own ID.
//! - **An installed build (NSIS or MSI)**: the bundler writes the bundle identifier onto every
//!   shortcut it makes (`SetLnkAppUserModelId` in Tauri's NSIS template, `System.AppUserModel.ID`
//!   in its WiX one, tauri-bundler 2.11.0), so Cmdr claims exactly that.
//! - **Anything else** (`pnpm dev`, a bare exe): no shortcut carries an ID, so Cmdr claims none
//!   (a dev build mustn't group with an installed Cmdr) and posts toasts under PowerShell's, which
//!   Windows always shows. Same fallback as `tauri-plugin-notification` 2.8.1.

/// What `GetCurrentApplicationUserModelId` answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PackageAnswer {
    /// The process runs inside a package, under this AUMID.
    Packaged(String),
    /// `APPMODEL_ERROR_NO_PACKAGE` or `APPMODEL_ERROR_NO_APPLICATION`: a plain process.
    Unpackaged,
    /// Any other status. Might be packaged, so Cmdr claims nothing.
    Unreadable(u32),
}

/// The identity this process runs under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AppIdentity {
    /// The package's own AUMID; Windows already applies it.
    Package(String),
    /// An installed build: claim the bundle identifier, which its shortcuts carry.
    Installed(String),
    /// No shortcut or package names Cmdr.
    Unregistered,
}

/// The package question first, then whether the bundler stamped this exe.
pub(crate) fn resolve(package: PackageAnswer, installed: bool, identifier: &str) -> AppIdentity {
    match package {
        PackageAnswer::Packaged(aumid) => AppIdentity::Package(aumid),
        PackageAnswer::Unreadable(_) => AppIdentity::Unregistered,
        PackageAnswer::Unpackaged if installed => AppIdentity::Installed(identifier.to_string()),
        PackageAnswer::Unpackaged => AppIdentity::Unregistered,
    }
}

impl AppIdentity {
    /// The ID to claim with `SetCurrentProcessExplicitAppUserModelID`, if any.
    pub(crate) fn explicit_id(&self) -> Option<&str> {
        match self {
            AppIdentity::Installed(id) => Some(id),
            AppIdentity::Package(_) | AppIdentity::Unregistered => None,
        }
    }

    /// The ID a toast goes out under; `None` leaves `notify-rust` on PowerShell's, which Windows
    /// shows toasts for on any machine.
    pub(crate) fn toast_id(&self) -> Option<&str> {
        match self {
            AppIdentity::Package(id) | AppIdentity::Installed(id) => Some(id),
            AppIdentity::Unregistered => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "com.example.test";

    #[test]
    fn an_installed_build_claims_and_posts_under_its_identifier() {
        let identity = resolve(PackageAnswer::Unpackaged, true, ID);
        assert_eq!(identity.explicit_id(), Some(ID));
        assert_eq!(identity.toast_id(), Some(ID));
    }

    /// Whatever the exe carries: the MSIX ships the unstamped exe, but a stamped one inside a
    /// package must still never claim the bundle identifier.
    #[test]
    fn a_package_keeps_its_own_id_and_claims_nothing() {
        for installed in [false, true] {
            let identity = resolve(PackageAnswer::Packaged("TestPkg_123!Cmdr".into()), installed, ID);
            assert_eq!(identity.explicit_id(), None);
            assert_eq!(identity.toast_id(), Some("TestPkg_123!Cmdr"));
        }
    }

    #[test]
    fn a_dev_build_claims_nothing_and_posts_as_powershell() {
        let identity = resolve(PackageAnswer::Unpackaged, false, ID);
        assert_eq!(identity.explicit_id(), None);
        assert_eq!(identity.toast_id(), None);
    }

    /// An unreadable answer might hide a package, and claiming an ID inside one splits its taskbar
    /// button from its Start entry.
    #[test]
    fn an_unreadable_package_answer_claims_nothing() {
        for installed in [false, true] {
            let identity = resolve(PackageAnswer::Unreadable(5), installed, ID);
            assert_eq!(identity.explicit_id(), None);
            assert_eq!(identity.toast_id(), None);
        }
    }
}
