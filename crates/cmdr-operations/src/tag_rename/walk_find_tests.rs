//! What one finding read says about an item: carries the tag, lacks it, unknown (a counted
//! skip), or the walk stops. Pure, so a dead share's answer needs no real share.

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::entry::TagRef;
use cmdr_fs::finder_tags::{TagRename, encode};
use cmdr_fs::volume::VolumeError;

use super::{Finding, Stop, finding};
use crate::testing::app_path_of;

fn path() -> AppPathBuf {
    // `from_wire` reads the HOST's flavor, so a POSIX-shaped literal is `WrongFlavor` on Windows;
    // `app_path_of` falls back to parsing it as the POSIX app path it spells.
    app_path_of(std::path::Path::new("/share/a.txt"))
}

fn value(tags: &[(&str, u8)]) -> Vec<u8> {
    let tags: Vec<TagRef> = tags
        .iter()
        .map(|(name, color)| TagRef {
            name: (*name).to_string(),
            color: *color,
        })
        .collect();
    encode(&tags).expect("encodes")
}

fn rename() -> TagRename {
    TagRename::new("Work", "Job", None).expect("a rename")
}

#[test]
fn a_dead_share_stops_the_walk_instead_of_reading_as_untagged() {
    let answer = Err(VolumeError::DeviceDisconnected("gone".into()));
    assert!(matches!(finding(answer, &path(), &rename()), Err(Stop::Failed(_))));
}

#[test]
fn a_cancelled_read_stops_as_a_cancel() {
    let answer = Err(VolumeError::Cancelled("stop".into()));
    assert!(matches!(finding(answer, &path(), &rename()), Err(Stop::Cancelled)));
}

#[test]
fn an_unreadable_or_undecodable_item_is_unknown_never_untagged() {
    let denied = Err(VolumeError::PermissionDenied {
        path: "/share/a.txt".to_string(),
        raw_os_error: None,
    });
    assert!(matches!(finding(denied, &path(), &rename()), Ok(Finding::Unknown)));
    assert!(matches!(
        finding(Ok(Some(b"garbage".to_vec())), &path(), &rename()),
        Ok(Finding::Unknown)
    ));
}

#[test]
fn a_readable_item_carries_or_lacks_the_tag_and_notes_the_targets_color() {
    assert_eq!(
        finding(Ok(Some(value(&[("work", 0), ("Job", 4)]))), &path(), &rename()).ok(),
        Some(Finding::Carries { target: Some(4) })
    );
    assert_eq!(
        finding(Ok(Some(value(&[("job", 2)]))), &path(), &rename()).ok(),
        Some(Finding::Lacks { target: Some(2) })
    );
    assert_eq!(
        finding(Ok(None), &path(), &rename()).ok(),
        Some(Finding::Lacks { target: None })
    );
}
