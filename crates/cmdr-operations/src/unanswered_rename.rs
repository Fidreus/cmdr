//! A local rename whose answer never came. Only a share the OS mounted, or a drive that left, fails
//! one so: the server may have done it before the connection went, and then the moved original is at
//! the new name, the only copy there is.
//!
//! ❗ After such a rename, nothing at the name it was after is removed or renamed over, and nothing
//! there counts as somebody else's.
//!
//! The volumes' twin, which waits for the server and then looks: `transfer/cut_off_call.rs`.

use std::path::Path;

use cmdr_fs::os_error::OsErrorClass;

/// Whether the rename of `from` onto `to` that ended in `failed_with` may have been done all the
/// same.
///
/// ❗ Over a lost connection a look at `from` proves nothing: the OS may answer it from what it
/// remembers of the share. A drive that merely couldn't is asked.
pub(crate) fn may_have_happened(failed_with: &std::io::Error, from: &Path, to: &Path) -> bool {
    match OsErrorClass::of_io_at(failed_with, &to.to_string_lossy()) {
        Some(class) if class.is_transport() => true,
        Some(OsErrorClass::HostDown | OsErrorClass::NetworkReset | OsErrorClass::Stale) => true,
        Some(OsErrorClass::Io | OsErrorClass::NoDevice | OsErrorClass::DeviceNotConfigured) => {
            cmdr_fs::disk::symlink_metadata(from).is_err()
        }
        _ => false,
    }
}

/// Runs `rename`, the one that takes `from` to `to`. One that may have happened without saying so is
/// something the operation can't account for, so its history never says that nothing changed.
pub(crate) fn asked(
    state: &super::state::WriteOperationState,
    from: &Path,
    to: &Path,
    rename: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<()> {
    #[cfg(test)]
    let rename = || state.scope().lost_answers().over(from, to, rename);
    rename().inspect_err(|e| {
        if may_have_happened(e, from, to) {
            state.endings.something_unaccounted();
        }
    })
}

/// Test seam: which local renames of an operation get no answer.
#[cfg(test)]
pub(crate) mod lost {
    use std::path::Path;
    use std::sync::Mutex;

    use cmdr_fs::ignore_poison::IgnorePoison;
    use cmdr_fs::os_error::OsErrorClass;

    /// One rename without an answer.
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct LostAnswer {
        /// Whether the rename was done all the same.
        pub(crate) happened: bool,
        /// What the OS says instead.
        pub(crate) reads_as: OsErrorClass,
    }

    type Loses = Box<dyn FnMut(&Path, &Path) -> Option<LostAnswer> + Send>;

    /// One operation's lost answers.
    // DEFAULT-OK: every rename is answered until a test says otherwise.
    #[derive(Default)]
    pub(crate) struct LostAnswers(Mutex<Option<Loses>>);

    impl LostAnswers {
        /// Asks `loses` about every rename from here on, by where it's from and to.
        pub(crate) fn set(&self, loses: impl FnMut(&Path, &Path) -> Option<LostAnswer> + Send + 'static) {
            *self.0.lock_ignore_poison() = Some(Box::new(loses));
        }

        pub(super) fn over(
            &self,
            from: &Path,
            to: &Path,
            rename: impl FnOnce() -> std::io::Result<()>,
        ) -> std::io::Result<()> {
            let lost = self.0.lock_ignore_poison().as_mut().and_then(|loses| loses(from, to));
            let Some(LostAnswer { happened, reads_as }) = lost else {
                return rename();
            };
            if happened {
                rename()?;
            }
            let code = reads_as.host_code().expect("this OS has a code for it");
            Err(std::io::Error::from_raw_os_error(code))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_rename_is_in_doubt_by_its_code_and_a_look() {
        let dir = cmdr_fs::testing::TestDir::new("unanswered-rename");
        let (there, gone, to) = (dir.join("there"), dir.join("gone"), dir.join("to"));
        std::fs::write(&there, "there").expect("write");
        // (what the OS says, in doubt with the item still at its old name, and with it gone)
        let cells = [
            (OsErrorClass::TimedOut, true, true),
            (OsErrorClass::NotConnected, true, true),
            (OsErrorClass::Io, false, true),
            (OsErrorClass::AccessDenied, false, false),
            (OsErrorClass::NotFound, false, false),
            (OsErrorClass::NoSpace, false, false),
        ];
        for (class, if_there, if_gone) in cells {
            let error = std::io::Error::from_raw_os_error(class.host_code().expect("a code"));
            assert_eq!(may_have_happened(&error, &there, &to), if_there, "{class:?}, there");
            assert_eq!(may_have_happened(&error, &gone, &to), if_gone, "{class:?}, gone");
        }
    }
}
