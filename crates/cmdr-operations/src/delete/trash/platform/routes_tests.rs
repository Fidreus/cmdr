//! The trash routes' decisions (cmdr-reports#164), without a File Provider.

use super::*;

fn cloud_refusal(first: TrashRefusalKind) -> RefusalFacts {
    RefusalFacts {
        first,
        drive: Some(DriveTrash::MacTrash),
        online_only: false,
        locked: false,
        symlink: false,
    }
}

fn icloud_refusal(online_only: bool) -> RefusalFacts {
    RefusalFacts {
        drive: Some(DriveTrash::Synced),
        online_only,
        ..cloud_refusal(TrashRefusalKind::NotPermitted)
    }
}

#[test]
fn a_cloud_drive_permission_refusal_falls_back_to_carbon_core_then_finder_when_allowed() {
    let facts = cloud_refusal(TrashRefusalKind::NotPermitted);
    assert_eq!(
        fallback_routes(facts, FinderFallback::Off),
        vec![TrashRoute::CarbonCore]
    );
    assert_eq!(
        fallback_routes(facts, FinderFallback::On),
        vec![TrashRoute::CarbonCore, TrashRoute::Finder]
    );
}

#[test]
fn a_cloud_drive_missing_trash_falls_back_too() {
    // 3328: `URLForDirectory(.trashDirectory)` flips between an error and a provider
    // `.Trash` from run to run on the same OneDrive item.
    let facts = cloud_refusal(TrashRefusalKind::NoTrashForVolume);
    assert_eq!(
        fallback_routes(facts, FinderFallback::Off),
        vec![TrashRoute::CarbonCore]
    );
}

#[test]
fn a_refusal_outside_a_cloud_drive_keeps_its_own_words() {
    let facts = RefusalFacts {
        drive: None,
        ..cloud_refusal(TrashRefusalKind::NotPermitted)
    };
    assert!(fallback_routes(facts, FinderFallback::On).is_empty());
}

#[test]
fn an_unknown_refusal_in_a_cloud_drive_does_not_fall_back() {
    let facts = cloud_refusal(TrashRefusalKind::Other);
    assert!(fallback_routes(facts, FinderFallback::On).is_empty());
}

#[test]
fn a_locked_cloud_item_does_not_fall_back() {
    // Every route refuses it, and Finder would raise its own question about it.
    let facts = RefusalFacts {
        locked: true,
        ..cloud_refusal(TrashRefusalKind::NotPermitted)
    };
    assert!(fallback_routes(facts, FinderFallback::On).is_empty());
}

#[test]
fn a_cloud_symlink_never_goes_to_finder() {
    // Finder resolves the path through its leaf link and would trash the target.
    let facts = RefusalFacts {
        symlink: true,
        ..cloud_refusal(TrashRefusalKind::NotPermitted)
    };
    assert_eq!(fallback_routes(facts, FinderFallback::On), vec![TrashRoute::CarbonCore]);
}

/// iCloud Drive (cmdr-reports#165, #166): `fileproviderd` refuses it like OneDrive.
/// iCloud's own synced trash goes first, where `trashItemAtURL` and Finder put an
/// item, so it stays in iCloud's Recently Deleted; CarbonCore's `~/.Trash` takes it
/// out of iCloud, which iCloud records as a delete, so it's only the backup.
#[test]
fn an_icloud_refusal_tries_icloud_s_own_trash_then_carbon_core() {
    assert_eq!(
        fallback_routes(icloud_refusal(false), FinderFallback::Off),
        vec![TrashRoute::ProviderTrash, TrashRoute::CarbonCore]
    );
    assert_eq!(
        fallback_routes(icloud_refusal(false), FinderFallback::On),
        vec![TrashRoute::ProviderTrash, TrashRoute::CarbonCore, TrashRoute::Finder]
    );
}

/// CarbonCore downloads an online-only file before it moves it out of the drive,
/// silently and with no way to cancel; iCloud's own trash takes it as it is.
#[test]
fn an_online_only_icloud_file_never_goes_through_carbon_core() {
    assert_eq!(
        fallback_routes(icloud_refusal(true), FinderFallback::Off),
        vec![TrashRoute::ProviderTrash]
    );
    assert_eq!(
        fallback_routes(icloud_refusal(true), FinderFallback::On),
        vec![TrashRoute::ProviderTrash, TrashRoute::Finder]
    );
}

/// A third-party provider's own trash folder is unsynced: an item moved there
/// vanishes locally, which is a delete, not a trash (cmdr-reports#164).
#[test]
fn a_third_party_drive_never_uses_its_own_trash_folder() {
    for online_only in [false, true] {
        let facts = RefusalFacts {
            online_only,
            ..cloud_refusal(TrashRefusalKind::NotPermitted)
        };
        assert!(!fallback_routes(facts, FinderFallback::On).contains(&TrashRoute::ProviderTrash));
    }
}

#[test]
fn trash_names_count_up_past_the_extension() {
    let name = |original: &str, attempt: u32| {
        provider_trash_name(OsStr::new(original), attempt)
            .to_string_lossy()
            .into_owned()
    };
    assert_eq!(name("report.zip", 1), "report.zip");
    assert_eq!(name("report.zip", 2), "report 2.zip");
    assert_eq!(name("archive.tar.gz", 3), "archive.tar 3.gz");
    assert_eq!(name("Photos", 2), "Photos 2");
    assert_eq!(name(".env", 2), ".env 2");
}

#[test]
fn the_first_route_that_lands_wins_and_later_ones_never_run() {
    let mut tried = Vec::new();
    let result = first_that_lands(&[TrashRoute::CarbonCore, TrashRoute::Finder], |route| {
        tried.push(route);
        if route == TrashRoute::CarbonCore {
            Ok("landed")
        } else {
            Err(())
        }
    });
    assert_eq!(result.ok(), Some(("landed", TrashRoute::CarbonCore)));
    assert_eq!(tried, vec![TrashRoute::CarbonCore]);
}

#[test]
fn every_refusal_comes_back_in_order_when_no_route_lands() {
    let result: Result<((), TrashRoute), _> =
        first_that_lands(&[TrashRoute::CarbonCore, TrashRoute::Finder], |route| {
            Err(route.log_name())
        });
    assert_eq!(
        result.err(),
        Some(vec![
            (TrashRoute::CarbonCore, "FSMoveObjectToTrashSync"),
            (TrashRoute::Finder, "Finder"),
        ])
    );
}

#[test]
fn only_a_trash_folder_that_exists_and_refuses_is_unwritable() {
    assert!(trash_folder_refuses_writes(Some(13)), "EACCES");
    assert!(trash_folder_refuses_writes(Some(1)), "EPERM");
    // The OneDrive case: the provider names a `.Trash` that isn't there.
    assert!(!trash_folder_refuses_writes(Some(2)), "ENOENT");
    assert!(!trash_folder_refuses_writes(Some(30)), "EROFS");
    assert!(!trash_folder_refuses_writes(None), "writable");
}
