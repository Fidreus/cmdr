//! What a new folder or new file makes: shared by the create (`create.rs`) and its wait
//! for a share that drops under the call (`instant_outage.rs`), as a leaf so neither
//! module depends on the other's.

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{Volume, VolumeError};

/// What a create makes.
#[derive(Clone, Copy)]
pub(crate) enum CreatedKind {
    Folder,
    EmptyFile,
}

impl CreatedKind {
    /// The one volume call that makes it at `path`.
    pub(crate) async fn make(self, volume: &dyn Volume, path: &AppPath) -> Result<(), VolumeError> {
        match self {
            Self::Folder => volume.create_directory(path).await,
            Self::EmptyFile => volume.create_file(path, b"").await,
        }
    }
}
