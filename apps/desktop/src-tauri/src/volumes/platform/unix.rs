//! What macOS and Linux share: the host's local volume is `LocalPosixVolume`, rooted at `/`.

use std::sync::Arc;

use cmdr_fs::volume::Volume;
use cmdr_local::LocalVolume;

/// The whole filesystem at `/`, under the name this OS gives its startup disk.
pub(crate) fn root_volume_named(name: &str) -> Arc<dyn Volume> {
    Arc::new(LocalVolume::local_folder(name, "/", crate::volume_host::host()))
}
