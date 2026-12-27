//! This app, answering what volume discovery is handed ([`DiscoverySources`]): the favorites, the
//! Full Disk Access gate, the names of shares, the icons, the volume registry, and the host.
//!
//! `volumes` names none of these; whoever lists or resolves goes through here.

mod platform;

use crate::volumes::cloud_drives::CloudDrives;
use crate::volumes::{DiscoverySources, LocationInfo, RowSources, VolumeInfo};

/// What a row needs, as of now.
pub(crate) fn row_sources() -> RowSources {
    RowSources {
        fda_pending: crate::fda_gate::is_fda_pending_runtime(),
        share_label: cmdr_network::smb_share_label::mounted,
        icons: platform::ROW_ICONS,
    }
}

/// [`list_locations`](crate::volumes::list_locations) with this app's answers. ❗ Blocking, the
/// favorites included (their first read is a file's): run it off the async thread.
pub(crate) fn list_locations() -> Vec<LocationInfo> {
    crate::volumes::list_locations(DiscoverySources {
        favorites: crate::favorites::store::list(),
        rows: row_sources(),
    })
}

/// [`resolve_path_volume_fast`](crate::volumes::resolve_path_volume_fast) with this app's answers.
/// Blocking.
pub(crate) fn resolve_path_volume_fast(path: &str) -> Option<VolumeInfo> {
    crate::volumes::resolve_path_volume_fast(path, row_sources())
}

/// Opens the Full Disk Access gate. If it was closed, launch registered no cloud drive, so they're
/// registered now, on a thread of the blocking pool; `on_found` hears whether there are any.
/// Returns that task, or `None` for a gate that was open already.
pub(crate) fn open_disk_access_gate(
    on_found: impl FnOnce() + Send + 'static,
) -> Option<tauri::async_runtime::JoinHandle<()>> {
    crate::fda_gate::open().then(|| {
        tauri::async_runtime::spawn_blocking(move || {
            if cloud_drives().register_all() {
                on_found();
            }
        })
    })
}

/// What puts a found cloud drive into this app's volume registry.
pub(crate) fn cloud_drives() -> CloudDrives<'static> {
    CloudDrives {
        registry: crate::volume_registry::get_volume_manager(),
        host: crate::volume_host::host(),
        fda_pending: crate::fda_gate::is_fda_pending_runtime(),
    }
}
