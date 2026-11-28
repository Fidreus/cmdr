use cmdr_fs::volume::{LockedContainer, RoutedKind, VolumeError};

use super::map_volume_error;
use crate::{ArchiveFailureKind, ViewerError};

/// A locked container keeps what an unlock prompt needs, whichever route read it: an
/// archive entry, a 7z inside a restic snapshot, a repo, or a plain read.
#[test]
fn a_locked_container_keeps_its_kind_and_whether_the_last_password_was_rejected() {
    let routes = [
        Some(RoutedKind::Archive),
        Some(RoutedKind::ArchiveInSnapshot),
        Some(RoutedKind::Restic),
        Some(RoutedKind::GitPortal),
        None,
    ];
    for routed in routes {
        for (container, wrong_attempt) in [
            (LockedContainer::Archive, false),
            (LockedContainer::Archive, true),
            (LockedContainer::ResticRepo, false),
        ] {
            let mapped = map_volume_error(
                VolumeError::NeedsPassword {
                    container,
                    wrong_attempt,
                },
                routed,
            );
            assert!(
                matches!(
                    mapped,
                    ViewerError::NeedsPassword { container: c, wrong_attempt: w } if c == container && w == wrong_attempt
                ),
                "{routed:?}, {container:?}, {wrong_attempt}: got {mapped:?}"
            );
        }
    }
}

/// The rest of the archive family still lands on `Archive`, with its typed failure.
#[test]
fn an_unsupported_archive_entry_stays_an_archive_failure() {
    let mapped = map_volume_error(VolumeError::NotSupported, Some(RoutedKind::Archive));
    assert!(
        matches!(
            mapped,
            ViewerError::Archive {
                failure: ArchiveFailureKind::Unsupported,
                ..
            }
        ),
        "got {mapped:?}"
    );
}
