use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::*;
use crate::test_support::TestDir;

/// A step that writes one file, and does it badly on request.
struct FileStep {
    path: PathBuf,
    before: Option<Vec<u8>>,
    applies: bool,
    undoes: bool,
    said: Rc<RefCell<Vec<String>>>,
}

impl Step for FileStep {
    fn apply(&mut self) -> Result<(), StepFailed> {
        self.before = fs::read(&self.path).ok();
        self.say("apply");
        // A step that doesn't work still leaves half a change behind.
        fs::write(&self.path, "imported").expect("write");
        if self.applies { Ok(()) } else { Err(StepFailed) }
    }

    fn undo(&mut self) -> Result<(), StepFailed> {
        self.say("undo");
        if !self.undoes {
            return Err(StepFailed);
        }
        match &self.before {
            Some(bytes) => fs::write(&self.path, bytes).expect("write"),
            None => fs::remove_file(&self.path).expect("remove"),
        }
        Ok(())
    }
}

impl FileStep {
    fn say(&self, what: &str) {
        let name = self.path.file_name().expect("a name").to_string_lossy();
        self.said.borrow_mut().push(format!("{what} {name}"));
    }
}

const FILES: [&str; 3] = ["settings.json", "favorites.json", "shortcuts.json"];

/// A data folder where the third file isn't there yet.
fn data_dir() -> TestDir {
    let dir = TestDir::new("settings_file_transaction");
    fs::write(dir.join("settings.json"), "old settings").expect("write");
    fs::write(dir.join("favorites.json"), "old favorites").expect("write");
    dir
}

fn is_as_before(dir: &Path) -> bool {
    fs::read(dir.join("settings.json")).is_ok_and(|text| text == b"old settings")
        && fs::read(dir.join("favorites.json")).is_ok_and(|text| text == b"old favorites")
        && !dir.join("shortcuts.json").exists()
}

fn steps<'a>(
    dir: &Path,
    fails_at: Option<usize>,
    undoes: bool,
    said: &Rc<RefCell<Vec<String>>>,
) -> Vec<Box<dyn Step + 'a>> {
    FILES
        .iter()
        .enumerate()
        .map(|(at, file)| {
            Box::new(FileStep {
                path: dir.join(file),
                before: None,
                applies: fails_at != Some(at),
                undoes,
                said: Rc::clone(said),
            }) as Box<dyn Step>
        })
        .collect()
}

fn files() -> Vec<String> {
    FILES.iter().map(ToString::to_string).collect()
}

#[test]
fn a_run_that_works_changes_every_file_and_keeps_the_old_ones() {
    let dir = data_dir();
    let said = Rc::default();
    run(
        &dir,
        "2026-12-28_10-00-00",
        &files(),
        &mut steps(&dir, None, true, &said),
    )
    .expect("it works");
    for file in FILES {
        assert_eq!(fs::read(dir.join(file)).expect("read"), b"imported", "{file}");
    }
    let backup = backup_folder(&dir, "2026-12-28_10-00-00");
    assert_eq!(fs::read(backup.join("settings.json")).expect("read"), b"old settings");
    assert_eq!(fs::read(backup.join("favorites.json")).expect("read"), b"old favorites");
    assert!(!backup.join("shortcuts.json").exists(), "there was none to keep");
    assert!(!finish_interrupted(&dir), "nothing is left under way");
}

#[test]
fn a_step_that_fails_takes_every_one_before_it_back_last_first() {
    for at in 0..FILES.len() {
        let dir = data_dir();
        let said = Rc::default();
        let outcome = run(
            &dir,
            "2026-12-28_10-00-00",
            &files(),
            &mut steps(&dir, Some(at), true, &said),
        );
        assert_eq!(outcome, Err(SettingsFileError::Undone), "step {at}");
        assert!(is_as_before(&dir), "step {at}");
        assert!(!finish_interrupted(&dir), "step {at}: nothing is left under way");
        let undone: Vec<String> = FILES[..=at].iter().rev().map(|file| format!("undo {file}")).collect();
        assert_eq!(said.borrow()[at + 1..], undone, "step {at}");
    }
}

#[test]
fn what_an_undo_leaves_behind_the_next_launch_puts_back() {
    for at in 0..FILES.len() {
        let dir = data_dir();
        let outcome = run(
            &dir,
            "2026-12-28_10-00-00",
            &files(),
            &mut steps(&dir, Some(at), false, &Rc::default()),
        );
        assert_eq!(outcome, Err(SettingsFileError::NotUndone), "step {at}");
        assert!(!is_as_before(&dir), "step {at}");
        assert!(finish_interrupted(&dir), "step {at}");
        assert!(is_as_before(&dir), "step {at}");
        assert!(!finish_interrupted(&dir), "step {at}: once is enough");
    }
}

/// The app runs on after an undo that didn't land, and the person goes on changing things: the record
/// goes as soon as the undo lands, or the next launch would take their changes back too.
#[test]
fn an_undo_that_lands_later_leaves_nothing_for_the_next_launch() {
    struct Stubborn {
        path: PathBuf,
        refusals: usize,
        out: bool,
    }
    impl Step for Stubborn {
        fn apply(&mut self) -> Result<(), StepFailed> {
            fs::write(&self.path, "imported").expect("write");
            Err(StepFailed)
        }
        fn undo(&mut self) -> Result<(), StepFailed> {
            if self.refusals > 0 {
                self.refusals -= 1;
                return Err(StepFailed);
            }
            if !std::mem::replace(&mut self.out, true) {
                fs::write(&self.path, "old favorites").expect("write");
            }
            Ok(())
        }
    }
    let dir = data_dir();
    let mut steps = vec![Box::new(Stubborn {
        path: dir.join("favorites.json"),
        refusals: 3,
        out: false,
    })];
    let run = |name: &str, steps: &mut [Box<Stubborn>]| run(&dir, name, &files(), steps);
    assert_eq!(
        run("2026-12-28_10-00-00", &mut steps),
        Err(SettingsFileError::NotUndone)
    );
    assert_eq!(
        run("2026-12-28_10-00-01", &mut steps),
        Err(SettingsFileError::NotReady),
        "another import would lose track of this one's backup"
    );
    let mut waits = 0;
    keep_taking_back(&dir, &mut steps, || waits += 1);
    assert_eq!(waits, 3);
    assert!(is_as_before(&dir));

    fs::write(dir.join("favorites.json"), "changed since").expect("write");
    assert!(!finish_interrupted(&dir));
    assert_eq!(fs::read(dir.join("favorites.json")).expect("read"), b"changed since");
}

/// Killed at every point after the record: the files changed so far, and nothing ran after.
#[test]
fn an_app_killed_partway_starts_as_it_was() {
    struct Killed;
    impl Step for Killed {
        fn apply(&mut self) -> Result<(), StepFailed> {
            std::panic::panic_any("killed")
        }
        fn undo(&mut self) -> Result<(), StepFailed> {
            unreachable!("a killed app undoes nothing")
        }
    }
    for at in 0..=FILES.len() {
        let dir = data_dir();
        let mut steps = steps(&dir, None, true, &Rc::default());
        steps.insert(at, Box::new(Killed));
        let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(&dir, "2026-12-28_10-00-00", &files(), &mut steps)
        }));
        assert!(killed.is_err());
        assert_eq!(is_as_before(&dir), at == 0, "killed at step {at}");
        assert!(finish_interrupted(&dir), "killed at step {at}");
        assert!(is_as_before(&dir), "killed at step {at}");
    }
}

#[test]
fn without_a_whole_backup_nothing_runs() {
    let dir = data_dir();
    let said: Rc<RefCell<Vec<String>>> = Rc::default();
    // A folder where a store's file should be can't be copied.
    fs::create_dir(dir.join("shortcuts.json")).expect("create");
    let outcome = run(
        &dir,
        "2026-12-28_10-00-00",
        &files(),
        &mut steps(&dir, None, true, &said),
    );
    assert_eq!(outcome, Err(SettingsFileError::NoBackup));
    assert!(said.borrow().is_empty());
    assert!(!backup_folder(&dir, "2026-12-28_10-00-00").exists());
    assert!(!finish_interrupted(&dir));
}

#[test]
fn a_backup_never_lands_in_an_older_one() {
    let dir = data_dir();
    let old = backup_folder(&dir, "2026-12-28_10-00-00");
    fs::create_dir_all(&old).expect("create");
    fs::write(old.join("settings.json"), "older").expect("write");
    let said: Rc<RefCell<Vec<String>>> = Rc::default();
    let outcome = run(
        &dir,
        "2026-12-28_10-00-00",
        &files(),
        &mut steps(&dir, None, true, &said),
    );
    assert_eq!(outcome, Err(SettingsFileError::NoBackup));
    assert!(said.borrow().is_empty());
    assert_eq!(fs::read(old.join("settings.json")).expect("still there"), b"older");
}

#[test]
fn a_record_that_points_elsewhere_restores_nothing() {
    for backup in ["../elsewhere", "/etc", "C:\\x", ""] {
        let dir = data_dir();
        fs::write(dir.join(RECORD), serde_json::json!({ "backup": backup }).to_string()).expect("write");
        assert!(finish_interrupted(&dir));
        assert!(is_as_before(&dir), "{backup}");
    }
    assert!(!is_plain_relative("themes/../../x"));
    assert!(is_plain_relative("themes/blue.toml"));
}

/// Kept, the record would undo whatever the person changes later, at some launch far away.
#[test]
fn a_record_whose_backup_is_gone_is_dropped() {
    let dir = data_dir();
    let record = dir.join(RECORD);
    let write = |text: &str| fs::write(&record, text).expect("write");
    let backup = backup_folder(&dir, "2026-12-28_10-00-00");
    let named = r#"{ "backup": "2026-12-28_10-00-00" }"#;

    write("{ \"backu");
    assert!(finish_interrupted(&dir));
    assert!(!record.exists(), "a record cut short");

    write(named);
    assert!(finish_interrupted(&dir));
    assert!(!record.exists(), "no folder");

    fs::create_dir_all(&backup).expect("create");
    fs::write(backup.join(MANIFEST), "[{").expect("write");
    write(named);
    assert!(finish_interrupted(&dir));
    assert!(!record.exists(), "a manifest cut short");
    assert!(is_as_before(&dir));
}

/// One copy is gone for good, another store's file can't be written right now: the record stays for
/// the second one, whichever comes first.
#[test]
fn a_file_that_may_go_back_later_keeps_the_record() {
    for blocked_first in [true, false] {
        let dir = data_dir();
        let backup = backup_folder(&dir, "2026-12-28_10-00-00");
        fs::create_dir_all(&backup).expect("create");
        fs::write(backup.join("copy.json"), "{}").expect("write");
        // A folder in the way: the write can't replace it.
        fs::create_dir_all(dir.join("blocked.json").join("inside")).expect("create");
        let mut manifest = vec![
            Before {
                file: "blocked.json".to_string(),
                copy: Some("copy.json".to_string()),
            },
            Before {
                file: "gone.json".to_string(),
                copy: Some("no-such-copy.json".to_string()),
            },
        ];
        if !blocked_first {
            manifest.reverse();
        }
        write_json(&backup.join(MANIFEST), &manifest).expect("write");
        fs::write(dir.join(RECORD), r#"{ "backup": "2026-12-28_10-00-00" }"#).expect("write");
        assert!(finish_interrupted(&dir));
        assert!(dir.join(RECORD).exists(), "blocked first: {blocked_first}");
    }
}

#[test]
fn only_the_newest_backups_stay() {
    let dir = data_dir();
    let backups = dir.join(BACKUPS_FOLDER);
    for day in 10..18 {
        fs::create_dir_all(backups.join(format!("2026-12-{day}_10-00-00"))).expect("create");
    }
    fs::create_dir_all(backups.join("mine")).expect("create");
    run(
        &dir,
        "2026-12-28_10-00-00",
        &files(),
        &mut steps(&dir, None, true, &Rc::default()),
    )
    .expect("it works");
    let mut left: Vec<String> = cmdr_fs::dir_read::read_dir(&backups)
        .expect("read")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    left.sort_unstable();
    assert_eq!(
        left,
        [
            "2026-12-14_10-00-00",
            "2026-12-15_10-00-00",
            "2026-12-16_10-00-00",
            "2026-12-17_10-00-00",
            "2026-12-28_10-00-00",
            "mine"
        ]
    );
}

#[test]
fn two_backups_in_one_second_get_two_names() {
    let dir = data_dir();
    let first = new_backup_name(&dir);
    assert!(is_backup_name(&first), "{first}");
    fs::create_dir_all(backup_folder(&dir, &first)).expect("create");
    let second = new_backup_name(&dir);
    assert_ne!(first, second);
    assert!(is_backup_name(&second), "{second}");
}
