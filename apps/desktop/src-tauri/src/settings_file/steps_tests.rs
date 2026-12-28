use cmdr_network::testing::saved_entries::sftp_entry;
use serde_json::json;
use tauri::test::MockRuntime;
use tauri_plugin_store::StoreExt;

use super::*;
use crate::settings_file::content::Content;
use crate::test_support::TestDir;

fn app() -> tauri::App<MockRuntime> {
    let app = tauri::test::mock_app();
    app.handle()
        .plugin(tauri_plugin_store::Builder::default().build())
        .expect("the store plugin registers on a mock app");
    app
}

fn store_at(app: &tauri::App<MockRuntime>, path: &Path) -> Arc<Store<MockRuntime>> {
    app.store_builder(path).disable_auto_save().build().expect("a store")
}

fn on_disk(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("read")).expect("JSON")
}

#[test]
fn keys_go_in_and_come_back_out_in_memory_and_on_disk() {
    let dir = TestDir::new("settings_file_keys");
    let path = dir.join("settings.json");
    let app = app();
    let store = store_at(&app, &path);
    store.set("theme.mode", "light");
    store.save().expect("save");
    let before = on_disk(&path);

    let mut step = PluginStoreKeys::new(
        Arc::clone(&store),
        vec![
            ("theme.mode".into(), json!("dark")),
            ("listing.showTags".into(), json!(false)),
        ],
    );
    step.apply().expect("it lands");
    assert_eq!(
        on_disk(&path),
        json!({ "theme.mode": "dark", "listing.showTags": false })
    );

    step.undo().expect("it comes back out");
    assert_eq!(on_disk(&path), before);
    assert_eq!(
        store.get("listing.showTags"),
        None,
        "unset again, not set to its default"
    );
}

/// A key a window changed while the import ran is that window's: the undo leaves it.
#[test]
fn an_undo_leaves_other_keys_alone() {
    let dir = TestDir::new("settings_file_other_keys");
    let app = app();
    let store = store_at(&app, &dir.join("settings.json"));
    let mut step = PluginStoreKeys::new(Arc::clone(&store), vec![("theme.mode".into(), json!("dark"))]);
    step.apply().expect("it lands");
    store.set("listing.stripedRows", true);
    step.undo().expect("it comes back out");
    assert_eq!(store.get("listing.stripedRows"), Some(json!(true)));
    assert_eq!(store.get("theme.mode"), None);
}

#[test]
fn a_store_that_cant_save_says_so() {
    let dir = TestDir::new("settings_file_unsaved_keys");
    let path = dir.join("settings.json");
    let app = app();
    let store = store_at(&app, &path);
    // A folder in the file's place refuses the rename.
    std::fs::create_dir_all(path.join("in the way")).expect("create");
    let mut step = PluginStoreKeys::new(Arc::clone(&store), vec![("theme.mode".into(), json!("dark"))]);
    assert_eq!(step.apply(), Err(StepFailed));
    assert_eq!(step.undo(), Err(StepFailed), "nothing lands there");
    assert_eq!(store.get("theme.mode"), None, "but the windows' copy is as it was");

    store.set("theme.mode", "light");
    cmdr_fs::dir_read::remove_dir_all(&path).expect("clear the way");
    step.undo().expect("the next try lands");
    assert_eq!(
        on_disk(&path),
        json!({ "theme.mode": "light" }),
        "with what the person set meanwhile"
    );
}

#[test]
fn favorites_go_in_behind_the_persons_own_and_come_back_out() {
    let mine = favorites::list();
    let favorite = |n: u8, letter: Option<&str>| Favorite {
        id: format!("import-{n}"),
        path: format!("sftp://testnas.local/{n}"),
        name: format!("Folder {n}"),
        shortcut: letter.map(str::to_string),
        volume: None,
    };
    let taken = favorites::row_shortcuts()
        .into_values()
        .next()
        .expect("a default letter");
    let mut step = Favorites {
        add: vec![favorite(1, Some(&taken)), favorite(2, Some("Q"))],
        letters: [
            (VolumeId::from_wire("smb-x"), "Z".to_string()),
            (VolumeId::from_wire("smb-y"), taken),
        ]
        .into_iter()
        .collect(),
        added: favorites::Imported::default(),
    };
    step.apply().expect("it lands");
    let now = favorites::list();
    assert_eq!(now[..mine.len()], mine[..]);
    assert_eq!(now[mine.len()].shortcut, None, "the letter is the person's already");
    assert_eq!(now[mine.len() + 1].shortcut.as_deref(), Some("Q"));
    assert_eq!(
        favorites::row_shortcuts()
            .get(&VolumeId::from_wire("smb-x"))
            .map(String::as_str),
        Some("Z")
    );
    assert!(!favorites::row_shortcuts().contains_key(&VolumeId::from_wire("smb-y")));

    step.undo().expect("it comes back out");
    assert_eq!(favorites::list(), mine);
    assert!(!favorites::row_shortcuts().contains_key(&VolumeId::from_wire("smb-x")));
}

#[test]
fn a_list_that_doesnt_reach_the_disk_fails_its_step_and_leaves_no_notice() {
    let mine = favorites::list();
    let file = crate::config::standalone_app_data_dir()
        .expect("a scratch folder")
        .join("favorites.json");
    let kept = file.with_extension("kept");
    std::fs::rename(&file, &kept).expect("move it away");
    std::fs::create_dir_all(file.join("in the way")).expect("create");
    let mut step = Favorites {
        add: vec![Favorite {
            id: "import-1".to_string(),
            path: "sftp://testnas.local/1".to_string(),
            name: "Folder".to_string(),
            shortcut: None,
            volume: None,
        }],
        letters: BTreeMap::new(),
        added: favorites::Imported::default(),
    };
    assert_eq!(step.apply(), Err(StepFailed));

    cmdr_fs::dir_read::remove_dir_all(&file).expect("clear the way");
    std::fs::rename(&kept, &file).expect("put it back");
    step.undo().expect("it comes back out");
    assert_eq!(favorites::list(), mine);
    assert!(unsaved_lists().is_empty());
}

/// Every protocol's server goes in without a dial, a second import of it changes nothing, and the
/// undo takes out only what went in.
#[test]
fn servers_go_in_without_contact_and_come_back_out() {
    let _secrets = crate::test_support::isolate_secrets();
    let dir = TestDir::new("settings_file_servers");
    let mine = sftp_entry("192.0.2.80", false);
    sftp_known_servers::remember(mine.clone());

    let file = json!({ "format": "cmdr-settings", "formatVersion": 1, "servers": {
        "sftp": [
            { "host": "192.0.2.80", "port": mine.port, "username": mine.username, "name": "Not mine", "pinned": true },
            { "host": "192.0.2.81", "username": "test_user_1", "name": "Build box" },
        ],
        "webdav": [{ "url": "https://192.0.2.82/files", "username": "test_user_1" }],
        "s3": [{ "provider": { "kind": "aws", "region": "eu-west-1" }, "accessKeyId": "12345678", "name": "Photos" }],
        "nfs": [{ "host": "192.0.2.83", "export": "/Public", "uid": 501, "gid": 20, "name": "NAS" }],
        "smbServers": [{ "address": "192.0.2.84", "port": 445, "name": "Box" }],
        "smbShares": [{ "server": "192.0.2.84", "share": "public", "directConnection": false, "pinned": true }],
    }});
    let servers = || {
        let map = file.as_object().expect("an object").clone();
        Content::read(map).expect("it reads").0.servers
    };
    let step = || SavedServers {
        add: servers(),
        data_dir: Some(PathBuf::from(dir.as_ref())),
        undo: Vec::new(),
    };
    let dials = cmdr_network::connect_wiring::dials_filed();

    let mut first = step();
    first.apply().expect("they land");
    assert_eq!(first.undo.len(), 7, "five servers, one share, and its switch");
    let mut second = step();
    second.apply().expect("nothing to do");
    assert!(second.undo.is_empty(), "a duplicate isn't added twice");
    assert_eq!(cmdr_network::connect_wiring::dials_filed(), dials, "nothing was dialed");

    let kept = sftp_known_servers::find("192.0.2.80", mine.port, &mine.username).expect("still there");
    assert_eq!((kept.display_name, kept.pinned), (mine.display_name.clone(), false));
    let s3 = s3_known_places::all();
    assert_eq!(s3_known_places::account_name(&s3[0]), "Photos");
    assert_eq!(nfs_known_places::server_name(&nfs_known_places::all()[0]), "NAS");
    let hosts = manual_servers::all(Some(dir.as_ref()));
    assert!(
        hosts[0].awaiting_first_connect,
        "it stays out of discovery until someone opens it"
    );
    assert!(!known_shares::direct_connection_enabled(&["192.0.2.84"], "public"));

    // Somebody removed one meanwhile: the rest still comes out.
    let events = &*crate::network_host::network().events;
    manual_servers::remove_manual_server(&hosts[0].id, Some(dir.as_ref()), events).expect("it's there");
    first.undo().expect("they come back out");
    assert_eq!(sftp_known_servers::all().len(), 1);
    assert!(webdav_known_servers::all().is_empty());
    assert!(s3_known_places::all().is_empty() && nfs_known_places::all().is_empty());
    assert!(manual_servers::all(Some(dir.as_ref())).is_empty());
    assert!(known_shares::saved_shares().is_empty());
    assert!(known_shares::direct_connection_enabled(&["192.0.2.84"], "public"));
}

#[test]
fn a_theme_never_lands_on_a_file_that_turned_up_since() {
    let dir = TestDir::new("settings_file_themes");
    let folder = dir.join("themes");
    std::fs::create_dir(&folder).expect("create");
    std::fs::write(folder.join("red.toml"), "mine").expect("write");
    let theme = |file: &str| Theme {
        file: file.to_string(),
        text: "theirs".to_string(),
    };
    let mut step = Themes {
        folder: folder.clone(),
        add: vec![theme("blue.toml"), theme("red.toml")],
        written: Vec::new(),
    };
    assert_eq!(step.apply(), Err(StepFailed));
    step.undo().expect("blue goes");
    assert!(!folder.join("blue.toml").exists());
    assert_eq!(std::fs::read_to_string(folder.join("red.toml")).expect("read"), "mine");
    assert!(has_theme(&folder, "RED.toml"));
}
