//! Presets: one list in the user's order. Saving appends or replaces in place,
//! renaming keeps a preset's place, and the cap refuses a new one.

use crate::model::{CompareBy, CompareOptions, SyncMode};
use crate::presets::{
    MAX_PRESETS, SyncLocation, SyncPreset, SyncPresetMove, SyncPresetSaveRefusal, delete_in, move_in, rename_in,
    save_in,
};

fn preset(id: &str, name: &str) -> SyncPreset {
    SyncPreset {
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

fn names(presets: &[SyncPreset]) -> Vec<&str> {
    presets.iter().map(|p| p.name.as_str()).collect()
}

#[test]
fn a_new_name_goes_last_and_a_taken_one_is_replaced_where_it_stands() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    save_in(&mut list, preset("c", "  Docs "), MAX_PRESETS).unwrap();
    assert_eq!(names(&list), ["Photos", "Music", "Docs"]);

    let mut edited = preset("d", "photos");
    edited.mode = SyncMode::MirrorRight;
    save_in(&mut list, edited, MAX_PRESETS).unwrap();
    assert_eq!(names(&list), ["photos", "Music", "Docs"]);
    assert_eq!(list[0].mode, SyncMode::MirrorRight);
}

#[test]
fn a_full_list_refuses_a_new_name_but_takes_a_replacement() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    assert_eq!(
        save_in(&mut list, preset("c", "Docs"), 2),
        Err(SyncPresetSaveRefusal::ListFull { max: 2 })
    );
    assert_eq!(names(&list), ["Photos", "Music"]);
    assert_eq!(save_in(&mut list, preset("c", "MUSIC"), 2), Ok(()));
    assert_eq!(names(&list), ["Photos", "MUSIC"]);
}

#[test]
fn a_new_preset_never_takes_an_id_the_list_holds() {
    let mut list = vec![preset("a", "Photos")];
    save_in(&mut list, preset("a", "Music"), MAX_PRESETS).unwrap();
    save_in(&mut list, preset("", "Docs"), MAX_PRESETS).unwrap();
    assert_eq!(names(&list), ["Photos", "Music", "Docs"]);
    assert_eq!(list[0].id, "a");
    assert_ne!(list[1].id, "a");
    assert!(!list[2].id.is_empty());
}

#[test]
fn moves_swap_with_a_neighbor_and_stop_at_the_ends() {
    let mut list = vec![preset("a", "A"), preset("b", "B"), preset("c", "C")];
    assert!(move_in(&mut list, "c", SyncPresetMove::Up));
    assert_eq!(names(&list), ["A", "C", "B"]);
    assert!(move_in(&mut list, "a", SyncPresetMove::Down));
    assert_eq!(names(&list), ["C", "A", "B"]);
    assert!(!move_in(&mut list, "c", SyncPresetMove::Up));
    assert!(!move_in(&mut list, "b", SyncPresetMove::Down));
    assert!(!move_in(&mut list, "gone", SyncPresetMove::Up));
}

#[test]
fn a_rename_keeps_the_preset_where_it_stands_and_replaces_a_namesake() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music"), preset("c", "Docs")];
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
    let mut list = vec![preset("a", "A"), preset("b", "B"), preset("c", "C")];
    assert!(delete_in(&mut list, "b"));
    assert!(!delete_in(&mut list, "b"));
    assert_eq!(names(&list), ["A", "C"]);
}

/// `sync-presets.json` holds these words; a preset saved before an option existed
/// still loads with that option's default.
#[test]
fn a_preset_round_trips_through_its_file_words() {
    let mut saved = preset("a", "Photos");
    saved.options.by = CompareBy::SizeOnly;
    let json = serde_json::to_value(&saved).unwrap();
    assert_eq!(json["left"]["volumeId"], "root");
    assert_eq!(json["mode"], "updateRight");
    assert_eq!(serde_json::from_value::<SyncPreset>(json).unwrap(), saved);

    let older: SyncPreset = serde_json::from_str(r#"{"id":"x","name":"Old","mode":"mirrorRight"}"#).unwrap();
    assert_eq!(older.options, CompareOptions::default());
    assert_eq!(older.left, None);
}
