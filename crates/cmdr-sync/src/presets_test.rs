//! A sync preset through the shared list rules, and its file words. The rules'
//! own tests are `cmdr-presets`'.

use crate::model::{CompareBy, CompareOptions, SyncMode};
use crate::presets::{MAX_PRESETS, SyncLocation, SyncPreset, save_in};
use cmdr_fs::volume::root_volume_id;

fn preset(id: &str, name: &str) -> SyncPreset {
    SyncPreset {
        id: id.to_string(),
        name: name.to_string(),
        left: Some(SyncLocation {
            volume_id: root_volume_id(),
            path: format!("/tmp/test_{id}"),
        }),
        right: None,
        mode: SyncMode::UpdateRight,
        options: CompareOptions::default(),
    }
}

#[test]
fn saving_over_a_taken_name_takes_the_new_settings_where_it_stands() {
    let mut list = vec![preset("a", "Photos"), preset("b", "Music")];
    let mut edited = preset("d", "photos");
    edited.mode = SyncMode::MirrorRight;
    save_in(&mut list, edited, MAX_PRESETS).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "photos");
    assert_eq!(list[0].mode, SyncMode::MirrorRight);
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
