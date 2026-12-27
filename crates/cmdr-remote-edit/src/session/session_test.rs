//! The rules one by one, each as the shortest story that shows it. The safety promises over random
//! stories: `safety_proptest.rs`.

use std::time::Duration;

use cmdr_fs::testing::test_volume_id;

use super::*;
use crate::ids::Ticket;

#[path = "session_test/asked_first.rs"]
mod asked_first;
#[path = "session_test/places.rs"]
mod places;

/// A look is a version number here.
type Look = u32;

const NOW: Millis = Millis(1_000);
const ORIGINAL: &str = "original";

fn hash(content: &str) -> ContentHash {
    ContentHash::of(content.as_bytes())
}

fn entry(id: &str) -> LogEntryId {
    LogEntryId::try_from(id.to_string()).expect("an id")
}

fn remote(path: &str) -> RemoteFile {
    RemoteFile {
        volume: test_volume_id("server"),
        path: path.to_string(),
    }
}

/// One session, its settings, and the effects of its last step.
struct Story {
    session: Session<Look>,
    settings: Settings,
    now: Millis,
    effects: Vec<Effect<Look>>,
}

impl Story {
    fn opening(listed: bool) -> Self {
        let (session, effects) = Session::open(NewSession {
            file: remote("/etc/site.conf"),
            server_name: "site.conf".to_string(),
            log_entry: entry("entry-1"),
            listed,
        });
        let settings = Settings {
            auto_upload: true,
            quiet_period: Duration::from_secs(1),
            keep_originals_up_to: 20,
        };
        Self {
            session,
            settings,
            now: NOW,
            effects,
        }
    }

    /// Open at version 1, holding [`ORIGINAL`].
    fn open() -> Self {
        let mut story = Self::opening(true);
        story.tell(Event::Opened(OpenAnswer::Ready {
            look: 1,
            hash: hash(ORIGINAL),
            bytes: 8,
        }));
        story
    }

    fn manual() -> Self {
        let mut story = Self::open();
        story.act(Action::SetAutoUpload(false));
        story
    }

    fn tell(&mut self, event: Event<Look>) {
        let (session, effects) = self.session.clone().step(event, self.now, &self.settings);
        (self.session, self.effects) = (session, effects);
    }

    fn act(&mut self, action: Action) {
        self.tell(Event::Acted(action));
    }

    /// The ticket of the last step's read, timer, upload, check, reload, or ending.
    fn asked(&self) -> Ticket {
        self.effects
            .iter()
            .find_map(|effect| match effect {
                Effect::ArmTimer { timer: ticket, .. }
                | Effect::ReadCopy { read: ticket, .. }
                | Effect::StartUpload { upload: ticket, .. }
                | Effect::CheckServer { check: ticket }
                | Effect::ReloadCopy { reload: ticket, .. }
                | Effect::EndSession { end: ticket, .. } => Some(*ticket),
                _ => None,
            })
            .unwrap_or_else(|| panic!("nothing asked for: {:?}", self.effects))
    }

    fn read_as(&mut self, content: &str) {
        let read = self.asked();
        let answer = ReadAnswer::Holds {
            hash: hash(content),
            bytes: 8,
        };
        self.tell(Event::CopyRead { read, answer });
    }

    /// The editor saves `content`, and the quiet period passes.
    fn save(&mut self, content: &str) {
        self.tell(Event::CopyTouched);
        self.tell(Event::QuietPeriodOver { timer: self.asked() });
        self.read_as(content);
    }

    fn upload_ends(&mut self, upload: Ticket, answer: UploadAnswer<Look>) {
        self.tell(Event::UploadEnded { upload, answer });
    }

    fn lands(&mut self, upload: Ticket, look: Look) {
        self.upload_ends(
            upload,
            UploadAnswer::Landed {
                look,
                owner_changed: false,
                attributes_unsure: false,
                next_entry: None,
            },
        );
    }

    fn conflict(&self) -> Ticket {
        match self.session.status() {
            Status::Conflict { conflict, .. } => conflict,
            other => panic!("no conflict: {other:?}"),
        }
    }

    /// Dies, and comes back with the working copy holding `copy`.
    fn relaunch(&mut self, copy: &str) {
        let record = serde_json::to_string(&self.session.to_record().expect("a record")).expect("serializes");
        let record = serde_json::from_str(&record).expect("reads back");
        (self.session, self.effects) = Session::restore(record, Some(hash(copy)), self.now);
    }

    fn target(&self) -> &UploadTarget<Look> {
        self.effects
            .iter()
            .find_map(|effect| match effect {
                Effect::StartUpload { target, .. } => Some(target),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no upload: {:?}", self.effects))
    }
}

#[test]
fn opening_keeps_the_original_before_the_app_can_change_the_copy() {
    let story = Story::open();
    let log_entry = entry("entry-1");
    assert_eq!(
        story.effects,
        [
            Effect::SaveRecord,
            Effect::KeepOriginal {
                log_entry,
                holds: hash(ORIGINAL)
            },
            Effect::OpenInApp
        ]
    );
    assert_eq!(story.session.status(), Status::Clean);
}

#[test]
fn an_original_over_the_limit_or_with_the_setting_off_isnt_kept() {
    for (limit, state) in [
        (7, OriginalState::TooBig),
        (0, OriginalState::Off),
        (8, OriginalState::Kept),
    ] {
        let mut story = Story::opening(true);
        story.settings.keep_originals_up_to = limit;
        story.tell(Event::Opened(OpenAnswer::Ready {
            look: 1,
            hash: hash(ORIGINAL),
            bytes: 8,
        }));
        assert_eq!(story.session.original(), Some(state));
        let keeps = story
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::KeepOriginal { .. }));
        assert_eq!(keeps, state == OriginalState::Kept);
    }
}

#[test]
fn a_file_opened_with_enter_is_listed_from_its_first_save() {
    let mut story = Story::opening(false);
    story.tell(Event::Opened(OpenAnswer::Ready {
        look: 1,
        hash: hash(ORIGINAL),
        bytes: 8,
    }));
    story.save(ORIGINAL);
    assert!(!story.session.is_listed(), "a save that changes nothing is none");
    story.save("a");
    assert!(story.session.is_listed());
}

#[test]
fn a_save_uploads_its_snapshot_over_the_version_we_read() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    story.tell(Event::QuietPeriodOver { timer: story.asked() });
    let read = story.asked();
    assert_eq!(story.effects, [Effect::ReadCopy { read, keep: true }]);
    story.read_as("a");
    assert_eq!(
        story.effects,
        [
            Effect::SaveRecord,
            Effect::StartUpload {
                upload: read,
                source: UploadSource::Snapshot(read),
                target: UploadTarget::Over(1),
            }
        ],
        "the record knows about the upload before it starts"
    );
    story.lands(read, 2);
    assert_eq!(story.session.status(), Status::Saved { at: NOW });
    assert!(!story.session.has_unsent());
    story.save("b");
    assert_eq!(
        *story.target(),
        UploadTarget::Over(2),
        "the next one goes over what we wrote"
    );
}

#[test]
fn a_save_that_changes_nothing_uploads_nothing() {
    let mut story = Story::open();
    story.save(ORIGINAL);
    assert_eq!(story.effects.len(), 1);
    assert!(matches!(story.effects[0], Effect::DropSnapshot { .. }));
    assert_eq!(story.session.status(), Status::Clean);
}

#[test]
fn only_the_last_touch_ends_the_quiet_period() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    let first = story.asked();
    story.tell(Event::CopyTouched);
    story.tell(Event::QuietPeriodOver { timer: first });
    assert_eq!(story.effects, []);
    assert!(story.session.may_have_unsent(), "still waiting for quiet");
}

#[test]
fn a_touch_that_changes_nothing_never_shows() {
    let saved = || {
        let mut story = Story::open();
        story.save("a");
        let upload = story.asked();
        story.lands(upload, 2);
        story
    };
    let mut manual = Story::manual();
    manual.save("a");
    for (mut story, content) in [(Story::open(), ORIGINAL), (saved(), "a"), (manual, "a")] {
        let shown = |story: &Story| (story.session.status(), story.session.has_unsent());
        let before = shown(&story);
        story.tell(Event::CopyTouched);
        assert_eq!(shown(&story), before, "touched");
        assert!(story.session.may_have_unsent(), "it may be a save");
        story.tell(Event::QuietPeriodOver { timer: story.asked() });
        assert_eq!(shown(&story), before, "being read");
        story.read_as(content);
        assert_eq!(shown(&story), before, "read");
    }
}

/// Saves `content` while `upload` runs, which cancels it.
fn interrupt(story: &mut Story, upload: Ticket, content: &str) {
    story.save(content);
    assert!(
        story.effects.contains(&Effect::CancelUpload { upload }),
        "{:?}",
        story.effects
    );
    assert_eq!(story.session.status(), Status::Settling);
}

#[test]
fn a_newer_save_interrupts_an_automatic_upload_and_goes_instead() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    interrupt(&mut story, upload, "b");
    story.upload_ends(upload, UploadAnswer::Canceled);
    assert!(story.session.has_unsent());
    story.read_as("b");
    assert_eq!(
        *story.target(),
        UploadTarget::Over(1),
        "nothing landed, so the version is the old one"
    );
}

#[test]
fn an_upload_that_landed_though_we_canceled_it_landed() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    interrupt(&mut story, upload, "b");
    story.lands(upload, 2);
    story.read_as("b");
    assert_eq!(*story.target(), UploadTarget::Over(2));
    // And it counts as finished: the next interruption is the first in a row.
    let upload = story.asked();
    interrupt(&mut story, upload, "c");
    story.upload_ends(upload, UploadAnswer::Canceled);
    assert!(story.session.auto_uploads(&story.settings));
}

#[test]
fn two_interruptions_in_a_row_turn_the_file_manual() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    interrupt(&mut story, upload, "b");
    story.upload_ends(upload, UploadAnswer::Canceled);
    story.read_as("b");
    let upload = story.asked();
    interrupt(&mut story, upload, "c");
    story.upload_ends(upload, UploadAnswer::Canceled);
    assert!(story.effects.contains(&Effect::Notify(Notice::SwitchedToManual)));
    assert!(story.session.turned_manual(), "so the row can say why");
    assert!(!story.session.auto_uploads(&story.settings));
    let reason = UnsentReason::Manual;
    assert_eq!(story.session.status(), Status::Unsent { saves: 3, reason });
    // Back on: it goes at once.
    story.act(Action::SetAutoUpload(true));
    assert!(!story.session.turned_manual());
    assert!(matches!(story.effects[..], [_, Effect::ReadCopy { keep: true, .. }]));
}

#[test]
fn an_upload_the_person_started_is_never_interrupted() {
    let mut story = Story::manual();
    story.save("a");
    story.act(Action::UploadNow);
    story.read_as("a");
    let upload = story.asked();
    story.save("b");
    assert!(!story.effects.contains(&Effect::CancelUpload { upload }));
    story.lands(upload, 2);
    let reason = UnsentReason::Manual;
    assert_eq!(story.session.status(), Status::Unsent { saves: 1, reason });
}

#[test]
fn upload_now_during_an_automatic_upload_makes_it_the_persons() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    story.act(Action::UploadNow);
    story.save("b");
    assert!(!story.effects.contains(&Effect::CancelUpload { upload }));
}

#[test]
fn a_changed_server_file_stops_the_upload_until_a_person_answers() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 7 });
    let conflict = story.conflict();
    story.save("b");
    assert_eq!(story.conflict(), conflict, "a newer save answers nothing");
    assert!(!story.session.is_busy());

    let answer = ConflictAnswer::ReplaceServers;
    story.act(Action::ResolveConflict {
        conflict: Ticket(99),
        answer,
    });
    assert_eq!(story.effects, [], "an answer to a conflict they weren't shown");
    story.act(Action::ResolveConflict { conflict, answer });
    story.read_as("b");
    assert_eq!(
        *story.target(),
        UploadTarget::Over(7),
        "guarded by the version they were shown"
    );
}

#[test]
fn saving_mine_as_a_copy_moves_the_session_to_the_new_file() {
    let mut story = Story::open();
    story.save("a");
    story.lands(story.asked(), 2);
    story.save("b");
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 7 });
    let conflict = story.conflict();
    story.act(Action::ResolveConflict {
        conflict,
        answer: ConflictAnswer::SaveMineAsCopy,
    });
    story.read_as("b");
    assert_eq!(*story.target(), UploadTarget::NewFile);
    let file = remote("/etc/site (my edit).conf");
    story.upload_ends(
        story.asked(),
        UploadAnswer::LandedBeside {
            file: file.clone(),
            log_entry: entry("entry-2"),
            look: 20,
            owner_changed: false,
            attributes_unsure: false,
        },
    );
    let log_entry = entry("entry-1");
    assert!(
        story.effects.contains(&Effect::ReleaseOriginal { log_entry }),
        "the old file can still be undone"
    );
    assert_eq!(story.session.file(), Some(&file));
    assert_eq!(story.session.original(), Some(OriginalState::Gone));
    story.save("c");
    assert_eq!(*story.target(), UploadTarget::Over(20));
}

#[test]
fn using_the_servers_version_replaces_the_copy_or_goes_back_to_the_question() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 7 });
    let conflict = story.conflict();
    let answer = ConflictAnswer::UseServers;
    story.act(Action::ResolveConflict { conflict, answer });
    let reload = story.asked();
    let not_replaced = ReloadAnswer::NotReplaced(Refusal::Trash);
    story.tell(Event::CopyReloaded {
        reload,
        answer: not_replaced,
    });
    assert_eq!(story.conflict(), conflict);

    story.act(Action::ResolveConflict { conflict, answer });
    let reload = story.asked();
    let taken = ReloadAnswer::FromServer {
        look: 8,
        hash: hash("theirs"),
    };
    story.tell(Event::CopyReloaded { reload, answer: taken });
    story.tell(Event::QuietPeriodOver { timer: story.asked() });
    story.read_as("theirs");
    assert_eq!(story.session.status(), Status::Clean);
}

#[test]
fn a_dropped_connection_waits_and_then_uploads_the_newest_save() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::ServerAway);
    assert_eq!(story.session.status(), Status::Waiting);
    assert!(story.effects.contains(&Effect::AwaitServer));
    story.save("b");
    assert_eq!(story.session.status(), Status::Waiting);
    story.tell(Event::ServerBack);
    story.read_as("b");
    assert_eq!(*story.target(), UploadTarget::Over(1));
}

/// The upload of "a" landed as version 2, and the answer never came. The next one meets version 2.
#[test]
fn our_own_bytes_on_the_server_are_no_conflict() {
    let cut_off = {
        let mut story = Story::open();
        story.save("a");
        story.upload_ends(story.asked(), UploadAnswer::ServerAway);
        story.tell(Event::ServerBack);
        story
    };
    let crashed = {
        let mut story = Story::open();
        story.save("a");
        story.relaunch("a");
        let reason = UnsentReason::KeptFromLastRun;
        assert_eq!(story.session.status(), Status::Unsent { saves: 1, reason });
        story.act(Action::UploadNow);
        story
    };
    for mut story in [cut_off, crashed] {
        story.read_as("a");
        story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 2 });
        let check = story.asked();
        let ours = ServerCheck::Holds {
            look: 2,
            hash: hash("a"),
        };
        let mut theirs = Story {
            session: story.session.clone(),
            settings: story.settings,
            now: NOW,
            effects: Vec::new(),
        };
        story.tell(Event::ServerChecked { check, answer: ours });
        assert_eq!(story.session.status(), Status::Saved { at: NOW });
        story.save("b");
        assert_eq!(*story.target(), UploadTarget::Over(2));

        let answer = ServerCheck::Holds {
            look: 3,
            hash: hash("someone else's"),
        };
        theirs.tell(Event::ServerChecked { check, answer });
        theirs.conflict();
    }
}

#[test]
fn a_refused_upload_keeps_the_edit_and_the_next_save_tries_again() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::Refused(Refusal::NoRoom));
    assert_eq!(story.session.status(), Status::Refused(Refusal::NoRoom));
    assert!(story.session.has_unsent());
    story.save("b");
    assert!(matches!(story.effects[..], [_, Effect::ReadCopy { keep: true, .. }]));
}

#[test]
fn putting_back_the_original_restores_the_server_and_then_the_copy() {
    let mut story = Story::open();
    story.save("a");
    story.lands(story.asked(), 2);
    story.act(Action::PutBackOriginal);
    let source = UploadSource::Original(entry("entry-1"));
    let upload = story.asked();
    let target = UploadTarget::Over(2);
    let start = Effect::StartUpload { upload, source, target };
    assert_eq!(story.effects, [Effect::SaveRecord, start]);
    story.lands(upload, 3);
    let (from, instead_of) = (ReloadFrom::Original(entry("entry-1")), hash("a"));
    let reload = story.asked();
    let brings_back = Effect::ReloadCopy {
        reload,
        from,
        instead_of,
    };
    assert!(story.effects.contains(&brings_back));
    let hash = hash(ORIGINAL);
    let answer = ReloadAnswer::FromOriginal { hash };
    assert!(!story.session.can_put_back(), "it's there");
    story.tell(Event::CopyReloaded { reload, answer });
    assert!(!story.session.is_busy());
    story.save("again");
    let upload = story.asked();
    story.lands(upload, 4);
    assert!(story.session.can_put_back(), "there's something to undo again");
}

#[test]
fn putting_back_over_a_changed_file_asks_first() {
    let mut story = Story::open();
    story.save("a");
    story.lands(story.asked(), 2);
    story.act(Action::PutBackOriginal);
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 9 });
    let about = ConflictAbout::PutBack;
    let conflict = story.conflict();
    assert_eq!(
        story.session.status(),
        Status::Conflict {
            conflict,
            server: 9,
            about
        }
    );
    story.act(Action::ResolveConflict {
        conflict,
        answer: ConflictAnswer::ReplaceServers,
    });
    assert_eq!(*story.target(), UploadTarget::Over(9));
}

/// The copy was touched, and holds what the server has: an app rewrote it as it was, or Cmdr put the
/// original back a moment ago. Every read answers on the spot, so a session that asked for one after
/// another would never hear its timer.
#[test]
fn a_stop_in_the_quiet_second_waits_it_out_instead_of_reading_over_and_over() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    let timer = story.asked();
    story.act(Action::Stop(StopHow::UploadFirst));
    let reads = |story: &Story| {
        let is_read = |effect: &&Effect<Look>| matches!(effect, Effect::ReadCopy { .. });
        story.effects.iter().filter(is_read).count()
    };
    assert_eq!(reads(&story), 0, "{:?}", story.effects);
    story.tell(Event::QuietPeriodOver { timer });
    for _ in 0..3 {
        if reads(&story) == 0 {
            break;
        }
        story.read_as(ORIGINAL);
    }
    let ends = |effect: &Effect<Look>| matches!(effect, Effect::EndSession { .. });
    assert!(story.effects.iter().any(ends), "{:?}", story.effects);
}

/// The same with a save in it: it goes up, and then the session ends.
#[test]
fn a_stop_in_the_quiet_second_still_sends_the_save() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    let timer = story.asked();
    story.act(Action::Stop(StopHow::UploadFirst));
    story.tell(Event::QuietPeriodOver { timer });
    story.read_as("edited");
    if story
        .effects
        .iter()
        .any(|effect| matches!(effect, Effect::ReadCopy { .. }))
    {
        story.read_as("edited");
    }
    let upload = story.asked();
    assert!(matches!(story.session.status(), Status::Uploading { .. }));
    story.lands(upload, 2);
    assert!(matches!(story.session.status(), Status::Ending));
}

#[test]
fn stopping_ends_a_saved_session_and_starts_the_originals_last_hours() {
    let mut story = Story::open();
    story.save("a");
    story.lands(story.asked(), 2);
    story.act(Action::Stop(StopHow::UploadFirst));
    let end = story.asked();
    let (saved, how) = (hash("a"), EndHow::OnlyIfSaved);
    assert_eq!(story.effects, [Effect::EndSession { end, saved, how }]);
    let answer = EndAnswer::Ended;
    story.tell(Event::EndAnswered { end, answer });
    let log_entry = entry("entry-1");
    assert_eq!(story.effects, [Effect::ReleaseOriginal { log_entry }]);
    assert_eq!(story.session.status(), Status::Ended);
}

#[test]
fn a_session_that_never_uploaded_leaves_no_original() {
    let mut story = Story::open();
    story.act(Action::Stop(StopHow::TrashEdit));
    let end = story.asked();
    let answer = EndAnswer::Ended;
    story.tell(Event::EndAnswered { end, answer });
    let log_entry = entry("entry-1");
    assert_eq!(story.effects, [Effect::ClearOriginal { log_entry }]);
}

#[test]
fn a_save_that_beats_the_end_goes_up_before_it() {
    let mut story = Story::manual();
    story.act(Action::Stop(StopHow::UploadFirst));
    let end = story.asked();
    let answer = EndAnswer::CopyDiffers { hash: hash("late") };
    story.tell(Event::EndAnswered { end, answer });
    story.read_as("late");
    story.lands(story.asked(), 2);
    assert!(
        story
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::EndSession { .. }))
    );
}

#[test]
fn stopping_with_the_trash_waits_for_the_upload_it_cancels() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    story.act(Action::Stop(StopHow::TrashEdit));
    assert_eq!(story.effects, [Effect::CancelUpload { upload }]);
    story.lands(upload, 2);
    let edit = Some(hash("a"));
    let (end, saved, how) = (story.asked(), hash("a"), EndHow::TrashEdit { edit });
    assert!(
        story.effects.contains(&Effect::EndSession { end, saved, how }),
        "it landed, so there's no edit to trash"
    );
    let answer = EndAnswer::NotEnded(Refusal::Trash);
    story.tell(Event::EndAnswered { end, answer });
    assert_eq!(
        story.session.status(),
        Status::Refused(Refusal::Trash),
        "and the session stays"
    );
}

#[test]
fn a_launch_never_uploads_and_the_next_save_does() {
    let mut story = Story::open();
    story.relaunch("saved while closed");
    let reason = UnsentReason::KeptFromLastRun;
    assert_eq!(story.session.status(), Status::Unsent { saves: 1, reason });
    assert_eq!(story.effects, [Effect::SaveRecord]);
    story.save("saved while closed");
    assert_eq!(
        story.session.status(),
        Status::Unsent { saves: 1, reason },
        "a touch is no save"
    );
    story.save("saved now");
    assert!(matches!(story.effects[..], [_, Effect::ReadCopy { keep: true, .. }]));
}

const HOUR: u64 = 3_600_000;
const THREE_DAYS: u64 = 72 * HOUR;

/// Uploaded "a", quit, and came back.
fn dormant() -> Story {
    let mut story = Story::open();
    story.save("a");
    story.lands(story.asked(), 2);
    story.relaunch("a");
    story
}

#[test]
fn a_launch_puts_a_session_with_nothing_unsent_to_sleep_until_its_next_save() {
    let mut story = dormant();
    let log_entry = entry("entry-1");
    assert_eq!(
        story.effects,
        [Effect::SaveRecord, Effect::ReleaseOriginal { log_entry }]
    );
    assert!(story.session.is_dormant() && !story.session.is_listed());
    assert_eq!(story.session.goes_stale_at(), Some(Millis(NOW.0 + THREE_DAYS)));
    story.save("a");
    assert!(story.session.is_dormant(), "a touch is no save");
    story.save("b");
    assert!(story.session.is_listed() && !story.session.is_dormant());
    assert_eq!(
        *story.target(),
        UploadTarget::Over(2),
        "the editor that stayed open keeps working"
    );
}

#[test]
fn a_dormant_session_ends_after_three_days_across_launches() {
    let mut story = dormant();
    story.now = Millis(NOW.0 + THREE_DAYS - 1);
    story.tell(Event::TimeWentBy);
    assert_eq!(story.effects, []);
    story.relaunch("a");
    assert_eq!(
        story.effects,
        [Effect::SaveRecord],
        "the days and the original's hours don't start over"
    );
    story.now = Millis(NOW.0 + THREE_DAYS);
    let mut at_launch = dormant();
    at_launch.now = story.now;
    at_launch.relaunch("a");
    story.tell(Event::TimeWentBy);
    for mut story in [story, at_launch] {
        let (end, saved, how) = (story.asked(), hash("a"), EndHow::OnlyIfSaved);
        assert_eq!(story.effects, [Effect::EndSession { end, saved, how }]);
        let answer = EndAnswer::Ended;
        story.tell(Event::EndAnswered { end, answer });
        assert_eq!(story.effects, [], "its original's hours ran since it went dormant");
    }
}

#[test]
fn a_save_the_watcher_missed_wakes_a_stale_session() {
    let mut story = dormant();
    story.now = Millis(NOW.0 + THREE_DAYS);
    story.tell(Event::TimeWentBy);
    let end = story.asked();
    let answer = EndAnswer::CopyDiffers { hash: hash("late") };
    story.tell(Event::EndAnswered { end, answer });
    assert!(story.session.is_listed() && story.session.has_unsent());
}

#[test]
fn a_look_finds_the_save_no_watcher_reported() {
    let mut story = Story::manual();
    story.tell(Event::LookNow);
    let read = story.asked();
    assert_eq!(story.effects, [Effect::ReadCopy { read, keep: false }]);
    story.read_as("late");
    assert!(story.session.has_unsent());
    story.tell(Event::EndIfSaved);
    assert_eq!(story.effects, [], "an unsent edit doesn't end");

    let mut clean = Story::open();
    clean.tell(Event::LookNow);
    clean.read_as(ORIGINAL);
    clean.tell(Event::EndIfSaved);
    let (end, saved, how) = (clean.asked(), hash(ORIGINAL), EndHow::OnlyIfSaved);
    assert_eq!(clean.effects, [Effect::EndSession { end, saved, how }]);
}

#[test]
fn a_session_thats_listed_or_new_never_goes_stale() {
    let mut listed = Story::open();
    let mut unlisted = Story::opening(false);
    let (look, hash, bytes) = (1, hash(ORIGINAL), 8);
    unlisted.tell(Event::Opened(OpenAnswer::Ready { look, hash, bytes }));
    for story in [&mut listed, &mut unlisted] {
        story.now = Millis(NOW.0 + 10 * THREE_DAYS);
        story.tell(Event::TimeWentBy);
        assert_eq!(story.effects, []);
    }
}

#[test]
fn a_launch_ends_a_session_whose_copy_is_gone() {
    let mut story = Story::open();
    story.save("a"); // maybe landed, maybe not: the store found no snapshot of it either
    let record = story.session.to_record().unwrap();
    (story.session, story.effects) = Session::restore(record, None, NOW);
    assert!(matches!(story.effects[..], [Effect::EndSession { .. }]));
    assert!(!story.session.has_unsent());
}

#[test]
fn a_copy_deleted_before_its_first_save_is_nobodys_news() {
    let mut story = dormant();
    story.tell(Event::CopyTouched);
    story.tell(Event::QuietPeriodOver { timer: story.asked() });
    let read = story.asked();
    let answer = ReadAnswer::Trouble(CopyTrouble::Missing);
    story.tell(Event::CopyRead { read, answer });
    assert_eq!(story.effects, []);
    assert!(story.session.is_dormant());
}

#[test]
fn saves_that_keep_coming_go_up_after_ten_seconds() {
    let mut story = Story::open();
    for half_seconds in 0..=20 {
        story.now = Millis(NOW.0 + half_seconds * 500);
        story.tell(Event::CopyTouched);
        let timer = story.asked();
        let left = 10_000 - half_seconds * 500;
        let after = Duration::from_millis(left.min(1_000));
        assert_eq!(story.effects, [Effect::ArmTimer { timer, after }]);
    }
    story.tell(Event::QuietPeriodOver { timer: story.asked() });
    story.read_as("a");
    let upload = story.asked();
    // The next ones get a wait of their own, and still interrupt.
    story.tell(Event::CopyTouched);
    let after = Duration::from_secs(1);
    let timer = story.asked();
    assert_eq!(story.effects, [Effect::ArmTimer { timer, after }]);
    story.tell(Event::QuietPeriodOver { timer });
    story.read_as("b");
    assert!(story.effects.contains(&Effect::CancelUpload { upload }));
}

#[test]
fn an_edit_of_a_file_gone_from_the_server_can_go_up_as_a_new_one() {
    let mut story = Story::open();
    story.act(Action::SaveAsNewFile);
    assert_eq!(story.effects, [], "only for a file that's gone");
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::Refused(Refusal::Gone));
    let mut retry = Story::open();
    retry.session = story.session.clone();
    retry.act(Action::UploadNow);
    retry.read_as("a");
    assert_eq!(*retry.target(), UploadTarget::Over(1));
    story.act(Action::SaveAsNewFile);
    story.read_as("a");
    assert_eq!(*story.target(), UploadTarget::NewFile);
}

#[test]
fn an_edit_that_would_change_who_can_open_the_file_can_go_up_as_a_new_one() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::Refused(Refusal::AccessWouldChange));
    assert_eq!(story.session.status(), Status::Refused(Refusal::AccessWouldChange));
    assert!(story.session.has_unsent());
    story.act(Action::SaveAsNewFile);
    story.read_as("a");
    assert_eq!(*story.target(), UploadTarget::NewFile);
    let answer = UploadAnswer::LandedBeside {
        file: remote("/etc/site (my edit).conf"),
        log_entry: entry("entry-2"),
        look: 20,
        owner_changed: false,
        attributes_unsure: true,
    };
    story.upload_ends(story.asked(), answer);
    assert!(story.session.attributes_unsure(), "the new one may be open to others");
}

#[test]
fn an_upload_that_may_have_changed_the_files_access_is_remembered() {
    let mut story = Story::open();
    for (save, unsure) in [("a", true), ("b", false)] {
        story.save(save);
        let answer = UploadAnswer::Landed {
            look: 2,
            owner_changed: false,
            attributes_unsure: unsure,
            next_entry: None,
        };
        story.upload_ends(story.asked(), answer);
        assert!(story.session.attributes_unsure(), "a later save can't take it back");
    }
}

#[test]
fn quitting_for_later_cancels_and_keeps() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    story.tell(Event::Quitting(QuitAnswer::KeepForLater));
    assert_eq!(story.effects, [Effect::CancelUpload { upload }]);
    story.upload_ends(upload, UploadAnswer::Canceled);
    let reason = UnsentReason::KeptForLater;
    assert_eq!(story.session.status(), Status::Unsent { saves: 1, reason });
    assert!(!story.session.is_busy());
}

#[test]
fn quitting_with_an_upload_sends_a_save_still_settling() {
    let mut story = Story::manual();
    story.tell(Event::CopyTouched);
    assert!(story.session.may_have_unsent());
    story.tell(Event::Quitting(QuitAnswer::UploadAndQuit));
    assert!(story.session.is_busy());
    story.read_as("a");
    story.lands(story.asked(), 2);
    assert!(!story.session.is_busy());
}

#[test]
fn a_copy_that_cant_be_read_says_so_until_it_can() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    story.tell(Event::QuietPeriodOver { timer: story.asked() });
    let trouble = CopyTrouble::Unreadable;
    let read = story.asked();
    let answer = ReadAnswer::Trouble(trouble);
    story.tell(Event::CopyRead { read, answer });
    assert_eq!(story.session.status(), Status::Refused(Refusal::Copy(trouble)));
    story.save(ORIGINAL);
    assert_eq!(story.session.status(), Status::Clean);
}

#[test]
fn a_session_whose_download_failed_or_was_stopped_leaves_nothing() {
    for event in [
        Event::Opened(OpenAnswer::NotOpened),
        Event::Acted(Action::Stop(StopHow::TrashEdit)),
        Event::Quitting(QuitAnswer::KeepForLater),
        Event::EndIfSaved,
    ] {
        let mut story = Story::opening(true);
        story.tell(event);
        assert_eq!(story.effects, [Effect::DiscardFolder]);
        assert_eq!(story.session.status(), Status::Ended);
    }
}

/// Found by the properties: the read was forgotten with the upload it was for, and the save read as
/// nothing unsent.
#[test]
fn quitting_while_a_save_is_being_read_still_counts_it() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    story.tell(Event::QuietPeriodOver { timer: story.asked() });
    let read = story.asked();
    story.tell(Event::Quitting(QuitAnswer::KeepForLater));
    assert!(story.session.may_have_unsent());
    let answer = ReadAnswer::Holds {
        hash: hash("a"),
        bytes: 1,
    };
    story.tell(Event::CopyRead { read, answer });
    assert!(story.effects.contains(&Effect::DropSnapshot { snapshot: read }));
    assert!(story.session.has_unsent());
}

/// Found by the properties: the record still named the old version, so a copy that held it read as
/// saved, whatever the server had.
#[test]
fn a_crash_while_taking_the_servers_version_leaves_the_books_open() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 7 });
    let conflict = story.conflict();
    let answer = ConflictAnswer::UseServers;
    story.act(Action::ResolveConflict { conflict, answer });
    story.relaunch("theirs");
    story.act(Action::UploadNow);
    story.read_as("theirs");
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 7 });
    let check = story.asked();
    let (look, hash) = (7, hash("theirs"));
    let answer = ServerCheck::Holds { look, hash };
    story.tell(Event::ServerChecked { check, answer });
    assert!(!story.session.has_unsent(), "the copy is the server's version already");
}

fn reopened(listed: bool, server: Option<Look>) -> Event<Look> {
    Event::Reopened {
        listed,
        bytes: 8,
        server: server.map(|look| (look, 8)),
        log_entry: entry("entry-2"),
    }
}

#[test]
fn a_clean_file_opened_again_opens_as_it_is_and_one_newer_on_the_server_is_fetched_first() {
    let mut story = Story::open();
    story.tell(reopened(false, Some(1)));
    assert_eq!(story.effects, [Effect::OpenInApp]);
    assert_eq!(story.session.log_entry(), Some(&entry("entry-1")), "the same edit");

    story.tell(reopened(false, Some(2)));
    let reload = story.asked();
    assert!(!story.effects.contains(&Effect::OpenInApp), "not on the old copy");
    let answer = ReloadAnswer::FromServer {
        look: 2,
        hash: hash("newer"),
    };
    story.tell(Event::CopyReloaded { reload, answer });
    assert!(story.effects.contains(&Effect::OpenInApp));
    let (log_entry, holds) = (entry("entry-2"), hash("newer"));
    assert!(story.effects.contains(&Effect::KeepOriginal { log_entry, holds }));
    assert_eq!(story.session.log_entry(), Some(&entry("entry-2")));
}

#[test]
fn a_newer_version_that_cant_be_fetched_leaves_the_copy_to_open_as_it_is() {
    let mut story = Story::open();
    story.tell(reopened(true, Some(2)));
    let (reload, answer) = (story.asked(), ReloadAnswer::NotReplaced(Refusal::Other));
    story.tell(Event::CopyReloaded { reload, answer });
    assert_eq!(story.effects, [Effect::SaveRecord, Effect::OpenInApp]);
    assert!(!story.session.has_unsent());
    // The next save still finds the version nobody here has seen.
    story.save("mine");
    assert_eq!(*story.target(), UploadTarget::Over(1));
}

#[test]
fn a_file_with_unsent_edits_opens_as_it_is_and_shows() {
    let mut story = Story::manual();
    story.save("mine");
    story.tell(reopened(false, Some(2)));
    assert_eq!(story.effects, [Effect::OpenInApp]);
    assert!(story.session.is_listed() && story.session.has_unsent());
}

/// ❗ A touch is no edit: an app closing the file makes one, and so does a question about another file, which has
/// every copy checked. Opened as it was, the next save would meet the version nobody was shown.
#[test]
fn a_file_opened_again_right_after_a_touch_is_still_refreshed_first() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    story.tell(reopened(true, Some(2)));
    let reload = story.asked();
    assert!(!story.effects.contains(&Effect::OpenInApp), "not on the old copy");
    // The touch was a save after all, which nobody had read.
    let answer = ReloadAnswer::CopyDiffers { hash: hash("mine") };
    story.tell(Event::CopyReloaded { reload, answer });
    assert!(story.effects.contains(&Effect::OpenInApp));
    assert!(story.session.has_unsent());
}

#[test]
fn a_dormant_file_opened_again_starts_an_edit_of_its_own() {
    let mut story = Story::open();
    story.relaunch(ORIGINAL);
    assert!(story.session.is_dormant());
    story.tell(reopened(false, Some(1)));
    assert!(!story.session.is_dormant() && !story.session.is_listed());
    let (log_entry, holds) = (entry("entry-2"), hash(ORIGINAL));
    assert!(story.effects.contains(&Effect::KeepOriginal { log_entry, holds }));
    assert_eq!(story.effects.last(), Some(&Effect::OpenInApp));
}

#[test]
fn a_rollback_from_the_log_takes_the_working_copy_along() {
    let mut story = Story::open();
    story.save("mine");
    let upload = story.asked();
    story.lands(upload, 2);
    let (look, holds, next_entry) = (3, hash(ORIGINAL), entry("entry-2"));
    story.tell(Event::UndoneElsewhere {
        look,
        holds,
        next_entry,
    });
    let (from, to) = (entry("entry-1"), entry("entry-2"));
    assert!(story.effects.contains(&Effect::MoveOriginal { from, to }));
    let (reload, answer) = (story.asked(), ReloadAnswer::FromOriginal { hash: hash(ORIGINAL) });
    story.tell(Event::CopyReloaded { reload, answer });
    assert!(
        !story
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::StartUpload { .. }))
    );
    story.save("again");
    assert_eq!(*story.target(), UploadTarget::Over(3));
}

/// An upload was cut off, so the session was reading the server's file to tell whose version it is.
#[test]
fn a_rollback_from_the_log_during_a_server_check_isnt_undone_by_it() {
    let mut story = Story::open();
    story.save("mine");
    story.lands(story.asked(), 2);
    story.save("more");
    story.upload_ends(story.asked(), UploadAnswer::ServerAway);
    story.tell(Event::ServerBack);
    story.read_as("more");
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 3 });
    let check = story.asked();
    let (look, holds, next_entry) = (3, hash(ORIGINAL), entry("entry-2"));
    story.tell(Event::UndoneElsewhere {
        look,
        holds,
        next_entry,
    });
    let answer = ServerCheck::Holds { look, hash: holds };
    story.tell(Event::ServerChecked { check, answer });
    let reason = UnsentReason::KeptForLater;
    assert!(matches!(story.session.status(), Status::Unsent { reason: why, .. } if why == reason));
    assert!(!story.session.is_busy(), "{:?}", story.effects);
}

/// The upload that was running met the undo, and a stop that uploads first waited behind it.
#[test]
fn a_rollback_from_the_log_isnt_undone_by_a_stop_from_before_it() {
    let mut story = Story::open();
    story.save("mine");
    story.lands(story.asked(), 2);
    story.save("more");
    let upload = story.asked();
    story.act(Action::Stop(StopHow::UploadFirst));
    let (look, holds, next_entry) = (3, hash(ORIGINAL), entry("entry-2"));
    story.tell(Event::UndoneElsewhere {
        look,
        holds,
        next_entry,
    });
    story.upload_ends(upload, UploadAnswer::OriginalChanged { server: 3 });
    assert!(!story.session.is_busy(), "{:?}", story.effects);
    assert!(story.session.has_unsent());
}

#[test]
fn a_rollback_from_the_log_leaves_an_unsent_edit_and_doesnt_send_it_by_itself() {
    let undone = Event::UndoneElsewhere {
        look: 3,
        holds: hash(ORIGINAL),
        next_entry: entry("entry-2"),
    };
    let is_upload = |effect: &Effect<Look>| matches!(effect, Effect::StartUpload { .. });
    let is_reload = |effect: &Effect<Look>| matches!(effect, Effect::ReloadCopy { .. });
    for is_read in [true, false] {
        let mut story = Story::open();
        story.save("mine");
        let upload = story.asked();
        story.lands(upload, 2);
        story.tell(Event::CopyTouched);
        if is_read {
            story.tell(Event::LookNow);
            story.read_as("more");
        }
        story.tell(undone.clone());
        assert_eq!(story.effects.iter().any(is_reload), !is_read, "{:?}", story.effects);
        if !is_read {
            let (reload, answer) = (story.asked(), ReloadAnswer::CopyDiffers { hash: hash("more") });
            story.tell(Event::CopyReloaded { reload, answer });
        }
        assert!(!story.effects.iter().any(is_upload), "{:?}", story.effects);
        assert!(story.session.has_unsent());
    }
}
