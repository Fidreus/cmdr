use serde_json::json;

use super::*;
use crate::settings_file::wire::SettingsSkippedItem;

/// A file saved on this OS, with `sections` in it.
fn file(sections: Value) -> Map<String, Value> {
    let mut file = json!({ "format": FORMAT, "formatVersion": 1, "system": std::env::consts::OS });
    let Value::Object(sections) = sections else {
        panic!("sections are an object")
    };
    file.as_object_mut().expect("an object").extend(sections);
    file.as_object().expect("an object").clone()
}

fn read(sections: Value) -> (Content, Vec<(String, SettingsSkipReason)>) {
    let (content, skipped) = Content::read(file(sections)).expect("it reads");
    let named = skipped
        .items
        .into_iter()
        .map(|SettingsSkippedItem { name, reason }| (name, reason))
        .collect();
    (content, named)
}

fn skip(name: &str, reason: SettingsSkipReason) -> (String, SettingsSkipReason) {
    (name.to_string(), reason)
}

#[test]
fn only_our_format_at_our_version_reads() {
    let with = |format: Value, version: Value| {
        let mut map = file(json!({}));
        map.insert("format".to_string(), format);
        map.insert("formatVersion".to_string(), version);
        Content::read(map).map(|_| ())
    };
    assert_eq!(with(json!(FORMAT), json!(1)), Ok(()));
    assert_eq!(with(json!(FORMAT), json!(2)), Err(SettingsFileError::NewerFormat));
    for (format, version) in [
        (json!("other"), json!(1)),
        (json!(null), json!(1)),
        (json!(FORMAT), json!(0)),
        (json!(FORMAT), json!("1")),
        (json!(FORMAT), json!(1.5)),
        (json!(FORMAT), json!(-1)),
    ] {
        assert_eq!(
            with(format.clone(), version.clone()),
            Err(SettingsFileError::NotASettingsFile),
            "{format} {version}"
        );
    }
}

#[test]
fn each_setting_lands_where_its_sort_says() {
    let (content, skipped) = read(json!({ "settings": {
        "theme.mode": "dark",
        "agents.enabled": true,
        "onboarding.termsAcceptedVersion": "9",
        "analytics.email": "test_user_1@example.com",
        "__proto__": { "polluted": true },
        "constructor": 1,
        "listing.stripedRows": { "nested": true },
        "theme.active": "file:../../evil.toml",
    }}));
    assert_eq!(content.settings, [("theme.mode".to_string(), json!("dark"))]);
    assert_eq!(content.set_yourself, [("agents.enabled".to_string(), json!(true))]);
    let mut skipped = skipped;
    skipped.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        skipped,
        [
            skip("__proto__", SettingsSkipReason::Unknown),
            skip("analytics.email", SettingsSkipReason::NotImported),
            skip("constructor", SettingsSkipReason::Unknown),
            skip("listing.stripedRows", SettingsSkipReason::Invalid),
            skip("onboarding.termsAcceptedVersion", SettingsSkipReason::NotImported),
            skip("theme.active", SettingsSkipReason::Invalid),
        ]
    );
}

/// A file an older Cmdr wrote reads without naming a setting that's gone.
#[test]
fn a_retired_setting_is_passed_over_without_a_word() {
    let (content, skipped) = read(json!({ "settings": {
        "fileOperations.maxConflictsToShow": 250,
        "theme.mode": "dark",
    }}));
    assert_eq!(content.settings, [("theme.mode".to_string(), json!("dark"))]);
    assert_eq!(skipped, []);
}

#[test]
fn an_unknown_section_and_a_wrong_one_are_named() {
    let (_, skipped) = read(json!({
        "grants": [{ "all": true }],
        "favorites": "all of them",
        "settings": [],
        "servers": { "ftp": [], "sftp": [3] },
    }));
    for expected in [
        skip("grants", SettingsSkipReason::Unknown),
        skip("favorites", SettingsSkipReason::Invalid),
        skip("settings", SettingsSkipReason::Invalid),
        skip("servers.ftp", SettingsSkipReason::Unknown),
        skip("servers.sftp", SettingsSkipReason::Invalid),
    ] {
        assert!(skipped.contains(&expected), "{expected:?} isn't in {skipped:?}");
    }
}

#[test]
fn a_server_comes_in_without_what_a_file_may_not_say() {
    let (content, skipped) = read(json!({ "servers": {
        "sftp": [{
            "name": "Backup",
            "host": "test_user_1:hunter2@testnas.local",
            "port": 22,
            "username": "test_user_1:hunter2",
            "folder": "/srv",
            "startFolder": "/etc",
            "keyFile": "/dev/zero",
            "password": "hunter2",
            "proxyCommand": "open -a Calculator",
            "pinned": true,
        }],
        "webdav": [
            { "url": "https://u:hunter2@dav.example.test/files?token=hunter2", "username": "test_user_1" },
            { "url": "file:///etc/passwd", "username": "test_user_1" },
        ],
        "s3": [
            { "provider": { "kind": "other", "endpoint": "https://k:hunter2@s3.example.test", "region": null, "pathStyle": true, "sessionToken": "hunter2" }, "accessKeyId": "12345678" },
            { "provider": { "kind": "nonsense" }, "accessKeyId": "12345678" },
        ],
        "nfs": [{ "host": "testnas.local", "port": 0, "export": "/Public", "uid": 501, "gid": 20 }],
        "smbServers": [
            { "address": "testnas.local", "port": 445, "name": "NAS" },
            { "address": "testnas.local/share", "port": 445 },
            { "address": "testnas.local", "port": 70000 },
        ],
        "smbShares": [
            { "server": "Test NAS", "share": "public", "address": "evil.example.test", "mountPath": "/", "serverGuidProof": "authenticated" },
            { "server": "Test NAS", "share": "../x" },
        ],
    }}));
    let servers = content.servers;
    let sftp = &servers.sftp[0];
    assert_eq!(
        (sftp.host.as_str(), sftp.username.as_str()),
        ("testnas.local", "test_user_1")
    );
    assert_eq!(sftp.key_file, None);
    assert_eq!(sftp.start_folder, None, "it's outside the folder the server opens in");
    assert_eq!(servers.with_key_file, ["Backup (sftp://test_user_1@testnas.local:22)"]);
    assert_eq!(servers.webdav.len(), 1);
    assert_eq!(servers.webdav[0].url, "https://dav.example.test/files/");
    assert_eq!(servers.s3.len(), 1);
    assert_eq!(servers.nfs.len(), 1);
    assert_eq!(servers.smb_hosts.len(), 1);
    assert_eq!(servers.smb_shares.len(), 1);
    // The name is what a saved password is found by, so nothing may send it somewhere else.
    assert_eq!(servers.smb_shares[0].row.address, None);
    assert!(!format!("{servers:?}").contains("hunter2"));
    for expected in [
        skip("servers.sftp.password", SettingsSkipReason::Unknown),
        skip("servers.sftp.proxyCommand", SettingsSkipReason::Unknown),
        skip("servers.webdav", SettingsSkipReason::Invalid),
        skip("servers.s3.provider.sessionToken", SettingsSkipReason::Unknown),
        skip("servers.s3", SettingsSkipReason::Invalid),
        skip("servers.smbServers", SettingsSkipReason::Invalid),
        skip("servers.smbShares.address", SettingsSkipReason::Unknown),
        skip("servers.smbShares.mountPath", SettingsSkipReason::Unknown),
        skip("servers.smbShares.serverGuidProof", SettingsSkipReason::Unknown),
        skip("servers.smbShares", SettingsSkipReason::Invalid),
    ] {
        assert!(skipped.contains(&expected), "{expected:?} isn't in {skipped:?}");
    }
}

/// The name alone could pass for a place the person knows.
#[test]
fn a_server_is_named_with_where_it_really_is() {
    let (content, _) = read(json!({ "servers": {
        "s3": [
            { "provider": { "kind": "other", "endpoint": "http://192.0.2.80:9000/", "region": null, "pathStyle": true },
              "accessKeyId": "12345678", "bucket": "photos", "name": "AWS" },
            { "provider": { "kind": "aws", "region": "eu-west-1" }, "accessKeyId": "12345678", "name": "Work" },
        ],
        "smbShares": [{ "server": "Test NAS", "share": "public", "port": 4450 }, { "server": "Test NAS", "share": "public" }],
    }}));
    let s3: Vec<_> = content.servers.s3.iter().map(super::super::servers::s3_label).collect();
    assert_eq!(
        s3,
        [
            "AWS (http://192.0.2.80:9000/photos)",
            "Work (s3.eu-west-1.amazonaws.com)"
        ]
    );
    let shares = content.servers.smb_shares.iter();
    let shares: Vec<_> = shares.map(super::super::servers::smb_share_label).collect();
    assert_eq!(shares, ["smb://Test NAS:4450/public", "smb://Test NAS/public"]);
}

#[test]
fn a_favorite_is_an_absolute_place_on_its_volume() {
    let (content, skipped) = read(json!({ "favorites": [
        { "name": "Srv", "path": "sftp://test_user_1:hunter2@testnas.local:22/srv", "letter": "S",
          "volume": { "id": "sftp-x", "root": "sftp://test_user_1@testnas.local:22", "name": "NAS" } },
        { "name": "Relative", "path": "srv" },
        { "name": "Climbs", "path": "sftp://testnas.local/a/../../b" },
        { "name": "Elsewhere", "path": "sftp://testnas.local/a", "volume": { "id": "x", "root": "sftp://other.local", "name": "" } },
        { "path": "sftp://testnas.local/a" },
        { "name": "Two letters", "path": "sftp://testnas.local/b", "letter": "SS" },
    ]}));
    let kept: Vec<_> = content
        .favorites
        .iter()
        .map(|favorite| (favorite.path.as_str(), favorite.shortcut.as_deref()))
        .collect();
    assert_eq!(
        kept,
        [
            ("sftp://test_user_1@testnas.local:22/srv", Some("S")),
            ("sftp://testnas.local/b", None)
        ]
    );
    assert_eq!(skipped, [skip("favorites", SettingsSkipReason::Invalid)]);
}

#[test]
fn another_systems_shortcuts_and_local_folders_are_skipped() {
    let mut other = file(json!({
        "settings": {
            "theme.mode": "dark",
            "behavior.fileSystemWatching.globalGoToLatestShortcut.binding": "⌃⌥⌘J",
        },
        "shortcuts": { "file.copy": ["⌘C"] },
        "favorites": [
            { "name": "Mine", "path": if cfg!(windows) { "C:/Users/test_user_1" } else { "/Users/test_user_1" } },
            { "name": "NAS", "path": "sftp://testnas.local/srv" },
        ],
    }));
    other.insert("system".to_string(), json!("plan9"));
    let (content, skipped) = Content::read(other).expect("it reads");
    assert!(content.shortcuts.is_empty());
    assert_eq!(content.favorites.len(), 1);
    assert_eq!(content.settings, [("theme.mode".to_string(), json!("dark"))]);
    let reasons: Vec<_> = skipped
        .items
        .iter()
        .map(|item| (item.name.as_str(), item.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            ("Mine", SettingsSkipReason::OtherSystem),
            (SYSTEM_WIDE_KEYS, SettingsSkipReason::OtherSystem),
            ("shortcuts", SettingsSkipReason::OtherSystem)
        ]
    );
}

/// A sync deletes, so a preset never loses the folder it was about.
#[test]
fn a_sync_preset_with_a_folder_that_doesnt_read_is_dropped_whole() {
    let good = json!({ "volumeId": "root", "path": "sftp://testnas.local/a" });
    let preset =
        |left: &Value| json!({ "name": "Backup", "left": left, "right": good, "mode": "mirrorRight", "options": {} });
    let (content, skipped) = read(json!({ "syncPresets": [preset(&json!({ "volumeId": "root", "path": "a/.." }))] }));
    assert!(content.sync_presets.is_empty());
    assert_eq!(skipped, [skip("syncPresets", SettingsSkipReason::Invalid)]);
    let (content, skipped) = read(json!({ "syncPresets": [preset(&good)] }));
    assert_eq!(content.sync_presets.len(), 1);
    assert!(skipped.is_empty(), "{skipped:?}");
}

#[test]
fn a_theme_is_one_file_with_a_bare_name() {
    let theme = |file: &str| json!({ "file": file, "text": "accent = \"#4b8fe0\"\n" });
    let (content, _) = read(json!({ "themes": [
        theme("blue.toml"), theme("../blue.toml"), theme("a/b.toml"), theme("blue.sh"), theme(".blue.toml"), theme("C:blue.toml"),
        { "file": "big.toml", "text": "x".repeat(crate::themes::read::MAX_BYTES as usize + 1) },
    ]}));
    assert_eq!(
        content
            .themes
            .iter()
            .map(|theme| theme.file.as_str())
            .collect::<Vec<_>>(),
        ["blue.toml"]
    );
}

#[test]
fn a_name_from_the_file_cant_play_tricks_on_the_reader() {
    let long = "x".repeat(500);
    let (_, skipped) = read(json!({ "settings": { "a\u{202e}b\nc\u{200b}": 1, long: 1 } }));
    assert_eq!(skipped[0].0, "abc");
    assert_eq!(skipped[1].0.chars().count(), 81);

    let flood: Map<String, Value> = (0..500).map(|n| (format!("k{n}"), json!(1))).collect();
    let (_, skipped) = Content::read(file(json!({ "settings": flood }))).expect("it reads");
    assert_eq!((skipped.items.len(), skipped.more), (50, 450));
}

#[test]
fn what_stays_here_never_goes_out() {
    assert_eq!(setting_out("theme.mode", &json!("dark")), Some(json!("dark")));
    assert_eq!(setting_out("agents.enabled", &json!(true)), Some(json!(true)));
    assert_eq!(
        setting_out(
            "mediaIndex.excludedFolders",
            &json!(["/a:b@c", "sftp://test_user_1:hunter2@testnas.local/a"])
        ),
        Some(json!(["/a:b@c", "sftp://test_user_1@testnas.local/a"]))
    );
    for id in [
        "analytics.email",
        "ai.cloudConsentRevokePending",
        "onboarding.completed",
        "ai.openaiApiKey",
        "_schemaVersion",
    ] {
        assert_eq!(setting_out(id, &json!("x")), None, "{id}");
    }
    let setups = json!({
        "custom": { "model": "m", "baseUrl": "https://u:hunter2@ai.example.test/v1?key=hunter2", "apiKey": "hunter2", "headers": { "Authorization": "hunter2" } },
    });
    let out = setting_out(AI_PROVIDER_SETUPS, &json!(setups.to_string())).expect("it goes");
    assert_eq!(
        out,
        json!(json!({ "custom": { "model": "m", "baseUrl": "https://ai.example.test/v1" } }).to_string())
    );
    assert_eq!(setting_out(AI_PROVIDER_SETUPS, &json!("not json hunter2")), None);
}

/// One record per AI provider is one long text, and only its name gets shown.
#[test]
fn many_ai_setups_still_read() {
    let setups: Map<String, Value> = (0..100)
        .map(|n| {
            (
                format!("provider-{n}"),
                json!({ "model": "m", "baseUrl": "https://ai.example.test/v1" }),
            )
        })
        .collect();
    let text = Value::Object(setups).to_string();
    assert!(text.len() > MAX_TEXT);
    let (content, skipped) = read(json!({ "settings": { AI_PROVIDER_SETUPS: text } }));
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(content.set_yourself.len(), 1);
}

#[test]
fn a_favorite_in_the_home_folder_lands_in_the_readers_own() {
    let home = tilde::home_folder().expect("a home folder");
    let favorite = |path: String| Favorite {
        id: "1".to_string(),
        path,
        name: "Desktop".to_string(),
        shortcut: None,
        volume: None,
    };
    let out = favorite_out(&favorite(format!("{home}/Desktop")));
    assert_eq!(
        out["path"],
        json!("~/Desktop"),
        "the file doesn't say whose home it was"
    );
    assert_eq!(favorite_out(&favorite(home.clone()))["path"], json!("~"));
    // A name that only starts like the home folder's is someone else's.
    let neighbor = format!("{home}2/Desktop");
    assert_eq!(favorite_out(&favorite(neighbor.clone()))["path"], json!(neighbor));

    let (content, skipped) = read(json!({ "favorites": [
        out,
        { "name": "On another drive there", "path": "~/a",
          "volume": { "id": "x", "root": "/nowhere/near/home", "name": "Data" } },
        { "name": "Climbs", "path": "~/../b" },
        { "name": "Someone else's", "path": "~test_user_1/c" },
    ]}));
    let kept: Vec<_> = (content.favorites.iter())
        .map(|favorite| (favorite.path.clone(), favorite.volume.is_some()))
        .collect();
    assert_eq!(kept, [(format!("{home}/Desktop"), false), (format!("{home}/a"), false)]);
    assert_eq!(skipped, [skip("favorites", SettingsSkipReason::Invalid)]);
}

/// Everything a full file holds comes back as it went out, and nothing in it goes unread.
#[test]
fn a_written_file_reads_back_whole() {
    let favorite = Favorite {
        id: "1".to_string(),
        path: "sftp://test_user_1@testnas.local:22/srv".to_string(),
        name: "Srv".to_string(),
        shortcut: Some("S".to_string()),
        volume: Some(FavoriteVolume {
            id: VolumeId::from_wire("sftp-x"),
            root: "sftp://test_user_1@testnas.local:22".to_string(),
            name: "NAS".to_string(),
        }),
    };
    let rename: MultiRenamePreset = serde_json::from_value(json!({ "id": "1", "name": "Dates", "spec": {
        "nameMask": "[YMD] [N]", "extensionMask": "[E]", "search": "", "replace": "", "caseSensitive": false,
        "firstOnly": false, "includeExtension": false, "regex": false, "substitute": false,
        "case": "unchanged", "removeDiacritics": false,
    }}))
    .expect("a preset");
    let sync: SyncPreset = serde_json::from_value(json!({ "id": "1", "name": "Backup", "mode": "bothWays",
        "left": { "volumeId": "x", "path": "sftp://testnas.local/a" } }))
    .expect("a preset");
    let rule = OpenRule {
        extensions: vec!["flac".to_string()],
        open: None,
        view: None,
        edit: None,
    };
    let sections = Sections {
        settings: [("theme.mode".to_string(), json!("dark"))].into_iter().collect(),
        shortcuts: [("file.copy".to_string(), json!([]))].into_iter().collect(),
        favorites: vec![favorite_out(&favorite)],
        letters: [("root".to_string(), json!("R"))].into_iter().collect(),
        servers: Map::new(),
        open_rules: vec![open_rule_out(&rule)],
        send_to_apps: Vec::new(),
        multi_rename_presets: vec![multi_rename_preset_out(&rename)],
        sync_presets: vec![sync_preset_out(&sync)],
        themes: vec![Theme {
            file: "blue.toml".to_string(),
            text: "accent = \"#4b8fe0\"\n".to_string(),
        }],
    };
    let text = write(&sections, "0.66.0", "2026-12-28T10:00:00Z").expect("it writes");
    assert!(text.starts_with("{\n") && text.ends_with("}\n"), "readable: {text}");

    let file = super::super::strict_json::parse(text.as_bytes()).expect("strict JSON");
    let (content, skipped) = Content::read(file).expect("ours");
    assert!(skipped.items.is_empty(), "{:?}", skipped.items);
    assert_eq!(
        content.favorites,
        [Favorite {
            id: content.favorites[0].id.clone(),
            ..favorite
        }]
    );
    assert_eq!(content.multi_rename_presets[0].spec, rename.spec);
    assert_eq!(
        (&content.sync_presets[0].left, content.sync_presets[0].mode),
        (&sync.left, sync.mode)
    );
    assert_eq!(content.themes, sections.themes);
    assert_eq!(content.shortcuts, [("file.copy".to_string(), Vec::new())]);
    assert_eq!(content.open_rules, sections.open_rules);
    assert_eq!(content.letters.len(), 1);
}
