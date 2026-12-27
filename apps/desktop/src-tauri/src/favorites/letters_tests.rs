use super::super::model::Favorite;
use super::*;
use cmdr_fs::testing::test_volume_id;

fn favorite(id: &str, path: &str, shortcut: Option<&str>) -> Favorite {
    Favorite {
        id: id.to_string(),
        path: path.to_string(),
        name: path.to_string(),
        shortcut: shortcut.map(str::to_string),
        volume: None,
    }
}

fn store_of(favorites: Vec<Favorite>) -> FavoritesStore {
    FavoritesStore {
        favorites,
        ..FavoritesStore::default()
    }
}

fn mac_defaults() -> DefaultLetters {
    DefaultLetters {
        favorites: vec![
            ("/Applications".to_string(), 'A'),
            ("/Users/test_user_1/Desktop".to_string(), 'D'),
            ("/Users/test_user_1/Documents".to_string(), 'O'),
            ("/Users/test_user_1/Downloads".to_string(), 'W'),
        ],
        volumes: vec![
            (test_volume_id("root"), 'C'),
            (test_volume_id("network"), 'S'),
            (test_volume_id("cloud-icloud"), 'I'),
        ],
    }
}

fn letter_of_volume<'a>(store: &'a FavoritesStore, id: &str) -> Option<&'a str> {
    store.volume_shortcuts.get(id).map(String::as_str)
}

// -- One letter space --

#[test]
fn favorite_letters_are_unique_case_insensitive_and_survive_readd() {
    let mut store = store_of(vec![favorite("a", "/a", None), favorite("b", "/b", None)]);
    assert!(set_favorite_letter(&mut store, "a", Some("p")));
    assert_eq!(store.favorites[0].shortcut.as_deref(), Some("P"));
    assert!(set_favorite_letter(&mut store, "b", Some("P")));
    assert_eq!(store.favorites[0].shortcut, None);
    assert_eq!(store.favorites[1].shortcut.as_deref(), Some("P"));
    assert!(set_favorite_letter(&mut store, "b", None));
    assert_eq!(store.favorites[1].shortcut, None);
}

#[test]
fn invalid_letter_and_unknown_id_do_not_mutate() {
    let mut store = store_of(vec![favorite("a", "/a", None)]);
    assert!(!set_favorite_letter(&mut store, "a", Some("1")));
    assert!(!set_favorite_letter(&mut store, "a", Some("AB")));
    assert!(!set_favorite_letter(&mut store, "missing", Some("A")));
    assert!(!set_volume_letter(&mut store, &test_volume_id("root"), Some("1")));
    assert!(!set_volume_letter(&mut store, &test_volume_id(""), Some("A")));
    assert!(
        !set_volume_letter(&mut store, &test_volume_id("fav-a"), Some("A")),
        "a favorite's row goes through its own setter"
    );
    assert_eq!(store.favorites[0].shortcut, None);
    assert!(store.volume_shortcuts.is_empty());
}

#[test]
fn a_volume_letter_moves_off_a_favorite_and_back() {
    let mut store = store_of(vec![favorite("a", "/a", Some("D"))]);
    assert!(set_volume_letter(&mut store, &test_volume_id("root"), Some("d")));
    assert_eq!(letter_of_volume(&store, "root"), Some("D"));
    assert_eq!(store.favorites[0].shortcut, None, "one owner per letter");

    assert!(set_favorite_letter(&mut store, "a", Some("D")));
    assert_eq!(letter_of_volume(&store, "root"), None);
    assert_eq!(store.favorites[0].shortcut.as_deref(), Some("D"));
}

#[test]
fn a_volume_letter_moves_off_another_volume_and_clears() {
    let mut store = FavoritesStore::default();
    assert!(set_volume_letter(&mut store, &test_volume_id("smb-a"), Some("N")));
    assert!(set_volume_letter(&mut store, &test_volume_id("smb-b"), Some("N")));
    assert_eq!(letter_of_volume(&store, "smb-a"), None);
    assert_eq!(letter_of_volume(&store, "smb-b"), Some("N"));
    assert!(
        !set_volume_letter(&mut store, &test_volume_id("smb-b"), Some("n")),
        "the same letter again is a no-op"
    );
    assert!(set_volume_letter(&mut store, &test_volume_id("smb-b"), None));
    assert!(store.volume_shortcuts.is_empty());
    assert!(
        !set_volume_letter(&mut store, &test_volume_id("smb-b"), None),
        "clearing nothing changes nothing"
    );
}

#[test]
fn row_letters_key_favorites_by_row_id_and_volumes_by_volume_id() {
    let mut store = store_of(vec![favorite("a", "/a", Some("A")), favorite("b", "/b", None)]);
    set_volume_letter(&mut store, &test_volume_id("root"), Some("C"));
    let letters = row_letters(&store);
    assert_eq!(letters.len(), 2);
    assert_eq!(letters.get("fav-a").map(String::as_str), Some("A"));
    assert_eq!(letters.get("root").map(String::as_str), Some("C"));
}

#[test]
fn a_moved_place_keeps_its_letter_under_its_new_id() {
    let mut store = FavoritesStore::default();
    set_volume_letter(&mut store, &test_volume_id("sftp-old"), Some("N"));
    assert!(follow_volume_id(
        &mut store,
        &test_volume_id("sftp-old"),
        &test_volume_id("sftp-new")
    ));
    assert_eq!(letter_of_volume(&store, "sftp-new"), Some("N"));
    assert_eq!(letter_of_volume(&store, "sftp-old"), None);
    assert!(!follow_volume_id(
        &mut store,
        &test_volume_id("sftp-gone"),
        &test_volume_id("sftp-other")
    ));
}

#[test]
fn a_forgotten_place_frees_its_letter_and_leaves_the_rest() {
    let mut store = store_of(vec![favorite("a", "/a", Some("A"))]);
    set_volume_letter(&mut store, &test_volume_id("sftp-gone"), Some("N"));
    set_volume_letter(&mut store, &test_volume_id("smb-gone"), Some("M"));
    set_volume_letter(&mut store, &test_volume_id("smb-kept"), Some("K"));
    assert!(forget_volume_letters(
        &mut store,
        &[
            test_volume_id("sftp-gone"),
            test_volume_id("smb-gone"),
            test_volume_id("never-lettered")
        ]
    ));
    assert_eq!(letter_of_volume(&store, "sftp-gone"), None);
    assert_eq!(letter_of_volume(&store, "smb-gone"), None);
    assert_eq!(letter_of_volume(&store, "smb-kept"), Some("K"));
    assert_eq!(store.favorites[0].shortcut.as_deref(), Some("A"));
    assert!(
        !forget_volume_letters(&mut store, &[test_volume_id("sftp-gone")]),
        "nothing left to free"
    );
    // The freed letter is free again: a new row takes it without moving anyone's.
    set_volume_letter(&mut store, &test_volume_id("sftp-new"), Some("N"));
    assert_eq!(letter_of_volume(&store, "sftp-new"), Some("N"));
}

// -- Defaults --

#[test]
fn a_fresh_store_gets_every_default() {
    let mut store = store_of(vec![
        favorite("1", "/Applications", None),
        favorite("2", "/Users/test_user_1/Desktop", None),
        favorite("3", "/Users/test_user_1/Documents", None),
        favorite("4", "/Users/test_user_1/Downloads/", None),
    ]);
    assert!(apply_default_letters(&mut store, &mac_defaults()));
    let letters: Vec<Option<&str>> = store.favorites.iter().map(|f| f.shortcut.as_deref()).collect();
    assert_eq!(letters, vec![Some("A"), Some("D"), Some("O"), Some("W")]);
    assert_eq!(letter_of_volume(&store, "root"), Some("C"));
    assert_eq!(letter_of_volume(&store, "network"), Some("S"));
    assert_eq!(letter_of_volume(&store, "cloud-icloud"), Some("I"));
    assert_eq!(store.default_letters, CURRENT_DEFAULT_LETTERS);
}

/// ❌ Never overwrite a letter the user set: a taken letter stays where it is, and a row that has
/// a letter keeps it.
#[test]
fn defaults_never_take_a_users_letter_or_reletter_a_row() {
    let mut store = store_of(vec![
        favorite("apps", "/Applications", Some("X")),
        favorite("work", "/Users/test_user_1/Work", Some("D")),
        favorite("desk", "/Users/test_user_1/Desktop", None),
        favorite("docs", "/Users/test_user_1/Documents", None),
    ]);
    set_volume_letter(&mut store, &test_volume_id("root"), Some("M"));
    set_volume_letter(&mut store, &test_volume_id("smb-testshare"), Some("S"));

    assert!(apply_default_letters(&mut store, &mac_defaults()));

    let by_id = |id: &str| {
        store
            .favorites
            .iter()
            .find(|f| f.id == id)
            .and_then(|f| f.shortcut.clone())
    };
    assert_eq!(by_id("apps").as_deref(), Some("X"), "a customized row keeps its letter");
    assert_eq!(by_id("work").as_deref(), Some("D"), "the user's D stays theirs");
    assert_eq!(by_id("desk"), None, "D is taken, so Desktop goes without");
    assert_eq!(by_id("docs").as_deref(), Some("O"));
    assert_eq!(letter_of_volume(&store, "root"), Some("M"));
    assert_eq!(letter_of_volume(&store, "network"), None, "S is the share's");
    assert_eq!(letter_of_volume(&store, "smb-testshare"), Some("S"));
    assert_eq!(letter_of_volume(&store, "cloud-icloud"), Some("I"));
}

/// Once offered, never again: a default letter the user cleared stays cleared.
#[test]
fn defaults_are_offered_once() {
    let mut store = store_of(vec![favorite("desk", "/Users/test_user_1/Desktop", None)]);
    assert!(apply_default_letters(&mut store, &mac_defaults()));
    set_favorite_letter(&mut store, "desk", None);
    set_volume_letter(&mut store, &test_volume_id("root"), None);
    assert!(!apply_default_letters(&mut store, &mac_defaults()));
    assert_eq!(store.favorites[0].shortcut, None);
    assert_eq!(letter_of_volume(&store, "root"), None);
}

/// A store from before letters had defaults reads as never offered, and keeps its other fields.
#[test]
fn a_store_without_the_new_fields_reads_as_never_offered() {
    let json = r#"{ "_schemaVersion": 1, "favorites": [ { "id": "a", "path": "/a", "name": "a", "shortcut": "Q" } ] }"#;
    let store: FavoritesStore = serde_json::from_str(json).expect("parses");
    assert_eq!(store.default_letters, 0);
    assert!(store.volume_shortcuts.is_empty());
    assert_eq!(store.favorites[0].shortcut.as_deref(), Some("Q"));
}
