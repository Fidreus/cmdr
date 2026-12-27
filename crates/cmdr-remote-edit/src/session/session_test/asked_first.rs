//! What a session never does by itself: move an edit to the Trash that nobody was asked about, empty the
//! server's file, or send again what a person called off.

use super::*;

fn is_emptied(story: &Story) -> bool {
    let reason = UnsentReason::Emptied;
    matches!(story.session.status(), Status::Unsent { reason: why, .. } if why == reason)
}

/// An editor emptied the file before writing it, and the disk was full.
#[test]
fn a_save_that_empties_the_file_waits_for_the_person() {
    let mut story = Story::open();
    story.save("a");
    story.lands(story.asked(), 2);
    story.save("");
    assert!(is_emptied(&story), "{:?}", story.effects);
    assert!(story.effects.contains(&Effect::Notify(Notice::Emptied)));
    // Quitting with an upload doesn't answer it, and neither does switching to automatic.
    story.tell(Event::Quitting(QuitAnswer::UploadAndQuit));
    story.read_as("");
    assert!(is_emptied(&story));
    story.act(Action::SetAutoUpload(true));
    story.read_as("");
    assert!(is_emptied(&story));

    let mut meant = Story::open();
    meant.session = story.session.clone();
    meant.act(Action::UploadNow);
    meant.read_as("");
    assert_eq!(*meant.target(), UploadTarget::Over(2), "they said so");
    meant.lands(meant.asked(), 3);
    meant.save("b");
    meant.lands(meant.asked(), 4);

    story.save("b");
    story.read_as("b");
    assert_eq!(
        *story.target(),
        UploadTarget::Over(2),
        "the next real save goes by itself"
    );
}

/// The same whoever starts the upload: they pressed the button for the edit they knew.
#[test]
fn an_upload_that_finds_the_file_emptied_asks_first() {
    let mut manual = Story::manual();
    manual.save("a");
    manual.act(Action::UploadNow);
    manual.read_as("");
    let mut stopped = Story::manual();
    stopped.save("a");
    stopped.act(Action::Stop(StopHow::UploadFirst));
    stopped.read_as("");
    let mut relaunched = Story::open();
    relaunched.relaunch("");
    relaunched.act(Action::UploadNow);
    relaunched.read_as("");
    for mut story in [manual, stopped, relaunched] {
        assert!(is_emptied(&story), "{:?}", story.effects);
        story.act(Action::Stop(StopHow::UploadFirst));
        story.read_as("");
        story.lands(story.asked(), 2);
        assert_eq!(story.session.status(), Status::Ending, "asked and answered");
    }
}

/// The upload has the last good version, which the copy doesn't any more.
#[test]
fn emptying_the_file_doesnt_cost_the_save_before_it() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    story.save("");
    assert!(!story.effects.contains(&Effect::CancelUpload { upload }));
    let mut refused = Story::open();
    refused.session = story.session.clone();
    story.lands(upload, 2);
    story.read_as("");
    assert!(is_emptied(&story));
    refused.upload_ends(upload, UploadAnswer::Refused(Refusal::NoRoom));
    assert!(!refused.effects.contains(&Effect::DropSnapshot { snapshot: upload }));
}

#[test]
fn an_empty_file_that_was_empty_goes_like_any_other() {
    let mut story = Story::open();
    story.save("");
    story.act(Action::UploadNow);
    story.read_as("");
    story.lands(story.asked(), 2);
    story.act(Action::SetAutoUpload(false));
    story.save("a");
    story.save("");
    assert_eq!(story.session.status(), Status::Saved { at: NOW });
}

/// The person canceled it in the queue window, which no session hears of before the answer.
#[test]
fn an_upload_canceled_from_outside_waits_for_the_person() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::Canceled);
    let kept = Status::Unsent {
        saves: 1,
        reason: UnsentReason::KeptForLater,
    };
    assert_eq!(story.session.status(), kept, "{:?}", story.effects);
    story.save("b");
    story.read_as("b"); // the first read only looked
    let upload = story.asked();
    assert!(
        matches!(story.session.status(), Status::Uploading { .. }),
        "a new save goes"
    );

    // The same for a stop that uploads first, and for one with another upload asked for behind it.
    story.act(Action::Stop(StopHow::UploadFirst));
    story.tell(Event::CopyTouched);
    story.act(Action::UploadNow);
    story.upload_ends(upload, UploadAnswer::Canceled);
    assert!(!story.session.is_busy(), "{:?}", story.effects);
}

/// What the running reload may move to the Trash.
fn instead_of(story: &Story) -> ContentHash {
    let of = |effect: &Effect<Look>| match effect {
        Effect::ReloadCopy { instead_of, .. } => Some(*instead_of),
        _ => None,
    };
    story.effects.iter().find_map(of).expect("a reload")
}

/// Answers the running reload: the copy holds `late`.
fn reload_meets(story: &mut Story, late: &str) {
    let (reload, hash) = (story.asked(), hash(late));
    let answer = ReloadAnswer::CopyDiffers { hash };
    story.tell(Event::CopyReloaded { reload, answer });
}

#[test]
fn a_save_during_a_refresh_opens_as_it_is_and_meets_the_newer_version_as_a_conflict() {
    let mut story = Story::open();
    story.tell(reopened(false, Some(2)));
    assert_eq!(instead_of(&story), hash(ORIGINAL));
    reload_meets(&mut story, "late");
    assert!(story.effects.contains(&Effect::OpenInApp));
    assert!(story.session.has_unsent() && story.session.is_listed());
    story.read_as("late");
    assert_eq!(
        *story.target(),
        UploadTarget::Over(1),
        "guarded by the version it began with"
    );
}

/// The server was away for hours, and the person went on working.
#[test]
fn a_save_after_putting_back_was_asked_for_stays_unsent() {
    let mut story = Story::open();
    story.save("a");
    story.lands(story.asked(), 2);
    story.act(Action::PutBackOriginal);
    story.upload_ends(story.asked(), UploadAnswer::ServerAway);
    story.save("late");
    story.tell(Event::ServerBack);
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 7 });
    let (look, theirs) = (7, hash("theirs"));
    let answer = ServerCheck::Holds { look, hash: theirs };
    story.tell(Event::ServerChecked {
        check: story.asked(),
        answer,
    });
    let (conflict, answer) = (story.conflict(), ConflictAnswer::ReplaceServers);
    story.act(Action::ResolveConflict { conflict, answer });
    story.lands(story.asked(), 8);
    assert_eq!(instead_of(&story), hash("a"), "what they were asked about");
    reload_meets(&mut story, "late");
    let reason = UnsentReason::KeptForLater;
    assert_eq!(story.session.status(), Status::Unsent { saves: 1, reason });
}

#[test]
fn a_save_after_choosing_the_servers_version_brings_the_question_back() {
    let mut story = Story::open();
    story.save("a");
    story.upload_ends(story.asked(), UploadAnswer::OriginalChanged { server: 7 });
    let (conflict, answer) = (story.conflict(), ConflictAnswer::UseServers);
    story.act(Action::ResolveConflict { conflict, answer });
    assert_eq!(instead_of(&story), hash("a"));
    reload_meets(&mut story, "late");
    assert_eq!(story.conflict(), conflict);
    assert!(story.effects.contains(&Effect::Notify(Notice::Conflict)));
    story.act(Action::ResolveConflict { conflict, answer });
    assert_eq!(instead_of(&story), hash("late"), "now it's about this one");
}

#[test]
fn a_save_after_trashing_the_edit_was_asked_for_keeps_the_session() {
    let mut story = Story::open();
    story.save("a");
    let upload = story.asked();
    story.act(Action::Stop(StopHow::TrashEdit));
    story.save("late");
    story.upload_ends(upload, UploadAnswer::Canceled);
    let (end, saved, edit) = (story.asked(), hash(ORIGINAL), Some(hash("a")));
    let how = EndHow::TrashEdit { edit };
    assert!(story.effects.contains(&Effect::EndSession { end, saved, how }));
    let answer = EndAnswer::CopyDiffers { hash: hash("late") };
    story.tell(Event::EndAnswered { end, answer });
    let reason = UnsentReason::KeptForLater;
    assert!(matches!(story.session.status(), Status::Unsent { reason: why, .. } if why == reason));
}

/// Saved, and stopped within the quiet second: it's that save the person means.
#[test]
fn trashing_an_edit_nobody_has_read_yet_reads_it_first() {
    let mut story = Story::open();
    story.tell(Event::CopyTouched);
    story.act(Action::Stop(StopHow::TrashEdit));
    let read = story.asked();
    assert_eq!(story.effects, [Effect::ReadCopy { read, keep: false }]);
    let mut gone = Story::open();
    gone.session = story.session.clone();
    story.read_as("a");
    let ends = |story: &Story, edit| {
        let how = EndHow::TrashEdit { edit };
        let is_it = |effect: &Effect<Look>| matches!(effect, Effect::EndSession { how: its, .. } if *its == how);
        story.effects.iter().any(is_it)
    };
    assert!(ends(&story, Some(hash("a"))), "{:?}", story.effects);
    let answer = ReadAnswer::Trouble(CopyTrouble::Missing);
    gone.tell(Event::CopyRead { read, answer });
    assert!(ends(&gone, None), "{:?}", gone.effects);
}
