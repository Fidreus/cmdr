//! The OS mount point a share instance addresses, beside its app spelling.

use std::path::{Path, PathBuf};

use cmdr_fs::app_path::{AppPath, AppPathBuf};

/// An OS mount point held beside its app spelling, both made once at construction, so `root()`
/// hands out `&AppPath` while the bodies read the native path. The app spelling is the native
/// row door's (`AppPathBuf::from_native_row`): the mount point's text kept as the OS reported
/// it, each name lossless, so a pane holding that text finds the share.
#[derive(Debug, Clone)]
pub(crate) struct MountRoot {
    native: PathBuf,
    app: AppPathBuf,
}

impl MountRoot {
    /// `native`, with its app spelling made now.
    pub(crate) fn new(native: PathBuf) -> Self {
        let app = AppPathBuf::from_native_row(&native)
            .expect("a mount point is an OS path the mount table or a fixture named: never empty, no `..`");
        Self { native, app }
    }

    /// The app spelling: what `root()` answers.
    pub(crate) fn app(&self) -> &AppPath {
        &self.app
    }

    /// The native mount point, exactly as given.
    pub(crate) fn as_path(&self) -> &Path {
        &self.native
    }

    /// The native mount point, owned.
    pub(crate) fn into_path_buf(self) -> PathBuf {
        self.native
    }
}

impl std::ops::Deref for MountRoot {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.native
    }
}
