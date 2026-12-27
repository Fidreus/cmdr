//! The startup sweep: which volumes are registered at launch, root first and the rest off the main
//! thread.

use super::discovery;
use super::mount_registration;
use crate::drives::Drives;

/// The target these lines have always had: filters and past reports know it.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const LOG_TARGET: &str = "cmdr_lib::file_system";

/// Initializes the global volume manager with all discovered volumes.
///
/// This should be called during app startup (after init_watcher_manager).
/// Registers:
/// - "root": the host's local volume (`volumes::root_volume`: the entire filesystem at "/", or
///   the system drive on Windows)
/// - Attached volumes (external drives, USB, etc.)
/// - Cloud drives (Dropbox, iCloud, Google Drive, etc.)
pub fn register_volumes(drives: &Drives) {
    let manager = drives.network.live.registry;
    manager.register(
        &cmdr_fs::volume::root_volume_id(),
        cmdr_volumes::discovery::root_volume(drives.network.host.clone()),
    );
    manager.set_default("root");
    let drives = drives.clone();

    // Attached volumes and cloud drives are discovered and registered OFF the main
    // thread. `register_volumes` runs inside the Tauri `setup` closure (the main
    // thread), and volume discovery touches per-mount metadata that can block for
    // many seconds on a hung network mount; doing it synchronously here froze the
    // whole app at launch, past the point where it could even be force-quit. Root
    // is enough for the default pane; the rest register a moment later and the
    // `volumes-changed` re-emit refreshes the switcher (and SMB connection state).
    // See `crates/cmdr-volumes/src/discovery/DETAILS.md` § "Hung mounts".
    std::thread::Builder::new()
        .name("volume-init".into())
        .spawn(move || {
            register_discovered_volumes(&drives);
            discovery::mark_done();
            drives.network.live.news.volumes_changed();
        })
        .expect("spawn volume-init thread");
}

/// Register the attached volumes, cloud drives, and (Linux) network mounts with
/// the `VolumeManager`. Runs on the `volume-init` helper thread so its blocking
/// metadata syscalls never touch the main thread. See `register_volumes`.
fn register_discovered_volumes(drives: &Drives) {
    // Every mount in the kernel's table, because that's exactly the set path
    // resolution can mint an ID for. Registering only the switcher's rows left
    // a mount anywhere else (a cloud client's `~/pCloud Drive`, a hand-mounted
    // share, a disk image attached with `-mountpoint`) resolving to an ID
    // nothing served, so the pane died on "Volume not found".
    // `mount_registration` carries the full why.
    mount_registration::register_every_mount(&drives.network);

    // Register attached volumes and cloud drives (macOS)
    #[cfg(target_os = "macos")]
    {
        use cmdr_fs::log_private::LogPrivate;
        use cmdr_volumes::discovery::cloud_drives::CloudDrives;

        // The switcher's rows go in with their PRETTY names and their
        // discovery-derived IDs, over the sweep's path-derived names. Same IDs
        // (one funnel), so this replaces nothing: it renames.
        let attached = cmdr_volumes::discovery::get_attached_volumes((drives.row_sources)());
        log::debug!(target: LOG_TARGET, "Registering {} attached volume(s)", attached.len());
        for location in attached {
            let Some(volume) = mount_registration::volume_on_mount(&drives.network, &location.name, &location.path)
            else {
                continue;
            };
            drives.network.live.registry.register(&location.id, volume);
            log::debug!(
                target: LOG_TARGET, "  Registered attached volume: {} -> {}",
                location.id,
                LogPrivate::dir_path(&location.path)
            );
        }

        CloudDrives {
            registry: drives.network.live.registry,
            host: drives.network.host.clone(),
            fda_pending: (drives.row_sources)().fda_pending,
        }
        .register_found(&cmdr_volumes::discovery::get_cloud_drives((drives.row_sources)()));
    }

    // Register mounted volumes, cloud drives, and network mounts (Linux)
    #[cfg(target_os = "linux")]
    {
        use cmdr_fs::log_private::LogPrivate;

        let locations = (drives.list_locations)();
        let non_fav: Vec<_> = locations
            .iter()
            .filter(|l| l.category != cmdr_volumes::discovery::LocationCategory::Favorite)
            .collect();
        log::debug!(target: LOG_TARGET, "Registering {} volume(s)", non_fav.len());
        for location in non_fav {
            let Some(volume) = mount_registration::volume_on_mount(&drives.network, &location.name, &location.path)
            else {
                continue;
            };
            // A share's direct session may be up before this sweep gets here, and `register` would
            // put the slow mount back over it.
            if location.category == cmdr_volumes::discovery::LocationCategory::Network {
                drives.network.live.registry.register_if_absent(&location.id, volume);
            } else {
                drives.network.live.registry.register(&location.id, volume);
            }
            log::debug!(
                target: LOG_TARGET, "  Registered volume: {} -> {}",
                location.id,
                LogPrivate::dir_path(&location.path)
            );
        }
    }
}
