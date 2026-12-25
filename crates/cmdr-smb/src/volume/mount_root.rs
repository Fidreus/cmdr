//! The OS mount point a share instance addresses, beside its app spelling.

use std::path::{Path, PathBuf};

use cmdr_fs::app_path::PathFlavor;
use cmdr_fs::app_path::{AppPath, AppPathBuf};

/// The scheme of the in-app-only roots the app mints (`smb_in_app_only::ROOT_PREFIX`).
/// This crate can't name the app and widening its public surface for one string is
/// not worth it, so the text lives here too; `an_in_app_only_share_is_never_os_visible`
/// pins it on this side and `root_prefix_is_the_scheme_cmdr_smb_reads` on the app's.
const IN_APP_ROOT_SCHEME: &str = "smb-in-app://";

/// An OS mount point held beside its app spelling, both made once at construction, so `root()`
/// hands out `&AppPath` while the bodies read the native path. The app spelling is the native
/// row door's (`AppPathBuf::from_native_row`): the mount point's text kept as the OS reported
/// it, each name lossless, so a pane holding that text finds the share.
#[derive(Debug, Clone)]
pub(crate) struct MountRoot {
    native: PathBuf,
    app: AppPathBuf,
    /// This root exists only inside Cmdr: no OS mount stands there, so no path
    /// under it opens in another app. Set when the root was minted as the app's
    /// own scheme text (`smb-in-app://…`, the in-app-only mode) rather than read
    /// off an OS mount point.
    synthetic: bool,
}

impl MountRoot {
    /// `native`, with its app spelling made now.
    ///
    /// A native text carrying a scheme (`smb-in-app://host:445/share`, the
    /// in-app-only root the app mints) is an APP path already, never an OS
    /// path: spelled through the native door it would mangle on a host whose
    /// paths read `:` as a drive. It parses as a POSIX app path on every host,
    /// and the native spelling becomes that parse's wire text, so the two
    /// spellings every path translation here keeps in step stay one text.
    ///
    /// ❗ The app checks a minted root parses BEFORE it dials
    /// (`smb_in_app_only::mint_root`): a share name comes from the server, and a
    /// `..` or NUL in one must come back as a typed refusal, never reach this
    /// `expect`.
    pub(crate) fn new(native: PathBuf) -> Self {
        let text = native.to_string_lossy();
        if text.starts_with(IN_APP_ROOT_SCHEME) {
            let app = AppPathBuf::parse(&text, PathFlavor::Posix)
                .expect("the app checks an in-app root parses before it dials: scheme, host, share");
            return Self {
                // allowed-native-text: a synthetic root exists only as app text; its native spelling is that text by construction, so the two spellings stay one text.
                native: PathBuf::from(app.wire().into_owned()),
                app,
                synthetic: true,
            };
        }
        let app = AppPathBuf::from_native_row(&native)
            .expect("a mount point is an OS path the mount table or a fixture named: never empty, no `..`");
        Self {
            native,
            app,
            synthetic: false,
        }
    }

    /// Whether this root is Cmdr's own in-app-only spelling, with no OS mount
    /// behind it.
    pub(crate) fn is_synthetic(&self) -> bool {
        self.synthetic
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
