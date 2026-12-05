//! Profiles: one list in the user's order. Saving appends or replaces in place,
//! renaming keeps a profile's place, and the cap refuses a new one.

use crate::model::{CompareBy, CompareOptions, SyncMode};
use crate::profiles::{
    MAX_PROFILES, ProfileMove, ProfileSaveRefusal, SyncLocation, SyncProfile, delete_in, move_in, rename_in, save_in,
};

fn profile(id: &str, name: &str) -> SyncProfile {
    SyncProfile {
        id: id.to_string(),
        name: name.to_string(),
        left: Some(SyncLocation {
            volume_id: "root".to_string(),
            path: format!("/tmp/test_{id}"),
        }),
        right: None,
        mode: SyncMode::UpdateRight,
        options: CompareOptions::default(),
    }
}

fn names(profiles: &[SyncProfile]) -> Vec<&str> {
    profiles.iter().map(|p| p.name.as_str()).collect()
}

#[test]
fn a_new_name_goes_last_and_a_taken_one_is_replaced_where_it_stands() {
    let mut list = vec![profile("a", "Photos"), profile("b", "Music")];
    save_in(&mut list, profile("c", "  Docs "), MAX_PROFILES).unwrap();
    assert_eq!(names(&list), ["Photos", "Music", "Docs"]);

    let mut edited = profile("d", "photos");
    edited.mode = SyncMode::MirrorRight;
    save_in(&mut list, edited, MAX_PROFILES).unwrap();
    assert_eq!(names(&list), ["photos", "Music", "Docs"]);
    assert_eq!(list[0].mode, SyncMode::MirrorRight);
}

#[test]
fn a_full_list_refuses_a_new_name_but_takes_a_replacement() {
    let mut list = vec![profile("a", "Photos"), profile("b", "Music")];
    assert_eq!(
        save_in(&mut list, profile("c", "Docs"), 2),
        Err(ProfileSaveRefusal::ListFull { max: 2 })
    );
    assert_eq!(names(&list), ["Photos", "Music"]);
    assert_eq!(save_in(&mut list, profile("c", "MUSIC"), 2), Ok(()));
    assert_eq!(names(&list), ["Photos", "MUSIC"]);
}

#[test]
fn a_new_profile_never_takes_an_id_the_list_holds() {
    let mut list = vec![profile("a", "Photos")];
    save_in(&mut list, profile("a", "Music"), MAX_PROFILES).unwrap();
    save_in(&mut list, profile("", "Docs"), MAX_PROFILES).unwrap();
    assert_eq!(names(&list), ["Photos", "Music", "Docs"]);
    assert_eq!(list[0].id, "a");
    assert_ne!(list[1].id, "a");
    assert!(!list[2].id.is_empty());
}

#[test]
fn moves_swap_with_a_neighbor_and_stop_at_the_ends() {
    let mut list = vec![profile("a", "A"), profile("b", "B"), profile("c", "C")];
    assert!(move_in(&mut list, "c", ProfileMove::Up));
    assert_eq!(names(&list), ["A", "C", "B"]);
    assert!(move_in(&mut list, "a", ProfileMove::Down));
    assert_eq!(names(&list), ["C", "A", "B"]);
    assert!(!move_in(&mut list, "c", ProfileMove::Up));
    assert!(!move_in(&mut list, "b", ProfileMove::Down));
    assert!(!move_in(&mut list, "gone", ProfileMove::Up));
}

#[test]
fn a_rename_keeps_the_profile_where_it_stands_and_replaces_a_namesake() {
    let mut list = vec![profile("a", "Photos"), profile("b", "Music"), profile("c", "Docs")];
    assert!(rename_in(&mut list, "b", "  Songs "));
    assert_eq!(names(&list), ["Photos", "Songs", "Docs"]);
    assert!(rename_in(&mut list, "c", "photos"));
    assert_eq!(names(&list), ["Songs", "photos"]);
    assert_eq!(list[1].id, "c");
    assert!(!rename_in(&mut list, "c", "photos"), "the same name is no change");
    assert!(!rename_in(&mut list, "c", "  "));
    assert!(!rename_in(&mut list, "gone", "x"));
}

#[test]
fn a_delete_keeps_the_rest_in_order() {
    let mut list = vec![profile("a", "A"), profile("b", "B"), profile("c", "C")];
    assert!(delete_in(&mut list, "b"));
    assert!(!delete_in(&mut list, "b"));
    assert_eq!(names(&list), ["A", "C"]);
}

/// `sync-profiles.json` holds these words; a profile saved before an option existed
/// still loads with that option's default.
#[test]
fn a_profile_round_trips_through_its_file_words() {
    let mut saved = profile("a", "Photos");
    saved.options.by = CompareBy::SizeOnly;
    let json = serde_json::to_value(&saved).unwrap();
    assert_eq!(json["left"]["volumeId"], "root");
    assert_eq!(json["mode"], "updateRight");
    assert_eq!(serde_json::from_value::<SyncProfile>(json).unwrap(), saved);

    let older: SyncProfile = serde_json::from_str(r#"{"id":"x","name":"Old","mode":"mirrorRight"}"#).unwrap();
    assert_eq!(older.options, CompareOptions::default());
    assert_eq!(older.left, None);
}
