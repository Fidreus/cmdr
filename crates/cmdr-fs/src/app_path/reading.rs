//! Which host's rules typed arithmetic reads a non-scheme value with: this OS's, except
//! inside [`reading_as`], the test seam that runs the other host's arithmetic on every OS.
//!
//! It matters for one text only: `//server/share/x`. On Windows it's a UNC share; on macOS
//! and Linux the OS reads a leading `//` as `/`, so the same text is `/server/share/x`
//! (`lenient::is_canonical_as` says why that has to win there). A Windows-arm test on a
//! POSIX host wraps its UNC arithmetic in `reading_as(PathFlavor::Windows, ..)` to read it
//! as Windows does. Production builds read [`PathFlavor::HOST`], a constant.

use super::PathFlavor;

/// The host flavor typed arithmetic reads with right now.
#[cfg(not(any(test, feature = "testing")))]
pub(super) fn host() -> PathFlavor {
    PathFlavor::HOST
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    static READING: std::cell::Cell<Option<PathFlavor>> = const { std::cell::Cell::new(None) };
}

/// The host flavor typed arithmetic reads with right now: [`PathFlavor::HOST`], or the
/// flavor of the innermost [`reading_as`] on this thread.
#[cfg(any(test, feature = "testing"))]
pub(super) fn host() -> PathFlavor {
    READING.with(std::cell::Cell::get).unwrap_or(PathFlavor::HOST)
}

/// Runs `body` with typed arithmetic (`kind`, `root`, `parent`, `starts_with`, `join`, …)
/// reading app paths as a `flavor` host does, so a test of a Windows host's UNC arithmetic
/// runs on macOS and Linux CI too. Tests only. Thread-local: ❗ an `async` body that moves
/// threads mid-way reads this OS's rules after the move, so keep it synchronous. `Eq`,
/// `Hash`, and `Ord` always read this OS's rules (`shape::components`).
#[cfg(any(test, feature = "testing"))]
pub fn reading_as<R>(flavor: PathFlavor, body: impl FnOnce() -> R) -> R {
    struct Restore(Option<PathFlavor>);
    impl Drop for Restore {
        fn drop(&mut self) {
            READING.with(|reading| reading.set(self.0));
        }
    }
    let _restore = Restore(READING.with(|reading| reading.replace(Some(flavor))));
    body()
}
