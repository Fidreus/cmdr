//! The trash routes' decisions (cmdr-reports#164), without a File Provider.

use super::*;

fn cloud_refusal(first: TrashRefusalKind) -> RefusalFacts {
    RefusalFacts {
        first,
        in_cloud_drive: true,
        locked: false,
        symlink: false,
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
        in_cloud_drive: false,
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
