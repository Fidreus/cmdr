//! The profiles file: the list's order survives a restart, an edit that changes
//! nothing writes nothing, and an unreadable or unknown-version file is set aside.
//! The list ops themselves are `cmdr_sync::profiles`', tested there.

use cmdr_sync::model::{CompareBy, CompareOptions, SyncMode};
use cmdr_sync::profiles::{
    MAX_PROFILES, ProfileMove, SyncLocation, SyncProfile, delete_in, move_in, rename_in, save_in,
};

use super::profile_store::ProfileStore;

fn profile(id: &str, name: &str) -> SyncProfile {
    SyncProfile {
        id: id.to_string(),
        name: name.to_string(),
        left: Some(SyncLocation {
            volume_id: "root".to_string(),
            path: format!("/test_data/{id}"),
        }),
        right: None,
        mode: SyncMode::MirrorRight,
        options: CompareOptions {
            by: CompareBy::SizeOnly,
            time_offset_secs: 3_600,
            ..CompareOptions::default()
        },
    }
}

fn names(profiles: &[SyncProfile]) -> Vec<&str> {
    profiles.iter().map(|p| p.name.as_str()).collect()
}

fn save(store: &ProfileStore, path: &std::path::Path, p: SyncProfile) -> Vec<SyncProfile> {
    store.edit_at(Some(path), "a save", |list| save_in(list, p, MAX_PROFILES).is_ok())
}

#[test]
fn the_order_and_settings_survive_a_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sync-profiles.json");

    let writer = ProfileStore::new();
    save(&writer, &path, profile("a", "Photos"));
    save(&writer, &path, profile("b", "Music"));
    let answer = save(&writer, &path, profile("c", "Docs"));
    assert_eq!(names(&answer), ["Photos", "Music", "Docs"], "an edit answers the list");
    writer.edit_at(Some(&path), "a move", |list| move_in(list, "c", ProfileMove::Up));

    let reader = ProfileStore::new();
    reader.load_at(&path);
    let reloaded = reader.entries();
    assert_eq!(names(&reloaded), ["Photos", "Docs", "Music"]);
    assert_eq!(reloaded[0], profile("a", "Photos"), "every setting round-trips");
}

#[test]
fn a_rename_and_a_delete_persist() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sync-profiles.json");
    let writer = ProfileStore::new();
    save(&writer, &path, profile("a", "Photos"));
    save(&writer, &path, profile("b", "Music"));
    writer.edit_at(Some(&path), "a rename", |list| rename_in(list, "a", "Pictures"));
    writer.edit_at(Some(&path), "a delete", |list| delete_in(list, "b"));

    let reader = ProfileStore::new();
    reader.load_at(&path);
    assert_eq!(names(&reader.entries()), ["Pictures"]);
}

#[test]
fn the_file_carries_its_schema_version() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sync-profiles.json");
    save(&ProfileStore::new(), &path, profile("a", "Photos"));
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(stored["_schemaVersion"], 1);
    assert_eq!(stored["entries"][0]["mode"], "mirrorRight");
}

#[test]
fn an_edit_that_changes_nothing_leaves_the_file_untouched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sync-profiles.json");
    let store = ProfileStore::new();
    save(&store, &path, profile("a", "Photos"));
    std::fs::remove_file(&path).expect("remove");

    store.edit_at(Some(&path), "a delete", |list| delete_in(list, "gone"));

    assert!(!path.exists(), "a no-op edit shouldn't rewrite the file");
}

#[test]
fn no_file_is_an_empty_list() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = ProfileStore::new();
    store.load_at(&dir.path().join("sync-profiles.json"));
    assert!(store.entries().is_empty());
}

#[test]
fn an_unreadable_profiles_file_is_set_aside_and_the_list_starts_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sync-profiles.json");
    std::fs::write(&path, "{not json").expect("write garbage");

    let notices = crate::state_recovery::testing::capture_recoveries();
    let store = ProfileStore::new();
    store.load_at(&path);
    assert!(store.entries().is_empty());
    assert_eq!(crate::state_recovery::testing::kept_copies(&path).len(), 1);
    assert_eq!(notices.recoveries().len(), 1);
}

#[test]
fn a_file_from_a_newer_format_is_set_aside_not_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sync-profiles.json");
    let entries = serde_json::to_value([profile("a", "Photos")]).expect("serializes");
    std::fs::write(
        &path,
        serde_json::json!({ "_schemaVersion": 2, "entries": entries }).to_string(),
    )
    .expect("write");

    let _notices = crate::state_recovery::testing::capture_recoveries();
    let store = ProfileStore::new();
    store.load_at(&path);
    assert!(store.entries().is_empty());
    assert_eq!(crate::state_recovery::testing::kept_copies(&path).len(), 1);
}
