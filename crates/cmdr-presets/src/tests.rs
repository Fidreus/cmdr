//! One list in the user's order: saving appends or replaces in place, renaming
//! keeps a preset's place, moves stop at the ends, and the cap refuses a new one.

use super::{Preset, PresetMove, PresetSaveRefusal, delete_in, move_in, rename_in, save_in};

/// A preset with a payload, so a test can tell a replacement from the original.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TestPreset {
    id: String,
    name: String,
    payload: String,
}

impl Preset for TestPreset {
    fn id(&self) -> &str {
        &self.id
    }

    fn set_id(&mut self, id: String) {
        self.id = id;
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

fn preset(id: &str, name: &str) -> TestPreset {
    TestPreset {
        id: id.to_string(),
        name: name.to_string(),
        payload: format!("payload-{id}"),
    }
}

fn names(presets: &[TestPreset]) -> Vec<&str> {
    presets.iter().map(|p| p.name.as_str()).collect()
}

#[test]
fn a_new_name_goes_last_trimmed_so_no_number_moves() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    assert_eq!(save_in(&mut list, preset("c", "  Docs "), 10), Ok(()));
    assert_eq!(names(&list), ["Photos", "Music", "Docs"]);
}

#[test]
fn saving_over_a_taken_name_replaces_that_preset_where_it_stands() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music"), preset("c", "Docs")];
    let mut again = preset("b", " music ");
    again.payload = "edited".to_string();
    assert_eq!(save_in(&mut list, again, 10), Ok(()));
    assert_eq!(names(&list), ["Photos", "music", "Docs"]);
    assert_eq!(list[1].payload, "edited");
    assert_eq!(list[1].id, "b");
}

#[test]
fn saving_over_a_taken_name_under_a_new_id_keeps_the_place_and_takes_the_id() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    assert_eq!(save_in(&mut list, preset("new", "PHOTOS"), 10), Ok(()));
    assert_eq!(names(&list), ["PHOTOS", "Music"]);
    assert_eq!(list[0].id, "new");
}

#[test]
fn a_save_heals_a_list_that_grew_two_presets_with_one_name() {
    let mut list = vec![preset("a", "Photos"), preset("b", "photos"), preset("c", "Music")];
    assert_eq!(save_in(&mut list, preset("x", "Photos"), 10), Ok(()));
    assert_eq!(names(&list), ["Photos", "Music"]);
    assert_eq!(list[0].id, "x");
}

#[test]
fn a_new_preset_past_the_cap_is_refused_and_nothing_moves() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    assert_eq!(
        save_in(&mut list, preset("c", "Docs"), 2),
        Err(PresetSaveRefusal::ListFull { max: 2 }),
        "the UI words the refusal, so it crosses typed"
    );
    assert_eq!(names(&list), ["Photos", "Music"]);
    // Replacing one at the cap is fine: the list doesn't grow.
    assert_eq!(save_in(&mut list, preset("c", "MUSIC"), 2), Ok(()));
    assert_eq!(names(&list), ["Photos", "MUSIC"]);
}

#[test]
fn a_new_preset_never_takes_an_id_the_list_holds_or_an_empty_one() {
    let mut list = vec![preset("a", "Photos")];
    assert_eq!(save_in(&mut list, preset("a", "Music"), 10), Ok(()));
    assert_eq!(save_in(&mut list, preset("", "Docs"), 10), Ok(()));
    assert_eq!(names(&list), ["Photos", "Music", "Docs"]);
    assert_eq!(list[0].id, "a");
    assert_ne!(list[1].id, "a");
    assert!(!list[2].id.is_empty());
}

#[test]
fn a_rename_keeps_the_preset_where_it_stands_with_its_settings() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music"), preset("c", "Docs")];
    assert!(rename_in(&mut list, "b", "  Songs "));
    assert_eq!(names(&list), ["Photos", "Songs", "Docs"]);
    assert_eq!(list[1].id, "b");
    assert_eq!(list[1].payload, "payload-b");
}

#[test]
fn a_rename_onto_a_taken_name_replaces_that_preset() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music"), preset("c", "Docs")];
    assert!(rename_in(&mut list, "c", "photos"));
    assert_eq!(names(&list), ["Music", "photos"]);
    assert_eq!(list[1].id, "c");
}

#[test]
fn a_rename_to_its_own_name_in_another_case_drops_nothing() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    assert!(rename_in(&mut list, "a", "PHOTOS"));
    assert_eq!(names(&list), ["PHOTOS", "Music"]);
}

#[test]
fn a_rename_of_an_unknown_preset_or_to_an_empty_or_same_name_changes_nothing() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    assert!(!rename_in(&mut list, "gone", "Songs"));
    assert!(!rename_in(&mut list, "a", "   "));
    assert!(!rename_in(&mut list, "a", "Photos"), "the same name is no change");
    assert_eq!(names(&list), ["Photos", "Music"]);
}

#[test]
fn a_delete_drops_one_preset_and_the_rest_keep_their_order() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music"), preset("c", "Docs")];
    assert!(delete_in(&mut list, "b"));
    assert_eq!(names(&list), ["Photos", "Docs"]);
    assert!(!delete_in(&mut list, "b"), "a second delete finds nothing");
}

#[test]
fn moving_a_preset_swaps_it_with_its_neighbor() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music"), preset("c", "Docs")];
    assert!(move_in(&mut list, "c", PresetMove::Up));
    assert_eq!(names(&list), ["Photos", "Docs", "Music"]);
    assert!(move_in(&mut list, "a", PresetMove::Down));
    assert_eq!(names(&list), ["Docs", "Photos", "Music"]);
}

#[test]
fn moving_past_either_end_or_an_unknown_preset_changes_nothing() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    assert!(!move_in(&mut list, "a", PresetMove::Up));
    assert!(!move_in(&mut list, "b", PresetMove::Down));
    assert!(!move_in(&mut list, "gone", PresetMove::Up));
    assert_eq!(names(&list), ["Photos", "Music"]);
}

/// Both UIs read these words off the wire.
#[test]
fn the_wire_words_are_camel_case() {
    assert_eq!(
        serde_json::to_value(PresetSaveRefusal::ListFull { max: 2 }).unwrap(),
        serde_json::json!({ "type": "listFull", "max": 2 })
    );
    assert_eq!(serde_json::to_value(PresetMove::Up).unwrap(), "up");
    assert_eq!(
        serde_json::from_value::<PresetMove>("down".into()).unwrap(),
        PresetMove::Down
    );
}
