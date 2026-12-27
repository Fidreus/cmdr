use std::cell::RefCell;
use std::fs;
use std::time::Duration;

use cmdr_fs::testing::{TestDir, test_volume_id};

use super::*;
use crate::ids::{LogEntryId, Millis};
use crate::session::{Event, NewSession, OpenAnswer, RemoteFile, Settings, Status, UploadAnswer};

const SETTINGS: Settings = Settings {
    auto_upload: true,
    quiet_period: Duration::from_secs(1),
    keep_originals_up_to: 100,
};

/// A store with one session, open on `site.conf` holding "original".
struct Rig {
    dir: TestDir,
    store: SessionStore,
    id: SessionId,
    name: LocalName,
    session: Session<u32>,
    trashed: RefCell<Vec<(String, String)>>,
}

impl Rig {
    fn opening() -> Self {
        Self::opening_of("site.conf")
    }

    fn opening_of(server_name: &str) -> Self {
        let dir = TestDir::new("remote_edit_store");
        let store = SessionStore::new(dir.join("remote-edits")).expect("a store");
        let id = SessionId::fresh();
        let (session, _) = Session::open(NewSession {
            file: RemoteFile {
                volume: test_volume_id("server"),
                path: format!("/etc/{server_name}"),
            },
            server_name: server_name.to_string(),
            log_entry: LogEntryId::try_from("entry-1".to_string()).expect("an id"),
            listed: true,
        });
        store.create(&id).expect("folders");
        store.save(&id, &session).expect("a record");
        let rig = Self {
            dir,
            store,
            id,
            name: LocalName::of(server_name),
            session,
            trashed: RefCell::default(),
        };
        rig.download("original");
        rig
    }

    fn open() -> Self {
        Self::open_of("site.conf")
    }

    fn open_of(server_name: &str) -> Self {
        let mut rig = Self::opening_of(server_name);
        let (hash, bytes) = rig.store.accept_download(&rig.id, &rig.name).expect("accepted");
        rig.tell(Event::Opened(OpenAnswer::Ready { look: 1, hash, bytes }));
        rig
    }

    fn tell(&mut self, event: Event<u32>) -> Vec<Effect<u32>> {
        let (session, effects) = self.session.clone().step(event, Millis(5), &SETTINGS);
        self.session = session;
        if effects.contains(&Effect::SaveRecord) {
            self.store.save(&self.id, &self.session).expect("a record");
        }
        effects
    }

    fn download(&self, content: &str) {
        use std::io::Write as _;
        let path = self.store.incoming(&self.id).expect("a path");
        let mut file = private_file::create_new(&path).expect("a new file");
        file.write_all(content.as_bytes()).expect("written");
    }

    fn copy(&self) -> PathBuf {
        self.store.copy_path(&self.id, &self.name)
    }

    fn folder(&self) -> PathBuf {
        self.dir.join("remote-edits").join(self.id.as_str())
    }

    /// Where a launch puts the n-th save a crash left behind.
    fn older(&self, n: u32) -> PathBuf {
        self.folder().join(OLDER).join(n.to_string()).join("site.conf")
    }

    fn edit(&self, content: &str) {
        fs::write(self.copy(), content).expect("saved");
    }

    /// Plays the Trash: remembers the name and the content, and takes the file.
    fn trash(&self, path: &Path) -> io::Result<()> {
        let name = path.file_name().expect("a name").to_string_lossy().into_owned();
        self.trashed.borrow_mut().push((name, fs::read_to_string(path)?));
        fs::remove_file(path)
    }

    fn end(&self, saved: &str, how: EndHow) -> EndAnswer {
        let saved = ContentHash::of(saved.as_bytes());
        self.store
            .end(&self.id, &self.name, saved, how, &|path| self.trash(path))
    }

    fn found(&self) -> Vec<Found<u32>> {
        self.store.found_at_launch(Millis(5)).expect("listed")
    }

    fn orphan(&self) -> (Vec<PathBuf>, OrphanReason) {
        match self.found().pop() {
            Some(Found::Orphan { files, reason, .. }) => (files, reason),
            other => panic!("no orphan: {other:?}"),
        }
    }

    fn resumed(&self) -> (Session<u32>, Vec<Effect<u32>>) {
        match self.found().pop() {
            Some(Found::Session { session, effects, .. }) => (session, effects),
            other => panic!("no session: {other:?}"),
        }
    }
}

fn refuse(_: &Path) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::PermissionDenied))
}

#[test]
fn a_snapshot_is_what_the_copy_held_and_nothing_changes_it() {
    let rig = Rig::open();
    rig.edit("a");
    let read = rig.store.read_copy(&rig.id, &rig.name, Ticket(3), true);
    let hash = ContentHash::of(b"a");
    assert_eq!(read, ReadAnswer::Holds { hash, bytes: 1 });
    rig.edit("later");
    let snapshot = rig.store.snapshot_path(&rig.id, Ticket(3));
    assert_eq!(fs::read_to_string(&snapshot).unwrap(), "a");
    rig.store.drop_snapshot(&rig.id, Ticket(3)).unwrap();
    rig.store.drop_snapshot(&rig.id, Ticket(3)).unwrap();
    assert!(!snapshot.exists());
}

#[test]
fn a_missing_copy_reads_as_trouble_and_leaves_no_snapshot() {
    let rig = Rig::open();
    fs::remove_file(rig.copy()).unwrap();
    for keep in [true, false] {
        let read = rig.store.read_copy(&rig.id, &rig.name, Ticket(3), keep);
        assert_eq!(read, ReadAnswer::Trouble(CopyTrouble::Missing));
    }
    assert!(!rig.store.snapshot_path(&rig.id, Ticket(3)).exists());
}

#[test]
fn replacing_the_copy_sends_what_it_held_to_the_trash() {
    let rig = Rig::open();
    rig.edit("mine");
    rig.download("theirs");
    let mine = ContentHash::of(b"mine");
    let refused = rig.store.replace_copy(&rig.id, &rig.name, mine, &refuse);
    assert_eq!(refused, Err(ReloadAnswer::<u32>::NotReplaced(Refusal::Trash)));
    assert_eq!(fs::read_to_string(rig.copy()).unwrap(), "mine");

    let replaced = rig
        .store
        .replace_copy::<u32>(&rig.id, &rig.name, mine, &|path| rig.trash(path));
    assert_eq!(replaced, Ok(ContentHash::of(b"theirs")));
    assert_eq!(fs::read_to_string(rig.copy()).unwrap(), "theirs");
    assert_eq!(*rig.trashed.borrow(), [("site.conf".to_string(), "mine".to_string())]);
}

/// An editor that saves before the replacement, or right after the copy went to the Trash.
#[test]
fn a_save_nobody_was_asked_about_stays_in_place() {
    let rig = Rig::open();
    rig.edit("first");
    rig.download("theirs");
    let stays = |content: &str| {
        let hash = ContentHash::of(content.as_bytes());
        Err(ReloadAnswer::<u32>::CopyDiffers { hash })
    };
    let asked = ContentHash::of(b"original");
    let trash = |path: &Path| rig.trash(path);
    assert_eq!(
        rig.store.replace_copy(&rig.id, &rig.name, asked, &trash),
        stays("first")
    );
    assert!(rig.trashed.borrow().is_empty());

    let asked = ContentHash::of(b"first");
    let replaced = rig.store.replace_copy(&rig.id, &rig.name, asked, &|path| {
        rig.trash(path)?;
        rig.edit("second");
        Ok(())
    });
    assert_eq!(replaced, stays("second"));
    assert_eq!(*rig.trashed.borrow(), [("site.conf".to_string(), "first".to_string())]);
    assert_eq!(fs::read_to_string(rig.copy()).unwrap(), "second");
}

#[test]
fn trashing_an_edit_takes_the_one_that_was_there_when_asked() {
    let rig = Rig::open();
    rig.edit("late");
    let asked = |content: &str| EndHow::TrashEdit {
        edit: Some(ContentHash::of(content.as_bytes())),
    };
    let hash = ContentHash::of(b"late");
    assert_eq!(rig.end("original", asked("mine")), EndAnswer::CopyDiffers { hash });
    assert!(rig.trashed.borrow().is_empty());
    assert_eq!(rig.end("original", asked("late")), EndAnswer::Ended);
    assert_eq!(rig.trashed.borrow().len(), 1);
}

#[test]
fn ending_checks_the_copy_one_last_time() {
    let rig = Rig::open();
    rig.edit("late");
    let hash = ContentHash::of(b"late");
    assert_eq!(
        rig.end("original", EndHow::OnlyIfSaved),
        EndAnswer::CopyDiffers { hash }
    );
    assert!(rig.copy().exists());
    assert_eq!(rig.end("late", EndHow::OnlyIfSaved), EndAnswer::Ended);
    assert!(!rig.folder().exists());
    assert!(rig.trashed.borrow().is_empty());
}

#[test]
fn ending_trashes_the_edit_and_whatever_was_saved_beside_it() {
    let rig = Rig::open();
    rig.edit("mine");
    fs::write(rig.copy().with_file_name("notes.txt"), "saved as").unwrap();
    fs::write(rig.copy().with_file_name(".DS_Store"), "junk").unwrap();
    let saved = ContentHash::of(b"original");
    let edit = Some(ContentHash::of(b"mine"));
    let how = EndHow::TrashEdit { edit };
    let refused = rig.store.end(&rig.id, &rig.name, saved, how, &refuse);
    assert_eq!(refused, EndAnswer::NotEnded(Refusal::Trash));
    assert!(rig.copy().exists());

    assert_eq!(rig.end("original", how), EndAnswer::Ended);
    let mut names: Vec<String> = rig.trashed.borrow().iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    assert_eq!(names, ["notes.txt", "site.conf"]);
    assert!(!rig.folder().exists());
}

/// Names the OS gives its own droppings, on files a person edits.
#[test]
fn an_edit_of_a_file_named_like_os_junk_is_an_edit() {
    for name in [".DS_Store", "._site.conf", "Thumbs.db"] {
        let rig = Rig::open_of(name);
        rig.edit("mine");
        let edit = Some(ContentHash::of(b"mine"));
        assert_eq!(rig.end("original", EndHow::TrashEdit { edit }), EndAnswer::Ended);
        assert_eq!(*rig.trashed.borrow(), [(name.to_string(), "mine".to_string())]);

        // An unsent save a crash left, and then the copy goes missing.
        let rig = Rig::open_of(name);
        rig.edit("mine");
        rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
        fs::remove_file(rig.copy()).unwrap();
        let older = rig.folder().join(OLDER).join("1").join(name);
        for _ in 0..2 {
            assert_eq!(rig.orphan(), (vec![older.clone()], OrphanReason::CopyMissing));
        }

        // Without a record nobody knows which name is the person's.
        let rig = Rig::open_of(name);
        rig.edit("mine");
        fs::remove_file(rig.folder().join(RECORD)).unwrap();
        assert_eq!(rig.orphan(), (vec![rig.copy()], OrphanReason::NoRecord));
        rig.store.trash_orphan(&rig.id, &|path| rig.trash(path)).unwrap();
        assert_eq!(*rig.trashed.borrow(), [(name.to_string(), "mine".to_string())]);
    }
}

#[test]
fn a_launch_removes_a_half_done_download() {
    let rig = Rig::opening();
    let (session, effects) = rig.resumed();
    assert_eq!(
        (session.status(), effects),
        (Status::Ended, vec![Effect::DiscardFolder])
    );
    rig.store.discard(&rig.id).unwrap();
    assert!(rig.found().is_empty());
}

/// The record still says it's opening, and the copy is in place: nobody can say that no app got it.
#[test]
fn a_launch_never_removes_a_copy_its_record_doesnt_know_of() {
    let rig = Rig::opening();
    rig.store.accept_download(&rig.id, &rig.name).unwrap();
    rig.edit("mine");
    fs::write(rig.copy().with_file_name(".DS_Store"), "junk").unwrap();
    assert_eq!(rig.orphan(), (vec![rig.copy()], OrphanReason::NoRecord));
    assert_eq!(fs::read_to_string(rig.copy()).unwrap(), "mine");
}

#[test]
fn a_launch_keeps_an_edit_and_clears_the_snapshots() {
    let mut rig = Rig::open();
    rig.edit("a");
    // Between the snapshot and the upload.
    rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
    let (session, effects) = rig.resumed();
    assert!(session.has_unsent());
    assert_eq!(effects, [Effect::SaveRecord]);
    assert!(!rig.store.snapshot_path(&rig.id, Ticket(1)).exists());

    // Saved, and closed with nothing unsent.
    rig.tell(Event::CopyTouched);
    rig.tell(Event::QuietPeriodOver { timer: Ticket(1) });
    let answer = rig.store.read_copy(&rig.id, &rig.name, Ticket(2), true);
    rig.tell(Event::CopyRead {
        read: Ticket(2),
        answer,
    });
    assert!(rig.resumed().0.has_unsent(), "landed or not, nobody knows");
    let answer = UploadAnswer::Landed {
        look: 2,
        owner_changed: false,
        attributes_unsure: false,
        next_entry: None,
    };
    rig.tell(Event::UploadEnded {
        upload: Ticket(2),
        answer,
    });
    let (session, effects) = rig.resumed();
    assert!(session.is_dormant());
    assert_eq!(effects[0], Effect::SaveRecord);
    assert!(rig.copy().exists(), "the person's app may still have it open");
}

#[test]
fn an_unreadable_record_costs_no_edit() {
    let rig = Rig::open();
    rig.edit("mine");
    let record = rig.folder().join(RECORD);
    for broken in ["", "{\"version\":1}", "not json"] {
        fs::write(&record, broken).unwrap();
        assert_eq!(rig.orphan(), (vec![rig.copy()], OrphanReason::NoRecord));
        assert!(!record.exists(), "set aside");
    }
    assert_eq!(
        rig.orphan().1,
        OrphanReason::NoRecord,
        "and again at every launch, until someone decides"
    );
    assert!(rig.folder().join("record.unreadable-3.json").exists());
    assert_eq!(fs::read_to_string(rig.copy()).unwrap(), "mine");

    rig.store.trash_orphan(&rig.id, &|path| rig.trash(path)).unwrap();
    assert_eq!(rig.trashed.borrow().len(), 1);
    assert!(rig.found().is_empty());
}

#[test]
fn a_newer_record_is_left_alone() {
    let rig = Rig::open();
    let record = rig.folder().join(RECORD);
    let newer = r#"{"version":2,"session":{"state":"something new"}}"#;
    fs::write(&record, newer).unwrap();
    assert_eq!(rig.orphan().1, OrphanReason::NewerVersion);
    assert_eq!(fs::read_to_string(&record).unwrap(), newer);
}

#[test]
fn a_missing_copy_with_an_unsent_snapshot_is_an_orphan() {
    let rig = Rig::open();
    rig.edit("mine");
    rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
    fs::remove_file(rig.copy()).unwrap();
    let older = rig.older(1);
    assert_eq!(rig.orphan(), (vec![older.clone()], OrphanReason::CopyMissing));
    assert_eq!(rig.orphan().0, [older], "and again at the next launch");
}

/// A crash during an upload, with a newer save on disk that may be half-written.
#[test]
fn a_launch_keeps_the_save_before_the_newest_until_the_session_ends() {
    let rig = Rig::open();
    rig.edit("whole");
    rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
    rig.edit("wh");
    for _ in 0..2 {
        assert!(rig.resumed().0.has_unsent());
        assert_eq!(fs::read_to_string(rig.older(1)).unwrap(), "whole");
    }
    // The same one again is kept once, and one the server has isn't kept.
    for content in ["whole", "original"] {
        rig.edit(content);
        rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
        rig.edit("wh");
        rig.resumed();
        assert!(!rig.older(2).exists());
        assert!(!rig.store.snapshot_path(&rig.id, Ticket(1)).exists());
    }
    assert_eq!(rig.end("wh", EndHow::OnlyIfSaved), EndAnswer::Ended);
    assert_eq!(*rig.trashed.borrow(), [("site.conf".to_string(), "whole".to_string())]);
}

#[test]
fn an_emptied_copy_beside_a_good_snapshot_is_the_persons_call() {
    let rig = Rig::open();
    rig.edit("");
    assert!(rig.resumed().0.has_unsent(), "with nothing else to choose, it's a save");
    rig.edit("mine");
    rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
    rig.edit("");
    for _ in 0..2 {
        assert_eq!(
            rig.orphan(),
            (vec![rig.older(1), rig.copy()], OrphanReason::CopyEmptied)
        );
    }
    rig.store.trash_orphan(&rig.id, &|path| rig.trash(path)).unwrap();
    assert_eq!(rig.trashed.borrow().len(), 2);
    assert!(!rig.folder().exists());
}

/// A save whose upload didn't land, and which the copy lost after that.
#[test]
fn ending_sends_a_save_only_a_snapshot_has_to_the_trash() {
    let rig = Rig::open();
    rig.edit("mine");
    rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
    rig.edit("");
    assert_eq!(rig.end("", EndHow::OnlyIfSaved), EndAnswer::Ended);
    assert_eq!(*rig.trashed.borrow(), [("site.conf".to_string(), "mine".to_string())]);
}

#[cfg(unix)] // POSIX modes
#[test]
fn an_unreadable_copy_is_the_persons_call() {
    use std::os::unix::fs::PermissionsExt as _;

    let rig = Rig::open();
    rig.edit("mine");
    fs::set_permissions(rig.copy(), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(rig.copy()).is_ok() {
        return; // root reads anything
    }
    assert_eq!(rig.orphan(), (vec![rig.copy()], OrphanReason::Unreadable));
}

#[test]
fn a_record_never_reaches_outside_its_folder() {
    let rig = Rig::open();
    let record = rig.folder().join(RECORD);
    let text = fs::read_to_string(&record).unwrap();
    fs::write(&record, text.replace("\"site.conf\"", "\"../../escape\"")).unwrap();
    assert_eq!(rig.orphan().1, OrphanReason::NoRecord);
}

/// The stored words. A changed one strands every session of the last version.
#[test]
fn the_record_format_is_pinned() {
    let mut rig = Rig::open();
    rig.edit("a");
    rig.tell(Event::CopyTouched);
    rig.tell(Event::QuietPeriodOver { timer: Ticket(1) });
    let answer = rig.store.read_copy(&rig.id, &rig.name, Ticket(2), true);
    rig.tell(Event::CopyRead {
        read: Ticket(2),
        answer,
    });
    let text = fs::read_to_string(rig.folder().join(RECORD)).unwrap();
    let record: serde_json::Value = serde_json::from_str(&text).unwrap();
    let original = String::from(ContentHash::of(b"original"));
    let expected = serde_json::json!({
        "version": 1,
        "session": {
            "state": "editing",
            "file": { "volume": "server", "path": "/etc/site.conf" },
            "localName": "site.conf",
            "logEntry": "entry-1",
            "listing": "listed",
            "autoUpload": null,
            "synced": { "look": 1, "hash": original },
            "first": original,
            "original": "kept",
            "maybeLanded": [String::from(ContentHash::of(b"a"))],
            "takingServers": false,
            "saves": 1,
            "savedAt": null,
            "ownerChanged": false,
            "attributesUnsure": false,
        },
    });
    assert_eq!(record, expected);
}

#[cfg(unix)] // POSIX modes
#[test]
fn everything_is_the_persons_alone() {
    use std::os::unix::fs::PermissionsExt as _;

    let rig = Rig::open();
    rig.store.read_copy(&rig.id, &rig.name, Ticket(1), true);
    let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
    let folder = rig.folder();
    for dir in [
        rig.dir.join("remote-edits"),
        folder.clone(),
        folder.join(COPY),
        folder.join(OUTGOING),
    ] {
        assert_eq!(mode(&dir), 0o700, "{dir:?}");
    }
    for file in [
        rig.copy(),
        folder.join(RECORD),
        rig.store.snapshot_path(&rig.id, Ticket(1)),
    ] {
        assert_eq!(mode(&file), 0o600, "{file:?}");
    }
}
