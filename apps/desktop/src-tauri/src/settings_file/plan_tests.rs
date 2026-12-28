//! From a file to a settled plan, and the plan against the real stores.

use serde_json::json;
use tauri::test::MockRuntime;
use tauri_plugin_store::StoreExt;

use super::*;
use crate::settings_file::transaction::StepFailed;
use crate::settings_file::wire::FileSettingValue;

fn content(sections: Value) -> (Content, Skipped) {
    let mut file = json!({ "format": "cmdr-settings", "formatVersion": 1, "system": std::env::consts::OS });
    file.as_object_mut()
        .expect("an object")
        .extend(sections.as_object().expect("an object").clone());
    Content::read(file.as_object().expect("an object").clone()).expect("it reads")
}

fn verdicts(list: &[(&str, FileValueVerdict)]) -> Vec<CheckedFileValue> {
    list.iter()
        .map(|(id, verdict)| CheckedFileValue {
            id: id.to_string(),
            verdict: *verdict,
        })
        .collect()
}

fn data_dir() -> PathBuf {
    let dir = crate::config::standalone_app_data_dir().expect("a scratch folder");
    std::fs::create_dir_all(&dir).expect("create");
    dir
}

fn settled(
    sections: Value,
    settings: &[(&str, FileValueVerdict)],
    shortcuts: &[(&str, FileValueVerdict)],
) -> (Plan, SettingsImportSummary) {
    let (content, skipped) = content(sections);
    let (settings, shortcuts) = (verdicts(settings), verdicts(shortcuts));
    let verdicts = Verdicts {
        settings: &settings,
        shortcuts: &shortcuts,
    };
    settle(content, skipped, &verdicts, &ManagedPolicy::default(), &data_dir(), "t")
}

const CHANGES: FileValueVerdict = FileValueVerdict::Changes;

#[test]
fn only_what_a_registry_agreed_to_is_planned() {
    let (plan, summary) = settled(
        json!({
            "settings": { "theme.mode": "dark", "listing.stripedRows": true, "listing.showTags": true, "listing.sizeUnit": "x",
                          "agents.enabled": true, "ai.provider": "off" },
            "shortcuts": { "file.copy": ["F5"], "file.move": ["F6"], "made.up": ["F7"] },
        }),
        &[
            ("theme.mode", CHANGES),
            ("listing.stripedRows", FileValueVerdict::Same),
            ("listing.sizeUnit", FileValueVerdict::Invalid),
            ("agents.enabled", CHANGES),
            ("ai.provider", FileValueVerdict::Same),
            // An id the file doesn't hold gets nowhere.
            ("fileOperations.useTrash", CHANGES),
        ],
        &[("file.copy", CHANGES), ("file.move", FileValueVerdict::Same)],
    );
    assert_eq!(plan.settings, [("theme.mode".to_string(), json!("dark"))]);
    assert_eq!(plan.shortcuts, [("file.copy".to_string(), json!(["F5"]))]);
    let dark = FileSetting::new("theme.mode", &json!("dark")).expect("a value");
    assert_eq!(summary.settings, [dark]);
    assert_eq!(summary.shortcuts[0].keys, ["F5"]);
    assert_eq!(
        summary.set_yourself,
        [SetYourself::Setting {
            id: "agents.enabled".to_string(),
            value: FileSettingValue::Bool(true),
        }]
    );
    let mut skipped: Vec<_> = summary
        .skipped
        .iter()
        .map(|item| (item.name.as_str(), item.reason))
        .collect();
    skipped.sort_unstable_by_key(|(name, _)| *name);
    assert_eq!(
        skipped,
        [
            ("listing.showTags", SettingsSkipReason::Invalid),
            ("listing.sizeUnit", SettingsSkipReason::Invalid),
            ("made.up", SettingsSkipReason::Invalid)
        ],
        "no verdict is a no"
    );
}

#[test]
fn what_the_organization_locks_stays_locked() {
    let policy = crate::managed_policy::testing::forcing(&[crate::managed_policy::testing::DISABLE_UPDATES]);
    let (content, skipped) = content(json!({ "settings": { "theme.mode": "dark", "updates.autoCheck": true } }));
    let settings = verdicts(&[("theme.mode", CHANGES), ("updates.autoCheck", CHANGES)]);
    let verdicts = Verdicts {
        settings: &settings,
        shortcuts: &[],
    };
    let (_, summary) = settle(content, skipped, &verdicts, &policy, &data_dir(), "t");
    assert!(summary.set_yourself.is_empty());
    assert_eq!(summary.skipped[0].name, "updates.autoCheck");
    assert_eq!(summary.skipped[0].reason, SettingsSkipReason::Managed);
}

#[test]
fn a_theme_setting_needs_its_file() {
    let setting = json!({ "theme.active": "file:blue.toml" });
    let agreed = [("theme.active", CHANGES)];
    let (plan, _) = settled(json!({ "settings": setting }), &agreed, &[]);
    assert!(plan.settings.is_empty(), "a file nobody has would paint nothing");
    let themes = json!([{ "file": "blue.toml", "text": "accent = \"#4b8fe0\"\n" }]);
    let (plan, summary) = settled(json!({ "settings": setting, "themes": themes }), &agreed, &[]);
    assert_eq!(plan.settings.len(), 1);
    assert_eq!(summary.themes, ["blue.toml"]);
}

#[test]
fn a_second_one_of_the_same_counts_as_here_already() {
    let favorite = |name: &str, path: &str| json!({ "name": name, "path": path });
    let (_, summary) = settled(
        json!({ "favorites": [
            favorite("A", "sftp://testnas.local/a"),
            favorite("A again", "sftp://testnas.local/a/"),
            favorite("B", "sftp://testnas.local/b"),
        ]}),
        &[],
        &[],
    );
    assert_eq!(
        summary.favorites,
        ["A (sftp://testnas.local/a)", "B (sftp://testnas.local/b)"]
    );
    assert_eq!(summary.already_here, 1);
}

struct Fails;

impl Step for Fails {
    fn apply(&mut self) -> Result<(), StepFailed> {
        Err(StepFailed)
    }
    fn undo(&mut self) -> Result<(), StepFailed> {
        Ok(())
    }
}

struct Killed;

impl Step for Killed {
    fn apply(&mut self) -> Result<(), StepFailed> {
        std::panic::panic_any("killed")
    }
    fn undo(&mut self) -> Result<(), StepFailed> {
        unreachable!("a killed app undoes nothing")
    }
}

fn copy_folder(from: &Path, to: &Path) {
    for entry in cmdr_fs::dir_read::read_dir(from).expect("read").flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            std::fs::create_dir(&target).expect("create");
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

/// What every store holds, as the app reads it.
fn state(live: &Live<MockRuntime>) -> String {
    let sorted = |store: &Store<MockRuntime>| {
        let mut entries = store.entries();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    };
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {}",
        sorted(&live.settings),
        sorted(&live.shortcuts),
        favorites::list(),
        favorites::row_shortcuts(),
        sftp_known_servers::all(),
        crate::multi_rename::preset_store::PRESETS.entries(),
        crate::sync::preset_store::PRESETS.entries(),
        themes_folder(&live.data_dir).join("blue.toml").exists(),
    )
}

/// The real stores, stopped after each step in turn: every one is back as it was, and nothing is left
/// for the next launch. Killed after each step: the next launch finds the old files. Then the same plan
/// with nothing in its way.
#[test]
fn an_import_lands_whole_or_not_at_all() {
    let _secrets = crate::test_support::isolate_secrets();
    let app = tauri::test::mock_app();
    app.handle()
        .plugin(tauri_plugin_store::Builder::default().build())
        .expect("the store plugin registers on a mock app");
    let dir = data_dir();
    let store = |file: &str| {
        app.store_builder(dir.join(file))
            .disable_auto_save()
            .build()
            .expect("a store")
    };
    let live = || Live {
        settings: store("settings.json"),
        shortcuts: store("shortcuts.json"),
        data_dir: dir.clone(),
    };
    live().settings.set("theme.mode", "light");
    favorites::list();
    let plan = || {
        settled(
            json!({
                "settings": { "theme.mode": "dark", "listing.showTags": false },
                "shortcuts": { "file.copy": ["F5"] },
                "favorites": [{ "name": "A", "path": "sftp://testnas.local/a" }],
                "servers": { "sftp": [{ "host": "192.0.2.81", "username": "test_user_1" }] },
                "syncPresets": [{ "name": "Backup", "mode": "bothWays", "options": {} }],
                "multiRenamePresets": [{ "name": "Dates", "spec": {
                    "nameMask": "[N]", "extensionMask": "[E]", "search": "", "replace": "", "caseSensitive": false,
                    "firstOnly": false, "includeExtension": false, "regex": false, "substitute": false,
                    "case": "unchanged", "removeDiacritics": false } }],
                "themes": [{ "file": "blue.toml", "text": "accent = \"#4b8fe0\"\n" }],
            }),
            &[("theme.mode", CHANGES), ("listing.showTags", CHANGES)],
            &[("file.copy", CHANGES)],
        )
    };
    let before = state(&live());

    let count = plan().0.steps(live()).len();
    for at in 0..=count {
        let (mut plan, _) = plan();
        let files = plan.files();
        let mut steps = plan.steps(live());
        steps.insert(at, Box::new(Fails));
        let outcome = transaction::run(&dir, &plan.backup, &files, &mut steps);
        assert_eq!(outcome, Err(SettingsFileError::Undone), "stopped at step {at}");
        assert_eq!(state(&live()), before, "stopped at step {at}");
        assert!(!transaction::finish_interrupted(&dir), "stopped at step {at}");
    }

    for at in 0..=count {
        let (mut plan, _) = plan();
        let files = plan.files();
        let on_disk = |dir: &Path| -> Vec<_> { files.iter().map(|file| std::fs::read(dir.join(file)).ok()).collect() };
        let old = on_disk(&dir);
        let mut steps = plan.steps(live());
        steps.insert(at, Box::new(Killed));
        let run = std::panic::AssertUnwindSafe(|| transaction::run(&dir, &plan.backup, &files, &mut steps));
        std::panic::catch_unwind(run).expect_err("killed");
        // What the next launch finds, in a folder of its own: this process still holds the stores.
        let next = crate::test_support::TestDir::new("settings_file_killed");
        copy_folder(&dir, &next);
        assert_eq!(on_disk(&next) == old, at == 0, "killed at step {at}");
        assert!(transaction::finish_interrupted(&next), "killed at step {at}");
        assert!(on_disk(&next) == old, "killed at step {at}: not the old files");

        steps.remove(at);
        transaction::keep_taking_back(&dir, &mut steps, || {});
        assert_eq!(state(&live()), before);
    }

    let (plan, summary) = plan();
    let applied = plan.apply(live()).expect("it lands");
    assert_eq!(applied.settings.len(), 2);
    assert_eq!(live().settings.get("theme.mode"), Some(json!("dark")));
    assert_eq!(live().shortcuts.get("shortcut:file.copy"), Some(json!(["F5"])));
    assert!(favorites::list().iter().any(|favorite| favorite.name == "A"));
    assert!(dir.join("themes/blue.toml").exists());
    let backup = Path::new(&summary.backup_folder);
    let kept: Value =
        serde_json::from_slice(&std::fs::read(backup.join("settings.json")).expect("a copy")).expect("JSON");
    assert_eq!(
        kept,
        json!({ "theme.mode": "light" }),
        "the backup is from before, where the dialog says"
    );
}

#[test]
fn a_full_disk_sends_nobody_to_restart_cmdr() {
    let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
    assert_eq!(
        unsaved(&tauri_plugin_store::Error::Io(full)),
        SettingsFileError::NoBackup
    );
    let not_loaded = tauri_plugin_store::Error::LoadFailed {
        path: "settings.json".into(),
    };
    assert_eq!(unsaved(&not_loaded), SettingsFileError::NotReady);
}
