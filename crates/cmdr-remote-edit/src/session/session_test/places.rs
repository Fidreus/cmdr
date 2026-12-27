//! The place a file is on: known from the open, kept on disk, and only ever another one by a person's
//! word.

use super::*;

fn place(own: u64) -> PlaceLook {
    PlaceLook {
        own: Some(own),
        ..PlaceLook::default()
    }
}

#[test]
fn the_place_a_file_is_on_is_known_from_the_open_and_kept_on_disk() {
    let mut story = Story::opening(true);
    story.tell(Event::PlaceSeen(place(7)));
    story.tell(Event::Opened(OpenAnswer::Ready {
        look: 1,
        hash: hash(ORIGINAL),
        bytes: 8,
    }));
    assert_eq!(story.session.place(), Some(&place(7)));
    story.tell(Event::PlaceSeen(place(8)));
    assert_eq!(story.effects, [Effect::SaveRecord]);
    story.tell(Event::PlaceSeen(place(8)));
    assert_eq!(story.effects, [], "nothing new to write");

    let record = serde_json::to_value(story.session.to_record()).expect("writes");
    let record: Record<Look> = serde_json::from_value(record).expect("reads");
    let (session, _) = Session::restore(record, Some(hash(ORIGINAL)), NOW);
    assert_eq!(session.place(), Some(&place(8)));
}

#[test]
fn a_record_from_before_places_were_kept_still_loads() {
    let record = serde_json::to_value(Story::open().session.to_record()).expect("writes");
    assert!(record.get("place").is_none(), "nor is one written that has none");
    let record: Record<Look> = serde_json::from_value(record).expect("reads");
    let (session, _) = Session::restore(record, Some(hash(ORIGINAL)), NOW);
    assert_eq!(session.place(), None);
}

/// A save that waits, with something at the server's address that doesn't look like it.
fn story_with_another_place(there: &PlaceLook) -> (Story, Ticket) {
    let mut story = Story::open();
    story.tell(Event::PlaceSeen(place(7)));
    story.save("mine");
    let upload = story.asked();
    story.upload_ends(upload, UploadAnswer::ServerAway);
    assert_eq!(story.session.status(), Status::Waiting);
    story.tell(Event::AnotherPlace(Some(there.clone())));
    let Status::Unrecognized { place } = story.session.status() else {
        panic!("{:?}", story.session.status());
    };
    (story, place)
}

/// The person is in their editor, and only their word sends the save on.
#[test]
fn a_place_that_isnt_recognized_is_a_notification_once() {
    let told = |story: &Story| story.effects.contains(&Effect::Notify(Notice::Unrecognized));
    let (mut story, _) = story_with_another_place(&place(8));
    assert!(told(&story));
    // The same, and then a third one: the row has it, and one notification is enough.
    for there in [place(8), place(9)] {
        story.tell(Event::AnotherPlace(Some(there)));
        assert!(!told(&story));
    }
    story.tell(Event::AnotherPlace(None));
    assert!(!told(&story), "a server that's away is no question");
}

/// ❗ The only way another place is ever taken for the session's own.
#[test]
fn a_person_says_that_it_is_their_server_and_the_save_goes_on_under_the_same_guard() {
    let (mut story, there) = story_with_another_place(&place(8));
    assert_eq!(story.session.place(), Some(&place(7)), "nothing is taken by itself");
    story.act(Action::AcceptPlace { place: there });
    assert_eq!(story.session.place(), Some(&place(8)));
    assert_eq!(story.effects[0], Effect::SaveRecord);
    story.read_as("mine");
    let goes_over_the_known = |effect: &Effect<Look>| {
        matches!(
            effect,
            Effect::StartUpload {
                target: UploadTarget::Over(1),
                ..
            }
        )
    };
    assert!(story.effects.iter().any(goes_over_the_known), "{:?}", story.effects);
}

#[test]
fn a_yes_is_about_the_place_that_was_shown_and_no_other() {
    let (mut story, shown) = story_with_another_place(&place(8));
    // The same once more is no news, and the yes still counts.
    story.tell(Event::AnotherPlace(Some(place(8))));
    assert_eq!(story.session.status(), Status::Unrecognized { place: shown });
    // By now a third one answers.
    story.tell(Event::AnotherPlace(Some(place(9))));
    let before = story.session.clone();
    story.act(Action::AcceptPlace { place: shown });
    assert_eq!((story.session, story.effects), (before, vec![]));
}

/// Nobody answers any more, or what's there won't say what it is: that's a server that's away.
#[test]
fn a_place_that_stops_answering_is_away_again() {
    let (mut story, there) = story_with_another_place(&place(8));
    story.tell(Event::AnotherPlace(None));
    assert_eq!(story.session.status(), Status::Waiting);
    story.act(Action::AcceptPlace { place: there });
    assert_eq!(story.session.place(), Some(&place(7)));

    // And one that was heard of too late is nothing to a session that waits for nobody.
    let mut story = Story::open();
    story.tell(Event::AnotherPlace(Some(place(8))));
    assert_eq!(story.session.status(), Status::Clean);
}
