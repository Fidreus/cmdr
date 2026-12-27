//! Every `tauri_specta::Event` payload about a drive, a watched folder, or a repository, and the
//! sinks that emit them for the drives, which speak no Tauri. A mount coming, leaving, or moving
//! goes out through `volume_broadcast`, whose payloads other parts emit too.
//!
//! ❗ A struct name kebab-cases to its wire event name, so renaming one here
//! silently renames the event the frontend listens for.

use std::path::Path;

use cmdr_git::{GitStateSink, RepoInfo};
use cmdr_listing::ListingId;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_specta::Event;

use crate::volume_broadcast::{self, RootChangeKind, VolumeMounted, VolumeRootChanged};
use cmdr_drives::news::DriveNews;

/// The target the lines about a mount's event have always had: filters and past reports know it.
#[cfg(target_os = "linux")]
const MOUNT_LOG_TARGET: &str = "cmdr_lib::volumes::platform::imp::watcher";
#[cfg(not(target_os = "linux"))]
const MOUNT_LOG_TARGET: &str = "cmdr_lib::volumes::platform::lifecycle";

/// Typed `volumes-ejecting-changed` Tauri event. Wraps the ID list in a struct
/// because `tauri_specta::Event` payloads must be named types; the struct name
/// kebab-cases to the wire name.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct VolumesEjectingChanged {
    /// IDs of volumes whose eject is still running (sorted).
    pub volume_ids: Vec<String>,
}

/// `directory-deleted` event: the watched directory itself was deleted.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "directory-deleted")]
pub struct DirectoryDeletedEvent {
    pub listing_id: String,
    pub path: String,
}

/// Tells the pane on `listing_id` that the folder it shows, `path`, is gone.
pub(crate) fn emit_directory_deleted(app: &AppHandle, listing_id: &ListingId, path: &str) {
    let event = DirectoryDeletedEvent {
        listing_id: listing_id.to_string(),
        path: path.to_string(),
    };
    if let Err(emit_err) = event.emit(app) {
        log::warn!(target: "cmdr_lib::file_system::watcher", "Watcher: Failed to emit directory-deleted event: {}", emit_err);
    }
}

/// The drives' news, to every window of the app. With no app, as in a test binary, only what
/// `volume_broadcast` records.
pub(crate) struct AppDriveNews {
    app: Option<AppHandle>,
}

impl AppDriveNews {
    pub(crate) fn new(app: Option<AppHandle>) -> Self {
        Self { app }
    }
}

impl DriveNews for AppDriveNews {
    fn volume_mounted(&self, volume_path: &str) {
        let Some(app) = &self.app else {
            return;
        };
        let payload = VolumeMounted {
            volume_path: volume_path.to_string(),
        };
        match payload.emit(app) {
            Err(e) => log::error!(target: MOUNT_LOG_TARGET, "Failed to emit volume-mounted event: {}", e),
            #[cfg(target_os = "linux")]
            Ok(()) => log::debug!(
                target: MOUNT_LOG_TARGET,
                "Emitted volume-mounted for {}",
                cmdr_fs::log_private::LogPrivate::dir_path(volume_path)
            ),
            #[cfg(not(target_os = "linux"))]
            Ok(()) => {}
        }
    }

    fn volume_left(&self, volume_path: &str, gone_id: Option<String>, served: Option<&str>) {
        volume_broadcast::emit_volume_left(volume_path, gone_id, served);
    }

    fn volume_moved(&self, volume_id: &str, old_root: &str, new_root: &str) {
        volume_broadcast::emit_volume_root_changed(VolumeRootChanged {
            volume_id: volume_id.to_string(),
            old_root: old_root.to_string(),
            new_root: new_root.to_string(),
            old_landing: old_root.to_string(),
            new_landing: new_root.to_string(),
            kind: RootChangeKind::Moved,
        });
    }

    fn ejecting_changed(&self, volume_ids: Vec<String>) {
        let Some(app) = &self.app else {
            return;
        };
        if let Err(e) = (VolumesEjectingChanged { volume_ids }).emit(app) {
            crate::log_error!(target: "eject", "Failed to emit volumes-ejecting-changed: {}", e);
        }
    }
}

/// Typed `git-state-changed` Tauri event. Carries the repo root and a fresh
/// `RepoInfo` snapshot. The `…Payload` suffix wouldn't kebab-case to the existing
/// wire string, so the name is pinned via `event_name`.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "git-state-changed")]
pub struct GitStateChangedPayload {
    pub repo_root: String,
    pub info: RepoInfo,
}

/// Turns a watcher report into what the app does about it: emit the event the
/// chip subscribes to, and re-read every open virtual `.git` listing.
pub struct TauriGitStateSink {
    app: AppHandle,
}

impl TauriGitStateSink {
    /// A sink reporting into `app`.
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl GitStateSink for TauriGitStateSink {
    fn repo_changed(&self, repo_root: &Path, info: RepoInfo) {
        let payload = GitStateChangedPayload {
            repo_root: repo_root.display().to_string(),
            info,
        };
        let _ = payload.emit(&self.app);
        crate::drives_host::git().refresh_virtual_listings(repo_root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A renamed drive moved with everything in it, so a pane deep inside keeps its place. `Edited`
    /// would send it to the drive's top folder.
    #[test]
    fn a_renamed_drive_reaches_the_panes_as_moved() {
        AppDriveNews::new(None).volume_moved("vol-drive-mapping-renamed", "/Volumes/Old", "/Volumes/New");

        let changes = volume_broadcast::volume_root_changes("vol-drive-mapping-renamed");
        let [change] = changes.as_slice() else {
            panic!("one rename is one event: {changes:?}");
        };
        assert_eq!(change.kind, RootChangeKind::Moved);
        assert_eq!(
            (change.old_root.as_str(), change.new_root.as_str()),
            ("/Volumes/Old", "/Volumes/New")
        );
        assert_eq!(
            (change.old_landing.as_str(), change.new_landing.as_str()),
            ("/Volumes/Old", "/Volumes/New")
        );
    }

    #[test]
    fn payload_serializes_with_camel_case_key() {
        let payload = VolumeMounted {
            volume_path: "/Volumes/MyDrive".to_string(),
        };
        let json = serde_json::to_string(&payload).unwrap();
        assert!(json.contains("volumePath"), "expected camelCase 'volumePath' in {json}");
        assert!(json.contains("/Volumes/MyDrive"));
    }

    /// The one thing about the wire event that can't be checked by the compiler:
    /// the field names the frontend reads. `repoRoot` and `info` are what
    /// `git-state-changed` has always carried, and `event_name` pins the event
    /// string itself.
    #[test]
    fn the_payload_serializes_to_the_shape_the_frontend_subscribes_to() {
        let payload = GitStateChangedPayload {
            repo_root: "/repo".to_string(),
            info: RepoInfo {
                repo_root: "/repo".to_string(),
                branch: Some("main".to_string()),
                detached_sha: None,
                unborn: false,
                upstream: Some("origin/main".to_string()),
                ahead: Some(2),
                behind: Some(0),
                is_dirty: true,
            },
        };

        let json = serde_json::to_value(&payload).expect("the payload serializes");
        assert_eq!(json["repoRoot"], "/repo");
        assert_eq!(json["info"]["branch"], "main");
        assert_eq!(json["info"]["upstream"], "origin/main");
        assert_eq!(json["info"]["ahead"], 2);
        assert_eq!(json["info"]["isDirty"], true);
    }
}
